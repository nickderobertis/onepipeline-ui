//! When a worker's turns and calls ran, and that a settled turn serves every call any
//! record of the run holds: the joins between the report, the oneharness history and
//! the journal that `docs/contract.md` (schema 37) states. History files are written
//! by oneharness's own `HistoryWriter` and read by the compiled server on a real port;
//! the browser's half is `apps/dag-ui-e2e/dag-ui-turn-times.spec.ts`.

use std::fs;
use std::io::Write;
use std::path::Path;

use serde_json::{json, Value};

use crate::fixture_run;
use crate::harness_history::{self, JudgeCall, Recorded};
use crate::http;
use crate::serving::Serving;

const STREAM: &str = "node-scope-1796000000001-4801";
const SESSION: &str = "node-scope-1796000000001-4801.worker";
const PROMPT: &str = "Chart the comets.";
const REPLY: &str = "The comets are charted.";

/// `second` seconds into the turn every journey here reads.
fn at(second: u32) -> String {
    format!("2026-08-07T12:04:{second:02}.000Z")
}

/// One record of the worker's session, written at `ts`.
fn relay(dir: &Path, ts: &str, kind: &str, payload: Value) {
    let journal = dir.join("events.jsonl");
    let seq = fs::read_to_string(&journal)
        .expect("the run's journal")
        .lines()
        .count();
    let line = json!({
        "v": 1, "ts": ts, "stream": STREAM, "seq": seq, "source": "agentgraph", "kind": kind,
        "labels": {
            "run_id": fixture_run::RUN_ID,
            "node": fixture_run::SHIP_NODE_ID,
            "member": "worker",
            "persona": "worker",
            "session": SESSION,
        },
        "payload": payload, "artifacts": [],
    });
    let mut file = fs::OpenOptions::new()
        .append(true)
        .open(journal)
        .expect("open the journal");
    writeln!(file, "{line}").expect("append the record");
}

/// The invocation `harness` recorded, having streamed `events`.
fn recorded(store: &Path, harness: &str, events: &[Value]) -> Recorded {
    harness_history::record_judged(
        store,
        &JudgeCall {
            project: &store.join("project"),
            name: "comet worker",
            harness,
            labels: &[],
            pointer_file: None,
            prompt: PROMPT,
            events,
        },
        REPLY,
    )
}

fn transcript(recorded: &Recorded) -> Value {
    json!({
        "history_dir": recorded.dir,
        "history_project": recorded.project,
        "history_session": recorded.session,
        "history_id": recorded.history_id,
    })
}

fn opened(dir: &Path, named: Option<&Recorded>) {
    let mut payload = json!({ "turn": 1, "role": "assistant", "started_at": at(0) });
    match named {
        Some(recorded) => payload["transcript"] = transcript(recorded),
        None => payload["instruction"] = json!(PROMPT),
    }
    relay(dir, &at(0), "turn-started", payload);
}

/// The member settling with a readable report holding `events` for its one turn.
fn settled(dir: &Path, events: &[Value]) {
    let report = json!({
        "schema_version": onejudge::SCHEMA_VERSION,
        "transcript": { "messages": [
            { "role": "user", "content": PROMPT },
            { "role": "assistant", "content": REPLY, "events": events },
        ]},
        "verdicts": [],
        "completion_reason": "the comets are charted",
        "processes": [],
    })
    .to_string();
    fixture_run::settle_member(
        dir,
        &fixture_run::SettledMember {
            stream: STREAM,
            node: fixture_run::SHIP_NODE_ID,
            member: "worker",
            at: "2026-08-07T12:05:00.000Z",
            artifact: "report-node-scope-1796000000001-4801",
            report: &report,
        },
        fixture_run::Produced::Report,
    );
}

/// The conversation's one turn, and the conversation itself.
fn turn(serving: &Serving) -> (Value, Value) {
    let response = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{SESSION}",
            fixture_run::RUN_ID
        ),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    let conversation = response.json()["conversation"].clone();
    let turns = conversation["turns"].as_array().expect("the turns");
    assert_eq!(turns.len(), 1, "{conversation}");
    (turns[0].clone(), conversation)
}

/// Each entry's name, id, source and times, in the order served.
fn times(turn: &Value) -> Vec<Value> {
    turn["tools"]
        .as_array()
        .expect("the turn's tools")
        .iter()
        .map(|tool| {
            json!([
                tool["name"],
                tool["toolCallId"],
                tool["timingSource"],
                tool["startedAt"],
                tool["finishedAt"],
                tool["durationMs"],
            ])
        })
        .collect()
}

/// A Codex turn whose report kept one of its four calls, and named that one by no id.
///
/// Every call its history recorded is served once: the reported one joined by its
/// event index, with the id the report lacks. The history's own measurement times a
/// call where there is one; the journal's one finished record is a call's end, with
/// the length history measured where it measured that alone; and a call neither
/// places is served saying so.
#[test]
fn a_settled_codex_turn_serves_every_call_its_history_holds_once_and_says_what_timed_it() {
    let store = tempfile::tempdir().expect("the history store");
    let call = |index: u64, id: &str| {
        json!({ "kind": "tool_call", "name": id, "input": { "comet": id }, "output": "charted",
                "index": index, "tool_call_id": id })
    };
    let mut measured = call(0, "measured");
    measured["started_at"] = json!(at(3));
    measured["finished_at"] = json!(at(11));
    measured["duration_ms"] = json!(8_000);
    let mut length = call(1, "length");
    length["duration_ms"] = json!(6_000);
    let history = [measured, length, call(2, "ended"), call(3, "nowhere")];
    let codex = recorded(store.path(), "codex:primary", &history);
    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        opened(&dir, Some(&codex));
        for (second, index, id) in [(14, 0, "measured"), (20, 1, "length"), (31, 2, "ended")] {
            let mut location = transcript(&codex);
            location["index"] = json!(index);
            location["tool_call_id"] = json!(id);
            relay(
                &dir,
                &at(second),
                "turn-activity",
                json!({ "transcript": location, "kind": "tool_call", "name": id,
                        "status": "completed", "tool_call_id": id, "index": index }),
            );
        }
        settled(
            &dir,
            &[
                json!({ "kind": "tool_call", "name": "measured", "input": { "comet": "measured" },
                      "output": "charted", "index": 0 }),
            ],
        );
    });
    let (turn, conversation) = turn(&serving);
    assert_eq!(
        times(&turn),
        [
            json!(["measured", "measured", "history", at(3), at(11), 8_000]),
            json!(["length", "length", "journal", null, at(20), 6_000]),
            json!(["ended", "ended", "journal", null, at(31), null]),
            json!(["nowhere", "nowhere", "none", null, null, null]),
        ],
        "{turn}"
    );
    assert_eq!(turn["tools"][3]["input"], json!({ "comet": "nowhere" }));
    assert_eq!(turn["harness"], "codex:primary");
    assert_eq!(conversation["harnesses"], json!(["codex"]));
}

/// A Claude Code turn whose history file is gone: the calls the journal relayed are
/// served beside the one the report kept, each once, timed by the call's record and
/// its result's — and one with no result yet by its start alone.
#[test]
fn a_turn_whose_history_is_gone_serves_the_calls_and_times_its_journal_holds() {
    let store = tempfile::tempdir().expect("the history store");
    let claude = recorded(store.path(), "claude-code:alternate", &[]);
    fs::remove_file(&claude.path).expect("the store lost the file");
    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        opened(&dir, Some(&claude));
        fixture_run::relay_harness_session(
            &dir,
            &fixture_run::HarnessSession {
                stream: STREAM,
                node: fixture_run::SHIP_NODE_ID,
                member: "worker",
                history_dir: Some(&claude.dir),
                history_project: &claude.project,
                history_session: &claude.session,
                history_id: &claude.history_id,
                bytes: 0,
            },
        );
        for (second, index, kind, id) in [
            (5, 0, "tool_call", "first"),
            (17, 1, "tool_result", "first"),
            (20, 2, "tool_call", "second"),
        ] {
            relay(
                &dir,
                &at(second),
                "turn-activity",
                json!({ "transcript": transcript(&claude), "kind": kind, "name": "Bash",
                        "tool_call_id": id, "index": index }),
            );
        }
        settled(
            &dir,
            &[
                json!({ "kind": "tool_call", "name": "Bash", "input": { "command": "chart" },
                        "index": 0, "tool_call_id": "first" }),
                json!({ "kind": "tool_result", "output": "charted", "index": 1,
                        "tool_call_id": "first" }),
            ],
        );
    });
    let (turn, _) = turn(&serving);
    assert_eq!(
        times(&turn),
        [
            json!(["Bash", "first", "journal", at(5), at(17), 12_000]),
            // The result beside its call carries no time of its own.
            json!([null, "first", null, null, null, null]),
            json!(["Bash", "second", "journal", at(20), null, null]),
        ],
        "{turn}"
    );
    // The run's own record of the invocation names what ran it.
    assert_eq!(turn["harness"], "claude-code:alternate");
}

/// The history is read again once its file moves: a call a running turn's harness
/// has written since the last read is served on the next.
#[test]
fn a_running_turns_calls_follow_its_history_file_as_it_grows() {
    let store = tempfile::tempdir().expect("the history store");
    let first = json!({ "kind": "tool_call", "name": "plot", "output": "charted", "index": 0,
                        "tool_call_id": "first", "started_at": at(2), "finished_at": at(4),
                        "duration_ms": 2_000 });
    let codex = recorded(store.path(), "codex:primary", std::slice::from_ref(&first));
    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        opened(&dir, Some(&codex));
    });
    let plotted = json!(["plot", "first", "history", at(2), at(4), 2_000]);
    assert_eq!(times(&turn(&serving).0), std::slice::from_ref(&plotted));

    let held = fs::read_to_string(&codex.path).expect("the history file");
    let mut line: Value = held
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).expect("a history line"))
        .find(|line| line["type"] == "event")
        .expect("the event's line");
    line["event"]["index"] = json!(1);
    line["event"]["tool_call_id"] = json!("second");
    line["event"]["started_at"] = json!(at(9));
    line["event"]["finished_at"] = json!(at(12));
    line["event"]["duration_ms"] = json!(3_000);
    // A line still being written after it is no record yet, and hides none before it.
    fs::write(&codex.path, format!("{held}{line}\n{{\"type\":\"ev")).expect("grow the file");
    assert_eq!(
        times(&turn(&serving).0),
        [
            plotted,
            json!(["plot", "second", "history", at(9), at(12), 3_000]),
        ]
    );
}

/// A run recorded before records named transcripts, whose calls carry no id: a result
/// is its call's by the order the harness numbered them, and a harness nothing names
/// is said to be unknown rather than given the relay's name.
#[test]
fn an_older_running_turn_is_timed_by_its_journal_alone() {
    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        opened(&dir, None);
        for (second, payload) in [
            (
                6,
                json!({ "kind": "tool_call", "name": "look", "detail": "up", "index": 0 }),
            ),
            (
                15,
                json!({ "kind": "tool_result", "output": "a comet", "index": 1 }),
            ),
            (
                22,
                json!({ "kind": "tool_call", "name": "note", "detail": "it", "output": "noted",
                        "index": 2 }),
            ),
            (
                30,
                json!({ "kind": "message", "output": "One so far.", "index": 3 }),
            ),
        ] {
            relay(&dir, &at(second), "turn-activity", payload);
        }
    });
    let (turn, conversation) = turn(&serving);
    assert_eq!(
        times(&turn),
        [
            json!(["look", null, "journal", at(6), at(15), 9_000]),
            json!(["note", null, "journal", null, at(22), null]),
        ],
        "{turn}"
    );
    assert_eq!(turn["agentEvents"][0]["finishedAt"], at(30));
    assert_eq!(turn["harness"], "unknown");
    assert_eq!(conversation["harnesses"], json!(["unknown"]));
}

/// A turn that ran as two invocations, each numbering its events from zero and
/// naming none: the call at an index of one is not the call at that index of the
/// other. The report kept only the call of the invocation that finished the turn.
#[test]
fn a_turn_that_ran_as_two_invocations_serves_the_calls_of_both_at_their_own_times() {
    let store = tempfile::tempdir().expect("the history store");
    let call = |name: &str, from: u32, to: u32| {
        json!({ "kind": "tool_call", "name": name, "output": "done", "index": 0,
                "started_at": at(from), "finished_at": at(to),
                "duration_ms": u64::from(to - from) * 1_000 })
    };
    let first = recorded(
        store.path(),
        "claude-code:alternate",
        &[call("tried", 2, 6)],
    );
    let last = recorded(store.path(), "codex:primary", &[call("ran", 11, 25)]);
    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        opened(&dir, Some(&first));
        for (second, name, ran) in [(6, "tried", &first), (25, "ran", &last)] {
            let mut location = transcript(ran);
            location["index"] = json!(0);
            relay(
                &dir,
                &at(second),
                "turn-activity",
                json!({ "transcript": location, "kind": "tool_call", "name": name, "index": 0 }),
            );
        }
        settled(
            &dir,
            &[json!({ "kind": "tool_call", "name": "ran", "output": "done", "index": 0 })],
        );
    });
    let (turn, _) = turn(&serving);
    assert_eq!(
        times(&turn),
        [
            json!(["tried", null, "history", at(2), at(6), 4_000]),
            json!(["ran", null, "history", at(11), at(25), 14_000]),
        ],
        "{turn}"
    );
    // The invocation that finished the turn is the one that ran it.
    assert_eq!(turn["harness"], "codex:primary");
}

/// Two turns whose records name one history file: each serves the calls it relayed at
/// their own times, and none of the other's. A call neither relayed is served once, by
/// the turn that relayed the call before it.
#[test]
fn turns_sharing_one_history_file_each_serve_their_own_calls_and_no_call_twice() {
    let store = tempfile::tempdir().expect("the history store");
    let ids = ["first", "unrelayed", "second", "third"];
    let events: Vec<Value> = (0_u32..)
        .zip(ids)
        .map(|(index, id)| {
            json!({ "kind": "tool_call", "name": id, "output": "charted", "index": index,
                    "tool_call_id": id, "started_at": at(10 * index + 2),
                    "finished_at": at(10 * index + 6), "duration_ms": 4_000 })
        })
        .collect();
    let codex = recorded(store.path(), "codex:primary", &events);
    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        for (number, second, index, id) in [(1, 6, 0, "first"), (2, 26, 2, "second")] {
            relay(
                &dir,
                &at(second - 6),
                "turn-started",
                json!({ "turn": number, "role": "assistant", "started_at": at(second - 6),
                        "transcript": transcript(&codex) }),
            );
            relay(
                &dir,
                &at(second),
                "turn-activity",
                json!({ "transcript": transcript(&codex), "kind": "tool_call", "name": id,
                        "tool_call_id": id, "index": index }),
            );
        }
    });
    let response = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{SESSION}",
            fixture_run::RUN_ID
        ),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    let turns = response.json()["conversation"]["turns"].clone();
    let served: Vec<Vec<Value>> = turns
        .as_array()
        .expect("the turns")
        .iter()
        .map(times)
        .collect();
    assert_eq!(
        served,
        [
            vec![
                json!(["first", "first", "history", at(2), at(6), 4_000]),
                json!(["unrelayed", "unrelayed", "history", at(12), at(16), 4_000]),
            ],
            vec![
                json!(["second", "second", "history", at(22), at(26), 4_000]),
                json!(["third", "third", "history", at(32), at(36), 4_000]),
            ],
        ],
        "{turns}"
    );
}

/// What the agent said is placed by the history's measurement of it, over the journal's
/// later record of the same words, and by the journal where nothing measured them.
#[test]
fn words_are_placed_by_the_history_that_measured_them_before_the_journal() {
    let store = tempfile::tempdir().expect("the history store");
    let said =
        |index: u64, text: &str| json!({ "kind": "message", "output": text, "index": index });
    let mut measured = said(0, "Looking up.");
    measured["started_at"] = json!(at(3));
    measured["finished_at"] = json!(at(5));
    let codex = recorded(
        store.path(),
        "codex:primary",
        &[measured, said(1, "One comet.")],
    );
    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        opened(&dir, Some(&codex));
        for (second, index, text) in [(9, 0, "Looking up."), (21, 1, "One comet.")] {
            let mut location = transcript(&codex);
            location["index"] = json!(index);
            let mut payload = said(index, text);
            payload["transcript"] = location;
            relay(&dir, &at(second), "turn-activity", payload);
        }
    });
    let (turn, _) = turn(&serving);
    let words: Vec<Value> = turn["agentEvents"]
        .as_array()
        .expect("the agent's words")
        .iter()
        .map(|event| json!([event["text"], event["startedAt"], event["finishedAt"]]))
        .collect();
    assert_eq!(
        words,
        [
            json!(["Looking up.", at(3), at(5)]),
            json!(["One comet.", null, at(21)]),
        ],
        "{turn}"
    );
}

/// An invocation opened as an artifact is the same turn read on its own: its call and
/// its words carry the times its history measured, and a call nothing measured says so.
#[test]
fn an_invocation_opened_as_an_artifact_carries_the_times_its_history_measured() {
    let store = tempfile::tempdir().expect("the history store");
    let codex = recorded(
        store.path(),
        "codex:primary",
        &[
            json!({ "kind": "message", "output": "Looking up.", "index": 0,
                    "started_at": at(1), "finished_at": at(2) }),
            json!({ "kind": "tool_call", "name": "plot", "output": "charted", "index": 1,
                    "tool_call_id": "first", "started_at": at(3), "finished_at": at(11),
                    "duration_ms": 8_000 }),
            json!({ "kind": "tool_call", "name": "note", "output": "noted", "index": 2,
                    "tool_call_id": "second" }),
            json!({ "kind": "message", "output": REPLY, "index": 3,
                    "started_at": at(12), "finished_at": at(14) }),
        ],
    );
    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        fixture_run::relay_harness_session(
            &dir,
            &fixture_run::HarnessSession {
                stream: STREAM,
                node: fixture_run::SHIP_NODE_ID,
                member: "worker",
                history_dir: Some(&codex.dir),
                history_project: &codex.project,
                history_session: &codex.session,
                history_id: &codex.history_id,
                bytes: codex.bytes(),
            },
        );
    });
    let response = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/artifacts/{}",
            fixture_run::RUN_ID,
            codex.history_id
        ),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    let turn = response.json()["turns"][0].clone();
    assert_eq!(
        times(&turn),
        [
            json!(["plot", "first", "history", at(3), at(11), 8_000]),
            json!(["note", "second", "none", null, null, null]),
        ],
        "{turn}"
    );
    assert_eq!(turn["agentEvents"][0]["startedAt"], at(1), "{turn}");
    assert_eq!(turn["agentEvents"][0]["finishedAt"], at(2), "{turn}");
    assert_eq!(turn["repliedAt"], at(14), "{turn}");
}
