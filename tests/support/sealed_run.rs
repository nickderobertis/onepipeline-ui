#![allow(dead_code)] // Each test binary uses the part of the harness it needs.
//! A run with one node sealed in a confidentiality domain, written the way a
//! sealed dispatch leaves one, with synthetic canary strings sealed into the
//! domain's store so a response can be searched for every one of them.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::fixture_run;

/// The sealed run's id, its one sealed node, the unsealed node before it, and the
/// domain the sealed node's dispatch ran in.
pub const SEALED_RUN: &str = "run-20261201-5ea1ed";
pub const SEALED_NODE: &str = "vault-reconcile";
pub const OPEN_NODE: &str = "outline";
pub const DOMAIN: &str = "vault";
/// The graph run the sealed node's member was relayed on, and its session.
pub const SEALED_STREAM: &str = "node-scope-1795000000000-4400";
pub const OPEN_STREAM: &str = "node-scope-1795000000000-4300";
/// The sealed session's history id, as the run's `sealed/` record names it.
pub const SEALED_HISTORY: &str = "01a18000-0000-7000-8000-00000000c0de";

/// Synthetic strings the sealed session holds, one per kind of content, so a
/// response can be searched for every one: none may reach any route but unseal.
pub const CANARIES: [&str; 6] = [
    "CANARY-QZ7-INSTRUCTION-ODDLY-SPECIFIC",
    "CANARY-QZ7-TOOL-INPUT-ODDLY-SPECIFIC",
    "CANARY-QZ7-TOOL-OUTPUT-ODDLY-SPECIFIC",
    "CANARY-QZ7-MESSAGE-ODDLY-SPECIFIC",
    "CANARY-QZ7-CHANGED-FILE-ODDLY-SPECIFIC",
    "CANARY-QZ7-CHANGED-LINE-ODDLY-SPECIFIC",
];

/// What the unsealed node said, copied onto its own records the way a run
/// recorded before references carries it, so its responses are known to hold
/// content.
pub const OPEN_WORDS: &str = "Outlined the schema change in three steps.";

/// A run of two nodes, the second sealed in [`DOMAIN`], written as a sealed
/// dispatch leaves one: the domain's store initialised and its key file written
/// by oneharness's own `Domain::init`, the session's history encrypted into that
/// store by `DomainStore::put`, the run's `sealed/<node>.sessions.json` naming the
/// domain, its configuration and the history id, and a journal whose sealed
/// records carry their shape and the domain alone — as `oneagentgraph`'s
/// `sealed::outward` leaves them. Returns the domain key as the hex the view
/// sends, and the domain's root.
pub fn write_sealed_run(workspace: &Path, runs: &Path) -> (String, PathBuf) {
    use oneharness_core::io::confidentiality::Domain;

    let domain_root = workspace.join("domain-vault");
    let config = workspace.join("sealed.oneharness.toml");
    fs::write(
        &config,
        format!(
            "[domains.{DOMAIN}]\nroot = {root:?}\nkey = {{ file = {key:?} }}\n",
            root = domain_root.to_str().expect("utf-8 root"),
            key = workspace
                .join("vault.key")
                .to_str()
                .expect("utf-8 key path"),
        ),
    )
    .expect("the domain's configuration");
    let mut loaded =
        oneharness_core::io::config::load(std::slice::from_ref(&config), false, workspace)
            .expect("oneharness reads the configuration")
            .config;
    loaded.domain = Some(DOMAIN.to_owned());
    let domain = Domain::from_config(&loaded)
        .expect("the domain is declared")
        .expect("and selected");
    domain.init().expect("the domain initialises");
    let history = [
        json!({"type": "run-started", "prompt": format!("Reconcile the records. {}", CANARIES[0])}),
        json!({"type": "event", "event": {
            "kind": "tool_call", "name": "Bash",
            "input": {"command": format!("cat intake/{}.csv", CANARIES[1])},
        }}),
        json!({"type": "event", "event": {
            "kind": "tool_result", "name": "Bash", "output": format!("row 1: {}", CANARIES[2]),
        }}),
        json!({"type": "event", "event": {"kind": "message", "output": format!("Merged them. {}", CANARIES[3])}}),
        json!({"type": "event", "event": {
            "kind": "files_changed",
            "input": {
                "files": [{"path": format!("intake/{}.csv", CANARIES[4]), "old_path": null,
                           "status": "modified", "added": 1, "removed": 1, "omitted": null}],
                "files_total": 1, "added": 1, "removed": 1, "tool_call_ids": [], "unavailable": null,
            },
            "output": format!(
                "diff --git a/intake/{file}.csv b/intake/{file}.csv\n--- a/intake/{file}.csv\n+++ b/intake/{file}.csv\n@@ -1 +1 @@\n-row 1\n+row 1 {line}\n",
                file = CANARIES[4], line = CANARIES[5],
            ),
        }}),
    ]
    .iter()
    .map(|line| format!("{line}\n"))
    .collect::<String>();
    domain
        .store()
        .expect("the domain's store opens with its own key")
        .put("history", SEALED_HISTORY, history.as_bytes())
        .expect("the session is sealed into the store");
    let key: String = fs::read(workspace.join("vault.key"))
        .expect("the key file init wrote")
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();

    let dir = runs.join(SEALED_RUN);
    fs::create_dir_all(dir.join("sealed")).expect("the run's sealed record");
    fs::write(
        dir.join("sealed")
            .join(format!("{SEALED_NODE}.sessions.json")),
        json!({
            "domain": DOMAIN,
            "config": config.to_str().expect("utf-8 config"),
            "history_ids": [SEALED_HISTORY],
        })
        .to_string(),
    )
    .expect("the sealed sessions record");
    let plan = json!({
        "schema_version": 2,
        "goal": { "text": "reconcile the records" },
        "name": "sealed",
        "concurrency": 1,
        "tasks": [
            { "id": OPEN_NODE, "persona": "worker", "task": "## What\nOutline it." },
            { "id": SEALED_NODE, "persona": "worker", "task": "## What\nReconcile it.", "deps": [OPEN_NODE] },
        ],
    });
    fs::write(dir.join("plan.json"), plan.to_string()).expect("the plan");
    fs::write(
        dir.join("launch.json"),
        json!({
            "run_id": SEALED_RUN, "project": "sealed", "dir": "/a-recording-host/workspace",
            "launcher": "claude-code", "session": "a-launching-session", "pid": 4243,
            "host": "a-recording-host", "started_at": "2026-12-01T12:00:00.000Z",
            "heartbeat_interval": 1_800, "adoptions": 0,
        })
        .to_string(),
    )
    .expect("the launch record");
    let mut lines = Vec::new();
    let mut record =
        |second: u32, stream: &str, source: &str, kind: &str, labels: Value, payload: Value| {
            let seq = lines.len();
            lines.push(json!({
                "v": 1, "ts": format!("2026-12-01T12:00:{second:02}.000Z"), "stream": stream,
                "seq": seq, "source": source, "kind": kind, "labels": labels,
                "payload": payload, "artifacts": [],
            }));
        };
    let pipeline = "a-recording-host-4242";
    let run_labels = json!({ "run_id": SEALED_RUN });
    let node = |node: &str| json!({ "run_id": SEALED_RUN, "node": node });
    let member = |node: &str, stream: &str| {
        json!({
            "run_id": SEALED_RUN, "node": node, "member": "worker",
            "persona": "worker", "session": format!("{stream}.worker"),
        })
    };
    record(
        0,
        pipeline,
        "pipeline",
        "run-started",
        run_labels,
        fixture_run::run_started(&plan),
    );
    record(
        1,
        pipeline,
        "pipeline",
        "node-dispatched",
        node(OPEN_NODE),
        json!({"persona": "worker", "attempt": 1}),
    );
    let open = member(OPEN_NODE, OPEN_STREAM);
    record(
        2,
        OPEN_STREAM,
        "agentgraph",
        "turn-started",
        open.clone(),
        json!({
            "turn": 1, "role": "assistant", "started_at": "2026-12-01T12:00:02.000Z",
            "instruction": "Outline the schema change.",
        }),
    );
    record(
        3,
        OPEN_STREAM,
        "agentgraph",
        "turn-activity",
        open.clone(),
        json!({
            "kind": "message", "index": 0, "output": OPEN_WORDS,
        }),
    );
    record(
        4,
        OPEN_STREAM,
        "agentgraph",
        "turn-message",
        open.clone(),
        json!({
            "turn": 1, "role": "assistant", "text": OPEN_WORDS,
        }),
    );
    record(
        5,
        OPEN_STREAM,
        "agentgraph",
        "turn-completed",
        open,
        json!({
            "turn": 1, "role": "assistant", "usage": {"input_tokens": 900, "output_tokens": 120},
            "started_at": "2026-12-01T12:00:02.000Z", "finished_at": "2026-12-01T12:00:05.000Z",
        }),
    );
    record(
        6,
        pipeline,
        "pipeline",
        "node-settled",
        node(OPEN_NODE),
        json!({"status": "done", "outcome": "merged"}),
    );
    record(
        7,
        pipeline,
        "pipeline",
        "node-dispatched",
        node(SEALED_NODE),
        json!({"persona": "worker", "attempt": 1, "domain": DOMAIN}),
    );
    let sealed = member(SEALED_NODE, SEALED_STREAM);
    record(
        8,
        SEALED_STREAM,
        "agentgraph",
        "turn-started",
        sealed.clone(),
        json!({
            "turn": 1, "role": "assistant", "started_at": "2026-12-01T12:00:08.000Z",
            "instruction": "", "domain": DOMAIN,
        }),
    );
    record(
        9,
        SEALED_STREAM,
        "agentgraph",
        "turn-activity",
        sealed.clone(),
        json!({
            "kind": "tool_call", "index": 0, "category": "shell", "chars": 41,
            "name": "", "detail": "", "output": "", "domain": DOMAIN,
        }),
    );
    record(
        10,
        SEALED_STREAM,
        "agentgraph",
        "turn-activity",
        sealed.clone(),
        json!({
            "kind": "tool_result", "index": 1, "category": "shell", "chars": 44,
            "name": "", "detail": "", "output": "", "domain": DOMAIN,
        }),
    );
    record(
        11,
        SEALED_STREAM,
        "agentgraph",
        "turn-activity",
        sealed.clone(),
        json!({
            "kind": "message", "index": 2, "chars": 46,
            "name": "", "detail": "", "output": "", "domain": DOMAIN,
        }),
    );
    record(
        12,
        SEALED_STREAM,
        "agentgraph",
        "turn-activity",
        sealed.clone(),
        json!({
            "kind": "files_changed", "index": 3, "chars": 512,
            "name": "", "detail": "", "output": "", "domain": DOMAIN,
        }),
    );
    record(
        13,
        SEALED_STREAM,
        "agentgraph",
        "turn-completed",
        sealed,
        json!({
            "turn": 1, "role": "assistant", "usage": {"input_tokens": 18_400, "output_tokens": 2_310},
            "finished_at": "2026-12-01T12:00:14.000Z", "domain": DOMAIN,
        }),
    );
    fs::write(
        dir.join("events.jsonl"),
        lines
            .iter()
            .map(|line| format!("{line}\n"))
            .collect::<String>(),
    )
    .expect("the journal");
    (key, domain_root)
}

/// The producer stream the held exports' records are written under.
const HELD_STREAM: &str = "a-recording-host-held-exports";

/// One record a sealed process's held export leaves on the run's journal.
pub struct HeldExport {
    seq: usize,
    pub kind: &'static str,
    /// The sending dispatch's node, or `None` where no dispatch sent it.
    pub node: Option<&'static str>,
    payload: Value,
}

/// A held export as a response lists it: its record's id, kind and fields.
pub type Shown = (String, String, Value);

impl HeldExport {
    /// The journal line, its payload held to the schema the linked engine
    /// publishes for its kind.
    pub fn line(&self) -> String {
        let declared = onepipeline::event::PipelineKind::from_wire(&onepipeline::event::EventKind(
            self.kind.to_owned(),
        ))
        .expect("a kind the linked engine journals");
        onepipeline::payload::registry()
            .check(&onepipeline::payload::schema_of(declared), &self.payload)
            .expect("the payload the linked engine publishes for the kind");
        let mut labels = json!({ "run_id": SEALED_RUN });
        if let Some(node) = self.node {
            labels["node"] = json!(node);
        }
        json!({
            "v": 2, "ts": format!("2026-12-01T12:01:{:02}.000Z", self.seq), "stream": HELD_STREAM,
            "seq": self.seq, "source": "pipeline", "kind": self.kind, "labels": labels,
            "payload": self.payload, "artifacts": [],
        })
        .to_string()
    }

    pub fn shown(&self) -> Shown {
        (
            format!("{HELD_STREAM}.{}", self.seq),
            self.kind.to_owned(),
            self.payload.clone(),
        )
    }
}

/// Every record [`SEALED_NODE`]'s held exports leave: a `send-held` per kind of
/// send and per check that can hold one — the reply under no node, its sender
/// being no dispatch — and the node's settlement naming the check that held its
/// branch.
pub fn held_exports() -> Vec<HeldExport> {
    let node = Some(SEALED_NODE);
    [
        (
            "send-held",
            node,
            json!({"export": "question", "held_by": [
                {"check": "deidentify", "kinds": [{"kind": "SSN", "count": 1}, {"kind": "PATIENT", "count": 2}]},
                {"check": "export-judge", "decision": "protected", "category": "person-name"},
            ]}),
        ),
        // The engine refused this one itself, so no check is named.
        ("send-held", node, json!({"export": "proposal"})),
        (
            "send-held",
            None,
            json!({"export": "reply", "held_by": [{"check": "other"}]}),
        ),
        (
            "node-settled",
            node,
            json!({"status": "waiting", "outcome": "export-held", "held_by": [
                {"check": "deidentify", "kinds": []},
            ]}),
        ),
        (
            "send-held",
            node,
            json!({"export": "follow-up", "held_by": [
                {"check": "export-judge", "decision": "unreported", "category": "unreported"},
            ]}),
        ),
    ]
    .into_iter()
    .enumerate()
    .map(|(seq, (kind, node, payload))| HeldExport {
        seq,
        kind,
        node,
        payload,
    })
    .collect()
}

/// The held exports `body` lists, each distinct listing once, in journal order.
pub fn shown_exports(body: &Value) -> Vec<Shown> {
    fn collect(value: &Value, into: &mut Vec<Shown>) {
        match value {
            Value::Object(map) => {
                if let (Some(id), Some(kind)) = (map.get("record_id"), map.get("kind")) {
                    let (id, kind) = (id.as_str().expect("an id"), kind.as_str().expect("a kind"));
                    if id.starts_with(HELD_STREAM) {
                        into.push((id.to_owned(), kind.to_owned(), value["fields"].clone()));
                    }
                }
                map.values().for_each(|child| collect(child, into));
            }
            Value::Array(items) => items.iter().for_each(|child| collect(child, into)),
            _ => {}
        }
    }
    let mut shown = Vec::new();
    collect(body, &mut shown);
    shown.sort_by(|left, right| left.0.cmp(&right.0));
    shown.dedup();
    shown
}
