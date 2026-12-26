//! `GET /api/v2/projects/{project}/outputs`: a plan's registered outputs, served
//! by the real binary from the engine's own listing.
//!
//! Each journey starts the compiled server in a directory holding a real
//! `local-md` plan store, with a real template root registering plan-output
//! names, and reads the route over a real socket. What it serves is held to what
//! the pinned `onepipeline plan outputs --json` prints over the same store — the
//! SDK's own `PlanOutputs`, serialized by the engine — and to the checked-in
//! golden the browser's schema is declared from.
//!
//! How often the store is read is counted by the kernel (`tests/support/listings.rs`):
//! a hosted plan store is a GitHub Projects board whose hourly allowance every
//! manager on the host shares, so a listing per live update rather than per
//! request is the regression this guards.

use std::fs;
#[cfg(target_os = "linux")]
use std::path::Path;
#[cfg(target_os = "linux")]
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::fixture_run;
use crate::http;
use crate::plan_outputs_support as plan;
use crate::serving::Serving;

/// The golden the route's body is pinned in.
#[cfg(target_os = "linux")]
const GOLDEN: &str = "project-outputs.json";

/// How long a live update may take to reach a tab.
#[cfg(target_os = "linux")]
const PATIENCE: Duration = Duration::from_secs(20);

/// The route for `project`, its id path-encoded as a browser sends it.
fn outputs_path(project: &str) -> String {
    format!(
        "/api/v2/projects/{}/outputs",
        project.replace(':', "%3A").replace('/', "%2F")
    )
}

/// A workspace with a plan store and template root in its `checkout/`, and a
/// run of that plan in its runs root that is still going.
fn plan_workspace() -> (tempfile::TempDir, std::path::PathBuf, plan::PlanOutputsHost) {
    let (workspace, runs) = fixture_run::workspace();
    let dir = workspace.path().join("checkout");
    fs::create_dir_all(&dir).expect("the checkout");
    let host = plan::write(&dir);
    crate::live::growing_run(&runs, fixture_run::RUN_ID);
    let run = runs.join(fixture_run::RUN_ID);
    // Still going, so what it records next is activity its row shows.
    fs::remove_file(run.join("result.json")).expect("unsettle it");
    let launch = run.join("launch.json");
    let mut record: Value =
        serde_json::from_str(&fs::read_to_string(&launch).expect("the launch record"))
            .expect("the launch record parses");
    record["project"] = json!(plan::project());
    fs::write(
        &launch,
        serde_json::to_string_pretty(&record).expect("json"),
    )
    .expect("the launch record");
    (workspace, dir, host)
}

/// The listing `onepipeline plan outputs --json` prints from `dir`: the engine's
/// own serialization of its `PlanOutputs`.
#[cfg(target_os = "linux")]
fn engines_listing(dir: &Path, root: &Path, config: &Path) -> Value {
    let mut command = std::process::Command::new(crate::sibling::binary());
    for name in fixture_run::host_plan_store_variables() {
        command.env_remove(name);
    }
    let output = command
        .args([
            "plan",
            "outputs",
            &plan::project(),
            "--json",
            "--template-root",
        ])
        .arg(root)
        .current_dir(dir)
        .env("XDG_CONFIG_HOME", config)
        .output()
        .expect("the sibling runs");
    assert!(
        output.status.success(),
        "plan outputs failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("the listing is JSON")
}

/// `listing` with what moves between two runs of a journey made stable: each
/// document's path under the workspace and each attestation's instant.
#[cfg(target_os = "linux")]
fn pinned(listing: &Value, dir: &Path) -> Value {
    let prefix = dir.display().to_string();
    let mut pinned = listing.clone();
    for output in pinned["outputs"].as_array_mut().expect("outputs") {
        if let Some(path) = output["path"].as_str() {
            output["path"] = json!(path.replace(&prefix, "<checkout>"));
        }
        for attestation in output["attestations"].as_array_mut().expect("attestations") {
            attestation["at"] = json!("2026-12-13T00:00:00Z");
        }
    }
    pinned
}

/// Hold `served` to the golden, or rewrite it under `UPDATE_CONTRACT_FIXTURES`.
#[cfg(target_os = "linux")]
fn pin_golden(served: &Value) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(GOLDEN);
    let text = format!(
        "{}\n",
        serde_json::to_string_pretty(served).expect("serialize")
    );
    if std::env::var_os("UPDATE_CONTRACT_FIXTURES").is_some() {
        fs::write(&path, &text).expect("write the golden");
    }
    assert_eq!(
        fs::read_to_string(&path).expect("the golden reads"),
        text,
        "{GOLDEN} differs from what the route served; rerun with UPDATE_CONTRACT_FIXTURES=1 if \
         the change is deliberate"
    );
}

/// Open a sidebar subscription's stream, answering its stream.
#[cfg(target_os = "linux")]
fn sidebar_tab(serving: &Serving) -> http::Stream {
    let subscribed = http::post(
        serving.address,
        "/api/v2/subscriptions",
        &json!({ "view": { "type": "sidebar" } }).to_string(),
    );
    assert_eq!(subscribed.status, 201, "{}", subscribed.body);
    let subscribed = subscribed.json();
    let id = subscribed["subscription"].as_str().expect("an id");
    let applied = subscribed["initial"]["snapshot"]["id"]
        .as_str()
        .expect("a snapshot id");
    let stream = http::stream(
        serving.address,
        &format!("/api/v2/events?subscription={id}&after={applied}"),
        None,
    );
    assert_eq!(stream.status, 200);
    stream
}

/// Append one record to the plan's run and wait for the `run.changed` frame it
/// sends the tab.
#[cfg(target_os = "linux")]
fn invalidate(serving: &Serving, tab: &mut http::Stream, marker: &str) {
    let journal = serving.run_dir(fixture_run::RUN_ID).join("events.jsonl");
    crate::live_journal::append_lines(
        &journal,
        &[crate::live::activity(
            &journal,
            fixture_run::RUN_ID,
            fixture_run::NODE_ID,
            marker,
        )],
    );
    let deadline = Instant::now() + PATIENCE;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        assert!(!remaining.is_zero(), "no run.changed frame for {marker}");
        let Some(frame) = tab.frame_within(remaining) else {
            continue;
        };
        let Ok(data) = serde_json::from_str::<Value>(&frame.data) else {
            continue;
        };
        if data["type"] == "run.changed" && data["row"]["id"] == fixture_run::RUN_ID {
            assert_eq!(
                data["row"]["group"]["project"],
                json!(plan::project()),
                "the run is the plan's"
            );
            return;
        }
    }
}

/// How often the pinned engine lists the plan's documents to answer one listing
/// whose outputs carry attestations: the outputs, their attestations as one batch,
/// and the plan whose digest a review is bound to.
#[cfg(target_os = "linux")]
const READS_PER_LISTING: usize = 3;

/// **The route serves the engine's listing, asked for once a request.** Over a plan holding a design approved as it stands, a spike report
/// edited after its review and notes rendered from a name that is no output, the
/// route answers the two outputs with each attestation's state — the very
/// document `onepipeline plan outputs --json` prints over the same store — and
/// its body is the golden the browser's schema is declared from. Each request
/// asks for one listing, which reads the plan's documents [`READS_PER_LISTING`]
/// times; a second request asks for one more; and neither the plan's run recording activity, which sends a tab `run.changed`
/// frames, nor the project list reads them at all.
#[cfg(target_os = "linux")]
#[test]
fn the_route_serves_the_engines_listing_and_asks_for_it_once_a_request() {
    let (workspace, dir, host) = plan_workspace();
    let root = host.template_root.display().to_string();
    let config = workspace.path().join("config");
    let mut listings = crate::listings::Listings::watch(&host.documents);
    let serving = Serving::start_in_dir_with_env(
        workspace,
        &dir,
        &[(onepipeline::templates::ROOT_ENVIRONMENT, &root)],
    );
    let path = outputs_path(&plan::project());

    let first = http::get(serving.address, &path);
    assert_eq!(first.status, 200, "{}", first.body);
    assert_eq!(
        listings.take(),
        READS_PER_LISTING,
        "one request, one listing asked of the engine"
    );
    let served = first.json();
    let outputs = served["outputs"].as_array().expect("outputs");
    assert_eq!(
        outputs
            .iter()
            .map(|output| output["id"].clone())
            .collect::<Vec<_>>(),
        [json!(host.design), json!(host.spike)],
        "the two outputs, by id, and not the notes: {served}"
    );
    assert_eq!(outputs[0]["attestations"][0]["kind"], "approval");
    assert_eq!(outputs[0]["attestations"][0]["state"], "valid");
    assert_eq!(outputs[1]["attestations"][0]["state"], "void");
    assert_eq!(outputs[1]["attestations"][0]["reason"], "content-moved");

    let second = http::get(serving.address, &path);
    assert_eq!(second.status, 200, "{}", second.body);
    assert_eq!(second.json(), served, "a second read answers the same");
    assert_eq!(
        listings.take(),
        READS_PER_LISTING,
        "a second request, a second listing"
    );

    let mut tab = sidebar_tab(&serving);
    for marker in ["first", "second", "third"] {
        invalidate(&serving, &mut tab, marker);
    }
    let projects = http::get(serving.address, "/api/v2/projects");
    assert_eq!(projects.status, 200, "{}", projects.body);
    assert_eq!(
        listings.take(),
        0,
        "a run's invalidations and the project list read the plan store"
    );

    drop(listings);
    assert_eq!(
        served,
        engines_listing(&dir, &host.template_root, &config),
        "the route serves what the engine lists"
    );
    pin_golden(&pinned(&served, &dir));
}

/// A relative template root is resolved from the server's checkout, not the
/// caller's directory, and serves the same registrations as an absolute root.
#[cfg(target_os = "linux")]
#[test]
fn a_relative_template_root_serves_the_engines_listing_over_http() {
    let (workspace, dir, host) = plan_workspace();
    let expected = engines_listing(&dir, &host.template_root, &workspace.path().join("config"));
    assert_eq!(expected["outputs"].as_array().expect("outputs").len(), 2);
    let root = host
        .template_root
        .strip_prefix(&dir)
        .expect("the template root is in the checkout")
        .to_str()
        .expect("the fixture path is text");
    let serving = Serving::start_in_dir_with_env(
        workspace,
        &dir,
        &[(onepipeline::templates::ROOT_ENVIRONMENT, root)],
    );
    let listed = http::get(serving.address, &outputs_path(&plan::project()));
    assert_eq!(listed.status, 200, "{}", listed.body);
    assert_eq!(listed.json(), expected);
}

/// **A server with no template root lists no outputs.** The engine is asked,
/// and answers none without reading the store.
#[test]
fn a_server_with_no_template_root_lists_no_outputs() {
    let (workspace, dir, _host) = plan_workspace();
    let serving = Serving::start_in_dir_with_env(workspace, &dir, &[]);
    let listed = http::get(serving.address, &outputs_path(&plan::project()));
    assert_eq!(listed.status, 200, "{}", listed.body);
    assert_eq!(
        listed.json(),
        json!({ "project": plan::project(), "outputs": [] })
    );
}

/// **A store the engine cannot read is `503 plan_outputs_unavailable`, in the
/// engine's words**, and an id that is not a project's is the project route's
/// own refusal.
#[test]
fn a_store_the_engine_cannot_read_is_refused_in_its_words() {
    let (workspace, dir, host) = plan_workspace();
    fs::write(
        dir.join("onetaskgraph.yaml"),
        "sources: [not, a, mapping]\n",
    )
    .expect("break the store configuration");
    let root = host.template_root.display().to_string();
    let serving = Serving::start_in_dir_with_env(
        workspace,
        &dir,
        &[(onepipeline::templates::ROOT_ENVIRONMENT, &root)],
    );
    let refused = http::get(serving.address, &outputs_path(&plan::project()));
    assert_eq!(refused.status, 503, "{}", refused.body);
    let body = refused.json();
    assert_eq!(body["error"]["code"], "plan_outputs_unavailable", "{body}");
    let message = body["error"]["message"].as_str().expect("a message");
    assert!(!message.is_empty(), "{body}");

    let invalid = http::get(serving.address, "/api/v2/projects/no-source/outputs");
    assert_eq!(invalid.status, 422, "{}", invalid.body);
    assert_eq!(invalid.json()["error"]["code"], "invalid_project_id");
}

/// **A template root that cannot be read is refused naming the variable**, the
/// engine's own refusal of the same environment.
#[test]
fn an_unreadable_template_root_is_refused_naming_the_variable() {
    for root in ["no-such-root", "  "] {
        let (workspace, dir, _host) = plan_workspace();
        let serving = Serving::start_in_dir_with_env(
            workspace,
            &dir,
            &[(onepipeline::templates::ROOT_ENVIRONMENT, root)],
        );
        let refused = http::get(serving.address, &outputs_path(&plan::project()));
        assert_eq!(refused.status, 503, "{}", refused.body);
        assert!(
            refused
                .body
                .contains(onepipeline::templates::ROOT_ENVIRONMENT),
            "{}",
            refused.body
        );
    }
}

/// A directory removed after startup does not become an empty plan store.
#[cfg(unix)]
#[test]
fn a_removed_working_directory_is_refused_and_the_server_still_answers() {
    let (workspace, dir, _host) = plan_workspace();
    let serving = Serving::start_in_dir_with_env(workspace, &dir, &[]);
    fs::remove_dir_all(&dir).expect("remove the server's working directory");
    let refused = http::get(serving.address, &outputs_path(&plan::project()));
    assert_eq!(refused.status, 503, "{}", refused.body);
    assert_eq!(refused.json()["error"]["code"], "plan_outputs_unavailable");
    assert!(
        refused.body.contains("restart the server"),
        "{}",
        refused.body
    );
    assert_eq!(http::get(serving.address, "/healthz").status, 200);
}

/// Unix can hand a real process an environment value that is not UTF-8.
#[cfg(unix)]
#[test]
fn a_non_text_template_root_is_refused_over_http() {
    use std::os::unix::fs::PermissionsExt;
    let wrapper_dir = tempfile::tempdir().expect("a launcher directory");
    let wrapper = wrapper_dir.path().join("serve-with-non-text-root");
    fs::write(&wrapper, "#!/bin/sh\nexport ONEPIPELINE_TEMPLATE_ROOT=\"$(printf '\\377')\"\nexec \"$REAL_API\" \"$@\"\n").expect("a launcher passing non-text bytes");
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).expect("executable launcher");
    let (workspace, _runs) = fixture_run::workspace();
    let binary = assert_cmd::cargo::cargo_bin("onepipeline-api");
    let serving = Serving::start_binary_in_as_with_env(
        &wrapper,
        workspace,
        "test-session",
        &[("REAL_API", binary.to_str().expect("binary path is text"))],
    );
    let refused = http::get(serving.address, &outputs_path(&plan::project()));
    assert_eq!(refused.status, 503, "{}", refused.body);
    assert_eq!(refused.json()["error"]["code"], "plan_outputs_unavailable");
    assert!(
        refused.body.contains("cannot read as text"),
        "{}",
        refused.body
    );
    assert_eq!(http::get(serving.address, "/healthz").status, 200);
}

/// Two listings before the counter is drained must remain two operations.
#[cfg(target_os = "linux")]
#[test]
fn the_listing_counter_keeps_repeated_directory_opens() {
    let directory = tempfile::tempdir().expect("a directory");
    let mut listings = crate::listings::Listings::watch(directory.path());
    let first = fs::read_dir(directory.path()).expect("first listing");
    let second = fs::read_dir(directory.path()).expect("second listing");
    assert_eq!(
        listings.take(),
        2,
        "overlapping directory opens do not merge"
    );
    drop((first, second));
    assert_eq!(listings.take(), 0, "a drained count is empty");
    drop(fs::read_dir(directory.path()).expect("next listing"));
    assert_eq!(listings.take(), 1, "a subsequent listing is counted once");
}
