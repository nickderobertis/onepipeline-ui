//! The read API's journeys: a real server, a real socket, real recorded runs.
//!
//! These are the port of `tests/e2e/test_server_e2e.py` from the repository the
//! frontend comes from — the same journeys, against the onepipeline SDK's run
//! store instead of that repository's. Nothing is stubbed: each one spawns the
//! compiled binary over a directory the SDK itself writes and reads the bytes
//! that come back.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
// The journeys that write a config chain and a harness stand-in are `cfg(unix)`
// — they chmod a script and stop the server with a signal — and they are the
// only callers here that name this type rather than spelling it in full. So the
// import is gated with them, exactly as `Stop` is below: an import left ungated
// is an unused one on Windows, which this crate's gate denies.
#[cfg(unix)]
use std::path::PathBuf;
use std::time::Duration;

use serde_json::{json, Value};

use onepipeline_ui::contract::RunId;
use onepipeline_ui::telemetry;

use crate::fixture_run;
use crate::harness_history;
use crate::http;
use crate::journal_schema;
// Its one caller is the `cfg(unix)` journey that lets an adopted dispatch cut a
// real session, so it is gated with that journey, as `Stop` is below.
#[cfg(unix)]
use crate::scratch_repo;
use crate::serving::Serving;
#[cfg(unix)]
use crate::serving::Stop;
use crate::sibling;
use crate::surface_records;

/// A server over one settled run and one more, so the list has rows to page.
fn two_runs() -> Serving {
    Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
        fixture_run::write(root, fixture_run::OTHER_RUN_ID);
    })
}

/// Run projections carry the schema-version preamble.
fn assert_enveloped(body: &Value) {
    assert_eq!(body["api_version"], json!(2), "{body}");
    assert_eq!(body["telemetry_schema_version"], json!(38), "{body}");
    assert!(
        body["observed_at"]
            .as_str()
            .is_some_and(|at| at.len() >= 20),
        "the envelope says when it was read: {body}"
    );
}

// A run's channel is the CLI's and no route here serves it, so a journey that
// needs a reply, an attestation or a surface on a run this server reads
// makes it through the engine's own verb over the same run directory, exactly
// as `onepipeline reply`, `attest` and `surface` do, and reads what the
// server then serves.

/// The engine's paths for `run` under `root`.
fn run_paths(root: &Path, run: &str) -> onepipeline::views::RunPaths {
    onepipeline::views::RunPaths::under(root, run)
}

/// A receipt the engine answered a reply or an attestation with, as JSON.
fn receipt_json(receipt: &onepipeline::verbs::Receipt) -> Value {
    json!({ "receipt": receipt, "advice": receipt.advice })
}

/// `onepipeline reply RUN --as manager`: `envelope`, byte for byte, as the
/// manager's own ruling, under `correlation` where one is named. The manager's
/// because these are the planner's commands rather than words a person gave:
/// the engine holds a reply recorded as the user's to the acting session's
/// recorded user turns (`surface_records::answer` relays one).
fn engine_reply(
    root: &Path,
    run: &str,
    correlation: Option<&str>,
    envelope: &str,
) -> Result<Value, String> {
    let correlation = correlation
        .map(|token| {
            token
                .parse::<onemessagebus::Correlation>()
                .map_err(|refused| refused.to_string())
        })
        .transpose()?;
    onepipeline::verbs::reply_as(
        &run_paths(root, run),
        correlation.as_ref(),
        envelope,
        onepipeline::provenance::Provenance::Manager,
    )
    .map(|receipt| receipt_json(&receipt))
    .map_err(|refused| refused.to_string())
}

/// `onepipeline reply RUN FILE --as manager`, run as the pinned CLI in an
/// environment changed by `environment` — for a reply that waits on a live
/// driver under a reply timeout the journey names, which the engine reads off
/// its own process's environment. The receipt the CLI printed, as JSON. Every
/// caller is a `cfg(unix)` journey, so it is gated with them.
#[cfg(unix)]
fn cli_reply(
    root: &Path,
    run: &str,
    envelope: &str,
    environment: &[(&str, &str)],
) -> Result<Value, String> {
    let files = tempfile::tempdir().expect("the reply's envelope file");
    let path = files.path().join("reply.json");
    fs::write(&path, envelope).expect("the envelope");
    let output = sibling::run_with_env(
        root,
        Some(fixture_run::SESSION),
        &[
            "reply",
            run,
            path.to_str().expect("a UTF-8 path"),
            "--as",
            "manager",
        ],
        environment,
    );
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    let receipt: Value = serde_json::from_slice(&output.stdout).expect("the reply's receipt");
    Ok(json!({ "receipt": receipt }))
}

/// [`cli_reply`], run from `dir` — for a reply whose run reads its project, and
/// so how its repositories are classified, off the working directory the server
/// runs in.
#[cfg(unix)]
fn cli_reply_in(
    dir: &Path,
    root: &Path,
    run: &str,
    envelope: &str,
    environment: &[(&str, &str)],
) -> Result<Value, String> {
    let files = tempfile::tempdir().expect("the reply's envelope file");
    let path = files.path().join("reply.json");
    fs::write(&path, envelope).expect("the envelope");
    let output = std::process::Command::new(sibling::binary())
        .args([
            "reply",
            run,
            path.to_str().expect("a UTF-8 path"),
            "--as",
            "manager",
        ])
        .current_dir(dir)
        .env(onepipeline_ui::store::RUNS_DIR_ENV, root)
        .env(onepipeline_ui::cli::SESSION_ENV, fixture_run::SESSION)
        .env_remove(onepipeline::cli::WAKE_BUDGET_ENV)
        .envs(environment.iter().copied())
        .output()
        .expect("the provisioned onepipeline runs");
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    let receipt: Value = serde_json::from_slice(&output.stdout).expect("the reply's receipt");
    Ok(json!({ "receipt": receipt }))
}

/// `onepipeline attest RUN REF`.
fn engine_attest(root: &Path, run: &str, reference: &str) -> Result<Value, String> {
    onepipeline::verbs::attest(&run_paths(root, run), reference)
        .map(|receipt| receipt_json(&receipt))
        .map_err(|refused| refused.to_string())
}

/// `onepipeline surface RUN --kind KIND --message TEXT`.
fn engine_surface(root: &Path, run: &str, kind: &str, message: &str) -> u64 {
    let kind: onepipeline::channel::SurfaceKind = serde_json::from_value(json!(kind))
        .unwrap_or_else(|refused| panic!("the engine refuses the kind {kind:?}: {refused}"));
    onepipeline::verbs::surface(&run_paths(root, run), kind, message.to_owned())
        .unwrap_or_else(|refused| panic!("the engine refused the surface: {refused}"))
        .surface
}

#[test]
fn healthz_answers_without_reading_run_storage() {
    // Deliberately over an *empty* root: liveness must answer whether or not
    // there is anything to serve, which is the whole point of it not being
    // enveloped like the read routes.
    let serving = Serving::start(|_| {});
    let response = http::get(serving.address, "/healthz");
    assert_eq!(response.status, 200);
    // The release is read off the SDK this test binary links, not restated: a
    // pin move that left the served value behind fails here rather than telling
    // a host its engine and its reader are the same release when they are not.
    assert_eq!(
        response.json(),
        json!({ "status": "ok", "onepipeline_version": onepipeline::VERSION })
    );
    // And the release a host reads is the one the checked-in golden pins, so a
    // pin move reaches the wire and the golden in one change or fails here.
    let golden: Value = serde_json::from_str(include_str!("../fixtures/healthz.json"))
        .expect("tests/fixtures/healthz.json parses");
    assert_eq!(response.json(), golden);
}

#[test]
fn the_run_list_serves_every_recorded_run_with_its_session_attribution() {
    let serving = two_runs();
    let response = http::get(serving.address, "/api/v2/runs?include_settled=true");
    assert_eq!(response.status, 200);
    let body = response.json();
    assert_enveloped(&body);
    let runs = body["runs"].as_array().expect("runs is an array");
    assert_eq!(runs.len(), 2);
    let ids: Vec<&str> = runs
        .iter()
        .filter_map(|run| run["run_id"].as_str())
        .collect();
    assert_eq!(ids, vec![fixture_run::RUN_ID, fixture_run::OTHER_RUN_ID]);
    for run in runs {
        assert_eq!(run["state"], json!("settled"));
        assert_eq!(run["node_counts"]["done"], json!(2));
        // The raw launching session id is never served; the opaque key that
        // groups runs by their planner is.
        assert!(run["launch"]["session_key"].is_string(), "{run}");
        assert!(
            !body.to_string().contains(fixture_run::SESSION),
            "the raw launching session id reached the wire"
        );
    }
}

#[test]
fn the_run_list_leads_with_the_run_that_moved_most_recently() {
    // A reader arrives on the first row, so the order is the answer to "what am I
    // here to look at". The two fixture runs record the same instants, so the one
    // that progressed *after* them is what has to lead — which the SDK's own
    // id-ordered listing would bury alphabetically.
    let serving = Serving::start(|root| {
        fixture_run::write(root, fixture_run::OTHER_RUN_ID);
        let dir = fixture_run::write(root, fixture_run::RUN_ID);
        fixture_run::append(&dir, "node-ready", json!({}));
    });
    let body = http::get(serving.address, "/api/v2/runs?include_settled=true").json();
    let ids: Vec<&str> = body["runs"]
        .as_array()
        .expect("runs is an array")
        .iter()
        .filter_map(|run| run["run_id"].as_str())
        .collect();
    assert_eq!(
        ids,
        vec![fixture_run::RUN_ID, fixture_run::OTHER_RUN_ID],
        "the run that progressed last is not the one a reader lands on"
    );

    // And the page boundary is positional in that order rather than a comparison
    // on the id: the second page must be the row the first one did not serve,
    // even though its id sorts *before* the cursor's.
    let first = http::get(serving.address, "/api/v2/runs?include_settled=true&limit=1").json();
    let cursor = first["next_cursor"].as_str().expect("a cursor");
    assert_eq!(cursor, fixture_run::RUN_ID);
    let second = http::get(
        serving.address,
        &format!("/api/v2/runs?include_settled=true&cursor={cursor}"),
    )
    .json();
    assert_eq!(
        second["runs"][0]["run_id"],
        json!(fixture_run::OTHER_RUN_ID)
    );
}

#[test]
fn a_cursor_naming_a_run_that_has_gone_serves_the_list_from_its_start() {
    // A run can be swept between two pages, and a client holding that cursor must
    // still be able to read: serving nothing would strand it on a page it can
    // never turn, so the list restarts rather than ending.
    let serving = two_runs();
    let body = http::get(
        serving.address,
        "/api/v2/runs?include_settled=true&cursor=run-20260807-999999",
    )
    .json();
    assert_eq!(
        body["runs"].as_array().map(Vec::len),
        Some(2),
        "a stale cursor stranded the client instead of restarting the list"
    );
}

#[test]
fn a_run_with_no_journal_is_served_from_the_result_the_run_recorded() {
    // Nothing to fold, so the run's own recorded result is the only account there
    // is. It
    // must reach the list, the graph and the node telemetry as one derivation:
    // a row and the graph it opens describing different graphs is the
    // disagreement an operator actually saw.
    let serving = Serving::start(|root| {
        fixture_run::write_recorded_only(root, fixture_run::RECORDED_ONLY_RUN_ID);
    });
    let listed = http::get(serving.address, "/api/v2/runs?include_settled=true").json();
    let counts = &listed["runs"][0]["node_counts"];
    // Counted in the run's own words: a client renders a closed vocabulary, but a
    // count that silently renamed what the run wrote would hide it entirely.
    assert_eq!(counts["improvised"], json!(1), "{counts}");
    assert_eq!(counts["failed"], json!(1), "{counts}");

    let detail = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::RECORDED_ONLY_RUN_ID),
    )
    .json();
    let graph = &detail["graph"];
    // The word outside the vocabulary is served as `unknown` rather than passed
    // through — a client switches on this exhaustively and refuses the whole run
    // over a member it does not have — and never as a neighbouring meaning.
    assert_eq!(graph["node_status"][fixture_run::NODE_ID], json!("unknown"));
    assert_eq!(
        graph["node_status"][fixture_run::REVIEW_NODE_ID],
        json!("failed")
    );

    let nodes = detail["run"]["nodes"].as_array().expect("nodes");
    let review = nodes
        .iter()
        .find(|node| node["node"] == json!(fixture_run::REVIEW_NODE_ID))
        .expect("the failed node's telemetry");
    // How it failed, from the only classification a onepipeline journal carries:
    // the outcome word the run itself recorded.
    assert_eq!(review["failure"]["class"], json!("gate"));
    let converted = nodes
        .iter()
        .find(|node| node["node"] == json!(fixture_run::NODE_ID))
        .expect("the other node's telemetry");
    assert_eq!(converted["status"], json!("unknown"));
    // A status that is not a lost outcome is not a failure, whatever it says.
    assert!(converted.get("failure").is_none(), "{converted}");
}

#[test]
fn the_run_list_hides_settled_runs_unless_asked_for_them() {
    let serving = two_runs();
    let body = http::get(serving.address, "/api/v2/runs").json();
    assert_eq!(
        body["runs"].as_array().map(Vec::len),
        Some(0),
        "the list is a supervision surface; finished work is not what needs attention"
    );
}

#[test]
fn the_run_list_pages_by_opaque_cursor() {
    let serving = two_runs();
    let first = http::get(serving.address, "/api/v2/runs?include_settled=true&limit=1").json();
    assert_eq!(first["runs"].as_array().map(Vec::len), Some(1));
    let cursor = first["next_cursor"]
        .as_str()
        .expect("a continuation cursor");
    assert_eq!(cursor, fixture_run::RUN_ID);

    let second = http::get(
        serving.address,
        &format!("/api/v2/runs?include_settled=true&limit=1&cursor={cursor}"),
    )
    .json();
    assert_eq!(
        second["runs"][0]["run_id"],
        json!(fixture_run::OTHER_RUN_ID)
    );
    assert!(
        second["next_cursor"].is_null(),
        "the last page names no continuation"
    );
}

/// Every path template `contract::routes` declares, filled in for one run.
///
/// Driven off that constant rather than a list written here, so a route added to
/// the contract is a route this journey serves rather than one it forgets: the
/// `{...}` placeholders are the only thing filled in, and an unfilled one leaves
/// a path the server answers `404` for, which fails the assertion. The timeline
/// carries the one selection the contract makes required — a scope — because a
/// route answering `422` for a missing one has not been asked about the run.
///
/// Returned paired with the template each was built from, so a caller tells the
/// stream and the unenveloped liveness apart by that template rather than by a
/// string it spelled itself.
fn every_route_over(
    run: &str,
    node: &str,
    conversation: &str,
    artifact: &str,
) -> Vec<(&'static str, String)> {
    use onepipeline_ui::contract::routes;
    routes::TABLE
        .iter()
        // The routes that write to the run are driven by the journeys about
        // each verb, over runs built for what each one does; this is every
        // route a reader opens.
        .filter(|route| route.method == routes::Method::Get)
        // The human-item routes serve no run's records: they are host-wide,
        // served only over an engine sample bundle and the engine's
        // `unavailable` over a runs root like this one, and
        // `tests/e2e/human_items.rs` drives every one of them.
        .filter(|route| !route.path.starts_with(routes::HUMAN_ITEMS))
        // Outputs read the plan store, not the run; plan_outputs.rs drives
        // their SDK-owned response without the run projection's envelope.
        .filter(|route| route.path != routes::PROJECT_OUTPUTS)
        // A node's budgets need a change to a repository on GitHub, and the
        // commits' nodes need commits, neither of which this run recorded;
        // budgets.rs drives both.
        .filter(|route| ![routes::RUN_NODE_BUDGETS, routes::COMMIT_NODES].contains(&route.path))
        // Nor is there an llmlint result without the session it is asked by;
        // llmlint.rs drives it.
        .filter(|route| route.path != routes::RUN_LLMLINT)
        // Nor a change to files without a turn that made one; file_changes.rs
        // drives it.
        .filter(|route| route.path != routes::RUN_FILE_CHANGE)
        .map(|route| route.path)
        .map(|template| {
            let path = template
                .replace("{run}", run)
                .replace("{project}", &encoded(fixture_run::PLAN_PROJECT))
                .replace("{node}", fixture_run::NODE_ID)
                .replace(
                    "/conversations/{id}",
                    &format!("/conversations/{conversation}"),
                )
                .replace("/artifacts/{id}", &format!("/artifacts/{artifact}"));
            let path = match template {
                routes::RUN_TIMELINE | routes::RUN_TIMELINE_EVENTS => format!("{path}?scope=run"),
                // A node's own timeline, whole: there is no run-scoped stream.
                routes::RUN_TIMELINE_NODE_STREAM => {
                    format!("{path}?scope=node&node={node}")
                }
                _ => path,
            };
            (template, path)
        })
        .collect()
}

/// A node stream's body is its lines, opened by a start line and closed by an end
/// line, rather than an envelope.
fn assert_node_stream(body: &str, path: &str) {
    let lines: Vec<Value> = body
        .lines()
        .map(|line| serde_json::from_str(line).unwrap_or_else(|err| panic!("{path}: {err}")))
        .collect();
    assert_eq!(
        lines.first().map(|line| &line["kind"]),
        Some(&json!("start")),
        "{path}: {body}"
    );
    assert_eq!(
        lines.last().map(|line| &line["kind"]),
        Some(&json!("end")),
        "{path}: {body}"
    );
}

/// A project id as a client sends it on the wire: path-encoded, so the `:`
/// between the source and the native id reaches the route as `%3A`.
fn encoded(project: &str) -> String {
    project.replace(':', "%3A")
}

#[test]
fn a_private_github_home_with_a_public_destination_task_is_readable() {
    let serving = Serving::start(|root| {
        let run = root.join("github-private-home");
        fs::create_dir_all(&run).expect("the recorded run directory");
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/private-github-home");
        let home = fs::read_to_string(fixture.join("github-home.md")).expect("the GitHub home");
        assert!(
            home.contains(r#""onetaskgraph.classification":"private""#),
            "{home}"
        );
        assert!(
            home.contains(r#""tasks":[{"task":"board:I_3","projection":"site:I_7"}]"#),
            "{home}"
        );
        let projected: Value = serde_json::from_str(
            &fs::read_to_string(fixture.join("public-projection.json"))
                .expect("the public projection"),
        )
        .expect("the public projection is JSON");
        assert_eq!(projected["repository"], "owner/library", "{projected}");
        assert!(
            !projected.to_string().contains("onepipeline."),
            "{projected}"
        );
        for file in [
            "launch.json",
            "plan.json",
            "events.jsonl",
            "writeback-landed.json",
            "writeback-projections.jsonl",
        ] {
            fs::copy(fixture.join(file), run.join(file)).expect("copy the engine's record");
        }
    });
    let run = "github-private-home";
    let listed = http::get(serving.address, "/api/v2/runs?include_settled=true");
    assert_eq!(listed.status, 200, "{}", listed.body);
    let row = listed.json()["runs"]
        .as_array()
        .expect("runs")
        .iter()
        .find(|row| row["run_id"] == run)
        .cloned()
        .unwrap_or_else(|| panic!("the run is not listed: {}", listed.body));
    assert_eq!(row["project"], "board:plan", "{row}");
    let detail = http::get(serving.address, &format!("/api/v2/runs/{run}"));
    assert_eq!(detail.status, 200, "{}", detail.body);
    let detail = detail.json();
    assert_enveloped(&detail);
    assert_eq!(
        detail["graph"]["node_status"],
        json!({"anchor": "done", "examples": "parked"}),
        "{detail}"
    );
    // The anchor's settlement as the engine recorded it: merged on the private
    // repository's base, the parked public task settling nothing.
    assert_eq!(
        detail["graph"]["node_results"],
        json!({"anchor": {
            "kind": "agent",
            "status": "done",
            "completed": true,
            "outcome": "merged",
            "branch": "2/anchor",
        }}),
        "{detail}"
    );
    let results = http::get(serving.address, &format!("/api/v2/runs/{run}/results"));
    assert_eq!(results.status, 200, "{}", results.body);
    let results = results.json();
    assert_enveloped(&results);
    let rendered = results["rendered"].as_str().expect("the rendered results");
    assert!(
        rendered.contains("done (merged) — landed on its base"),
        "{rendered}"
    );
    let timeline = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/timeline?scope=run"),
    );
    assert_eq!(timeline.status, 200, "{}", timeline.body);
    let timeline = timeline.json();
    assert_enveloped(&timeline);
    let settled: Vec<Value> = timeline["spans"]
        .as_array()
        .expect("spans")
        .iter()
        .flat_map(|span| span["events"].as_array().cloned().unwrap_or_default())
        .filter(|event| event["kind"] == "node-settled")
        .collect();
    assert_eq!(settled.len(), 1, "{timeline}");
    assert_eq!(settled[0]["node_id"], "anchor", "{timeline}");
    assert_eq!(settled[0]["fields"]["status"], json!("done"), "{timeline}");
    assert_eq!(
        settled[0]["fields"]["outcome"],
        json!("merged"),
        "{timeline}"
    );
    let missing = http::get(serving.address, "/api/v2/runs/no-such-github-run");
    assert_eq!(missing.status, 404, "{}", missing.body);
}

#[test]
fn a_private_linear_home_with_a_public_destination_task_is_readable() {
    let serving = Serving::start(|root| {
        let run = root.join("linear-private-projections");
        fs::create_dir_all(&run).expect("the recorded run directory");
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/private-linear-home");
        let home = fs::read_to_string(fixture.join("linear-home.md")).expect("the Linear home");
        assert!(home.contains("onetaskgraph.public_projections"), "{home}");
        assert!(
            home.contains(r#""onetaskgraph.classification":"private""#),
            "{home}"
        );
        assert!(home.contains(r#""projection":"views:"#), "{home}");
        let view = fs::read_to_string(fixture.join("public-view.md")).expect("the public view");
        assert!(view.contains("examples"), "{view}");
        for file in [
            "launch.json",
            "plan.json",
            "events.jsonl",
            "writeback-landed.json",
            "writeback-projections.jsonl",
        ] {
            fs::copy(fixture.join(file), run.join(file)).expect("copy the engine's record");
        }
    });
    let run = "linear-private-projections";
    let listed = http::get(serving.address, "/api/v2/runs?include_settled=true");
    assert_eq!(listed.status, 200, "{}", listed.body);
    assert!(
        listed.json()["runs"]
            .as_array()
            .expect("runs")
            .iter()
            .any(|row| row["run_id"] == run),
        "{}",
        listed.body
    );
    for suffix in ["", "/timeline?scope=run", "/results"] {
        let response = http::get(serving.address, &format!("/api/v2/runs/{run}{suffix}"));
        assert_eq!(response.status, 200, "{}", response.body);
        assert_enveloped(&response.json());
    }
    let detail = http::get(serving.address, &format!("/api/v2/runs/{run}")).json();
    assert_eq!(
        detail["graph"]["node_status"]["examples"],
        json!("parked"),
        "{detail}"
    );
    let missing = http::get(serving.address, "/api/v2/runs/no-such-linear-run");
    assert_eq!(missing.status, 404, "{}", missing.body);
}

/// The native id of the Linear project [`a_linear_home_in_the_collapsed_block_is_read_through_the_linked_plugin`] launches.
#[cfg(unix)]
const LINEAR_HOME: &str = "5d1f0a3e-7c42-4b8e-9a61-2f8c3b9e4d70";
/// Its task written in the collapsed metadata block.
#[cfg(unix)]
const LINEAR_BLOCK_TASK: &str = "8a3c6e12-4f5b-4d27-b8e9-1c0d7a2f6b35";
/// Its task still holding the legacy comment slot.
#[cfg(unix)]
const LINEAR_SLOT_TASK: &str = "c47e9b20-1d8a-4f63-a5c2-9e3b0f7d1a84";

/// `content` ending in the collapsed block the linked `linear` plugin writes a Linear item's
/// metadata in: `+++ onetaskgraph metadata`, a blank line, the canonical JSON in one code span,
/// a blank line, `+++` — set off from the content by one blank line, with nothing after it.
///
/// A copy of the shape onetaskgraph 0.14.19's `docs/metadata.md` states, and of nothing the
/// plugin exports: the journey that reads it, below, is what goes red when the two drift.
#[cfg(unix)]
fn linear_metadata_block(content: &str, metadata: &Value) -> String {
    format!("{content}\n\n+++ onetaskgraph metadata\n\n`{metadata}`\n\n+++")
}

/// `content` ending in the one-line comment slot the plugin wrote before the collapsed block,
/// which `tests/fixtures/private-linear-home/linear-home.md` holds and reads still accept.
#[cfg(unix)]
fn linear_metadata_slot(content: &str, metadata: &Value) -> String {
    format!("{content}\n\n<!-- onetaskgraph.metadata `{metadata}` -->")
}

/// A task's long form as a planner writes one: what, why, and its acceptance criteria.
#[cfg(unix)]
fn linear_task_body(node: &str) -> String {
    format!("## What\nDo {node}.\n\n## Why\nSo the run can settle.\n\n## Acceptance criteria\n\n* {node} is done.")
}

/// A Linear-homed plan whose home and one task end in the collapsed metadata block and whose
/// other task still holds the legacy comment slot is launched by the pinned engine — the
/// release this crate links, reading the Linear items through the same `linear` plugin release
/// — over a loopback Linear, and the read API serves the run with every metadata-derived field
/// of all three: the plan's goal off the home, each task's node id, and each task's stored
/// settlement, continued rather than dispatched.
///
/// Each of those fields exists only in an item's metadata, so a store that read either spelling
/// as carrying none would launch a plan with no goal and no node ids — or refuse it — and the
/// API would answer none of what is asserted here.
// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] this read journey produces records with the pinned engine CLI already provisioned by this tier, then queries the real read API. It needs only that existing setup and a loopback socket; no additional host prerequisite or reusable expensive setup belongs behind another project edge.
#[cfg(unix)]
#[test]
fn a_linear_home_in_the_collapsed_block_is_read_through_the_linked_plugin() {
    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    // Start validates the dispatch graph even though a plan whose every task is continued
    // dispatches nothing.
    let graphs = dir.join("graphs");
    fs::create_dir_all(&graphs).expect("graph directory");
    fs::write(graphs.join("node-scope.yaml"),
        "version: 1\nname: node-scope\nmembers:\n  worker:\n    kind: oneharness\n    oneharness_config: oneharness.toml\n")
        .expect("the launch graph");
    fs::write(
        graphs.join("oneharness.toml"),
        "run_mode = \"fallback\"\nharnesses = [\"claude-code\"]\n",
    )
    .expect("the unused dispatch harness configuration");

    let goal = "Deliver the Linear plan";
    // Keys in canonical (sorted) order, as the plugin writes them.
    let settled = |branch: &str| json!({"branch": branch, "outcome": "merged", "status": "done"});
    // llmlint: ignore[e2e_not_mocked] Linear is the external tracker this journey may double: this repository holds no Linear credential and runs no live journey against it, so the loopback answers only the plugin's own `graphql` documents, refuses any other, and the engine, the linked plugin and the read API under test are all real.
    let linear = crate::linear_workspace::LinearWorkspace::start();
    linear.add_project(
        LINEAR_HOME,
        "Linear plan",
        &linear_metadata_block(
            "Ship the plan.",
            &json!({
                "onepipeline.concurrency": 1,
                "onepipeline.goal": {"text": goal},
                "onepipeline.schema_version": onepipeline::plan::PLAN_SCHEMA_VERSION,
            }),
        ),
    );
    linear.add_issue(
        LINEAR_BLOCK_TASK,
        LINEAR_HOME,
        "chore: anchor",
        &linear_metadata_block(
            &linear_task_body("anchor"),
            &json!({
                "onepipeline.id": "anchor",
                "onepipeline.persona": "engineer",
                "onepipeline.settlement": settled("lin/anchor"),
            }),
        ),
    );
    linear.add_issue(
        LINEAR_SLOT_TASK,
        LINEAR_HOME,
        "docs: examples",
        &linear_metadata_slot(
            &linear_task_body("examples"),
            &json!({
                "onepipeline.id": "examples",
                "onepipeline.persona": "engineer",
                "onepipeline.settlement": settled("lin/examples"),
            }),
        ),
    );
    fs::write(
        dir.join("onetaskgraph.yaml"),
        format!(
            "sources:\n  linear:\n    plugin: linear\n    config:\n      endpoint: {:?}\n      team: {}\n      api_key_env: LINEAR_API_KEY\n      status_mapping:\n        todo: Todo\n        done: Done\n",
            linear.endpoint,
            crate::linear_workspace::TEAM,
        ),
    )
    .expect("the store configuration");

    let project = format!("linear:{LINEAR_HOME}");
    let launched = provisioned_onepipeline_with_env(
        &root,
        &dir,
        &graphs.join("node-scope.yaml"),
        &[("LINEAR_API_KEY", "fixture-key")],
        &["start", &project, "--detach"],
    );
    let run = started_and_let_go(&root, &launched);
    {
        let held = linear.held();
        assert!(
            held.unexpected.is_empty(),
            "the plugin sent requests the loopback Linear does not answer: {:#?}",
            held.unexpected
        );
        // The engine's write-back of each settled task is the plugin writing the block itself,
        // so the helper above is held to the plugin's own bytes, not only to what it reads.
        for (issue, node) in [
            (LINEAR_BLOCK_TASK, "anchor"),
            (LINEAR_SLOT_TASK, "examples"),
        ] {
            let description = held
                .issues
                .iter()
                .find(|row| row["id"] == issue)
                .and_then(|row| row["description"].as_str())
                .expect("the task's description");
            let written: Value = serde_json::from_str(
                description
                    .split("\n\n+++ onetaskgraph metadata\n\n`")
                    .nth(1)
                    .and_then(|rest| rest.strip_suffix("`\n\n+++"))
                    .unwrap_or_else(|| {
                        panic!("{node} was not written in the block: {description}")
                    }),
            )
            .expect("the block's JSON");
            assert_eq!(written["onepipeline.id"], json!(node), "{description}");
            assert_eq!(
                description,
                linear_metadata_block(&linear_task_body(node), &written),
                "the plugin's block differs from the shape this journey writes"
            );
        }
    }

    let serving = Serving::start_in_as_with_env(
        workspace,
        fixture_run::SESSION,
        &[("LINEAR_API_KEY", "fixture-key")],
    );
    let listed = http::get(serving.address, "/api/v2/runs?include_settled=true");
    assert_eq!(listed.status, 200, "{}", listed.body);
    let row = listed.json()["runs"]
        .as_array()
        .expect("runs")
        .iter()
        .find(|row| row["run_id"] == json!(run))
        .cloned()
        .unwrap_or_else(|| panic!("the run is not listed: {}", listed.body));
    assert_eq!(row["project"], json!(project), "{row}");
    let detail = http::get(serving.address, &format!("/api/v2/runs/{run}"));
    assert_eq!(detail.status, 200, "{}", detail.body);
    let detail = detail.json();
    assert_enveloped(&detail);
    let plan = &detail["graph"]["plan"];
    assert_eq!(plan["goal"]["text"], json!(goal), "{detail}");
    let ids: Vec<&Value> = plan["tasks"]
        .as_array()
        .expect("the plan's tasks")
        .iter()
        .map(|task| &task["id"])
        .collect();
    assert_eq!(ids, [&json!("anchor"), &json!("examples")], "{detail}");
    assert_eq!(
        detail["graph"]["node_status"],
        json!({"anchor": "done", "examples": "done"}),
        "{detail}"
    );
    for (node, branch) in [("anchor", "lin/anchor"), ("examples", "lin/examples")] {
        let result = &detail["graph"]["node_results"][node];
        assert_eq!(result["status"], json!("done"), "{node}: {detail}");
        assert_eq!(result["outcome"], json!("merged"), "{node}: {detail}");
        assert_eq!(result["branch"], json!(branch), "{node}: {detail}");
    }
    let goals = http::get(serving.address, &format!("/api/v2/runs/{run}/goals"));
    assert_eq!(goals.status, 200, "{}", goals.body);
    assert!(goals.body.contains(goal), "{}", goals.body);
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]

#[test]
fn a_run_launched_from_a_plan_store_project_is_served_by_every_route() {
    // The shape every run this host launches now has, and the one an eleven-minor
    // behind engine dropped on sight: its `LaunchRecord` was
    // `deny_unknown_fields` with a required `plan`, so a record naming a project
    // instead did not deserialize and the run was not in the list at all.
    let serving = two_runs();

    // Read off disk first, so this journey cannot go on passing after the fixture
    // has quietly stopped being the shape it is about.
    let record: Value = serde_json::from_str(
        &fs::read_to_string(serving.run_dir(fixture_run::RUN_ID).join("launch.json"))
            .expect("the launch record"),
    )
    .expect("the launch record parses");
    assert_eq!(record["project"], json!(fixture_run::PLAN_PROJECT));
    assert!(
        record.get("plan").is_none(),
        "the run under test names no plan path: {record}"
    );

    // Listed — with `include_settled`, because this one is finished and the list
    // is a supervision surface.
    let listed = http::get(serving.address, "/api/v2/runs?include_settled=true").json();
    assert!(
        listed["runs"]
            .as_array()
            .expect("the rows")
            .iter()
            .any(|row| row["run_id"] == json!(fixture_run::RUN_ID)),
        "the run is in the list: {listed}"
    );

    // And served in full by every route that serves a run: a detail with its
    // graph, a timeline with spans, a transcript with turns, and the artifact's
    // own bytes.
    for (template, path) in every_route_over(
        fixture_run::RUN_ID,
        fixture_run::NODE_ID,
        fixture_run::CONVERSATION_ID,
        fixture_run::ARTIFACT_ID,
    ) {
        if template == onepipeline_ui::contract::routes::EVENTS {
            let mut stream = http::stream(serving.address, &path, None);
            assert_eq!(stream.status, 200, "{path}");
            let snapshot = stream.frames(1).remove(0).json();
            assert!(
                snapshot["runs"]
                    .as_array()
                    .expect("the snapshot's rows")
                    .iter()
                    .any(|row| row["run_id"] == json!(fixture_run::RUN_ID)),
                "{path} opens on a snapshot naming the run: {snapshot}"
            );
            continue;
        }
        let response = http::get(serving.address, &path);
        assert_eq!(response.status, 200, "{path}: {}", response.body);
        if template == onepipeline_ui::contract::routes::RUN_TIMELINE_NODE_STREAM {
            assert_node_stream(&response.body, &path);
        } else if template != onepipeline_ui::contract::routes::HEALTHZ {
            assert_enveloped(&response.json());
        }
    }

    let detail = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::RUN_ID),
    )
    .json();
    assert_eq!(detail["graph"]["run_id"], json!(fixture_run::RUN_ID));
    assert!(
        !detail["graph"]["node_states"]
            .as_object()
            .expect("the node states")
            .is_empty(),
        "the run is served whole, not as an empty shell: {detail}"
    );
    let timeline = http::get(
        serving.address,
        &format!("/api/v2/runs/{}/timeline?scope=run", fixture_run::RUN_ID),
    )
    .json();
    assert!(
        !timeline["spans"].as_array().expect("the spans").is_empty(),
        "{timeline}"
    );
    let conversation = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{}",
            fixture_run::RUN_ID,
            fixture_run::CONVERSATION_ID
        ),
    )
    .json();
    assert!(
        !conversation["conversation"]["turns"]
            .as_array()
            .expect("the turns")
            .is_empty(),
        "{conversation}"
    );
}

#[test]
fn every_launch_record_shape_this_reader_must_accept_is_listed() {
    // The launch record is the first thing read and the one thing that can stop a
    // run being read at all. Five shapes are on a real runs root — the plan path
    // the engine used to name, the project it names now, both across the change,
    // neither, and a key recorded by a build later than this one — and a reader
    // that refuses any of them serves an operator a list their run is missing
    // from, with nothing anywhere saying why.
    let mut shapes = Vec::new();
    let serving = Serving::start(|root| {
        shapes = fixture_run::write_launch_shapes(root);
    });
    assert_eq!(shapes.len(), 5, "every shape is written");

    let listed = http::get(serving.address, "/api/v2/runs?include_settled=true").json();
    let rows: Vec<&str> = listed["runs"]
        .as_array()
        .expect("the rows")
        .iter()
        .filter_map(|row| row["run_id"].as_str())
        .collect();
    for (run, shape) in &shapes {
        assert!(
            rows.contains(&run.as_str()),
            "a launch record carrying {shape} is not in the list: {listed}"
        );
        // And it opens, rather than being a row that answers nothing.
        let response = http::get(serving.address, &format!("/api/v2/runs/{run}"));
        assert_eq!(
            response.status, 200,
            "a launch record carrying {shape} does not open: {}",
            response.body
        );
        let detail = response.json();
        assert_enveloped(&detail);
        assert_eq!(detail["run"]["run_id"], json!(run.as_str()));
    }
}

#[test]
fn a_settled_node_serves_the_words_its_settlement_recorded() {
    // A card that says only "failed" tells a reader less than the run knows. The
    // two recorded texts mean different things — the lifecycle's own prose, and
    // what the dispatch reported — so both reach the wire, whether they came off
    // the settlement envelope or the run's own recorded result.
    let serving = Serving::start(|root| {
        fixture_run::write_live(root, fixture_run::RUN_ID);
    });
    let body = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::RUN_ID),
    )
    .json();
    let results = &body["graph"]["node_results"];

    // The fold keeps a node's status, outcome and branch but not the prose beside
    // them, so every one of these comes off the settlement envelope itself.
    let failed = &results[fixture_run::REPORTED_NODE_ID];
    assert_eq!(failed["detail"], json!("the profile did not finish"));
    assert_eq!(failed["error"], json!("profile exited non-zero"));
    assert_eq!(failed["exit_code"], json!(2));
    assert_eq!(failed["ok"], json!(false));

    let live = &results[fixture_run::SHIP_NODE_ID];
    assert_eq!(live["detail"], json!("the change request is open"));
    // Nothing recorded is nothing served: an absent field is not a null one.
    assert!(live.get("error").is_none(), "{live}");
}

#[test]
fn a_run_detail_serves_its_graph_plan_and_transcripts() {
    let serving = two_runs();
    let response = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::RUN_ID),
    );
    assert_eq!(response.status, 200);
    let body = response.json();
    assert_enveloped(&body);
    assert_eq!(body["run"]["run_id"], json!(fixture_run::RUN_ID));
    assert_eq!(body["run"]["last_event"], json!("node-settled"));

    let graph = &body["graph"];
    // One graph, not an array of rounds: nothing in a continuous engine batches
    // nodes, so there is one desired graph and one account of where it has got to.
    assert!(body.get("rounds").is_none(), "{body}");
    assert_eq!(graph["run_id"], json!(fixture_run::RUN_ID));
    assert!(graph.get("round").is_none(), "{graph}");
    // One status per plan task, so a client never invents one for a node.
    let tasks: Vec<&str> = graph["plan"]["tasks"]
        .as_array()
        .expect("tasks")
        .iter()
        .filter_map(|task| task["id"].as_str())
        .collect();
    assert_eq!(
        tasks,
        vec![fixture_run::NODE_ID, fixture_run::REVIEW_NODE_ID]
    );
    for task in &tasks {
        assert_eq!(graph["node_status"][*task], json!("done"), "{graph}");
    }
    assert_eq!(graph["result"]["state"], json!("complete"));
    assert!(graph["result"].get("round").is_none(), "{graph}");
    assert_eq!(
        graph["node_results"][fixture_run::NODE_ID]["pr"],
        json!("https://example.invalid/changes/1")
    );

    // One transcript per session the run relayed, and the pair each was run
    // under: the worker's own side, and the judge member that reviewed it. Beside
    // each sits the judge that supervised it, which no session relayed and only
    // that member's settled report records — the worker's by its attributed calls.
    let conversations = body["conversations"].as_array().expect("conversations");
    assert_eq!(conversations.len(), 4);
    assert_eq!(
        conversations[1]["conversation"]["id"],
        json!(format!("{}.judge", fixture_run::CONVERSATION_ID))
    );
    let conversations: Vec<&Value> = conversations
        .iter()
        .enumerate()
        .filter(|(at, _)| *at != 1)
        .map(|(_, document)| document)
        .collect();
    assert_eq!(
        conversations[0]["conversation"]["id"],
        json!(fixture_run::CONVERSATION_ID)
    );
    assert_eq!(
        conversations[0]["attribution"]["nodeId"],
        json!(fixture_run::NODE_ID)
    );
    assert_eq!(
        conversations[0]["attribution"]["transportRole"],
        json!("agent")
    );
    assert_eq!(
        conversations[1]["conversation"]["id"],
        json!(fixture_run::REVIEW_CONVERSATION_ID)
    );
    assert_eq!(
        conversations[1]["attribution"]["transportRole"],
        json!("judge")
    );
    assert_eq!(
        conversations[2]["conversation"]["id"],
        json!(fixture_run::REVIEW_JUDGE_CONVERSATION_ID)
    );
    assert_eq!(
        conversations[2]["attribution"]["parentConversationId"],
        json!(fixture_run::REVIEW_CONVERSATION_ID)
    );
}

#[test]
fn opting_out_of_transcripts_keeps_the_field_and_empties_it() {
    let serving = two_runs();
    let body = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}?include_conversations=false",
            fixture_run::RUN_ID
        ),
    )
    .json();
    assert_eq!(
        body["conversations"],
        json!([]),
        "the opt-out is a size lever, not a schema change"
    );
    assert!(body["graph"]["node_status"].is_object(), "{body}");
}

#[test]
fn a_run_nobody_recorded_is_a_not_found_in_the_error_contract() {
    let serving = two_runs();
    let response = http::get(serving.address, "/api/v2/runs/run-nobody-recorded");
    assert_eq!(response.status, 404);
    assert_eq!(
        response.json(),
        json!({
            "error": {
                "code": "run_not_found",
                "message": "no recorded run run-nobody-recorded",
            }
        })
    );
}

#[test]
fn a_run_id_that_could_traverse_the_root_never_reaches_storage() {
    let serving = two_runs();
    // Encoded, so it is one path segment on the wire and the router hands the
    // handler the raw `../` — which the identifier newtype is what refuses.
    let response = http::get(serving.address, "/api/v2/runs/..%2F..%2Fetc");
    assert_eq!(response.status, 422);
    let body = response.json();
    assert_eq!(body["error"]["code"], json!("invalid_run_id"));
    assert!(
        body["error"]["message"]
            .as_str()
            .is_some_and(|message| message.contains("ASCII letters")),
        "{body}"
    );
}

/// `dispatch_id` is the key a client sends back to ask about the dispatch, so
/// it is a validated identifier or it is absent. The key is derived by joining
/// the run and the node, and each is short enough on its own while the two
/// together overrun what an identifier may be — the run is still served, and the
/// span still groups its sessions, but it carries no id the contract's own
/// boundary would refuse.
#[test]
fn a_dispatch_whose_derived_key_is_too_long_to_name_is_served_without_one() {
    // Valid on its own: a run id may be 128 characters, and this is 120 of them.
    let long_run: String = format!("run-{}", "a".repeat(116));
    assert_eq!(long_run.len(), 120);
    let serving = Serving::start(|root| {
        fixture_run::write(root, &long_run);
        fixture_run::write(root, fixture_run::RUN_ID);
    });
    let dispatch = |run: &str| -> Value {
        let body = http::get(
            serving.address,
            &format!(
                "/api/v2/runs/{run}/timeline?scope=node&node={}",
                fixture_run::NODE_ID
            ),
        )
        .json();
        body["spans"]
            .as_array()
            .expect("spans")
            .iter()
            .find(|span| span["kind"] == "dispatch")
            .cloned()
            .expect("the node's dispatch")
    };

    let overrun = dispatch(&long_run);
    assert_eq!(overrun["node_id"], json!(fixture_run::NODE_ID));
    assert!(
        overrun.get("dispatch_id").is_none(),
        "served an id the route would refuse: {overrun}"
    );

    // The short run beside it is untouched: this omits the id it cannot form, it
    // does not stop the timeline naming the dispatches it can.
    let named = dispatch(fixture_run::RUN_ID);
    assert_eq!(
        named["dispatch_id"],
        json!(format!("{}.{}", fixture_run::RUN_ID, fixture_run::NODE_ID))
    );
}

#[test]
fn the_node_timeline_describes_the_dispatch_that_did_the_work() {
    let serving = two_runs();
    let response = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=node&node={}",
            fixture_run::RUN_ID,
            fixture_run::NODE_ID
        ),
    );
    assert_eq!(response.status, 200);
    let body = response.json();
    assert_enveloped(&body);
    assert_eq!(body["timeline_schema_version"], json!(20));
    let spans = body["spans"].as_array().expect("spans");
    let dispatch = spans
        .iter()
        .find(|span| span["kind"] == "dispatch")
        .expect("the node's dispatch");
    assert_eq!(
        dispatch["dispatch_id"],
        json!(format!("{}.{}", fixture_run::RUN_ID, fixture_run::NODE_ID)),
        "schema 10 names the dispatch its sessions belong to"
    );
    assert_eq!(dispatch["transport_role"], json!("agent"));
    assert_eq!(dispatch["agent_role"], json!("worker"));
    assert_eq!(dispatch["status"], json!("done"));
    assert_eq!(dispatch["parent_id"], json!("node.contract-interface"));

    // The count beside the node is the transcript a reader opens from it: one
    // relayed envelope, one turn, and the run's own total over every node.
    let detail = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::RUN_ID),
    )
    .json();
    let node = detail["run"]["nodes"]
        .as_array()
        .expect("nodes")
        .iter()
        .find(|row| row["node"] == json!(fixture_run::NODE_ID))
        .expect("the dispatched node");
    assert_eq!(node["turns"], json!(3));
    assert_eq!(
        node["turns"],
        json!(detail["conversations"][0]["conversation"]["turns"]
            .as_array()
            .map(Vec::len)
            .expect("the transcript's turns"))
    );
    assert_eq!(detail["run"]["turns"], json!(4));
}

/// A run's releases, over real HTTP: the join, the six records, and the wait a
/// person has to be told about.
///
/// The join is the whole of the first half. `onevcs` observes a release long after
/// the dispatch that produced the work has settled and outside any session of it,
/// so nothing stamps that envelope with a node — the fixture writes it with none,
/// exactly as a real one has none. A reading that joined on the envelope's label
/// would serve this key absent on every run in existence and pass every other
/// assertion about the shape of it, so what is asserted here is that the served
/// node item carries the release *and* that no record of the node is that
/// observation.
#[test]
fn a_nodes_item_carries_the_release_the_commit_it_landed_as_went_out_in() {
    let serving = two_runs();
    let detail = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::RUN_ID),
    )
    .json();
    let node = &detail["graph"]["node_results"][fixture_run::NODE_ID];
    assert_eq!(
        node["release"],
        json!({
            "identity": "github.com/nickderobertis/onepipeline-ui",
            "target": "crate",
            "style": "automated",
            "version": fixture_run::RELEASE_VERSION,
        }),
        "{node}"
    );
    // The same commit the node's own publication is served with, which is what the
    // two readings share and the only thing that joins them.
    assert_eq!(
        detail["node_details"][fixture_run::NODE_ID]["publication"]["commit"],
        json!(fixture_run::MERGE_SHA)
    );
    // Absent — not null — for the node beside it, which published nothing and was
    // released in nothing.
    assert!(
        detail["graph"]["node_results"][fixture_run::REVIEW_NODE_ID]
            .get("release")
            .is_none(),
        "{detail}"
    );

    // And no record labelled with that node is the observation it came from.
    let at_node = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=node&node={}",
            fixture_run::RUN_ID,
            fixture_run::NODE_ID
        ),
    )
    .json();
    let kinds = |body: &Value| -> Vec<String> {
        body["spans"]
            .as_array()
            .expect("spans")
            .iter()
            .flat_map(|span| span["events"].as_array().cloned().unwrap_or_default())
            .filter_map(|event| event["kind"].as_str().map(str::to_owned))
            .collect()
    };
    let labelled = kinds(&at_node);
    assert!(
        !labelled.iter().any(|kind| kind == "release-observed"),
        "the observation carries a node label after all, so this join proves nothing: {labelled:?}"
    );

    // Every one of the six reaches a reader, each carrying its own record's fields.
    let at_run = http::get(
        serving.address,
        &format!("/api/v2/runs/{}/timeline?scope=run", fixture_run::RUN_ID),
    )
    .json();
    let served = kinds(&at_run);
    for kind in [
        "release-probed",
        "release-acknowledged",
        "release-observed",
        "release-wait",
        "release-arrived",
        "release-adopted",
    ] {
        assert!(
            served.iter().any(|seen| seen == kind),
            "the run serves no {kind}: {served:?}"
        );
    }
    let events: Vec<Value> = at_run["spans"]
        .as_array()
        .expect("spans")
        .iter()
        .flat_map(|span| span["events"].as_array().cloned().unwrap_or_default())
        .collect();
    let of = |kind: &str| -> Value {
        events
            .iter()
            .find(|event| event["kind"] == json!(kind))
            .unwrap_or_else(|| panic!("no {kind} was served"))["release"]
            .clone()
    };
    // A probe names what it asked and what it was told, and no commit: it is a
    // question to a registry rather than a record of what a release carried.
    assert_eq!(of("release-probed")["outcome"], json!("released"));
    assert_eq!(of("release-probed")["elapsed_ms"], json!(412));
    assert!(of("release-probed").get("landing_commit").is_none());
    // An acknowledgement names the person, because a human step has one.
    assert_eq!(
        of("release-acknowledged")["actor"],
        json!("a-recording-host")
    );
    assert_eq!(of("release-acknowledged")["superseded"], json!(false));
    // And the wait tells the two apart: only the entry a person owes carries the
    // action they have to perform.
    let awaiting = of("release-wait")["awaiting"].clone();
    let awaiting = awaiting.as_array().expect("the entries a node is held on");
    assert_eq!(
        awaiting
            .iter()
            .map(|entry| (entry["style"].clone(), entry.get("action").cloned()))
            .collect::<Vec<_>>(),
        vec![
            (json!("automated"), None),
            (
                json!("human-step"),
                Some(json!(fixture_run::HUMAN_RELEASE_ACTION))
            ),
        ]
    );
    assert_eq!(
        of("release-adopted")["versions"]
            .as_array()
            .map(Vec::len)
            .expect("the versions an adoption wrote"),
        2
    );
}

/// What a reader is served when a producer wrote a release record badly.
///
/// A read surface reads what a producer wrote, and every one of these is a
/// plausible near-miss rather than nonsense: a release nobody named a version
/// for, a record whose every field is blank, a wait that names nothing it waits
/// on, a wait that began at a word rather than an instant, and adopted versions
/// each missing one of the three things a version is. The rule in each case is
/// the same — a field a producer left blank has said nothing, and absent is what
/// nothing is — and what makes it worth a journey is that the alternative is
/// visible: an empty release object reaches a reader as a heading over a blank
/// panel, and a `since` that no client can parse fails the *whole* timeline over
/// one entry.
#[test]
fn a_release_record_a_producer_wrote_badly_is_served_as_the_nothing_it_said() {
    let serving = Serving::start(|root| {
        fixture_run::write_malformed_releases(root, fixture_run::MALFORMED_RELEASE_RUN_ID);
    });
    let detail = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::MALFORMED_RELEASE_RUN_ID),
    )
    .json();
    // The node landed, and a release names that commit — but it names no version,
    // so there is no release to serve rather than a release nobody could install.
    assert_eq!(
        detail["node_details"][fixture_run::NODE_ID]["publication"]["commit"],
        json!(fixture_run::MERGE_SHA)
    );
    let node = &detail["graph"]["node_results"][fixture_run::NODE_ID];
    assert!(node.get("release").is_none(), "{node}");

    let timeline = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=node&node={}",
            fixture_run::MALFORMED_RELEASE_RUN_ID,
            fixture_run::NODE_ID
        ),
    )
    .json();
    let events: Vec<Value> = timeline["spans"]
        .as_array()
        .expect("spans")
        .iter()
        .flat_map(|span| span["events"].as_array().cloned().unwrap_or_default())
        .collect();
    let of_kind = |kind: &str| -> Vec<&Value> {
        events
            .iter()
            .filter(|event| event["kind"] == json!(kind))
            .collect()
    };
    // Both records really reached the timeline; what is asserted below is what
    // each carries, not that either went missing.
    let waits = of_kind("release-wait");
    assert_eq!(waits.len(), 2, "{events:?}");
    // A wait naming nothing it is held on says nothing at all, so the whole key
    // is absent — never an empty object, which reads as a node held on nothing.
    assert!(waits[0].get("release").is_none(), "{:?}", waits[0]);
    // The one beside it began at a word rather than an instant. Every other field
    // it filled is served; the stamp is not, because the wire types it as one and
    // a client that types it would refuse this whole timeline over the entry.
    let entry = &waits[1]["release"]["awaiting"][0];
    assert_eq!(entry["dep"], json!("sdk"));
    assert_eq!(entry["style"], json!("automated"));
    assert_eq!(entry["last_answer"], json!("not-released"));
    assert!(entry.get("since").is_none(), "{entry}");
    // A record whose every field is blank is a record that said nothing.
    let arrived = of_kind("release-arrived");
    assert_eq!(arrived.len(), 1);
    assert!(arrived[0].get("release").is_none(), "{:?}", arrived[0]);
    // And an adoption keeps the one thing it did say. Each version entry is
    // missing one of the three a version is, so none is served — while the
    // delivery, which the record did name, still is.
    let adopted = of_kind("release-adopted");
    assert_eq!(adopted.len(), 1);
    assert_eq!(adopted[0]["release"]["delivery"], json!("next"));
    assert!(
        adopted[0]["release"].get("versions").is_none(),
        "{:?}",
        adopted[0]
    );
}

#[test]
fn the_run_timeline_covers_the_run_and_the_nodes_under_it() {
    let serving = two_runs();
    let body = http::get(
        serving.address,
        &format!("/api/v2/runs/{}/timeline?scope=run", fixture_run::RUN_ID),
    )
    .json();
    let spans = body["spans"].as_array().expect("spans");
    // One root span, and it is the run: nothing batches nodes, so there is no
    // stack of rounds above them and no span carries one.
    let roots: Vec<&Value> = spans.iter().filter(|span| span["kind"] == "run").collect();
    assert_eq!(roots.len(), 1, "{spans:?}");
    let run = roots[0];
    assert_eq!(run["id"], json!(format!("run.{}", fixture_run::RUN_ID)));
    assert_eq!(run["ended_at"], json!("2026-08-07T12:00:30.000Z"));
    assert!(
        spans.iter().all(|span| span.get("round").is_none()),
        "a span still carries a round: {spans:?}"
    );
    let nodes: Vec<&str> = spans
        .iter()
        .filter(|span| span["kind"] == "node")
        .filter_map(|span| span["node_id"].as_str())
        .collect();
    assert_eq!(
        nodes,
        vec![fixture_run::NODE_ID, fixture_run::REVIEW_NODE_ID]
    );
    for span in spans.iter().filter(|span| span["kind"] == "node") {
        assert_eq!(span["parent_id"], run["id"]);
        assert_eq!(
            span["id"],
            json!(format!(
                "node.{}",
                span["node_id"].as_str().expect("a node")
            ))
        );
    }
}

/// A server over the run whose scheduler recorded why each node was waiting.
fn held() -> Serving {
    Serving::start(|root| {
        fixture_run::write_held(root, fixture_run::HELD_RUN_ID);
        // Beside it, a run recorded before the engine wrote any of those records:
        // the same server, the same request, and the gap it always showed.
        fixture_run::write(root, fixture_run::RUN_ID);
    })
}

/// One node's spans of that run, at the scope an operator opens the node in.
fn held_node_spans(serving: &Serving, node: &str) -> Vec<Value> {
    http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=node&node={node}",
            fixture_run::HELD_RUN_ID
        ),
    )
    .json()["spans"]
        .as_array()
        .expect("spans")
        .clone()
}

/// Every `queued` span among those served, in the order the run recorded them.
fn queued_spans(spans: &[Value]) -> Vec<&Value> {
    spans
        .iter()
        .filter(|span| span["kind"] == "queued")
        .collect()
}

#[test]
fn a_node_behind_running_work_is_served_a_span_per_hold_the_engine_recorded() {
    let serving = held();
    let spans = held_node_spans(&serving, fixture_run::HELD_BEHIND_NODE_ID);
    let queued = queued_spans(&spans);

    // Three holds, because three times the answer to "what is ahead of it"
    // changed — and not one bar naming whatever was ahead of it first.
    assert_eq!(queued.len(), 3, "{spans:?}");
    let ahead: Vec<Vec<&str>> = queued
        .iter()
        .map(|span| {
            span["reasons"][0]["ahead"]
                .as_array()
                .expect("the dispatches ahead of it")
                .iter()
                .map(|node| node.as_str().expect("a node id"))
                .collect()
        })
        .collect();
    assert_eq!(
        ahead,
        vec![
            fixture_run::HELD_AHEAD.to_vec(),
            fixture_run::HELD_AHEAD[1..].to_vec(),
            fixture_run::HELD_AHEAD[2..].to_vec(),
        ],
        "{queued:?}"
    );
    for span in &queued {
        assert_eq!(span["reasons"][0]["kind"], json!("concurrency"));
        assert_eq!(span["reasons"][0]["limit"], json!(3));
        assert_eq!(
            span["parent_id"],
            json!(format!("node.{}", fixture_run::HELD_BEHIND_NODE_ID))
        );
        assert_eq!(
            span["node_id"],
            json!(fixture_run::HELD_BEHIND_NODE_ID),
            "{span}"
        );
    }

    // Each closes where the next one opens, and the last one closes where the
    // hold cleared — which is a tenth of a second before the dispatch.
    let bounds: Vec<(&str, &str)> = queued
        .iter()
        .map(|span| {
            (
                span["started_at"].as_str().expect("a start"),
                span["ended_at"].as_str().expect("an end"),
            )
        })
        .collect();
    assert_eq!(
        bounds,
        vec![
            ("2026-08-07T12:00:04.100Z", "2026-08-07T12:00:10.100Z"),
            ("2026-08-07T12:00:10.100Z", "2026-08-07T12:00:20.100Z"),
            ("2026-08-07T12:00:20.100Z", "2026-08-07T12:00:30.100Z"),
        ]
    );
    let dispatch = spans
        .iter()
        .find(|span| span["kind"] == "dispatch")
        .map(|span| span["started_at"].clone());
    assert!(
        dispatch.is_none() || dispatch.as_ref().and_then(Value::as_str) > Some(bounds[2].1),
        "the queue cleared after the dispatch it was holding: {spans:?}"
    );
}

#[test]
fn a_node_held_by_more_than_one_thing_names_each_of_them() {
    let serving = held();
    let spans = held_node_spans(&serving, fixture_run::HELD_MANY_NODE_ID);
    let queued = queued_spans(&spans);
    assert_eq!(queued.len(), 2, "{spans:?}");

    // Two reasons in one span: an unsettled dependency and the decision point
    // holding the subtree, each with its own kind's own fields, so a reader tells
    // "held by two things" from "held by one" off the array alone.
    let both = queued[0]["reasons"].as_array().expect("the reasons");
    assert_eq!(both.len(), 2, "{}", queued[0]);
    assert_eq!(
        both[0],
        json!({ "kind": "dependencies", "blocking": [fixture_run::HELD_AHEAD[0]] })
    );
    assert_eq!(
        both[1],
        json!({ "kind": "decision", "reference": fixture_run::HELD_DECISION_REFERENCE })
    );

    // And then one: a release nobody has published, which is neither of the
    // other two and is drawn as neither.
    assert_eq!(
        queued[1]["reasons"],
        json!([{ "kind": "release", "awaiting": [fixture_run::HELD_RELEASE_DEP] }])
    );
    // Nothing said the hold cleared, so the span is left open rather than closed
    // at an instant this crate invented.
    assert_eq!(queued[1]["ended_at"], Value::Null, "{}", queued[1]);
}

#[test]
fn a_hold_whose_reasons_this_build_cannot_read_is_served_as_no_span_at_all() {
    let serving = held();
    let spans = held_node_spans(&serving, fixture_run::HELD_UNREADABLE_NODE_ID);
    assert!(
        queued_spans(&spans).is_empty(),
        "a hold naming nothing was drawn as an explanation: {spans:?}"
    );
    // The same server, the same run: a hold this build *can* read is a span, so
    // the absence above is this crate declining to draw one rather than nothing
    // being drawn at all.
    assert!(
        !queued_spans(&held_node_spans(&serving, fixture_run::HELD_BEHIND_NODE_ID)).is_empty(),
        "no queued span was served for any node, so this proves nothing"
    );
    // The record itself is still an event of the node, so the reader who wants it
    // has it — it is only the *span* that is withheld.
    let node = span_named(
        &spans,
        &format!("node.{}", fixture_run::HELD_UNREADABLE_NODE_ID),
    );
    assert!(
        node["events"]
            .as_array()
            .expect("events")
            .iter()
            .any(|event| event["kind"] == "node-held"),
        "{node}"
    );
}

#[test]
fn a_run_recorded_before_the_engine_wrote_a_hold_is_served_with_no_invented_span() {
    let serving = held();
    // The run beside it on the same server does record holds and is served them,
    // so what follows is about the historical store rather than about a server
    // that draws no queued span for anything.
    assert!(
        !queued_spans(&held_node_spans(&serving, fixture_run::HELD_BEHIND_NODE_ID)).is_empty(),
        "no queued span was served for any node, so this proves nothing"
    );
    for scope in [
        "scope=run".to_owned(),
        format!("scope=node&node={}", fixture_run::NODE_ID),
    ] {
        let body = http::get(
            serving.address,
            &format!("/api/v2/runs/{}/timeline?{scope}", fixture_run::RUN_ID),
        )
        .json();
        let spans = body["spans"].as_array().expect("spans");
        assert!(
            queued_spans(spans).is_empty(),
            "a run that recorded no hold was served one: {spans:?}"
        );
        assert!(
            spans.iter().all(|span| span.get("reasons").is_none()),
            "a span that is not a hold carries hold reasons: {spans:?}"
        );
    }
}

#[test]
fn the_run_scope_timeline_carries_every_nodes_queue_under_that_node() {
    let serving = held();
    let spans = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=run",
            fixture_run::HELD_RUN_ID
        ),
    )
    .json()["spans"]
        .as_array()
        .expect("spans")
        .clone();
    let queued = queued_spans(&spans);
    assert_eq!(queued.len(), 5, "{spans:?}");
    for span in &queued {
        let node = span["node_id"].as_str().expect("a node");
        assert_eq!(span["parent_id"], json!(format!("node.{node}")), "{span}");
    }
}

/// A server over the run whose lanes ran one after another.
fn lanes() -> Serving {
    Serving::start(|root| {
        fixture_run::write_lanes(root, fixture_run::LANES_RUN_ID);
    })
}

/// One node's spans, as an operator opening that node reads them.
fn node_spans(serving: &Serving, node: &str) -> Vec<Value> {
    node_spans_of(serving, fixture_run::LANES_RUN_ID, node)
}

/// The same, for a node of `run`.
fn node_spans_of(serving: &Serving, run: &str, node: &str) -> Vec<Value> {
    http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/timeline?scope=node&node={node}"),
    )
    .json()["spans"]
        .as_array()
        .expect("spans")
        .clone()
}

fn span_named<'a>(spans: &'a [Value], id: &str) -> &'a Value {
    spans
        .iter()
        .find(|span| span["id"] == json!(id))
        .unwrap_or_else(|| panic!("no span `{id}` among {spans:?}"))
}

#[test]
fn each_session_of_a_re_asked_node_is_served_over_its_own_records() {
    let serving = lanes();
    let spans = node_spans(&serving, fixture_run::RETRIED_NODE_ID);

    // Redispatch proves the first session stopped, but adds none of the gap
    // between its last record and the replacement session to its work.
    let abandoned = span_named(
        &spans,
        &format!("dispatch.{}", fixture_run::RETRIED_FIRST_CONVERSATION_ID),
    );
    assert_eq!(abandoned["started_at"], json!("2026-08-07T12:00:02.000Z"));
    assert_eq!(abandoned["ended_at"], json!("2026-08-07T12:00:03.000Z"));

    // And the attempt that did the work, from the `node-dispatched` that asked
    // for it, which the run ended itself.
    let ran = span_named(
        &spans,
        &format!("dispatch.{}", fixture_run::RETRIED_SECOND_CONVERSATION_ID),
    );
    assert_eq!(ran["started_at"], json!("2026-08-07T12:01:01.000Z"));
    assert_eq!(ran["ended_at"], json!("2026-08-07T12:01:30.000Z"));

    // The two attempts of one node no longer read as having run over one window,
    // which is the whole of what a reader opens a node's timeline to see.
    assert_ne!(abandoned["started_at"], ran["started_at"]);
    assert!(
        abandoned["ended_at"].as_str() <= ran["started_at"].as_str(),
        "the attempts overlap: {abandoned} then {ran}"
    );
    // The node above them still spans all of them: it is the node's window, and
    // it is the only span that is.
    let node = span_named(&spans, &format!("node.{}", fixture_run::RETRIED_NODE_ID));
    assert_eq!(node["started_at"], json!("2026-08-07T12:00:01.000Z"));
    assert_eq!(node["ended_at"], json!("2026-08-07T12:01:31.000Z"));
}

#[test]
fn a_lifecycle_nodes_lanes_are_each_served_over_the_attempt_that_ran_them() {
    let serving = lanes();
    let spans = node_spans(&serving, fixture_run::DRAFTED_NODE_ID);

    let worked = span_named(
        &spans,
        &format!("dispatch.{}", fixture_run::DRAFTED_WORK_CONVERSATION_ID),
    );
    let drafted = span_named(
        &spans,
        &format!("dispatch.{}", fixture_run::DRAFTED_DRAFTING_CONVERSATION_ID),
    );
    let published = span_named(
        &spans,
        &format!("publication.{}", fixture_run::DRAFTED_NODE_ID),
    );

    // The attempt is the unit a session is bracketed by, and this node had one:
    // both of the members it ran in sequence open at the `node-dispatched` that
    // asked for them, and each closes where the run said that member was over.
    // Each session opens on its own first record, including the drafter that
    // started after the worker ended.
    assert_eq!(worked["started_at"], json!("2026-08-07T12:02:02.000Z"));
    assert_eq!(worked["ended_at"], json!("2026-08-07T12:20:00.000Z"));
    assert_eq!(drafted["started_at"], json!("2026-08-07T12:20:01.000Z"));
    assert_eq!(drafted["ended_at"], json!("2026-08-07T12:20:40.000Z"));
    // The publication opens at the gate rather than at 12:02:01, where `onevcs`
    // cut the worktree the worker then spent eighteen minutes on.
    assert_eq!(published["started_at"], json!("2026-08-07T12:20:41.000Z"));
    assert_eq!(published["ended_at"], json!("2026-08-07T12:21:35.000Z"));
    assert_eq!(published["status"], json!("merged"));

    // And the node's own window is still wider than any lane under it, which is
    // what says the bounds served are the attempt's rather than the node's.
    let node = span_named(&spans, &format!("node.{}", fixture_run::DRAFTED_NODE_ID));
    assert_eq!(node["ended_at"], json!("2026-08-07T12:21:37.000Z"));
    for lane in [worked, drafted, published] {
        assert!(
            lane["ended_at"].as_str() < node["ended_at"].as_str(),
            "a lane was given the node's own end: {lane}"
        );
    }
}

#[test]
fn a_session_the_graph_lost_and_one_whose_worktree_went_each_end_where_that_happened() {
    let serving = lanes();

    // The member died mid-turn. Three records could have ended this session and
    // the graph's own is the earliest: not the worktree going away ten seconds
    // later, and not the run's settlement of the node after that.
    let lost = node_spans(&serving, fixture_run::DIED_NODE_ID);
    let died = span_named(
        &lost,
        &format!("dispatch.{}", fixture_run::DIED_CONVERSATION_ID),
    );
    assert_eq!(died["started_at"], json!("2026-08-07T12:05:01.000Z"));
    assert_eq!(died["ended_at"], json!("2026-08-07T12:05:30.000Z"));
    assert!(
        died["ended_at"].as_str()
            < span_named(&lost, &format!("node.{}", fixture_run::DIED_NODE_ID))["ended_at"]
                .as_str(),
        "the session outlived the record that ended it: {died}"
    );

    // And a session the graph never ended at all: the worktree being reclaimed
    // is the only thing that says when it stopped, so that is the end it carries
    // — ahead of the node's own settlement a second later.
    let taken = node_spans(&serving, fixture_run::RECLAIMED_NODE_ID);
    let reclaimed = span_named(
        &taken,
        &format!("dispatch.{}", fixture_run::RECLAIMED_CONVERSATION_ID),
    );
    assert_eq!(reclaimed["started_at"], json!("2026-08-07T12:06:02.000Z"));
    assert_eq!(reclaimed["ended_at"], json!("2026-08-07T12:06:03.000Z"));
    assert_eq!(
        span_named(&taken, &format!("node.{}", fixture_run::RECLAIMED_NODE_ID))["ended_at"],
        json!("2026-08-07T12:06:31.000Z")
    );
}

#[test]
fn a_session_is_read_in_the_category_the_run_named_its_member() {
    let serving = lanes();
    // A persona this host invented and `agentRoleSchema` has no word for. The
    // member beside it is what says the session was ordinary worker work.
    for (node, session) in [
        (
            fixture_run::RETRIED_NODE_ID,
            fixture_run::RETRIED_SECOND_CONVERSATION_ID,
        ),
        (
            fixture_run::REFUSED_NODE_ID,
            fixture_run::REFUSED_CONVERSATION_ID,
        ),
    ] {
        let spans = node_spans(&serving, node);
        let dispatch = span_named(&spans, &format!("dispatch.{session}"));
        assert_eq!(dispatch["agent_role"], json!("worker"), "{dispatch}");
    }
    let drafting = node_spans(&serving, fixture_run::DRAFTED_NODE_ID);
    assert_eq!(
        span_named(
            &drafting,
            &format!("dispatch.{}", fixture_run::DRAFTED_DRAFTING_CONVERSATION_ID)
        )["agent_role"],
        json!("pr-author")
    );

    // The run's own observer, at no node: `monitor` is the member the observer
    // graph declared, and it is served under that word — not mapped onto a lane
    // this crate kept, because it keeps none.
    let run = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=run",
            fixture_run::LANES_RUN_ID
        ),
    )
    .json();
    let spans = run["spans"].as_array().expect("spans").clone();
    let watching = span_named(
        &spans,
        &format!("run-session.{}", fixture_run::WATCHING_CONVERSATION_ID),
    );
    assert_eq!(watching["agent_role"], json!("monitor"));
    // And every word that reached the wire is one a graph of this run declared —
    // the observer's two members, the node graphs' worker and the drafting
    // graph's author — rather than one this crate knows.
    for span in &spans {
        if let Some(role) = span.get("agent_role").and_then(Value::as_str) {
            assert!(
                ["monitor", "check-in", "worker", "pr-author"].contains(&role),
                "`{role}` is a word no graph of this run declared: {span}"
            );
        }
    }
}

#[test]
fn a_member_no_graph_declared_is_not_read_off_the_persona_beside_it() {
    let serving = lanes();

    // A session the graph stamped `reviewer`, a member no graph of this run
    // declared, beside the one persona that reads like a member — the literal
    // word `pr-author`, which the drafting graph does declare and which is what
    // a host really dispatches a drafting turn under. The run said what this
    // session was and said something its own declarations cannot vouch for, so
    // no role is served: answering with the persona would put a *style* over
    // the run's own word for it, and serve a drafting lane for a session that
    // was not one.
    let spans = node_spans(&serving, fixture_run::UNNAMED_NODE_ID);
    let dispatch = span_named(
        &spans,
        &format!("dispatch.{}", fixture_run::UNNAMED_CONVERSATION_ID),
    );
    assert!(
        dispatch.get("agent_role").is_none(),
        "a member this wire has no word for was read off its persona: {dispatch}"
    );
    // The span itself is served in full: what the run recorded about *when* the
    // session ran is not in doubt, only what to call it.
    assert_eq!(dispatch["started_at"], json!("2026-08-07T12:07:01.000Z"));
    assert_eq!(dispatch["ended_at"], json!("2026-08-07T12:07:30.000Z"));

    let run = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=run",
            fixture_run::LANES_RUN_ID
        ),
    )
    .json()["spans"]
        .as_array()
        .expect("spans")
        .clone();
    // The node is still in the graph-level reading — it ran, and the reader can
    // see it — and it is in no category, rather than in the drafting one.
    assert!(
        run.iter()
            .any(|span| span["id"] == json!(format!("node.{}", fixture_run::UNNAMED_NODE_ID))),
        "the node itself went missing: {run:?}"
    );
    for span in &run {
        if span["node_id"] == json!(fixture_run::UNNAMED_NODE_ID) {
            assert!(
                span.get("agent_role").is_none(),
                "an unreadable member reached a category: {span}"
            );
        }
    }

    // And the other half of the same rule, which the member is only ever read
    // *ahead* of: a record that stamped no member at all is still read by the
    // persona it ran under — where a graph of this run declared that word as a
    // member, which the observer graph's `check-in` is. This dispatch relayed
    // no session, so its `node-dispatched` — persona `check-in`, no member — is
    // the whole of what the run said about it.
    let silent = node_spans(&serving, fixture_run::SILENT_NODE_ID);
    let only = span_named(
        &silent,
        &format!("dispatch.{}", fixture_run::SILENT_NODE_ID),
    );
    assert_eq!(only["agent_role"], json!("check-in"), "{only}");
    assert_eq!(
        span_named(
            &run,
            &format!("rollup.{}.agent.check-in", fixture_run::SILENT_NODE_ID)
        )["agent_role"],
        json!("check-in")
    );
}

/// A run whose graphs named their members with words nothing here knows.
fn named_members() -> Serving {
    Serving::start(|root| {
        fixture_run::write_named_members(root, fixture_run::NAMED_RUN_ID);
    })
}

/// The `agent_role` a span carries, or `None` where it carries none.
fn role_of(span: &Value) -> Option<&str> {
    span.get("agent_role").and_then(Value::as_str)
}

#[test]
fn a_member_is_served_under_the_word_the_runs_own_graphs_declared_it_as() {
    let serving = named_members();

    // The run's own observers, at no node: `ticker` and `sentinel` are the
    // members the observer graph declared, and each is served under exactly
    // that word — in the order the run relayed them, which is not the alphabet's.
    let run = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=run",
            fixture_run::NAMED_RUN_ID
        ),
    )
    .json();
    let spans = run["spans"].as_array().expect("spans").clone();
    let watching: Vec<(&str, Option<&str>)> = spans
        .iter()
        .filter(|span| span["kind"] == "dispatch" && span.get("node_id").is_none())
        .map(|span| (span["label"].as_str().expect("a label"), role_of(span)))
        .collect();
    assert_eq!(
        watching,
        vec![
            (fixture_run::TICKER_CONVERSATION_ID, Some("ticker")),
            (fixture_run::SENTINEL_CONVERSATION_ID, Some("sentinel")),
        ]
    );

    // A node graph's member, the same way: the session was stamped `drafter`
    // and its graph declared one, so `drafter` is what it is served as — on the
    // node's own dispatch span, on the run-scope category standing for it, and
    // on the detail's session link and conversation alike.
    let drafted = node_spans_of(
        &serving,
        fixture_run::NAMED_RUN_ID,
        fixture_run::DRAFTED_BY_NAME_NODE_ID,
    );
    let dispatch = span_named(
        &drafted,
        &format!("dispatch.{}", fixture_run::DRAFTER_CONVERSATION_ID),
    );
    assert_eq!(dispatch["agent_role"], json!("drafter"), "{dispatch}");
    assert_eq!(dispatch["transport_role"], json!("agent"));
    let rollup = span_named(
        &spans,
        &format!(
            "rollup.{}.agent.drafter",
            fixture_run::DRAFTED_BY_NAME_NODE_ID
        ),
    );
    assert_eq!(rollup["agent_role"], json!("drafter"));

    let detail = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}?include_conversations=true",
            fixture_run::NAMED_RUN_ID
        ),
    )
    .json();
    let node = detail["run"]["nodes"]
        .as_array()
        .expect("nodes")
        .iter()
        .find(|node| node["node"] == json!(fixture_run::DRAFTED_BY_NAME_NODE_ID))
        .expect("the drafted node");
    assert_eq!(
        node["sessions"][0]["agent_role"],
        json!("drafter"),
        "{node}"
    );
    let conversation = detail["conversations"]
        .as_array()
        .expect("conversations")
        .iter()
        .find(|document| {
            document["conversation"]["id"] == json!(fixture_run::DRAFTER_CONVERSATION_ID)
        })
        .expect("the drafter's conversation");
    assert_eq!(conversation["attribution"]["agentRole"], json!("drafter"));

    // And every word that reached the wire is one a graph of this run declared.
    for span in &spans {
        if let Some(role) = role_of(span) {
            assert!(
                ["ticker", "sentinel", "drafter"].contains(&role),
                "`{role}` is a word no graph of this run declared: {span}"
            );
        }
    }
}

/// The judge that supervised a dispatch is one party of the member it
/// supervised, so it is served under that member's own word — one no graph
/// declared for a judge and nothing here knows — and is the judge side of it
/// by its transport alone.
#[test]
fn a_dispatchs_judge_is_served_under_the_member_it_supervised() {
    let serving = named_members();

    let opened = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{}",
            fixture_run::NAMED_RUN_ID,
            fixture_run::DRAFTER_JUDGE_CONVERSATION_ID
        ),
    );
    assert_eq!(opened.status, 200, "{}", opened.body);
    let attribution = opened.json()["attribution"].clone();
    assert_eq!(attribution["agentRole"], json!("drafter"), "{attribution}");
    assert_eq!(attribution["transportRole"], json!("judge"));
    assert_eq!(
        attribution["parentConversationId"],
        json!(fixture_run::DRAFTER_CONVERSATION_ID)
    );

    // And the lane it is reachable through sits in the drafter's own lane,
    // straight after the dispatch it supervised.
    let spans = node_spans_of(
        &serving,
        fixture_run::NAMED_RUN_ID,
        fixture_run::DRAFTED_BY_NAME_NODE_ID,
    );
    let dispatch = span_named(
        &spans,
        &format!("dispatch.{}", fixture_run::DRAFTER_CONVERSATION_ID),
    );
    let lane = span_named(
        &spans,
        &format!("dispatch.{}", fixture_run::DRAFTER_JUDGE_CONVERSATION_ID),
    );
    assert_eq!(lane["agent_role"], json!("drafter"), "{lane}");
    assert_eq!(lane["transport_role"], json!("judge"));
    assert_eq!(dispatch["transport_role"], json!("agent"));
    assert_eq!(lane["dispatch_id"], dispatch["dispatch_id"]);
    assert_eq!(
        lane["started_at"],
        json!(fixture_run::DRAFTER_JUDGE_BOUNDS.0)
    );
    assert_eq!(lane["ended_at"], json!(fixture_run::DRAFTER_JUDGE_BOUNDS.1));
    // No role word reached this node's timeline that a graph of the run did not
    // declare: `judge` is a transport here and never a lane.
    for span in &spans {
        if let Some(role) = role_of(span) {
            assert_eq!(role, "drafter", "{span}");
        }
    }
}

#[test]
fn a_session_with_no_member_is_read_by_its_persona_only_where_a_graph_declared_that_word() {
    let serving = named_members();
    let detail = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}?include_conversations=true",
            fixture_run::NAMED_RUN_ID
        ),
    )
    .json();
    let session_of = |node: &str| {
        detail["run"]["nodes"]
            .as_array()
            .expect("nodes")
            .iter()
            .find(|row| row["node"] == json!(node))
            .expect("the node")["sessions"][0]
            .clone()
    };
    let attribution_of = |session: &str| {
        detail["conversations"]
            .as_array()
            .expect("conversations")
            .iter()
            .find(|document| document["conversation"]["id"] == json!(session))
            .expect("the conversation")["attribution"]
            .clone()
    };

    // No member stamped, and a persona — `ticker` — the observer graph declared
    // as a member: the persona is the reading, and it reads as that member.
    let timed = node_spans_of(
        &serving,
        fixture_run::NAMED_RUN_ID,
        fixture_run::TIMED_NODE_ID,
    );
    let dispatch = span_named(
        &timed,
        &format!("dispatch.{}", fixture_run::TIMED_CONVERSATION_ID),
    );
    assert_eq!(dispatch["agent_role"], json!("ticker"), "{dispatch}");
    assert_eq!(
        session_of(fixture_run::TIMED_NODE_ID)["agent_role"],
        json!("ticker")
    );
    assert_eq!(
        attribution_of(fixture_run::TIMED_CONVERSATION_ID)["agentRole"],
        json!("ticker")
    );

    // No member stamped, and a persona — `poet` — no graph declared: the
    // session is served, and it is served under no role at all.
    let mused = node_spans_of(
        &serving,
        fixture_run::NAMED_RUN_ID,
        fixture_run::MUSED_NODE_ID,
    );
    let dispatch = span_named(
        &mused,
        &format!("dispatch.{}", fixture_run::MUSED_CONVERSATION_ID),
    );
    assert_eq!(role_of(dispatch), None, "{dispatch}");
    assert_eq!(dispatch["started_at"], json!("2026-08-07T12:04:02.000Z"));
    assert!(session_of(fixture_run::MUSED_NODE_ID)
        .get("agent_role")
        .is_none());
    assert!(
        attribution_of(fixture_run::MUSED_CONVERSATION_ID)
            .get("agentRole")
            .is_none(),
        "a persona no graph declared was served as a role"
    );

    // A member stamped — `stranger` — that no graph declared, beside a persona
    // — `drafter` — that one did: the member decides, the persona is never
    // consulted, and nothing is served.
    let strayed = node_spans_of(
        &serving,
        fixture_run::NAMED_RUN_ID,
        fixture_run::STRAYED_NODE_ID,
    );
    let dispatch = span_named(
        &strayed,
        &format!("dispatch.{}", fixture_run::STRAYED_CONVERSATION_ID),
    );
    assert_eq!(role_of(dispatch), None, "{dispatch}");
    assert!(session_of(fixture_run::STRAYED_NODE_ID)
        .get("agent_role")
        .is_none());
    assert!(
        attribution_of(fixture_run::STRAYED_CONVERSATION_ID)
            .get("agentRole")
            .is_none(),
        "a member no graph declared was read off the persona beside it"
    );
}

#[test]
fn observer_sessions_on_multiple_streams_keep_their_declared_roles() {
    let streams = [
        "dag-scope-1786925520009-4311",
        "dag-scope-1786925520008-4311",
    ];
    let serving = Serving::start(|root| {
        let dir = fixture_run::write_lanes(root, fixture_run::LANES_RUN_ID);
        let launch_path = dir.join("launch.json");
        let mut launch: Value = serde_json::from_slice(&fs::read(&launch_path).unwrap()).unwrap();
        launch.as_object_mut().unwrap().remove("observer_runs");
        launch["graph_run"] = json!(streams[0]);
        fs::write(launch_path, serde_json::to_vec(&launch).unwrap()).unwrap();
        for stream in streams {
            fixture_run::declare_graph(root, stream, &["monitor", "check-in"]);
            // The graph opens before any member does. It carries neither a
            // member nor a session; session grouping attaches it to this
            // stream's first conversation once that conversation is recorded.
            fixture_run::append_relayed_on(
                &dir,
                stream,
                "graph-started",
                json!({"run_id": stream, "onepipeline.run_id": fixture_run::LANES_RUN_ID}),
                json!({}),
            );
            let members = if stream == streams[0] {
                ["monitor", "check-in", "stranger"]
            } else {
                ["check-in", "monitor", "stranger"]
            };
            for member in members {
                let session = format!("{stream}.{member}");
                fixture_run::append_relayed_on(
                    &dir,
                    stream,
                    "turn-started",
                    json!({"run_id": stream, "onepipeline.run_id": fixture_run::LANES_RUN_ID, "session": session,
                           "member": member, "persona": "monitor"}),
                    json!({"turn": 1}),
                );
            }
        }
    });
    let response = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=run",
            fixture_run::LANES_RUN_ID,
        ),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    let timeline = response.json();
    let spans = timeline["spans"].as_array().expect("spans");
    for stream in streams {
        for member in ["monitor", "check-in", "stranger"] {
            let span = span_named(spans, &format!("run-session.{stream}.{member}"));
            assert_eq!(
                role_of(span),
                (member != "stranger").then_some(member),
                "{span}"
            );
        }
    }
}

#[test]
fn a_run_level_record_naming_no_session_joins_its_members_first_session_on_its_stream() {
    // A long-lived driver's member: its heartbeats and messages name no session,
    // and the first record of its stream and member that does lies after many of
    // them, as on a long run where an earlier driver's records come first.
    let stream = "dag-scope-1786925520010-4311";
    let other = "dag-scope-1786925520011-4311";
    let run_level = |member: Option<&str>, session: Option<&str>, on: &str| {
        let mut labels = json!({"run_id": on, "onepipeline.run_id": fixture_run::LANES_RUN_ID});
        if let Some(member) = member {
            labels["member"] = json!(member);
            labels["persona"] = json!("monitor");
        }
        if let Some(session) = session {
            labels["session"] = json!(session);
        }
        labels
    };
    let message = |text: &str| json!({"turn": 1, "role": "assistant", "text": text});
    let serving = Serving::start(|root| {
        let dir = fixture_run::write_lanes(root, fixture_run::LANES_RUN_ID);
        for on in [stream, other] {
            fixture_run::declare_graph(root, on, &["monitor", "check-in"]);
        }
        // An earlier driver's conversation, on a stream of its own, before anything
        // of the later one.
        fixture_run::append_relayed_on(
            &dir,
            other,
            "turn-started",
            run_level(Some("monitor"), Some(&format!("{other}.monitor")), other),
            json!({"turn": 1}),
        );
        for (member, said) in [
            ("monitor", "monitor before"),
            ("check-in", "check-in before"),
        ] {
            fixture_run::append_relayed_on(
                &dir,
                stream,
                "turn-message",
                run_level(Some(member), None, stream),
                message(said),
            );
        }
        // A member that never names a session on this stream: its records join none.
        fixture_run::append_relayed_on(
            &dir,
            stream,
            "turn-message",
            run_level(Some("stranger"), None, stream),
            message("stranger unnamed"),
        );
        for member in ["check-in", "monitor"] {
            fixture_run::append_relayed_on(
                &dir,
                stream,
                "turn-started",
                run_level(Some(member), Some(&format!("{stream}.{member}")), stream),
                json!({"turn": 1}),
            );
        }
        fixture_run::append_relayed_on(
            &dir,
            stream,
            "turn-message",
            run_level(Some("monitor"), None, stream),
            message("monitor after"),
        );
        // No member at all: the stream's first session named, whoever named it.
        fixture_run::append_relayed_on(
            &dir,
            stream,
            "turn-message",
            run_level(None, None, stream),
            message("memberless"),
        );
    });
    let response = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=run",
            fixture_run::LANES_RUN_ID,
        ),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    let timeline = response.json();
    let spans = timeline["spans"].as_array().expect("spans");
    let texts = |id: &str| -> Vec<String> {
        span_named(spans, id)["events"]
            .as_array()
            .expect("a session span's events")
            .iter()
            .filter(|event| event["kind"] == "turn-message")
            .filter_map(|event| event["description"].as_str().map(str::to_owned))
            .collect()
    };
    assert_eq!(
        texts(&format!("run-session.{stream}.monitor")),
        ["monitor before", "monitor after"]
    );
    assert_eq!(
        texts(&format!("run-session.{stream}.check-in")),
        ["check-in before", "memberless"]
    );
    assert_eq!(
        texts(&format!("run-session.{other}.monitor")),
        [] as [&str; 0]
    );
    assert!(
        !timeline.to_string().contains("stranger unnamed"),
        "a record no session of its stream and member named was served: {timeline}"
    );
}

#[test]
fn the_graph_records_are_read_from_where_the_engine_keeps_them_when_nothing_names_them() {
    // The host an operator's own server runs on: the engine wrote every graph
    // run's record under `HOME`, and nothing set `ONEAGENTGRAPH_STATE_DIR`. The
    // fixture wrote the records where the harness keeps them, so they are moved
    // to where that library keeps them by default and the server is told only
    // where home is.
    let (workspace, runs) = fixture_run::workspace();
    fixture_run::write_lanes(&runs, fixture_run::LANES_RUN_ID);
    let home = tempfile::tempdir().expect("the home directory");
    let kept = home.path().join(".local/state/oneagentgraph/runs");
    fs::create_dir_all(kept.parent().expect("a parent")).expect("the state directory");
    fs::rename(fixture_run::graph_records_for(&runs), &kept).expect("the records move");
    let serving = Serving::start_under_home(workspace, home.path());

    let run = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=run",
            fixture_run::LANES_RUN_ID
        ),
    )
    .json();
    let spans = run["spans"].as_array().expect("spans").clone();
    let watching = span_named(
        &spans,
        &format!("run-session.{}", fixture_run::WATCHING_CONVERSATION_ID),
    );
    assert_eq!(watching["agent_role"], json!("monitor"), "{watching}");
    let drafting = node_spans(&serving, fixture_run::DRAFTED_NODE_ID);
    assert_eq!(
        span_named(
            &drafting,
            &format!("dispatch.{}", fixture_run::DRAFTED_DRAFTING_CONVERSATION_ID)
        )["agent_role"],
        json!("pr-author")
    );
}

/// The lanes run with every node graph's record taken away, so that what one
/// node graph's record is made to say is the only thing that says it: the
/// declarations are read per run, and a `worker` any other record declared
/// would answer for a session whose own record is the one under test.
fn lanes_with_only_the_observer_declared(build: impl FnOnce(&Path)) -> Serving {
    Serving::start(|root| {
        fixture_run::write_lanes(root, fixture_run::LANES_RUN_ID);
        for graph_run in fixture_run::LANE_STREAMS {
            fixture_run::remove_graph_record(root, graph_run);
        }
        build(root);
    })
}

/// A graph run whose record declares a word no member may be called, and the
/// session it stamped with that word.
const REFUSING_STREAM: &str = "node-scope-1786925520099-4311";
const REFUSED_WORD: &str = "wor ker";
const REFUSING_SESSION: &str = "6a0c2e84-1b3d-4f57-9e8a-2c4d6b8f0a13";

/// The `agent_role` one session's dispatch span carries, or `None`.
fn role_at(serving: &Serving, node: &str, session: &str) -> Option<Value> {
    let spans = node_spans(serving, node);
    span_named(&spans, &format!("dispatch.{session}"))
        .get("agent_role")
        .cloned()
}

#[test]
fn a_record_this_build_cannot_read_or_find_or_believe_declares_nothing() {
    let serving = lanes_with_only_the_observer_declared(|root| {
        // A record a later `oneagentgraph` wrote, which this build refuses by
        // its version rather than guessing at.
        fixture_run::write_graph_record(
            root,
            fixture_run::stream_of(fixture_run::RETRIED_SECOND_CONVERSATION_ID),
            json!({ "schema_version": 99, "run_id": "later", "declared_members": ["worker"] }),
        );
        // A record declaring a word the member grammar refuses, and a session
        // stamped with that very word: the declaration declares nothing, so the
        // session is served no role rather than one the client would refuse the
        // whole payload over.
        fixture_run::write_graph_record(
            root,
            REFUSING_STREAM,
            json!({
                "schema_version": 3,
                "run_id": REFUSING_STREAM,
                "graph": "graphs/node-scope.yaml",
                "name": "node-scope",
                "started_ms": 1_786_925_520_000_u64,
                "declared_members": [REFUSED_WORD],
                "events_path": "events.jsonl",
            }),
        );
        fixture_run::append_relayed_on(
            &root.join(fixture_run::LANES_RUN_ID),
            REFUSING_STREAM,
            "turn-started",
            json!({
                "run_id": fixture_run::LANES_RUN_ID,
                "node": fixture_run::WORKING_NODE_ID,
                "member": REFUSED_WORD,
                "persona": REFUSED_WORD,
                "session": REFUSING_SESSION,
            }),
            json!({ "turn": 1 }),
        );
        // And the drafting graph's record, as the sibling writes one, so the
        // run still has a node graph that declared what it ran.
        fixture_run::declare_graph(
            root,
            fixture_run::stream_of(fixture_run::DRAFTED_DRAFTING_CONVERSATION_ID),
            &["pr-author"],
        );
    });
    assert_eq!(
        role_at(
            &serving,
            fixture_run::RETRIED_NODE_ID,
            fixture_run::RETRIED_SECOND_CONVERSATION_ID
        ),
        None,
        "a record this build cannot read was read as declaring its members"
    );
    // A graph run this host holds no record for at all.
    assert_eq!(
        role_at(
            &serving,
            fixture_run::DRAFTED_NODE_ID,
            fixture_run::DRAFTED_WORK_CONVERSATION_ID
        ),
        None,
        "a graph run with no record was read as declaring its members"
    );
    assert_eq!(
        role_at(&serving, fixture_run::WORKING_NODE_ID, REFUSING_SESSION),
        None,
        "a word the member grammar refuses was read as a declared member"
    );
    // And every graph whose record is as the sibling writes it is untouched:
    // the observer's, which the launch record names, and the drafting graph's.
    let run = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=run",
            fixture_run::LANES_RUN_ID
        ),
    )
    .json();
    let spans = run["spans"].as_array().expect("spans").clone();
    assert_eq!(
        span_named(
            &spans,
            &format!("run-session.{}", fixture_run::WATCHING_CONVERSATION_ID)
        )["agent_role"],
        json!("monitor")
    );
    assert_eq!(
        role_at(
            &serving,
            fixture_run::DRAFTED_NODE_ID,
            fixture_run::DRAFTED_DRAFTING_CONVERSATION_ID
        ),
        Some(json!("pr-author"))
    );
}

#[test]
fn a_record_from_before_the_sibling_kept_declarations_declares_what_settled() {
    // A record from before the sibling kept declarations lists only the
    // members that settled — and the engine itself reads those as the members
    // the run had, so this does too.
    let serving = lanes_with_only_the_observer_declared(|root| {
        let legacy = fixture_run::stream_of(fixture_run::REFUSED_CONVERSATION_ID);
        fixture_run::write_graph_record(
            root,
            legacy,
            json!({
                "run_id": legacy,
                "graph": "graphs/node-scope.yaml",
                "name": "node-scope",
                "started_ms": 1_786_925_520_000_u64,
                "members": { "worker": "settled" },
                "events_path": "events.jsonl",
            }),
        );
    });
    assert_eq!(
        role_at(
            &serving,
            fixture_run::REFUSED_NODE_ID,
            fixture_run::REFUSED_CONVERSATION_ID
        ),
        Some(json!("worker")),
        "a record that lists only settled members declares none of them"
    );
}

#[test]
fn a_run_scope_category_covers_the_sessions_in_it_rather_than_the_node() {
    let serving = lanes();
    let spans = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=run",
            fixture_run::LANES_RUN_ID
        ),
    )
    .json()["spans"]
        .as_array()
        .expect("spans")
        .clone();

    // The graph-level reading of the same node: one lane per category, each over
    // the attempt its own sessions ran under and closing where they closed,
    // rather than two lanes over the node's own window.
    let worked = span_named(
        &spans,
        &format!("rollup.{}.agent.worker", fixture_run::DRAFTED_NODE_ID),
    );
    let drafted = span_named(
        &spans,
        &format!("rollup.{}.agent.pr-author", fixture_run::DRAFTED_NODE_ID),
    );
    assert_eq!(worked["started_at"], json!("2026-08-07T12:02:02.000Z"));
    assert_eq!(worked["ended_at"], json!("2026-08-07T12:20:00.000Z"));
    assert_eq!(drafted["started_at"], json!("2026-08-07T12:20:01.000Z"));
    assert_eq!(drafted["ended_at"], json!("2026-08-07T12:20:40.000Z"));

    // The re-asked node's two attempts are one category, and it covers both.
    let retried = span_named(
        &spans,
        &format!("rollup.{}.agent.worker", fixture_run::RETRIED_NODE_ID),
    );
    assert_eq!(retried["count"], json!(2));
    assert_eq!(retried["started_at"], json!("2026-08-07T12:00:02.000Z"));
    assert_eq!(retried["ended_at"], json!("2026-08-07T12:01:30.000Z"));

    // Every node of this run dispatched a worker, and every one of them is in the
    // reading: under a role read off the persona this whole lane was empty.
    let workers: Vec<&str> = spans
        .iter()
        .filter(|span| span["agent_role"] == json!("worker"))
        .filter(|span| span["transport_role"] == json!("agent"))
        .filter_map(|span| span["node_id"].as_str())
        .collect();
    // And the supervisor that ruled on a node's turns is a category of its own:
    // one party of the same member, read as the judge — on both nodes whose
    // sessions relayed a supervisor's turns.
    let judged: Vec<&str> = spans
        .iter()
        .filter(|span| span["kind"] == json!("rollup") && span["transport_role"] == json!("judge"))
        .filter_map(|span| span["node_id"].as_str())
        .collect();
    assert_eq!(
        judged,
        vec![
            fixture_run::WORKING_NODE_ID,
            fixture_run::SUPERVISED_NODE_ID
        ],
        "{spans:?}"
    );
    assert_eq!(
        workers,
        vec![
            fixture_run::RETRIED_NODE_ID,
            fixture_run::DRAFTED_NODE_ID,
            fixture_run::REFUSED_NODE_ID,
            fixture_run::WORKING_NODE_ID,
            fixture_run::DIED_NODE_ID,
            fixture_run::RECLAIMED_NODE_ID,
            fixture_run::SUPERVISED_NODE_ID,
        ],
        "{spans:?}"
    );
}

#[test]
fn a_publication_the_run_never_did_is_absent_and_one_it_never_ruled_on_has_no_status() {
    let serving = lanes();

    // A node still working, on a worktree nothing has published from: no
    // publication span at all, rather than one drawn from the worktree to the end
    // of everything the node recorded.
    let working = node_spans(&serving, fixture_run::WORKING_NODE_ID);
    assert!(
        !working.iter().any(|span| span["kind"] == "publication"),
        "a node that published nothing was served a publication: {working:?}"
    );
    // And its dispatch is open, because nothing in the run has ended it.
    let session = span_named(
        &working,
        &format!("dispatch.{}", fixture_run::WORKING_CONVERSATION_ID),
    );
    assert_eq!(session["started_at"], json!("2026-08-07T12:04:02.000Z"));
    assert_eq!(session["ended_at"], Value::Null, "{session}");

    // The failure a user can cause: the gate refused the branch, so publication
    // work happened and nothing became of it. The span closes where the worktree
    // was taken away and carries no verdict, because the run recorded none.
    let refused = node_spans(&serving, fixture_run::REFUSED_NODE_ID);
    let published = span_named(
        &refused,
        &format!("publication.{}", fixture_run::REFUSED_NODE_ID),
    );
    assert_eq!(published["label"], json!("feature/refused"));
    assert_eq!(published["started_at"], json!("2026-08-07T12:09:01.000Z"));
    assert_eq!(published["ended_at"], json!("2026-08-07T12:09:51.000Z"));
    assert!(
        published.get("status").is_none(),
        "a publication nothing ruled on was given a verdict: {published}"
    );
}

#[test]
fn a_fetch_is_not_what_opens_a_publication_however_it_was_relayed() {
    let serving = lanes();

    // `onevcs` fetches to cut a worktree and fetches again to publish from one,
    // and the record it relays is the same either way. This node did both: one at
    // 12:02:01.5 to cut the worktree, one at 12:20:40.5 to publish. The span opens
    // at neither — it opens at the gate, which is the first record only publishing
    // writes, half a second later.
    let drafted = node_spans(&serving, fixture_run::DRAFTED_NODE_ID);
    let published = span_named(
        &drafted,
        &format!("publication.{}", fixture_run::DRAFTED_NODE_ID),
    );
    assert_eq!(published["started_at"], json!("2026-08-07T12:20:41.000Z"));

    // Which is what the alternative would have cost: this node fetched to cut its
    // worktree and has published nothing since, so a fetch that opened a
    // publication would draw one over every node the run ever dispatched.
    let working = node_spans(&serving, fixture_run::WORKING_NODE_ID);
    assert!(
        relayed_kinds(&working).contains(&"fetch".to_owned()),
        "the node under test relayed no fetch at all: {working:?}"
    );
    assert!(
        !working.iter().any(|span| span["kind"] == "publication"),
        "a fetch opened a publication on a node that published nothing: {working:?}"
    );
}

/// Every relayed record kind a node's own spans carry.
fn relayed_kinds(spans: &[Value]) -> Vec<String> {
    spans
        .iter()
        .filter_map(|span| span["events"].as_array())
        .flatten()
        .filter_map(|event| event["kind"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn a_timeline_scope_that_names_no_node_is_refused_rather_than_guessed() {
    let serving = two_runs();
    for (query, code) in [
        ("scope=node", "invalid_node_id"),
        ("scope=run&node=contract-interface", "invalid_node_id"),
        ("scope=round", "invalid_request"),
        ("", "invalid_request"),
    ] {
        let response = http::get(
            serving.address,
            &format!("/api/v2/runs/{}/timeline?{query}", fixture_run::RUN_ID),
        );
        assert_eq!(response.status, 422, "{query}");
        assert_eq!(response.json()["error"]["code"], json!(code), "{query}");
    }
}

#[test]
fn one_conversation_is_served_by_id_and_an_unknown_one_is_a_not_found() {
    let serving = two_runs();
    let response = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{}",
            fixture_run::RUN_ID,
            fixture_run::CONVERSATION_ID
        ),
    );
    assert_eq!(response.status, 200);
    let body = response.json();
    assert_enveloped(&body);
    assert_eq!(
        body["conversation"]["turns"][0]["assistant"],
        json!(fixture_run::FIRST_REPLY)
    );
    assert_eq!(body["attribution"]["agentRole"], json!("worker"));

    let missing = http::get(
        serving.address,
        &format!("/api/v2/runs/{}/conversations/nope", fixture_run::RUN_ID),
    );
    assert_eq!(missing.status, 404);
    assert_eq!(
        missing.json()["error"]["code"],
        json!("conversation_not_found")
    );
}

#[test]
fn an_artifact_is_served_as_a_bounded_tail_and_an_unrecorded_one_is_not_found() {
    let serving = two_runs();
    let response = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/artifacts/{}",
            fixture_run::RUN_ID,
            fixture_run::ARTIFACT_ID
        ),
    );
    assert_eq!(response.status, 200);
    let body = response.json();
    assert_eq!(body["content"], json!("the gate ran and passed\n"));
    assert_eq!(body["truncated"], json!(false));
    assert_eq!(body["kind"], json!("gate_log"));

    // A well-formed id the run never recorded reads nothing, even though a file
    // of that name is sitting in the run's own artifact directory.
    std::fs::write(
        serving
            .run_dir(fixture_run::RUN_ID)
            .join("artifacts")
            .join("artifact-unrecorded"),
        "secrets",
    )
    .expect("plant an unrecorded file");
    let missing = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/artifacts/artifact-unrecorded",
            fixture_run::RUN_ID
        ),
    );
    assert_eq!(missing.status, 404);
    assert_eq!(missing.json()["error"]["code"], json!("artifact_not_found"));
    assert!(!missing.body.contains("secrets"));
}

/// A settled member's report, written by the published writer and read back
/// through the API.
///
/// This is the round trip the retention contract exists for: `retain` copies the
/// report into the run's own storage and `report_for` derives the name it went
/// under, and the server resolves the same artifact through the same published
/// pair. Nothing in this journey spells a report file name — a fixture that
/// hand-wrote one would pass while the two sides disagreed, which is the failure
/// the contract was published to make impossible.
///
/// Both streams are driven, because the name is *derived* from the producer's
/// own stream id and the envelope promises nothing about its characters: one
/// stream survives the SDK's sanitiser unchanged and one does not, and a reader
/// that restated that sanitiser would serve the first and 404 the second.
#[test]
fn a_settled_members_report_is_served_from_the_copy_the_run_retained() {
    let plain = report_document("the acceptance criteria were met");
    let rewritten = report_document("the follow-ups the worker surfaced");
    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        fixture_run::settle_member(
            &dir,
            &fixture_run::SettledMember {
                stream: PLAIN_STREAM,
                node: fixture_run::REPORTED_NODE_ID,
                member: "worker",
                at: SETTLED_AT,
                artifact: PLAIN_REPORT_ARTIFACT,
                report: &plain,
            },
            fixture_run::Produced::Report,
        );
        fixture_run::settle_member(
            &dir,
            &fixture_run::SettledMember {
                stream: REWRITTEN_STREAM,
                node: fixture_run::REPORTED_NODE_ID,
                member: "worker",
                at: SETTLED_AT,
                artifact: REWRITTEN_REPORT_ARTIFACT,
                report: &rewritten,
            },
            fixture_run::Produced::Report,
        );
    });

    for (artifact, written) in [
        (PLAIN_REPORT_ARTIFACT, &plain),
        (REWRITTEN_REPORT_ARTIFACT, &rewritten),
    ] {
        let response = http::get(
            serving.address,
            &format!("/api/v2/runs/{}/artifacts/{artifact}", fixture_run::RUN_ID),
        );
        assert_eq!(response.status, 200, "{artifact}: {}", response.body);
        let body = response.json();
        assert_eq!(body["id"], json!(artifact));
        assert_eq!(
            body["kind"],
            json!("worker_report"),
            "the producer recorded a report, and the wire's word for one is worker_report"
        );
        assert_eq!(
            body["content"],
            json!(written),
            "{artifact} is served the bytes the member's own report carried"
        );
        assert_eq!(body["truncated"], json!(false));
    }
}

/// A retained report longer than any log tail is served whole: a report is a
/// document a reader reads from its first criterion to its last, and the bound
/// a log is served under would cut its beginning off.
#[test]
fn a_retained_report_bigger_than_a_log_tail_is_served_whole() {
    let report = report_document(&format!(
        "the first thing it said{}the last thing it said",
        "n".repeat(70_000)
    ));
    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        fixture_run::settle_member(
            &dir,
            &fixture_run::SettledMember {
                stream: PLAIN_STREAM,
                node: fixture_run::REPORTED_NODE_ID,
                member: "worker",
                at: SETTLED_AT,
                artifact: PLAIN_REPORT_ARTIFACT,
                report: &report,
            },
            fixture_run::Produced::Report,
        );
    });
    let body = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/artifacts/{PLAIN_REPORT_ARTIFACT}",
            fixture_run::RUN_ID
        ),
    )
    .json();
    assert_eq!(body["truncated"], json!(false));
    assert_eq!(body["kind"], json!("worker_report"));
    assert_eq!(
        body["content"].as_str(),
        Some(report.as_str()),
        "the whole report, its first sentence and its last"
    );
}

/// A settlement whose report the run never kept.
///
/// `retain` refuses a symlink standing where the report should be — a path that
/// names one file and delivers another — so the settlement is relayed, the
/// artifact is recorded, and no copy exists. That is a real state rather than a
/// hypothetical one, and the route answers it as the contract's not-found rather
/// than by panicking, by serving an empty body, or by following the link the run
/// deliberately did not.
#[test]
fn an_artifact_naming_a_report_the_run_never_retained_is_not_found() {
    let kept = report_document("the report the run did keep");
    let refused = report_document("what the producer put behind the link");
    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        fixture_run::settle_member(
            &dir,
            &fixture_run::SettledMember {
                stream: PLAIN_STREAM,
                node: fixture_run::REPORTED_NODE_ID,
                member: "worker",
                at: SETTLED_AT,
                artifact: PLAIN_REPORT_ARTIFACT,
                report: &kept,
            },
            fixture_run::Produced::Report,
        );
        fixture_run::settle_member(
            &dir,
            &fixture_run::SettledMember {
                stream: REWRITTEN_STREAM,
                node: fixture_run::REPORTED_NODE_ID,
                member: "worker",
                at: SETTLED_AT,
                artifact: REWRITTEN_REPORT_ARTIFACT,
                report: &refused,
            },
            fixture_run::Produced::SymlinkToReport,
        );
    });
    // The other settlement of the same run, so the not-found below is this
    // report having no copy rather than the route reaching no report at all.
    let served = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/artifacts/{PLAIN_REPORT_ARTIFACT}",
            fixture_run::RUN_ID
        ),
    );
    assert_eq!(served.status, 200, "{}", served.body);
    assert_eq!(served.json()["content"], json!(kept));

    let response = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/artifacts/{REWRITTEN_REPORT_ARTIFACT}",
            fixture_run::RUN_ID
        ),
    );
    assert_eq!(response.status, 404, "{}", response.body);
    assert_eq!(
        response.json()["error"]["code"],
        json!("artifact_not_found")
    );
    assert!(
        !response
            .body
            .contains("what the producer put behind the link"),
        "the run kept no copy, so nothing followed the producer's link: {}",
        response.body
    );
}

/// The stream a `member-settled` was relayed on, as `oneagentgraph` mints one.
const PLAIN_STREAM: &str = "node-scope-1786925518098-3163646";
const SETTLED_AT: &str = "2026-08-07T12:01:00.000Z";
/// A stream the SDK's sanitiser rewrites: a producer's id is a producer's
/// string, and nothing on the envelope constrains its characters.
const REWRITTEN_STREAM: &str = "node scope/qwen@a recording host-3163646";
/// The artifact ids those two settlements recorded for their reports.
///
/// An artifact id crosses this API's own trust boundary, so a producer mints one
/// from its *sanitised* stream — and it therefore names the stream and not the
/// sequence, which is why the file is derivable only from the envelope the
/// artifact was recorded on.
const PLAIN_REPORT_ARTIFACT: &str = "report-node-scope-1786925518098-3163646";
const REWRITTEN_REPORT_ARTIFACT: &str = "report-node-scope-qwen-a-recording-host-3163646";

/// A report shaped the way onejudge's own is, carrying `prose` where a reader
/// looks for what the member said.
fn report_document(prose: &str) -> String {
    format!(
        "{}\n",
        json!({
            "schema_version": 8,
            "control": Value::Null,
            "verdicts": [{ "criterion": "it works", "met": true, "reason": prose }],
            "usage": {},
        })
    )
}

/// The oneharness conversation behind a member's turns, read back through the
/// API from the store oneharness itself wrote it into.
///
/// Nothing copies a session into a run: `oneagentgraph` publishes a *pointer*
/// and the bytes stay in the history store, so this is the artifact whose
/// resolution reaches outside the run directory entirely. The store here is
/// written by `oneharness_core`'s own writer and read back by the same library
/// linked into the server — no `oneharness` process is started on either side —
/// and the journey follows the reader's own route in: the record's artifact id,
/// taken off the timeline reference the event carries.
#[test]
fn a_oneharness_session_artifact_is_served_from_the_history_store_that_holds_it() {
    let store = tempfile::tempdir().expect("the oneharness history store");
    let recorded = harness_history::record(
        store.path(),
        "contract interface worker",
        "land the wire contract",
        "the route table is landed",
    );
    let verbose = harness_history::record(
        store.path(),
        "a very talkative worker",
        "say more than one response can carry",
        &format!("{}the last thing it said", "n".repeat(70_000)),
    );
    let serving = Serving::start(|root| {
        let dir = fixture_run::write(root, fixture_run::RUN_ID);
        for session in [&recorded, &verbose] {
            fixture_run::relay_harness_session(
                &dir,
                &fixture_run::HarnessSession {
                    stream: HARNESS_STREAM,
                    node: fixture_run::NODE_ID,
                    member: "worker",
                    history_dir: Some(&session.dir),
                    history_project: &session.project,
                    history_session: &session.session,
                    history_id: &session.history_id,
                    bytes: session.bytes(),
                },
            );
        }
    });

    // The reader's own way in: the timeline hangs the pointer on the record, and
    // the artifact route is asked for exactly what it named.
    let timeline = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=node&node={}",
            fixture_run::RUN_ID,
            fixture_run::NODE_ID
        ),
    )
    .json();
    let reference = relayed(&timeline, "oneharness-session")
        .into_iter()
        .next()
        .expect("the relayed pointer is on the node's timeline")["reference"]
        .clone();
    assert_eq!(reference["kind"], json!("oneharness_session"), "{timeline}");
    assert_eq!(reference["value"], json!(recorded.history_id));

    let response = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/artifacts/{}",
            fixture_run::RUN_ID,
            recorded.history_id
        ),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    let body = response.json();
    assert_enveloped(&body);
    assert_eq!(body["id"], json!(recorded.history_id));
    assert_eq!(body["kind"], json!("oneharness_session"));
    assert_eq!(body["truncated"], json!(false));
    let content: Value =
        serde_json::from_str(body["content"].as_str().expect("content")).expect("the record");
    assert_eq!(
        content["history_id"],
        json!(recorded.history_id),
        "the record served is the one the artifact named: {content}"
    );
    assert_eq!(
        content["text"],
        json!("the route table is landed"),
        "what the agent actually said is what a reader came for: {content}"
    );
    assert_eq!(content["prompt"], json!("land the wire contract"));

    // And the words are served structured, whole, as the one turn the
    // invocation was: its prompt as the user's and its reply as the assistant's,
    // read through the engine's resolver.
    assert_eq!(body["turns"][0]["user"], json!("land the wire contract"));
    assert_eq!(
        body["turns"][0]["assistant"],
        json!("the route table is landed")
    );
    assert_eq!(body["turns"][0]["model"], content["model"]);

    // A conversation longer than a log's tail is served whole: a transcript is
    // read from its first word to its last, and the tail a log is served as
    // would have cut off what it was asked.
    let long = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/artifacts/{}",
            fixture_run::RUN_ID,
            verbose.history_id
        ),
    );
    assert_eq!(long.status, 200, "{}", long.body);
    let body = long.json();
    assert_eq!(body["truncated"], json!(false));
    let turn = &body["turns"][0];
    assert_eq!(turn["user"], json!("say more than one response can carry"));
    let reply = turn["assistant"].as_str().expect("the reply");
    assert!(
        reply.len() > 70_000 && reply.ends_with("the last thing it said"),
        "the whole reply, to its last sentence: {} bytes",
        reply.len()
    );
}

/// A session's record is served with the model the harness itself said it
/// would run under, and with the refusal oneharness answered when that was not
/// the model asked for.
///
/// The three shapes the linked `oneharness` writes, each recorded through its
/// own writer and read back through the same library: a turn whose harness
/// reported its model, one whose path reports none, and one the harness would
/// have run under a different model than requested — which is refused before a
/// token is spent, as the `model_mismatch` kind beside both names. The third is
/// the record this server could not read at all under the core it linked
/// before: a kind that core did not declare made the whole line unreadable, and
/// a store holding one served `404` for the transcript of a turn that was
/// refused for the one reason an operator most needs to see.
#[test]
fn a_session_record_carries_the_model_the_harness_reported_and_the_refusal_it_gave() {
    use crate::harness_history::Model;
    const REQUESTED: &str = "gpt-5.6-sol";
    const OBSERVED: &str = "gpt-6-astra";

    let store = tempfile::tempdir().expect("the oneharness history store");
    let reported = harness_history::record_under(
        store.path(),
        "a worker whose harness names its model",
        "land the wire contract",
        "the route table is landed",
        Model::Observed(REQUESTED),
    );
    let unreported = harness_history::record_under(
        store.path(),
        "a worker on a path that names none",
        "land the wire contract",
        "the route table is landed",
        Model::Unreported,
    );
    let refused = harness_history::record_under(
        store.path(),
        "a worker refused the model it was told",
        "land the wire contract",
        "",
        Model::Refused {
            requested: REQUESTED,
            observed: OBSERVED,
        },
    );
    let serving = Serving::start(|root| {
        let dir = fixture_run::write(root, fixture_run::RUN_ID);
        for session in [&reported, &unreported, &refused] {
            fixture_run::relay_harness_session(
                &dir,
                &fixture_run::HarnessSession {
                    stream: HARNESS_STREAM,
                    node: fixture_run::NODE_ID,
                    member: "worker",
                    history_dir: Some(&session.dir),
                    history_project: &session.project,
                    history_session: &session.session,
                    history_id: &session.history_id,
                    bytes: session.bytes(),
                },
            );
        }
    });
    let served = |session: &harness_history::Recorded| -> Value {
        let response = http::get(
            serving.address,
            &format!(
                "/api/v2/runs/{}/artifacts/{}",
                fixture_run::RUN_ID,
                session.history_id
            ),
        );
        assert_eq!(response.status, 200, "{}", response.body);
        let body = response.json();
        assert_eq!(body["kind"], json!("oneharness_session"));
        assert_eq!(body["truncated"], json!(false));
        let content: Value =
            serde_json::from_str(body["content"].as_str().expect("content")).expect("the record");
        assert_eq!(
            content["history_id"],
            json!(session.history_id),
            "{content}"
        );
        content
    };

    // The harness named its model, and it was the one asked for.
    let content = served(&reported);
    assert_eq!(content["model"], json!(REQUESTED), "{content}");
    assert_eq!(content["observed_model"], json!(REQUESTED), "{content}");
    assert_eq!(content["failure_kind"], json!(null), "{content}");
    assert_eq!(content["text"], json!("the route table is landed"));

    // A path that reports no model records none — absent from the record, and
    // served absent rather than as the requested one copied over.
    let content = served(&unreported);
    assert!(
        content.get("observed_model").is_none(),
        "a model the harness never reported is not invented for it: {content}"
    );
    assert_eq!(content["failure_kind"], json!(null), "{content}");

    // The refusal: both names, the classified kind in the linked contract's
    // own token, and no text, because no turn ran.
    let content = served(&refused);
    assert_eq!(content["model"], json!(REQUESTED), "{content}");
    assert_eq!(content["observed_model"], json!(OBSERVED), "{content}");
    assert_eq!(
        content["failure_kind"],
        json!(oneharness_core::domain::signals::FailureKind::ModelMismatch),
        "{content}"
    );
    assert_eq!(
        content["failure_kind"],
        json!("model_mismatch"),
        "{content}"
    );
    assert_eq!(content["status"], json!("nonzero"), "{content}");
    assert_eq!(content["text"], json!(null), "{content}");
    assert!(
        content["error"]
            .as_str()
            .is_some_and(|error| error.contains(OBSERVED)),
        "the harness's own words for the model it would have used: {content}"
    );
}

/// A session whose next turn is still running serves both: its finished run as
/// the record the linked core closed it with, and the turn in flight live — the
/// prompt it was given and what it has said so far, read out of the history
/// file as it is written.
///
/// The writer opens every run with a line carrying its whole prompt and appends
/// each event as it happens, so a run that has not closed is readable entry by
/// entry through the engine's resolver; it has no closing record, so it is
/// served `running` and with no reply of its own yet.
#[test]
fn a_session_with_a_turn_in_flight_serves_its_finished_run_and_the_running_one_live() {
    use oneharness_core::domain::history::HistoryShowEntry;

    let store = tempfile::tempdir().expect("the oneharness history store");
    let recorded = harness_history::record_beside_in_flight(
        store.path(),
        "a worker on its second turn",
        "land the wire contract",
        "the route table is landed",
        "now landing the client",
    );
    let running = recorded.in_flight.clone().expect("a run in flight");
    let serving = Serving::start(|root| {
        let dir = fixture_run::write(root, fixture_run::RUN_ID);
        for history_id in [&recorded.history_id, &running] {
            fixture_run::relay_harness_session(
                &dir,
                &fixture_run::HarnessSession {
                    stream: HARNESS_STREAM,
                    node: fixture_run::NODE_ID,
                    member: "worker",
                    history_dir: Some(&recorded.dir),
                    history_project: &recorded.project,
                    history_session: &recorded.session,
                    history_id,
                    bytes: recorded.bytes(),
                },
            );
        }
    });
    let entries =
        oneharness_core::io::history::read_session_display(&recorded.path).expect("the session");
    assert!(
        entries
            .iter()
            .any(|entry| matches!(entry, HistoryShowEntry::Incomplete(_))),
        "the session holds a run in flight beside its finished one: {entries:?}"
    );
    let finished = entries
        .iter()
        .find(|entry| matches!(entry, HistoryShowEntry::Record(_)))
        .expect("the finished run");

    let response = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/artifacts/{}",
            fixture_run::RUN_ID,
            recorded.history_id
        ),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    let body = response.json();
    assert_eq!(body["kind"], json!("oneharness_session"));
    assert_eq!(
        body["content"].as_str(),
        Some(harness_history::served_record(finished).as_str()),
        "the finished run is served as the core closed it"
    );
    assert_eq!(body["turns"][0]["status"], json!("ok"), "{body}");

    let response = http::get(
        serving.address,
        &format!("/api/v2/runs/{}/artifacts/{running}", fixture_run::RUN_ID),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    let turn = &response.json()["turns"][0];
    assert_eq!(turn["status"], json!("running"), "{turn}");
    assert_eq!(turn["user"], json!("land the wire contract"), "{turn}");
    // What it has said so far is its words in order; a turn still in flight has
    // closed on no reply yet.
    assert_eq!(
        turn["agentEvents"],
        json!([{ "index": 0, "kind": "message", "text": "now landing the client" }]),
        "{turn}"
    );
    assert_eq!(turn["assistant"], Value::Null, "{turn}");
}

/// Reading one takes no lock and writes nothing under the store.
///
/// `oneharness_core` offers a lookup that reconciles the store's index under an
/// exclusive `flock` and rewrites it; this crate must never call it, because a
/// read surface serving a run would then be standing in the way of the single
/// writer the engine runs. Proved twice over rather than asserted in prose: the
/// whole store is made read-only for the read — a rewrite or a lock file would
/// fail against it — and every file's bytes and modification time are compared
/// across the read.
#[cfg(unix)]
#[test]
fn resolving_a_oneharness_session_writes_nothing_under_the_history_store() {
    use std::os::unix::fs::PermissionsExt;

    let store = tempfile::tempdir().expect("the oneharness history store");
    let recorded = harness_history::record(
        store.path(),
        "read only worker",
        "read the store and change nothing",
        "the store is untouched",
    );
    let serving = Serving::start(|root| {
        let dir = fixture_run::write(root, fixture_run::RUN_ID);
        fixture_run::relay_harness_session(
            &dir,
            &fixture_run::HarnessSession {
                stream: HARNESS_STREAM,
                node: fixture_run::NODE_ID,
                member: "worker",
                history_dir: Some(&recorded.dir),
                history_project: &recorded.project,
                history_session: &recorded.session,
                history_id: &recorded.history_id,
                bytes: recorded.bytes(),
            },
        );
    });

    // First against the store as it really is — writable, with the engine's own
    // writer free to append to it. This is the reading that catches a lookup
    // which reconciles: the index it rewrites and the lock file it creates are
    // both in the comparison below.
    let before = store_state(store.path());
    let served = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/artifacts/{}",
            fixture_run::RUN_ID,
            recorded.history_id
        ),
    );
    assert_eq!(served.status, 200, "{}", served.body);
    assert_eq!(
        store_state(store.path()),
        before,
        "the read added, removed or rewrote a file under the store"
    );

    // Then with the store made read-only outright — every directory and every
    // file, the store's own index and its lock among them, innermost first.
    // This is a store on a read-only mount, and it is where an implementation
    // that has to *write* in order to read stops being able to answer at all:
    // the lookup that reconciles opens that lock for writing before it reads
    // anything.
    let entries: Vec<std::path::PathBuf> = std::iter::once(store.path().to_path_buf())
        .chain(walk(store.path()))
        .collect();
    for entry in entries.iter().rev() {
        let mode = if entry.is_dir() { 0o555 } else { 0o444 };
        fs::set_permissions(entry, fs::Permissions::from_mode(mode))
            .expect("make the store read-only");
    }

    let response = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/artifacts/{}",
            fixture_run::RUN_ID,
            recorded.history_id
        ),
    );

    for entry in &entries {
        let mode = if entry.is_dir() { 0o755 } else { 0o644 };
        fs::set_permissions(entry, fs::Permissions::from_mode(mode)).expect("restore the store");
    }
    assert_eq!(
        response.status, 200,
        "a store nothing may write to is still readable: {}",
        response.body
    );
    assert_eq!(
        store_state(store.path()),
        before,
        "the store was written to"
    );
}

/// A pointer this crate refuses to join, and an id the store does not hold.
///
/// The two path fields come off a *record*, which is external input exactly as a
/// URL is, so each is checked as a bare name before anything joins it. The
/// project is the one that is genuinely joined — the store's own layer — so it
/// is proved against a real second store beside the first: without the check,
/// `../<neighbour>` opens a transcript from a directory the run never named, and
/// that is the arbitrary-file read this boundary exists to prevent. An absolute
/// value is the same failure spelled differently, since joining one discards the
/// store entirely. The session name is held to the rule beside it, and a history
/// id the store does not hold is a `404` rather than a panic or an empty body.
#[test]
fn a_history_pointer_that_is_not_a_bare_name_is_refused_rather_than_joined() {
    let host = tempfile::tempdir().expect("the host's directories");
    let store = host.path().join("store");
    let neighbour = host.path().join("neighbour");
    fs::create_dir_all(&store).expect("the store the run named");
    fs::create_dir_all(&neighbour).expect("the store beside it");
    let recorded = harness_history::record(
        &store,
        "refused pointer worker",
        "point somewhere else",
        "the transcript the run named",
    );
    // A whole second store, holding transcripts this run never pointed at. A
    // reader that joined either value below would serve one of these — which is
    // what makes these two cases a proof rather than an assertion.
    let climbed = harness_history::record(
        &neighbour,
        "a climbed to worker",
        "a conversation this run never had",
        HIDDEN_TRANSCRIPT,
    );
    let rooted = harness_history::record(
        &neighbour,
        "an absolutely named worker",
        "another conversation this run never had",
        HIDDEN_TRANSCRIPT,
    );
    let traversed = format!("../neighbour/{}", climbed.project);
    // The same climb one layer up: a store that reaches the neighbour instead.
    // `oneagentgraph` publishes these three fields only for a file already in
    // oneharness's layout — an absolute path with no component that climbs — and
    // this is that promise checked here rather than taken on the producer's word.
    let climbing_store = store
        .join("..")
        .join("neighbour")
        .to_str()
        .expect("utf-8 path")
        .to_owned();
    let absolute = neighbour
        .join(&rooted.project)
        .to_str()
        .expect("utf-8 path")
        .to_owned();

    // Each case is recorded under the id of the record a *joined* pointer would
    // have found, so the check being gone is the difference between a `404` and
    // that record's own bytes.
    // Each case is `(what, store, project, session, artifact)`.
    let refused: Vec<(&str, Option<&str>, &str, &str, &str)> = vec![
        (
            "a store that climbs into another one",
            Some(&climbing_store),
            &climbed.project,
            &climbed.session,
            &climbed.history_id,
        ),
        (
            "a store that is a relative path",
            Some("oneharness-history"),
            &recorded.project,
            &recorded.session,
            &recorded.history_id,
        ),
        (
            "a project that climbs out of the store",
            None,
            &traversed,
            &climbed.session,
            &climbed.history_id,
        ),
        (
            "a project that is an absolute path",
            None,
            &absolute,
            &rooted.session,
            &rooted.history_id,
        ),
        (
            "a project that is the store's own index",
            None,
            ".index",
            &recorded.session,
            &recorded.history_id,
        ),
        (
            "a session that is not a bare name",
            None,
            &recorded.project,
            "../elsewhere",
            &recorded.history_id,
        ),
        (
            "a session that is empty",
            None,
            &recorded.project,
            "",
            &recorded.history_id,
        ),
    ];
    let serving = Serving::start(|root| {
        let dir = fixture_run::write(root, fixture_run::RUN_ID);
        for (_, named, project, session, artifact) in &refused {
            fixture_run::relay_harness_session(
                &dir,
                &fixture_run::HarnessSession {
                    stream: HARNESS_STREAM,
                    node: fixture_run::NODE_ID,
                    member: "worker",
                    history_dir: Some(named.map_or(store.as_path(), Path::new)),
                    history_project: project,
                    history_session: session,
                    history_id: artifact,
                    bytes: 0,
                },
            );
        }
        // The same store, named as the producer names it, holding an id no
        // record in it carries. Named in the writer's spelling, because the
        // line below expects the path the resolver joins from it, and macOS
        // reaches the temporary `store` through a symlink the writer resolved.
        fixture_run::relay_harness_session(
            &dir,
            &fixture_run::HarnessSession {
                stream: HARNESS_STREAM,
                node: fixture_run::NODE_ID,
                member: "worker",
                history_dir: Some(&recorded.dir),
                history_project: &recorded.project,
                history_session: &recorded.session,
                history_id: UNRECORDED_HISTORY_ID,
                bytes: 0,
            },
        );
    });

    for (what, _, _, _, artifact) in &refused {
        let response = http::get(
            serving.address,
            &format!("/api/v2/runs/{}/artifacts/{artifact}", fixture_run::RUN_ID),
        );
        assert_eq!(response.status, 404, "{what}: {}", response.body);
        assert_eq!(
            response.json()["error"]["code"],
            json!("artifact_not_found"),
            "{what}"
        );
        assert!(
            !response.body.contains(HIDDEN_TRANSCRIPT),
            "{what} opened a transcript outside the store the run named: {}",
            response.body
        );
    }

    // A pointer the run did record, at a file that holds no entry by that id:
    // not a refusal, because nothing was followed anywhere it should not go, but
    // the resolver's own line naming the file and why — never an empty session.
    let unknown = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/artifacts/{UNRECORDED_HISTORY_ID}",
            fixture_run::RUN_ID
        ),
    );
    assert_eq!(unknown.status, 200, "{}", unknown.body);
    let unavailable = unknown.json()["unavailable"].clone();
    assert_eq!(
        unavailable,
        json!(format!(
            "transcript unavailable: {}: missing-entry",
            recorded.path.display()
        )),
        "{}",
        unknown.body
    );
    assert!(
        !unknown.body.contains(HIDDEN_TRANSCRIPT),
        "{}",
        unknown.body
    );
}

/// A pointer whose components *resolve* out of the store, which no check on how
/// they are spelled can catch.
///
/// The two names are held to bare names, and a bare name still reaches anywhere
/// on this host if what it names is a symlink: the store's project layer and the
/// session files inside it are written by processes this one does not run, and
/// the pointer at them comes off a *journal* — records written by dispatched
/// agents, which is exactly the input a reader is tempted to trust because it is
/// "ours". So the resolved path is proved to be under the resolved store before
/// it is opened, and this plants both escapes a store offers: a project
/// component that is a link to another store's project, and a session file that
/// is a link to another store's transcript. Each is recorded under the id of the
/// record it would have served, so the confinement being gone is the difference
/// between a `404` and that conversation's own bytes.
///
/// Three more cases hold the answer to what it must *not* break or blur. A store
/// named through a symlink of its own still serves — canonicalizing both sides
/// is what makes a real store reachable by a real name, and a check that
/// compared spellings would refuse this one. A session file that is a dangling
/// link is `Missing` and not a refusal: nothing resolved, so there is nothing to
/// refuse, and the operator's log must not fill with alarms about transcripts
/// that were merely rotated away. And the wire says the same `404
/// artifact_not_found` to all of them — where a refused path *went* is the
/// host's business and is said to the operator's log alone, which is why this
/// journey reads that log rather than asserting the distinction in prose.
#[cfg(unix)]
#[test]
fn a_history_pointer_that_resolves_out_of_the_store_is_refused_rather_than_opened() {
    use std::os::unix::fs::symlink;

    let host = tempfile::tempdir().expect("the host's directories");
    let store = host.path().join("store");
    let elsewhere = host.path().join("elsewhere");
    fs::create_dir_all(&store).expect("the store the run named");
    fs::create_dir_all(&elsewhere).expect("the store beside it");

    let recorded = harness_history::record(
        &store,
        "confined worker",
        "stay in the store",
        "the transcript the run named",
    );
    let by_another_name = harness_history::record(
        &store,
        "a worker named through a link",
        "reach a real store by a real name",
        "the store was reached through a link",
    );
    // The transcripts nothing on this run's pointer may reach. One per escape,
    // because the route serves the *first* event carrying an id and two cases
    // sharing one would prove only whichever came first.
    let through_project = harness_history::record(
        &elsewhere,
        "a linked to project worker",
        "a conversation this run never had",
        HIDDEN_TRANSCRIPT,
    );
    let through_session = harness_history::record(
        &elsewhere,
        "a linked to session worker",
        "another conversation this run never had",
        HIDDEN_TRANSCRIPT,
    );

    // A bare name for a project, which is a link onto the other store's own
    // project directory.
    symlink(
        elsewhere.join(&through_project.project),
        store.join(ESCAPING_PROJECT),
    )
    .expect("the project that leaves the store");
    // A bare name for a session, which is a link onto the other store's
    // transcript file. Listed by the store's own reader exactly as a real
    // session is, because to that reader it is one.
    symlink(
        &through_session.path,
        store
            .join(&recorded.project)
            .join(format!("{ESCAPING_SESSION}.jsonl")),
    )
    .expect("the session that leaves the store");
    // A session that resolves nowhere: listed, and then gone.
    symlink(
        store.join(&recorded.project).join("rotated-away.jsonl"),
        store
            .join(&recorded.project)
            .join(format!("{VANISHED_SESSION}.jsonl")),
    )
    .expect("the session that resolves nowhere");
    // The store, reached by a name of its own that is a link.
    let linked_store = host.path().join("store-by-another-name");
    symlink(&store, &linked_store).expect("the store under another name");

    let serving = Serving::start_with_log(|root| {
        let dir = fixture_run::write(root, fixture_run::RUN_ID);
        for session in [
            // The run's own transcript, named as the producer names it.
            (
                store.clone(),
                recorded.project.clone(),
                recorded.session.clone(),
                recorded.history_id.clone(),
            ),
            // The same store, named through a link to it.
            (
                linked_store.clone(),
                by_another_name.project.clone(),
                by_another_name.session.clone(),
                by_another_name.history_id.clone(),
            ),
            (
                store.clone(),
                ESCAPING_PROJECT.to_owned(),
                through_project.session.clone(),
                through_project.history_id.clone(),
            ),
            (
                store.clone(),
                recorded.project.clone(),
                ESCAPING_SESSION.to_owned(),
                through_session.history_id.clone(),
            ),
            (
                store.clone(),
                recorded.project.clone(),
                VANISHED_SESSION.to_owned(),
                VANISHED_HISTORY_ID.to_owned(),
            ),
        ] {
            let (named, project, file, artifact) = session;
            fixture_run::relay_harness_session(
                &dir,
                &fixture_run::HarnessSession {
                    stream: HARNESS_STREAM,
                    node: fixture_run::NODE_ID,
                    member: "worker",
                    history_dir: Some(&named),
                    history_project: &project,
                    history_session: &file,
                    history_id: &artifact,
                    bytes: 0,
                },
            );
        }
    });

    let artifact = |id: &str| {
        http::get(
            serving.address,
            &format!("/api/v2/runs/{}/artifacts/{id}", fixture_run::RUN_ID),
        )
    };

    // Asked for first, so that by the time the refusals below have been read off
    // the log a line about this one would already be on it.
    // A dangling link resolves nowhere, so there is nothing to refuse: it is a
    // transcript that went away, said in the resolver's own words.
    let vanished = artifact(VANISHED_HISTORY_ID);
    assert_eq!(vanished.status, 200, "{}", vanished.body);
    let said = vanished.json()["unavailable"].clone();
    assert!(
        said.as_str().is_some_and(|said| {
            said.starts_with("transcript unavailable: ") && said.ends_with(": missing-file")
        }),
        "{}",
        vanished.body
    );

    for (what, escaped) in [
        (
            "a project that is a link out of the store",
            &through_project,
        ),
        (
            "a session that is a link out of the store",
            &through_session,
        ),
    ] {
        let response = artifact(&escaped.history_id);
        assert_eq!(response.status, 404, "{what}: {}", response.body);
        assert_eq!(
            response.json()["error"]["code"],
            json!("artifact_not_found"),
            "{what}"
        );
        assert!(
            !response.body.contains(HIDDEN_TRANSCRIPT),
            "{what} opened a transcript outside the store the run named: {}",
            response.body
        );
        assert!(
            !response
                .body
                .contains(elsewhere.to_str().expect("utf-8 path")),
            "{what} told a reader where the path it refused went: {}",
            response.body
        );
    }

    // The store the pointer really named is still read, whichever name it was
    // reached by.
    for (what, expected, id) in [
        (
            "the store as the producer names it",
            "the transcript the run named",
            &recorded.history_id,
        ),
        (
            "the same store through a link",
            "the store was reached through a link",
            &by_another_name.history_id,
        ),
    ] {
        let served = artifact(id);
        assert_eq!(served.status, 200, "{what}: {}", served.body);
        let content: Value =
            serde_json::from_str(served.json()["content"].as_str().expect("content"))
                .expect("the record");
        assert_eq!(content["text"], json!(expected), "{what}");
    }

    // What the operator is told, and what they are not. A refusal names the
    // artifact — an id that crossed the identifier boundary — and never where
    // the path it refused resolved to.
    let said = serving.wait_until_said(&through_session.history_id);
    for escaped in [&through_project, &through_session] {
        assert!(
            said.contains(&format!(
                "artifact {}: refusing a oneharness session",
                escaped.history_id
            )),
            "the operator was not told their journal carries a pointer that escapes: {said}"
        );
    }
    assert!(
        !said.contains(elsewhere.to_str().expect("utf-8 path")),
        "the refusal put the resolved location on the log: {said}"
    );
    assert!(
        !said.contains(VANISHED_HISTORY_ID),
        "a transcript that is merely gone was reported as a refusal: {said}"
    );
    for served in [&recorded, &by_another_name] {
        assert!(
            !said.contains(&served.history_id),
            "a transcript that was served was reported as a refusal: {said}"
        );
    }
}

/// A pointer that names no store at all resolves against oneharness's own
/// default one.
///
/// The producer publishes `history_dir` only when the store is not the default,
/// and this crate takes no flag and no config key of its own for that path: a
/// second source for it is how a reader and a writer come to disagree about
/// where the transcripts on a host are. What it resolves is what every
/// oneharness process here resolves — the platform state directory — which is
/// what this drives, by running the server with that directory named.
#[cfg(unix)]
#[test]
fn a_pointer_naming_no_store_reads_the_one_every_oneharness_process_here_resolves() {
    let state = tempfile::tempdir().expect("the platform state directory");
    let store = state.path().join("oneharness").join("history");
    fs::create_dir_all(&store).expect("the default store");
    let recorded = harness_history::record(
        &store,
        "default store worker",
        "write into the default store",
        "the default store is where this landed",
    );
    let (workspace, runs) = fixture_run::workspace();
    let dir = fixture_run::write(&runs, fixture_run::RUN_ID);
    fixture_run::relay_harness_session(
        &dir,
        &fixture_run::HarnessSession {
            stream: HARNESS_STREAM,
            node: fixture_run::NODE_ID,
            member: "worker",
            history_dir: None,
            history_project: &recorded.project,
            history_session: &recorded.session,
            history_id: &recorded.history_id,
            bytes: recorded.bytes(),
        },
    );
    let serving = Serving::start_in(
        workspace,
        &[("XDG_STATE_HOME", state.path().to_str().expect("utf-8"))],
    );

    let response = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/artifacts/{}",
            fixture_run::RUN_ID,
            recorded.history_id
        ),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    let content: Value =
        serde_json::from_str(response.json()["content"].as_str().expect("content"))
            .expect("the record");
    assert_eq!(
        content["text"],
        json!("the default store is where this landed")
    );
}

/// The engine's own label set for one launch under a run, in oneharness's wire
/// format: what `ONEHARNESS_HISTORY_LABELS` carries into every harness turn of
/// that launch, composed by the engine's own composer over what the repository
/// stamped.
fn stamped(run: &str, launched: onepipeline::agents::Launched<'_>) -> String {
    onepipeline::agents::compose_labels(
        Some("role=engineer"),
        &onepipeline::agents::Stamp {
            run,
            project: Some(fixture_run::PLAN_PROJECT),
            launched,
        },
    )
    .expect("the engine composes the labels")
}

/// A node-scope launch of `node`, at its first attempt.
fn node_launch(node: &str) -> onepipeline::agents::Launched<'_> {
    onepipeline::agents::Launched::Node {
        node,
        step: None,
        attempt: std::num::NonZeroU32::MIN,
    }
}

/// Record one session a launch under `run` wrote, into `store`, the way a
/// oneharness under the engine's overlay records one: labelled as the engine
/// stamped the launch, and pointed at from the run's own pointer file.
fn launched_session(
    store: &Path,
    root: &Path,
    run: &str,
    launched: onepipeline::agents::Launched<'_>,
    name: &str,
    text: &str,
) -> harness_history::Recorded {
    let pointer_file = onepipeline::views::RunPaths::under(root, run).oneharness_sessions();
    harness_history::record_pointed(
        store,
        &harness_history::Pointed {
            pointer_file: &pointer_file,
            labels: &stamped(run, launched),
        },
        name,
        "do the work the node asks",
        text,
    )
}

/// One served agent entry, read back to the session file its pointer line
/// names: the record served under the entry's own `run_id` and history id is
/// the one the writer wrote, in the file the entry says it is in.
fn assert_opens_to_transcript(
    serving: &Serving,
    entry: &Value,
    recorded: &harness_history::Recorded,
    text: &str,
) {
    assert_eq!(entry["history_session"], json!(recorded.session), "{entry}");
    assert_eq!(entry["history_project"], json!(recorded.project), "{entry}");
    assert_eq!(
        entry["history_file"],
        json!(recorded.path.display().to_string()),
        "the entry names the file the writer wrote: {entry}"
    );
    let runs = entry["runs"].as_array().expect("the harness runs");
    assert_eq!(runs.len(), 1, "{entry}");
    assert_eq!(runs[0]["history_id"], json!(recorded.history_id));
    assert_eq!(runs[0]["harness_id"], json!("claude-code:alternate"));
    assert_eq!(runs[0]["harness"], json!("claude-code"));
    assert_eq!(runs[0]["variant"], json!("alternate"));
    assert!(runs[0]["started"]
        .as_str()
        .is_some_and(|at| at.ends_with('Z')));
    // The link: the run the entry names, and the harness run's history id, on
    // the artifact route — the same resolution a relayed session opens through.
    let run = entry["run_id"]
        .as_str()
        .expect("the run the entry is under");
    let response = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{run}/artifacts/{}",
            runs[0]["history_id"].as_str().expect("a history id")
        ),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    let body = response.json();
    assert_eq!(body["kind"], json!("oneharness_session"));
    let content: Value =
        serde_json::from_str(body["content"].as_str().expect("content")).expect("the record");
    assert_eq!(
        content["history_id"],
        json!(recorded.history_id),
        "{content}"
    );
    assert_eq!(
        content["session"],
        json!(recorded.session),
        "the record served is from the session file the pointer line names: {content}"
    );
    assert_eq!(content["text"], json!(text), "{content}");
}

/// Every agent a run launched, off the run's own pointer file, each opening to
/// the transcript in the store oneharness itself kept it in.
///
/// Three runs under one project, recorded the way the engine's overlay has a
/// oneharness record them — the labels the launch was stamped with, and one
/// pointer line per harness run appended to the run's own file — through that
/// library's own writer, into a store under the journey's own state directory.
/// Nothing is relayed into any journal: these sessions are the ones only the
/// pointer file names, and the artifact route opens each through it.
#[test]
fn the_agents_a_run_launched_are_served_off_its_pointer_file_and_open_to_their_transcripts() {
    const QUIET_RUN: &str = "run-20260807-e7f8a9";
    let (workspace, root) = fixture_run::workspace();
    let store = workspace.path().join("oneharness-history");
    for run in [fixture_run::RUN_ID, fixture_run::OTHER_RUN_ID, QUIET_RUN] {
        fixture_run::write(&root, run);
    }
    // The first run: a worker under its node and the run's observer. The
    // second: one worker. The third launched nothing yet, so it has no file.
    let worker = launched_session(
        &store,
        &root,
        fixture_run::RUN_ID,
        node_launch(fixture_run::NODE_ID),
        "contract interface worker",
        "the route table is landed",
    );
    let observer = launched_session(
        &store,
        &root,
        fixture_run::RUN_ID,
        onepipeline::agents::Launched::Observer,
        "monitor",
        "nothing has been quiet for long",
    );
    let other = launched_session(
        &store,
        &root,
        fixture_run::OTHER_RUN_ID,
        node_launch(fixture_run::REVIEW_NODE_ID),
        "reviewer",
        "the review is approved",
    );
    let serving = Serving::start_in(workspace, &[]);

    for query in [
        "scope=run".to_owned(),
        format!("scope=node&node={}", fixture_run::NODE_ID),
    ] {
        let timeline = http::get(
            serving.address,
            &format!("/api/v2/runs/{}/timeline?{query}", fixture_run::RUN_ID),
        )
        .json();
        let spans = timeline["spans"].as_array().expect("timeline spans");
        let worker_span = spans
            .iter()
            .find(|s| s["harness_scope"] == "node")
            .expect("worker harness");
        assert_eq!(worker_span["node_id"], fixture_run::NODE_ID);
        assert_eq!(worker_span["reference"]["kind"], "oneharness_session");
        assert!(!http::get(
            serving.address,
            &format!(
                "/api/v2/runs/{}/artifacts/{}",
                fixture_run::RUN_ID,
                worker_span["reference"]["value"]
                    .as_str()
                    .expect("history id")
            )
        )
        .json()["content"]
            .as_str()
            .expect("transcript")
            .is_empty());
        let observer_span = spans.iter().find(|s| s["harness_scope"] == "observer");
        if query == "scope=run" {
            let observer = observer_span.expect("observer harness");
            assert_eq!(
                observer["parent_id"],
                format!("run.{}", fixture_run::RUN_ID)
            );
            assert!(observer.get("node_id").is_none());
        } else {
            assert!(observer_span.is_none());
        }
    }

    // The run's agents: both sessions, each carrying the engine's keys and the
    // repository's own, in the order they first appeared.
    let response = http::get(
        serving.address,
        &format!("/api/v2/runs/{}/agents", fixture_run::RUN_ID),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    let body = response.json();
    assert_enveloped(&body);
    assert_eq!(body["run_id"], json!(fixture_run::RUN_ID));
    assert_eq!(body["skipped"], json!(0));
    let sessions = body["sessions"].as_array().expect("sessions");
    assert_eq!(sessions.len(), 2, "{body}");
    assert_opens_to_transcript(&serving, &sessions[0], &worker, "the route table is landed");
    // The name as the writer keeps it, which is its own sanitised spelling.
    assert_eq!(
        sessions[0]["name"],
        json!(oneharness_core::domain::history::sanitize_name(
            "contract interface worker"
        ))
    );
    assert_eq!(sessions[0]["run_id"], json!(fixture_run::RUN_ID));
    assert_eq!(
        sessions[0]["labels"],
        json!({
            "onepipeline.attempt": "1",
            "onepipeline.node": fixture_run::NODE_ID,
            "onepipeline.project": fixture_run::PLAN_PROJECT,
            "onepipeline.run_id": fixture_run::RUN_ID,
            "onepipeline.scope": "node",
            "role": "engineer",
        }),
        "{body}"
    );
    // The store the journey wrote into, in the spelling the writer records —
    // the resolved one, which is not the path passed in wherever a temporary
    // directory is reached through a symlink.
    assert_eq!(
        sessions[0]["history_dir"],
        json!(worker.dir.display().to_string()),
        "{body}"
    );
    assert!(
        sessions[0]["project"]
            .as_str()
            .is_some_and(|cwd| cwd.ends_with("project")),
        "the directory the harness ran in: {body}"
    );
    assert_opens_to_transcript(
        &serving,
        &sessions[1],
        &observer,
        "nothing has been quiet for long",
    );
    assert_eq!(
        sessions[1]["labels"]["onepipeline.scope"],
        json!("observer")
    );
    assert!(sessions[1]["labels"].get("onepipeline.node").is_none());

    // One node's: the worker alone. A node that dispatched nothing is an empty
    // list, not an error.
    let node = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/nodes/{}/agents",
            fixture_run::RUN_ID,
            fixture_run::NODE_ID
        ),
    )
    .json();
    assert_enveloped(&node);
    assert_eq!(node["node"], json!(fixture_run::NODE_ID));
    assert_eq!(
        node["sessions"]
            .as_array()
            .expect("sessions")
            .iter()
            .map(|entry| entry["history_session"].clone())
            .collect::<Vec<_>>(),
        vec![json!(worker.session)],
        "{node}"
    );
    let none = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/nodes/{}/agents",
            fixture_run::RUN_ID,
            fixture_run::REVIEW_NODE_ID
        ),
    );
    assert_eq!(none.status, 200, "{}", none.body);
    assert_eq!(none.json()["sessions"], json!([]));

    // A run with no pointer file is an empty list, not an error.
    let quiet = http::get(serving.address, &format!("/api/v2/runs/{QUIET_RUN}/agents"));
    assert_eq!(quiet.status, 200, "{}", quiet.body);
    assert_eq!(quiet.json()["sessions"], json!([]));
    assert_eq!(quiet.json()["skipped"], json!(0));

    // The count beside the run's detail is the number of sessions the agents
    // route answers: two, and zero for the run that launched nothing.
    for (run, expected) in [(fixture_run::RUN_ID, 2), (QUIET_RUN, 0)] {
        let detail = http::get(serving.address, &format!("/api/v2/runs/{run}")).json();
        assert_eq!(
            detail["run"]["agent_count"],
            json!(expected),
            "{run}: {detail}"
        );
    }

    // The project's: the union over its three runs, each entry naming the run
    // it is under, and the count beside the project on both routes that serve
    // the group.
    let project = http::get(
        serving.address,
        &format!(
            "/api/v2/projects/{}/agents",
            fixture_run::PLAN_PROJECT.replace(':', "%3A")
        ),
    );
    assert_eq!(project.status, 200, "{}", project.body);
    let body = project.json();
    assert_enveloped(&body);
    assert_eq!(body["project"], json!(fixture_run::PLAN_PROJECT));
    let sessions = body["sessions"].as_array().expect("sessions");
    assert_eq!(sessions.len(), 3, "{body}");
    let by_run = |run: &str| -> Vec<&Value> {
        sessions
            .iter()
            .filter(|entry| entry["run_id"] == json!(run))
            .collect()
    };
    assert_eq!(by_run(fixture_run::RUN_ID).len(), 2, "{body}");
    let others = by_run(fixture_run::OTHER_RUN_ID);
    assert_eq!(others.len(), 1, "{body}");
    assert_opens_to_transcript(&serving, others[0], &other, "the review is approved");
    let groups = http::get(serving.address, "/api/v2/projects").json();
    let group = groups["projects"]
        .as_array()
        .expect("projects")
        .iter()
        .find(|group| group["project"] == json!(fixture_run::PLAN_PROJECT))
        .expect("the fixture's project");
    assert_eq!(group["agent_count"], json!(3), "{groups}");
    let group = http::get(
        serving.address,
        &format!(
            "/api/v2/projects/{}",
            fixture_run::PLAN_PROJECT.replace(':', "%3A")
        ),
    )
    .json();
    assert_eq!(group["agent_count"], json!(3), "{group}");

    // A run that is not there, and a project no run was launched from, are the
    // contract's own not-found on every one of the three.
    let missing = http::get(serving.address, "/api/v2/runs/run-20260807-000000/agents");
    assert_eq!(missing.status, 404, "{}", missing.body);
    assert_eq!(missing.json()["error"]["code"], json!("run_not_found"));
    let missing = http::get(
        serving.address,
        "/api/v2/runs/run-20260807-000000/nodes/contract-interface/agents",
    );
    assert_eq!(missing.status, 404, "{}", missing.body);
    assert_eq!(missing.json()["error"]["code"], json!("run_not_found"));
    let missing = http::get(serving.address, "/api/v2/projects/local-md%3Anobody/agents");
    assert_eq!(missing.status, 404, "{}", missing.body);
    assert_eq!(missing.json()["error"]["code"], json!("project_not_found"));
}

/// A pointer file the engine's own reader cannot read is the engine's refusal
/// on the agents route, and leaves the count beside the run absent rather
/// than a zero a reader would take for "nothing launched".
///
/// The project the run is under answers the same way, on all three of its
/// routes: a group's count is the union over its runs, so one run it cannot
/// read is a count it cannot state, and the listing itself is the engine's
/// refusal rather than a union quietly missing a run's share of it.
#[test]
fn a_pointer_file_that_cannot_be_read_is_refused_and_leaves_the_count_absent() {
    let serving = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
        // A directory where the file should be: there, and not readable as one.
        fs::create_dir_all(
            onepipeline::views::RunPaths::under(root, fixture_run::RUN_ID).oneharness_sessions(),
        )
        .expect("a directory in the pointer file's place");
    });
    let response = http::get(
        serving.address,
        &format!("/api/v2/runs/{}/agents", fixture_run::RUN_ID),
    );
    assert_eq!(response.status, 422, "{}", response.body);
    assert_eq!(response.json()["error"]["code"], json!("refused"));
    for query in [
        "scope=run".to_owned(),
        format!("scope=node&node={}", fixture_run::NODE_ID),
    ] {
        let timeline = http::get(
            serving.address,
            &format!("/api/v2/runs/{}/timeline?{query}", fixture_run::RUN_ID),
        );
        assert_eq!(timeline.status, 422, "{}", timeline.body);
        assert_eq!(timeline.json()["error"]["code"], "refused");
    }
    let detail = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::RUN_ID),
    )
    .json();
    assert!(
        detail["run"].get("agent_count").is_none(),
        "a count nothing could read is served absent, not as a zero: {detail}"
    );

    // The project the run is under: the listing is the same refusal, and both
    // routes that carry the group's count leave it absent for the same reason.
    let encoded = fixture_run::PLAN_PROJECT.replace(':', "%3A");
    let listing = http::get(
        serving.address,
        &format!("/api/v2/projects/{encoded}/agents"),
    );
    assert_eq!(listing.status, 422, "{}", listing.body);
    assert_eq!(listing.json()["error"]["code"], json!("refused"));
    let group = http::get(serving.address, &format!("/api/v2/projects/{encoded}")).json();
    assert!(
        group.get("agent_count").is_none(),
        "the group's count is the union over its runs, and one it could not read leaves \
         it absent rather than short: {group}"
    );
    let groups = http::get(serving.address, "/api/v2/projects").json();
    let listed = groups["projects"]
        .as_array()
        .expect("projects")
        .iter()
        .find(|group| group["project"] == json!(fixture_run::PLAN_PROJECT))
        .expect("the fixture's project");
    assert!(
        listed.get("agent_count").is_none(),
        "the row carries the same absent count as the group: {groups}"
    );
}

/// The stream `oneagentgraph` relays a member's oneharness invocation on.
const HARNESS_STREAM: &str = "node-scope-1786925518098-3163646";
/// A history id well-formed enough to ask for and recorded by nothing.
const UNRECORDED_HISTORY_ID: &str = "01a00d0f-c094-7660-b26c-8a53baaf9c3b";
/// What the store beside the one the run named holds. No response may carry it.
const HIDDEN_TRANSCRIPT: &str = "a conversation from a store this run never named";
/// A bare name for a project, which is a link onto another store's project.
///
/// This and the three below are `unix` for the reason their journey is: planting
/// a link needs a privilege Windows CI does not hold. Gated rather than deleted
/// or allowed, so the file still says on every platform what is confined there.
#[cfg(unix)]
const ESCAPING_PROJECT: &str = "a-project-that-is-a-link";
/// A bare name for a session, which is a link onto another store's transcript.
#[cfg(unix)]
const ESCAPING_SESSION: &str = "a-session-that-is-a-link";
/// A bare name for a session whose file resolves to nothing at all.
#[cfg(unix)]
const VANISHED_SESSION: &str = "a-session-that-went-away";
/// The id recorded for that vanished session. Well-formed and readable nowhere.
#[cfg(unix)]
const VANISHED_HISTORY_ID: &str = "01a00d0f-c094-7660-b26c-8a53baaf9c3c";

/// Every file under a directory, in a stable order.
///
/// Scoped to `unix` because its only caller is: the read-only-store journey
/// above proves itself by taking every mode down to read-only, which is a
/// `unix` permission model. Gated rather than deleted or allowed, so the file
/// still says on every platform which journey this exists for.
#[cfg(unix)]
fn walk(root: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    let mut entries: Vec<std::path::PathBuf> = fs::read_dir(root)
        .expect("read the store")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .collect();
    entries.sort();
    for entry in entries {
        if entry.is_dir() {
            found.push(entry.clone());
            found.extend(walk(&entry));
        } else {
            found.push(entry);
        }
    }
    found
}

/// Every file in a store, by name, bytes and modification time — the whole of
/// what a read must leave alone.
///
/// `unix`-only for the same reason as `walk`, which it is built on: the one
/// journey that compares a store across a read is.
#[cfg(unix)]
fn store_state(
    root: &std::path::Path,
) -> Vec<(
    std::path::PathBuf,
    Option<Vec<u8>>,
    Option<std::time::SystemTime>,
)> {
    walk(root)
        .into_iter()
        .map(|path| {
            let metadata = fs::metadata(&path).ok();
            (
                path.clone(),
                fs::read(&path).ok(),
                metadata.and_then(|metadata| metadata.modified().ok()),
            )
        })
        .collect()
}

/// The conversation label is what makes a turn reachable, and nothing else is.
///
/// `oneagentgraph` stamps `session` into an envelope's labels on its four turn
/// kinds and on no other, and this crate's whole conversation surface keys off
/// it: the transcripts a run detail lists, the reference a timeline hangs on a
/// relayed turn in *both* scopes, and the document the transcript route serves.
/// A producer that stopped stamping it served every run an empty
/// `conversations` here with nothing failing, which is what this journey exists
/// to stop happening twice — so it asserts the reachable chain and, on the same
/// store, that an agentgraph record carrying no label reaches none of it.
#[test]
fn the_conversation_label_a_producer_stamps_is_what_makes_a_turn_reachable() {
    let serving = two_runs();
    // A relayed record of the same kind, on the same node, that the producer
    // stamped no session onto: the label is the difference, so the timeline must
    // hang no transcript on it.
    fixture_run::append_relayed(
        &serving.run_dir(fixture_run::RUN_ID),
        "agentgraph",
        "turn-started",
        json!({
            "run_id": fixture_run::RUN_ID,
            "node": fixture_run::NODE_ID,
            "member": "worker",
            "persona": "worker",
        }),
        json!({ "turn": 9 }),
    );
    // And one carrying a label no route could resolve. A session id is what a
    // client addresses a transcript by, so a label the conversation route would
    // refuse must reach no listing, no turn id and no count either — a number
    // beside a node that folded in a session nobody can open is the same broken
    // promise as no number at all.
    fixture_run::append_relayed(
        &serving.run_dir(fixture_run::RUN_ID),
        "agentgraph",
        "turn-started",
        json!({
            "run_id": fixture_run::RUN_ID,
            "node": fixture_run::NODE_ID,
            "member": "worker",
            "persona": "worker",
            "session": "../not-a-session",
        }),
        json!({ "turn": 10, "role": "assistant" }),
    );

    let detail = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}?include_conversations=true",
            fixture_run::RUN_ID
        ),
    )
    .json();
    let listed: Vec<&str> = detail["conversations"]
        .as_array()
        .expect("conversations")
        .iter()
        .filter_map(|document| document["conversation"]["id"].as_str())
        .collect();
    assert_eq!(
        listed,
        vec![
            fixture_run::CONVERSATION_ID,
            &format!("{}.judge", fixture_run::CONVERSATION_ID),
            fixture_run::REVIEW_CONVERSATION_ID,
            fixture_run::REVIEW_JUDGE_CONVERSATION_ID
        ],
        "one transcript per labelled session — plus the judge each one's report \
         holds — and none for the unlabelled record: {detail}"
    );
    // And the count beside the node is the same reading: an unlabelled record
    // reaches no transcript, so counting it would leave a reader who trusted the
    // number one turn short when they opened the transcript.
    let counted = detail["run"]["nodes"]
        .as_array()
        .expect("the rows")
        .iter()
        .find(|row| row["node"] == json!(fixture_run::NODE_ID))
        .expect("the worker node")["turns"]
        .clone();
    assert_eq!(
        counted,
        json!(detail["conversations"][0]["conversation"]["turns"]
            .as_array()
            .expect("its turns")
            .len())
    );

    // Both scopes, because a reader arrives at a turn from either: the run's own
    // timeline and the node's are two readings of the same records, and a
    // reference on one alone is a transcript half the readers cannot open.
    for (scope, expected) in [
        (
            "scope=run".to_owned(),
            vec![
                fixture_run::CONVERSATION_ID,
                fixture_run::REVIEW_CONVERSATION_ID,
            ],
        ),
        (
            format!("scope=node&node={}", fixture_run::NODE_ID),
            vec![fixture_run::CONVERSATION_ID],
        ),
    ] {
        let timeline = http::get(
            serving.address,
            &format!("/api/v2/runs/{}/timeline?{scope}", fixture_run::RUN_ID),
        )
        .json();
        let mut referenced: Vec<String> = Vec::new();
        let mut unlabelled = 0;
        for event in relayed(&timeline, "turn-started") {
            match &event["reference"] {
                Value::Null => unlabelled += 1,
                reference => {
                    assert_eq!(
                        reference["kind"],
                        json!("conversation"),
                        "{scope}: a relayed turn points at its transcript: {event}"
                    );
                    let session = reference["value"].as_str().expect("a session").to_owned();
                    if !referenced.contains(&session) {
                        referenced.push(session);
                    }
                }
            }
        }
        assert_eq!(referenced, expected, "{scope}: {timeline}");
        assert_eq!(
            unlabelled, 2,
            "{scope}: the record with no label and the one with a label no route \
             resolves are both served, with no transcript hung on either"
        );

        // Every reference is followed, because a reference a reader cannot open
        // is the same failure as no reference at all.
        for session in &referenced {
            let served = http::get(
                serving.address,
                &format!(
                    "/api/v2/runs/{}/conversations/{session}",
                    fixture_run::RUN_ID
                ),
            );
            assert_eq!(served.status, 200, "{session}: {}", served.body);
            let body = served.json();
            assert_eq!(body["conversation"]["id"], json!(session));
            assert!(
                !body["conversation"]["turns"]
                    .as_array()
                    .expect("turns")
                    .is_empty(),
                "{session} has the turns the timeline counted: {body}"
            );
        }
    }
}

/// Every event of one kind a timeline served, whatever span it sits under.
fn relayed(timeline: &Value, kind: &str) -> Vec<Value> {
    fn under(span: &Value, kind: &str, found: &mut Vec<Value>) {
        for event in span["events"].as_array().into_iter().flatten() {
            if event["kind"] == json!(kind) {
                found.push(event.clone());
            }
        }
        for child in span["children"].as_array().into_iter().flatten() {
            under(child, kind, found);
        }
    }
    let mut found = Vec::new();
    for span in timeline["spans"].as_array().into_iter().flatten() {
        under(span, kind, &mut found);
    }
    found
}

#[test]
fn a_route_the_contract_does_not_define_still_answers_in_the_error_contract() {
    let serving = two_runs();
    let response = http::get(serving.address, "/api/v2/nope");
    assert_eq!(response.status, 404);
    assert_eq!(response.json()["error"]["code"], json!("no_such_route"));
}

#[test]
fn the_stream_opens_with_a_fresh_snapshot_and_invalidates_on_a_live_append() {
    let serving = two_runs();
    let mut stream = http::stream(serving.address, "/api/v2/events", None);
    assert_eq!(stream.status, 200);

    let snapshot = stream.next_frame().expect("a first frame");
    assert_eq!(snapshot.event, "snapshot");
    assert_eq!(snapshot.id, "0");
    let listed = snapshot.json();
    assert_enveloped(&listed);
    assert_eq!(
        listed["runs"].as_array().map(Vec::len),
        Some(2),
        "the snapshot carries every run, settled or not"
    );

    // A real append to a real journal, exactly as the running loop makes one.
    fixture_run::append(
        &serving.run_dir(fixture_run::RUN_ID),
        "planner-surface-queued",
        json!({
            "kind": "decision",
            "message": "which way?",
            "source": "planner",
            "blocking": true,
        }),
    );

    let changed = stream.next_frame().expect("the append is noticed");
    assert_eq!(changed.event, "run.changed");
    assert_eq!(changed.json()["run_id"], json!(fixture_run::RUN_ID));
    assert_eq!(changed.id, "1", "cursors are monotonic within a connection");
}

/// A `run_id` on the stream is the id a client turns straight back into
/// `GET /api/v2/runs/{run}`. A directory whose name the contract's own boundary
/// would refuse is one the stream must not point a client at, so it is passed
/// over rather than announced as a run to go and read.
#[test]
fn a_run_directory_the_contract_cannot_name_is_never_announced_on_the_stream() {
    let unnameable = "a run with spaces";
    let serving = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
        fixture_run::write(root, unnameable);
    });
    let mut stream = http::stream(serving.address, "/api/v2/events", None);
    assert_eq!(stream.next_frame().expect("a snapshot").event, "snapshot");

    // Both move: only the one a client could refetch is reported.
    fixture_run::append(&serving.run_dir(unnameable), "node-ready", json!({}));
    fixture_run::append(
        &serving.run_dir(fixture_run::RUN_ID),
        "node-ready",
        json!({}),
    );

    let changed = stream.next_frame().expect("the append is noticed");
    assert_eq!(changed.event, "run.changed");
    assert_eq!(
        changed.json()["run_id"],
        json!(fixture_run::RUN_ID),
        "the stream named a run the route would refuse"
    );
}

#[test]
fn a_run_that_leaves_the_root_is_reported_removed() {
    // Settled, so the server's reads of it write nothing (see `Serving::take_out`).
    let serving = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
        fixture_run::write(root, fixture_run::OTHER_RUN_ID);
        fixture_run::summarize(root, fixture_run::OTHER_RUN_ID);
    });
    let mut stream = http::stream(serving.address, "/api/v2/events", None);
    assert_eq!(stream.next_frame().expect("a snapshot").event, "snapshot");

    let taken_out = serving.take_out(fixture_run::OTHER_RUN_ID);

    let removed = stream.next_frame().expect("the removal is noticed");
    assert_eq!(removed.event, "run.removed");
    assert_eq!(removed.json()["run_id"], json!(fixture_run::OTHER_RUN_ID));
    assert!(
        !serving.run_dir(fixture_run::OTHER_RUN_ID).exists(),
        "the server made the removed run again"
    );
    std::fs::remove_dir_all(&taken_out).expect("the moved run is deleted");
}

#[test]
fn a_reconnect_carrying_a_cursor_still_opens_with_a_snapshot() {
    let serving = two_runs();
    let mut resumed = http::stream(serving.address, "/api/v2/events", Some("41"));
    let first = resumed.next_frame().expect("a first frame");
    assert_eq!(
        first.event, "snapshot",
        "this process retains no history to replay, so a reconnect is re-snapshotted"
    );
    assert_eq!(
        first.id, "41",
        "the cursor only continues the numbering across the reconnect"
    );
}

#[test]
fn a_crafted_last_event_id_cannot_stop_a_client_reconnecting() {
    let serving = two_runs();
    let mut stream = http::stream(serving.address, "/api/v2/events", Some("not-a-cursor"));
    let first = stream.next_frame().expect("a first frame");
    assert_eq!(first.event, "snapshot");
    assert_eq!(
        first.id, "0",
        "an id this process could not have issued is ignored"
    );
}

#[test]
fn a_watched_run_that_is_not_one_is_refused_before_the_stream_opens() {
    let serving = two_runs();
    let response = http::get(serving.address, "/api/v2/events?run_id=..%2Fetc");
    assert_eq!(response.status, 422);
    assert_eq!(response.json()["error"]["code"], json!("invalid_run_id"));
}

#[test]
fn a_run_recorded_with_no_events_serves_a_null_last_event() {
    let serving = Serving::start(|root| {
        let dir = fixture_run::write(root, fixture_run::RUN_ID);
        std::fs::write(dir.join("events.jsonl"), "").expect("a journal with nothing in it");
    });
    let body = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::RUN_ID),
    )
    .json();
    assert_eq!(
        body["run"]["last_event"],
        Value::Null,
        "never an empty string: a just-launched run has recorded nothing"
    );
    assert_eq!(body["run"]["timing"]["wall_ms"], json!(0));
}

#[test]
fn a_journal_line_this_build_cannot_read_does_not_stop_the_run_being_served() {
    let serving = Serving::start(|root| {
        let dir = fixture_run::write(root, fixture_run::RUN_ID);
        let journal = dir.join("events.jsonl");
        let existing = std::fs::read_to_string(&journal).expect("the journal");
        std::fs::write(
            &journal,
            format!("{existing}{{\"v\":99,\"from\":\"a newer schema\"}}\n"),
        )
        .expect("append a line from the future");
    });
    let response = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::RUN_ID),
    );
    assert_eq!(response.status, 200);
    assert_eq!(
        response.json()["graph"]["node_status"][fixture_run::NODE_ID],
        json!("done"),
        "a reader skips records it cannot read rather than refusing the run around them"
    );
}

#[test]
fn a_directory_that_records_no_launch_is_not_a_run() {
    let serving = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
        std::fs::create_dir_all(root.join("not-a-run")).expect("a stray directory");
        std::fs::write(root.join("not-a-run/notes.txt"), "scratch").expect("stray contents");
    });
    let body = http::get(serving.address, "/api/v2/runs?include_settled=true").json();
    let ids: Vec<&str> = body["runs"]
        .as_array()
        .expect("runs")
        .iter()
        .filter_map(|run| run["run_id"].as_str())
        .collect();
    assert_eq!(ids, vec![fixture_run::RUN_ID]);
}

/// A server that was serving, asked to stop the given way, exits `0` before
/// `STOP_DEADLINE`.
///
/// Being asked to stop is the *normal* end of a read surface, so anything else —
/// a non-zero status, or a shutdown a supervisor has to escalate to `SIGKILL` —
/// is a clean stop reported as a crash by everything supervising this process.
#[cfg(unix)]
fn assert_stops_cleanly(stop: Stop) {
    let serving = two_runs();
    // Proves it was serving before it was asked, so a `0` here cannot be a
    // process that failed to start.
    assert_eq!(http::get(serving.address, "/healthz").status, 200);
    let status = serving.stop_on(stop);
    assert_eq!(
        status.code(),
        Some(0),
        "being asked to stop is the normal end of a read surface: {status}"
    );
}

/// Unix only: `Serving::stop_on` needs a stop a parent can *ask* for, and
/// Windows has none — see `tests/support/serving.rs`'s `ask_to_stop`.
#[cfg(unix)]
#[test]
fn a_server_a_supervisor_asks_to_stop_finishes_cleanly() {
    assert_stops_cleanly(Stop::Terminate);
}

/// The other half of the same contract. `SIGINT` is what a terminal sends, and a
/// server that handled only `SIGTERM` would be killed by it — the same 130-shaped
/// failure as the 143 the published binary gave, just from the other signal.
#[cfg(unix)]
#[test]
fn a_server_interrupted_at_a_terminal_finishes_cleanly() {
    assert_stops_cleanly(Stop::Interrupt);
}

/// A subscriber must not be able to hold the shutdown open, and must not have
/// its response cut off mid-frame either.
///
/// Those pull in opposite directions, and the server resolves them at the frame
/// boundary: the stop is noticed at the reader's next poll, so the frames
/// already written arrive whole and the stream is then closed at the end of one
/// rather than the socket being dropped in the middle of one. This asserts both
/// halves — the client sees a clean end of stream, and the process still exits
/// `0` inside the bound with the subscription open.
#[cfg(unix)]
#[test]
fn a_server_asked_to_stop_ends_its_open_streams_rather_than_waiting_on_them() {
    let serving = two_runs();
    let mut stream = http::stream(serving.address, "/api/v2/events", None);
    assert_eq!(stream.status, 200);
    let snapshot = stream.next_frame().expect("a first frame");
    assert_eq!(snapshot.event, "snapshot");

    let address = serving.address;
    let status = serving.stop_on(Stop::Terminate);
    assert_eq!(status.code(), Some(0), "a subscriber held the stop open");

    // Read to the end from *this* side: the server closed the stream, so the
    // remaining frames are whole and then it ends. A truncated frame would come
    // back as a parse failure here, and a dropped socket as a read error.
    while let Some(frame) = stream.next_frame() {
        let _ = frame.json();
    }
    assert!(
        std::net::TcpStream::connect(address).is_err(),
        "the process exited but something is still listening on {address}"
    );
}

/// A server over the run that is still being driven.
fn live_run() -> Serving {
    Serving::start(|root| {
        fixture_run::write_live(root, fixture_run::RUN_ID);
    })
}

#[test]
fn a_live_run_reports_what_it_is_doing_and_what_it_is_waiting_on() {
    let serving = live_run();
    let body = http::get(serving.address, "/api/v2/runs?include_settled=false").json();
    let run = &body["runs"][0];
    assert_eq!(run["run_id"], json!(fixture_run::RUN_ID));
    assert_eq!(run["state"], json!("active"), "a live run is not settled");
    // A decision point is outstanding — a human action nobody has attested — and
    // that is what the run is doing, whatever else is dispatched beside it.
    assert_eq!(run["phase"], json!("deciding"));
    assert_eq!(run["timing_quality"], json!("partial"));
    assert_eq!(run["launch"]["launcher"], json!("codex"));
    // The human action is waiting and the node behind it is gated by it.
    assert_eq!(run["node_counts"]["waiting"], json!(1));
    assert_eq!(run["node_counts"]["blocked"], json!(1));
    assert_eq!(run["node_counts"]["done"], json!(1));

    // Every millisecond of the run's clock has exactly one home: the lanes the
    // wire names a fraction for, and the residue nothing measured.
    let timing = &run["timing"];
    let ms = |key: &str| {
        timing[key]
            .as_u64()
            .unwrap_or_else(|| panic!("{key}: {timing}"))
    };
    // The sibling's own invariant, carried onto the wire: its measured buckets
    // sum exactly to the whole, so the residue is what nothing measured.
    let measured: u64 = [
        "agent_seconds",
        "judge_seconds",
        "llmlint_seconds",
        "gate_seconds",
        "publication_wait_seconds",
        "lock_wait_seconds",
        "setup_seconds",
        "scheduling_seconds",
    ]
    .iter()
    .filter_map(|lane| timing[*lane].as_u64())
    .sum();
    assert!(
        measured * 1_000 + ms("unattributed_ms") <= ms("wall_ms")
            && ms("wall_ms") - measured * 1_000 - ms("unattributed_ms") < 8_000,
        "the measured buckets and the residue are the whole clock, to the second \
         each of them is served in: {timing}"
    );
    // Measured where a record measured it, and absent where none did — never a
    // zero a reader could take for a measurement.
    // The bucket is wall time the run spent blocked, which is what a breakdown
    // of a clock means — not the `elapsed` the `lock-wait` record carries, which
    // is how long that one wait had lasted when the turn finally came. The
    // rollup on the timeline serves the second; this serves the first.
    assert_eq!(
        timing["lock_wait_seconds"],
        json!(2),
        "the sibling attributed the block: {timing}"
    );
    assert_eq!(
        timing["llmlint_model_ms"],
        json!(null),
        "nothing reports time inside a model, for any party: {timing}"
    );
    assert_eq!(timing["judge_model_ms"], json!(null), "{timing}");
    assert_eq!(timing["agent_model_ms"], json!(null), "{timing}");
    assert_eq!(timing["tool_ms"], json!(null), "nothing times a tool call");
    // The run waited on a planner and on a person, and the sibling's vocabulary
    // folds both into `scheduling` — which is where that time is, and why the
    // wire's own lane for it is absent rather than a share of a bucket that is
    // not it.
    assert!(
        timing["scheduling_seconds"].as_u64().is_some_and(|s| s > 0),
        "the waits are time the run spent: {timing}"
    );
    assert_eq!(
        timing["idle_orchestration_ms"],
        json!(null),
        "nothing measures the two waits apart from the rest of scheduling: {timing}"
    );
}

#[test]
fn the_run_is_served_as_one_graph_with_the_decisions_holding_it_back() {
    let serving = live_run();
    let body = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::RUN_ID),
    )
    .json();
    let graph = &body["graph"];
    // One graph and one recorded result, whatever a node did earlier: the loop is
    // continuous, so what a reader is told is where the whole thing has got to.
    assert!(body.get("rounds").is_none(), "{body}");
    assert_eq!(
        graph["result"],
        Value::Null,
        "no driver has closed out, so there is no recorded result"
    );
    // The node that failed and was superseded is still in the graph's account of
    // itself — a settlement is not forgotten because a later edit replaced it.
    assert_eq!(
        graph["node_status"][fixture_run::REPORTED_NODE_ID],
        json!("running"),
        "the re-asked dispatch is what the node is doing now: {graph}"
    );
    assert_eq!(
        graph["node_status"][fixture_run::SIGNOFF_NODE_ID],
        json!("waiting")
    );
    assert_eq!(
        graph["node_status"][fixture_run::ANNOUNCE_NODE_ID],
        json!("blocked")
    );
    assert_eq!(
        graph["node_gated_by"][fixture_run::ANNOUNCE_NODE_ID],
        json!([fixture_run::SIGNOFF_NODE_ID]),
        "a client is told which nodes are holding a blocked one, in plan order"
    );
    // `node_states` carries only what the journal recorded, never a derived gate.
    assert!(
        graph["node_states"]
            .get(fixture_run::ANNOUNCE_NODE_ID)
            .is_none(),
        "blocked is derived on every read, not recorded: {graph}"
    );
    assert_eq!(
        graph["node_states"][fixture_run::SIGNOFF_NODE_ID],
        json!("waiting")
    );
    // The one thing a continuous engine pauses for, and the reason a reader of a
    // stalled run can tell "waiting on a person" from "abandoned". The blocking
    // surface this run raised was answered, so what is left is the human action.
    let decisions = graph["decisions"].as_array().expect("decisions");
    assert_eq!(
        decisions
            .iter()
            .map(|decision| decision["id"].as_str().unwrap_or_default())
            .collect::<Vec<_>>(),
        vec![fixture_run::SIGNOFF_NODE_ID],
        "{decisions:?}"
    );
    assert_eq!(
        decisions[0]["unblocks"],
        json!([fixture_run::ANNOUNCE_NODE_ID])
    );
}

#[test]
fn a_lifecycle_node_serves_the_steps_and_the_prose_it_actually_has() {
    let serving = live_run();
    let body = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::RUN_ID),
    )
    .json();
    let ship = body["graph"]["plan"]["tasks"]
        .as_array()
        .expect("tasks")
        .iter()
        .find(|task| task["id"] == json!(fixture_run::SHIP_NODE_ID))
        .expect("the lifecycle node")
        .clone();
    assert_eq!(ship["repo"], json!("nickderobertis/onepipeline-ui"));
    assert_eq!(ship["branch"], json!("feature/ship"));
    assert_eq!(ship["base_branch"], json!("main"));
    assert_eq!(ship["title"], json!("Ship it"));
    assert_eq!(ship["execution_checkout"], json!("primary"));
    assert_eq!(ship["max_turns"], json!(12));
    // Plan schema 2 retired `done_when`, and a node has no such field to serve:
    // the bar is the `## Acceptance criteria` section of the node's own prose,
    // written once and handed to the judge as the first message of its transcript.
    assert!(ship.get("done_when").is_none(), "{ship}");
    // A `context` note carries exactly one dispatch and is consumed on delivery,
    // and this node has been dispatched — so the note it was given is gone rather
    // than still owed to a dispatch that already had it.
    let prose = ship["task"].as_str().expect("the node's prose");
    assert!(!prose.contains("Planner context"), "{prose}");

    // The other half: a node nothing has dispatched still carries its note, and
    // it reaches the reader as the section the SDK renders it as — never as a
    // second acceptance bar.
    let announce = body["graph"]["plan"]["tasks"]
        .as_array()
        .expect("tasks")
        .iter()
        .find(|task| task["id"] == json!(fixture_run::ANNOUNCE_NODE_ID))
        .expect("the blocked node")
        .clone();
    let owed = announce["task"].as_str().expect("the node's prose");
    assert!(owed.contains("Planner context"), "{owed}");
    assert!(owed.contains("adds no acceptance criteria"), "{owed}");
    assert!(owed.contains(fixture_run::CARRIED_NOTE), "{owed}");

    let steps = ship["steps"].as_array().expect("steps");
    assert_eq!(steps.len(), 2);
    assert_eq!(steps[0]["id"], json!("build"));
    assert_eq!(steps[0]["kind"], json!("agent"));
    // A step recorded with no prose of its own is still named, because the wire
    // has no shape for a step without any.
    assert_eq!(steps[1]["kind"], json!("human"));
    assert_eq!(steps[1]["task"], json!("hand-over"));

    // A human node carries its action prose and no persona.
    let signoff = body["graph"]["plan"]["tasks"]
        .as_array()
        .expect("tasks")
        .iter()
        .find(|task| task["id"] == json!(fixture_run::SIGNOFF_NODE_ID))
        .expect("the human node")
        .clone();
    assert_eq!(signoff["kind"], json!("human"));
    assert_eq!(signoff["task"], json!("Approve the change."));

    // The steps the attempt finished are the ones a continuation may skip.
    let results = &body["graph"]["node_results"][fixture_run::SHIP_NODE_ID];
    assert_eq!(results["completed"], json!(true));
    assert_eq!(results["pr"], json!("https://example.invalid/changes/2"));
    let recorded_steps = results["steps"].as_array().expect("recorded steps");
    assert_eq!(recorded_steps[0]["status"], json!("done"));
    assert_eq!(recorded_steps[1]["status"], json!("pending"));

    // What the node published, as evidence a reader can open.
    let detail = &body["node_details"][fixture_run::SHIP_NODE_ID];
    assert_eq!(detail["publication"]["branch"], json!("feature/ship"));
    assert_eq!(detail["publication"]["merged"], json!(false));
}

/// The distinction a planner acts on first: which of the nodes still working have
/// a turn this run can reach, and which can only be cancelled.
#[test]
fn each_in_flight_node_says_whether_its_turn_can_be_redirected() {
    let serving = live_run();
    let body = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::RUN_ID),
    )
    .json();
    let graph = &body["graph"];
    let control = graph["node_control"]
        .as_object()
        .expect("the graph says what it has in flight")
        .clone();

    // One entry per node in flight, and no other: a node with no turn has nothing
    // to redirect, so it must not read as un-redirectable.
    let mut named: Vec<&String> = control.keys().collect();
    named.sort();
    assert_eq!(
        named,
        vec![
            fixture_run::UNCONTROLLED_NODE_ID,
            fixture_run::REDIRECTED_NODE_ID,
            fixture_run::REPORTED_NODE_ID
        ],
        "only the running nodes: {control:?}"
    );
    for node in [
        fixture_run::SHIP_NODE_ID,
        fixture_run::SIGNOFF_NODE_ID,
        fixture_run::ANNOUNCE_NODE_ID,
    ] {
        assert_ne!(
            graph["node_status"][node],
            json!("running"),
            "{node} is not in flight, so it has no control entry to be missing"
        );
    }

    // The node talking in a turn this run has an address for.
    let redirectable = &control[fixture_run::REDIRECTED_NODE_ID];
    assert_eq!(redirectable["addressable"], json!(true));
    assert_eq!(redirectable["member"], json!("worker"));
    assert!(
        redirectable.get("reason").is_none(),
        "a node that can be corrected has no reason it cannot: {redirectable}"
    );

    // The node on a harness with no lever. Not an error, not an absent value,
    // and carrying the words the sibling itself refused with.
    let uncontrollable = &control[fixture_run::UNCONTROLLED_NODE_ID];
    assert_eq!(uncontrollable["addressable"], json!(false));
    assert_eq!(
        uncontrollable["reason"],
        json!(fixture_run::NO_CONTROL_REASON),
        "the reason is the producing library's own: {uncontrollable}"
    );

    // A previous dispatch's report must not label the turn running now.
    // `provider.control` is asked for per run and the provider's outcome is reset
    // to `NotRequested` for the next one, so this node's earlier `control: null`
    // is a fact about a dispatch that is over. Reading it as this turn's answer
    // would tell a planner to cancel a node they may well be able to correct.
    //
    // Under rounds the two dispatches were told apart by their round labels.
    // There are none, and this reading must still not borrow the old answer.
    let reported = &control[fixture_run::REPORTED_NODE_ID];
    assert_eq!(
        reported["addressable"],
        json!(true),
        "the earlier report describes a dispatch that has ended: {reported}"
    );
    assert!(
        reported.get("reason").is_none(),
        "and it contributes no reason to this turn: {reported}"
    );
    let events: Vec<Value> = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=node&node={}",
            fixture_run::RUN_ID,
            fixture_run::REPORTED_NODE_ID
        ),
    )
    .json()["spans"]
        .as_array()
        .expect("spans")
        .iter()
        .filter(|span| span["kind"] == "node")
        .flat_map(|span| span["events"].as_array().cloned().unwrap_or_default())
        .collect();
    // The earlier settlement really did report no controllable turn — so this is
    // the corrected reading rather than a fixture that never had the trap in it.
    assert!(
        events.iter().any(|event| event["kind"] == "member-settled"),
        "an earlier dispatch settled a member here, and its report named no \
         controllable turn: {events:?}"
    );
    assert!(
        !events
            .iter()
            .any(|event| event["kind"] == "turn-interrupted"),
        "and nobody has pulled the lever at this node at all: {events:?}"
    );
}

/// The moment a planner changed what a running turn was doing, on the timeline of
/// the node whose behaviour changed.
#[test]
fn a_redirected_turn_is_a_record_on_the_nodes_own_timeline() {
    let serving = live_run();
    let node_events = |node: &str| -> Vec<Value> {
        let body = http::get(
            serving.address,
            &format!(
                "/api/v2/runs/{}/timeline?scope=node&node={node}",
                fixture_run::RUN_ID
            ),
        )
        .json();
        body["spans"]
            .as_array()
            .expect("spans")
            .iter()
            .filter(|span| span["kind"] == "node")
            .flat_map(|span| span["events"].as_array().cloned().unwrap_or_default())
            .collect()
    };

    let delivered = node_events(fixture_run::REDIRECTED_NODE_ID)
        .into_iter()
        .find(|event| event["kind"] == "turn-interrupted")
        .expect("the node's timeline carries the redirection");
    assert_eq!(delivered["at"], json!("2026-08-07T12:00:50.000Z"));
    assert_eq!(delivered["redirection"]["delivered"], json!(true));
    assert_eq!(delivered["redirection"]["member"], json!("worker"));
    assert_eq!(
        delivered["redirection"]["input_bytes"],
        json!(fixture_run::LIVE_NOTE.len()),
    );
    assert!(
        delivered["redirection"].get("reason").is_none(),
        "a delivered redirection carries no reason it failed: {delivered}"
    );

    let refused = node_events(fixture_run::UNCONTROLLED_NODE_ID)
        .into_iter()
        .find(|event| event["kind"] == "turn-interrupted")
        .expect("the lever was pulled here too, and that is a record");
    assert_eq!(refused["at"], json!("2026-08-07T12:00:51.000Z"));
    assert_eq!(refused["redirection"]["delivered"], json!(false));
    assert_eq!(
        refused["redirection"]["reason"],
        json!(fixture_run::NO_CONTROL_REASON)
    );

    // And the planner's own edit says where each note ended up, in the SDK's word
    // for it, on the run's row where the edit was made.
    let run_timeline = http::get(
        serving.address,
        &format!("/api/v2/runs/{}/timeline?scope=run", fixture_run::RUN_ID),
    )
    .json();
    let edits: Vec<Value> = run_timeline["spans"]
        .as_array()
        .expect("spans")
        .iter()
        .flat_map(|span| span["events"].as_array().cloned().unwrap_or_default())
        .filter(|event| event["kind"] == "edit-committed")
        .collect();
    let delivery = |node: &str| {
        edits
            .iter()
            .find(|event| event["redirection"]["node_id"] == json!(node))
            .unwrap_or_else(|| panic!("an edit-committed for {node}: {edits:?}"))["redirection"]
            .clone()
    };
    assert_eq!(
        delivery(fixture_run::REDIRECTED_NODE_ID)["delivery"],
        json!("live"),
        "the running turn took it, so it is not also owed to the next dispatch"
    );
    assert_eq!(
        delivery(fixture_run::UNCONTROLLED_NODE_ID)["delivery"],
        json!("deferred")
    );

    // The engine that links here records the same fact as a `note-delivered`,
    // and says more: which party of the running conversation took the note. It
    // is served under the same pair a client already reads, with the engine's
    // own word beside it.
    let noted = edits
        .iter()
        .find(|event| event["at"] == json!("2026-08-07T12:00:51.600Z"))
        .expect("the planner's note through the linked engine is an edit on the run's row");
    assert_eq!(
        noted["redirection"],
        json!({
            "reached": "worker",
            "delivered": true,
            "delivery": "live",
            "node_id": fixture_run::REDIRECTED_NODE_ID,
        }),
        "{noted}"
    );
    assert_eq!(noted["author"], json!("planner"));
}

/// A note no turn took is still owed to the node, and the engine's word for that
/// is `carried`: the one disposition that reads as not delivered.
///
/// Driven on its own because it is the disposition the default `note` produces
/// between two dispatches, and the one a planner reads to decide whether to
/// send the correction again — served as `delivered: true` it would say the
/// note had been read when nobody has.
#[test]
fn a_note_carried_to_the_next_dispatch_is_served_as_not_yet_delivered() {
    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        fixture_run::append_relayed(
            &dir,
            "pipeline",
            "edit-committed",
            json!({ "run_id": fixture_run::RUN_ID }),
            json!({
                "author": "planner",
                "command": {
                    "op": "note",
                    "id": fixture_run::UNCONTROLLED_NODE_ID,
                    "addressee": "worker",
                    "text": "x",
                    "deliver": "next",
                },
                "operations": [{
                    "kind": "note-delivered",
                    "node": fixture_run::UNCONTROLLED_NODE_ID,
                    "addressee": "worker",
                    "text": "x",
                    "reached": "carried",
                }],
                "operation_kinds": ["note-delivered"],
            }),
        );
    });
    let carried = http::get(
        serving.address,
        &format!("/api/v2/runs/{}/timeline?scope=run", fixture_run::RUN_ID),
    )
    .json()["spans"]
        .as_array()
        .expect("spans")
        .iter()
        .flat_map(|span| span["events"].as_array().cloned().unwrap_or_default())
        .find(|event| event["at"] == json!("2026-08-07T12:01:00.000Z"))
        .expect("the appended edit");
    assert_eq!(
        carried["redirection"],
        json!({
            "reached": "carried",
            "delivered": false,
            "delivery": "deferred",
            "node_id": fixture_run::UNCONTROLLED_NODE_ID,
        }),
        "{carried}"
    );
}

/// How a live turn took a note is served beside the party that took it, and a
/// record that does not say is served as it always was.
///
/// The engine that links here can leave a running turn to end rather than
/// interrupt it, and its `worker` and `supervisor` dispositions record which as
/// `turn`. A planner who asked for `turn-end` reads whether that is what
/// happened; a note recorded before the field existed still opens, saying
/// nothing about it; and a word outside the engine's pair is a record this build
/// cannot read, served as no redirection rather than relayed.
#[test]
fn a_notes_turn_is_served_where_the_record_names_one_and_nowhere_else() {
    let note = |reached: &str, turn: Option<&str>| {
        let mut operation = json!({
            "kind": "note-delivered",
            "node": fixture_run::REDIRECTED_NODE_ID,
            "addressee": "worker",
            "text": "x",
            "reached": reached,
        });
        if let Some(turn) = turn {
            operation["turn"] = json!(turn);
        }
        json!({
            "author": "planner",
            "command": {
                "op": "note",
                "id": fixture_run::REDIRECTED_NODE_ID,
                "addressee": "worker",
                "text": "x",
                "deliver": "turn-end",
                "delivery_timeout_seconds": 30,
            },
            "operations": [operation],
            "operation_kinds": ["note-delivered"],
        })
    };
    let notes = [
        note("worker", Some("turn-end")),
        note("supervisor", Some("interrupted")),
        note("worker", None),
        note("worker", Some("sideways")),
    ];
    let serving = Serving::start(move |root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        for payload in &notes {
            fixture_run::append_relayed(
                &dir,
                "pipeline",
                "edit-committed",
                json!({ "run_id": fixture_run::RUN_ID }),
                payload.clone(),
            );
        }
    });
    let timeline = http::get(
        serving.address,
        &format!("/api/v2/runs/{}/timeline?scope=run", fixture_run::RUN_ID),
    )
    .json();
    assert_eq!(timeline["timeline_schema_version"], json!(20));
    // Every appended record is stamped at one instant, after everything the
    // live run wrote, so they are its last four edits in the order appended.
    let appended: Vec<Value> = events_on(&timeline)
        .into_iter()
        .filter(|event| {
            event["kind"] == json!("edit-committed")
                && event["at"] == json!("2026-08-07T12:01:00.000Z")
        })
        .collect();
    let [left_to_end, interrupted, unsaid, unreadable] = <[Value; 4]>::try_from(appended)
        .unwrap_or_else(|appended| panic!("the four appended edits: {appended:?}"));
    let served = |reached: &str, turn: Option<&str>| {
        let mut redirection = json!({
            "reached": reached,
            "delivered": true,
            "delivery": "live",
            "node_id": fixture_run::REDIRECTED_NODE_ID,
        });
        if let Some(turn) = turn {
            redirection["turn"] = json!(turn);
        }
        redirection
    };
    assert_eq!(
        left_to_end["redirection"],
        served("worker", Some("turn-end")),
        "{left_to_end}"
    );
    assert_eq!(
        interrupted["redirection"],
        served("supervisor", Some("interrupted")),
        "{interrupted}"
    );
    assert_eq!(
        unsaid["redirection"],
        served("worker", None),
        "a record written before `turn` existed is served as it was: {unsaid}"
    );
    assert!(
        unreadable.get("redirection").is_none(),
        "a turn outside the engine's pair is not relayed: {unreadable}"
    );
}

/// Every answer `node_control` can give, each driven from a run that produces it.
///
/// The reading has one job — telling a planner whether correcting a node is on
/// the table — and each of these is a different sentence it says. A branch nobody
/// drives is a sentence nobody has read, and the expensive mistake this whole
/// field exists to prevent is exactly the one an untested branch makes.
#[test]
fn node_control_says_each_of_its_answers_from_a_run_that_produces_it() {
    let control = |plant: fn(&std::path::Path)| {
        let serving = Serving::start(move |root| {
            let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
            plant(&dir);
        });
        http::get(
            serving.address,
            &format!("/api/v2/runs/{}", fixture_run::RUN_ID),
        )
        .json()["graph"]["node_control"]
            .clone()
    };
    // A report that names an address says this member *had* a lever, so the node
    // reads off its turn records — which is the answer a planner acts on.
    let addressed = control(|dir| {
        std::fs::write(
            fixture_run::retained_report(dir),
            serde_json::to_vec(&json!({
                "schema_version": 8,
                "control": {
                    "session": "a-session-skill",
                    "session_dir": "/a/oneharness/store",
                    "cwd": "/a/worktree",
                },
            }))
            .expect("a report"),
        )
        .expect("the retained copy");
    })[fixture_run::REPORTED_NODE_ID]
        .clone();
    assert_eq!(addressed["addressable"], json!(true), "{addressed}");
    assert!(addressed.get("reason").is_none(), "{addressed}");

    // A turn that completed: the member is between turns, which is a wait rather
    // than a refusal — and the sentence says so.
    let between = control(|dir| {
        fixture_run::append_relayed(
            dir,
            "agentgraph",
            "turn-completed",
            json!({
                "run_id": fixture_run::RUN_ID,
                "node": fixture_run::REDIRECTED_NODE_ID,
                "member": "worker",
                "persona": "worker",
            }),
            json!({ "usage": { "cost_usd": 1.0 } }),
        );
    })[fixture_run::REDIRECTED_NODE_ID]
        .clone();
    assert_eq!(between["addressable"], json!(false));
    assert!(
        between["reason"]
            .as_str()
            .is_some_and(|reason| reason.contains("between turns")),
        "{between}"
    );

    // A member that is gone. Nothing to redirect, and not because of a lever.
    let gone = control(|dir| {
        fixture_run::append_relayed(
            dir,
            "agentgraph",
            "member-died",
            json!({
                "run_id": fixture_run::RUN_ID,
                "node": fixture_run::REDIRECTED_NODE_ID,
                "member": "worker",
                "persona": "worker",
            }),
            json!({ "rule": "provider-failure" }),
        );
    })[fixture_run::REDIRECTED_NODE_ID]
        .clone();
    assert_eq!(gone["addressable"], json!(false));
    assert_eq!(gone["reason"], json!("the member is no longer running"));

    // A node the run dispatched whose stream has said nothing yet: no address,
    // which is the engine's own answer for a note aimed at it.
    let silent = control(|dir| {
        fixture_run::append_relayed(
            dir,
            "pipeline",
            "node-dispatched",
            json!({
                "run_id": fixture_run::RUN_ID,
                "node": fixture_run::ANNOUNCE_NODE_ID,
                "persona": "check-in",
            }),
            json!({ "attempt": 1, "persona": "check-in" }),
        );
    })[fixture_run::ANNOUNCE_NODE_ID]
        .clone();
    assert_eq!(silent["addressable"], json!(false));
    assert_eq!(
        silent["reason"],
        json!("nothing of its dispatch has reported a member yet")
    );
    assert!(silent.get("member").is_none(), "{silent}");

    // And the edit a run wrote before delivery had modes: no `delivery` at all,
    // which is exactly the one thing those records did.
    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        fixture_run::append_relayed(
            &dir,
            "pipeline",
            "edit-committed",
            json!({ "run_id": fixture_run::RUN_ID }),
            // An older engine's record, which named no author and listed no
            // operation kinds — neither of which today's schema leaves out.
            fixture_run::departing_by_design(
                "edit-committed",
                json!({
                    "command": { "op": "context", "id": fixture_run::REDIRECTED_NODE_ID, "note": "x" },
                    "operations": [{
                        "kind": "context-added",
                        "node": fixture_run::REDIRECTED_NODE_ID,
                        "note": "x",
                    }],
                }),
            ),
        );
    });
    let legacy = http::get(
        serving.address,
        &format!("/api/v2/runs/{}/timeline?scope=run", fixture_run::RUN_ID),
    )
    .json()["spans"]
        .as_array()
        .expect("spans")
        .iter()
        .flat_map(|span| span["events"].as_array().cloned().unwrap_or_default())
        .find(|event| event["at"] == json!("2026-08-07T12:01:00.000Z"))
        .expect("the appended edit");
    assert_eq!(legacy["redirection"]["delivery"], json!("deferred"));
    assert_eq!(legacy["redirection"]["delivered"], json!(false));
}

/// A record this build cannot read is served as no redirection, never as one
/// that did not land.
///
/// The two halves are the two producers'. `delivered` is a required `bool` on
/// `oneagentgraph`'s own type, and `delivery` is `onepipeline`'s closed pair —
/// so a record missing the first or carrying a third word in the second is one
/// this build has no reading for. Serving it as "not delivered" would tell a
/// planner their note is still owed to a node it may already have reached.
#[test]
fn a_redirection_this_build_cannot_read_is_served_as_none_at_all() {
    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        let at_node = |node: &str| {
            json!({
                "run_id": fixture_run::RUN_ID,
                "node": node,
                "member": "worker",
                "persona": "worker",
            })
        };
        fixture_run::append_relayed(
            &dir,
            "agentgraph",
            "turn-interrupted",
            at_node(fixture_run::REDIRECTED_NODE_ID),
            json!({ "member": "worker", "input_bytes": 12 }),
        );
        fixture_run::append_relayed(
            &dir,
            "pipeline",
            "edit-committed",
            json!({ "run_id": fixture_run::RUN_ID }),
            fixture_run::departing_by_design(
                "edit-committed",
                json!({
                    "command": { "op": "context", "id": fixture_run::REDIRECTED_NODE_ID, "note": "x" },
                    "operations": [{
                        "kind": "context-added",
                        "node": fixture_run::REDIRECTED_NODE_ID,
                        "note": "x",
                        "delivery": "someday",
                    }],
                }),
            ),
        );
    });

    let timeline = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=node&node={}",
            fixture_run::RUN_ID,
            fixture_run::REDIRECTED_NODE_ID
        ),
    )
    .json();
    let unreadable = timeline["spans"]
        .as_array()
        .expect("spans")
        .iter()
        .filter(|span| span["kind"] == "node")
        .flat_map(|span| span["events"].as_array().cloned().unwrap_or_default())
        .find(|event| event["at"] == json!("2026-08-07T12:01:00.000Z"))
        .expect("the appended record is still on the node's timeline");
    assert_eq!(unreadable["kind"], json!("turn-interrupted"));
    assert!(
        unreadable.get("redirection").is_none(),
        "a record with no `delivered` says nothing about delivery: {unreadable}"
    );

    let run = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::RUN_ID),
    )
    .json();
    let control = &run["graph"]["node_control"][fixture_run::REDIRECTED_NODE_ID];
    assert_eq!(
        control["addressable"],
        json!(true),
        "a record this build cannot read must not turn a correctable node un-correctable: {control}"
    );
    let edits: Vec<Value> = http::get(
        serving.address,
        &format!("/api/v2/runs/{}/timeline?scope=run", fixture_run::RUN_ID),
    )
    .json()["spans"]
        .as_array()
        .expect("spans")
        .iter()
        .flat_map(|span| span["events"].as_array().cloned().unwrap_or_default())
        .filter(|event| event["kind"] == "edit-committed")
        .collect();
    let unknown = edits
        .iter()
        .find(|event| event["at"] == json!("2026-08-07T12:01:00.000Z"))
        .expect("the appended edit is still on the run's timeline");
    assert!(
        unknown.get("redirection").is_none(),
        "a delivery word outside the pair is not relayed for a client to fail on: {unknown}"
    );

    // The same rule for the engine's newer record: `reached` is a closed set on
    // its own type, so a word outside it — or none at all — is a record this
    // build cannot read rather than a note that did not land.
    for (label, reached) in [
        ("a word outside the set", json!("somebody")),
        ("no disposition at all", Value::Null),
    ] {
        let mut operation = json!({
            "kind": "note-delivered",
            "node": fixture_run::REDIRECTED_NODE_ID,
            "addressee": "worker",
            "text": "x",
        });
        if !reached.is_null() {
            operation["reached"] = reached;
        }
        let serving = Serving::start(|root| {
            let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
            fixture_run::append_relayed(
                &dir,
                "pipeline",
                "edit-committed",
                json!({ "run_id": fixture_run::RUN_ID }),
                json!({
                    "author": "planner",
                    "command": {
                        "op": "note",
                        "id": fixture_run::REDIRECTED_NODE_ID,
                        "addressee": "worker",
                        "text": "x",
                    },
                    "operations": [operation],
                    "operation_kinds": ["note-delivered"],
                }),
            );
        });
        let unreadable = http::get(
            serving.address,
            &format!("/api/v2/runs/{}/timeline?scope=run", fixture_run::RUN_ID),
        )
        .json()["spans"]
            .as_array()
            .expect("spans")
            .iter()
            .flat_map(|span| span["events"].as_array().cloned().unwrap_or_default())
            .find(|event| event["at"] == json!("2026-08-07T12:01:00.000Z"))
            .expect("the appended edit is still on the run's timeline");
        assert_eq!(unreadable["kind"], json!("edit-committed"));
        assert!(
            unreadable.get("redirection").is_none(),
            "{label} is not relayed for a client to fail on: {unreadable}"
        );
    }
}

/// A redirection is published from inside a turn, so it is not a turn.
#[test]
fn a_redirection_is_not_counted_as_a_turn_of_the_transcript_it_interrupted() {
    let serving = live_run();
    let body = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}?include_conversations=true",
            fixture_run::RUN_ID
        ),
    )
    .json();
    let node = body["run"]["nodes"]
        .as_array()
        .expect("the run's nodes")
        .iter()
        .find(|node| node["node"] == json!(fixture_run::REDIRECTED_NODE_ID))
        .expect("the redirected node")
        .clone();
    assert_eq!(
        node["turns"],
        json!(1),
        "the turn that was started, and not the interrupt published from inside it"
    );
    let transcript = body["conversations"]
        .as_array()
        .expect("the transcripts")
        .iter()
        .find(|held| held["conversation"]["id"] == json!(fixture_run::REDIRECTED_CONVERSATION_ID))
        .expect("the redirected worker's transcript")
        .clone();
    let kinds: Vec<&str> = transcript["conversation"]["turns"]
        .as_array()
        .expect("turns")
        .iter()
        .filter_map(|turn| turn["status"].as_str())
        .collect();
    assert_eq!(
        kinds,
        vec!["turn-started"],
        "the redirection is the node's own record, never a phantom turn: {transcript}"
    );
}

#[test]
fn a_wait_on_a_person_is_drawn_as_its_own_open_span() {
    let serving = live_run();
    let body = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=node&node={}",
            fixture_run::RUN_ID,
            fixture_run::SIGNOFF_NODE_ID
        ),
    )
    .json();
    let wait = body["spans"]
        .as_array()
        .expect("spans")
        .iter()
        .find(|span| span["kind"] == "human-wait")
        .expect("the wait on a person");
    assert_eq!(wait["started_at"], json!("2026-08-07T12:00:41.000Z"));
    assert_eq!(
        wait["ended_at"],
        Value::Null,
        "nobody has taken the action, so the wait is still open"
    );
    assert_eq!(wait["node_id"], json!(fixture_run::SIGNOFF_NODE_ID));
}

#[test]
fn the_evidence_a_node_stored_is_served_as_its_verification_record() {
    let serving = live_run();
    let detail = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::RUN_ID),
    )
    .json();
    let records = detail["node_details"][fixture_run::SHIP_NODE_ID]["verification"]["records"]
        .as_array()
        .expect("the node's verification records")
        .clone();
    assert_eq!(
        records.len(),
        2,
        "the node stored its lint member's report and the change's own log"
    );
    assert_eq!(
        records[0]["artifact_id"],
        json!(fixture_run::LINT_REPORT_ARTIFACT)
    );
    assert_eq!(records[1]["artifact_id"], json!("artifact-long-log"));
    assert_eq!(records[1]["ok"], json!(true));
    assert_eq!(
        records[1]["output_tail"],
        json!("the change request is open"),
        "the prose belongs to the event that stored the evidence"
    );

    // And the same evidence is an interval on the node's own timeline, so a
    // reader can open it and pull the log it names.
    let timeline = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=node&node={}",
            fixture_run::RUN_ID,
            fixture_run::SHIP_NODE_ID
        ),
    )
    .json();
    let spans = timeline["spans"].as_array().expect("spans");
    let verification = spans
        .iter()
        .filter(|span| span["kind"] == "verification")
        .find(|span| span["label"] == json!("artifact-long-log"))
        .expect("the evidence the node stored");
    assert_eq!(verification["status"], json!("ok"));
    assert_eq!(
        verification["detail"]["artifact_id"],
        json!("artifact-long-log")
    );
    assert_eq!(
        verification["started_at"],
        json!("2026-08-07T12:00:39.000Z"),
        "bracketed by the record before it, not by the whole dispatch"
    );
    assert_eq!(verification["ended_at"], json!("2026-08-07T12:00:40.000Z"));
    assert_eq!(
        verification["parent_id"],
        json!(format!("node.{}", fixture_run::SHIP_NODE_ID))
    );

    // The publication is the interval between the two ends `onevcs` recorded —
    // and it opens where *publishing* began, at the first wait on the identity's
    // lock, not at the worktree this dispatch was cut into at 12:00:29, where the
    // work being published began.
    let publication = spans
        .iter()
        .find(|span| span["kind"] == "publication")
        .expect("the branch the node published");
    assert_eq!(publication["label"], json!("feature/ship"));
    assert_eq!(publication["started_at"], json!("2026-08-07T12:00:33.000Z"));
    assert_eq!(publication["ended_at"], json!("2026-08-07T12:00:38.000Z"));
    // A change the host has not landed: open, and still running as far as the
    // run is concerned, which is what its own records say.
    assert_eq!(publication["status"], json!("open"));
    assert_eq!(
        publication["reference"],
        json!({ "kind": "pr", "value": "https://example.invalid/changes/2" })
    );

    // The waits `onevcs` timed on the identity's lock, rolled up rather than
    // listed: the count and the total, which is what the contention lane plots.
    let waits = spans
        .iter()
        .find(|span| span["kind"] == "rollup" && span["label"] == json!("lock-wait"))
        .expect("the contention the publication met");
    assert_eq!(waits["count"], json!(1));
    assert_eq!(waits["total_duration_ms"], json!(4_500));
    assert_eq!(
        waits["started_at"],
        json!("2026-08-07T12:00:28.500Z"),
        "the record is written when the turn came and says how long it waited"
    );
    assert_eq!(waits["ended_at"], json!("2026-08-07T12:00:33.000Z"));
    assert_eq!(
        waits["node_id"],
        json!(fixture_run::SHIP_NODE_ID),
        "contention is rolled up per node, not once for the run"
    );
}

#[test]
fn the_run_scope_summarizes_a_nodes_sessions_by_the_category_they_ran_under() {
    let serving = live_run();
    let body = http::get(
        serving.address,
        &format!("/api/v2/runs/{}/timeline?scope=run", fixture_run::RUN_ID),
    )
    .json();
    let spans = body["spans"].as_array().expect("spans").clone();
    let rollups: Vec<&Value> = spans
        .iter()
        .filter(|span| {
            span["kind"] == "rollup"
                && span["label"] == json!("dispatch")
                && span["node_id"] == json!(fixture_run::SHIP_NODE_ID)
        })
        .collect();
    // Two sessions, two categories: the drafting work, read off the persona its
    // first record carried with no member beside it, and the lint member that
    // read it — served under the member word the graph declared for it, which
    // is also the transport it ran as.
    assert_eq!(rollups.len(), 2, "one category, one summary: {rollups:?}");
    assert_eq!(rollups[0]["agent_role"], json!("pr-author"));
    assert_eq!(rollups[0]["transport_role"], json!("agent"));
    assert_eq!(rollups[0]["count"], json!(1));
    assert_eq!(rollups[1]["agent_role"], json!("llmlint"));
    assert_eq!(rollups[1]["transport_role"], json!("llmlint"));
    assert_eq!(rollups[1]["count"], json!(1));
    assert_eq!(
        rollups[0]["events"],
        json!([]),
        "a summary carries no records: a reader who wants them opens the node"
    );
    assert_eq!(
        rollups[0]["parent_id"],
        json!(format!("node.{}", fixture_run::SHIP_NODE_ID))
    );

    // And the node's own scope still serves the sessions themselves, so the two
    // readings agree about the category without the graph carrying every record.
    let node = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=node&node={}",
            fixture_run::RUN_ID,
            fixture_run::SHIP_NODE_ID
        ),
    )
    .json();
    let dispatches: Vec<&Value> = node["spans"]
        .as_array()
        .expect("spans")
        .iter()
        .filter(|span| span["kind"] == "dispatch")
        .collect();
    assert_eq!(dispatches.len(), 2);
    assert_eq!(dispatches[0]["agent_role"], json!("pr-author"));
    assert_eq!(dispatches[0]["transport_role"], json!("agent"));
    assert_eq!(dispatches[1]["agent_role"], json!("llmlint"));
    assert_eq!(dispatches[1]["transport_role"], json!("llmlint"));
    assert!(
        !node["spans"]
            .as_array()
            .expect("spans")
            .iter()
            .any(|span| span["kind"] == "rollup" && span["label"] == json!("dispatch")),
        "the node's own reading is the records, not a summary of them"
    );
    // Contention is the exception, and deliberately: a publication takes
    // thousands of waits, so both readings summarize them.
    assert!(
        node["spans"]
            .as_array()
            .expect("spans")
            .iter()
            .any(|span| span["label"] == json!("lock-wait")),
        "the contention lane is served at the node's own scope too"
    );
}

#[test]
fn a_run_that_wrote_no_result_is_described_by_the_fold_behind_it() {
    let serving = Serving::start(|root| {
        fixture_run::write_stopped_mid_flight(root, fixture_run::STOPPED_RUN_ID);
    });
    let body = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::STOPPED_RUN_ID),
    )
    .json();
    // The row a reader opens the graph from, and the graph they open: one
    // derivation, so the two cannot describe different runs.
    let telemetry: Vec<(&str, &str)> = body["run"]["nodes"]
        .as_array()
        .expect("nodes")
        .iter()
        .map(|node| {
            (
                node["node"].as_str().expect("a node id"),
                node["status"].as_str().expect("a status"),
            )
        })
        .collect();
    assert_eq!(telemetry, vec![(fixture_run::NODE_ID, "running")]);
    assert_eq!(
        body["run"]["nodes"][0]["turns"],
        json!(0),
        "nothing was relayed before the driver went, so nothing is counted"
    );
    assert_eq!(
        body["graph"]["node_status"][fixture_run::NODE_ID],
        json!("running"),
        "no driver closed out, so there is no recorded result — and the fold has it"
    );
}

/// **A run that ended reads as ended**, on the row and in the detail, and as
/// the word `onepipeline runs` prints over the same store: one whose graph
/// converged with a node `failed`, and one that was stopped mid-flight. What is
/// driving it is a separate field and keeps its own word — a run whose driver on
/// this host is gone is still `DRIVER DEAD` there, because how a run ended is not
/// who is driving it.
#[test]
fn a_run_that_ended_is_served_as_ended_beside_its_driver_liveness() {
    let failed = fixture_run::CONVERGED_FAILED_RUN_ID;
    let stopped = fixture_run::STOPPED_RUN_ID;
    let serving = Serving::start(|root| {
        fixture_run::write_converged_with_a_failure(root, failed, false);
        // Above the kernel's own maximum on every platform this runs on, so it
        // is a driver nothing can be holding.
        fixture_run::driven_on_this_host(root, failed, 0x7FFF_FFF0);
        fixture_run::write_stopped_mid_flight(root, stopped);
    });
    let listed = http::get(serving.address, "/api/v2/runs").json();
    let row = |run: &str| {
        listed["runs"]
            .as_array()
            .expect("runs")
            .iter()
            .find(|row| row["run_id"] == json!(run))
            .cloned()
            .unwrap_or_else(|| panic!("{run} is not listed: {listed}"))
    };
    let printed = String::from_utf8(sibling::run(&serving.runs_root(), None, &["runs"]).stdout)
        .expect("the CLI prints text");
    for (run, state, word) in [
        (failed, "ended-failed", "ENDED failed"),
        (stopped, "ended-stopped", "ENDED stopped"),
    ] {
        assert_eq!(row(run)["state"], json!(state), "{listed}");
        let detail = http::get(serving.address, &format!("/api/v2/runs/{run}")).json();
        assert_eq!(detail["run"]["state"], json!(state), "{detail}");
        // A listing row is the run id, then its launcher, progress and word.
        assert!(
            printed.lines().any(|line| {
                let line = line.trim();
                line.starts_with(run) && line.ends_with(word)
            }),
            "`onepipeline runs` reads {run} as something other than {word}:\n{printed}"
        );
    }
    assert_eq!(row(failed)["liveness"], json!("DRIVER DEAD"), "{listed}");
}

#[test]
fn a_node_that_stored_nothing_serves_no_verification_and_no_publication() {
    let serving = live_run();
    let timeline = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=node&node={}",
            fixture_run::RUN_ID,
            fixture_run::SIGNOFF_NODE_ID
        ),
    )
    .json();
    let kinds: Vec<&str> = timeline["spans"]
        .as_array()
        .expect("spans")
        .iter()
        .filter_map(|span| span["kind"].as_str())
        .collect();
    assert!(
        !kinds.contains(&"verification") && !kinds.contains(&"publication"),
        "a node that recorded neither is served neither, not an empty one: {kinds:?}"
    );
}

#[test]
fn the_run_timeline_is_one_unbroken_span_over_everything_the_run_has_done() {
    let serving = live_run();
    let body = http::get(
        serving.address,
        &format!("/api/v2/runs/{}/timeline?scope=run", fixture_run::RUN_ID),
    )
    .json();
    let roots: Vec<&Value> = body["spans"]
        .as_array()
        .expect("spans")
        .iter()
        .filter(|span| span["kind"] == "run")
        .collect();
    // One root, over the whole run — not one per batch, because nothing batches.
    assert_eq!(roots.len(), 1, "{roots:?}");
    assert_eq!(
        roots[0]["ended_at"],
        Value::Null,
        "a run still being driven has not ended"
    );
    assert_eq!(roots[0]["phase"], json!("deciding"));

    // The run's own driving session, recorded at no node: it is running for as
    // long as the run it is driving is, rather than a state nothing named.
    let driving: Vec<&Value> = body["spans"]
        .as_array()
        .expect("spans")
        .iter()
        .filter(|span| span["kind"] == "dispatch" && span["node_id"].is_null())
        .collect();
    assert!(!driving.is_empty(), "no run-level session was served");
    assert!(
        driving
            .iter()
            .all(|span| span["status"] == json!("running")),
        "the run has not closed, so neither has a session it is driving: {driving:?}"
    );
}

#[test]
fn an_artifact_bigger_than_one_response_is_served_as_its_tail() {
    let serving = live_run();
    let body = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/artifacts/artifact-long-log",
            fixture_run::RUN_ID
        ),
    )
    .json();
    assert_eq!(body["truncated"], json!(true));
    assert_eq!(body["kind"], json!("gate_log"));
    let content = body["content"].as_str().expect("content");
    assert!(
        content.ends_with("TAIL\n"),
        "the tail is the end of the file"
    );
    assert!(content.len() <= 64 * 1024);
}

#[test]
fn a_run_that_recorded_only_its_launch_reads_as_undriven_and_starting() {
    let serving = Serving::start(|root| {
        fixture_run::write_launched(root, fixture_run::RUN_ID);
    });
    let body = http::get(serving.address, "/api/v2/runs").json();
    let run = &body["runs"][0];
    assert_eq!(run["phase"], json!("starting"));
    assert_eq!(
        run["state"],
        json!("parked"),
        "a launch that has written nothing since is not being driven"
    );
    assert_eq!(run["node_counts"], json!({}));
    // A launcher outside the closed vocabulary is named `unknown`, never
    // passed through as a word a client cannot switch on.
    assert_eq!(run["launch"]["launcher"], json!("unknown"));
    assert!(
        run["launch"].get("session_key").is_none(),
        "a run that named no session has no key: {run}"
    );

    let detail = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::RUN_ID),
    )
    .json();
    assert_eq!(
        detail["graph"],
        Value::Null,
        "a run whose plan nothing recorded has no graph to serve"
    );
    assert_eq!(detail["conversations"], json!([]));
}

#[test]
fn a_query_parameter_the_route_does_not_accept_is_refused_in_the_error_contract() {
    let serving = live_run();
    for (path, code) in [
        ("/api/v2/runs?include_settled=maybe", "invalid_request"),
        ("/api/v2/runs?limit=lots", "invalid_request"),
        ("/api/v2/runs?cursor=..%2Fetc", "invalid_run_id"),
        (
            "/api/v2/runs/run-20260807-a1b2c3?include_conversations=perhaps",
            "invalid_request",
        ),
    ] {
        let response = http::get(serving.address, path);
        assert_eq!(response.status, 422, "{path}");
        assert_eq!(response.json()["error"]["code"], json!(code), "{path}");
    }
}

#[test]
fn a_page_size_outside_the_bound_is_clamped_rather_than_obeyed() {
    let serving = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
        fixture_run::write(root, fixture_run::OTHER_RUN_ID);
    });
    for limit in ["0", "100000"] {
        let body = http::get(
            serving.address,
            &format!("/api/v2/runs?include_settled=true&limit={limit}"),
        )
        .json();
        let served = body["runs"].as_array().map(Vec::len).expect("runs");
        assert!((1..=2).contains(&served), "limit={limit} served {served}");
    }
}

#[test]
fn a_watched_stream_reports_only_that_run_and_notices_its_transcripts() {
    let serving = live_run();
    let mut stream = http::stream(
        serving.address,
        &format!("/api/v2/events?run_id={}&after=7", fixture_run::RUN_ID),
        None,
    );
    let snapshot = stream.next_frame().expect("a snapshot");
    assert_eq!(snapshot.event, "snapshot");
    assert_eq!(
        snapshot.id, "7",
        "the query's cursor continues the numbering"
    );

    let seeded = stream
        .next_frame()
        .expect("existing activity follows the snapshot");
    assert_eq!(seeded.event, "activity.changed");
    assert!(seeded.json()["activity"][0]["event_id"].is_string());

    // A relayed turn is a transcript change, which is a separate fact from the
    // run's own state moving — and the one a detail view refetches on.
    let dir = serving.run_dir(fixture_run::RUN_ID);
    // Appended in one write, as the engine appends: a journal emptied and written
    // again is two movements to a poll that lands between the two.
    let record = format!(
        "{}\n",
        json!({
            "v": 1,
            "ts": "2026-08-07T12:01:00.000Z",
            "stream": "a-recording-host-4243",
            "seq": 99,
            "source": "agentgraph",
            "kind": "agent-turn",
            "labels": {
                "run_id": fixture_run::RUN_ID,
                "node": fixture_run::SHIP_NODE_ID,
                "session": fixture_run::LIVE_CONVERSATION_ID,
            },
            "payload": { "message": "and again" },
            "artifacts": [],
        })
    );
    std::fs::OpenOptions::new()
        .append(true)
        .open(dir.join("events.jsonl"))
        .and_then(|mut journal| std::io::Write::write_all(&mut journal, record.as_bytes()))
        .expect("append a relayed turn");

    let mut seen: Vec<String> = Vec::new();
    for _ in 0..2 {
        let frame = stream.next_frame().expect("the stream stayed open");
        assert_eq!(frame.json()["run_id"], json!(fixture_run::RUN_ID));
        seen.push(frame.event);
    }
    assert!(seen.contains(&"run.changed".to_owned()), "{seen:?}");
    assert!(
        seen.contains(&"conversation.changed".to_owned()),
        "a watched run's transcripts are polled on their own interval: {seen:?}"
    );
}

#[test]
fn invalid_remote_check_metadata_is_omitted() {
    for (invalid, invalid_conclusion) in [
        (Value::Null, true),
        (json!(""), true),
        (json!(17), true),
        (json!([]), true),
        (json!({}), true),
        (json!("not a URL or timestamp"), false),
        (json!("2026-02-30T12:00:00Z"), false),
    ] {
        let serving = two_runs();
        let journal = serving.run_dir(fixture_run::RUN_ID).join("events.jsonl");
        let existing = std::fs::read_to_string(&journal).expect("the recorded journal");
        let mut changed = false;
        let rewritten: Vec<String> = existing
            .lines()
            .map(|line| {
                let mut record: Value = serde_json::from_str(line).expect("a recorded envelope");
                if record["kind"] == "change-check"
                    && record["payload"]["name"] == "published-smoke"
                {
                    for key in ["conclusion", "url", "started_at", "completed_at"] {
                        if key != "conclusion" || invalid_conclusion {
                            record["payload"][key] = invalid.clone();
                        }
                    }
                    changed = true;
                }
                serde_json::to_string(&record).expect("a recorded envelope serializes")
            })
            .collect();
        assert!(
            changed,
            "the fixture must contain the check being exercised"
        );
        std::fs::write(&journal, format!("{}\n", rewritten.join("\n")))
            .expect("record malformed optional metadata before the first read");
        let response = http::get(
            serving.address,
            &format!("/api/v2/runs/{}", fixture_run::RUN_ID),
        );
        assert_eq!(response.status, 200, "{}", response.body);
        let body = response.json();
        let checks = body["node_details"][fixture_run::NODE_ID]["verification"]["checks"]
            .as_array()
            .expect("the recorded checks remain readable");
        let check = checks
            .iter()
            .find(|check| check["name"] == "published-smoke")
            .expect("the check remains visible even without optional metadata");
        assert_eq!(check["status"], json!("completed"));
        let timeline = timeline_under(&serving, None);
        let reviews = review_events(&timeline, "change-check");
        let review = reviews
            .iter()
            .find(|event| event["review"]["name"] == "published-smoke")
            .expect("malformed URL check remains on the timeline");
        assert!(review["review"]["url"].is_null(), "{review}");
        for key in ["conclusion", "url", "started_at", "completed_at"] {
            if key == "conclusion" && !invalid_conclusion {
                assert_eq!(check[key], json!("failure"));
            } else if key == "url" {
                assert!(check[key].is_null(), "{check}");
            } else {
                assert!(
                    check.get(key).is_none(),
                    "{key} must omit {invalid}: {check}"
                );
            }
        }
    }
}

#[test]
fn the_checks_a_host_observed_on_a_publication_are_served_with_their_logs() {
    let serving = two_runs();
    let body = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::RUN_ID),
    )
    .json();
    let verification = &body["node_details"][fixture_run::NODE_ID]["verification"];
    let checks = verification["checks"].as_array().expect("the checks");
    // The last account of each check, not one row per transition: the required
    // one queued and then passed, and both states were recorded.
    assert_eq!(checks.len(), 2, "{verification}");
    assert_eq!(checks[0]["name"], json!("gate"));
    assert_eq!(checks[0]["required"], json!(true));
    assert_eq!(checks[0]["from_state"], json!("queued"));
    assert_eq!(checks[0]["state"], json!("success"));
    assert_eq!(verification["required_checks"], json!(["gate"]));

    // The advisory one failed, and the log it stored is named twice over: on the
    // check, and as the verification record a reader opens the log from.
    assert_eq!(checks[1]["name"], json!("published-smoke"));
    assert_eq!(checks[1]["required"], json!(false));
    assert_eq!(checks[1]["state"], json!("failure"));
    assert_eq!(checks[1]["status"], json!("completed"));
    assert_eq!(checks[1]["conclusion"], json!("failure"));
    assert_eq!(
        checks[1]["url"],
        json!("https://example.test/checks/published-smoke")
    );
    assert_eq!(checks[1]["started_at"], json!("2026-08-07T12:00:10Z"));
    assert_eq!(checks[1]["completed_at"], json!("2026-08-07T12:00:12Z"));
    assert!(checks[0]["url"].is_null());
    assert!(checks[0].get("started_at").is_none());
    let log = checks[1]["artifact_id"].as_str().expect("the check's log");
    let failed = verification["records"]
        .as_array()
        .expect("records")
        .iter()
        .find(|record| record["artifact_id"] == json!(log))
        .expect("the failing check's own record");
    assert_eq!(
        failed["ok"],
        json!(false),
        "a host conclusion is read in the host's words, not as a pipeline status"
    );

    // And that log really is readable, by the id the check named.
    let artifact = http::get(
        serving.address,
        &format!("/api/v2/runs/{}/artifacts/{log}", fixture_run::RUN_ID),
    );
    assert_eq!(artifact.status, 200);
    assert_eq!(
        artifact.json()["content"],
        json!("the published-smoke check failed\n")
    );

    // The merge the host completed, which is the commit the work landed as. No
    // url beside it: the host owns that and `onevcs` records none.
    let publication = &body["node_details"][fixture_run::NODE_ID]["publication"];
    assert_eq!(publication["merged"], json!(true));
    assert_eq!(publication["commit"], json!(fixture_run::MERGE_SHA));
    assert_eq!(publication["base_branch"], json!("main"));
    assert!(publication.get("commit_url").is_none(), "{publication}");
}

#[test]
fn a_node_that_observed_no_check_says_so_rather_than_serving_an_empty_one() {
    let serving = two_runs();
    let body = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::RUN_ID),
    )
    .json();
    // The review node published nothing and no host ran anything on it, so it
    // carries no checks at all rather than a `checks` list claiming zero of them,
    // and no publication. What it does carry is what it *kept*: the report its
    // settled member stored, which is the only evidence that node produced.
    let detail = &body["node_details"][fixture_run::REVIEW_NODE_ID];
    let verification = &detail["verification"];
    assert!(verification.get("checks").is_none(), "{detail}");
    assert!(verification.get("required_checks").is_none(), "{detail}");
    assert!(detail.get("publication").is_none(), "{detail}");
    let records = verification["records"].as_array().expect("what it kept");
    assert_eq!(records.len(), 1, "{detail}");
    assert_eq!(
        records[0]["artifact_id"],
        json!(fixture_run::REVIEWER_REPORT_ARTIFACT)
    );
}

#[test]
fn what_each_party_consumed_is_served_from_the_records_that_measured_it() {
    let serving = two_runs();
    let body = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::RUN_ID),
    )
    .json();
    let usage = &body["run"]["usage"];
    // What the run spent, as the sibling folded it from the turns it relayed.
    assert_eq!(usage["total"]["input_tokens"], json!(160_210));
    assert_eq!(usage["total"]["output_tokens"], json!(1_818));
    assert_eq!(usage["total"]["cost_usd"], json!(53.90));
    // The per-party split is read from the onejudge report each side keeps, and
    // both of this run's members kept one. The lint party ran on neither node, so
    // it is unknown rather than free — a null cost cannot be read as a party that
    // cost nothing.
    assert_eq!(usage["agent"]["cost_usd"], json!(31.33));
    assert_eq!(usage["judge"]["cost_usd"], json!(9.75));
    assert_eq!(usage["llmlint"]["input_tokens"], json!(null));
    assert_eq!(usage["llmlint"]["cost_usd"], json!(null));

    // The clock is where that split stops: what each party spent is a document
    // the sibling folds, and how long each spent *inside a model* is a thing no
    // producer in this stack reports. Every one of those lanes says so — absent
    // on the wire, `false` on the presence flag beside it — so a reader cannot
    // take one for a party that used no model time.
    let presence = &body["run"]["timing_presence"];
    let timing = &body["run"]["timing"];
    let work = &body["run"]["node_work_ms"];
    for party in ["agent", "judge", "llmlint"] {
        let lane = format!("{party}_model_ms");
        assert_eq!(presence[&lane], json!(false), "{party}: {presence}");
        assert_eq!(timing[&lane], json!(null), "{party}: {timing}");
        assert_eq!(work[&lane], json!(null), "{party}: {work}");
    }
    assert_eq!(presence["tool_ms"], json!(false));
    assert_eq!(timing["gate_seconds"], json!(2), "{timing}");
    assert_eq!(timing["tool_ms"], json!(null), "{timing}");
    assert_eq!(work["tool_ms"], json!(null), "{work}");
    // The one lane a node-level rollup still carries, which is the run's own.
    assert_eq!(work["wall_ms"], timing["wall_ms"], "{work}");
}

#[test]
fn a_watched_stream_reports_what_a_turn_is_doing_before_it_is_done() {
    let serving = live_run();
    let mut stream = http::stream(
        serving.address,
        &format!("/api/v2/events?run_id={}", fixture_run::RUN_ID),
        None,
    );
    assert_eq!(stream.next_frame().expect("a snapshot").event, "snapshot");

    let seeded = stream
        .next_frame()
        .expect("existing activity follows the snapshot");
    assert_eq!(seeded.event, "activity.changed");
    assert!(seeded.json()["activity"][0]["event_id"].is_string());

    // One tool summary, published from inside a turn that has not finished:
    // exactly what `oneagentgraph` streams while a member works.
    let dir = serving.run_dir(fixture_run::RUN_ID);
    let journal = dir.join("events.jsonl");
    let existing = std::fs::read_to_string(&journal).expect("the journal");
    std::fs::write(
        &journal,
        format!(
            "{existing}{}\n",
            json!({
                "v": 1,
                "ts": "2026-08-07T12:01:00.000Z",
                "stream": "a-recording-host-4243",
                "seq": 99,
                "source": "agentgraph",
                "kind": "turn-activity",
                "labels": {
                    "run_id": fixture_run::RUN_ID,
                    "node": fixture_run::SHIP_NODE_ID,
                    "persona": "pr-author",
                    "session": fixture_run::LIVE_CONVERSATION_ID,
                },
                "payload": {
                    "kind": "tool_use",
                    "name": "Edit",
                    "detail": "CHANGELOG.md",
                    "truncated": false,
                },
                "artifacts": [],
            })
        ),
    )
    .expect("append a tool summary");

    let mut activity = None;
    for _ in 0..3 {
        let frame = stream.next_frame().expect("the stream stayed open");
        if frame.event == "activity.changed" {
            activity = Some(frame.json());
            break;
        }
    }
    let activity = activity.expect("the watcher was told what the turn is doing");
    assert_eq!(activity["run_id"], json!(fixture_run::RUN_ID));
    let latest = activity["activity"]
        .as_array()
        .expect("the live activity")
        .last()
        .expect("the most recent summary")
        .clone();
    assert_eq!(latest["node"], json!(fixture_run::SHIP_NODE_ID));
    assert!(
        latest.get("round").is_none(),
        "a summary is keyed by its node, not by a batch: {latest}"
    );
    assert_eq!(latest["name"], json!("Edit"));
    assert_eq!(latest["detail"], json!("CHANGELOG.md"));
    assert_eq!(latest["kind"], json!("tool_use"));
    assert_eq!(latest["events"], json!(2), "counted, not just carried");
}

#[test]
fn a_tool_summary_is_carried_on_its_turn_rather_than_served_as_one() {
    let serving = live_run();
    let body = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{}",
            fixture_run::RUN_ID,
            fixture_run::LIVE_CONVERSATION_ID
        ),
    )
    .json();
    let turns = body["conversation"]["turns"].as_array().expect("the turns");
    // One turn — opened, worked, closed — and the tool summary published from
    // inside it is on it rather than served as a second turn nobody took.
    assert_eq!(turns.len(), 1, "{turns:?}");
    let tools = turns[0]["tools"].as_array().expect("the turn's tool calls");
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0]["name"], json!("Bash"));
    assert_eq!(tools[0]["kind"], json!("tool_use"));
    assert_eq!(tools[0]["input"], json!("just gate"));
    assert_eq!(
        tools[0]["output"],
        json!(null),
        "the journal records the call and never what it returned: {tools:?}"
    );
    // The state the run last recorded it in, which is the record that closed it
    // and not the one that opened it.
    assert_eq!(turns[0]["status"], json!("turn-completed"));
    assert_eq!(turns[0]["usage"]["inputTokens"], json!(900));
    // This member has not settled, so no report holds what its turn took — and
    // the producer stamps the turn's own bounds as it runs, which is what a
    // dispatch nobody will ever have a report for is read from.
    assert_eq!(turns[0]["startedAt"], json!("2026-08-07T12:00:28.000Z"));
    assert_eq!(turns[0]["finishedAt"], json!("2026-08-07T12:00:28.800Z"));
    assert_eq!(turns[0]["durationMs"], json!(800));
}

#[test]
fn the_side_of_the_conversation_a_session_ran_on_is_served_with_it() {
    let serving = live_run();
    let body = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::RUN_ID),
    )
    .json();
    let node = body["run"]["nodes"]
        .as_array()
        .expect("nodes")
        .iter()
        .find(|row| row["node"] == json!(fixture_run::SHIP_NODE_ID))
        .expect("the publishing node");
    let parties: Vec<&str> = node["sessions"]
        .as_array()
        .expect("sessions")
        .iter()
        .filter_map(|link| link["role"].as_str())
        .collect();
    // Two sessions of one dispatch, under one semantic role and two transports:
    // a failure on either is a different failure, and the pair says which.
    assert_eq!(parties, vec!["llmlint", "agent"], "{node}");
    // Its member-started, the turn it opened, what it said in that turn, and the
    // turn's own close: every relayed record of that party bar the summaries it
    // published from inside a turn.
    assert_eq!(node["lint"], json!(4), "what the lint transport recorded");

    let lint = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{}",
            fixture_run::RUN_ID,
            fixture_run::LINT_CONVERSATION_ID
        ),
    )
    .json();
    assert_eq!(lint["attribution"]["transportRole"], json!("llmlint"));
    // The member the graph declared for its lint side is called `llmlint` too,
    // and a stamped member is the reading: the persona beside it — `pr-author`,
    // the word the dispatch ran under — is not consulted, and the session is
    // served as the member the run recorded it as.
    assert_eq!(lint["attribution"]["agentRole"], json!("llmlint"));

    // The agent side of the same node is the other half of that rule: its first
    // relayed record stamps a persona and no member — `oneagentgraph` names the
    // member only from the record after it — so the persona is still what the
    // role is read from there.
    let checked = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{}",
            fixture_run::RUN_ID,
            fixture_run::LIVE_CONVERSATION_ID
        ),
    )
    .json();
    assert_eq!(checked["attribution"]["transportRole"], json!("agent"));
    assert_eq!(checked["attribution"]["agentRole"], json!("pr-author"));
    assert_eq!(checked["attribution"]["persona"], json!("pr-author"));
}

#[test]
fn a_publication_that_never_landed_is_served_as_what_it_kept() {
    let serving = Serving::start(|root| {
        fixture_run::write_preserved(root, fixture_run::PRESERVED_RUN_ID);
    });
    let body = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::PRESERVED_RUN_ID),
    )
    .json();
    // Nothing merged, so the commit served is the one the work was *preserved*
    // on: the branch is still there, and that sha is where to find it.
    let publication = &body["node_details"][fixture_run::NODE_ID]["publication"];
    assert_eq!(publication["merged"], json!(false));
    assert_eq!(publication["commit"], json!(fixture_run::PRESERVED_SHA));
    assert_eq!(publication["branch"], json!("feature/preserved"));

    // And the span ends where the conflict ended it, with the word that says the
    // publication stopped rather than that it is still in flight.
    let timeline = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=node&node={}",
            fixture_run::PRESERVED_RUN_ID,
            fixture_run::NODE_ID
        ),
    )
    .json();
    let span = timeline["spans"]
        .as_array()
        .expect("spans")
        .iter()
        .find(|span| span["kind"] == "publication")
        .expect("the branch the node opened");
    assert_eq!(span["status"], json!("conflict"));
    assert_eq!(span["ended_at"], json!("2026-08-07T12:00:09.000Z"));
    assert!(
        span.get("reference").is_none(),
        "no change was ever opened: {span}"
    );
}

#[test]
fn a_node_its_plan_kept_is_served_done_with_its_branch_and_head_and_never_landed() {
    let run = fixture_run::KEPT_BY_PLAN_RUN_ID;
    let keep = fixture_run::PRESERVE_NODE_ID;
    let land = fixture_run::LAND_NODE_ID;
    let serving = Serving::start(|root| {
        fixture_run::write_kept_by_plan(root, run);
    });
    let body = http::get(serving.address, &format!("/api/v2/runs/{run}")).json();

    // Done, under the engine's own word, with the branch beside it and the head
    // named in the settlement's own sentence — `head` is not a field of a node's
    // result on the wire, and the detail is where the settlement says it.
    assert_eq!(body["graph"]["node_status"][keep], json!("done"), "{body}");
    let kept = &body["graph"]["node_results"][keep];
    assert_eq!(kept["status"], json!("done"), "{kept}");
    assert_eq!(kept["completed"], json!(true), "{kept}");
    assert_eq!(kept["outcome"], json!("preserved"), "{kept}");
    assert_eq!(kept["branch"], json!(fixture_run::KEPT_BRANCH), "{kept}");
    let detail = kept["detail"].as_str().expect("the settlement's sentence");
    assert!(detail.contains(fixture_run::KEPT_HEAD), "{detail}");
    assert!(detail.contains(fixture_run::KEPT_BRANCH), "{detail}");
    // Nothing that reads as landed: no change request, no release, and a
    // publication that names the branch and says it did not merge.
    for absent in ["pr", "release", "landing"] {
        assert!(kept.get(absent).is_none(), "{absent}: {kept}");
    }
    let publication = &body["node_details"][keep]["publication"];
    assert_eq!(publication["merged"], json!(false), "{publication}");
    assert_eq!(publication["branch"], json!(fixture_run::KEPT_BRANCH));
    assert!(publication.get("commit").is_none(), "{publication}");

    // The node beside it, on the same identity, really did land — so the
    // difference above is the settlement's and not the fixture's.
    let landed = &body["node_details"][land]["publication"];
    assert_eq!(landed["merged"], json!(true), "{landed}");
    assert_eq!(landed["commit"], json!(fixture_run::LANDED_SHA), "{landed}");
    assert_eq!(
        body["graph"]["node_results"][land]["outcome"],
        json!("merged")
    );
    assert_eq!(
        body["graph"]["node_results"][land]["release"]["version"],
        json!(fixture_run::RELEASE_VERSION),
        "{body}"
    );

    // The node's own reading, in the engine's rendering: the branch, its head
    // and what the push found, under the done word, and none of the words the
    // landed node beside it is read with. Held to those lines rather than to the
    // CLI byte for byte, because the rest of a lifecycle node's line is the
    // engine asking this host's own `onevcs` registry about its identity, and the
    // server and the CLI here read two different ones.
    let results = http::get(serving.address, &format!("/api/v2/runs/{run}/results"));
    assert_eq!(results.status, 200, "{}", results.body);
    let rendered = results.json()["rendered"]
        .as_str()
        .expect("a rendering")
        .to_owned();
    let line = |node: &str| -> String {
        rendered
            .lines()
            .find(|line| line.trim_start().starts_with(&format!("{node} ")))
            .unwrap_or_else(|| panic!("no line for {node}: {rendered}"))
            .to_owned()
    };
    let kept_line = line(keep);
    assert!(kept_line.contains("done (preserved)"), "{kept_line}");
    assert!(
        kept_line.contains(&format!(
            "kept on {} at {} (pushed)",
            fixture_run::KEPT_BRANCH,
            fixture_run::KEPT_HEAD
        )),
        "{kept_line}"
    );
    assert!(line(land).contains("landed on its base"), "{rendered}");
    assert!(!kept_line.contains("landed on its base"), "{kept_line}");
    let status = http::get(serving.address, &format!("/api/v2/runs/{run}/status")).json();
    assert_eq!(status["node_status"][keep], json!("done"), "{status}");
}

#[test]
fn finished_work_held_for_a_release_is_served_in_its_own_word_with_what_it_awaits() {
    let run = fixture_run::AWAITING_RELEASE_RUN_ID;
    let held = fixture_run::HELD_UNLANDED_NODE_ID;
    let draft = fixture_run::HELD_DRAFT_NODE_ID;
    let released = fixture_run::RELEASED_NODE_ID;
    let serving = Serving::start(|root| {
        fixture_run::write_awaiting_release(root, run);
    });

    // The run-summary row counts each under its own word, beside the run's other
    // nodes, so neither reads as one still running or one the vocabulary lacks.
    let listed = http::get(serving.address, "/api/v2/runs?include_settled=true").json();
    let row = listed["runs"]
        .as_array()
        .expect("runs")
        .iter()
        .find(|row| row["run_id"] == json!(run))
        .unwrap_or_else(|| panic!("no row for {run}: {listed}"));
    let counts = &row["node_counts"];
    assert_eq!(counts["complete-but-held"], json!(1), "{counts}");
    assert_eq!(counts["complete-but-draft"], json!(1), "{counts}");
    assert_eq!(counts["done"], json!(1), "{counts}");
    for absent in ["running", "unknown"] {
        assert!(counts.get(absent).is_none(), "{absent}: {counts}");
    }

    let body = http::get(serving.address, &format!("/api/v2/runs/{run}")).json();
    let graph = &body["graph"];
    for (node, word) in [(held, "complete-but-held"), (draft, "complete-but-draft")] {
        assert_eq!(graph["node_status"][node], json!(word), "{graph}");
        assert_eq!(graph["node_states"][node], json!(word), "{graph}");
        assert_eq!(
            graph["node_results"][node]["status"],
            json!(word),
            "{graph}"
        );
        assert_eq!(
            graph["node_results"][node]["completed"],
            json!(false),
            "finished but not landed is not done: {graph}"
        );
        // Nothing to redirect: a held node has no turn in flight.
        assert!(graph["node_control"].get(node).is_none(), "{graph}");
    }
    // The node behind them has not started: neither held node is settled.
    assert_ne!(
        graph["node_status"][fixture_run::BEHIND_HELD_NODE_ID],
        json!("running"),
        "{graph}"
    );

    // Each node's awaited releases, entry for entry as its record listed them.
    let held_result = &graph["node_results"][held];
    assert_eq!(
        held_result["outcome"],
        json!("held-for-release"),
        "{held_result}"
    );
    assert_eq!(
        held_result["awaiting"],
        json!([{ "producer": fixture_run::AWAITED_PRODUCER, "target": "crate" }]),
        "{held_result}"
    );
    let detail = held_result["detail"]
        .as_str()
        .expect("the settlement's sentence");
    assert!(detail.starts_with("complete, and held unlanded: awaiting the crate release of"));
    assert!(detail.contains(fixture_run::HELD_UNLANDED_HEAD), "{detail}");
    let draft_result = &graph["node_results"][draft];
    assert_eq!(
        draft_result["outcome"],
        json!("change-draft"),
        "{draft_result}"
    );
    assert_eq!(
        draft_result["awaiting"],
        json!([
            { "producer": fixture_run::AWAITED_PRODUCER, "target": "crate" },
            { "producer": fixture_run::AWAITED_SECOND_PRODUCER, "target": "npm" },
        ]),
        "{draft_result}"
    );
    // Its sentence names no release, so the entries above came off the record.
    assert!(
        !draft_result["detail"]
            .as_str()
            .expect("a detail")
            .contains("github.com"),
        "{draft_result}"
    );
    // A node whose record carries none is served none — absent, never an empty list.
    let released_result = &graph["node_results"][released];
    assert_eq!(
        released_result["status"],
        json!("done"),
        "{released_result}"
    );
    assert!(
        released_result.get("awaiting").is_none(),
        "{released_result}"
    );

    // The run's per-node telemetry rows carry the same words as the graph.
    let rows = body["run"]["nodes"].as_array().expect("node rows");
    for (node, word) in [(held, "complete-but-held"), (draft, "complete-but-draft")] {
        let row = rows
            .iter()
            .find(|row| row["node"] == json!(node))
            .unwrap_or_else(|| panic!("no row for {node}: {rows:?}"));
        assert_eq!(row["status"], json!(word), "{row}");
    }

    // The status read serves the same words.
    let status = http::get(serving.address, &format!("/api/v2/runs/{run}/status")).json();
    assert_eq!(
        status["node_status"][held],
        json!("complete-but-held"),
        "{status}"
    );
    assert_eq!(
        status["node_status"][draft],
        json!("complete-but-draft"),
        "{status}"
    );
}

#[test]
fn an_awaiting_list_a_producer_wrote_badly_serves_only_the_releases_it_names() {
    let run = fixture_run::MALFORMED_AWAITING_RUN_ID;
    let serving = Serving::start(|root| {
        fixture_run::write_malformed_awaiting(root, run);
    });
    let body = http::get(serving.address, &format!("/api/v2/runs/{run}")).json();
    let results = &body["graph"]["node_results"];
    // The one entry naming both a producer and a target, and none of the rest:
    // a blank or missing field, or an entry that is not an object, names no release.
    assert_eq!(
        results[fixture_run::MIXED_AWAITING_NODE_ID]["awaiting"],
        json!([{ "producer": fixture_run::AWAITED_PRODUCER, "target": "crate" }]),
        "{results}"
    );
    // Nothing readable, or no list at all, is served no `awaiting` — never an
    // empty list, which would read as a node waiting on nothing.
    for node in [
        fixture_run::UNREADABLE_AWAITING_NODE_ID,
        fixture_run::LISTLESS_AWAITING_NODE_ID,
    ] {
        assert!(results[node].is_object(), "{node}: {results}");
        assert!(results[node].get("awaiting").is_none(), "{node}: {results}");
    }
}

/// The events of one kind a node's timeline lists, across its spans, oldest first.
fn review_events<'a>(timeline: &'a Value, kind: &str) -> Vec<&'a Value> {
    let mut found = Vec::new();
    let mut spans: Vec<&Value> = timeline["spans"]
        .as_array()
        .expect("spans")
        .iter()
        .collect();
    while let Some(span) = spans.pop() {
        for event in span["events"].as_array().into_iter().flatten() {
            if event["kind"] == json!(kind) {
                found.push(event);
            }
        }
    }
    found.sort_by_key(|event| event["at"].as_str().unwrap_or_default().to_owned());
    found
}

#[test]
fn a_green_change_kept_a_draft_for_review_is_served_done_with_its_change_request() {
    let serving = Serving::start(|root| {
        fixture_run::write_review_draft(root, fixture_run::REVIEW_DRAFT_RUN_ID);
    });
    let run = format!("/api/v2/runs/{}", fixture_run::REVIEW_DRAFT_RUN_ID);
    let body = http::get(serving.address, &run).json();

    // Settled `done`, with the outcome that tells it from a draft somebody asked
    // for and from a red one, and its change request in the same `pr` field a
    // `change-open` settlement fills — here, beside the node that settled so.
    let results = &body["graph"]["node_results"];
    let kept = &results[fixture_run::KEPT_NODE_ID];
    assert_eq!(kept["status"], json!("done"), "{kept}");
    assert_eq!(kept["completed"], json!(true), "{kept}");
    assert_eq!(kept["outcome"], json!("change-review-draft"), "{kept}");
    assert_eq!(kept["pr"], json!(fixture_run::KEPT_CHANGE_URL), "{kept}");
    let lifted = &results[fixture_run::LIFTED_NODE_ID];
    assert_eq!(lifted["outcome"], json!("change-open"), "{lifted}");
    assert_eq!(
        lifted["pr"],
        json!(fixture_run::LIFTED_CHANGE_URL),
        "{lifted}"
    );
    let publication = &body["node_details"][fixture_run::KEPT_NODE_ID]["publication"];
    assert_eq!(publication["pr_url"], json!(fixture_run::KEPT_CHANGE_URL));
    assert_eq!(publication["merged"], json!(false));

    // A skipped check is served skipped and its log is not a passing record,
    // whether `onevcs` classified it or wrote only its conclusion.
    let verification = &body["node_details"][fixture_run::KEPT_NODE_ID]["verification"];
    let checks = verification["checks"].as_array().expect("the checks");
    let state_of = |name: &str| {
        checks
            .iter()
            .find(|check| check["name"] == json!(name))
            .map(|check| check["state"].clone())
            .unwrap_or_else(|| panic!("no {name} check: {verification}"))
    };
    assert_eq!(state_of("integration"), json!("skipped"));
    assert_eq!(state_of("docs"), json!("skipped"));
    assert_eq!(state_of("gate"), json!("success"));
    let records = verification["records"].as_array().expect("records");
    for log in [
        fixture_run::SKIPPED_CHECK_LOG,
        fixture_run::LEGACY_SKIPPED_CHECK_LOG,
    ] {
        let record = records
            .iter()
            .find(|record| record["artifact_id"] == json!(log))
            .unwrap_or_else(|| panic!("the record {log} stored: {verification}"));
        assert_eq!(
            record["ok"],
            json!(false),
            "a skipped check verified nothing: {record}"
        );
    }

    // Each step of the review is served as what its record said, rather than as
    // a bare kind: the draft awaiting its checks, each check's own state, the
    // verdict they settled on, and the draft kept for review.
    let timeline = http::get(
        serving.address,
        &format!(
            "{run}/timeline?scope=node&node={}",
            fixture_run::KEPT_NODE_ID
        ),
    )
    .json();
    assert_eq!(timeline["timeline_schema_version"], json!(20));
    let drafted = review_events(&timeline, "change-drafted");
    assert_eq!(drafted.len(), 1, "{timeline}");
    assert_eq!(
        drafted[0]["review"],
        json!({ "kind": "awaiting-checks", "base": "main" })
    );
    assert_eq!(
        drafted[0]["reference"],
        json!({ "kind": "pr", "value": fixture_run::KEPT_CHANGE_URL })
    );
    // Each check with whether the change's merge waits on it, as recorded.
    let states: Vec<(Value, Value, Value)> = review_events(&timeline, "change-check")
        .into_iter()
        .map(|event| {
            (
                event["review"]["name"].clone(),
                event["review"]["required"].clone(),
                event["review"]["state"].clone(),
            )
        })
        .collect();
    assert_eq!(
        states,
        vec![
            (json!("gate"), json!(true), json!("pending")),
            (json!("integration"), json!(true), json!("skipped")),
            (json!("docs"), json!(false), json!("skipped")),
            (json!("gate"), json!(true), json!("passed")),
        ],
        "{timeline}"
    );
    let settled = review_events(&timeline, "checks-settled");
    assert_eq!(settled.len(), 1, "{timeline}");
    assert_eq!(
        settled[0]["review"],
        json!({
            "head": "0123456789abcdef0123456789abcdef01234567",
            "verdict": "passed-with-skipped",
            "skipped": ["integration"],
        })
    );
    let kept_for_review = review_events(&timeline, "draft-kept-for-review");
    assert_eq!(kept_for_review.len(), 1, "{timeline}");
    assert_eq!(kept_for_review[0]["review"], json!({ "base": "main" }));
    assert_eq!(
        kept_for_review[0]["reference"],
        json!({ "kind": "pr", "value": fixture_run::KEPT_CHANGE_URL })
    );

    // The publication ends where the run stopped watching it — the draft kept
    // for review — not at the moment the change was opened, and it is open.
    let span = timeline["spans"]
        .as_array()
        .expect("spans")
        .iter()
        .find(|span| span["kind"] == "publication")
        .expect("the branch the node opened");
    assert_eq!(span["status"], json!("open"), "{span}");
    assert_eq!(
        span["ended_at"],
        json!("2026-08-07T12:00:11.000Z"),
        "{span}"
    );
    assert_eq!(
        span["reference"],
        json!({ "kind": "pr", "value": fixture_run::KEPT_CHANGE_URL })
    );

    // And the record each skipped check stored is a failed verification on the
    // timeline too, rather than one that passed: its span's status is read from
    // the same `ok` the detail serves.
    for log in [
        fixture_run::SKIPPED_CHECK_LOG,
        fixture_run::LEGACY_SKIPPED_CHECK_LOG,
    ] {
        let span = timeline["spans"]
            .as_array()
            .expect("spans")
            .iter()
            .find(|span| span["kind"] == "verification" && span["detail"]["artifact_id"] == log)
            .unwrap_or_else(|| panic!("the verification {log} stored: {timeline}"));
        assert_eq!(span["detail"]["ok"], json!(false), "{span}");
        assert_eq!(span["status"], json!("failed"), "{span}");
    }
}

/// Every file under `dir` whose text names `needle`, at any depth.
fn files_naming(dir: &Path, needle: &str) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).expect("a directory").flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files_naming(&path, needle));
        } else if fs::read_to_string(&path).is_ok_and(|text| text.contains(needle)) {
            found.push(path);
        }
    }
    found
}

#[test]
fn an_early_lift_recording_a_negative_grace_is_served_no_grace() {
    let serving = Serving::start(|root| {
        let run = fixture_run::write_review_draft(root, fixture_run::REVIEW_DRAFT_RUN_ID);
        // The one record carrying a grace, rewritten as a store holding a
        // corrupted or hand-edited one would hold it.
        let recorded = files_naming(&run, "\"grace_seconds\"");
        assert_eq!(recorded.len(), 1, "the early lift's record: {recorded:?}");
        let text = fs::read_to_string(&recorded[0]).expect("the record");
        let rewritten = text
            .replace("\"grace_seconds\": 2.5", "\"grace_seconds\": -2.5")
            .replace("\"grace_seconds\":2.5", "\"grace_seconds\":-2.5");
        assert_ne!(rewritten, text, "the grace was rewritten");
        fs::write(&recorded[0], rewritten).expect("the rewritten record");
    });
    let timeline = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=node&node={}",
            fixture_run::REVIEW_DRAFT_RUN_ID,
            fixture_run::LIFTED_NODE_ID
        ),
    )
    .json();
    let early = review_events(&timeline, "draft-lifted-early");
    assert_eq!(early.len(), 1, "{timeline}");
    // The rest of what the record said is still served; a length of time below
    // zero is not, because it is no reading of how long the lift waited.
    assert_eq!(
        early[0]["review"],
        json!({ "base": "main", "awaited": ["ci"], "warned": true })
    );
}

#[test]
fn a_review_list_naming_something_other_than_a_check_is_served_as_absent() {
    let serving = Serving::start(|root| {
        let run = fixture_run::write_review_draft(root, fixture_run::REVIEW_DRAFT_RUN_ID);
        // The early lift's list of what it waited for, rewritten to carry a blank
        // name and a number beside the one check it named.
        let recorded = files_naming(&run, "\"awaited\"");
        assert_eq!(recorded.len(), 1, "the early lift's record: {recorded:?}");
        let text = fs::read_to_string(&recorded[0]).expect("the record");
        let rewritten = text
            .replace("\"awaited\": [\"ci\"]", "\"awaited\": [\"ci\", \"\", 7]")
            .replace("\"awaited\":[\"ci\"]", "\"awaited\":[\"ci\",\"\",7]");
        assert_ne!(rewritten, text, "the list was rewritten");
        fs::write(&recorded[0], rewritten).expect("the rewritten record");
    });
    let timeline = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=node&node={}",
            fixture_run::REVIEW_DRAFT_RUN_ID,
            fixture_run::LIFTED_NODE_ID
        ),
    )
    .json();
    let early = review_events(&timeline, "draft-lifted-early");
    assert_eq!(early.len(), 1, "{timeline}");
    // Not shortened to `["ci"]`, and not emptied into a lift that waited for
    // nothing: a list this build cannot read is no reading at all.
    assert_eq!(
        early[0]["review"],
        json!({ "base": "main", "grace_seconds": 2.5, "warned": true })
    );
}

#[test]
fn a_draft_lifted_before_its_checks_ran_is_served_with_what_it_waited_for() {
    let serving = Serving::start(|root| {
        fixture_run::write_review_draft(root, fixture_run::REVIEW_DRAFT_RUN_ID);
    });
    let timeline = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=node&node={}",
            fixture_run::REVIEW_DRAFT_RUN_ID,
            fixture_run::LIFTED_NODE_ID
        ),
    )
    .json();
    let early = review_events(&timeline, "draft-lifted-early");
    assert_eq!(early.len(), 1, "{timeline}");
    assert_eq!(
        early[0]["review"],
        json!({ "base": "main", "awaited": ["ci"], "grace_seconds": 2.5, "warned": true })
    );
    let lift = review_events(&timeline, "draft-lifted");
    assert_eq!(lift.len(), 1, "{timeline}");
    assert_eq!(lift[0]["review"], json!({ "base": "main" }));
    let settled = review_events(&timeline, "checks-settled");
    assert_eq!(
        settled[0]["review"],
        json!({
            "head": "89abcdef0123456789abcdef0123456789abcdef",
            "verdict": "passed",
            "skipped": [],
        })
    );
    // Watched as a ready change after the lift, so the run's part in it ends
    // where its checks settled.
    let span = timeline["spans"]
        .as_array()
        .expect("spans")
        .iter()
        .find(|span| span["kind"] == "publication")
        .expect("the branch the node opened");
    assert_eq!(span["status"], json!("open"), "{span}");
    assert_eq!(
        span["ended_at"],
        json!("2026-08-07T12:00:11.500Z"),
        "{span}"
    );
}

#[test]
fn the_run_clock_is_the_document_the_sibling_aggregates() {
    let serving = two_runs();
    let body = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::RUN_ID),
    )
    .json();
    let timing = &body["run"]["timing"];

    // The same numbers `onepipeline telemetry` prints for this run. The server
    // reads them through the SDK's own fold over the view it already holds and
    // never through that CLI, so the CLI is the *comparison*: asserted against
    // what the provisioned binary says right now, so a build whose attribution
    // moves fails here instead of leaving two readings of one run's clock
    // disagreeing.
    let document = sibling::telemetry(&serving.runs_root(), fixture_run::RUN_ID);
    let run = RunId::try_from(fixture_run::RUN_ID).expect("a valid id");
    let document = telemetry::of_aggregate(&run, &document)
        .expect("the CLI's document holds to the producer's own contract");
    assert_eq!(timing["wall_ms"], json!(document.wall_ms));
    for (lane, name) in [
        ("agent_seconds", telemetry::BucketName::Agent),
        ("judge_seconds", telemetry::BucketName::Judge),
        ("llmlint_seconds", telemetry::BucketName::Llmlint),
        ("gate_seconds", telemetry::BucketName::Gate),
        (
            "publication_wait_seconds",
            telemetry::BucketName::PublicationWait,
        ),
        ("lock_wait_seconds", telemetry::BucketName::LockWait),
        ("setup_seconds", telemetry::BucketName::Setup),
        ("scheduling_seconds", telemetry::BucketName::Scheduling),
    ] {
        assert_eq!(
            timing[lane],
            json!(document.bucket(name).map(|ms| ms / 1_000)),
            "{lane} is not the bucket the sibling measured: {timing}"
        );
    }
    // Its invariant, carried onto the wire: the measured buckets sum exactly to
    // the whole, so what is left over is what nothing measured.
    assert_eq!(
        timing["unattributed_ms"],
        json!(document.wall_ms - document.measured_ms())
    );

    // A bucket nothing measured is absent on both sides — never a zero, which is
    // what a measured nothing looks like.
    assert!(document.bucket(telemetry::BucketName::Judge).is_none());
    assert_eq!(timing["judge_seconds"], json!(null), "{timing}");
    // And the three lanes for time inside a model, which no producer in this
    // stack reports: absent on the wire and absent in the fractions beside it,
    // for every party, however much of the run's clock each one used. What *is*
    // recorded is one invocation's elapsed time, which is a turn's rather than a
    // party's and is served on the turn as `durationMs`.
    for party in ["agent", "judge", "llmlint"] {
        assert_eq!(
            timing[format!("{party}_model_ms")],
            json!(null),
            "{party}: {timing}"
        );
        assert_eq!(
            timing["fractions"][format!("{party}_model")],
            json!(null),
            "{party}: {timing}"
        );
    }

    // And what each party spent is the sibling's split, not a second reading of
    // the records it already read.
    assert_eq!(
        body["run"]["usage"]["total"]["cost_usd"],
        json!(document.usage_of(telemetry::Party::Total).cost_usd)
    );
    assert_eq!(body["run"]["usage"]["llmlint"]["cost_usd"], json!(null));
}

// llmlint: ignore-block[tests_mirror_real_usage] the summary document is a file on disk
// that another process wrote, and that file *is* the interface here: the engine that writes
// a run store and this reader of it are pinned separately (the reason `/healthz` names its
// release), so the document a listing reads is whatever the engine that last summarized the
// run left there — a release ahead of or behind this one, or a file an operator edited. The
// boundary under test, `telemetry::validated`, exists for exactly that document, and the
// only way to hand it one the pinned engine does not write is to write it. Every other
// journey over the clock reads a summary the pinned engine wrote.
#[test]
fn a_run_whose_summary_clock_cannot_be_read_still_serves_the_folds() {
    // The one state in which a row and the detail opened from it read their
    // clocks from different documents: the row's is the one the run's bounded
    // summary carries, and the detail's is the SDK's fold over the view the
    // route holds. A summary on disk carrying a telemetry document that breaks
    // the producer's own contract — here a party present and reporting
    // nothing, which the pinned engine never writes, so the document is one
    // another release or a hand left behind — leaves the **row** with no clock
    // at all: every timing absent, none of them zero, because a run nothing
    // could be measured for must not read as a run that took no time. The
    // detail, which asks no summary, still serves the fold. Neither route
    // starts a process for it.
    let serving = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
        fixture_run::summarize(root, fixture_run::RUN_ID);
        let summary = root.join(fixture_run::RUN_ID).join("summary.json");
        let mut document: Value =
            serde_json::from_str(&fs::read_to_string(&summary).expect("the summary"))
                .expect("a summary document");
        document["timing"]["usage"]["judge"] = json!({});
        fs::write(&summary, document.to_string()).expect("the summary is rewritten");
    });
    let listed = http::get(serving.address, "/api/v2/runs?include_settled=true").json();
    let row = &listed["runs"][0];
    assert_eq!(row["run_id"], json!(fixture_run::RUN_ID));
    for lane in [
        "agent_seconds",
        "judge_seconds",
        "llmlint_seconds",
        "gate_seconds",
        "publication_wait_seconds",
        "lock_wait_seconds",
        "setup_seconds",
        "scheduling_seconds",
        "wall_seconds",
        "wall_ms",
        "unattributed_ms",
    ] {
        assert_eq!(
            row["timing"][lane],
            json!(null),
            "{lane} is not absent: {row}"
        );
    }
    assert_eq!(
        row["node_counts"]["done"],
        json!(2),
        "a run all the same: {row}"
    );

    let body = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::RUN_ID),
    )
    .json();
    assert_eq!(body["run"]["timing"]["wall_seconds"], json!(30), "{body}");
    assert_eq!(body["run"]["timing"]["agent_seconds"], json!(13), "{body}");
    assert_eq!(body["run"]["run_id"], json!(fixture_run::RUN_ID));
}
// llmlint: ignore-end[tests_mirror_real_usage]

// Every filtering journey below drives the compiled binary over real HTTP against
// a real recorded run, because `?filter=` is a query the server parses, resolves
// against the run's own launch record, and applies to what it serves — four seams
// a payload built in-process would skip.

/// Every event kind a timeline carries, at whichever scope it was read.
fn kinds_on(body: &Value) -> Vec<String> {
    body["spans"]
        .as_array()
        .expect("spans")
        .iter()
        .flat_map(|span| span["events"].as_array().cloned().unwrap_or_default())
        .filter_map(|event| event["kind"].as_str().map(str::to_owned))
        .collect()
}

/// The run-scoped timeline of the live fixture, read under one filter.
fn timeline_under(serving: &Serving, filter: Option<&str>) -> Value {
    let query = filter.map_or_else(String::new, |spec| format!("&filter={}", urlencode(spec)));
    http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=run{query}",
            fixture_run::RUN_ID
        ),
    )
    .json()
}

/// Percent-encode a query value, which an inline spec needs and a profile name
/// does not: a spec is JSON, and `{`, `"` and `,` are not query-safe.
fn urlencode(value: &str) -> String {
    value
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (byte as char).to_string()
            }
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[test]
fn a_named_profile_narrows_the_stream_to_the_decisions_or_leaves_it_whole() {
    let serving = live_run();

    // Unfiltered: the whole merged store, all three producing libraries.
    let whole = kinds_on(&timeline_under(&serving, None));
    assert!(whole.iter().any(|kind| kind == "node-settled"), "{whole:?}");
    assert!(
        whole.iter().any(|kind| kind == "turn-activity"),
        "{whole:?}"
    );
    assert!(
        whole.iter().any(|kind| kind == "change-opened"),
        "{whole:?}"
    );

    // `planner` is the decisions-level reading: the engine's pipeline records, and
    // only the sibling records their producer stamped a milestone or a blocker.
    // This fixture stamps none, so nothing a sibling relayed survives.
    let decisions = kinds_on(&timeline_under(&serving, Some("planner")));
    assert!(!decisions.is_empty(), "the decisions are still served");
    for kind in [
        "node-ready",
        "node-settled",
        "decision-pending",
        "edit-committed",
    ] {
        assert!(
            decisions.iter().any(|served| served == kind),
            "{kind} is a decision and must survive: {decisions:?}"
        );
    }
    for kind in [
        "turn-activity",
        "turn-completed",
        "change-opened",
        "gate-verdict",
    ] {
        assert!(
            !decisions.iter().any(|served| served == kind),
            "{kind} is activity, not a decision: {decisions:?}"
        );
    }

    // `detailed` is the detailed stream, which is what an observer of a run
    // reads: it narrows nothing, and is named so that the two readings a viewer
    // switches between are two profiles rather than a profile and nothing.
    assert_eq!(kinds_on(&timeline_under(&serving, Some("detailed"))), whole);

    // The engine shipped that profile as `monitor` until it stopped naming an
    // observer member, and ships no alias — so neither does this API. A reader
    // asking for it at a run whose launch defined nothing is refused by name and
    // told which profiles do exist, rather than served an alias of either.
    let refused = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=run&filter=monitor",
            fixture_run::RUN_ID
        ),
    );
    assert_eq!(refused.status, 404, "{}", refused.body);
    let error = &refused.json()["error"];
    assert_eq!(error["code"], json!("unknown_filter_profile"));
    let message = error["message"].as_str().expect("a message");
    assert!(
        message.contains("planner") && message.contains("detailed"),
        "{message}"
    );
}

#[test]
fn the_planner_profile_selects_what_the_linked_engines_planner_selects() {
    // A journal carrying every stamp the engine's planner reads: a `vcs`
    // milestone and blocker, `vcs` progress, a pipeline record stamped progress,
    // and the unstamped records of every source beside them. Which record is
    // which is the producer's stamp; this server classifies nothing.
    let mut runs = std::path::PathBuf::new();
    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        fixture_run::stamp_significance(&dir, "vcs", "change-opened", "milestone");
        fixture_run::stamp_significance(&dir, "vcs", "change-check", "blocker");
        fixture_run::stamp_significance(&dir, "vcs", "push", "progress");
        fixture_run::stamp_significance(&dir, "pipeline", "edit-committed", "progress");
        runs = root.to_path_buf();
    });
    // The run's merged store as the linked engine opens it, which is the list a
    // timeline event's index is into.
    let recorded = onepipeline::views::RunView::open(&onepipeline::views::RunPaths::under(
        &runs,
        fixture_run::RUN_ID,
    ))
    .expect("the engine opens the run")
    .events;
    // A timeline event names the merged record it projects as `e{index}`; a
    // turn's records are named by the turn instead, and none of them is the
    // planner's. Each index is held to the record's own kind, so a projection
    // that stopped naming records that way fails here rather than comparing
    // the wrong records.
    let served = |filter: Option<&str>| -> Vec<usize> {
        events_on(&timeline_under(&serving, filter))
            .iter()
            .filter_map(|event| {
                let index: usize = event["id"].as_str()?.strip_prefix('e')?.parse().ok()?;
                assert_eq!(event["kind"], json!(recorded[index].kind.0), "{event}");
                Some(index)
            })
            .collect()
    };

    // The engine's own `planner`, as `onepipeline next` and `monitor` read
    // through it when a launch overrides nothing, applied to exactly the records
    // the unfiltered timeline serves.
    let engine_planner = onepipeline::filter::Filters::default()
        .profile(onepipeline::filter::DEFAULT_PROFILE)
        .expect("the engine ships its planner profile");
    let expected: Vec<usize> = served(None)
        .into_iter()
        .filter(|index| engine_planner.matches(&recorded[*index]))
        .collect();
    let planner = served(Some("planner"));
    assert_eq!(
        planner.len(),
        events_on(&timeline_under(&serving, Some("planner"))).len(),
        "every record the planner is served is a journal record"
    );
    assert_eq!(
        planner, expected,
        "the API's planner selects what the engine's planner selects"
    );

    // And what that selection is, in the producers' words: the stamped `vcs`
    // milestone and blocker are in, `vcs` progress and unstamped `vcs` are out,
    // a pipeline record stamped progress is out and an unstamped one is in.
    let kinds: Vec<(&str, Option<&str>)> = planner
        .iter()
        .map(|index| {
            let envelope = &recorded[*index];
            (
                envelope.kind.0.as_str(),
                envelope
                    .labels
                    .extra
                    .get("significance")
                    .and_then(Value::as_str),
            )
        })
        .collect();
    for kept in [
        ("change-opened", Some("milestone")),
        ("change-check", Some("blocker")),
        ("node-settled", None),
        ("edit-committed", None),
    ] {
        assert!(
            kinds.contains(&kept),
            "{kept:?} is the planner's: {kinds:?}"
        );
    }
    for left in [
        ("push", Some("progress")),
        ("lock-wait", None),
        ("edit-committed", Some("progress")),
        ("turn-started", None),
    ] {
        assert!(!kinds.contains(&left), "{left:?} is detail: {kinds:?}");
    }

    // A reader may ask for the stamp directly, in the grammar the engine shares:
    // one milestone, and the one `vcs` blocker.
    let milestones = kinds_on(&timeline_under(
        &serving,
        Some(r#"{"include":[{"significance":"milestone"}]}"#),
    ));
    assert_eq!(milestones, vec!["change-opened"], "{milestones:?}");
    let blockers = kinds_on(&timeline_under(
        &serving,
        Some(r#"{"include":[{"source":"vcs","significance":"blocker"}]}"#),
    ));
    assert_eq!(blockers, vec!["change-check"], "{blockers:?}");
    // And a word no producer stamps is refused, as the engine's reader refuses
    // it, rather than served as a filter that matches nothing.
    let refused = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=run&filter={}",
            fixture_run::RUN_ID,
            urlencode(r#"{"include":[{"significance":"urgent"}]}"#)
        ),
    );
    assert_eq!(refused.status, 422, "{}", refused.body);
    assert_eq!(refused.json()["error"]["code"], json!("invalid_request"));
}

#[test]
fn an_inline_spec_is_read_in_the_grammar_the_stack_shares() {
    let serving = live_run();
    let whole = kinds_on(&timeline_under(&serving, None));

    // `exclude` wins, and `kind` is a glob over the wire string — so one matcher
    // drops every turn record a sibling relayed while leaving the rest.
    let quiet = kinds_on(&timeline_under(
        &serving,
        Some(r#"{"exclude":[{"kind":"turn-*"}]}"#),
    ));
    assert!(
        !quiet.iter().any(|kind| kind.starts_with("turn-")),
        "the glob matched nothing: {quiet:?}"
    );
    assert!(quiet.iter().any(|kind| kind == "node-settled"), "{quiet:?}");
    assert!(quiet.len() < whole.len());

    // An absent `include` admits everything, so a broad include beside a narrow
    // exclude is how "all of this except that" is written — and `exclude` still
    // wins over whatever `include` admitted.
    let vcs_only = kinds_on(&timeline_under(
        &serving,
        Some(r#"{"include":[{"source":"vcs"}],"exclude":[{"kind":"lock-wait"}]}"#),
    ));
    assert!(
        vcs_only.iter().any(|kind| kind == "change-opened"),
        "{vcs_only:?}"
    );
    assert!(
        !vcs_only.iter().any(|kind| kind == "lock-wait"),
        "{vcs_only:?}"
    );
    assert!(
        !vcs_only.iter().any(|kind| kind == "node-settled"),
        "{vcs_only:?}"
    );

    // A reserved label the envelope carries under the same name, matched exactly.
    let one_node = kinds_on(&timeline_under(
        &serving,
        Some(&format!(
            r#"{{"include":[{{"node":"{}"}}]}}"#,
            fixture_run::REDIRECTED_NODE_ID
        )),
    ));
    assert!(!one_node.is_empty(), "the node's own records are served");
    assert!(
        one_node.iter().any(|kind| kind == "turn-interrupted"),
        "{one_node:?}"
    );
    assert!(
        !one_node.iter().any(|kind| kind == "change-opened"),
        "{one_node:?}"
    );

    // `member` has a typed slot of its own on the engine's envelope, which is where
    // every producer linked here stamps it: a matcher over it reaches the records
    // of one member and none of the run's own.
    let one_member = kinds_on(&timeline_under(
        &serving,
        Some(r#"{"include":[{"member":"worker"}]}"#),
    ));
    assert!(
        one_member.iter().any(|kind| kind == "turn-started"),
        "{one_member:?}"
    );
    assert!(
        !one_member.iter().any(|kind| kind == "node-settled"),
        "{one_member:?}"
    );
    let no_member = kinds_on(&timeline_under(
        &serving,
        Some(r#"{"include":[{"member":"nobody-ran-as-this"}]}"#),
    ));
    assert!(no_member.is_empty(), "{no_member:?}");
}

#[test]
fn a_matcher_over_the_phase_reaches_the_records_a_producer_stamped_one_on() {
    // `phase` is the agent envelope's one reserved dimension — the part of a
    // change's life a record belongs to, which `onevcs` stamps and `onepipeline`
    // relays as stamped — and the grammar every producer in the stack now reads
    // names it. A record carrying none matches no phase a matcher asks for.
    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        fixture_run::append_relayed_at_phase(
            &dir,
            "vcs",
            "change-check",
            "review",
            json!({ "run_id": fixture_run::RUN_ID, "node": fixture_run::NODE_ID }),
            json!({ "name": "gate", "required": true, "from": "queued", "to": "in_progress" }),
        );
    });
    let reviewed = kinds_on(&timeline_under(
        &serving,
        Some(r#"{"include":[{"phase":"review"}]}"#),
    ));
    assert_eq!(reviewed, vec!["change-check"], "{reviewed:?}");
    let released = kinds_on(&timeline_under(
        &serving,
        Some(r#"{"include":[{"phase":"release"}]}"#),
    ));
    assert!(released.is_empty(), "{released:?}");
    // And it is refused where every other field is, in the grammar's own terms: a
    // phase the engine does not spell is not a matcher, and an empty one matches
    // nothing on the stream.
    for spec in [
        r#"{"include":[{"phase":"gate"}]}"#,
        r#"{"include":[{"phase":""}]}"#,
    ] {
        let refused = http::get(
            serving.address,
            &format!(
                "/api/v2/runs/{}/timeline?scope=run&filter={}",
                fixture_run::RUN_ID,
                urlencode(spec)
            ),
        );
        assert_eq!(refused.status, 422, "{spec}: {}", refused.body);
    }
}

#[test]
fn a_filter_shapes_the_response_and_never_the_run() {
    // The whole point of the read API staying read-only: a reader who narrowed
    // their attention is shown the same graph, in the same states, as one who
    // asked for everything. Only the records served beside it change.
    let serving = live_run();
    let detail = |filter: &str| -> Value {
        http::get(
            serving.address,
            &format!(
                "/api/v2/runs/{}?include_conversations=false&filter={filter}",
                fixture_run::RUN_ID
            ),
        )
        .json()
    };
    let wide = detail("detailed");
    let narrow = detail("planner");
    assert_eq!(narrow["graph"]["node_status"], wide["graph"]["node_status"]);
    assert_eq!(
        narrow["graph"]["node_control"],
        wide["graph"]["node_control"]
    );
    assert_eq!(narrow["graph"]["decisions"], wide["graph"]["decisions"]);
    assert_eq!(
        narrow["graph"]["node_results"],
        wide["graph"]["node_results"]
    );
    assert_eq!(narrow["run"]["nodes"], wide["run"]["nodes"]);
    // Including the clock: the document describes the run, not the reading of it.
    assert_eq!(narrow["run"]["timing"], wide["run"]["timing"]);
    // And the engine's telemetry fold, which is the whole run's sessions and
    // usage however few of its events the reader asked to see.
    assert!(wide["telemetry"].is_object(), "{wide}");
    assert_eq!(narrow["telemetry"], wide["telemetry"]);
}

#[test]
fn a_profile_the_runs_launch_config_defined_answers_for_that_run_alone() {
    // A retained `--set filters.NAME=SPEC` is where a launch's own opaque
    // decisions are kept, and it is the one place this crate can read a
    // run-specific one from. The launch record is written by the SDK and read
    // here verbatim.
    let defined = "change-watch";
    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        fixture_run::define_filter_profile(&dir, defined, r#"{"include":[{"kind":"change-*"}]}"#);
        // A second run, launched with none: the same name must not answer for it.
        fixture_run::write_live(root, fixture_run::OTHER_RUN_ID);
    });

    let served = kinds_on(&timeline_under(&serving, Some(defined)));
    assert!(
        !served.is_empty(),
        "the profile resolved and served records"
    );
    assert!(
        served.iter().all(|kind| kind.starts_with("change-")),
        "the launch's own spec is what shaped it: {served:?}"
    );

    // The same name, at a run whose launch defined nothing: not a 500, not a
    // silently unfiltered payload, but the refusal naming what that run does have.
    let refused = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=run&filter={defined}",
            fixture_run::OTHER_RUN_ID
        ),
    );
    assert_eq!(refused.status, 404);
    let error = &refused.json()["error"];
    assert_eq!(error["code"], json!("unknown_filter_profile"));
    let message = error["message"].as_str().expect("a message");
    assert!(message.contains(defined), "{message}");
    assert!(
        message.contains("planner") && message.contains("detailed"),
        "a reader who mistyped a name is told which names exist: {message}"
    );

    // And a launch-defined name may not shadow a built-in one: those two mean the
    // same thing for every run, which is the whole reason a reader names them.
    let shadowing = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        fixture_run::define_filter_profile(&dir, "planner", r#"{"include":[{"kind":"change-*"}]}"#);
    });
    let planner = kinds_on(&timeline_under(&shadowing, Some("planner")));
    assert!(
        planner.iter().any(|kind| kind == "node-settled"),
        "the built-in profile is what `planner` still means: {planner:?}"
    );
}

#[test]
fn a_profile_the_launch_config_declared_in_its_filters_block_answers_under_its_own_name() {
    // The engine's own place for a launch's profiles is the `filters.profiles`
    // block a `--launch-config` file or a `--filter-profile NAME=SPEC` flag lands
    // in, retained on the launch record as the typed block `next` and `monitor`
    // resolve through. `monitor` is the word the engine shipped its detailed
    // profile under before it stopped naming an observer member, and it ships no
    // alias — so a run whose launch declared a profile of that name is served
    // *that* profile, as the launch's own, and not the built-in it used to be.
    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        fixture_run::declare_filter_profile(&dir, "monitor", r#"{"include":[{"source":"vcs"}]}"#);
        fixture_run::write_live(root, fixture_run::OTHER_RUN_ID);
    });

    let served = kinds_on(&timeline_under(&serving, Some("monitor")));
    assert!(!served.is_empty(), "the launch's profile resolved");
    assert!(
        served.iter().any(|kind| kind == "change-opened"),
        "the launch's own spec is what shaped it: {served:?}"
    );
    assert!(
        !served.iter().any(|kind| kind == "node-settled"),
        "not the detailed stream the word used to name: {served:?}"
    );
    // Named beside the two built-ins when a reader asks for something else.
    let refused = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=run&filter=no-such-profile",
            fixture_run::RUN_ID
        ),
    );
    assert_eq!(refused.status, 404);
    let message = refused.json()["error"]["message"]
        .as_str()
        .expect("a message")
        .to_owned();
    for name in ["planner", "detailed", "monitor"] {
        assert!(message.contains(name), "{message}");
    }

    // At a run whose launch declared no such block, the word names nothing.
    let refused = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=run&filter=monitor",
            fixture_run::OTHER_RUN_ID
        ),
    );
    assert_eq!(refused.status, 404, "{}", refused.body);
    assert_eq!(
        refused.json()["error"]["code"],
        json!("unknown_filter_profile")
    );
}

#[test]
fn a_filter_that_could_match_nothing_is_refused_at_the_boundary() {
    let serving = live_run();
    let refused = |spec: &str| -> http::Response {
        http::get(
            serving.address,
            &format!(
                "/api/v2/runs/{}/timeline?scope=run&filter={}",
                fixture_run::RUN_ID,
                urlencode(spec)
            ),
        )
    };
    // A matcher naming no field at all matches *every* event, so one in `exclude`
    // silences the whole stream — far likelier a typo than an intent, and not a
    // thing the empty payload it produces could tell anyone.
    let empty = refused(r#"{"exclude":[{}]}"#);
    assert_eq!(empty.status, 422);
    let message = empty.json()["error"]["message"]
        .as_str()
        .expect("a message")
        .to_owned();
    assert_eq!(empty.json()["error"]["code"], json!("invalid_request"));
    assert!(
        message.contains("exclude[0]") && message.contains("name at least one"),
        "the refusal names which matcher and what is wrong with it: {message}"
    );

    // A field the stream carries no empty value for matches nothing at all.
    let blank = refused(r#"{"include":[{"kind":"node-ready"},{"node":"  "}]}"#);
    assert_eq!(blank.status, 422);
    assert!(
        blank.json()["error"]["message"]
            .as_str()
            .is_some_and(|why| why.contains("include[1]") && why.contains("`node` is empty")),
        "{:?}",
        blank.json()
    );

    // A spec that is not a spec, and a name that is not a usable name.
    assert_eq!(refused(r#"{"include":"everything"}"#).status, 422);
    assert_eq!(refused(r#"{"include":[{"round":1}]}"#).status, 422);
    assert_eq!(refused("../etc/passwd").status, 422);
}

#[test]
fn a_filtered_stream_is_not_woken_by_a_movement_it_excluded() {
    // The stream invalidates rather than restating state, so a filter decides
    // which movements are worth announcing. A subscriber narrowed to decisions
    // must not be woken by every tool call — and must still be woken by a
    // decision.
    let serving = Serving::start(|root| {
        fixture_run::write_live(root, fixture_run::RUN_ID);
    });
    let mut stream = http::stream(
        serving.address,
        &format!(
            "/api/v2/events?run_id={}&filter=planner",
            fixture_run::RUN_ID
        ),
        None,
    );
    assert_eq!(stream.status, 200);
    assert_eq!(stream.frames(1)[0].event, "snapshot");

    // Activity this connection excluded: the run really moved, and this
    // subscriber is deliberately not told, because nothing it is watching for
    // changed. The harness polls every 50ms, so this waits out many polls before
    // concluding the silence is the filter's doing rather than a slow read.
    let dir = serving.run_dir(fixture_run::RUN_ID);
    fixture_run::append_relayed(
        &dir,
        "agentgraph",
        "turn-activity",
        json!({
            "run_id": fixture_run::RUN_ID,
            "node": fixture_run::REDIRECTED_NODE_ID,
            "member": "worker",
            "session": fixture_run::REDIRECTED_CONVERSATION_ID,
        }),
        json!({ "kind": "tool_use", "name": "Read", "detail": "docs/contract.md" }),
    );
    let woken = stream.frame_within(std::time::Duration::from_millis(750));
    assert!(
        woken.is_none(),
        "a subscriber narrowed to decisions was woken by a tool call: {:?}",
        woken.map(|frame| (frame.event, frame.data))
    );

    // Then a decision, which it *is* watching for: the same run, the same poll
    // loop, and this time a frame.
    fixture_run::append(&dir, "node-settled", json!({ "status": "done" }));
    let frame = stream.next_frame().expect("the stream stayed open");
    assert_eq!(frame.event, "run.changed");
    assert_eq!(frame.json()["run_id"], json!(fixture_run::RUN_ID));
    assert!(
        frame.json().get("round").is_none(),
        "an invalidation names the run that moved and nothing else: {}",
        frame.data
    );
}

#[test]
fn a_filtered_detail_carries_the_transcripts_that_reading_is_about() {
    // The detail's own event listing is its transcripts, and the filter narrows
    // exactly that. A decisions-level reading is served none — a session whose
    // every record was excluded is absent rather than present and empty, because
    // an empty transcript says the session recorded nothing.
    let serving = live_run();
    let detail = |filter: &str| -> Value {
        http::get(
            serving.address,
            &format!(
                "/api/v2/runs/{}?include_conversations=true&filter={filter}",
                fixture_run::RUN_ID
            ),
        )
        .json()
    };
    let sessions = |body: &Value| -> Vec<String> {
        body["conversations"]
            .as_array()
            .expect("conversations")
            .iter()
            .filter_map(|held| held["conversation"]["id"].as_str().map(str::to_owned))
            .collect()
    };

    let detailed = sessions(&detail("detailed"));
    assert!(
        detailed.contains(&fixture_run::LIVE_CONVERSATION_ID.to_owned()),
        "{detailed:?}"
    );
    assert_eq!(sessions(&detail("planner")), Vec::<String>::new());

    // A spec that admits one node's records is served that node's session and no
    // other, which is the narrowing a reader writes an inline spec for.
    let one = sessions(&detail(&urlencode(&format!(
        r#"{{"include":[{{"node":"{}"}}]}}"#,
        fixture_run::REDIRECTED_NODE_ID
    ))));
    assert_eq!(
        one,
        vec![fixture_run::REDIRECTED_CONVERSATION_ID.to_owned()]
    );
}

#[test]
fn a_node_scoped_timeline_is_narrowed_by_the_same_filter_as_the_run() {
    // The two scopes are different payloads rather than one a subset of the
    // other, so a filter proven at run scope is not proven at node scope.
    let serving = live_run();
    let node_timeline = |filter: Option<&str>| -> Value {
        let query = filter.map_or_else(String::new, |spec| format!("&filter={spec}"));
        http::get(
            serving.address,
            &format!(
                "/api/v2/runs/{}/timeline?scope=node&node={}{query}",
                fixture_run::RUN_ID,
                fixture_run::SHIP_NODE_ID
            ),
        )
        .json()
    };

    let whole = node_timeline(None);
    let kinds = kinds_on(&whole);
    assert!(
        kinds.iter().any(|kind| kind == "turn-completed"),
        "{kinds:?}"
    );
    assert!(kinds.iter().any(|kind| kind == "node-settled"), "{kinds:?}");

    let decisions = node_timeline(Some("planner"));
    let narrowed = kinds_on(&decisions);
    assert!(
        narrowed.iter().any(|kind| kind == "node-settled"),
        "{narrowed:?}"
    );
    assert!(
        !narrowed.iter().any(|kind| kind.starts_with("turn-")),
        "{narrowed:?}"
    );

    // The spans themselves are what the run recorded, whatever the filter said: a
    // reader narrowing their attention must not lose the node from its own
    // timeline, nor find its dispatch bracketed somewhere else.
    let spans = |body: &Value| -> Vec<(String, String, Value)> {
        body["spans"]
            .as_array()
            .expect("spans")
            .iter()
            .map(|span| {
                (
                    span["id"].as_str().unwrap_or_default().to_owned(),
                    span["kind"].as_str().unwrap_or_default().to_owned(),
                    span["started_at"].clone(),
                )
            })
            .collect()
    };
    assert_eq!(spans(&decisions), spans(&whole));
}

#[test]
fn an_unknown_profile_is_refused_by_the_detail_route_too() {
    // Every route that takes the parameter resolves it against the run, so each
    // of them answers for a name that run has no profile for.
    let serving = live_run();
    for route in [
        format!("/api/v2/runs/{}", fixture_run::RUN_ID),
        format!("/api/v2/runs/{}/timeline?scope=run", fixture_run::RUN_ID),
    ] {
        let joiner = if route.contains('?') { '&' } else { '?' };
        let refused = http::get(
            serving.address,
            &format!("{route}{joiner}filter=nothing-defines-this"),
        );
        assert_eq!(refused.status, 404, "{route}");
        assert_eq!(
            refused.json()["error"]["code"],
            json!("unknown_filter_profile"),
            "{route}"
        );
        // And a malformed spec is the request's own fault on every one of them.
        let malformed = http::get(
            serving.address,
            &format!("{route}{joiner}filter={}", urlencode(r#"{"exclude":[{}]}"#)),
        );
        assert_eq!(malformed.status, 422, "{route}");
    }
}

#[test]
fn a_watcher_is_told_the_activity_its_filter_admits_and_no_other() {
    // `activity.changed` is a listing of records like any other, so it is narrowed
    // by the same filter — and a connection that admits those records is still
    // told what its nodes are doing.
    let serving = Serving::start(|root| {
        fixture_run::write_live(root, fixture_run::RUN_ID);
    });
    // `admitted` says which half of the assertion the caller is making. A frame
    // that must come is waited for up to a deadline, because a loaded host —
    // a Windows runner beside the rest of the suite — can take longer than any
    // short silence to relay it; only the frame that must *not* come is judged
    // by a short silence, where the silence is the answer.
    let latest = |filter: &str, admitted: bool| -> Option<Value> {
        let mut stream = http::stream(
            serving.address,
            &format!(
                "/api/v2/events?run_id={}&filter={filter}",
                fixture_run::RUN_ID
            ),
            None,
        );
        assert_eq!(stream.status, 200);
        assert_eq!(stream.frames(1)[0].event, "snapshot");
        if admitted {
            let seeded = stream.next_frame().expect("existing admitted activity");
            assert_eq!(seeded.event, "activity.changed");
        }

        fixture_run::append_relayed(
            &serving.run_dir(fixture_run::RUN_ID),
            "agentgraph",
            "turn-activity",
            json!({
                "run_id": fixture_run::RUN_ID,
                "node": fixture_run::REDIRECTED_NODE_ID,
                "member": "worker",
                "session": fixture_run::REDIRECTED_CONVERSATION_ID,
            }),
            json!({ "kind": "tool_use", "name": "Grep", "detail": "docs/contract.md" }),
        );
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let mut activity = None;
        while let Some(frame) = if admitted {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            (!left.is_zero())
                .then(|| stream.frame_within(left))
                .flatten()
        } else {
            stream.frame_within(Duration::from_millis(750))
        } {
            if frame.event == "activity.changed" {
                activity = Some(frame.json());
                break;
            }
        }
        activity
    };

    let told =
        latest("detailed", true).expect("the detailed reading is told what the turn is doing");
    let summary = told["activity"]
        .as_array()
        .expect("the live activity")
        .last()
        .expect("the most recent summary")
        .clone();
    assert_eq!(summary["node"], json!(fixture_run::REDIRECTED_NODE_ID));
    assert_eq!(summary["name"], json!("Grep"));

    // The decisions-level reading is not about tool calls, so it is told none —
    // neither an `activity.changed` carrying an empty list, which would be this
    // server saying the node is doing nothing.
    assert!(
        latest("planner", false).is_none(),
        "a decisions-level watcher was told about a tool call"
    );
}

/// Every event a run-scoped timeline lists, across its spans.
fn events_on(body: &Value) -> Vec<Value> {
    body["spans"]
        .as_array()
        .expect("spans")
        .iter()
        .flat_map(|span| span["events"].as_array().cloned().unwrap_or_default())
        .collect()
}

/// The word a host's observer binding raises its surfaces under in these
/// journeys: a word naming no member, no persona and no kind the engine declares,
/// so what they prove is that the vocabulary is open rather than that one host's
/// words happen to be on a list.
const SENTINEL: &str = "sentinel";
/// A blocking kind that same host defined, likewise nobody's built-in.
const SENTINEL_LOST: &str = "sentinel-lost";

#[test]
fn a_surface_of_a_kind_no_vocabulary_declares_is_served_as_the_host_raised_it() {
    // Surface kinds are an open vocabulary: the engine declares and acts on two
    // of its own, raises a third, and relays every other well-formed kind a host
    // defines unchanged — its message, its source, its blocking flag and its
    // unread accounting. A reader of this API is shown exactly that, on the
    // timeline, the run detail and the stream, under a kind this build has never
    // heard of.
    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::OTHER_RUN_ID);
        // One the host's observer raised and the planner has read.
        fixture_run::append(
            &dir,
            "planner-surface-queued",
            json!({
                "kind": SENTINEL,
                "message": "the gate went red twice on the same hunk",
                "source": SENTINEL,
                "blocking": false,
            }),
        );
        fixture_run::append(
            &dir,
            "planner-surfaced",
            json!({
                "kind": SENTINEL,
                "message": "the gate went red twice on the same hunk",
                "source": SENTINEL,
                "blocking": false,
                "queued_at": 1_786_190_460_000_u64,
            }),
        );
        // And one that holds a subtree until it is answered, which the engine
        // records as the decision point it is, under the surface's own kind.
        fixture_run::append(
            &dir,
            "planner-surface-queued",
            json!({
                "kind": SENTINEL_LOST,
                "message": "the sentinel stopped answering; park the node or carry on?",
                "source": SENTINEL,
                "blocking": true,
            }),
        );
        fixture_run::append_relayed(
            &dir,
            "pipeline",
            "decision-pending",
            json!({ "run_id": fixture_run::OTHER_RUN_ID, "node": "surface:7" }),
            json!({
                "reference": "surface:7",
                "kind": SENTINEL_LOST,
                "unblocks": [fixture_run::ANNOUNCE_NODE_ID],
            }),
        );
    });

    // The timeline: each surface record carries what it said, as recorded.
    let timeline = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=run",
            fixture_run::OTHER_RUN_ID
        ),
    )
    .json();
    // The host's own, beside the one the fixture's engine raised itself.
    let surfaces: Vec<Value> = events_on(&timeline)
        .into_iter()
        .filter(|event| event["surface"]["source"] == json!(SENTINEL))
        .collect();
    let kinds: Vec<&str> = surfaces
        .iter()
        .filter_map(|event| event["kind"].as_str())
        .collect();
    assert_eq!(
        kinds,
        vec![
            "planner-surface-queued",
            "planner-surfaced",
            "planner-surface-queued"
        ],
        "{surfaces:?}"
    );
    assert_eq!(
        surfaces[0]["surface"],
        json!({
            "kind": SENTINEL,
            "message": "the gate went red twice on the same hunk",
            "source": SENTINEL,
            "blocking": false,
        })
    );
    assert_eq!(surfaces[1]["surface"], surfaces[0]["surface"]);
    assert_eq!(
        surfaces[2]["surface"],
        json!({
            "kind": SENTINEL_LOST,
            "message": "the sentinel stopped answering; park the node or carry on?",
            "source": SENTINEL,
            "blocking": true,
        })
    );
    // The two are decisions, so the decisions-level profile lists them too.
    let decisions = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=run&filter=planner",
            fixture_run::OTHER_RUN_ID
        ),
    )
    .json();
    assert_eq!(
        events_on(&decisions)
            .iter()
            .filter(|event| event["surface"]["kind"] == json!(SENTINEL_LOST))
            .count(),
        1,
        "{decisions}"
    );

    // The run detail: the blocking one is the decision point holding its
    // subtree, keyed by the surface and carrying the host's own kind.
    let detail = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::OTHER_RUN_ID),
    )
    .json();
    let decisions = detail["graph"]["decisions"]
        .as_array()
        .expect("decisions")
        .clone();
    let held = decisions
        .iter()
        .find(|decision| decision["id"] == json!("surface:7"))
        .unwrap_or_else(|| panic!("the blocking surface is a decision point: {decisions:?}"));
    assert_eq!(held["kind"], json!(SENTINEL_LOST));
    assert_eq!(held["unblocks"], json!([fixture_run::ANNOUNCE_NODE_ID]));
    assert_eq!(detail["run"]["phase"], json!("deciding"));
    assert_eq!(detail["run"]["last_event"], json!("decision-pending"));

    // The stream: the run's row is what the snapshot carries, and the surface
    // raised next is what wakes a subscriber — the decisions-level one included,
    // because a surface is a decision whatever kind a host gave it.
    let mut stream = http::stream(serving.address, "/api/v2/events?filter=planner", None);
    assert_eq!(stream.status, 200);
    let snapshot = stream.next_frame().expect("a snapshot").json();
    let row = snapshot["runs"]
        .as_array()
        .expect("runs")
        .iter()
        .find(|row| row["run_id"] == json!(fixture_run::OTHER_RUN_ID))
        .expect("the run's row")
        .clone();
    assert_eq!(row["phase"], json!("deciding"));
    fixture_run::append(
        &serving.run_dir(fixture_run::OTHER_RUN_ID),
        "planner-surface-queued",
        json!({
            "kind": SENTINEL,
            "message": "the sentinel is back",
            "source": SENTINEL,
            "blocking": false,
        }),
    );
    let changed = stream.next_frame().expect("the surface is noticed");
    assert_eq!(changed.event, "run.changed");
    assert_eq!(changed.json()["run_id"], json!(fixture_run::OTHER_RUN_ID));
    // And the row refreshed by name, as a client does on that frame, carries the
    // one thing that moved: the run is surfacing again on top of its decision.
    let refreshed = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=run",
            fixture_run::OTHER_RUN_ID
        ),
    )
    .json();
    assert_eq!(
        events_on(&refreshed)
            .iter()
            .filter(|event| event["surface"]["message"] == json!("the sentinel is back"))
            .count(),
        1
    );

    // Counted with every other surface, and raised through the engine's own
    // surface verb under the host's word: a kind nobody declared is queued on
    // the run's channel and journalled exactly as a declared one is, so the row
    // counts it unread, the run is being driven as far as its last write says,
    // and the timeline serves the kind as the host raised it.
    let asked = Serving::start(|root| {
        fixture_run::write_launched(root, fixture_run::RUN_ID);
    });
    engine_surface(
        &asked.runs_root(),
        fixture_run::RUN_ID,
        SENTINEL_LOST,
        "park or carry on?",
    );
    let waiting = http::get(asked.address, "/api/v2/runs").json()["runs"][0].clone();
    assert_eq!(waiting["state"], json!("active"), "{waiting}");
    assert_eq!(waiting["unread_surfaces"], json!(1), "{waiting}");
    assert_eq!(
        waiting["last_event"],
        json!("planner-surface-queued"),
        "{waiting}"
    );
    let queued = http::get(
        asked.address,
        &format!("/api/v2/runs/{}/timeline?scope=run", fixture_run::RUN_ID),
    )
    .json();
    assert!(
        events_on(&queued)
            .iter()
            .any(|event| event["surface"]["kind"] == json!(SENTINEL_LOST)),
        "{queued}"
    );
    // A run with work still queued and no decision outstanding.
    let surfacing = Serving::start(|root| {
        let dir = fixture_run::write_held(root, fixture_run::HELD_RUN_ID);
        fixture_run::append(
            &dir,
            "planner-surface-queued",
            json!({
                "kind": SENTINEL,
                "message": "one more thing",
                "source": SENTINEL,
                "blocking": false,
            }),
        );
    });
    let row =
        http::get(surfacing.address, "/api/v2/runs?include_settled=true").json()["runs"][0].clone();
    assert_eq!(row["phase"], json!("surfacing"), "{row}");
}

#[test]
fn a_surface_that_said_nothing_this_build_can_read_is_served_without_one() {
    // A record carrying none of the four facts serves no `surface` at all, and a
    // record carrying some serves exactly those: nothing is defaulted, because a
    // field filled in here would be this API saying something no record did.
    let serving = Serving::start(|root| {
        let dir = fixture_run::write(root, fixture_run::RUN_ID);
        fixture_run::append(
            &dir,
            "planner-surface-queued",
            fixture_run::departing_by_design("planner-surface-queued", json!({})),
        );
        fixture_run::append(
            &dir,
            "planner-surfaced",
            fixture_run::departing_by_design(
                "planner-surfaced",
                json!({ "blocking": true, "kind": "", "message": "   " }),
            ),
        );
    });
    let surfaces: Vec<Value> = events_on(&timeline_under(&serving, None))
        .into_iter()
        .filter(|event| {
            event["kind"]
                .as_str()
                .is_some_and(|kind| kind.starts_with("planner-surface"))
        })
        .collect();
    assert_eq!(surfaces.len(), 2, "{surfaces:?}");
    assert!(surfaces[0].get("surface").is_none(), "{surfaces:?}");
    assert_eq!(surfaces[1]["surface"], json!({ "blocking": true }));
}

#[test]
fn an_edit_by_an_author_the_launch_declared_is_served_with_that_authors_word() {
    // Channel authors are open words: an omitted author is the planner, and every
    // other is one the launch's bus configuration declared together with the ops
    // it grants. The engine reports each such author's applied edit back as an
    // `edit-applied` surface whose source is that author's word. Both reach a
    // reader as recorded — and so does a run the older engine wrote, with its
    // `monitor` author and its `monitor-edit` surface kind, because nothing here
    // keeps a list to refuse either against.
    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::OTHER_RUN_ID);
        fixture_run::append(
            &dir,
            "edit-committed",
            json!({
                "author": SENTINEL,
                "command": { "op": "amend", "id": fixture_run::UNCONTROLLED_NODE_ID, "text": "the benchmark's bar is the p99, not the mean" },
                "operations": [{ "kind": "task-amended", "node": fixture_run::UNCONTROLLED_NODE_ID }],
                "operation_kinds": ["task-amended"],
            }),
        );
        fixture_run::append(
            &dir,
            "planner-surface-queued",
            json!({
                "kind": "edit-applied",
                "message": format!("{SENTINEL} applied an edit: amend {}", fixture_run::UNCONTROLLED_NODE_ID),
                "source": SENTINEL,
                "blocking": false,
            }),
        );
        // What the engine wrote before it stopped naming its observer.
        fixture_run::append(
            &dir,
            "planner-surface-queued",
            json!({
                "kind": "monitor-edit",
                "message": "monitor applied an edit: context benchmark",
                "source": "monitor",
                "blocking": false,
            }),
        );
    });
    let events = events_on(
        &http::get(
            serving.address,
            &format!(
                "/api/v2/runs/{}/timeline?scope=run",
                fixture_run::OTHER_RUN_ID
            ),
        )
        .json(),
    );
    let by_sentinel: Vec<&Value> = events
        .iter()
        .filter(|event| event["kind"] == "edit-committed" && event["author"] == json!(SENTINEL))
        .collect();
    assert_eq!(by_sentinel.len(), 1, "{events:?}");
    let applied: Vec<&Value> = events
        .iter()
        .filter(|event| event["surface"]["kind"] == json!("edit-applied"))
        .collect();
    assert_eq!(applied.len(), 1, "{events:?}");
    assert_eq!(applied[0]["surface"]["source"], json!(SENTINEL));
    assert_eq!(applied[0]["surface"]["blocking"], json!(false));
    assert_eq!(
        applied[0]["surface"]["message"],
        json!(format!(
            "{SENTINEL} applied an edit: amend {}",
            fixture_run::UNCONTROLLED_NODE_ID
        ))
    );
    let older: Vec<&Value> = events
        .iter()
        .filter(|event| event["surface"]["kind"] == json!("monitor-edit"))
        .collect();
    assert_eq!(older.len(), 1, "{events:?}");
    assert_eq!(older[0]["surface"]["source"], json!("monitor"));
    // The older engine's observer author is still served as its own word, on the
    // edit the live fixture recorded for it.
    assert!(
        events
            .iter()
            .any(|event| event["kind"] == "edit-committed" && event["author"] == json!("monitor")),
        "{events:?}"
    );
}

#[test]
fn an_accepted_edit_is_served_with_the_author_that_submitted_it() {
    // The run's bus configuration grants each author its own ops — the planner
    // every op, and each author the launch declared a narrower set — so who
    // asked for a change is a fact about the change. Without it an observer's
    // self-applied fix and the planner's own decision read as one thing on a
    // reader's timeline.
    let serving = live_run();
    let edits: Vec<Value> = http::get(
        serving.address,
        &format!("/api/v2/runs/{}/timeline?scope=run", fixture_run::RUN_ID),
    )
    .json()["spans"]
        .as_array()
        .expect("spans")
        .iter()
        .flat_map(|span| span["events"].as_array().cloned().unwrap_or_default())
        .filter(|event| event["kind"] == "edit-committed")
        .collect();
    let authors: Vec<&str> = edits
        .iter()
        .filter_map(|edit| edit["author"].as_str())
        .collect();
    assert!(authors.contains(&"planner"), "{edits:?}");
    assert!(authors.contains(&"monitor"), "{edits:?}");

    // Recorded rather than defaulted: the two edits this run's reconciler
    // compiled from a `context` command carry no author at all, and an absent one
    // is served absent rather than assumed to be the planner's.
    assert!(
        edits.iter().any(|edit| edit.get("author").is_none()),
        "an author nothing recorded is not invented: {edits:?}"
    );
}

#[test]
fn a_stream_watching_a_run_with_no_such_profile_is_served_rather_than_broken() {
    // The frames are an invalidation, and the refusal a reader can act on is the
    // one the detail route serves when they refetch. A stream that failed instead
    // would leave a browser with no live updates at all over a name one of the
    // runs it is watching happens not to define — so an unknown profile narrows
    // nothing here, and the connection keeps working.
    let serving = Serving::start(|root| {
        fixture_run::write_live(root, fixture_run::RUN_ID);
    });
    let mut stream = http::stream(
        serving.address,
        &format!(
            "/api/v2/events?run_id={}&filter=nothing-defines-this",
            fixture_run::RUN_ID
        ),
        None,
    );
    assert_eq!(stream.status, 200, "the stream opened rather than refusing");
    assert_eq!(stream.frames(1)[0].event, "snapshot");

    let seeded = stream
        .next_frame()
        .expect("existing activity follows the snapshot");
    assert_eq!(seeded.event, "activity.changed");
    assert!(seeded.json()["activity"][0]["event_id"].is_string());

    // And it is still a working subscription: a record this run writes reaches it.
    fixture_run::append(
        &serving.run_dir(fixture_run::RUN_ID),
        "node-settled",
        json!({ "status": "done" }),
    );
    let frame = stream.next_frame().expect("the stream stayed open");
    assert_eq!(frame.event, "run.changed");
    assert_eq!(frame.json()["run_id"], json!(fixture_run::RUN_ID));

    // The refusal is the detail route's, which is where a reader can act on it.
    let refused = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}?filter=nothing-defines-this",
            fixture_run::RUN_ID
        ),
    );
    assert_eq!(refused.status, 404);
    assert_eq!(
        refused.json()["error"]["code"],
        json!("unknown_filter_profile")
    );
}

/// The transcript a settled dispatch really had, served from the report it left.
///
/// This is the whole of what the view exists for: a manager supervising hours of
/// work they cannot watch reads the prompt each turn was given, the reply it
/// wrote, what its tool calls came back with, and what that turn alone cost. The
/// journal carries none of those, and the report carries all of them — so every
/// assertion here is against a run directory the SDK itself writes, holding a
/// report `onejudge`'s own types serialized.
#[test]
fn a_settled_dispatchs_transcript_is_the_conversation_it_really_had() {
    let serving = two_runs();
    let response = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{}",
            fixture_run::RUN_ID,
            fixture_run::CONVERSATION_ID
        ),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    let body = response.json();
    assert_enveloped(&body);
    let turns = body["conversation"]["turns"]
        .as_array()
        .expect("the transcript")
        .clone();
    let persona = body["attribution"]["persona"]
        .as_str()
        .expect("the dispatch's persona");
    assert_eq!(persona, "worker");

    // The prompt the simulated user gave, on the turn that answered it. Who was
    // asked is not what they were asked, and a persona name here is the bug that
    // made this view unable to answer the question it exists for.
    assert_eq!(turns[0]["user"], json!(fixture_run::FIRST_PROMPT));
    assert_eq!(turns[1]["user"], json!(fixture_run::SECOND_PROMPT));
    for turn in &turns {
        assert_ne!(turn["user"], json!(persona), "a persona name for a prompt");
    }

    // The prose it wrote back, which no envelope carries.
    assert_eq!(turns[0]["assistant"], json!(fixture_run::FIRST_REPLY));
    assert_eq!(turns[1]["assistant"], json!(fixture_run::SECOND_REPLY));

    // The call, and what it came back with. A `tool_call` carries no observation
    // and the `tool_result` beside it is where the observation is — that is the
    // producing library's own pairing, and the client pairs them by it.
    let tools = turns[0]["tools"].as_array().expect("the turn's tools");
    assert_eq!(tools.len(), 2, "{tools:?}");
    assert_eq!(tools[0]["kind"], json!("tool_call"));
    assert_eq!(tools[0]["name"], json!("Read"));
    assert_eq!(tools[0]["input"], json!({ "file_path": "src/api.rs" }));
    assert_eq!(tools[0]["output"], json!(null), "a call returns nothing");
    assert_eq!(tools[1]["kind"], json!("tool_result"));
    assert_eq!(tools[1]["name"], json!(null), "a result carries no name");
    assert_eq!(tools[1]["index"], json!(1));
    assert_eq!(tools[1]["output"], json!(fixture_run::TOOL_OBSERVATION));
    // And an absence where the trace exposed none, which is a different fact
    // from a call that returned an empty string.
    let second = turns[1]["tools"].as_array().expect("the turn's tools");
    assert_eq!(second[0]["name"], json!("Bash"));
    assert_eq!(second[1]["kind"], json!("tool_result"));
    assert_eq!(second[1]["output"], json!(null), "{second:?}");

    // What *that turn* spent, from the candidate that ran in its own agent
    // attribution — not the report's total over both sides, which is neither
    // turn's, and not the judge's, which is the other role's.
    assert_eq!(turns[0]["usage"]["costUsd"], json!(29.71));
    assert_eq!(turns[1]["usage"]["costUsd"], json!(1.51));
    assert_eq!(turns[0]["usage"]["inputTokens"], json!(376));
    assert_eq!(turns[0]["usage"]["cacheReadTokens"], json!(44_051));
    assert_eq!(turns[0]["usage"]["cacheWriteTokens"], json!(356));
    assert_eq!(turns[0]["usage"]["outputTokens"], json!(164));
    for turn in turns.iter().take(3) {
        assert_ne!(
            turn["usage"]["costUsd"],
            json!(53.79),
            "the run total repeated on a turn: {turn}"
        );
        assert_ne!(
            turn["usage"]["inputTokens"],
            json!(79_341),
            "the judge's tokens on an agent turn: {turn}"
        );
        assert_ne!(turn["usage"]["costUsd"], json!(9.75), "{turn}");
    }

    // What that turn took, from the same candidate. Not `4364` — the identity the
    // chain fell through before it, whose duration is how long finding that out
    // took — and not `2800`, which is the judge's.
    assert_eq!(turns[0]["durationMs"], json!(900));
    assert_eq!(turns[1]["durationMs"], json!(100));

    // The bounds the report observed for the *agent* side of turn 1. It holds a
    // `role: judge` row for turn 2 as well and none for the agent, so turn 2 is
    // served both bounds absent rather than the judge's clock.
    assert_eq!(turns[0]["startedAt"], json!("2026-08-07T12:00:03.000Z"));
    assert_eq!(turns[0]["finishedAt"], json!("2026-08-07T12:00:03.900Z"));
    assert_eq!(turns[1]["startedAt"], json!(null));
    assert_eq!(turns[1]["finishedAt"], json!(null));
    // Named exactly: the four instants the report recorded against the *judge*,
    // one pair per turn. None of them may appear on any turn served here.
    for judged in [
        "2026-08-07T12:00:03.910Z",
        "2026-08-07T12:00:03.980Z",
        "2026-08-07T12:00:04.800Z",
        "2026-08-07T12:00:04.900Z",
    ] {
        for turn in &turns {
            for bound in ["startedAt", "finishedAt"] {
                assert_ne!(
                    turn[bound],
                    json!(judged),
                    "a judge row's clock reached an agent turn: {turn}"
                );
            }
        }
    }

    // Three turns, because the report recorded three — and the record the
    // producer publishes beside the settlement is not a fourth. It numbers no
    // turn and carries the whole dispatch's total, so serving it beside them
    // would be a turn the report does not have: no prompt, no reply, and every
    // one of the dispatch's dollars billed to it.
    assert_eq!(turns.len(), 3, "{turns:?}");
    for turn in &turns {
        assert_ne!(
            turn["usage"]["costUsd"],
            json!(53.79),
            "the dispatch's own total served as a turn: {turn}"
        );
        assert_ne!(turn["user"], json!(""), "a turn nobody was asked: {turn}");
    }
}

/// A turn the producer never bracketed is still a turn of the transcript: the
/// settled member's report kept it, and the report is what a settled dispatch's
/// transcript is.
///
/// This is the dispatch that opened as an empty transcript. `oneagentgraph`
/// relays a `turn-started` for the turns it brackets and nothing at all for the
/// rest, and reading the report only where a relayed record already stood served
/// every unrelayed turn as nothing — no prose, no tools and no cost, on data
/// where the run had stored all three.
#[test]
fn a_turn_the_journal_never_opened_is_served_from_the_report_that_kept_it() {
    let serving = two_runs();
    let response = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{}",
            fixture_run::RUN_ID,
            fixture_run::CONVERSATION_ID
        ),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    let body = response.json();
    let turns = body["conversation"]["turns"]
        .as_array()
        .expect("the transcript")
        .clone();

    // As many turns as the report recorded prompts, and no more: the journal
    // opened two of them, the report holds all three, and the record the producer
    // publishes beside the settlement numbers no turn and is not one of them.
    assert_eq!(turns.len(), 3, "{turns:?}");

    // Third in the report and third in the transcript: a row the journal named no
    // record of takes its place by the producer's own turn number, so the two
    // turns before it are still the ones the journal opened.
    let unrelayed = &turns[2];
    assert_eq!(
        unrelayed["id"],
        json!(format!("{}.2", fixture_run::CONVERSATION_ID))
    );
    assert_eq!(unrelayed["user"], json!(fixture_run::THIRD_PROMPT));
    assert_eq!(unrelayed["assistant"], json!(fixture_run::THIRD_REPLY));

    // What it called, and what the call came back with — the observation the
    // journal never held, on a turn the journal never held either.
    let tools = unrelayed["tools"].as_array().expect("the turn's tools");
    assert_eq!(tools.len(), 2, "{tools:?}");
    assert_eq!(tools[0]["kind"], json!("tool_call"));
    assert_eq!(tools[0]["name"], json!("Read"));
    assert_eq!(tools[0]["output"], json!(null), "a call returns nothing");
    assert_eq!(tools[1]["kind"], json!("tool_result"));
    assert_eq!(
        tools[1]["output"],
        json!(fixture_run::UNRELAYED_OBSERVATION)
    );

    // What it cost and took, from the candidate that ran in its own attribution.
    // Five figures, because a dispatch the report credits with a measured cost
    // must serve that cost rather than an absence.
    assert_eq!(
        unrelayed["usage"]["costUsd"],
        json!(fixture_run::UNRELAYED_COST)
    );
    assert_eq!(unrelayed["usage"]["inputTokens"], json!(376));
    assert_eq!(unrelayed["usage"]["outputTokens"], json!(164));
    assert_eq!(unrelayed["usage"]["cacheReadTokens"], json!(44_051));
    assert_eq!(unrelayed["usage"]["cacheWriteTokens"], json!(356));
    assert_eq!(unrelayed["durationMs"], json!(fixture_run::UNRELAYED_MS));
    // The identity and the status oneharness gave that invocation, which is the
    // only account of either any run holds for this turn.
    assert_eq!(unrelayed["model"], json!(fixture_run::UNRELAYED_MODEL));
    assert_eq!(unrelayed["status"], json!("ok"));
    // The report observed no agent-side bounds for it, so the instant it is
    // stamped by is the settlement that stored the report — and the bounds
    // themselves stay absent rather than borrowing another turn's.
    assert_eq!(
        unrelayed["timestamp"],
        json!(fixture_run::WORKER_SETTLED_AT)
    );
    assert_eq!(unrelayed["startedAt"], json!(null));
    assert_eq!(unrelayed["finishedAt"], json!(null));

    // The count beside the node is the same reading: a node that reads `2 turns`
    // above a transcript of three is the disagreement one fold exists to prevent.
    let detail = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::RUN_ID),
    )
    .json();
    let node = detail["run"]["nodes"]
        .as_array()
        .expect("the run's nodes")
        .iter()
        .find(|node| node["node"] == json!(fixture_run::NODE_ID))
        .expect("the dispatched node")
        .clone();
    assert_eq!(node["turns"], json!(turns.len()));

    // And the timeline addresses the rows the transcript serves, and only those.
    let timeline = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=node&node={}",
            fixture_run::RUN_ID,
            fixture_run::NODE_ID
        ),
    )
    .json();
    let opened = relayed(&timeline, "turn-started");
    let named: Vec<&Value> = opened.iter().map(|event| &event["id"]).collect();
    for turn in 0..2 {
        assert!(
            named.contains(&&json!(format!("{}.{turn}", fixture_run::CONVERSATION_ID))),
            "{named:?}"
        );
    }
    // And nothing plotted addresses a row no record produced: the turn the report
    // alone holds was relayed by nothing, and the record the producer published
    // beside the settlement is not a row to address either.
    assert!(
        !named.contains(&&json!(format!("{}.2", fixture_run::CONVERSATION_ID))),
        "{named:?}"
    );
    for event in relayed(&timeline, "turn-completed") {
        assert!(
            !event["id"]
                .as_str()
                .expect("the event's id")
                .starts_with(fixture_run::CONVERSATION_ID),
            "the dispatch's close addressed as a turn: {event}"
        );
    }
}

/// A settled dispatch serves the judge that supervised it as a conversation of
/// its own, named for the dispatch it ruled on.
#[test]
fn a_settled_dispatch_serves_the_judge_that_supervised_it_as_its_own_conversation() {
    let serving = two_runs();
    let response = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{}",
            fixture_run::RUN_ID,
            fixture_run::REVIEW_JUDGE_CONVERSATION_ID
        ),
    );
    assert_eq!(response.status, 200, "{}", response.body);
    let body = response.json();
    assert_enveloped(&body);

    // The dispatch it supervised, at the node it supervised it under — and
    // served under that dispatch's own member word, whatever it is: the
    // review graph happens to have named the member it runs as the judge
    // transport `judge`, and that is the run's word rather than this crate's.
    // The transport is what tells the two sides of one member apart.
    let attribution = &body["attribution"];
    let supervised = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{}",
            fixture_run::RUN_ID,
            fixture_run::REVIEW_CONVERSATION_ID
        ),
    )
    .json();
    assert_eq!(supervised["attribution"]["transportRole"], json!("judge"));
    assert_eq!(
        attribution["agentRole"], supervised["attribution"]["agentRole"],
        "{attribution}"
    );
    assert_eq!(attribution["agentRole"], json!("judge"));
    assert_eq!(attribution["transportRole"], json!("judge"));
    assert_eq!(
        attribution["parentConversationId"],
        json!(fixture_run::REVIEW_CONVERSATION_ID)
    );
    assert_eq!(attribution["nodeId"], json!(fixture_run::REVIEW_NODE_ID));
    assert_eq!(attribution["runId"], json!(fixture_run::RUN_ID));

    let turns = body["conversation"]["turns"]
        .as_array()
        .expect("the judge's turns")
        .clone();
    assert_eq!(
        turns.len(),
        3,
        "two judge turns and the conclusion: {turns:?}"
    );

    // Turn by turn: the bounds the report observed, the elapsed time and model of
    // the candidate that ran it, and what that invocation alone consumed.
    for (index, (started, finished)) in fixture_run::JUDGE_BOUNDS.into_iter().enumerate() {
        assert_eq!(turns[index]["startedAt"], json!(started));
        assert_eq!(turns[index]["finishedAt"], json!(finished));
    }
    assert_eq!(turns[0]["durationMs"], json!(500));
    assert_eq!(turns[1]["durationMs"], json!(400));
    for turn in turns.iter().take(2) {
        assert_eq!(turn["model"], json!(fixture_run::JUDGE_MODEL), "{turn}");
        assert_eq!(turn["harness"], json!("codex:judge"), "{turn}");
        assert_eq!(turn["usage"]["inputTokens"], json!(51_204), "{turn}");
        assert_eq!(turn["usage"]["outputTokens"], json!(311), "{turn}");
        assert_eq!(turn["usage"]["cacheReadTokens"], json!(20_480), "{turn}");
        // A figure the provider never reported is an explicit absence, never a
        // zero: this provider reports no cache write and no cost, and a `0` for
        // either would read as a measurement somebody took.
        for absent in ["cacheWriteTokens", "costUsd"] {
            assert_eq!(turn["usage"][absent], json!(null), "{turn}");
            assert_ne!(turn["usage"][absent], json!(0), "{turn}");
        }
        // And nothing the report keys to the *agent* reaches a judge turn — the
        // chain of identities it carries is the judge side's own.
        assert_ne!(turn["durationMs"], json!(2_800), "{turn}");
        assert_ne!(turn["usage"]["costUsd"], json!(0.11), "{turn}");
        assert_ne!(turn["usage"]["inputTokens"], json!(400), "{turn}");
        assert_eq!(
            turn["unknown"]["attribution"]["role"],
            json!("judge"),
            "{turn}"
        );
        assert_eq!(
            turn["unknown"]["attribution"]["ran"],
            json!("codex:judge"),
            "{turn}"
        );
    }

    // This run names no history record for either judge call, so each is served
    // bounded, saying so, and never with words that were not the judge's.
    // (`judge_conversation.rs` serves judge turns from their history records.)
    for turn in turns.iter().take(2) {
        assert!(
            turn["assistant"]
                .as_str()
                .is_some_and(|note| note.starts_with("transcript unavailable:")),
            "{turn}"
        );
        assert_eq!(turn["judge"]["kind"], json!("supervisor"), "{turn}");
        assert_eq!(turn["user"], json!(""), "{turn}");
        assert_eq!(turn["tools"], json!([]), "{turn}");
        for prose in [fixture_run::REVIEW_PROMPT, fixture_run::REVIEW_REPLY] {
            assert_ne!(turn["user"], json!(prose), "{turn}");
            assert_ne!(turn["assistant"], json!(prose), "{turn}");
        }
    }

    // The conclusion, which the report keys to the dispatch rather than a turn.
    let closing = &turns[2];
    assert_eq!(closing["judge"]["kind"], json!("conclusion"));
    let text = closing["assistant"]
        .as_str()
        .expect("the conclusion's text");
    assert!(text.starts_with(fixture_run::JUDGE_ASSESSMENT), "{text}");
    for (criterion, reason) in fixture_run::JUDGE_CRITERIA {
        assert!(
            text.contains(&format!("- {criterion} — **met**: {reason}")),
            "{text}"
        );
    }
    assert!(
        text.contains("**Completion reason:** the change is approved"),
        "{text}"
    );
    let verdicts = closing["unknown"]["verdicts"]
        .as_array()
        .expect("the judge's verdicts");
    assert_eq!(verdicts.len(), 3, "{verdicts:?}");
    for (index, (criterion, reason)) in fixture_run::JUDGE_CRITERIA.into_iter().enumerate() {
        assert_eq!(verdicts[index]["criterion"], json!(criterion));
        assert_eq!(verdicts[index]["kind"], json!("boolean"));
        assert_eq!(verdicts[index]["value"], json!(true));
        assert_eq!(verdicts[index]["reason"], json!(reason));
    }
    let (criterion, score, reason) = fixture_run::JUDGE_SCORED;
    assert_eq!(verdicts[2]["criterion"], json!(criterion));
    assert_eq!(verdicts[2]["kind"], json!("numeric"));
    assert_eq!(verdicts[2]["value"], json!(score));
    assert_eq!(verdicts[2]["reason"], json!(reason));
    assert_eq!(
        closing["unknown"]["completionReason"],
        json!("the change is approved")
    );
    assert_eq!(closing["unknown"]["stoppedEarly"], json!(false));
    // No invocation is recorded for it, so it claims no clock and no spend.
    assert_eq!(closing["startedAt"], json!(null));
    assert_eq!(closing["finishedAt"], json!(null));
    assert_eq!(closing["durationMs"], json!(null));
    assert_eq!(closing["usage"], json!({}));
}

/// A turn carries the chain of identities its invocation was attributed to, in
/// the report's own words: the harness that refused to run it under a model
/// other than the one asked for, why the chain fell through it, and the one
/// that ran.
///
/// The fixture's first turn is exactly the refusal the linked `oneharness`
/// answers — the harness reported it would serve a different model than the
/// requested one, and the turn was refused before a token was spent rather
/// than silently spent on the other model. Both halves of that record are
/// served as the report holds them: the `model_mismatch` kind on the candidate
/// and the `model-mismatch` reason on the fall-through, beside the model that
/// was asked for and the one the harness named instead. A reading that served
/// only the candidate that ran would show a turn that ran on `claude-code` and
/// nothing of the model it was refused under.
#[test]
fn a_turn_serves_the_chain_its_invocation_fell_through_and_the_model_it_was_refused() {
    let serving = two_runs();
    let turns = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{}",
            fixture_run::RUN_ID,
            fixture_run::CONVERSATION_ID
        ),
    )
    .json()["conversation"]["turns"]
        .as_array()
        .expect("the transcript")
        .clone();

    let chain = &turns[0]["unknown"]["attribution"];
    assert_eq!(chain["role"], json!("agent"), "{chain}");
    assert_eq!(chain["turn_index"], json!(1), "{chain}");
    assert_eq!(chain["ran"], json!("claude-code:default"), "{chain}");
    assert_eq!(
        chain["fell_through"],
        json!([{
            "harness": "codex",
            "reason": oneharness_core::domain::fallback::FallThroughReason::ModelMismatch,
        }]),
        "the reason the chain fell through, in the linked contract's own word: {chain}"
    );
    assert_eq!(chain["fell_through"][0]["reason"], json!("model-mismatch"));
    let refused = &chain["candidates"][0];
    assert_eq!(refused["harness"], json!("codex"));
    assert_eq!(refused["ran"], json!(false));
    assert_eq!(
        refused["failure_kind"],
        json!(oneharness_core::domain::signals::FailureKind::ModelMismatch),
        "{refused}"
    );
    assert_eq!(
        refused["failure_kind"],
        json!("model_mismatch"),
        "{refused}"
    );
    assert_eq!(refused["model"], json!(fixture_run::REQUESTED_MODEL));
    assert!(
        refused["error"]
            .as_str()
            .is_some_and(|error| error.contains(fixture_run::OBSERVED_MODEL)),
        "the model the harness said it would run under instead: {refused}"
    );
    assert_eq!(chain["candidates"][1]["ran"], json!(true));
    // The turn's own identity and clock are still the candidate that ran, and
    // it was refused nothing.
    assert_eq!(turns[0]["durationMs"], json!(900));
    assert_eq!(turns[0]["failureKind"], json!(null));

    // A turn whose chain fell through nothing carries no fall-through at all —
    // the report omits an empty one, and so does this — while its attribution
    // is still served.
    let direct = &turns[1]["unknown"]["attribution"];
    assert_eq!(direct["ran"], json!("claude-code:default"), "{direct}");
    assert!(direct.get("fell_through").is_none(), "{direct}");
}

/// The classified reason oneharness gave for the invocation that **ran** a
/// turn is served as that turn's `failureKind`, as it always was for the
/// judge's turns.
///
/// A candidate can run and still be classified: the one kind that appears on
/// a `status: ok` run is a harness that only deferred a builtin tool call and
/// did no useful work. Served `null` on every agent turn, a reader had the
/// judge's account of such a failure and never the worker's.
#[test]
fn a_turn_whose_invocation_was_classified_serves_the_kind_oneharness_gave_it() {
    use oneharness_core::domain::signals::FailureKind;
    const STREAM: &str = "node-scope-1786925518777-3163334";
    const SESSION: &str = "node-scope-1786925518777-3163334.worker";

    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        // The one turn, as the producer opened it, so the session is one the
        // run lists; what the report says about it is the whole of the reading.
        fixture_run::append_relayed(
            &dir,
            "agentgraph",
            "turn-started",
            json!({
                "run_id": fixture_run::RUN_ID,
                "node": fixture_run::SHIP_NODE_ID,
                "member": "worker",
                "persona": "pr-author",
                "session": SESSION,
            }),
            json!({
                "turn": 1,
                "role": "assistant",
                "instruction": "Land the wire contract.",
                "started_at": "2026-08-07T12:01:00.000Z",
            }),
        );
        fixture_run::settle_member(
            &dir,
            &fixture_run::SettledMember {
                stream: STREAM,
                node: fixture_run::SHIP_NODE_ID,
                member: "worker",
                at: "2026-08-07T12:01:01.000Z",
                artifact: "report-node-scope-1786925518777-3163334",
                report: &classified_report(FailureKind::ToolDeferred),
            },
            fixture_run::Produced::Report,
        );
    });
    let turns = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{SESSION}",
            fixture_run::RUN_ID
        ),
    )
    .json();
    let turns = turns["conversation"]["turns"]
        .as_array()
        .unwrap_or_else(|| panic!("the transcript: {turns}"))
        .clone();
    assert_eq!(turns.len(), 1, "{turns:?}");
    assert_eq!(
        turns[0]["failureKind"],
        json!(FailureKind::ToolDeferred.as_str()),
        "{}",
        turns[0]
    );
    assert_eq!(turns[0]["harness"], json!("claude-code:default"));
    assert_eq!(turns[0]["durationMs"], json!(4_200));
    assert_eq!(
        turns[0]["unknown"]["attribution"]["candidates"][0]["failure_kind"],
        json!("tool_deferred"),
        "{}",
        turns[0]
    );
}

/// A report whose one turn ran on a candidate oneharness classified `kind`,
/// on a `status: ok` run — the shape a deferred tool call leaves.
fn classified_report(kind: oneharness_core::domain::signals::FailureKind) -> String {
    use onejudge::{
        CandidateAttempt, HarnessAttribution, Message, PartyTelemetry, Report, Telemetry,
        TelemetryRole, Transcript, Usage,
    };

    let report = Report {
        domain: None,
        sealed_report: None,
        schema_version: onejudge::SCHEMA_VERSION,
        transcript: Transcript {
            messages: vec![
                Message::user("Land the wire contract."),
                Message::assistant("I would run the gate, but the tool call was deferred."),
            ],
        },
        verdicts: Vec::new(),
        assessment: None,
        completion_reason: None,
        settled_reason: Some("the harness deferred the tool call".into()),
        judge_decisions: Vec::new(),
        required_skills: Vec::new(),
        usage: None,
        telemetry: Some(Telemetry {
            wall_ms: 9_000,
            agent: PartyTelemetry::default(),
            judge: PartyTelemetry::default(),
            orchestration_ms: 10,
            sessions: Vec::new(),
            attribution: vec![HarnessAttribution {
                role: TelemetryRole::Agent,
                turn_index: 1,
                ran: Some("claude-code:default".into()),
                fell_through: Vec::new(),
                candidates: vec![CandidateAttempt {
                    harness: "claude-code".into(),
                    harness_id: "claude-code:default".into(),
                    variant: None,
                    model: None,
                    status: "ok".into(),
                    available: true,
                    ran: true,
                    failure_kind: Some(kind.as_str().to_owned()),
                    failure_kind_source: Some("json:result".into()),
                    exit_code: Some(0),
                    duration_ms: Some(4_200),
                    error: None,
                    session_id: None,
                    history_id: None,
                    usage: Some(Usage {
                        input_tokens: Some(11),
                        output_tokens: Some(22),
                        cache_read_tokens: None,
                        cache_write_tokens: None,
                        cost_usd: Some(2.5),
                    }),
                }],
                history_file: None,
                judge: None,
                posture: None,
            }],
        }),
        processes: Vec::new(),
        control: None,
        control_unavailable: None,
        supervisor_control: None,
        supervisor_control_unavailable: None,
        stopped_early: false,
    };
    format!(
        "{}\n",
        serde_json::to_string(&report).expect("the report serializes")
    )
}

/// A dispatch's own transcript is left as the earlier steps made it, and carries
/// nothing the report recorded against the judge.
#[test]
fn a_dispatchs_own_transcript_gains_no_judge_figure_beside_it() {
    let serving = two_runs();
    let transcript = |id: &str| {
        http::get(
            serving.address,
            &format!("/api/v2/runs/{}/conversations/{id}", fixture_run::RUN_ID),
        )
        .json()
    };

    let body = transcript(fixture_run::CONVERSATION_ID);
    assert_eq!(
        body["attribution"]["agentRole"],
        json!("worker"),
        "the dispatch is still read as the worker's"
    );
    assert_eq!(
        body["attribution"]["parentConversationId"],
        json!(null),
        "a dispatch supervises nothing"
    );
    let turns = body["conversation"]["turns"]
        .as_array()
        .expect("the transcript")
        .clone();
    assert_eq!(turns.len(), 3, "{turns:?}");
    // The prompts, the replies, and each turn's own agent-side measurements.
    assert_eq!(turns[0]["user"], json!(fixture_run::FIRST_PROMPT));
    assert_eq!(turns[0]["assistant"], json!(fixture_run::FIRST_REPLY));
    assert_eq!(turns[0]["durationMs"], json!(900));
    // And none of the figures its report attributes to the judge instead — nor
    // the judge's chain of identities, which is the one other thing the report
    // keys to a turn: what rides on an agent turn's `unknown` is the agent's own
    // attribution and nothing else.
    for turn in &turns {
        assert_ne!(turn["durationMs"], json!(70), "{turn}");
        assert_ne!(turn["durationMs"], json!(60), "{turn}");
        assert_ne!(turn["usage"]["inputTokens"], json!(79_341), "{turn}");
        assert_ne!(turn["usage"]["costUsd"], json!(9.75), "{turn}");
        let unknown = turn["unknown"].as_object().expect("a map");
        assert!(unknown.keys().all(|key| key == "attribution"), "{turn}");
        assert_eq!(
            turn["unknown"]["attribution"]["role"],
            json!("agent"),
            "{turn}"
        );
    }
    // That report names no judge session row and still attributes the judge's
    // calls — as this host's onejudge writes for a judge that kept no native
    // session — so the judge's conversation beside it is one turn per attributed
    // call, read off that attribution, and its figures stay on the judge's turns.
    let asked = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{}.judge",
            fixture_run::RUN_ID,
            fixture_run::CONVERSATION_ID
        ),
    );
    assert_eq!(asked.status, 200, "{}", asked.body);
    let judged = asked.json()["conversation"]["turns"]
        .as_array()
        .expect("the judge's turns")
        .clone();
    let attributed: Vec<&Value> = judged
        .iter()
        .filter(|turn| turn["judge"]["kind"] != json!("conclusion"))
        .collect();
    assert!(!attributed.is_empty(), "{judged:?}");
    for turn in &attributed {
        assert_eq!(
            turn["unknown"]["attribution"]["role"],
            json!("judge"),
            "{turn}"
        );
    }

    // The other dispatch, whose report *does* hold the judge's rows: its own turn
    // has no `role: agent` row, and must be served bounds-absent rather than
    // handed the judge's clock beside it.
    let reviewed = transcript(fixture_run::REVIEW_CONVERSATION_ID);
    let turns = reviewed["conversation"]["turns"]
        .as_array()
        .expect("the transcript")
        .clone();
    assert_eq!(turns[0]["user"], json!(fixture_run::REVIEW_PROMPT));
    assert_eq!(turns[0]["assistant"], json!(fixture_run::REVIEW_REPLY));
    assert_eq!(turns[0]["durationMs"], json!(2_800));
    for turn in &turns {
        for (started, finished) in fixture_run::JUDGE_BOUNDS {
            for bound in ["startedAt", "finishedAt"] {
                assert_ne!(turn[bound], json!(started), "{turn}");
                assert_ne!(turn[bound], json!(finished), "{turn}");
            }
        }
        assert_eq!(turn["startedAt"], json!(null), "{turn}");
        assert_eq!(turn["finishedAt"], json!(null), "{turn}");
        assert_ne!(turn["usage"]["inputTokens"], json!(51_204), "{turn}");
        // The member's own chain, and not the judge's: the transport is the
        // judge's, and the attribution it carries is still the agent side's.
        let unknown = turn["unknown"].as_object().expect("a map");
        assert!(unknown.keys().all(|key| key == "attribution"), "{turn}");
        assert_eq!(
            turn["unknown"]["attribution"]["role"],
            json!("agent"),
            "{turn}"
        );
    }
}

/// The judge's turns are reachable from the node's own timeline, through a lane
/// that sits with the dispatch it supervised.
#[test]
fn the_judges_lane_sits_with_the_dispatch_it_supervised_on_the_nodes_timeline() {
    let serving = two_runs();
    let spans = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=node&node={}",
            fixture_run::RUN_ID,
            fixture_run::REVIEW_NODE_ID
        ),
    )
    .json()["spans"]
        .as_array()
        .expect("spans")
        .clone();

    let supervised = format!("dispatch.{}", fixture_run::REVIEW_CONVERSATION_ID);
    let judge = format!("dispatch.{}", fixture_run::REVIEW_JUDGE_CONVERSATION_ID);
    let at = |id: &str| {
        spans
            .iter()
            .position(|span| span["id"] == json!(id))
            .unwrap_or_else(|| panic!("no span `{id}` among {spans:?}"))
    };
    // Straight after the dispatch in the same scope: that adjacency is what a
    // client gathers the two into one dispatch by.
    assert_eq!(at(&judge), at(&supervised) + 1, "{spans:?}");
    let lane = &spans[at(&judge)];
    let dispatch = &spans[at(&supervised)];
    // In the lane of the member it supervised, told from it by the transport.
    assert_eq!(lane["agent_role"], dispatch["agent_role"], "{lane}");
    assert_eq!(lane["transport_role"], json!("judge"));
    assert_eq!(lane["kind"], dispatch["kind"]);
    assert_eq!(lane["parent_id"], dispatch["parent_id"]);
    assert_eq!(lane["node_id"], json!(fixture_run::REVIEW_NODE_ID));
    assert_eq!(lane["dispatch_id"], dispatch["dispatch_id"]);
    // And it opens the judge's own conversation rather than the dispatch's.
    assert_eq!(
        lane["reference"],
        json!({
            "kind": "conversation",
            "value": fixture_run::REVIEW_JUDGE_CONVERSATION_ID,
        })
    );
    // Drawn over what the report observed, not over the node's window.
    assert_eq!(lane["started_at"], json!(fixture_run::JUDGE_BOUNDS[0].0));
    assert_eq!(lane["ended_at"], json!(fixture_run::JUDGE_BOUNDS[1].1));
    assert_eq!(lane["events"], json!([]), "the judge relays none");

    // The lane is what makes the conversation reachable.
    let opened = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{}",
            fixture_run::RUN_ID,
            lane["reference"]["value"].as_str().expect("a conversation")
        ),
    );
    assert_eq!(opened.status, 200, "{}", opened.body);
}

/// A member that has not settled serves no judge lane and no judge conversation,
/// rather than an empty one.
#[test]
fn a_member_that_has_not_settled_serves_no_judge_lane_and_no_judge_conversation() {
    let serving = live_run();
    let asked = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{}.judge",
            fixture_run::RUN_ID,
            fixture_run::LIVE_CONVERSATION_ID
        ),
    );
    assert_eq!(asked.status, 404, "{}", asked.body);
    assert_eq!(
        asked.json()["error"]["code"],
        json!("conversation_not_found")
    );

    let spans = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=node&node={}",
            fixture_run::RUN_ID,
            fixture_run::REDIRECTED_NODE_ID
        ),
    )
    .json()["spans"]
        .as_array()
        .expect("spans")
        .clone();
    assert!(
        spans.iter().any(
            |span| span["reference"]["value"] == json!(fixture_run::REDIRECTED_CONVERSATION_ID)
        ),
        "the dispatch itself is still drawn: {spans:?}"
    );
    assert!(
        !spans.iter().any(|span| {
            span["transport_role"] == json!("judge")
                || span["reference"]["value"]
                    .as_str()
                    .is_some_and(|value| value.ends_with(".judge"))
        }),
        "a running dispatch has no judge lane to draw: {spans:?}"
    );
}

/// A judge lane the run never closed is served with an absent end, and the
/// conclusion beside it is served whole however long it is.
#[test]
fn a_judge_lane_the_run_never_closed_is_served_open_and_its_conclusion_whole() {
    const STREAM: &str = "node-scope-1786925519777-3163777";
    const SESSION: &str = "node-scope-1786925519777-3163777.worker";

    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        fixture_run::append_relayed(
            &dir,
            "agentgraph",
            "turn-started",
            json!({
                "run_id": fixture_run::RUN_ID,
                "node": fixture_run::SHIP_NODE_ID,
                // A lifecycle node's step, which its judge has to be addressable
                // by and not by the node alone.
                "step": "build",
                "member": "worker",
                "persona": "pr-author",
                "session": SESSION,
            }),
            json!({ "turn": 1 }),
        );
        fixture_run::settle_member(
            &dir,
            &fixture_run::SettledMember {
                stream: STREAM,
                node: fixture_run::SHIP_NODE_ID,
                member: "worker",
                at: "2026-08-07T12:01:09.000Z",
                artifact: "report-node-scope-1786925519777-3163777",
                report: &unclosed_judge_report(),
            },
            fixture_run::Produced::Report,
        );
    });

    let spans = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=node&node={}",
            fixture_run::RUN_ID,
            fixture_run::SHIP_NODE_ID
        ),
    )
    .json()["spans"]
        .as_array()
        .expect("spans")
        .clone();
    let at = |id: String| {
        spans
            .iter()
            .position(|span| span["id"] == json!(id))
            .unwrap_or_else(|| panic!("no span `{id}` among {spans:?}"))
    };
    // The pairing a client gathers: a judge sibling straight after the *worker*
    // dispatch it supervised, in the same scope.
    let worker = at(format!("dispatch.{SESSION}"));
    let supervising = at(format!("dispatch.{SESSION}.judge"));
    assert_eq!(supervising, worker + 1, "{spans:?}");
    assert_eq!(spans[worker]["agent_role"], json!("worker"));
    let lane = spans[supervising].clone();
    // A run of this host's shape: the worker's judge is in the worker's lane,
    // under the member word the node graph declared, and is the judge side of
    // it by its transport alone.
    assert_eq!(lane["agent_role"], json!("worker"), "{lane}");
    assert_eq!(lane["transport_role"], json!("judge"));
    assert_eq!(lane["dispatch_id"], spans[worker]["dispatch_id"]);
    assert_eq!(lane["started_at"], json!("2026-08-07T12:01:00.000Z"));
    assert_eq!(lane["step_id"], json!("build"), "the step it supervised");
    // The run observed no end for the judge's second turn, so the lane is open —
    // never given an invented end, and never closed at the turn before it.
    assert_eq!(lane["ended_at"], json!(null), "{lane}");

    let supervised = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{SESSION}.judge",
            fixture_run::RUN_ID
        ),
    )
    .json();
    assert_eq!(supervised["attribution"]["agentRole"], json!("worker"));
    assert_eq!(supervised["attribution"]["transportRole"], json!("judge"));
    assert_eq!(
        supervised["attribution"]["stepId"],
        json!("build"),
        "a lifecycle node's judge is addressable by the step it ran under"
    );
    let turns = supervised["conversation"]["turns"]
        .as_array()
        .expect("the judge's turns")
        .clone();
    assert_eq!(turns.len(), 3, "{turns:?}");
    assert_eq!(turns[0]["durationMs"], json!(2_000));
    assert_eq!(turns[0]["model"], json!("gpt-5-codex"));
    // No cost, because codex reports none: an absence, never a zero.
    assert_eq!(turns[0]["usage"]["costUsd"], json!(null));
    assert_ne!(turns[0]["usage"]["costUsd"], json!(0));
    assert_eq!(turns[1]["startedAt"], json!("2026-08-07T12:01:05.000Z"));
    assert_eq!(turns[1]["finishedAt"], json!(null), "never observed");
    // And the turn the report attributes no invocation to keeps the bounds it
    // does hold and claims none of the figures it does not.
    assert_eq!(turns[1]["durationMs"], json!(null));
    assert_eq!(turns[1]["model"], json!(null));
    assert_eq!(turns[1]["harness"], json!(""));
    assert_eq!(turns[1]["status"], json!("unknown"));
    assert_eq!(turns[1]["usage"], json!({}));

    // And the conclusion is served whole rather than bounded as an artifact is.
    let closing = &turns[2];
    let assessment = closing["assistant"].as_str().expect("the assessment");
    assert!(
        assessment.len() > VERBOSE_ASSESSMENT_BYTES,
        "cut short at {} bytes",
        assessment.len()
    );
    // Whole, and then the verdicts the conclusion lists after it (schema 31).
    assert!(
        assessment.contains("and that is the whole of it.\n\n**Verdicts**"),
        "{closing}"
    );
    assert_eq!(
        closing["unknown"]["verdicts"]
            .as_array()
            .map(Vec::len)
            .expect("the verdicts"),
        VERBOSE_CRITERIA
    );
    assert_eq!(closing["unknown"]["stoppedEarly"], json!(true));
}

/// How many criteria the verbose report rules on, and how long an assessment it
/// closes with: past the 64 KiB this API bounds an *artifact's* bytes by.
const VERBOSE_CRITERIA: usize = 40;
const VERBOSE_ASSESSMENT_BYTES: usize = 64 * 1024;

/// A report whose judge ran twice, whose second turn was never observed to
/// finish, and whose conclusion is longer than one screen, in onejudge's own
/// types.
fn unclosed_judge_report() -> String {
    use onejudge::{
        CandidateAttempt, HarnessAttribution, JudgeKind, JudgeValue, JudgeVerdict, Message,
        NamedVerdict, PartyTelemetry, Report, SessionLink, Telemetry, TelemetryRole, Transcript,
        Usage,
    };

    let usage = Usage {
        input_tokens: Some(64),
        output_tokens: Some(12),
        cache_read_tokens: None,
        cache_write_tokens: None,
        // A provider that reports no cost, which must not read as a zero.
        cost_usd: None,
    };
    let candidate = |ms| CandidateAttempt {
        harness: "codex".into(),
        harness_id: "codex:default".into(),
        variant: None,
        model: Some("gpt-5-codex".into()),
        status: "ok".into(),
        available: true,
        ran: true,
        failure_kind: None,
        failure_kind_source: None,
        exit_code: Some(0),
        duration_ms: Some(ms),
        error: None,
        session_id: None,
        history_id: None,
        usage: Some(usage.clone()),
    };
    let attributed = |turn_index, ms| HarnessAttribution {
        role: TelemetryRole::Judge,
        turn_index,
        ran: Some("codex:default".into()),
        fell_through: Vec::new(),
        candidates: vec![candidate(ms)],
        history_file: None,
        judge: None,
        posture: None,
    };
    let mut assessment = String::new();
    while assessment.len() <= VERBOSE_ASSESSMENT_BYTES {
        assessment.push_str(
            "The dispatch was read against every criterion it was given, and the \
             reading is recorded here in full rather than summarised. ",
        );
    }
    assessment.push_str("and that is the whole of it.");

    let report = Report {
        domain: None,
        sealed_report: None,
        schema_version: onejudge::SCHEMA_VERSION,
        transcript: Transcript {
            messages: vec![
                Message::user("Land the wire contract."),
                Message::assistant("The route table is landed."),
            ],
        },
        verdicts: (0..VERBOSE_CRITERIA)
            .map(|index| {
                NamedVerdict::new(
                    format!("the route table answers request {index}"),
                    JudgeKind::Boolean,
                    JudgeVerdict {
                        value: JudgeValue::Bool(index % 2 == 0),
                        reason: format!("request {index} was read end to end"),
                        usage: None,
                    },
                )
            })
            .collect(),
        assessment: Some(assessment),
        completion_reason: None,
        settled_reason: Some("a streaming sink asked to stop".into()),
        judge_decisions: Vec::new(),
        required_skills: Vec::new(),
        usage: Some(usage.clone()),
        telemetry: Some(Telemetry {
            wall_ms: 12_000,
            agent: PartyTelemetry::default(),
            judge: PartyTelemetry {
                usage: Some(usage.clone()),
                ..PartyTelemetry::default()
            },
            orchestration_ms: 40,
            sessions: vec![
                SessionLink {
                    session_id: "01a02f4c-685b-75e2-8281-e8937fd20d47".into(),
                    role: TelemetryRole::Judge,
                    turn_index: 1,
                    started_at: "2026-08-07T12:01:00.000Z".into(),
                    finished_at: Some("2026-08-07T12:01:02.000Z".into()),
                    history_id: None,
                    judge: None,
                },
                // The end nobody observed, which leaves the lane open.
                SessionLink {
                    session_id: "01a02f4f-6168-72d1-b946-2251794e2fce".into(),
                    role: TelemetryRole::Judge,
                    turn_index: 2,
                    started_at: "2026-08-07T12:01:05.000Z".into(),
                    finished_at: None,
                    history_id: None,
                    judge: None,
                },
            ],
            // One attribution for two links: the second invocation reported a
            // session and a start, and no candidate is attributed to it.
            attribution: vec![attributed(1, 2_000)],
        }),
        processes: Vec::new(),
        control: None,
        control_unavailable: None,
        supervisor_control: None,
        supervisor_control_unavailable: None,
        stopped_early: true,
    };
    format!(
        "{}\n",
        serde_json::to_string(&report).expect("the report serializes")
    )
}

/// A stored report whose session bounds are not timestamps is refused where it is
/// read, rather than served as a turn's clock.
///
/// A `SessionLink` spells both of its bounds as a plain string, so a report can
/// deserialize and version cleanly and still say a turn started at
/// `in the second turn`. Those two values are served as a judge turn's
/// `startedAt` and `finishedAt` and folded into the interval its lane is drawn
/// over — so one this crate cannot order is a duration no client can compute and
/// an ordering it renders wrong, which is worse than the absence the wire already
/// has a spelling for.
///
/// Both bounds, because two different readings reach them: the interval parses
/// what it folds, and the turn serves what it was given. The run still holds each
/// copy — the artifact route serves its bytes — so this is a refusal at the read
/// and not a file that is not there.
#[test]
fn a_report_whose_session_bounds_are_not_timestamps_is_refused() {
    const OPENED: &str = "node-scope-1786925519888-3163881";
    const CLOSED: &str = "node-scope-1786925519888-3163882";
    // The report the readable judge journey uses, restamped one value at a time:
    // what this asserts is the bound and not a shape this crate dislikes.
    let restamped = |mutate: fn(&mut Value)| {
        let mut document: Value =
            serde_json::from_str(&unclosed_judge_report()).expect("the report parses");
        mutate(&mut document);
        format!("{document}\n")
    };
    // A start that is not an instant, on a row beside one that is: the lane still
    // opens, and the turn would carry the word.
    let unstamped_start = restamped(|document| {
        document["telemetry"]["sessions"][1]["started_at"] = json!("in the second turn");
    });
    // And an end that is not an instant, which the interval already declines to
    // fold and the turn would serve anyway.
    let unstamped_end = restamped(|document| {
        document["telemetry"]["sessions"][0]["finished_at"] = json!("a couple of seconds later");
    });

    let reports = [(OPENED, unstamped_start), (CLOSED, unstamped_end)];
    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        for &(stream, ref report) in &reports {
            fixture_run::append_relayed(
                &dir,
                "agentgraph",
                "turn-started",
                json!({
                    "run_id": fixture_run::RUN_ID,
                    "node": fixture_run::SHIP_NODE_ID,
                    "member": "worker",
                    "persona": "pr-author",
                    "session": format!("{stream}.worker"),
                }),
                json!({ "turn": 1 }),
            );
            fixture_run::settle_member(
                &dir,
                &fixture_run::SettledMember {
                    stream,
                    node: fixture_run::SHIP_NODE_ID,
                    member: "worker",
                    at: "2026-08-07T12:01:10.000Z",
                    artifact: &format!("report-{stream}"),
                    report: report.as_str(),
                },
                fixture_run::Produced::Report,
            );
        }
    });

    for &(stream, ref report) in &reports {
        let session = format!("{stream}.worker");
        // The run holds the copy: this is a report that was refused, not one that
        // is missing.
        let stored = http::get(
            serving.address,
            &format!(
                "/api/v2/runs/{}/artifacts/report-{stream}",
                fixture_run::RUN_ID
            ),
        );
        assert_eq!(stored.status, 200, "{}", stored.body);
        let bytes = stored.json()["content"]
            .as_str()
            .expect("the tail")
            .to_owned();
        assert!(report.ends_with(&bytes), "{bytes}");

        // No judge conversation is served from a report whose clock cannot be
        // read, so neither bound reaches the wire.
        let supervised = http::get(
            serving.address,
            &format!(
                "/api/v2/runs/{}/conversations/{session}.judge",
                fixture_run::RUN_ID
            ),
        );
        assert_eq!(supervised.status, 404, "{}", supervised.body);
        assert_eq!(
            supervised.json()["error"]["code"],
            json!("conversation_not_found")
        );
        assert!(
            !supervised.body.contains("in the second turn")
                && !supervised.body.contains("a couple of seconds later"),
            "{}",
            supervised.body
        );

        // And the dispatch it supervised reads as the journal relayed it, which
        // is where an unreadable report leaves every other reading too.
        let turns = http::get(
            serving.address,
            &format!(
                "/api/v2/runs/{}/conversations/{session}",
                fixture_run::RUN_ID
            ),
        )
        .json()["conversation"]["turns"]
            .as_array()
            .expect("the transcript")
            .clone();
        assert_eq!(turns.len(), 1, "the relayed turn, not the report's");
        assert_eq!(turns[0]["startedAt"], json!(null), "{turns:?}");
        assert_eq!(turns[0]["finishedAt"], json!(null), "{turns:?}");
        assert_eq!(turns[0]["durationMs"], json!(null), "{turns:?}");

        // Nor is a lane drawn from bounds nothing could order.
        let spans = http::get(
            serving.address,
            &format!(
                "/api/v2/runs/{}/timeline?scope=node&node={}",
                fixture_run::RUN_ID,
                fixture_run::SHIP_NODE_ID
            ),
        )
        .json()["spans"]
            .as_array()
            .expect("spans")
            .clone();
        assert!(
            !spans
                .iter()
                .any(|span| span["id"] == json!(format!("dispatch.{session}.judge"))),
            "{spans:?}"
        );
    }
}

/// A turn whose reply never came reads as having captured none.
///
/// The prompt is still the turn's, and so are the tokens and the time its own
/// invocation spent on it — a turn that produced no prose is not a turn that
/// produced nothing.
#[test]
fn a_turn_whose_report_recorded_no_reply_is_served_as_having_recorded_none() {
    const STREAM: &str = "node-scope-1786925518444-3163999";
    const SESSION: &str = "node-scope-1786925518444-3163999.worker";
    const PROMPT: &str = "Now run the gate.";

    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        for turn in [1, 2] {
            fixture_run::append_relayed(
                &dir,
                "agentgraph",
                "turn-started",
                json!({
                    "run_id": fixture_run::RUN_ID,
                    "node": fixture_run::SHIP_NODE_ID,
                    "member": "worker",
                    "persona": "pr-author",
                    "session": SESSION,
                }),
                json!({ "turn": turn }),
            );
        }
        fixture_run::settle_member(
            &dir,
            &fixture_run::SettledMember {
                stream: STREAM,
                node: fixture_run::SHIP_NODE_ID,
                member: "worker",
                at: "2026-08-07T12:01:01.000Z",
                artifact: "report-node-scope-1786925518444-3163999",
                report: &unanswered_report(PROMPT),
            },
            fixture_run::Produced::Report,
        );
    });

    let turns = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{SESSION}",
            fixture_run::RUN_ID
        ),
    )
    .json()["conversation"]["turns"]
        .as_array()
        .expect("the transcript")
        .clone();
    assert_eq!(turns.len(), 2, "{turns:?}");
    assert_eq!(turns[0]["assistant"], json!("The route table is landed."));
    // The turn that recorded no reply: the prompt it was given, an explicit
    // absence where the prose would be, and the measurements it still made.
    assert_eq!(turns[1]["user"], json!(PROMPT));
    assert_eq!(turns[1]["assistant"], json!(null));
    assert_eq!(turns[1]["usage"]["costUsd"], json!(2.5));
    assert_eq!(turns[1]["durationMs"], json!(4_200));
}

/// A session whose member has not settled is served from what its own records
/// published, which is not the same as being served empty.
#[test]
fn a_session_with_no_stored_report_is_served_as_the_journal_relayed_it() {
    let serving = live_run();
    let body = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{}",
            fixture_run::RUN_ID,
            fixture_run::LIVE_CONVERSATION_ID
        ),
    )
    .json();
    let turns = body["conversation"]["turns"].as_array().expect("the turns");
    assert!(!turns.is_empty(), "an unsettled session still has turns");
    // What the journal relayed while the turn ran: the instruction it is
    // answering, the words it published for it, and the summary of the call it
    // made. The observation that call returned is not here because this harness
    // published none — a `tool_use` with no `tool_result` after it.
    assert_eq!(turns[0]["user"], json!(fixture_run::LIVE_INSTRUCTION));
    assert_eq!(turns[0]["assistant"], json!("opened the change request"));
    assert_eq!(turns[0]["tools"][0]["name"], json!("Bash"));
    assert_eq!(turns[0]["tools"][0]["output"], json!(null));
    assert_eq!(turns[0]["durationMs"], json!(800));
    // And never the persona in place of the prompt: who was asked is not what
    // they were asked.
    let persona = body["attribution"]["persona"]
        .as_str()
        .expect("the dispatch's persona");
    for turn in turns {
        assert_ne!(turn["user"], json!(persona), "{turn}");
    }
}

/// A settlement whose report the run never kept leaves the transcript as the
/// journal relayed it, rather than emptying it.
///
/// `retain` refuses a symlink standing where the report should be, so the member
/// settled, the artifact was recorded, and no copy exists to read. That is a real
/// state and it is not "the session recorded nothing" — the turns the journal did
/// relay are still the turns a reader opens.
#[test]
fn a_settlement_whose_report_the_run_never_kept_still_serves_its_relayed_turns() {
    const STREAM: &str = "node-scope-1786925518555-3163111";
    const SESSION: &str = "node-scope-1786925518555-3163111.worker";

    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        fixture_run::append_relayed(
            &dir,
            "agentgraph",
            "turn-started",
            json!({
                "run_id": fixture_run::RUN_ID,
                "node": fixture_run::SHIP_NODE_ID,
                "member": "worker",
                "persona": "pr-author",
                "session": SESSION,
            }),
            json!({ "turn": 1 }),
        );
        fixture_run::settle_member(
            &dir,
            &fixture_run::SettledMember {
                stream: STREAM,
                node: fixture_run::SHIP_NODE_ID,
                member: "worker",
                at: "2026-08-07T12:01:02.000Z",
                artifact: "report-node-scope-1786925518555-3163111",
                report: &unanswered_report("Now run the gate."),
            },
            fixture_run::Produced::SymlinkToReport,
        );
    });

    let turns = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{SESSION}",
            fixture_run::RUN_ID
        ),
    )
    .json()["conversation"]["turns"]
        .as_array()
        .expect("the transcript")
        .clone();
    assert_eq!(turns.len(), 1, "{turns:?}");
    assert_eq!(turns[0]["status"], json!("turn-started"));
    // Nothing the report would have filled, and nothing borrowed from it either.
    assert_eq!(turns[0]["user"], json!(""));
    assert_eq!(turns[0]["assistant"], json!(null));
    assert_eq!(turns[0]["durationMs"], json!(null));
    assert_eq!(turns[0]["startedAt"], json!(null));
}

/// A retained report this crate cannot read as one leaves both readings of it
/// where a missing report leaves them.
///
/// The run *does* hold the copy — the artifact route serves its bytes — so this
/// is a parse that failed rather than a file that is not there, which are two
/// different facts about the host and must not become two different answers on
/// the wire. The transcript stays the turns the journal relayed, and the time the
/// party's invocations took stays absent rather than becoming a zero.
#[test]
fn a_retained_report_this_crate_cannot_read_leaves_the_transcript_and_the_clock_alone() {
    const STREAM: &str = "node-scope-1786925518666-3163222";
    const SESSION: &str = "node-scope-1786925518666-3163222.worker";
    const ARTIFACT: &str = "report-node-scope-1786925518666-3163222";
    // Valid JSON, and not a report: no `transcript`, which is the one field a
    // reader of one cannot do without.
    let unreadable = report_document("the acceptance criteria were met");

    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        fixture_run::append_relayed(
            &dir,
            "agentgraph",
            "turn-started",
            json!({
                "run_id": fixture_run::RUN_ID,
                "node": fixture_run::SHIP_NODE_ID,
                "member": "worker",
                "persona": "pr-author",
                "session": SESSION,
            }),
            json!({ "turn": 1 }),
        );
        fixture_run::settle_member(
            &dir,
            &fixture_run::SettledMember {
                stream: STREAM,
                node: fixture_run::SHIP_NODE_ID,
                member: "worker",
                at: "2026-08-07T12:01:03.000Z",
                artifact: ARTIFACT,
                report: &unreadable,
            },
            fixture_run::Produced::Report,
        );
    });

    // The run holds the copy: this is a document that is not a report, not a
    // report that is not there.
    let stored = http::get(
        serving.address,
        &format!("/api/v2/runs/{}/artifacts/{ARTIFACT}", fixture_run::RUN_ID),
    );
    assert_eq!(stored.status, 200, "{}", stored.body);
    assert_eq!(stored.json()["content"], json!(unreadable));

    let turns = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{SESSION}",
            fixture_run::RUN_ID
        ),
    )
    .json()["conversation"]["turns"]
        .as_array()
        .expect("the transcript")
        .clone();
    assert_eq!(turns.len(), 1, "the relayed turn, not an empty transcript");
    assert_eq!(turns[0]["user"], json!(""));
    assert_eq!(turns[0]["assistant"], json!(null));
    assert_eq!(turns[0]["durationMs"], json!(null));
}

/// A report written under a contract newer than the one this binary links is
/// refused, rather than read as though the fields it shares still mean the same.
///
/// The version is what says whether the rest of the document means what a reader
/// thinks it does, so a transcript it cannot vouch for is served as the journal
/// relayed it — the same answer a missing report gets, because "this reader
/// cannot read it" is one fact however it came about.
#[test]
fn a_report_written_under_a_newer_contract_than_this_binary_links_is_refused() {
    const STREAM: &str = "node-scope-1786925518777-3163333";
    const SESSION: &str = "node-scope-1786925518777-3163333.worker";
    // The same report the readable journeys use, restamped: one field moved, so
    // what this asserts is the version check and not a shape this crate dislikes.
    let mut document: Value =
        serde_json::from_str(&unanswered_report("Now run the gate.")).expect("the report parses");
    let linked = document["schema_version"].as_u64().expect("a version");
    document["schema_version"] = json!(linked + 1);
    let ahead = format!("{document}\n");

    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        fixture_run::append_relayed(
            &dir,
            "agentgraph",
            "turn-started",
            json!({
                "run_id": fixture_run::RUN_ID,
                "node": fixture_run::SHIP_NODE_ID,
                "member": "worker",
                "persona": "pr-author",
                "session": SESSION,
            }),
            json!({ "turn": 1 }),
        );
        fixture_run::settle_member(
            &dir,
            &fixture_run::SettledMember {
                stream: STREAM,
                node: fixture_run::SHIP_NODE_ID,
                member: "worker",
                at: "2026-08-07T12:01:04.000Z",
                artifact: "report-node-scope-1786925518777-3163333",
                report: &ahead,
            },
            fixture_run::Produced::Report,
        );
    });

    let turns = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{SESSION}",
            fixture_run::RUN_ID
        ),
    )
    .json()["conversation"]["turns"]
        .as_array()
        .expect("the transcript")
        .clone();
    assert_eq!(turns.len(), 1, "the relayed turn, not the report's");
    assert_eq!(turns[0]["user"], json!(""), "{turns:?}");
    assert_eq!(turns[0]["assistant"], json!(null), "{turns:?}");
    assert_eq!(turns[0]["durationMs"], json!(null), "{turns:?}");
    // And the timing beside it, which reads the same document through the same
    // check: the party whose only report is ahead of this reader stays unmeasured.
    let timing = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::RUN_ID),
    )
    .json()["run"]["timing"]
        .clone();
    assert_eq!(timing["agent_model_ms"], json!(null), "{timing}");
}

/// A stored report at the version this host's runs carry, and one behind it, are
/// both read — which is the other half of the refusal above.
///
/// The refusal is only correct while it is a refusal of documents *ahead* of the
/// linked contract. Tightened to equality it would refuse every report written
/// before this binary was built, which on a host that has been running a while is
/// most of them, and each one would fall out of the report-backed transcript into
/// the journal's — the same defect the version pin caused, arrived at from the
/// other side. So both directions are driven: the numbers here are literals
/// rather than the linked constant, because a test that restates the constant
/// cannot tell a reader that moved from a contract that did.
#[test]
fn a_report_at_or_behind_the_linked_contract_is_read() {
    /// The version onejudge stamped when this crate linked its 0.4, and what a
    /// member that settled under that build left behind.
    const BEHIND: u64 = 9;
    /// The version the reports on the host this server was written for carry, and
    /// the one this repository's own fixtures are stamped with. A binary linking
    /// a judge library older than this reads none of them.
    const STORED: u64 = 11;

    assert!(
        u64::from(onejudge::SCHEMA_VERSION) >= STORED,
        "the linked judge library declares {}, which is behind the reports this host stores",
        onejudge::SCHEMA_VERSION
    );

    for (version, stream, node) in [
        (BEHIND, "node-scope-1786925518888-3163444", "worker"),
        (STORED, "node-scope-1786925518999-3163555", "worker"),
    ] {
        let session = format!("{stream}.{node}");
        let mut document: Value = serde_json::from_str(&unanswered_report("Now run the gate."))
            .expect("the report parses");
        document["schema_version"] = json!(version);
        if version == BEHIND {
            // What a report written under that contract really looks like: the
            // pair onejudge added in 11 is not a key it could have carried.
            let fields = document.as_object_mut().expect("a mapping");
            fields.remove("supervisor_control");
            fields.remove("supervisor_control_unavailable");
        }
        let stored = format!("{document}\n");

        let serving = Serving::start(|root| {
            let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
            fixture_run::append_relayed(
                &dir,
                "agentgraph",
                "turn-started",
                json!({
                    "run_id": fixture_run::RUN_ID,
                    "node": fixture_run::SHIP_NODE_ID,
                    "member": node,
                    "persona": "pr-author",
                    "session": session,
                }),
                json!({ "turn": 1 }),
            );
            fixture_run::settle_member(
                &dir,
                &fixture_run::SettledMember {
                    stream,
                    node: fixture_run::SHIP_NODE_ID,
                    member: node,
                    at: "2026-08-07T12:01:05.000Z",
                    artifact: "report-stored",
                    report: &stored,
                },
                fixture_run::Produced::Report,
            );
        });

        let turns = http::get(
            serving.address,
            &format!(
                "/api/v2/runs/{}/conversations/{session}",
                fixture_run::RUN_ID
            ),
        )
        .json()["conversation"]["turns"]
            .as_array()
            .expect("the transcript")
            .clone();
        // The report's own turns, not the journal's one empty row: the prompt the
        // simulated user gave, and the reply the agent wrote.
        assert!(
            turns.len() > 1,
            "a report stamped {version} was not read: {turns:?}"
        );
        assert_eq!(
            turns[0]["user"],
            json!("Land the wire contract."),
            "a report stamped {version} was not read: {turns:?}"
        );
        assert_eq!(
            turns[0]["assistant"],
            json!("The route table is landed."),
            "a report stamped {version} was not read: {turns:?}"
        );
        let unanswered = turns.last().expect("a turn");
        assert_eq!(unanswered["user"], json!("Now run the gate."), "{turns:?}");
        // And what only the report holds: what that turn's own invocation spent
        // and how long it took, off the attribution candidate that ran.
        assert_eq!(unanswered["usage"]["inputTokens"], json!(11), "{turns:?}");
        assert_eq!(unanswered["durationMs"], json!(4_200), "{turns:?}");
    }
}

/// A report whose last turn was never answered, in onejudge's own types.
fn unanswered_report(prompt: &str) -> String {
    use onejudge::{
        CandidateAttempt, HarnessAttribution, Message, PartyTelemetry, Report, Telemetry,
        TelemetryRole, Transcript, Usage,
    };

    let usage = Usage {
        input_tokens: Some(11),
        output_tokens: Some(22),
        cache_read_tokens: None,
        cache_write_tokens: None,
        cost_usd: Some(2.5),
    };
    let report = Report {
        domain: None,
        sealed_report: None,
        schema_version: onejudge::SCHEMA_VERSION,
        transcript: Transcript {
            // A system preamble opens no turn and answers none: it is neither
            // party's, so the turn after it is still turn 1 and the numbering the
            // attribution joins on is unmoved.
            messages: vec![
                Message {
                    role: onejudge::Role::System,
                    content: "You are reviewing a wire contract.".into(),
                    judge_input: false,
                    events: Vec::new(),
                },
                Message::user("Land the wire contract."),
                Message::assistant("The route table is landed."),
                Message::user(prompt),
            ],
        },
        verdicts: Vec::new(),
        assessment: None,
        completion_reason: None,
        settled_reason: Some("the supervisor named no next instruction".into()),
        judge_decisions: Vec::new(),
        required_skills: Vec::new(),
        usage: Some(usage.clone()),
        telemetry: Some(Telemetry {
            wall_ms: 9_000,
            agent: PartyTelemetry::default(),
            judge: PartyTelemetry::default(),
            orchestration_ms: 10,
            sessions: Vec::new(),
            attribution: vec![HarnessAttribution {
                role: TelemetryRole::Agent,
                turn_index: 2,
                ran: Some("claude-code:default".into()),
                fell_through: Vec::new(),
                candidates: vec![CandidateAttempt {
                    harness: "claude-code".into(),
                    harness_id: "claude-code:default".into(),
                    variant: None,
                    model: None,
                    status: "ok".into(),
                    available: true,
                    ran: true,
                    failure_kind: None,
                    failure_kind_source: None,
                    exit_code: Some(0),
                    duration_ms: Some(4_200),
                    error: None,
                    session_id: None,
                    history_id: None,
                    usage: Some(usage),
                }],
                history_file: None,
                judge: None,
                posture: None,
            }],
        }),
        processes: Vec::new(),
        control: None,
        control_unavailable: None,
        supervisor_control: None,
        supervisor_control_unavailable: None,
        stopped_early: false,
    };
    format!(
        "{}\n",
        serde_json::to_string(&report).expect("the report serializes")
    )
}

/// A report written under an *older* contract than this binary links is still
/// read.
///
/// The refusal beside it is one-sided on purpose: onejudge bumps its version for
/// an added field, so every report stored before the running binary was built is
/// older than it, and a reader that demanded equality would blank the transcript
/// of every dispatch that had already finished.
#[test]
fn a_report_written_under_an_older_contract_is_still_read() {
    const SESSION: &str = "node-scope-1786925518888-3163444.worker";
    let mut document: Value =
        serde_json::from_str(&unanswered_report("Now run the gate.")).expect("the report parses");
    let linked = document["schema_version"].as_u64().expect("a version");
    assert!(linked > 0, "there is an older contract to be written under");
    document["schema_version"] = json!(linked - 1);

    let turns = transcript_of(
        SESSION,
        "node-scope-1786925518888-3163444",
        &format!("{document}\n"),
    );
    // Two: the turn the journal opened, and the one the report holds and no
    // record of the run ever named — a prompt whose reply never came is a turn
    // with no reply rather than a turn nobody is shown.
    assert_eq!(turns.len(), 2, "{turns:?}");
    assert_eq!(turns[0]["user"], json!("Land the wire contract."));
    assert_eq!(turns[0]["assistant"], json!("The route table is landed."));
    assert_eq!(turns[1]["user"], json!("Now run the gate."));
    assert_eq!(turns[1]["assistant"], json!(null), "{turns:?}");
    assert_eq!(turns[1]["usage"]["costUsd"], json!(2.5), "{turns:?}");
}

/// A reply with no prompt before it is still the agent's turn.
///
/// A transcript alternates, and a report that does not is a report about a
/// dispatch that did not — the reply is served as the turn it is, with an empty
/// prompt, rather than joining the turn before it or vanishing.
#[test]
fn a_reply_with_no_prompt_before_it_opens_a_turn_of_its_own() {
    const SESSION: &str = "node-scope-1786925518999-3163555.worker";
    let turns = transcript_of(
        SESSION,
        "node-scope-1786925518999-3163555",
        &report_of(&[("assistant", "Picking up where the last dispatch left off.")]),
    );
    assert_eq!(turns.len(), 1, "{turns:?}");
    assert_eq!(turns[0]["user"], json!(""), "no prompt was recorded");
    assert_eq!(
        turns[0]["assistant"],
        json!("Picking up where the last dispatch left off.")
    );
}

/// A summary relayed before the session relayed any turn joins the first turn it
/// does relay.
///
/// It was published from inside a turn whose start never reached the journal, and
/// dropping it would lose the only record that the turn happened at all.
#[test]
fn a_summary_relayed_before_any_turn_joins_the_first_turn_relayed() {
    const SESSION: &str = "node-scope-1786925519111-3163666.worker";
    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        let labels = json!({
            "run_id": fixture_run::RUN_ID,
            "node": fixture_run::SHIP_NODE_ID,
            "member": "worker",
            "persona": "pr-author",
            "session": SESSION,
        });
        fixture_run::append_relayed(
            &dir,
            "agentgraph",
            "turn-activity",
            labels.clone(),
            json!({
                "kind": "tool_use",
                "name": "Read",
                "detail": "AGENTS.md",
                "truncated": false,
            }),
        );
        fixture_run::append_relayed(
            &dir,
            "agentgraph",
            "turn-started",
            labels.clone(),
            json!({ "turn": 1 }),
        );
        fixture_run::append_relayed(
            &dir,
            "agentgraph",
            "turn-activity",
            labels,
            json!({
                "kind": "tool_use",
                "name": "Edit",
                "detail": "src/payload.rs",
                "truncated": false,
            }),
        );
    });
    let turns = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{SESSION}",
            fixture_run::RUN_ID
        ),
    )
    .json()["conversation"]["turns"]
        .as_array()
        .expect("the transcript")
        .clone();
    assert_eq!(turns.len(), 1, "{turns:?}");
    let tools = turns[0]["tools"].as_array().expect("the turn's tools");
    assert_eq!(tools.len(), 2, "neither summary was dropped: {tools:?}");
    assert_eq!(tools[0]["name"], json!("Read"), "in the order relayed");
    assert_eq!(tools[0]["index"], json!(0));
    assert_eq!(tools[1]["name"], json!("Edit"));
    assert_eq!(tools[1]["index"], json!(1));
}

/// What each judge of a stacked panel decided is served on the turn it judged,
/// and on no other.
///
/// The report is read back through the artifact route first, so this journey
/// cannot go on passing after the stored document has stopped being a schema-17
/// report — the schema the linked onejudge 0.31 writes — carrying two judges'
/// decisions. The transcript is then read off the
/// conversation route and off the detail beside it, which are one fold.
#[test]
fn each_judge_of_a_stacked_panel_is_served_on_the_turn_it_judged() {
    let serving = two_runs();

    let stored = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/artifacts/{}",
            fixture_run::RUN_ID,
            fixture_run::WORKER_REPORT_ARTIFACT
        ),
    )
    .json();
    assert_eq!(stored["truncated"], json!(false), "{stored}");
    let report: Value = serde_json::from_str(stored["content"].as_str().expect("the bytes"))
        .expect("the stored report parses");
    assert_eq!(report["schema_version"], json!(17), "{report}");
    let judged = report["judge_decisions"]
        .as_array()
        .expect("the report's judge decisions");
    assert_eq!(judged.len(), 1, "{report}");
    assert_eq!(judged[0]["decisions"].as_array().map(Vec::len), Some(2));

    let expected: Vec<Value> = fixture_run::PANEL_DECISIONS
        .iter()
        .map(|(judge, kind, decision, reason)| {
            json!({
                "judge": judge,
                "kind": kind,
                "decision": decision.as_str(),
                "reason": reason,
            })
        })
        .collect();
    let conversation = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{}",
            fixture_run::RUN_ID,
            fixture_run::CONVERSATION_ID
        ),
    )
    .json();
    let detail = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}?include_conversations=true",
            fixture_run::RUN_ID
        ),
    )
    .json();
    let listed = detail["conversations"]
        .as_array()
        .expect("the detail's transcripts")
        .iter()
        .find(|listed| listed["conversation"]["id"] == json!(fixture_run::CONVERSATION_ID))
        .expect("the worker's transcript in the detail")
        .clone();

    for served in [&conversation, &listed] {
        let turns = served["conversation"]["turns"]
            .as_array()
            .expect("the transcript");
        assert_eq!(turns.len(), 3, "{served}");
        for (index, turn) in turns.iter().enumerate() {
            if index + 1 == fixture_run::JUDGED_TURN {
                assert_eq!(turn["user"], json!(fixture_run::SECOND_PROMPT), "{turn}");
                assert_eq!(turn["judges"], json!(expected), "{turn}");
            } else {
                assert!(
                    turn.get("judges").is_none(),
                    "turn {} carries decisions made on another turn: {turn}",
                    index + 1
                );
            }
        }
    }
}

/// A journal carrying a `judge-decided` is read by every route that reads a
/// member's records, and each of them serves the record rather than refusing it.
///
/// The session has no settlement, so its row reads the decision off the journal
/// rather than off a report; and the record is the run's last, so the listing,
/// the detail and the stream's opening snapshot each name it as what the run
/// last did.
#[test]
fn a_journal_carrying_a_judges_decision_is_served_by_every_route() {
    /// The member whose session has no settlement on the relaying stream, so
    /// nothing but the journal can say what its judges decided.
    const MEMBER: &str = "engineer";
    const SESSION: &str = "a-recording-host-4243.engineer";
    const REASON: &str = "the dashboard renders, but nothing reads it at phone width";

    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        let labels = json!({
            "run_id": fixture_run::RUN_ID,
            "node": fixture_run::SHIP_NODE_ID,
            "member": MEMBER,
            "persona": MEMBER,
        });
        let mut opened = labels.clone();
        opened["session"] = json!(SESSION);
        fixture_run::append_relayed(
            &dir,
            "agentgraph",
            "turn-started",
            opened,
            json!({
                "turn": 1,
                "role": "assistant",
                "instruction": "Build the dashboard view.",
                "started_at": "2026-08-07T12:01:00.000Z",
            }),
        );
        fixture_run::append_relayed(
            &dir,
            "agentgraph",
            "judge-decided",
            labels,
            json!({
                "turn": 1,
                "judge": "reviewer",
                "kind": "oneharness",
                "decision": "continue",
                "reason": REASON,
            }),
        );
    });
    let decided = json!([{
        "judge": "reviewer",
        "kind": "oneharness",
        "decision": "continue",
        "reason": REASON,
    }]);

    for (template, path) in every_route_over(
        fixture_run::RUN_ID,
        fixture_run::SHIP_NODE_ID,
        SESSION,
        "artifact-long-log",
    ) {
        if template == onepipeline_ui::contract::routes::EVENTS {
            let mut stream = http::stream(serving.address, &path, None);
            assert_eq!(stream.status, 200, "{path}");
            let snapshot = stream.frames(1).remove(0).json();
            let row = snapshot["runs"]
                .as_array()
                .expect("the snapshot's rows")
                .iter()
                .find(|row| row["run_id"] == json!(fixture_run::RUN_ID))
                .cloned()
                .unwrap_or_else(|| panic!("{path} names the run: {snapshot}"));
            assert_eq!(row["last_event"], json!("judge-decided"), "{path}: {row}");
            continue;
        }
        let response = http::get(serving.address, &path);
        assert_eq!(response.status, 200, "{path}: {}", response.body);
        if template == onepipeline_ui::contract::routes::HEALTHZ {
            continue;
        }
        if template == onepipeline_ui::contract::routes::RUN_TIMELINE_NODE_STREAM {
            assert_node_stream(&response.body, &path);
            continue;
        }
        let body = response.json();
        assert_enveloped(&body);
        match template {
            onepipeline_ui::contract::routes::RUNS => {
                let row = body["runs"]
                    .as_array()
                    .expect("the rows")
                    .iter()
                    .find(|row| row["run_id"] == json!(fixture_run::RUN_ID))
                    .cloned()
                    .unwrap_or_else(|| panic!("{path} lists the run: {body}"));
                assert_eq!(row["last_event"], json!("judge-decided"), "{path}: {row}");
            }
            onepipeline_ui::contract::routes::RUN => {
                assert_eq!(body["run"]["last_event"], json!("judge-decided"), "{path}");
                let listed = body["conversations"]
                    .as_array()
                    .expect("the detail's transcripts")
                    .iter()
                    .find(|listed| listed["conversation"]["id"] == json!(SESSION))
                    .cloned()
                    .unwrap_or_else(|| panic!("{path} lists the session: {body}"));
                assert_eq!(
                    listed["conversation"]["turns"][0]["judges"], decided,
                    "{path}"
                );
            }
            onepipeline_ui::contract::routes::RUN_TIMELINE => {
                let listed = body["spans"]
                    .as_array()
                    .expect("the spans")
                    .iter()
                    .flat_map(|span| span["events"].as_array().cloned().unwrap_or_default())
                    .any(|event| event["kind"] == json!("judge-decided"));
                assert!(listed, "{path} lists the decision: {body}");
            }
            onepipeline_ui::contract::routes::RUN_CONVERSATION => {
                let turns = body["conversation"]["turns"]
                    .as_array()
                    .expect("the transcript");
                assert_eq!(turns.len(), 1, "a decision is not a turn: {body}");
                assert_eq!(turns[0]["judges"], decided, "{path}");
            }
            // An artifact is a producer's bytes and never a listing of events:
            // what this route owes a run carrying the record is not to refuse it.
            _ => {}
        }
    }
}

/// Each judge of a stacked panel, as `(label, harness, model, cost)`, in the
/// order its telemetry is listed — the reviewer first, so a reading that joined a
/// judge row on its side and turn alone would find the reviewer's for both.
const STACKED_JUDGES: [(&str, &str, &str, f64); 2] = [
    ("reviewer", "codex", "gpt-5-codex", 0.5),
    ("lint", "claude-code", "claude-opus-5", 1.25),
];

/// Each judge of a stacked panel is served its own invocation, not the first
/// judge's.
///
/// A panel runs every judge on one supervisor turn, so their session rows and
/// attributions share a side and a turn number and differ only by onejudge's
/// `judge` label. The same report keeps a supervisor turn whose decision list is
/// empty, which the worker's transcript must serve as no `judges` at all.
#[test]
fn each_judge_of_a_stacked_panel_is_served_its_own_invocation() {
    const STREAM: &str = "node-scope-1786925519888-3163888";
    const SESSION: &str = "node-scope-1786925519888-3163888.worker";
    const ARTIFACT: &str = "report-node-scope-1786925519888-3163888";

    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        fixture_run::append_relayed(
            &dir,
            "agentgraph",
            "turn-started",
            json!({
                "run_id": fixture_run::RUN_ID,
                "node": fixture_run::SHIP_NODE_ID,
                "member": "worker",
                "persona": "worker",
                "session": SESSION,
            }),
            json!({ "turn": 1 }),
        );
        fixture_run::settle_member(
            &dir,
            &fixture_run::SettledMember {
                stream: STREAM,
                node: fixture_run::SHIP_NODE_ID,
                member: "worker",
                at: "2026-08-07T12:01:09.000Z",
                artifact: ARTIFACT,
                report: &stacked_panel_report(),
            },
            fixture_run::Produced::Report,
        );
    });
    let conversation = |id: &str| {
        http::get(
            serving.address,
            &format!("/api/v2/runs/{}/conversations/{id}", fixture_run::RUN_ID),
        )
        .json()
    };

    let judged = conversation(&format!("{SESSION}.judge"));
    let turns = judged["conversation"]["turns"]
        .as_array()
        .expect("the judge's turns");
    // One bounded turn per judge's invocation, and the conclusion after them.
    assert_eq!(turns.len(), STACKED_JUDGES.len() + 1, "{judged}");
    for (turn, (label, harness, model, cost)) in turns.iter().zip(STACKED_JUDGES) {
        assert_eq!(turn["model"], json!(model), "{label}: {turn}");
        assert_eq!(
            turn["harness"],
            json!(format!("{harness}:default")),
            "{label}: {turn}"
        );
        assert_eq!(turn["usage"]["costUsd"], json!(cost), "{label}: {turn}");
        assert_eq!(
            turn["unknown"]["attribution"]["judge"],
            json!(label),
            "{label}: {turn}"
        );
    }
    assert_eq!(
        judged["conversation"]["harnesses"],
        json!(["codex", "claude-code"]),
        "{judged}"
    );

    // The stored report does keep a decision list for the worker's turn, and it is
    // empty — which the transcript serves as no `judges` key rather than `[]`.
    let stored = http::get(
        serving.address,
        &format!("/api/v2/runs/{}/artifacts/{ARTIFACT}", fixture_run::RUN_ID),
    )
    .json();
    let report: Value = serde_json::from_str(stored["content"].as_str().expect("the bytes"))
        .expect("the stored report parses");
    assert_eq!(
        report["judge_decisions"],
        json!([{ "turn": 1, "decisions": [] }])
    );
    let worker = conversation(SESSION);
    let rows = worker["conversation"]["turns"]
        .as_array()
        .expect("the worker's turns");
    assert_eq!(rows.len(), 1, "{worker}");
    assert!(rows[0].get("judges").is_none(), "{worker}");
}

/// A report from a panel of [`STACKED_JUDGES`], both judging the worker's one
/// turn, with a decision list for that turn that recorded nothing.
fn stacked_panel_report() -> String {
    use onejudge::{
        CandidateAttempt, HarnessAttribution, JudgedTurn, Message, PartyTelemetry, Report,
        SessionLink, Telemetry, TelemetryRole, Transcript, Usage,
    };

    let usage = |cost| Usage {
        input_tokens: Some(64),
        output_tokens: Some(12),
        cache_read_tokens: None,
        cache_write_tokens: None,
        cost_usd: Some(cost),
    };
    let sessions = STACKED_JUDGES
        .iter()
        .enumerate()
        .map(|(index, (label, ..))| SessionLink {
            session_id: format!("01a03f4c-685b-75e2-8281-e8937fd20d4{index}"),
            role: TelemetryRole::Judge,
            turn_index: 1,
            started_at: format!("2026-08-07T12:01:0{index}.000Z"),
            finished_at: Some(format!("2026-08-07T12:01:0{}.500Z", index + 2)),
            history_id: None,
            judge: Some((*label).to_owned()),
        })
        .collect();
    let attribution = STACKED_JUDGES
        .iter()
        .map(|(label, harness, model, cost)| HarnessAttribution {
            role: TelemetryRole::Judge,
            turn_index: 1,
            ran: Some(format!("{harness}:default")),
            fell_through: Vec::new(),
            candidates: vec![CandidateAttempt {
                harness: (*harness).to_owned(),
                harness_id: format!("{harness}:default"),
                variant: None,
                model: Some((*model).to_owned()),
                status: "ok".into(),
                available: true,
                ran: true,
                failure_kind: None,
                failure_kind_source: None,
                exit_code: Some(0),
                duration_ms: Some(1_500),
                error: None,
                session_id: None,
                history_id: None,
                usage: Some(usage(*cost)),
            }],
            history_file: None,
            judge: Some((*label).to_owned()),
            posture: None,
        })
        .collect();

    let report = Report {
        domain: None,
        sealed_report: None,
        schema_version: onejudge::SCHEMA_VERSION,
        transcript: Transcript {
            messages: vec![
                Message::user("Archive the release."),
                Message::assistant("Archived the release."),
            ],
        },
        verdicts: Vec::new(),
        assessment: None,
        completion_reason: Some("every judge completed".into()),
        settled_reason: None,
        required_skills: Vec::new(),
        judge_decisions: vec![JudgedTurn {
            turn: 1,
            decisions: Vec::new(),
        }],
        usage: Some(usage(1.75)),
        telemetry: Some(Telemetry {
            wall_ms: 6_000,
            agent: PartyTelemetry::default(),
            judge: PartyTelemetry::default(),
            orchestration_ms: 40,
            sessions,
            attribution,
        }),
        processes: Vec::new(),
        control: None,
        control_unavailable: None,
        supervisor_control: None,
        supervisor_control_unavailable: None,
        stopped_early: false,
    };
    format!(
        "{}\n",
        serde_json::to_string(&report).expect("the report serializes")
    )
}

/// When [`transcript_of`]'s member settled, which is the only instant any run
/// holds for a turn its report kept and no bound was observed for.
const REPORT_SETTLED_AT: &str = "2026-08-07T12:01:05.000Z";

/// A settled member's transcript, from one relayed turn and the report it stored.
fn transcript_of(session: &str, stream: &str, report: &str) -> Vec<Value> {
    let stream = stream.to_owned();
    let labelled = session.to_owned();
    let report = report.to_owned();
    let serving = Serving::start(move |root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        fixture_run::append_relayed(
            &dir,
            "agentgraph",
            "turn-started",
            json!({
                "run_id": fixture_run::RUN_ID,
                "node": fixture_run::SHIP_NODE_ID,
                "member": "worker",
                "persona": "pr-author",
                "session": labelled,
            }),
            json!({ "turn": 1 }),
        );
        fixture_run::settle_member(
            &dir,
            &fixture_run::SettledMember {
                stream: &stream,
                node: fixture_run::SHIP_NODE_ID,
                member: "worker",
                at: REPORT_SETTLED_AT,
                artifact: &format!("report-{stream}"),
                report: &report,
            },
            fixture_run::Produced::Report,
        );
    });
    http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{session}",
            fixture_run::RUN_ID
        ),
    )
    .json()["conversation"]["turns"]
        .as_array()
        .expect("the transcript")
        .clone()
}

/// A report carrying exactly the messages named, in onejudge's own types.
fn report_of(messages: &[(&str, &str)]) -> String {
    use onejudge::{Message, PartyTelemetry, Report, Role, Telemetry, Transcript};

    let report = Report {
        domain: None,
        sealed_report: None,
        schema_version: onejudge::SCHEMA_VERSION,
        transcript: Transcript {
            messages: messages
                .iter()
                .map(|(role, content)| Message {
                    role: match *role {
                        "user" => Role::User,
                        "assistant" => Role::Assistant,
                        other => panic!("{other} is not a message role onejudge declares"),
                    },
                    content: (*content).to_owned(),
                    judge_input: false,
                    events: Vec::new(),
                })
                .collect(),
        },
        verdicts: Vec::new(),
        assessment: None,
        completion_reason: None,
        settled_reason: None,
        judge_decisions: Vec::new(),
        required_skills: Vec::new(),
        usage: None,
        telemetry: Some(Telemetry {
            wall_ms: 1_000,
            agent: PartyTelemetry::default(),
            judge: PartyTelemetry::default(),
            orchestration_ms: 0,
            sessions: Vec::new(),
            attribution: Vec::new(),
        }),
        processes: Vec::new(),
        control: None,
        control_unavailable: None,
        supervisor_control: None,
        supervisor_control_unavailable: None,
        stopped_early: false,
    };
    format!(
        "{}\n",
        serde_json::to_string(&report).expect("the report serializes")
    )
}

/// A filter narrows the turns a transcript *lists* and never what each listed
/// turn was.
///
/// The invariant one level down from `a_filter_shapes_the_response_and_never_the
/// _run`: the events a transcript carries are a listing and are the filter's to
/// narrow, but a turn's own prompt, reply, tool observations, cost and clock come
/// from the settled member's stored report — which describes the dispatch, not
/// the reading of it. A reader who narrowed their attention sees fewer turns, and
/// every turn they do see says exactly what it said to a reader who asked for
/// everything.
#[test]
fn a_filter_narrows_the_turns_a_transcript_lists_and_never_what_each_one_was() {
    let serving = two_runs();
    let detail = |filter: &str| -> Value {
        http::get(
            serving.address,
            &format!(
                "/api/v2/runs/{}?include_conversations=true&filter={}",
                fixture_run::RUN_ID,
                urlencode(filter)
            ),
        )
        .json()
    };
    let transcript = |body: &Value| -> Vec<Value> {
        body["conversations"]
            .as_array()
            .expect("the transcripts")
            .iter()
            .find(|document| document["conversation"]["id"] == json!(fixture_run::CONVERSATION_ID))
            .expect("the dispatch's own transcript")["conversation"]["turns"]
            .as_array()
            .expect("its turns")
            .clone()
    };

    let wide = detail("detailed");
    // The records that opened the two turns the journal bracketed, excluded: they
    // are relayed envelopes, so a reader who excluded their kind is not shown the
    // turns they opened.
    let narrow = detail(r#"{"exclude":[{"kind":"turn-started"}]}"#);
    let all = transcript(&wide);
    let listed = transcript(&narrow);
    assert_eq!(all.len(), 3, "{all:?}");
    // One of the three: the turn the report alone holds, which no record of the
    // run names and which a filter therefore has nothing to rule on. The listing
    // narrows; what the report says the dispatch did does not.
    assert_eq!(listed.len(), 1, "the listing narrowed: {listed:?}");

    // And the turn still listed is the same turn, down to the fields only the
    // report can fill.
    assert_eq!(listed, all[2..].to_vec());
    assert_eq!(listed[0]["user"], json!(fixture_run::THIRD_PROMPT));
    assert_eq!(listed[0]["assistant"], json!(fixture_run::THIRD_REPLY));
    assert_eq!(
        listed[0]["usage"]["costUsd"],
        json!(fixture_run::UNRELAYED_COST)
    );
    assert_eq!(listed[0]["durationMs"], json!(fixture_run::UNRELAYED_MS));
    assert_eq!(
        listed[0]["tools"][1]["output"],
        json!(fixture_run::UNRELAYED_OBSERVATION)
    );
    // And the wide reading is unmoved, turn for turn.
    assert_eq!(all[0]["user"], json!(fixture_run::FIRST_PROMPT));
    assert_eq!(all[0]["assistant"], json!(fixture_run::FIRST_REPLY));
    assert_eq!(all[0]["usage"]["costUsd"], json!(29.71));
    assert_eq!(all[0]["durationMs"], json!(900));
    assert_eq!(
        all[0]["tools"][1]["output"],
        json!(fixture_run::TOOL_OBSERVATION)
    );
    assert_eq!(all[1]["usage"]["costUsd"], json!(1.51));

    // The fold beside them is the run's, not the reading's — including the one
    // this step re-sourced from the same reports the transcripts are filled from.
    assert_eq!(narrow["run"]["timing"], wide["run"]["timing"]);
    assert_eq!(narrow["run"]["usage"], wide["run"]["usage"]);
    assert_eq!(narrow["run"]["node_work_ms"], wide["run"]["node_work_ms"]);
}

/// The transcript one session of the lanes run serves, as a reader opens it.
fn lane_transcript(serving: &Serving, session: &str) -> Vec<Value> {
    http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{session}",
            fixture_run::LANES_RUN_ID
        ),
    )
    .json()["conversation"]["turns"]
        .as_array()
        .expect("the transcript")
        .clone()
}

/// Every turn of a settled two-party dispatch, alternating the supervisor's
/// prompt with the agent's reply, for the whole of the conversation.
///
/// This is the reading an operator opens a run to do, and the one that was
/// broken: the transcript is what the agent and its supervisor actually said to
/// each other, and a reader who is shown one exchange and then silence — or the
/// agent's own words back on the user side — cannot use it for that at all.
///
/// The count is asserted against the report itself rather than against a number
/// written here, because the report is what the reading holds: three of these
/// turns are named by no envelope of the run and a reading that served only the
/// turns some record happened to name would drop them and still look ordered.
#[test]
fn a_settled_dispatch_serves_every_turn_of_the_conversation_it_really_had() {
    let serving = lanes();
    let turns = lane_transcript(&serving, fixture_run::SUPERVISED_CONVERSATION_ID);

    // What the source holds: the settling member's own report, counted by the
    // prompts it recorded.
    let report: Value =
        serde_json::from_str(&fixture_run::supervised_report()).expect("the stored report");
    let recorded = report["transcript"]["messages"]
        .as_array()
        .expect("the report's transcript")
        .iter()
        .filter(|message| message["role"] == json!("user"))
        .count();
    assert_eq!(turns.len(), recorded, "{turns:?}");
    assert!(
        recorded > usize::try_from(fixture_run::SUPERVISED_RELAYED).expect("a small count"),
        "the fixture no longer holds a turn the journal never named"
    );

    // And each of them is that turn: the prompt it answered, and the reply it
    // wrote. Read in order, so a transcript that served one turn twice or two
    // turns swapped fails on the text rather than only on the count.
    for (index, turn) in turns.iter().enumerate() {
        let number = u64::try_from(index + 1).expect("a small count");
        assert_eq!(
            turn["user"],
            json!(fixture_run::supervised_prompt(number)),
            "turn {number}: {turn}"
        );
        assert_eq!(
            turn["assistant"],
            json!(fixture_run::supervised_reply(number)),
            "turn {number}: {turn}"
        );
    }

    // The count beside the node is the same fold, so a reader who trusts it and
    // then opens the transcript is not shown a different conversation.
    let node = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::LANES_RUN_ID),
    )
    .json()["run"]["nodes"]
        .as_array()
        .expect("the rows")
        .iter()
        .find(|row| row["node"] == json!(fixture_run::SUPERVISED_NODE_ID))
        .expect("the supervised node")
        .clone();
    assert_eq!(node["turns"], json!(turns.len()));
}

/// No party's words, tools or accounting are served against the other party.
///
/// A two-party member relays both sides into one session and both number their
/// turns from 1. Reading the stored report by that number over both sides matched
/// every turn twice — the second copy attributing the agent's prompt and reply to
/// the supervisor — which is what an operator sees as the agent's reply appearing
/// on the user side of the conversation.
#[test]
fn a_settled_two_party_dispatch_serves_nothing_of_its_supervisor_as_a_turn() {
    let serving = lanes();
    let turns = lane_transcript(&serving, fixture_run::SUPERVISED_CONVERSATION_ID);

    let replies: Vec<Value> = turns.iter().map(|turn| turn["assistant"].clone()).collect();
    for (index, turn) in turns.iter().enumerate() {
        // The agent's reply is never served as anything's prompt — which is what
        // the supervisor's own `turn-started` carries, because the reply is the
        // message it was given to answer.
        assert!(
            !replies.contains(&turn["user"]),
            "turn {index} is served a reply as its prompt: {turn}"
        );
        // Nor is the supervisor's own invocation billed to a turn of the
        // transcript, nor its own tool call folded onto one.
        assert_ne!(
            turn["usage"]["costUsd"],
            json!(fixture_run::SUPERVISOR_COST),
            "turn {index}: {turn}"
        );
        assert_ne!(
            turn["usage"]["inputTokens"],
            json!(fixture_run::SUPERVISOR_INPUT_TOKENS),
            "turn {index}: {turn}"
        );
        assert!(
            !turn["tools"]
                .as_array()
                .expect("the turn's tool events")
                .iter()
                .any(|event| event["input"] == json!(fixture_run::SUPERVISOR_TOOL_DETAIL)),
            "turn {index} is served the supervisor's own call: {turn}"
        );
        // And each turn is measured by its own invocation rather than by the
        // dispatch's total over both sides.
        let number = u64::try_from(index + 1).expect("a small count");
        assert_eq!(
            turn["usage"]["costUsd"],
            json!(fixture_run::supervised_turn_cost(number)),
            "turn {number}: {turn}"
        );
    }
    assert!(
        turns
            .iter()
            .all(|turn| turn["usage"]["costUsd"] != json!(fixture_run::SUPERVISED_TOTAL_COST)),
        "the dispatch's own total is served on a turn: {turns:?}"
    );
}

/// A dispatch the run holds no readable report for is read from its own journal
/// records, and alternates exactly as a settled one does.
///
/// That reading is not a fallback nobody meets: a report exists only once a
/// member settles, so it is the whole of what the live run an operator is
/// watching has. It is joined by the pair of the turn number and the party, and
/// the count it serves is the number of turns the *agent* took — the supervisor's
/// own invocations beside them are the other half of those turns rather than
/// turns of their own.
#[test]
fn a_dispatch_with_no_readable_report_alternates_its_own_records() {
    let serving = lanes();
    let session = fixture_run::WORKING_CONVERSATION_ID;
    let turns = lane_transcript(&serving, session);

    // What the source holds, read off the run's own journal rather than restated
    // here: the distinct turns the agent's side of this session relayed.
    let journal = fs::read_to_string(
        serving
            .run_dir(fixture_run::LANES_RUN_ID)
            .join("events.jsonl"),
    )
    .expect("the run's journal");
    let mut relayed: Vec<u64> = journal
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|event| {
            event["labels"]["session"] == json!(session)
                && event["payload"]["role"] == json!("assistant")
                && (event["kind"] == json!("turn-started")
                    || event["kind"] == json!("turn-completed"))
        })
        .filter_map(|event| event["payload"]["turn"].as_u64())
        .collect();
    relayed.sort_unstable();
    relayed.dedup();
    assert!(!relayed.is_empty(), "the fixture relays no agent turn");
    // Nothing of this session settled, so no report can be what it is read from.
    assert!(
        !journal.lines().any(|line| {
            let event: Value = serde_json::from_str(line).unwrap_or(Value::Null);
            event["labels"]["member"] == json!("worker")
                && event["stream"] == json!(session.split('.').next().expect("the stream"))
                && (event["kind"] == json!("member-settled")
                    || event["kind"] == json!("member-died"))
        }),
        "the session under test settled, so it is not the reading this journey drives"
    );
    assert_eq!(turns.len(), relayed.len(), "{turns:?}");

    // The supervisor's words reach the reader as the prompt of the turn they
    // opened, and its own turn is not a row: every row is the agent's, with the
    // prompt it answered and the reply it wrote.
    assert_eq!(turns[0]["user"], json!(fixture_run::WORKING_INSTRUCTION));
    assert_eq!(turns[0]["assistant"], json!(fixture_run::WORKING_REPLY));
    assert_eq!(
        turns[1]["user"],
        json!(fixture_run::WORKING_NEXT_INSTRUCTION)
    );
    assert_eq!(turns[1]["assistant"], json!(fixture_run::WORKING_CUT_REPLY));
    let replies: Vec<Value> = turns.iter().map(|turn| turn["assistant"].clone()).collect();
    assert!(
        turns.iter().all(|turn| !replies.contains(&turn["user"])),
        "a reply is served as a prompt: {turns:?}"
    );
}

/// A dispatch still in flight is read from its own records, because nothing else
/// holds it: a report exists only once a member settles.
///
/// The turn that finished carries what it was asked, what it said, what its call
/// came back with, and that one turn's own cost and interval. The turn running
/// now carries everything but an end — which is the reading an operator
/// supervising hours of work they cannot watch actually needs.
#[test]
fn a_dispatch_still_in_flight_serves_what_its_turn_is_saying_and_spending() {
    let serving = lanes();
    let served = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{}",
            fixture_run::LANES_RUN_ID,
            fixture_run::WORKING_CONVERSATION_ID
        ),
    )
    .json();
    // No field is added by this reading and no vocabulary moves for it, so the
    // envelope carrying it declares the version every other route declares.
    assert_eq!(
        served["telemetry_schema_version"],
        json!(onepipeline_ui::contract::TELEMETRY_SCHEMA_VERSION)
    );
    let turns = lane_transcript(&serving, fixture_run::WORKING_CONVERSATION_ID);

    let finished = &turns[0];
    assert_eq!(finished["user"], json!(fixture_run::WORKING_INSTRUCTION));
    assert_eq!(finished["assistant"], json!(fixture_run::WORKING_REPLY));
    assert_eq!(
        finished["tools"][0]["output"],
        json!(fixture_run::WORKING_OBSERVATION)
    );
    // That one turn's own accounting, not the dispatch's total over both sides.
    assert_eq!(finished["usage"]["costUsd"], json!(0.42));
    assert_eq!(finished["usage"]["inputTokens"], json!(4_210));
    assert_eq!(finished["startedAt"], json!("2026-08-07T12:04:03.000Z"));
    assert_eq!(finished["finishedAt"], json!("2026-08-07T12:04:07.000Z"));
    assert_eq!(finished["durationMs"], json!(4_000));

    // The turn nothing has closed: opened, answered in part, and measured by
    // nothing yet. An unmeasured cost is absent rather than a zero a reader would
    // take for a measurement, and an end nobody observed is `null`.
    let running = turns.last().expect("the turn in flight");
    assert_eq!(running["status"], json!("turn-started"));
    assert_eq!(
        running["user"],
        json!(fixture_run::WORKING_NEXT_INSTRUCTION)
    );
    assert_eq!(running["assistant"], json!(fixture_run::WORKING_CUT_REPLY));
    assert_eq!(running["startedAt"], json!("2026-08-07T12:04:09.000Z"));
    assert_eq!(running["finishedAt"], json!(null));
    assert_eq!(running["durationMs"], json!(null));
    assert_eq!(running["usage"], json!({}), "{running}");
}

/// A turn the producer opened and closed is one turn, not two.
///
/// `oneagentgraph` describes one turn with two records, and reading each of them
/// as a turn of its own served the same turn twice — one instruction, one reply
/// and one interval, listed as two rows and plotted as two spans lying exactly
/// over each other, so the reader could hover or open neither. It doubled the
/// count beside the node at the same time, and handed a client two ids for the
/// one turn its timeline addresses.
///
/// So this drives the three surfaces that have to agree — the transcript, the
/// count beside the node, and the timeline's own reference to a turn — over a
/// session whose five relayed turn records on the agent's side describe two
/// turns. The supervisor's own three records describe neither of them.
#[test]
fn one_turn_is_one_row_however_many_records_describe_it() {
    let serving = lanes();
    let turns = lane_transcript(&serving, fixture_run::WORKING_CONVERSATION_ID);
    assert_eq!(turns.len(), 2, "{turns:?}");

    // No two of them stand over the same moment, which is what a plot of this
    // transcript draws as one span that cannot be reached under another.
    let mut bounds: Vec<&Value> = turns.iter().map(|turn| &turn["startedAt"]).collect();
    bounds.sort_by_key(|at| at.as_str().unwrap_or_default());
    bounds.dedup();
    assert_eq!(bounds.len(), turns.len(), "{turns:?}");

    // The count beside the node is the same reading: a reader who trusts it and
    // then opens the transcript must not find a different number of turns.
    let node = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::LANES_RUN_ID),
    )
    .json()["run"]["nodes"]
        .as_array()
        .expect("the rows")
        .iter()
        .find(|row| row["node"] == json!(fixture_run::WORKING_NODE_ID))
        .expect("the working node")
        .clone();
    assert_eq!(node["turns"], json!(turns.len()));

    // And both records of one turn address that one turn from the timeline: a
    // reader who opened the moment it closed and one who opened the moment it
    // began are handed the same row.
    let timeline = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/timeline?scope=node&node={}",
            fixture_run::LANES_RUN_ID,
            fixture_run::WORKING_NODE_ID
        ),
    )
    .json();
    let addressed = |kind: &str, at: &str| -> Value {
        relayed(&timeline, kind)
            .into_iter()
            .find(|event| event["at"] == json!(at))
            .unwrap_or_else(|| panic!("a {kind} at {at}: {timeline}"))["id"]
            .clone()
    };
    let opened = addressed("turn-started", "2026-08-07T12:04:03.000Z");
    assert_eq!(
        opened,
        addressed("turn-completed", "2026-08-07T12:04:07.000Z")
    );
    assert_eq!(opened, turns[0]["id"]);
}

/// A turn is joined to its own records by the **pair** the producer numbers it
/// with, and never by the number alone — and the supervisor's side of that pair
/// is not a row of the transcript at all.
///
/// The two sides of a two-party member count their turns independently, so both
/// of these are turn 1: the agent's, and the supervisor's answering it. A reading
/// that joined on the number would put the supervisor's instruction and the
/// supervisor's cost on the agent's turn, which is the one figure an operator
/// deciding whether to let a dispatch keep running would act on. And serving the
/// supervisor's turn as a row of its own is the same defect wearing the other
/// face: its instruction *is* the agent's reply, so the row it produced showed an
/// operator the agent's words on the user side of the conversation.
#[test]
fn a_turn_is_joined_by_the_pair_the_producer_numbers_it_with() {
    let serving = lanes();
    let turns = lane_transcript(&serving, fixture_run::WORKING_CONVERSATION_ID);

    // The supervisor's own invocation reaches a reader as the prompt of the turn
    // it opened, and in no other way: not as a row, not as a reply, and not as a
    // figure on the agent's turn of the same number.
    assert!(
        turns
            .iter()
            .all(|turn| turn["user"] != json!(fixture_run::WORKING_REPLY)),
        "the agent's reply is served on the user side: {turns:?}"
    );
    assert!(
        turns
            .iter()
            .all(|turn| turn["usage"]["inputTokens"] != json!(51)
                && turn["usage"]["costUsd"] != json!(0.01)),
        "the supervisor's own accounting is served against a turn: {turns:?}"
    );
    assert_eq!(turns[0]["usage"]["inputTokens"], json!(4_210));
    assert_eq!(turns[0]["usage"]["costUsd"], json!(0.42));
    // What the supervisor said, on the turn it opened rather than on one of its
    // own: the transcript alternates its prompt with the agent's reply.
    assert_eq!(turns[0]["user"], json!(fixture_run::WORKING_INSTRUCTION));
    assert_eq!(turns[0]["assistant"], json!(fixture_run::WORKING_REPLY));
    assert_eq!(
        turns[1]["user"],
        json!(fixture_run::WORKING_NEXT_INSTRUCTION)
    );
    assert_eq!(turns[1]["assistant"], json!(fixture_run::WORKING_CUT_REPLY));
}

/// An observation is paired with the call the producer says it answers.
///
/// Two joins, because a harness may or may not mint an identity for a call: the
/// identity where both records carry one, and the recorded ordering index where
/// neither does. Never the position in the served array — a turn that made three
/// calls and got two answers back would then hand a reader the wrong tool's
/// output, which reads as a tool having done something it never did.
#[test]
fn an_observation_is_paired_with_the_call_the_producer_says_it_answers() {
    let serving = lanes();
    let turns = lane_transcript(&serving, fixture_run::WORKING_CONVERSATION_ID);

    // Joined by the identity that harness minted for the call.
    let by_identity = turns[0]["tools"].as_array().expect("the turn's tools");
    assert_eq!(by_identity.len(), 1, "{by_identity:?}");
    assert_eq!(by_identity[0]["name"], json!("Read"));
    assert_eq!(by_identity[0]["input"], json!("docs/contract.md"));
    assert_eq!(
        by_identity[0]["output"],
        json!(fixture_run::WORKING_OBSERVATION)
    );

    // And joined by the recorded ordering index, for the harness that published
    // no identity at all. One entry either way: the observation is folded onto
    // the call it answers rather than served as a second tool nobody invoked.
    let by_index = turns.last().expect("the turn in flight")["tools"]
        .as_array()
        .expect("its tools")
        .clone();
    assert_eq!(by_index.len(), 1, "{by_index:?}");
    assert_eq!(by_index[0]["name"], json!("Edit"));
    assert_eq!(
        by_index[0]["output"],
        json!(fixture_run::WORKING_CUT_OBSERVATION)
    );
    // The producer's own numbering for the call, which is what the pairing rested
    // on — not where either record landed in this array.
    assert_eq!(by_index[0]["index"], json!(0));
}

/// A dispatch whose member died without settling serves everything its journal
/// recorded.
///
/// It will never have a report — a member that dies writes none — so an empty
/// transcript here would be the read API saying a dispatch that talked for
/// minutes said nothing at all. Half the sessions of the run this reading was
/// measured against are in exactly this state.
#[test]
fn a_dispatch_whose_member_died_serves_what_it_managed_to_record() {
    let serving = lanes();
    let turns = lane_transcript(&serving, fixture_run::DIED_CONVERSATION_ID);
    assert_eq!(turns.len(), 1, "{turns:?}");
    assert_eq!(turns[0]["user"], json!(fixture_run::DIED_INSTRUCTION));
    assert_eq!(turns[0]["assistant"], json!(fixture_run::DIED_REPLY));
    assert_eq!(turns[0]["tools"][0]["name"], json!("Bash"));
    assert_eq!(
        turns[0]["tools"][0]["output"],
        json!(fixture_run::DIED_OBSERVATION)
    );
    // Nothing closed the turn, so nothing measured it: absent, never zero.
    assert_eq!(turns[0]["finishedAt"], json!(null));
    assert_eq!(turns[0]["durationMs"], json!(null));
    assert_eq!(turns[0]["usage"], json!({}));

    // And the run really does hold no report for it: the member died, so the
    // artifact route has nothing to serve either.
    let settled = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/artifacts/report-{}",
            fixture_run::LANES_RUN_ID,
            fixture_run::DIED_CONVERSATION_ID
        ),
    );
    assert_eq!(settled.status, 404, "{}", settled.body);
}

/// A text the producer flagged as cut is served as cut.
///
/// The journal bounds what a live turn carries and the settled report does not,
/// so a live reply can be the head of one — and a reader told nothing would take
/// the head for the whole of it. The flags are the producer's own, carried on the
/// `unknown` map the turn shape has always had for what it declares no field for:
/// this step adds no field and moves no schema version.
#[test]
fn a_text_the_producer_cut_is_served_as_cut() {
    let serving = lanes();
    let turns = lane_transcript(&serving, fixture_run::WORKING_CONVERSATION_ID);
    let running = turns.last().expect("the turn in flight");

    assert_eq!(
        running["unknown"],
        json!({ "instruction_truncated": true, "truncated": true }),
        "{running}"
    );
    assert_eq!(running["tools"][0]["output_truncated"], json!(true));
    // The text itself is what the producer wrote and nothing more: served cut,
    // never completed from somewhere else and never padded.
    assert_eq!(running["assistant"], json!(fixture_run::WORKING_CUT_REPLY));

    // A turn nothing was cut on says nothing at all, rather than saying `false`
    // on three fields a reader would have to check.
    assert_eq!(turns[0]["unknown"], json!({}), "{}", turns[0]);
    assert_eq!(turns[0]["tools"][0].get("output_truncated"), None);
}

/// A session that published no words of its own reads as having published none.
///
/// A single-sided member is the case: it publishes no `turn-message` at all — its
/// prose is in the report it writes when it settles, and this one never settled.
/// So the honest answer is an explicit absence, and this reading must not invent
/// a turn or borrow prose from anywhere to fill it.
#[test]
fn a_session_that_published_no_words_reads_as_having_published_none() {
    let serving = lanes();
    let turns = lane_transcript(&serving, fixture_run::RECLAIMED_CONVERSATION_ID);
    assert_eq!(turns.len(), 1, "{turns:?}");
    assert_eq!(turns[0]["assistant"], json!(null));
    // What it *was* asked is recorded, and is served: an absent reply is not an
    // absent turn.
    assert_eq!(turns[0]["user"], json!(fixture_run::RECLAIMED_INSTRUCTION));
    assert_eq!(turns[0]["startedAt"], json!("2026-08-07T12:06:03.000Z"));
}

/// A session holding both a stored report and live records is served from the
/// report alone.
///
/// The report is complete and unbounded where the journal is bounded, so where
/// the two disagree about a turn the report is the answer — and a reading that
/// merged them could disagree with itself, serving a cut reply beside the whole
/// one for the same turn, or filling a turn the report says produced nothing with
/// words from the journal. `docs/contract.md` states the same precedence for a
/// reader of the wire.
#[test]
fn a_session_with_both_a_report_and_live_records_is_served_from_the_report() {
    const STREAM: &str = "node-scope-1786925518777-3163333";
    const SESSION: &str = "node-scope-1786925518777-3163333.worker";
    const PROMPT: &str = "Now run the gate.";

    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        let labels = || {
            json!({
                "run_id": fixture_run::RUN_ID,
                "node": fixture_run::SHIP_NODE_ID,
                "member": "worker",
                "persona": "pr-author",
                "session": SESSION,
            })
        };
        // Both turns as the corrected producer published them while they ran, so
        // the live reading has everything it would need to fill either.
        for (turn, instruction) in [(1, "Land the wire contract."), (2, PROMPT)] {
            fixture_run::append_relayed(
                &dir,
                "agentgraph",
                "turn-started",
                labels(),
                json!({
                    "turn": turn,
                    "role": "assistant",
                    "instruction": instruction,
                    "started_at": "2026-08-07T12:01:00.000Z",
                }),
            );
            fixture_run::append_relayed(
                &dir,
                "agentgraph",
                "turn-message",
                labels(),
                json!({
                    "turn": turn,
                    "role": "assistant",
                    "text": format!("the head of turn {turn}'s reply"),
                    "truncated": true,
                }),
            );
        }
        fixture_run::settle_member(
            &dir,
            &fixture_run::SettledMember {
                stream: STREAM,
                node: fixture_run::SHIP_NODE_ID,
                member: "worker",
                at: "2026-08-07T12:01:01.000Z",
                artifact: "report-node-scope-1786925518777-3163333",
                report: &unanswered_report(PROMPT),
            },
            fixture_run::Produced::Report,
        );
    });

    let turns = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{SESSION}",
            fixture_run::RUN_ID
        ),
    )
    .json()["conversation"]["turns"]
        .as_array()
        .expect("the transcript")
        .clone();
    assert_eq!(turns.len(), 2, "{turns:?}");

    // The whole reply the report stored, and not the head the journal carried.
    assert_eq!(turns[0]["assistant"], json!("The route table is landed."));
    // And the turn the report says produced no reply stays an explicit absence,
    // rather than being filled from the words the journal did carry for it.
    assert_eq!(turns[1]["user"], json!(PROMPT));
    assert_eq!(turns[1]["assistant"], json!(null));
    // Nothing of the live reading beside either of them: no flag saying a text
    // the report holds whole was cut. What the map carries is the report's own
    // attribution of the turn, which is the report's reading and not the live
    // one.
    for turn in &turns {
        let unknown = turn["unknown"].as_object().expect("a map");
        assert!(unknown.keys().all(|key| key == "attribution"), "{turn}");
    }
}

/// The three shapes a live turn can arrive in that the recorded runs above have
/// none of, driven through the route that serves them.
///
/// Each is a producer's record this reading has to answer for: an observation
/// that answers no call this turn published, a reply published in more than one
/// part, and a bound that is not an instant at all.
#[test]
fn a_live_turn_answers_for_the_records_a_recorded_run_has_none_of() {
    const SESSION: &str = "node-scope-1786925518888-3163444.worker";

    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        let labels = || {
            json!({
                "run_id": fixture_run::RUN_ID,
                "node": fixture_run::SHIP_NODE_ID,
                "member": "worker",
                "persona": "pr-author",
                "session": SESSION,
            })
        };
        let relay = |kind: &str, payload: Value| {
            fixture_run::append_relayed(&dir, "agentgraph", kind, labels(), payload);
        };
        relay(
            "turn-started",
            json!({
                "turn": 1,
                "role": "assistant",
                "instruction": "Finish the sweep.",
                "started_at": "2026-08-07T12:02:00.000Z",
            }),
        );
        // An observation whose call this turn never published: the call it names
        // was made in the turn before it, which is a different turn's tools.
        relay(
            "turn-activity",
            json!({
                "kind": "tool_result",
                "name": Value::Null,
                "detail": "",
                "output": "8 files changed",
                "tool_call_id": "toolu_from_a_turn_ago",
                "index": 0,
            }),
        );
        // One reply in two parts, which is what a producer that published its
        // words as they arrived would leave behind.
        relay(
            "turn-message",
            json!({ "turn": 1, "role": "assistant", "text": "swept the first half" }),
        );
        relay(
            "turn-message",
            json!({ "turn": 1, "role": "assistant", "text": "and the second" }),
        );
        // A close whose bounds are not instants: the turn is over and this crate
        // can order neither end of it.
        relay(
            "turn-completed",
            json!({
                "turn": 1,
                "role": "assistant",
                "usage": { "cost_usd": 0.05 },
                "started_at": "whenever it was",
                "finished_at": "later",
            }),
        );
    });

    let turns = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{SESSION}",
            fixture_run::RUN_ID
        ),
    )
    .json()["conversation"]["turns"]
        .as_array()
        .expect("the transcript")
        .clone();

    // One turn, whose two records the producer keyed to each other.
    assert_eq!(turns.len(), 1, "{turns:?}");

    // Served as a record of its own rather than dropped or folded onto a call it
    // does not answer: the run recorded it, and a live reading is the only thing
    // that will ever hold it.
    let tools = turns[0]["tools"].as_array().expect("the turn's tools");
    assert_eq!(tools.len(), 1, "{tools:?}");
    assert_eq!(tools[0]["kind"], json!("tool_result"));
    assert_eq!(tools[0]["name"], json!(null));
    assert_eq!(tools[0]["output"], json!("8 files changed"));

    // Both parts, in the order the producer published them: serving one would
    // drop the rest of a reply that was written whole.
    assert_eq!(
        turns[0]["assistant"],
        json!("swept the first half\n\nand the second")
    );

    // And a bound that is not an instant is served as no bound, exactly as a
    // report's unreadable bounds are: absent beats a value no client can order.
    // The end is the only bound this close alone stamps, so it is the one that
    // goes — the start falls back to the readable copy the open record carried,
    // and with only one end of it there is no elapsed time to serve.
    assert_eq!(turns[0]["status"], json!("turn-completed"));
    assert_eq!(turns[0]["startedAt"], json!("2026-08-07T12:02:00.000Z"));
    assert_eq!(turns[0]["finishedAt"], json!(null));
    assert_eq!(turns[0]["durationMs"], json!(null));
    // The accounting beside it is still that turn's own: one unreadable stamp is
    // not a reason to drop what the producer did measure.
    assert_eq!(turns[0]["usage"]["costUsd"], json!(0.05));
}

/// An agent's own words, relayed from inside a turn under a tool event's kind,
/// are that turn's `agentEvents`, at their place among its calls — and never one
/// of its tool calls.
///
/// `oneagentgraph` 0.5 publishes what the agent says and reasons as it works as
/// `turn-activity` of kind `message` and `reasoning`, beside the calls it makes.
/// Two sessions of one run are served side by side: one carrying all three kinds,
/// and one whose history holds the same tool activity and nothing else. The
/// second is the reading every run recorded before the words existed, so it holds
/// the tool payload to what it was; the first has to serve exactly that tool
/// payload too, with the words on the turn instead.
#[test]
fn an_agents_relayed_words_are_its_text_and_reasoning_and_never_its_tool_calls() {
    const WORDS: &str = "node-scope-1786925518999-3163555.worker";
    const TOOLS_ONLY: &str = "node-scope-1786925518999-3163556.worker";
    /// When the fixture's journal stamps every record it relays.
    const RECORDED: &str = "2026-08-07T12:01:00.000Z";

    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        for (session, words) in [(WORDS, true), (TOOLS_ONLY, false)] {
            let relay = |kind: &str, payload: Value| {
                let labels = json!({
                    "run_id": fixture_run::RUN_ID,
                    "node": fixture_run::SHIP_NODE_ID,
                    "member": "worker",
                    "persona": "pr-author",
                    "session": session,
                });
                fixture_run::append_relayed(&dir, "agentgraph", kind, labels, payload);
            };
            // What a worker's words look like on the wire: no name, an empty
            // summary, no call identity, and the words as the output.
            let said = |kind: &str, text: &str, index: u64| {
                if words {
                    relay(
                        "turn-activity",
                        json!({ "kind": kind, "name": Value::Null, "detail": "", "output": text, "index": index }),
                    );
                }
            };
            relay(
                "turn-started",
                json!({
                    "turn": 1,
                    "role": "assistant",
                    "instruction": "Prove the change.",
                    "started_at": "2026-08-07T12:04:00.000Z",
                }),
            );
            said("reasoning", "The gate is the quickest proof.", 0);
            said("message", "Running the gate first.", 1);
            relay(
                "turn-activity",
                json!({
                    "kind": "tool_call",
                    "name": "bash",
                    "detail": "{\"command\":\"just check\"}",
                    "tool_call_id": "t1",
                    "index": 2,
                }),
            );
            relay(
                "turn-activity",
                json!({
                    "kind": "tool_result",
                    "name": Value::Null,
                    "detail": "",
                    "output": "check passed",
                    "tool_call_id": "t1",
                    "index": 3,
                }),
            );
            // A second thought and a second remark after the call, and a remark
            // that is the reply the turn closes with, which a harness streams as
            // it writes it and returns as its answer too.
            said("reasoning", "Nothing else needs running.", 4);
            said("message", "The gate passed.", 5);
            if words {
                relay(
                    "turn-message",
                    json!({ "turn": 1, "role": "assistant", "text": "The gate passed." }),
                );
            }
        }
    });

    let turns_of = |session: &str| {
        http::get(
            serving.address,
            &format!(
                "/api/v2/runs/{}/conversations/{session}",
                fixture_run::RUN_ID
            ),
        )
        .json()["conversation"]["turns"]
            .as_array()
            .expect("the transcript")
            .clone()
    };
    let words = turns_of(WORDS);
    let tools_only = turns_of(TOOLS_ONLY);
    assert_eq!(words.len(), 1, "{words:?}");
    assert_eq!(tools_only.len(), 1, "{tools_only:?}");

    // Tool activity alone is served as it always was: the call, carrying the
    // observation that answered it and the identity the harness minted for it,
    // and no text or reasoning on the turn.
    let expected_tools = json!([{
        "index": 2,
        "kind": "tool_call",
        "name": "bash",
        "input": "{\"command\":\"just check\"}",
        "output": "check passed",
        "toolCallId": "t1",
        // No history names this call, so the journal's records of it time it.
        "startedAt": RECORDED,
        "finishedAt": RECORDED,
        "durationMs": 0,
        "timingSource": "journal",
    }]);
    assert_eq!(tools_only[0]["tools"], expected_tools);
    assert_eq!(tools_only[0]["assistant"], json!(null));
    assert_eq!(tools_only[0]["reasoning"], json!(null));
    assert!(
        tools_only[0].get("agentEvents").is_none(),
        "a turn that said nothing carries no words: {:?}",
        tools_only[0]
    );

    // Beside the words, the same tool payload and nothing more: not one of the
    // four words is a tool event, named or unnamed.
    assert_eq!(words[0]["tools"], expected_tools);
    // What it said and reasoned along the way, each at the index it was
    // published under, so a reader places it among the calls; then the reply it
    // closed with, once, because the reply is the last thing it said.
    assert_eq!(
        words[0]["agentEvents"],
        json!([
            { "index": 0, "kind": "reasoning", "text": "The gate is the quickest proof.", "finishedAt": RECORDED },
            { "index": 1, "kind": "message", "text": "Running the gate first.", "finishedAt": RECORDED },
            { "index": 4, "kind": "reasoning", "text": "Nothing else needs running.", "finishedAt": RECORDED },
        ])
    );
    assert_eq!(words[0]["assistant"], json!("The gate passed."));
    assert_eq!(words[0]["reasoning"], json!(null));
}

/// A settled member's stored report is read the same way where the run names no
/// history file for it: words the report recorded among a turn's tool events are
/// the turn's `agentEvents`, and its tool events are served as they were.
#[test]
fn a_reports_recorded_words_are_its_text_and_reasoning_and_never_its_tool_calls() {
    use onejudge::{Message, Report, Role, ToolEvent, Transcript};

    const STREAM: &str = "node-scope-1786925518999-3163557";
    const SESSION: &str = "node-scope-1786925518999-3163557.worker";

    let event = |kind: &str, index: usize, output: Option<&str>| ToolEvent {
        kind: kind.into(),
        name: None,
        input: None,
        output: output.map(str::to_owned),
        index,
        tool_call_id: None,
    };
    let call = ToolEvent {
        name: Some("bash".into()),
        input: Some(json!({ "command": "just check" })),
        tool_call_id: Some("t1".into()),
        ..event("tool_call", 1, None)
    };
    let observed = ToolEvent {
        tool_call_id: Some("t1".into()),
        ..event("tool_result", 2, Some("check passed"))
    };
    let report = Report {
        domain: None,
        sealed_report: None,
        schema_version: onejudge::SCHEMA_VERSION,
        transcript: Transcript {
            messages: vec![
                Message::user("Prove the change."),
                Message {
                    role: Role::Assistant,
                    content: "The gate passed.".into(),
                    judge_input: false,
                    events: vec![
                        event("reasoning", 0, Some("The gate is the quickest proof.")),
                        call.clone(),
                        observed.clone(),
                        event("message", 3, Some("Ran the gate.")),
                    ],
                },
                Message::user("And the docs?"),
                Message {
                    role: Role::Assistant,
                    content: "The docs build.".into(),
                    judge_input: false,
                    events: vec![call, observed],
                },
            ],
        },
        verdicts: Vec::new(),
        assessment: None,
        completion_reason: Some("the change is proven".into()),
        settled_reason: None,
        judge_decisions: Vec::new(),
        required_skills: Vec::new(),
        usage: None,
        telemetry: None,
        processes: Vec::new(),
        control: None,
        control_unavailable: None,
        supervisor_control: None,
        supervisor_control_unavailable: None,
        stopped_early: false,
    };

    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        // The session as the producer opened it while it ran; the report it
        // stored on settling is then the whole of the reading.
        fixture_run::append_relayed(
            &dir,
            "agentgraph",
            "turn-started",
            json!({
                "run_id": fixture_run::RUN_ID,
                "node": fixture_run::SHIP_NODE_ID,
                "member": "worker",
                "persona": "pr-author",
                "session": SESSION,
            }),
            json!({
                "turn": 1,
                "role": "assistant",
                "instruction": "Prove the change.",
                "started_at": "2026-08-07T12:04:00.000Z",
            }),
        );
        fixture_run::settle_member(
            &dir,
            &fixture_run::SettledMember {
                stream: STREAM,
                node: fixture_run::SHIP_NODE_ID,
                member: "worker",
                at: "2026-08-07T12:05:00.000Z",
                artifact: "report-node-scope-1786925518999-3163557",
                report: &serde_json::to_string(&report).expect("a report serializes"),
            },
            fixture_run::Produced::Report,
        );
    });

    let turns = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{SESSION}",
            fixture_run::RUN_ID
        ),
    )
    .json()["conversation"]["turns"]
        .as_array()
        .expect("the transcript")
        .clone();
    assert_eq!(turns.len(), 2, "{turns:?}");

    // The second turn's history holds tool activity only, and is served as a
    // report's tool events always were: each event as recorded, and no reasoning.
    // Neither a history nor the journal records the call, so it has no time.
    let expected_tools = json!([
        { "index": 1, "kind": "tool_call", "name": "bash", "input": { "command": "just check" }, "output": null,
          "toolCallId": "t1", "timingSource": "none" },
        { "index": 2, "kind": "tool_result", "name": null, "input": null, "output": "check passed",
          "toolCallId": "t1" },
    ]);
    assert_eq!(turns[1]["tools"], expected_tools);
    assert_eq!(turns[1]["assistant"], json!("The docs build."));
    assert_eq!(turns[1]["reasoning"], json!(null));
    assert!(turns[1].get("agentEvents").is_none(), "{:?}", turns[1]);

    // The first holds the same tool events and two words beside them: the words
    // are its text and its reasoning, and none of them is a tool event.
    assert_eq!(turns[0]["tools"], expected_tools);
    assert_eq!(
        turns[0]["agentEvents"],
        json!([
            { "index": 0, "kind": "reasoning", "text": "The gate is the quickest proof." },
            { "index": 3, "kind": "message", "text": "Ran the gate." },
        ])
    );
    assert_eq!(turns[0]["assistant"], json!("The gate passed."));
    assert_eq!(turns[0]["reasoning"], json!(null));
}

/// What a member's agent said, reasoned and did, in the order its oneharness
/// history numbers them: the agent's words as `agentEvents` beside its tool
/// calls on one index, read while the member runs and after it settles.
///
/// The settled reading is the one that used to lose the narration: onejudge's
/// report deliberately keeps only tool activity, so the words are read out of the
/// history file the journal names for the invocation that ran the turn, through
/// the reader the harness-session artifact serves that invocation with. Both
/// readings — the conversation and the artifact — serve one order, which is the
/// history's own.
#[test]
fn a_members_words_are_served_in_the_order_its_history_recorded_them() {
    use onejudge::{Message, Report, Role, ToolEvent, Transcript};

    const STREAM: &str = "node-scope-1786925518999-3163558";
    const SESSION: &str = "node-scope-1786925518999-3163558.worker";
    const PROMPT: &str = "Prove the change.";
    const REPLY: &str = "The gate passed.";

    let history = [
        json!({ "kind": "reasoning", "output": "The gate is the quickest proof.", "index": 0 }),
        json!({ "kind": "message", "output": "Running the gate first.", "index": 1 }),
        json!({ "kind": "tool_call", "name": "Bash", "input": { "command": "just check" },
                "index": 2, "tool_call_id": "t1" }),
        json!({ "kind": "tool_result", "name": "Bash", "output": "check passed",
                "index": 3, "tool_call_id": "t1" }),
        json!({ "kind": "reasoning", "output": "Nothing else needs running.", "index": 4 }),
        json!({ "kind": "message", "output": REPLY, "index": 5 }),
    ];
    // Every word before the reply, at the index the history gave it; the reply
    // is the turn's `assistant`, after them all, and is not repeated here.
    let expected = json!([
        { "index": 0, "kind": "reasoning", "text": "The gate is the quickest proof." },
        { "index": 1, "kind": "message", "text": "Running the gate first." },
        { "index": 4, "kind": "reasoning", "text": "Nothing else needs running." },
    ]);

    // On the conversation each word also carries when the journal recorded it: this
    // history measured no event, and the artifact's reading has no journal to ask.
    let mut placed = expected.clone();
    for word in placed.as_array_mut().expect("the words") {
        word["finishedAt"] = json!("2026-08-07T12:01:00.000Z");
    }

    // The settled member's report, as onejudge writes one: the tool activity of
    // the turn and its reply, and none of the words.
    let tool = |kind: &str, index: usize, output: Option<&str>| ToolEvent {
        kind: kind.into(),
        name: Some("Bash".into()),
        input: (kind == "tool_call").then(|| json!({ "command": "just check" })),
        output: output.map(str::to_owned),
        index,
        tool_call_id: Some("t1".into()),
    };
    let report = Report {
        domain: None,
        sealed_report: None,
        schema_version: onejudge::SCHEMA_VERSION,
        transcript: Transcript {
            messages: vec![
                Message::user(PROMPT),
                Message {
                    role: Role::Assistant,
                    content: REPLY.into(),
                    judge_input: false,
                    events: vec![
                        tool("tool_call", 2, None),
                        tool("tool_result", 3, Some("check passed")),
                    ],
                },
            ],
        },
        verdicts: Vec::new(),
        assessment: None,
        completion_reason: Some("the change is proven".into()),
        settled_reason: None,
        judge_decisions: Vec::new(),
        required_skills: Vec::new(),
        usage: None,
        telemetry: None,
        processes: Vec::new(),
        control: None,
        control_unavailable: None,
        supervisor_control: None,
        supervisor_control_unavailable: None,
        stopped_early: false,
    };

    // Read while it runs; settled, by a producer that copied the instruction and
    // relayed a pointer at the invocation; and settled, by one that wrote a
    // `transcript` reference on the turn and relayed nothing else naming the file.
    for (reading, settled, referenced) in [
        ("live", false, false),
        ("settled", true, false),
        ("settled, by reference", true, true),
    ] {
        let store = tempfile::tempdir().expect("the oneharness history store");
        let recorded = harness_history::record_with_events(
            store.path(),
            "pr author worker",
            PROMPT,
            &history,
            REPLY,
        );
        let serving = Serving::start(|root| {
            let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
            if !referenced {
                fixture_run::relay_harness_session(
                    &dir,
                    &fixture_run::HarnessSession {
                        stream: STREAM,
                        node: fixture_run::SHIP_NODE_ID,
                        member: "worker",
                        history_dir: Some(&recorded.dir),
                        history_project: &recorded.project,
                        history_session: &recorded.session,
                        history_id: &recorded.history_id,
                        bytes: recorded.bytes(),
                    },
                );
            }
            let relay = |kind: &str, payload: Value| {
                fixture_run::append_relayed(
                    &dir,
                    "agentgraph",
                    kind,
                    json!({
                        "run_id": fixture_run::RUN_ID,
                        "node": fixture_run::SHIP_NODE_ID,
                        "member": "worker",
                        "persona": "pr-author",
                        "session": SESSION,
                    }),
                    payload,
                );
            };
            let opened = if referenced {
                json!({
                    "turn": 1,
                    "role": "assistant",
                    "transcript": {
                        "history_dir": recorded.dir,
                        "history_project": recorded.project,
                        "history_session": recorded.session,
                        "history_id": recorded.history_id,
                    },
                    "started_at": "2026-08-07T12:04:00.000Z",
                })
            } else {
                json!({
                    "turn": 1,
                    "role": "assistant",
                    "instruction": PROMPT,
                    "started_at": "2026-08-07T12:04:00.000Z",
                })
            };
            relay("turn-started", opened);
            // What a running member relays from inside the turn: each event of
            // the history as `turn-activity`, its words carried as its output.
            for event in &history {
                relay(
                    "turn-activity",
                    json!({
                        "kind": event["kind"],
                        "name": event.get("name").cloned().unwrap_or(Value::Null),
                        "detail": event.get("input").map_or(String::new(), Value::to_string),
                        "output": event.get("output").cloned().unwrap_or(Value::Null),
                        "tool_call_id": event.get("tool_call_id").cloned().unwrap_or(Value::Null),
                        "index": event["index"],
                    }),
                );
            }
            relay(
                "turn-message",
                json!({ "turn": 1, "role": "assistant", "text": REPLY }),
            );
            if settled {
                fixture_run::settle_member(
                    &dir,
                    &fixture_run::SettledMember {
                        stream: STREAM,
                        node: fixture_run::SHIP_NODE_ID,
                        member: "worker",
                        at: "2026-08-07T12:05:00.000Z",
                        artifact: "report-node-scope-1786925518999-3163558",
                        report: &serde_json::to_string(&report).expect("a report serializes"),
                    },
                    fixture_run::Produced::Report,
                );
            }
        });

        let conversation = http::get(
            serving.address,
            &format!(
                "/api/v2/runs/{}/conversations/{SESSION}",
                fixture_run::RUN_ID
            ),
        )
        .json();
        let turns = conversation["conversation"]["turns"]
            .as_array()
            .expect("the transcript");
        assert_eq!(turns.len(), 1, "{reading}: {turns:?}");
        assert_eq!(turns[0]["agentEvents"], placed, "{reading}: {:?}", turns[0]);
        assert_eq!(turns[0]["assistant"], json!(REPLY), "{reading}");
        assert_eq!(turns[0]["reasoning"], json!(null), "{reading}");
        // The words and the calls share one index, so read together they are the
        // history's own order.
        let mut indexes: Vec<u64> = turns[0]["agentEvents"]
            .as_array()
            .into_iter()
            .flatten()
            .chain(turns[0]["tools"].as_array().into_iter().flatten())
            .filter_map(|event| event["index"].as_u64())
            .collect();
        indexes.sort_unstable();
        assert_eq!(indexes.first(), Some(&0), "{reading}: {:?}", turns[0]);
        assert!(
            indexes.contains(&2),
            "{reading}: the call sits between the words: {:?}",
            turns[0]
        );

        // The invocation as an artifact, which only a relayed pointer names.
        if referenced {
            continue;
        }
        let artifact = http::get(
            serving.address,
            &format!(
                "/api/v2/runs/{}/artifacts/{}",
                fixture_run::RUN_ID,
                recorded.history_id
            ),
        )
        .json();
        let turns = artifact["turns"].as_array().expect("the invocation's turn");
        assert_eq!(turns.len(), 1, "{reading}: {artifact}");
        assert_eq!(turns[0]["agentEvents"], expected, "{reading}: {artifact}");
        assert_eq!(turns[0]["assistant"], json!(REPLY), "{reading}");
        assert_eq!(
            turns[0]["tools"]
                .as_array()
                .expect("its tools")
                .iter()
                .map(|tool| tool["index"].clone())
                .collect::<Vec<_>>(),
            vec![json!(2), json!(3)],
            "{reading}: {artifact}"
        );
    }
}

/// A turn the journal holds only half of is still the turn it was.
///
/// Two halves, because the journal is a live stream and either record can be the
/// one that is missing or unreadable. A close whose open never reached the
/// journal is a turn the run had and the only account of it anything holds, so it
/// opens a turn of its own rather than closing somebody else's. And a close whose
/// own start stamp cannot be ordered still has the one the open record stamped —
/// the producer writes it on both — so the turn keeps the bound it was measured
/// with instead of losing it to the worse of two copies.
#[test]
fn a_turn_the_journal_holds_only_half_of_is_still_the_turn_it_was() {
    const SESSION: &str = "node-scope-1786925518777-3163111.worker";
    const OPENED: &str = "2026-08-07T12:03:00.000Z";

    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        let relay = |kind: &str, payload: Value| {
            fixture_run::append_relayed(
                &dir,
                "agentgraph",
                kind,
                json!({
                    "run_id": fixture_run::RUN_ID,
                    "node": fixture_run::SHIP_NODE_ID,
                    "member": "worker",
                    "persona": "pr-author",
                    "session": SESSION,
                }),
                payload,
            );
        };
        relay(
            "turn-started",
            json!({
                "turn": 1,
                "role": "assistant",
                "instruction": "Finish the sweep.",
                "started_at": OPENED,
            }),
        );
        // The close that carries a start stamp nothing can order, beside the
        // readable one its own open record carried.
        relay(
            "turn-completed",
            json!({
                "turn": 1,
                "role": "assistant",
                "usage": { "cost_usd": 0.07 },
                "started_at": "whenever it was",
                "finished_at": "2026-08-07T12:03:02.500Z",
            }),
        );
        // And a close whose open never reached the journal at all: the producer
        // keyed it, and there is nothing here for it to close.
        relay(
            "turn-completed",
            json!({
                "turn": 2,
                "role": "assistant",
                "usage": { "cost_usd": 0.09 },
                "started_at": "2026-08-07T12:03:03.000Z",
                "finished_at": "2026-08-07T12:03:04.000Z",
            }),
        );
    });

    let turns = http::get(
        serving.address,
        &format!(
            "/api/v2/runs/{}/conversations/{SESSION}",
            fixture_run::RUN_ID
        ),
    )
    .json()["conversation"]["turns"]
        .as_array()
        .expect("the transcript")
        .clone();
    assert_eq!(turns.len(), 2, "{turns:?}");

    // The bound the open record stamped, and the elapsed time measured against
    // it: one unreadable copy of a stamp does not lose the readable one.
    assert_eq!(turns[0]["status"], json!("turn-completed"));
    assert_eq!(turns[0]["startedAt"], json!(OPENED));
    assert_eq!(turns[0]["finishedAt"], json!("2026-08-07T12:03:02.500Z"));
    assert_eq!(turns[0]["durationMs"], json!(2_500));
    assert_eq!(turns[0]["user"], json!("Finish the sweep."));
    assert_eq!(turns[0]["usage"]["costUsd"], json!(0.07));

    // The turn whose open the journal never received: served as the turn it is,
    // with what it spent and the interval it ran over, and with no instruction
    // rather than one borrowed off the turn before it.
    assert_eq!(turns[1]["status"], json!("turn-completed"));
    assert_eq!(turns[1]["startedAt"], json!("2026-08-07T12:03:03.000Z"));
    assert_eq!(turns[1]["finishedAt"], json!("2026-08-07T12:03:04.000Z"));
    assert_eq!(turns[1]["durationMs"], json!(1_000));
    assert_eq!(turns[1]["usage"]["costUsd"], json!(0.09));
    assert_eq!(turns[1]["user"], json!(""));
    assert_eq!(turns[1]["assistant"], json!(null));
}

/// A filter narrows which turns a live transcript lists and never what one of
/// them said.
///
/// The invariant every reading here keeps, on the half of the transcript that
/// comes from journal records rather than from a report: a reader who excluded a
/// kind is shown fewer records, and the turns they are still shown say exactly
/// what they say to a reader who asked for everything. A turn's reply vanishing
/// because its `turn-message` was filtered out would be this API answering one
/// question two ways.
#[test]
fn a_filter_narrows_a_live_transcript_and_never_what_a_turn_said() {
    let serving = lanes();
    let transcript = |filter: &str| -> Vec<Value> {
        http::get(
            serving.address,
            &format!(
                "/api/v2/runs/{}?include_conversations=true&filter={}",
                fixture_run::LANES_RUN_ID,
                urlencode(filter)
            ),
        )
        .json()["conversations"]
            .as_array()
            .expect("the transcripts")
            .iter()
            .find(|document| {
                document["conversation"]["id"] == json!(fixture_run::WORKING_CONVERSATION_ID)
            })
            .expect("the working session's transcript")["conversation"]["turns"]
            .as_array()
            .expect("its turns")
            .clone()
    };

    let all = transcript("detailed");
    // The two kinds a turn is opened and answered by. Excluding them drops the
    // turn in flight from the listing — the run relayed nothing else for it — and
    // leaves the one the producer also closed, which it relayed a `turn-completed`
    // for.
    let listed = transcript(r#"{"exclude":[{"kind":"turn-started"},{"kind":"turn-message"}]}"#);
    assert_eq!(all.len(), 2, "{all:?}");
    assert_eq!(listed.len(), 1, "the listing narrowed: {listed:?}");
    assert_eq!(
        listed[0]["assistant"],
        json!(fixture_run::WORKING_REPLY),
        "the reply is what the turn said, not what this reader asked to list"
    );
    // Down to the id, which is the turn's place in the whole session rather than
    // in this reader's listing: an id that moved with a filter would name a
    // different turn than the transcript route serves under it.
    assert_eq!(listed, all[..1].to_vec());
}

/// What a turn only the report holds is stamped, statused and measured by, when
/// the report holds less than everything about it.
///
/// A report bounds a turn where the harness observed one and attributes an
/// invocation to it where one ran, and it holds turns with neither. Each of those
/// is a different fact and each has to reach a reader as one: the instant a row is
/// stamped by falls back from the bound the report observed to the settlement that
/// stored it, a turn no invocation is attributed to has the status of nothing
/// rather than of something that went well, and a turn nothing measured is served
/// no figures at all rather than zeroes.
#[test]
fn a_report_held_turn_is_stamped_and_measured_by_what_the_report_holds() {
    use onejudge::{
        CandidateAttempt, HarnessAttribution, Message, PartyTelemetry, Report, SessionLink,
        Telemetry, TelemetryRole, Transcript, Usage,
    };

    const SESSION: &str = "node-scope-1786925519111-3163777.worker";
    const OPENED: &str = "2026-08-07T12:01:01.000Z";
    const CLOSED: &str = "2026-08-07T12:01:02.500Z";
    const REOPENED: &str = "2026-08-07T12:01:03.000Z";

    let report = Report {
        domain: None,
        sealed_report: None,
        schema_version: onejudge::SCHEMA_VERSION,
        transcript: Transcript {
            messages: vec![
                Message::user("Land the wire contract."),
                Message::assistant("Landed it."),
                // Bounded and attributed: the harness observed both ends and an
                // invocation ran.
                Message::user("Now run the gate."),
                Message::assistant("The gate is green."),
                // Bounded at one end and attributed to nothing.
                Message::user("Say what is left."),
                Message::assistant("One follow-up, surfaced."),
                // Neither: the report kept the turn and measured none of it.
                Message::user("And close it out."),
                Message::assistant("Closed."),
            ],
        },
        verdicts: Vec::new(),
        assessment: None,
        completion_reason: None,
        settled_reason: None,
        judge_decisions: Vec::new(),
        required_skills: Vec::new(),
        usage: None,
        telemetry: Some(Telemetry {
            wall_ms: 9_000,
            agent: PartyTelemetry::default(),
            judge: PartyTelemetry::default(),
            orchestration_ms: 10,
            sessions: vec![
                SessionLink {
                    session_id: "01a01f4c-685b-75e2-8281-e8937fd20d48".into(),
                    role: TelemetryRole::Agent,
                    turn_index: 2,
                    started_at: OPENED.into(),
                    finished_at: Some(CLOSED.into()),
                    history_id: None,
                    judge: None,
                },
                // Observed opening and never observed closing, which the contract
                // spells as a `null` finish rather than as a malformed bound.
                SessionLink {
                    session_id: "01a01f4c-685b-75e2-8281-e8937fd20d49".into(),
                    role: TelemetryRole::Agent,
                    turn_index: 3,
                    started_at: REOPENED.into(),
                    finished_at: None,
                    history_id: None,
                    judge: None,
                },
            ],
            attribution: vec![HarnessAttribution {
                role: TelemetryRole::Agent,
                turn_index: 2,
                ran: Some("claude-code:default".into()),
                fell_through: Vec::new(),
                candidates: vec![CandidateAttempt {
                    harness: "claude-code".into(),
                    harness_id: "claude-code:default".into(),
                    variant: None,
                    model: Some("claude-opus-5".into()),
                    status: "ok".into(),
                    available: true,
                    ran: true,
                    failure_kind: None,
                    failure_kind_source: None,
                    exit_code: Some(0),
                    duration_ms: Some(1_500),
                    error: None,
                    session_id: None,
                    history_id: None,
                    usage: Some(Usage {
                        input_tokens: Some(12),
                        output_tokens: Some(34),
                        cache_read_tokens: None,
                        cache_write_tokens: None,
                        cost_usd: Some(0.75),
                    }),
                }],
                history_file: None,
                judge: None,
                posture: None,
            }],
        }),
        processes: Vec::new(),
        control: None,
        control_unavailable: None,
        supervisor_control: None,
        supervisor_control_unavailable: None,
        stopped_early: false,
    };
    let turns = transcript_of(
        SESSION,
        "node-scope-1786925519111-3163777",
        &format!(
            "{}\n",
            serde_json::to_string(&report).expect("the report serializes")
        ),
    );
    // Four turns for four prompts: one the journal opened and three it never did.
    assert_eq!(turns.len(), 4, "{turns:?}");

    // Bounded and attributed: the bounds the report observed, the instant it
    // observed the turn finish, and what that invocation was, took and spent.
    assert_eq!(turns[1]["startedAt"], json!(OPENED));
    assert_eq!(turns[1]["finishedAt"], json!(CLOSED));
    assert_eq!(turns[1]["timestamp"], json!(CLOSED));
    assert_eq!(turns[1]["status"], json!("ok"));
    assert_eq!(turns[1]["model"], json!("claude-opus-5"));
    assert_eq!(turns[1]["durationMs"], json!(1_500));
    assert_eq!(turns[1]["usage"]["costUsd"], json!(0.75));

    // Bounded at one end and attributed to nothing: stamped by the opening the
    // report did observe, and served no status, no identity and no figures —
    // a turn nothing measured is not a turn that measured zero.
    assert_eq!(turns[2]["startedAt"], json!(REOPENED));
    assert_eq!(turns[2]["finishedAt"], json!(null));
    assert_eq!(turns[2]["timestamp"], json!(REOPENED));
    assert_eq!(turns[2]["status"], json!("unknown"));
    assert_eq!(turns[2]["model"], json!(null));
    assert_eq!(turns[2]["durationMs"], json!(null));
    assert_eq!(turns[2]["usage"], json!({}), "{:?}", turns[2]);
    // And its prose is served whole, because none of that is what a turn said.
    assert_eq!(turns[2]["user"], json!("Say what is left."));
    assert_eq!(turns[2]["assistant"], json!("One follow-up, surfaced."));

    // Neither bound nor attribution: stamped by the settlement that stored the
    // report, which is the only instant the run holds for it.
    assert_eq!(turns[3]["timestamp"], json!(REPORT_SETTLED_AT));
    assert_eq!(turns[3]["startedAt"], json!(null));
    assert_eq!(turns[3]["finishedAt"], json!(null));
    assert_eq!(turns[3]["status"], json!("unknown"));
    assert_eq!(turns[3]["usage"], json!({}), "{:?}", turns[3]);
    assert_eq!(turns[3]["assistant"], json!("Closed."));
}

#[test]
fn a_run_that_appears_after_the_stream_opened_is_announced_without_reopening_it() {
    // The stream learns which runs exist from the runs root, on every tick, and
    // never from the set its opening snapshot saw. That is what stops the cost
    // bounds this stream is held to being met by a subscriber that stopped
    // looking: a run started while a browser tab was open is exactly the run its
    // operator is waiting for.
    let serving = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
    });
    let mut stream = http::stream(serving.address, "/api/v2/events", None);
    let snapshot = stream.next_frame().expect("a snapshot");
    assert_eq!(
        snapshot.json()["runs"].as_array().map(Vec::len),
        Some(1),
        "the run that appears below is not there yet"
    );

    fixture_run::write(&serving.runs_root(), fixture_run::OTHER_RUN_ID);

    let changed = stream.next_frame().expect("the new run is noticed");
    assert_eq!(changed.event, "run.changed");
    assert_eq!(changed.json()["run_id"], json!(fixture_run::OTHER_RUN_ID));

    // And it is a run the client can then go and read, which is the whole point
    // of announcing it.
    let detail = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::OTHER_RUN_ID),
    );
    assert_eq!(detail.status, 200);
}

#[test]
fn a_run_root_that_cannot_be_read_is_reported_rather_than_omitted() {
    // A third of a host's runs went missing without anybody noticing, because a
    // run root the reader refused was dropped in the read. A list that is
    // silently short is indistinguishable from a host with nothing running.
    let refused = "run-20260807-unreadable";
    let serving = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
        // A directory that claims to be a run and is not one: the launch record
        // every reader needs is not a record at all.
        let dir = root.join(refused);
        std::fs::create_dir_all(&dir).expect("the run directory");
        std::fs::write(dir.join("launch.json"), "{ this is not a launch record")
            .expect("the launch record");
    });
    let listed = http::get(serving.address, "/api/v2/runs?include_settled=true").json();

    let served: Vec<&str> = listed["runs"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| row["run_id"].as_str().expect("a run id"))
        .collect();
    assert_eq!(served, vec![fixture_run::RUN_ID], "{listed}");

    let unreadable = listed["unreadable"].as_array().expect("the refused roots");
    assert_eq!(unreadable.len(), 1, "{listed}");
    let entry = &unreadable[0];
    assert!(
        entry["path"].as_str().expect("a path").ends_with(refused),
        "the refusal names the directory it is about: {entry}"
    );
    assert!(
        !entry["reason"].as_str().expect("a reason").is_empty(),
        "a refusal a reader cannot act on: {entry}"
    );

    // And a root with nothing to refuse carries no such array at all, which is
    // what every client written before this field reads.
    let clean = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
    });
    let listed = http::get(clean.address, "/api/v2/runs?include_settled=true").json();
    assert!(
        listed.get("unreadable").is_none(),
        "a list with nothing to report carries an empty array: {listed}"
    );
}

#[test]
fn a_selection_answers_the_runs_it_names_and_nothing_about_a_page() {
    // The refresh an invalidation frame is for: the frame names the run that
    // moved, and this is how one row is refetched rather than the first page.
    let serving = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
        fixture_run::write(root, fixture_run::OTHER_RUN_ID);
    });
    let listed = http::get(
        serving.address,
        &format!(
            "/api/v2/runs?select={},{}",
            fixture_run::OTHER_RUN_ID,
            fixture_run::RUN_ID
        ),
    )
    .json();

    // The same row shape as a page serves, in the same order — most recent
    // activity first, ties on the id — whatever order the ids were named in.
    let served: Vec<&str> = listed["runs"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| row["run_id"].as_str().expect("a run id"))
        .collect();
    assert_eq!(
        served,
        vec![fixture_run::RUN_ID, fixture_run::OTHER_RUN_ID],
        "{listed}"
    );
    let page = http::get(serving.address, "/api/v2/runs?include_settled=true").json();
    let row_of = |body: &serde_json::Value, run: &str| {
        body["runs"]
            .as_array()
            .expect("rows")
            .iter()
            .find(|row| row["run_id"] == json!(run))
            .cloned()
            .unwrap_or_else(|| panic!("{run} is not on this list: {body}"))
    };
    assert_eq!(
        row_of(&listed, fixture_run::RUN_ID),
        row_of(&page, fixture_run::RUN_ID),
        "a selected row and a paged row describe the same run differently"
    );

    // A run named twice is answered once. The bound below is checked against
    // what was *asked for* rather than against what survives that, so naming one
    // run fifty-one times is still a selection larger than a page.
    let repeated = http::get(
        serving.address,
        &format!(
            "/api/v2/runs?select={},{},{}",
            fixture_run::RUN_ID,
            fixture_run::OTHER_RUN_ID,
            fixture_run::RUN_ID
        ),
    )
    .json();
    assert_eq!(
        repeated["runs"].as_array().map(Vec::len),
        Some(2),
        "a run named twice was served twice: {repeated}"
    );

    // **No cursor.** It answered exactly the runs named, so there is no next
    // page for a client to walk into.
    assert!(listed.get("next_cursor").is_none(), "{listed}");
    // And nothing was refused, so nothing is reported as refused.
    assert!(listed.get("unreadable").is_none(), "{listed}");
    assert!(listed.get("missing").is_none(), "{listed}");
}

#[test]
fn a_selection_names_the_run_it_could_not_find_rather_than_omitting_it() {
    // Removal is a normal race: the frame that named the run arrived before the
    // sweep that took it away. A shorter list would leave a client diffing to
    // discover that, and a refusal would fail a refresh of the runs that *are*
    // there.
    let serving = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
    });
    let gone = "run-20260807-sweptaway";
    let listed = http::get(
        serving.address,
        &format!("/api/v2/runs?select={},{gone}", fixture_run::RUN_ID),
    )
    .json();
    assert_eq!(
        listed["runs"].as_array().map(Vec::len),
        Some(1),
        "the run that is there is still served: {listed}"
    );
    assert_eq!(listed["runs"][0]["run_id"], json!(fixture_run::RUN_ID));
    assert_eq!(listed["missing"], json!([gone]), "{listed}");
}

#[test]
fn a_selection_serves_a_settled_run_the_page_would_have_hidden() {
    // `include_settled` decides what a *page* is worth listing. A caller that
    // named a run wants that run, and a settled row that cannot be refreshed
    // reads as a stale view of a run that has in fact finished.
    let serving = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
    });
    let page = http::get(serving.address, "/api/v2/runs").json();
    assert_eq!(
        page["runs"].as_array().map(Vec::len),
        Some(0),
        "the fixture run has settled, so a page hides it: {page}"
    );
    let selected = http::get(
        serving.address,
        &format!("/api/v2/runs?select={}", fixture_run::RUN_ID),
    )
    .json();
    assert_eq!(selected["runs"][0]["run_id"], json!(fixture_run::RUN_ID));
    assert_eq!(selected["runs"][0]["state"], json!("settled"));
}

#[test]
fn a_selection_larger_than_a_page_is_refused_rather_than_truncated() {
    let serving = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
    });
    let named: Vec<String> = (0..=onepipeline_ui::contract::RUNS_PAGE_LIMIT)
        .map(|n| format!("run-20260807-{n:06}"))
        .collect();
    // Repeats do not buy a caller room: the bound is on what was asked for, so a
    // selection over the maximum is refused however few distinct runs it names.
    let repeated = http::get(
        serving.address,
        &format!(
            "/api/v2/runs?select={}",
            vec![fixture_run::RUN_ID; named.len()].join(",")
        ),
    );
    assert_eq!(repeated.status, 422);
    assert_eq!(repeated.json()["error"]["code"], json!("invalid_request"));
    let refused = http::get(
        serving.address,
        &format!("/api/v2/runs?select={}", named.join(",")),
    );
    assert_eq!(refused.status, 422);
    let body = refused.json();
    assert_eq!(body["error"]["code"], json!("invalid_request"));
    assert!(
        body["error"]["message"]
            .as_str()
            .expect("a message")
            .contains(&onepipeline_ui::contract::RUNS_PAGE_LIMIT.to_string()),
        "the refusal does not say what the maximum is: {body}"
    );
    // And a name that is not a usable run id is refused at the same boundary,
    // before anything under the runs root is opened.
    let crafted = http::get(serving.address, "/api/v2/runs?select=../elsewhere");
    assert_eq!(crafted.status, 422);
    assert_eq!(crafted.json()["error"]["code"], json!("invalid_run_id"));

    // A selection answers exactly the runs it names, so a paging parameter sent
    // beside one is a request whose two halves disagree about what was asked.
    // Refused rather than resolved: serving the selection and dropping the rest
    // would leave a caller who asked for a second page of named runs reading the
    // first as though it were the answer.
    for paging in [
        "limit=1",
        "cursor=run-20260807-a1b2c3",
        "include_settled=true",
    ] {
        let both = http::get(
            serving.address,
            &format!("/api/v2/runs?select={}&{paging}", fixture_run::RUN_ID),
        );
        assert_eq!(both.status, 422, "{paging}");
        let body = both.json();
        assert_eq!(body["error"]["code"], json!("invalid_request"), "{paging}");
        assert!(
            body["error"]["message"]
                .as_str()
                .expect("a message")
                .contains(paging.split('=').next().expect("a parameter name")),
            "the refusal does not name what it would not take: {body}"
        );
    }
}

#[test]
fn a_rows_clock_and_the_details_are_one_reading() {
    // Two readings of one run's clock, and this is what holds them together: the
    // row's comes from the aggregate the run's summary carries, read in this
    // process, and the detail's comes from `onepipeline telemetry` over the same
    // run. They are the same document by the sibling's design, and a release of
    // it that made them disagree would be a list and a detail an operator sees
    // different numbers on.
    let serving = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
    });
    let row = http::get(serving.address, "/api/v2/runs?include_settled=true").json()["runs"][0]
        ["timing"]
        .clone();
    let detail = http::get(
        serving.address,
        &format!("/api/v2/runs/{}", fixture_run::RUN_ID),
    )
    .json()["run"]["timing"]
        .clone();
    assert!(
        !row["wall_ms"].is_null(),
        "the sibling that aggregates this run's telemetry did not answer, so this journey is \
         comparing two absences — run `just bootstrap`"
    );
    for lane in [
        "agent_seconds",
        "judge_seconds",
        "llmlint_seconds",
        "gate_seconds",
        "publication_wait_seconds",
        "lock_wait_seconds",
        "setup_seconds",
        "scheduling_seconds",
        "wall_seconds",
        "wall_ms",
        "unattributed_ms",
    ] {
        assert_eq!(
            row[lane], detail[lane],
            "the row and the detail disagree about {lane}: {row} against {detail}"
        );
    }
}

#[test]
fn a_selection_tells_a_run_it_could_not_read_from_one_that_is_gone() {
    // Two different facts to a caller refreshing a row: the run went away
    // between the frame that named it and the refetch, which is a race and
    // normal; or the run is right there and this host is failing to serve it,
    // which is not. Reported on separate lists so a client is not left guessing
    // which of the two it met.
    let refused = "run-20260807-unreadable";
    let gone = "run-20260807-sweptaway";
    let serving = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
        let dir = root.join(refused);
        std::fs::create_dir_all(&dir).expect("the run directory");
        std::fs::write(dir.join("launch.json"), "{ this is not a launch record")
            .expect("the launch record");
    });
    let listed = http::get(
        serving.address,
        &format!(
            "/api/v2/runs?select={},{refused},{gone}",
            fixture_run::RUN_ID
        ),
    )
    .json();

    assert_eq!(listed["runs"][0]["run_id"], json!(fixture_run::RUN_ID));
    assert_eq!(listed["runs"].as_array().map(Vec::len), Some(1), "{listed}");
    assert_eq!(listed["missing"], json!([gone]), "{listed}");
    let unreadable = listed["unreadable"].as_array().expect("the refused root");
    assert_eq!(unreadable.len(), 1, "{listed}");
    assert!(
        unreadable[0]["path"]
            .as_str()
            .expect("a path")
            .ends_with(refused),
        "{listed}"
    );
    assert!(
        !unreadable[0]["reason"]
            .as_str()
            .expect("a reason")
            .is_empty(),
        "{listed}"
    );
}

#[test]
fn runs_that_last_moved_at_the_same_instant_are_ordered_by_their_ids() {
    // The order has to be **total**, or a page boundary lands somewhere
    // different on every read and a client walking the cursor skips or repeats a
    // row. Recording the same instant is the ordinary case rather than a corner
    // one: a host that launched a batch has a dozen runs stamped alike.
    let serving = Serving::start(|root| {
        // Written in the order that would come back if nothing sorted them.
        for run in [
            "run-20260807-ccccc3",
            "run-20260807-aaaaa1",
            "run-20260807-bbbbb2",
        ] {
            fixture_run::write(root, run);
        }
    });
    let body = http::get(serving.address, "/api/v2/runs?include_settled=true").json();
    let ids: Vec<&str> = body["runs"]
        .as_array()
        .expect("runs is an array")
        .iter()
        .filter_map(|run| run["run_id"].as_str())
        .collect();
    assert_eq!(
        ids,
        vec![
            "run-20260807-aaaaa1",
            "run-20260807-bbbbb2",
            "run-20260807-ccccc3"
        ],
        "runs stamped at one instant came back in no particular order"
    );
}

#[test]
fn a_selection_naming_no_run_at_all_says_so() {
    // `?select=` with nothing after it is a caller asking about no runs. Refused
    // as that rather than as a run whose id happens to be empty, because the
    // second answer — "invalid run id: must not be empty" — is addressed to
    // somebody who wrote no id at all and leaves them looking for a typo.
    let serving = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
    });
    let refused = http::get(serving.address, "/api/v2/runs?select=");
    assert_eq!(refused.status, 422);
    let body = refused.json();
    assert_eq!(body["error"]["code"], json!("invalid_request"));
    assert!(
        body["error"]["message"]
            .as_str()
            .expect("a message")
            .contains("names no run"),
        "the refusal does not say what was wrong with it: {body}"
    );
    // And the ordinary listing is still what leaving it off asks for.
    let listed = http::get(serving.address, "/api/v2/runs?include_settled=true").json();
    assert_eq!(listed["runs"][0]["run_id"], json!(fixture_run::RUN_ID));
}

#[test]
fn a_run_directory_the_contract_cannot_name_is_reported_rather_than_listed() {
    // A row's `run_id` is what a client turns straight back into
    // `GET /api/v2/runs/{run}`, so a directory whose name this contract's own
    // boundary refuses is not a run to point a reader at. The event stream has
    // always applied that filter before announcing one; the list handed the id
    // out anyway, and a client following it met the route's refusal instead of a
    // run. Reported here rather than dropped, for the reason every other refused
    // root is: an omission nobody is told about is a host that looks empty.
    let unnameable = "a run with spaces";
    let serving = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
        fixture_run::write(root, unnameable);
    });
    let listed = http::get(serving.address, "/api/v2/runs?include_settled=true").json();

    let served: Vec<&str> = listed["runs"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| row["run_id"].as_str().expect("a run id"))
        .collect();
    assert_eq!(served, vec![fixture_run::RUN_ID], "{listed}");
    let unreadable = listed["unreadable"].as_array().expect("the refused root");
    assert_eq!(unreadable.len(), 1, "{listed}");
    assert!(
        unreadable[0]["path"]
            .as_str()
            .expect("a path")
            .ends_with(unnameable),
        "the refusal names the directory it is about: {listed}"
    );
    assert!(
        !unreadable[0]["reason"]
            .as_str()
            .expect("a reason")
            .is_empty(),
        "{listed}"
    );
    // And every id the list *did* serve is one the route beside it accepts.
    let detail = http::get(serving.address, &format!("/api/v2/runs/{}", served[0]));
    assert_eq!(detail.status, 200);
}

// Every journey below drives one of the post-launch verbs over real HTTP against
// the compiled server: the route, the engine's own answer projected into the
// envelope, and at least one refusal a user can cause for each verb that writes.
// The server acts as the session the journey names, and the engine judges every
// stop and adoption by it exactly as `onepipeline` judges one by
// `ONEPIPELINE_LAUNCHER_SESSION`.

/// A session that owns nothing under any fixture root.
const STRANGER: &str = "another-planner-session";

/// How long a journey waits for a retained driver to write what it writes
/// before calling it failed.
///
/// A ceiling on a **failure**, never a cost a passing journey pays: each wait
/// returns the moment its condition holds, and the engine-driven journeys return
/// as soon as their records arrive. The ceiling is generous because a
/// driver is a process the kernel schedules, and a loaded host that took ten
/// seconds to run one must not read as a driver that never wrote.
///
/// Unix-only with the engine-driver journeys it paces.
#[cfg(unix)]
const DRIVER_PATIENCE: Duration = Duration::from_secs(60);

/// Wait until `condition` holds, or fail the journey naming what never happened.
#[cfg(unix)]
fn eventually(what: &str, condition: impl FnMut() -> bool) {
    eventually_explaining(what, condition, String::new);
}

/// [`eventually`], whose failure also says what `explain` reads of the records
/// the condition was waiting on, so a journey that fails on a host nobody here
/// can reproduce it on says which part of its condition never held.
#[cfg(unix)]
fn eventually_explaining(
    what: &str,
    mut condition: impl FnMut() -> bool,
    explain: impl FnOnce() -> String,
) {
    let deadline = std::time::Instant::now() + DRIVER_PATIENCE;
    while !condition() {
        if std::time::Instant::now() >= deadline {
            panic!(
                "{what} never happened within {DRIVER_PATIENCE:?}{}",
                explain()
            );
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Whether the process a pid names may still be there, asked the way the
/// engine asks it: signal `0`, which delivers nothing.
#[cfg(unix)]
fn process_is_live(pid: u32) -> bool {
    let Ok(raw) = i32::try_from(pid) else {
        return false;
    };
    // SAFETY: signal 0 delivers nothing and touches no memory; it reports
    // whether the pid could be signalled.
    unsafe { libc::kill(raw, 0) == 0 }
}

/// A driver the pinned engine CLI started for this journey's read fixtures,
/// ended if the journey did not end it. `Serving::drive_fixture` obtains the
/// attached CLI process's pid from `Child::id` when it spawns it.
#[cfg(unix)]
struct RetainedDriver(u32);

#[cfg(unix)]
impl Drop for RetainedDriver {
    fn drop(&mut self) {
        if process_is_live(self.0) {
            let Ok(raw) = i32::try_from(self.0) else {
                return;
            };
            // SAFETY: the pid comes from Child::id for this journey's own
            // attached engine CLI. SIGTERM passes no memory to libc.
            unsafe {
                libc::kill(raw, libc::SIGTERM);
            }
        }
    }
}

#[test]
fn projects_are_grouped_as_the_engine_groups_them() {
    // Three runs, two projects, one of them recorded none: the grouping the
    // engine's own `runs` prints, served in its order — groups by newest
    // activity, runs newest first, the `(no project)` group an ordinary group.
    let serving = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
        fixture_run::write(root, fixture_run::OTHER_RUN_ID);
        // The same shape launched from another project, and written to a
        // minute later than every other run here, so its group leads.
        let dir = fixture_run::write_in_project(
            root,
            "run-20260807-0a1b2c",
            Some("local-md:another-plan"),
        );
        fixture_run::append(&dir, "run-progress", json!({}));
        // And one whose launch recorded no project at all.
        fixture_run::write_in_project(root, "run-20260807-9e8d7c", None);
    });

    let listed = http::get(serving.address, "/api/v2/projects").json();
    assert_enveloped(&listed);
    let groups = listed["projects"].as_array().expect("the groups");
    let ids: Vec<Value> = groups
        .iter()
        .map(|group| group["project"].clone())
        .collect();
    // Newest activity first, then by id; the no-project group by its own
    // recency like any other.
    assert_eq!(
        ids,
        json!(["local-md:another-plan", null, fixture_run::PLAN_PROJECT])
            .as_array()
            .cloned()
            .unwrap(),
        "{listed}"
    );
    let contract = &groups[2];
    assert_eq!(contract["name"], json!("contract"));
    assert_eq!(contract["last_write_at"], json!(1_786_104_030_000_u64));
    let runs: Vec<&str> = contract["runs"]
        .as_array()
        .expect("the group's runs")
        .iter()
        .map(|row| row["run_id"].as_str().expect("an id"))
        .collect();
    // Runs newest first, ties on the id — the order the flat list serves.
    assert_eq!(runs, vec![fixture_run::RUN_ID, fixture_run::OTHER_RUN_ID]);
    // Each row is the run-list row, with schema 18's fields on it.
    let row = &contract["runs"][0];
    assert_eq!(row["state"], json!("settled"));
    assert_eq!(row["phase"], json!("settled"));
    assert_eq!(row["node_counts"]["done"], json!(2));
    assert_eq!(row["liveness"], json!("PARKED"), "{row}");
    assert_eq!(row["unread_surfaces"], json!(0));
    assert_eq!(row["last_progress_at"], json!(1_786_104_030));
    assert_eq!(row["project"], json!(fixture_run::PLAN_PROJECT));
    assert_eq!(row["project_name"], json!("contract"));
    let unprojected = &groups[1];
    assert_eq!(unprojected["project"], json!(null));
    assert!(
        unprojected["runs"][0].get("project").is_none(),
        "a run that recorded no project carries none: {unprojected}"
    );

    // One group by its id, path-encoded on the wire.
    let one = http::get(
        serving.address,
        &format!("/api/v2/projects/{}", encoded("local-md:another-plan")),
    );
    assert_eq!(one.status, 200, "{}", one.body);
    let one = one.json();
    assert_eq!(one["project"], json!("local-md:another-plan"));
    assert_eq!(one["runs"][0]["run_id"], json!("run-20260807-0a1b2c"));
    // And the flat list carries the same fields on the same rows.
    let flat = http::get(serving.address, "/api/v2/runs?include_settled=true").json();
    let flat_row = flat["runs"]
        .as_array()
        .expect("rows")
        .iter()
        .find(|row| row["run_id"] == json!(fixture_run::RUN_ID))
        .expect("the run");
    assert_eq!(flat_row["project"], row["project"]);
    assert_eq!(flat_row["liveness"], row["liveness"]);
    assert_eq!(flat_row["unread_surfaces"], row["unread_surfaces"]);

    // A project nobody launched from is not there; an id that is not one is
    // refused before anything is compared against it.
    let missing = http::get(
        serving.address,
        &format!("/api/v2/projects/{}", encoded("local-md:nowhere")),
    );
    assert_eq!(missing.status, 404, "{}", missing.body);
    assert_eq!(missing.json()["error"]["code"], json!("project_not_found"));
    for malformed in ["no-separator", "Bad:source", "local-md:", "local-md:a:b"] {
        let refused = http::get(
            serving.address,
            &format!("/api/v2/projects/{}", encoded(malformed)),
        );
        assert_eq!(refused.status, 422, "{malformed}: {}", refused.body);
        assert_eq!(
            refused.json()["error"]["code"],
            json!("invalid_project_id"),
            "{malformed}"
        );
    }
}

#[test]
fn a_project_listing_reports_a_root_it_could_not_read_rather_than_omitting_it() {
    // The flat list's rule, on the grouped one: a run root the reader refused is
    // named on `unreadable` beside the groups rather than dropped from them,
    // because a grouping that is silently short reads as a host with less
    // running than it has — and the groups themselves are exactly what the
    // readable runs make, unshortened by the refusal.
    let refused = "run-20260807-unreadable";
    let serving = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
        // A directory that claims to be a run and is not one: the launch record
        // every reader needs is not a record at all.
        let dir = root.join(refused);
        std::fs::create_dir_all(&dir).expect("the run directory");
        std::fs::write(dir.join("launch.json"), "{ this is not a launch record")
            .expect("the launch record");
    });
    let listed = http::get(serving.address, "/api/v2/projects").json();
    assert_enveloped(&listed);
    let groups = listed["projects"].as_array().expect("the groups");
    assert_eq!(groups.len(), 1, "{listed}");
    assert_eq!(groups[0]["project"], json!(fixture_run::PLAN_PROJECT));
    let served: Vec<&str> = groups[0]["runs"]
        .as_array()
        .expect("the group's runs")
        .iter()
        .map(|row| row["run_id"].as_str().expect("a run id"))
        .collect();
    assert_eq!(served, vec![fixture_run::RUN_ID], "{listed}");

    let unreadable = listed["unreadable"].as_array().expect("the refused roots");
    assert_eq!(unreadable.len(), 1, "{listed}");
    let entry = &unreadable[0];
    assert!(
        entry["path"].as_str().expect("a path").ends_with(refused),
        "the refusal names the directory it is about: {entry}"
    );
    assert!(
        !entry["reason"].as_str().expect("a reason").is_empty(),
        "a refusal a reader cannot act on: {entry}"
    );

    // And a root with nothing to refuse carries no such array at all, which is
    // what every client written before this field reads.
    let clean = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
    });
    let listed = http::get(clean.address, "/api/v2/projects").json();
    assert!(
        listed.get("unreadable").is_none(),
        "a grouping with nothing to report carries an empty array: {listed}"
    );
}

#[test]
fn a_run_holding_an_unanswered_question_is_waiting_and_the_row_says_how_many() {
    // The engine's own liveness reading over the bounded summary, served on the
    // row: a run quiet past the parked threshold is `PARKED` — unless a
    // **blocking** surface sits unread in its channel, which is a run waiting
    // on somebody rather than one nobody is driving. Both readings are the
    // engine's, so the row and the detail opened from it say one thing, and the
    // row counts what is waiting. The threshold is the engine's own variable,
    // set to the one second it will take, so a run written two seconds ago is
    // already quiet.
    let quiet = &[("ONEPIPELINE_PARKED_AFTER_SECONDS", "1")];
    let parked = Serving::start_with_env(
        |root| {
            fixture_run::write_launched(root, fixture_run::RUN_ID);
        },
        quiet,
    );
    let row = http::get(parked.address, "/api/v2/runs").json()["runs"][0].clone();
    assert_eq!(row["state"], json!("parked"), "{row}");
    assert_eq!(row["liveness"], json!("PARKED"), "{row}");
    assert_eq!(row["unread_surfaces"], json!(0), "{row}");

    // A blocking finding, raised through the engine's own reply — applied by
    // the call itself, because nothing is driving the run — is a question
    // nobody has read.
    let asked = Serving::start_with_env(
        |root| {
            fixture_run::write_launched(root, fixture_run::RUN_ID);
        },
        quiet,
    );
    engine_reply(
        &asked.runs_root(),
        fixture_run::RUN_ID,
        None,
        r#"{"version":3,"commands":[{"op":"finding","message":"which way?","blocking":true}]}"#,
    )
    .expect("the engine applies the finding");
    // Quiet is counted in whole seconds past the threshold, so a run written
    // to this second is not yet quiet under a threshold of one.
    std::thread::sleep(Duration::from_millis(2_200));
    let row = http::get(asked.address, "/api/v2/runs").json()["runs"][0].clone();
    assert_eq!(row["state"], json!("active"), "{row}");
    assert_eq!(row["liveness"], json!("ACTIVE"), "{row}");
    assert_eq!(row["unread_surfaces"], json!(1), "{row}");
    let status = http::get(
        asked.address,
        &format!("/api/v2/runs/{}/status", fixture_run::RUN_ID),
    )
    .json();
    assert_eq!(status["liveness"], row["liveness"], "{status}");
    assert_eq!(status["unread_surfaces"]["count"], row["unread_surfaces"]);

    // A surface that is not a request — a check-in, a finding raised at the
    // surface verb — holds nothing back: unread, counted, and the run is parked
    // all the same.
    let told = Serving::start_with_env(
        |root| {
            fixture_run::write_launched(root, fixture_run::RUN_ID);
        },
        quiet,
    );
    engine_surface(
        &told.runs_root(),
        fixture_run::RUN_ID,
        "finding",
        "the gate is red",
    );
    std::thread::sleep(Duration::from_millis(2_200));
    let row = http::get(told.address, "/api/v2/runs").json()["runs"][0].clone();
    assert_eq!(row["unread_surfaces"], json!(1), "{row}");
    assert_eq!(row["liveness"], json!("PARKED"), "{row}");
    assert_eq!(row["state"], json!("parked"), "{row}");
}

#[cfg(unix)]
#[test]
fn a_quiet_run_a_live_driver_holds_is_served_parked() {
    /// The driver this journey started, ended with it however it ends.
    struct LiveDriver(std::process::Child);
    impl Drop for LiveDriver {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    let run = fixture_run::RUN_ID;
    fixture_run::write_launched(&root, run);
    fixture_run::launched_by(&root, run, "claude-code", fixture_run::SESSION);
    fixture_run::adoptable_from(&root, run, &dir);
    let driver = LiveDriver(
        std::process::Command::new("sleep")
            .arg("600")
            .spawn()
            .expect("a live driver"),
    );
    let pid = driver.0.id();
    fixture_run::driven_on_this_host(&root, run, pid);
    // The engine's own threshold, at the one second it will take.
    let serving = Serving::start_in_as_with_env(
        workspace,
        fixture_run::SESSION,
        &[("ONEPIPELINE_PARKED_AFTER_SECONDS", "1")],
    );
    // Quiet is counted in whole seconds past the threshold, so a run written to
    // this second is quiet two seconds on.
    std::thread::sleep(Duration::from_millis(2_200));

    let row = http::get(serving.address, "/api/v2/runs").json()["runs"][0].clone();
    assert_eq!(row["run_id"], json!(run), "{row}");
    assert_eq!(row["liveness"], json!("PARKED"), "{row}");
    assert_eq!(row["state"], json!("parked"), "{row}");
    let detail = http::get(serving.address, &format!("/api/v2/runs/{run}")).json();
    assert_eq!(detail["run"]["state"], json!("parked"), "{detail}");
    let status = http::get(serving.address, &format!("/api/v2/runs/{run}/status")).json();
    assert_eq!(status["liveness"], json!("PARKED"), "{status}");
    // Driven: not one of the two words for a run nothing drives, which are the
    // runs an adoption may take over.
    for nothing_driving in ["DRIVER DEAD", "UNDRIVEN"] {
        assert_ne!(status["liveness"], json!(nothing_driving), "{status}");
    }
}

#[test]
fn listing_a_run_that_predates_the_channel_makes_it_no_channel() {
    // A run recorded before the channel existed has no channel directory, and
    // never will unless something writes one. The row counts its unread
    // surfaces as none — and the read that counted them left the run exactly
    // as it found it: `channel queue` over a run makes the directory, so a
    // listing that reached for it on every row would write into every run it
    // listed, and a run an operator was removing at that moment would come back
    // as an empty directory nothing can read.
    let serving = Serving::start(|root| {
        fixture_run::write_recorded_only(root, fixture_run::RECORDED_ONLY_RUN_ID);
    });
    let channel = serving
        .runs_root()
        .join(fixture_run::RECORDED_ONLY_RUN_ID)
        .join("channel");
    assert!(!channel.exists(), "the fixture predates the channel");

    let row =
        http::get(serving.address, "/api/v2/runs?include_settled=true").json()["runs"][0].clone();
    assert_eq!(
        row["run_id"],
        json!(fixture_run::RECORDED_ONLY_RUN_ID),
        "{row}"
    );
    assert_eq!(row["unread_surfaces"], json!(0), "{row}");
    let grouped = http::get(serving.address, "/api/v2/projects").json();
    assert_eq!(
        grouped["projects"][0]["runs"][0]["unread_surfaces"],
        json!(0),
        "{grouped}"
    );
    assert!(
        !channel.exists(),
        "listing the run wrote a channel directory into it"
    );
}

/// The two records a launch writes when it goes ahead beside a live holder of a
/// repository it targets: `concurrent-deferred` for the holders the plan depends
/// on through `run:<id>#<node>`, and `concurrent-acknowledged` for an override,
/// whose holders now name the identity, run, node and covering dependency where
/// the engine knew them. Neither is read by any typed reader here, so what this
/// crate owes is that each reaches the timeline as the engine journalled it,
/// the new kind admitted by the filter grammar's globs.
#[test]
fn a_launch_beside_a_live_holder_is_served_as_the_engine_journalled_it() {
    let serving = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
        // A driver recorded on another host reads as live and quiet — `PARKED`,
        // which is driven — so the settled run names one proved gone here.
        fixture_run::driven_on_this_host(root, fixture_run::RUN_ID, 0x7FFF_FFF0);
    });
    let run = fixture_run::RUN_ID;
    let identity = "github.com/nickderobertis/onepipeline-ui";
    let dir = serving.run_dir(run);
    // The kinds are the engine's own words, so a rename there fails here.
    let deferred_kind = onepipeline::event::PipelineKind::ConcurrentDeferred.as_str();
    let acknowledged_kind = onepipeline::event::PipelineKind::ConcurrentAcknowledged.as_str();
    // Written by hand, so held below to the schema the engine publishes for
    // each kind rather than taken on trust.
    let deferred = json!({
        "launching": run,
        "holders": [{
            "identity": identity,
            "session": "a-holding-session",
            "owner_pid": 4242,
            "run": fixture_run::OTHER_RUN_ID,
            "node": "contract-interface",
            "dependency": format!("run:{}#contract-interface", fixture_run::OTHER_RUN_ID),
            "dependents": [fixture_run::NODE_ID, fixture_run::REVIEW_NODE_ID],
        }],
    });
    // One holder the dependency also covers, and one an older engine opened,
    // which carries none of the keys a newer one attributes.
    let acknowledged = json!({
        "shared_identities": [identity],
        "runs": {
            "launching": run,
            "holding_sessions": ["a-holding-session", "a-hand-opened-session"],
        },
        "holders": [
            {
                "session": "a-holding-session",
                "owner_pid": 4242,
                "identity": identity,
                "run": fixture_run::OTHER_RUN_ID,
                "node": "contract-interface",
                "dependency": format!("run:{}#contract-interface", fixture_run::OTHER_RUN_ID),
            },
            { "session": "a-hand-opened-session", "owner_pid": 4343 },
        ],
    });
    fixture_run::append(&dir, deferred_kind, deferred.clone());
    fixture_run::append(&dir, acknowledged_kind, acknowledged.clone());
    journal_schema::assert_conforms(&serving.runs_root());

    // The run's timeline under a reader's glob lists both records, in the
    // order the engine journalled them.
    let kinds_under = |filter: &str| -> Vec<String> {
        let read = http::get(
            serving.address,
            &format!(
                "/api/v2/runs/{run}/timeline?scope=run&filter={}",
                urlencode(filter)
            ),
        );
        assert_eq!(read.status, 200, "{}", read.body);
        let read = read.json();
        assert_enveloped(&read);
        events_on(&read)
            .iter()
            .filter_map(|event| event["kind"].as_str())
            .filter(|kind| kind.starts_with("concurrent-"))
            .map(str::to_owned)
            .collect()
    };
    assert_eq!(
        kinds_under(r#"{"include":[{"kind":"concurrent-*"}]}"#),
        [deferred_kind, acknowledged_kind]
    );

    // And the one record that went ahead on the dependency alone is still its
    // own kind to a reader excluding the override.
    assert_eq!(
        kinds_under(
            &json!({
                "include": [{ "kind": "concurrent-*" }],
                "exclude": [{ "kind": acknowledged_kind }],
            })
            .to_string()
        ),
        [deferred_kind]
    );

    // A kind matcher with nothing in it names no kind, and is refused before the
    // run is read rather than read as admitting both.
    let empty = urlencode(r#"{"include":[{"kind":""}]}"#);
    let refused = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/timeline?scope=run&filter={empty}"),
    );
    assert_eq!(refused.status, 422, "{}", refused.body);
    assert_eq!(refused.json()["error"]["code"], json!("invalid_request"));
}

/// A fixture is held to the schema the linked engine publishes for its kind, so
/// one that wrote a shape the engine never journals fails rather than being
/// served and asserted on as if it were real. Planted here twice over one
/// served run: a holder missing a key the engine always writes, and a key of
/// the wrong type — each named by its journal line, its kind and where in the
/// payload the schema refused it.
#[test]
fn a_journal_record_departing_from_its_kinds_schema_is_refused() {
    let serving = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
        fixture_run::driven_on_this_host(root, fixture_run::RUN_ID, 0x7FFF_FFF0);
    });
    let dir = serving.run_dir(fixture_run::RUN_ID);
    let journal = dir.join("events.jsonl");
    let conforming = fs::read_to_string(&journal).expect("the journal");
    assert_eq!(
        journal_schema::departures(&serving.runs_root()),
        Vec::<String>::new(),
        "the settled fixture conforms as written"
    );

    let deferred = onepipeline::event::PipelineKind::ConcurrentDeferred.as_str();
    fixture_run::append(
        &dir,
        deferred,
        json!({
            "launching": fixture_run::RUN_ID,
            // `dependents` missing: the engine writes it on every holder.
            "holders": [{
                "identity": "github.com/nickderobertis/onepipeline-ui",
                "session": "a-holding-session",
                "owner_pid": 4242,
                "run": fixture_run::OTHER_RUN_ID,
                "node": "contract-interface",
                "dependency": format!("run:{}#contract-interface", fixture_run::OTHER_RUN_ID),
            }],
        }),
    );
    let settled = onepipeline::event::PipelineKind::NodeSettled.as_str();
    fixture_run::append(&dir, settled, json!({ "status": 7 }));
    let planted = conforming.lines().count();

    let found = journal_schema::departures(&serving.runs_root());
    assert_eq!(found.len(), 2, "{found:#?}");
    let first = format!("events.jsonl:{}: {deferred}: ", planted + 1);
    assert!(found[0].contains(&first), "{found:#?}");
    assert!(found[0].contains("dependents"), "{found:#?}");
    let second = format!("events.jsonl:{}: {settled}: ", planted + 2);
    assert!(found[1].contains(&second), "{found:#?}");
    assert!(found[1].contains("/status"), "{found:#?}");

    // And the journey holding them fails, rather than only listing them.
    let refused =
        std::panic::catch_unwind(|| journal_schema::assert_conforms(&serving.runs_root()));
    assert!(refused.is_err(), "a departing record passed the check");

    // Put back as the fixture wrote it, so this journey's own server leaves a
    // root that conforms when it stops.
    fs::write(&journal, conforming).expect("restore the journal");
}

/// onevcs 0.37 opens a session continuing a branch whose base conflicts with
/// it by leaving the merge in progress for the worker to conclude, and says so
/// on the `session-opened` it journals: an optional `conflict` naming the
/// unmerged paths, the base merged in and the branch's tip before it. No kind
/// is new and nothing here reads the key, so what this crate owes is that a
/// run carrying one is still read — its change noticed on the event route,
/// the record listed on its node's timeline, its branch still the node's
/// publication.
#[test]
fn a_session_opened_on_a_conflicted_merge_is_served_as_the_engine_journalled_it() {
    let serving = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
    });
    let run = fixture_run::RUN_ID;
    let node = fixture_run::NODE_ID;
    let branch = "nick/184/a-continued-branch";
    let mut stream = http::stream(
        serving.address,
        &format!("/api/v2/events?run_id={run}"),
        None,
    );
    assert_eq!(stream.next_frame().expect("a snapshot").event, "snapshot");
    let initial = stream.next_frame().expect("the run's existing activity");
    assert_eq!(initial.event, "activity.changed");
    assert!(initial.json()["activity"][0]["event_id"].is_string());

    // The object is onevcs's own type, serialized as that library writes it,
    // so a field it renames fails here rather than in a copy of its spelling.
    let conflict = onevcs::OpenConflict {
        paths: vec!["Cargo.lock".into(), "src/payload.rs".into()],
        base_commit: "1f0c3a9d2b7e4c5a6f8e9d0c1b2a3f4e5d6c7b8a".into(),
        branch_tip: "9e8d7c6b5a4f3e2d1c0b9a8f7e6d5c4b3a2f1e0d".into(),
    };
    let opened = json!({
        "token": "a-vcs-session-token",
        "identity": "github.com/nickderobertis/onepipeline-ui",
        "branch": branch,
        "base": "main",
        "worktree": "/a/recorded/worktree",
        "clone": "/a/recorded/clone",
        "conflict": serde_json::to_value(&conflict).expect("serialize the conflict"),
    });
    let kind = serde_json::to_value(onevcs::EventKind::SessionOpened).expect("a kind serializes");
    let kind = kind.as_str().expect("a kind serializes as its wire string");
    fixture_run::append_relayed(
        &serving.run_dir(run),
        "vcs",
        kind,
        json!({ "run_id": run, "node": node }),
        opened,
    );

    // The event route notices the run moved, rather than refusing the record.
    let changed = stream.next_frame().expect("the stream stayed open");
    assert_eq!(changed.event, "run.changed", "{}", changed.data);
    assert_eq!(changed.json()["run_id"], json!(run));

    // The timeline lists it on the node, and the run still reads.
    let timeline = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/timeline?scope=run"),
    );
    assert_eq!(timeline.status, 200, "{}", timeline.body);
    let timeline = timeline.json();
    assert!(
        events_on(&timeline)
            .iter()
            .any(|event| event["kind"] == json!(kind) && event["node_id"] == json!(node)),
        "the timeline lists no {kind} for the node: {timeline}"
    );
    let detail = http::get(serving.address, &format!("/api/v2/runs/{run}"));
    assert_eq!(detail.status, 200, "{}", detail.body);
}

/// A note asking for the running turn to be left to end, bounded by a delivery
/// timeout, sent through the engine's own reply over a run nothing is driving,
/// is carried to the node's next dispatch — and the timeline serves that as the
/// delivery it was, with no turn to speak of.
#[test]
fn a_turn_end_note_carried_to_the_next_dispatch_is_served_as_the_delivery_it_was() {
    let serving = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
    });
    let run = fixture_run::RUN_ID;
    let root = serving.runs_root();
    let post = |commands: Value| {
        engine_reply(
            &root,
            run,
            None,
            &json!({ "version": 3, "commands": commands }).to_string(),
        )
    };

    // A node no dispatch has reached, for the note to be owed to.
    post(json!([{
        "op": "add",
        "node": {
            "id": "extra",
            "persona": "engineer",
            "task": "## What\ndo more\n\n## Acceptance criteria\n\n- more is done",
        },
    }]))
    .expect("the engine applies the add");

    let note = json!({
        "op": "note",
        "id": "extra",
        "addressee": "worker",
        "text": "and say which turn took it",
        "deliver": "turn-end",
        "delivery_timeout_seconds": 30,
    });
    let noted = post(json!([note])).expect("the engine applies the note");
    assert_eq!(noted["receipt"]["state"], json!("applied"), "{noted}");
    assert_eq!(noted["receipt"]["commands"], json!("applied"), "{noted}");

    // No turn was running to leave to end, so the engine carried it — and the
    // timeline serves that as the delivery it was, with no turn to speak of.
    let timeline = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/timeline?scope=run"),
    )
    .json();
    let carried: Vec<Value> = events_on(&timeline)
        .into_iter()
        .filter(|event| event["redirection"]["node_id"] == json!("extra"))
        .collect();
    assert_eq!(
        carried.len(),
        1,
        "one delivery for the one note: {timeline}"
    );
    assert_eq!(
        carried[0]["redirection"],
        json!({
            "reached": "carried",
            "delivered": false,
            "delivery": "deferred",
            "node_id": "extra",
        }),
        "{}",
        carried[0]
    );
    // A note nobody took back serves no withdrawal.
    assert!(
        !events_on(&timeline)
            .iter()
            .any(|event| event["kind"] == json!("note-withdrawn")),
        "{timeline}"
    );
}

/// A verdict naming a settled run's question is that question's ruling, and
/// never the run asking to complete. A host raises its end-of-run question on
/// the run's channel through the bus — non-blocking, because the run is not
/// held on it — and listens for the answer under its correlation; a manager
/// answers it through the engine's own reply with `{"completion": true, ...}`
/// under that correlation. The engine delivers the ruling to the listener
/// through the bus's binding and answers `delivered`, and this server serves no
/// `completion-requested` and the run as settled: the run already closed, and a
/// ruling on a question about it is not a request to close it again.
#[test]
fn a_correlated_verdict_on_a_settled_run_reaches_its_listener_and_requests_no_completion() {
    use onemessagebus::{Answer, AskOptions, Config, Layouts, QueueName, TransportKinds};
    use onepipeline::channel::layout::PlannerChannel;
    use onepipeline::channel::{source, Surface};
    use std::sync::Arc;

    let serving = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
    });
    let run = fixture_run::RUN_ID;
    let root = serving.runs_root();
    let state = || {
        http::get(serving.address, "/api/v2/runs?include_settled=true").json()["runs"][0]["state"]
            .clone()
    };
    assert_eq!(state(), json!("settled"), "the fixture is a settled run");

    // The question, raised through the bus over the run's own channel under the
    // layout the engine keeps it in, with a listener waiting on its answer.
    let channel = serving.runs_root().join(run).join("channel");
    let bus = Config::local(&channel, Some("planner-channel"))
        .with_transport_dir(&channel)
        .resolve(
            &Layouts::new().with(Arc::new(PlannerChannel)),
            &TransportKinds::builtin(),
        )
        .expect("the run's channel bus");
    let pending = bus
        .ask::<Surface, Value>(
            &QueueName::try_from("surfaces").expect("the surfaces queue"),
            Surface {
                domain: None,
                id: 0,
                kind: "planner-question".to_owned(),
                message: "the run settled: is its work complete?".to_owned(),
                source: source::PROPOSAL.to_owned(),
                blocking: false,
                queued_at: 1,
                workstream: None,
                abandoned: false,
                asker: None,
                correlation: None,
                declined_ruling: None,
            },
            AskOptions {
                blocking: false,
                asker: None,
                about: None,
            },
        )
        .expect("the question is raised");
    let correlation = pending.correlation().to_string();
    let listener = std::thread::spawn(move || pending.wait(Duration::from_secs(60)));

    // The ruling, under the question's correlation, through the engine's reply.
    let answered = engine_reply(
        &root,
        run,
        Some(&correlation),
        r#"{"version":2,"completion":true,"reason":"the work is done"}"#,
    )
    .expect("the engine delivers the ruling");
    assert_eq!(
        answered["receipt"]["state"],
        json!("delivered"),
        "{answered}"
    );
    assert_eq!(
        answered["receipt"]["verdict"],
        json!("delivered"),
        "{answered}"
    );

    let Answer::Reply(ruling) = listener.join().expect("the listener") else {
        panic!("the listener was not handed the ruling");
    };
    assert_eq!(ruling["reply"]["completion"], json!(true), "{ruling}");
    assert_eq!(
        ruling["reply"]["reason"],
        json!("the work is done"),
        "{ruling}"
    );

    // And the run was not asked to complete: its journal holds no completion
    // request, and it reads as settled as it did before.
    let timeline = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/timeline?scope=run"),
    )
    .json();
    assert!(
        !events_on(&timeline)
            .iter()
            .any(|event| event["kind"] == json!("completion-requested")),
        "a ruling on the run's question was journalled as its completion request: {timeline}"
    );
    assert_eq!(state(), json!("settled"));
}

/// A ready human action the engine's own `attest` completed over a run nothing
/// is driving is served done, with the attestation on the timeline.
#[test]
fn an_attestation_completes_a_ready_human_action() {
    let serving = Serving::start(|root| {
        fixture_run::write_live(root, fixture_run::RUN_ID);
    });
    let run = fixture_run::RUN_ID;
    let root = serving.runs_root();

    // The ready human action the live run holds, attested: the receipt, and
    // the decision gone from the graph.
    let before = http::get(serving.address, &format!("/api/v2/runs/{run}")).json();
    assert!(
        before["graph"]["decisions"]
            .as_array()
            .expect("decisions")
            .iter()
            .any(|decision| decision["id"] == json!(fixture_run::SIGNOFF_NODE_ID)),
        "{before}"
    );
    let attested = engine_attest(&root, run, fixture_run::SIGNOFF_NODE_ID)
        .expect("the engine attests the ready action");
    assert_eq!(attested["receipt"]["state"], json!("applied"), "{attested}");
    // Applied by the call itself, because nothing is driving the run: the
    // engine's own fold now settles the action, and the run's record says who
    // attested what. The decision's *clearing* is the driver's to journal on
    // its next pass — `an_adoption_retains_this_binary_and_the_driver_outlives_the_server`
    // drives that half — so what a driverless run shows here is the
    // attestation and the node's status as the engine folds it.
    let status = http::get(serving.address, &format!("/api/v2/runs/{run}/status")).json();
    assert_eq!(
        status["node_status"][fixture_run::SIGNOFF_NODE_ID],
        json!("done"),
        "{status}"
    );
    let timeline = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/timeline?scope=run"),
    )
    .json();
    assert!(
        events_on(&timeline)
            .iter()
            .any(|event| event["kind"] == json!("human-attested")),
        "{timeline}"
    );
}

/// A human approval already waiting for its attestation can still be put
/// behind more work. The engine this binary links takes a `reparent` of a
/// waiting, unattested `kind: human` node through its own reply and clears
/// its recorded wait, so the approval re-derives from its new prerequisites:
/// behind a node nothing has started, the run's status no longer offers it for
/// attestation, and an attestation of it is refused.
#[test]
fn a_waiting_approval_reparented_onto_unfinished_work_is_no_longer_offered_for_attestation() {
    let serving = Serving::start(|root| {
        fixture_run::write_waiting_approval(root, fixture_run::RUN_ID, root);
    });
    let run = fixture_run::RUN_ID;
    let root = serving.runs_root();
    let status = || http::get(serving.address, &format!("/api/v2/runs/{run}/status")).json();
    let signoff = fixture_run::APPROVAL_NODE_ID;
    let docs = fixture_run::UNSTARTED_NODE_ID;

    let before = status();
    assert_eq!(before["node_status"][signoff], json!("waiting"), "{before}");
    assert_eq!(before["node_status"][docs], json!("ready"), "{before}");

    // An attestation and a reparent of the same approval in one envelope is
    // refused whole, and the approval is left waiting as it was.
    let both = engine_reply(
        &root,
        run,
        None,
        &json!({
            "version": 2,
            "commands": [
                { "op": "attest", "ref": signoff },
                { "op": "reparent", "id": signoff, "deps": [docs] },
            ],
        })
        .to_string(),
    )
    .expect_err("the engine refuses the pair");
    assert!(both.contains("already started"), "{both}");
    assert_eq!(status()["node_status"][signoff], json!("waiting"));

    // The reparent alone, onto the node nothing has started: applied by the reply
    // itself, because nothing is driving the run.
    let reparented = engine_reply(
        &root,
        run,
        None,
        &json!({
            "version": 2,
            "commands": [{ "op": "reparent", "id": signoff, "deps": [docs] }],
        })
        .to_string(),
    )
    .expect("the engine applies the reparent");
    assert_eq!(
        reparented["receipt"]["state"],
        json!("applied"),
        "{reparented}"
    );

    let after = status();
    assert_eq!(
        after["node_status"][signoff],
        json!("pending"),
        "the approval re-derives from its new prerequisite rather than waiting: {after}"
    );
    let detail = http::get(serving.address, &format!("/api/v2/runs/{run}")).json();
    let task = detail["graph"]["plan"]["tasks"]
        .as_array()
        .expect("the plan's tasks")
        .iter()
        .find(|task| task["id"] == json!(signoff))
        .cloned()
        .expect("the approval is still in the plan");
    assert_eq!(task["deps"], json!([docs]), "{task}");

    // So nothing is waiting on it to attest any more.
    engine_attest(&root, run, signoff).expect_err("nothing waits on the approval");
    assert_eq!(status()["node_status"][signoff], json!("pending"));
}

#[test]
fn a_stop_is_judged_by_the_acting_session() {
    let run = fixture_run::RUN_ID;
    let stop = format!("/api/v2/runs/{run}/stop");

    // A stranger's server: refused, naming the owner as the engine names it —
    // the launcher and a digest, never the session itself.
    let stranger = Serving::start_as(
        |root| {
            fixture_run::write(root, fixture_run::RUN_ID);
        },
        STRANGER,
    );
    let refused = http::post(stranger.address, &stop, "");
    assert_eq!(refused.status, 409, "{}", refused.body);
    let refused = refused.json();
    assert_eq!(refused["error"]["code"], json!("not_owner"));
    let owner = refused["error"]["message"].as_str().expect("the refusal");
    assert!(owner.contains("[claude-code:"), "{owner}");
    assert!(
        !owner.contains(fixture_run::SESSION),
        "the raw session is never served: {owner}"
    );
    // Forced: the owner is named, and the run is stopped anyway — journalled
    // forced, as `onepipeline stop --force` journals it.
    let forced = http::post(stranger.address, &stop, r#"{"force": true}"#);
    assert_eq!(forced.status, 200, "{}", forced.body);
    let forced = forced.json();
    assert_enveloped(&forced);
    assert_eq!(forced["stopped"], json!(true));
    assert_eq!(forced["forced"], json!(true));
    assert!(
        forced["owner"]
            .as_str()
            .is_some_and(|owner| owner.starts_with("[claude-code:")),
        "{forced}"
    );
    let timeline = http::get(
        stranger.address,
        &format!("/api/v2/runs/{run}/timeline?scope=run"),
    )
    .json();
    let stopped: Vec<Value> = events_on(&timeline)
        .into_iter()
        .filter(|event| event["kind"] == json!("run-stopped"))
        .collect();
    assert_eq!(stopped.len(), 1, "{timeline}");
    let row =
        http::get(stranger.address, "/api/v2/runs?include_settled=true").json()["runs"][0].clone();
    assert_eq!(row["phase"], json!("finished"), "{row}");

    // The owner's own server, named on the command line: stopped, not forced.
    let owner = Serving::start_as(
        |root| {
            fixture_run::write(root, fixture_run::RUN_ID);
        },
        fixture_run::SESSION,
    );
    let stopped = http::post(owner.address, &stop, "");
    assert_eq!(stopped.status, 200, "{}", stopped.body);
    let stopped = stopped.json();
    assert_eq!(stopped["forced"], json!(false));
    assert_eq!(stopped["owner"], json!("[mine]"));
    assert_eq!(stopped["teardown"], json!("elsewhere"));

    // The same session from the environment the engine's own CLI reads, with
    // no flag: the same answer.
    let inherited = Serving::start_with_env(
        |root| {
            fixture_run::write(root, fixture_run::RUN_ID);
        },
        &[(onepipeline_ui::cli::SESSION_ENV, fixture_run::SESSION)],
    );
    let stopped = http::post(inherited.address, &stop, "");
    assert_eq!(stopped.status, 200, "{}", stopped.body);
    assert_eq!(stopped.json()["forced"], json!(false));

    // An unattributed server owns nothing, so it is refused every stop it does
    // not force.
    let nobody = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
    });
    let refused = http::post(nobody.address, &stop, "");
    assert_eq!(refused.status, 409, "{}", refused.body);
    assert_eq!(refused.json()["error"]["code"], json!("not_owner"));
    let forced = http::post(nobody.address, &stop, r#"{"force": true}"#);
    assert_eq!(forced.status, 200, "{}", forced.body);
    assert_eq!(forced.json()["forced"], json!(true));
    // And a body that is not the shape is refused before the engine is asked.
    let shapeless = http::post(nobody.address, &stop, r#"{"force": "yes"}"#);
    assert_eq!(shapeless.status, 422, "{}", shapeless.body);
    assert_eq!(shapeless.json()["error"]["code"], json!("invalid_request"));
}

#[test]
fn a_run_lists_scratch_reclamation_and_declared_maintenance_as_the_engine_wrote_them() {
    // The linked engine reclaims a run's scratch when it succeeds or is
    // discarded and keeps it otherwise, and journals its pool maintenance as
    // `onevcs`'s own report — whose slots now carry the disk they held around the
    // command, and whose identities can answer that their declaration could not
    // be read. The timeline lists each of those records in the shape the
    // contract gives every event, which carries no record's payload; what holds
    // the payloads to what the engine writes is the schema it publishes for each
    // kind.
    let ran = onevcs::IdentityOutcome::Slots(vec![onevcs::SlotMaintenance {
        number: 1,
        outcome: onevcs::SlotOutcome::Ran {
            outcome: onevcs::MaintenanceOutcome::Succeeded,
            duration_ms: 4_210,
            log: None,
            disk: Some(onevcs::SlotDisk {
                before_bytes: 9_663_676_416,
                after_bytes: 2_147_483_648,
            }),
        },
    }]);
    let unreadable = onevcs::IdentityOutcome::MaintenanceUnreadable {
        reason: "onevcs.toml: [pool.maintain] command must not be empty".to_owned(),
    };
    let removed = json!({
        "trigger": "success",
        "dirs": 2,
        "bytes": 1_073_741_824_u64,
        "failed": [{
            "path": "/scratch/run-20260807-d4e5f6/announce",
            "error": "Permission denied (os error 13)",
        }],
    });
    let retained = json!({
        "ending": "failed",
        "dirs": [
            { "path": "/scratch/run-20260807-d4e5f6/write-page", "bytes": 524_288 },
            { "path": "/scratch/run-20260807-d4e5f6/review", "bytes": 4_096 },
        ],
        "total_bytes": 528_384,
    });
    let maintained = json!({
        "started_at": "2026-08-07T12:00:50Z",
        "identities": [
            {
                "identity": "github.com-nickderobertis-onepipeline-ui",
                "every": "1d",
                "outcome": serde_json::to_value(&ran).expect("an outcome serializes"),
            },
            {
                "identity": "github.com-nickderobertis-onevcs",
                "every": "1d",
                "outcome": serde_json::to_value(&unreadable).expect("an outcome serializes"),
            },
        ],
    });
    // The wire spelling `onevcs` gives the two changed outcomes, so the journey
    // fails here rather than passing on a spelling nobody writes.
    assert_eq!(
        maintained["identities"][0]["outcome"]["slots"][0]["outcome"]["ran"]["disk"],
        json!({ "before_bytes": 9_663_676_416_u64, "after_bytes": 2_147_483_648_u64 }),
    );
    assert_eq!(
        maintained["identities"][1]["outcome"],
        json!({ "maintenance-unreadable": {
            "reason": "onevcs.toml: [pool.maintain] command must not be empty",
        } }),
    );
    let run = fixture_run::OTHER_RUN_ID;
    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, run);
        fixture_run::append(&dir, "pool-maintenance", maintained.clone());
        fixture_run::append(&dir, "scratch-retained", retained.clone());
        fixture_run::append(&dir, "scratch-removed", removed.clone());
    });

    // The timeline lists each record by its kind, in the event shape the
    // contract states, which carries no record's payload.
    let timeline = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/timeline?scope=run"),
    );
    assert_eq!(timeline.status, 200, "{}", timeline.body);
    let body = timeline.json();
    let kinds = ["pool-maintenance", "scratch-retained", "scratch-removed"];
    for kind in kinds {
        let listed = relayed(&body, kind);
        assert_eq!(listed.len(), 1, "one {kind} on the run timeline: {body}");
        assert!(listed[0].get("payload").is_none(), "{}", listed[0]);
    }
    let detail = http::get(serving.address, &format!("/api/v2/runs/{run}"));
    assert_eq!(detail.status, 200, "{}", detail.body);
    assert_eq!(
        detail.json()["run"]["last_event"],
        json!("scratch-removed"),
        "{}",
        detail.body
    );
    journal_schema::assert_conforms(&serving.runs_root());
    // And that check reads the new kinds rather than passing them unread: an
    // ending the engine never writes is refused, naming the record.
    let journal = serving.run_dir(run).join("events.jsonl");
    let conforming = fs::read_to_string(&journal).expect("read the journal");
    fixture_run::append(
        &serving.run_dir(run),
        "scratch-retained",
        json!({ "ending": "succeeded", "dirs": [], "total_bytes": 0 }),
    );
    let found = journal_schema::departures(&serving.runs_root());
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].contains(": scratch-retained: "), "{found:#?}");
    assert!(found[0].contains("ending"), "{found:#?}");
    // Put back as written, so the root this server leaves conforms when it stops.
    fs::write(&journal, conforming).expect("restore the journal");
}

/// A process that outlives the shell that started it, so that nothing in this
/// test is its parent: `init` reaps it the moment a teardown ends it, which is
/// what a dispatch whose driver has gone looks like to the host.
#[cfg(target_os = "linux")]
struct Orphan(u32);

#[cfg(target_os = "linux")]
impl Orphan {
    fn start() -> Self {
        let said = std::process::Command::new("sh")
            .args(["-c", "sleep 300 >/dev/null 2>&1 & echo $!"])
            .output()
            .expect("sh runs");
        let pid: u32 = String::from_utf8_lossy(&said.stdout)
            .trim()
            .parse()
            .expect("the orphan's pid");
        Self(pid)
    }

    /// Its start token as the kernel records it, in the spelling a dispatch
    /// registry entry carries on Linux: the start time `/proc/PID/stat` gives.
    fn started(&self) -> String {
        let stat = fs::read_to_string(format!("/proc/{}/stat", self.0)).expect("its stat");
        let ticks = stat
            .rsplit_once(')')
            .and_then(|(_, rest)| rest.split_whitespace().nth(19))
            .expect("the start time");
        format!("linux-proc-stat:{ticks}")
    }

    fn alive(&self) -> bool {
        Path::new(&format!("/proc/{}", self.0)).exists()
    }
}

#[cfg(target_os = "linux")]
impl Drop for Orphan {
    fn drop(&mut self) {
        if self.alive() {
            // This test started it; it is the one process the test may end.
            let _ = std::process::Command::new("kill")
                .arg(self.0.to_string())
                .status();
        }
    }
}

#[test]
fn the_acting_sessions_key_is_the_one_its_own_runs_rows_carry() {
    let build = |root: &Path| {
        fixture_run::write(root, fixture_run::RUN_ID);
        fixture_run::write(root, fixture_run::OTHER_RUN_ID);
        fixture_run::launched_by(
            root,
            fixture_run::OTHER_RUN_ID,
            "codex",
            fixture_run::LIVE_SESSION,
        );
    };
    let serving = Serving::start_as(build, fixture_run::SESSION);
    let unwatched = http::get(serving.address, "/api/v2/unwatched").json();
    let key = unwatched["session_key"]
        .as_str()
        .unwrap_or_else(|| panic!("the acting session's key: {unwatched}"));
    assert!(
        !key.contains(fixture_run::SESSION),
        "the raw session is never served: {key}"
    );
    // A client reading the run list tells this session's run from another's
    // by that key, which is the key the rows name their launcher's session by.
    let rows = http::get(serving.address, "/api/v2/runs?include_settled=true").json();
    let key_of = |run: &str| {
        rows["runs"]
            .as_array()
            .expect("the rows")
            .iter()
            .find(|row| row["run_id"] == json!(run))
            .and_then(|row| row["launch"]["session_key"].as_str())
            .unwrap_or_else(|| panic!("{run} names its session: {rows}"))
            .to_owned()
    };
    assert_eq!(key_of(fixture_run::RUN_ID), key, "{rows}");
    assert_ne!(key_of(fixture_run::OTHER_RUN_ID), key, "{rows}");

    // An unattributed server owns no run, and names no session.
    let nobody = Serving::start(build);
    let unwatched = http::get(nobody.address, "/api/v2/unwatched").json();
    assert!(unwatched.get("session_key").is_none(), "{unwatched}");
}

// llmlint: ignore-block[e2e_not_mocked] the one process stood in for from here to the end
// of the journey below is the paid model turn: the `oneharness run` onejudge spawns per side
// per turn, at the `ONEAGENTGRAPH_ONEHARNESS_BIN` seam `oneagentgraph` resolves it through.
// A real one bills a provider and answers differently each time, so no turn could be held
// open on cue; the server, the adopted driver, the member and the conversation above it are
// all real, and every document the stand-in prints is serialized by the linked
// `oneharness_core` that declares it — the same cut the engine's own note journeys make.
// llmlint: ignore-block[tests_mirror_real_usage] the files the journey writes into
// `harness-double` are the stand-in model turn's own pacing — when the paid turn would have
// produced its next tool call and its end — which no product surface decides, because a
// real model decides it. The one read below the API is the member's note spool, the only
// place "offered to the conversation and not yet taken" exists: nothing the server serves
// distinguishes a note waiting there from one still queued, and the assertion is about the
// first. Everything the journey claims about the run is read off the served routes.
/// The note a manager sends into the adopted run's live conversation.
#[cfg(unix)]
const HELD_TURN_NOTE: &str = "the reviewer asked for a smaller diff; stop editing src/old.rs";

/// How onejudge opens the prompt it hands its supervisor side, which is how the
/// `oneharness` double below tells the decision that ends a conversation from
/// the verdict over it. onejudge composes that prompt privately and declares no
/// constant for it, so an opening it stops writing is a member this journey
/// sees die rather than a double that quietly answers the wrong question.
#[cfg(unix)]
const SUPERVISOR_OPENING: &str = "You are the simulated USER and completion supervisor";

/// One `oneharness run` report, in the linked `oneharness_core`'s own types:
/// one answered turn saying `said`, carrying `events` where the side streams.
#[cfg(unix)]
fn harness_report(
    said: &str,
    events: Option<Vec<oneharness_core::domain::events::ActionEvent>>,
) -> oneharness_core::domain::report::RunReport {
    use oneharness_core::domain::mode::PermissionMode;
    use oneharness_core::domain::report::{OutputFormat, RunReport, RunResult, Status};
    use oneharness_core::domain::signals::Usage;
    RunReport {
        schema_version: oneharness_core::domain::report::SCHEMA_VERSION.into(),
        oneharness_version: "0.0.0-double".into(),
        prompt: String::new(),
        model: None,
        models: None,
        resume: None,
        fork: false,
        session: None,
        permission_mode: PermissionMode::Bypass,
        bypass_permissions: true,
        dry_run: false,
        schema: None,
        schema_max_retries: None,
        batch: None,
        fallback: None,
        mock_rules: None,
        spy_file: None,
        history_file: None,
        config_files: Vec::new(),
        control: None,
        results: vec![RunResult {
            domain: None,
            skills_invoked: None,
            text_chars: None,
            harness: "claude-code".into(),
            variant: None,
            harness_id: "claude-code".into(),
            bin: "claude".into(),
            available: true,
            status: Status::Ok,
            prompt: None,
            model: None,
            observed_model: None,
            exit_code: Some(0),
            duration_ms: Some(1),
            telemetry: None,
            command: vec!["claude".into()],
            output_format: OutputFormat::StreamJson,
            text: Some(said.into()),
            text_source: Some("json:result".into()),
            usage: Usage {
                input_tokens: Some(1),
                output_tokens: Some(1),
                cache_read_tokens: None,
                cache_write_tokens: None,
                cost_usd: None,
            },
            usage_source: Some("json".into()),
            calls: None,
            diagnostics: Vec::new(),
            overlay_env: std::collections::BTreeMap::new(),
            overlay_timings: None,
            codex_reindex: None,
            skills: Vec::new(),
            session_id: Some("double-session".into()),
            events,
            events_source: Some("json".into()),
            structured: None,
            schema_valid: None,
            schema_attempts: None,
            schema_error: None,
            failure_kind: None,
            failure_kind_source: None,
            work: None,
            stdout: String::new(),
            stderr: String::new(),
            error: None,
        }],
    }
}

/// One tool call and the observation answering it, at `index` and the next.
#[cfg(unix)]
fn harness_step(index: usize, command: &str) -> [oneharness_core::domain::events::ActionEvent; 2] {
    use oneharness_core::domain::events::ActionEvent;
    let call = ActionEvent {
        category: None,
        chars: None,
        kind: "tool_call".into(),
        name: Some("bash".into()),
        input: Some(json!({ "command": command })),
        output: None,
        index,
        tool_call_id: Some(format!("toolu_{index}")),
        started_at: None,
        finished_at: None,
        duration_ms: None,
        status: None,
        timing_source: None,
    };
    let observation = ActionEvent {
        category: None,
        chars: None,
        kind: "tool_result".into(),
        name: None,
        input: None,
        output: Some("ran".into()),
        index: index + 1,
        tool_call_id: Some(format!("toolu_{index}")),
        started_at: None,
        finished_at: None,
        duration_ms: None,
        status: None,
        timing_source: None,
    };
    [call, observation]
}

/// Install the `oneharness` a two-party member's turns spawn, standing in for
/// the paid model turn and nothing above it, and answer with its path.
///
/// onejudge decides every turn, composes both prompts, parses both answers and
/// settles the member; this answers each `oneharness run` it spawns with a
/// document the linked `oneharness_core` serialized. The agent side (the one
/// onejudge asks for `--events`) streams a tool call, and its **first** turn is
/// then held twice on files in `fakes`: at `turn.go` it streams a second tool
/// call and holds again, and at `turn.settle` it ends. `turn-N.opened` records
/// each agent turn as it opens. The judge side calls the work done and the
/// criterion met. Each hold gives up after two minutes, so a journey that failed
/// leaves no turn waiting on a release that will never come.
#[cfg(unix)]
fn install_held_harness(fakes: &Path) -> PathBuf {
    fs::create_dir_all(fakes).expect("the double's directory");
    let documents = held_harness();
    for (name, text) in documents["files"].as_object().expect("the double's files") {
        fs::write(fakes.join(name), text.as_str().expect("a file's text")).expect("a file");
    }
    let program = fakes.join("oneharness");
    fs::write(
        &program,
        documents["program"]
            .as_str()
            .expect("the double's program")
            .replace(HELD_HARNESS_FAKES, &fakes.display().to_string()),
    )
    .expect("the double");
    // Owner-only: the pinned CLI starts this journey's dispatch as this user.
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700))
            .expect("the double is executable");
    }
    program
}

/// The placeholder [`held_harness`]'s program names its directory by, which the
/// installer replaces with the directory it writes the double's files into.
#[cfg(unix)]
const HELD_HARNESS_FAKES: &str = "@FAKES@";

/// The browser tier's copy of [`held_harness`], which its held-turn journey
/// installs the way [`install_held_harness`] does.
#[cfg(unix)]
const HELD_HARNESS_FIXTURE: &str = "apps/dag-ui-e2e/fixtures/held-turn-harness.json";

/// Everything a held turn is dispatched over: the files of
/// [`write_two_party_node_scope_graph`]'s graph, and what
/// [`install_held_harness`] writes — each file the double reads, by name, and
/// its program with its directory left as [`HELD_HARNESS_FAKES`].
#[cfg(unix)]
fn held_harness() -> Value {
    use oneharness_core::domain::report::RunStreamEnvelope;
    let lines = |events: &[oneharness_core::domain::events::ActionEvent]| {
        events
            .iter()
            .map(|event| {
                format!(
                    "{}\n",
                    serde_json::to_string(&RunStreamEnvelope::Event {
                        event: event.clone()
                    })
                    .expect("an event line")
                )
            })
            .collect::<String>()
    };
    let opening = harness_step(0, "cargo build");
    let held = harness_step(2, "cargo test");
    let mut events = opening.to_vec();
    events.extend(held.clone());
    let result = format!(
        "{}\n",
        serde_json::to_string(&RunStreamEnvelope::Result {
            report: harness_report("Built the change.", Some(events)),
        })
        .expect("the result line")
    );
    let supervisor = serde_json::to_string(&harness_report(
        &json!({ "completion": true, "reason": "the turn did what the task asked" }).to_string(),
        None,
    ))
    .expect("the supervisor's report");
    let verdict = serde_json::to_string(&harness_report(
        &json!({ "value": true, "reason": "the turn did what the task asked" }).to_string(),
        None,
    ))
    .expect("the evaluator's report");
    let program = format!(
        r#"#!/bin/sh
fakes='{HELD_HARNESS_FAKES}'
hold() {{
  i=0
  while [ ! -f "$fakes/$1" ]; do
    i=$((i + 1))
    [ "$i" -gt 2400 ] && exit 1
    sleep 0.05
  done
}}
prompt=$(cat)
case " $* " in
*" --events "*)
  n=$(ls "$fakes" | grep -c '^turn-.*\.opened$')
  : > "$fakes/turn-$n.opened"
  cat "$fakes/agent-opening.ndjson"
  if [ "$n" -eq 0 ]; then
    hold turn.go
    cat "$fakes/agent-held.ndjson"
    hold turn.settle
  fi
  cat "$fakes/agent-result.ndjson"
  ;;
*)
  case "$prompt $*" in
  *'{SUPERVISOR_OPENING}'*) cat "$fakes/supervisor.json" ;;
  *) cat "$fakes/verdict.json" ;;
  esac
  ;;
esac
"#
    );
    // llmlint: ignore[least_privilege_grants] `mode` is a required field of a two-party
    // member, and `bypass` is the one approval mode oneagentgraph's contract names — there is
    // no narrower one to choose, and without the field no turn ever opens. What it grants is
    // handed to the stand-in `oneharness` above, which runs no tool at all.
    let node_scope = "version: 1\nname: node-scope\nmembers:\n  worker:\n    kind: onejudge\n    \
         base_config: ./onejudge.base.yaml\n    agent:\n      \
         oneharness_config: ./oneharness.toml\n    judge:\n      \
         oneharness_config: ./oneharness.toml\n    mode: bypass\n";
    json!({
        "graph": {
            "oneharness.toml": "run_mode = \"fallback\"\nharnesses = [\"claude-code\"]\n",
            "onejudge.base.yaml": "system_prompt: Do the work.\nuser:\n  persona: Review it.\n  \
                done_when: the original task is complete\n  max_turns: 12\n",
            "node-scope.yaml": node_scope,
        },
        "placeholder": HELD_HARNESS_FAKES,
        "program": program,
        "files": {
            "agent-opening.ndjson": lines(&opening),
            "agent-held.ndjson": lines(&held),
            "agent-result.ndjson": result,
            "supervisor.json": supervisor,
            "verdict.json": verdict,
        },
    })
}

/// **The browser tier holds a turn with this suite's double.** Its held-turn
/// journey installs [`HELD_HARNESS_FIXTURE`] rather than writing an `oneharness`
/// of its own, so the document is what the linked `oneharness_core` serializes
/// and onejudge reads here; rewritten with `UPDATE_CONTRACT_FIXTURES` set.
#[cfg(unix)]
#[test]
fn the_browser_tiers_held_turn_double_is_the_one_this_suite_holds_turns_with() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(HELD_HARNESS_FIXTURE);
    let rendered = format!(
        "{}\n",
        serde_json::to_string_pretty(&held_harness()).expect("serialize")
    );
    if std::env::var_os("UPDATE_CONTRACT_FIXTURES").is_some() {
        fs::write(&path, &rendered).expect("rewrite the browser tier's double");
        return;
    }
    assert!(
        fs::read_to_string(&path).unwrap_or_default() == rendered,
        "{HELD_HARNESS_FIXTURE} is not this suite's held-turn double — re-run with \
         UPDATE_CONTRACT_FIXTURES=1 to accept the change deliberately"
    );
}

/// The node-scope graph a dispatch of [`fixture_run::write_awaiting_dispatch`]'s
/// node runs: one **two-party** (`kind: onejudge`) member, as the shipped graph's
/// is, because a live note is delivered into a conversation and only a two-party
/// member has one. Both sides name one identity chain, and each turn either side
/// takes is one `oneharness run` of whatever `ONEAGENTGRAPH_ONEHARNESS_BIN` names.
#[cfg(unix)]
fn write_two_party_node_scope_graph(dir: &Path) -> PathBuf {
    for (name, text) in held_harness()["graph"]
        .as_object()
        .expect("the graph's files")
    {
        fs::write(dir.join(name), text.as_str().expect("a file's text")).expect("a graph file");
    }
    dir.join("node-scope.yaml")
}

/// The notes a conversation's spool holds that it has not answered yet.
///
/// Where `oneagentgraph` puts a note it has been handed: `<id>.offer.json` until
/// the conversation's courier takes it, `<id>.taken.json` from then, and
/// `<id>.answer.json` beside it once the conversation has said what became of
/// it. A note counted here is one the run offered and is still waiting on.
#[cfg(unix)]
fn notes_awaiting_an_answer(state: &Path) -> usize {
    fn walk(dir: &Path, found: &mut usize) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, found);
                continue;
            }
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let Some(id) = name
                .strip_suffix(".taken.json")
                .or_else(|| name.strip_suffix(".offer.json"))
            else {
                continue;
            };
            if dir.ends_with("notes") && !dir.join(format!("{id}.answer.json")).exists() {
                *found += 1;
            }
        }
    }
    let mut found = 0;
    walk(state, &mut found);
    found
}

/// A note sent through the pinned CLI's `reply` into a run driven by the pinned CLI
/// waits on the held turn it was offered to **without stopping the run**. The
/// envelope is answered at hand-off with the note `queued`, and the engine
/// delivers the note off the run's single writer, so while the turn has not
/// taken it the run goes on journalling that turn's work, its member's liveness
/// goes on advancing, and every read goes on serving the run as live. Once the turn ends and the conversation
/// takes the note, the delivery is recorded and the run settles.
///
/// Nothing is stood in for but the paid model turn: the server, the adopted
/// driver, `oneagentgraph`'s two-party member and onejudge's conversation are
/// all real, and the `oneharness` that conversation spawns per side per turn is
/// [`install_held_harness`]'s. An engine whose writer waits on the note itself
/// journals nothing from the moment the note is offered until the turn ends, and
/// fails the wait for the turn's further work.
// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] these read journeys produce records with the pinned engine CLI already provisioned by this tier, then query the real read API. They need only that existing setup and local files; no additional host prerequisite or reusable expensive setup belongs behind another project edge.
#[cfg(unix)]
#[test]
fn a_note_waiting_on_an_adopted_runs_held_turn_leaves_the_run_journalling_and_live() {
    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    let run = fixture_run::RUN_ID;
    let node = fixture_run::DISPATCH_NODE_ID;
    let graph = write_two_party_node_scope_graph(&dir);
    fixture_run::write_awaiting_dispatch_with_persona(&root, run, &dir, &graph);
    let fakes = dir.join("harness-double");
    let harness = install_held_harness(&fakes);
    let state = dir.join("oneagentgraph-state");
    let scratch = dir.join("scratch");
    fs::create_dir_all(&scratch).expect("a scratch directory");
    // What this suite's own dispatch exported for *its* harness, graph and run —
    // a leaked value would hand the adopted driver's member somebody else's
    // scratch, history pointer or harness selection.
    let inherited: Vec<String> = std::env::vars()
        .map(|(name, _)| name)
        .filter(|name| {
            ["ONEPIPELINE_", "ONEAGENTGRAPH_", "ONEHARNESS_"]
                .iter()
                .any(|prefix| name.starts_with(prefix))
        })
        .collect();
    let serving = Serving::start_in_as_with_env_removing(
        workspace,
        fixture_run::SESSION,
        &[
            (
                "ONEAGENTGRAPH_ONEHARNESS_BIN",
                &harness.display().to_string(),
            ),
            ("ONEAGENTGRAPH_STATE_DIR", &state.display().to_string()),
            // Short, so the member heartbeats every couple of seconds and its
            // liveness has somewhere to go while the note waits.
            ("ONEAGENTGRAPH_HEARTBEAT_TIMEOUT", "8"),
            (
                "ONEPIPELINE_NODE_SCRATCH_DIR",
                &scratch.display().to_string(),
            ),
            // Longer than the hold, so the reply's answer is the conversation's
            // rather than a wait that gave up.
            ("ONEPIPELINE_REPLY_TIMEOUT_SECONDS", "120"),
            // Where the dispatch runs and where its turns keep their history,
            // as `an_adopted_dispatch_runs_under_the_harness_its_configs_parent_names`
            // names them: this workspace's, never the checkout's or the host's.
            ("ONEPIPELINE_PROJECT_DIR", &dir.display().to_string()),
            (
                "XDG_STATE_HOME",
                &dir.join("xdg-state").display().to_string(),
            ),
        ],
        &inherited,
    );
    let address = serving.address;
    let detail = move || http::get(address, &format!("/api/v2/runs/{run}")).json();
    let journal = move || {
        events_on(&http::get(address, &format!("/api/v2/runs/{run}/timeline?scope=run")).json())
    };
    let count = move |kind: &str| {
        journal()
            .iter()
            .filter(|event| event["kind"] == json!(kind))
            .count()
    };

    let pid = serving.drive_fixture(run);
    let driver = RetainedDriver(pid);
    eventually("the adopted run's worker turn to open", || {
        fakes.join("turn-0.opened").exists()
    });

    // A note naming a node the plan does not have is refused at once, and
    // offered to nothing.
    let refusal = engine_reply(
        &root,
        run,
        None,
        &json!({
            "version": 2,
            "commands": [{
                "op": "note", "id": "no-such-node", "addressee": "worker",
                "text": HELD_TURN_NOTE,
            }],
        })
        .to_string(),
    )
    .expect_err("a note to no node is refused");
    assert!(refusal.contains("no node 'no-such-node'"), "{refusal}");
    assert_eq!(notes_awaiting_an_answer(&dir), 0);

    // The envelope is acknowledged with its note queued while delivery waits
    // on the held turn. Post beside the journey so a writer blocking on delivery
    // is caught by the journal and receipt checks below.
    let envelope = json!({
        "version": 3,
        "commands": [{ "op": "note", "id": node, "addressee": "worker", "deliver": "turn-end", "text": HELD_TURN_NOTE }],
    })
    .to_string();
    let replying_root = root.clone();
    let reply = std::thread::spawn(move || {
        cli_reply(
            &replying_root,
            run,
            &envelope,
            &[("ONEPIPELINE_REPLY_TIMEOUT_SECONDS", "120")],
        )
    });
    eventually("the note to wait in the conversation's spool", || {
        notes_awaiting_an_answer(&dir) == 1
    });
    let activity = count("turn-activity");
    // A member's liveness is kept beside the journal, in `liveness.json`, and is
    // read here the way every reader of the engine reads it: through the
    // engine's own fold of the run, never by parsing the file.
    let paths = onepipeline::views::RunPaths::under(&root, run);
    let alive = move || {
        onepipeline::views::RunView::open(&paths)
            .expect("the engine reads the adopted run")
            .state
            .activity
            .get(node)
            .and_then(|activity| activity.last_heartbeat_at)
    };
    eventually("the member's liveness to be recorded", || alive().is_some());
    let first_beat = alive();

    // The held turn goes on working, and its member's liveness goes on
    // advancing, while the note still waits on the turn to end — the work
    // reaching the run's journal, which a writer waiting on the note would have
    // held back.
    fs::write(fakes.join("turn.go"), "go").expect("release the turn's further work");
    eventually("the held turn's further work to reach the journal", || {
        count("turn-activity") > activity
    });
    eventually("the member's liveness to advance", || alive() > first_beat);
    let second_beat = alive();
    eventually("the member's liveness to go on advancing", || {
        alive() > second_beat
    });
    assert_eq!(
        count("member-heartbeat"),
        0,
        "this engine keeps a member's beats out of the journal"
    );
    assert_eq!(
        notes_awaiting_an_answer(&dir),
        1,
        "the conversation took the note before its turn ended, so nothing above was recorded \
         while one was waiting"
    );
    // onepipeline #1094 answers an envelope at receiver hand-off, not at delivery.
    // A v2 envelope has no deliver field and reads as live; v3 turn-end keeps
    // this turn held while proving that the queued reply has already finished.
    eventually(
        "the queued note's reply to finish before the turn ends",
        || reply.is_finished(),
    );
    let receipt = reply
        .join()
        .expect("the reply thread")
        .expect("the engine queues the note");
    assert_eq!(receipt["receipt"]["state"], json!("applied"), "{receipt}");
    assert_eq!(
        receipt["receipt"]["notes"][node],
        json!("queued"),
        "{receipt}"
    );
    let live = detail();
    assert_eq!(live["run"]["state"], json!("active"), "{live}");
    assert_eq!(
        live["graph"]["node_status"][node],
        json!("running"),
        "{live}"
    );
    assert_eq!(
        count("edit-committed"),
        0,
        "the note was recorded before it was taken"
    );

    // The turn ends, the conversation takes the note, and the run records the
    // delivery and settles.
    fs::write(fakes.join("turn.settle"), "go").expect("release the turn's end");
    // The driver records a presentation when it next reads the turn's stream
    // after the delivery, not before the receipt is answered.
    eventually("the note's presentation to be recorded", || {
        journal()
            .iter()
            .any(|event| event["kind"] == json!("note-shown"))
    });
    let raw: Vec<Value> = fs::read_to_string(root.join(run).join("events.jsonl"))
        .expect("the adopted run's journal")
        .lines()
        .map(|line| serde_json::from_str(line).expect("a journal envelope"))
        .collect();
    let operations: Vec<&Value> = raw
        .iter()
        .filter(|event| event["kind"] == json!("edit-committed"))
        .flat_map(|event| {
            event["payload"]["operations"]
                .as_array()
                .into_iter()
                .flatten()
        })
        .filter(|operation| {
            operation["kind"] == json!("note-delivered")
                && operation["text"] == json!(HELD_TURN_NOTE)
        })
        .collect();
    assert_eq!(
        operations.len(),
        1,
        "the note is delivered exactly once: {raw:?}"
    );
    assert_eq!(
        operations[0]["envelope"], receipt["receipt"]["reply"],
        "{}",
        operations[0]
    );
    assert_eq!(operations[0]["index"], json!(0), "{}", operations[0]);
    assert_eq!(
        operations[0]["turn"],
        json!("turn-end"),
        "{}",
        operations[0]
    );
    let recorded = journal();
    let delivered = recorded
        .iter()
        .position(|event| event["kind"] == json!("edit-committed"))
        .expect("the note's delivery was recorded");
    assert_eq!(
        recorded[delivered]["redirection"],
        json!({
            "reached": "worker",
            "turn": "turn-end",
            "delivered": true,
            "delivery": "live",
            "node_id": node,
        }),
        "{}",
        recorded[delivered]
    );
    // The timeline projects an edit as `{author, redirection}`; the engine's
    // command envelope id is not part of that projection.
    assert!(
        recorded[delivered].get("envelope").is_none(),
        "{}",
        recorded[delivered]
    );
    // And the envelope the driver claimed is answered rather than left claimed:
    // the channel holds no unclaimed command and one outcome, for that reply —
    // retaining its queued result after delivery, as #1094 requires.
    let channel = serde_json::to_value(
        onepipeline::verbs::channel(&run_paths(&root, run)).expect("the engine reads the queue"),
    )
    .expect("the queue serializes");
    assert_eq!(channel["commands"], json!([]), "{channel}");
    assert_eq!(
        channel["outcomes"],
        json!([{
            "id": receipt["receipt"]["reply"],
            "applied": true,
            "results": [{ "index": 0, "op": "note", "outcome": "queued" }],
        }]),
        "{channel}"
    );
    let shown = recorded
        .iter()
        .position(|event| event["kind"] == json!("note-shown"))
        .expect("the note's presentation was recorded");
    assert!(
        delivered < shown,
        "the note was shown before it was delivered"
    );
    eventually("the adopted run to settle", || {
        detail()["run"]["state"] == json!("settled")
    });
    let settled = detail();
    assert_eq!(
        settled["graph"]["node_status"][node],
        json!("done"),
        "{settled}"
    );
    eventually("the driver was reaped", || !process_is_live(pid));
    drop(driver);
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]
// llmlint: ignore-end[tests_mirror_real_usage]
// llmlint: ignore-end[e2e_not_mocked]

// llmlint: ignore-block[e2e_not_mocked] the one process stood in for here is the paid model
// turn, at the same `ONEAGENTGRAPH_ONEHARNESS_BIN` seam and on the same terms as
// `a_note_waiting_on_an_adopted_runs_held_turn_leaves_the_run_journalling_and_live`: the
// server, the adopted driver, `oneagentgraph`'s member, onejudge's panel and every document
// the stand-in prints are real, and the stand-in only answers each `oneharness run` with a
// report the linked `oneharness_core` serialized.
// llmlint: ignore-block[tests_mirror_real_usage] two reads below the API, each of something
// no route serves: the prompt onejudge handed each judge — what the judge model would have
// read, which only the process standing in for it ever sees — and the provider block
// `oneagentgraph` composed for the member, at the path its own `member-started` record names.
// Everything the journey claims about the run itself is read off the served routes.
/// A judge-side setting, passed to onejudge as written by an adopted member's
/// graph. onejudge accepts it on a panel's `split` provider, and it is not a key
/// `oneagentgraph` composes, so it reaches the provider block untouched.
#[cfg(unix)]
const PANEL_JUDGE_SETTINGS: &str = "{allow_writable_judges: false}";

/// Install the `oneharness` a panel-judged member's turns spawn, standing in for
/// the paid model turn and nothing above it, and answer with its path.
///
/// The agent side (the one onejudge asks for `--events`) runs one tool call and
/// ends its turn. Every other run is a judge's: its prompt is kept at
/// `judge-<pid>.prompt` — a panel's judges run at once, so a count of the files
/// already there would hand two of them one name — and it calls the work done
/// and the criterion met.
#[cfg(unix)]
fn install_panel_harness(fakes: &Path) -> PathBuf {
    use oneharness_core::domain::report::RunStreamEnvelope;
    fs::create_dir_all(fakes).expect("the double's directory");
    let step = harness_step(0, "cargo test");
    let mut agent = String::new();
    for event in &step {
        agent.push_str(
            &serde_json::to_string(&RunStreamEnvelope::Event {
                event: event.clone(),
            })
            .expect("an event line"),
        );
        agent.push('\n');
    }
    agent.push_str(
        &serde_json::to_string(&RunStreamEnvelope::Result {
            report: harness_report("Built the change.", Some(step.to_vec())),
        })
        .expect("the result line"),
    );
    agent.push('\n');
    fs::write(fakes.join("agent.ndjson"), agent).expect("the agent's turn");
    for (name, said) in [
        (
            "supervisor.json",
            json!({ "completion": true, "reason": "the turn did what the task asked" }),
        ),
        (
            "verdict.json",
            json!({ "value": true, "reason": "the turn did what the task asked" }),
        ),
    ] {
        fs::write(
            fakes.join(name),
            serde_json::to_string(&harness_report(&said.to_string(), None))
                .expect("the judge's report"),
        )
        .expect("the judge's answer");
    }
    let program = fakes.join("oneharness");
    fs::write(
        &program,
        format!(
            r#"#!/bin/sh
fakes='{fakes}'
prompt=$(cat)
case " $* " in
*" --events "*) cat "$fakes/agent.ndjson" ;;
*)
  printf '%s' "$prompt" > "$fakes/judge-$$.prompt"
  case "$prompt" in
  *'{SUPERVISOR_OPENING}'*) cat "$fakes/supervisor.json" ;;
  *) cat "$fakes/verdict.json" ;;
  esac
  ;;
esac
"#,
            fakes = fakes.display()
        ),
    )
    .expect("the double");
    // Owner-only: the pinned CLI starts this journey's dispatch as this user.
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&program, fs::Permissions::from_mode(0o700))
            .expect("the double is executable");
    }
    program
}

/// The node-scope graph of a member judged by a **panel** of two harness judges,
/// both over `oneharness.judge.toml`, which sets `read-only` — the posture a
/// planner's judge runs under — with `judge_settings` beside them. Version 10 is
/// the first schema `oneagentgraph` accepts that field at.
#[cfg(unix)]
fn write_panel_node_scope_graph(dir: &Path, judge_settings: &str) -> PathBuf {
    let chain = "run_mode = \"fallback\"\nharnesses = [\"claude-code\"]\n";
    fs::write(dir.join("oneharness.toml"), chain).expect("the agent's harness config");
    fs::write(
        dir.join("oneharness.judge.toml"),
        format!("mode = \"read-only\"\n{chain}"),
    )
    .expect("the judges' harness config");
    fs::write(
        dir.join("onejudge.base.yaml"),
        "system_prompt: Do the work.\nuser:\n  persona: Review it.\n  \
         done_when: the original task is complete\n  max_turns: 12\n",
    )
    .expect("the onejudge base config");
    let graph = dir.join("node-scope.yaml");
    // llmlint: ignore[least_privilege_grants] `mode` is a required field of a two-party
    // member and `bypass` the one approval mode oneagentgraph's contract names; it is the
    // agent side's, handed to the stand-in `oneharness` above, which runs no tool at all. The
    // judges' own posture is their config's `read-only`, which is what this graph is about.
    fs::write(
        &graph,
        format!(
            "version: 10\nname: node-scope\nmembers:\n  worker:\n    kind: onejudge\n    \
             base_config: ./onejudge.base.yaml\n    agent:\n      \
             oneharness_config: ./oneharness.toml\n    judge:\n      \
             - oneharness_config: ./oneharness.judge.toml\n        label: reviewer\n      \
             - oneharness_config: ./oneharness.judge.toml\n        label: checker\n    \
             judge_settings: {judge_settings}\n    mode: bypass\n"
        ),
    )
    .expect("the node-scope graph");
    graph
}

/// Whether a node's served status is one of the two a one-node dispatch ends
/// at: `done`, or `failed` when its member never ran.
#[cfg(unix)]
fn node_has_settled(status: &Value) -> bool {
    status == &json!("done") || status == &json!("failed")
}

/// Serve `workspace` with the panel double installed at the seam a dispatch's
/// turns spawn `oneharness` through, and adopt its run by the pinned engine CLI.
#[cfg(unix)]
fn adopt_with_panel_harness(
    workspace: tempfile::TempDir,
    dir: &Path,
    harness: &Path,
) -> (Serving, RetainedDriver) {
    let scratch = dir.join("scratch");
    fs::create_dir_all(&scratch).expect("a scratch directory");
    // What this suite's own dispatch exported for *its* harness, graph and run.
    let inherited: Vec<String> = std::env::vars()
        .map(|(name, _)| name)
        .filter(|name| {
            ["ONEPIPELINE_", "ONEAGENTGRAPH_", "ONEHARNESS_"]
                .iter()
                .any(|prefix| name.starts_with(prefix))
        })
        .collect();
    let serving = Serving::start_in_as_with_env_removing(
        workspace,
        fixture_run::SESSION,
        &[
            (
                "ONEAGENTGRAPH_ONEHARNESS_BIN",
                &harness.display().to_string(),
            ),
            (
                "ONEAGENTGRAPH_STATE_DIR",
                &dir.join("oneagentgraph-state").display().to_string(),
            ),
            (
                "ONEPIPELINE_NODE_SCRATCH_DIR",
                &scratch.display().to_string(),
            ),
            ("ONEPIPELINE_PROJECT_DIR", &dir.display().to_string()),
            (
                "XDG_STATE_HOME",
                &dir.join("xdg-state").display().to_string(),
            ),
        ],
        &inherited,
    );
    let pid = serving.drive_fixture(fixture_run::RUN_ID);
    (serving, RetainedDriver(pid))
}

/// Each read-only harness judge is handed onejudge's one evidence contract — no
/// read-only or permission instruction, and no ban on its shell — and the
/// member's `judge_settings` reach the provider block onejudge is handed.
///
/// Nothing is stood in for but the paid model turn: the server, the adopted
/// driver, `oneagentgraph`'s member and onejudge's panel are all real, and the
/// `oneharness` each side spawns is [`install_panel_harness`]'s. An engine
/// linking onejudge 0.17 hands a read-only judge an evidence contract telling it
/// never to use a shell command, and one linking oneagentgraph 0.5.5 refuses
/// the version 10 graph before the member starts.
// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] the same terms as
// `a_note_waiting_on_an_adopted_runs_held_turn_leaves_the_run_journalling_and_live`: one
// driver settling a one-node graph through a one-turn scripted conversation in a few
// seconds; the ceiling beside it is what a failing wait reaches, which no passing run pays.
// It needs nothing a checkout may lack: the compiled binary and a shell script it writes.
#[cfg(unix)]
#[test]
fn an_adopted_panel_member_judges_under_one_evidence_contract_and_its_judge_settings() {
    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    let run = fixture_run::RUN_ID;
    let node = fixture_run::DISPATCH_NODE_ID;
    let graph = write_panel_node_scope_graph(&dir, PANEL_JUDGE_SETTINGS);
    fixture_run::write_awaiting_dispatch_with_persona(&root, run, &dir, &graph);
    let fakes = dir.join("harness-double");
    let harness = install_panel_harness(&fakes);
    let (serving, driver) = adopt_with_panel_harness(workspace, &dir, &harness);
    let address = serving.address;
    let detail = move || http::get(address, &format!("/api/v2/runs/{run}")).json();

    // Waited on the node rather than the run, so an engine that refuses the
    // graph fails here naming its refusal rather than on a run left owed.
    eventually("the adopted node to settle", || {
        node_has_settled(&detail()["graph"]["node_status"][node])
    });
    let settled = detail();
    assert_eq!(
        settled["graph"]["node_status"][node],
        json!("done"),
        "{settled}"
    );
    eventually("the adopted run to settle", || {
        detail()["run"]["state"] == json!("settled")
    });
    let settled = detail();
    eventually("the driver was reaped", || !process_is_live(driver.0));
    drop(driver);

    // Both judges of the panel decided the one turn, each under the read-only
    // posture its config names — onejudge's own record of the mode it ran them
    // under, served on the turn they judged.
    let conversation = settled["conversations"]
        .as_array()
        .expect("conversations")
        .iter()
        .find(|document| document["attribution"]["agentRole"] == json!("worker"))
        .expect("the worker's conversation")
        .clone();
    let turns = conversation["conversation"]["turns"]
        .as_array()
        .expect("turns");
    assert_eq!(turns.len(), 1, "{conversation}");
    let judges = turns[0]["judges"]
        .as_array()
        .expect("the panel's decisions");
    assert_eq!(
        judges
            .iter()
            .map(|judge| (
                judge["judge"].as_str().unwrap_or_default(),
                judge["decision"].as_str().unwrap_or_default(),
                judge["posture"]["mode"].as_str().unwrap_or_default(),
            ))
            .collect::<Vec<_>>(),
        vec![
            ("reviewer", "done", "read-only"),
            ("checker", "done", "read-only")
        ],
        "{conversation}"
    );

    // Every prompt a judge was handed carries the one evidence contract, and
    // nothing telling a read-only judge what it may not do: that is its
    // harness mode's to enforce, not the prompt's to state.
    let prompts: Vec<String> = fs::read_dir(&fakes)
        .expect("the double's directory")
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().ends_with(".prompt"))
        .map(|entry| fs::read_to_string(entry.path()).expect("a judge's prompt"))
        .collect();
    assert!(
        prompts
            .iter()
            .filter(|prompt| prompt.contains(SUPERVISOR_OPENING))
            .count()
            >= 2,
        "each judge of the panel was asked to decide the turn: {prompts:?}"
    );
    let contract = format!("{}\n", onejudge::EVIDENCE_PROMPT_MARKER);
    for prompt in &prompts {
        assert!(prompt.contains(&contract), "{prompt}");
        for instruction in [
            "read-only",
            "never a shell command",
            "no change is permitted",
            "permission mode",
            "MODE:",
        ] {
            assert!(
                !prompt.contains(instruction),
                "a judge was told `{instruction}`: {prompt}"
            );
        }
    }

    // The member's `judge_settings` reach the provider block `oneagentgraph`
    // composed for onejudge, beside the judges it composed itself. That block is
    // written beside each judge's config, which the posture above names.
    let member = Path::new(
        judges[0]["posture"]["source"]
            .as_str()
            .expect("the reviewer's config"),
    )
    .parent()
    .expect("the member's directory")
    .to_path_buf();
    let handed: Value = serde_saphyr::from_str(
        &fs::read_to_string(member.join(oneagentgraph::invoke::ONEJUDGE_CONFIG_FILE))
            .expect("the config the member handed onejudge"),
    )
    .expect("the config is YAML");
    let provider = &handed["provider"];
    assert_eq!(provider["kind"], json!("split"), "{handed}");
    assert_eq!(provider["allow_writable_judges"], json!(false), "{handed}");
    assert_eq!(
        provider["judges"].as_array().map(Vec::len),
        Some(2),
        "{handed}"
    );
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]

/// The refusal half of the same pass-through: a `judge_settings` key
/// `oneagentgraph` composes itself is refused by name before the member takes a
/// turn, so the adopted node fails with `oneagentgraph`'s own refusal as its
/// detail, having spent no model turn on either side.
// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] the journey above's
// terms: one driver failing a one-node graph before its member's first turn.
#[cfg(unix)]
#[test]
fn an_adopted_member_whose_judge_settings_name_a_composed_key_fails_before_any_turn() {
    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    let run = fixture_run::RUN_ID;
    let node = fixture_run::DISPATCH_NODE_ID;
    let graph = write_panel_node_scope_graph(&dir, "{kind: oneharness}");
    fixture_run::write_awaiting_dispatch_with_persona(&root, run, &dir, &graph);
    let fakes = dir.join("harness-double");
    let harness = install_panel_harness(&fakes);
    let (serving, driver) = adopt_with_panel_harness(workspace, &dir, &harness);
    let address = serving.address;
    let detail = move || http::get(address, &format!("/api/v2/runs/{run}")).json();

    eventually("the adopted node to settle", || {
        node_has_settled(&detail()["graph"]["node_status"][node])
    });
    let settled = detail();
    assert_eq!(
        settled["graph"]["node_status"][node],
        json!("failed"),
        "{settled}"
    );
    let detail_said = settled["graph"]["node_results"][node]["detail"]
        .as_str()
        .unwrap_or_default();
    assert!(
        detail_said.contains("`judge_settings` names `kind`"),
        "{settled}"
    );
    assert_eq!(settled["conversations"], json!([]), "{settled}");
    assert!(
        !fs::read_dir(&fakes)
            .expect("the double's directory")
            .flatten()
            .any(|entry| entry.file_name().to_string_lossy().ends_with(".prompt")),
        "a judge was asked to decide a member that never started"
    );
    // The failed node leaves the run owed a decision, so its driver stays; this
    // journey started it and stops it.
    drop(driver);
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]
// llmlint: ignore-end[tests_mirror_real_usage]
// llmlint: ignore-end[e2e_not_mocked]

/// A node held on a private tracker that did not answer is drawn and adoptable
/// whichever engine journalled the hold.
///
/// Engine 0.90.0 journals each unanswered source of a `source` hold with its
/// `cause` and, for a rate limit whose provider gave a reset, `retry_at_ms`; an
/// earlier engine journalled neither. One server holds a run of each, both
/// driven by a driver proved dead mid-hold. Each is listed as one an adoption
/// may take over, its held node keeps its node and an open `queued` span naming
/// the `source` reason, and the `node-held` record stays among the node's
/// events. Then the pinned engine CLI adopts each, as the browser's adoption
/// does: it reads the hold back, settles the approval as waiting, and the same
/// routes serve the adopted run.
// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] these read journeys produce records with the pinned engine CLI already provisioned by this tier, then query the real read API. They need only that existing setup and local files; no additional host prerequisite or reusable expensive setup belongs behind another project edge.
#[cfg(unix)]
#[test]
fn a_node_held_on_an_unanswered_source_renders_and_adopts_with_or_without_its_cause() {
    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    let runs = [
        (fixture_run::SOURCE_HELD_RUN_ID, true),
        (fixture_run::SOURCE_HELD_EARLIER_RUN_ID, false),
    ];
    for (run, rate_limited) in runs {
        fixture_run::write_held_on_source(&root, run, &dir, fixture_run::source_hold(rate_limited));
    }
    let serving = Serving::start_in_as(workspace, fixture_run::SESSION);
    let node = fixture_run::APPROVAL_NODE_ID;
    let listed = http::get(serving.address, "/api/v2/runs").json();
    for (run, _) in runs {
        let row = listed["runs"]
            .as_array()
            .expect("the listed runs")
            .iter()
            .find(|row| row["run_id"] == json!(run))
            .cloned()
            .unwrap_or_else(|| panic!("{run} is not listed: {listed}"));
        assert_eq!(row["liveness"], json!("DRIVER DEAD"), "{row}");

        let detail = http::get(serving.address, &format!("/api/v2/runs/{run}")).json();
        assert!(
            detail["graph"]["node_status"].get(node).is_some(),
            "the held node is not drawn: {detail}"
        );
        let spans = http::get(
            serving.address,
            &format!("/api/v2/runs/{run}/timeline?scope=node&node={node}"),
        )
        .json()["spans"]
            .as_array()
            .expect("spans")
            .clone();
        let queued = queued_spans(&spans);
        assert_eq!(queued.len(), 1, "{spans:?}");
        assert_eq!(
            queued[0]["reasons"],
            json!([{ "kind": "source" }]),
            "{}",
            queued[0]
        );
        assert_eq!(queued[0]["ended_at"], Value::Null, "{}", queued[0]);
        let node_span = span_named(&spans, &format!("node.{node}"));
        assert!(
            node_span["events"]
                .as_array()
                .expect("events")
                .iter()
                .any(|event| event["kind"] == "node-held"),
            "{node_span}"
        );
    }

    for (run, _) in runs {
        let pid = serving.drive_fixture(run);
        let driver = RetainedDriver(pid);
        eventually(
            &format!("the driver adopted {run} and settled its approval"),
            || {
                http::get(serving.address, &format!("/api/v2/runs/{run}")).json()["graph"]
                    ["node_status"][node]
                    == json!("waiting")
            },
        );
        eventually("the driver let go and was reaped", || !process_is_live(pid));
        drop(driver);
        let handed = handed_off(&serving.runs_root(), run, 2);
        let events = events_on(
            &http::get(
                serving.address,
                &format!("/api/v2/runs/{run}/timeline?scope=run"),
            )
            .json(),
        );
        // The adoption, and the driver it handed the run to as it returned.
        assert_eq!(
            events
                .iter()
                .filter(|event| event["kind"] == json!("driver-adopted"))
                .count(),
            2,
            "{events:?}"
        );
        drop(handed);
    }
    serving.stop_on(Stop::Terminate);
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]

/// The pinned engine CLI drives a run whose plan lives in a
/// `local-md` onetaskgraph store, on a host that offers **no** `onetaskgraph`
/// executable. The engine this binary links compiles that store in, so the
/// retained driver reads the project and projects the run onto it in process,
/// with no program to look up.
///
/// Nothing on the server's `PATH` answers to `onetaskgraph`: every directory
/// holding one is taken off it. `ONETASKGRAPH_BIN`, the variable that named the
/// executable when the engine spawned one, names a program that records that it
/// ran and then fails. A driver that still spawned the store would fail, or
/// leave that record behind. The proof that the linked store did the work is
/// read off the store itself: the project's task document carries the
/// settlement the second driver reached, and every projection the run recorded
/// landed.
// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] these read journeys produce records with the pinned engine CLI already provisioned by this tier, then query the real read API. They need only that existing setup and local files; no additional host prerequisite or reusable expensive setup belongs behind another project edge.
#[cfg(unix)]
#[test]
fn an_adopted_run_reads_and_projects_its_local_md_plan_with_no_onetaskgraph_executable() {
    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    let run = fixture_run::RUN_ID;
    fixture_run::write_awaiting_attestation(&root, run, &dir);
    let (project, task) = fixture_run::launch_from_local_md_store(&root, run, &dir);
    let before = fs::read_to_string(&task).expect("the task document");

    let ran = dir.join("onetaskgraph-was-run");
    let refusing = dir.join("bin-that-fails").join("onetaskgraph");
    fs::create_dir_all(refusing.parent().expect("a directory")).expect("a bin directory");
    fs::write(
        &refusing,
        format!("#!/bin/sh\n: > '{}'\nexit 1\n", ran.display()),
    )
    .expect("the refusing program");
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&refusing, fs::Permissions::from_mode(0o700))
            .expect("the refusing program is executable");
    }
    let path = std::env::join_paths(
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .filter(|dir| !dir.join("onetaskgraph").exists()),
    )
    .expect("a PATH");
    let path = path.to_str().expect("a PATH in UTF-8").to_owned();

    let serving = Serving::start_in_as_with_env(
        workspace,
        fixture_run::SESSION,
        &[
            ("PATH", &path),
            ("ONETASKGRAPH_BIN", &refusing.display().to_string()),
        ],
    );
    let detail = |address| http::get(address, &format!("/api/v2/runs/{run}")).json();
    let events = |address| {
        events_on(&http::get(address, &format!("/api/v2/runs/{run}/timeline?scope=run")).json())
    };
    // The run the server lists is the one the store's project launched.
    let listed = http::get(serving.address, "/api/v2/runs").json();
    let row = listed["runs"]
        .as_array()
        .expect("the listed runs")
        .iter()
        .find(|row| row["run_id"] == json!(run))
        .cloned()
        .expect("the run is listed");
    assert_eq!(row["project"], json!(project), "{row}");

    // The first driver settles the human action as waiting and lets go.
    let pid = serving.drive_fixture(run);
    let driver = RetainedDriver(pid);
    eventually(
        "the first driver settled the human action as waiting",
        || {
            detail(serving.address)["graph"]["node_status"][fixture_run::APPROVAL_NODE_ID]
                == json!("waiting")
        },
    );
    eventually("the first driver let go and was reaped", || {
        !process_is_live(pid)
    });
    drop(driver);

    // Attested: the driver the adoption handed the run to as it returned takes
    // the attestation up and completes the graph, with no second adoption —
    // so the run records two, the adoption and that hand-off.
    let driver = handed_off(&serving.runs_root(), run, 2);
    driven_past(&serving.runs_root(), run, &[]);
    engine_attest(&serving.runs_root(), run, fixture_run::APPROVAL_NODE_ID)
        .expect("the engine attests the ready action");
    driven_past(&serving.runs_root(), run, &[fixture_run::APPROVAL_NODE_ID]);
    assert_eq!(
        detail(serving.address)["run"]["state"],
        json!("settled"),
        "the attested run did not complete"
    );
    drop(driver);
    assert_eq!(
        events(serving.address)
            .iter()
            .filter(|event| event["kind"] == json!("driver-adopted"))
            .count(),
        2
    );

    // What the drivers wrote reached the project's own task document, through
    // the store the binary links: the author's document carried no status and
    // no settlement, and the one the store holds now carries both. The document
    // is read back through that store rather than matched byte for byte, because
    // a targeted update edits it in place and spells the keys it adds its own way.
    assert!(!before.contains("status:"), "{before}");
    let after = stored_task(
        &dir,
        &format!(
            "{}:{}/000-{}",
            fixture_run::LOCAL_MD_SOURCE,
            fixture_run::LOCAL_MD_PROJECT,
            fixture_run::APPROVAL_NODE_ID
        ),
    );
    let document = fs::read_to_string(&task).expect("the task document");
    assert_eq!(after.status.name, "done", "{document}");
    assert!(
        after.metadata.contains_key("onepipeline.settlement"),
        "{document}"
    );
    assert_eq!(
        after.metadata.get("onepipeline.node"),
        Some(&json!(fixture_run::APPROVAL_NODE_ID)),
        "{document}"
    );
    // And every projection either driver attempted landed on that project.
    let records = fs::read_to_string(
        root.join(run)
            .join(onepipeline::cli::WRITEBACK_PROJECTIONS_FILE),
    )
    .expect("the projection record");
    let records: Vec<Value> = records
        .lines()
        .map(|line| serde_json::from_str(line).expect("a projection record line"))
        .collect();
    assert!(!records.is_empty(), "no projection was attempted");
    for record in &records {
        assert_eq!(record["project"], json!(project), "{record}");
        assert_eq!(record["outcome"], json!("projected"), "{record}");
        // Every write landed on the item the plan was read from, which the engine
        // finds through the landed baseline the fixture seeds as `start` does. A
        // baseline it could not read — the fixture's copy of that document drifted
        // from the engine's — is taken as empty, and the first projection creates
        // an item of its own. An attempt that carried nothing states no actions.
        assert_eq!(
            record["actions"]["created"].as_u64().unwrap_or_default(),
            0,
            "{record}"
        );
    }
    assert!(
        !ran.exists(),
        "a driver ran the program ONETASKGRAPH_BIN names"
    );
    serving.stop_on(Stop::Terminate);
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]

/// An adoption through the built binary reads a plan-store configuration whose
/// `github-projects` source projects a metadata value onto a board text field —
/// the `followups` source a host configures with
/// `metadata_fields: [{field: Host, key: orchestrator.follow-up, path: [host]}]`
/// — and drives its run as it would without one.
///
/// The store checks every source's `config` block against its plugin's schema
/// when it loads the file, so a store that predates `metadata_fields` refuses
/// the whole configuration as naming an unknown field, and every write-back the
/// driver attempts is refused with it. The driver settling the run's human
/// action as waiting, and every projection it attempted landing on the
/// `local-md` project beside that source, are the proof that this binary's
/// store accepted it. The board's endpoint is a closed
/// loopback port, so nothing here reaches GitHub, and nothing here asks it to:
/// the plan lives in the `local-md` source.
///
/// A misspelled entry is still refused: the test then rewrites that entry's
/// `path` as `paths`, and a second adoption's write-back is refused as a
/// configuration setting naming exactly that entry.
// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] these read journeys produce records with the pinned engine CLI already provisioned by this tier, then query the real read API. They need only that existing setup and local files; no additional host prerequisite or reusable expensive setup belongs behind another project edge.
#[cfg(unix)]
#[test]
fn an_adopted_run_reads_a_plan_store_whose_github_projects_source_projects_metadata_fields() {
    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    let run = fixture_run::RUN_ID;
    fixture_run::write_awaiting_attestation(&root, run, &dir);
    let (project, _task) = fixture_run::launch_from_local_md_store(&root, run, &dir);
    let configuration = dir.join("onetaskgraph.yaml");
    let local_md = fs::read_to_string(&configuration).expect("the store configuration");
    let followups = |path_key: &str| {
        format!(
            "{local_md}  followups:\n    plugin: github-projects\n    config:\n      \
             owner: example-org\n      project_number: 7\n      \
             endpoint: http://127.0.0.1:9/graphql\n      token_env: FOLLOWUPS_BOARD_TOKEN\n      \
             metadata_fields:\n        - field: Host\n          key: orchestrator.follow-up\n          \
             {path_key}: [host]\n"
        )
    };
    fs::write(&configuration, followups("path")).expect("the store configuration");

    // A source this suite's own host configures through `ONETASKGRAPH_SOURCES__*`
    // would be merged into the file the driver reads, so it meets none of them.
    let inherited: Vec<String> = std::env::vars()
        .map(|(name, _)| name)
        .filter(|name| name.starts_with("ONETASKGRAPH_"))
        .collect();
    let serving = Serving::start_in_as_with_env_removing(
        workspace,
        fixture_run::SESSION,
        &[("FOLLOWUPS_BOARD_TOKEN", "not-a-real-token")],
        &inherited,
    );
    let node_status = |address| {
        http::get(address, &format!("/api/v2/runs/{run}")).json()["graph"]["node_status"]
            [fixture_run::APPROVAL_NODE_ID]
            .clone()
    };
    let projections = || -> Vec<Value> {
        fs::read_to_string(
            root.join(run)
                .join(onepipeline::cli::WRITEBACK_PROJECTIONS_FILE),
        )
        .unwrap_or_default()
        .lines()
        .map(|line| serde_json::from_str(line).expect("a projection record line"))
        .collect()
    };

    let pid = serving.drive_fixture(run);
    let driver = RetainedDriver(pid);
    eventually("the driver settled the human action as waiting", || {
        node_status(serving.address) == json!("waiting")
    });
    eventually("the driver let go and was reaped", || !process_is_live(pid));
    drop(driver);
    // The adoption handed the run to a driver that waits on its decision; the
    // next adoption is the one that reads the configuration written below, so
    // that driver goes as a lost host's does.
    lose(handed_off(&serving.runs_root(), run, 2));
    let records = projections();
    assert!(!records.is_empty(), "no projection was attempted");
    for record in &records {
        assert_eq!(record["project"], json!(project), "{record}");
        assert_eq!(record["outcome"], json!("projected"), "{record}");
    }
    assert!(
        records.iter().any(|record| record["actions"]["updated"]
            .as_u64()
            .is_some_and(|updated| updated > 0)),
        "no projection wrote the settlement through the store: {records:?}"
    );
    let projected = records.len();

    // The same entry misspelled is an unknown field: the store refuses the
    // file, and the next driver's write-back is refused naming that entry —
    // the refusal a store predating `metadata_fields` gives the correct one.
    fs::write(&configuration, followups("paths")).expect("the store configuration");
    let pid = serving.drive_fixture(run);
    let driver = RetainedDriver(pid);
    eventually("the second driver let go and was reaped", || {
        !process_is_live(pid)
    });
    drop(driver);
    let refusals: Vec<Value> = projections()[projected..]
        .iter()
        .filter(|record| record["outcome"] != json!("projected"))
        .cloned()
        .collect();
    // Each driver that takes the run up — the adoption, and the one it hands
    // the run to as it returns — attempts the write-back, and each is refused
    // the same way.
    assert!(!refusals.is_empty(), "no write-back was refused");
    for refusal in &refusals {
        assert_eq!(refusal["class"], json!("refused"), "{refusal}");
        assert_eq!(refusal["kind"], json!("config-setting"), "{refusal}");
        let reason = refusal["reason"].as_str().expect("a refusal's reason");
        assert!(
            reason.contains("sources.followups.config.metadata_fields.0.paths"),
            "{reason}"
        );
    }
    serving.stop_on(Stop::Terminate);
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]

/// An adoption through the built binary drives a run whose only plan-store
/// configuration is the host's user layer, where two sources are refined with
/// nothing but `routes` and a third is fully defined — the layer a host keeps
/// when the full definitions of the routed sources live in one repository's
/// tracked `onetaskgraph.yaml` and the store is used from everywhere else.
///
/// Neither the run's launch directory nor the server's own working directory
/// has a project document above it, so no layer gives the two refined sources a
/// `plugin`. A store that refuses such a source refuses the whole configuration
/// — `sources.followups: missing field plugin` — and every write-back the
/// driver attempts with it, including the ones onto the third source, which
/// neither refined source names. The read routes serving the run under that
/// source's project, the driver settling the run's human action as waiting,
/// and every projection it attempted landing on that project are the proof
/// that this binary's store leaves the refined sources unconfigured instead.
// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] these read journeys produce records with the pinned engine CLI already provisioned by this tier, then query the real read API. They need only that existing setup and local files; no additional host prerequisite or reusable expensive setup belongs behind another project edge.
#[cfg(unix)]
#[test]
fn an_adopted_run_reads_a_user_layer_that_refines_sources_it_does_not_define() {
    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    let run = fixture_run::RUN_ID;
    fixture_run::write_awaiting_attestation(&root, run, &dir);
    let (project, task) = fixture_run::launch_from_local_md_store(&root, run, &dir);
    let before = fs::read_to_string(&task).expect("the task document");

    // The `local-md` source moves out of the launch directory's project document
    // into the user layer, beside two sources that layer only routes.
    let project_document = dir.join("onetaskgraph.yaml");
    let local_md = fs::read_to_string(&project_document).expect("the store configuration");
    fs::remove_file(&project_document).expect("the project document is removed");
    let routed = |source: &str| {
        format!(
            "  {source}:\n    routes:\n      - repositories: [\"example-org/*\"]\n        \
             to: example-org-tracker\n"
        )
    };
    let home = dir.join("configuration-home");
    let user_layer = home.join("onetaskgraph").join("config.yaml");
    fs::create_dir_all(user_layer.parent().expect("a directory")).expect("the layer's directory");
    fs::write(
        &user_layer,
        format!("{local_md}{}{}", routed("followups"), routed("plans")),
    )
    .expect("the user layer");
    let working = std::env::current_dir().expect("the server's working directory");
    for start in [dir.as_path(), working.as_path()] {
        assert!(
            start
                .ancestors()
                .all(|directory| !directory.join("onetaskgraph.yaml").exists()),
            "a project document is discoverable from {}",
            start.display()
        );
    }

    // A source this suite's own host configures through `ONETASKGRAPH_SOURCES__*`
    // would be merged into the layers the driver reads, so it meets none of them.
    let inherited: Vec<String> = std::env::vars()
        .map(|(name, _)| name)
        .filter(|name| name.starts_with("ONETASKGRAPH_"))
        .collect();
    let serving = Serving::start_in_as_with_env_removing(
        workspace,
        fixture_run::SESSION,
        &[("XDG_CONFIG_HOME", &home.display().to_string())],
        &inherited,
    );

    let listed = http::get(serving.address, "/api/v2/runs");
    assert_eq!(listed.status, 200, "{}", listed.body);
    let row = listed.json()["runs"]
        .as_array()
        .expect("the listed runs")
        .iter()
        .find(|row| row["run_id"] == json!(run))
        .cloned()
        .expect("the run is listed");
    assert_eq!(row["project"], json!(project), "{row}");
    let group = http::get(
        serving.address,
        &format!("/api/v2/projects/{}", project.replace(':', "%3A")),
    );
    assert_eq!(group.status, 200, "{}", group.body);
    assert_eq!(group.json()["project"], json!(project), "{}", group.body);

    // The one route that loads the plan-store configuration: an adoption, whose
    // driver reads the run's project off the store and writes back onto it.
    let pid = serving.drive_fixture(run);
    let driver = RetainedDriver(pid);
    eventually("the driver settled the human action as waiting", || {
        http::get(serving.address, &format!("/api/v2/runs/{run}")).json()["graph"]["node_status"]
            [fixture_run::APPROVAL_NODE_ID]
            == json!("waiting")
    });
    eventually("the driver let go and was reaped", || !process_is_live(pid));
    drop(driver);

    let records: Vec<Value> = fs::read_to_string(
        root.join(run)
            .join(onepipeline::cli::WRITEBACK_PROJECTIONS_FILE),
    )
    .expect("the projection record")
    .lines()
    .map(|line| serde_json::from_str(line).expect("a projection record line"))
    .collect();
    assert!(!records.is_empty(), "no projection was attempted");
    for record in &records {
        assert_eq!(record["project"], json!(project), "{record}");
        assert_eq!(record["outcome"], json!("projected"), "{record}");
    }
    assert!(
        records.iter().any(|record| record["actions"]["updated"]
            .as_u64()
            .is_some_and(|updated| updated > 0)),
        "no projection wrote the settlement through the store: {records:?}"
    );
    let after = fs::read_to_string(&task).expect("the task document");
    assert_ne!(after, before, "the task document was not written back");
    assert!(after.contains("onepipeline.settlement"), "{after}");
    serving.stop_on(Stop::Terminate);
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]

#[cfg(unix)]
struct LiveFlow {
    holder: std::process::Child,
    release: PathBuf,
}

#[cfg(unix)]
impl LiveFlow {
    fn start(root: &Path, name: &str, session: &str) -> Self {
        let release = root.join(format!("release-flow-{name}"));
        let holder = std::process::Command::new(sibling::binary())
            .args(["flow", "run", "--name", name, "--session", session, "--"])
            .args(["sh", "-c", "while [ ! -e \"$0\" ]; do sleep 0.1; done"])
            .arg(&release)
            .env(onepipeline_ui::store::RUNS_DIR_ENV, root)
            .env_remove(onepipeline_ui::cli::SESSION_ENV)
            .env_remove(onepipeline::cli::FLOW_ENV)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap_or_else(|err| panic!("cannot start `{}`: {err}", sibling::binary()));
        // The engine keeps every flow in one directory of the runs root, beside
        // the runs, and registers this one by writing its record there.
        let record = root.join(".flows").join(name).join("flow.json");
        eventually("the flow registered under the runs root", || {
            record.is_file()
        });
        Self { holder, release }
    }
}

#[cfg(unix)]
impl Drop for LiveFlow {
    fn drop(&mut self) {
        let _ = fs::write(&self.release, "");
        let _ = self.holder.wait();
    }
}

/// A run launched outside any flow is read, watched and adopted through the
/// built binary as it was before the engine it links knew about flows — while a
/// live flow of the same session sits in the same runs root.
///
/// The engine's own CLI registers that flow, so the root holds exactly what a
/// host running a planning flow leaves there. The run list names the run and
/// not the flow's directory; the run reads as one; and `unwatched` still owes
/// the run a watch of its own, because a live flow covers only the runs
/// launched in it. The route serves the flow's own row beside the run's,
/// unfiltered, as the engine's verb words it — the same rows the CLI prints.
// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] this retained read journey starts one real flow with the pinned engine CLI already provisioned by the tier, then queries the API. It has no additional host prerequisite or reusable expensive setup needing a narrower project edge.
#[cfg(unix)]
#[test]
fn a_run_launched_outside_any_flow_is_read_beside_a_live_flow() {
    let run = fixture_run::RUN_ID;
    let serving = Serving::start_as(
        |root| {
            fixture_run::write_live(root, run);
            fixture_run::summarize(root, run);
        },
        fixture_run::LIVE_SESSION,
    );
    let flow = LiveFlow::start(&serving.runs_root(), "plan", fixture_run::LIVE_SESSION);

    let listed = http::get(serving.address, "/api/v2/runs").json();
    let ids: Vec<&Value> = listed["runs"]
        .as_array()
        .expect("runs")
        .iter()
        .map(|row| &row["run_id"])
        .collect();
    assert_eq!(ids, vec![&json!(run)], "{listed}");
    let detail = http::get(serving.address, &format!("/api/v2/runs/{run}"));
    assert_eq!(detail.status, 200, "{}", detail.body);

    let rows = |address| -> Vec<Value> {
        let unwatched = http::get(address, "/api/v2/unwatched").json();
        assert_enveloped(&unwatched);
        assert_eq!(unwatched["unresolved"], json!([]), "{unwatched}");
        unwatched["reported"].as_array().expect("reported").clone()
    };
    let row_of =
        |rows: &[Value], name: &str| rows.iter().find(|row| row["run"] == json!(name)).cloned();
    let printed = || {
        let said = sibling::run(
            &serving.runs_root(),
            Some(fixture_run::LIVE_SESSION),
            &["unwatched"],
        );
        String::from_utf8_lossy(&said.stdout).into_owned()
    };

    // Owed a watch of its own, with the live flow beside it.
    let before = rows(serving.address);
    assert_eq!(before.len(), 2, "{before:?}");
    let owed = row_of(&before, run).expect("the run of no flow is still owed a watch");
    assert!(owed["why_not_watched"]
        .as_str()
        .is_some_and(|why| !why.is_empty()));
    let flow_row = row_of(&before, "flow plan").expect("the live flow's own row");
    assert_eq!(flow_row["standing"], json!("LIVE"), "{flow_row}");
    let said = printed();
    assert!(said.contains(run) && said.contains("flow plan"), "{said}");
    drop(flow);
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]

/// An adoption through the built binary drives a plan that spans two `local-md`
/// sources — a home project in one and the member project linked to it through
/// `onetaskgraph.members` and `onetaskgraph.member_of` in the other — and writes
/// each settlement back where its task lives.
///
/// The member's sign-off depends on the home's approval across the two sources,
/// so one adoption settles the graph: it leaves the approval waiting, and the
/// driver it hands the run to applies each attestation and drives on —
/// completing the approval and leaving the sign-off waiting, then completing
/// that. Read
/// back through the store the binary links, each task's item in its own source's
/// project carries its settled status and settlement, neither project holds an
/// item for the other's task, and every projection the drivers recorded landed
/// with each item's destination in its task's own source.
// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] these read journeys produce records with the pinned engine CLI already provisioned by this tier, then query the real read API. They need only that existing setup and local files; no additional host prerequisite or reusable expensive setup belongs behind another project edge.
#[cfg(unix)]
#[test]
fn an_adopted_run_settles_a_plan_spanning_two_sources_where_each_task_lives() {
    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    let run = fixture_run::RUN_ID;
    fixture_run::write_awaiting_attestation(&root, run, &dir);
    let plan = fixture_run::launch_across_two_local_md_sources(&root, run, &dir);
    let serving = Serving::start_in_as(workspace, fixture_run::SESSION);
    let detail = || http::get(serving.address, &format!("/api/v2/runs/{run}")).json();
    let status = |node: &str| detail()["graph"]["node_status"][node].clone();
    let attest = |node: &str| {
        engine_attest(&serving.runs_root(), run, node)
            .expect("the engine attests the ready action");
        driven_past(&serving.runs_root(), run, &[node]);
    };
    let (approve, signoff) = (
        fixture_run::APPROVAL_NODE_ID,
        fixture_run::SIGNOFF_MEMBER_NODE_ID,
    );

    let pid = serving.drive_fixture(run);
    let adoption = RetainedDriver(pid);
    eventually("the adoption left the approval waiting", || {
        status(approve) == json!("waiting")
    });
    eventually("the adoption returned and was reaped", || {
        !process_is_live(pid)
    });
    drop(adoption);
    let driver = handed_off(&serving.runs_root(), run, 2);
    driven_past(&serving.runs_root(), run, &[]);
    // The sign-off in the member's source waits on the home's approval.
    assert_ne!(status(signoff), json!("waiting"), "{}", detail());
    attest(approve);
    assert_eq!(status(approve), json!("done"), "{}", detail());
    assert_eq!(status(signoff), json!("waiting"), "{}", detail());
    attest(signoff);
    assert_eq!(detail()["run"]["state"], json!("settled"), "{}", detail());
    assert_eq!(status(signoff), json!("done"), "{}", detail());
    drop(driver);

    // Each task's own item, in its own source's project, carries what its node
    // settled as.
    for (id, node, document) in [
        (&plan.home_task, approve, &plan.home_document),
        (&plan.member_task, signoff, &plan.member_document),
    ] {
        let stored = stored_task(&dir, id);
        let document = fs::read_to_string(document).expect("the task document");
        assert_eq!(stored.status.name, "done", "{id}: {document}");
        assert!(
            stored.metadata.contains_key("onepipeline.settlement"),
            "{id}: {document}"
        );
        assert_eq!(
            stored.metadata.get("onepipeline.node"),
            Some(&json!(node)),
            "{id}: {document}"
        );
    }
    // Neither project holds an item for the other's task.
    let home = format!(
        "{}:{}",
        fixture_run::LOCAL_MD_SOURCE,
        fixture_run::LOCAL_MD_PROJECT
    );
    let member = format!(
        "{}:{}",
        fixture_run::MEMBER_MD_SOURCE,
        fixture_run::MEMBER_MD_PROJECT
    );
    assert_eq!(project_nodes(&dir, &home), vec![approve.to_owned()]);
    assert_eq!(project_nodes(&dir, &member), vec![signoff.to_owned()]);

    // Every projection the drivers recorded landed and created no item, and the
    // baseline they kept of what landed names each item's qualified destination
    // in its own task's source.
    let records = fs::read_to_string(
        root.join(run)
            .join(onepipeline::cli::WRITEBACK_PROJECTIONS_FILE),
    )
    .expect("the projection record");
    let records: Vec<Value> = records
        .lines()
        .map(|line| serde_json::from_str(line).expect("a projection record line"))
        .collect();
    assert!(!records.is_empty(), "no projection was attempted");
    let mut projected = std::collections::BTreeSet::new();
    for record in &records {
        assert_eq!(record["project"], json!(plan.project), "{record}");
        assert_eq!(record["outcome"], json!("projected"), "{record}");
        assert_eq!(
            record["actions"]["created"].as_u64().unwrap_or_default(),
            0,
            "{record}"
        );
        projected.extend(
            record["items"]
                .as_array()
                .expect("the items an attempt carried")
                .iter()
                .map(|node| node.as_str().expect("a node id").to_owned()),
        );
    }
    assert_eq!(
        projected,
        std::collections::BTreeSet::from([approve.to_owned(), signoff.to_owned()]),
        "{records:?}"
    );
    let landed: Value = serde_json::from_str(
        &fs::read_to_string(root.join(run).join(onepipeline::cli::WRITEBACK_LANDED_FILE))
            .expect("the landed baseline"),
    )
    .expect("the landed baseline parses");
    for (node, task) in [(approve, &plan.home_task), (signoff, &plan.member_task)] {
        assert_eq!(
            landed["items"][node]["destination"],
            json!(task),
            "{landed}"
        );
        // Seeded with no word landed, so a word here is one the drivers wrote.
        assert!(!landed["items"][node]["status"].is_null(), "{landed}");
    }
    serving.stop_on(Stop::Terminate);
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]

/// The node ids of every task one project holds, read through the store the
/// binary links under `dir`'s configuration, without its members. Its one caller
/// is the `cfg(unix)` journey above, so it is compiled where that journey is.
#[cfg(unix)]
fn project_nodes(dir: &Path, project: &str) -> Vec<String> {
    let loaded = onetaskgraph_core::config::load(
        dir,
        &onetaskgraph_core::Environment::from_os_pairs(Vec::new()),
        &onetaskgraph_core::config::Layer::default(),
    )
    .expect("the store configuration loads");
    let engine = onetaskgraph_core::Engine::build(&loaded.config, &loaded.secrets);
    let project = onetaskgraph_core::GlobalId::try_from(project.to_owned()).expect("a project id");
    let answer = tokio::runtime::Runtime::new()
        .expect("a runtime")
        .block_on(engine.tasks(&onetaskgraph_core::TaskRequest {
            sources: Vec::new(),
            filters: onetaskgraph_core::Filters::default(),
            priorities: Vec::new(),
            metadata: Vec::new(),
            projected: Vec::new(),
            origin: None,
            project: onetaskgraph_core::ProjectSelector::Qualified(project),
            commented_since: None,
            include_members: false,
            paging: onetaskgraph_core::Paging {
                limit: std::num::NonZeroU32::new(100).expect("not zero"),
                token: None,
            },
        }))
        .expect("the store reads the project");
    assert!(answer.errors.is_empty(), "{:?}", answer.errors);
    answer
        .items
        .iter()
        .map(|task| {
            task.item
                .metadata
                .get("onepipeline.id")
                .and_then(Value::as_str)
                .expect("a plan task names its node")
                .to_owned()
        })
        .collect()
}

/// A run produced through the pinned engine CLI writes back only what
/// changed: every projection its drivers attempt is a member-scoped
/// record at version 4 of `writeback-projections.jsonl`, naming the store calls
/// it made, the approval's existing item is written through a targeted update
/// rather than a copy of the project, and the drivers keep the run's landed
/// baseline beside it.
///
/// The engine release before the targeted write-back already wrote member-scoped
/// version 4 lines, but landed a change to an existing item by copying the
/// project (`project-copy`), which is the assertion that release fails. The
/// records are read as the engine wrote them; what each field means is the
/// engine's to say, and nothing here does. The fixture seeds the baseline as
/// `onepipeline start` does, with no word landed on the approval, so a baseline
/// naming a landed status is one the drivers wrote.
// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] these read journeys produce records with the pinned engine CLI already provisioned by this tier, then query the real read API. They need only that existing setup and local files; no additional host prerequisite or reusable expensive setup belongs behind another project edge.
#[cfg(unix)]
#[test]
fn an_adopted_run_writes_back_member_scoped_projections_and_keeps_its_landed_baseline() {
    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    let run = fixture_run::RUN_ID;
    fixture_run::write_awaiting_attestation(&root, run, &dir);
    let (project, _) = fixture_run::launch_from_local_md_store(&root, run, &dir);
    let landed_file = root.join(run).join(onepipeline::cli::WRITEBACK_LANDED_FILE);
    let seeded: Value =
        serde_json::from_str(&fs::read_to_string(&landed_file).expect("the seeded baseline"))
            .expect("the seeded baseline parses");
    let serving = Serving::start_in_as(workspace, fixture_run::SESSION);
    let detail = |address| http::get(address, &format!("/api/v2/runs/{run}")).json();

    // The first driver settles the human action as waiting and lets go.
    let first = serving.drive_fixture(run);
    let driver = RetainedDriver(first);
    eventually("the first driver let go and was reaped", || {
        !process_is_live(first)
    });
    drop(driver);
    assert_eq!(
        detail(serving.address)["graph"]["node_status"][fixture_run::APPROVAL_NODE_ID],
        json!("waiting")
    );

    // Attested: the driver the adoption handed the run to as it returned takes
    // the attestation up and completes the graph, with no second adoption.
    let driver = handed_off(&serving.runs_root(), run, 2);
    driven_past(&serving.runs_root(), run, &[]);
    engine_attest(&serving.runs_root(), run, fixture_run::APPROVAL_NODE_ID)
        .expect("the engine attests the ready action");
    driven_past(&serving.runs_root(), run, &[fixture_run::APPROVAL_NODE_ID]);
    drop(driver);
    assert_eq!(detail(serving.address)["run"]["state"], json!("settled"));

    let records: Vec<Value> = fs::read_to_string(
        root.join(run)
            .join(onepipeline::cli::WRITEBACK_PROJECTIONS_FILE),
    )
    .expect("the projection record")
    .lines()
    .map(|line| serde_json::from_str(line).expect("a projection record line"))
    .collect();
    assert!(!records.is_empty(), "no projection was attempted");
    for record in &records {
        // Version 4 is the one that added `calls`; a later one is this journey's to read anew.
        assert_eq!(record["schema_version"], json!(4), "{record}");
        assert_eq!(record["project"], json!(project), "{record}");
        assert_eq!(record["scope"], json!("members"), "{record}");
        assert!(
            record.get("whole_because").is_none_or(Value::is_null),
            "{record}"
        );
        assert_eq!(record["outcome"], json!("projected"), "{record}");
        let calls = record["calls"]
            .as_object()
            .expect("every line names its calls");
        // The approval's item already exists, so no attempt copies the project.
        assert!(!calls.contains_key("project-copy"), "{record}");
    }
    // Landing the settlement is a targeted update of the approval's own item.
    assert!(
        records
            .iter()
            .any(|record| record["calls"]["task-update"].as_u64() > Some(0)
                && record["updated_fields"]["status"].as_u64() > Some(0)),
        "no attempt updated the approval's status in place: {records:?}"
    );

    let landed: Value =
        serde_json::from_str(&fs::read_to_string(&landed_file).expect("the landed baseline"))
            .expect("the landed baseline parses");
    assert_eq!(
        landed["schema_version"],
        json!(onepipeline::cli::WRITEBACK_LANDED_SCHEMA_VERSION),
        "{landed}"
    );
    assert_eq!(landed["project"], json!(project), "{landed}");
    let item = &landed["items"][fixture_run::APPROVAL_NODE_ID];
    assert_eq!(
        item["destination"],
        seeded["items"][fixture_run::APPROVAL_NODE_ID]["destination"],
        "{landed}"
    );
    assert!(seeded["items"][fixture_run::APPROVAL_NODE_ID]["status"].is_null());
    assert!(
        !item["status"].is_null(),
        "the drivers landed no status: {landed}"
    );
    serving.stop_on(Stop::Terminate);
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]

/// The task `id` names, as the `local-md` store configured in `dir` reads it:
/// the same linked store the retained driver writes through, so a journey
/// holds what it wrote to what that store answers rather than to its bytes.
#[cfg(unix)]
fn stored_task(dir: &Path, id: &str) -> onetaskgraph_plugin_api::Task {
    // An empty environment, so the host's own store configuration is not read.
    let loaded = onetaskgraph_core::config::load(
        dir,
        &onetaskgraph_core::Environment::from_os_pairs(Vec::new()),
        &onetaskgraph_core::config::Layer::default(),
    )
    .expect("the store configuration loads");
    let engine = onetaskgraph_core::Engine::build(&loaded.config, &loaded.secrets);
    let id = onetaskgraph_core::GlobalId::try_from(id.to_owned()).expect("a task id");
    tokio::runtime::Runtime::new()
        .expect("a runtime")
        .block_on(engine.task(&id))
        .expect("the store reads the task")
        .items
        .pop()
        .expect("the store holds the task")
        .item
}

/// The variable `onepipeline start` reads the node-scope graph a run's
/// dispatches launch from. The engine declares it in a module it does not
/// export, so it is named here, and the journey that sets it holds the launch
/// record's `node_graph` to the graph it named: a renamed variable is a launch
/// that recorded the default instead.
#[cfg(unix)]
const NODE_GRAPH_ENV: &str = "ONEPIPELINE_NODE_GRAPH";

/// The template a host root supplies for the built-in task name: it declares
/// one variable, extends the engine's own base, and states that variable before
/// the criteria the base lists.
#[cfg(unix)]
fn host_task_template() -> String {
    format!(
        "---\nonetaskgraph_template: 1\nvariables:\n  what:\n    description: What the task \
         does.\n    type: text\n---\n{{% extends \"{}\" %}}\n{{% block before_criteria %}}\n\
         {{{{ what }}}}\n\n{{% endblock %}}\n",
        onepipeline::templates::BASE
    )
}

/// Create one task in the `local-md` store `dir` configures, through the store
/// library's own create — the call `onetaskgraph task create` makes — filed under
/// the fixture's project with `metadata`, blocked by `depends_on`.
#[cfg(unix)]
fn create_store_task(
    dir: &Path,
    title: &str,
    body: onetaskgraph_core::Body,
    metadata: &[(&str, Value)],
    depends_on: &[&onetaskgraph_core::GlobalId],
) -> onetaskgraph_core::GlobalId {
    // An empty environment, so the host's own store configuration is not read:
    // the one this journey writes is the only one there is.
    let loaded = onetaskgraph_core::config::load(
        dir,
        &onetaskgraph_core::Environment::from_os_pairs(Vec::new()),
        &onetaskgraph_core::config::Layer::default(),
    )
    .expect("the store configuration loads");
    let engine = onetaskgraph_core::Engine::build(&loaded.config, &loaded.secrets);
    let request = onetaskgraph_core::TaskCreate {
        source: onetaskgraph_plugin_api::SourceName::try_from(
            fixture_run::LOCAL_MD_SOURCE.to_owned(),
        )
        .expect("a source name"),
        project: onetaskgraph_plugin_api::NativeId::from(fixture_run::LOCAL_MD_PROJECT),
        title: title.to_owned(),
        assets: Vec::new(),
        body,
        status: None,
        labels: Vec::new(),
        repositories: Vec::new(),
        depends_on: depends_on.iter().map(|&id| id.clone()).collect(),
        delivers: Vec::new(),
        metadata: metadata
            .iter()
            .map(|(key, value)| {
                (
                    onetaskgraph_plugin_api::MetadataKey::try_from((*key).to_owned())
                        .expect("a metadata key"),
                    value.clone(),
                )
            })
            .collect(),
        // Who may read it: a public task, as every task was before the store
        // classified them.
        classification: onetaskgraph_plugin_api::Classification::Public,
        // Nobody: a local-md source has not opted in to assignees.
        assignee: None,
    };
    tokio::runtime::Runtime::new()
        .expect("a runtime")
        .block_on(engine.create_task(&request))
        .expect("the store creates the task")
        .task
        .id
}

/// Launch a run the way a host with its own task template does, over a
/// `local-md` store in `dir`, with the released `onepipeline` this crate pins:
/// the approval [`fixture_run::APPROVAL_NODE_ID`] gates the agent node
/// [`fixture_run::DISPATCH_NODE_ID`], whose task is rendered from the host root's
/// template — stated by `onepipeline template resolve`, rendered by the store —
/// and `start` is handed that root, relative to `dir`, and the rendered-only
/// check.
///
/// `start` holds the plan to both before it mints the run, records what it
/// resolved in the launch record, and leaves a driver that settles the approval
/// as waiting and lets go, which is what makes the run one an adoption takes
/// over. Answers the run id and the host root as `start` resolves it: against
/// its working directory as the OS reports it, symlinks resolved, which on macOS
/// is `/private/var/...` for a temporary directory named `/var/...`.
#[cfg(unix)]
fn launch_rendered_over_local_md_store(
    root: &Path,
    dir: &Path,
    node_graph: &Path,
) -> (String, PathBuf) {
    fixture_run::configure_local_md_store(dir);
    let template_root = dir.join("template-root");
    fs::create_dir_all(&template_root).expect("the template root");
    fs::write(
        template_root.join(format!(
            "{}{}",
            onepipeline::templates::BUILT_IN,
            onepipeline::templates::EXTENSION
        )),
        host_task_template(),
    )
    .expect("the host template");

    let onepipeline =
        |arguments: &[&str]| provisioned_onepipeline(root, dir, node_graph, arguments);

    let approval = create_store_task(
        dir,
        "Approve the change",
        onetaskgraph_core::Body::plain("Approve the change."),
        &[
            ("onepipeline.id", json!(fixture_run::APPROVAL_NODE_ID)),
            ("onepipeline.kind", json!("human")),
        ],
        &[],
    );
    let loader = onepipeline(&[
        "template",
        "resolve",
        onepipeline::templates::BUILT_IN,
        "--json",
        onepipeline::templates::ROOT_FLAG,
        "template-root",
    ]);
    let input = onetaskgraph_core::TemplateInput::Loader(
        onetaskgraph_core::LoaderDocument::from_json(&String::from_utf8_lossy(&loader))
            .expect("the engine states a loader document"),
    );
    let answers = onetaskgraph_core::Answers::from_yaml(
        "what: Do the work the graph dispatches.\nacceptance_criteria:\n  - The work is done.\n",
    )
    .expect("the answers");
    let rendered = input
        .load()
        .expect("the host template loads")
        .render(&answers)
        .expect("the host template renders");
    create_store_task(
        dir,
        "Resolve the config chain",
        onetaskgraph_core::Body::rendered(&input, rendered).expect("a rendering"),
        &[
            ("onepipeline.id", json!(fixture_run::DISPATCH_NODE_ID)),
            ("onepipeline.persona", json!("engineer")),
        ],
        &[&approval],
    );

    let run = started_and_let_go(
        root,
        &onepipeline(&[
            "start",
            &format!(
                "{}:{}",
                fixture_run::LOCAL_MD_SOURCE,
                fixture_run::LOCAL_MD_PROJECT
            ),
            "--detach",
            onepipeline::templates::ROOT_FLAG,
            "template-root",
            onepipeline::templates::REQUIRE_RENDERED_FLAG,
            "true",
        ]),
    );
    let template_root = template_root
        .canonicalize()
        .expect("the template root resolves");
    (run, template_root)
}

/// Run the `onepipeline` CLI this crate pins, from `dir`, over the runs root
/// `root` and the node-scope graph `node_graph`, with no template setting
/// inherited from the host, and answer what it printed. A refusal fails the
/// journey with what the CLI said.
#[cfg(unix)]
fn provisioned_onepipeline(
    root: &Path,
    dir: &Path,
    node_graph: &Path,
    arguments: &[&str],
) -> Vec<u8> {
    provisioned_onepipeline_with_env(root, dir, node_graph, &[], arguments)
}

/// [`provisioned_onepipeline`] with `environment` set on top of what it sets, for a
/// launch whose plan names repositories the linked `onevcs` has to resolve.
#[cfg(unix)]
fn provisioned_onepipeline_with_env(
    root: &Path,
    dir: &Path,
    node_graph: &Path,
    environment: &[(&str, &str)],
    arguments: &[&str],
) -> Vec<u8> {
    let output = provisioned_onepipeline_output(root, dir, node_graph, environment, arguments);
    assert!(
        output.status.success(),
        "`onepipeline {}` refused: {}",
        arguments.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

/// [`provisioned_onepipeline_with_env`], answering whatever the CLI did rather
/// than failing the journey on a refusal: for a launch the engine is meant to
/// refuse, whose words the journey reads.
#[cfg(unix)]
fn provisioned_onepipeline_output(
    root: &Path,
    dir: &Path,
    node_graph: &Path,
    environment: &[(&str, &str)],
    arguments: &[&str],
) -> std::process::Output {
    let mut command = std::process::Command::new(sibling::binary());
    // Nor the host's plan-store settings in the environment, which that store
    // merges over its user layer.
    for name in fixture_run::host_plan_store_variables() {
        command.env_remove(name);
    }
    command
        .args(arguments)
        .current_dir(dir)
        .env(onepipeline_ui::store::RUNS_DIR_ENV, root)
        .env(onepipeline_ui::cli::SESSION_ENV, fixture_run::SESSION)
        .env(NODE_GRAPH_ENV, node_graph)
        .env(
            onepipeline_ui::store::GRAPH_RECORDS_ENV,
            fixture_run::graph_records_for(root),
        )
        .env_remove(onepipeline::templates::ROOT_ENVIRONMENT)
        .env_remove(onepipeline::templates::REQUIRE_RENDERED_ENVIRONMENT)
        // The plan-store user layer `Serving` gives its server, so `start`
        // reads the store this journey configures and none of the host's.
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .envs(environment.iter().copied())
        .output()
        .expect("the provisioned onepipeline runs")
}

/// The run a detached `start` printed as `launched` under `root`, once the
/// driver it left can do nothing more without a person — the run has ended, or
/// it waits on a decision — and that driver has gone, as a host's driver goes
/// when the host loses it. The engine's retained driver waits on a decision
/// rather than letting go of the run, and refuses an `adopt` while it does, so a
/// journey about adoption ends it the way a lost host does: `SIGKILL`, which
/// leaves the run with work left for an adoption to take over.
#[cfg(unix)]
fn started_and_let_go(root: &Path, launched: &[u8]) -> String {
    let (run, driver) = started_and_driven(root, launched);
    lose(driver);
    run
}

/// End `driver` as a host that loses it does: `SIGKILL`, so it journals
/// nothing on its way out and leaves its run with work left for an adoption to
/// take over, as the engine documents. Returns once the process has gone.
#[cfg(unix)]
fn lose(driver: RetainedDriver) {
    let pid = driver.0;
    std::mem::forget(driver);
    let raw = i32::try_from(pid).expect("a pid");
    // SAFETY: the pid is one this journey's own engine printed or journalled
    // for a driver it started; SIGKILL passes no memory to libc.
    unsafe {
        libc::kill(raw, libc::SIGKILL);
    }
    eventually("the lost driver let go of the run", || {
        !process_is_live(pid)
    });
}

/// The run a detached `start` printed as `launched` under `root`, once the
/// driver it left can do nothing more without a person, as [`driven_past`]
/// reads it; answers the run and that driver, ended when the journey drops it.
#[cfg(unix)]
fn started_and_driven(root: &Path, launched: &[u8]) -> (String, RetainedDriver) {
    let launched: Value = serde_json::from_slice(launched).expect("start prints its launch");
    let run = launched["run_id"].as_str().expect("a run id").to_owned();
    let pid = u32::try_from(launched["pid"].as_u64().expect("the driver's pid")).expect("a pid");
    let driver = RetainedDriver(pid);
    driven_past(root, &run, &[]);
    (run, driver)
}

/// The driver an attached `start` or `adopt` of `run` under `root` handed the
/// run to as it returned — journalled as the run's `adoption`th adoption, counted
/// from one — which waits on the run's decision; ended when the journey drops it.
#[cfg(unix)]
fn handed_off(root: &Path, run: &str, adoption: usize) -> RetainedDriver {
    let adopted = || -> Vec<u32> {
        fs::read_to_string(root.join(run).join("events.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .filter(|event| event["kind"] == "driver-adopted")
            .filter_map(|event| event["payload"]["pid"].as_u64())
            .filter_map(|pid| u32::try_from(pid).ok())
            .collect()
    };
    eventually("the attached launch or adoption handed the run on", || {
        adopted().len() >= adoption
    });
    RetainedDriver(adopted()[adoption - 1])
}

/// Wait until the driver of `run` under `root` has taken up the decisions on
/// `decided` and can do nothing more without a person, as the engine's own
/// `status RUN --json` reads it: the run has ended, or it is paused on a
/// decision none of `decided` names. A retained driver applies an attestation
/// itself and drives the run on, so nothing here runs `adopt`.
#[cfg(unix)]
fn driven_past(root: &Path, run: &str, decided: &[&str]) {
    let deadline = std::time::Instant::now() + DRIVER_PATIENCE;
    loop {
        let reading = match onepipeline::verbs::status(root, Some(run)) {
            Ok(onepipeline::verbs::Status::Run(status)) => {
                Some(onepipeline::views::reading(&status.view))
            }
            _ => None,
        };
        // A pause reads from the decision the driver journalled, which it
        // journals before it records the action's `waiting` settlement; only
        // that record makes the action one an attestation can complete.
        let journal = fs::read_to_string(root.join(run).join("events.jsonl")).unwrap_or_default();
        let settled_waiting = |action: &String| {
            journal
                .lines()
                .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                .any(|record| {
                    record["kind"] == "node-settled"
                        && record["labels"]["node"] == json!(action)
                        && record["payload"]["status"] == "waiting"
                })
        };
        let done = reading.as_ref().is_some_and(|reading| {
            reading.ending.is_some()
                || reading.paused.as_ref().is_some_and(|paused| {
                    paused.human_actions.iter().all(settled_waiting)
                        && decided
                            .iter()
                            .all(|node| !paused.human_actions.iter().any(|waiting| waiting == node))
                })
        });
        if done {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the driver of {run} neither waited on a decision past {decided:?} nor let go within \
             {DRIVER_PATIENCE:?}; the engine reads it as {}",
            reading.map_or_else(
                || "unreadable".to_owned(),
                |reading| serde_json::to_string(&reading).expect("a reading serializes")
            )
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The launch record of `run` under `root`, as the engine last wrote it.
#[cfg(unix)]
fn launch_record(root: &Path, run: &str) -> Value {
    serde_json::from_str(
        &fs::read_to_string(root.join(run).join("launch.json")).expect("the launch record"),
    )
    .expect("the launch record parses")
}

// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] these read journeys produce records with the pinned engine CLI already provisioned by this tier, then query the real read API. They need only that existing setup and local files; no additional host prerequisite or reusable expensive setup belongs behind another project edge.
/// A run a host launched with its own template root and the rendered-only check
/// on, over a `local-md` store, is adopted through the pinned CLI once its approval is
/// attested, and the driver the adoption retains dispatches the rendered node.
///
/// The launch is the released engine's own `start`: it resolved the root it was
/// handed relative to the launch directory, held the plan to it and to being
/// rendered, and recorded both. Adoption reloads no plan from the store and runs
/// no rendered-only check, so what it owes those settings is to leave them as the
/// launch recorded them.
#[cfg(unix)]
#[test]
fn an_adoption_of_a_run_launched_with_a_template_root_and_require_rendered_dispatches_it() {
    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    let log = dir.join("harness.log");
    // llmlint: ignore-block[e2e_not_mocked] the harness program is the one process this journey stands in for, on the terms `write_harness_standin` states: a real one bills a model call and answers differently on each run. What this journey is about — the released engine's `start` over a real `local-md` store, the pinned engine CLI, the retained driver and the executor that dispatches the rendered task — is all real, and the stand-in only records that the dispatch reached it.
    let standin = write_harness_standin(&dir, &log);
    // llmlint: ignore-end[e2e_not_mocked]
    write_extending_config(&dir, &standin);
    let graph = write_node_scope_graph(&dir);
    let (run, template_root) = launch_rendered_over_local_md_store(&root, &dir, &graph);

    let launched = launch_record(&root, &run);
    assert_eq!(
        launched[onepipeline::templates::ROOT_KEY],
        json!(template_root.display().to_string()),
        "the launch did not record the root it was handed, resolved: {launched}"
    );
    assert_eq!(
        launched[onepipeline::templates::REQUIRE_RENDERED_KEY],
        json!(true),
        "{launched}"
    );
    assert_eq!(
        launched["node_graph"],
        json!(graph.display().to_string()),
        "the launch did not read the graph {NODE_GRAPH_ENV} names: {launched}"
    );

    // Where the dispatch runs and where its turn records itself, named for the
    // reasons `an_adopted_dispatch_runs_under_the_harness_its_configs_parent_names`
    // gives.
    let state = dir.join("state");
    let serving = Serving::start_in_as_with_env(
        workspace,
        fixture_run::SESSION,
        &[
            ("ONEPIPELINE_PROJECT_DIR", &dir.display().to_string()),
            ("XDG_STATE_HOME", &state.display().to_string()),
        ],
    );
    engine_attest(&serving.runs_root(), &run, fixture_run::APPROVAL_NODE_ID)
        .expect("the engine attests the ready action");
    let pid = serving.drive_fixture(run.as_str());
    let driver = RetainedDriver(pid);

    let kinds = |address| {
        events_on(&http::get(address, &format!("/api/v2/runs/{run}/timeline?scope=run")).json())
            .iter()
            .map(|event| event["kind"].clone())
            .collect::<Vec<_>>()
    };
    eventually("the adopted driver dispatched the rendered node", || {
        kinds(serving.address).contains(&json!("node-dispatched"))
    });
    assert!(
        kinds(serving.address).contains(&json!("driver-adopted")),
        "{:?}",
        kinds(serving.address)
    );
    eventually("the dispatch ran the harness on the rendered task", || {
        fs::read_to_string(&log).is_ok_and(|ran| ran.contains("Do the work the graph dispatches."))
    });

    // The adoption rewrote the launch record — it counts itself there — and
    // left the template settings the launch resolved exactly as they were.
    let record = launch_record(&root, &run);
    assert_eq!(record["adoptions"], json!(1), "{record}");
    for key in [
        onepipeline::templates::ROOT_KEY,
        onepipeline::templates::REQUIRE_RENDERED_KEY,
    ] {
        assert_eq!(record[key], launched[key], "{key}: {record}");
    }
    drop(driver);
    serving.stop_on(Stop::Terminate);
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]

/// The `local-md` source [`launch_copied_from_plan_task_renderings`] copies the
/// plan into: a second folder of Markdown beside the fixture's, configured in the
/// same `onetaskgraph.yaml`.
#[cfg(unix)]
const COPY_DESTINATION: &str = "plan-home";

/// Launch a run the way a host whose plan was drafted in one source and homed in
/// another does, with the released `onepipeline` this crate pins.
///
/// The plan is drafted in the fixture's `local-md` source: its approval
/// [`fixture_run::APPROVAL_NODE_ID`] and the agent node
/// [`fixture_run::DISPATCH_NODE_ID`] it gates, each rendered by the store from
/// the engine's built-in `plan-task`, as `onepipeline template resolve` states it.
/// The store this crate links then copies the project and its tasks into
/// [`COPY_DESTINATION`] — the call `onetaskgraph project copy --tasks` makes —
/// and `start` launches the copy under the rendered-only check. Its driver
/// settles the approval as waiting and lets go.
///
/// Answers the run id and the copy's report, project first.
#[cfg(unix)]
fn launch_copied_from_plan_task_renderings(
    root: &Path,
    dir: &Path,
    node_graph: &Path,
) -> (String, onetaskgraph_core::CopyReport) {
    fixture_run::configure_local_md_store(dir);
    let configuration = dir.join("onetaskgraph.yaml");
    let drafts = fs::read_to_string(&configuration).expect("the store configuration");
    let home_store = dir.join("home-store");
    fs::create_dir_all(&home_store).expect("the destination's folder");
    fs::write(
        &configuration,
        format!(
            "{drafts}  {COPY_DESTINATION}:\n    plugin: local-md\n    config:\n      root: {:?}\n",
            home_store.display().to_string()
        ),
    )
    .expect("the store configuration with its destination");
    let onepipeline =
        |arguments: &[&str]| provisioned_onepipeline(root, dir, node_graph, arguments);

    let loader = onepipeline(&[
        "template",
        "resolve",
        onepipeline::templates::BUILT_IN,
        "--json",
    ]);
    let input = onetaskgraph_core::TemplateInput::Loader(
        onetaskgraph_core::LoaderDocument::from_json(&String::from_utf8_lossy(&loader))
            .expect("the engine states a loader document"),
    );
    let rendered = |criterion: &str| {
        let answers = onetaskgraph_core::Answers::from_yaml(&format!(
            "acceptance_criteria:\n  - {criterion}\n"
        ))
        .expect("the answers");
        let rendering = input
            .load()
            .expect("plan-task loads")
            .render(&answers)
            .expect("plan-task renders");
        onetaskgraph_core::Body::rendered(&input, rendering).expect("a rendering")
    };
    let approval = create_store_task(
        dir,
        "Approve the change",
        rendered("The change is approved."),
        &[
            ("onepipeline.id", json!(fixture_run::APPROVAL_NODE_ID)),
            ("onepipeline.kind", json!("human")),
        ],
        &[],
    );
    create_store_task(
        dir,
        "Resolve the config chain",
        rendered("The work is done."),
        &[
            ("onepipeline.id", json!(fixture_run::DISPATCH_NODE_ID)),
            ("onepipeline.persona", json!("engineer")),
        ],
        &[&approval],
    );

    // An empty environment, so the host's own store configuration is not read.
    let loaded = onetaskgraph_core::config::load(
        dir,
        &onetaskgraph_core::Environment::from_os_pairs(Vec::new()),
        &onetaskgraph_core::config::Layer::default(),
    )
    .expect("the store configuration loads");
    let engine = onetaskgraph_core::Engine::build(&loaded.config, &loaded.secrets);
    let drafted = onetaskgraph_core::GlobalId::try_from(format!(
        "{}:{}",
        fixture_run::LOCAL_MD_SOURCE,
        fixture_run::LOCAL_MD_PROJECT
    ))
    .expect("a project id");
    let report = tokio::runtime::Runtime::new()
        .expect("a runtime")
        .block_on(
            engine.copy(&onetaskgraph_core::CopyRequest {
                items: onetaskgraph_core::CopyItems::new(vec![drafted]).expect("one item"),
                scope: onetaskgraph_core::CopyScope::Projects {
                    tasks: true,
                    documents: false,
                },
                status_policy: onetaskgraph_core::StatusPolicy::Source,
                destination: onetaskgraph_plugin_api::SourceName::try_from(
                    COPY_DESTINATION.to_owned(),
                )
                .expect("a source name"),
                match_by: None,
                target_task: None,
                into: None,
                recreate: false,
                create: false,
                dry_run: false,
                comments: false,
                no_link: false,
                expect: None,
                statuses: Vec::new(),
                conditions: onetaskgraph_core::CopyConditions::default(),
            }),
        )
        .expect("the store copies the plan");
    let home = report
        .items
        .first()
        .and_then(onetaskgraph_core::CopyOutcome::destination)
        .unwrap_or_else(|| panic!("the copy names where the project landed: {report:?}"))
        .to_string();

    let run = started_and_let_go(
        root,
        &onepipeline(&[
            "start",
            &home,
            "--detach",
            onepipeline::templates::REQUIRE_RENDERED_FLAG,
            "true",
        ]),
    );
    (run, report)
}

// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] these read journeys produce records with the pinned engine CLI already provisioned by this tier, then query the real read API. They need only that existing setup and local files; no additional host prerequisite or reusable expensive setup belongs behind another project edge.
/// A plan of `plan-task` renderings that the store this binary links copied into
/// another `local-md` source, launched from there under `--require-rendered true`,
/// is driven through the pinned CLI once its stopped driver's approval is attested,
/// and the engine driver loads the copy and
/// settles every node.
///
/// The copy is what a host's own tooling makes of a plan homed somewhere other
/// than where it was drafted: each task arrives carrying the `onetaskgraph.origin`
/// it was copied from and the `onetaskgraph.template` provenance whose
/// `body_digest` is what the destination stores. The settlements are read back
/// twice: off the run's own record the server serves, and off the copied tasks,
/// where the driver's write-back lands.
#[cfg(unix)]
#[test]
fn an_adopted_run_settles_a_store_copied_plan_launched_under_the_rendered_only_check() {
    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    let log = dir.join("harness.log");
    // llmlint: ignore-block[e2e_not_mocked] the harness program is the one process this journey stands in for, on the terms `write_harness_standin` states: a real one bills a model call and answers differently on each run. What this journey is about — the linked store's copy, the released engine's `start` over the copy, the pinned engine CLI and the retained driver that loads and settles it — is all real, and the stand-in only answers the one turn.
    let standin = write_harness_standin(&dir, &log);
    // llmlint: ignore-end[e2e_not_mocked]
    write_extending_config(&dir, &standin);
    let graph = write_node_scope_graph(&dir);
    let (run, report) = launch_copied_from_plan_task_renderings(&root, &dir, &graph);

    // Every task the copy filed carries where it came from and the rendering
    // it holds, and what it holds is what that provenance digests.
    let copied: Vec<String> = report
        .items
        .iter()
        .skip(1)
        .map(|item| {
            item.destination()
                .unwrap_or_else(|| panic!("a task the copy did not land: {report:?}"))
                .to_string()
        })
        .collect();
    assert_eq!(copied.len(), 2, "{report:?}");
    for id in &copied {
        let task = stored_task(&dir, id);
        let origin = task.metadata[onetaskgraph_core::GlobalId::ORIGIN_KEY]
            .as_str()
            .unwrap_or_else(|| panic!("{id} names no origin: {:?}", task.metadata))
            .to_owned();
        assert!(
            origin.starts_with(&format!("{}:", fixture_run::LOCAL_MD_SOURCE)),
            "{id} was not copied from the draft: {origin}"
        );
        let provenance: onetaskgraph_core::TemplateProvenance = serde_json::from_value(
            task.metadata[onetaskgraph_core::TemplateProvenance::KEY].clone(),
        )
        .unwrap_or_else(|error| panic!("{id} carries no provenance: {error}"));
        assert_eq!(
            provenance.template,
            format!("onepipeline:{}", onepipeline::templates::BUILT_IN),
            "{id}"
        );
        assert_eq!(
            provenance.body_digest.to_string(),
            onetaskgraph_core::template::body_digest(task.content.as_deref().unwrap_or_default()),
            "{id}'s provenance does not digest what the destination stores"
        );
    }
    let launched = launch_record(&root, &run);
    assert_eq!(
        launched[onepipeline::templates::REQUIRE_RENDERED_KEY],
        json!(true),
        "{launched}"
    );

    let state = dir.join("state");
    let serving = Serving::start_in_as_with_env(
        workspace,
        fixture_run::SESSION,
        &[
            ("ONEPIPELINE_PROJECT_DIR", &dir.display().to_string()),
            ("XDG_STATE_HOME", &state.display().to_string()),
        ],
    );
    let detail = || http::get(serving.address, &format!("/api/v2/runs/{run}")).json();
    assert_eq!(
        detail()["graph"]["node_status"][fixture_run::APPROVAL_NODE_ID],
        json!("waiting"),
        "{}",
        detail()["graph"]
    );
    engine_attest(&serving.runs_root(), &run, fixture_run::APPROVAL_NODE_ID)
        .expect("the engine attests the ready action");
    let pid = serving.drive_fixture(run.as_str());
    let driver = RetainedDriver(pid);

    eventually("the adopted driver settled the run", || {
        detail()["run"]["state"] == json!("settled")
    });
    let settled = detail();
    for node in [fixture_run::APPROVAL_NODE_ID, fixture_run::DISPATCH_NODE_ID] {
        assert_eq!(
            settled["graph"]["node_status"][node],
            json!("done"),
            "{node}: {}",
            settled["graph"]
        );
    }
    let kinds: Vec<Value> = events_on(
        &http::get(
            serving.address,
            &format!("/api/v2/runs/{run}/timeline?scope=run"),
        )
        .json(),
    )
    .iter()
    .map(|event| event["kind"].clone())
    .collect();
    for kind in ["driver-adopted", "node-dispatched"] {
        assert!(kinds.contains(&json!(kind)), "{kind}: {kinds:?}");
    }
    assert!(
        fs::read_to_string(&log).is_ok_and(|ran| ran.contains("The work is done.")),
        "the dispatch did not run the copied rendering"
    );
    eventually("each settlement reached its copied task", || {
        copied
            .iter()
            .all(|id| stored_task(&dir, id).status.name == "done")
    });
    for id in &copied {
        assert!(
            stored_task(&dir, id)
                .metadata
                .contains_key("onepipeline.settlement"),
            "{id}"
        );
    }
    drop(driver);
    serving.stop_on(Stop::Terminate);
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]

// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] these read journeys produce records with the pinned engine CLI already provisioned by this tier, then query the real read API. They need only that existing setup and local files; no additional host prerequisite or reusable expensive setup belongs behind another project edge.
/// A run the pinned engine wrote from first record to last — launched by its
/// `start` from a `local-md` project, each human action completed by its
/// `attest` and each pass driven by the driver that `start` retained — is served as that engine
/// recorded it: the plan the run holds, every node's status at each point the
/// run stopped, and its settlement, each read beside the engine's own record of
/// it rather than beside anything this journey wrote.
///
/// Every node is a human action, so no agent is dispatched and nothing in the
/// run stands in for anything: the store, the engine's verbs and this server
/// are the whole of it. The one write asked of the server — attesting the
/// sign-off before its approval is done — is refused by the engine this binary
/// links in the words the CLI's own refusal uses, and leaves the run as it was.
#[cfg(unix)]
#[test]
fn a_run_the_pinned_engine_launched_attested_and_settled_is_served_as_the_engine_recorded_it() {
    const SIGNOFF: &str = "signoff";
    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    let graph = write_node_scope_graph(&dir);
    fixture_run::configure_local_md_store(&dir);
    let approval = create_store_task(
        &dir,
        "Approve the change",
        onetaskgraph_core::Body::plain("Approve the change."),
        &[
            ("onepipeline.id", json!(fixture_run::APPROVAL_NODE_ID)),
            ("onepipeline.kind", json!("human")),
        ],
        &[],
    );
    create_store_task(
        &dir,
        "Sign off the change",
        onetaskgraph_core::Body::plain("Sign off the approved change."),
        &[
            ("onepipeline.id", json!(SIGNOFF)),
            ("onepipeline.kind", json!("human")),
        ],
        &[&approval],
    );
    let engine = |arguments: &[&str]| provisioned_onepipeline(&root, &dir, &graph, arguments);
    let (run, driver) = started_and_driven(
        &root,
        &engine(&[
            "start",
            &format!(
                "{}:{}",
                fixture_run::LOCAL_MD_SOURCE,
                fixture_run::LOCAL_MD_PROJECT
            ),
            "--detach",
        ]),
    );
    let recorded_statuses = || -> Value {
        let printed: Value =
            serde_json::from_slice(&engine(&["results", "--json", &run])).expect("results JSON");
        printed["nodes"]
            .as_array()
            .expect("the engine's nodes")
            .iter()
            .map(|node| {
                (
                    node["id"].as_str().expect("a node id").to_owned(),
                    node["status"].clone(),
                )
            })
            .collect::<serde_json::Map<_, _>>()
            .into()
    };
    let engine_plan: Value = serde_json::from_str(
        &fs::read_to_string(root.join(&run).join("plan.json")).expect("the engine's plan"),
    )
    .expect("the engine's plan parses");

    let serving = Serving::start_in_as_with_env(workspace, fixture_run::SESSION, &[]);
    let detail = || http::get(serving.address, &format!("/api/v2/runs/{run}")).json();
    let served_statuses = || detail()["graph"]["node_status"].clone();

    let launched = detail();
    let tasks = |plan: &Value| -> Vec<(Value, Value, Value)> {
        plan["tasks"]
            .as_array()
            .unwrap_or_else(|| panic!("a plan's tasks: {plan}"))
            .iter()
            .map(|task| {
                (
                    task["id"].clone(),
                    task["kind"].clone(),
                    task["deps"].clone(),
                )
            })
            .collect()
    };
    assert_eq!(
        tasks(&launched["graph"]["plan"]),
        tasks(&engine_plan),
        "the served plan is not the one the engine launched: {}",
        launched["graph"]["plan"]
    );
    assert_eq!(
        tasks(&engine_plan),
        vec![
            (
                json!(fixture_run::APPROVAL_NODE_ID),
                json!("human"),
                Value::Null
            ),
            (
                json!(SIGNOFF),
                json!("human"),
                json!([fixture_run::APPROVAL_NODE_ID])
            ),
        ],
        "{engine_plan}"
    );
    assert_eq!(
        launched["graph"]["plan"]["goal"]["text"],
        engine_plan["goal"]["text"]
    );

    let waiting = recorded_statuses();
    assert_eq!(
        waiting[fixture_run::APPROVAL_NODE_ID],
        json!("waiting"),
        "{waiting}"
    );
    assert_eq!(served_statuses(), waiting, "{}", detail()["graph"]);

    let premature = engine_attest(&serving.runs_root(), &run, SIGNOFF)
        .expect_err("the sign-off is not ready to attest");
    assert!(
        premature.contains("is not a ready, waiting human action"),
        "{premature}"
    );
    assert_eq!(served_statuses(), waiting);
    assert_eq!(recorded_statuses(), waiting);

    engine(&["attest", &run, fixture_run::APPROVAL_NODE_ID]);
    driven_past(&root, &run, &[fixture_run::APPROVAL_NODE_ID]);
    let approved = recorded_statuses();
    assert_eq!(
        approved,
        json!({ fixture_run::APPROVAL_NODE_ID: "done", SIGNOFF: "waiting" })
    );
    assert_eq!(served_statuses(), approved, "{}", detail()["graph"]);

    engine(&["attest", &run, SIGNOFF]);
    driven_past(&root, &run, &[SIGNOFF]);
    drop(driver);
    let settled = recorded_statuses();
    assert_eq!(
        settled,
        json!({ fixture_run::APPROVAL_NODE_ID: "done", SIGNOFF: "done" })
    );
    let served = detail();
    assert_eq!(
        served["graph"]["node_status"], settled,
        "{}",
        served["graph"]
    );
    assert_eq!(
        served["run"]["state"],
        json!("settled"),
        "{}",
        served["run"]
    );

    let result: Value = serde_json::from_str(
        &fs::read_to_string(root.join(&run).join("result.json")).expect("the engine's result"),
    )
    .expect("the engine's result parses");
    assert_eq!(result["ok"], json!(true), "{result}");
    for field in ["ok", "state"] {
        assert_eq!(
            served["graph"]["result"][field], result[field],
            "the served result's {field} is not the engine's: {}",
            served["graph"]["result"]
        );
    }
    for node in result["nodes"].as_array().expect("the result's nodes") {
        let id = node["id"].as_str().expect("a node id");
        assert_eq!(served["graph"]["node_status"][id], node["status"], "{id}");
    }
    let results = http::get(serving.address, &format!("/api/v2/runs/{run}/results"));
    assert_eq!(results.status, 200, "{}", results.body);
    assert_eq!(
        results.json()["rendered"],
        json!(String::from_utf8_lossy(&engine(&["results", &run]))),
        "the served results are not what the engine prints"
    );
    serving.stop_on(Stop::Terminate);
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]

// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] this read journey uses the tier's already provisioned engine and local files, with no additional prerequisite.
/// A settlement's write-back to a public plan store does not re-read the item to
/// screen what it already holds, so a stored term stays for `sources sanitize`,
/// and this reader still serves the settled run. No agent or forge is needed for
/// a human approval.
#[cfg(unix)]
#[test]
fn a_settlement_leaves_a_stored_term_and_is_read_through_the_status_and_node_routes() {
    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    let graph = write_node_scope_graph(&dir);
    let store = fixture_run::configure_local_md_store(&dir);
    let approval = create_store_task(
        &dir,
        "Approve the change",
        onetaskgraph_core::Body::plain("Approve the sample change."),
        &[
            ("onepipeline.id", json!(fixture_run::APPROVAL_NODE_ID)),
            ("onepipeline.kind", json!("human")),
        ],
        &[],
    );
    let configuration = dir.join("onetaskgraph.yaml");
    let config = fs::read_to_string(&configuration).expect("store configuration");
    fs::write(
        &configuration,
        format!("{}\nwrite_policy:\n  sanitize_command: [onevcs, boundary, sanitize]\n  replacements:\n    - term: velvetquasar\n      with: sample\n", config.replace("plugin: local-md", "visibility: public\n    plugin: local-md")),
    )
    .expect("a public destination");
    let engine = |arguments: &[&str]| provisioned_onepipeline(&root, &dir, &graph, arguments);
    let (run, driver) = started_and_driven(
        &root,
        &engine(&[
            "start",
            &format!(
                "{}:{}",
                fixture_run::LOCAL_MD_SOURCE,
                fixture_run::LOCAL_MD_PROJECT
            ),
            "--detach",
        ]),
    );
    // The driver writes the approval's `waiting` settlement back to its task
    // before it waits; a person's edit is one made after that write. It is two
    // writes: the settlement beside the word `queued`, then the waiting word
    // `todo`, which reads the task and writes it whole — so an edit landing
    // while that second write is under way was written over. The edit waits
    // for both.
    eventually("the waiting settlement reached the task", || {
        let metadata = stored_task(&dir, &approval.to_string()).metadata;
        metadata
            .get("onepipeline.settlement")
            .is_some_and(|settlement| settlement["status"] == "waiting")
            && metadata.get("onepipeline.projected_status") == Some(&json!("todo"))
    });
    // A person edits the board while approval waits. The settlement's narrow
    // write adds its metadata without re-reading the body to screen it.
    let approval = approval.to_string();
    let native = approval.split_once(':').expect("a source-qualified task").1;
    let path = store.join("tasks").join(format!("{native}.md"));
    let before = fs::read_to_string(&path).expect("the stored task");
    let poisoned = before.replace(
        "Approve the sample change.",
        "Approve the velvetquasar change.",
    );
    assert_ne!(poisoned, before, "the edit must reach the task body");
    fs::write(&path, &poisoned).expect("the board edit");
    let serving = Serving::start_in_as_with_env(workspace, fixture_run::SESSION, &[]);
    let detail_path = format!("/api/v2/runs/{run}");
    engine_attest(&serving.runs_root(), &run, "missing-node")
        .expect_err("nothing waits on a node the run does not have");
    assert_eq!(
        http::get(serving.address, &detail_path).json()["graph"]["node_status"]
            [fixture_run::APPROVAL_NODE_ID],
        json!("waiting")
    );
    engine(&["attest", &run, fixture_run::APPROVAL_NODE_ID]);
    driven_past(&root, &run, &[fixture_run::APPROVAL_NODE_ID]);
    drop(driver);
    let written = fs::read_to_string(&path).expect("the settlement write-back");
    assert!(
        written.contains("Approve the velvetquasar change."),
        "{written}"
    );
    assert!(!written.contains("Approve the sample change."), "{written}");
    assert!(stored_task(&dir, &approval)
        .metadata
        .contains_key("onepipeline.settlement"));
    let detail = http::get(serving.address, &detail_path);
    assert_eq!(detail.status, 200, "{}", detail.body);
    assert_eq!(detail.json()["run"]["state"], json!("settled"));
    assert_eq!(
        detail.json()["graph"]["node_status"][fixture_run::APPROVAL_NODE_ID],
        json!("done")
    );
    let status = http::get(serving.address, &format!("{detail_path}/status"));
    assert_eq!(status.status, 200, "{}", status.body);
    assert_eq!(
        status.json()["node_status"][fixture_run::APPROVAL_NODE_ID],
        json!("done")
    );
    let results = http::get(serving.address, &format!("{detail_path}/results"));
    assert_eq!(results.status, 200, "{}", results.body);
    let results = results.json();
    let rendered = results["rendered"]
        .as_str()
        .expect("the rendered node results");
    assert!(
        rendered.contains(fixture_run::APPROVAL_NODE_ID),
        "{rendered}"
    );
    assert!(rendered.contains("done"), "{rendered}");
    serving.stop_on(Stop::Terminate);
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]

/// The harness stand-in a dispatch here runs: it records the argv it was given
/// and the prompt it was handed, on one line, and answers as the adapter
/// expects, so a journey can read back *that* it ran and *what as*.
///
/// Where the engine opens the turn with control, the prompt is the first line
/// of its stdin: the `claude-code` adapter runs it `-p --input-format
/// stream-json` and writes the task as one `user` message, then holds stdin
/// open for control frames, so it reads that line and no more. Where oneharness
/// refuses control — on macOS a long `$TMPDIR` puts the control socket past the
/// 104-byte `sun_path` — the task rides stdin as plain text under `-p
/// --input-format text`, which closes stdin after it, so this reads all of it and
/// folds its lines onto the one; a oneharness before 0.34 put it in `-p`'s
/// positional with stdin empty instead. Either way the task is somewhere on the
/// one line.
///
/// The harness program is the one process this suite stands in for, and it is
/// the narrowest place to cut: everything above it — the pinned engine CLI, the
/// driver, the executor, the graph run, and the oneharness config loader that
/// picks this program — is the linked engine doing its own work. Standing in
/// for the engine instead, at `ONEPIPELINE_ONEAGENTGRAPH_BIN`, would be asking
/// a double whether the engine resolves a config chain.
#[cfg(unix)]
fn write_harness_standin(dir: &Path, log: &Path) -> PathBuf {
    write_named_harness_standin(dir, "fake-harness", log)
}

/// [`write_harness_standin`] under a name of the journey's choosing, so a
/// journey telling several configs apart reads which one a dispatch ran by the
/// program the record names.
#[cfg(unix)]
fn write_named_harness_standin(dir: &Path, name: &str, log: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let standin = dir.join(name);
    // The log path is written into the script rather than read from the
    // environment, because what this journey may not assume is anything about
    // the environment the engine composes for a dispatch — that composition is
    // part of what is under test.
    fs::write(
        &standin,
        format!(
            "#!/bin/sh\nIFS= read -r prompt\n\
             case \" $* \" in *' --input-format text '*) \
             prompt=\"$prompt $(tr '\\n' ' ')\";; esac\n\
             printf '%s %s %s\\n' \"$0\" \"$*\" \"$prompt\" >> {:?}\n\
             printf '{{\"type\":\"result\",\
             \"subtype\":\"success\",\"is_error\":false,\"result\":\"done\",\
             \"session_id\":\"standin\"}}\\n'\n",
            log.display().to_string()
        ),
    )
    .expect("the harness stand-in");
    fs::set_permissions(&standin, std::fs::Permissions::from_mode(0o755))
        .expect("chmod the harness stand-in");
    standin
}

/// A harness stand-in that also does a dispatch's work: it commits one file in
/// the directory it is run in, which for a lifecycle node is the worktree its
/// session was cut into, so the node has something to publish. The file is
/// named for the dispatch's process, so a session cut from a branch an earlier
/// dispatch committed to still has work of its own to commit.
///
/// Still the one process a journey stands in for — the commit is what a real
/// harness's agent leaves behind, and everything that finds it there, publishes
/// it and records where is the engine and `onevcs` doing their own work.
#[cfg(unix)]
fn write_committing_harness_standin(dir: &Path, log: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let standin = dir.join("committing-harness");
    fs::write(
        &standin,
        format!(
            "#!/bin/sh\nprintf '%s %s\\n' \"$0\" \"$*\" >> {:?}\n\
             printf 'the dispatch wrote this\\n' > work-$$.txt\n\
             git add work-$$.txt && git commit -q -m 'feat: the dispatch work' >&2 || exit 1\n\
             printf '{{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\
             \"result\":\"done\",\"session_id\":\"standin\"}}\\n'\n",
            log.display().to_string()
        ),
    )
    .expect("the committing harness stand-in");
    // Owner-only: the pinned CLI starts this journey's dispatch as this user.
    fs::set_permissions(&standin, std::fs::Permissions::from_mode(0o700))
        .expect("chmod the committing harness stand-in");
    standin
}

/// A oneharness config chain: `child.toml` names no harness of its own and
/// declares `parent.toml`, which names the one — and points it at the stand-in.
///
/// Split exactly the way an operator splits one, and the split is the assertion:
/// a reader that stopped at the child finds a config selecting no harness at
/// all, so a dispatch composed from it cannot run under `claude-code` by
/// accident. Only a reader that followed `extends` reaches the selection.
#[cfg(unix)]
fn write_extending_config(dir: &Path, standin: &Path) {
    fs::write(
        dir.join("parent.toml"),
        format!(
            "harnesses = [\"claude-code\"]\n\n[harness.claude-code]\nbin = {:?}\n",
            standin.display().to_string()
        ),
    )
    .expect("the parent config");
    fs::write(dir.join("child.toml"), "extends = \"./parent.toml\"\n").expect("the child config");
}

/// The node-scope graph a dispatch of the run's one node runs: one single-sided
/// member, naming the child of the config chain above.
///
/// Single-sided rather than the shipped default's two-party member, because a
/// single-sided member's turn is an `oneharness_core` library call — so the
/// chain is followed by the loader this binary links. The dispatch runs it in a
/// process of its own, and that process is *this executable* at its `drive`
/// verb rather than an installed sibling, which is what makes the resolution
/// under test this build's rather than whatever the host has on PATH.
#[cfg(unix)]
fn write_node_scope_graph(dir: &Path) -> PathBuf {
    let graph = dir.join("node-scope.yaml");
    fs::write(
        &graph,
        "version: 1\nname: node-scope\nmembers:\n  worker:\n    kind: oneharness\n    \
         oneharness_config: ./child.toml\n",
    )
    .expect("the node-scope graph");
    graph
}

// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] these read journeys produce records with the pinned engine CLI already provisioned by this tier, then query the real read API. They need only that existing setup and local files; no additional host prerequisite or reusable expensive setup belongs behind another project edge.
#[cfg(unix)]
#[test]
fn an_adopted_dispatch_runs_under_the_harness_its_configs_parent_names() {
    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    let log = dir.join("harness.log");
    let standin = write_harness_standin(&dir, &log);
    write_extending_config(&dir, &standin);
    let graph = write_node_scope_graph(&dir);
    let run = fixture_run::RUN_ID;
    fixture_run::write_awaiting_dispatch(&root, run, &dir, &graph);

    // The directory a dispatch of a direct node runs in, named rather than left
    // to default: that default is the server's own working directory, which for
    // this suite is the checkout it was built in — so a journey that dispatches
    // for real must say where, or the dispatch runs over this repository. The
    // state directory is named for the same reason: the turn records itself in
    // oneharness's history under it, behind a lock every harness turn on the
    // host otherwise shares, so a busy host would decide how long this waits.
    let state = dir.join("state");
    let serving = Serving::start_in_as_with_env(
        workspace,
        fixture_run::SESSION,
        &[
            ("ONEPIPELINE_PROJECT_DIR", &dir.display().to_string()),
            ("XDG_STATE_HOME", &state.display().to_string()),
        ],
    );
    let pid = serving.drive_fixture(run);
    let driver = RetainedDriver(pid);

    // The run's own record says the pinned engine CLI reached a real dispatch: the
    // node went ready, was dispatched, and the graph that dispatch composed
    // started a member. Nothing here is the journey's to write — each is the
    // engine's, read back off the timeline the server serves.
    let kinds = |address| {
        events_on(&http::get(address, &format!("/api/v2/runs/{run}/timeline?scope=run")).json())
            .iter()
            .map(|event| event["kind"].clone())
            .collect::<Vec<_>>()
    };
    eventually(
        "the adoption dispatched the node over its node-scope graph",
        || kinds(serving.address).contains(&json!("member-started")),
    );
    assert!(
        kinds(serving.address).contains(&json!("node-dispatched")),
        "{:?}",
        kinds(serving.address)
    );

    // And the member that started ran the harness the **parent** config names,
    // reached only by following the child's `extends`. The stand-in records the
    // argv and prompt it was given, so what is asserted is the whole answer: the program
    // the chain selected, composed by the `claude-code` adapter the parent
    // asked for, carrying this node's own task.
    eventually(
        "the dispatch ran the harness the parent config names",
        || fs::read_to_string(&log).is_ok_and(|ran| ran.contains("fake-harness")),
    );
    let ran = fs::read_to_string(&log).expect("the harness stand-in's record");
    assert!(
        ran.contains(&standin.display().to_string()),
        "the dispatch ran a harness the parent config did not name: {ran}"
    );
    assert!(
        ran.contains("Do the work the graph dispatches."),
        "the harness was not given this node's task: {ran}"
    );
    drop(driver);
    serving.stop_on(Stop::Terminate);
}

/// A harness stand-in whose turn holds until `<dir>/turn.go` exists, then starts
/// a child of its own and keeps running: the next provider process a dispatch
/// starts, placed by the journey rather than by a model's timing. It records its
/// own pid in `turn.pid` once its turn is open, and the child's in
/// `late-child.pid` once it has started it, each written whole by a rename so a
/// reader never meets half a pid.
#[cfg(unix)]
fn write_late_child_harness_standin(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let standin = dir.join("late-child-harness");
    let file = |name: &str| format!("{:?}", dir.join(name).display().to_string());
    fs::write(
        &standin,
        format!(
            "#!/bin/sh\nIFS= read -r prompt\n\
             echo $$ > {turn}.tmp && mv {turn}.tmp {turn}\n\
             while [ ! -f {go} ]; do sleep 0.05; done\n\
             sleep 600 &\n\
             echo $! > {child}.tmp && mv {child}.tmp {child}\n\
             wait\n",
            turn = file("turn.pid"),
            go = file("turn.go"),
            child = file("late-child.pid"),
        ),
    )
    .expect("the late-child harness stand-in");
    fs::set_permissions(&standin, std::fs::Permissions::from_mode(0o700))
        .expect("chmod the late-child harness stand-in");
    standin
}

#[cfg(unix)]
fn recorded_pid(path: &Path) -> u32 {
    eventually(&format!("{} to be recorded", path.display()), || {
        path.is_file()
    });
    fs::read_to_string(path)
        .expect("the recorded pid")
        .trim()
        .parse()
        .expect("a pid")
}

/// Whether the process `pid` names has ended, counting a zombie as ended: a
/// process whose parent the stop ended waits there only for `init` to reap it,
/// and runs nothing.
#[cfg(unix)]
fn process_ended(pid: u32) -> bool {
    if !process_is_live(pid) {
        return true;
    }
    let state = std::process::Command::new("ps")
        .args(["-o", "stat=", "-p", &pid.to_string()])
        .output()
        .expect("ps runs");
    let state = String::from_utf8_lossy(&state.stdout);
    state.trim().is_empty() || state.trim_start().starts_with('Z')
}

/// The connection by which the process `pid` holds at an engine ordering
/// failpoint listening on `listener`, within [`DRIVER_PATIENCE`].
///
/// The failpoint announces the pid of the process meeting it, and any other
/// process meeting it — one that inherited the same variable — is released at
/// once, so only `pid` is held.
#[cfg(unix)]
fn held_by(listener: &std::net::TcpListener, pid: u32) -> std::net::TcpStream {
    use std::io::{BufRead, Write};

    listener
        .set_nonblocking(true)
        .expect("a non-blocking listener");
    let deadline = std::time::Instant::now() + DRIVER_PATIENCE;
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                stream.set_nonblocking(false).expect("a blocking stream");
                stream
                    .set_read_timeout(Some(DRIVER_PATIENCE))
                    .expect("a read timeout");
                let mut announced = String::new();
                std::io::BufReader::new(&stream)
                    .read_line(&mut announced)
                    .expect("the failpoint announces its pid");
                if announced.trim() == pid.to_string() {
                    return stream;
                }
                (&stream).write_all(b"g").expect("release another process");
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(
                    std::time::Instant::now() < deadline,
                    "pid {pid} never met the failpoint within {DRIVER_PATIENCE:?}"
                );
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) => panic!("the failpoint's listener failed: {error}"),
        }
    }
}

/// End `pid` with `SIGKILL`, for a process this journey's own stand-in started
/// and recorded and the stop under test left running.
#[cfg(unix)]
fn end_recorded(pid: u32) {
    let Ok(raw) = i32::try_from(pid) else {
        return;
    };
    // SAFETY: the pid is one this journey's stand-in recorded for a process it
    // started; SIGKILL passes no memory to libc.
    unsafe {
        libc::kill(raw, libc::SIGKILL);
    }
}

/// A stop through `POST /api/v2/runs/{run}/stop` that reports success leaves no
/// process the run's node dispatch started running — including one the dispatch
/// started while the stop was in progress, after the stop had listed the tree it
/// was about to signal.
///
/// That is the race a stop under load meets: its listing is a moment old by the
/// time its signals go out, and a dispatch that starts its next provider turn
/// inside that moment starts a process no walk found, which is then handed to
/// `init` and runs on spending what the stop was asked to stop. The stop runs in
/// this server's process, through the engine it links, so the server is the one
/// told where to hold.
///
/// A body the route refuses first leaves the dispatch running, so a stop that
/// never reached the engine ends nothing.
#[cfg(unix)]
#[test]
fn a_stop_that_reports_success_leaves_no_process_its_dispatch_started_running() {
    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    // llmlint: ignore-block[e2e_not_mocked] the harness program is the one process this journey stands in for, on the terms `write_harness_standin` states: a real one bills a model call and cannot be told when to start its next process. What this journey is about — the pinned engine CLI's driver and dispatch, the route, and the stop the linked engine runs in the server — is all real, and the stand-in only starts a child when released and records its pid.
    let standin = write_late_child_harness_standin(&dir);
    // llmlint: ignore-end[e2e_not_mocked]
    write_extending_config(&dir, &standin);
    let graph = write_node_scope_graph(&dir);
    let run = fixture_run::RUN_ID;
    fixture_run::write_awaiting_dispatch(&root, run, &dir, &graph);

    // llmlint: ignore-block[tests_mirror_real_usage] which side of the stop's listing the dispatch starts its process on is the property, and no request can place it. The linked engine's own ordering failpoint only orders the real processes; the launch, the dispatch, the route, the stop and every outcome asserted are the real binaries' own.
    let listed = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback listener");
    let gate = listed.local_addr().expect("an address").to_string();
    let state = dir.join("state");
    let serving = Serving::start_in_as_with_env(
        workspace,
        fixture_run::SESSION,
        &[
            ("ONEPIPELINE_PROJECT_DIR", &dir.display().to_string()),
            ("XDG_STATE_HOME", &state.display().to_string()),
            ("ONEPIPELINE_TEST_STOP_LISTED_GATE", &gate),
        ],
    );
    let driver = serving.drive_fixture(run);
    let _driver = RetainedDriver(driver);
    let turn = recorded_pid(&dir.join("turn.pid"));

    let stop = format!("/api/v2/runs/{run}/stop");
    let refused = http::post(serving.address, &stop, r#"{"force": "yes"}"#);
    assert_eq!(refused.status, 422, "{}", refused.body);
    assert_eq!(refused.json()["error"]["code"], json!("invalid_request"));
    assert!(
        !process_ended(turn) && !process_ended(driver),
        "a stop the route refused ended the dispatch it never reached"
    );

    let late_child = dir.join("late-child.pid");
    let stopped = std::thread::scope(|scope| {
        let stopping =
            scope.spawn(|| http::post_within(serving.address, &stop, "", DRIVER_PATIENCE));
        // The stop has listed the tree and holds before signalling any of it.
        let mut at_the_listing = held_by(&listed, serving.pid());
        fs::write(dir.join("turn.go"), "go").expect("the turn is released");
        eventually("the dispatch to start a process after the listing", || {
            late_child.is_file()
        });
        std::io::Write::write_all(&mut at_the_listing, b"g").expect("the stop is released");
        stopping.join().expect("the stop answers")
    });
    // llmlint: ignore-end[tests_mirror_real_usage]
    let child = recorded_pid(&late_child);
    let started = [driver, turn, child];
    let left: Vec<u32> = started
        .iter()
        .copied()
        .filter(|pid| !process_ended(*pid))
        .collect();
    // Read the instant the stop answered, and only then cleaned up, by the pids
    // the journey started or its stand-in recorded: once their parents are gone
    // nothing else on this host reaches them.
    for pid in &left {
        end_recorded(*pid);
    }
    assert_eq!(stopped.status, 200, "{}", stopped.body);
    let stopped = stopped.json();
    assert_enveloped(&stopped);
    assert_eq!(stopped["stopped"], json!(true), "{stopped}");
    assert_eq!(stopped["teardown"], json!("signalled"), "{stopped}");
    assert!(
        left.is_empty(),
        "pids {left:?} of {started:?} — the driver, the dispatch's turn and the child that \
         turn started after the stop listed the tree — were still running once the stop \
         reported success"
    );
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]

// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] these read journeys produce records with the pinned engine CLI already provisioned by this tier, then query the real read API. They need only that existing setup and local files; no additional host prerequisite or reusable expensive setup belongs behind another project edge.
#[cfg(unix)]
#[test]
fn an_adopted_run_cuts_its_nodes_branch_at_the_name_the_linked_engine_renders() {
    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    let repo = scratch_repo::seed(&dir);
    let log = dir.join("harness.log");
    // llmlint: ignore[e2e_not_mocked] the harness program is the one process this
    // journey stands in for, on the terms `write_harness_standin` states: a real one
    // bills a model call and answers differently on each run. Everything the branch
    // under test passes through — the pinned engine CLI, the retained driver, the engine's
    // executor and graph run, and the linked `onevcs` cutting the session over real
    // git — is real, and the stand-in only commits the work a real agent would leave.
    let standin = write_committing_harness_standin(&dir, &log);
    write_extending_config(&dir, &standin);
    let graph = write_node_scope_graph(&dir);
    let run = fixture_run::RUN_ID;
    let node = fixture_run::DISPATCH_NODE_ID;
    fixture_run::write_awaiting_session(
        &root,
        run,
        &dir,
        &graph,
        &repo.alias,
        scratch_repo::BASE_BRANCH,
    );

    let state = dir.join("state");
    let serving = Serving::start_in_as_with_env(
        workspace,
        fixture_run::SESSION,
        &[
            ("ONEPIPELINE_PROJECT_DIR", &dir.display().to_string()),
            ("XDG_STATE_HOME", &state.display().to_string()),
            (
                scratch_repo::GIT_CONFIG_ENV,
                &repo.gitconfig.display().to_string(),
            ),
            // `onevcs`'s shipped default rather than whatever this host prefixes
            // its branches with: the prefix is that library's, and what this
            // journey asks about is the name the engine proposed under it.
            (onevcs::branches::PREFIX_ENV, ""),
        ],
    );
    let pid = serving.drive_fixture(run);
    let driver = RetainedDriver(pid);

    // The adopted driver opened the node's session, the stand-in committed onto
    // it, and the lifecycle published it onto the scratch origin: every step the
    // engine's and `onevcs`'s own, read back off the run's served detail.
    let detail = || http::get(serving.address, &format!("/api/v2/runs/{run}")).json();
    eventually("the adopted run's node settled", || {
        matches!(
            detail()["graph"]["node_status"][node].as_str(),
            Some("done" | "failed")
        )
    });
    let detail = detail();
    assert_eq!(
        detail["graph"]["node_status"][node],
        json!("done"),
        "{}",
        detail["graph"]
    );
    assert!(
        fs::read_to_string(&log).is_ok_and(|ran| ran.contains("committing-harness")),
        "the node settled without the harness running"
    );

    // What the linked engine renders for this run's own plan and node, asked of
    // the engine's own renderer over the template the launch retained: the plan
    // names no task key, so the name carries the plan's name and the node's id.
    let rendered = onepipeline::branchname::render(
        onepipeline::branchname::DEFAULT_TEMPLATE,
        &json!({
            "task": { "id": "", "title": "", "delivers": [] },
            "plan": { "name": fixture_run::SESSION_PLAN_NAME, "id": fixture_run::PLAN_PROJECT },
            "node": { "id": node },
            "run": run,
        }),
    )
    .expect("the engine's default template renders over this plan");
    assert!(
        rendered.contains(fixture_run::SESSION_PLAN_NAME) && rendered.contains(node),
        "the engine rendered a name carrying neither the plan nor the node: {rendered}"
    );
    // And not the name `onevcs` derives when it is handed none — `onevcs/<session
    // token>`, which is the branch every engine before the template cut here.
    assert!(!rendered.starts_with("onevcs/"), "{rendered}");

    // The branch the served node detail names, both where the engine's fold
    // records it and where the node's publication evidence reads it from.
    assert_eq!(
        detail["graph"]["node_results"][node]["branch"],
        json!(rendered),
        "{}",
        detail["graph"]
    );
    assert_eq!(
        detail["node_details"][node]["publication"]["branch"],
        json!(rendered),
        "{}",
        detail["node_details"]
    );

    // And the branch the timeline route serves for the node's publication, which
    // is the one the `session-opened` `onevcs` relayed names.
    let timeline = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/timeline?scope=run"),
    )
    .json();
    let publications: Vec<&Value> = timeline["spans"]
        .as_array()
        .expect("spans")
        .iter()
        .filter(|span| span["kind"] == json!("publication") && span["node_id"] == json!(node))
        .collect();
    assert_eq!(publications.len(), 1, "{timeline}");
    assert_eq!(publications[0]["label"], json!(rendered), "{timeline}");
    assert!(
        events_on(&timeline).iter().any(
            |event| event["kind"] == json!("session-opened") && event["node_id"] == json!(node)
        ),
        "the timeline lists no session-opened for the node: {timeline}"
    );
    drop(driver);
    serving.stop_on(Stop::Terminate);
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]

// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] these read journeys produce records with the pinned engine CLI already provisioned by this tier, then query the real read API. They need only that existing setup and local files; no additional host prerequisite or reusable expensive setup belongs behind another project edge.
/// A node whose session opened on a worktree the repository's `post-checkout`
/// failed to provision is served as before: onepipeline 0.104 raises a
/// non-blocking `provisioning-failed` surface for that session and the session
/// opens regardless, so the run detail answers with the node, its status, its
/// branch and its publication exactly as for any other dispatched node, and the
/// surface reaches a reader as the engine queued it. Every record here is the
/// linked engine's and `onevcs`'s own: the hook fails under real git, `onevcs`
/// records it on the session's stream, and the engine raises the surface.
#[cfg(unix)]
#[test]
fn a_node_whose_worktree_provisioning_failed_is_served_as_the_engine_recorded_it() {
    const HOOK_SAID: &str = "the toolchain did not install";
    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    let repo = scratch_repo::seed(&dir);
    scratch_repo::commit_post_checkout(
        &repo,
        &format!("#!/bin/sh\necho '{HOOK_SAID}' >&2\nexit 3\n"),
    );
    let log = dir.join("harness.log");
    // llmlint: ignore[e2e_not_mocked] the stand-in replaces only the harness program, which bills a model call (`write_harness_standin`); every layer this journey asserts on — the hook under real git, onevcs cutting the session and the pinned engine raising the surface — runs for real.
    let standin = write_committing_harness_standin(&dir, &log);
    write_extending_config(&dir, &standin);
    let graph = write_node_scope_graph(&dir);
    let run = fixture_run::RUN_ID;
    let node = fixture_run::DISPATCH_NODE_ID;
    fixture_run::write_awaiting_session(
        &root,
        run,
        &dir,
        &graph,
        &repo.alias,
        scratch_repo::BASE_BRANCH,
    );

    let state = dir.join("state");
    let serving = Serving::start_in_as_with_env(
        workspace,
        fixture_run::SESSION,
        &[
            ("ONEPIPELINE_PROJECT_DIR", &dir.display().to_string()),
            ("XDG_STATE_HOME", &state.display().to_string()),
            (
                scratch_repo::GIT_CONFIG_ENV,
                &repo.gitconfig.display().to_string(),
            ),
            (onevcs::branches::PREFIX_ENV, ""),
        ],
    );
    let pid = serving.drive_fixture(run);
    let driver = RetainedDriver(pid);

    let detail = || http::get(serving.address, &format!("/api/v2/runs/{run}"));
    eventually("the adopted run's node settled", || {
        matches!(
            detail().json()["graph"]["node_status"][node].as_str(),
            Some("done" | "failed")
        )
    });

    // The engine's own record: the surface it queued for the failed session,
    // read off the journal it wrote rather than off anything served.
    let journal = fs::read_to_string(serving.run_dir(run).join("events.jsonl"))
        .expect("the engine's journal");
    let queued: Vec<Value> = journal
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|record| {
            record["kind"] == json!("planner-surface-queued")
                && record["payload"]["kind"] == json!("provisioning-failed")
        })
        .collect();
    assert_eq!(queued.len(), 1, "{journal}");
    let message = queued[0]["payload"]["message"]
        .as_str()
        .expect("the surface's message");
    assert!(
        message.contains(&format!("node: {node}"))
            && message.contains("hook: post-checkout")
            && message.contains("ended: exited with status 3")
            && message.contains(HOOK_SAID),
        "{message}"
    );
    assert_eq!(queued[0]["payload"]["blocking"], json!(false));

    let served = detail();
    assert_eq!(served.status, 200, "{}", served.body);
    let served = served.json();
    assert_enveloped(&served);
    assert_eq!(served["run"]["run_id"], json!(run), "{}", served["run"]);
    assert_eq!(served["graph"]["run_id"], json!(run));
    assert_eq!(
        served["graph"]["node_status"][node],
        json!("done"),
        "{}",
        served["graph"]
    );
    assert!(
        fs::read_to_string(&log).is_ok_and(|ran| ran.contains("committing-harness")),
        "the node settled without the harness running"
    );
    let branch = served["graph"]["node_results"][node]["branch"]
        .as_str()
        .unwrap_or_else(|| panic!("the node's branch: {}", served["graph"]))
        .to_owned();
    assert!(branch.contains(node), "{branch}");
    assert_eq!(
        served["node_details"][node]["publication"]["branch"],
        json!(branch),
        "{}",
        served["node_details"]
    );

    let timeline = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/timeline?scope=run"),
    );
    assert_eq!(timeline.status, 200, "{}", timeline.body);
    let events = events_on(&timeline.json());
    assert!(
        events
            .iter()
            .any(|event| event["kind"] == json!("worktree-provision-failed")
                && event["node_id"] == json!(node)),
        "the timeline lists no worktree-provision-failed for the node: {events:?}"
    );
    let surfaced: Vec<&Value> = events
        .iter()
        .filter(|event| event["surface"]["kind"] == json!("provisioning-failed"))
        .map(|event| &event["surface"])
        .collect();
    assert_eq!(
        surfaced,
        [&json!({
            "kind": "provisioning-failed",
            "message": message,
            "source": queued[0]["payload"]["source"],
            "blocking": false,
        })],
        "{events:?}"
    );
    drop(driver);
    serving.stop_on(Stop::Terminate);
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]

// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] these read journeys produce records with the pinned engine CLI already provisioned by this tier, then query the real read API. They need only that existing setup and local files; no additional host prerequisite or reusable expensive setup belongs behind another project edge.
/// A run launched under a bus configuration declaring a message hook is read
/// and supervised through this server as the engine recorded it.
///
/// The launch is the pinned engine's own `start --bus-config` over a real
/// `local-md` store, and the hook is a real command on the channel's `replies`
/// queue: it drops any envelope carrying [`HOOK_DROPS`] and prints every other
/// back unchanged. The linked engine's own reply runs that hook on each
/// envelope it is handed, so a dropped envelope answers the engine's own `dropped`
/// receipt with nothing applied, and a kept one settles the node; the retained
/// driver then settles the run. The plan, the node statuses and the settlement
/// the server answers are each held to the records the engine wrote.
#[cfg(unix)]
#[test]
fn a_run_launched_with_a_bus_hook_is_served_and_supervised_as_the_engine_recorded_it() {
    use std::os::unix::fs::PermissionsExt;

    const HOOK_DROPS: &str = "hold-this-back";
    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    fixture_run::configure_local_md_store(&dir);
    let graph = write_node_scope_graph(&dir);
    let node = fixture_run::APPROVAL_NODE_ID;
    create_store_task(
        &dir,
        "Approve the change",
        onetaskgraph_core::Body::plain("Approve the change."),
        &[
            ("onepipeline.id", json!(node)),
            ("onepipeline.kind", json!("human")),
        ],
        &[],
    );
    let hook = dir.join("hold-back.sh");
    fs::write(
        &hook,
        format!(
            "#!/bin/sh\nline=$(cat)\ncase \"$line\" in\n  *{HOOK_DROPS}*) exit 0 ;;\nesac\n\
             printf '%s\\n' \"$line\"\n"
        ),
    )
    .expect("the hook");
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).expect("chmod the hook");
    let bus = dir.join("onemessagebus.yaml");
    fs::write(
        &bus,
        format!(
            "version: 1\ntransport: {{kind: local}}\nhooks:\n  - {{on: replies, command: [{:?}]}}\n",
            hook.display().to_string()
        ),
    )
    .expect("the bus configuration");

    let project = format!(
        "{}:{}",
        fixture_run::LOCAL_MD_SOURCE,
        fixture_run::LOCAL_MD_PROJECT
    );
    let run = started_and_let_go(
        &root,
        &provisioned_onepipeline(
            &root,
            &dir,
            &graph,
            &[
                "start",
                &project,
                "--detach",
                "--bus-config",
                &bus.display().to_string(),
            ],
        ),
    );
    // The engine recorded the hook as the launch declared it, so the bus every
    // writer of this run opens — this server's included — runs it.
    assert_eq!(
        launch_record(&root, &run)["bus_config"]["hooks"],
        json!([{ "on": "replies", "command": [hook.display().to_string()] }]),
    );

    let serving = Serving::start_in_as(workspace, fixture_run::SESSION);
    let run_dir = serving.run_dir(&run);
    let detail_path = format!("/api/v2/runs/{run}");
    let detail = || {
        let read = http::get(serving.address, &detail_path);
        assert_eq!(read.status, 200, "{}", read.body);
        let read = read.json();
        assert_enveloped(&read);
        read
    };
    let journal = || -> Vec<Value> {
        fs::read_to_string(run_dir.join("events.jsonl"))
            .expect("the engine's journal")
            .lines()
            .map(|line| serde_json::from_str(line).expect("a journal record"))
            .collect()
    };
    let settled_records = || -> Vec<Value> {
        journal()
            .into_iter()
            .filter(|record| {
                record["kind"] == json!("node-settled") && record["labels"]["node"] == json!(node)
            })
            .map(|record| record["payload"].clone())
            .collect()
    };

    // The plan served is the one the engine wrote: every task, every field of
    // each the server serves, as `plan.json` holds it.
    let launched = detail();
    let recorded: Value = serde_json::from_str(
        &fs::read_to_string(run_dir.join("plan.json")).expect("the engine's plan"),
    )
    .expect("the plan parses");
    let served_tasks = launched["graph"]["plan"]["tasks"]
        .as_array()
        .unwrap_or_else(|| panic!("the plan's tasks: {launched}"));
    let recorded_tasks = recorded["tasks"].as_array().expect("the recorded tasks");
    assert_eq!(served_tasks.len(), recorded_tasks.len(), "{launched}");
    for (served, recorded) in served_tasks.iter().zip(recorded_tasks) {
        for (key, value) in served.as_object().expect("a task") {
            assert_eq!(&recorded[key], value, "task field {key}: {recorded}");
        }
    }
    assert_eq!(served_tasks[0]["id"], json!(node));
    assert_eq!(launched["graph"]["plan"]["name"], recorded["name"]);
    // Each settlement also records the digest of the task it settled, which the
    // engine reads to redo changed work; this journey is about the status.
    let statuses = || -> Vec<Value> {
        settled_records()
            .into_iter()
            .map(|settlement| settlement["status"].clone())
            .collect()
    };
    assert_eq!(
        statuses(),
        [json!("waiting")],
        "the launch settled the approval as anything but waiting"
    );
    assert_eq!(launched["graph"]["node_status"][node], json!("waiting"));

    let reply = |envelope: Value| {
        engine_reply(&serving.runs_root(), &run, None, &envelope.to_string())
            .expect("the engine answers the reply")
    };
    let settle = |evidence: &str| {
        json!({"version": 2, "commands": [{
            "op": "settle", "id": node, "outcome": "done", "evidence": evidence,
        }]})
    };

    // The hook drops this envelope: the receipt is the engine's own `dropped`
    // one, the bus's drop log holds what the hook dropped, and nothing reached
    // the run — no command queued, no edit committed, the node still waiting.
    let dropped = reply(settle(HOOK_DROPS));
    assert_eq!(
        dropped["receipt"],
        json!({ "reply": 0, "state": "dropped", "commands": "dropped" }),
        "{dropped}"
    );
    let drop_log = fs::read_to_string(run_dir.join("channel").join("replies-dropped.jsonl"))
        .expect("the bus's drop log");
    let drops: Vec<Value> = drop_log
        .lines()
        .map(|line| serde_json::from_str(line).expect("a drop record"))
        .collect();
    assert_eq!(drops.len(), 1, "{drop_log}");
    assert_eq!(drops[0]["queue"], json!("replies"));
    assert_eq!(
        drops[0]["hook"]["command"],
        json!([hook.display().to_string()])
    );
    assert_eq!(
        drops[0]["message"]["commands"][0]["evidence"],
        json!(HOOK_DROPS)
    );
    assert!(
        !journal()
            .iter()
            .any(|record| record["kind"] == json!("edit-committed")),
        "a dropped envelope was committed"
    );
    assert_eq!(statuses(), [json!("waiting")]);
    assert_eq!(detail()["graph"]["node_status"][node], json!("waiting"));

    // The hook keeps this one, unchanged: the receipt says it applied and says
    // nothing of a hook, and the engine settles the approval from its evidence.
    const EVIDENCE: &str = "Approved in the browser";
    let kept = reply(settle(EVIDENCE));
    assert_eq!(
        kept["receipt"],
        json!({ "reply": 0, "state": "applied", "commands": "applied" }),
        "{kept}"
    );

    let pid = serving.drive_fixture(&run);
    let driver = RetainedDriver(pid);
    eventually("the adopted engine settled the hooked run", || {
        detail()["run"]["state"] == json!("settled")
    });
    eventually("the adopted engine let go", || !process_is_live(pid));
    drop(driver);

    // The settlement served is the one the engine journalled, field for field.
    let settlements = settled_records();
    assert_eq!(settlements.len(), 2, "{settlements:?}");
    let settlement = &settlements[1];
    assert_eq!(settlement["detail"], json!(EVIDENCE), "{settlement}");
    let settled = detail();
    assert_eq!(settled["graph"]["node_status"][node], settlement["status"]);
    let result = &settled["graph"]["node_results"][node];
    for key in ["status", "outcome", "detail"] {
        assert_eq!(result[key], settlement[key], "{key}: {result}");
    }
    let exited = journal()
        .into_iter()
        .rfind(|record| record["kind"] == json!("driver-exited"))
        .expect("the adopted driver's exit");
    assert_eq!(exited["payload"]["settlement"], json!("complete"));
    assert_eq!(settled["graph"]["result"]["state"], json!("complete"));
    assert_eq!(settled["graph"]["result"]["ok"], json!(true));
    serving.stop_on(Stop::Terminate);
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]

/// The recorded run [`a_run_launched_with_validators_is_read_as_its_engine_recorded_it`]
/// serves: launch record, plan and journal exactly as an engine linking a bus
/// that still had validators wrote them (`tests/fixtures/validators/README.md`).
const VALIDATORS_RUN: &str = "nx-heal-removal-revise";

/// A run an engine launched with `validators:` in its bus configuration, before
/// `onemessagebus` removed them, is read through this server as that engine
/// recorded it.
///
/// The linked engine no longer runs validators, so it reads such a record with
/// the key set aside: the plan, the node's status, its settlement and the run's
/// state are each held to the recorded files, and reading them leaves the
/// launch record byte for byte as it was written.
#[test]
fn a_run_launched_with_validators_is_read_as_its_engine_recorded_it() {
    let recorded = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/validators")
        .join(VALIDATORS_RUN);
    let read_recorded = |name: &str| -> String {
        fs::read_to_string(recorded.join(name)).expect("a recorded run file")
    };
    let launch: Value = serde_json::from_str(&read_recorded("launch.json")).expect("the launch");
    assert!(
        launch["bus_config"]["validators"]
            .as_array()
            .is_some_and(|validators| !validators.is_empty()),
        "the recorded launch declares no validators: {launch}"
    );
    let session = launch["session"].as_str().expect("the launching session");

    let serving = Serving::start_as(
        |runs| {
            let run = runs.join(VALIDATORS_RUN);
            fs::create_dir_all(&run).expect("the run directory");
            for name in ["launch.json", "plan.json", "events.jsonl"] {
                fs::copy(recorded.join(name), run.join(name)).expect("a recorded run file");
            }
        },
        session,
    );
    let run_dir = serving.run_dir(VALIDATORS_RUN);
    let detail_path = format!("/api/v2/runs/{VALIDATORS_RUN}");
    let read = http::get(serving.address, &detail_path);
    assert_eq!(read.status, 200, "{}", read.body);
    let detail = read.json();
    assert_enveloped(&detail);

    // The plan served is the one the engine wrote: every field the server
    // serves of each task is the one `plan.json` holds. The older plan names
    // no task `kind`, so that one alone is the default the linked engine reads
    // it as.
    let plan: Value = serde_json::from_str(&read_recorded("plan.json")).expect("the plan");
    let served_tasks = detail["graph"]["plan"]["tasks"]
        .as_array()
        .unwrap_or_else(|| panic!("the plan's tasks: {detail}"));
    let recorded_tasks = plan["tasks"].as_array().expect("the recorded tasks");
    assert_eq!(served_tasks.len(), recorded_tasks.len(), "{detail}");
    for (served, recorded) in served_tasks.iter().zip(recorded_tasks) {
        for (key, value) in served.as_object().expect("a task") {
            if recorded.get(key).is_none() && key == "kind" {
                assert_eq!(value, &json!("agent"), "{served}");
                continue;
            }
            assert_eq!(&recorded[key], value, "task field {key}: {recorded}");
        }
    }
    assert_eq!(detail["graph"]["plan"]["name"], plan["name"]);

    let journal: Vec<Value> = read_recorded("events.jsonl")
        .lines()
        .map(|line| serde_json::from_str(line).expect("a journal record"))
        .collect();
    let settlements: Vec<&Value> = journal
        .iter()
        .filter(|record| record["kind"] == json!("node-settled"))
        .collect();
    assert!(!settlements.is_empty(), "the recorded run settled no node");
    for record in settlements {
        let node = record["labels"]["node"].as_str().expect("a settled node");
        let settlement = &record["payload"];
        assert_eq!(
            detail["graph"]["node_status"][node], settlement["status"],
            "{node}: {detail}"
        );
        let result = &detail["graph"]["node_results"][node];
        for key in ["status", "outcome"] {
            assert_eq!(result[key], settlement[key], "{node} {key}: {result}");
        }
    }
    // Its one node failed and its driver exited. Only the host that recorded
    // the driver can prove it over by its pid, and there the failed node ends
    // the run; anywhere else the engine cannot, and a driver last heard from
    // long ago reads parked. The run was recorded on an operator's host, so
    // which of the two this journey sees depends on where it runs.
    assert!(
        journal
            .iter()
            .any(|record| record["kind"] == json!("driver-exited")),
        "the recorded driver never exited"
    );
    let here = onepipeline_ui::liveness::hostname();
    let state = if launch["host"] == json!(here) {
        "ended-failed"
    } else {
        "parked"
    };
    assert_eq!(
        detail["run"]["state"],
        json!(state),
        "recorded on {}, read on {here}: {}",
        launch["host"],
        detail["run"]
    );

    assert_eq!(
        fs::read_to_string(run_dir.join("launch.json")).expect("the served launch record"),
        read_recorded("launch.json"),
        "reading the run rewrote its launch record"
    );
}

/// A harness stand-in for a dispatch on either side of the publication boundary:
/// it records the argv it was given in `argv-<pid>.txt` under `records`, and the
/// prompt it was handed on stdin beside it in `stdin-<pid>.txt` — the first line,
/// which is the stream-json prompt frame, where the turn was opened with control,
/// and the whole of stdin under `--input-format text`, which closes it after the
/// prompt — and
/// commits one file under [`fixture_run::EXPORT_SOURCE_DIRECTORY`] in the
/// worktree it is run in — the one directory an export producer may change — in
/// words that name nothing private.
///
/// Still the one process a journey stands in for, on
/// [`write_committing_harness_standin`]'s terms: the commit is what a real agent
/// leaves behind, and keeping it, exporting it and publishing what builds on it
/// is the engine and `onevcs` doing their own work.
#[cfg(unix)]
fn write_exporting_harness_standin(dir: &Path, records: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    fs::create_dir_all(records).expect("the dispatch records directory");
    let standin = dir.join("exporting-harness");
    fs::write(
        &standin,
        format!(
            "#!/bin/sh\nIFS= read -r prompt\nprintf '%s\\n' \"$*\" > {records:?}/argv-$$.txt\n\
             case \" $* \" in *' --input-format text '*) rest=$(cat)\n\
             [ -n \"$rest\" ] && prompt=\"$prompt\n$rest\";; esac\n\
             printf '%s' \"$prompt\" > {records:?}/stdin-$$.txt\n\
             mkdir -p {dir}\nprintf 'a generic example\\n' > {dir}/sample-$$.md\n\
             git add {dir} && git commit -q -m 'feat: add a generic example' >&2 || exit 1\n\
             printf '{{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\
             \"result\":\"done\",\"session_id\":\"standin\"}}\\n'\n",
            records = records.display().to_string(),
            dir = fixture_run::EXPORT_SOURCE_DIRECTORY,
        ),
    )
    .expect("the exporting harness stand-in");
    // Owner read and execute: the one process that runs it is a dispatch this
    // journey's own server starts, as this user, and nothing writes it again.
    fs::set_permissions(&standin, std::fs::Permissions::from_mode(0o500))
        .expect("chmod the exporting harness stand-in");
    standin
}

/// Every dispatch [`write_exporting_harness_standin`] recorded under `records`:
/// each one's argv followed by the task it was handed, which the adapter writes
/// as a stream-json `user` frame on stdin where the turn has control and, where
/// oneharness refused it, as plain text on stdin under `--input-format text` or as
/// `-p`'s positional (see `write_harness_standin`) — so the text is read from
/// whichever carried it.
#[cfg(unix)]
fn dispatched_tasks(records: &Path) -> Vec<String> {
    fs::read_dir(records)
        .expect("the dispatch records")
        .map(|entry| entry.expect("a record").path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("argv-"))
        })
        .map(|path| {
            let argv = fs::read_to_string(&path).expect("an argv record");
            let stdin_of = path.with_file_name(
                path.file_name()
                    .and_then(|name| name.to_str())
                    .expect("a record name")
                    .replacen("argv-", "stdin-", 1),
            );
            let stdin = fs::read_to_string(&stdin_of).expect("a stdin record");
            let streamed = argv.contains("--input-format stream-json");
            let piped = argv.contains("--input-format text");
            if stdin.is_empty() {
                assert!(
                    !streamed && !piped,
                    "a turn that reads its prompt from stdin was written none: {argv}"
                );
                return argv;
            }
            if piped {
                return format!("{argv}{stdin}");
            }
            assert!(
                streamed,
                "a prompt reached stdin without a flag that reads it: {argv}"
            );
            let frame: Value = serde_json::from_str(&stdin).unwrap_or_else(|err| {
                panic!("the prompt is not a stream-json frame: {err}: {stdin}")
            });
            let text = frame["message"]["content"][0]["text"]
                .as_str()
                .unwrap_or_else(|| panic!("the prompt frame carries no text: {frame}"));
            format!("{argv}{text}")
        })
        .collect()
}

// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] these read journeys produce records with the pinned engine CLI already provisioned by this tier, then query the real read API. They need only that existing setup and local files; no additional host prerequisite or reusable expensive setup belongs behind another project edge.
/// The publication boundary of the engine this binary links, driven through
/// this server's routes over a plan spanning a private and a public repository
/// of one synthetic owner.
///
/// A live edit sent through the engine's own reply that gives the public repository an
/// ordinary dependency on the private node is refused in the engine's own
/// neutral words, naming no node, and leaves the graph as it was. The adoption
/// that follows dispatches both nodes through the pinned CLI driver:
/// the private producer keeps its branch, the engine exports the one directory
/// its export edge names into the public repository, and the public consumer
/// starts from that export — told only the neutral context the engine's contract
/// documents for its side, with nothing of the private side in it.
#[cfg(unix)]
#[test]
fn an_adopted_mixed_run_refuses_a_private_to_public_edge_and_hands_its_consumer_only_the_export() {
    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    let repos = scratch_repo::seed_boundary(&dir);
    let records = dir.join("dispatches");
    // llmlint: ignore[e2e_not_mocked] the harness program is the one process this
    // journey stands in for, on the terms `write_harness_standin` states. The engine's
    // reply, the pinned CLI driver, the engine's boundary, and the linked
    // `onevcs` keeping, exporting and publishing over real git are all real; the
    // stand-in only commits the work a real agent would leave.
    let standin = write_exporting_harness_standin(&dir, &records);
    write_extending_config(&dir, &standin);
    let graph = write_node_scope_graph(&dir);
    let run = fixture_run::RUN_ID;
    let producer = fixture_run::EXPORT_PRODUCER_NODE_ID;
    let consumer = fixture_run::EXPORT_CONSUMER_NODE_ID;
    fixture_run::write_awaiting_export(
        &root,
        run,
        &dir,
        &graph,
        &repos.private.alias,
        &repos.public.alias,
    );

    let state = dir.join("state");
    let project = dir.display().to_string();
    let state_home = state.display().to_string();
    let gitconfig = repos.private.gitconfig.display().to_string();
    let gh = repos.refusing_gh.display().to_string();
    // The project the run classifies its repositories by: the server's, and the
    // reply's, which reads the same plan home off its own process.
    let environment: [(&str, &str); 5] = [
        ("ONEPIPELINE_PROJECT_DIR", &project),
        ("XDG_STATE_HOME", &state_home),
        (scratch_repo::GIT_CONFIG_ENV, &gitconfig),
        (onevcs::branches::PREFIX_ENV, ""),
        (scratch_repo::GH_ENV, &gh),
    ];
    let serving = Serving::start_in_as_with_env(workspace, fixture_run::SESSION, &environment);
    let detail = || http::get(serving.address, &format!("/api/v2/runs/{run}")).json();
    let node_ids = |detail: &Value| -> Vec<String> {
        detail["graph"]["plan"]["tasks"]
            .as_array()
            .expect("the plan's tasks")
            .iter()
            .filter_map(|task| task["id"].as_str().map(str::to_owned))
            .collect()
    };
    let planned = node_ids(&detail());
    assert_eq!(planned, [producer, consumer]);

    // An ordinary dependency of a public node on the private one, relayed as a live
    // edit: refused by the engine before anything is applied, in words naming no node
    // — the ids it concerns may be private — and carrying the one way across.
    let ordinary = json!({"version": 3, "commands": [{"op": "add", "node": {
        "id": "outer",
        "repo": repos.public.alias,
        "persona": "engineer",
        "title": "feat: ship outer",
        "task": "Ship outer.\n\n## Acceptance criteria\n\n- outer is published.\n",
        "deps": [producer],
    }}]});
    // The reply is the CLI's, from the workspace and in the environment the server
    // runs under, so the engine classifies the run's repositories as it does there.
    let onevcs_home = dir
        .join(crate::serving::ONEVCS_HOME_DIR)
        .display()
        .to_string();
    let cache = dir.join("cache").display().to_string();
    let config = dir.join("config").display().to_string();
    let replying: Vec<(&str, &str)> = environment
        .iter()
        .copied()
        .chain([
            (crate::serving::ONEVCS_HOME_ENV, onevcs_home.as_str()),
            ("XDG_CACHE_HOME", cache.as_str()),
            ("XDG_CONFIG_HOME", config.as_str()),
        ])
        .collect();
    let said = cli_reply_in(
        &dir,
        &serving.runs_root(),
        run,
        &ordinary.to_string(),
        &replying,
    )
    .expect_err("the engine refuses the ordinary dependency");
    assert!(said.contains("ordinary dependency"), "{said}");
    assert!(
        said.contains("generalize -> preserve -> export -> consume"),
        "the refusal carries no guidance: {said}"
    );
    for named in ["outer", producer, consumer, scratch_repo::PRIVATE_ALIAS] {
        assert!(!said.contains(named), "the refusal names {named:?}: {said}");
    }
    assert_eq!(
        node_ids(&detail()),
        planned,
        "a refused edit changed the graph"
    );

    let pid = serving.drive_fixture(run);
    let driver = RetainedDriver(pid);
    eventually("both nodes of the mixed run settled", || {
        let graph = &detail()["graph"];
        [producer, consumer].iter().all(|node| {
            matches!(
                graph["node_status"][node].as_str(),
                Some("done" | "failed" | "skipped")
            )
        })
    });
    assert_the_consumer_built_on_the_export_alone(&detail(), &repos, &records);
    drop(driver);
    serving.stop_on(Stop::Terminate);
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]

// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] these read journeys produce records with the pinned engine CLI already provisioned by this tier, then query the real read API. They need only that existing setup and local files; no additional host prerequisite or reusable expensive setup belongs behind another project edge.
/// A **private coordinating** plan — a `local-md` project classified private,
/// holding the whole graph and its export edge, whose tasks state no visibility
/// of their own — launched by the released `start` this crate pins, attested
/// through the engine's own verb and adopted through the pinned CLI, keeps its public task
/// public and hands it only the export.
///
/// The engine this binary links classifies each task by its own declaration and
/// repositories, never by the project it is filed under. One that tightened every
/// task of a private project to private read the consumer, in the public
/// repository, as private — which no export consumer may be — and refused the
/// launch, so a coordinating plan could never carry a public task at all. Here
/// the served plan carries no classification for the consumer; a live edit relayed
/// through the engine's own reply is refused by the linked engine
/// with the coordination guidance that engine documents; and after the attest
/// verb releases the approval and the adoption drives the run, the export reached
/// the public origin and nothing private did.
#[cfg(unix)]
#[test]
fn an_adopted_private_coordination_run_keeps_its_public_task_public_and_hands_it_only_the_export() {
    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    let records = dir.join("dispatches");
    // llmlint: ignore-block[e2e_not_mocked] two third-party boundaries are doubled here and nothing else: `seed_boundary`'s refusing `gh`, because asking a real forge about a synthetic owner is a third-party host call no journey may make, and the harness program, on the terms `write_harness_standin` states, because a real one bills a model provider. The store, the released `start`, the engine's reply and attest, the pinned CLI driver, the engine's boundary, and the linked `onevcs` keeping, exporting and publishing over real git are all real; the stand-in only commits the work a real agent would leave.
    let repos = scratch_repo::seed_boundary(&dir);
    let standin = write_exporting_harness_standin(&dir, &records);
    // llmlint: ignore-end[e2e_not_mocked]
    write_extending_config(&dir, &standin);
    let graph = write_node_scope_graph(&dir);
    let producer = fixture_run::EXPORT_PRODUCER_NODE_ID;
    let consumer = fixture_run::EXPORT_CONSUMER_NODE_ID;

    fixture_run::configure_private_coordination_store(&dir);
    let criteria = |task: &str| {
        onetaskgraph_core::Body::plain(format!(
            "{task}\n\n## Acceptance criteria\n\n- The work is done.\n"
        ))
    };
    let approval = create_store_task(
        &dir,
        "Approve the example",
        onetaskgraph_core::Body::plain("Approve the example."),
        &[
            ("onepipeline.id", json!(fixture_run::APPROVAL_NODE_ID)),
            ("onepipeline.kind", json!("human")),
        ],
        &[],
    );
    let produced = create_store_task(
        &dir,
        "feat: generalize the example",
        criteria("Write a generic example of the work."),
        &[
            ("onepipeline.id", json!(producer)),
            ("onepipeline.repo", json!(repos.private.alias)),
            ("onepipeline.publish", json!("preserve")),
            ("onepipeline.persona", json!("engineer")),
        ],
        &[&approval],
    );
    create_store_task(
        &dir,
        "feat: add examples",
        criteria("Build the public examples on the exported one."),
        &[
            ("onepipeline.id", json!(consumer)),
            ("onepipeline.repo", json!(repos.public.alias)),
            ("onepipeline.persona", json!("engineer")),
        ],
        &[&produced],
    );

    let state = dir.join("state");
    let onevcs_home = dir.join(crate::serving::ONEVCS_HOME_DIR);
    let environment = [
        ("ONEPIPELINE_PROJECT_DIR", dir.display().to_string()),
        ("XDG_STATE_HOME", state.display().to_string()),
        (
            scratch_repo::GIT_CONFIG_ENV,
            repos.private.gitconfig.display().to_string(),
        ),
        (onevcs::branches::PREFIX_ENV, String::new()),
        (
            scratch_repo::GH_ENV,
            repos.refusing_gh.display().to_string(),
        ),
    ];
    let environment: Vec<(&str, &str)> = environment
        .iter()
        .map(|(key, value)| (*key, value.as_str()))
        .collect();
    let onevcs_home = onevcs_home.display().to_string();
    let launching: Vec<(&str, &str)> = environment
        .iter()
        .copied()
        .chain([(crate::serving::ONEVCS_HOME_ENV, onevcs_home.as_str())])
        .collect();
    let project = format!(
        "{}:{}",
        fixture_run::LOCAL_MD_SOURCE,
        fixture_run::LOCAL_MD_PROJECT
    );
    let run = started_and_let_go(
        &root,
        &provisioned_onepipeline_with_env(
            &root,
            &dir,
            &graph,
            &launching,
            &["start", &project, "--detach"],
        ),
    );

    let serving = Serving::start_in_as_with_env(workspace, fixture_run::SESSION, &environment);
    let detail = || http::get(serving.address, &format!("/api/v2/runs/{run}")).json();
    // The plan the server serves is the one the store's private project launched,
    // and its consumer carries no classification: nothing made it private.
    let launched = detail();
    let tasks = launched["graph"]["plan"]["tasks"]
        .as_array()
        .unwrap_or_else(|| panic!("the plan's tasks: {launched}"));
    let task = |id: &str| -> &Value {
        tasks
            .iter()
            .find(|task| task["id"] == json!(id))
            .unwrap_or_else(|| panic!("the plan holds no {id:?}: {launched}"))
    };
    assert!(
        task(consumer).get("classification").is_none(),
        "the private project made its public task private: {}",
        task(consumer)
    );

    // The supervision this server performs is its own linked engine's: a live edit
    // giving a public task an ordinary dependency on the private producer is
    // refused before anything is applied, naming nothing private, and the refusal
    // carries the coordination this engine documents — one private coordinating
    // plan whose tasks each keep their own visibility — rather than an older
    // engine's guidance, which said nothing of how such a plan is coordinated.
    let ordinary = json!({"version": 3, "commands": [{"op": "add", "node": {
        "id": "outer",
        "repo": repos.public.alias,
        "persona": "engineer",
        "title": "feat: ship outer",
        "task": "Ship outer.\n\n## Acceptance criteria\n\n- outer is published.\n",
        "deps": [producer],
    }}]});
    let said = engine_reply(&serving.runs_root(), &run, None, &ordinary.to_string())
        .expect_err("the engine refuses the ordinary dependency");
    assert!(
        said.contains(
            "inside one private coordinating plan whose tasks each keep their own visibility"
        ),
        "the refusal carries no coordination guidance: {said}"
    );
    for named in [
        "outer",
        producer,
        consumer,
        scratch_repo::PRIVATE_ALIAS,
        fixture_run::EXPORT_PLAN_NAME,
    ] {
        assert!(!said.contains(named), "the refusal names {named:?}: {said}");
    }
    assert_eq!(
        detail()["graph"]["plan"]["tasks"],
        launched["graph"]["plan"]["tasks"],
        "a refused edit changed the graph"
    );

    engine_attest(&serving.runs_root(), &run, fixture_run::APPROVAL_NODE_ID)
        .expect("the engine attests the ready action");
    let driver = RetainedDriver(serving.drive_fixture(&run));
    eventually("both nodes of the coordination run settled", || {
        let graph = &detail()["graph"];
        [producer, consumer].iter().all(|node| {
            matches!(
                graph["node_status"][node].as_str(),
                Some("done" | "failed" | "skipped")
            )
        })
    });
    assert_the_consumer_built_on_the_export_alone(&detail(), &repos, &records);
    drop(driver);
    serving.stop_on(Stop::Terminate);
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]

/// What a settled mixed run of [`fixture_run::EXPORT_PRODUCER_NODE_ID`] and
/// [`fixture_run::EXPORT_CONSUMER_NODE_ID`] owes, read off its served `detail`,
/// the two repositories' origins and the dispatches recorded under `records`: the
/// producer kept a neutral `export/` branch, the consumer settled `done` on a
/// neutral `public/` one, the public origin holds the exported directory and none
/// of the private history, and the consumer was told only the context the engine
/// documents for its side.
#[cfg(unix)]
fn assert_the_consumer_built_on_the_export_alone(
    detail: &Value,
    repos: &scratch_repo::BoundaryRepos,
    records: &Path,
) {
    let producer = fixture_run::EXPORT_PRODUCER_NODE_ID;
    let consumer = fixture_run::EXPORT_CONSUMER_NODE_ID;
    let results = &detail["graph"]["node_results"];
    assert_eq!(
        results[producer]["outcome"],
        json!("preserved"),
        "{results}"
    );
    assert_eq!(results[consumer]["status"], json!("done"), "{results}");
    let kept = results[producer]["branch"]
        .as_str()
        .unwrap_or_else(|| panic!("the producer kept no branch: {results}"));
    let landed_on = results[consumer]["branch"]
        .as_str()
        .unwrap_or_else(|| panic!("the consumer names no branch: {results}"));
    // Both branches are the engine's neutral ones: neither names the plan or a node.
    assert!(kept.starts_with("export/"), "{kept}");
    assert!(landed_on.starts_with("public/"), "{landed_on}");
    for name in [fixture_run::EXPORT_PLAN_NAME, producer, consumer] {
        for branch in [kept, landed_on] {
            assert!(!branch.contains(name), "{branch} names {name:?}");
        }
    }

    // What reached the public origin is the exported directory under the consumer's
    // target, and none of the private repository's own history.
    let on = |repo: &scratch_repo::ScratchRepo, args: &[&str]| -> String {
        let ran = on_origin(repo, args);
        assert!(
            ran.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&ran.stderr)
        );
        String::from_utf8_lossy(&ran.stdout).trim().to_owned()
    };
    let private_head = on(
        &repos.private,
        &["rev-parse", "--verify", &format!("refs/heads/{kept}")],
    );
    let public_tree = on(
        &repos.public,
        &["ls-tree", "-r", "--name-only", scratch_repo::BASE_BRANCH],
    );
    let exported_to = format!("{}/sample-", fixture_run::EXPORT_TARGET_DIRECTORY);
    assert!(
        public_tree
            .lines()
            .any(|path| path.starts_with(&exported_to)),
        "the export is not on the public base: {public_tree}"
    );
    assert!(
        !on_origin(
            &repos.public,
            &["cat-file", "-e", &format!("{private_head}^{{commit}}")]
        )
        .status
        .success(),
        "the producer's commit reached the public repository"
    );
    let public_history = on(&repos.public, &["log", "--all", "--format=%B%an%ae"]);
    for private_name in [
        scratch_repo::PRIVATE_ALIAS,
        producer,
        fixture_run::EXPORT_PLAN_NAME,
        kept,
    ] {
        assert!(
            !public_history.contains(private_name),
            "the public history names {private_name:?}:\n{public_history}"
        );
    }

    // What each side was told: the consumer's dispatch carries exactly the context the
    // engine's contract documents for an export's consumer, and nothing of the private
    // side; the producer is told it is the private side of a mixed plan.
    let dispatched = dispatched_tasks(records);
    assert_eq!(dispatched.len(), 2, "{dispatched:#?}");
    let told = |task: &str| -> &String {
        dispatched
            .iter()
            .find(|argv| argv.contains(task))
            .unwrap_or_else(|| panic!("no dispatch was given {task:?}: {dispatched:#?}"))
    };
    let producer_told = told("Write a generic example of the work.");
    assert!(
        producer_told.contains(r#""mixed":true,"clearance":"private""#),
        "{producer_told}"
    );
    let consumer_told = told("Build the public examples on the exported one.");
    let documented = json!({"boundary": {
        "mixed": true,
        "clearance": "public",
        "target_directory": fixture_run::EXPORT_TARGET_DIRECTORY,
    }})
    .to_string();
    assert!(
        consumer_told.contains(&documented),
        "{documented}\n{consumer_told}"
    );
    for private_name in [
        scratch_repo::PRIVATE_ALIAS,
        producer,
        fixture_run::EXPORT_PLAN_NAME,
        fixture_run::EXPORT_SOURCE_DIRECTORY,
        kept,
        &private_head,
    ] {
        assert!(
            !consumer_told.contains(private_name),
            "the public dispatch names {private_name:?}:\n{consumer_told}"
        );
    }
    // Whatever `onevcs` asked the public identity's host went to the stand-in this
    // journey named, which is what holds `scratch_repo::GH_ENV` to the library: under a
    // renamed variable the real `gh` would have been asked, and this record be empty.
    let asked = fs::read_to_string(&repos.gh_calls).unwrap_or_default();
    assert!(
        asked.contains(&format!("owner/{}", scratch_repo::PUBLIC_ALIAS)),
        "onevcs asked no host through {}: {asked:?}",
        scratch_repo::GH_ENV
    );
}

/// The plan writer a stacked-preserve journey adopts a run of.
#[cfg(unix)]
type WriteStacked = fn(&Path, &str, &Path, &Path, &str, &str) -> PathBuf;

/// Seed a scratch repository, write the stacked-preserve run `write` writes
/// against it, drive that run through the pinned engine CLI, and wait for
/// both its kept nodes to settle.
///
/// What comes back is the serving server, the repository, the run's served
/// detail once both settled, and the driver the adoption retained.
#[cfg(unix)]
fn adopt_stacked_preserve(
    write: WriteStacked,
) -> (Serving, scratch_repo::ScratchRepo, Value, RetainedDriver) {
    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    let repo = scratch_repo::seed(&dir);
    let log = dir.join("harness.log");
    // llmlint: ignore[e2e_not_mocked] the harness program is the one process these
    // journeys stand in for, on the terms `write_harness_standin` states. The pinned
    // CLI driver, the engine's placement and closeout, and the linked
    // `onevcs` cutting and keeping each session over real git are all real; the
    // stand-in only commits the work a real agent would leave.
    let standin = write_committing_harness_standin(&dir, &log);
    write_extending_config(&dir, &standin);
    let graph = write_node_scope_graph(&dir);
    let run = fixture_run::RUN_ID;
    write(
        &root,
        run,
        &dir,
        &graph,
        &repo.alias,
        scratch_repo::BASE_BRANCH,
    );

    let state = dir.join("state");
    let serving = Serving::start_in_as_with_env(
        workspace,
        fixture_run::SESSION,
        &[
            ("ONEPIPELINE_PROJECT_DIR", &dir.display().to_string()),
            ("XDG_STATE_HOME", &state.display().to_string()),
            (
                scratch_repo::GIT_CONFIG_ENV,
                &repo.gitconfig.display().to_string(),
            ),
            (onevcs::branches::PREFIX_ENV, ""),
        ],
    );
    let pid = serving.drive_fixture(run);
    let driver = RetainedDriver(pid);

    let detail = || http::get(serving.address, &format!("/api/v2/runs/{run}")).json();
    eventually("both kept nodes settled", || {
        let graph = &detail()["graph"];
        [
            fixture_run::STACK_BASE_NODE_ID,
            fixture_run::STACKED_NODE_ID,
        ]
        .iter()
        .all(|node| {
            matches!(
                graph["node_status"][node].as_str(),
                Some("done" | "failed" | "skipped")
            )
        })
    });
    let detail = detail();
    (serving, repo, detail, driver)
}

/// Run git against `repo`'s bare origin under its own config.
#[cfg(unix)]
fn on_origin(repo: &scratch_repo::ScratchRepo, args: &[&str]) -> std::process::Output {
    std::process::Command::new("git")
        .args(args)
        .current_dir(&repo.origin)
        .env(scratch_repo::GIT_CONFIG_ENV, &repo.gitconfig)
        .output()
        .expect("git runs")
}

// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] the same terms as
// `an_adopted_run_cuts_its_nodes_branch_at_the_name_the_linked_engine_renders` above: the
// compiled binary, `/bin/sh` stand-ins it writes itself and `git`, with each session cut
// and kept by the linked `onevcs` over a scratch repository in the journey's own
// workspace, settling in seconds.
#[cfg(unix)]
#[test]
fn a_kept_node_that_depends_on_a_kept_node_starts_from_the_branch_it_kept() {
    let run = fixture_run::RUN_ID;
    let harness = fixture_run::STACK_BASE_NODE_ID;
    let spike = fixture_run::STACKED_NODE_ID;
    // The server's own engine places the spike on the branch the harness kept
    // rather than refusing the plan or cutting it from the repository's base.
    let (serving, repo, detail, driver) =
        adopt_stacked_preserve(fixture_run::write_awaiting_stacked_preserve);
    for node in [harness, spike] {
        let result = &detail["graph"]["node_results"][node];
        assert_eq!(
            result["status"],
            json!("done"),
            "{node}: {}",
            detail["graph"]
        );
        assert_eq!(result["outcome"], json!("preserved"), "{node}: {result}");
    }
    let branch_of = |node: &str| -> String {
        detail["graph"]["node_results"][node]["branch"]
            .as_str()
            .unwrap_or_else(|| panic!("{node} names no kept branch: {}", detail["graph"]))
            .to_owned()
    };
    let (harness_branch, spike_branch) = (branch_of(harness), branch_of(spike));
    assert_ne!(harness_branch, spike_branch);

    // Each kept branch is on the bare origin, and the spike's descends from the
    // head the harness settled at: its session was cut from that kept branch, not
    // from the repository's base as 0.61.1 cut it, and it added work of its own.
    let origin = |args: &[&str]| on_origin(&repo, args);
    let head_of = |branch: &str| -> String {
        let read = origin(&["rev-parse", "--verify", &format!("refs/heads/{branch}")]);
        assert!(
            read.status.success(),
            "{branch} is not on the origin: {}",
            String::from_utf8_lossy(&read.stderr)
        );
        String::from_utf8_lossy(&read.stdout).trim().to_owned()
    };
    let (harness_head, spike_head) = (head_of(&harness_branch), head_of(&spike_branch));
    let harness_detail = detail["graph"]["node_results"][harness]["detail"]
        .as_str()
        .expect("the harness's settlement sentence");
    assert!(
        harness_detail.contains(&harness_head),
        "the harness settled at a head other than its kept branch's: {harness_detail}"
    );
    assert_ne!(
        spike_head, harness_head,
        "the spike kept no work of its own"
    );
    assert!(
        origin(&["merge-base", "--is-ancestor", &harness_head, &spike_head])
            .status
            .success(),
        "the spike's kept branch {spike_branch} at {spike_head} does not descend from the \
         harness's settled head {harness_head}"
    );
    let base_head = head_of(scratch_repo::BASE_BRANCH);
    assert_ne!(
        base_head, harness_head,
        "the harness kept no work of its own"
    );

    // And the spike settled after the harness did: its session opened only once
    // the harness's kept branch was there to start from.
    let timeline = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/timeline?scope=run"),
    )
    .json();
    let events = events_on(&timeline);
    let at = |kind: &str, node: &str| -> String {
        events
            .iter()
            .find(|event| event["kind"] == json!(kind) && event["node_id"] == json!(node))
            .and_then(|event| event["at"].as_str())
            .unwrap_or_else(|| panic!("no {kind} for {node}: {timeline}"))
            .to_owned()
    };
    assert!(
        at("node-settled", harness) <= at("session-opened", spike),
        "the spike's session opened before the harness settled: {timeline}"
    );
    drop(driver);
    serving.stop_on(Stop::Terminate);
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]

// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] the terms of the
// journey above, over the same setup.
#[cfg(unix)]
#[test]
fn a_kept_node_naming_its_own_base_beside_a_kept_dependency_is_refused_and_keeps_nothing() {
    let harness = fixture_run::STACK_BASE_NODE_ID;
    let spike = fixture_run::STACKED_NODE_ID;
    // The recovery half: a planner who also wrote `base_branch` on the spike gave
    // two answers to where its session starts. The engine resolves placement over
    // the whole plan, so it refuses at the first dispatch with that reason: the
    // harness fails before any session is cut, the spike is skipped behind it,
    // and the run stays readable over the API.
    let (serving, repo, detail, driver) =
        adopt_stacked_preserve(fixture_run::write_awaiting_stacked_preserve_with_its_own_base);
    let graph = &detail["graph"];
    let results = &graph["node_results"];
    assert_eq!(graph["node_status"][harness], json!("failed"), "{graph}");
    assert_eq!(
        results[harness]["outcome"],
        json!("infrastructure-failure"),
        "{results}"
    );
    let refusal = results[harness]["detail"].as_str().expect("the refusal");
    assert!(
        refusal.contains(&format!("node '{spike}' states base_branch"))
            && refusal.contains("two answers to where its session starts"),
        "{refusal}"
    );
    assert_eq!(graph["node_status"][spike], json!("skipped"), "{graph}");
    for node in [harness, spike] {
        assert!(
            results[node].get("branch").is_none(),
            "{node} names a branch: {results}"
        );
    }
    // Nothing was kept: the origin holds the base it was seeded with and no more.
    let heads = on_origin(
        &repo,
        &["for-each-ref", "--format=%(refname)", "refs/heads"],
    );
    assert!(
        heads.status.success(),
        "the origin's branches cannot be listed: {}",
        String::from_utf8_lossy(&heads.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&heads.stdout).trim(),
        format!("refs/heads/{}", scratch_repo::BASE_BRANCH)
    );
    drop(driver);
    serving.stop_on(Stop::Terminate);
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]

#[cfg(unix)]
#[test]
fn a_dispatch_whose_config_names_a_parent_that_is_not_there_settles_the_node() {
    // The recovery half of the journey above, over the same route and the same
    // chain: the child still declares a parent, and the parent is gone. A reader
    // that followed `extends` has nothing to fold and says so; the node settles
    // rather than the dispatch running under some default harness, and the run
    // stays readable over the API throughout.
    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    let log = dir.join("harness.log");
    let standin = write_harness_standin(&dir, &log);
    write_extending_config(&dir, &standin);
    fs::remove_file(dir.join("parent.toml")).expect("take the parent away");
    let graph = write_node_scope_graph(&dir);
    let run = fixture_run::RUN_ID;
    fixture_run::write_awaiting_dispatch(&root, run, &dir, &graph);

    let serving = Serving::start_in_as_with_env(
        workspace,
        fixture_run::SESSION,
        &[("ONEPIPELINE_PROJECT_DIR", &dir.display().to_string())],
    );
    let pid = serving.drive_fixture(run);
    let driver = RetainedDriver(pid);

    let detail = || http::get(serving.address, &format!("/api/v2/runs/{run}")).json();
    eventually(
        "the node settled rather than running under a harness",
        || detail()["graph"]["node_status"][fixture_run::DISPATCH_NODE_ID] == json!("failed"),
    );
    // Settled as the engine settles a dispatch that could not start: the member
    // died where it was composed, and the node carries that outcome rather than
    // a harness's.
    assert_eq!(
        detail()["graph"]["node_results"][fixture_run::DISPATCH_NODE_ID]["outcome"],
        json!("dispatch-died"),
        "{}",
        detail()
    );
    let kinds = events_on(
        &http::get(
            serving.address,
            &format!("/api/v2/runs/{run}/timeline?scope=run"),
        )
        .json(),
    )
    .iter()
    .map(|event| event["kind"].clone())
    .collect::<Vec<_>>();
    assert!(kinds.contains(&json!("member-died")), "{kinds:?}");
    // And the whole of the point: no harness ran at all. A chain that cannot be
    // read selects nothing, rather than falling back to whatever the host has.
    assert!(
        !log.exists(),
        "a harness ran for a config chain that could not be read: {}",
        fs::read_to_string(&log).unwrap_or_default()
    );
    drop(driver);
    serving.stop_on(Stop::Terminate);
}

/// A node-scope graph shaped as the engine's shipped one is: one two-party member
/// at the graph schema a member's `required_skills` begins at, so the node's
/// `skills` — and the turn ceiling beside them — are overrides it can apply.
#[cfg(unix)]
fn write_skilled_node_scope_graph(dir: &Path) -> PathBuf {
    fs::write(
        dir.join("oneharness.toml"),
        "run_mode = \"fallback\"\nharnesses = [\"claude-code\"]\n",
    )
    .expect("the harness configuration");
    fs::write(
        dir.join("onejudge.base.yaml"),
        "system_prompt: Do the work.\nuser:\n  persona: Review it.\n  done_when: the original \
         task is complete\n  max_turns: 12\n",
    )
    .expect("the conversation's base configuration");
    let graph = dir.join("node-scope.yaml");
    // llmlint: ignore[least_privilege_grants] `mode` is a required field of a two-party member and `bypass` the one approval mode oneagentgraph's contract names; no turn opens under it here, because the one node this graph could dispatch waits behind an approval nobody gives.
    fs::write(
        &graph,
        "version: 13\nname: node-scope\nmembers:\n  worker:\n    kind: onejudge\n    base_config: \
         ./onejudge.base.yaml\n    agent:\n      oneharness_config: ./oneharness.toml\n    \
         judge:\n      oneharness_config: ./oneharness.toml\n    mode: bypass\n",
    )
    .expect("the node-scope graph");
    graph
}

/// The repository skills the journey's agent node names, in the order its task
/// states them — which is the order the engine delivers them in and nothing else.
#[cfg(unix)]
const NODE_SKILLS: [&str; 2] = ["ship-change", "review-change"];

#[cfg(unix)]
const SKILLED_TASK: &str = "## What\n\nShip the change the way this repository ships one.\n\n## \
                            Acceptance criteria\n\n- The change is shipped.\n";

/// The one graph override the skilled node's task states beside its skills.
#[cfg(unix)]
const SKILLED_NODE_SET: &str = "members.worker.agent.oneharness_config=./oneharness.toml";

/// A `local-md` plan under `dir` whose agent node names `skills` and waits behind
/// an approval, so launching it dispatches nothing: the store's project at the
/// plan schema a node's `skills` begins at, the approval, and the node with a turn
/// ceiling and a graph override of its own beside the skills. Answers the
/// node-scope graph the launch is given.
#[cfg(unix)]
fn write_skilled_plan(dir: &Path, skills: &[&str]) -> PathBuf {
    let graph = write_skilled_node_scope_graph(dir);
    fixture_run::configure_current_local_md_store(dir);
    let approval = create_store_task(
        dir,
        "Approve the change",
        onetaskgraph_core::Body::plain("Approve the change."),
        &[
            ("onepipeline.id", json!(fixture_run::APPROVAL_NODE_ID)),
            ("onepipeline.kind", json!("human")),
        ],
        &[],
    );
    create_store_task(
        dir,
        "Ship the change",
        onetaskgraph_core::Body::plain(SKILLED_TASK),
        &[
            ("onepipeline.id", json!(fixture_run::DISPATCH_NODE_ID)),
            ("onepipeline.persona", json!("engineer")),
            ("onepipeline.max_turns", json!(7)),
            ("onepipeline.sets", json!([SKILLED_NODE_SET])),
            ("onepipeline.skills", json!(skills)),
        ],
        &[&approval],
    );
    graph
}

/// **A run whose plan node names the skills its worker must use is read back
/// without loss.** The store task carries `onepipeline.skills`, the pinned engine
/// launches it, and the read API — linking that engine — serves the run: the
/// graph's plan task with every field it promised for such a node, the controls
/// beside `skills` included, and the journal's `run-started` record with the node's
/// `skills` exactly as the task stated them, in their order.
///
/// The graph's plan task serves the node's `skills`, one `{name}` per skill in the
/// task's order: the node waits behind its approval, so no dispatch has recorded
/// what its worker received, and neither a `link`, a `skills_attempt` nor a
/// `dispatches` count is served beside them.
///
/// A skill named twice is the failure a planner can cause: the engine refuses
/// that plan where it is read, so no run is minted and the read API lists none.
// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] this read journey produces its run with the pinned engine CLI already provisioned by this tier, then queries the real read API. It dispatches nothing — the node waits behind an approval — so it needs only that existing setup and a loopback socket.
#[cfg(unix)]
#[test]
fn a_run_whose_plan_node_names_skills_is_read_back_without_loss() {
    let project = format!(
        "{}:{}",
        fixture_run::LOCAL_MD_SOURCE,
        fixture_run::LOCAL_MD_PROJECT
    );
    let start = ["start", project.as_str(), "--detach"];

    // A plan naming one skill twice: refused by name where it is read, and the
    // read API over that runs root has no run to list.
    {
        let (workspace, root) = fixture_run::workspace();
        let dir = workspace.path().to_path_buf();
        let graph = write_skilled_plan(&dir, &[NODE_SKILLS[0], NODE_SKILLS[0]]);
        let refused = provisioned_onepipeline_output(&root, &dir, &graph, &[], &start);
        let said = String::from_utf8_lossy(&refused.stderr).into_owned();
        assert!(
            !refused.status.success(),
            "a node naming one skill twice was launched: {said}"
        );
        for named in [fixture_run::DISPATCH_NODE_ID, NODE_SKILLS[0]] {
            assert!(said.contains(named), "the refusal names {named:?}: {said}");
        }
        let serving = Serving::start_in_as_with_env(workspace, fixture_run::SESSION, &[]);
        let listed = http::get(serving.address, "/api/v2/runs?include_settled=true").json();
        assert_eq!(listed["runs"], json!([]), "{listed}");
    }

    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    let graph = write_skilled_plan(&dir, &NODE_SKILLS);
    let run = started_and_let_go(&root, &provisioned_onepipeline(&root, &dir, &graph, &start));
    let serving = Serving::start_in_as_with_env(workspace, fixture_run::SESSION, &[]);

    // The graph serves the skilled node with every field the wire's plan-task
    // shape names for it, each as the task stated it, and nothing beside them:
    // its skills by name alone, because it has not been dispatched.
    let detail = http::get(serving.address, &format!("/api/v2/runs/{run}"));
    assert_eq!(detail.status, 200, "{}", detail.body);
    let detail = detail.json();
    assert_enveloped(&detail);
    let task = |tasks: &Value, id: &str| -> Value {
        tasks
            .as_array()
            .unwrap_or_else(|| panic!("the plan's tasks: {tasks}"))
            .iter()
            .find(|task| task["id"] == json!(id))
            .cloned()
            .unwrap_or_else(|| panic!("the plan has no {id}: {tasks}"))
    };
    assert_eq!(
        task(
            &detail["graph"]["plan"]["tasks"],
            fixture_run::DISPATCH_NODE_ID
        ),
        json!({
            "id": fixture_run::DISPATCH_NODE_ID,
            "kind": "agent",
            "persona": "engineer",
            "task": SKILLED_TASK.trim_end(),
            "deps": [fixture_run::APPROVAL_NODE_ID],
            "max_turns": 7,
            "sets": [SKILLED_NODE_SET],
            "skills": NODE_SKILLS.map(|name| json!({ "name": name })),
            "title": "Ship the change",
        })
    );

    // The journal's own record of the plan, served through the timeline, carries
    // the node's skills exactly as the task stated them, beside the controls the
    // graph serves.
    let timeline = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/timeline?scope=run"),
    );
    assert_eq!(timeline.status, 200, "{}", timeline.body);
    let timeline = timeline.json();
    assert_enveloped(&timeline);
    let started: Vec<&Value> = timeline["spans"]
        .as_array()
        .expect("spans")
        .iter()
        .flat_map(|span| span["events"].as_array().expect("a span's events"))
        .filter(|event| event["kind"] == json!("run-started"))
        .collect();
    assert_eq!(started.len(), 1, "one run-started record: {timeline}");
    let recorded = task(
        &started[0]["fields"]["plan"]["tasks"],
        fixture_run::DISPATCH_NODE_ID,
    );
    assert_eq!(recorded["skills"], json!(NODE_SKILLS), "{recorded}");
    assert_eq!(recorded["max_turns"], json!(7), "{recorded}");
    assert_eq!(recorded["sets"], json!([SKILLED_NODE_SET]), "{recorded}");
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]

/// A oneharness config naming one harness stand-in, as its own program: which
/// config a dispatch was composed with is read back off the program it ran.
#[cfg(unix)]
fn write_config_for(dir: &Path, name: &str, log: &Path) -> PathBuf {
    let standin = write_named_harness_standin(dir, &format!("harness-{name}"), log);
    let config = dir.join(format!("{name}.toml"));
    fs::write(
        &config,
        format!(
            "harnesses = [\"claude-code\"]\n\n[harness.claude-code]\nbin = {:?}\n",
            standin.display().to_string()
        ),
    )
    .expect("the oneharness config");
    config
}

// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] the same terms as
// `an_adopted_dispatch_runs_under_the_harness_its_configs_parent_names` above: the
// compiled binary and `/bin/sh` stand-ins it writes itself, nothing a checkout may lack,
// and two dispatches through a retained driver that settle in seconds once each turn's
// oneharness history is under the journey's own state directory.
#[cfg(unix)]
#[test]
fn graph_override_edits_the_engine_applied_are_served_and_invalid_edits_leave_them_unchanged() {
    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    let log = dir.join("harness.log");
    // One config per list an edit can leave in force, each naming its own
    // stand-in: the graph as written, a stale entry both edits must replace,
    // the run-wide replacement, and the node's own.
    let planned = write_config_for(&dir, "planned", &log);
    let stale = write_config_for(&dir, "stale", &log);
    let run_wide = write_config_for(&dir, "run-wide", &log);
    let own = write_config_for(&dir, "own", &log);
    let graph = dir.join("node-scope.yaml");
    fs::write(
        &graph,
        format!(
            "version: 1\nname: node-scope\nmembers:\n  worker:\n    kind: oneharness\n    \
             oneharness_config: {:?}\n",
            planned.display().to_string()
        ),
    )
    .expect("the node-scope graph");
    let set = |config: &Path| format!("members.worker.oneharness_config={}", config.display());
    let run = fixture_run::RUN_ID;
    // The launch's own run-wide list is the stale one: what every dispatch
    // composes first until an edit replaces it.
    fixture_run::write_awaiting_overrides(
        &root,
        run,
        &dir,
        &graph,
        &[&set(&stale)],
        &[&set(&stale)],
    );

    let state = dir.join("state");
    let serving = Serving::start_in_as_with_env(
        workspace,
        fixture_run::SESSION,
        &[
            ("ONEPIPELINE_PROJECT_DIR", &dir.display().to_string()),
            ("XDG_STATE_HOME", &state.display().to_string()),
        ],
    );
    // Through the pinned CLI's `reply`, in the environment the server was given.
    let (project_dir, state_home) = (dir.display().to_string(), state.display().to_string());
    let reply = |envelope: &str| {
        cli_reply(
            &root,
            run,
            envelope,
            &[
                ("ONEPIPELINE_PROJECT_DIR", &project_dir),
                ("XDG_STATE_HOME", &state_home),
            ],
        )
    };
    let applied = |envelope: &str| {
        let answered = reply(envelope).unwrap_or_else(|said| panic!("{envelope}: {said}"));
        assert_eq!(
            answered["receipt"]["commands"],
            json!("applied"),
            "{envelope}: {answered}"
        );
    };
    let refused = |envelope: &str, words: &str| {
        let said = reply(envelope).expect_err("the engine refuses the edit");
        assert!(
            said.contains(words),
            "the refusal is the engine's, naming {words:?}: {said}"
        );
    };
    let graph_of =
        || http::get(serving.address, &format!("/api/v2/runs/{run}")).json()["graph"].clone();
    // Before any edit the run-wide list served is the launch's, and the node's
    // own list is the plan's.
    assert_eq!(
        graph_of()["run_node_sets"],
        json!([set(&stale)]),
        "the launch's list is the run-wide list until an edit replaces it"
    );
    let task_sets = |graph: &Value, node: &str| {
        graph["plan"]["tasks"]
            .as_array()
            .expect("the plan's tasks")
            .iter()
            .find(|task| task["id"] == json!(node))
            .expect("the node")
            .get("sets")
            .cloned()
    };

    // Nothing is driving the run, so each reply is applied by the call itself.
    // A run-wide list replaced twice, and each node's own list replaced: one
    // given an entry, one cleared with `[]`.
    applied(&format!(
        "{{\"version\": 3, \"commands\": [{{\"op\": \"set-run-node-sets\", \"sets\": [{:?}]}}]}}\n",
        set(&stale)
    ));
    applied(&format!(
        "{{\"version\": 3, \"commands\": [{{\"op\": \"set-run-node-sets\", \"sets\": [{:?}]}}]}} ",
        set(&run_wide)
    ));
    applied(&format!(
        "{{\"version\": 3, \"commands\": [{{\"op\": \"set-node-sets\", \"id\": {:?}, \"sets\": [{:?}]}}]}}",
        fixture_run::OVERRIDDEN_NODE_ID,
        set(&own)
    ));
    applied(&format!(
        "{{\"version\": 3, \"commands\": [{{\"op\": \"set-node-sets\", \"id\": {:?}, \"sets\": []}}]}}",
        fixture_run::CLEARED_NODE_ID
    ));
    let edited = graph_of();
    assert_eq!(edited["run_node_sets"], json!([set(&run_wide)]), "{edited}");
    assert_eq!(
        task_sets(&edited, fixture_run::OVERRIDDEN_NODE_ID),
        Some(json!([set(&own)])),
        "{edited}"
    );
    assert_eq!(
        task_sets(&edited, fixture_run::CLEARED_NODE_ID),
        None,
        "a cleared list is served as none: {edited}"
    );

    // Refused, each in the engine's words: a node the graph does not hold, an
    // entry the node-scope graph cannot apply, and a run-wide entry that is not
    // an override at all. None of them moves either list.
    refused(
        &format!(
            "{{\"version\": 3, \"commands\": [{{\"op\": \"set-node-sets\", \"id\": \"ghost\", \"sets\": [{:?}]}}]}}",
            set(&stale)
        ),
        "no node 'ghost'",
    );
    refused(
        &format!(
            "{{\"version\": 3, \"commands\": [{{\"op\": \"set-node-sets\", \"id\": {:?}, \"sets\": [\"members.worker.nonsense=1\"]}}]}}",
            fixture_run::OVERRIDDEN_NODE_ID
        ),
        fixture_run::OVERRIDDEN_NODE_ID,
    );
    refused(
        r#"{"version": 3, "commands": [{"op": "set-run-node-sets", "sets": ["not an override"]}]}"#,
        "set-run-node-sets",
    );
    assert_eq!(graph_of()["run_node_sets"], edited["run_node_sets"]);
    assert_eq!(
        graph_of()["plan"]["tasks"],
        edited["plan"]["tasks"],
        "a refused edit left the lists as they were"
    );
    assert!(!log.exists(), "reply edits do not drive the run");
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]

#[test]
fn an_owed_run_that_converged_with_a_failure_is_unwatched_until_it_is_closed() {
    // Two runs the acting session launched, each converged with a node done and
    // a node failed and nothing watching either. One was driven under the
    // engine's closure rule, which a settled graph does not satisfy; the other
    // under the rule before it, which a settled graph does.
    let owed = fixture_run::CONVERGED_FAILED_RUN_ID;
    let settled = "run-20260807-7e6f50";
    let serving = Serving::start_as(
        |root| {
            fixture_run::write_converged_with_a_failure(root, owed, true);
            fixture_run::write_converged_with_a_failure(root, settled, false);
            fixture_run::summarize(root, owed);
            fixture_run::summarize(root, settled);
        },
        fixture_run::LIVE_SESSION,
    );
    let detail = http::get(serving.address, &format!("/api/v2/runs/{owed}")).json();
    assert!(
        detail
            .to_string()
            .contains(fixture_run::CONVERGED_FAILED_NODE_ID),
        "{detail}"
    );

    // Owed, and reported: with the closure as its remedy, since a run that can
    // no longer move needs closing rather than a watch. The CLI over the same
    // store says the same, and neither reports the run the older rule closed.
    let unwatched = http::get(serving.address, "/api/v2/unwatched").json();
    assert_enveloped(&unwatched);
    let reported = unwatched["reported"].as_array().expect("reported runs");
    assert_eq!(reported.len(), 1, "{unwatched}");
    assert_eq!(reported[0]["run"], json!(owed), "{unwatched}");
    assert!(reported[0]["why_not_watched"]
        .as_str()
        .is_some_and(|why| !why.is_empty()));
    assert_eq!(unwatched["unresolved"], json!([]), "{unwatched}");
    let said = sibling::run(
        &serving.runs_root(),
        Some(fixture_run::LIVE_SESSION),
        &["unwatched"],
    );
    let printed = String::from_utf8_lossy(&said.stdout);
    assert!(
        printed.contains(owed) && printed.contains("--acknowledge"),
        "the CLI reports the owed run: {printed}{}",
        String::from_utf8_lossy(&said.stderr)
    );
    assert!(!printed.contains(settled), "{printed}");

    // Closed by the session's own acknowledgement: no longer reported.
    let acknowledged = sibling::run(
        &serving.runs_root(),
        Some(fixture_run::LIVE_SESSION),
        &[
            "unwatched",
            "--acknowledge",
            owed,
            "--reason",
            "the failure is known",
        ],
    );
    assert!(
        acknowledged.status.success(),
        "{}",
        String::from_utf8_lossy(&acknowledged.stderr)
    );
    let after = http::get(serving.address, "/api/v2/unwatched").json();
    assert_eq!(after["reported"], json!([]), "{after}");
}

#[test]
fn unwatched_asks_under_the_wake_budget_the_servers_environment_sets() {
    // The live run, held by a watch with no timeout: watched, but not one that
    // wakes the session within the budget this server's environment names.
    let budget = [(onepipeline::cli::WAKE_BUDGET_ENV, "60")];
    let serving = Serving::start_as_with_env(
        |root| {
            fixture_run::write_live(root, fixture_run::RUN_ID);
            fixture_run::summarize(root, fixture_run::RUN_ID);
        },
        fixture_run::LIVE_SESSION,
        &budget,
    );
    let run = fixture_run::RUN_ID;
    struct Watcher(std::process::Child);
    impl Drop for Watcher {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let mut watcher = Watcher(
        std::process::Command::new(sibling::binary())
            .args([
                "watch",
                run,
                "--timeout",
                "none",
                "--tick-interval",
                "1",
                "--until",
                "settled",
            ])
            .env(onepipeline_ui::store::RUNS_DIR_ENV, serving.runs_root())
            .env(onepipeline_ui::cli::SESSION_ENV, fixture_run::LIVE_SESSION)
            .env(onepipeline::cli::WAKE_BUDGET_ENV, "60")
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("the pinned engine starts the watch"),
    );
    let mut reader = std::io::BufReader::new(watcher.0.stdout.take().expect("watch stdout"));
    let mut frame = String::new();
    std::io::BufRead::read_line(&mut reader, &mut frame).expect("a frame proves the watch is held");
    assert!(!frame.is_empty());

    let unwatched = http::get(serving.address, "/api/v2/unwatched").json();
    assert_enveloped(&unwatched);
    assert_eq!(unwatched["reported"][0]["run"], json!(run), "{unwatched}");
    let why = unwatched["reported"][0]["why_not_watched"]
        .as_str()
        .expect("why it is not watched");
    assert!(why.contains("wake budget of 60s"), "{why}");
    // The CLI, asked under the same budget, reports it in the same words.
    let said = sibling::run_with_env(
        &serving.runs_root(),
        Some(fixture_run::LIVE_SESSION),
        &["unwatched"],
        &budget,
    );
    assert!(
        String::from_utf8_lossy(&said.stdout).contains(why),
        "{}{}",
        String::from_utf8_lossy(&said.stdout),
        String::from_utf8_lossy(&said.stderr)
    );
    drop(watcher);
    drop(serving);

    // A budget the engine refuses is the server's misconfiguration, served as
    // the engine's failure in its own words rather than as nothing unwatched.
    let misconfigured = Serving::start_as_with_env(
        |root| {
            fixture_run::write_live(root, fixture_run::RUN_ID);
        },
        fixture_run::LIVE_SESSION,
        &[(onepipeline::cli::WAKE_BUDGET_ENV, "soon")],
    );
    let refused = http::get(misconfigured.address, "/api/v2/unwatched");
    assert_eq!(refused.status, 500, "{}", refused.body);
    assert_eq!(refused.json()["error"]["code"], json!("engine_error"));
    assert!(
        refused.body.contains(onepipeline::cli::WAKE_BUDGET_ENV),
        "{}",
        refused.body
    );
}

/// The host keeps a live worker visible while proving a stopped pre-registry
/// dispatch gone; a stop that declined to signal cannot establish that proof.
#[cfg(target_os = "linux")]
#[test]
fn host_reports_a_live_dispatch_and_proves_a_signalled_pre_registry_run_gone() {
    let worker = Orphan::start();
    let mut ended_driver = std::process::Command::new("true")
        .spawn()
        .expect("the old driver starts");
    let ended_pid = ended_driver.id();
    assert!(ended_driver.wait().expect("the old driver ends").success());
    // The stop's teardown as its record said it, written before anything reads
    // the run: a journal is append-only, and a reader resumes from what it
    // already folded of it rather than reading that history again.
    let set_teardown = |dir: &Path, teardown: &str| {
        let journal = dir.join("events.jsonl");
        let text = fs::read_to_string(&journal).expect("the stopped run's journal");
        let mut records: Vec<Value> = text
            .lines()
            .map(|line| serde_json::from_str(line).expect("a journal record"))
            .collect();
        let stopped = records.last_mut().expect("the final stop");
        assert_eq!(stopped["kind"], json!("run-stopped"));
        stopped["payload"]["teardown"] = json!(teardown);
        let lines: Vec<String> = records.iter().map(ToString::to_string).collect();
        fs::write(journal, format!("{}\n", lines.join("\n"))).expect("record the teardown");
    };
    let host_with = |teardown: &str| {
        let serving = Serving::start(|root| {
            fixture_run::write_stopped_mid_flight(root, fixture_run::RUN_ID);
            fixture_run::dispatching_on_this_host(
                root,
                fixture_run::RUN_ID,
                fixture_run::NODE_ID,
                worker.0,
                &worker.started(),
            );
            let ended = fixture_run::write_stopped_mid_flight(root, fixture_run::STOPPED_RUN_ID);
            fixture_run::driven_on_this_host(root, fixture_run::STOPPED_RUN_ID, ended_pid);
            set_teardown(&ended, teardown);
            assert!(!ended.join("dispatches").exists());
        });
        let response = http::get(serving.address, "/api/v2/host");
        assert_eq!(response.status, 200, "{}", response.body);
        let host = response.json();
        assert_enveloped(&host);
        host["rendered"]
            .as_str()
            .expect("the host rendering")
            .to_owned()
    };
    let text = host_with("signalled");
    assert!(text.contains(fixture_run::RUN_ID), "{text}");
    assert!(text.contains(fixture_run::NODE_ID), "{text}");
    assert!(text.contains("proven gone"), "{text}");
    assert!(text.contains("workers signalled"), "{text}");
    assert!(!text.contains("UNPROVEN"), "{text}");

    // A teardown that could not signal its workers leaves them unproven.
    let text = host_with("identity-declined");
    assert!(text.contains("UNPROVEN"), "{text}");
    assert!(text.contains(fixture_run::STOPPED_RUN_ID), "{text}");
}

#[test]
fn the_read_verbs_serve_what_the_cli_prints() {
    let serving = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
        fixture_run::write(root, fixture_run::OTHER_RUN_ID);
    });
    let run = fixture_run::RUN_ID;
    let root = serving.runs_root();
    let cli = |arguments: &[&str]| -> String {
        let output = sibling::run(&root, None, arguments);
        assert!(
            output.status.success(),
            "onepipeline {}: {}",
            arguments.join(" "),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    };

    // Each rendered verb is byte for byte what the binary prints.
    for (path, arguments) in [
        (format!("/api/v2/runs/{run}/results"), vec!["results", run]),
        (format!("/api/v2/runs/{run}/goals"), vec!["goals", run]),
        (
            format!(
                "/api/v2/runs/{run}/transcript?node={}",
                fixture_run::NODE_ID
            ),
            vec!["transcript", run, fixture_run::NODE_ID],
        ),
        ("/api/v2/goals".to_owned(), vec!["goals"]),
    ] {
        let served = http::get(serving.address, &path);
        assert_eq!(served.status, 200, "{path}: {}", served.body);
        let served = served.json();
        assert_enveloped(&served);
        assert_eq!(
            served["rendered"],
            json!(cli(&arguments)),
            "{path} is not what `onepipeline {}` prints",
            arguments.join(" ")
        );
    }
    // `status` and `host` render the provider-health block the engine probes
    // this host for, which moves between two reads; what is held is the
    // standing, which the rendering opens with.
    let status = http::get(serving.address, &format!("/api/v2/runs/{run}/status")).json();
    assert_eq!(status["run_id"], json!(run));
    assert_eq!(status["liveness"], json!("PARKED"), "{status}");
    assert_eq!(status["unread_surfaces"]["count"], json!(0));
    assert_eq!(status["node_status"][fixture_run::NODE_ID], json!("done"));
    assert_eq!(status["summary"], json!("2/2 done"));
    assert!(
        status["rendered"]
            .as_str()
            .is_some_and(|text| text.starts_with(&format!("{run}  SETTLED  2/2 done"))),
        "{status}"
    );
    assert!(
        cli(&["status", run]).starts_with(&format!("{run}  SETTLED  2/2 done")),
        "the CLI opens with the same standing"
    );
    let host = http::get(serving.address, "/api/v2/host").json();
    assert!(
        host["rendered"]
            .as_str()
            .is_some_and(|text| text.starts_with("host ") && text.contains("no live dispatches")),
        "{host}"
    );
    // The telemetry document is the SDK's own, as the CLI prints it.
    let telemetry = http::get(serving.address, &format!("/api/v2/runs/{run}/telemetry")).json();
    let printed: Value = serde_json::from_str(cli(&["telemetry", run]).trim()).expect("a document");
    assert_eq!(telemetry["telemetry"], printed, "{telemetry}");

    // A node the run never dispatched is the engine's refusal, not an empty
    // transcript; a node that is not a name at all is the boundary's.
    let unknown = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/transcript?node=nope"),
    );
    assert_eq!(unknown.status, 422, "{}", unknown.body);
    let unknown = unknown.json();
    assert_eq!(unknown["error"]["code"], json!("refused"));
    assert!(
        unknown["error"]["message"]
            .as_str()
            .is_some_and(|said| said.contains("has recorded nothing for node 'nope'")),
        "{unknown}"
    );
    let unnamed = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/transcript?node=../etc"),
    );
    assert_eq!(unnamed.status, 422, "{}", unnamed.body);
    assert_eq!(unnamed.json()["error"]["code"], json!("invalid_node_id"));
    // And a run that is not there, on every read verb.
    for route in ["status", "results", "goals", "transcript", "telemetry"] {
        let absent = http::get(
            serving.address,
            &format!("/api/v2/runs/run-that-is-not-there/{route}"),
        );
        assert_eq!(absent.status, 404, "{route}: {}", absent.body);
        assert_eq!(
            absent.json()["error"]["code"],
            json!("run_not_found"),
            "{route}"
        );
    }
}

#[test]
fn an_invalidation_names_the_project_group_that_moved() {
    let serving = two_runs();
    let mut stream = http::stream(serving.address, "/api/v2/events", None);
    let snapshot = stream.frames(1).remove(0);
    assert_eq!(snapshot.event, "snapshot");
    fixture_run::append(
        &serving.run_dir(fixture_run::OTHER_RUN_ID),
        "run-progress",
        json!({}),
    );
    let changed = stream.next_frame().expect("the run moved");
    assert_eq!(changed.event, "run.changed");
    let data = changed.json();
    assert_eq!(data["run_id"], json!(fixture_run::OTHER_RUN_ID));
    assert_eq!(data["project"], json!(fixture_run::PLAN_PROJECT), "{data}");
}

// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] these read journeys produce records with the pinned engine CLI already provisioned by this tier, then query the real read API. They need only that existing setup and local files; no additional host prerequisite or reusable expensive setup belongs behind another project edge.
/// The pinned CLI engine reads and settles a remotely stored plan with
/// caching enabled, using the same source configuration as the launching CLI,
/// and the server's reads of that plan's project answer the same with the cache
/// on or off.
#[cfg(unix)]
#[test]
fn an_adopted_run_reads_and_settles_a_remote_plan_with_caching_enabled_and_disabled() {
    let cached = remote_plan_cache_adoption(true);
    let uncached = remote_plan_cache_adoption(false);
    // The source cache only answers pinned reads, so the project the server
    // reads unpinned, and what that read asks the board, are the same either way.
    assert_eq!(cached, uncached);
}

/// What one project's plan reads through the server returned, and how many
/// requests each one made of the board.
#[cfg(unix)]
#[derive(Debug, PartialEq)]
struct ProjectReads {
    responses: Vec<(String, Value)>,
    board_requests: Vec<usize>,
}

/// Drops what a read stamps from the clock, which two launches never share.
#[cfg(unix)]
fn strip_clock(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            for clock in [
                "observed_at",
                "started_at",
                "wall_ms",
                "last_progress_at",
                "last_write_at",
                "timing",
                "node_work_ms",
            ] {
                fields.remove(clock);
            }
            if let Some(buckets) = fields.get_mut("buckets").and_then(Value::as_array_mut) {
                for bucket in buckets {
                    if let Some(bucket) = bucket.as_object_mut() {
                        bucket.remove("ms");
                    }
                }
            }
            fields.values_mut().for_each(strip_clock);
        }
        Value::Array(items) => items.iter_mut().for_each(strip_clock),
        _ => {}
    }
}

#[cfg(unix)]
fn remote_plan_cache_adoption(enabled: bool) -> ProjectReads {
    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    // Start validates the dispatch graph even though this human-only plan never dispatches it.
    fs::create_dir_all(dir.join("graphs")).expect("graph directory");
    fs::write(dir.join("graphs/node-scope.yaml"),
        "version: 1\nname: node-scope\nmembers:\n  worker:\n    kind: oneharness\n    oneharness_config: oneharness.toml\n")
        .expect("the launch graph");
    fs::write(
        dir.join("graphs/oneharness.toml"),
        "run_mode = \"fallback\"\nharnesses = [\"claude-code\"]\n",
    )
    .expect("the unused dispatch harness configuration");
    let board = crate::github_board::GitHubBoard::start(&dir);
    let address = board
        .url
        .strip_prefix("http://")
        .expect("HTTP board")
        .parse()
        .expect("loopback address");
    let refused = http::post(
        address,
        "/graphql",
        r#"{"query":"query { viewer { login } }","variables":{}}"#,
    );
    assert_eq!(refused.status, 401, "{}", refused.body);
    assert_eq!(
        refused.json()["errors"][0]["message"],
        json!("invalid board token")
    );
    assert!(board.state()["requests"]
        .as_array()
        .expect("requests")
        .is_empty());
    let cache = dir.join("source-cache");
    fs::write(
        dir.join("onetaskgraph.yaml"),
        format!(
            "sources:\n  board:\n    plugin: github-projects\n    cache:\n      enabled: {enabled}\n      dir: {cache:?}\n    config:\n      owner: generic\n      project_number: 1\n      token_env: CACHE_BOARD_TOKEN\n      endpoint: {}/graphql\n      status_mapping:\n        todo: Todo\n        queued: Queued\n        in-progress: In Progress\n        unknown: Needs Attention\n        done: Done\n        cancelled: Canceled\n",
            board.url,
        ),
    ).expect("the cache-enabled store configuration");

    let version = std::process::Command::new(sibling::binary())
        .arg("--version")
        .output()
        .expect("the provisioned CLI version");
    assert!(version.status.success());
    assert_eq!(
        String::from_utf8(version.stdout)
            .expect("CLI version")
            .trim(),
        format!("onepipeline {}", onepipeline::VERSION)
    );

    let inherited: Vec<String> = std::env::vars()
        .map(|(name, _)| name)
        .filter(|name| name.starts_with("ONETASKGRAPH_") || name.starts_with("ONEPIPELINE_"))
        .collect();
    let mut launch = std::process::Command::new(sibling::binary());
    for name in &inherited {
        launch.env_remove(name);
    }
    let launched = launch
        .args(["start", "board:plan"])
        .current_dir(&dir)
        .env(onepipeline_ui::store::RUNS_DIR_ENV, &root)
        .env(onepipeline_ui::cli::SESSION_ENV, fixture_run::SESSION)
        .env("CACHE_BOARD_TOKEN", &board.token)
        // The plan-store user layer `Serving` gives its server, so the launch and
        // the driver it hands the run to read the store this journey configures
        // and none of the host's: an operator's layer that names a write policy
        // has the board refuse every projection, which no other host does.
        .env("XDG_CONFIG_HOME", dir.join("config"))
        .output()
        .expect("launch the remote approval plan");
    assert!(
        launched.status.success(),
        "{}",
        String::from_utf8_lossy(&launched.stderr)
    );
    // llmlint: ignore-block[tests_mirror_real_usage] The manager's amendment requires
    // seeding a task through the linked store before adoption and observing its public
    // cache state. These are released SDK APIs, not engine internals; the launch, reads,
    // adoption and settlement still go through the CLI and real server routes below.
    let loaded = onetaskgraph_core::config::load(
        &dir,
        &onetaskgraph_core::Environment::from_os_pairs(vec![(
            "CACHE_BOARD_TOKEN".into(),
            board.token.clone().into(),
        )]),
        &onetaskgraph_core::config::Layer::default(),
    )
    .expect("the linked store loads the source configuration");
    let store = onetaskgraph_core::Engine::build(&loaded.config, &loaded.secrets);
    let task = "board:approve"
        .parse::<onetaskgraph_core::GlobalId>()
        .expect("source task");
    let runtime = tokio::runtime::Runtime::new().expect("store runtime");
    // Seed through the linked store, then prove the pinned read uses that entry.
    let initial = runtime
        .block_on(store.task(&task))
        .expect("seed the task cache");
    let earlier = initial.items[0]
        .item
        .version
        .clone()
        .expect("remote version");
    store.pin(&task, &earlier);
    runtime
        .block_on(store.task(&task))
        .expect("read the pinned task");
    if enabled {
        assert_eq!(
            store.cache_use(&task).expect("cache state").served,
            onetaskgraph_core::cache::Served::Cache
        );
    }
    // llmlint: ignore-end[tests_mirror_real_usage]
    let run = "cached-approval";
    // The attached `start` handed the run to a driver that waits on its
    // decision. Taking the run up, that driver projects the run onto the board
    // again, as its record says, and goes on reading the board in its own time;
    // the reads below compare what the server asks of the board, so once it has
    // projected it goes, as a lost host's driver goes, and the reply below is
    // adopted.
    let records = |name: &str| -> Vec<Value> {
        fs::read_to_string(root.join(run).join(name))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .collect()
    };
    let handed = handed_off(&root, run, 1);
    let handed_pid = handed.0;
    // The board takes that projection as it took the launch's: nothing this
    // journey configures declares a write policy, so the store screens nothing
    // and refuses nothing, and the driver records the attempt once it landed.
    eventually_explaining(
        "the driver the launch handed the run to projected it",
        || {
            let journal = records("events.jsonl");
            let Some(adopted) = journal
                .iter()
                .rposition(|record| record["kind"] == "driver-adopted")
            else {
                return false;
            };
            let since = journal[adopted]["ts"]
                .as_str()
                .expect("a record's time")
                .to_owned();
            records(onepipeline::cli::WRITEBACK_PROJECTIONS_FILE)
                .iter()
                .any(|projection| {
                    projection["outcome"] == "projected"
                        && projection["at"]
                            .as_str()
                            .is_some_and(|at| at >= since.as_str())
                })
        },
        || {
            let journal: Vec<String> = records("events.jsonl")
                .iter()
                .map(|record| {
                    format!(
                        "{} {} {}",
                        record["ts"].as_str().unwrap_or("-"),
                        record["kind"].as_str().unwrap_or("-"),
                        record["payload"]["pid"]
                    )
                })
                .collect();
            // Whole, because each record's `outcome`, `class` and `calls` say whether
            // an attempt landed and which store operations it made, so an attempt the
            // store refused is read off it rather than guessed.
            let projections: Vec<String> = records(onepipeline::cli::WRITEBACK_PROJECTIONS_FILE)
                .iter()
                .map(Value::to_string)
                .collect();
            // What the board was asked, in order: each request's operation and its
            // first variable, which for a mutation is the input type naming the write,
            // then the names of the variables it sent, which tell its reads apart.
            let requests: Vec<String> = board.state()["requests"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or_default()
                .iter()
                .map(|request| {
                    let query = request["query"].as_str().unwrap_or("-").trim_start();
                    let variables: Vec<&str> = request["variables"]
                        .as_object()
                        .map(|variables| variables.keys().map(String::as_str).collect())
                        .unwrap_or_default();
                    format!(
                        "{} {}",
                        query.split(',').next().unwrap_or(query),
                        variables.join(",")
                    )
                })
                .collect();
            let log = fs::read_to_string(root.join(run).join("driver.log")).unwrap_or_default();
            format!(
                "\nthe handed driver {handed_pid} is {}\njournal:\n{}\nprojections:\n{}\nboard requests:\n{}\ndriver.log:\n{log}",
                if process_is_live(handed_pid) { "live" } else { "gone" },
                journal.join("\n"),
                projections.join("\n"),
                requests.join("\n"),
            )
        },
    );
    driven_past(&root, run, &[]);
    lose(handed);
    let serving = Serving::start_in_as_with_env_removing(
        workspace,
        fixture_run::SESSION,
        &[("CACHE_BOARD_TOKEN", board.token.as_str())],
        &inherited,
    );
    let detail_path = format!("/api/v2/runs/{run}");
    let mut reads = ProjectReads {
        responses: Vec::new(),
        board_requests: Vec::new(),
    };
    for path in [
        detail_path.as_str(),
        "/api/v2/projects/board:plan",
        "/api/v2/projects",
    ] {
        let before = board.state()["requests"]
            .as_array()
            .expect("requests")
            .len();
        let read = http::get(serving.address, path);
        assert_eq!(read.status, 200, "{path}: {}", read.body);
        reads.board_requests.push(
            board.state()["requests"]
                .as_array()
                .expect("requests")
                .len()
                - before,
        );
        let mut body = read.json();
        strip_clock(&mut body);
        reads.responses.push((path.to_owned(), body));
    }
    let detail = http::get(serving.address, &detail_path);
    assert_eq!(detail.status, 200, "{}", detail.body);
    let detail = detail.json();
    let tasks = detail["graph"]["plan"]["tasks"]
        .as_array()
        .expect("the source tasks");
    assert_eq!(tasks.len(), 1, "{detail}");
    assert_eq!(tasks[0]["id"], json!("approve"));
    assert_eq!(tasks[0]["task"], json!("## What\nDo approve.\n\n## Why\nSo the run can settle.\n\n## Acceptance criteria\n- approve is done."));
    assert_eq!(detail["graph"]["node_status"]["approve"], json!("waiting"));
    let grouped = http::get(serving.address, "/api/v2/projects/board:plan");
    assert_eq!(grouped.status, 200, "{}", grouped.body);
    assert_eq!(grouped.json()["project"], json!("board:plan"));

    // A mistyped run id is refused before anything is adopted.

    let config_home = dir.join("config").display().to_string();
    cli_reply(
        &serving.runs_root(),
        run,
        &json!({"version": 2, "commands": [{"op": "settle", "id": "approve", "outcome": "done", "evidence": "Approved in the browser"}]}).to_string(),
        &[
            ("CACHE_BOARD_TOKEN", board.token.as_str()),
            ("XDG_CONFIG_HOME", config_home.as_str()),
        ],
    )
    .expect("the engine applies the settlement");
    let before_adoption = board.state()["requests"]
        .as_array()
        .expect("requests")
        .len();
    let pid = serving.drive_fixture(run);
    let driver = RetainedDriver(pid);
    eventually("the adopted engine settled the remote plan", || {
        http::get(serving.address, &detail_path).json()["run"]["state"] == json!("settled")
    });
    eventually("the adopted engine let go", || !process_is_live(pid));
    drop(driver);
    let events = events_on(
        &http::get(
            serving.address,
            &format!("{detail_path}/timeline?scope=run"),
        )
        .json(),
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| event["kind"] == json!("driver-adopted"))
            .count(),
        // The launch's hand-off, and the adoption that settled the reply.
        2
    );
    let state = board.state();
    assert_eq!(
        state["issues"]["approve"]["status"],
        json!("Done"),
        "{state}"
    );
    let body = state["issues"]["approve"]["body"]
        .as_str()
        .expect("projected body");
    let metadata: Value = serde_json::from_str(
        body.split("<!-- onetaskgraph.metadata\n")
            .nth(1)
            .expect("metadata slot")
            .split("\n-->")
            .next()
            .expect("slot JSON"),
    )
    .expect("metadata JSON");
    assert_eq!(
        metadata["onepipeline.settlement"],
        // Since onepipeline 0.119 a projected settlement names the run that made it.
        json!({"status": "done", "outcome": "settled-from-evidence", "detail": "Approved in the browser", "run": run}),
        "{metadata}"
    );
    assert!(
        state["requests"].as_array().expect("requests")[before_adoption..]
            .iter()
            .any(|request| {
                request["query"]
                    .as_str()
                    .is_some_and(|query| query.contains("updateIssue("))
                    && request["variables"]["input"]["id"] == json!("approve")
                    && request["variables"]["input"]["body"]
                        .as_str()
                        .is_some_and(|body| body.contains("onepipeline.settlement"))
            }),
        "no settlement mutation reached the board: {state}"
    );
    // llmlint: ignore-block[tests_mirror_real_usage] The amended criterion explicitly
    // requires the store's observable cache state for a pinned read after write-back.
    // The read API exposes no cache diagnostic route; the public SDK observes the same
    // directory the real adopted driver used without replacing any layer under test.
    // The adopted driver's unpinned write must retire the earlier entry, so the
    // read pinned to the earlier token answers with the settled task.
    let after = runtime
        .block_on(store.task(&task))
        .expect("read the earlier pinned version after settlement");
    let after = &after.items[0].item;
    assert_ne!(after.version.as_deref(), Some(earlier.as_str()));
    assert_eq!(after.status.name, "Done");
    assert_eq!(
        after.metadata.get("onepipeline.settlement"),
        Some(
            &json!({"status": "done", "outcome": "settled-from-evidence", "detail": "Approved in the browser", "run": run})
        ),
        "{:?}",
        after.metadata
    );
    if enabled {
        assert_eq!(
            store.cache_use(&task).expect("cache state").served,
            onetaskgraph_core::cache::Served::Remote
        );
    } else {
        assert!(
            !cache.exists()
                || fs::read_dir(&cache)
                    .expect("cache directory")
                    .next()
                    .is_none(),
            "disabled caching wrote an entry"
        );
    }
    // llmlint: ignore-end[tests_mirror_real_usage]
    serving.stop_on(Stop::Terminate);
    reads
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]

/// The `Status` options the closure journeys' boards carry: the shipped
/// terminal names, `Done` and `Cancelled`, which the linked store names a
/// closed item after when its card contradicts its closure.
#[cfg(unix)]
const CLOSURE_BOARD_OPTIONS: [&str; 6] = [
    "Todo",
    "Queued",
    "In Progress",
    "Needs Attention",
    "Done",
    "Cancelled",
];

/// One seeded issue of a closure journey's board, in the shape
/// `github_board.py` documents.
#[cfg(unix)]
fn seeded_issue(
    number: u64,
    title: &str,
    metadata: Value,
    (status, state, reason): (&str, &str, Option<&str>),
    parent: Option<&str>,
) -> Value {
    let content = if parent.is_some() {
        format!("## What\nDo {title}.\n\n## Why\nSo the run can settle.\n\n## Acceptance criteria\n- {title} is done.")
    } else {
        String::new()
    };
    json!({
        "number": number,
        "title": title,
        "content": content,
        "metadata": metadata,
        "status": status,
        "state": state,
        "reason": reason,
        "parent": parent,
    })
}

/// The `onetaskgraph.yaml` declaring one `github-projects` source, `board`, on
/// `board`'s loopback endpoint and nothing else: no setting names a closure of
/// any kind. `extra` is appended under `sources:` as it is written.
#[cfg(unix)]
fn closure_board_config(board: &crate::github_board::GitHubBoard, extra: &str) -> String {
    format!(
        "sources:\n  board:\n    plugin: github-projects\n    config:\n      owner: generic\n      \
         project_number: 1\n      token_env: CACHE_BOARD_TOKEN\n      endpoint: {}/graphql\n      \
         status_mapping:\n        todo: Todo\n        queued: Queued\n        in-progress: In Progress\n        \
         unknown: Needs Attention\n        done: Done\n        cancelled: Cancelled\n{extra}",
        board.url,
    )
}

/// The engine's variables a journey launching with the provisioned CLI must not
/// inherit from the host running it.
#[cfg(unix)]
fn inherited_engine_variables() -> Vec<String> {
    std::env::vars()
        .map(|(name, _)| name)
        .filter(|name| name.starts_with("ONETASKGRAPH_") || name.starts_with("ONEPIPELINE_"))
        .collect()
}

// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] these read journeys produce records with the pinned engine CLI already provisioned by this tier, then query the real read API. They need only that existing setup and local files; no additional host prerequisite or reusable expensive setup belongs behind another project edge.
/// A run driven by the pinned CLI reads its remote plan through the linked
/// store, which names a closed item's status after its
/// closure: a follow-up an earlier run settled `done`, whose issue closed as
/// completed while its card still read `Todo`, keeps its issue closed as completed
/// once the adopted engine settles — and the open task beside it is served and
/// settled exactly as every other remote plan's is. Where the follow-up's card
/// stands is the engine's to say, so nothing here holds it.
#[cfg(unix)]
#[test]
fn an_adopted_run_settles_and_keeps_its_plans_completed_task_closed() {
    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    // Start validates the dispatch graph even though this human-only plan never dispatches it.
    fs::create_dir_all(dir.join("graphs")).expect("graph directory");
    fs::write(dir.join("graphs/node-scope.yaml"),
        "version: 1\nname: node-scope\nmembers:\n  worker:\n    kind: oneharness\n    oneharness_config: oneharness.toml\n")
        .expect("the launch graph");
    fs::write(
        dir.join("graphs/oneharness.toml"),
        "run_mode = \"fallback\"\nharnesses = [\"claude-code\"]\n",
    )
    .expect("the unused dispatch harness configuration");
    let run = "closed-followups";
    let human = |id: &str| json!({"onepipeline.id": id, "onepipeline.kind": "human", "onetaskgraph.repositories": []});
    // The follow-up an earlier run settled: the engine continues a node from its
    // stored settlement, never from its card.
    let mut shipped = human("shipped");
    shipped["onepipeline.settlement"] = json!({"status": "done", "outcome": "settled-from-evidence", "detail": "Shipped by its follow-up"});
    let board = crate::github_board::GitHubBoard::start_seeded(
        &dir,
        &json!({
            "repository": "generic/approval",
            "options": CLOSURE_BOARD_OPTIONS,
            "issues": {
                "plan": seeded_issue(1, run, json!({
                    "onepipeline.schema_version": 3,
                    "onepipeline.concurrency": 1,
                    "onepipeline.goal": {"text": "Keep people's board edits"},
                }), ("Todo", "OPEN", None), None),
                "shipped": seeded_issue(2, "shipped", shipped,
                    ("Todo", "CLOSED", Some("COMPLETED")), Some("plan")),
                "approve": seeded_issue(4, "approve", human("approve"),
                    ("Todo", "OPEN", None), Some("plan")),
            },
        }),
    );
    fs::write(
        dir.join("onetaskgraph.yaml"),
        closure_board_config(&board, ""),
    )
    .expect("the store configuration");

    let inherited = inherited_engine_variables();
    let mut launch = std::process::Command::new(sibling::binary());
    for name in &inherited {
        launch.env_remove(name);
    }
    let launched = launch
        .args(["start", "board:plan"])
        .current_dir(&dir)
        .env(onepipeline_ui::store::RUNS_DIR_ENV, &root)
        .env(onepipeline_ui::cli::SESSION_ENV, fixture_run::SESSION)
        .env("CACHE_BOARD_TOKEN", &board.token)
        .output()
        .expect("launch the plan");
    assert!(
        launched.status.success(),
        "{}",
        String::from_utf8_lossy(&launched.stderr)
    );
    let serving = Serving::start_in_as_with_env_removing(
        workspace,
        fixture_run::SESSION,
        &[("CACHE_BOARD_TOKEN", board.token.as_str())],
        &inherited,
    );
    let detail_path = format!("/api/v2/runs/{run}");

    // The open task, with the fields and values every remote plan's is served with.
    let detail = http::get(serving.address, &detail_path);
    assert_eq!(detail.status, 200, "{}", detail.body);
    let detail = detail.json();
    let tasks = detail["graph"]["plan"]["tasks"]
        .as_array()
        .expect("the source tasks");
    let approve = tasks
        .iter()
        .find(|task| task["id"] == json!("approve"))
        .unwrap_or_else(|| panic!("the open task is not served: {detail}"));
    assert_eq!(approve["task"], json!("## What\nDo approve.\n\n## Why\nSo the run can settle.\n\n## Acceptance criteria\n- approve is done."));
    assert_eq!(
        detail["graph"]["node_status"]["approve"],
        json!("waiting"),
        "{detail}"
    );
    assert_eq!(
        detail["graph"]["node_status"]["shipped"],
        json!("done"),
        "{detail}"
    );
    let grouped = http::get(serving.address, "/api/v2/projects/board:plan");
    assert_eq!(grouped.status, 200, "{}", grouped.body);
    assert_eq!(grouped.json()["project"], json!("board:plan"));

    cli_reply(
        &serving.runs_root(),
        run,
        &json!({"version": 2, "commands": [{"op": "settle", "id": "approve", "outcome": "done", "evidence": "Approved in the browser"}]}).to_string(),
        &[("CACHE_BOARD_TOKEN", board.token.as_str())],
    )
    .expect("the engine applies the settlement");
    // The attached `start` handed the run to the driver it adopted, which waits
    // on the decision: it applies the reply and drives the run on, and would
    // refuse an `adopt` here.
    eventually("the adopted engine settled the plan", || {
        http::get(serving.address, &detail_path).json()["run"]["state"] == json!("settled")
    });
    driven_past(&serving.runs_root(), run, &[]);

    let state = board.state();
    let held = |name: &str| {
        let issue = &state["issues"][name];
        (
            issue["status"].clone(),
            issue["state"].clone(),
            issue["reason"].clone(),
        )
    };
    // The completed follow-up's issue keeps its closure.
    let (_, closed, reason) = held("shipped");
    assert_eq!(
        (closed, reason),
        (json!("CLOSED"), json!("COMPLETED")),
        "{state}"
    );
    // The open task is where its settlement put it.
    assert_eq!(
        held("approve"),
        (json!("Done"), json!("CLOSED"), json!("COMPLETED")),
        "{state}"
    );
    let body = state["issues"]["approve"]["body"]
        .as_str()
        .expect("projected body");
    let metadata: Value = serde_json::from_str(
        body.split("<!-- onetaskgraph.metadata\n")
            .nth(1)
            .expect("metadata slot")
            .split("\n-->")
            .next()
            .expect("slot JSON"),
    )
    .expect("metadata JSON");
    assert_eq!(
        metadata["onepipeline.settlement"],
        // Since onepipeline 0.119 a projected settlement names the run that made it.
        json!({"status": "done", "outcome": "settled-from-evidence", "detail": "Approved in the browser", "run": run}),
        "{metadata}"
    );
    serving.stop_on(Stop::Terminate);
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]

/// A harness stand-in whose first dispatch is still running when the run is
/// put down: the first time it is run it records that it was and waits, never
/// committing, so the node cannot land; every later run commits one file in
/// the worktree it is run in and answers as [`write_harness_standin`]'s does.
///
/// Still the one process a journey stands in for, on
/// [`write_committing_harness_standin`]'s terms. The wait is bounded, so a
/// dispatch nothing ends still exits on its own.
#[cfg(unix)]
fn write_held_once_harness_standin(dir: &Path, log: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let standin = dir.join("held-once-harness");
    let held = dir.join("held-once");
    fs::write(
        &standin,
        format!(
            "#!/bin/sh\nprintf '%s %s\\n' \"$0\" \"$*\" >> {log:?}\n\
             if [ ! -e {held:?} ]; then : > {held:?}; exec sleep 120; fi\n\
             printf 'the dispatch wrote this\\n' > work-$$.txt\n\
             git add work-$$.txt && git commit -q -m 'feat: ship the service' >&2 || exit 1\n\
             printf '{{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\
             \"result\":\"done\",\"session_id\":\"standin\"}}\\n'\n",
            log = log.display().to_string(),
            held = held.display().to_string(),
        ),
    )
    .expect("the held-once harness stand-in");
    // Owner-only: the one process that runs it is a dispatch this journey's own
    // launch or server starts, as this user.
    fs::set_permissions(&standin, std::fs::Permissions::from_mode(0o700))
        .expect("chmod the held-once harness stand-in");
    standin
}

/// How long a dispatch's run holds a redirecting interrupt for the turn it
/// aborted to end, before taking the redirect back and answering: oneharness's
/// `REDIRECT_DELIVERY_DEADLINE`, a deliberate bound that crate keeps private, so
/// mirrored here and held to the linked crate's declaration by
/// [`the_mirrored_redirect_delivery_deadline_is_the_linked_oneharness_one`]. A
/// host shutdown whose redirect reaches a turn that never ends waits all of it
/// out before the grace starts.
#[cfg(unix)]
const REDIRECT_DELIVERY_DEADLINE_SECONDS: u64 = 60;

/// The mirrored deadline is the one the `oneharness-core` this crate links
/// declares — llmlint's reader brings an older copy of its own — read from that crate's own source where cargo unpacked it: the
/// constant is private, so its declaration is the one authority there is, and a
/// release that moves or renames it fails here by name rather than leaving
/// [`HELD_SHUTDOWN_PATIENCE`] derived from a bound nothing applies.
#[cfg(unix)]
#[test]
fn the_mirrored_redirect_delivery_deadline_is_the_linked_oneharness_one() {
    let metadata =
        std::process::Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
            .args(["metadata", "--format-version", "1", "--locked", "--offline"])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .expect("run cargo metadata");
    assert!(
        metadata.status.success(),
        "{}",
        String::from_utf8_lossy(&metadata.stderr)
    );
    let metadata: Value = serde_json::from_slice(&metadata.stdout).expect("cargo metadata's JSON");
    let linked = metadata["resolve"]["nodes"]
        .as_array()
        .expect("the resolved graph")
        .iter()
        .find(|node| node["id"] == metadata["resolve"]["root"])
        .and_then(|root| root["deps"].as_array())
        .expect("this crate's own dependencies")
        .iter()
        .find(|dependency| dependency["name"] == json!("oneharness_core"))
        .expect("this crate links oneharness-core");
    let manifest = metadata["packages"]
        .as_array()
        .expect("the resolved packages")
        .iter()
        .find(|package| package["id"] == linked["pkg"])
        .and_then(|package| package["manifest_path"].as_str())
        .expect("the linked package's manifest");
    let control = Path::new(manifest)
        .parent()
        .expect("the crate's root")
        .join("src/io/control.rs");
    let source = fs::read_to_string(&control).expect("the linked oneharness's control module");
    let declaration = format!(
        "const REDIRECT_DELIVERY_DEADLINE: std::time::Duration = \
         std::time::Duration::from_secs({REDIRECT_DELIVERY_DEADLINE_SECONDS});"
    );
    assert!(
        source.contains(&declaration),
        "{} no longer declares `{declaration}`",
        control.display()
    );
}

/// The grace the held dispatch's host shutdown names, counted from the moment
/// the interrupt answers.
#[cfg(unix)]
const HELD_SHUTDOWN_GRACE_SECONDS: u64 = 1;

/// How long a host shutdown over a dispatch that never ends its turn is given to
/// answer: the delivery deadline, then the grace, then a margin of half that
/// deadline for the kill, the teardown and the preserving push on a loaded host.
/// [`DRIVER_PATIENCE`] alone is the deadline itself, so a shutdown that waits it
/// out raced the request it answers. The journey below takes the path that
/// never redirects, so it answers in about the grace; the patience still covers
/// the bound, so a release that redirects anyway fails on the answer it gave,
/// by name, rather than on a request that gave up.
#[cfg(unix)]
const HELD_SHUTDOWN_PATIENCE: Duration = Duration::from_secs(
    REDIRECT_DELIVERY_DEADLINE_SECONDS
        + HELD_SHUTDOWN_GRACE_SECONDS
        + REDIRECT_DELIVERY_DEADLINE_SECONDS / 2,
);

// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] these read journeys produce records with the pinned engine CLI already provisioned by this tier, then query the real read API. They need only that existing setup and local files; no additional host prerequisite or reusable expensive setup belongs behind another project edge.
/// A run driven by the pinned CLI marks its plan's home done once it settles;
/// this reader serves the records that driver writes.
///
/// The released CLI launches a one-node plan whose home is a project item on
/// the loopback board, open at `In Progress`, from a directory whose
/// `onetaskgraph.yaml` declares that board and names no closure and no home.
/// The node's first dispatch is still running when the shutdown route puts the
/// run down, so nothing has landed. The pinned CLI's engine driver
/// dispatches the node again; the harness stand-in
/// commits in the session the linked `onevcs` cut, the node lands
/// `local-direct` on `owner/service`, and the run settles with every node
/// `done`. The store then moves the home's card to the board's project-kind
/// `done` option and closes its issue as completed, in one option write and one
/// close and without reading the board's items, and the run's journal holds the
/// one `home-status` record that says it was written.
#[cfg(unix)]
#[test]
fn an_adopted_run_that_settles_marks_its_plans_home_done() {
    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    let repos = scratch_repo::seed_boundary(&dir);
    let service = &repos.private;
    let log = dir.join("harness.log");
    // llmlint: ignore-block[e2e_not_mocked] the harness program is the one process this journey stands in for, on the terms `write_harness_standin` states. The launch, the engine's reply, the pinned CLI driver, the linked `onevcs` cutting and landing the session over real git, and the linked store reading and writing the loopback board over HTTP are all real; the stand-in only waits or commits what an agent would.
    let standin = write_held_once_harness_standin(&dir, &log);
    // llmlint: ignore-end[e2e_not_mocked]
    write_extending_config(&dir, &standin);
    let graph = write_node_scope_graph(&dir);

    let node = "ship";
    let board = crate::github_board::GitHubBoard::start_seeded(
        &dir,
        &json!({
            "repository": "owner/service",
            // The project kind's `done` is an option of its own, so the card
            // the home ends at is the project half of the mapping and no task's.
            "options": CLOSURE_BOARD_OPTIONS.iter().copied().chain(["Shipped"]).collect::<Vec<_>>(),
            "issues": {
                "plan": seeded_issue(1, "ship-the-service", json!({
                    "onepipeline.schema_version": 3,
                    "onepipeline.concurrency": 1,
                    "onepipeline.goal": {"text": "Ship the service"},
                }), ("In Progress", "OPEN", None), None),
                // Its repository is the issue's own, `owner/service`, which is
                // the scratch service's origin.
                node: seeded_issue(2, node, json!({
                    "onepipeline.id": node,
                    "onepipeline.persona": "engineer",
                }), ("Todo", "OPEN", None), Some("plan")),
            },
        }),
    );
    let config = closure_board_config(&board, "");
    let per_kind = "        done: Done\n";
    assert_eq!(config.matches(per_kind).count(), 1, "{config}");
    fs::write(
        dir.join("onetaskgraph.yaml"),
        config.replace(
            per_kind,
            "        done:\n          task: Done\n          project: Shipped\n",
        ),
    )
    .expect("the store configuration");

    // The dispatch's control socket lives under the state directory, and on
    // macOS a `$TMPDIR` workspace puts it past the 104-byte `sun_path`, where
    // oneharness refuses control and the shutdown answers that it had no turn
    // to redirect rather than trying the lever below. A short root keeps every
    // platform on the one path this journey holds.
    let short_state = tempfile::Builder::new()
        .tempdir_in("/tmp")
        .expect("a short state root");
    let state = short_state.path().join("state");
    // The shutdown's redirect is delivered by running `oneharness interrupt` from
    // this variable or, unset, from PATH, so a host with an `oneharness` there
    // waits out the dispatch's whole delivery deadline and one without it does
    // not. Naming a program nothing writes puts every host on the second path:
    // the lever fails at once and the grace alone ends the dispatch.
    let interrupt_client = dir.join("no-oneharness-here");
    let onevcs_home = dir.join(crate::serving::ONEVCS_HOME_DIR);
    let environment: Vec<(&str, String)> = vec![
        ("CACHE_BOARD_TOKEN", board.token.clone()),
        (
            "ONEAGENTGRAPH_ONEHARNESS_BIN",
            interrupt_client.display().to_string(),
        ),
        ("ONEPIPELINE_PROJECT_DIR", dir.display().to_string()),
        ("XDG_STATE_HOME", state.display().to_string()),
        // The store's user layer: this workspace's own, empty, so the sources the
        // home's write asks are the launch directory's and no host's.
        ("XDG_CONFIG_HOME", dir.join("config").display().to_string()),
        (
            scratch_repo::GIT_CONFIG_ENV,
            service.gitconfig.display().to_string(),
        ),
        (onevcs::branches::PREFIX_ENV, String::new()),
        (
            scratch_repo::GH_ENV,
            repos.refusing_gh.display().to_string(),
        ),
    ];
    let inherited = inherited_engine_variables();
    let mut launch = std::process::Command::new(sibling::binary());
    for name in &inherited {
        launch.env_remove(name);
    }
    let launched = launch
        .args(["start", "board:plan", "--detach"])
        .current_dir(&dir)
        .envs(environment.iter().map(|(name, value)| (name, value)))
        .env(crate::serving::ONEVCS_HOME_ENV, &onevcs_home)
        .env(onepipeline_ui::store::RUNS_DIR_ENV, &root)
        .env(onepipeline_ui::cli::SESSION_ENV, fixture_run::SESSION)
        .env(NODE_GRAPH_ENV, &graph)
        .env(
            onepipeline_ui::store::GRAPH_RECORDS_ENV,
            fixture_run::graph_records_for(&root),
        )
        .output()
        .expect("launch the plan");
    assert!(
        launched.status.success(),
        "{}",
        String::from_utf8_lossy(&launched.stderr)
    );
    let launched: Value =
        serde_json::from_slice(&launched.stdout).expect("start prints its launch");
    let run = launched["run_id"].as_str().expect("a run id").to_owned();
    let launched_pid =
        u32::try_from(launched["pid"].as_u64().expect("the driver's pid")).expect("a pid");
    // The launching driver started the node's first dispatch, which waits.
    eventually("the launched driver dispatched the node", || {
        dir.join("held-once").exists()
    });

    let serving = Serving::start_in_as_with_env_removing(
        workspace,
        fixture_run::SESSION,
        &environment
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect::<Vec<_>>(),
        &inherited,
    );
    let detail_path = format!("/api/v2/runs/{run}");
    let detail = || http::get(serving.address, &detail_path).json();
    let base = || {
        let landed = on_origin(service, &["rev-parse", scratch_repo::BASE_BRANCH]);
        assert!(
            landed.status.success(),
            "{}",
            String::from_utf8_lossy(&landed.stderr)
        );
        String::from_utf8_lossy(&landed.stdout).trim().to_owned()
    };
    let seeded_base = base();
    let journal = root.join(&run).join("events.jsonl");
    let recorded = || -> Vec<Value> {
        fs::read_to_string(&journal)
            .expect("the run's journal")
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).expect("a journal record"))
            .collect()
    };
    // The shutdown learns a dispatch's turn only from the agentgraph records the
    // driver relays into the run's journal. Until one lands it has no turn to ask
    // and only waits out the grace, so the journey waits for the turn to be
    // recorded and the shutdown always takes the same path.
    eventually("the run's journal recorded the dispatch's turn", || {
        recorded().iter().any(|record| {
            record["source"] == json!("agentgraph")
                && record["kind"] == json!("turn-started")
                && record["labels"]["node"] == json!(node)
        })
    });

    // Put down mid-dispatch, before its node lands: the run is adoptable, the
    // service's base has not moved, and the home is where it was seeded.
    // The shutdown cannot deliver its redirect, so the grace counts from at
    // once; the waiting dispatch is killed once it is out, the branch pushes,
    // and only then does the route answer.
    let shutdown = http::post_within(
        serving.address,
        "/api/v2/shutdown",
        &json!({"scope": "host", "grace": HELD_SHUTDOWN_GRACE_SECONDS}).to_string(),
        HELD_SHUTDOWN_PATIENCE,
    );
    assert_eq!(shutdown.status, 200, "{}", shutdown.body);
    let shutdown = shutdown.json();
    let stopped: Vec<&Value> = shutdown["runs"][0]["dispatches"]
        .as_array()
        .expect("the dispatches the shutdown acted on")
        .iter()
        .collect();
    assert_eq!(stopped.len(), 1, "{shutdown}");
    assert_eq!(stopped[0]["node"], json!(node), "{shutdown}");
    // The answer names the client it could not run, which is what holds every
    // host to the one path: a shutdown that found another `oneharness` would
    // name a redirect here instead.
    assert_eq!(stopped[0]["interrupt"], json!("failed"), "{shutdown}");
    assert!(
        stopped[0]["detail"]
            .as_str()
            .expect("what the interrupt answered")
            .contains(&format!(
                "cannot run `{} interrupt`",
                interrupt_client.display()
            )),
        "{shutdown}"
    );
    assert_eq!(stopped[0]["ended"], json!("killed"), "{shutdown}");
    eventually("the launched driver let go of the run", || {
        !process_is_live(launched_pid)
    });
    assert_ne!(
        detail()["run"]["state"],
        json!("settled"),
        "{}",
        detail()["run"]
    );
    assert_ne!(
        detail()["graph"]["node_status"][node],
        json!("done"),
        "{}",
        detail()["graph"]
    );
    assert_eq!(base(), seeded_base, "the node landed before the adoption");
    let before = board.state();
    assert_eq!(
        (
            &before["issues"]["plan"]["status"],
            &before["issues"]["plan"]["state"]
        ),
        (&json!("In Progress"), &json!("OPEN")),
        "{before}"
    );

    let pid = serving.drive_fixture(run.as_str());
    let driver = RetainedDriver(pid);
    let homed = || -> Vec<Value> {
        recorded()
            .into_iter()
            .filter(|record| {
                record["source"] == json!("pipeline") && record["kind"] == json!("home-status")
            })
            .collect()
    };
    eventually("the adopted run settled", || {
        detail()["run"]["state"] == json!("settled")
    });
    eventually("the adopted run's home was written", || !homed().is_empty());
    eventually("the adopted engine let go", || !process_is_live(pid));
    drop(driver);

    let settled = detail();
    assert_eq!(settled["run"]["run_id"], json!(run), "{}", settled["run"]);
    assert_eq!(
        settled["run"]["state"],
        json!("settled"),
        "{}",
        settled["run"]
    );
    let statuses = settled["graph"]["node_status"]
        .as_object()
        .expect("the node statuses");
    assert_eq!(
        statuses.keys().map(String::as_str).collect::<Vec<_>>(),
        [node],
        "{}",
        settled["graph"]
    );
    assert_eq!(statuses[node], json!("done"), "{}", settled["graph"]);
    assert_eq!(
        settled["graph"]["node_results"][node]["outcome"],
        json!("merged"),
        "{}",
        settled["graph"]
    );
    let nodes = settled["run"]["nodes"].as_array().expect("the run's nodes");
    assert_eq!(nodes.len(), 1, "{}", settled["run"]);
    assert_eq!(nodes[0]["node"], json!(node), "{}", settled["run"]);
    assert_ne!(base(), seeded_base, "the node never landed");

    let after = board.state();
    let home = &after["issues"]["plan"];
    assert_eq!(
        (&home["status"], &home["state"], &home["reason"]),
        (&json!("Shipped"), &json!("CLOSED"), &json!("COMPLETED")),
        "{after}"
    );
    // The home is written by the item the launch recorded, never found by
    // listing the board.
    let requests = after["requests"]
        .as_array()
        .expect("the board's request log");
    let home_writes = requests
        .iter()
        .filter(|request| {
            let query = request["query"].as_str().unwrap_or_default();
            query.contains("updateProjectV2ItemFieldValue(")
                && request["variables"]["input"]["itemId"] == json!("ITEM-plan")
        })
        .count();
    let home_closes = requests
        .iter()
        .filter(|request| {
            let query = request["query"].as_str().unwrap_or_default();
            query.contains("updateIssue(")
                && request["variables"]["input"]["id"] == json!("plan")
                && request["variables"]["input"]["stateInput"]["value"] == json!("CLOSED")
        })
        .count();
    assert_eq!((home_writes, home_closes), (1, 1), "{requests:#?}");
    for request in requests {
        let query = request["query"].as_str().expect("a query");
        assert!(
            !query.contains("items("),
            "a request read the board's items: {request}"
        );
    }

    let records = homed();
    assert_eq!(records.len(), 1, "{records:#?}");
    assert_eq!(
        records[0]["payload"]["outcome"],
        json!("written"),
        "{}",
        records[0]
    );
    serving.stop_on(Stop::Terminate);
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]

/// The engine's stacking, rework, continuation, review-loop and readjustment
/// records, served through the run, results, events and timeline routes rather
/// than refused or dropped.
///
/// The timeline is the route that lists records, so it is held to every one;
/// the run, results and events routes are held to serving the run whole on
/// their own terms. Every pipeline record in the corpus is held to the schema
/// the engine publishes for its kind once the server stops, so none of it is a
/// shape the engine never writes.
#[test]
fn a_reworked_and_readjusted_stack_is_served_whole_through_the_run_results_events_and_timeline_routes(
) {
    let corpus = fixture_run::review_loop();
    let run_id = corpus["run_id"].as_str().expect("the corpus's run");
    let serving = Serving::start(|root| {
        fixture_run::write_review_loop(root);
    });
    let run = format!("/api/v2/runs/{run_id}");

    // The run: every node the record leaves standing, in the state and with the
    // outcome its last settlement gave it — the rework's replacement in place of
    // the node it replaced, still owed its check verdict after the readjustment,
    // and the node whose change merged while its rework ran.
    let detail = http::get(serving.address, &run);
    assert_eq!(detail.status, 200, "{}", detail.body);
    let detail = detail.json();
    let outcomes: BTreeMap<String, (String, String)> = detail["graph"]["node_results"]
        .as_object()
        .expect("the node results")
        .iter()
        .map(|(node, result)| {
            let word = |key: &str| result[key].as_str().unwrap_or_default().to_owned();
            (node.clone(), (word("status"), word("outcome")))
        })
        .collect();
    let expected: BTreeMap<String, (String, String)> = [
        ("api", "done", "change-review-draft"),
        ("cli", "done", "change-review-draft"),
        ("docs", "done", "change-review-draft"),
        ("helper", "done", "change-review-draft"),
        ("schema", "failed", "merged-during-rework"),
        ("ui-rework-1", "done", "change-review-draft-unchecked"),
    ]
    .into_iter()
    .map(|(node, status, outcome)| (node.to_owned(), (status.to_owned(), outcome.to_owned())))
    .collect();
    assert_eq!(outcomes, expected, "{}", detail["graph"]["node_results"]);
    let planned: Vec<&str> = detail["graph"]["plan"]["tasks"]
        .as_array()
        .expect("the plan's tasks")
        .iter()
        .filter_map(|task| task["id"].as_str())
        .collect();
    assert!(planned.contains(&"ui-rework-1"), "{planned:?}");
    assert!(
        !planned.contains(&"ui"),
        "the reworked node is replaced: {planned:?}"
    );
    for node in expected.keys().map(String::as_str).chain(["ui"]) {
        assert!(
            detail["node_details"][node].is_object(),
            "no detail for {node}: {}",
            detail["node_details"]
        );
    }
    assert_eq!(detail["run"]["last_event"], json!("driver-superseded"));

    // The results: the engine's own rendering of each of those records, the
    // rework, the continuation and the readjustment among them.
    let results = http::get(serving.address, &format!("{run}/results"));
    assert_eq!(results.status, 200, "{}", results.body);
    let rendered = results.json()["rendered"]
        .as_str()
        .expect("the rendered results")
        .to_owned();
    for said in [
        "2 nodes continued from run 'dag-ui-review-loop-earlier'",
        "continued from the store on feature/cli",
        "reworked — as ui-rework-1: review asked for the empty case",
        "restacked onto ui-rework-1's branch feature/ui",
        "failed (merged-during-rework)",
        "done (change-review-draft-unchecked)",
        "found merged on the host by a readjustment",
        "merged into api's branch, and lands only with it",
        "readjusted onto the root main from stack/ui after api landed or merged",
        "check verdict outstanding until the next trigger reads it",
    ] {
        assert!(
            rendered.contains(said),
            "results do not say {said:?}:\n{rendered}"
        );
    }
    // A line for every node the run holds, the reworked one among them.
    for node in expected.keys().map(String::as_str).chain(["ui"]) {
        assert!(
            rendered
                .lines()
                .any(|line| line.split_whitespace().next() == Some(node)),
            "results carry no line for {node}:\n{rendered}"
        );
    }

    // The events stream: the run is announced, folded from its whole record.
    let mut stream = http::stream(
        serving.address,
        &format!("/api/v2/events?run_id={run_id}"),
        None,
    );
    assert_eq!(stream.status, 200);
    let snapshot = stream.next_frame().expect("a snapshot");
    assert_eq!(snapshot.event, "snapshot");
    let announced = snapshot.json();
    let announced = announced["runs"]
        .as_array()
        .and_then(|runs| runs.iter().find(|listed| listed["run_id"] == json!(run_id)))
        .cloned()
        .unwrap_or_else(|| panic!("the run is not announced: {announced}"));
    assert_eq!(announced["last_event"], json!("driver-superseded"));
    assert_eq!(announced["node_counts"], json!({ "done": 5, "failed": 1 }));

    // The timeline: every record the journal holds, at its own place and under
    // its own kind, with each surface the engine raised served as raised.
    let timeline = http::get(serving.address, &format!("{run}/timeline?scope=run"));
    assert_eq!(timeline.status, 200, "{}", timeline.body);
    let timeline = timeline.json();
    let mut served: BTreeMap<String, Value> = BTreeMap::new();
    for span in timeline["spans"].as_array().expect("the spans") {
        for event in span["events"].as_array().expect("a span's events") {
            served.insert(
                event["id"].as_str().expect("an event id").to_owned(),
                event.clone(),
            );
        }
    }
    let records = corpus["records"].as_array().expect("the corpus's records");
    assert_eq!(served.len(), records.len(), "{timeline}");
    let mut surfaces = Vec::new();
    for (index, record) in records.iter().enumerate() {
        let event = served
            .get(&format!("e{index}"))
            .unwrap_or_else(|| panic!("record {index} ({record}) is not served"));
        assert_eq!(event["kind"], record["kind"], "{event}");
        if record["kind"] == json!("planner-surface-queued")
            || record["kind"] == json!("planner-surfaced")
        {
            assert_eq!(
                event["surface"]["kind"], record["payload"]["kind"],
                "{event}"
            );
            surfaces.push(record["payload"]["kind"].as_str().expect("a surface kind"));
        }
    }
    surfaces.sort_unstable();
    surfaces.dedup();
    assert_eq!(
        surfaces,
        [
            "change-base-overridden",
            "change-closed",
            "finding",
            "readjust-pending",
            "review-comment",
            "review-reply-pending",
            "stack-merged-out-of-order",
        ]
    );
}

/// `text` with every age it counts back from now, such as `1877h43m ago`,
/// spelled `<age> ago`: an age is the one part of a rendering that two reads
/// of one unchanged run can disagree on, by when each was asked. Only a whole
/// word that is an age, followed by a whole word `ago`, is masked.
fn without_ages(text: &str) -> String {
    let mut masked = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(" ago") {
        let (before, after) = (&rest[..at], &rest[at + " ago".len()..]);
        let start = before
            .char_indices()
            .rev()
            .find(|&(_, c)| c.is_whitespace())
            .map_or(0, |(space, c)| space + c.len_utf8());
        let word = &before[start..];
        let ends_a_word = !after.starts_with(char::is_alphanumeric);
        masked.push_str(&before[..start]);
        masked.push_str(if ends_a_word && is_an_age(word) {
            "<age>"
        } else {
            word
        });
        masked.push_str(" ago");
        rest = after;
    }
    masked.push_str(rest);
    masked
}

/// Whether `word` is an age as a rendering spells one: one or more counts,
/// each its digits followed by one unit of `d`, `h`, `m` or `s`.
fn is_an_age(word: &str) -> bool {
    let mut rest = word;
    while !rest.is_empty() {
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let mut tail = rest[digits..].chars();
        if digits == 0 || !matches!(tail.next(), Some('d' | 'h' | 'm' | 's')) {
            return false;
        }
        rest = tail.as_str();
    }
    !word.is_empty()
}

#[test]
fn without_ages_spells_the_two_reads_ci_saw_a_minute_apart_alike() {
    let earlier = "it had not reached its base when this settled 1877h43m ago — open the change";
    let later = "it had not reached its base when this settled 1877h44m ago — open the change";
    assert_ne!(earlier, later);
    assert_eq!(without_ages(earlier), without_ages(later));
    assert_eq!(
        without_ages(earlier),
        "it had not reached its base when this settled <age> ago — open the change"
    );
}

#[test]
fn without_ages_masks_every_age_in_a_rendering() {
    assert_eq!(
        without_ages("settled 2d ago, seen 5s ago\n  observed 1h0m30s ago"),
        "settled <age> ago, seen <age> ago\n  observed <age> ago"
    );
}

#[test]
fn without_ages_leaves_prose_that_is_not_an_age_as_written() {
    for prose in [
        "long ago",
        "a week ago",
        "ms ago",
        "12 ago",
        "3m3 ago",
        "x3m ago",
        "in 3m agora",
        "ago",
        "",
    ] {
        assert_eq!(without_ages(prose), prose, "{prose:?}");
    }
}

#[test]
fn without_ages_keeps_text_whose_last_character_before_ago_is_multibyte() {
    for text in ["é ago", "café ago", "— ago", "é3m ago", "naïve 🙂 ago"] {
        assert_eq!(without_ages(text), text, "{text:?}");
    }
    assert_eq!(without_ages("café 3m ago — ✓"), "café <age> ago — ✓");
    assert_eq!(without_ages("é\u{2003}3m ago"), "é\u{2003}<age> ago");
}

#[test]
fn without_ages_returns_text_with_no_age_unchanged() {
    for text in [
        "dag-ui-review-loop  failed\n  api  done (change-review-draft)",
        "agony, agora and sago",
        "✓ ünïcödé — 日本語",
    ] {
        assert_eq!(without_ages(text), text, "{text:?}");
    }
}

/// A continuation's rework read off the store names the superseded node's
/// settled head, `replaces_head`, where the store's provenance carried it — a
/// field no record the engine wrote before carried. The timeline serves it as
/// the record carried it, among its settlement's `fields`, and nothing else
/// reads it: the run whose journal holds it is served through the run, results,
/// events and timeline routes exactly as a twin whose record predates it, but
/// for that one recorded field.
#[test]
fn a_continued_rework_naming_the_head_it_replaced_is_served_as_one_that_names_none() {
    let corpus = fixture_run::review_loop();
    let headed = corpus["run_id"]
        .as_str()
        .expect("the corpus's run")
        .to_owned();
    let unheaded = format!("{headed}-unheaded");
    let mut twin = corpus.clone();
    twin["run_id"] = json!(unheaded);
    twin["launch"]["run_id"] = json!(unheaded);
    twin["stream"] = json!(format!(
        "{}-unheaded",
        corpus["stream"].as_str().expect("the corpus's stream")
    ));
    let stripped = twin["records"]
        .as_array_mut()
        .expect("the corpus's records")
        .iter_mut()
        .filter_map(|record| record.pointer_mut("/payload/continued/rework"))
        .filter_map(|rework| rework.as_object_mut()?.remove("replaces_head"))
        .count();
    assert_eq!(
        stripped, 1,
        "the corpus holds one continued rework naming its head"
    );
    let serving = Serving::start(|root| {
        fixture_run::write_review_loop_corpus(root, &corpus);
        fixture_run::write_review_loop_corpus(root, &twin);
    });
    // The twin as the headed run would read: its own run id is the one thing
    // that tells the two apart on any route, and the instant each answer was
    // given the one thing that tells two answers apart — in `observed_at`, and
    // in every age the rendered text counts back from it, which two reads
    // either side of a minute's turn spell differently.
    let as_headed = |served: &Value| -> Value {
        let mut read: Value = serde_json::from_str(&without_ages(
            &served.to_string().replace(&unheaded, &headed),
        ))
        .expect("a served document re-read");
        if let Some(envelope) = read.as_object_mut() {
            envelope.remove("observed_at");
        }
        read
    };

    for path in ["", "/results", "/timeline?scope=run"] {
        let read = |run: &str| {
            let served = http::get(serving.address, &format!("/api/v2/runs/{run}{path}"));
            assert_eq!(served.status, 200, "{run}{path}: {}", served.body);
            served.json()
        };
        let mut served_headed = read(&headed);
        // The timeline serves every field a record carried, so the headed run's
        // settlement names the head it replaced there, and only there.
        let mut named = 0;
        let spans = served_headed.get_mut("spans").and_then(Value::as_array_mut);
        for span in spans.into_iter().flatten() {
            let events = span.get_mut("events").and_then(Value::as_array_mut);
            for event in events.into_iter().flatten() {
                if let Some(rework) = event
                    .pointer_mut("/fields/continued/rework")
                    .and_then(Value::as_object_mut)
                {
                    named += usize::from(rework.remove("replaces_head").is_some());
                }
            }
        }
        assert_eq!(
            named,
            usize::from(path.starts_with("/timeline")),
            "{path} serves the replaced head where the timeline's fields do not"
        );
        assert_eq!(
            as_headed(&served_headed),
            as_headed(&read(&unheaded)),
            "{path} reads the two runs differently"
        );
    }

    let mut stream = http::stream(serving.address, "/api/v2/events", None);
    assert_eq!(stream.status, 200);
    let snapshot = stream.next_frame().expect("a snapshot");
    assert_eq!(snapshot.event, "snapshot");
    let snapshot = snapshot.json();
    let announced = |run: &str| {
        snapshot["runs"]
            .as_array()
            .and_then(|runs| runs.iter().find(|listed| listed["run_id"] == json!(run)))
            .cloned()
            .unwrap_or_else(|| panic!("{run} is not announced: {snapshot}"))
    };
    assert_eq!(announced(&headed), as_headed(&announced(&unheaded)));
}

/// The run a continued node names is the one it was settled on, on another
/// host, and nothing this server holds: asking for it is refused as unknown
/// rather than answered with the run that continued it.
#[test]
fn the_run_a_continued_node_came_from_is_not_one_this_host_serves() {
    let serving = Serving::start(|root| {
        fixture_run::write_review_loop(root);
    });
    let continued = http::get(serving.address, "/api/v2/runs/dag-ui-review-loop").json();
    assert_eq!(
        continued["graph"]["node_results"]["cli"]["status"],
        json!("done")
    );
    for path in [
        "/api/v2/runs/dag-ui-review-loop-earlier",
        "/api/v2/runs/dag-ui-review-loop-earlier/results",
    ] {
        let refused = http::get(serving.address, path);
        assert_eq!(refused.status, 404, "{path}: {}", refused.body);
        assert_eq!(
            refused.json()["error"]["code"],
            json!("run_not_found"),
            "{path}"
        );
    }
}

/// The events stream over the review-loop run as its driver wrote it: every
/// record appended one at a time to a journal that started empty is announced
/// as a change to this run, nothing it streams is a frame for anything else,
/// and the snapshot a client opens afterwards is the run the run route folds
/// from the whole journal.
#[test]
fn the_events_stream_announces_each_record_of_a_reworked_stack_as_it_is_written() {
    let corpus = fixture_run::review_loop();
    let run_id = corpus["run_id"].as_str().expect("the corpus's run");
    let serving = Serving::start(|root| {
        fixture_run::write_review_loop_unjournaled(root);
    });
    let mut stream = http::stream(
        serving.address,
        &format!("/api/v2/events?run_id={run_id}"),
        None,
    );
    assert_eq!(stream.status, 200);
    assert_eq!(stream.next_frame().expect("a snapshot").event, "snapshot");

    let journal = serving.run_dir(run_id).join("events.jsonl");
    for (index, line) in fixture_run::review_loop_lines().iter().enumerate() {
        let mut written = fs::OpenOptions::new()
            .append(true)
            .open(&journal)
            .expect("the journal");
        std::io::Write::write_all(&mut written, format!("{line}\n").as_bytes())
            .expect("append a record");
        drop(written);
        // A record may also raise a transcript or activity frame for this run;
        // what each append owes is a run change.
        loop {
            let frame = stream
                .frame_within(Duration::from_secs(10))
                .unwrap_or_else(|| panic!("record {index} was never announced: {line}"));
            assert!(
                ["run.changed", "conversation.changed", "activity.changed"]
                    .contains(&frame.event.as_str()),
                "record {index} streamed {}: {}",
                frame.event,
                frame.data
            );
            assert_eq!(frame.json()["run_id"], json!(run_id), "{}", frame.data);
            if frame.event == "run.changed" {
                break;
            }
        }
    }

    let detail = http::get(serving.address, &format!("/api/v2/runs/{run_id}")).json();
    let mut reopened = http::stream(
        serving.address,
        &format!("/api/v2/events?run_id={run_id}"),
        None,
    );
    let snapshot = reopened.next_frame().expect("a snapshot");
    assert_eq!(snapshot.event, "snapshot");
    let listed = snapshot.json();
    let announced = listed["runs"]
        .as_array()
        .and_then(|runs| runs.iter().find(|run| run["run_id"] == json!(run_id)))
        .cloned()
        .unwrap_or_else(|| panic!("the run is not announced: {listed}"));
    assert_eq!(announced["last_event"], json!("driver-superseded"));
    assert_eq!(announced["node_counts"], json!({ "done": 5, "failed": 1 }));
    for key in ["state", "phase", "last_event", "last_progress_at"] {
        assert_eq!(announced[key], detail["run"][key], "{key}");
    }
}

/// Continued sessions may relay the same VCS envelope again. Identity is the
/// producer's stream and sequence, regardless of how many journal lines carry it.
#[test]
fn repeated_journal_identities_count_once_on_both_timeline_scopes() {
    let original = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
    });
    let repeated = Serving::start(|root| {
        let dir = fixture_run::write(root, fixture_run::RUN_ID);
        let path = dir.join("events.jsonl");
        let journal = fs::read_to_string(&path).expect("the recorded journal");
        let triples: String = journal
            .lines()
            .flat_map(|line| [line, line, line])
            .map(|line| format!("{line}\n"))
            .collect();
        fs::write(path, triples).expect("repeat each recorded identity three times");
    });
    for query in [
        "scope=run".to_owned(),
        format!("scope=node&node={}", fixture_run::NODE_ID),
    ] {
        let read = |address| {
            let response = http::get(
                address,
                &format!("/api/v2/runs/{}/timeline?{query}", fixture_run::RUN_ID),
            );
            assert_eq!(response.status, 200, "{}", response.body);
            let mut body = response.json();
            body.as_object_mut()
                .expect("an envelope")
                .remove("observed_at");
            // A settled member's report is named by the producer's scratch path,
            // which each server's fixture wrote under a directory of its own.
            let spans = body.get_mut("spans").and_then(Value::as_array_mut);
            for span in spans.into_iter().flatten() {
                let events = span.get_mut("events").and_then(Value::as_array_mut);
                for event in events.into_iter().flatten() {
                    if let Some(fields) = event.get_mut("fields").and_then(Value::as_object_mut) {
                        fields.remove("report_path");
                    }
                }
            }
            body
        };
        assert_eq!(read(original.address), read(repeated.address), "{query}");
    }
}

#[test]
fn recorded_sessions_use_their_own_records_and_the_run_ends_at_settlement() {
    let corpus = fixture_run::recorded_timeline();
    let records = corpus["records"].as_array().expect("records");
    let serving = Serving::start(|root| {
        fixture_run::write_recorded_timeline(root);
    });
    let run = corpus["run_id"].as_str().expect("run");
    let node = corpus["node"].as_str().expect("node");
    let read = |query| {
        http::get(
            serving.address,
            &format!("/api/v2/runs/{run}/timeline?{query}"),
        )
        .json()
    };
    let node_timeline = read(format!("scope=node&node={node}"));
    let overall = read("scope=run".to_owned());
    for role in ["worker", "pr-author"] {
        let stream = records
            .iter()
            .find(|e| e["kind"] == "member-started" && e["labels"]["member"] == role)
            .expect("a recorded member")["stream"]
            .as_str()
            .expect("stream");
        let own: Vec<&Value> = records.iter().filter(|e| e["stream"] == stream).collect();
        let first = own
            .iter()
            .map(|e| e["ts"].as_str().expect("timestamp"))
            .min()
            .expect("first");
        let last = own
            .iter()
            .map(|e| e["ts"].as_str().expect("timestamp"))
            .max()
            .expect("last");
        for timeline in [&node_timeline, &overall] {
            let span = timeline["spans"]
                .as_array()
                .expect("spans")
                .iter()
                .find(|s| s["agent_role"] == role)
                .expect("session lane");
            assert_eq!(span["started_at"], first, "{role}: {span}");
            assert_eq!(span["ended_at"], last, "{role}: {span}");
        }
    }
    let end = &records
        .iter()
        .find(|e| e["kind"] == "node-settled")
        .expect("settlement")["ts"];
    assert_eq!(overall["spans"][0]["ended_at"], *end);
    let late = events_on(&overall)
        .into_iter()
        .find(|e| e["kind"] == "completion-requested")
        .expect("late marker");
    assert!(late["at"].as_str() > end.as_str());
}

#[test]
fn terminal_execution_records_close_open_spans_before_late_commands() {
    for kind in ["run-stopped", "host-shutdown", "driver-exited"] {
        let corpus = fixture_run::recorded_termination(kind);
        let run = corpus["run_id"].as_str().expect("run");
        let node = corpus["node"].as_str().expect("node");
        let serving = Serving::start(|root| {
            fixture_run::write_recorded_timeline_corpus(root, &corpus);
        });
        for query in ["scope=run".to_owned(), format!("scope=node&node={node}")] {
            let served = http::get(
                serving.address,
                &format!("/api/v2/runs/{run}/timeline?{query}"),
            )
            .json();
            let spans = served["spans"].as_array().expect("spans");
            assert!(
                spans.iter().all(|s| !s["ended_at"].is_null()),
                "{kind}: {served}"
            );
            let node = spans.iter().find(|s| s["kind"] == "node").expect("node");
            assert_eq!(node["ended_at"], "2026-10-13T17:24:58.128Z", "{kind}");
            for session in spans.iter().filter(|s| s["kind"] == "dispatch") {
                assert_eq!(session["ended_at"], node["ended_at"], "{kind}: {session}");
                assert_eq!(session["status"], "stopped", "{kind}: {session}");
            }
            if query == "scope=run" {
                assert_eq!(spans[0]["ended_at"], node["ended_at"]);
                for late in ["completion-requested", "planner-replied", "edit-committed"] {
                    let events = events_on(&served);
                    let marker = events
                        .iter()
                        .find(|e| e["kind"] == late)
                        .expect("late marker");
                    assert!(marker["at"].as_str() > node["ended_at"].as_str());
                }
            }
        }
    }
}

#[test]
fn open_timeline_spans_only_say_running_while_the_driver_is_alive() {
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_onepipeline-api"))
        .arg("--help")
        .stdout(std::process::Stdio::null())
        .spawn()
        .expect("short-lived process");
    let ended_pid = child.id();
    child.wait().expect("reap the process");
    for (pid, expected) in [(std::process::id(), "running"), (ended_pid, "undriven")] {
        let serving = Serving::start(|root| {
            fixture_run::write_live(root, fixture_run::RUN_ID);
            fixture_run::driven_on_this_host(root, fixture_run::RUN_ID, pid);
        });
        let timeline = http::get(
            serving.address,
            &format!("/api/v2/runs/{}/timeline?scope=run", fixture_run::RUN_ID),
        )
        .json();
        let open: Vec<&Value> = timeline["spans"]
            .as_array()
            .expect("spans")
            .iter()
            .filter(|s| s["kind"] == "dispatch" && s["ended_at"].is_null())
            .collect();
        assert!(!open.is_empty(), "{timeline}");
        assert!(
            open.iter().all(|s| s["status"] == expected),
            "{expected}: {open:?}"
        );
    }
}

#[test]
fn replayed_retries_preserve_record_identity_and_timestamp_ties() {
    let corpus: Value = serde_json::from_str(include_str!(
        "../../apps/dag-ui-e2e/fixtures/timeline-retries.json"
    ))
    .expect("retry corpus");
    let serving = Serving::start(|root| {
        fixture_run::write_recorded_timeline_corpus(root, &corpus);
    });
    let run = corpus["run_id"].as_str().expect("run");
    let node = corpus["node"].as_str().expect("node");
    let served = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/timeline?scope=node&node={node}"),
    )
    .json();
    let span = served["spans"]
        .as_array()
        .expect("spans")
        .iter()
        .find(|s| s["kind"] == "node")
        .expect("node");
    let events = span["events"].as_array().expect("events");
    let identities: std::collections::BTreeSet<(&str, u64)> = corpus["records"]
        .as_array()
        .expect("records")
        .iter()
        .filter(|r| r["labels"]["node"] == node)
        .map(|r| {
            (
                r["stream"].as_str().expect("stream"),
                r["seq"].as_u64().expect("seq"),
            )
        })
        .collect();
    assert_eq!(
        events.len(),
        identities.len(),
        "duplicate relays counted as new events"
    );
    for pair in events.windows(2) {
        assert!(pair[0]["at"].as_str() <= pair[1]["at"].as_str());
        if pair[0]["at"] == pair[1]["at"] {
            assert!(pair[0]["journal_order"].as_u64() <= pair[1]["journal_order"].as_u64());
        }
    }
}

#[test]
fn a_later_adoption_takeover_or_dispatch_reopens_the_execution_range() {
    for kind in ["driver-adopted", "driver-taken-over", "node-dispatched"] {
        let mut corpus = fixture_run::recorded_termination("driver-exited");
        let node = corpus["node"].as_str().expect("node").to_owned();
        let payload = match kind {
            "driver-adopted" => json!({"adoption":1,"pid":1}),
            "driver-taken-over" => fixture_run::review_loop()["records"]
                .as_array()
                .expect("records")
                .iter()
                .find(|r| r["kind"] == kind)
                .expect("recorded takeover")["payload"]
                .clone(),
            _ => json!({"attempt":2,"persona":"engineer"}),
        };
        let mut event = json!({"v":2,"ts":"2026-10-15T10:26:00.000Z","stream":"recorded-termination","seq":3,
            "source":"pipeline","kind":kind,"labels":{"run_id":corpus["run_id"]},"payload":payload,"artifacts":[]});
        if kind == "node-dispatched" {
            event["labels"]["node"] = json!(node);
        }
        corpus["records"]
            .as_array_mut()
            .expect("records")
            .push(event);
        let serving = Serving::start(|root| {
            fixture_run::write_recorded_timeline_corpus(root, &corpus);
        });
        let timeline = http::get(
            serving.address,
            &format!(
                "/api/v2/runs/{}/timeline?scope=run",
                corpus["run_id"].as_str().expect("run")
            ),
        )
        .json();
        assert!(
            timeline["spans"][0]["ended_at"].is_null(),
            "{kind}: {timeline}"
        );
    }
}

/// A member's heartbeat is served from wherever the engine that recorded the run
/// kept it. A run recorded before liveness moved out of the journal carries its
/// `member-heartbeat` records, and its timeline goes on listing them; the same
/// run recorded since carries none and a `<run>/liveness.json`, and its timeline
/// serves every other record without them. Each run's liveness is the engine's
/// own word for it, on the run's status and on its row, and the beat kept
/// beside the journal is one that word counts: the run whose last journalled
/// record is days old reads as driven because its member was heard from just
/// now, where its journalled twin reads as parked.
#[test]
fn a_run_with_journalled_heartbeats_and_one_with_its_liveness_beside_the_journal_both_serve_their_timeline_and_liveness(
) {
    let journalled = fixture_run::recorded_timeline();
    let run = journalled["run_id"].as_str().expect("run").to_owned();
    let beside = format!("{run}-liveness");
    let serving = Serving::start(|root| {
        fixture_run::write_recorded_timeline(root);
        let mut corpus = journalled.clone();
        corpus["run_id"] = json!(beside);
        corpus["launch"]["run_id"] = json!(beside);
        let records = corpus["records"].as_array_mut().expect("records");
        let beats: Vec<Value> = records
            .iter()
            .filter(|record| record["kind"] == "member-heartbeat")
            .cloned()
            .collect();
        records.retain(|record| record["kind"] != "member-heartbeat");
        let dir = fixture_run::write_recorded_timeline_corpus(root, &corpus);
        // The engine's `<run>/liveness.json`: one entry per member, keyed as the
        // beats it replaces were labelled, stamped as a beat just now — to the
        // millisecond, the one stamp the engine reads.
        let now = time::OffsetDateTime::now_utc()
            .format(time::macros::format_description!(
                "[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:3]Z"
            ))
            .expect("an instant");
        let mut members: Vec<Value> = beats
            .iter()
            .map(|beat| {
                json!({
                    "node": beat["labels"]["node"],
                    "graph_run": beat["labels"]["run_id"],
                    "member": beat["labels"]["member"],
                    "last_heartbeat_at": now,
                })
            })
            .collect();
        members.dedup();
        fs::write(
            dir.join("liveness.json"),
            serde_json::to_string_pretty(&json!({ "schema_version": 1, "members": members }))
                .expect("the liveness document"),
        )
        .expect("the run's liveness");
    });
    let timeline = |id: &str| {
        let response = http::get(
            serving.address,
            &format!("/api/v2/runs/{id}/timeline?scope=run"),
        );
        assert_eq!(response.status, 200, "{id}: {}", response.body);
        events_on(&response.json())
    };
    let kinds = |events: &[Value]| -> Vec<String> {
        events
            .iter()
            .map(|event| event["kind"].as_str().expect("a kind").to_owned())
            .collect()
    };
    let with_beats = timeline(&run);
    let without_beats = timeline(&beside);
    let heartbeat = |kind: &String| kind == "member-heartbeat";
    assert_eq!(
        kinds(&with_beats)
            .iter()
            .filter(|kind| heartbeat(kind))
            .count(),
        2,
        "the journalled run's timeline lists its beats: {with_beats:?}"
    );
    assert!(
        !kinds(&without_beats).iter().any(heartbeat),
        "{without_beats:?}"
    );
    assert_eq!(
        kinds(&without_beats),
        kinds(&with_beats)
            .into_iter()
            .filter(|kind| !heartbeat(kind))
            .collect::<Vec<_>>(),
        "the run without beats serves every other record"
    );

    let status = |id: &str| {
        let response = http::get(serving.address, &format!("/api/v2/runs/{id}/status"));
        assert_eq!(response.status, 200, "{id}: {}", response.body);
        response.json()["liveness"].clone()
    };
    let rows = http::get(serving.address, "/api/v2/runs?include_settled=true").json();
    let row = |id: &str| {
        rows["runs"]
            .as_array()
            .expect("runs")
            .iter()
            .find(|row| row["run_id"] == id)
            .unwrap_or_else(|| panic!("no row for {id}: {rows}"))["liveness"]
            .clone()
    };
    assert_eq!(status(&run), json!("PARKED"));
    assert_eq!(row(&run), json!("PARKED"), "{rows}");
    assert_eq!(status(&beside), json!("ACTIVE"));
    assert_eq!(row(&beside), json!("ACTIVE"), "{rows}");
}

#[test]
fn record_panels_serve_every_payload_field_but_the_empty_ones_and_the_session_token() {
    let original = fixture_run::recorded_timeline();
    let serving = Serving::start(|root| {
        fixture_run::write_recorded_timeline(root);
        fixture_run::write_lanes(root, fixture_run::LANES_RUN_ID);
        let current: oneagentgraph::event::MemberDied = serde_json::from_value(json!({
            "rule":"process-exited", "cause":"exited", "detail":"process exited 1", "exit_code":1
        }))
        .expect("the producer's typed failure payload");
        fixture_run::append_relayed_on(
            &root.join(fixture_run::LANES_RUN_ID),
            "current-member-failure",
            "member-died",
            json!({"run_id":fixture_run::LANES_RUN_ID,"node":fixture_run::DIED_NODE_ID,"member":"worker"}),
            serde_json::to_value(current).expect("failure payload"),
        );

        for kind in ["run-stopped", "host-shutdown", "driver-exited"] {
            fixture_run::write_recorded_timeline_corpus(
                root,
                &fixture_run::recorded_termination(kind),
            );
        }
    });
    let run = original["run_id"].as_str().expect("run");
    let mut events = Vec::new();
    // Every event names its record, and serves every key of that record's
    // payload under the record's own wire key, as the record carried it, but a
    // value that says nothing and a vcs session's token.
    let mut withheld = 0;
    let mut read = 0;
    for id in [
        run.to_owned(),
        fixture_run::LANES_RUN_ID.to_owned(),
        format!("{run}-run-stopped"),
        format!("{run}-host-shutdown"),
        format!("{run}-driver-exited"),
    ] {
        let served = events_on(
            &http::get(
                serving.address,
                &format!("/api/v2/runs/{id}/timeline?scope=run"),
            )
            .json(),
        );
        let view = onepipeline::views::RunView::open(&onepipeline::views::RunPaths::under(
            &serving.runs_root(),
            &id,
        ))
        .expect("the recorded run reads");
        let records: std::collections::HashMap<String, &onepipeline::event::Envelope> = view
            .events
            .iter()
            .map(|event| (format!("{}.{}", event.stream, event.seq), event))
            .collect();
        for event in &served {
            let Some(record) = event["record_id"].as_str().and_then(|id| records.get(id)) else {
                continue;
            };
            read += 1;
            let mut expected = serde_json::Map::new();
            for (key, value) in &record.payload {
                if record.source == onepipeline::event::Source::Vcs && key == "token" {
                    withheld += 1;
                    continue;
                }
                if value.is_null() || value == "" || value == &json!([]) || value == &json!({}) {
                    continue;
                }
                expected.insert(key.clone(), value.clone());
            }
            match event.get("fields") {
                Some(fields) => assert_eq!(fields, &Value::Object(expected), "{id}: {event}"),
                None => assert!(
                    expected.is_empty(),
                    "{id}: {event} served no fields for {expected:?}"
                ),
            }
        }
        events.extend(served);
    }
    assert!(read > 0, "no event named a record");
    assert!(
        withheld > 0,
        "the recorded runs carry no session token to withhold"
    );
    // The facts each kind's panel used to select are among them, under their
    // wire keys, wherever the record carried them.
    let cases: &[(&str, &[&str])] = &[
        (
            "edit-committed",
            &["author", "operations", "operation_kinds"],
        ),
        ("planner-replied", &["author", "completion", "reason"]),
        ("node-dispatched", &["attempt", "persona"]),
        ("session-opened", &["branch", "base"]),
        ("session-closed", &["branch"]),
        ("gate-run", &["gate", "verdict", "seconds"]),
        ("graph-started", &["name", "graph"]),
        ("graph-settled", &["exit_code"]),
        ("member-started", &["runner", "engine"]),
        ("member-settled", &["verdict", "completion_reason"]),
        ("member-died", &["reason"]),
        ("turn-started", &["turn", "role"]),
        ("turn-completed", &["turn", "role"]),
        ("turn-message", &["turn", "role", "text"]),
        ("node-settled", &["status", "outcome", "detail"]),
        ("completion-requested", &["reason"]),
        ("run-stopped", &["owner", "forced"]),
        ("host-shutdown", &["scope", "owner", "teardown"]),
        ("driver-exited", &["settlement"]),
    ];
    for &(kind, expected) in cases {
        let event = events
            .iter()
            .find(|e| {
                e["kind"] == kind
                    && (kind != "member-died" || e["stream"] != "current-member-failure")
            })
            .unwrap_or_else(|| panic!("no {kind}"));
        let fields = event["fields"]
            .as_object()
            .unwrap_or_else(|| panic!("no fields on {kind}: {event}"));
        for key in expected {
            assert!(fields.contains_key(*key), "{kind} serves no {key}: {event}");
        }
    }
    let current = events
        .iter()
        .find(|e| e["stream"] == "current-member-failure")
        .expect("current failure");
    assert_eq!(
        current["fields"],
        json!({"rule":"process-exited","cause":"exited","detail":"process exited 1","exit_code":1})
    );
    let opened = events
        .iter()
        .find(|e| e["kind"] == "session-opened")
        .expect("a session opened");
    assert!(opened["fields"].get("token").is_none(), "{opened}");
    let activity = events
        .iter()
        .find(|e| e["kind"] == "turn-activity")
        .expect("tool call");
    assert_eq!(activity["fields"]["name"], "command_execution");
}

#[test]
fn harness_timeline_metadata_uses_typed_records_and_recovers_from_unreadable_bounds() {
    use oneharness_core::domain::history::{HistoryLine, HistoryRunRecord, HistoryShowEntry};
    #[derive(Clone, Copy, Debug)]
    enum Case {
        Closed,
        NoEnd,
        Missing,
        Malformed,
        Oversized,
        BadStart,
        BadEnd,
        BadTimes,
        Backwards,
    }
    const START: &str = "2026-08-07T12:00:03Z";
    const END: &str = "2026-08-07T12:00:12Z";
    for case in [
        Case::Closed,
        Case::NoEnd,
        Case::Missing,
        Case::Malformed,
        Case::Oversized,
        Case::BadStart,
        Case::BadEnd,
        Case::BadTimes,
        Case::Backwards,
    ] {
        let (workspace, root) = fixture_run::workspace();
        fixture_run::write(&root, fixture_run::RUN_ID);
        let recorded = launched_session(
            &workspace.path().join("history"),
            &root,
            fixture_run::RUN_ID,
            node_launch(fixture_run::NODE_ID),
            "metadata recovery",
            "the recorded transcript",
        );
        let mut record = oneharness_core::io::history::read_session_display(&recorded.path)
            .expect("producer's session")
            .into_iter()
            .find_map(|entry| match entry {
                HistoryShowEntry::Record(record) => Some(record),
                _ => None,
            })
            .expect("producer's record");
        record.timestamp = START.to_owned();
        record.started_at = Some(START.to_owned());
        record.finished_at = Some(END.to_owned());
        record.duration_ms = Some(9000);
        record.model_ms = Some(9000);
        record.tool_ms = Some(0);
        record.observed_tool_ms = None;
        record.time_to_first_token_ms = None;
        match case {
            Case::NoEnd => {
                record.started_at = None;
                record.finished_at = None;
                record.model_ms = None;
                record.tool_ms = None;
            }
            Case::Oversized => record.text = Some("x".repeat(70 * 1024)),
            Case::BadStart => record.started_at = Some("invalid start".to_owned()),
            Case::BadEnd => record.finished_at = Some("invalid end".to_owned()),
            Case::BadTimes => {
                record.timestamp = "invalid timestamp".to_owned();
                record.started_at = Some("invalid start".to_owned());
            }
            Case::Backwards => record.finished_at = Some("2026-08-07T12:00:02Z".to_owned()),
            Case::Closed | Case::Missing | Case::Malformed => {}
        }
        let line = HistoryLine::Run(HistoryRunRecord::from_record(&record));
        fs::write(
            &recorded.path,
            format!(
                "{}\n",
                serde_json::to_string(&line).expect("producer's wire format")
            ),
        )
        .expect("recorded metadata");
        match case {
            Case::Missing => fs::remove_file(&recorded.path).expect("swept history"),
            Case::Malformed => {
                fs::write(&recorded.path, "{broken history\n").expect("corrupted history")
            }
            _ => {}
        }
        let serving = Serving::start_in(workspace, &[]);
        let pointers = http::get(
            serving.address,
            &format!("/api/v2/runs/{}/agents", fixture_run::RUN_ID),
        )
        .json();
        let pointer_start = &pointers["sessions"][0]["runs"][0]["started"];
        assert!(pointer_start.is_string(), "{case:?}: {pointers}");
        let started = if matches!(case, Case::Missing | Case::Malformed | Case::BadTimes) {
            pointer_start.clone()
        } else {
            json!(START)
        };
        let closed = matches!(case, Case::Closed | Case::BadStart | Case::Oversized);
        for query in [
            "scope=run".to_owned(),
            format!("scope=node&node={}", fixture_run::NODE_ID),
        ] {
            let response = http::get(
                serving.address,
                &format!("/api/v2/runs/{}/timeline?{query}", fixture_run::RUN_ID),
            );
            assert_eq!(response.status, 200, "{case:?}: {}", response.body);
            let timeline = response.json();
            let span = timeline["spans"]
                .as_array()
                .expect("spans")
                .iter()
                .find(|span| span["harness_scope"] == "node")
                .expect("recorded harness");
            assert_eq!(span["started_at"], started, "{case:?}: {span}");
            assert_eq!(
                span["ended_at"],
                if closed { json!(END) } else { started.clone() },
                "{case:?}: {span}"
            );
            assert_eq!(
                span["status"],
                if closed { "done" } else { "no-recorded-end" },
                "{case:?}: {span}"
            );
            assert_eq!(span["reference"]["value"], recorded.history_id);
        }
    }
}

/// The channel routes and the attestation route are gone with the browser
/// controls that were their only client: each is a path no route owns, answered
/// the error contract's `404 no_such_route` for a run that is there, and the
/// `channel` subscription view is an unknown one, `400 invalid_subscription`.
/// Nothing any of them asked for reaches the run.
#[test]
fn the_channel_and_attest_routes_are_paths_no_route_owns() {
    let serving = Serving::start(|root| {
        fixture_run::write_live(root, fixture_run::RUN_ID);
    });
    let run = fixture_run::RUN_ID;
    let journal = serving.run_dir(run).join("events.jsonl");
    let before = fs::read_to_string(&journal).expect("the run's journal");
    for (method, suffix, body) in [
        ("GET", "channel", ""),
        ("POST", "channel/next", ""),
        (
            "POST",
            "channel/reply",
            r#"{"version":3,"commands":[{"op":"finding","message":"which way?","blocking":true}]}"#,
        ),
        (
            "POST",
            "channel/surface",
            r#"{"kind":"finding","message":"the gate is red"}"#,
        ),
        (
            "POST",
            "attest",
            &json!({ "reference": fixture_run::SIGNOFF_NODE_ID }).to_string(),
        ),
    ] {
        let path = format!("/api/v2/runs/{run}/{suffix}");
        let answer = if method == "GET" {
            http::get(serving.address, &path)
        } else {
            http::post(serving.address, &path, body)
        };
        assert_eq!(answer.status, 404, "{method} {path}: {}", answer.body);
        assert_eq!(
            answer.json()["error"]["code"],
            json!("no_such_route"),
            "{method} {path}: {}",
            answer.body
        );
    }
    let subscribed = http::post(
        serving.address,
        "/api/v2/subscriptions",
        &json!({ "view": { "type": "channel", "run_id": run } }).to_string(),
    );
    assert_eq!(subscribed.status, 400, "{}", subscribed.body);
    let refused = subscribed.json();
    assert_eq!(
        refused["error"]["code"],
        json!("invalid_subscription"),
        "{refused}"
    );
    assert!(
        refused["error"]["message"]
            .as_str()
            .is_some_and(|said| said.contains("\"channel\"")),
        "the refusal names the view it does not know: {refused}"
    );
    assert_eq!(
        fs::read_to_string(&journal).expect("the run's journal"),
        before,
        "a removed route wrote to the run"
    );
    let status = http::get(serving.address, &format!("/api/v2/runs/{run}/status")).json();
    assert_ne!(
        status["node_status"][fixture_run::SIGNOFF_NODE_ID],
        json!("done"),
        "a removed route attested the ready action: {status}"
    );
}

#[test]
fn browser_supervision_is_removed_and_shutdown_is_host_only() {
    let serving = Serving::start_as(
        |root| {
            fixture_run::write(root, fixture_run::RUN_ID);
            fixture_run::write(root, fixture_run::OTHER_RUN_ID);
        },
        fixture_run::SESSION,
    );
    for suffix in ["watch", "adopt", "shutdown"] {
        let path = format!("/api/v2/runs/{}/{suffix}", fixture_run::RUN_ID);
        let answer = if suffix == "watch" {
            http::get(serving.address, &path)
        } else {
            http::post(serving.address, &path, "")
        };
        assert_eq!(answer.status, 404, "{}", answer.body);
        let error = answer.json();
        assert_eq!(error["error"]["code"], json!("removed_route"));
        assert!(error["error"]["message"].as_str().unwrap().contains(&path));
        assert!(error["error"]["message"]
            .as_str()
            .unwrap()
            .contains(env!("CARGO_PKG_VERSION")));
    }
    for scope in [
        json!("mine"),
        json!("run"),
        json!({"run": fixture_run::RUN_ID}),
        json!({"scope":"run", "run":fixture_run::RUN_ID}),
        json!("unknown"),
        json!(null),
        json!(false),
        json!(0),
        json!([]),
    ] {
        let answer = http::post(
            serving.address,
            "/api/v2/shutdown",
            &json!({"scope": scope}).to_string(),
        );
        assert_eq!(answer.status, 400, "{}", answer.body);
        assert_eq!(
            answer.json()["error"]["code"],
            json!("removed_shutdown_scope")
        );
        assert!(answer.json()["error"]["message"]
            .as_str()
            .unwrap()
            .contains(&scope.to_string()));
    }
    let unwatched = http::get(serving.address, "/api/v2/unwatched");
    assert_eq!(unwatched.status, 200, "{}", unwatched.body);
    assert!(unwatched.json()["reported"].is_array());
    let host = http::post(
        serving.address,
        "/api/v2/shutdown",
        r#"{"scope":"host", "grace":0}"#,
    );
    assert_eq!(host.status, 200, "{}", host.body);
    assert_eq!(host.json()["scope"], json!("host"));
    assert!(host.json()["runs"].is_array());
}

/// The processes the process `pid` started that are still its children, as the
/// kernel lists them under each of its threads.
#[cfg(target_os = "linux")]
fn children_of(pid: u32) -> Vec<u32> {
    let mut children = Vec::new();
    for task in fs::read_dir(format!("/proc/{pid}/task")).expect("the server's threads") {
        // A thread that ended after the listing has no children left to list.
        let listed =
            fs::read_to_string(task.expect("a thread").path().join("children")).unwrap_or_default();
        children.extend(listed.split_whitespace().map(|child| {
            child
                .parse::<u32>()
                .expect("the kernel lists children as pids")
        }));
    }
    children
}

/// No route this server answers starts, adopts or drives a run — the removed
/// adopt and watch routes included — so a driver's teardown, observer graph
/// and all, is never this process's to run.
///
/// The run under test is the one a driver takes over at once: undriven, its
/// recorded driver proved gone, launched from a directory on this host, its one
/// human action ready. Every route the contract declares is asked about it, the
/// writes with bodies a client could send, and then the server is asked to
/// stop it and to shut the host down. Had any of those started a driver, the
/// launch record would name a new pid and count an adoption, the journal would
/// carry `driver-adopted`, its liveness would read `ACTIVE` — and on Linux, the
/// driver would be this server's child.
#[cfg(unix)]
#[test]
fn no_route_starts_adopts_or_drives_a_run() {
    use onepipeline_ui::contract::routes;

    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    let run = fixture_run::RUN_ID;
    fixture_run::write_awaiting_attestation(&root, run, &dir);
    let serving = Serving::start_in_as(workspace, fixture_run::SESSION);
    let launch = |serving: &Serving| -> Value {
        serde_json::from_str(
            &fs::read_to_string(serving.run_dir(run).join("launch.json"))
                .expect("the launch record"),
        )
        .expect("the launch record parses")
    };
    let recorded = launch(&serving);
    let undriven = |serving: &Serving, after: &str| {
        let now = launch(serving);
        assert_eq!(
            (&now["pid"], &now["host"], &now["adoptions"]),
            (&recorded["pid"], &recorded["host"], &recorded["adoptions"]),
            "after {after}, a driver claimed the run: {now}"
        );
        let status = http::get(serving.address, &format!("/api/v2/runs/{run}/status"));
        assert_eq!(status.status, 200, "{}", status.body);
        assert_ne!(
            status.json()["liveness"],
            json!("ACTIVE"),
            "after {after}, something is driving the run: {}",
            status.body
        );
        let timeline = http::get(
            serving.address,
            &format!("/api/v2/runs/{run}/timeline?scope=run"),
        )
        .json();
        assert!(
            !events_on(&timeline)
                .iter()
                .any(|event| event["kind"] == json!("driver-adopted")),
            "after {after}, a driver adopted the run: {timeline}"
        );
        #[cfg(target_os = "linux")]
        assert_eq!(
            children_of(serving.pid()),
            Vec::<u32>::new(),
            "after {after}, the server has started a process"
        );
    };
    undriven(&serving, "nothing");

    // The removed supervision routes: refused, and nothing started behind them.
    for (suffix, adopt) in [("adopt", true), ("watch", false)] {
        let path = format!("/api/v2/runs/{run}/{suffix}");
        let answer = if adopt {
            http::post(serving.address, &path, r#"{"attach":true}"#)
        } else {
            http::get(serving.address, &path)
        };
        assert_eq!(answer.status, 404, "{path}: {}", answer.body);
        assert_eq!(answer.json()["error"]["code"], json!("removed_route"));
        undriven(&serving, &path);
    }

    // Every route the contract declares, but the two that end something, which
    // are asked last. A body a client could send to each write.
    let project = encoded(fixture_run::PLAN_PROJECT);
    for route in routes::TABLE {
        if [routes::RUN_STOP, routes::SHUTDOWN].contains(&route.path) {
            continue;
        }
        let path = route
            .path
            .replace("{run}", run)
            .replace("{project}", &project)
            .replace("{node}", fixture_run::APPROVAL_NODE_ID)
            .replace("{id}", fixture_run::CONVERSATION_ID)
            .replace("{subscription}", "00000000-0000-4000-8000-000000000000");
        let asked = format!("{} {path}", route.method.as_str());
        match route.method {
            routes::Method::Get if route.path == routes::EVENTS => {
                let mut stream = http::stream(serving.address, &path, None);
                assert!(
                    stream.frame_within(DRIVER_PATIENCE).is_some(),
                    "{asked} opened"
                );
            }
            routes::Method::Get => {
                let path = if route.path == routes::RUN_TIMELINE
                    || route.path == routes::RUN_TIMELINE_EVENTS
                {
                    format!("{path}?scope=run")
                } else if route.path == routes::RUN_TIMELINE_NODE_STREAM {
                    format!("{path}?scope=node&node={}", fixture_run::APPROVAL_NODE_ID)
                } else {
                    path
                };
                http::get(serving.address, &path);
            }
            routes::Method::Post => {
                let body = if route.path == routes::SUBSCRIPTIONS {
                    json!({ "run": run }).to_string()
                } else {
                    "{}".to_owned()
                };
                http::post(serving.address, &path, &body);
            }
            routes::Method::Delete => {
                http::delete(serving.address, &path);
            }
            // The mounted router's own list of what it answers for: reading it
            // asks nothing outside this host.
            routes::Method::Any => {
                http::get(serving.address, &path.replace("...", "units"));
            }
        }
        undriven(&serving, &asked);
    }

    // Stopping the run and shutting the host down end things; neither drives.
    let stop = http::post(serving.address, &format!("/api/v2/runs/{run}/stop"), "{}");
    assert!(stop.status < 500, "{}", stop.body);
    undriven(&serving, "the stop");
    let host = http::post(
        serving.address,
        "/api/v2/shutdown",
        r#"{"scope":"host", "grace":0}"#,
    );
    assert_eq!(host.status, 200, "{}", host.body);
    undriven(&serving, "the host shutdown");
}

#[cfg(unix)]
fn write_closing_harness_standin(dir: &Path, log: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let standin = dir.join("closing-harness");
    fs::write(
        &standin,
        format!(
            "#!/bin/sh\nprintf '%s %s\\n' \"$0\" \"$*\" >> {:?}\n\
             printf 'the dispatch wrote this\\n' > work-$$.txt\n\
             git add work-$$.txt && git commit -q -m 'feat: ship the service' \
             -m 'Closes #7' >&2 || exit 1\n\
             printf '{{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\
             \"result\":\"done\",\"session_id\":\"standin\"}}\\n'\n",
            log.display().to_string()
        ),
    )
    .expect("the closing harness stand-in");
    // Owner-only: the pinned CLI starts this journey's dispatch as this user.
    fs::set_permissions(&standin, std::fs::Permissions::from_mode(0o700))
        .expect("chmod the closing harness stand-in");
    standin
}

// llmlint: ignore-block[expensive_tests_stay_behind_their_own_edge] this retained read journey produces records with the pinned engine CLI already provisioned by this tier, then queries the real API. It has no additional host prerequisite or reusable expensive setup needing another project edge.
#[cfg(unix)]
#[test]
fn a_landing_an_adopted_run_makes_moves_the_card_of_the_issue_it_closes() {
    let (workspace, root) = fixture_run::workspace();
    let dir = workspace.path().to_path_buf();
    let repos = scratch_repo::seed_boundary(&dir);
    let service = &repos.private;
    let log = dir.join("harness.log");
    // llmlint: ignore-block[e2e_not_mocked] the harness program is the one process this journey stands in for, on the terms `write_harness_standin` states. The launch, the engine's attest, the pinned CLI driver, the linked `onevcs` cutting and landing the session over real git, and the linked store reading and writing the loopback board over HTTP are all real; the stand-in only commits what an agent would.
    let standin = write_closing_harness_standin(&dir, &log);
    // llmlint: ignore-end[e2e_not_mocked]
    write_extending_config(&dir, &standin);
    let graph = write_node_scope_graph(&dir);

    fixture_run::configure_local_md_store(&dir);
    let approval = create_store_task(
        &dir,
        "Approve the change",
        onetaskgraph_core::Body::plain("Approve the change."),
        &[
            ("onepipeline.id", json!(fixture_run::APPROVAL_NODE_ID)),
            ("onepipeline.kind", json!("human")),
        ],
        &[],
    );
    let node = "ship";
    create_store_task(
        &dir,
        "feat: ship the service",
        onetaskgraph_core::Body::plain(
            "## What\nShip the service.\n\n## Why\nIssue 7 asks for it.\n\n\
             ## Acceptance criteria\n- The service is shipped.",
        ),
        &[
            ("onepipeline.id", json!(node)),
            ("onepipeline.persona", json!("engineer")),
            ("onepipeline.repo", json!(service.alias)),
        ],
        &[&approval],
    );
    let open = |number: u64| {
        seeded_issue(
            number,
            &format!("issue {number}"),
            json!({}),
            ("Todo", "OPEN", None),
            None,
        )
    };
    let board = crate::github_board::GitHubBoard::start_seeded(
        &dir,
        &json!({
            "repository": "owner/service",
            "options": CLOSURE_BOARD_OPTIONS,
            "issues": {"seven": open(7), "nine": open(9)},
        }),
    );
    // The plan source the store tasks above were written to, beside the board.
    let local_md = fs::read_to_string(dir.join("onetaskgraph.yaml"))
        .expect("the plan source's configuration")
        .strip_prefix("sources:\n")
        .expect("a sources mapping")
        .to_owned();
    fs::write(
        dir.join("onetaskgraph.yaml"),
        closure_board_config(&board, &local_md),
    )
    .expect("the store configuration");
    let before = board.state();

    let state = dir.join("state");
    let onevcs_home = dir.join(crate::serving::ONEVCS_HOME_DIR);
    let environment: Vec<(&str, String)> = vec![
        ("CACHE_BOARD_TOKEN", board.token.clone()),
        ("ONEPIPELINE_PROJECT_DIR", dir.display().to_string()),
        ("XDG_STATE_HOME", state.display().to_string()),
        // The store's user layer: this workspace's own, empty, so the sources a
        // landing's closures ask are the launch directory's and no host's.
        ("XDG_CONFIG_HOME", dir.join("config").display().to_string()),
        (
            scratch_repo::GIT_CONFIG_ENV,
            service.gitconfig.display().to_string(),
        ),
        (onevcs::branches::PREFIX_ENV, String::new()),
        (
            scratch_repo::GH_ENV,
            repos.refusing_gh.display().to_string(),
        ),
    ];
    let inherited = inherited_engine_variables();
    let mut launch = std::process::Command::new(sibling::binary());
    for name in &inherited {
        launch.env_remove(name);
    }
    let launched = launch
        .args([
            "start",
            &format!(
                "{}:{}",
                fixture_run::LOCAL_MD_SOURCE,
                fixture_run::LOCAL_MD_PROJECT
            ),
            "--detach",
        ])
        .current_dir(&dir)
        .envs(environment.iter().map(|(name, value)| (name, value)))
        .env(crate::serving::ONEVCS_HOME_ENV, &onevcs_home)
        .env(onepipeline_ui::store::RUNS_DIR_ENV, &root)
        .env(onepipeline_ui::cli::SESSION_ENV, fixture_run::SESSION)
        .env(NODE_GRAPH_ENV, &graph)
        .env(
            onepipeline_ui::store::GRAPH_RECORDS_ENV,
            fixture_run::graph_records_for(&root),
        )
        .output()
        .expect("launch the plan");
    assert!(
        launched.status.success(),
        "{}",
        String::from_utf8_lossy(&launched.stderr)
    );
    let run = started_and_let_go(&root, &launched.stdout);

    let serving = Serving::start_in_as_with_env_removing(
        workspace,
        fixture_run::SESSION,
        &environment
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect::<Vec<_>>(),
        &inherited,
    );
    let detail_path = format!("/api/v2/runs/{run}");
    let detail = || http::get(serving.address, &detail_path).json();
    // Stopped before its node landed: the launch dispatched nothing, and the board
    // is as it was seeded.
    assert_eq!(
        detail()["graph"]["node_status"][node],
        json!("blocked"),
        "{}",
        detail()["graph"]
    );
    assert!(!log.exists(), "the launch dispatched the node");

    engine_attest(&serving.runs_root(), &run, fixture_run::APPROVAL_NODE_ID)
        .expect("the engine attests the ready action");
    let pid = serving.drive_fixture(run.as_str());
    let driver = RetainedDriver(pid);
    eventually("the adopted run's node settled", || {
        matches!(
            detail()["graph"]["node_status"][node].as_str(),
            Some("done" | "failed")
        )
    });
    let journal = root.join(&run).join("events.jsonl");
    let closures = || -> Vec<Value> {
        fs::read_to_string(&journal)
            .expect("the run's journal")
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).expect("a journal record"))
            .filter(|record| {
                record["source"] == json!("pipeline") && record["kind"] == json!("landing-closures")
            })
            .collect()
    };
    eventually("the landing's closures were recorded", || {
        !closures().is_empty()
    });
    eventually("the adopted run settled", || {
        detail()["run"]["state"] == json!("settled")
    });
    eventually("the adopted engine let go", || !process_is_live(pid));
    drop(driver);
    let settled = detail();
    assert_eq!(
        settled["graph"]["node_results"][node]["outcome"],
        json!("merged"),
        "{}",
        settled["graph"]
    );

    // Issue 7's card is `Done` and its issue closed as completed; issue 9 is as
    // it was seeded.
    let after = board.state();
    let held = |state: &Value, name: &str| {
        let issue = &state["issues"][name];
        (
            issue["status"].clone(),
            issue["state"].clone(),
            issue["reason"].clone(),
        )
    };
    assert_eq!(
        held(&after, "seven"),
        (json!("Done"), json!("CLOSED"), json!("COMPLETED")),
        "{after}"
    );
    assert_eq!(after["issues"]["nine"], before["issues"]["nine"], "{after}");
    // Read by repository and number: nothing read the board's items or searched.
    let requests = after["requests"]
        .as_array()
        .expect("the board's request log");
    assert!(!requests.is_empty(), "the store asked the board nothing");
    for request in requests {
        let query = request["query"].as_str().expect("a query");
        assert!(
            !query.contains("items(") && !query.contains("search("),
            "a request read the board's items or searched: {request}"
        );
    }

    // One record of the store's closures, naming the commit the node landed at.
    let landed = on_origin(service, &["rev-parse", scratch_repo::BASE_BRANCH]);
    assert!(
        landed.status.success(),
        "{}",
        String::from_utf8_lossy(&landed.stderr)
    );
    let landed = String::from_utf8_lossy(&landed.stdout).trim().to_owned();
    let records = closures();
    assert_eq!(records.len(), 1, "{records:#?}");
    let payload = &records[0]["payload"];
    assert_eq!(payload["commit"], json!(landed), "{payload}");
    assert_eq!(payload["node"], json!(node), "{payload}");
    assert_eq!(payload["closes"], json!(["owner/service#7"]), "{payload}");
    assert_eq!(payload["outcome"], json!("projected"), "{payload}");
    serving.stop_on(Stop::Terminate);
}
// llmlint: ignore-end[expensive_tests_stay_behind_their_own_edge]

/// A body served gzip-encoded, decoded.
fn gunzipped(body: &[u8]) -> Value {
    use std::io::Read;
    let mut text = String::new();
    flate2::read::GzDecoder::new(body)
        .read_to_string(&mut text)
        .expect("the body is gzip");
    serde_json::from_str(&text).expect("the body is JSON")
}

#[test]
fn a_response_is_gzip_encoded_exactly_when_the_request_takes_gzip() {
    let serving = two_runs();
    let path = "/api/v2/runs?include_settled=true";
    let plain = http::get_raw(serving.address, path);
    assert_eq!(plain.header("content-encoding"), None);
    let mut want: Value = serde_json::from_slice(&plain.body).expect("JSON");
    want["observed_at"] = Value::Null;

    // A browser's header: gzip among others. The body is the same document,
    // in fewer bytes, and says what it was served under.
    let encoded = http::get_raw_with(
        serving.address,
        path,
        &[("Accept-Encoding", "gzip, deflate, br, zstd")],
    );
    assert_eq!(encoded.status, 200);
    assert_eq!(encoded.header("content-encoding"), Some("gzip"));
    assert_eq!(encoded.header("vary"), Some("accept-encoding"));
    assert_eq!(encoded.header("content-type"), plain.header("content-type"));
    assert!(
        encoded.body.len() < plain.body.len(),
        "{} encoded bytes for {} plain ones",
        encoded.body.len(),
        plain.body.len()
    );
    let mut served = gunzipped(&encoded.body);
    served["observed_at"] = Value::Null;
    assert_eq!(served, want);
    // Gzip taken by weight, by its alias, or by the wildcard is taken alike.
    for taken in [
        "br;q=1.0, gzip;q=0.8",
        "gzip; Q=0.001",
        "x-gzip",
        "*",
        "br, *;q=0.5",
    ] {
        let encoded = http::get_raw_with(serving.address, path, &[("Accept-Encoding", taken)]);
        assert_eq!(encoded.status, 200, "{taken}");
        assert_eq!(encoded.header("content-encoding"), Some("gzip"), "{taken}");
        let mut served = gunzipped(&encoded.body);
        served["observed_at"] = Value::Null;
        assert_eq!(served, want, "{taken}");
    }

    // A request that refuses gzip, by name even where the wildcard takes
    // everything else, or names only what this server does not
    // speak, is served the body as it is.
    // A weight HTTP does not spell is no offer of gzip either.
    for refused in [
        "gzip;q=0, br",
        "br",
        "identity",
        "*;q=0",
        "*, gzip;q=0",
        "gzip;q=2",
        "gzip;q=nan",
    ] {
        let served = http::get_raw_with(serving.address, path, &[("Accept-Encoding", refused)]);
        assert_eq!(served.status, 200, "{refused}");
        assert_eq!(served.header("content-encoding"), None, "{refused}");
        assert_eq!(served.header("vary"), Some("accept-encoding"), "{refused}");
        let mut body: Value = serde_json::from_slice(&served.body).expect("plain JSON");
        body["observed_at"] = Value::Null;
        assert_eq!(body, want, "{refused}");
    }

    // An error is the error contract either way, encoded when asked.
    let missing = http::get_raw_with(
        serving.address,
        "/api/v2/runs/no-such-run",
        &[("Accept-Encoding", "gzip")],
    );
    assert_eq!(missing.status, 404);
    assert_eq!(missing.header("content-encoding"), Some("gzip"));
    assert!(gunzipped(&missing.body)["error"]["code"].is_string());

    // A response with no body is sent with none, encoded or not: a retired
    // subscription's 204 carries no gzip stream to decode.
    let subscribed = http::post(
        serving.address,
        "/api/v2/subscriptions",
        &json!({ "view": { "type": "sidebar" } }).to_string(),
    );
    assert_eq!(subscribed.status, 201);
    let subscription = subscribed.json()["subscription"]
        .as_str()
        .expect("an id")
        .to_owned();
    let retired = http::delete_raw_with(
        serving.address,
        &format!("/api/v2/subscriptions/{subscription}"),
        &[("Accept-Encoding", "gzip")],
    );
    assert_eq!(retired.status, 204);
    assert_eq!(retired.header("content-encoding"), None);
    assert!(retired.body.is_empty(), "{:?}", retired.body);
}

#[test]
fn check_visibility_records_reach_every_event_reading_and_the_node_checks() {
    let records: Vec<Value> = serde_json::from_str(include_str!(
        "../../apps/dag-ui-e2e/fixtures/check-visibility.json"
    ))
    .expect("the shared browser/API fixture");
    let serving = Serving::start(|root| {
        let dir = fixture_run::write_live(root, fixture_run::RUN_ID);
        for record in &records {
            let mut labels = json!({"run_id": fixture_run::RUN_ID, "node": fixture_run::NODE_ID});
            if record["kind"] == "change-check" {
                labels["significance"] = json!("attention");
            }
            fixture_run::append_relayed(
                &dir,
                record["source"].as_str().unwrap(),
                record["kind"].as_str().unwrap(),
                labels,
                record["payload"].clone(),
            );
        }
    });
    let base = format!("/api/v2/runs/{}", fixture_run::RUN_ID);
    for query in [
        String::new(),
        format!(
            "&filter={}",
            urlencode(r#"{"include":[{"significance":"attention"}]}"#)
        ),
    ] {
        for scope in [
            "scope=run".to_owned(),
            format!("scope=node&node={}", fixture_run::NODE_ID),
        ] {
            let response = http::get(serving.address, &format!("{base}/timeline?{scope}{query}"));
            assert_eq!(response.status, 200, "{}", response.body);
            let events = events_on(&response.json());
            for record in records
                .iter()
                .filter(|record| record["kind"] == "change-check")
            {
                let event = events
                    .iter()
                    .find(|event| event["review"]["name"] == record["payload"]["name"])
                    .unwrap_or_else(|| panic!("missing check: {events:?}"));
                assert_eq!(
                    event["review"]["requirement"],
                    json!(onepipeline::vocabulary::requirement_label(
                        record["payload"]["required"].as_bool().unwrap()
                    ))
                );
                assert_eq!(event["review"]["url"], record["payload"]["url"]);
            }
            if query.is_empty() {
                for record in records
                    .iter()
                    .filter(|record| record["kind"] == "planner-surface-queued")
                {
                    assert!(
                        events.iter().any(
                            |event| event["surface"]["message"] == record["payload"]["message"]
                        ),
                        "{events:?}"
                    );
                }
            }
        }
    }
    let only_attention = urlencode(r#"{"include":[{"significance":"attention"}]}"#);
    let mut stream = http::stream(
        serving.address,
        &format!(
            "/api/v2/events?run_id={}&filter={only_attention}",
            fixture_run::RUN_ID
        ),
        None,
    );
    assert_eq!(stream.status, 200);
    assert_eq!(stream.next_frame().expect("snapshot").event, "snapshot");
    fixture_run::append_relayed(
        &serving.run_dir(fixture_run::RUN_ID),
        "vcs",
        "change-check",
        json!({"run_id": fixture_run::RUN_ID, "node": fixture_run::NODE_ID, "significance": "attention"}),
        records[3]["payload"].clone(),
    );
    loop {
        let frame = stream
            .next_frame()
            .expect("attention movement is announced");
        if frame.event == "run.changed" {
            break;
        }
    }
    let detail = http::get(serving.address, &base).json();
    let checks = detail["node_details"][fixture_run::NODE_ID]["verification"]["checks"]
        .as_array()
        .expect("checks");
    for record in records
        .iter()
        .filter(|record| record["kind"] == "change-check")
    {
        let check = checks
            .iter()
            .find(|check| check["name"] == record["payload"]["name"])
            .expect("recorded check");
        assert_eq!(
            check["requirement"],
            json!(onepipeline::vocabulary::requirement_label(
                record["payload"]["required"].as_bool().unwrap()
            ))
        );
        assert_eq!(check["url"], record["payload"]["url"]);
    }
    let refused = http::get(
        serving.address,
        &format!(
            "{base}/timeline?scope=run&filter={}",
            urlencode(r#"{"include":[{"significance":"not-a-significance"}]}"#)
        ),
    );
    assert_eq!(refused.status, 422, "{}", refused.body);
}

/// The command-steps corpus, served: six `kind: command` nodes, one of them
/// guarded, and two refused live edits, one of them the run's plan-edit hook's.
fn command_steps() -> (Serving, String) {
    let corpus = fixture_run::command_steps();
    let run = corpus["run_id"]
        .as_str()
        .expect("the corpus's run")
        .to_owned();
    let serving = Serving::start(|root| {
        fixture_run::write_command_steps(root);
    });
    (serving, run)
}

/// The record `fields` a node's own timeline lists for `kind`, in order.
fn node_record_fields(serving: &Serving, run: &str, node: &str, kind: &str) -> Vec<Value> {
    let timeline = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/timeline?scope=node&node={node}"),
    );
    assert_eq!(timeline.status, 200, "{}", timeline.body);
    let timeline = timeline.json();
    timeline["spans"]
        .as_array()
        .expect("the node's spans")
        .iter()
        .flat_map(|span| span["events"].as_array().cloned().unwrap_or_default())
        .filter(|event| event["kind"] == kind)
        .map(|event| event["fields"].clone())
        .collect()
}

fn command_steps_detail(serving: &Serving, run: &str, query: &str) -> Value {
    let detail = http::get(serving.address, &format!("/api/v2/runs/{run}{query}"));
    assert_eq!(detail.status, 200, "{}", detail.body);
    detail.json()
}

/// A plan of command steps, as the engine journals one: every command node is
/// served as a `command` — never folded into an agent — with its argv, its
/// outcome and the log its last start named, on the run route and on each node's
/// own timeline, and every live edit the run refused is answered on the run route
/// in journal order, the plan-edit hook's refusal naming that hook.
#[test]
fn command_steps_and_a_refused_edit_are_served_as_the_engine_journalled_them() {
    let corpus = fixture_run::command_steps();
    let (serving, run) = command_steps();
    let detail = command_steps_detail(&serving, &run, "");
    let graph = &detail["graph"];

    let tasks: BTreeMap<String, Value> = graph["plan"]["tasks"]
        .as_array()
        .expect("the plan's tasks")
        .iter()
        .map(|task| (task["id"].as_str().expect("an id").to_owned(), task.clone()))
        .collect();
    assert_eq!(tasks.len(), 6, "{tasks:?}");
    for task in tasks.values() {
        assert_eq!(task["kind"], json!("command"), "{task}");
    }
    assert_eq!(
        tasks["build"]["command"],
        json!(["cargo", "build", "--release"])
    );
    assert!(
        tasks["build"].get("timeout_seconds").is_none(),
        "{}",
        tasks["build"]
    );
    assert_eq!(tasks["integration"]["timeout_seconds"], json!(30));

    let results = &graph["node_results"];
    let settled = [
        ("build", "done", None),
        ("docs", "done", None),
        ("lint", "failed", Some("command-failed")),
        ("integration", "failed", Some("command-timed-out")),
    ];
    for (node, status, outcome) in settled {
        let result = &results[node];
        assert_eq!(result["kind"], json!("command"), "{node}: {result}");
        assert_eq!(result["status"], json!(status), "{node}: {result}");
        assert_eq!(graph["node_status"][node], json!(status), "{node}");
        assert_eq!(
            result.get("outcome").cloned(),
            outcome.map(|word| json!(word)),
            "{node}"
        );
        let path = result["log"]["path"].as_str().expect("the log's path");
        assert!(
            Path::new(path).ends_with(Path::new(&run).join("commands").join(format!("{node}.log"))),
            "{node}: {path}"
        );

        // The node's own route: what it ran and where its output is, and how it
        // ended.
        let started = node_record_fields(&serving, &run, node, "command-started");
        assert_eq!(
            started.last().expect("a start")["command"],
            tasks[node]["command"],
            "{node}"
        );
        assert_eq!(
            started.last().expect("a start")["log"],
            json!(path),
            "{node}"
        );
        let settlement = node_record_fields(&serving, &run, node, "node-settled");
        assert_eq!(settlement.len(), 1, "{node}: {settlement:?}");
        assert_eq!(
            settlement[0].get("outcome").cloned(),
            outcome.map(|word| json!(word)),
            "{node}"
        );
    }

    // `build` started first on another host, whose log this run does not hold;
    // the log served is the one its last start named, here.
    let starts = node_record_fields(&serving, &run, "build", "command-started");
    assert_eq!(starts.len(), 2, "{starts:?}");
    assert_ne!(starts[0]["log"], results["build"]["log"]["path"]);
    assert_eq!(results["build"]["log"]["content"], corpus["logs"]["build"]);
    assert_eq!(results["build"]["log"]["truncated"], json!(false));
    assert_eq!(results["lint"]["log"]["content"], corpus["logs"]["lint"]);

    // A log past the bound is served as its end: the bound's worth of bytes, the
    // character the cut fell inside replaced rather than refused.
    let integration = &results["integration"]["log"];
    assert_eq!(integration["truncated"], json!(true));
    let tail = integration["content"].as_str().expect("the log's end");
    let said = corpus["logs"]["integration"].as_str().expect("the log");
    assert!(tail.ends_with(said), "{said:?}");
    assert!(
        tail.starts_with('\u{FFFD}'),
        "the cut fell inside a character"
    );
    let whole =
        fixture_run::command_steps_log(&corpus, "integration", &corpus["logs"]["integration"]);
    assert!(whole.len() > onepipeline_ui::payload::ARTIFACT_TAIL_BYTES);

    // A log the run no longer holds is its name alone, and a command that never
    // started has no log to name.
    let docs = results["docs"]["log"].as_object().expect("docs' log");
    assert_eq!(docs.keys().collect::<Vec<_>>(), vec!["path"], "{docs:?}");
    assert_eq!(tasks["package"]["command"], json!(["cargo", "package"]));
    assert!(
        results["package"].get("log").is_none(),
        "{}",
        results["package"]
    );
    assert!(node_record_fields(&serving, &run, "package", "command-started").is_empty());

    let ended = node_record_fields(&serving, &run, "integration", "command-exited");
    assert_eq!(ended[0]["ending"], json!("timed-out"), "{ended:?}");
    assert_eq!(ended[0]["duration_ms"], json!(30004), "{ended:?}");
    assert!(ended[0].get("exit_code").is_none(), "{ended:?}");
    let started = node_record_fields(&serving, &run, "integration", "command-started");
    assert_eq!(started[0]["timeout_seconds"], json!(30), "{started:?}");
    let started = node_record_fields(&serving, &run, "lint", "command-started");
    assert!(started[0].get("timeout_seconds").is_none(), "{started:?}");
    let ended = node_record_fields(&serving, &run, "lint", "command-exited");
    assert_eq!(ended[0]["exit_code"], json!(101), "{ended:?}");

    // Every refused edit, oldest first, each as its record carried it: the
    // typed refusal where the record carried one and no key where it did not.
    let hook = corpus["hook"].as_str().expect("the corpus's hook");
    let rejected = graph["rejected_edits"]
        .as_array()
        .expect("the refused edits");
    assert_eq!(rejected.len(), 2, "{rejected:?}");
    let declined = &rejected[0];
    assert_eq!(declined["command"]["op"], json!("decline"));
    assert_eq!(
        declined["refusal"],
        json!({ "kind": "blank-reason", "node": "lint" })
    );
    assert_eq!(declined["envelope"], json!(3));
    let edit = &rejected[1];
    assert_eq!(edit["author"], json!("planner"));
    assert_eq!(edit["command"]["op"], json!("add"));
    assert_eq!(edit["command"]["node"]["id"], json!("deploy"));
    assert_eq!(edit["envelope"], json!(4));
    assert_eq!(edit["index"], json!(0));
    assert!(edit.get("refusal").is_none(), "{edit}");
    let reason = edit["reason"].as_str().expect("the refusal's reason");
    assert!(
        reason.contains(&format!(
            "the plan-edit hook `{hook}` refused node 'deploy'"
        )),
        "{reason}"
    );
    assert!(
        declined["at"].as_str() < edit["at"].as_str(),
        "{rejected:?}"
    );

    // On the run's own timeline, each refusal lists who sent it and why.
    let timeline = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/timeline?scope=run"),
    )
    .json();
    let refusals: Vec<Value> = timeline["spans"]
        .as_array()
        .expect("the run's spans")
        .iter()
        .flat_map(|span| span["events"].as_array().cloned().unwrap_or_default())
        .filter(|event| event["kind"] == "edit-rejected")
        .map(|event| json!({ "author": event["fields"]["author"], "reason": event["fields"]["reason"] }))
        .collect();
    assert_eq!(
        refusals,
        rejected
            .iter()
            .map(|edit| json!({ "author": edit["author"], "reason": edit["reason"] }))
            .collect::<Vec<_>>()
    );

    // A filter narrows the events a response lists, never the run: a reader who
    // asked for no refusals is shown the same refused edits and command logs.
    let narrowed = command_steps_detail(
        &serving,
        &run,
        "?filter=%7B%22exclude%22%3A%5B%7B%22kind%22%3A%22edit-rejected%22%7D%2C%7B%22kind%22%3A%22command-*%22%7D%5D%7D",
    );
    assert_eq!(narrowed["graph"]["rejected_edits"], graph["rejected_edits"]);
    assert_eq!(narrowed["graph"]["node_results"], graph["node_results"]);
}

/// A node whose guard answered *not needed* is served as the engine settled it:
/// `done`, with outcome `not-needed` and the guard's detail, its command never
/// run — no log and no command records. The guard's own records are on the
/// node's timeline, and a filter that hides them changes nothing about how the
/// node stands. A plan's `guard` and `guard_timeout_seconds` are read without
/// error but not served: the wire's plan-task shape names neither.
#[test]
fn a_node_its_guard_found_not_needed_is_served_done_with_that_outcome() {
    let corpus = fixture_run::command_steps();
    let (serving, run) = command_steps();
    let detail = command_steps_detail(&serving, &run, "");
    let graph = &detail["graph"];
    let node = "changelog";

    let settled = corpus["records"]
        .as_array()
        .expect("the corpus's records")
        .iter()
        .find(|record| record["kind"] == "node-settled" && record["node"] == node)
        .expect("the corpus settles the guarded node");
    assert_eq!(graph["node_status"][node], json!("done"));
    let result = &graph["node_results"][node];
    assert_eq!(result["status"], json!("done"), "{result}");
    assert_eq!(result["outcome"], json!("not-needed"), "{result}");
    assert_eq!(result["detail"], settled["payload"]["detail"], "{result}");
    assert!(result.get("log").is_none(), "{result}");
    assert!(node_record_fields(&serving, &run, node, "command-started").is_empty());
    assert!(node_record_fields(&serving, &run, node, "command-exited").is_empty());

    assert_eq!(
        node_record_fields(&serving, &run, node, "guard-started").len(),
        1
    );
    assert_eq!(
        node_record_fields(&serving, &run, node, "guard-evaluated").len(),
        1
    );
    let settlement = node_record_fields(&serving, &run, node, "node-settled");
    assert_eq!(settlement.len(), 1, "{settlement:?}");
    assert_eq!(settlement[0]["status"], json!("done"), "{settlement:?}");
    assert_eq!(
        settlement[0]["outcome"],
        json!("not-needed"),
        "{settlement:?}"
    );

    let narrowed = command_steps_detail(
        &serving,
        &run,
        "?filter=%7B%22exclude%22%3A%5B%7B%22kind%22%3A%22guard-*%22%7D%5D%7D",
    );
    assert_eq!(narrowed["graph"]["node_status"], graph["node_status"]);
    assert_eq!(narrowed["graph"]["node_results"], graph["node_results"]);
}

/// A run that refused nothing is served no `rejected_edits` at all, and a
/// command log that is gone, or that a record names outside the run, is served
/// as its name alone: the route never reads a file a record points it at
/// elsewhere on the host.
#[test]
fn a_command_log_outside_the_run_or_gone_is_served_as_its_name_alone() {
    let corpus = fixture_run::command_steps();
    let run = corpus["run_id"]
        .as_str()
        .expect("the corpus's run")
        .to_owned();
    let outside = std::sync::Mutex::new(String::new());
    let serving = Serving::start(|root| {
        let dir = fixture_run::write_command_steps(root);
        fs::remove_file(dir.join("commands").join("lint.log")).expect("remove a log");
        let elsewhere = root
            .parent()
            .expect("the root's parent")
            .join("elsewhere.log");
        fs::write(&elsewhere, "a file the run never wrote\n").expect("a file elsewhere");
        let journal = dir.join("events.jsonl");
        let named = dir.join("commands/build.log").display().to_string();
        let text = fs::read_to_string(&journal).expect("the journal");
        let rewritten: String = text
            .lines()
            .filter(|line| !line.contains("\"edit-rejected\""))
            .map(|line| {
                format!(
                    "{}\n",
                    line.replace(
                        &serde_json::to_string(&named).expect("a path"),
                        &serde_json::to_string(&elsewhere.display().to_string()).expect("a path"),
                    )
                )
            })
            .collect();
        fs::write(&journal, rewritten).expect("the edited journal");
        *outside.lock().expect("the path") = elsewhere.display().to_string();
    });
    let detail = http::get(serving.address, &format!("/api/v2/runs/{run}")).json();
    let results = &detail["graph"]["node_results"];
    let outside = outside.lock().expect("the path").clone();
    assert_eq!(results["build"]["log"], json!({ "path": outside }));
    let lint = results["lint"]["log"].as_object().expect("lint's log");
    assert_eq!(lint.keys().collect::<Vec<_>>(), vec!["path"], "{lint:?}");
    assert_eq!(results["lint"]["outcome"], json!("command-failed"));
    assert!(
        detail["graph"].get("rejected_edits").is_none(),
        "{}",
        detail["graph"]
    );
    let integration = results["integration"]["log"]["content"]
        .as_str()
        .expect("integration's log");
    assert!(integration.ends_with(corpus["logs"]["integration"].as_str().expect("the log")));
}

/// The refusals run the browser tier serves, written by the browser fixture's own
/// generator (`apps/dag-ui-e2e/fixtures/runs.mjs`, `buildRefusalsRuns`) under
/// `root`, so the run these journeys read and the run the view renders are one set
/// of records. Every pipeline record it writes is then held to the linked engine's
/// schema for its kind when the server stops ([`Serving`]), and each refused
/// command to the engine's own `Command` here.
fn write_refusals_run(root: &Path) -> String {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR"));
    let script = format!(
        "import {{buildRefusalsRuns, REFUSALS_RUN}} from './apps/dag-ui-e2e/fixtures/runs.mjs'; \
         buildRefusalsRuns({}); process.stdout.write(REFUSALS_RUN);",
        serde_json::to_string(&root.display().to_string()).expect("a path")
    );
    let written = std::process::Command::new("node")
        .args(["--input-type=module", "--eval", &script])
        .current_dir(repo)
        .output()
        .expect("Node runs the browser fixture's refusals generator");
    assert!(
        written.status.success(),
        "{}",
        String::from_utf8_lossy(&written.stderr)
    );
    let run = String::from_utf8(written.stdout).expect("the run id");
    let journal = fs::read_to_string(root.join(&run).join("events.jsonl")).expect("the journal");
    for line in journal.lines() {
        let record: Value = serde_json::from_str(line).expect("a record");
        if record["kind"] == "edit-rejected" {
            let _: onepipeline::channel::Command =
                serde_json::from_value(record["payload"]["command"].clone())
                    .expect("the refused command is the engine's");
        }
    }
    run
}

/// A refused edit as onepipeline 0.116.1 records it, served under timeline schema
/// 17: its complete refusal opens through the artifact route by the kept file's
/// name, decoded and whole, every line kept; the record is listed on the run's own
/// span whatever node it names, and on that node's timeline by its label, beside
/// the surface raised for it at no node that names it as its `rejection`; and a
/// name the run never recorded, a kept file gone, or one that is not a JSON string
/// is `404`, never a body.
#[test]
fn a_refused_edits_complete_refusal_is_served_whole_by_the_kept_files_name() {
    let run = std::sync::Mutex::new(String::new());
    let serving = Serving::start(|root| {
        *run.lock().expect("the run") = write_refusals_run(root);
    });
    let run = run.lock().expect("the run").clone();
    let timeline = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/timeline?scope=run"),
    );
    assert_eq!(timeline.status, 200, "{}", timeline.body);
    let timeline = timeline.json();
    assert_eq!(
        timeline["timeline_schema_version"],
        json!(onepipeline_ui::contract::TIMELINE_SCHEMA_VERSION)
    );
    let own = timeline["spans"]
        .as_array()
        .expect("the spans")
        .iter()
        .find(|span| span["id"] == json!(format!("run.{run}")))
        .expect("the run's own span");
    let refused: Vec<&Value> = own["events"]
        .as_array()
        .expect("the run's events")
        .iter()
        .filter(|event| event["kind"] == "edit-rejected")
        .collect();
    // Every refusal the run made, the six naming a node among them.
    assert_eq!(refused.len(), 7, "{refused:#?}");
    let named: Vec<&str> = refused
        .iter()
        .filter_map(|event| event["node_id"].as_str())
        .collect();
    assert_eq!(
        named,
        vec!["review", "build", "ship", "ship", "ship", "ship"],
        "{refused:#?}"
    );

    let hook = refused[1];
    let reference = &hook["reference"];
    assert_eq!(reference["kind"], json!("refusal"), "{hook:#}");
    let name = reference["value"].as_str().expect("the kept file's name");
    assert!(!name.contains('/'), "{name}");
    let kept = hook["fields"]["full_reason"]
        .as_str()
        .expect("the record's own full_reason");
    assert_eq!(
        Path::new(kept).file_name().and_then(|file| file.to_str()),
        Some(name),
        "{kept} is not {name}"
    );
    let artifact = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/artifacts/{name}"),
    );
    assert_eq!(artifact.status, 200, "{}", artifact.body);
    let artifact = artifact.json();
    let expected: String =
        serde_json::from_slice(&fs::read(kept).expect("the kept refusal")).expect("a JSON string");
    assert!(expected.lines().count() > 3, "{expected}");
    let served = json!({
        "id": artifact["id"],
        "kind": artifact["kind"],
        "content": artifact["content"],
        "truncated": artifact["truncated"],
    });
    assert_eq!(
        served,
        json!({ "id": name, "kind": "refusal", "content": expected, "truncated": false }),
        "the complete refusal, decoded and whole"
    );
    // Past the 64 KiB a log is cut to, and still whole: the engine's own bound.
    let cut = refused[3];
    assert_eq!(cut["fields"]["full_reason_truncated"], json!(true));
    let cut_name = cut["reference"]["value"].as_str().expect("a name");
    let whole = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/artifacts/{cut_name}"),
    );
    assert_eq!(whole.status, 200, "{}", whole.body);
    let whole = whole.json();
    assert_eq!(whole["truncated"], json!(false));
    assert_eq!(
        whole["content"].as_str().map(str::len),
        Some(64 * 1024),
        "the whole kept refusal"
    );
    // An older-shaped refusal names nothing to open.
    assert!(refused[0].get("reference").is_none(), "{:#}", refused[0]);
    assert!(refused[0]["fields"].get("summary").is_none());

    // The node's own timeline lists the refusal naming it.
    let node = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/timeline?scope=node&node=review"),
    )
    .json();
    let on_node: Vec<&Value> = node["spans"]
        .as_array()
        .expect("the node's spans")
        .iter()
        .flat_map(|span| span["events"].as_array().into_iter().flatten())
        .filter(|event| event["kind"] == "edit-rejected")
        .collect();
    assert_eq!(on_node.len(), 1, "{on_node:#?}");
    assert_eq!(on_node[0]["record_id"], hook["record_id"]);
    // Beside it, the surface the reconciler raised for it at no node, which names
    // the refusal as the one it was raised for, and with it whether it was read;
    // no record the run made at no node that names no refusal of this node's.
    let at_no_node = |spans: &Value| -> Vec<Value> {
        spans
            .as_array()
            .expect("the spans")
            .iter()
            .flat_map(|span| span["events"].as_array().into_iter().flatten())
            .filter(|event| event.get("node_id").is_none())
            .cloned()
            .collect()
    };
    let raised = at_no_node(&node["spans"]);
    assert_eq!(raised.len(), 1, "{raised:#?}");
    assert_eq!(raised[0]["kind"], json!("planner-surface-queued"));
    assert_eq!(
        raised[0]["fields"]["rejection"],
        json!({"stream": hook["stream"], "seq": hook["seq"]})
    );
    assert!(
        raised[0]["surface_state"]["read_at"].is_string(),
        "{:#}",
        raised[0]
    );
    // The refusal whose output was cut was raised a surface nobody read.
    let ship = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/timeline?scope=node&node=ship"),
    )
    .json();
    let unread: Vec<Value> = at_no_node(&ship["spans"])
        .into_iter()
        .filter(|event| event["fields"]["rejection"]["seq"] == cut["seq"])
        .collect();
    assert_eq!(unread.len(), 1, "{:#}", ship["spans"]);
    assert!(
        unread[0]["surface_state"].get("read_at").is_none(),
        "{:#}",
        unread[0]
    );
    // The node's pages list it too.
    let paged = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/timeline/events?scope=node&node=review&limit=500"),
    );
    assert_eq!(paged.status, 200, "{}", paged.body);
    let paged: Vec<Value> = paged.json()["rows"]
        .as_array()
        .expect("the rows")
        .iter()
        .filter(|row| row["kind"] == "planner-surface-queued")
        .cloned()
        .collect();
    assert_eq!(paged.len(), 1, "{paged:#?}");
    assert_eq!(paged[0]["record_id"], raised[0]["record_id"]);
    // A kept refusal is the refusal's text, never evidence the node verified.
    let verifying: Vec<&Value> = node["spans"]
        .as_array()
        .expect("the node's spans")
        .iter()
        .filter(|span| span["kind"] == "verification")
        .collect();
    assert!(verifying.is_empty(), "{verifying:#?}");

    // The run's own pages list them too, once the complete read has ended.
    let page = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/timeline/events?scope=run&limit=500"),
    );
    assert_eq!(page.status, 200, "{}", page.body);
    let paged = page.json()["rows"]
        .as_array()
        .expect("the rows")
        .iter()
        .filter(|row| row["kind"] == "edit-rejected")
        .count();
    assert_eq!(paged, 7);

    // Nothing else opens: a name no record kept, a traversal, a kept file gone, and
    // one that is not a JSON string.
    for absent in [
        "edit-rejected-full-reason-nobody-1.json",
        "..%2Fevents.jsonl",
    ] {
        let refused = http::get(
            serving.address,
            &format!("/api/v2/runs/{run}/artifacts/{absent}"),
        );
        assert!(
            refused.status == 404 || refused.status == 422,
            "{absent}: {} {}",
            refused.status,
            refused.body
        );
    }
    fs::write(kept, "not a JSON string").expect("spoil the kept refusal");
    let spoiled = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/artifacts/{name}"),
    );
    assert_eq!(spoiled.status, 404, "{}", spoiled.body);
    fs::remove_file(kept).expect("remove the kept refusal");
    let gone = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/artifacts/{name}"),
    );
    assert_eq!(gone.status, 404, "{}", gone.body);
}

/// Every record of a surface carries what that surface came to over the whole
/// run: a question a node asked through the real `onepipeline ask`, a finding
/// raised through the engine's `surface`, and the driver's quiet worker, failed
/// check and unfollowed checks, each taken — the channel's two by the engine's
/// own `next` — and the question answered under its correlation by the engine's
/// own reply. The answer is journalled under no node, and the question's own
/// record on the node's timeline still reads as answered; a filter that lists
/// only the answer changes nothing it says about the question.
#[test]
fn every_record_of_a_surface_carries_what_it_came_to_over_the_whole_run() {
    let serving = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
    });
    let root = serving.runs_root();
    let root = root.as_path();
    let (run, node) = (fixture_run::RUN_ID, fixture_run::NODE_ID);
    let finding = surface_records::raise_finding(root, run, "the gate went red on main");
    let question = "is the contract interface ready to ship?";
    let asked = surface_records::ask(root, run, node, question);
    let (id, correlation) = (asked.id, asked.correlation.clone());
    surface_records::driver_surfaces(root, run, node);
    let mut taken = [
        surface_records::take_next(root, run),
        surface_records::take_next(root, run),
    ];
    taken.sort_unstable();
    let mut raised = [finding, id];
    raised.sort_unstable();
    assert_eq!(
        taken, raised,
        "the engine handed out both surfaces on the channel"
    );
    surface_records::answer(
        root,
        run,
        &correlation,
        &json!({"version": 2, "completion": false, "message": "yes, ship it", "reason": "the gate is green"}),
    );
    asked.answered();

    let timeline = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/timeline?scope=run"),
    );
    assert_eq!(timeline.status, 200, "{}", timeline.body);
    let timeline = timeline.json();

    // The question: queued on its node, taken, and answered by a reply that
    // names no node, every one of its three records saying all of it.
    let records = surface_records::of_surface(&timeline, id);
    let kinds: Vec<&str> = records
        .iter()
        .filter_map(|event| event["kind"].as_str())
        .collect();
    assert_eq!(
        kinds.len(),
        3,
        "the question's queued, taken and answering records: {records:#?}"
    );
    for kind in [
        "planner-surface-queued",
        "planner-surfaced",
        "planner-replied",
    ] {
        assert!(
            kinds.contains(&kind),
            "{kind} is not the question's: {kinds:?}"
        );
    }
    for event in &records {
        let state = &event["surface_state"];
        assert_eq!(state["correlation"], json!(correlation), "{event}");
        assert_eq!(state["node"], json!(node), "{event}");
        assert_eq!(state["kind"], json!("planner-question"), "{event}");
        assert_eq!(state["message"], json!(question), "{event}");
        assert_eq!(state["blocking"], json!(true), "{event}");
        for stamp in ["queued_at", "read_at", "replied_at"] {
            assert!(state[stamp].is_string(), "{stamp} on {event}");
        }
        assert_eq!(state["reply"]["message"], json!("yes, ship it"), "{event}");
        assert_eq!(
            state["reply"]["reason"],
            json!("the gate is green"),
            "{event}"
        );
        assert_eq!(state["reply"]["completion"], json!(false), "{event}");
        assert_eq!(state["reply"]["provenance"], json!("user"), "{event}");
        assert_eq!(event["correlation"], json!(correlation), "{event}");
    }
    let replied = records
        .iter()
        .find(|event| event["kind"] == "planner-replied")
        .expect("the answer");
    assert!(
        replied.get("node_id").is_none(),
        "the answer names no node: {replied}"
    );
    assert!(replied.get("surface_id").is_none(), "{replied}");
    for event in records
        .iter()
        .filter(|event| event["kind"] != "planner-replied")
    {
        assert_eq!(event["surface_id"], json!(id), "{event}");
    }

    // The finding: raised to nobody's node and taken, never answered.
    let raised = surface_records::of_surface(&timeline, finding);
    assert_eq!(raised.len(), 2, "{raised:#?}");
    for event in &raised {
        let state = &event["surface_state"];
        assert_eq!(state["kind"], json!("finding"), "{event}");
        assert!(state["read_at"].is_string(), "{event}");
        assert!(state.get("replied_at").is_none(), "{event}");
        assert!(state.get("node").is_none(), "{event}");
        assert!(state.get("correlation").is_none(), "{event}");
        assert!(event.get("correlation").is_none(), "{event}");
    }

    // The driver's three: each queued, named by its own record, and taken.
    for (surface, kind) in [
        (surface_records::QUIET_WORKER_SURFACE, "quiet-worker"),
        (surface_records::CHECK_FAILED_SURFACE, "check-failed"),
        (
            surface_records::CHECKS_UNFOLLOWED_SURFACE,
            "checks-unfollowed",
        ),
    ] {
        let records = surface_records::of_surface(&timeline, surface);
        let kinds: Vec<&str> = records
            .iter()
            .filter_map(|event| event["kind"].as_str())
            .collect();
        assert_eq!(
            kinds,
            ["planner-surface-queued", kind, "planner-surfaced"],
            "{records:#?}"
        );
        for event in &records {
            assert_eq!(event["surface_id"], json!(surface), "{event}");
            let state = &event["surface_state"];
            assert_eq!(state["kind"], json!(kind), "{event}");
            assert_eq!(state["node"], json!(node), "{event}");
            assert!(
                state["queued_at"].is_string() && state["read_at"].is_string(),
                "{event}"
            );
            assert!(state.get("replied_at").is_none(), "{event}");
        }
    }

    // A filter shapes the list and never the surface: the answer alone, listed
    // under a spec admitting nothing else, says what the whole reading says.
    let only_answers: String =
        url::form_urlencoded::byte_serialize(br#"{"include":[{"kind":"planner-replied"}]}"#)
            .collect();
    let filtered = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/timeline?scope=run&filter={only_answers}"),
    );
    assert_eq!(filtered.status, 200, "{}", filtered.body);
    let filtered = filtered.json();
    let listed = surface_records::events(&filtered);
    assert!(
        listed
            .iter()
            .all(|event| event["kind"] == "planner-replied"),
        "{listed:#?}"
    );
    assert_eq!(
        surface_records::of_surface(&filtered, id)
            .first()
            .map(|event| event["surface_state"].clone()),
        Some(replied["surface_state"].clone())
    );

    // And the node's own timeline, which holds the question's records and not
    // the answer, reads them as answered.
    let on_node = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/timeline?scope=node&node={node}"),
    )
    .json();
    let queued = surface_records::of_surface(&on_node, id);
    assert!(!queued.is_empty(), "the node's timeline lists its question");
    assert!(
        queued
            .iter()
            .all(|event| event["surface_state"] == replied["surface_state"]),
        "{queued:#?}"
    );
}

/// A reply naming no correlation, and one echoing a correlation no surface was
/// raised under, belong to no surface, and are served as the records they are.
#[test]
fn a_reply_that_answers_no_surface_the_run_raised_carries_no_surface_state() {
    let serving = Serving::start(|root| {
        fixture_run::write(root, fixture_run::RUN_ID);
    });
    let (root, run) = (serving.runs_root(), fixture_run::RUN_ID);
    let journal = root.join(run).join("events.jsonl");
    let reply = |seq: u64, correlation: Value| {
        json!({
            "v": 1, "ts": "2026-08-07T13:00:00.000Z", "stream": format!("run-{run}.replies"),
            "seq": seq, "source": "pipeline", "kind": "planner-replied",
            "labels": { "run_id": run },
            "payload": {
                "author": "planner", "completion": null, "reason": "carry on",
                "correlation": correlation, "message": "carry on",
            },
            "artifacts": [],
        })
        .to_string()
    };
    crate::live_journal::append_lines(
        &journal,
        &[
            reply(0, Value::Null),
            reply(1, json!("c-0123456789abcdef0123456789abcdef")),
        ],
    );
    let timeline = http::get(
        serving.address,
        &format!("/api/v2/runs/{run}/timeline?scope=run"),
    )
    .json();
    let replies: Vec<Value> = surface_records::events(&timeline)
        .into_iter()
        .filter(|event| {
            event["kind"] == "planner-replied" && event["at"] == "2026-08-07T13:00:00.000Z"
        })
        .collect();
    assert_eq!(replies.len(), 2, "{replies:#?}");
    for event in &replies {
        assert!(event.get("surface_state").is_none(), "{event}");
        assert_eq!(event["fields"]["message"], json!("carry on"), "{event}");
    }
    assert!(replies
        .iter()
        .any(|event| event.get("correlation").is_none()));
    assert!(replies
        .iter()
        .any(|event| event["correlation"] == json!("c-0123456789abcdef0123456789abcdef")));
}
