//! A plan whose outputs the engine lists: a real `local-md` store holding the
//! plan's project and three documents, a host template root registering two of
//! their names as plan outputs, and attestations recorded through the store's
//! own engine — so `onepipeline::verbs::plan_outputs` reads exactly what a host
//! that rendered and reviewed those documents would hold.
//!
//! The documents are written as the store keeps a rendered one: front matter
//! whose `metadata` carries the `onetaskgraph.template` provenance naming
//! `onepipeline:<name>`, which is all the engine reads to call a document an
//! output.

#![allow(dead_code)] // Each journey reads the parts it is about.

use std::fs;
use std::path::{Path, PathBuf};

use onetaskgraph_core::attestation::{AttestationKind, AttestationLabel};
use onetaskgraph_core::{AttestRequest, GlobalId};
use onetaskgraph_plugin_api::MetadataRecord;

use crate::fixture_run;

/// The host registration: two plan-output names and a document name that is not
/// one.
pub const REGISTRATION: &str = "onepipeline_templates: 1\n\
templates:\n  \
design-doc:\n    \
role: document\n    \
description: The plan's design, approved before it is built.\n    \
plan_output: true\n  \
spike-report:\n    \
role: document\n    \
description: What a spike found.\n    \
plan_output: true\n  \
notes:\n    \
role: document\n    \
description: Working notes nobody approves.\n";

/// The plan the outputs belong to, by its qualified id.
#[must_use]
pub fn project() -> String {
    format!(
        "{}:{}",
        fixture_run::LOCAL_MD_SOURCE,
        fixture_run::LOCAL_MD_PROJECT
    )
}

/// What [`write`] laid out under a directory.
pub struct PlanOutputsHost {
    /// The directory a server is started in: where the store is discovered.
    pub dir: PathBuf,
    /// The template root `ONEPIPELINE_TEMPLATE_ROOT` names.
    pub template_root: PathBuf,
    /// The store's `documents/` folder, which a listing of the plan's
    /// documents lists.
    pub documents: PathBuf,
    /// The qualified ids of the design and the spike report.
    pub design: String,
    pub spike: String,
}

/// Lay out a plan with two outputs under `dir`: a design approved as it stands,
/// a spike report reviewed and then edited (so its review is void), and notes
/// that are no output at all.
#[must_use]
pub fn write(dir: &Path) -> PlanOutputsHost {
    let store = fixture_run::configure_local_md_store(dir);
    let template_root = dir.join("template-host");
    fs::create_dir_all(&template_root).expect("the template root");
    fs::write(template_root.join("templates.yaml"), REGISTRATION).expect("the registration");
    for name in ["design-doc", "spike-report", "notes"] {
        fs::write(
            template_root.join(format!("{name}.md.j2")),
            format!("# {name}\n\nRendered from {name}.\n"),
        )
        .expect("a template");
    }
    let documents = store.join("documents");
    let native = fixture_run::LOCAL_MD_PROJECT;
    let folder = documents.join(native);
    fs::create_dir_all(&folder).expect("the plan's documents");
    let rendered = |file: &str, title: &str, name: &str, body: &str| {
        fs::write(
            folder.join(format!("{file}.md")),
            format!(
                "---\ntitle: {title:?}\nproject: {native}\nmetadata:\n  onetaskgraph.template: \
                 {{\"template\": \"onepipeline:{name}\"}}\n---\n\n{body}\n"
            ),
        )
        .expect("a rendered document");
    };
    rendered("design", "The design", "design-doc", "# The design");
    rendered("spike", "What the spike found", "spike-report", "# Found");
    rendered("notes", "Some notes", "notes", "# Notes");
    let id = |file: &str| format!("{}:{native}/{file}", fixture_run::LOCAL_MD_SOURCE);
    let host = PlanOutputsHost {
        dir: dir.to_path_buf(),
        template_root,
        documents,
        design: id("design"),
        spike: id("spike"),
    };
    attest(dir, &host.design, "approval", "design-review");
    attest(dir, &host.spike, "review", "spike-review");
    // Edited after its review, the record the store wrote left as it is: the
    // review no longer clears what the document holds.
    let spike = folder.join("spike.md");
    let mut text = fs::read_to_string(&spike).expect("the spike report");
    text.push_str("\nAnd more, written after the review.\n");
    fs::write(&spike, text).expect("the edited spike report");
    host
}

/// Record a `kind` attestation on document `id` under `bar`, through the store
/// configured in `dir`, as a host records a review.
pub fn attest(dir: &Path, id: &str, kind: &str, bar: &str) {
    let loaded = onetaskgraph_core::config::load(
        dir,
        &onetaskgraph_core::Environment::from_os_pairs(Vec::new()),
        &onetaskgraph_core::config::Layer::default(),
    )
    .expect("the store configuration loads");
    let engine = onetaskgraph_core::Engine::build(&loaded.config, &loaded.secrets);
    let request = AttestRequest {
        id: id.parse::<GlobalId>().expect("a document id"),
        kind: AttestationKind::new(kind).expect("a kind"),
        by: AttestationLabel::new("--by", "a-reviewer").expect("a label"),
        bar: AttestationLabel::new("--bar", bar).expect("a label"),
        excludes: Vec::new(),
        note: None,
        if_version: None,
    };
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime")
        .block_on(engine.attest(MetadataRecord::Document, &request))
        .unwrap_or_else(|why| panic!("the store refused the attestation on {id}: {why}"));
}
