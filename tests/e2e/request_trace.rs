//! The request trace (`onepipeline_ui::server::REQUEST_TRACE_ENV`): one line per
//! request the compiled server answers on a real port, saying how long its
//! response took and, for a read deferred to a blocking worker, how long it
//! waited for one and how long the read itself took.

use std::fs;

use serde_json::Value;

use crate::fixture_run;
use crate::http;
use crate::serving::Serving;

fn lines(path: &std::path::Path) -> Vec<Value> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).expect("each trace line is JSON"))
        .collect()
}

/// A served read is traced as answered, with the wait and the work of its read
/// beside it under the same request; a refused one with the status it was given.
#[test]
fn each_request_is_traced_with_its_status_and_its_reads_wait_and_work() {
    let traced = tempfile::tempdir().expect("a trace directory");
    let trace = traced.path().join("requests.jsonl");
    let named = trace.to_str().expect("utf-8").to_owned();
    let serving = Serving::start_with_env(
        |root| {
            fixture_run::write_live(root, fixture_run::RUN_ID);
        },
        &[(onepipeline_ui::server::REQUEST_TRACE_ENV, named.as_str())],
    );
    let detail = format!("/api/v2/runs/{}", fixture_run::RUN_ID);
    assert_eq!(http::get(serving.address, &detail).status, 200);
    let missing = format!("{detail}/conversations/no-such-session");
    assert_eq!(http::get(serving.address, &missing).status, 404);

    let held = lines(&trace);
    let of = |path: &str| -> Vec<&Value> {
        held.iter()
            .filter(|line| line["request"] == format!("GET {path}"))
            .collect()
    };
    let answered = of(&detail);
    let response = answered
        .iter()
        .find(|line| line.get("status").is_some())
        .unwrap_or_else(|| panic!("no response line for the detail: {held:?}"));
    assert_eq!(response["status"], 200);
    assert!(response["response_ms"].as_f64().is_some_and(|ms| ms >= 0.0));
    let read = answered
        .iter()
        .find(|line| line.get("work_ms").is_some())
        .unwrap_or_else(|| panic!("no read line for the detail: {held:?}"));
    assert!(read["queued_ms"].as_f64().is_some_and(|ms| ms >= 0.0));
    assert!(read["work_ms"].as_f64().is_some_and(|ms| ms > 0.0));
    let refused = of(&missing);
    assert!(
        refused.iter().any(|line| line["status"] == 404),
        "the refused read is traced with its status: {held:?}"
    );
}
