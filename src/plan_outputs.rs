//! `GET /api/v2/projects/{project}/outputs`: a plan's outputs beyond its tasks,
//! as the engine lists them.
//!
//! Nothing here knows what an output is. The listing is
//! `onepipeline::verbs::plan_outputs` — the call `onepipeline plan outputs`
//! makes — resolved as the engine's own verbs resolve it: the template root out
//! of `ONEPIPELINE_TEMPLATE_ROOT` in this server's environment, and the plan
//! store the engine discovers from the directory the server was started in, the
//! directory the human-item routes read their configuration from. Its answer is
//! served as the SDK serializes it, so this crate declares no copy of its shape.
//!
//! The engine is asked once per request and on nothing else: no run's
//! invalidation, no `run.changed` frame and no project-list read reaches this
//! module, because a hosted plan store is a GitHub Projects board whose hourly
//! allowance every manager on the host shares.

use std::path::{Path, PathBuf};

use onepipeline::templates::{PlanOutputs, TemplateOptions, ROOT_ENVIRONMENT};

use crate::contract::ProjectId;
use crate::error::ApiError;

/// The template root this server's environment names, resolved against
/// `working_dir` as the engine resolves a relative one, or `None` where it names
/// none.
///
/// # Errors
///
/// [`ApiError::PlanOutputsUnavailable`] for a variable that is not text, is
/// blank, or names a directory that cannot be read — the refusals the engine's
/// own verbs give the same environment.
fn template_root(
    named: Option<std::ffi::OsString>,
    working_dir: &Path,
) -> Result<Option<PathBuf>, ApiError> {
    let Some(named) = named else {
        return Ok(None);
    };
    let Some(text) = named.to_str() else {
        return Err(ApiError::PlanOutputsUnavailable(format!(
            "{ROOT_ENVIRONMENT} holds something this build cannot read as text — set it to a \
             directory, or unset it"
        )));
    };
    if text.trim().is_empty() {
        return Err(ApiError::PlanOutputsUnavailable(format!(
            "{ROOT_ENVIRONMENT} is blank: name the template root directory, or leave it out"
        )));
    }
    let root = working_dir.join(text);
    std::fs::read_dir(&root).map_err(|error| {
        ApiError::PlanOutputsUnavailable(format!(
            "template root {} (from {ROOT_ENVIRONMENT}) cannot be read: {error}",
            root.display()
        ))
    })?;
    Ok(Some(root))
}

/// Every output of `project`'s plan, in the engine's order, read under this
/// process's environment and working directory.
///
/// # Errors
///
/// [`ApiError::PlanOutputsUnavailable`], carrying the engine's message, for a
/// working directory, template root, registration or store the listing cannot
/// read.
pub fn list(project: &ProjectId) -> Result<PlanOutputs, ApiError> {
    let working_dir = std::env::current_dir().map_err(|error| {
        ApiError::PlanOutputsUnavailable(format!(
            "the directory this server was started in cannot be read ({error}), so neither can \
             the plan store discovered from it; restart the server from a directory that exists"
        ))
    })?;
    let options = TemplateOptions {
        template_root: template_root(std::env::var_os(ROOT_ENVIRONMENT), &working_dir)?,
        working_dir,
        ..TemplateOptions::default()
    };
    onepipeline::verbs::plan_outputs(project.as_str(), &options)
        .map_err(|error| ApiError::PlanOutputsUnavailable(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_root_named_by_no_variable_is_none() {
        assert_eq!(template_root(None, Path::new(".")).expect("none"), None);
    }

    #[test]
    fn a_blank_or_unreadable_root_is_refused_naming_the_variable() {
        let dir = tempfile::tempdir().expect("a directory");
        for named in ["  ", "missing"] {
            let refused = template_root(Some(named.into()), dir.path()).expect_err("refused");
            assert_eq!(refused.code(), "plan_outputs_unavailable");
            assert!(refused.to_string().contains(ROOT_ENVIRONMENT), "{refused}");
        }
    }

    #[test]
    fn a_relative_root_is_read_against_the_working_directory() {
        let dir = tempfile::tempdir().expect("a directory");
        std::fs::create_dir(dir.path().join("host")).expect("the root");
        assert_eq!(
            template_root(Some("host".into()), dir.path()).expect("read"),
            Some(dir.path().join("host"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_root_that_is_not_text_is_refused() {
        use std::os::unix::ffi::OsStringExt;
        let refused = template_root(
            Some(std::ffi::OsString::from_vec(vec![0xff])),
            Path::new("."),
        )
        .expect_err("refused");
        assert_eq!(refused.code(), "plan_outputs_unavailable");
    }
}
