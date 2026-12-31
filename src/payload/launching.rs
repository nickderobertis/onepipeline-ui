//! The session that launched a run: the person's own harness session, which
//! oneharness's hooks record (`oh-user-hook-events`) as a regular session of its
//! history store.
//!
//! Nothing here is a new reading of history. The file is found with
//! `oneharness-core`'s own `find_session_path`, in the history directory
//! oneharness's own history verbs resolve for this process, and each of its
//! turns is read through the engine's transcript resolver exactly as an
//! `oneharness_session` artifact's one turn is ([`super::harness_turn`]). The
//! sidebar row's `session` and the `launching-session` conversation ask the one
//! question [`find`] answers, so a row never names a session the conversation
//! route would refuse.

use std::collections::HashMap;
use std::fs;
use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use oneharness_core::domain::history::{HistoryLine, HistoryShowEntry};
use oneharness_core::io::history;
use onepipeline::views::RunSummary;
use serde_json::{json, Value};

use super::{calls, harness_turn, launcher_word, now_rfc3339, session_key, HarnessTurn};
use crate::contract::{Confined, RunId, StoreRoot, LAUNCHING_SESSION_CONVERSATION};

/// Why the launching session could not be read: the history directory, named,
/// and what reading it answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Unreadable(pub(crate) String);

/// The history directory oneharness's own history verbs resolve for this
/// process — `ONEHARNESS_HISTORY_DIR`, else the layered config's `history_dir`,
/// else the platform default — resolved once, through oneharness itself.
fn history_dir() -> Result<&'static Path, Unreadable> {
    static RESOLVED: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    RESOLVED
        .get_or_init(|| history::resolve_history_dir().map_err(|why| why.to_string()))
        .as_ref()
        .map(PathBuf::as_path)
        .map_err(|why| Unreadable(format!("no oneharness history directory resolves: {why}")))
}

/// The history file of the session `summary` records as its launcher, or
/// `None` where it records none or the history directory holds no file for it.
///
/// A file that resolves outside the store, through a symlink, is not one this
/// API reads, and is answered as no history.
fn find(summary: &RunSummary) -> Result<Option<(PathBuf, PathBuf)>, Unreadable> {
    if summary.session.is_empty() {
        return Ok(None);
    }
    let dir = history_dir()?;
    let unreadable = |why: &dyn std::fmt::Display| {
        Unreadable(format!(
            "the oneharness history directory {} could not be read: {why}",
            dir.display()
        ))
    };
    let Some(found) =
        history::find_session_path(dir, None, &summary.session).map_err(|why| unreadable(&why))?
    else {
        return Ok(None);
    };
    let store = StoreRoot::read(dir).ok_or_else(|| unreadable(&"it is not a directory"))?;
    match store.confine(&found) {
        Confined::Under(path) => Ok(Some((dir.to_path_buf(), path.as_path().to_path_buf()))),
        Confined::Escaped => {
            eprintln!(
                "onepipeline-api: launching session {}: refusing a history file that resolves outside its store",
                session_key(&summary.session)
            );
            Ok(None)
        }
        Confined::Missing => Ok(None),
    }
}

/// A sidebar row's `session`: `{key, launcher}` for a run whose launcher
/// session has recorded history, else `null`. A history directory that cannot
/// be read is no history to a row, which carries no failure of its own.
pub(crate) fn row_session(summary: &RunSummary) -> Value {
    match find(summary) {
        Ok(Some(_)) => json!({
            "key": session_key(&summary.session),
            "launcher": launcher_word(&summary.launcher),
        }),
        Ok(None) | Err(_) => Value::Null,
    }
}

/// The run `summary`'s launching session as a conversation document of the
/// shape the conversation route serves: one turn per turn of the session, in
/// the order its turns began. `Ok(None)` where the run records no launcher
/// session or that session has no recorded history.
pub(crate) fn conversation(run: &RunId, summary: &RunSummary) -> Result<Option<Value>, Unreadable> {
    let Some((dir, path)) = find(summary)? else {
        return Ok(None);
    };
    let unreadable = |why: &dyn std::fmt::Display| {
        Unreadable(format!(
            "the oneharness history directory {} could not be read: {why}",
            dir.display()
        ))
    };
    let (Some(project), Some(session)) = (
        path.parent()
            .and_then(Path::file_name)
            .and_then(|name| name.to_str()),
        path.file_stem().and_then(|stem| stem.to_str()),
    ) else {
        return Ok(None);
    };
    let started = turns_begun(&path).map_err(|why| unreadable(&why))?;
    let closed: HashMap<String, _> = history::read_session_display(&path)
        .map_err(|why| unreadable(&why))?
        .into_iter()
        .filter_map(|entry| match entry {
            HistoryShowEntry::Record(record) => Some((record.history_id.to_string(), record)),
            _ => None,
        })
        .collect();
    let mut turns = Vec::with_capacity(started.len());
    for (history_id, at) in &started {
        let location = oneagentgraph::event::Transcript {
            history_dir: dir.to_string_lossy().into_owned(),
            history_project: project.to_owned(),
            history_session: session.to_owned(),
            history_id: *history_id,
        };
        let id = history_id.to_string();
        let clock = calls::Clock::of(Some(location.clone()), None, &[], &[]);
        let HarnessTurn { turn, .. } = harness_turn(&location, closed.get(&id), clock, &id, at);
        turns.push(turn);
    }
    let last = started
        .last()
        .and_then(|(id, _)| closed.get(&id.to_string()));
    let launcher = launcher_word(&summary.launcher);
    Ok(Some(json!({
        "conversation": {
            "canContinue": false,
            "harnesses": [launcher],
            "id": LAUNCHING_SESSION_CONVERSATION,
            "name": launcher,
            "project": run,
            "startedAt": started.first().map_or_else(now_rfc3339, |(_, at)| at.clone()),
            // The last turn's status once it has closed, and `running` while it is
            // open. A file `find` answers opens with a recorded turn, so there is
            // always a last turn to read it off.
            "state": last.map_or_else(|| json!("running"), |record| json!(record.status)),
            "turns": turns,
        },
        "attribution": {
            "runId": run,
            "launchId": run,
            "launcher": launcher,
            "transportRole": "agent",
            "finishedAt": last.and_then(|record| record.finished_at.clone()),
        },
    })))
}

/// Every turn the session file at `path` began, in the order it began them: the
/// id each one's closing record carries, and when it began.
///
/// Read off oneharness's own line type, one complete line at a time, so a turn
/// still open — begun and not yet closed, which no closing record names — is a
/// turn too. A line still being written, or one this build cannot read, is
/// not a turn.
fn turns_begun(
    path: &Path,
) -> std::io::Result<Vec<(oneharness_core::domain::history::HistoryId, String)>> {
    let mut reader = std::io::BufReader::new(fs::File::open(path)?);
    let mut begun = Vec::new();
    let mut line = String::new();
    loop {
        line.clear();
        if reader.read_line(&mut line)? == 0 || !line.ends_with('\n') {
            break;
        }
        if let Ok(HistoryLine::RunStarted(started)) = serde_json::from_str(line.trim_end()) {
            begun.push((started.history_id, started.started.to_string()));
        }
    }
    Ok(begun)
}
