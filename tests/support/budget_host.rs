//! A host whose runs changed repositories that measure budgets: the runs' own
//! journals, the results those repositories published, and onebudgetspec
//! configured to ask for them through a provider program.

#![allow(dead_code)] // Each test binary uses the part it needs.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use tempfile::TempDir;

use crate::budget_corpus::{publish, Spec};
use crate::fixture_run;

/// One node, and what its run recorded of the change it made.
pub struct Node<'a> {
    pub id: &'a str,
    /// The change's repository, host first; `None` for a node that made none.
    pub repository: Option<&'a str>,
    /// The branch its change was made against.
    pub base: &'a str,
    /// Every head the run recorded for it, oldest first.
    pub heads: Vec<String>,
    /// The base commit it landed as.
    pub landed: Option<String>,
    pub settled: bool,
    /// Whether its check was last seen finished; `None` for no check seen.
    pub checked: Option<bool>,
}

impl<'a> Node<'a> {
    /// A settled node whose change to `repository` has `head` and passed.
    pub fn new(id: &'a str, repository: &'a str, head: &str) -> Self {
        Self {
            id,
            repository: Some(repository),
            base: "main",
            heads: vec![head.to_owned()],
            landed: None,
            settled: true,
            checked: Some(true),
        }
    }

    pub fn landed(mut self, commit: String) -> Self {
        self.landed = Some(commit);
        self
    }

    pub fn onto(mut self, base: &'a str) -> Self {
        self.base = base;
        self
    }

    pub fn branch(&self) -> String {
        format!("work/{}", self.id)
    }
}

/// A head commit named by one hexadecimal digit.
pub fn head(digit: char) -> String {
    digit.to_string().repeat(40)
}

/// The workspace a server is started in, and what its repositories published.
pub struct Host {
    pub workspace: TempDir,
    pub runs: PathBuf,
    pub published: PathBuf,
}

impl Host {
    pub fn new() -> Self {
        let (workspace, runs) = fixture_run::workspace();
        let published = workspace.path().join("published");
        fs::create_dir_all(&published).expect("the published directory");
        let config = workspace.path().join("config/onebudgetspec");
        fs::create_dir_all(&config).expect("the user's configuration");
        fs::write(
            config.join("config.yaml"),
            json!({ "provider": provider(&published) }).to_string(),
        )
        .expect("the user's settings");
        Self {
            workspace,
            runs,
            published,
        }
    }

    pub fn publish(&self, spec: &Spec) {
        publish(&self.published, spec);
    }

    /// Whether the provider can reach its host.
    pub fn reachable(&self, reachable: bool) {
        let down = self.published.join("down");
        if reachable {
            fs::remove_file(down).expect("up again");
        } else {
            fs::write(down, "").expect("down");
        }
    }

    /// Record `run` with `nodes`.
    pub fn run(&self, run: &str, nodes: &[Node]) {
        write_run(&self.runs, run, nodes);
    }
}

/// The program, with its arguments, that answers for the repositories published to
/// `published`.
pub fn provider(published: &Path) -> Vec<String> {
    program("budget-provider.mjs", published)
}

/// The program, with its arguments, that keeps a cache in `directory`.
pub fn cache_program(directory: &Path) -> Vec<String> {
    program("budget-cache-program.mjs", directory)
}

fn program(script: &str, directory: &Path) -> Vec<String> {
    let support = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support");
    [&node_binary(), &support.join(script), directory]
        .map(|part| part.to_str().expect("a UTF-8 path").to_owned())
        .into()
}

/// `node` as this process finds it: a journey's server is given a `PATH` without
/// the directories that hold harnesses, which is often where `node` is.
pub fn node_binary() -> PathBuf {
    let name = format!("node{}", std::env::consts::EXE_SUFFIX);
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .map(|directory| directory.join(&name))
        .find(|candidate| candidate.is_file())
        .expect("node on PATH, which the repository's toolchain installs")
}

/// How many requests the provider was sent, counted under `published`.
pub fn asked(published: &Path) -> usize {
    fs::read_to_string(published.join("asked.log"))
        .unwrap_or_default()
        .lines()
        .count()
}

/// Write `run` under `root` as the engine and `onevcs` record one.
pub fn write_run(root: &Path, run: &str, nodes: &[Node]) {
    let dir = root.join(run);
    fs::create_dir_all(&dir).expect("the run directory");
    let launch = json!({
        "run_id": run,
        "plan": "plan.json",
        "graph": "graphs/dag-scope.yaml",
        "launcher": "claude-code",
        "session": "a-recording-session",
        "pid": 4301,
        "host": "a-recording-host",
        "started_at": "2026-08-07T12:00:00.000Z",
        "heartbeat_interval": 1_800,
        "adoptions": 0,
    });
    fs::write(dir.join("launch.json"), launch.to_string()).expect("the launch record");
    let tasks: Vec<Value> = nodes
        .iter()
        .map(|node| json!({ "id": node.id, "persona": "worker", "task": "## What\nChange it." }))
        .collect();
    let plan = json!({ "schema_version": 2, "name": run, "concurrency": 4, "tasks": tasks });
    fs::write(dir.join("plan.json"), plan.to_string()).expect("the plan");
    fs::write(dir.join("events.jsonl"), "").expect("the journal");
    fixture_run::append(&dir, "run-started", fixture_run::run_started(plan));
    for node in nodes {
        record_node(&dir, node);
    }
}

// llmlint: ignore-block[contracts_have_one_source_or_a_drift_gate] `onevcs` writes these payloads from inline values and publishes neither a type nor a schema for one, so there is nothing to build them from or hold them to; `tests/contract.rs` holds each kind to its `EventKind`.
/// Everything a run records of `node`, in the order it happens.
fn record_node(dir: &Path, node: &Node) {
    pipeline(dir, "node-dispatched", node.id, json!({ "attempt": 1 }));
    if let Some(repository) = node.repository {
        let (url, branch) = (format!("https://{repository}/pull/7"), node.branch());
        let said = |kind: &str, payload: Value| vcs(dir, repository, node.id, kind, payload);
        said(
            "session-opened",
            json!({ "branch": branch, "base": node.base }),
        );
        for head in &node.heads {
            said(
                "push",
                json!({ "branch": branch, "head": head, "accepted": true }),
            );
        }
        said(
            "change-opened",
            json!({ "url": url, "id": "7", "base": node.base }),
        );
        if let Some(finished) = node.checked {
            check(dir, repository, node.id, finished);
        }
        if let Some(commit) = &node.landed {
            said("change-merged", json!({ "url": url, "sha": commit }));
        }
    }
    if node.settled {
        settle(dir, node.id);
    }
}

/// `node`'s one check, as last seen.
pub fn check(dir: &Path, repository: &str, node: &str, finished: bool) {
    let payload = if finished {
        json!({ "name": "budgets", "status": "completed", "conclusion": "success" })
    } else {
        json!({ "name": "budgets", "status": "in_progress" })
    };
    vcs(dir, repository, node, "change-check", payload);
}

/// `node` starting over on `branch`, as a node dispatched to make another change does.
pub fn reopen(dir: &Path, repository: &str, node: &str, branch: &str) {
    let payload = json!({ "branch": branch, "base": "main" });
    vcs(dir, repository, node, "session-opened", payload);
}

/// The change request at `url` landing as `commit`, for `node`.
pub fn land(dir: &Path, repository: &str, node: &str, url: &str, commit: &str) {
    let payload = json!({ "url": url, "sha": commit });
    vcs(dir, repository, node, "change-merged", payload);
}
// llmlint: ignore-end[contracts_have_one_source_or_a_drift_gate]

/// `node` settled done.
pub fn settle(dir: &Path, node: &str) {
    pipeline(
        dir,
        "node-settled",
        node,
        json!({ "status": "done", "reason": null }),
    );
}

/// A record of a change its own node's session did not make, which names no node:
/// what `onevcs` relays, on the `stream` of the session that landed it.
pub fn elsewhere(dir: &Path, stream: &str, repository: &str, kind: &str, payload: Value) {
    let labels = json!({
        "run_id": dir.file_name().and_then(|name| name.to_str()),
        "identity": repository,
    });
    fixture_run::append_relayed_as(dir, stream, "vcs", kind, labels, payload);
}

/// The planner's edit of the plan whose `command` did `operation` to `node`.
pub fn edit(dir: &Path, command: &str, operation: &str, node: &str) {
    let payload = json!({
        "author": "planner",
        "command": { "op": command, "id": node },
        "operations": [{ "kind": operation, "node": node }],
        "operation_kinds": [operation],
    });
    fixture_run::append(dir, "edit-committed", payload);
}

fn labels(dir: &Path, node: &str) -> Value {
    json!({ "run_id": dir.file_name().and_then(|name| name.to_str()), "node": node })
}

fn pipeline(dir: &Path, kind: &str, node: &str, payload: Value) {
    fixture_run::append_relayed(dir, "pipeline", kind, labels(dir, node), payload);
}

fn vcs(dir: &Path, repository: &str, node: &str, kind: &str, payload: Value) {
    let mut labels = labels(dir, node);
    labels["identity"] = json!(repository);
    fixture_run::append_relayed(dir, "vcs", kind, labels, payload);
}
