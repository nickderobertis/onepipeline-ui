//! The session that launched a run, served as a conversation:
//! `GET /api/v2/runs/{run}/conversations/launching-session`.
//!
//! The person's own harness session is recorded by oneharness's hooks as a
//! regular history session, so these journeys record one the way a hook does —
//! each native payload through the released `oneharness_core`'s
//! `record_payload`, and an action item's answer through `record_user_turn` —
//! into the history directory the compiled server resolves
//! (`ONEHARNESS_HISTORY_DIR`), and read it back off a real port.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::Path;
use std::time::Duration;

use oneharness_core::domain::history::HistoryShowEntry;
use oneharness_core::io::history;
use serde_json::Value;

use crate::fixture_run;
use crate::http;
use crate::launching_sessions::{
    record_claude_session, record_item_answer, record_open_claude_turn, session_file,
    CLAUDE_ANSWERS, CLAUDE_PROMPT, CLAUDE_TOOL_COMMAND,
};
use crate::serving::{Serving, HISTORY_DIR_ENV};

/// The launching session the run's launch record names.
const SESSION: &str = "11111111-2222-4333-8444-555555555555";

/// The action item whose answer was recorded into that session.
const ITEM: &str = "a7c3e9";

/// The person's free-text answer to that item: two lines, byte for byte.
const ANSWER: &str = "Ship the smaller one first,\nthen the rest.";

const ROUTE: &str = "/conversations/launching-session";

/// Longer than the second oneharness stamps a record to.
const STAMP_APART: Duration = Duration::from_millis(1_100);

fn launching(serving: &Serving, run: &str) -> http::Response {
    http::get(serving.address, &format!("/api/v2/runs/{run}{ROUTE}"))
}

/// A run launched by [`SESSION`], under a fresh runs root.
fn launched(root: &Path, run: &str, session: &str) {
    fixture_run::write(root, run);
    fixture_run::launched_by(root, run, "claude-code", session);
}

/// The golden's member names at one level of the conversation document.
fn names(value: &Value) -> BTreeSet<String> {
    value
        .as_object()
        .map(|members| members.keys().cloned().collect())
        .unwrap_or_default()
}

/// The document is the conversation route's: the members its golden pins, at
/// every level, and no member of a turn the route never serves.
fn assert_conversation_document(document: &Value) {
    let golden: Value = serde_json::from_str(
        &fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/run-conversation.json"),
        )
        .expect("the conversation golden"),
    )
    .expect("the golden is JSON");
    assert_eq!(
        names(&document["conversation"]),
        names(&golden["conversation"])
    );
    let attribution = names(&golden["attribution"]);
    for required in [
        "runId",
        "launchId",
        "launcher",
        "transportRole",
        "finishedAt",
    ] {
        assert!(
            attribution.contains(required),
            "the golden carries {required}"
        );
        assert!(
            document["attribution"].get(required).is_some(),
            "attribution lacks {required}: {document}"
        );
    }
    let served_turn = names(&golden["conversation"]["turns"][0]);
    for turn in document["conversation"]["turns"].as_array().expect("turns") {
        let keys = names(turn);
        let extra: Vec<_> = keys
            .difference(&served_turn)
            .filter(|key| *key != "agentEvents")
            .collect();
        assert!(extra.is_empty(), "a turn carries {extra:?}: {turn}");
        for required in [
            "assistant",
            "failureKind",
            "harness",
            "id",
            "model",
            "reasoning",
            "status",
            "timestamp",
            "tools",
            "unknown",
            "usage",
            "user",
        ] {
            assert!(keys.contains(required), "a turn lacks {required}: {turn}");
        }
        assert!(
            onepipeline_ui::payload::millis_of(turn["timestamp"].as_str().expect("a stamp"))
                .is_some(),
            "{turn}"
        );
    }
}

#[test]
fn the_launching_session_is_served_turn_by_turn_as_it_was_recorded() {
    let run = fixture_run::RUN_ID;
    let serving = Serving::start(|root| launched(root, run, SESSION));
    let dir = serving.history_dir();
    // The item is answered a second after the session's own turns, so its
    // turn's stamp is one no other turn shares.
    record_claude_session(&dir, SESSION);
    std::thread::sleep(STAMP_APART);
    record_item_answer(&dir, "claude-code", SESSION, ITEM, ANSWER);

    let response = launching(&serving, run);
    assert_eq!(response.status, 200, "{}", response.body);
    let body = response.json();
    assert_eq!(body["telemetry_schema_version"], 37, "{body}");
    assert_conversation_document(&body);
    let conversation = &body["conversation"];
    assert_eq!(conversation["id"], "launching-session");
    assert_eq!(conversation["project"], run);
    assert_eq!(body["attribution"]["runId"], run);
    assert_eq!(body["attribution"]["launcher"], "claude-code");

    // One turn per turn of the session, in the order it had them, each the
    // words that began it byte for byte: the two-line prompt, each answer to
    // the question, and the item's answer as a turn of its own.
    let turns = conversation["turns"].as_array().expect("turns");
    let users: Vec<&str> = turns
        .iter()
        .map(|turn| turn["user"].as_str().expect("a prompt"))
        .collect();
    assert_eq!(
        users,
        [CLAUDE_PROMPT, CLAUDE_ANSWERS[0], CLAUDE_ANSWERS[1], ANSWER],
        "{conversation}"
    );

    // Each turn is the session's own, stamped when its record was written.
    let recorded: HashMap<String, String> =
        history::read_session_display(&session_file(&dir, SESSION))
            .expect("the session reads")
            .into_iter()
            .filter_map(|entry| match entry {
                HistoryShowEntry::Record(record) => {
                    Some((record.history_id.to_string(), record.timestamp))
                }
                HistoryShowEntry::Incomplete(_) => None,
            })
            .collect();
    assert_eq!(
        recorded.len(),
        turns.len(),
        "every turn closed: {recorded:?}"
    );
    for turn in turns {
        let id = turn["id"].as_str().expect("an id");
        assert_eq!(
            turn["timestamp"].as_str(),
            recorded.get(id).map(String::as_str),
            "turn {id} is stamped when it was recorded: {turn}"
        );
    }
    // The item's answer was recorded a second after the rest, so neither one
    // stamp for every turn nor the instant of the read passes for these.
    let stamps: Vec<&str> = turns
        .iter()
        .map(|turn| turn["timestamp"].as_str().expect("a stamp"))
        .collect();
    assert!(
        stamps.windows(2).all(|pair| pair[0] <= pair[1]) && stamps[0] < stamps[3],
        "{stamps:?}"
    );

    // The Bash call is in the activity of the turn that made it, as the route
    // serves a turn's tool events.
    let first_tools = turns[0]["tools"].as_array().expect("tools");
    let bash = first_tools
        .iter()
        .find(|tool| tool["name"] == "Bash" && tool["input"]["command"] == CLAUDE_TOOL_COMMAND)
        .unwrap_or_else(|| {
            panic!("the first turn's activity holds its Bash call: {first_tools:?}")
        });
    // Its harness measured no call and no journal relays the session, so the call
    // says it has no recorded time rather than borrowing the turn's.
    assert_eq!(bash["timingSource"], "none", "{bash}");
    assert_eq!([&bash["startedAt"], &bash["finishedAt"]], [&Value::Null; 2]);
    assert!(
        turns[3]["tools"]
            .as_array()
            .expect("tools")
            .iter()
            .all(|tool| tool["name"] != "Bash"),
        "the item's answer made no call: {}",
        turns[3]
    );
}

#[test]
fn a_run_with_no_recorded_launching_session_is_refused_as_not_recorded() {
    let unattributed = fixture_run::RUN_ID;
    let unrecorded = fixture_run::OTHER_RUN_ID;
    let serving = Serving::start(|root| {
        launched(root, unattributed, "");
        launched(root, unrecorded, SESSION);
    });
    // Another session's history is there; this run's session has none.
    record_claude_session(
        &serving.history_dir(),
        "99999999-2222-4333-8444-555555555555",
    );

    for run in [unattributed, unrecorded] {
        let response = launching(&serving, run);
        assert_eq!(response.status, 404, "{run}: {}", response.body);
        assert_eq!(
            response.json()["error"]["code"],
            "launching_session_not_recorded",
            "{run}: {}",
            response.body
        );
    }
}

#[test]
fn an_unknown_run_is_answered_as_every_run_route_answers_one() {
    let serving = Serving::start(|root| launched(root, fixture_run::RUN_ID, SESSION));
    let missing = "run-20990101-000000";
    let launching = launching(&serving, missing);
    let detail = http::get(serving.address, &format!("/api/v2/runs/{missing}"));
    assert_eq!(launching.status, 404, "{}", launching.body);
    assert_eq!(launching.status, detail.status);
    assert_eq!(launching.json()["error"], detail.json()["error"]);
}

#[test]
fn an_unreadable_history_directory_is_a_read_failure_naming_it() {
    let (workspace, root) = fixture_run::workspace();
    launched(&root, fixture_run::RUN_ID, SESSION);
    // A history directory that is a file: there, and not a directory anything
    // can list.
    let unreadable = workspace.path().join("history-is-a-file");
    fs::write(&unreadable, b"not a directory").expect("write the file");
    let named = unreadable.to_str().expect("utf-8").to_owned();
    let serving = Serving::start_in(workspace, &[(HISTORY_DIR_ENV, named.as_str())]);

    let response = launching(&serving, fixture_run::RUN_ID);
    assert_eq!(response.status, 500, "{}", response.body);
    let error = &response.json()["error"];
    assert_eq!(error["code"], "read_error", "{error}");
    let message = error["message"].as_str().expect("a message");
    assert!(
        message.contains("history directory") && message.contains(&named),
        "the failure names the history directory: {message}"
    );
}

/// The sidebar's row for `run`, as a fresh subscription's snapshot serves it.
fn sidebar_row(serving: &Serving, run: &str) -> Value {
    let created = http::post(
        serving.address,
        "/api/v2/subscriptions",
        r#"{"view":{"type":"sidebar"}}"#,
    );
    assert_eq!(created.status, 201, "{}", created.body);
    let body = created.json();
    body["initial"]["snapshot"]["sidebar"]
        .as_array()
        .expect("sidebar rows")
        .iter()
        .find(|row| row["id"] == run)
        .cloned()
        .unwrap_or_else(|| panic!("no row for {run}: {body}"))
}

#[test]
fn a_session_still_in_its_turn_is_served_running_with_the_turn_it_has_begun() {
    let run = fixture_run::RUN_ID;
    let serving = Serving::start(|root| launched(root, run, SESSION));
    record_open_claude_turn(&serving.history_dir(), SESSION);

    let response = launching(&serving, run);
    assert_eq!(response.status, 200, "{}", response.body);
    let body = response.json();
    assert_conversation_document(&body);
    let conversation = &body["conversation"];
    assert_eq!(conversation["state"], "running", "{conversation}");
    let turns = conversation["turns"].as_array().expect("turns");
    assert_eq!(turns.len(), 1, "{conversation}");
    assert_eq!(turns[0]["user"], CLAUDE_PROMPT);
    assert_eq!(turns[0]["status"], "running", "{}", turns[0]);
    assert_eq!(body["attribution"]["finishedAt"], Value::Null, "{body}");
}

#[test]
fn a_line_still_being_written_is_not_a_turn() {
    let run = fixture_run::RUN_ID;
    let serving = Serving::start(|root| launched(root, run, SESSION));
    let dir = serving.history_dir();
    record_claude_session(&dir, SESSION);
    let file = session_file(&dir, SESSION);
    let written = fs::read_to_string(&file).expect("the session file");
    // The next turn's whole opening line, all but the newline that ends it, as a
    // hook still writing it leaves it: a turn of its own once that lands.
    let mut opening: Value = written
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|line| line["type"] == "run-started")
        .expect("an opening line");
    opening["history_id"] = serde_json::json!("01a22eeb-1c53-7248-a26e-0000000000ff");
    opening["prompt"] = serde_json::json!("still being written");
    fs::write(&file, format!("{written}{opening}")).expect("append the unended line");

    let response = launching(&serving, run);
    assert_eq!(response.status, 200, "{}", response.body);
    let users: Vec<Value> = response.json()["conversation"]["turns"]
        .as_array()
        .expect("turns")
        .iter()
        .map(|turn| turn["user"].clone())
        .collect();
    assert_eq!(
        users,
        [CLAUDE_PROMPT, CLAUDE_ANSWERS[0], CLAUDE_ANSWERS[1]],
        "the turns whole lines began, and nothing of the unended one"
    );
}

#[test]
fn a_complete_line_this_build_cannot_read_leaves_the_turns_around_it() {
    let run = fixture_run::RUN_ID;
    let serving = Serving::start(|root| launched(root, run, SESSION));
    let dir = serving.history_dir();
    record_claude_session(&dir, SESSION);
    let file = session_file(&dir, SESSION);
    let written = fs::read_to_string(&file).expect("the session file");
    // A torn line and one of a type a newer oneharness writes, both whole lines,
    // between the session's first line and the rest.
    let (first, rest) = written.split_once('\n').expect("more than one line");
    fs::write(
        &file,
        format!("{first}\n{{\"type\": \"run-st\n{{\"type\":\"a-newer-line\"}}\n{rest}"),
    )
    .expect("insert the unreadable lines");

    let response = launching(&serving, run);
    assert_eq!(response.status, 200, "{}", response.body);
    let users: Vec<Value> = response.json()["conversation"]["turns"]
        .as_array()
        .expect("turns")
        .iter()
        .map(|turn| turn["user"].clone())
        .collect();
    assert_eq!(
        users,
        [CLAUDE_PROMPT, CLAUDE_ANSWERS[0], CLAUDE_ANSWERS[1]],
        "every turn around the unreadable lines, in order"
    );
}

/// A history file reached through a project directory that is a link out of the
/// store is not this store's, so neither the row nor the route reads it.
#[cfg(unix)]
#[test]
fn a_session_file_that_resolves_outside_the_store_is_no_history() {
    let run = fixture_run::RUN_ID;
    let serving = Serving::start(|root| launched(root, run, SESSION));
    let elsewhere = tempfile::tempdir().expect("a store elsewhere");
    let outside = elsewhere.path().join("history");
    record_claude_session(&outside, SESSION);
    let project = session_file(&outside, SESSION)
        .parent()
        .expect("a project directory")
        .to_owned();
    let store = serving.history_dir();
    fs::create_dir_all(&store).expect("the store");
    std::os::unix::fs::symlink(&project, store.join("linked-project"))
        .expect("link a project out of the store");
    assert!(
        history::find_session_path(&store, None, SESSION)
            .expect("the store reads")
            .is_some(),
        "oneharness finds the session through the link"
    );

    assert_eq!(sidebar_row(&serving, run)["session"], Value::Null);
    let response = launching(&serving, run);
    assert_eq!(response.status, 404, "{}", response.body);
    assert_eq!(
        response.json()["error"]["code"],
        "launching_session_not_recorded",
        "{}",
        response.body
    );
}

#[test]
fn a_sidebar_row_reads_an_unreadable_history_directory_as_no_session() {
    let (workspace, root) = fixture_run::workspace();
    launched(&root, fixture_run::RUN_ID, SESSION);
    let unreadable = workspace.path().join("history-is-a-file");
    fs::write(&unreadable, b"not a directory").expect("write the file");
    let named = unreadable.to_str().expect("utf-8").to_owned();
    let serving = Serving::start_in(workspace, &[(HISTORY_DIR_ENV, named.as_str())]);

    // The row has no failure of its own to carry, so it is drawn with no session,
    // while the route that would read the history says why it cannot.
    let row = sidebar_row(&serving, fixture_run::RUN_ID);
    assert_eq!(row["session"], Value::Null, "{row}");
    assert_eq!(launching(&serving, fixture_run::RUN_ID).status, 500);
}

/// The browser tier's corpora record their sessions in stores committed beside
/// them, because a `.mjs` fixture cannot link the library that writes one: the
/// shared corpus's launching sessions, and the session the action-item worlds
/// relay the user's words from. This holds each store to what `record_payload`
/// and `record_user_turn` record for the sessions its manifest names, read back
/// through oneharness itself; `UPDATE_CONTRACT_FIXTURES=1` records them afresh.
#[test]
fn the_browser_corpus_history_is_what_oneharness_records() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("apps/dag-ui-e2e/fixtures");
    for (manifest, store) in [
        ("launching-sessions.json", "launching-history"),
        ("user-words.json", "user-words-history"),
    ] {
        let manifest: Value = serde_json::from_str(
            &fs::read_to_string(fixtures.join(manifest)).expect("the manifest"),
        )
        .expect("the manifest is JSON");
        held_to_what_oneharness_records(&manifest, &fixtures.join(store));
    }
}

/// Record what `manifest` names into a fresh store — each Claude Code and Codex
/// session through its hook payloads, then each item answer and each plain user
/// turn — and hold the store committed at `committed` to it.
fn held_to_what_oneharness_records(manifest: &Value, committed: &Path) {
    let scratch = tempfile::tempdir().expect("a scratch store");
    let fresh = scratch.path().join("history");
    let names = |harness: &str| -> Vec<String> {
        manifest[harness]
            .as_array()
            .map(|sessions| {
                sessions
                    .iter()
                    .map(|session| session.as_str().expect("a session id").to_owned())
                    .collect()
            })
            .unwrap_or_default()
    };
    let harness_of = |session: &str| {
        if names("codex").iter().any(|codex| codex == session) {
            "codex"
        } else {
            "claude-code"
        }
    };
    let entries = |field: &str| manifest[field].as_array().cloned().unwrap_or_default();
    for session in names("claude-code") {
        record_claude_session(&fresh, &session);
    }
    for session in names("codex") {
        crate::launching_sessions::record_codex_session(&fresh, &session);
    }
    for answer in entries("answers") {
        let session = answer["session"].as_str().expect("a session");
        record_item_answer(
            &fresh,
            harness_of(session),
            session,
            answer["item"].as_str().expect("an item"),
            answer["text"].as_str().expect("its text"),
        );
    }
    for turn in entries("turns") {
        let session = turn["session"].as_str().expect("a session");
        history::record_user_turn(
            &fresh,
            harness_of(session),
            session,
            turn["text"].as_str().expect("its text"),
            oneharness_core::domain::history::HistoryLabels::default(),
        )
        .expect("record the turn");
    }
    if std::env::var_os("UPDATE_CONTRACT_FIXTURES").is_some() {
        let _ = fs::remove_dir_all(committed);
        copy_tree(&fresh, committed);
    }
    for session in names("claude-code").iter().chain(&names("codex")) {
        let read = |dir: &Path| {
            let file = session_file(dir, session);
            let turns: Vec<Value> = history::read_user_turns(dir, session)
                .expect("the turns read")
                .into_iter()
                .map(|turn| {
                    serde_json::json!({
                        "text": turn.text,
                        "source": serde_json::to_value(turn.source).expect("serialize"),
                        "labels": serde_json::to_value(&turn.labels).expect("serialize"),
                    })
                })
                .collect();
            let records: Vec<Value> = history::read_session_display(&file)
                .expect("the session reads")
                .into_iter()
                .map(|entry| unstamped(serde_json::to_value(entry).expect("serialize")))
                .collect();
            (
                file.strip_prefix(dir).expect("under the store").to_owned(),
                turns,
                records,
            )
        };
        assert_eq!(
            read(committed),
            read(&fresh),
            "{} is not what oneharness records for {session}; re-run with \
             UPDATE_CONTRACT_FIXTURES=1",
            committed.display()
        );
    }
}

/// A recorded entry with what no two recordings share replaced: every id and
/// instant, and every duration.
fn unstamped(value: Value) -> Value {
    match value {
        Value::String(text) => {
            let uuid = text.len() == 36 && text.chars().filter(|c| *c == '-').count() == 4;
            let instant = text.len() >= 20
                && text.as_bytes()[4] == b'-'
                && text.contains('T')
                && text.ends_with('Z');
            Value::String(if uuid {
                "<id>".to_owned()
            } else if instant {
                "<instant>".to_owned()
            } else {
                text
            })
        }
        Value::Array(items) => Value::Array(items.into_iter().map(unstamped).collect()),
        Value::Object(members) => Value::Object(
            members
                .into_iter()
                .map(|(key, member)| {
                    let member = if key.ends_with("_ms") || key.ends_with("Ms") {
                        Value::Null
                    } else {
                        unstamped(member)
                    };
                    (key, member)
                })
                .collect(),
        ),
        other => other,
    }
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("the directory");
    for entry in fs::read_dir(from).expect("the directory reads") {
        let entry = entry.expect("an entry");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("a type").is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).expect("copy the file");
        }
    }
}
