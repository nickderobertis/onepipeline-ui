//! A dispatch's judge conversation, served from the oneharness history record
//! each judge call wrote (plan `a0`).
//!
//! Every journey here writes a real run directory — the member's relayed turn
//! records, its settlement and the onejudge report the engine retains, and the
//! judge calls' history records written by oneharness's own `HistoryWriter` in
//! this host's shapes (a codex supervisor and verdict judge, a claude-code verdict
//! judge, each under the labels onejudge stamps) — and reads it back through the
//! compiled server on a real port, on the conversation route a reader opens.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use crate::fixture_run::{self, Produced, SettledMember};
use crate::harness_history::{self, JudgeCall, Recorded};
use crate::http;
use crate::serving::Serving;

/// When every record of these runs was made: one instant, so the journal's
/// order is each stream's own.
const AT: &str = "2026-08-07T12:01:00.000Z";

/// The node every member here ran at.
pub const NODE: &str = fixture_run::SHIP_NODE_ID;

/// One judge call a member made, before it is written.
#[derive(Clone)]
pub struct Call {
    /// `supervisor`, or `judge` for the verdict call — onejudge's `labels.role`.
    pub role: &'static str,
    /// The supervisor's 1-based turn, or the verdict judge's own count.
    pub turn: u32,
    /// `codex:primary` or `claude-code:alternate`.
    pub harness: &'static str,
    /// Whether the record carries onejudge's `labels.judge` key.
    pub labelled: bool,
    pub prompt: String,
    pub events: Vec<Value>,
    pub text: String,
}

/// One tool event as a traced harness records it: its identity, its bounds and
/// how it ended, on the call and on its result.
fn timed(mut event: Value, id: &str, status: &str) -> Value {
    event["tool_call_id"] = json!(id);
    event["started_at"] = json!("2026-08-07T12:00:41.000Z");
    event["finished_at"] = json!("2026-08-07T12:00:41.100Z");
    event["duration_ms"] = json!(100);
    event["status"] = json!(status);
    event
}

/// One item of words as a harness that measures them records it.
fn spoken(mut event: Value, from: &str, to: &str) -> Value {
    event["started_at"] = json!(format!("2026-08-07T12:00:{from}Z"));
    event["finished_at"] = json!(format!("2026-08-07T12:00:{to}Z"));
    event
}

impl Call {
    /// A codex supervisor ruling on worker turn `turn` with `ruling`'s JSON,
    /// having reasoned, run one shell call and said one thing first.
    pub fn supervisor(turn: u32, ruling: &str) -> Self {
        let id = format!("call_supervisor_{turn}");
        Self {
            role: "supervisor",
            turn,
            harness: "codex:primary",
            labelled: true,
            prompt: format!("The worker's turn {turn} ended. Judge it."),
            events: vec![
                json!({"kind": "reasoning", "output": format!("Checking turn {turn}'s commit."), "index": 0}),
                timed(
                    json!({"kind": "tool_call", "name": "command_execution",
                       "input": {"command": "/bin/bash -lc 'git log -1 --stat'"}, "index": 1}),
                    &id,
                    "completed",
                ),
                timed(
                    json!({"kind": "tool_result", "name": "command_execution",
                       "output": format!("commit {turn}abc tidy"), "index": 2}),
                    &id,
                    "completed",
                ),
                spoken(
                    json!({"kind": "message", "output": "The commit is there.", "index": 3}),
                    "42.000",
                    "43.500",
                ),
                spoken(
                    json!({"kind": "message", "output": ruling, "index": 4}),
                    "44.000",
                    "46.000",
                ),
            ],
            text: ruling.to_owned(),
        }
    }

    /// A codex verdict judge: it reasons, runs one shell call and rules.
    pub fn codex_verdict(ruling: &str) -> Self {
        Self {
            role: "judge",
            turn: 1,
            harness: "codex:primary",
            labelled: true,
            prompt: "You are a strict, careful evaluator.".to_owned(),
            events: vec![
                json!({"kind": "reasoning", "output": "Reading the whole history.", "index": 0}),
                timed(
                    json!({"kind": "tool_call", "name": "command_execution",
                       "input": {"command": "/bin/bash -lc 'git status --short'"}, "index": 1}),
                    "call_verdict_1",
                    "completed",
                ),
                timed(
                    json!({"kind": "tool_result", "name": "command_execution", "output": "", "index": 2}),
                    "call_verdict_1",
                    "completed",
                ),
                json!({"kind": "message", "output": ruling, "index": 3}),
            ],
            text: ruling.to_owned(),
        }
    }

    /// A claude-code verdict judge answering in Markdown, two messages among a
    /// described shell call, a reasoning step, and a call whose result failed.
    pub fn claude_verdict(text: &str) -> Self {
        Self {
            role: "judge",
            turn: 1,
            harness: "claude-code:alternate",
            labelled: true,
            prompt: "You are a strict, careful evaluator.".to_owned(),
            events: vec![
                json!({"kind": "message", "output": "Reading the diff first.", "index": 0}),
                timed(
                    json!({"kind": "tool_call", "name": "Bash",
                       "input": {"command": "git diff --stat", "description": "Show what changed"},
                       "index": 1}),
                    "toolu_verdict_1",
                    "completed",
                ),
                timed(
                    json!({"kind": "tool_result", "name": "Bash", "output": " 2 files changed",
                       "index": 2}),
                    "toolu_verdict_1",
                    "completed",
                ),
                json!({"kind": "reasoning", "output": "The change is the one asked for.", "index": 3}),
                timed(
                    json!({"kind": "tool_call", "name": "git_status", "input": {}, "index": 4}),
                    "toolu_verdict_2",
                    "failed",
                ),
                timed(
                    json!({"kind": "tool_result", "name": "git_status",
                       "output": "<tool_use_error>Error: No such tool available: git_status</tool_use_error>",
                       "index": 5}),
                    "toolu_verdict_2",
                    "failed",
                ),
                json!({"kind": "message", "output": text, "index": 6}),
            ],
            text: text.to_owned(),
        }
    }
}

/// One member of the run: its stream, how many worker turns it took, and the
/// judge calls that ruled on them.
pub struct Member {
    pub stream: String,
    pub worker_turns: u32,
    pub calls: Vec<Call>,
}

impl Member {
    pub fn session(&self) -> String {
        format!("{}.worker", self.stream)
    }

    pub fn judge_conversation(&self) -> String {
        format!("{}.judge", self.session())
    }
}

/// How the report names each judge call's history record.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Naming {
    /// `history_id` on its session row and `history_file` on its attribution.
    Report,
    /// Neither: the member's `oneharness-session` records are the join.
    Journal,
    /// No judge session row at all, each call named only by its attribution
    /// row's `history_file` and the history id of the candidate that ran it —
    /// what this host's onejudge writes for a judge that kept no native session.
    AttributionOnly,
    /// `history_id` on its session row and nothing naming its file, nor any
    /// engine record relaying it: the run's pointer file, where the engine
    /// names each call as it begins, is the one place it is said to be.
    Pointer,
    /// `history_id` and a `history_file` that does not hold the record — a
    /// store moved since — beside the engine's `oneharness-session` records,
    /// which do.
    StaleFile,
}

/// The session names each call's history record is written under, by role.
fn history_name(member: &Member, call: &Call) -> String {
    let side = if call.role == "supervisor" {
        "user"
    } else {
        "judge"
    };
    format!("{}-worker-{side}", member.stream)
}

/// Append one relayed record on `stream`, carrying `artifacts`.
fn append(dir: &Path, stream: &str, kind: &str, labels: Value, payload: Value, artifacts: Value) {
    let journal = dir.join("events.jsonl");
    let existing = fs::read_to_string(&journal).unwrap_or_default();
    let seq = existing
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["stream"] == stream)
        .count();
    let line = json!({
        "v": 1, "ts": AT, "stream": stream, "seq": seq, "source": "agentgraph",
        "kind": kind, "labels": labels, "payload": payload, "artifacts": artifacts,
    });
    fs::write(&journal, format!("{existing}{line}\n")).expect("append to the journal");
}

fn labels(dir: &Path, member: &Member, session: bool) -> Value {
    let mut labels = json!({
        "run_id": dir.file_name().and_then(|run| run.to_str()),
        "node": NODE,
        "member": "worker",
        "persona": "worker",
    });
    if session {
        labels["session"] = json!(member.session());
    }
    labels
}

/// The labels onejudge stamps on a judge call, less `judge` where the call is
/// recorded without it.
fn call_labels(member: &Member, call: &Call) -> Vec<(String, String)> {
    let mut stamped = vec![
        ("agent_role".to_owned(), "judge".to_owned()),
        ("onepipeline.node".to_owned(), NODE.to_owned()),
        ("role".to_owned(), call.role.to_owned()),
        ("session".to_owned(), member.session()),
        ("turn".to_owned(), call.turn.to_string()),
    ];
    if call.labelled {
        stamped.push(("judge".to_owned(), "oneharness".to_owned()));
    }
    stamped
}

/// Write one judge call's history record, finished, into `store`.
pub fn write_call(store: &Path, member: &Member, call: &Call, pointer: Option<&Path>) -> Recorded {
    let stamped = call_labels(member, call);
    let borrowed: Vec<(&str, &str)> = stamped
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    harness_history::record_judged(
        store,
        &JudgeCall {
            project: &store.join("worktree"),
            name: &history_name(member, call),
            harness: call.harness,
            labels: &borrowed,
            pointer_file: pointer,
            prompt: &call.prompt,
            events: &call.events,
        },
        &call.text,
    )
}

/// The worker's relayed turn records: each turn opened, answered and closed.
pub fn relay_worker(dir: &Path, member: &Member) {
    append(
        dir,
        &member.stream,
        "member-started",
        labels(dir, member, false),
        json!({}),
        json!([]),
    );
    for turn in 1..=member.worker_turns {
        let session = labels(dir, member, true);
        append(
            dir,
            &member.stream,
            "turn-started",
            session.clone(),
            json!({"turn": turn, "role": "assistant", "text": format!("Do part {turn}.")}),
            json!([]),
        );
        append(
            dir,
            &member.stream,
            "turn-message",
            session.clone(),
            json!({"turn": turn, "role": "assistant", "text": format!("Part {turn} is done.")}),
            json!([]),
        );
        append(
            dir,
            &member.stream,
            "turn-completed",
            session,
            json!({"turn": turn, "role": "assistant"}),
            json!([]),
        );
    }
}

/// The engine's `oneharness-session` record beside one supervisor call.
fn relay_judge_session(dir: &Path, member: &Member, call: &Call, recorded: &Recorded) {
    append(
        dir,
        &member.stream,
        "oneharness-session",
        labels(dir, member, false),
        json!({
            "role": "judge", "turn": call.turn, "identity": call.harness,
            "history_id": recorded.history_id,
            "history_dir": recorded.dir,
            "history_project": recorded.project,
            "history_session": recorded.session,
        }),
        json!([{"id": recorded.history_id, "kind": "oneharness_session", "bytes": recorded.bytes()}]),
    );
}

/// The criteria every verdict here is scored against, with each one's reason.
pub const CRITERIA: [(&str, bool, &str); 2] = [
    ("every change is committed", true, "the tree is clean"),
    (
        "the tests cover the change",
        false,
        "no journey drives the new route",
    ),
];
/// Why the supervisor said the work was complete.
pub const COMPLETION: &str = "every part is done and committed";

/// The report the member's settlement stores: its turns, the judge's session
/// rows and attribution (naming each record as `naming` says), and the
/// processes that tell a supervisor's call from the verdict judge's.
fn report(member: &Member, recorded: &[(Call, Option<Recorded>)], naming: Naming) -> String {
    let usage = json!({"input_tokens": 51_204, "output_tokens": 311, "cache_read_tokens": 20_480});
    let mut sessions: Vec<Value> = (1..=member.worker_turns)
        .map(|turn| {
            json!({"session_id": format!("worker-{turn}"), "role": "agent", "turn_index": turn,
                           "started_at": AT, "finished_at": AT})
        })
        .collect();
    let mut attribution = Vec::new();
    let mut processes =
        vec![json!({"role": "agent", "op": "respond", "program": "claude", "pid": 1})];
    for (place, (call, written)) in recorded.iter().enumerate() {
        let index = u32::try_from(place).expect("a few calls") + 1;
        let history = written.as_ref().filter(|_| naming != Naming::Journal);
        let mut row = json!({"session_id": format!("judge-{place}"), "role": "judge",
            "turn_index": if call.role == "supervisor" { call.turn } else { index },
            "started_at": AT, "finished_at": AT});
        if let Some(history) = history {
            row["history_id"] = json!(history.history_id);
        }
        let mut candidate = json!({
            "harness": call.harness.split(':').next(), "harness_id": call.harness,
            "variant": call.harness.split(':').nth(1), "model": "a-judge-model", "status": "ok",
            "available": true, "ran": true, "exit_code": 0, "duration_ms": 20_000, "usage": usage,
        });
        let mut attributed = json!({"role": "judge", "turn_index": row["turn_index"],
            "ran": call.harness, "candidates": []});
        if let Some(history) = history {
            candidate["history_id"] = json!(history.history_id);
            match naming {
                Naming::Pointer => {}
                Naming::StaleFile => {
                    let moved = history.dir.join("moved").join(&history.project);
                    attributed["history_file"] =
                        json!(moved.join(format!("{}.jsonl", history.session)));
                }
                _ => attributed["history_file"] = json!(history.path),
            }
        }
        attributed["candidates"] = json!([candidate]);
        if naming != Naming::AttributionOnly {
            sessions.push(row);
        }
        attribution.push(attributed);
        processes.push(json!({"role": "judge",
            "op": if call.role == "supervisor" { "supervisor" } else { "judge" },
            "program": call.harness.split(':').next(), "pid": 10 + place}));
    }
    let messages: Vec<Value> = (1..=member.worker_turns)
        .flat_map(|turn| {
            [
                json!({"role": "user", "content": format!("Do part {turn}.")}),
                json!({"role": "assistant", "content": format!("Part {turn} is done.")}),
            ]
        })
        .collect();
    let verdicts: Vec<Value> = CRITERIA
        .iter()
        .map(|(criterion, value, reason)| {
            json!({"criterion": criterion, "kind": "boolean",
            "verdict": {"value": value, "reason": reason}})
        })
        .collect();
    format!(
        "{}\n",
        json!({
            "schema_version": 14,
            "transcript": {"messages": messages},
            "verdicts": verdicts,
            "completion_reason": COMPLETION,
            "telemetry": {"wall_ms": 60_000, "agent": {}, "judge": {}, "orchestration_ms": 100,
                "sessions": sessions, "attribution": attribution},
            "processes": processes,
            "control": null,
            "supervisor_control": null,
        })
    )
}

/// Write `member` into the run at `dir`, settled: its worker turns, each judge
/// call's history record in `store` and its `oneharness-session` record, and the
/// settlement with its report. Returns each call beside the record it wrote.
pub fn settle(
    dir: &Path,
    store: &Path,
    member: &Member,
    naming: Naming,
) -> Vec<(Call, Option<Recorded>)> {
    relay_worker(dir, member);
    let pointer = dir.join("oneharness-sessions.jsonl");
    let recorded: Vec<(Call, Option<Recorded>)> = member
        .calls
        .iter()
        .map(|call| {
            let pointed = (naming == Naming::Pointer).then_some(pointer.as_path());
            let written = write_call(store, member, call, pointed);
            if call.role == "supervisor" && naming != Naming::Pointer {
                relay_judge_session(dir, member, call, &written);
            }
            (call.clone(), Some(written))
        })
        .collect();
    let report = report(member, &recorded, naming);
    fixture_run::settle_member(
        dir,
        &SettledMember {
            stream: &member.stream,
            node: NODE,
            member: "worker",
            at: AT,
            artifact: &format!("report-{}", member.stream),
            report: &report,
        },
        Produced::Report,
    );
    recorded
}

/// A run with no members of its own beyond the live fixture's.
pub fn run_dir(root: &Path) -> PathBuf {
    fixture_run::write_live(root, fixture_run::RUN_ID)
}

pub fn conversation(serving_address: std::net::SocketAddr, id: &str) -> Value {
    let response = http::get(
        serving_address,
        &format!("/api/v2/runs/{}/conversations/{id}", fixture_run::RUN_ID),
    );
    assert_eq!(response.status, 200, "{id}: {}", response.body);
    response.json()["conversation"].clone()
}

fn turns(conversation: &Value) -> Vec<Value> {
    conversation["turns"].as_array().expect("turns").clone()
}

/// What a call's history record holds as the turn's tool calls: every tool
/// event, in order, with its identity and status where it carries one — and, on the
/// call alone, when the record says it ran.
fn recorded_tools(call: &Call) -> Vec<Value> {
    call.events
        .iter()
        .filter(|event| event["kind"] != "message" && event["kind"] != "reasoning")
        .map(|event| {
            let mut tool = json!({
                "index": event["index"], "kind": event["kind"], "name": event["name"],
                "input": event.get("input").cloned().unwrap_or(Value::Null),
                "output": event.get("output").cloned().unwrap_or(Value::Null),
            });
            if let Some(id) = event.get("tool_call_id") {
                tool["toolCallId"] = id.clone();
            }
            if let Some(status) = event.get("status") {
                tool["status"] = status.clone();
            }
            if event["kind"] == "tool_call" {
                tool["startedAt"] = event["started_at"].clone();
                tool["finishedAt"] = event["finished_at"].clone();
                tool["durationMs"] = event["duration_ms"].clone();
                tool["timingSource"] = json!("history");
            }
            tool
        })
        .collect()
}

/// The words of a call's history record that are not its closing message.
fn recorded_words(call: &Call) -> Vec<(String, String)> {
    call.events
        .iter()
        .filter(|event| {
            (event["kind"] == "message" || event["kind"] == "reasoning")
                && event["output"] != json!(call.text)
        })
        .map(|event| {
            (
                event["kind"].as_str().expect("kind").to_owned(),
                event["output"].as_str().expect("words").to_owned(),
            )
        })
        .collect()
}

/// A served turn's tools, with the fields this suite holds to the record.
fn served_tools(turn: &Value) -> Vec<Value> {
    turn["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .map(|tool| {
            let mut kept = json!({
                "index": tool["index"], "kind": tool["kind"], "name": tool["name"],
                "input": tool["input"], "output": tool["output"],
            });
            for optional in [
                "toolCallId",
                "status",
                "startedAt",
                "finishedAt",
                "durationMs",
                "timingSource",
            ] {
                if let Some(value) = tool.get(optional) {
                    kept[optional] = value.clone();
                }
            }
            kept
        })
        .collect()
}

fn served_words(turn: &Value) -> Vec<(String, String)> {
    turn["agentEvents"]
        .as_array()
        .map(|events| {
            events
                .iter()
                .map(|event| {
                    (
                        event["kind"].as_str().expect("kind").to_owned(),
                        event["text"].as_str().expect("text").to_owned(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

/// When a served turn says each of its words, and then its reply, were said.
fn served_word_times(turn: &Value) -> Vec<Value> {
    turn["agentEvents"]
        .as_array()
        .expect("words")
        .iter()
        .map(|event| json!([event["startedAt"], event["finishedAt"]]))
        .chain([turn["repliedAt"].clone()])
        .collect()
}

/// Holds one served judge turn to the call whose history record it was read from.
fn assert_read_from(turn: &Value, call: &Call) {
    assert_eq!(turn["user"], json!(call.prompt), "{turn}");
    assert_eq!(turn["assistant"], json!(call.text), "{turn}");
    assert_eq!(served_tools(turn), recorded_tools(call), "{turn}");
    assert_eq!(served_words(turn), recorded_words(call), "{turn}");
    assert!(
        served_words(turn)
            .iter()
            .any(|(kind, _)| kind == "reasoning"),
        "the record's reasoning is served: {turn}"
    );
}

/// The ids of the worker turns the worker conversation serves.
fn worker_turn_ids(serving: &Serving, member: &Member) -> Vec<String> {
    turns(&conversation(serving.address, &member.session()))
        .iter()
        .map(|turn| turn["id"].as_str().expect("id").to_owned())
        .collect()
}

const NOT_DONE: &str = r#"{"completion":false,"message":"Commit part two as well."}"#;
const DONE: &str = r#"{"completion":true,"reason":"Both parts are committed."}"#;
const MET: &str = r#"{"value":true,"reason":"The tree is clean."}"#;
const MARKDOWN: &str = "**Verdict: met.** The change is the one asked for.";

/// A supervisor and a verdict judge run by codex over one member, and a
/// claude-code verdict judge over another: every judge turn is its history
/// record's prompt, text, tool calls and reasoning; each names its kind from
/// `labels.role` and the worker turn it ruled on; each worker turn lists exactly
/// the judge turns that name it; and the conclusion says every verdict as text.
#[test]
fn each_judge_turn_is_served_from_its_history_record_and_tied_to_its_worker_turn() {
    let host = tempfile::tempdir().expect("the host's directories");
    let store = host.path().join("history");
    let codex = Member {
        stream: "node-scope-1795000000001-5001".to_owned(),
        worker_turns: 2,
        calls: vec![
            Call::supervisor(1, NOT_DONE),
            Call::supervisor(2, DONE),
            Call::codex_verdict(MET),
        ],
    };
    let claude = Member {
        stream: "node-scope-1795000000002-5002".to_owned(),
        worker_turns: 1,
        calls: vec![Call::claude_verdict(MARKDOWN)],
    };
    let serving = Serving::start(|root| {
        let dir = run_dir(root);
        settle(&dir, &store, &codex, Naming::Report);
        settle(&dir, &store, &claude, Naming::Report);
    });

    let workers = worker_turn_ids(&serving, &codex);
    assert_eq!(workers.len(), 2, "{workers:?}");
    let judge = conversation(serving.address, &codex.judge_conversation());
    let served = turns(&judge);
    assert_eq!(
        served.len(),
        4,
        "two rulings, the verdict and the conclusion: {judge}"
    );
    for (turn, call) in served.iter().zip(&codex.calls) {
        assert_read_from(turn, call);
    }
    // The reasoning was measured by nothing; what was said is served as measured.
    assert_eq!(
        served_word_times(&served[0]),
        [
            json!([null, null]),
            json!(["2026-08-07T12:00:42.000Z", "2026-08-07T12:00:43.500Z"]),
            json!("2026-08-07T12:00:46.000Z"),
        ],
        "{}",
        served[0]
    );
    let kinds: Vec<&Value> = served.iter().map(|turn| &turn["judge"]["kind"]).collect();
    assert_eq!(
        kinds,
        [
            &json!("supervisor"),
            &json!("supervisor"),
            &json!("verdict"),
            &json!("conclusion")
        ]
    );
    // Supervisor turn N rules on worker turn N; the verdict and the conclusion on
    // the last — each a turn the worker conversation serves.
    let ruled: Vec<&Value> = served
        .iter()
        .map(|turn| &turn["judge"]["rules_on"]["turn"])
        .collect();
    assert_eq!(
        ruled,
        [
            &json!(workers[0]),
            &json!(workers[1]),
            &json!(workers[1]),
            &json!(workers[1])
        ]
    );
    for turn in &served {
        assert_eq!(
            turn["judge"]["rules_on"]["conversation"],
            json!(codex.session()),
            "{turn}"
        );
    }

    // The conclusion says each verdict and the completion reason in words.
    let closing = served[3]["assistant"]
        .as_str()
        .expect("the conclusion's text");
    for (criterion, value, reason) in CRITERIA {
        assert!(closing.contains(criterion), "{closing}");
        assert!(closing.contains(reason), "{closing}");
        assert!(
            closing.contains(if value { "met" } else { "not met" }),
            "{closing}"
        );
    }
    assert!(closing.contains(COMPLETION), "{closing}");

    // Each worker turn lists exactly the judge turns naming it, in order.
    let worker = turns(&conversation(serving.address, &codex.session()));
    let judged_by = |turn: &Value| -> Vec<(String, String)> {
        turn["judged_by"]
            .as_array()
            .map(|rulings| {
                rulings
                    .iter()
                    .map(|ruling| {
                        assert_eq!(ruling["conversation"], json!(codex.judge_conversation()));
                        (
                            ruling["turn"].as_str().expect("turn").to_owned(),
                            ruling["kind"].as_str().expect("kind").to_owned(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let id = |place: usize| served[place]["id"].as_str().expect("id").to_owned();
    assert_eq!(judged_by(&worker[0]), [(id(0), "supervisor".to_owned())]);
    assert_eq!(
        judged_by(&worker[1]),
        [
            (id(1), "supervisor".to_owned()),
            (id(2), "verdict".to_owned()),
            (id(3), "conclusion".to_owned()),
        ]
    );

    // A claude-code verdict judge: its Markdown as recorded, its described call,
    // and the call whose result failed, served with its status.
    let verdict = turns(&conversation(serving.address, &claude.judge_conversation()));
    assert_read_from(&verdict[0], &claude.calls[0]);
    assert_eq!(verdict[0]["judge"]["kind"], json!("verdict"));
    assert_eq!(verdict[0]["harness"], json!("claude-code:alternate"));
    let failed: Vec<&Value> = verdict[0]["tools"]
        .as_array()
        .expect("tools")
        .iter()
        .filter(|tool| tool["status"] == "failed")
        .collect();
    assert_eq!(
        failed.len(),
        2,
        "the failed call and its result: {verdict:?}"
    );
}

/// A supervisor's record that carries no `labels.judge` key, whose `labels.role`
/// reads `judge`, is told from the verdict judge by the report's `processes[]`.
#[test]
fn a_record_without_a_judge_label_takes_its_kind_from_the_reports_processes() {
    let host = tempfile::tempdir().expect("the host's directories");
    let store = host.path().join("history");
    let mut unlabelled = Call::supervisor(1, DONE);
    unlabelled.role = "judge";
    unlabelled.labelled = false;
    let member = Member {
        stream: "node-scope-1795000000003-5003".to_owned(),
        worker_turns: 1,
        calls: vec![unlabelled, Call::codex_verdict(MET)],
    };
    let serving = Serving::start(|root| {
        let dir = run_dir(root);
        // The processes name the first call `supervisor` and the second `judge`.
        let mut written = member.calls.clone();
        written[0].role = "supervisor";
        let shown = Member {
            stream: member.stream.clone(),
            worker_turns: 1,
            calls: written,
        };
        relay_worker(&dir, &shown);
        let recorded: Vec<(Call, Option<Recorded>)> = member
            .calls
            .iter()
            .map(|call| (call.clone(), Some(write_call(&store, &member, call, None))))
            .collect();
        let processes_named: Vec<(Call, Option<Recorded>)> = recorded
            .iter()
            .zip(&shown.calls)
            .map(|((_, written), named)| (named.clone(), written.clone()))
            .collect();
        fixture_run::settle_member(
            &dir,
            &SettledMember {
                stream: &member.stream,
                node: NODE,
                member: "worker",
                at: AT,
                artifact: &format!("report-{}", member.stream),
                report: &report(&shown, &processes_named, Naming::Report),
            },
            Produced::Report,
        );
    });
    let served = turns(&conversation(serving.address, &member.judge_conversation()));
    assert_eq!(
        served[0]["judge"]["kind"],
        json!("supervisor"),
        "{:?}",
        served[0]
    );
    assert_eq!(
        served[1]["judge"]["kind"],
        json!("verdict"),
        "{:?}",
        served[1]
    );
    assert_eq!(served[0]["assistant"], json!(DONE));
}

/// A report whose judge rows name no history record is joined to the member's
/// `oneharness-session` records by stream and turn.
#[test]
fn a_report_naming_no_history_is_joined_through_the_oneharness_session_records() {
    let host = tempfile::tempdir().expect("the host's directories");
    let store = host.path().join("history");
    let member = Member {
        stream: "node-scope-1795000000004-5004".to_owned(),
        worker_turns: 2,
        calls: vec![Call::supervisor(1, NOT_DONE), Call::supervisor(2, DONE)],
    };
    let serving = Serving::start(|root| {
        settle(&run_dir(root), &store, &member, Naming::Journal);
    });
    let served = turns(&conversation(serving.address, &member.judge_conversation()));
    assert_read_from(&served[0], &member.calls[0]);
    assert_read_from(&served[1], &member.calls[1]);
}

/// Two judge sessions at one turn — a quota fallback — are two turns, in record
/// order, ruling on the same worker turn.
#[test]
fn two_judge_sessions_at_one_turn_are_both_served_on_the_same_worker_turn() {
    let host = tempfile::tempdir().expect("the host's directories");
    let store = host.path().join("history");
    let mut fallback = Call::supervisor(1, DONE);
    fallback.harness = "claude-code:alternate";
    fallback.prompt = "The worker's turn 1 ended. Judge it, again.".to_owned();
    let member = Member {
        stream: "node-scope-1795000000005-5005".to_owned(),
        worker_turns: 1,
        calls: vec![Call::supervisor(1, NOT_DONE), fallback],
    };
    let serving = Serving::start(|root| {
        settle(&run_dir(root), &store, &member, Naming::Report);
    });
    let workers = worker_turn_ids(&serving, &member);
    let served = turns(&conversation(serving.address, &member.judge_conversation()));
    assert_read_from(&served[0], &member.calls[0]);
    assert_read_from(&served[1], &member.calls[1]);
    for turn in &served[..2] {
        assert_eq!(
            turn["judge"]["rules_on"]["turn"],
            json!(workers[0]),
            "{turn}"
        );
    }
}

/// A judge row whose history file is gone is served bounded: its usage from the
/// report, and a note in place of its text.
#[test]
fn a_judge_turn_whose_history_file_is_missing_is_served_bounded_with_a_note() {
    let host = tempfile::tempdir().expect("the host's directories");
    let store = host.path().join("history");
    let member = Member {
        stream: "node-scope-1795000000006-5006".to_owned(),
        worker_turns: 1,
        calls: vec![Call::supervisor(1, DONE)],
    };
    let serving = Serving::start(|root| {
        let recorded = settle(&run_dir(root), &store, &member, Naming::Report);
        let path = &recorded[0].1.as_ref().expect("written").path;
        fs::remove_file(path).expect("the history store lost the file");
    });
    let served = turns(&conversation(serving.address, &member.judge_conversation()));
    let turn = &served[0];
    assert_eq!(turn["judge"]["kind"], json!("supervisor"), "{turn}");
    assert_eq!(turn["usage"]["inputTokens"], json!(51_204), "{turn}");
    assert!(
        turn["assistant"]
            .as_str()
            .is_some_and(|note| note.starts_with("transcript unavailable")),
        "{turn}"
    );
    assert_eq!(turn["tools"], json!([]), "{turn}");
}

/// While a member has not settled, its judge conversation is read off the run's
/// pointer file, where the engine names each call as it begins: a finished
/// supervisor's ruling, and a verdict judge still writing its record, served
/// with what it has written so far — and, read again, with what it wrote since.
#[test]
fn a_judge_still_running_is_served_as_far_as_its_record_is_written() {
    let host = tempfile::tempdir().expect("the host's directories");
    let store = host.path().join("history");
    let member = Member {
        stream: "node-scope-1795000000007-5007".to_owned(),
        worker_turns: 1,
        calls: vec![Call::supervisor(1, DONE)],
    };
    let verdict = Call::codex_verdict(MET);
    let mut judging = None;
    let serving = Serving::start(|root| {
        let dir = run_dir(root);
        let pointer = dir.join("oneharness-sessions.jsonl");
        relay_worker(&dir, &member);
        write_call(&store, &member, &member.calls[0], Some(&pointer));
        let stamped = call_labels(&member, &verdict);
        let borrowed: Vec<(&str, &str)> = stamped
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .collect();
        judging = Some(harness_history::begin_judging(
            &store,
            &JudgeCall {
                project: &store.join("worktree"),
                name: &history_name(&member, &verdict),
                harness: verdict.harness,
                labels: &borrowed,
                pointer_file: Some(&pointer),
                prompt: &verdict.prompt,
                events: &verdict.events[..1],
            },
        ));
    });
    let judging = judging.expect("the verdict judge began");
    let served = turns(&conversation(serving.address, &member.judge_conversation()));
    assert_eq!(
        served.len(),
        2,
        "the ruling and the running verdict: {served:?}"
    );
    assert_read_from(&served[0], &member.calls[0]);
    assert_eq!(served[1]["judge"]["kind"], json!("verdict"));
    assert_eq!(served[1]["status"], json!("running"));
    assert_eq!(served[1]["assistant"], json!(null));
    assert_eq!(
        served_words(&served[1]),
        [(
            "reasoning".to_owned(),
            "Reading the whole history.".to_owned()
        )]
    );

    // The judge writes its call; the next read serves it.
    judging.append(&verdict.events[1]);
    let again = turns(&conversation(serving.address, &member.judge_conversation()));
    assert_eq!(
        again[1]["tools"][0]["name"],
        json!("command_execution"),
        "{:?}",
        again[1]
    );
    assert_eq!(again[1]["status"], json!("running"));
}

/// A report that names no judge session row, only each judge call's attribution
/// row with the history file and id of the candidate that ran it, is served the
/// same judge conversation, its turns' times their history records' own.
#[test]
fn a_report_attributing_its_judge_calls_alone_is_served_from_their_history() {
    let host = tempfile::tempdir().expect("the host's directories");
    let store = host.path().join("history");
    let member = Member {
        stream: "node-scope-1795000000008-5008".to_owned(),
        worker_turns: 1,
        calls: vec![Call::supervisor(1, DONE), Call::claude_verdict(MARKDOWN)],
    };
    let serving = Serving::start(|root| {
        settle(&run_dir(root), &store, &member, Naming::AttributionOnly);
    });
    let workers = worker_turn_ids(&serving, &member);
    let served = turns(&conversation(serving.address, &member.judge_conversation()));
    assert_eq!(
        served.len(),
        3,
        "the ruling, the verdict and the conclusion: {served:?}"
    );
    assert_read_from(&served[0], &member.calls[0]);
    assert_read_from(&served[1], &member.calls[1]);
    assert_eq!(served[0]["judge"]["kind"], json!("supervisor"));
    assert_eq!(served[1]["judge"]["kind"], json!("verdict"));
    for turn in &served {
        assert_eq!(
            turn["judge"]["rules_on"]["turn"],
            json!(workers[0]),
            "{turn}"
        );
    }
    assert_eq!(served[0]["startedAt"], json!("2026-08-07T12:00:40.000Z"));
    assert_eq!(served[0]["timestamp"], json!("2026-08-07T12:00:44.200Z"));
}

/// A settled member whose report names each judge call's history id but not its
/// file, and no engine record relaying it, is served from the run's pointer
/// file, where the engine named each call as it began.
#[test]
fn a_settled_judge_named_only_on_the_runs_pointer_file_is_served_from_its_history() {
    let host = tempfile::tempdir().expect("the host's directories");
    let store = host.path().join("history");
    let member = Member {
        stream: "node-scope-1795000000009-5009".to_owned(),
        worker_turns: 1,
        calls: vec![Call::supervisor(1, DONE), Call::codex_verdict(MET)],
    };
    let serving = Serving::start(|root| {
        settle(&run_dir(root), &store, &member, Naming::Pointer);
    });
    let served = turns(&conversation(serving.address, &member.judge_conversation()));
    assert_read_from(&served[0], &member.calls[0]);
    assert_read_from(&served[1], &member.calls[1]);
    assert_eq!(served[1]["judge"]["kind"], json!("verdict"));
}

/// A report whose `history_file` no longer holds the record is not the last
/// word: the engine's own record of the call, which names where it is, serves
/// it.
#[test]
fn a_judge_whose_reported_file_holds_no_record_is_served_from_the_engines_record_of_it() {
    let host = tempfile::tempdir().expect("the host's directories");
    let store = host.path().join("history");
    let member = Member {
        stream: "node-scope-1795000000010-5010".to_owned(),
        worker_turns: 2,
        calls: vec![Call::supervisor(1, NOT_DONE), Call::supervisor(2, DONE)],
    };
    let serving = Serving::start(|root| {
        settle(&run_dir(root), &store, &member, Naming::StaleFile);
    });
    let served = turns(&conversation(serving.address, &member.judge_conversation()));
    assert_read_from(&served[0], &member.calls[0]);
    assert_read_from(&served[1], &member.calls[1]);
}

/// A member still at work whose run's pointer file names none of its judge calls
/// is served its judge conversation from its own `oneharness-session` records:
/// each relayed call one turn, read from its history record and tied to the
/// worker turn it ruled on, and each worker turn naming the ruling on it.
#[test]
fn a_running_judge_named_only_on_its_members_records_is_served_from_its_history() {
    let host = tempfile::tempdir().expect("the host's directories");
    let store = host.path().join("history");
    let member = Member {
        stream: "node-scope-1795000000012-5012".to_owned(),
        worker_turns: 2,
        calls: vec![Call::supervisor(1, NOT_DONE), Call::supervisor(2, DONE)],
    };
    let serving = Serving::start(|root| {
        let dir = run_dir(root);
        relay_worker(&dir, &member);
        for call in &member.calls {
            let written = write_call(&store, &member, call, None);
            relay_judge_session(&dir, &member, call, &written);
        }
    });
    let workers = worker_turn_ids(&serving, &member);
    let served = turns(&conversation(serving.address, &member.judge_conversation()));
    assert_eq!(served.len(), 2, "one turn per relayed call: {served:?}");
    for (at, turn) in served.iter().enumerate() {
        assert_read_from(turn, &member.calls[at]);
        assert_eq!(turn["judge"]["kind"], json!("supervisor"), "{turn}");
        assert_eq!(
            turn["judge"]["rules_on"]["turn"],
            json!(workers[at]),
            "{turn}"
        );
    }
    let worker = turns(&conversation(serving.address, &member.session()));
    for (at, turn) in worker.iter().enumerate() {
        assert_eq!(
            turn["judged_by"],
            json!([{
                "conversation": member.judge_conversation(),
                "turn": format!("{}.{at}", member.judge_conversation()),
                "kind": "supervisor",
            }]),
            "{turn}"
        );
    }
}
