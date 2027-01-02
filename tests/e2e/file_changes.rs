//! The files a turn changed: a summary on every timeline and conversation read, the
//! diff from `GET /api/v2/runs/{run}/file-changes/{id}` alone, and what each refusal
//! says. The histories are written by oneharness's own `HistoryWriter` and read by the
//! compiled server on a real port; the browser's half is
//! `apps/dag-ui-e2e/dag-ui-file-changes.spec.ts`.

use std::fs;
use std::path::Path;

use serde_json::{json, Value};

use crate::fixture_run;
use crate::harness_history::{self, JudgeCall, Recorded};
use crate::http;
use crate::sealed_run::{write_sealed_run, SEALED_HISTORY, SEALED_RUN};
use crate::serving::Serving;

const STREAM: &str = "node-scope-1796000000002-4802";
const SESSION: &str = "node-scope-1796000000002-4802.worker";
/// A line only the diff holds, so a response can be searched for it.
const DIFF_LINE: &str = "const comet = 'only-in-the-diff';";

fn at(second: u32) -> String {
    format!("2026-08-07T12:04:{second:02}.000Z")
}

fn file(path: &str) -> Value {
    json!({ "path": path, "old_path": null, "status": "modified", "added": 1, "removed": 1,
            "omitted": null })
}

/// A `files_changed` event as oneharness records one.
fn change(index: u64, files: &[Value], during: &[&str], patch: Option<&str>) -> Value {
    json!({
        "kind": "files_changed", "index": index,
        "input": {
            "files": files, "files_total": files.len(), "added": files.len(),
            "removed": files.len(), "tool_call_ids": during, "unavailable": null,
        },
        "output": patch,
        "started_at": at(10), "finished_at": at(12),
    })
}

fn call(index: u64, id: &str, command: &str) -> Value {
    json!({ "kind": "tool_call", "name": "Bash", "input": { "command": command },
            "index": index, "tool_call_id": id })
}

fn patch() -> String {
    format!("diff --git a/src/comet.ts b/src/comet.ts\n--- a/src/comet.ts\n+++ b/src/comet.ts\n@@ -1 +1 @@\n-const comet = '';\n+{DIFF_LINE}\n")
}

/// The turn the journeys read: two calls, a change seen while one was open, one seen
/// while both were, one of more files than a list serves with words no release has
/// yet, and why nothing was recorded, said twice.
fn events() -> Vec<Value> {
    let mut many: Vec<Value> = (0..25).map(|n| file(&format!("src/part-{n}.ts"))).collect();
    many[0]["status"] = json!("transmuted");
    many[1]["omitted"] = json!("too_odd");
    let missed = |index| {
        let mut event = change(index, &[], &[], None);
        event["input"]["unavailable"] = json!("too_slow");
        event
    };
    vec![
        call(0, "first", "sed -i s/a/b/ src/comet.ts"),
        change(1, &[file("src/comet.ts")], &["first"], Some(&patch())),
        call(2, "second", "make charts"),
        change(
            3,
            &[file("src/comet.ts")],
            &["first", "second"],
            Some(&patch()),
        ),
        change(4, &many, &[], None),
        missed(5),
        missed(6),
    ]
}

fn recorded(store: &Path, run: Option<&Path>, events: &[Value]) -> Recorded {
    let pointer = run.map(|dir| dir.join("oneharness-sessions.jsonl"));
    let labels = [
        ("onepipeline.run_id", fixture_run::RUN_ID),
        ("onepipeline.node", fixture_run::SHIP_NODE_ID),
        ("onepipeline.scope", "node"),
    ];
    harness_history::record_judged(
        store,
        &JudgeCall {
            project: &store.join("project"),
            name: "comet worker",
            harness: "claude-code:alternate",
            labels: &labels,
            pointer_file: pointer.as_deref(),
            prompt: "Chart the comets.",
            events,
        },
        "Charted.",
    )
}

fn labels() -> Value {
    json!({
        "run_id": fixture_run::RUN_ID, "node": fixture_run::SHIP_NODE_ID,
        "member": "worker", "persona": "worker", "session": SESSION,
    })
}

/// The worker's turn as the journal relays it: every event by reference alone.
fn relay(dir: &Path, named: &Recorded, events: &[Value]) {
    let location = json!({
        "history_dir": named.dir, "history_project": named.project,
        "history_session": named.session, "history_id": named.history_id,
    });
    fixture_run::append_relayed_on(
        dir,
        STREAM,
        "turn-started",
        labels(),
        json!({ "turn": 1, "role": "assistant", "started_at": at(0), "transcript": location }),
    );
    for event in events {
        let mut entry = location.clone();
        entry["index"] = event["index"].clone();
        let mut payload = json!({ "kind": event["kind"], "index": event["index"],
                                  "transcript": entry, "detail": "" });
        if let Some(id) = event.get("tool_call_id") {
            payload["tool_call_id"] = id.clone();
        }
        fixture_run::append_relayed_on(dir, STREAM, "turn-activity", labels(), payload);
    }
}

fn get(serving: &Serving, tail: &str) -> http::Response {
    http::get(
        serving.address,
        &format!("/api/v2/runs/{}/{tail}", fixture_run::RUN_ID),
    )
}

/// Every `file_change` a timeline document lists, each record once.
fn rows(value: &Value, into: &mut Vec<(String, Value)>) {
    match value {
        Value::Object(map) => {
            if let (Some(change), Some(id)) = (map.get("file_change"), map.get("record_id")) {
                let id = id.to_string();
                if !into.iter().any(|(held, _)| *held == id) {
                    into.push((id, change.clone()));
                }
            }
            map.values().for_each(|child| rows(child, into));
        }
        Value::Array(items) => items.iter().for_each(|child| rows(child, into)),
        _ => {}
    }
}

fn node_timeline() -> String {
    format!("timeline?scope=node&node={}", fixture_run::SHIP_NODE_ID)
}

fn listed(serving: &Serving) -> Vec<Value> {
    let response = get(serving, &node_timeline());
    assert_eq!(response.status, 200, "{}", response.body);
    let mut held = Vec::new();
    rows(&response.json(), &mut held);
    held.into_iter().map(|(_, change)| change).collect()
}

fn refusal(response: &http::Response) -> (u16, String) {
    let code = response.json()["error"]["code"]
        .as_str()
        .expect("a code")
        .to_owned();
    (response.status, code)
}

/// The server over a run whose worker made [`events`], and the history they are in.
fn changed(store: &Path, pointed: bool) -> (Serving, Recorded) {
    let mut named = None;
    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        let recorded = recorded(store, pointed.then_some(dir.as_path()), &events());
        relay(&dir, &recorded, &events());
        named = Some(recorded);
    });
    (serving, named.expect("the recorded history"))
}

/// Every list says what changed and what ran meanwhile, and none holds any of the
/// diff; the change's own route serves it whole, by the id the list gave.
#[test]
fn lists_carry_each_changes_summary_and_its_own_route_the_diff() {
    let store = tempfile::tempdir().expect("the history store");
    let (serving, _) = changed(store.path(), true);
    let node = fixture_run::SHIP_NODE_ID;
    for path in [
        "timeline?scope=run".to_owned(),
        node_timeline(),
        format!("timeline/node-stream?scope=node&node={node}"),
        format!("timeline/events?scope=node&node={node}&limit=500"),
        "timeline/events?scope=run&limit=500".to_owned(),
        format!("conversations/{SESSION}"),
        "transcript".to_owned(),
    ] {
        let response = get(&serving, &path);
        assert_eq!(response.status, 200, "{path}: {}", response.body);
        assert!(
            !response.body.contains("only-in-the-diff"),
            "{path} holds the diff"
        );
        assert!(!response.body.contains("diff --git"), "{path} holds a diff");
    }
    let subscribed = http::post(
        serving.address,
        "/api/v2/subscriptions",
        &json!({ "view": { "type": "timeline", "run_id": fixture_run::RUN_ID, "scope": "node", "node": node } })
            .to_string(),
    );
    assert_eq!(subscribed.status, 201, "{}", subscribed.body);
    assert!(!subscribed.body.contains("only-in-the-diff"));

    let changes = listed(&serving);
    assert_eq!(changes.len(), 5, "{changes:#?}");
    // One open call is named with what it ran; two are both named, alike.
    assert_eq!(
        changes[0]["during"],
        json!([{ "tool_call_id": "first", "name": "Bash",
                 "description": "sed -i s/a/b/ src/comet.ts" }])
    );
    assert_eq!(
        changes[1]["during"],
        json!([
            { "tool_call_id": "first", "name": "Bash",
              "description": "sed -i s/a/b/ src/comet.ts" },
            { "tool_call_id": "second", "name": "Bash", "description": "make charts" },
        ])
    );
    // No more than twenty files are listed, and the totals still count them all.
    let many = &changes[2]["summary"];
    assert_eq!(many["files"].as_array().map(Vec::len), Some(20), "{many}");
    assert_eq!(many["files_total"], 25);
    assert_eq!(many["files"][0]["status"], "transmuted");
    assert_eq!(many["files"][1]["omitted"], "too_odd");

    // The run's own list holds each of them too, naming its node and no turn.
    let page = get(&serving, "timeline/events?scope=run&limit=500").json();
    let own: Vec<&Value> = page["rows"]
        .as_array()
        .expect("the page's rows")
        .iter()
        .filter(|row| !row["file_change"].is_null())
        .collect();
    assert_eq!(own.len(), 5, "{page}");
    for (row, change) in own.iter().zip(&changes) {
        assert_eq!(&row["file_change"], change);
        assert_eq!(row["node_id"], node);
        assert_eq!(row["tool"]["turn"], Value::Null, "{row}");
    }

    // The conversation carries the same changes, beside its calls and never among them.
    let conversation = get(&serving, &format!("conversations/{SESSION}")).json();
    let turn = &conversation["conversation"]["turns"][0];
    let held = turn["fileChanges"].as_array().expect("the turn's changes");
    // Why nothing was recorded is said once however often the turn met it.
    assert_eq!(held.len(), 4, "{turn}");
    for (change, row) in held.iter().zip(&changes) {
        for field in ["id", "during", "summary"] {
            assert_eq!(change[field], row[field], "{field}");
        }
    }
    assert_eq!(held[0]["at"], at(12));
    assert_eq!(held[0]["index"], 1);
    assert_eq!(held[3]["summary"]["unavailable"], "too_slow");
    assert!(turn["tools"]
        .as_array()
        .expect("the calls")
        .iter()
        .all(|tool| tool["kind"] != "files_changed"));

    let open = |change: &Value| {
        let id = change["id"].as_str().expect("an id");
        let response = get(&serving, &format!("file-changes/{id}"));
        assert_eq!(response.status, 200, "{}", response.body);
        response.json()
    };
    let opened = open(&changes[0]);
    assert_eq!(opened["patch"], patch());
    assert_eq!(opened["node"], node);
    assert_eq!(opened["at"], at(12));
    for field in ["id", "during", "summary"] {
        assert_eq!(opened[field], changes[0][field], "{field}");
    }
    // Opened, a change lists every file, and one that kept no content says null.
    let opened = open(&changes[2]);
    assert_eq!(
        opened["summary"]["files"].as_array().map(Vec::len),
        Some(25)
    );
    assert_eq!(opened["patch"], Value::Null);
}

/// A page of a long run's own rows lists each node's changes, as the complete timeline
/// does, though the reading it is built from holds a turn's activity as heads alone.
#[test]
fn a_page_of_a_long_runs_own_rows_lists_every_change() {
    let store = tempfile::tempdir().expect("the history store");
    let serving = Serving::start_with_env(
        |root| {
            let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
            let recorded = recorded(store.path(), Some(&dir), &events());
            relay(&dir, &recorded, &events());
        },
        // No journal is short enough to be read whole.
        &[(onepipeline_ui::live::WHOLE_READ_ENV, "0")],
    );
    let complete = get(&serving, "timeline?scope=run").json();
    let own = complete["spans"]
        .as_array()
        .expect("the run's spans")
        .iter()
        .find(|span| span["id"] == format!("run.{}", fixture_run::RUN_ID))
        .expect("the run's own span");
    let ids = |rows: &Value| -> Vec<Value> {
        rows.as_array()
            .expect("rows")
            .iter()
            .map(|row| row["record_id"].clone())
            .collect()
    };
    let changes = own["events"]
        .as_array()
        .expect("its rows")
        .iter()
        .filter(|row| !row["file_change"].is_null())
        .count();
    assert_eq!(changes, 5, "{own}");

    let mut paged = Vec::new();
    let mut cursor = String::new();
    loop {
        let page = get(
            &serving,
            &format!(
                "timeline/events?scope=run&span=run.{}&limit=3{cursor}",
                fixture_run::RUN_ID
            ),
        )
        .json();
        paged.splice(0..0, ids(&page["rows"]));
        match page["next_cursor"].as_str() {
            Some(next) => cursor = format!("&cursor={next}"),
            None => break,
        }
    }
    assert_eq!(paged, ids(&own["events"]));
}

/// A run with no pointer file, as one recorded before the engine wrote it, opens a
/// change by its journal's own reference.
#[test]
fn a_change_opens_by_the_journals_reference_where_no_pointer_file_names_it() {
    let store = tempfile::tempdir().expect("the history store");
    let (serving, _) = changed(store.path(), false);
    let id = listed(&serving)[0]["id"]
        .as_str()
        .expect("an id")
        .to_owned();
    let opened = get(&serving, &format!("file-changes/{id}"));
    assert_eq!(opened.status, 200, "{}", opened.body);
    assert_eq!(opened.json()["patch"], patch());
}

/// An id that names no change, one that is no name at all, and a history file that
/// has gone are three answers, and the list still opens without the file.
#[test]
fn an_unknown_change_and_a_lost_history_are_told_apart() {
    let store = tempfile::tempdir().expect("the history store");
    let (serving, named) = changed(store.path(), true);
    let id = listed(&serving)[0]["id"]
        .as_str()
        .expect("an id")
        .to_owned();
    let invocation = &named.history_id;
    for unknown in [
        "nothing".to_owned(),
        "no-such-invocation.1".to_owned(),
        format!("{invocation}.99"),
        // The first event is a call, which is no change.
        format!("{invocation}.0"),
    ] {
        let response = get(&serving, &format!("file-changes/{unknown}"));
        assert_eq!(
            refusal(&response),
            (404, "file_change_not_found".to_owned()),
            "{unknown}"
        );
    }
    let climbing = get(&serving, "file-changes/..%2F..%2Fsecret");
    assert_eq!(
        refusal(&climbing),
        (422, "invalid_file_change_id".to_owned())
    );

    fs::remove_file(&named.path).expect("the store lost the file");
    let gone = get(&serving, &format!("file-changes/{id}"));
    assert_eq!(refusal(&gone), (404, "file_change_unavailable".to_owned()));
    let row = &listed(&serving)[0];
    assert_eq!(row["id"], id);
    assert_eq!(row["summary"], Value::Null);
}

/// A sealed node's change is refused by the domain it is sealed in, whatever id asks.
#[test]
fn a_sealed_nodes_change_is_refused() {
    let (workspace, runs) = fixture_run::workspace();
    write_sealed_run(workspace.path(), &runs);
    let serving = Serving::start_in(workspace, &[]);
    let refused = http::get(
        serving.address,
        &format!("/api/v2/runs/{SEALED_RUN}/file-changes/{SEALED_HISTORY}.3"),
    );
    assert_eq!(refusal(&refused), (403, "file_change_sealed".to_owned()));
    assert!(!refused.body.contains("CANARY"), "{}", refused.body);
    // The run's own list says that it happened, by its shape alone.
    let page = http::get(
        serving.address,
        &format!("/api/v2/runs/{SEALED_RUN}/timeline/events?scope=run&limit=500"),
    );
    assert!(!page.body.contains("CANARY"), "{}", page.body);
    let page = page.json();
    let sealed: Vec<&Value> = page["rows"]
        .as_array()
        .expect("the page's rows")
        .iter()
        .filter(|row| row["sealed"]["kind"] == "files_changed")
        .collect();
    assert_eq!(sealed.len(), 1, "{page}");
    assert_eq!(sealed[0]["file_change"], Value::Null);
}

/// What the route answers, as the browser's own schema is held to it;
/// `UPDATE_CONTRACT_FIXTURES=1` rewrites the golden.
#[test]
fn the_route_serves_what_its_golden_pins() {
    let store = tempfile::tempdir().expect("the history store");
    let (serving, named) = changed(store.path(), true);
    let served = get(&serving, &format!("file-changes/{}.3", named.history_id));
    let mut served = served.json();
    served["observed_at"] = json!("2026-08-07T12:00:00Z");
    served["id"] = json!("01a18000-0000-7000-8000-000000000003.3");
    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/run-file-change.json");
    if std::env::var_os("UPDATE_CONTRACT_FIXTURES").is_some() {
        let written = serde_json::to_string_pretty(&served).expect("serialize") + "\n";
        fs::write(&golden, written).expect("write the golden");
        return;
    }
    let held: Value = serde_json::from_str(&fs::read_to_string(&golden).expect("the golden"))
        .expect("the golden is JSON");
    assert_eq!(
        served, held,
        "rerun with UPDATE_CONTRACT_FIXTURES=1 if meant"
    );
}
