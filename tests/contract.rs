//! The contract tests: `docs/contract.md` is the source of truth, and these
//! hold the crate's types to it.
//!
//! Beside them are the contracts this crate keeps with the libraries it reads:
//! the vocabulary `oneagentgraph` declares, and the telemetry document
//! `onepipeline` writes — held here as a parser boundary, which is answerable
//! without starting the process that produced the bytes.
//!
//! Each fixture under `tests/fixtures/` is one endpoint's response body. What
//! they pin is the **envelope** — the schema-version preamble and its
//! byte-for-byte serialization. Their payload bodies carry only the payload
//! facts the contract itself names (session attribution on the run list,
//! `dispatch_id` at schema 10, an empty `conversations` for the opt-out) and are
//! not a claim about the onepipeline SDK's record shapes; those land with the
//! SDK, which is where anything presentation-worthy is computed.

use std::fs;
use std::path::{Path, PathBuf};

use clap::Parser;
use onepipeline::views::{RunPaths, RunSummary, RunView};
use onepipeline_ui::api::RunApi;
use onepipeline_ui::cli::{Cli, Command, ServeArgs, SessionId, EXIT_SOFTWARE};
use onepipeline_ui::contract::{
    routes, ArtifactId, CommitSha, ConversationId, DispatchId, DomainKeyText, Envelope,
    ErrorEnvelope, EventFrame, EventsPageLimit, EventsQuery, Health, HealthStatus, NodeId,
    PageLimit, PageOwner, ProjectId, ReferenceKind, Release, RunId, RunQuery, RunsPage, RunsQuery,
    ShutdownRequest, ShutdownScope, SseEvent, StopRequest, TimelineEventsQuery, TimelineQuery,
    TimelineScope, TranscriptQuery, API_VERSION, NODE_BUDGETS_PAGE_MAX, RUNS_PAGE_LIMIT,
    TELEMETRY_SCHEMA_VERSION, TIMELINE_EVENTS_PAGE, TIMELINE_EVENTS_PAGE_MAX,
    TIMELINE_SCHEMA_VERSION,
};
use onepipeline_ui::store::RunStore;
use onepipeline_ui::ApiError;
use serde_json::{json, Value};

#[path = "support/fixture_run.rs"]
mod fixture_run;
#[path = "support/http.rs"]
mod http;
#[path = "support/sealed_run.rs"]
mod sealed_run;
#[path = "support/timeline_schema.rs"]
mod timeline_schema;

/// The fixture file each route's response body is pinned in.
const ROUTE_FIXTURES: [(&str, &str); routes::COUNT] = [
    (routes::HEALTHZ, "healthz.json"),
    (routes::RUNS, "runs.json"),
    (routes::RUN, "run.json"),
    (routes::RUN_TIMELINE, "run-timeline.json"),
    (routes::RUN_TIMELINE_EVENTS, "run-timeline-events.json"),
    // Its body is lines rather than one document: the golden is those lines as a
    // list, which `tests/e2e/live.rs` pins from the real route.
    (
        routes::RUN_TIMELINE_NODE_STREAM,
        "run-timeline-node-stream.json",
    ),
    (routes::RUN_CONVERSATION, "run-conversation.json"),
    (routes::RUN_ARTIFACT, "run-artifact.json"),
    // Written from the real route by `tests/e2e/file_changes.rs`, over a history
    // oneharness's own writer recorded.
    (routes::RUN_FILE_CHANGE, "run-file-change.json"),
    (routes::EVENTS, "events.json"),
    (routes::PROJECTS, "projects.json"),
    (routes::PROJECT, "project.json"),
    // Unenveloped, as the engine serializes its own `PlanOutputs`; written from
    // the real route by `tests/e2e/plan_outputs.rs` and reconciled below.
    (routes::PROJECT_OUTPUTS, "project-outputs.json"),
    (routes::RUN_STOP, "run-stop.json"),
    (routes::SHUTDOWN, "shutdown.json"),
    (routes::UNWATCHED, "unwatched.json"),
    (routes::HOST, "host.json"),
    (routes::RUN_STATUS, "run-status.json"),
    (routes::RUN_RESULTS, "run-results.json"),
    (routes::GOALS, "goals.json"),
    (routes::RUN_GOALS, "run-goals.json"),
    (routes::RUN_TRANSCRIPT, "run-transcript.json"),
    (routes::RUN_TELEMETRY, "run-telemetry.json"),
    (routes::RUN_AGENTS, "run-agents.json"),
    (routes::RUN_NODE_AGENTS, "run-node-agents.json"),
    (routes::RUN_NODE_UNSEALED, "run-node-unsealed.json"),
    (routes::PROJECT_AGENTS, "project-agents.json"),
    // Written from the real server by `tests/e2e/budgets.rs`, over a history of
    // onebudgetspec's own; the last is its `/units`, unenveloped.
    (routes::RUN_BUDGETS, "run-budgets.json"),
    (routes::RUN_NODE_BUDGETS, "run-node-budgets.json"),
    (routes::COMMIT_NODES, "commit-nodes.json"),
    (routes::BUDGETS_ANY, "budgets-units.json"),
    // Written from the real server by `tests/e2e/llmlint.rs`, over a history the
    // released llmlint recorded; the second is its `/overview`, unenveloped.
    (routes::RUN_LLMLINT, "run-llmlint.json"),
    (routes::LLMLINT_ANY, "llmlint-overview.json"),
    // Neither subscription route is enveloped: the first answers the
    // subscription and its snapshot, and the second answers nothing — what it
    // pins is every frame the subscription it retires carried, as the real
    // server served them (`tests/e2e/live.rs`).
    (routes::SUBSCRIPTIONS, "subscriptions.json"),
    (routes::SUBSCRIPTION, "subscription-frames.json"),
    // The human-item routes serve the engine's own records unenveloped; their
    // goldens are written by `tests/e2e/human_items.rs` from the real server,
    // and reconciled with the engine's types below.
    (routes::HUMAN_ITEMS, "human-items.json"),
    (routes::HUMAN_ITEMS, "human-items-raise.json"),
    (routes::HUMAN_ITEM, "human-item.json"),
    (routes::HUMAN_ITEM_ANSWERS, "human-item-answers.json"),
    (routes::HUMAN_ITEM_ANSWER, "human-item-answer.json"),
    (routes::HUMAN_ITEM_COMPLETE, "human-item-complete.json"),
    (routes::HUMAN_ITEM_DISMISS, "human-item-dismiss.json"),
    (routes::HUMAN_ITEM_REOPEN, "human-item-reopen.json"),
    (routes::HUMAN_ITEM_NOTE, "human-item-note.json"),
];

/// The store the served process would build over a workspace's runs root: the
/// root itself, and the graph records the fixtures keep beside it — where the
/// binary reads the latter off `ONEAGENTGRAPH_STATE_DIR`, an in-process store is
/// told directly, so a suite of parallel tests never writes one process-wide
/// variable.
fn store_over(root: &Path) -> RunStore {
    let runs_root: onepipeline_ui::cli::RunsRoot = root
        .to_str()
        .expect("utf-8 path")
        .parse()
        .expect("a readable runs root");
    RunStore::new(&runs_root).reading_graph_records(&fixture_run::graph_records_for(root))
}

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

fn read_fixture(name: &str) -> String {
    let path = fixture_dir().join(name);
    fs::read_to_string(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
}

/// The env var that rewrites the goldens from what the server actually served.
const UPDATE: &str = "UPDATE_CONTRACT_FIXTURES";

/// `observed_at` is the instant of the read, so it is the one field a golden
/// cannot pin. It is replaced by the instant the fixture claims, which keeps the
/// rest of the document — the whole payload — compared byte for byte.
const OBSERVED_AT: &str = "2026-08-07T12:00:00Z";

fn contract_text() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/contract.md");
    fs::read_to_string(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()))
}

/// Re-serialize `value` the way a fixture is written: pretty, one trailing newline.
fn canonical<T: serde::Serialize>(value: &T) -> String {
    format!(
        "{}\n",
        serde_json::to_string_pretty(value).expect("serialize")
    )
}

#[test]
fn every_route_the_contract_documents_is_in_the_route_table() {
    let contract = contract_text();
    for route in routes::ALL {
        // The contract writes `{run}` and `{id}` exactly as the route templates do.
        assert!(
            contract.contains(route),
            "docs/contract.md does not document the route {route}"
        );
    }
}

#[test]
fn the_route_table_documents_no_route_the_contract_does_not() {
    let contract = contract_text();
    // The contract writes each route as `METHOD path …` on a line of its own,
    // so the method is read beside the path: a route the table serves as a
    // `POST` and the contract writes as a `GET` is a disagreement too.
    let documented: Vec<(&str, &str)> = contract
        .lines()
        .filter_map(|line| {
            let (method, rest) = line.split_once(' ')?;
            let path = rest.split_whitespace().next().unwrap_or_default();
            // `*` also opens a list item, whose first word is never a path.
            (matches!(method, "GET" | "POST" | "DELETE")
                || (method == "*" && path.starts_with("/api")))
            .then_some((method, path))
        })
        .collect();
    let table: Vec<(&str, &str)> = routes::TABLE
        .iter()
        .map(|route| (route.method.as_str(), route.path))
        .collect();
    assert_eq!(
        documented, table,
        "the route table and docs/contract.md list different routes, or list them in a different order"
    );
}

/// The README indexes the routes and names the served schema version, and
/// both are read back against the source rather than left as a second copy.
///
/// The README is the crate's front page on crates.io and npm, so it carries
/// the route table a reader meets first; what keeps it from drifting is this,
/// which holds its `METHOD path` lines to [`routes::TABLE`] in order and its
/// version to the constant the envelope is served at.
#[test]
fn the_readme_indexes_every_route_and_names_the_served_schema() {
    let readme = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("README.md"))
        .expect("the README reads");
    let indexed: Vec<(&str, &str)> = readme
        .lines()
        .filter_map(|line| {
            let (method, rest) = line.split_once(' ')?;
            let path = rest.split_whitespace().next().unwrap_or_default();
            // `*` also opens a list item, whose first word is never a path.
            (matches!(method, "GET" | "POST" | "DELETE")
                || (method == "*" && path.starts_with("/api")))
            .then_some((method, path))
        })
        .collect();
    let table: Vec<(&str, &str)> = routes::TABLE
        .iter()
        .map(|route| (route.method.as_str(), route.path))
        .collect();
    assert_eq!(
        indexed, table,
        "README.md indexes different routes than the route table, or in a different order"
    );
    assert!(
        readme.contains(&format!(
            "`telemetry_schema_version` ({TELEMETRY_SCHEMA_VERSION})"
        )),
        "README.md names a telemetry schema version other than {TELEMETRY_SCHEMA_VERSION}"
    );
}

#[test]
fn every_route_has_a_fixture() {
    let mapped: Vec<&str> = ROUTE_FIXTURES.iter().map(|(route, _)| *route).collect();
    assert_eq!(
        mapped,
        routes::ALL.to_vec(),
        "a route has no pinned fixture"
    );
    for (route, fixture) in ROUTE_FIXTURES {
        assert!(
            fixture_dir().join(fixture).is_file(),
            "{route} has no fixture at tests/fixtures/{fixture}"
        );
    }
}

/// What starts version control or a host's CLI, or names a host's API, as Rust,
/// TypeScript or a script would spell it.
const REACHES_A_HOST: [&str; 9] = [
    "api.github.com",
    "github.com/graphql",
    "Command::new",
    "child_process",
    "node:cluster",
    "Bun.spawn",
    "git2::",
    "octokit",
    "onevcs::",
];

/// Every source file below `directory`, its tests left out.
fn sources_below(directory: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).expect("a source directory") {
        let path = entry.expect("an entry").path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if path.is_dir() {
            if name != "node_modules" && name != "dist" {
                sources_below(&path, found);
            }
        } else if ["rs", "ts", "tsx", "mjs", "js"]
            .iter()
            .any(|kind| path.extension().is_some_and(|found| found == *kind))
            && !name.contains(".test.")
        {
            found.push(path);
        }
    }
}

/// The shipped budget sources below `root` that reach a host themselves, and with what.
fn budget_sources_reaching_a_host(root: &Path) -> (usize, Vec<String>) {
    let mut sources = Vec::new();
    for shipped in ["src", "apps/dag-ui/src", "packages"] {
        sources_below(&root.join(shipped), &mut sources);
    }
    sources.retain(|path| {
        path.strip_prefix(root)
            .expect("below the root")
            .to_string_lossy()
            .to_lowercase()
            .contains("budget")
    });
    let reaching = sources
        .iter()
        .flat_map(|path| {
            let text = fs::read_to_string(path).expect("a source");
            REACHES_A_HOST
                .iter()
                .filter(|call| text.contains(**call))
                .map(|call| format!("{}: {call}", path.display()))
                .collect::<Vec<_>>()
        })
        .collect();
    (sources.len(), reaching)
}

/// The repository source scan: budgets reach GitHub and version control only
/// through the mounted `onebudgetspec-ui` API, so no source here added for them
/// starts a program or names a host's API.
#[test]
fn the_repository_source_scan_finds_no_budget_source_that_reaches_a_host() {
    let (scanned, reaching) = budget_sources_reaching_a_host(Path::new(env!("CARGO_MANIFEST_DIR")));
    assert!(scanned >= 3, "the scan read {scanned} sources");
    assert_eq!(reaching, Vec::<String>::new());

    // The same scan over a tree where each side plants one.
    let planted = tempfile::tempdir().expect("a tree");
    for (file, text) in [
        ("src/budgets/mod.rs", "std::process::Command::new(\"gh\")"),
        (
            "apps/dag-ui/src/features/budgets/api.ts",
            "fetch(\"https://api.github.com/repos\")",
        ),
        ("packages/dag-model/src/budgets.ts", "export {};"),
    ] {
        let path = planted.path().join(file);
        fs::create_dir_all(path.parent().expect("a directory")).expect("the directory");
        fs::write(path, text).expect("a source");
    }
    let (scanned, reaching) = budget_sources_reaching_a_host(planted.path());
    assert_eq!((scanned, reaching.len()), (3, 2), "{reaching:?}");
}

/// Budgets are read from their own routes once the first screen is drawn, so what
/// a run answers with first, whichever view opens it, names none.
#[test]
fn a_runs_first_answer_carries_no_budget_field() {
    fn named(value: &Value, found: &mut Vec<String>) {
        match value {
            Value::Object(members) => {
                for (key, member) in members {
                    if key.contains("budget") {
                        found.push(key.clone());
                    }
                    named(member, found);
                }
            }
            Value::Array(values) => values.iter().for_each(|value| named(value, found)),
            _ => {}
        }
    }
    let budget_fields = |fixture: &str| {
        let document: Value = serde_json::from_str(&read_fixture(fixture)).expect("JSON");
        let mut found = Vec::new();
        named(&document, &mut found);
        found
    };
    for first in [
        "run.json",
        "run-timeline.json",
        "subscriptions.json",
        "subscription-frames.json",
    ] {
        assert_eq!(budget_fields(first), Vec::<String>::new(), "{first}");
    }
    // The reading that finds none above finds them where they are served.
    assert!(!budget_fields("run-budgets.json").is_empty());
}

/// What llmlint decided is read from its own routes when a session opens, so what a
/// run answers with first carries none of it: only the time and usage of its judges,
/// which the run's telemetry served before.
#[test]
fn a_runs_first_answer_carries_no_llmlint_result() {
    fn keys(value: &Value, found: &mut std::collections::BTreeSet<String>) {
        match value {
            Value::Object(members) => members.iter().for_each(|(key, member)| {
                found.insert(key.clone());
                keys(member, found);
            }),
            Value::Array(values) => values.iter().for_each(|value| keys(value, found)),
            _ => {}
        }
    }
    let of = |fixture: &str| {
        let document: Value = serde_json::from_str(&read_fixture(fixture)).expect("JSON");
        document
    };
    let result = of("run-llmlint.json");
    // Names only llmlint's document has: every one of these is on the result's route.
    let marks = ["rule_set", "outcomes", "discovered_by", "harness_labels"];
    for mark in marks {
        assert!(result["run"].get(mark).is_some(), "{mark}");
    }
    let measured = [
        "llmlint",
        "llmlint_model",
        "llmlint_model_ms",
        "llmlint_seconds",
    ];
    for first in [
        "run.json",
        "run-timeline.json",
        "subscriptions.json",
        "subscription-frames.json",
    ] {
        let mut found = std::collections::BTreeSet::new();
        keys(&of(first), &mut found);
        let results: Vec<_> = found
            .iter()
            .filter(|key| {
                marks.contains(&key.as_str())
                    || (key.contains("llmlint") && !measured.contains(&key.as_str()))
            })
            .collect();
        assert_eq!(results, Vec::<&String>::new(), "{first}");
    }
}

/// The fields schema 15 adds to a run-list payload, each optional and each
/// absent unless there is something to report.
///
/// Named here because the gate below has to be able to tell "a field this change
/// added" from "a field that appeared without anyone deciding to add it", which
/// is the whole difference between an additive version and a broken one.
const ADDED_AT_15: [&str; 2] = ["unreadable", "missing"];

/// Every leaf of `expected` that `served` does not carry with the same value.
///
/// Field by field rather than a whole-document comparison, because what is being
/// asked is not "are these the same document" — the gate above already asks that
/// — but "is every field a client already reads still there, still meaning what
/// it meant". A whole-document comparison answers both at once and says which
/// only by printing two payloads at a reader.
fn fields_missing_from(expected: &Value, served: &Value, at: &str) -> Vec<String> {
    match expected {
        Value::Object(fields) => fields
            .iter()
            .flat_map(|(key, value)| {
                let path = if at.is_empty() {
                    key.clone()
                } else {
                    format!("{at}.{key}")
                };
                match served.get(key) {
                    Some(found) => fields_missing_from(value, found, &path),
                    None => vec![format!("{path} is gone")],
                }
            })
            .collect(),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .flat_map(|(index, item)| {
                let path = format!("{at}[{index}]");
                match served.get(index) {
                    Some(found) => fields_missing_from(item, found, &path),
                    None => vec![format!("{path} is gone")],
                }
            })
            .collect(),
        leaf if leaf == served => Vec::new(),
        leaf => vec![format!("{at} was {leaf} and is now {served}")],
    }
}

/// **A client written against the previous payload reads what this build
/// serves.**
///
/// The run list is the payload this change moves, and what it owes every client
/// already reading it is that nothing was taken away and nothing changed
/// meaning. Asserted field by field against the checked-in golden, and then in
/// the other direction: the only keys the served payload has that the golden's
/// own shape does not are the ones this version declares it adds, so a field
/// that appeared without anybody deciding to is a failure rather than a
/// surprise a client discovers.
///
/// The envelope's schema version is the one thing that *did* move, and it is
/// checked as such rather than compared.
#[test]
fn every_field_the_run_list_served_before_is_served_with_the_same_value() {
    let (_workspace, root) = fixture_run::workspace();
    fixture_run::write(&root, fixture_run::RUN_ID);
    fixture_run::write(&root, fixture_run::OTHER_RUN_ID);
    let served = store_over(&root)
        .runs(&RunsQuery::Page(RunsPage {
            include_settled: true,
            ..RunsPage::default()
        }))
        .expect("the run list serves");
    let mut served: Value = serde_json::to_value(&served).expect("the envelope serializes");
    served["observed_at"] = Value::String(OBSERVED_AT.to_owned());

    let golden: Value = serde_json::from_str(&read_fixture("runs.json")).expect("runs.json");
    let gone = fields_missing_from(&golden, &served, "");
    assert!(
        gone.is_empty(),
        "the run list no longer serves what it served: {gone:?}"
    );

    // And the other direction, so an addition is a decision rather than a
    // discovery. Only the envelope's top level is checked: every field *inside*
    // a row was compared above, and a row this version adds nothing to cannot
    // grow one without the golden growing it too.
    let added: Vec<&String> = served
        .as_object()
        .expect("an envelope")
        .keys()
        .filter(|key| golden.get(key).is_none())
        .collect();
    for key in &added {
        assert!(
            ADDED_AT_15.contains(&key.as_str()),
            "the run list grew a field nothing declared: {key}"
        );
    }

    assert_eq!(golden["api_version"], json!(API_VERSION));
    assert_eq!(
        golden["telemetry_schema_version"],
        json!(TELEMETRY_SCHEMA_VERSION),
        "the golden and the constant disagree about which schema this is"
    );
}

/// Every run shape this suite can write, for the gate below.
///
/// Named rather than one representative run: the two readings agree trivially on
/// a settled run and the states they could come apart on are the awkward ones —
/// a run whose journal nothing can fold, one stopped mid-flight, one whose
/// driver is a process on *this* host, one that has recorded nothing but its
/// launch.
type RunShape = (&'static str, fn(&Path) -> String);

/// Where the run each shape writes lives, once written.
fn shapes() -> Vec<RunShape> {
    vec![
        ("a settled run", |root| {
            fixture_run::write(root, fixture_run::RUN_ID);
            fixture_run::RUN_ID.to_owned()
        }),
        ("a run still being driven", |root| {
            fixture_run::write_live(root, fixture_run::RUN_ID);
            fixture_run::RUN_ID.to_owned()
        }),
        ("a run that recorded only its launch", |root| {
            fixture_run::write_launched(root, fixture_run::RUN_ID);
            fixture_run::RUN_ID.to_owned()
        }),
        ("a run with no journal to fold", |root| {
            fixture_run::write_recorded_only(root, fixture_run::RECORDED_ONLY_RUN_ID);
            fixture_run::RECORDED_ONLY_RUN_ID.to_owned()
        }),
        ("a run stopped mid-flight", |root| {
            fixture_run::write_stopped_mid_flight(root, fixture_run::RUN_ID);
            fixture_run::RUN_ID.to_owned()
        }),
        ("a preserved run", |root| {
            fixture_run::write_preserved(root, fixture_run::RUN_ID);
            fixture_run::RUN_ID.to_owned()
        }),
        ("a run whose lanes were measured", |root| {
            fixture_run::write_lanes(root, fixture_run::RUN_ID);
            fixture_run::RUN_ID.to_owned()
        }),
        // The endings and the pause the engine's listing word reads, which a
        // restatement of `SETTLED` over the driver's word would miss: a graph
        // that converged with a node `failed`, held to the closure rule and not,
        // and a run nothing drives whose one node is a human action nobody took.
        // A run reads as ended only once nothing drives it, and a driver recorded
        // on another host reads as live, so the failed graphs name one proved
        // gone on this host.
        ("a run that ended with a failed node", |root| {
            fixture_run::write_converged_with_a_failure(
                root,
                fixture_run::CONVERGED_FAILED_RUN_ID,
                false,
            );
            driven_by(root, fixture_run::CONVERGED_FAILED_RUN_ID, 0x7FFF_FFF0);
            fixture_run::CONVERGED_FAILED_RUN_ID.to_owned()
        }),
        (
            "a run owed its closure that ended with a failed node",
            |root| {
                fixture_run::write_converged_with_a_failure(
                    root,
                    fixture_run::CONVERGED_FAILED_RUN_ID,
                    true,
                );
                driven_by(root, fixture_run::CONVERGED_FAILED_RUN_ID, 0x7FFF_FFF0);
                fixture_run::CONVERGED_FAILED_RUN_ID.to_owned()
            },
        ),
        ("an undriven run waiting on a human node", |root| {
            let launched_from = root.parent().expect("a workspace above the runs root");
            fixture_run::write_awaiting_attestation(root, fixture_run::RUN_ID, launched_from);
            fixture_run::RUN_ID.to_owned()
        }),
        // The two that reach the pid probe at all: a launch record naming any
        // other host resolves toward live without asking the process table.
        ("a run this very process is driving", |root| {
            fixture_run::write_live(root, fixture_run::RUN_ID);
            driven_by(root, fixture_run::RUN_ID, std::process::id());
            fixture_run::RUN_ID.to_owned()
        }),
        ("a run whose driver on this host is gone", |root| {
            fixture_run::write_live(root, fixture_run::RUN_ID);
            // Above the kernel's own maximum on every platform this runs on, so
            // it is a pid nothing can be holding.
            driven_by(root, fixture_run::RUN_ID, 0x7FFF_FFF0);
            fixture_run::RUN_ID.to_owned()
        }),
    ]
}

/// Rewrite a run's launch record to name a driver on **this** host.
///
/// The host is asked of the reading under test rather than of this test, because
/// the whole question the probe answers is whether the recorded host is the one
/// doing the reading — and a second way of naming it here would be a gate that
/// passed while the two disagreed.
fn driven_by(root: &Path, run: &str, pid: u32) {
    let record = root.join(run).join("launch.json");
    let mut launch: Value =
        serde_json::from_str(&fs::read_to_string(&record).expect("the launch record"))
            .expect("the launch record is json");
    let fields = launch.as_object_mut().expect("a mapping");
    fields.insert("pid".into(), serde_json::json!(pid));
    fields.insert(
        "host".into(),
        serde_json::json!(onepipeline_ui::liveness::hostname()),
    );
    fs::write(
        &record,
        format!("{}\n", serde_json::to_string_pretty(&launch).expect("json")),
    )
    .expect("rewrite the launch record");
}

/// **The row a listing serves is the row a fold produces.**
///
/// This is the check `src/liveness.rs` is written against. That module restates
/// a reading the SDK owns — how a run is being driven — because the SDK's own
/// entry point takes the fold that a bounded listing exists in order not to
/// take. A restatement with nothing holding it to its original is a row an
/// operator has to disbelieve, so both readings are run over the same run
/// directories and compared field by field: `payload::run_row` out of the
/// bounded summary, and `payload::run_summary` out of `RunView::open` and the
/// SDK's own `liveness_word`.
///
/// One telemetry document is handed to both, because where a row's clock comes
/// from is not what this gate is about — the two readings of *that* are held
/// together end to end, over a real process, by
/// `tests/e2e/server.rs`'s `a_rows_clock_and_the_details_are_one_reading`.
#[test]
fn a_row_read_from_the_summary_is_the_row_a_fold_produces() {
    let mut read = std::collections::BTreeSet::new();
    for (shape, write) in shapes() {
        let (_workspace, root) = fixture_run::workspace();
        let run = write(&root);
        let paths = RunPaths::under(&root, &run);
        // Taken first, because this is the read that folds and caches for a run
        // whose summary is not there — which is every run a fixture writes.
        let summary = RunSummary::of(&paths).unwrap_or_else(|err| panic!("{shape}: {err}"));
        let view = RunView::open(&paths).unwrap_or_else(|err| panic!("{shape}: {err}"));
        let id = RunId::try_from(run.as_str()).expect("a usable run id");
        let clock = onepipeline_ui::telemetry::of_aggregate(&id, &summary.timing).ok();
        assert!(clock.is_some(), "{shape}: the summary carries no clock");
        read.insert(onepipeline_ui::liveness::word(&summary));
        assert_eq!(
            onepipeline_ui::payload::run_row(&id, &summary, &paths, clock.as_ref()),
            onepipeline_ui::payload::run_summary(&view, clock.as_ref()),
            "{shape}: the bounded reading and the fold describe different runs"
        );
    }
    // The words a restatement of the engine's would have missed, so a shape
    // that stopped reaching one is a gate that stopped holding it.
    for word in ["ENDED failed", "ENDED stopped", "PAUSED"] {
        assert!(
            read.contains(word),
            "no shape read as {word}; the shapes read {read:?}"
        );
    }
}

/// Serve every route against a real recorded run and hold the result to the
/// checked-in goldens.
///
/// The fixtures are not hand-written claims about the payloads: they are what
/// this server made of the run directory in `tests/support/fixture_run.rs`,
/// which is a directory the onepipeline SDK itself writes. A payload change is
/// therefore a golden change in the same commit, and re-running with
/// `UPDATE_CONTRACT_FIXTURES=1` is how that change is made deliberately.
#[test]
fn every_route_serves_the_payload_its_golden_pins() {
    let (_workspace, root) = fixture_run::workspace();
    fixture_run::write(&root, fixture_run::RUN_ID);
    fixture_run::write(&root, fixture_run::OTHER_RUN_ID);
    // The sessions the run's launches wrote, so the detail's `agent_count` is
    // pinned over a run that launched some.
    fixture_run::point_sessions(&root, fixture_run::RUN_ID);
    let store = store_over(&root);
    let run = RunId::try_from(fixture_run::RUN_ID).expect("valid");

    // The timings in these goldens are `onepipeline`'s own document, folded
    // in-process, and every one of them is `null` when that fold produced a
    // document this build refuses. So a refusal would quietly rewrite the
    // goldens to say the run had no clock — checked here rather than discovered
    // in a diff.
    let served = store
        .run(
            &run,
            &RunQuery {
                include_conversations: false,
                filter: None,
            },
        )
        .expect("the fixture run serves");
    assert!(
        !served.payload["run"]["timing"]["wall_ms"].is_null(),
        "the SDK's fold of the fixture run's telemetry was refused, so every timing here \
         would be pinned absent — read the server's own account of why on stderr"
    );

    let served: [(&str, Value); 9] = [
        // The judge's conversation of a settled dispatch and the worker
        // conversation it ruled on: the two directions of schema 31's tie, each
        // golden carrying one, so the browser's parser and this server fail
        // together.
        (
            "run-judge-conversation.json",
            enveloped(
                store.conversation(
                    &run,
                    &ConversationId::try_from(fixture_run::REVIEW_JUDGE_CONVERSATION_ID)
                        .expect("valid"),
                ),
            ),
        ),
        (
            "run-judged-conversation.json",
            enveloped(store.conversation(
                &run,
                &ConversationId::try_from(fixture_run::REVIEW_CONVERSATION_ID).expect("valid"),
            )),
        ),
        (
            "runs.json",
            enveloped(store.runs(&RunsQuery::Page(RunsPage {
                include_settled: true,
                ..RunsPage::default()
            }))),
        ),
        (
            "run.json",
            enveloped(store.run(
                &run,
                &RunQuery {
                    include_conversations: true,
                    filter: None,
                },
            )),
        ),
        (
            "run-timeline.json",
            enveloped(store.timeline(
                &run,
                &TimelineQuery {
                    scope: TimelineScope::Node {
                        node: NodeId::try_from(fixture_run::NODE_ID).expect("valid"),
                    },
                    filter: None,
                },
            )),
        ),
        ("run-timeline-events.json", {
            let hub = onepipeline_ui::live::Hub::new(
                store_over(&root),
                std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            );
            enveloped(hub.timeline_events(
                &run,
                &TimelineEventsQuery {
                    owner: PageOwner::Node(NodeId::try_from(fixture_run::NODE_ID).expect("valid")),
                    span: None,
                    cursor: None,
                    from: None,
                    to: None,
                    filter: None,
                    limit: EventsPageLimit::try_from(2).expect("in range"),
                },
            ))
        }),
        (
            "run-conversation.json",
            enveloped(store.conversation(
                &run,
                &ConversationId::try_from(fixture_run::CONVERSATION_ID).expect("valid"),
            )),
        ),
        (
            "run-artifact.json",
            enveloped(store.artifact(
                &run,
                &ArtifactId::try_from(fixture_run::ARTIFACT_ID).expect("valid"),
            )),
        ),
        (
            "events.json",
            serde_json::to_value(
                store
                    .events(&EventsQuery::default())
                    .expect("the stream opens")
                    .next()
                    .expect("a fresh snapshot opens every connection"),
            )
            .expect("serialize the frame"),
        ),
    ];

    for (name, document) in served {
        pin(name, document);
    }
}

/// Hold one served document to its golden, or rewrite the golden deliberately.
fn pin(name: &str, document: Value) {
    pin_under(name, document, None);
}

/// [`pin`], for a document that may name the runs root it was read from.
fn pin_under(name: &str, document: Value, root: Option<&Path>) {
    let rendered = canonical(&normalized_under(document, root));
    if std::env::var_os(UPDATE).is_some() {
        fs::write(fixture_dir().join(name), &rendered).expect("rewrite the golden");
        return;
    }
    assert_eq!(
        rendered,
        read_fixture(name),
        "tests/fixtures/{name} is not what the server serves — \
         re-run with {UPDATE}=1 to accept the change deliberately"
    );
}

/// The read verbs, served against the settled fixture run and pinned.
///
/// Every one is `onepipeline::verbs` over the same directory
/// `every_route_serves_the_payload_its_golden_pins` serves the read routes
/// against, so what these goldens pin is the envelope this crate owns around
/// the SDK's own result — the grouped listing in its order and the CLI's own
/// renderings.
#[test]
fn every_read_verb_serves_the_payload_its_golden_pins() {
    // `status` renders the provider-health block the engine reads through its
    // own sibling, which is a probe of this host's identities and quotas — the
    // same block `onepipeline status RUN` prints. Pointed at an executable that
    // is not there, at the engine's own documented override, so the golden pins
    // the run's standing rather than this host's quota at the moment of the
    // read. Nothing else in this binary consults the sibling.
    std::env::set_var(
        "ONEPIPELINE_ONEAGENTGRAPH_BIN",
        "/nonexistent/onepipeline-ui-contract/oneagentgraph",
    );
    // `host` opens with the name of the host doing the reading, which the
    // engine takes from `HOSTNAME` before it asks the system — so the golden
    // pins a named host rather than whichever machine ran the suite. No
    // fixture run was recorded on this name, so every liveness verdict below
    // is the one a reader on any other host reaches.
    std::env::set_var("HOSTNAME", READING_HOST);
    let (workspace, root) = fixture_run::workspace();
    // `host` and `status` carry a free-space line per filesystem among the runs
    // root and the `onevcs` state root the lifecycle workspaces are cut under.
    // That root is this workspace's own, empty — beside the runs root as every
    // served journey's is — rather than the operator's, so the golden pins the
    // one line a shared filesystem reads as on any host, not this host's mounts.
    let onevcs_home = workspace.path().join("onevcs-home");
    fs::create_dir_all(&onevcs_home).expect("an empty onevcs state root");
    std::env::set_var("ONEVCS_HOME", &onevcs_home);
    fixture_run::write(&root, fixture_run::RUN_ID);
    fixture_run::write(&root, fixture_run::OTHER_RUN_ID);
    // One run's launches wrote sessions and the other's wrote none, so the
    // project's union and its count are pinned over both cases at once.
    fixture_run::point_sessions(&root, fixture_run::RUN_ID);
    let store = store_over(&root);
    let run = RunId::try_from(fixture_run::RUN_ID).expect("valid");
    let node = NodeId::try_from(fixture_run::NODE_ID).expect("valid");
    let project = ProjectId::try_from(fixture_run::PLAN_PROJECT).expect("the fixture's project");

    let served: [(&str, Value); 13] = [
        ("projects.json", enveloped(store.projects())),
        ("project.json", enveloped(store.project(&project))),
        ("run-agents.json", enveloped(store.agents(&run))),
        (
            "run-node-agents.json",
            enveloped(store.node_agents(&run, &node)),
        ),
        (
            "project-agents.json",
            enveloped(store.project_agents(&project)),
        ),
        (
            "unwatched.json",
            enveloped(
                store_over(&root)
                    .acting_as(Some(
                        &SessionId::try_from(fixture_run::SESSION.to_owned())
                            .expect("the fixture's session"),
                    ))
                    .unwatched(),
            ),
        ),
        ("host.json", enveloped(store.host())),
        ("run-status.json", enveloped(store.status(&run))),
        ("run-results.json", enveloped(store.results(&run))),
        ("goals.json", enveloped(store.goals())),
        ("run-goals.json", enveloped(store.run_goals(&run))),
        (
            "run-transcript.json",
            enveloped(store.transcript(
                &run,
                &TranscriptQuery {
                    node: Some(NodeId::try_from(fixture_run::NODE_ID).expect("valid")),
                },
            )),
        ),
        ("run-telemetry.json", enveloped(store.telemetry(&run))),
    ];
    for (name, document) in served {
        pin_under(name, document, Some(&root));
    }
}

/// The verbs that write, each served once against a fresh copy of a fixture
/// run and pinned.
///
/// Each is the engine's own verb over a run nothing is driving, which is what
/// lets every one of them succeed without a driver. What the goldens pin is the
/// stop and the shutdown reports, projected from the SDK's own results.
#[test]
fn every_write_verb_serves_the_payload_its_golden_pins() {
    let run = RunId::try_from(fixture_run::RUN_ID).expect("valid");

    // A stop, as the session the fixture's launch record names.
    let (_stopping, stop_root) = fixture_run::workspace();
    fixture_run::write(&stop_root, fixture_run::RUN_ID);
    let stopping = store_over(&stop_root).acting_as(Some(
        &SessionId::try_from(fixture_run::SESSION.to_owned()).expect("the fixture's session"),
    ));
    pin(
        "run-stop.json",
        enveloped(stopping.stop(&run, &StopRequest::default())),
    );

    // A shutdown of the one run, as its owner, with the default body; and one
    // of the whole host, over this session's run and another session's. Each
    // over a copy of its own, reading an `onevcs` state root of its own — empty,
    // so the report's last section is pinned as none rather than as whatever
    // this host holds. The engine reads that root off its environment, so this
    // process names it for the length of the calls, as it names the session
    // for the adoption below.
    let onevcs_home = tempfile::tempdir().expect("an empty onevcs state root");
    std::env::set_var("ONEVCS_HOME", onevcs_home.path());
    let (_host, host_root) = fixture_run::workspace();
    fixture_run::write(&host_root, fixture_run::RUN_ID);
    fixture_run::write(&host_root, fixture_run::OTHER_RUN_ID);
    fixture_run::launched_by(
        &host_root,
        fixture_run::OTHER_RUN_ID,
        "codex",
        fixture_run::LIVE_SESSION,
    );
    let host = enveloped(
        store_over(&host_root)
            .acting_as(Some(
                &SessionId::try_from(fixture_run::SESSION.to_owned())
                    .expect("the fixture's session"),
            ))
            .shutdown(&ShutdownRequest {
                scope: ShutdownScope::Host,
                grace: Some(30),
                force: false,
            }),
    );
    std::env::remove_var("ONEVCS_HOME");
    pin_under("shutdown.json", host, Some(&host_root));

    // A sealed node's whole conversation, unsealed with its domain's key: what
    // the person's browser is answered, every record in order.
    let (sealed, sealed_root) = fixture_run::workspace();
    let (key, _) = sealed_run::write_sealed_run(sealed.path(), &sealed_root);
    let key = onepipeline_ui::contract::DomainKeyText::try_from(key.as_str())
        .expect("the domain's key, as hex");
    pin(
        "run-node-unsealed.json",
        enveloped(store_over(&sealed_root).unseal(
            &RunId::try_from(sealed_run::SEALED_RUN).expect("valid"),
            &NodeId::try_from(sealed_run::SEALED_NODE).expect("valid"),
            &key,
        )),
    );
}

/// The envelope a route served, as JSON, or the failure that stops the golden
/// being written at all.
fn enveloped(served: Result<Envelope<Value>, ApiError>) -> Value {
    serde_json::to_value(served.expect("the fixture run serves every route")).expect("serialize")
}

/// The pid a golden claims a retained driver was given.
///
/// The one other value no golden can pin: the kernel hands it out, so it is
/// replaced as the read's instant is, and the test that pins it holds the
/// served one to being a pid.
const DRIVER_PID: u64 = 4242;

/// Where a golden says the runs root was.
///
/// A rendered verb names the root it read — `host` and `goals` open with it —
/// and a temporary workspace's path is new on every run of the suite, so it is
/// replaced wherever a served string carries it.
const RUNS_ROOT: &str = "/a-workspace/runs";

/// Where a golden says a producing library's scratch was.
///
/// A settled member's report is retained from the path its settlement names,
/// which is that library's own scratch — gone by the time anything reads the
/// run, and new on every write of the fixture — and the CLI's transcript
/// rendering prints the path as recorded. Replaced wherever a served string
/// carries one, so the golden pins the rendering and not a directory name.
const SCRATCH: &str = "/a-scratch";

/// `text` with every temporary directory `tempfile` made replaced by
/// [`SCRATCH`]: the process's temporary directory, `.tmp`, and the six
/// characters that library draws.
///
/// The prefix is joined rather than formatted because the temporary directory
/// is spelled with a trailing separator on some hosts — macOS's `TMPDIR` is one
/// — and `tempfile` joins onto it exactly as this does, so the two spell the
/// directory the same way. The separators below the drawn characters are
/// replaced too, so a path a Windows host recorded reads as the golden does.
fn without_scratch(text: &str) -> String {
    scratch_replaced(
        text,
        &std::env::temp_dir().join(".tmp").display().to_string(),
        std::path::MAIN_SEPARATOR,
    )
}

/// [`without_scratch`]'s reading, over a `prefix` and a `separator` passed in
/// rather than taken from the host — so the spelling a platform this suite is
/// not running on would record can be held to the golden here, on the host that
/// is running it.
fn scratch_replaced(text: &str, prefix: &str, separator: char) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(prefix) {
        out.push_str(&rest[..at]);
        out.push_str(SCRATCH);
        rest = &rest[at + prefix.len()..];
        let drawn = rest
            .char_indices()
            .take(6)
            .take_while(|(_, c)| c.is_ascii_alphanumeric())
            .last()
            .map_or(0, |(index, c)| index + c.len_utf8());
        rest = &rest[drawn..];
        // Every separator below the scratch, not only the first: a session file
        // sits under its store's project directory, so a served path reaches
        // three components down and the golden spells all of them with `/`. The
        // walk ends where a path component cannot continue, because a scratch
        // path is also printed inside rendered prose.
        while let Some(under) = rest.strip_prefix(separator) {
            out.push('/');
            let end = under
                .find(|c: char| c == separator || c.is_whitespace())
                .unwrap_or(under.len());
            out.push_str(&under[..end]);
            rest = &under[end..];
        }
    }
    out.push_str(rest);
    out
}

/// Where a golden says this host's free space was.
///
/// The engine's `host` and `status` renderings carry a `free space:` line for
/// each filesystem among the runs root and the directory the linked `onevcs`
/// cuts its lifecycle worktrees under. Both readings are the machine's rather
/// than the payload's: how much is free changes between two reads on one host,
/// and the workspaces root is that host's own path. So a golden that pinned the
/// bytes would pass on the machine that wrote it and nowhere else.
///
/// What the goldens keep is that the reading is served and where in the
/// rendering it sits. What it *says* is the engine's own contract, held there
/// rather than here: this crate's is the envelope around it.
const FREE_SPACE: &str = "free space: <this host's own reading>";

/// `text` with every `free space:` line replaced by [`FREE_SPACE`], keeping the
/// indentation the engine gave it.
///
/// Matched on the line's opening words rather than on what follows them,
/// because what follows differs by case — one measurement, two roots that share
/// a device, or a sentence saying a root could not be read at all — and every
/// one of those is an answer about this host.
fn without_free_space(text: &str) -> String {
    text.split_inclusive('\n')
        .map(|line| {
            let body = line.trim_start_matches(' ');
            if !body.starts_with("free space:") {
                return line.to_owned();
            }
            let indent = &line[..line.len() - body.len()];
            let terminator = if line.ends_with('\n') { "\n" } else { "" };
            format!("{indent}{FREE_SPACE}{terminator}")
        })
        .collect()
}

/// A free-space reading is redacted in every shape the engine renders one.
///
/// The three cases are one code path in the engine and three sentences out of
/// it, so a reading that redacted only the one this host happens to produce
/// would leave the other two to fail on a host that produces them — which is
/// the whole failure this redaction exists to prevent, arriving later.
#[test]
fn every_shape_of_a_free_space_reading_is_redacted() {
    let redacted = |line: &str| without_free_space(&format!("host a-reading-host\n{line}"));
    let expected = format!("host a-reading-host\n  {FREE_SPACE}\n");
    assert_eq!(
        redacted(
            "  free space: 52.2 GiB of 289.6 GiB (18% free) on the filesystem holding the runs \
             root /a-workspace/runs and the lifecycle workspaces under /home/someone/.onevcs\n"
        ),
        expected
    );
    assert_eq!(
        redacted("  free space: 1.0 GiB of 2.0 GiB (50% free) on the filesystem holding the runs root /a-workspace/runs\n"),
        expected
    );
    assert_eq!(
        redacted(
            "  free space: could not be read for the lifecycle workspaces, because the linked \
             onevcs could not resolve its state root: no home, so what is free there is unknown\n"
        ),
        expected
    );
    // And a line that merely mentions the words is not one of them: the reading
    // is a line of its own, and prose about it is a settled member's to write.
    let prose = "  report worker said the free space: line was missing\n";
    assert_eq!(redacted(prose), format!("host a-reading-host\n{prose}"));
}

/// A scratch path reads as the golden spells it whichever separator wrote it.
///
/// A session file sits under its store's project directory, so a served path
/// reaches several components below the scratch and a Windows host records
/// every one of those separators as `\`. The goldens spell one path for every
/// platform, so this reading has to answer the same for both separators — and
/// the leg that would otherwise catch it is one this suite cannot run on, which
/// is why the separator is given rather than read off the host.
#[test]
fn a_scratch_path_reads_as_the_golden_whichever_separator_recorded_it() {
    let session = |temp: &str, separator: char| {
        let recorded = format!(
            "{temp}{separator}.tmpA1b2C3{separator}oneharness-history{separator}\
             a-recording-host-workspace{separator}monitor-20260807T120000Z-3163600.jsonl"
        );
        scratch_replaced(&recorded, &format!("{temp}{separator}.tmp"), separator)
    };
    let golden = "/a-scratch/oneharness-history/a-recording-host-workspace/\
                  monitor-20260807T120000Z-3163600.jsonl";
    assert_eq!(session("/tmp", '/'), golden);
    assert_eq!(
        session(r"C:\Users\runneradmin\AppData\Local\Temp", '\\'),
        golden
    );
    // A scratch path is also printed inside rendered prose — a settled member's
    // report is — so the walk stops where the path does rather than reading on
    // into the words after it.
    assert_eq!(
        scratch_replaced(
            "  report worker C:\\Temp\\.tmpA1b2C3\\report.json\n    user\n",
            r"C:\Temp\.tmp",
            '\\'
        ),
        "  report worker /a-scratch/report.json\n    user\n"
    );
}

/// The name of the host a golden says did the reading.
///
/// A rendered verb names the host it ran on — `host` opens with it — and the
/// engine reads that name from `HOSTNAME` before it asks the system, so the
/// test that pins the rendering names one rather than pinning the machine the
/// suite happened to run on.
const READING_HOST: &str = "a-reading-host";

/// The same document with the read's own instant — and a retained driver's
/// pid, every scratch directory, and the
/// workspace's `root` where one is named — replaced, wherever they appear.
fn normalized_under(document: Value, root: Option<&Path>) -> Value {
    match document {
        Value::Object(fields) => Value::Object(
            fields
                .into_iter()
                .map(|(key, value)| {
                    if key == "observed_at" {
                        (key, Value::String(OBSERVED_AT.to_owned()))
                    } else if key == "free_bytes" || key == "total_bytes" {
                        // Host capacity changes while the suite runs. The real HTTP
                        // journey checks the SDK's measured values; this golden pins shape.
                        (
                            key,
                            if value.is_null() {
                                Value::Null
                            } else {
                                json!(1)
                            },
                        )
                    } else if key == "pid" {
                        (key, json!(DRIVER_PID))
                    } else {
                        (key, normalized_under(value, root))
                    }
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(
            items
                .into_iter()
                .map(|item| normalized_under(item, root))
                .collect(),
        ),
        Value::String(text) => Value::String(without_free_space(&without_scratch(&match root {
            Some(root) => text.replace(&root.display().to_string(), RUNS_ROOT),
            None => text,
        }))),
        other => other,
    }
}

/// The liveness body, and the release it names.
///
/// The version is the point of the second field: a golden carrying a release
/// this crate no longer links would have a host prove its engine and its reader
/// match against a number nothing kept true, so the SDK pin and this golden move
/// in one change or this fails.
#[test]
fn the_health_body_round_trips_and_names_the_release_this_crate_links() {
    let raw = read_fixture("healthz.json");
    let health: Health = serde_json::from_str(&raw).expect("parse healthz.json");
    assert_eq!(health.status, HealthStatus::Ok);
    assert_eq!(
        health.onepipeline_version.as_str(),
        onepipeline::VERSION,
        "tests/fixtures/healthz.json pins an `onepipeline` release this crate does not link"
    );
    assert_eq!(canonical(&health), raw);

    // The field is a validated release, not a string: a liveness body claiming a
    // release nobody could have published is refused at the parse rather than
    // compared against.
    for refused in [
        r#"{"status":"ok","onepipeline_version":"0.7"}"#,
        r#"{"status":"ok","onepipeline_version":"latest"}"#,
        r#"{"status":"ok","onepipeline_version":"0.7.x"}"#,
        r#"{"status":"ok","onepipeline_version":""}"#,
        r#"{"status":"ok","onepipeline_version":"0.7.3-"}"#,
        // Bounded, so a body nobody published cannot become an unbounded string
        // a host then repeats in whatever it renders the comparison into.
        r#"{"status":"ok","onepipeline_version":"0.7.3-000000000000000000000000000000000000000000000000000000000000000"}"#,
    ] {
        assert!(
            serde_json::from_str::<Health>(refused).is_err(),
            "{refused} parsed as a liveness body"
        );
    }

    // The grammar is cargo's, not a shape that merely looks like it: a string no
    // registry could have served must not become a `Release` that a host then
    // compares its engine against as if it had.
    for refused in [
        "0.7",
        "0.7.3.1",
        "0.7.x",
        "",
        "01.2.3",
        "0.07.3",
        "1.2.3-",
        "1.2.3-alpha..1",
        "1.2.3-01",
        "1.2.3+",
        "1.2.3+one+two",
        "1.2.3+build..5",
        "1.2.3-alpha_1",
        " 1.2.3",
        // Digits, and a number no registry could have served: cargo's version
        // components are `u64`, so this one names a release nobody is running.
        "18446744073709551616.0.0",
        "1.18446744073709551616.0",
    ] {
        assert!(
            Release::try_from(refused).is_err(),
            "`{refused}` was accepted as a release"
        );
    }
    // And what cargo does publish is one, metadata and all.
    for accepted in [
        "0.7.3",
        "0.0.0",
        "1.0.0-rc.1",
        "0.7.3+build.5",
        "1.0.0-alpha-1+build-9.2",
        "1.2.3-0.3.7",
    ] {
        Release::try_from(accepted).unwrap_or_else(|err| panic!("{accepted}: {err}"));
    }
    assert_eq!(Release::linked().as_str(), onepipeline::VERSION);
}

/// The node stream's golden is a list of [`NodeStreamLine`]s, each re-serialized to
/// itself: the Rust half of the drift gate whose other half is
/// `packages/dag-model`'s schema reading the same file.
#[test]
fn the_node_stream_golden_is_the_contracts_lines() {
    let raw = read_fixture("run-timeline-node-stream.json");
    let lines: Vec<Value> = serde_json::from_str(&raw).expect("a list of lines");
    let typed: Vec<onepipeline_ui::contract::NodeStreamLine> = lines
        .iter()
        .map(|line| serde_json::from_value(line.clone()).expect("a line of the contract's"))
        .collect();
    assert!(matches!(
        typed.first(),
        Some(onepipeline_ui::contract::NodeStreamLine::Start { .. })
    ));
    assert_eq!(
        typed.last(),
        Some(&onepipeline_ui::contract::NodeStreamLine::End)
    );
    for (line, value) in typed.iter().zip(&lines) {
        assert_eq!(&serde_json::to_value(line).expect("serialize"), value);
    }
}

#[test]
fn every_enveloped_fixture_round_trips_byte_for_byte() {
    for (route, fixture) in ROUTE_FIXTURES {
        if [
            routes::HEALTHZ,
            routes::EVENTS,
            routes::SUBSCRIPTIONS,
            routes::SUBSCRIPTION,
            routes::RUN_TIMELINE_NODE_STREAM,
            routes::PROJECT_OUTPUTS,
            // onebudgetspec's own document, which `tests/e2e/budgets.rs` pins.
            routes::BUDGETS_ANY,
            // llmlint's own document, which `tests/e2e/llmlint.rs` pins.
            routes::LLMLINT_ANY,
        ]
        .contains(&route)
            || route.starts_with(routes::HUMAN_ITEMS)
        {
            // Not enveloped, and enveloped one level down, and a list of frames;
            // the human-item routes serve the engine's own records, which
            // `every_human_item_fixture_is_the_engines_record` reconciles; the
            // node stream's lines `the_node_stream_golden_is_the_contracts_lines` reads.
            continue;
        }
        let raw = read_fixture(fixture);
        let envelope: Envelope<Value> =
            serde_json::from_str(&raw).unwrap_or_else(|err| panic!("parse {fixture}: {err}"));
        assert_eq!(envelope.api_version, API_VERSION, "{fixture}");
        assert_eq!(
            envelope.telemetry_schema_version, TELEMETRY_SCHEMA_VERSION,
            "{fixture}"
        );
        assert_eq!(canonical(&envelope), raw, "{fixture} does not round-trip");
    }
}

/// `session_key` on the unwatched report: present exactly when the server acts
/// as a session — the key that session's own runs carry on their run-list rows —
/// and absent, not `null`, when it acts as none. Either way the served document
/// round-trips through the envelope byte for byte.
#[test]
fn the_acting_sessions_key_round_trips_when_present_and_is_omitted_when_absent() {
    let (_workspace, root) = fixture_run::workspace();
    fixture_run::write(&root, fixture_run::RUN_ID);
    let session = SessionId::try_from(fixture_run::SESSION.to_owned()).expect("a session");
    let acting = store_over(&root).acting_as(Some(&session));
    let nobody = store_over(&root);

    let row_key = enveloped(acting.runs(&RunsQuery::Page(RunsPage {
        include_settled: true,
        ..RunsPage::default()
    })))["runs"][0]["launch"]["session_key"]
        .clone();
    assert!(row_key.is_string(), "the fixture run names its session");

    for (store, expected) in [(&acting, Some(row_key)), (&nobody, None)] {
        let served = store.unwatched().expect("the unwatched report");
        let text = canonical(&served);
        let read: Envelope<Value> = serde_json::from_str(&text).expect("it reads back");
        assert_eq!(canonical(&read), text, "the report round-trips");
        assert_eq!(read.telemetry_schema_version, TELEMETRY_SCHEMA_VERSION);
        match expected {
            Some(key) => assert_eq!(read.payload["session_key"], key, "{text}"),
            None => {
                assert!(
                    read.payload.get("session_key").is_none(),
                    "an unattributed server names no session, not a null one: {text}"
                );
                assert!(!text.contains("session_key"), "{text}");
            }
        }
    }
}

#[test]
fn the_schema_version_the_envelope_carries_is_the_one_the_contract_names() {
    // The contract names the version in prose; the constant is what is served.
    assert_eq!(TELEMETRY_SCHEMA_VERSION, 38);
    assert!(contract_text().contains(&format!("schema {TELEMETRY_SCHEMA_VERSION}")));
    // The timeline's own meaning moves on its own, so the document names it on its
    // own: a bump nobody wrote a paragraph for is a payload a client is told
    // nothing about.
    assert_eq!(TIMELINE_SCHEMA_VERSION, 20);
    assert!(
        contract_text().contains(&format!("Timeline schema {TIMELINE_SCHEMA_VERSION}")),
        "docs/contract.md names no timeline schema {TIMELINE_SCHEMA_VERSION}"
    );
    assert_eq!(API_VERSION, 2);
    assert!(routes::RUNS.starts_with("/api/v2/"));
}

/// The paragraph of `docs/contract.md` that says what timeline schema `schema`
/// changed.
fn timeline_schema_paragraph(schema: u64) -> String {
    let opening = format!("**Timeline schema {schema} ");
    contract_text()
        .lines()
        .find(|line| line.starts_with(&opening))
        .unwrap_or_else(|| panic!("docs/contract.md has no paragraph opening {opening}"))
        .to_owned()
}

/// What the baseline journey strips as a newer schema's, and what the timeline
/// reads as a review record, are what the contract's schema paragraphs name.
#[test]
fn the_fields_and_review_kinds_a_timeline_schema_added_are_the_ones_the_contract_names() {
    for &(schema, field) in timeline_schema::TIMELINE_EVENT_ADDITIONS {
        assert!(
            schema <= u64::from(TIMELINE_SCHEMA_VERSION),
            "an addition names timeline schema {schema}, newer than the one served"
        );
        assert!(
            timeline_schema_paragraph(schema).contains(&format!("**`{field}`**")),
            "docs/contract.md's timeline schema {schema} adds no `{field}`"
        );
    }
    for &(schema, kind, field) in timeline_schema::TIMELINE_KIND_ADDITIONS {
        let paragraph = timeline_schema_paragraph(schema);
        assert!(
            schema <= u64::from(TIMELINE_SCHEMA_VERSION)
                && paragraph.contains(&format!("**`{field}`**"))
                && paragraph.contains(&format!("`{kind}`")),
            "docs/contract.md's timeline schema {schema} adds no `{field}` to `{kind}`"
        );
    }
    for &(schema, key) in timeline_schema::TIMELINE_DOCUMENT_ADDITIONS {
        assert!(
            schema <= u64::from(TIMELINE_SCHEMA_VERSION)
                && timeline_schema_paragraph(schema).contains(&format!("**`{key}`**")),
            "docs/contract.md's timeline schema {schema} adds no `{key}` to the document"
        );
    }
    // The one bump that re-keyed a field rather than adding one says so.
    assert!(
        timeline_schema::WIRE_KEYED_FIELDS <= u64::from(TIMELINE_SCHEMA_VERSION)
            && timeline_schema_paragraph(timeline_schema::WIRE_KEYED_FIELDS)
                .contains("An event's **`fields`** are every key of its record's payload, keyed by the record's own **wire key**"),
        "docs/contract.md's timeline schema {} does not say `fields` became wire-keyed",
        timeline_schema::WIRE_KEYED_FIELDS
    );
    let review = timeline_schema_paragraph(11);
    let check_labels = timeline_schema_paragraph(15);
    for record in onepipeline_ui::payload::vcs::REVIEW_RECORDS {
        let kind = record.kind;
        assert!(
            review.contains(&format!("(`{kind}`")),
            "docs/contract.md's timeline schema 11 names no `{kind}` record"
        );
        for field in record.fields() {
            assert!(
                (if record.kind == "change-check" && matches!(field, "requirement" | "url") {
                    &check_labels
                } else {
                    &review
                })
                .contains(&format!("`{field}`")),
                "docs/contract.md's timeline schema 11 says no `{kind}` carries `{field}`"
            );
        }
    }
    // The paragraph counts the records it gives `review` to.
    assert_eq!(onepipeline_ui::payload::vcs::REVIEW_RECORDS.len(), 6);
    assert!(review.contains("any of those six carries **`review`**"));
}

/// The queued span the timeline serves is the one `docs/contract.md` describes.
///
/// The document is the source of truth and this is the direction that is checked:
/// a span kind, or a field on it, that reaches the wire without reaching the
/// document is a promise nobody wrote down. Driven off a real run store recorded
/// with the engine's own hold records rather than off a list restated here, so a
/// field added to the projection and not to the prose fails here.
#[test]
fn the_contract_describes_the_queued_span_and_every_field_it_carries() {
    let (_workspace, root) = fixture_run::workspace();
    fixture_run::write_held(&root, fixture_run::HELD_RUN_ID);
    let store = store_over(&root);
    let served = store
        .timeline(
            &RunId::try_from(fixture_run::HELD_RUN_ID).expect("valid"),
            &TimelineQuery {
                scope: TimelineScope::Run,
                filter: None,
            },
        )
        .expect("the held run serves");
    let spans: Vec<&Value> = served.payload["spans"]
        .as_array()
        .expect("spans")
        .iter()
        .filter(|span| span["kind"] == json!("queued"))
        .collect();
    assert!(!spans.is_empty(), "the held run served no queued span");

    let contract = contract_text();
    assert!(
        contract.contains("`queued`"),
        "docs/contract.md does not name the `queued` span kind"
    );
    // Every field a served hold carries, and every field of every reason on it.
    let mut named: Vec<String> = Vec::new();
    for span in spans {
        named.push("reasons".to_owned());
        for reason in span["reasons"].as_array().expect("reasons") {
            named.extend(
                reason
                    .as_object()
                    .expect("a reason")
                    .keys()
                    .map(ToOwned::to_owned),
            );
        }
        if let Some(reason) = span["reasons"][0]["kind"].as_str() {
            named.push(reason.to_owned());
        }
    }
    named.sort();
    named.dedup();
    for field in named {
        assert!(
            contract.contains(&format!("`{field}`")),
            "docs/contract.md does not name `{field}`, which a served queued span carries"
        );
    }
}

/// What the budget routes take is declared twice, here and in the browser's model,
/// which must ask about every commit the server would, and for no more at once.
#[test]
fn the_browser_asks_the_budget_routes_for_what_the_server_takes() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("packages/dag-model/src/budgets.ts");
    let model = fs::read_to_string(path).expect("read the browser's budget model");
    let declared = |name: &str| {
        model
            .split_once(&format!("export const {name} = "))
            .and_then(|(_, rest)| rest.split_once(';'))
            .map(|(value, _)| value)
            .unwrap_or_else(|| panic!("the browser's model declares no {name}"))
    };
    assert_eq!(
        declared("NODE_BUDGETS_PAGE_MAX"),
        NODE_BUDGETS_PAGE_MAX.to_string()
    );
    let lengths: Vec<usize> = (0..=130)
        .filter(|&digits| CommitSha::try_from("a".repeat(digits).as_str()).is_ok())
        .collect();
    let taken: Vec<String> = lengths
        .iter()
        .map(|digits| format!("[0-9a-f]{{{digits}}}"))
        .collect();
    assert_eq!(
        declared("WHOLE_COMMIT"),
        format!("/^(?:{})$/u", taken.join("|"))
    );
}

/// The two versions move independently, and the browser client carries a copy of
/// each across the language boundary.
///
/// TypeScript cannot read a Rust constant, so this is the gate between them:
/// bump either here and the client's copy fails until it follows — which is what
/// stops a server serving one meaning while the client renders another.
#[test]
fn the_browser_clients_copy_of_each_schema_version_matches_this_one() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("packages/dag-model/src/index.ts");
    let source = fs::read_to_string(&path).unwrap_or_else(|err| {
        panic!(
            "read {}: {err} — the model that carries the copies has moved, so this gate no \
             longer guards anything",
            path.display()
        )
    });
    for declaration in [
        format!("export const TELEMETRY_SCHEMA_VERSION = {TELEMETRY_SCHEMA_VERSION};"),
        format!("export const TIMELINE_SCHEMA_VERSION = {TIMELINE_SCHEMA_VERSION};"),
    ] {
        assert!(
            source.contains(&declaration),
            "{} does not declare `{declaration}`; the client's schema versions have drifted \
             from this crate's",
            path.display()
        );
    }
}

/// What a first answer's `detail` may carry is declared twice: here, as the paths
/// the server keeps and marks loading, and in the browser client's model, whose
/// parser refuses a member outside its list. A path one side gains alone is either
/// one the server drops or one the client refuses, so the two lists are reconciled
/// here as sets. The client's list adds what every detail carries beside the kept
/// fields: the envelope's three members, `progress`, and the empty `node_details`.
#[test]
fn the_browser_clients_first_answer_paths_are_the_ones_the_server_keeps() {
    use onepipeline_ui::contract::{DETAIL_FIRST_KEPT, DETAIL_FIRST_LOADING};
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("packages/dag-model/src/index.ts");
    let source = fs::read_to_string(&path).unwrap_or_else(|err| {
        panic!(
            "read {}: {err} — the model that carries the copy has moved, so this gate no \
             longer guards anything",
            path.display()
        )
    });
    let opening = "export const FIRST_ANSWER_DETAIL_PATHS: readonly string[] = [\n";
    let start = source
        .find(opening)
        .unwrap_or_else(|| panic!("{} declares no `{opening}`", path.display()))
        + opening.len();
    let end = start + source[start..].find("];").expect("the list's end");
    let client: std::collections::BTreeSet<&str> = source[start..end]
        .lines()
        .map(|line| line.trim().trim_end_matches(',').trim_matches('"'))
        .filter(|line| !line.is_empty())
        .collect();
    let server: std::collections::BTreeSet<&str> = DETAIL_FIRST_KEPT
        .iter()
        .chain(DETAIL_FIRST_LOADING)
        .copied()
        .chain([
            "api_version",
            "telemetry_schema_version",
            "observed_at",
            "progress",
            "node_details",
        ])
        .collect();
    assert_eq!(
        client,
        server,
        "{}'s FIRST_ANSWER_DETAIL_PATHS has drifted from DETAIL_FIRST_KEPT and \
         DETAIL_FIRST_LOADING",
        path.display()
    );
}

/// A node's window is declared here and in the browser client's model, which
/// reads a node timeline's answer holding more rows than it as a contract
/// violation; the two are one number.
#[test]
fn the_browser_clients_node_window_is_the_servers() {
    use onepipeline_ui::contract::NODE_WINDOW_EVENTS;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("packages/dag-model/src/index.ts");
    let source = fs::read_to_string(&path).expect("the client's model");
    let declaration = format!("export const TIMELINE_WINDOW_EVENTS = {NODE_WINDOW_EVENTS};");
    assert!(
        source.contains(&declaration),
        "{} does not declare `{declaration}`; the client's node window has drifted from \
         this crate's",
        path.display()
    );
}

/// The node stream's rows-per-line cap is declared here and in the browser client's
/// model, whose `nodeStreamLineSchema` refuses a longer line; the two are one number.
#[test]
fn the_browser_clients_node_stream_line_cap_is_the_servers() {
    use onepipeline_ui::contract::NODE_STREAM_ROWS_PER_LINE;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("packages/dag-model/src/index.ts");
    let source = fs::read_to_string(&path).expect("the client's model");
    let spelled = NODE_STREAM_ROWS_PER_LINE
        .to_string()
        .as_bytes()
        .rchunks(3)
        .rev()
        .map(|digits| std::str::from_utf8(digits).expect("ascii digits"))
        .collect::<Vec<_>>()
        .join("_");
    let declaration = format!("export const NODE_STREAM_ROWS_PER_LINE = {spelled};");
    assert!(
        source.contains(&declaration),
        "{} does not declare `{declaration}`; the client's node stream line cap has \
         drifted from this crate's",
        path.display()
    );
}

/// The reference vocabulary is declared twice — here and in the browser client's
/// model — because a Rust enum cannot be read from TypeScript.
///
/// It is the one vocabulary that decides *behaviour* on both sides: this crate
/// reads a `worker_report`'s bytes from the run's retained copy and every other
/// kind from the run's artifact directory, and the client renders each kind as
/// what it is. A word added on one side alone is a reference a reader's model
/// rejects, so the two lists are reconciled here rather than by inspection.
#[test]
fn the_browser_clients_copy_of_the_reference_vocabulary_matches_this_one() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("packages/dag-model/src/index.ts");
    let source = fs::read_to_string(&path).unwrap_or_else(|err| {
        panic!(
            "read {}: {err} — the model that carries the copy has moved, so this gate no \
             longer guards anything",
            path.display()
        )
    });
    let words: String = ReferenceKind::ALL
        .iter()
        .map(|kind| format!("  \"{}\",\n", kind.as_str()))
        .collect();
    let declaration = format!("export const timelineReferenceKindSchema = z.enum([\n{words}]);");
    assert!(
        source.contains(&declaration),
        "{} does not declare `{declaration}`; the client's reference vocabulary has drifted \
         from this crate's",
        path.display()
    );
}

/// The engine's label vocabulary for the sessions a launch writes is declared
/// twice — in `onepipeline::agents` and in the browser client's model — because
/// a Rust constant cannot be read from TypeScript.
///
/// The client groups a run's agents by the scope word and the attempt, and names
/// the node and step off these keys, so a key the engine renamed would leave the
/// panel grouping every session under nothing. Held to the engine's own
/// constants and its own `Scope::ALL`, spelled by that type's `as_str`, never a
/// third copy of either.
#[test]
fn the_browser_clients_copy_of_the_agent_label_vocabulary_matches_the_engines() {
    use onepipeline::agents::{
        Scope, ATTEMPT_LABEL, LABEL_PREFIX, NODE_LABEL, PROJECT_LABEL, RUN_ID_LABEL, SCOPE_LABEL,
        STEP_LABEL,
    };
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("packages/dag-model/src/index.ts");
    let source = fs::read_to_string(&path).unwrap_or_else(|err| {
        panic!(
            "read {}: {err} — the model that carries the copy has moved, so this gate no \
             longer guards anything",
            path.display()
        )
    });
    let labels = format!(
        "export const AGENT_LABELS = {{\n  runId: \"{RUN_ID_LABEL}\",\n  project: \
         \"{PROJECT_LABEL}\",\n  scope: \"{SCOPE_LABEL}\",\n  node: \"{NODE_LABEL}\",\n  \
         step: \"{STEP_LABEL}\",\n  attempt: \"{ATTEMPT_LABEL}\",\n}} as const;"
    );
    let prefix = format!("export const AGENT_LABEL_PREFIX = \"{LABEL_PREFIX}\";");
    let scopes = format!(
        "export const AGENT_SCOPES = [{}] as const;",
        Scope::ALL
            .iter()
            .map(|scope| format!("\"{}\"", scope.as_str()))
            .collect::<Vec<_>>()
            .join(", ")
    );
    // Compared as tokens, because where the formatter breaks a declaration is
    // its own decision and none of these values spells whitespace or a comma.
    let tokens = |text: &str| -> String {
        text.chars()
            .filter(|c| !c.is_whitespace())
            .collect::<String>()
            .replace(",]", "]")
            .replace(",}", "}")
    };
    let declared = tokens(&source);
    for declaration in [labels, prefix, scopes] {
        assert!(
            declared.contains(&tokens(&declaration)),
            "{} does not declare `{declaration}`; the client's copy of the engine's agent \
             label vocabulary has drifted",
            path.display()
        );
    }
}

#[test]
fn the_event_frame_round_trips_and_opens_with_a_snapshot() {
    let raw = read_fixture("events.json");
    let frame: EventFrame = serde_json::from_str(&raw).expect("parse events.json");
    assert_eq!(
        frame.id, 0,
        "a connection's first frame is its fresh snapshot"
    );
    assert_eq!(frame.event, SseEvent::Snapshot);
    let snapshot: Envelope<Value> =
        serde_json::from_value(frame.data.clone()).expect("the snapshot is enveloped");
    assert_eq!(snapshot.telemetry_schema_version, TELEMETRY_SCHEMA_VERSION);
    assert!(
        snapshot.payload.get("runs").is_some(),
        "the snapshot carries the state a fresh connection needs"
    );
    assert_eq!(canonical(&frame), raw);
}

#[test]
fn the_run_list_carries_session_attribution() {
    let raw = read_fixture("runs.json");
    let envelope: Envelope<Value> = serde_json::from_str(&raw).expect("parse runs.json");
    let runs = envelope.payload["runs"]
        .as_array()
        .expect("runs is an array");
    assert!(!runs.is_empty());
    for run in runs {
        RunId::try_from(run["run_id"].as_str().expect("run_id is a string")).expect("valid run id");
        let launch = run
            .get("launch")
            .expect("every run carries its session attribution");
        assert!(
            launch["launch_id"].is_string() && launch["launcher"].is_string(),
            "the attribution names the launch and its launcher"
        );
    }
}

#[test]
fn a_dispatch_span_carries_a_dispatch_id_this_crate_can_name() {
    let raw = read_fixture("run-timeline.json");
    let envelope: Envelope<Value> = serde_json::from_str(&raw).expect("parse run-timeline.json");
    let spans = envelope.payload["spans"]
        .as_array()
        .expect("spans is an array");
    let dispatch = spans
        .iter()
        .find(|span| span["kind"] == "dispatch")
        .expect("a node timeline carries the dispatch that did its work")["dispatch_id"]
        .as_str()
        .expect("dispatch_id is a string");
    assert_eq!(
        DispatchId::try_from(dispatch)
            .expect("valid dispatch id")
            .as_str(),
        dispatch
    );
}

#[test]
fn the_error_envelope_round_trips_and_matches_the_error_it_renders() {
    let raw = read_fixture("error.json");
    let envelope: ErrorEnvelope = serde_json::from_str(&raw).expect("parse error.json");
    assert_eq!(canonical(&envelope), raw);
    let error = ApiError::RunNotFound(RunId::try_from("run-20260807-a1b2c3").expect("valid"));
    assert_eq!(error.envelope(), envelope);
}

#[test]
fn every_error_maps_to_its_code_and_status() {
    let reason = "why".to_owned();
    let id = "why-1";
    let cases: [(ApiError, &str, u16); 20] = [
        (
            ApiError::PlanOutputsUnavailable(reason.clone()),
            "plan_outputs_unavailable",
            503,
        ),
        (
            ApiError::InvalidRequest(reason.clone()),
            "invalid_request",
            422,
        ),
        (
            ApiError::InvalidProjectId(reason.clone()),
            "invalid_project_id",
            422,
        ),
        (ApiError::Refused(reason.clone()), "refused", 422),
        (
            ApiError::ProjectNotFound(ProjectId::try_from("local-md:why").expect("valid")),
            "project_not_found",
            404,
        ),
        (
            ApiError::NotOwner {
                run: RunId::try_from(id).expect("valid"),
                owner: "[claude-code:why0why0]".to_owned(),
            },
            "not_owner",
            409,
        ),
        (
            ApiError::NothingDriving(RunId::try_from(id).expect("valid")),
            "nothing_driving",
            409,
        ),
        (ApiError::Locked(reason.clone()), "locked", 409),
        (ApiError::NotStopped(reason.clone()), "not_stopped", 409),
        (ApiError::Engine(reason.clone()), "engine_error", 500),
        (
            ApiError::InvalidRunId(reason.clone()),
            "invalid_run_id",
            422,
        ),
        (
            ApiError::InvalidNodeId(reason.clone()),
            "invalid_node_id",
            422,
        ),
        (
            ApiError::InvalidConversationId(reason.clone()),
            "invalid_conversation_id",
            422,
        ),
        (
            ApiError::InvalidArtifactId(reason.clone()),
            "invalid_artifact_id",
            422,
        ),
        (
            ApiError::InvalidDispatchId(reason.clone()),
            "invalid_dispatch_id",
            422,
        ),
        (
            ApiError::RunNotFound(RunId::try_from(id).expect("valid")),
            "run_not_found",
            404,
        ),
        (
            ApiError::ConversationNotFound(ConversationId::try_from(id).expect("valid")),
            "conversation_not_found",
            404,
        ),
        (
            ApiError::ArtifactNotFound(ArtifactId::try_from(id).expect("valid")),
            "artifact_not_found",
            404,
        ),
        (
            ApiError::ProjectionFailed(reason.clone()),
            "projection_error",
            409,
        ),
        (ApiError::Read(reason), "read_error", 500),
    ];
    for (error, code, status) in cases {
        assert_eq!(error.code(), code);
        assert_eq!(error.status(), status);
        let rendered = error.envelope();
        assert_eq!(rendered.error.code, code);
        assert_eq!(rendered.error.message, error.to_string());
        assert!(rendered.error.message.contains("why"));
    }
    // The one failure that names nothing back: a path this server has no route
    // for, which still answers in the same envelope as every other.
    assert_eq!(ApiError::NoSuchRoute.code(), "no_such_route");
    assert_eq!(ApiError::NoSuchRoute.status(), 404);
    assert_eq!(
        ApiError::NoSuchRoute.envelope().error.message,
        "no such route"
    );
}

/// Every refusal the engine can make of a verb reaches the wire as the one code
/// and status the contract assigns it, in the engine's own words.
///
/// The engine's error is an enum this crate maps once, in `ApiError::from_engine`;
/// the arms a journey can reach — a run that is not there, one another session
/// owns, a refusal, an invalid envelope — are driven over HTTP in
/// `tests/e2e/server.rs`, and the ones a journey cannot put a fixture run into
/// — nothing driving where something had to be, a lock another writer holds, a
/// ledger the engine could not write — are held here to the same table, so no
/// arm serves a status its code disagrees with.
#[test]
fn every_engine_refusal_maps_to_the_code_and_status_the_contract_assigns() {
    let run = RunId::try_from("run-1").expect("valid");
    let root = std::path::PathBuf::from("/a-runs-root");
    let cases: [(onepipeline::Error, &str, u16, &str); 7] = [
        (
            onepipeline::Error::NoSuchRun {
                run: "run-1".to_owned(),
                root: root.clone(),
            },
            "run_not_found",
            404,
            "run-1",
        ),
        (
            onepipeline::Error::NotOwned {
                run: "run-1".to_owned(),
                owner: "[claude-code:0a1b2c3d]".to_owned(),
            },
            "not_owner",
            409,
            "[claude-code:0a1b2c3d]",
        ),
        (
            onepipeline::Error::NothingDriving {
                run: "run-1".to_owned(),
            },
            "nothing_driving",
            409,
            "run-1",
        ),
        (
            onepipeline::Error::Refused("the reply is malformed: nope".to_owned()),
            "refused",
            422,
            "the reply is malformed: nope",
        ),
        (
            onepipeline::Error::Invalid("'x' is not a run id".to_owned()),
            "refused",
            422,
            "'x' is not a run id",
        ),
        (
            onepipeline::Error::Locked {
                run: "run-1".to_owned(),
                pid: 4242,
                host: "a-recording-host".to_owned(),
                verb: "drive".to_owned(),
            },
            "locked",
            409,
            "pid 4242",
        ),
        (
            onepipeline::Error::Ledger {
                path: root.join("run-1/launch.json"),
                source: std::io::Error::other("disk gone"),
            },
            "engine_error",
            500,
            "disk gone",
        ),
    ];
    for (engine, code, status, said) in cases {
        let error = ApiError::from_engine(&run, engine);
        assert_eq!(error.code(), code);
        assert_eq!(error.status(), status);
        let rendered = error.envelope();
        assert_eq!(rendered.error.code, code);
        assert!(
            rendered.error.message.contains(said),
            "{code}: the engine's own words did not reach the wire — {}",
            rendered.error.message
        );
    }
}

/// The project id's source grammar is the contract's, and the code's copy is
/// held to the text.
///
/// onetaskgraph is no direct dependency of this crate — it arrives only
/// transitively, as the store the linked engine compiles in — so there is no
/// declaration to import; what there is, is the grammar the contract quotes, and
/// this reads the code's copy back against it and drives it at the edges the
/// grammar draws.
#[test]
fn the_project_id_grammar_is_the_one_the_contract_quotes() {
    let contract = contract_text();
    assert!(
        contract.contains(&format!("`{}`", ProjectId::SOURCE_GRAMMAR)),
        "docs/contract.md does not spell the source grammar {}",
        ProjectId::SOURCE_GRAMMAR
    );
    for accepted in ["local-md:plan", "a0:run-1", "github-projects:x.y_z"] {
        assert_eq!(
            ProjectId::try_from(accepted).map(|id| id.as_str().to_owned()),
            Ok(accepted.to_owned())
        );
    }
    for refused in [
        "no-separator",
        "Upper:plan",
        "-leading:plan",
        "under_score:plan",
        "local-md:",
        "local-md:a:b",
        "local-md:.dot",
        "local-md:a/b",
    ] {
        assert_eq!(
            ProjectId::try_from(refused).expect_err(refused).code(),
            "invalid_project_id",
            "{refused}"
        );
    }
}

#[test]
fn identifiers_accept_a_bare_path_segment() {
    for value in ["run-20260807-a1b2c3", "node_1", "a.b", "x"] {
        assert_eq!(RunId::try_from(value).expect("accepted").as_str(), value);
        assert_eq!(RunId::try_from(value).expect("accepted").to_string(), value);
        assert_eq!(
            String::from(RunId::try_from(value).expect("accepted")),
            value
        );
    }
}

#[test]
fn identifiers_reject_anything_that_is_not_one() {
    let too_long = "a".repeat(129);
    let cases: [(&str, &str); 6] = [
        ("", "must not be empty"),
        (&too_long, "at most 128"),
        ("a/b", "ASCII letters"),
        ("../etc", "ASCII letters"),
        ("a b", "ASCII letters"),
        (".hidden", "must not start"),
    ];
    for (value, expected) in cases {
        let error = RunId::try_from(value).expect_err("rejected");
        assert_eq!(error.code(), "invalid_run_id");
        assert!(error.to_string().contains(expected), "{value:?} -> {error}");
    }
    // Each identifier reports itself, so a client learns which one was wrong.
    assert_eq!(
        NodeId::try_from("a/b").expect_err("rejected").code(),
        "invalid_node_id"
    );
    assert_eq!(
        ConversationId::try_from("a/b")
            .expect_err("rejected")
            .code(),
        "invalid_conversation_id"
    );
    assert_eq!(
        ArtifactId::try_from("a/b").expect_err("rejected").code(),
        "invalid_artifact_id"
    );
    assert_eq!(
        DispatchId::try_from("a/b").expect_err("rejected").code(),
        "invalid_dispatch_id"
    );
}

#[test]
fn identifiers_are_validated_when_they_are_deserialized() {
    let ok: RunId = serde_json::from_str("\"run-1\"").expect("accepted");
    assert_eq!(ok.as_str(), "run-1");
    let err = serde_json::from_str::<RunId>("\"../etc\"").expect_err("rejected");
    assert!(err.to_string().contains("invalid run id"), "{err}");
    assert_eq!(serde_json::to_string(&ok).expect("serialize"), "\"run-1\"");
}

#[test]
fn the_run_query_serves_conversations_unless_asked_not_to() {
    let default: RunQuery = serde_json::from_str("{}").expect("parse");
    assert!(default.include_conversations, "the opt-out is opt-in");
    let opted_out: RunQuery =
        serde_json::from_str(r#"{"include_conversations":false}"#).expect("parse");
    assert!(!opted_out.include_conversations);
    assert_eq!(
        serde_json::to_string(&opted_out).expect("serialize"),
        r#"{"include_conversations":false}"#
    );
}

#[test]
fn the_timeline_query_pairs_a_node_with_node_scope_and_only_node_scope() {
    let run: TimelineQuery = serde_json::from_str(r#"{"scope":"run"}"#).expect("parse");
    assert_eq!(run.scope, TimelineScope::Run);
    let node: TimelineQuery =
        serde_json::from_str(r#"{"scope":"node","node":"contract-interface"}"#).expect("parse");
    assert_eq!(
        node.scope,
        TimelineScope::Node {
            node: NodeId::try_from("contract-interface").unwrap()
        }
    );
    assert_eq!(
        serde_json::to_string(&node).expect("serialize"),
        r#"{"scope":"node","node":"contract-interface"}"#
    );
    // `scope=node` with no node, and a scope the contract does not define, are
    // both unrepresentable rather than validated after parsing. `round` is named
    // here on purpose: it was never a scope, and now it is not a thing a run has.
    assert!(serde_json::from_str::<TimelineQuery>(r#"{"scope":"node"}"#).is_err());
    assert!(serde_json::from_str::<TimelineQuery>(r#"{"scope":"round"}"#).is_err());
}

#[test]
fn the_serve_surface_parses_and_defaults_to_loopback() {
    let runs = tempfile::tempdir().expect("temp dir");
    let root = runs.path().to_str().expect("utf-8 path");
    let cli =
        Cli::try_parse_from(["onepipeline-api", "serve", "--runs-root", root]).expect("parse");
    let Command::Serve(args) = &cli.command;
    assert_eq!(args.runs_root.as_path(), runs.path());
    assert_eq!(args.bind.to_string(), "127.0.0.1:8765");
    assert_eq!(args.session, None, "a session nobody named");
    assert_eq!(cli.command.name(), "serve");

    let bound = Cli::try_parse_from([
        "onepipeline-api",
        "serve",
        "--runs-root",
        root,
        "--bind",
        "0.0.0.0:9000",
    ])
    .expect("parse");
    let Command::Serve(args) = &bound.command;
    assert_eq!(args.bind.to_string(), "0.0.0.0:9000");

    // The acting session, as the flag names it — and refused where the flag
    // names something a launch record could never have carried.
    let acting = Cli::try_parse_from([
        "onepipeline-api",
        "serve",
        "--runs-root",
        root,
        "--session",
        "c276121e-6630-5213-be31-ca182068739e",
    ])
    .expect("parse");
    let Command::Serve(args) = &acting.command;
    assert_eq!(
        args.session.as_ref().map(SessionId::as_str),
        Some("c276121e-6630-5213-be31-ca182068739e")
    );
    for refused in ["", "has a space", "tab\there"] {
        assert!(
            Cli::try_parse_from([
                "onepipeline-api",
                "serve",
                "--runs-root",
                root,
                "--session",
                refused
            ])
            .is_err(),
            "{refused:?} is not a session id"
        );
    }
}

#[test]
fn the_serve_surface_is_also_the_config_schema() {
    let runs = tempfile::tempdir().expect("temp dir");
    assert_config_names_the_same_root(runs.path());
}

/// A root whose own name is a JSON escape sequence, which the encoded form has
/// to survive. Unix-only because Windows forbids both characters in a file
/// name — but this is exactly the Windows shape, where every separator in
/// `C:\Users\...` is the `\` this covers.
#[cfg(unix)]
#[test]
fn a_runs_root_whose_name_needs_json_escaping_round_trips() {
    let parent = tempfile::tempdir().expect("temp dir");
    let runs = parent.path().join(r#"runs\u0041"quoted"#);
    fs::create_dir(&runs).expect("create the awkwardly named root");
    assert_config_names_the_same_root(&runs);
}

/// A configuration file naming `root` parses to it, defaults its bind address,
/// and re-serializes to the same document.
fn assert_config_names_the_same_root(root: &Path) {
    // Encoded by serde rather than interpolated raw: a root carrying a `\` — a
    // separator in every Windows path — is an escape inside a JSON string, so
    // pasting one in makes this a parse error rather than a schema claim.
    let encoded = serde_json::to_string(root).expect("encode the root as JSON");
    let args: ServeArgs =
        serde_json::from_str(&format!(r#"{{"runs_root":{encoded}}}"#)).expect("parse config");
    assert_eq!(args.runs_root.as_path(), root);
    assert_eq!(args.bind.to_string(), "127.0.0.1:8765");
    assert_eq!(args.poll_interval_ms, onepipeline_ui::cli::DEFAULT_POLL_MS);
    assert_eq!(args.domain_key_ttl_days, 30);
    assert_eq!(
        serde_json::to_string(&args).expect("serialize"),
        format!(
            r#"{{"runs_root":{encoded},"bind":"127.0.0.1:8765","poll_interval_ms":500,"domain_key_ttl_days":30}}"#
        )
    );
}

/// A domain key is read only as 64 hexadecimal digits, and never written back:
/// its `Debug` names the type alone, so a log line or a panic that formats the
/// value carries no digit of the key.
#[test]
fn a_domain_key_is_64_hex_digits_and_formats_as_none_of_them() {
    let digits = "0123456789abcdef".repeat(4);
    let key = DomainKeyText::try_from(digits.as_str()).expect("64 hex digits are a key");
    let shown = format!("{key:?} {:?}", Some(&key));
    assert_eq!(shown, "DomainKeyText(..) Some(DomainKeyText(..))");
    let too_long = format!("{digits}0");
    // A key with anything around it is not a key: nothing is trimmed off it.
    let padded = format!(" {digits}\n");
    for refused in ["", "0123", &"z".repeat(64), &too_long, &padded] {
        let error = DomainKeyText::try_from(refused).expect_err(refused);
        assert!(!format!("{error:?}").contains("0123"), "{error:?}");
    }
}

/// How long the browser keeps a domain's key is one setting, read the same from
/// the flag and from the configuration file: a month unless either names
/// another, and `0` — no key past the page's session — is a value, not a refusal.
#[test]
fn the_domain_key_lifetime_is_read_from_the_flag_and_the_config_alike() {
    let runs = tempfile::tempdir().expect("temp dir");
    let root = runs.path().to_str().expect("utf-8 root");
    let flagged = |extra: &[&str]| {
        let mut argv = vec!["onepipeline-api", "serve", "--runs-root", root];
        argv.extend_from_slice(extra);
        match Cli::try_parse_from(argv).expect("parses").command {
            Command::Serve(args) => args.domain_key_ttl_days,
        }
    };
    assert_eq!(flagged(&[]), 30);
    assert_eq!(flagged(&["--domain-key-ttl-days", "1"]), 1);
    assert_eq!(flagged(&["--domain-key-ttl-days", "0"]), 0);
    assert!(Cli::try_parse_from([
        "onepipeline-api",
        "serve",
        "--runs-root",
        root,
        "--domain-key-ttl-days",
        "-1"
    ])
    .is_err());
    let encoded = serde_json::to_string(root).expect("encode");
    let configured: ServeArgs = serde_json::from_str(&format!(
        r#"{{"runs_root":{encoded},"domain_key_ttl_days":7}}"#
    ))
    .expect("parse config");
    assert_eq!(configured.domain_key_ttl_days, 7);
}

#[test]
fn a_config_file_cannot_name_a_runs_root_the_cli_would_reject() {
    let err = serde_json::from_str::<ServeArgs>(r#"{"runs_root":"/no/such/runs/root"}"#)
        .expect_err("rejected");
    assert!(
        err.to_string().contains("is not a readable directory"),
        "{err}"
    );
}

/// The flag refuses a poll of no milliseconds; a config file is the other way
/// into the same field, and it has to refuse the same number. Clamping it here
/// would leave the two boundaries disagreeing about what `0` means.
#[test]
fn a_config_file_cannot_name_a_poll_interval_the_cli_would_reject() {
    let runs = tempfile::tempdir().expect("temp dir");
    let encoded = serde_json::to_string(runs.path()).expect("encode the root as JSON");
    let err = serde_json::from_str::<ServeArgs>(&format!(
        r#"{{"runs_root":{encoded},"poll_interval_ms":0}}"#
    ))
    .expect_err("rejected");
    assert!(err.to_string().contains("nonzero"), "{err}");
}

/// The page bound is the type's, so it holds on every way into the query rather
/// than only on the one the route happens to parse a field at a time. A
/// `RunsQuery` read whole from JSON must not be a way past it.
#[test]
fn a_run_list_query_cannot_carry_a_page_size_outside_the_bound() {
    for (asked, served) in [("0", 1), ("100000", RUNS_PAGE_LIMIT), ("10", 10)] {
        let query: RunsQuery =
            serde_json::from_str(&format!(r#"{{"limit":{asked}}}"#)).expect("parse the query");
        assert_eq!(
            query.paging().map(RunsPage::size),
            Some(served),
            "limit={asked}"
        );
    }
    // And it goes back out as the number it actually serves, not the one asked
    // for: a client reading its own query back has to see the page it will get.
    let query = RunsQuery::Page(RunsPage {
        limit: PageLimit::clamping(100_000),
        ..RunsPage::default()
    });
    let encoded: Value = serde_json::to_value(&query).expect("serialize the query");
    assert_eq!(encoded["limit"], serde_json::json!(RUNS_PAGE_LIMIT));
}

/// A page of a run's history holds at least one row and at most the bound, however
/// the query is built: the route's parser and a caller of the hub alike go
/// through the one constructor, and the default is the page the contract states.
#[test]
fn a_history_page_cannot_carry_a_limit_outside_the_bound() {
    for refused in [0, TIMELINE_EVENTS_PAGE_MAX + 1] {
        let error = EventsPageLimit::try_from(refused).expect_err("out of range");
        assert_eq!(error.code(), "invalid_request", "limit={refused}");
    }
    for held in [1, TIMELINE_EVENTS_PAGE_MAX] {
        assert_eq!(
            EventsPageLimit::try_from(held)
                .map(EventsPageLimit::get)
                .ok(),
            Some(held)
        );
    }
    assert_eq!(EventsPageLimit::default().get(), TIMELINE_EVENTS_PAGE);
}

/// The browser client sends the page bound explicitly so its continuation pages
/// stay the size the first one was, which means it carries its own copy of
/// [`RUNS_PAGE_LIMIT`] across the language boundary. That copy is not derived
/// from this one — TypeScript cannot read a Rust constant — so this is the gate
/// that keeps the two from drifting: raise the bound here and the client's copy
/// fails this test until it follows.
#[test]
fn the_browser_clients_copy_of_the_page_bound_matches_this_one() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("packages/telemetry-client/src/index.ts");
    let source = fs::read_to_string(&path).unwrap_or_else(|err| {
        panic!(
            "read {}: {err} — the client that carries the copy has moved, so this gate no longer \
             guards anything",
            path.display()
        )
    });
    let declaration = format!("const RUNS_PAGE_LIMIT = {RUNS_PAGE_LIMIT};");
    assert!(
        source.contains(&declaration),
        "{} does not declare `{declaration}`; the client's page bound has drifted from this \
         crate's RUNS_PAGE_LIMIT = {RUNS_PAGE_LIMIT}",
        path.display()
    );
}

#[test]
fn the_software_failure_status_is_distinct_from_success_and_usage() {
    assert_ne!(EXIT_SOFTWARE, 0);
    assert_ne!(EXIT_SOFTWARE, 2);
}

/// The trait is what the axum server and the SDK-backed store are written
/// against, so it has to be implementable; this proves it is object-safe enough
/// to hold a real store and that its method shapes line up with the contract.
struct Unimplemented;

impl RunApi for Unimplemented {
    type Events = std::vec::IntoIter<EventFrame>;

    fn health(&self) -> Health {
        Health {
            status: HealthStatus::Ok,
            onepipeline_version: Release::linked(),
        }
    }

    fn runs(&self, _query: &RunsQuery) -> Result<Envelope<Value>, ApiError> {
        Err(ApiError::Read("not implemented".to_owned()))
    }

    fn run(&self, run: &RunId, _query: &RunQuery) -> Result<Envelope<Value>, ApiError> {
        Err(ApiError::RunNotFound(run.clone()))
    }

    fn timeline(&self, run: &RunId, _query: &TimelineQuery) -> Result<Envelope<Value>, ApiError> {
        Err(ApiError::RunNotFound(run.clone()))
    }

    fn conversation(
        &self,
        _run: &RunId,
        conversation: &ConversationId,
    ) -> Result<Envelope<Value>, ApiError> {
        Err(ApiError::ConversationNotFound(conversation.clone()))
    }

    fn artifact(&self, _run: &RunId, artifact: &ArtifactId) -> Result<Envelope<Value>, ApiError> {
        Err(ApiError::ArtifactNotFound(artifact.clone()))
    }

    fn events(&self, _query: &EventsQuery) -> Result<Self::Events, ApiError> {
        Ok(Vec::new().into_iter())
    }

    fn projects(&self) -> Result<Envelope<Value>, ApiError> {
        Err(ApiError::Read("not implemented".to_owned()))
    }

    fn project(&self, project: &ProjectId) -> Result<Envelope<Value>, ApiError> {
        Err(ApiError::ProjectNotFound(project.clone()))
    }

    fn stop(&self, run: &RunId, _request: &StopRequest) -> Result<Envelope<Value>, ApiError> {
        Err(ApiError::NotOwner {
            run: run.clone(),
            owner: "[claude-code:abcdef012345]".to_owned(),
        })
    }

    fn shutdown(&self, _request: &ShutdownRequest) -> Result<Envelope<Value>, ApiError> {
        Err(ApiError::Read("not implemented".to_owned()))
    }

    fn unwatched(&self) -> Result<Envelope<Value>, ApiError> {
        Err(ApiError::Read("not implemented".to_owned()))
    }

    fn host(&self) -> Result<Envelope<Value>, ApiError> {
        Err(ApiError::Read("not implemented".to_owned()))
    }

    fn status(&self, run: &RunId) -> Result<Envelope<Value>, ApiError> {
        Err(ApiError::RunNotFound(run.clone()))
    }

    fn results(&self, run: &RunId) -> Result<Envelope<Value>, ApiError> {
        Err(ApiError::RunNotFound(run.clone()))
    }

    fn goals(&self) -> Result<Envelope<Value>, ApiError> {
        Err(ApiError::Read("not implemented".to_owned()))
    }

    fn run_goals(&self, run: &RunId) -> Result<Envelope<Value>, ApiError> {
        Err(ApiError::RunNotFound(run.clone()))
    }

    fn transcript(
        &self,
        run: &RunId,
        _query: &TranscriptQuery,
    ) -> Result<Envelope<Value>, ApiError> {
        Err(ApiError::RunNotFound(run.clone()))
    }

    fn telemetry(&self, run: &RunId) -> Result<Envelope<Value>, ApiError> {
        Err(ApiError::RunNotFound(run.clone()))
    }

    fn agents(&self, run: &RunId) -> Result<Envelope<Value>, ApiError> {
        Err(ApiError::RunNotFound(run.clone()))
    }

    fn node_agents(&self, run: &RunId, _node: &NodeId) -> Result<Envelope<Value>, ApiError> {
        Err(ApiError::RunNotFound(run.clone()))
    }

    fn project_agents(&self, project: &ProjectId) -> Result<Envelope<Value>, ApiError> {
        Err(ApiError::ProjectNotFound(project.clone()))
    }
}

#[test]
fn the_read_trait_covers_every_route_and_is_implementable() {
    let api = Unimplemented;
    let run = RunId::try_from("run-1").expect("valid");
    assert_eq!(api.health().status, HealthStatus::Ok);
    assert_eq!(
        api.runs(&RunsQuery::default()).expect_err("stub").status(),
        500
    );
    assert_eq!(
        api.run(
            &run,
            &RunQuery {
                include_conversations: true,
                filter: None
            }
        )
        .expect_err("stub")
        .code(),
        "run_not_found"
    );
    assert_eq!(
        api.timeline(
            &run,
            &TimelineQuery {
                scope: TimelineScope::Run,
                filter: None
            }
        )
        .expect_err("stub")
        .status(),
        404
    );
    assert_eq!(
        api.conversation(&run, &ConversationId::try_from("c-1").expect("valid"))
            .expect_err("stub")
            .code(),
        "conversation_not_found"
    );
    assert_eq!(
        api.artifact(&run, &ArtifactId::try_from("a-1").expect("valid"))
            .expect_err("stub")
            .code(),
        "artifact_not_found"
    );
    assert_eq!(
        api.events(&EventsQuery::default()).expect("stub").count(),
        0
    );
}

/// The `onevcs` vocabulary this crate reads, against that library's own
/// declaration of it.
///
/// That library's `event` module is private, which is why this gate was long
/// thought unavailable — but it re-exports `EventKind` from its crate root, so
/// the kinds are reachable as a type and the copy in `payload::vcs` is held to
/// them here. A kind renamed there fails on this line rather than in a served
/// timeline that quietly stops finding the record it reads a publication, a
/// worktree or a gate from.
///
/// `vcs::GATE_VERDICT` is the one kind this crate reads that is **not** on this
/// list, because that library deleted the variant in its 0.11.0 rather than
/// retiring it — its own `EventKind` doc records both the deletion and the cost.
/// This crate still reads the record, because the runs that hold one are still
/// runs an operator opens, so it stands where the payload values below it do:
/// the wire is the only declaration reachable, and the fixture is the gate.
///
/// The payload *values* in that module have no equivalent to offer: each
/// is built inline in a private module that re-exports nothing, and each says so
/// where it is declared.
#[test]
fn the_vcs_vocabulary_this_crate_reads_is_the_one_that_library_declares() {
    use onepipeline_ui::payload::vcs;

    let wire = |kind: onevcs::EventKind| {
        serde_json::to_value(kind)
            .ok()
            .and_then(|value| value.as_str().map(str::to_owned))
            .expect("a kind serializes as its wire string")
    };
    for (declared, copied) in [
        (onevcs::EventKind::SessionOpened, vcs::SESSION_OPENED),
        (onevcs::EventKind::LockWait, vcs::LOCK_WAIT),
        (onevcs::EventKind::Push, vcs::PUSH),
        (onevcs::EventKind::ChangeOpened, vcs::CHANGE_OPENED),
        (onevcs::EventKind::ChangeCheck, vcs::CHANGE_CHECK),
        (onevcs::EventKind::ChangeMerged, vcs::CHANGE_MERGED),
        (onevcs::EventKind::MergeCompleted, vcs::MERGE_COMPLETED),
        (onevcs::EventKind::CommitPreserved, vcs::COMMIT_PRESERVED),
        (onevcs::EventKind::SyncConflict, vcs::SYNC_CONFLICT),
        (onevcs::EventKind::SessionClosed, vcs::SESSION_CLOSED),
        (onevcs::EventKind::Fetch, vcs::FETCH),
        // The three release kinds, which that library now declares: the reading
        // of a run's releases is held to the producer's own vocabulary rather
        // than to a second copy of the wire.
        (onevcs::EventKind::ReleaseProbed, vcs::RELEASE_PROBED),
        (
            onevcs::EventKind::ReleaseAcknowledged,
            vcs::RELEASE_ACKNOWLEDGED,
        ),
        (onevcs::EventKind::ReleaseObserved, vcs::RELEASE_OBSERVED),
        // The review phase of the draft lifecycle: a change request opened as a
        // draft while its checks run, the checks settling, and the draft lifted,
        // lifted early, or kept for its own user's review.
        (onevcs::EventKind::ChangeDrafted, vcs::CHANGE_DRAFTED),
        (onevcs::EventKind::DraftLifted, vcs::DRAFT_LIFTED),
        (onevcs::EventKind::DraftLiftedEarly, vcs::DRAFT_LIFTED_EARLY),
        (
            onevcs::EventKind::DraftKeptForReview,
            vcs::DRAFT_KEPT_FOR_REVIEW,
        ),
        (onevcs::EventKind::ChecksSettled, vcs::CHECKS_SETTLED),
        (
            onevcs::EventKind::StackBaseAssembled,
            vcs::STACK_BASE_ASSEMBLED,
        ),
        (
            onevcs::EventKind::ReviewCommentsRead,
            vcs::REVIEW_COMMENTS_READ,
        ),
        (
            onevcs::EventKind::ReviewReplyPosted,
            vcs::REVIEW_REPLY_POSTED,
        ),
        (
            onevcs::EventKind::ChangeStandingsRead,
            vcs::CHANGE_STANDINGS_READ,
        ),
        (onevcs::EventKind::ChangeRetargeted, vcs::CHANGE_RETARGETED),
        (onevcs::EventKind::ChangeReopened, vcs::CHANGE_REOPENED),
        (
            onevcs::EventKind::PublicationResumed,
            vcs::PUBLICATION_RESUMED,
        ),
    ] {
        assert_eq!(wire(declared), copied, "{declared:?}");
    }

    // And the reading a publication's own bounds rest on: the three kinds a
    // dispatch relays whether or not it ever published. A kind that left this
    // list would open a publication over every node the run dispatched, which is
    // the defect timeline schema 6 exists to have fixed.
    assert_eq!(
        vcs::SILENT_ON_PUBLICATION.to_vec(),
        vec![
            wire(onevcs::EventKind::SessionOpened),
            wire(onevcs::EventKind::Fetch),
            wire(onevcs::EventKind::SessionClosed)
        ]
    );
}

/// The check states this crate classifies a `change-check` into, against
/// `onevcs::CheckState`, and its reading of a record written before that library
/// carried a `state`, against `onevcs::Check::state` over the same fields.
///
/// The match below names every variant and no wildcard, so a state added to that
/// type stops this test compiling, and one renamed there fails the comparison. The
/// legacy reading is the one place this crate classifies a check itself, and it is
/// held to the library's own classifier rather than to a list kept beside it — the
/// list it replaced counted `skipped` as green, which the library never has since.
#[test]
fn the_check_states_this_crate_reads_are_the_ones_that_library_declares() {
    use onepipeline_ui::payload::vcs;
    use onevcs::CheckState;

    let copy_of = |state: CheckState| match state {
        CheckState::Passed => vcs::CheckState::Passed,
        CheckState::Failed => vcs::CheckState::Failed,
        CheckState::Skipped => vcs::CheckState::Skipped,
        CheckState::Pending => vcs::CheckState::Pending,
        CheckState::NoVerdict => vcs::CheckState::NoVerdict,
    };
    let declared = [
        CheckState::Passed,
        CheckState::Failed,
        CheckState::Skipped,
        CheckState::Pending,
        CheckState::NoVerdict,
    ];
    for state in declared {
        assert_eq!(
            serde_json::to_value(state).expect("a state serializes"),
            json!(copy_of(state).as_str()),
            "{state:?}"
        );
    }
    assert_eq!(vcs::CheckState::ALL, declared.map(copy_of));

    // A record that carries the state that library classified is read as it.
    for state in declared {
        let record =
            json!({ "status": "queued", "conclusion": null, "state": copy_of(state).as_str() });
        assert_eq!(
            vcs::check_state(record.as_object().expect("an object")),
            copy_of(state)
        );
    }

    // And one written before it carried any is read the way it classifies the
    // same status and conclusion, a skipped check among them.
    for (status, conclusion) in [
        ("queued", None),
        ("in_progress", None),
        ("completed", None),
        ("completed", Some("success")),
        ("completed", Some("SUCCESS")),
        ("completed", Some("neutral")),
        ("completed", Some("skipped")),
        ("COMPLETED", Some("Skipped")),
        ("completed", Some("cancelled")),
        ("completed", Some("stale")),
        ("completed", Some("failure")),
        ("completed", Some("timed_out")),
        ("completed", Some("action_required")),
    ] {
        let fields = json!({
            "name": "a-check",
            "status": status,
            "conclusion": conclusion,
            "required": true,
        });
        let check: onevcs::Check =
            serde_json::from_value(fields.clone()).expect("a check that library reads");
        assert_eq!(
            vcs::check_state(fields.as_object().expect("an object")),
            copy_of(check.state()),
            "{status} / {conclusion:?}"
        );
    }
}

/// The `oneagentgraph` vocabulary this crate reads, against that library's own
/// declaration of it.
///
/// The names in `payload::graph` are a copy — the stack has no shared crate, and
/// each producer owns its own envelope types — so this is the gate that keeps the
/// copy honest: a kind or a usage field renamed there fails here rather than in
/// a payload that silently stops carrying what a turn consumed.
///
/// `onevcs` has no equivalent gate to offer. Its event module is private in every
/// published version, so the only declaration of its vocabulary a consumer can
/// reach is the wire itself; `tests/support/fixture_run.rs` writes those records
/// as that library emits them, and the goldens are what pins the reading.
#[test]
fn the_agent_graph_vocabulary_this_crate_reads_is_the_one_that_library_declares() {
    use onepipeline_ui::payload::graph;

    let wire = |kind: oneagentgraph::event::EventKind| {
        serde_json::to_value(kind)
            .ok()
            .and_then(|value| value.as_str().map(str::to_owned))
            .expect("a kind serializes as its wire string")
    };
    assert_eq!(
        wire(oneagentgraph::event::EventKind::TurnActivity),
        graph::TURN_ACTIVITY
    );
    assert_eq!(
        wire(oneagentgraph::event::EventKind::TurnCompleted),
        graph::TURN_COMPLETED
    );
    // The seven names the turn-control and interval readings rest on: three that
    // say a member is in a turn, three that say it is not, and the one that says
    // when it began. A kind renamed there fails here rather than making every
    // in-flight node read as un-redirectable, or every session open at the
    // dispatch that ran it because nothing was ever found to have started.
    assert_eq!(
        wire(oneagentgraph::event::EventKind::MemberStarted),
        graph::MEMBER_STARTED
    );
    assert_eq!(
        wire(oneagentgraph::event::EventKind::TurnStarted),
        graph::TURN_STARTED
    );
    assert_eq!(
        wire(oneagentgraph::event::EventKind::TurnInterrupted),
        graph::TURN_INTERRUPTED
    );
    assert_eq!(
        wire(oneagentgraph::event::EventKind::MemberDied),
        graph::MEMBER_DIED
    );
    assert_eq!(
        wire(oneagentgraph::event::EventKind::MemberSettled),
        graph::MEMBER_SETTLED
    );
    // A first screen reads the payload of none of a long run's heartbeats, turns'
    // openings, messages, activity and closes outside an opened node: the kinds it
    // holds as heads are these names, so a rename there reads them whole again
    // rather than leaving a renamed kind's records unread.
    assert_eq!(
        wire(oneagentgraph::event::EventKind::MemberHeartbeat),
        graph::MEMBER_HEARTBEAT
    );

    // The number a `turn-started` carries, which that library builds inline
    // rather than from a struct. Its own renderer is the declaration reachable
    // instead: `render::line` is public, is a pure function of one envelope, and
    // reads this key — so a rename there empties this line rather than silently
    // unnumbering every turn a transcript joins to its own measurements.
    let started = serde_json::from_value::<oneagentgraph::event::Envelope>(serde_json::json!({
        "v": 1,
        "ts": "2026-08-07T12:00:00.000Z",
        "stream": "stream-a",
        "seq": 1,
        "source": "agentgraph",
        "kind": graph::TURN_STARTED,
        "payload": { graph::TURN: 7 },
    }))
    .expect("a turn-started envelope deserializes");
    assert!(
        oneagentgraph::render::line(&started).ends_with("turn 7"),
        "`{}` is not the key that library numbers a turn by: {}",
        graph::TURN,
        oneagentgraph::render::line(&started)
    );

    // The `turn-interrupted` payload, as that library writes it: every key this
    // crate reads is one of its fields, and none of its fields is one this crate
    // has no reading for. The refusal carries a reason and the delivery does not,
    // which is the discipline the served `redirection` keeps in turn.
    let refused = serde_json::to_value(oneagentgraph::event::TurnInterrupted {
        domain: None,
        outcome: None,
        member: "worker".into(),
        delivered: false,
        input_bytes: 31,
        reason: Some("the member is between turns".into()),
        truncated: false,
        offer: None,
        accepted: None,
        party: None,
    })
    .expect("the refusal serializes");
    let declared: Vec<&str> = refused
        .as_object()
        .expect("a mapping")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        declared,
        vec![
            graph::MEMBER,
            graph::DELIVERED,
            graph::INPUT_BYTES,
            graph::REASON
        ]
    );
    let delivered = serde_json::to_value(oneagentgraph::event::TurnInterrupted {
        domain: None,
        outcome: None,
        member: "worker".into(),
        delivered: true,
        input_bytes: 31,
        reason: None,
        truncated: false,
        offer: None,
        accepted: None,
        party: None,
    })
    .expect("the delivery serializes");
    assert!(
        delivered.get(graph::REASON).is_none(),
        "a delivered redirection has no reason it did not land: {delivered}"
    );

    // The `judge-decided` payload, as that library writes it: the four words a
    // transcript row's `judges` entry is read from, and the worker turn it joins by.
    let decided = serde_json::to_value(oneagentgraph::event::JudgeDecided {
        domain: None,
        turn: 2,
        judge: "reviewer".into(),
        kind: "oneharness".into(),
        decision: onejudge::Decision::Continue.as_str().into(),
        reason: "the tests are missing".into(),
        truncated: false,
    })
    .expect("the decision serializes");
    let declared: Vec<&str> = decided
        .as_object()
        .expect("a mapping")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        declared,
        vec![
            graph::TURN,
            graph::JUDGE,
            graph::KIND,
            graph::DECISION,
            graph::REASON
        ]
    );
    assert_eq!(
        wire(oneagentgraph::event::EventKind::JudgeDecided),
        graph::JUDGE_DECIDED
    );

    // The `turn-completed` payload, as that library writes it: every key this
    // crate reads off one is a field of it. What is *in* the usage is asserted
    // below, against the type that writes it.
    let completed = serde_json::to_value(oneagentgraph::event::TurnCompleted {
        domain: None,
        turn: 7,
        role: oneagentgraph::event::Party::Assistant.as_str().to_string(),
        usage: oneagentgraph::event::Usage {
            input_tokens: Some(1),
            output_tokens: Some(2),
            cache_read_tokens: Some(3),
            cache_write_tokens: Some(4),
            cost_usd: Some(0.5),
        },
        started_at: "2026-08-07T12:00:00.000Z".into(),
        finished_at: "2026-08-07T12:00:30.000Z".into(),
    })
    .expect("the payload serializes");
    let declared: Vec<&str> = completed
        .as_object()
        .expect("a mapping")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        declared,
        vec![
            graph::TURN,
            graph::ROLE,
            graph::USAGE,
            graph::STARTED_AT,
            graph::FINISHED_AT
        ],
        "a turn's close is read by the keys that library writes it with"
    );

    // The three payloads a live turn is read from, each held to the type that
    // now declares it. The names were the wire's alone while this crate linked
    // `oneagentgraph` 0.2, which published two of them inline and had neither a
    // party, a per-turn bound, nor an observation on an activity.
    let started = serde_json::to_value(oneagentgraph::event::TurnStarted {
        domain: None,
        transcript: None,
        turn: 7,
        role: oneagentgraph::event::Party::User.as_str().to_string(),
        instruction: Some("re-run the gate".into()),
        instruction_truncated: true,
        started_at: "2026-08-07T12:00:00.000Z".into(),
        origin: None,
    })
    .expect("the opening serializes");
    let declared: Vec<&str> = started
        .as_object()
        .expect("a mapping")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        declared,
        vec![
            graph::TURN,
            graph::ROLE,
            graph::INSTRUCTION,
            graph::INSTRUCTION_TRUNCATED,
            graph::STARTED_AT
        ]
    );

    let message = serde_json::to_value(oneagentgraph::event::TurnMessage {
        chars: None,
        domain: None,
        transcript: None,
        turn: 7,
        role: oneagentgraph::event::Party::Assistant.as_str().to_string(),
        text: Some("the gate is green".into()),
        truncated: true,
        origin: None,
    })
    .expect("the message serializes");
    let declared: Vec<&str> = message
        .as_object()
        .expect("a mapping")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        declared,
        vec![graph::TURN, graph::ROLE, graph::TEXT, graph::TRUNCATED]
    );
    assert_eq!(
        wire(oneagentgraph::event::EventKind::TurnMessage),
        graph::TURN_MESSAGE
    );

    let activity = serde_json::to_value(oneagentgraph::event::TurnActivity {
        category: None,
        chars: None,
        domain: None,
        transcript: None,
        kind: graph::TOOL_RESULT.into(),
        name: None,
        detail: Some("2 passed; 0 failed".into()),
        // Both bound flags set, because that library skips either when it is
        // false: read off an activity that cut nothing, this gate would name
        // neither field, and a rename of one would pass it unchanged.
        truncated: true,
        output: Some("2 passed; 0 failed".into()),
        output_truncated: true,
        tool_call_id: Some("call-1".into()),
        index: 4,
    })
    .expect("the activity serializes");
    let declared: Vec<&str> = activity
        .as_object()
        .expect("a mapping")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        declared,
        vec![
            graph::KIND,
            graph::NAME,
            graph::DETAIL,
            graph::TRUNCATED,
            graph::OUTPUT,
            graph::OUTPUT_TRUNCATED,
            graph::TOOL_CALL_ID,
            graph::INDEX
        ],
        "a live tool event is read by the keys that library writes it with: {activity}"
    );
    assert_eq!(
        activity.get(graph::NAME),
        Some(&serde_json::json!(null)),
        "an observation names no tool: {activity}"
    );
    assert_eq!(
        serde_json::to_value(oneagentgraph::event::TurnActivity {
            category: None,
            chars: None,
            domain: None,
            transcript: None,
            kind: "tool_call".into(),
            name: Some("bash".into()),
            detail: Some("just gate".into()),
            truncated: false,
            output: None,
            output_truncated: false,
            tool_call_id: None,
            index: 3,
        })
        .expect("the call serializes")
        .get(graph::NAME),
        Some(&serde_json::json!("bash")),
        "a call names the tool it invoked"
    );

    // The three words a turn record's `role` is read as, in that library's own
    // spelling. `role` is a `String` on the wire, and `Party` is the closed set
    // the producer mints one from.
    assert_eq!(
        oneagentgraph::event::Party::Assistant.as_str(),
        graph::ASSISTANT_ROLE
    );
}

/// The two kinds an agent's own words are streamed under, and the one a turn's file
/// changes are, are the three `oneharness` closes for them.
///
/// A tool event's `kind` is an open string on every type that carries one, so no
/// enum declares these; the history record's published schema does, as the one
/// event branch whose `kind` is an enum of exactly the agent's text, its reasoning
/// and its file changes. Held to that branch, so a harness that renamed either word would
/// fail here rather than reach a reader as a tool call with no name.
#[test]
fn the_kinds_an_agents_words_are_served_from_are_the_ones_oneharness_closes() {
    use onepipeline_ui::payload::graph;

    fn kind_enums(value: &Value, found: &mut Vec<Vec<String>>) {
        match value {
            Value::Object(map) => {
                if let Some(words) = map
                    .get("properties")
                    .and_then(|properties| properties.get("kind"))
                    .and_then(|kind| kind.get("enum"))
                    .and_then(Value::as_array)
                {
                    found.push(
                        words
                            .iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect(),
                    );
                }
                map.values().for_each(|value| kind_enums(value, found));
            }
            Value::Array(items) => items.iter().for_each(|value| kind_enums(value, found)),
            _ => {}
        }
    }

    let schema = serde_json::to_value(oneharness_core::sdk_schema::bundle().history_record)
        .expect("the schema serializes");
    let mut found = Vec::new();
    kind_enums(&schema, &mut found);
    assert!(
        found.contains(&vec![
            graph::MESSAGE.to_owned(),
            graph::REASONING.to_owned(),
            oneharness_core::domain::file_changes::KIND.to_owned(),
        ]),
        "no event branch of oneharness's history record closes its kind to [{}, {}, {}]: {found:?}",
        graph::MESSAGE,
        graph::REASONING,
        oneharness_core::domain::file_changes::KIND
    );
}

/// The usage keys this crate reads off a `turn-completed`, against the type that
/// really writes them.
///
/// Not `oneagentgraph::event::Usage`, which declares `tokens_in`, `cost` and a
/// `duration` and which **nothing on this wire writes**: that library relays a
/// settling member's usage copied verbatim out of the onejudge report, so what
/// reaches this crate is `onejudge::Usage`. Gating the copy against the declared-
/// but-unwritten type is what let six keys drift, and every served cost and token
/// count read `null` for it. There is no `duration` here to read because the
/// document has never carried one — a turn's own elapsed time is its attribution
/// candidate's `duration_ms`, which is asserted beside it.
#[test]
fn the_usage_keys_this_crate_reads_are_the_ones_the_wire_carries() {
    use onepipeline_ui::payload::graph;

    let usage = serde_json::to_value(onejudge::Usage {
        input_tokens: Some(1),
        output_tokens: Some(2),
        cache_read_tokens: Some(3),
        cache_write_tokens: Some(4),
        cost_usd: Some(0.5),
    })
    .expect("the usage record serializes");
    let read = [
        graph::INPUT_TOKENS,
        graph::OUTPUT_TOKENS,
        graph::CACHE_READ_TOKENS,
        graph::CACHE_WRITE_TOKENS,
        graph::COST_USD,
    ];
    let declared: Vec<&str> = usage
        .as_object()
        .expect("a mapping")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(declared, read.to_vec());
    assert!(
        !declared.contains(&"duration"),
        "a usage record carrying a duration would make this crate's per-turn \
         elapsed time a second reading of it: {usage}"
    );

    // And the per-turn measurements, which are on the report's attribution and
    // nowhere else. Named through the library's own type so a rename fails here.
    let candidate = serde_json::to_value(onejudge::CandidateAttempt {
        harness: "claude-code".into(),
        harness_id: "claude-code:alternate".into(),
        variant: None,
        model: None,
        status: "ok".into(),
        available: true,
        ran: true,
        failure_kind: None,
        failure_kind_source: None,
        exit_code: Some(0),
        duration_ms: Some(135_190),
        error: None,
        session_id: None,
        history_id: None,
        usage: Some(onejudge::Usage {
            input_tokens: Some(38),
            output_tokens: Some(8_256),
            cache_read_tokens: Some(1_273_766),
            cache_write_tokens: Some(66_561),
            cost_usd: Some(1.509_083),
        }),
    })
    .expect("the candidate serializes");
    for key in ["ran", "duration_ms", "usage"] {
        assert!(
            candidate.get(key).is_some(),
            "a turn's own measurements are read off `{key}`: {candidate}"
        );
    }
}

/// The tool-event names this crate reads off a live `turn-activity`, against the
/// type that mints them.
///
/// `oneagentgraph` builds that payload from the six fields "both member kinds
/// carry under the same names" — onejudge's `ToolEvent` and oneharness's
/// `ActionEvent` — and forwards them unrenamed, which is why four of the names a
/// live tool event is read by are reachable here at all. The same type the
/// *settled* reading takes a report's tool events from, so the two readings of one
/// call cannot come to spell it differently.
///
/// The four beside them — `detail`, `truncated`, `output_truncated` and
/// `tool_call_id` — are `oneagentgraph`'s own, and the version this crate links is
/// the one the pinned `onepipeline` resolves, which predates all four. There is
/// therefore nothing to reconcile them against here; `src/AGENTS.md` records the
/// SDK move that would make them gateable, and until it lands
/// `tests/support/fixture_run.rs` writing the producer's records is the gate.
#[test]
fn the_tool_event_names_a_live_turn_is_read_by_are_the_ones_that_type_declares() {
    use onepipeline_ui::payload::graph;

    let event = serde_json::to_value(onejudge::ToolEvent {
        kind: "tool_result".into(),
        name: None,
        input: None,
        output: Some("2 passed; 0 failed".into()),
        index: 4,
        tool_call_id: None,
    })
    .expect("the tool event serializes");
    for key in [graph::KIND, graph::OUTPUT, graph::INDEX] {
        assert!(
            event.get(key).is_some(),
            "a live tool event is read by `{key}`: {event}"
        );
    }
    // `name` is skipped where a producer has none — which is exactly a
    // `tool_result`, the record whose whole job is to answer a call already named.
    assert!(
        event.get(graph::NAME).is_none(),
        "an observation names no tool: {event}"
    );
    let call = serde_json::to_value(onejudge::ToolEvent {
        kind: "tool_call".into(),
        name: Some("bash".into()),
        input: None,
        output: None,
        index: 3,
        tool_call_id: None,
    })
    .expect("the call serializes");
    assert_eq!(
        call.get(graph::NAME),
        Some(&serde_json::json!("bash")),
        "a call names the tool it invoked: {call}"
    );
}

/// The two role vocabularies a stored report carries, which this crate must never
/// conflate.
///
/// `transcript::Role` says who *wrote a message* and `TelemetryRole` says which
/// *side ran an invocation*, and they are two different closed sets that share no
/// word. Reading a turn's bounds off a `role: judge` row would put the judge's
/// clock on the agent's turn, which is the whole reason both are asserted here as
/// the words the wire carries.
#[test]
fn the_report_spells_its_two_role_vocabularies_the_way_this_crate_reads_them() {
    let message = |role| serde_json::to_value(role).expect("a message role serializes");
    assert_eq!(message(onejudge::Role::User), serde_json::json!("user"));
    assert_eq!(
        message(onejudge::Role::Assistant),
        serde_json::json!("assistant")
    );
    assert_eq!(message(onejudge::Role::System), serde_json::json!("system"));

    let side = |role| serde_json::to_value(role).expect("a telemetry role serializes");
    assert_eq!(
        side(onejudge::TelemetryRole::Agent),
        serde_json::json!("agent")
    );
    assert_eq!(
        side(onejudge::TelemetryRole::Judge),
        serde_json::json!("judge")
    );

    // The two sets are disjoint, so no reading of one can be a reading of the
    // other by accident.
    assert!(
        ![
            message(onejudge::Role::User),
            message(onejudge::Role::Assistant),
            message(onejudge::Role::System),
        ]
        .contains(&side(onejudge::TelemetryRole::Agent)),
        "a message role that spells itself like a telemetry role would let one \
         be read as the other"
    );
}

/// The manager note whose delivery this crate serves, against the SDK's own
/// declaration of it.
///
/// `onepipeline` declares `edits::Operation` and `edits::Delivery` in a private
/// module, so the compiled operation an `edit-committed` carries is read as the
/// wire strings that library writes — the same terms as the `onevcs` vocabulary,
/// and for the same reason. What *is* public beside it is the submitted
/// `channel::Command` and the `note::Reached` disposition the compiled
/// `note-delivered` operation flattens in, and between them they fix every word
/// this crate reads a delivery off: `live` is the mode a planner asks for and
/// `next` the mode that declines the running turn, and `reached` is the run's
/// own account of which party took the note — or that none did, which is the
/// one disposition that means the note is still owed to a later dispatch.
///
/// The `context` op those words used to arrive on is **gone** from the
/// submitted vocabulary — `note` is the one manager-note op — while the
/// `context-added` operation it compiled to is still folded by the engine, and
/// still read here, because the runs that recorded one are still opened.
///
/// Making that module public is the proposal recorded in `src/AGENTS.md`; until
/// it lands, this plus the goldens written from a real reconciler's records is
/// the whole of the gate available.
#[test]
fn the_live_edit_this_crate_reads_a_delivery_off_is_the_one_the_sdk_declares() {
    use onepipeline::channel::{Command, Deliver};
    use onepipeline::note::{Addressee, NoteText, Reached};

    let submitted = |deliver: Deliver| {
        serde_json::to_value(Command::Note {
            id: "docs".into(),
            addressee: Addressee::Worker,
            text: "and the control field"
                .parse::<NoteText>()
                .expect("a usable note"),
            criterion: None,
            deliver,
            persist: true,
            delivery_timeout_seconds: None,
        })
        .expect("the command serializes")
    };
    // The shape `tests/support/fixture_run.rs` writes onto an `edit-committed`:
    // a note that says nothing about delivery attempts the running turn and is
    // carried forward where none took it, and the wire omits both defaults.
    assert_eq!(
        submitted(Deliver::Live),
        serde_json::json!({
            "op": "note",
            "id": "docs",
            "addressee": "worker",
            "text": "and the control field",
        }),
        "a note that says nothing about delivery is the default the SDK documents"
    );
    assert_eq!(
        submitted(Deliver::Next)["deliver"],
        serde_json::json!("next"),
        "the mode that only ever defers, which is the other half of the pair"
    );

    // The disposition a `note-delivered` operation carries, flattened onto the
    // operation under the `reached` tag: the four a conversation read, and the
    // one that says the note is owed to the node's next dispatch. Each is held
    // to the word the fixture writes and `payload::edits` reads.
    let reached = |reached: Reached| {
        serde_json::to_value(reached).expect("the disposition serializes")["reached"].clone()
    };
    for (disposition, word, read) in [
        (Reached::Queued, "queued", true),
        (Reached::Worker { turn: None }, "worker", true),
        (Reached::Supervisor { turn: None }, "supervisor", true),
        (
            Reached::JudgedWith {
                completion_reason: "the note settled it".into(),
            },
            "judged-with",
            true,
        ),
        (Reached::Carried { reason: None }, "carried", false),
    ] {
        assert_eq!(
            disposition.a_conversation_read_it(),
            read,
            "`{word}` is read as {} by the SDK's own reading",
            if read { "delivered" } else { "still owed" }
        );
        assert_eq!(reached(disposition), serde_json::json!(word));
    }

    // How a live turn took the note, written beside a `worker` or `supervisor`
    // disposition and omitted where the record does not say. Each word is the
    // one `payload::edits` reads, and the pair is the whole of the SDK's set.
    use onepipeline::note::NoteTurn;
    let turns = [NoteTurn::Interrupted, NoteTurn::TurnEnd];
    for turn in turns {
        assert_eq!(
            serde_json::to_value(Reached::Worker { turn: Some(turn) })
                .expect("the disposition serializes")["turn"],
            serde_json::json!(turn.as_str())
        );
        assert_eq!(
            serde_json::to_value(Reached::Supervisor { turn: Some(turn) })
                .expect("the disposition serializes")["turn"],
            serde_json::json!(turn.as_str())
        );
        // Exhaustive, so a third way a turn can take a note fails this build.
        match turn {
            NoteTurn::Interrupted | NoteTurn::TurnEnd => {}
        }
    }
    assert_eq!(
        turns.map(NoteTurn::as_str),
        ["interrupted", "turn-end"],
        "the words `docs/contract.md`'s timeline schema 12 names"
    );
    assert!(
        serde_json::to_value(Reached::Worker { turn: None })
            .expect("the disposition serializes")
            .get("turn")
            .is_none(),
        "a disposition that does not say how is written without `turn`"
    );
}

/// Every classified failure and every fall-through reason the fixture reports
/// carry is a word the linked `oneharness` contract declares.
///
/// `onejudge` types a candidate's `failure_kind` and a fall-through's `reason`
/// as strings — they are oneharness's own tokens, copied through — so a fixture
/// could spell one that no release of that library has ever written and every
/// journey over it would still pass. This holds each word the reports here
/// carry to the enumeration `oneharness-core` publishes: `FailureKind::ALL`, the
/// closed set the report schema names, and `FallThroughReason`, which is what a
/// reason has to read back as. The refusal that made this crate move its pin —
/// `model_mismatch`, and `model-mismatch` on the chain that fell through it —
/// is asserted to be among them by name, because a set that silently lost it
/// would be the previous release again.
#[test]
fn the_failure_kinds_and_fall_through_reasons_the_fixtures_carry_are_oneharnesss_own() {
    use oneharness_core::domain::fallback::FallThroughReason;
    use oneharness_core::domain::signals::FailureKind;

    let declared: Vec<&str> = FailureKind::ALL.iter().map(|kind| kind.as_str()).collect();
    assert!(
        declared.contains(&FailureKind::ModelMismatch.as_str()),
        "the linked core does not classify a model mismatch: {declared:?}"
    );
    assert_eq!(FailureKind::ModelMismatch.as_str(), "model_mismatch");
    assert_eq!(FallThroughReason::ModelMismatch.as_str(), "model-mismatch");
    assert_eq!(
        serde_json::to_value(FallThroughReason::ModelMismatch).expect("serializes"),
        serde_json::json!(FallThroughReason::ModelMismatch.as_str()),
        "the reason a chain records is the word the enum spells"
    );

    let mut kinds_seen = 0;
    let mut reasons_seen = 0;
    // The two reports built from `onejudge`'s own types; the third fixture
    // report is a partial document that carries no attribution at all.
    for (name, report) in [
        ("worker_report", fixture_run::worker_report()),
        ("supervised_report", fixture_run::supervised_report()),
    ] {
        let report: onejudge::Report =
            serde_json::from_str(&report).unwrap_or_else(|err| panic!("{name} parses: {err}"));
        for entry in report
            .telemetry
            .as_ref()
            .map(|telemetry| telemetry.attribution.as_slice())
            .unwrap_or_default()
        {
            for kind in entry
                .candidates
                .iter()
                .filter_map(|candidate| candidate.failure_kind.as_deref())
            {
                kinds_seen += 1;
                assert!(
                    declared.contains(&kind),
                    "{name} classifies a candidate `{kind}`, which oneharness does not: \
                     {declared:?}"
                );
            }
            for fell in &entry.fell_through {
                reasons_seen += 1;
                serde_json::from_value::<FallThroughReason>(serde_json::json!(fell.reason))
                    .unwrap_or_else(|err| {
                        panic!(
                            "{name} records a fall-through reason `{}` oneharness does not \
                             declare: {err}",
                            fell.reason
                        )
                    });
            }
        }
    }
    assert!(
        kinds_seen > 0 && reasons_seen > 0,
        "no fixture report carries a classified failure or a fall-through, so this gate \
         holds nothing to the contract"
    );
}

/// Compare the exact browser records with files the linked producer writes, so
/// renamed optional fields cannot disappear through permissive deserialization.
#[test]
fn the_browser_channel_records_match_the_sdks_writer() {
    use onepipeline::channel::layout::{
        Channel, CommandOutcome, QueuedCommands, QueuedReply, Surface, COMMANDS, COMMAND_OUTCOMES,
        REPLIES, SURFACES,
    };
    use std::sync::Arc;

    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let output = std::process::Command::new("node")
        .args([
            "--input-type=module",
            "--eval",
            "import {channelFixtureRecords} from './apps/dag-ui-e2e/fixtures/runs.mjs'; process.stdout.write(JSON.stringify(channelFixtureRecords()));",
        ])
        .current_dir(root)
        .output()
        .expect("Node runs the same channel record builder as the browser fixture");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let records: Value = serde_json::from_slice(&output.stdout).expect("fixture records are JSON");
    let scratch = tempfile::tempdir().expect("a channel for the SDK writer");
    let transport: Arc<dyn onemessagebus::Transport> = Arc::new(
        onemessagebus::LocalTransport::open(scratch.path()).expect("local channel transport"),
    );
    let channel = Channel::open(&transport).expect("the producer's channel layout");
    for record in records[format!("{SURFACES}.jsonl")]
        .as_array()
        .expect("surface records")
    {
        let surface: Surface = serde_json::from_value(record.clone()).expect("SDK surface record");
        channel.push(&surface).expect("the SDK writes the surface");
    }
    for record in records[format!("{REPLIES}.jsonl")]
        .as_array()
        .expect("reply records")
    {
        let reply: QueuedReply = serde_json::from_value(record.clone()).expect("SDK reply record");
        channel
            .replies()
            .push(&reply)
            .expect("the SDK writes the reply");
    }
    // The reconciler's part, as it plays out: each envelope it answered is
    // claimed and answered before the ones still waiting are written, so the
    // cursor the SDK leaves is past the answered ones and short of the rest.
    let outcomes = records[format!("{COMMAND_OUTCOMES}.jsonl")]
        .as_array()
        .expect("command outcome records");
    for record in records[format!("{COMMANDS}.jsonl")]
        .as_array()
        .expect("command envelope records")
    {
        let envelope: QueuedCommands =
            serde_json::from_value(record.clone()).expect("SDK command envelope record");
        channel
            .commands()
            .push(&envelope)
            .expect("the SDK writes the envelope");
        if let Some(answer) = outcomes
            .iter()
            .find(|outcome| outcome["id"] == record["id"])
        {
            let claimed = channel
                .claim_commands()
                .expect("the SDK claims the envelope");
            assert_eq!(claimed.len(), 1, "one envelope claimed at a time");
            let outcome: CommandOutcome =
                serde_json::from_value(answer.clone()).expect("SDK command outcome record");
            channel
                .answer_commands(&outcome)
                .expect("the SDK writes the outcome");
        }
    }
    for (file, expected) in records.as_object().expect("named channel files") {
        let written = fs::read_to_string(scratch.path().join(file))
            .unwrap_or_else(|error| panic!("the SDK did not write fixture file {file}: {error}"));
        let actual: Vec<Value> = written
            .lines()
            .map(|line| serde_json::from_str(line).expect("SDK JSONL"))
            .collect();
        assert_eq!(
            json!(actual),
            *expected,
            "browser {file} must match the producer's exact records"
        );
    }
}

/// The browser fixture writes tool summaries a real member could have written,
/// which means it carries a copy of the bound `oneagentgraph` bounds one to.
///
/// TypeScript cannot read a Rust constant and neither can a `.mjs` fixture, so
/// this is the gate that keeps the copy from drifting: raise the bound there and
/// the fixture's copy fails here until it follows.
#[test]
fn the_browser_fixtures_copy_of_the_activity_bound_matches_the_producers() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("apps/dag-ui-e2e/fixtures/runs.mjs");
    let source = fs::read_to_string(&path).unwrap_or_else(|err| {
        panic!(
            "read {}: {err} — the fixture that carries the copy has moved, so this gate no \
             longer guards anything",
            path.display()
        )
    });
    let declaration = format!(
        "const ACTIVITY_DETAIL_CHARS = {};",
        oneagentgraph::event::MAX_ACTIVITY_DETAIL_CHARS
    );
    assert!(
        source.contains(&declaration),
        "{} does not declare `{declaration}`; the fixture's bound has drifted from \
         oneagentgraph's own MAX_ACTIVITY_DETAIL_CHARS",
        path.display()
    );
}

/// The words a `release-adopted` says it delivered with are the engine's, read
/// off the schema it publishes for that payload, and the browser labels each and
/// its fixture writes one of them.
///
/// TypeScript cannot read that schema, so this is the gate on the browser's copy:
/// a word the engine adds, renames or drops fails here until the mapper in
/// `release.tsx` and the fixture in `runs.mjs` follow it.
#[test]
fn the_browsers_release_delivery_words_are_the_ones_the_engine_publishes() {
    let registry = onepipeline::payload::registry();
    let id = onepipeline::payload::schema_of(onepipeline::event::PipelineKind::ReleaseAdopted);
    let schema = registry
        .schema(&id)
        .unwrap_or_else(|| panic!("the engine publishes no schema under {id}"));
    let reference = schema["properties"]["delivery"]["$ref"]
        .as_str()
        .expect("`delivery` names its words by reference");
    let pointer = reference
        .strip_prefix('#')
        .expect("a reference into the same document");
    let words: Vec<&str> = schema
        .pointer(pointer)
        .and_then(|words| words["oneOf"].as_array())
        .expect("the delivery words are a closed choice")
        .iter()
        .map(|word| word["const"].as_str().expect("each word is a constant"))
        .collect();
    assert!(!words.is_empty(), "{schema}");

    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mapper = root.join("apps/dag-ui/src/features/timeline/release.tsx");
    let mapper = fs::read_to_string(&mapper)
        .unwrap_or_else(|err| panic!("read {}: {err}", mapper.display()));
    for word in &words {
        assert!(
            mapper.contains(&format!("delivery === \"{word}\"")),
            "release.tsx labels no `release-adopted` delivered with `{word}`, which the engine \
             writes"
        );
    }

    let fixture = root.join("apps/dag-ui-e2e/fixtures/runs.mjs");
    let fixture = fs::read_to_string(&fixture)
        .unwrap_or_else(|err| panic!("read {}: {err}", fixture.display()));
    let adoptions: Vec<&str> = fixture
        .split("\"release-adopted\",")
        .skip(1)
        .map(|after| {
            after
                .split_once("delivery: \"")
                .and_then(|(_, rest)| rest.split_once('"'))
                .map(|(word, _)| word)
                .expect("the fixture's adoption names its delivery")
        })
        .collect();
    assert!(
        !adoptions.is_empty(),
        "runs.mjs writes no `release-adopted`"
    );
    for word in adoptions {
        assert!(
            words.contains(&word),
            "runs.mjs writes a `release-adopted` delivered with `{word}`, which the engine \
             never writes: {words:?}"
        );
    }
}

/// The browser files a journal record under every kind the two producers that
/// publish a vocabulary declare.
///
/// The gate sits on this side because TypeScript cannot read a Rust declaration and
/// both declarations are Rust; `apps/dag-ui/AGENTS.md` has the rest.
/// `onepipeline::event::PIPELINE_KINDS` is that library's own complete list, and
/// what makes the `oneagentgraph` list below complete is that the match over it has
/// no wildcard: a variant added there stops this file compiling.
///
/// A kind this names is a category nobody has decided yet rather than a defect — the
/// app draws an unrecognized kind under an explicit default.
#[test]
fn the_browser_files_every_kind_those_libraries_declare() {
    use oneagentgraph::event::EventKind;

    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("packages/timeline-categories/src/index.test.ts");
    let source = fs::read_to_string(&path).unwrap_or_else(|err| {
        panic!(
            "read {}: {err} — the suite that carries the corpus has moved, so this gate no \
             longer guards anything",
            path.display()
        )
    });

    // Iterating an enum means listing it, and the match is what keeps the list
    // honest. The spellings themselves are each library's own `as_str`, never a
    // third copy of the wire.
    let agentgraph = [
        EventKind::GraphStarted,
        EventKind::MemberStarted,
        EventKind::PreTurnContext,
        EventKind::TurnStarted,
        EventKind::TurnActivity,
        EventKind::TurnMessage,
        EventKind::TurnCompleted,
        EventKind::JudgeDecided,
        EventKind::TurnInterrupted,
        EventKind::NoteAdmitted,
        EventKind::NoteWithdrawn,
        EventKind::MemberHeartbeat,
        EventKind::FallbackAdvanced,
        EventKind::OneharnessSession,
        EventKind::ConversationContinued,
        EventKind::MemberDied,
        EventKind::CronFired,
        EventKind::CronReset,
        EventKind::MemberSettled,
        EventKind::JudgeVerdict,
        EventKind::GraphSettled,
        EventKind::ConversationCompacted,
    ]
    .into_iter()
    .map(|kind| match kind {
        EventKind::GraphStarted
        | EventKind::MemberStarted
        | EventKind::PreTurnContext
        | EventKind::TurnStarted
        | EventKind::TurnActivity
        | EventKind::TurnMessage
        | EventKind::TurnCompleted
        | EventKind::JudgeDecided
        | EventKind::TurnInterrupted
        | EventKind::NoteAdmitted
        | EventKind::NoteWithdrawn
        | EventKind::MemberHeartbeat
        | EventKind::FallbackAdvanced
        | EventKind::OneharnessSession
        | EventKind::ConversationContinued
        | EventKind::MemberDied
        | EventKind::CronFired
        | EventKind::CronReset
        | EventKind::MemberSettled
        | EventKind::JudgeVerdict
        | EventKind::GraphSettled
        | EventKind::ConversationCompacted => kind.as_str(),
    });
    let declared: Vec<&str> = onepipeline::event::PIPELINE_KINDS
        .iter()
        .map(|kind| kind.as_str())
        .chain(agentgraph)
        .collect();
    assert!(
        declared.len() > 20,
        "{} kinds is fewer than either producer has ever declared; this gate is reading the \
         wrong thing",
        declared.len()
    );

    let filed = corpus_keys(&source);
    let unfiled: Vec<&str> = declared
        .iter()
        .copied()
        .filter(|kind| !filed.iter().any(|key| key == kind))
        .collect();
    assert!(
        unfiled.is_empty(),
        "{} files no category for {unfiled:?}, which onepipeline and oneagentgraph declare; \
         decide one for each and add it to CORPUS",
        path.display()
    );
}

/// The three release kinds `onepipeline` writes, against that library's own
/// declaration of them.
///
/// The companion of the `onevcs` gate above, and the other half of one sequencing:
/// that library records what a *release* did and this one records what a **node
/// waiting on one** did. Both vocabularies are now declared as types, so a kind
/// renamed in either fails here rather than in a timeline that silently stops
/// carrying the wait a stalled run is stalled on.
#[test]
fn the_pipeline_release_vocabulary_this_crate_reads_is_the_one_that_library_declares() {
    use onepipeline_ui::payload::pipeline;

    for (declared, copied) in [
        (
            onepipeline::event::PipelineKind::ReleaseWait,
            pipeline::RELEASE_WAIT,
        ),
        (
            onepipeline::event::PipelineKind::ReleaseArrived,
            pipeline::RELEASE_ARRIVED,
        ),
        (
            onepipeline::event::PipelineKind::ReleaseAdopted,
            pipeline::RELEASE_ADOPTED,
        ),
    ] {
        assert_eq!(declared.as_str(), copied, "{declared:?}");
    }
}

/// The six release kinds this crate declares, against the browser's own corpus.
///
/// The two gates above hold each kind to the library that declares it. This one
/// runs in the other direction, at the seam no Rust type reaches: a kind this
/// crate reads and the browser has decided no category for is a record that
/// reaches a reader as the default, which is the honest answer for a kind nobody
/// has seen and the wrong one for a kind this crate names.
///
/// It is deliberately not a check that the *categories* agree. Which of the eleven
/// a kind reads under is a decision the browser owns; that it has made one is what
/// is owed here.
#[test]
fn the_browser_files_every_release_kind_this_crate_reads() {
    use onepipeline_ui::payload::{pipeline, vcs};

    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("packages/timeline-categories/src/index.test.ts");
    let source = fs::read_to_string(&path).unwrap_or_else(|err| {
        panic!(
            "read {}: {err} — the suite that carries the corpus has moved, so this gate no \
             longer guards anything",
            path.display()
        )
    });
    let filed = corpus_keys(&source);
    let declared = [
        vcs::RELEASE_PROBED,
        vcs::RELEASE_ACKNOWLEDGED,
        vcs::RELEASE_OBSERVED,
        pipeline::RELEASE_WAIT,
        pipeline::RELEASE_ARRIVED,
        pipeline::RELEASE_ADOPTED,
    ];
    let unfiled: Vec<&str> = declared
        .into_iter()
        .filter(|kind| !filed.iter().any(|key| key == kind))
        .collect();
    assert!(
        unfiled.is_empty(),
        "{} files no category for {unfiled:?}, which this crate reads as release \
         records; decide one for each and add it to CORPUS",
        path.display()
    );
}

/// Every key of the `CORPUS` map in the category vocabulary's own tests.
///
/// Parsed rather than matched as substrings so a kind named in that file's prose,
/// or filed under some other table, cannot be mistaken for one the corpus holds.
/// A key is quoted unless it is a bare identifier — which is the formatter's
/// choice rather than the author's, so both spellings are read.
fn corpus_keys(source: &str) -> Vec<String> {
    let start = source
        .find("const CORPUS")
        .unwrap_or_else(|| panic!("the category vocabulary declares no CORPUS to gate"));
    source[start..]
        .lines()
        .skip(1)
        .take_while(|line| !line.starts_with("};"))
        .filter_map(|line| {
            let key = line.trim().split(':').next()?.trim();
            let key = key
                .strip_prefix('"')
                .map_or(key, |rest| rest.strip_suffix('"').unwrap_or(rest));
            (!key.is_empty()
                && key.chars().all(|character| {
                    character.is_ascii_lowercase() || "-0123456789".contains(character)
                }))
            .then(|| key.to_owned())
        })
        .collect()
}

/// A telemetry document as `onepipeline` writes one, for the tests below to
/// break one property of at a time.
fn telemetry_document() -> Value {
    serde_json::json!({
        "schema_version": 2,
        "run_id": fixture_run::RUN_ID,
        "wall_ms": 31_000,
        "buckets": [
            { "name": "agent", "ms": 13_000 },
            { "name": "judge" },
            { "name": "llmlint" },
            { "name": "gate", "ms": 2_000 },
            { "name": "publication_wait", "ms": 9_000 },
            { "name": "lock_wait", "ms": 1_100 },
            { "name": "setup", "ms": 1_900 },
            { "name": "scheduling", "ms": 4_000 }
        ],
        "usage": {
            "total": { "input": 1_600, "output": 430, "cost_usd": 0.53 }
        },
        "dispatches": 2,
        "settled_done": 2,
        "no_diff": 0,
        "surfaces_queued": 0,
        "surfaces_read": 0
    })
}

/// The document above, with one thing about it changed, as the SDK's own type
/// reads it back — or the SDK's own refusal of it.
///
/// The SDK's document is what reaches this crate's boundary now: the fold hands
/// one over in-process and the summary carries one. So what a document *can*
/// be is what that type admits, and the cases below split along that line —
/// what the type itself refuses never reaches `validated`, and what it admits
/// is what `validated` has to rule on.
fn document_with(
    change: impl FnOnce(&mut Value),
) -> Result<onepipeline::views::RunTelemetry, serde_json::Error> {
    let mut document = telemetry_document();
    change(&mut document);
    serde_json::from_value(document)
}

/// The run the document above is about, which is the run these tests ask about.
fn telemetry_run() -> RunId {
    RunId::try_from(fixture_run::RUN_ID).expect("valid")
}

/// One way of breaking the document above: what it is, how, and what the
/// refusal has to say.
type Broken = (&'static str, fn(&mut Value), &'static str);

/// A document the SDK's type admits, held to the producer's contract by this
/// crate's boundary.
fn projected(
    change: impl FnOnce(&mut Value),
) -> Result<onepipeline_ui::telemetry::RunTelemetry, onepipeline_ui::telemetry::Unreadable> {
    let document = document_with(change).expect("a document the SDK's own type reads");
    onepipeline_ui::telemetry::of_aggregate(&telemetry_run(), &document)
}

#[test]
fn a_telemetry_document_that_holds_to_its_producers_contract_is_read() {
    let document = projected(|_| {}).expect("the document a run really produces");
    assert_eq!(document.wall_ms, 31_000);
    assert_eq!(
        document.bucket(onepipeline_ui::telemetry::BucketName::Agent),
        Some(13_000)
    );
    // An unmeasured bucket is present and absent at once: named, so the set is
    // whole, and carrying no span, so nothing reads it as a measured zero.
    assert_eq!(
        document.bucket(onepipeline_ui::telemetry::BucketName::Judge),
        None
    );
    assert_eq!(document.measured_ms(), 31_000);
    assert_eq!(
        document
            .usage_of(onepipeline_ui::telemetry::Party::Total)
            .cost_usd
            .map(onepipeline_ui::telemetry::Cost::get),
        Some(0.53)
    );
    // A party nothing reported for reads as unknown, from its absence.
    assert!(document
        .usage_of(onepipeline_ui::telemetry::Party::Llmlint)
        .is_empty());
}

/// Everything a document can be that this build must not project.
///
/// The producer states each of these about what it writes, and every one of them
/// is a thing a reader would otherwise serve as fact: a bucket set that does not
/// add up, time that was never on the clock, a party reported as having spent
/// nothing when nobody measured it, a whole other run's clock. A malformed
/// document has to become an absence of timing with a reason, never a payload.
///
/// Two lists, because two boundaries rule. The SDK's own type refuses a document
/// that is not one of its documents — no run, no version, a bucket it has no
/// name for — before this crate sees it; everything else is a document that
/// type admits and this crate's `validated` refuses by name.
#[test]
fn a_document_that_breaks_the_producers_contract_is_refused_by_name() {
    let unreadable_by_the_sdk: [Broken; 6] = [
        (
            "a bucket named twice",
            |document| {
                document["buckets"][1] = serde_json::json!({ "name": "agent", "ms": 0 });
            },
            "a telemetry document carries exactly",
        ),
        (
            "a bucket left out",
            |document| {
                document["buckets"]
                    .as_array_mut()
                    .expect("the buckets")
                    .retain(|bucket| bucket["name"] != serde_json::json!("setup"));
            },
            "a telemetry document carries exactly",
        ),
        (
            "a version this build does not read",
            |document| document["schema_version"] = serde_json::json!(1),
            "schema_version 1, and this build reads 2",
        ),
        (
            "a document about no run at all",
            |document| {
                document
                    .as_object_mut()
                    .expect("a mapping")
                    .remove("run_id");
            },
            "missing field `run_id`",
        ),
        (
            "no version at all",
            |document| {
                document
                    .as_object_mut()
                    .expect("a mapping")
                    .remove("schema_version");
            },
            "missing field `schema_version`",
        ),
        (
            "a bucket this build cannot add up",
            |document| {
                document["buckets"][2] = serde_json::json!({ "name": "dispatching", "ms": 1 });
            },
            "unknown variant `dispatching`",
        ),
    ];
    for (what, change, said) in unreadable_by_the_sdk {
        let refused = document_with(change)
            .expect_err(&format!("{what} is not a document the SDK's type reads"));
        assert!(
            refused.to_string().contains(said),
            "{what}: the refusal does not name it — {refused}"
        );
    }

    let refusals: [Broken; 4] = [
        (
            "a document about another run",
            |document| {
                document["run_id"] = serde_json::json!(fixture_run::OTHER_RUN_ID);
            },
            "the document is run `run-20260807-d4e5f6`'s",
        ),
        (
            "more time measured than the clock ran",
            |document| document["wall_ms"] = serde_json::json!(1_000),
            "the buckets measure 31000ms of a 1000ms wall clock",
        ),
        (
            "a party present and reporting nothing",
            |document| document["usage"]["judge"] = serde_json::json!({}),
            "the `judge` party is present and reports nothing",
        ),
        (
            "a cost that is not an amount of money",
            |document| {
                document["usage"]["total"]["cost_usd"] = serde_json::json!(-1.0);
            },
            "the `total` party cost -1.0",
        ),
    ];
    for (what, change, said) in refusals {
        let refused = projected(change).expect_err(&format!("{what} is not a telemetry document"));
        assert!(
            refused.to_string().contains(said),
            "{what}: the refusal does not name it — {refused}"
        );
    }
}

/// A number no clock could hold is refused whichever layer notices it.
///
/// `1e999` is valid JSON and not a `f64`, so the SDK's reader refuses it while
/// decoding rather than this crate while checking; both are refusals, and the
/// one thing that must not happen is a cost of infinity reaching a payload.
#[test]
fn a_cost_no_number_can_hold_never_reaches_a_payload() {
    let refused = projected(|document| {
        document["usage"]["total"]["cost_usd"] = serde_json::json!(1e308);
        document["usage"]["total"]["input"] = serde_json::json!(1);
    })
    .map(|document| {
        document
            .usage_of(onepipeline_ui::telemetry::Party::Total)
            .cost_usd
            .map(onepipeline_ui::telemetry::Cost::get)
    });
    match refused {
        Ok(cost) => assert!(
            cost.is_some_and(f64::is_finite),
            "a cost that reached a payload is a number: {cost:?}"
        ),
        Err(unreadable) => assert!(unreadable.to_string().contains("cost")),
    }
    // Written as text rather than through `serde_json::json!`, because `1e999` is
    // not a number any `Value` holds either — and the rest of the document is the
    // good one, so the cost is the only thing there is to refuse it for.
    let overflowed = telemetry_document().to_string().replace("0.53", "1e999");
    assert!(
        serde_json::from_str::<onepipeline::views::RunTelemetry>(&overflowed).is_err(),
        "a cost past every number is not a cost"
    );
}

/// The one way a cost is made, held to what a cost can be.
///
/// The document boundary refuses a negative through this very type, but JSON has
/// no NaN and no infinity to write one of, so those are only reachable where the
/// type is — from a reader that computed a number and called it money. `Cost` is
/// what stands between any of them and a payload, so it is driven where it
/// stands rather than only through the one caller that exists today.
#[test]
fn a_cost_is_an_amount_of_money_or_it_is_never_made() {
    use onepipeline_ui::telemetry::Cost;

    assert_eq!(Cost::try_from(0.53).map(Cost::get), Ok(0.53));
    // Free is an amount of money; a debt, a NaN and an infinity are not.
    assert_eq!(Cost::try_from(0.0).map(Cost::get), Ok(0.0));
    for refused in [-0.01_f64, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let rejected =
            Cost::try_from(refused).expect_err(&format!("{refused:?} is not an amount of money"));
        assert!(
            rejected.to_string().contains("not an amount of money"),
            "{refused:?}: the refusal does not say so — {rejected}"
        );
    }
}

/// The words this crate names a bucket and a party by, against the words the
/// document spells them with.
///
/// They are two spellings of one vocabulary — one for a refusal to read, one on
/// the wire — and a refusal that names a bucket the document does not have is a
/// reader sending an operator to look for the wrong thing. Read back rather than
/// written out, because reading is the only direction this crate has: the
/// document is the producer's to write.
#[test]
fn every_bucket_and_party_is_named_as_the_document_spells_it() {
    use onepipeline_ui::telemetry::{BucketName, Party};

    for name in BucketName::ALL {
        let read: BucketName = serde_json::from_value(serde_json::json!(name.as_str()))
            .unwrap_or_else(|err| panic!("`{}` is not a bucket name: {err}", name.as_str()));
        assert_eq!(read, name);
    }
    for party in [Party::Agent, Party::Judge, Party::Llmlint, Party::Total] {
        let read: Party = serde_json::from_value(serde_json::json!(party.as_str()))
            .unwrap_or_else(|err| panic!("`{}` is not a party: {err}", party.as_str()));
        assert_eq!(read, party);
    }
}

/// This crate's copy of the stack's shared filter grammar, held to the wire the
/// grammar fixes.
///
/// The grammar's owner is `onepipeline` now — its
/// `onepipeline::filter::{EventFilter, Matcher}`, the core's generic filter over
/// the engine's own agent-stack vocabulary, published as `agent.event-filter@1`
/// in its `schemas/events.json` — and each sibling producer declares the same
/// grammar over a vocabulary of its own. This crate keeps a copy of it because a
/// read API asks the grammar a per-request question of its own. So this is the
/// drift gate that stands in for linking the declaration. It is a **type** gate,
/// like the event vocabulary above: the copy is held to the engine's own
/// serialization, reached through the exact release this crate links, rather
/// than to a second reading of the wire alone — and, since the schema document
/// ships with that release, to the `agent.event-filter@1` it publishes as well.
///
/// One field is deliberately *not* shared: this grammar has no `round` matcher.
/// Execution is continuous, the label is deprecated and stamped by nothing, and a
/// matcher over it would be a filter that silently matched nothing.
#[test]
fn the_filter_grammar_this_crate_reads_is_the_one_the_stack_shares() {
    use onepipeline_ui::filter::{EventFilter, Matcher};

    // Every field a matcher may name, and exactly those, under exactly these
    // names: this is the document a sibling producer reads off the same query.
    let mine = serde_json::to_value(Matcher {
        source: Some(onepipeline::event::Source::Agentgraph),
        kind: Some("turn-*".into()),
        phase: Some(onepipeline::event::Phase::Review),
        significance: Some(onepipeline::vocabulary::Significance::Milestone),
        run_id: Some("run-1".into()),
        node: Some("build".into()),
        step: Some("compile".into()),
        member: Some("worker".into()),
        persona: Some("engineer".into()),
    })
    .expect("this crate's matcher serializes");
    assert_eq!(
        mine,
        serde_json::json!({
            "source": "agentgraph",
            "kind": "turn-*",
            "phase": "review",
            "significance": "milestone",
            "run_id": "run-1",
            "node": "build",
            "step": "compile",
            "member": "worker",
            "persona": "engineer",
        }),
        "the shared grammar's matcher has drifted"
    );

    // And the same document off the engine's own type, filled the same way:
    // this is what makes the gate read that library's declaration rather than a
    // second transcription of what it happens to emit. The engine keeps the
    // dimension and the reserved labels behind `fields`, and flattens them onto
    // the wire beside `source` and `kind`.
    assert_eq!(
        mine,
        serde_json::to_value(onepipeline::filter::Matcher {
            source: Some(onepipeline::event::Source::Agentgraph),
            kind: Some("turn-*".into()),
            fields: onepipeline::vocabulary::MatchFields {
                significance: Some(onepipeline::vocabulary::Significance::Milestone),
                phase: Some(onepipeline::event::Phase::Review),
                run_id: Some("run-1".into()),
                node: Some("build".into()),
                step: Some("compile".into()),
                member: Some("worker".into()),
                persona: Some("engineer".into()),
            },
        })
        .expect("the engine's matcher serializes"),
        "this crate's matcher has drifted from the one the engine declares"
    );
    // And read back through the engine's own reader, the same document is the
    // same matcher: the fields this copy names are exactly the ones it admits.
    let theirs: onepipeline::filter::Matcher =
        serde_json::from_value(mine.clone()).expect("the engine reads this crate's matcher");
    assert_eq!(serde_json::to_value(theirs).expect("serializes"), mine);

    // And the schema that release publishes for the grammar,
    // `agent.event-filter@1`, admits this crate's matcher: the gate reads the
    // document a producer in another language reads the grammar from, too. (It
    // leaves a matcher's unknown keys open, so the refusal of `round` below is
    // held to the engine's reader rather than to that document.)
    onepipeline::vocabulary::registry()
        .check(
            &onepipeline::vocabulary::EVENT_FILTER,
            &serde_json::json!({"include": [mine], "exclude": []}),
        )
        .expect("the engine's published filter schema admits this crate's matcher");

    // A matcher that names nothing serializes to nothing, so a spec round-trips
    // as the file wrote it rather than gaining every key it left unasked — which
    // is the sibling's behaviour too, not a convention this crate chose.
    assert_eq!(
        serde_json::to_value(EventFilter::default()).expect("serializes"),
        serde_json::json!({})
    );
    assert_eq!(
        serde_json::to_value(onepipeline::filter::EventFilter::default())
            .expect("the engine's filter serializes"),
        serde_json::json!({})
    );

    // `round` is refused rather than ignored: `deny_unknown_fields` is what stops
    // a spec written against the round era from silently matching everything.
    assert!(
        serde_json::from_str::<EventFilter>(r#"{"include":[{"round":1}]}"#).is_err(),
        "a matcher over a label nothing stamps must not parse"
    );
    assert!(
        serde_json::from_str::<onepipeline::filter::EventFilter>(r#"{"include":[{"round":1}]}"#)
            .is_err(),
        "the engine's reader admits a matcher over `round`"
    );
    // And so is a list this grammar does not have, for the same reason.
    assert!(serde_json::from_str::<EventFilter>(r#"{"only":[]}"#).is_err());
}

#[test]
fn the_browser_fixture_excludes_the_linked_harness_binaries_from_its_path() {
    let corpus: Vec<String> = serde_json::from_str(include_str!(
        "../apps/dag-ui-e2e/fixtures/harness-binaries.json"
    ))
    .expect("browser harness binary corpus");
    let mut declared: Vec<_> = oneharness_core::domain::harness::all()
        .iter()
        .map(|spec| spec.default_bin)
        .collect();
    declared.sort_unstable();
    assert_eq!(corpus, declared);
}

/// Every record a timeline lists serves every key of its payload as `fields`,
/// under the record's own wire key and with the record's own value — but for a
/// value that says nothing and a `vcs` session's credential, which no event
/// serves. Held over every event of the fixture run's run-scope timeline, read
/// back against the journal records each event names by its `record_id`.
#[test]
fn every_timeline_event_serves_its_records_payload_but_the_session_token() {
    let (_workspace, root) = fixture_run::workspace();
    fixture_run::write(&root, fixture_run::RUN_ID);
    let run = RunId::try_from(fixture_run::RUN_ID).expect("valid");
    let timeline = enveloped(store_over(&root).timeline(
        &run,
        &TimelineQuery {
            scope: TimelineScope::Run,
            filter: None,
        },
    ));
    let view =
        RunView::open(&RunPaths::under(&root, fixture_run::RUN_ID)).expect("the fixture run");
    let records: std::collections::HashMap<String, &onepipeline::event::Envelope> = view
        .events
        .iter()
        .map(|event| (format!("{}.{}", event.stream, event.seq), event))
        .collect();
    let mut events = Vec::new();
    let mut pending = vec![&timeline["spans"]];
    while let Some(spans) = pending.pop() {
        for span in spans.as_array().into_iter().flatten() {
            events.extend(span["events"].as_array().into_iter().flatten());
            pending.push(&span["children"]);
        }
    }
    let mut read = 0;
    let mut credentials = 0;
    for event in events {
        let Some(record) = event["record_id"].as_str().and_then(|id| records.get(id)) else {
            continue;
        };
        read += 1;
        let expected: serde_json::Map<String, Value> = record
            .payload
            .iter()
            .filter(|(key, value)| {
                let credential =
                    record.source == onepipeline::event::Source::Vcs && *key == "token";
                credentials += usize::from(credential);
                !credential
                    && !value.is_null()
                    && **value != json!("")
                    && **value != json!([])
                    && **value != json!({})
            })
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        let served = event
            .get("fields")
            .cloned()
            .unwrap_or_else(|| Value::Object(serde_json::Map::new()));
        assert_eq!(served, Value::Object(expected), "{event}");
        assert!(
            !event.to_string().contains("a-vcs-session-token"),
            "an event served the session's token: {event}"
        );
    }
    assert!(read > 0, "the timeline listed no journal record");
    assert!(
        credentials > 0,
        "the fixture holds no session token to withhold"
    );
}

/// The subscription bounds `docs/contract.md` states are the ones the hub
/// keeps: its retained frames and the grace a disconnected subscription has.
#[test]
fn the_subscription_bounds_the_contract_states_are_the_ones_the_hub_keeps() {
    use onepipeline_ui::contract::{DISCONNECTED_GRACE, RETAINED_FRAMES};
    let contract = contract_text();
    let thousands = |value: usize| {
        let digits = value.to_string();
        let (head, tail) = digits.split_at(digits.len() - 3);
        format!("{head},{tail}")
    };
    assert!(
        contract.contains(&format!(
            "its latest **{}** emitted frames",
            thousands(RETAINED_FRAMES)
        )),
        "docs/contract.md does not state the {RETAINED_FRAMES} retained frames the hub keeps"
    );
    assert!(
        contract.contains(&format!(
            "for at most **{} seconds**",
            DISCONNECTED_GRACE.as_secs()
        )),
        "docs/contract.md does not state the {:?} grace the hub keeps",
        DISCONNECTED_GRACE
    );
    assert!(
        contract.contains(&format!(
            "at most once every **{} polls**",
            onepipeline_ui::live::ROW_POLLS_PER_READ
        )),
        "docs/contract.md does not state how often the hub reads a run's row"
    );
    // And the telemetry fold's interval, and the bound it keeps on a run that
    // never goes quiet: twice it.
    let refold = onepipeline_ui::live::TELEMETRY_REFOLD.as_secs();
    assert!(
        contract.contains(&format!("at least {refold} seconds after the last fold")),
        "docs/contract.md does not state the {refold} s refold interval the hub keeps"
    );
    assert!(
        contract.contains(&format!("once it is {} seconds behind", refold * 2)),
        "docs/contract.md does not state the {} s bound the hub keeps",
        refold * 2
    );
}

/// What schema 27 serves is stated in `docs/contract.md`, beside the version:
/// both status words a node holding finished work for a release settles in, and
/// the `awaiting` list its result carries.
#[test]
fn the_contract_states_the_words_and_the_field_finished_work_held_for_a_release_serves() {
    let text = contract_text();
    for stated in [
        "**Schema 27 is finished work held for a release.**",
        "**`complete-but-draft`**",
        "**`complete-but-held`**",
        "`held-for-release`",
        "`graph.node_results[NODE]` gains **`awaiting`**",
        "`[{producer, target}]`",
        "is served **no `awaiting`**, never an empty list",
    ] {
        assert!(
            text.contains(stated),
            "docs/contract.md does not state: {stated}"
        );
    }
}

/// The fields schema 26 and timeline schema 14 serve are each stated in
/// `docs/contract.md`, beside the version that serves them: the description the
/// engine's resolver gives a turn record and a live-activity entry, where a tool
/// event sits, the harness session read whole, the line an unresolved reference
/// is served as, and the runtime the browser reads off a check's own two stamps.
#[test]
fn the_contract_states_every_field_the_transcript_reading_serves() {
    let text = contract_text();
    for stated in [
        "**Schema 26 is every turn read whole from its transcript.**",
        "**Timeline schema 14 describes every turn record in one line.**",
        "`views::transcript`",
        "`transcript unavailable: <path>: <why>`",
        "A live-activity entry gains **`description`** under schema 26",
        "gains **`description`**: the linked engine resolver's one line",
        "**`tool`**, `{index, tool_call_id?, turn?}`",
        "A live tool event gains **`toolCallId`**",
        "served whole and live as **`turns`**",
        "**`unavailable`** carries the resolver's",
        "`completed_at - started_at` for a finished check",
    ] {
        assert!(
            text.contains(stated),
            "docs/contract.md does not state: {stated}"
        );
    }
}

/// Where the engine's exported human-item schemas are checked in: beside the
/// browser model whose types `packages/dag-model/src/human-items-codegen.ts`
/// generates from them.
fn human_items_schema_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("packages/dag-model/src/human-items.schema.json")
}

/// **The checked-in human-item schema is the linked engine's.** The browser's
/// response types are generated from that file, so a moved engine whose
/// records changed fails here — and the generated types fail their own drift
/// test in `packages/dag-model` until regenerated — rather than the browser
/// quietly reading an old shape. `UPDATE_CONTRACT_FIXTURES=1` rewrites it.
#[test]
fn the_checked_in_human_item_schema_is_the_linked_engines() {
    let exported = onepipeline::human_items::schemas();
    let path = human_items_schema_path();
    if std::env::var_os(UPDATE).is_some() {
        fs::write(&path, canonical(&exported)).expect("write the schema");
    }
    // Compared as JSON rather than as bytes: the file is formatted by the
    // workspace's Biome, which owns how every JSON file under `packages/` is laid
    // out, so after an update it is `just format` that settles its bytes.
    let checked_in: Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap_or_default()).unwrap_or(Value::Null);
    assert_eq!(
        checked_in,
        exported,
        "{} is not what the linked engine's human_items::schemas() exports; rerun with \
         {UPDATE}=1, then `just format` and regenerate the browser's types",
        path.display()
    );
}

/// A real `onepipeline-api serve` over a fresh runs root whose human-item
/// journal holds `item` as the engine records a raise, and whose host-local
/// configuration enables human items and names the approval adapter the item is
/// bound to. Killed when dropped; the adapter's command is never run, because
/// nothing here resolves the item.
///
/// The journal line is written rather than raised: the raise route refuses an
/// approval reference, which only a plan's own human step carries, so the record
/// is the engine's `human-item-raised` envelope — the shape its writer appends —
/// around the checked-in item.
struct ApprovalHost {
    child: std::process::Child,
    address: std::net::SocketAddr,
    _workspace: tempfile::TempDir,
}

impl ApprovalHost {
    fn start(item: &Value) -> Self {
        use std::io::BufRead;
        let (workspace, runs) = fixture_run::workspace();
        let journal = runs.join(onepipeline::human_items::JOURNAL_PATH);
        fs::create_dir_all(journal.parent().expect("the journal's directory"))
            .expect("the journal's directory");
        let raised = json!({
            "v": 2, "ts": item["created_at"], "stream": "human-items", "seq": 0,
            "source": "pipeline", "kind": "human-item-raised", "labels": {},
            "payload": {
                "schema_version": 2, "item_id": item["id"], "owner": item["owner"],
                "action": "human-item-raised", "item": item, "resolution": null,
            },
            "artifacts": [],
        });
        fs::write(&journal, format!("{raised}\n")).expect("the journal");
        let config = workspace.path().join("config");
        fs::create_dir_all(config.join("onepipeline")).expect("the config dir");
        fs::write(
            config.join("onepipeline/config.yaml"),
            "human_items:\n  enabled: true\n  approval_adapters:\n    approve-design:\n      \
             command: [\"false\"]\n      undo: [\"false\"]\n",
        )
        .expect("the human-items configuration");
        let checkout = workspace.path().join("checkout");
        fs::create_dir_all(&checkout).expect("the checkout");
        let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_onepipeline-api"))
            .args(["serve", "--runs-root"])
            .arg(&runs)
            .args(["--bind", "127.0.0.1:0"])
            // The configuration is read from the directory the server starts in
            // and the user layer: this workspace's own, never the operator's.
            .current_dir(&checkout)
            .env("XDG_CONFIG_HOME", &config)
            .env("XDG_CACHE_HOME", workspace.path().join("cache"))
            .env("ONEVCS_HOME", workspace.path().join("onevcs-home"))
            .env_remove(onepipeline_ui::cli::SESSION_ENV)
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("the binary runs");
        let mut line = String::new();
        std::io::BufReader::new(child.stdout.take().expect("stdout is piped"))
            .read_line(&mut line)
            .expect("the server names its address");
        let address = line
            .rsplit_once("http://")
            .and_then(|(_, rest)| rest.trim().parse().ok())
            .unwrap_or_else(|| panic!("the server did not name an address: {line:?}"));
        Self {
            child,
            address,
            _workspace: workspace,
        }
    }
}

impl Drop for ApprovalHost {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// **An item bound to an approval adapter is served as the engine recorded it.**
/// `human-items/approval-item.json` is a plan's approval question carrying
/// `approval` and `approval_action`; it is the engine's own record, and the
/// human-items list and the item route each serve it unchanged — so a reader
/// linking an engine that refuses the binding, which emptied the whole list,
/// fails here rather than on the Action items page.
#[test]
fn an_item_bound_to_an_approval_adapter_is_served_unchanged() {
    use onepipeline::human_items::{HumanItem, HumanItemDetail};
    use onepipeline_ui::human_items::HumanItemList;

    let item: Value = serde_json::from_str(&read_fixture("human-items/approval-item.json"))
        .expect("the fixture parses");
    serde_json::from_value::<HumanItem>(item.clone()).expect("the engine's own record");
    assert!(item["approval"].is_object() && item["approval_action"].is_object());
    let host = ApprovalHost::start(&item);

    let listed = http::get(host.address, routes::HUMAN_ITEMS);
    assert_eq!(listed.status, 200, "{}", listed.body);
    serde_json::from_str::<HumanItemList>(&listed.body).expect("the engine's views");
    let views = listed.json()["items"].clone();
    let [view] = views.as_array().expect("items").as_slice() else {
        panic!("the list holds the one item: {views}");
    };
    assert_eq!(
        view["item"], item,
        "the list does not serve the item unchanged"
    );

    let id = item["id"].as_str().expect("an id");
    let shown = http::get(host.address, &format!("{}/{id}", routes::HUMAN_ITEMS));
    assert_eq!(shown.status, 200, "{}", shown.body);
    serde_json::from_str::<HumanItemDetail>(&shown.body).expect("the engine's detail");
    assert_eq!(
        shown.json()["item"],
        item,
        "the item route does not serve the item unchanged"
    );
}

/// **The page's batch limit is the linked engine's.** The send bar splits drafts at
/// this number, and a constant the schema does not carry can only be held here.
#[test]
fn the_pages_batch_limit_is_the_linked_engines() {
    let page = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("apps/dag-ui/src/features/human-items/human-item-drafts.ts"),
    )
    .expect("the page's draft module reads");
    let declared = format!(
        "export const MAX_BATCH_ANSWERS = {};",
        onepipeline::human_items::MAX_BATCH_ANSWERS
    );
    assert!(
        page.contains(&declared),
        "the page does not declare {declared}"
    );
}

/// **Every human-item golden is a record the engine accepts.** Each route's
/// fixture decodes as the engine's own type for that route — whose decoders
/// validate state, resolution, counts and previews.
#[test]
fn every_human_item_fixture_is_the_engines_record() {
    use onepipeline::human_items::{HumanItemBatchReceipt, HumanItemDetail, HumanItemReceipt};
    use onepipeline_ui::human_items::HumanItemList;

    let read =
        |name: &str| fs::read_to_string(fixture_dir().join(name)).expect("the fixture reads");
    let list: HumanItemList =
        serde_json::from_str(&read("human-items.json")).expect("the list is the engine's views");
    assert!(!list.items.is_empty(), "the list golden pins some items");
    serde_json::from_str::<HumanItemDetail>(&read("human-item.json"))
        .expect("the detail is the engine's HumanItemDetail");
    for receipt in [
        "human-items-raise.json",
        "human-item-answer.json",
        "human-item-complete.json",
        "human-item-dismiss.json",
        "human-item-reopen.json",
        "human-item-note.json",
    ] {
        serde_json::from_str::<HumanItemReceipt>(&read(receipt))
            .unwrap_or_else(|err| panic!("{receipt} is not the engine's receipt: {err}"));
    }
    let batch: HumanItemBatchReceipt = serde_json::from_str(&read("human-item-answers.json"))
        .expect("the batch answer is the engine's HumanItemBatchReceipt");
    assert_eq!(batch.answered.len(), 1, "the batch golden pins one answer");
    // The schema's own vocabulary agrees: no owner-ended state, and the four
    // priorities with their display labels.
    let schema = onepipeline::human_items::schemas();
    assert!(!schema.to_string().contains("owner_ended"));
    assert_eq!(
        schema["priority_labels"],
        json!({"high": "High", "low": "Low", "medium": "Medium", "urgent": "Critical"})
    );
}

/// **The engine judges every record of the shared verdict corpus as the
/// corpus says.** `tests/fixtures/human-items/verdicts.json` is the one list of
/// records the browser's parsers are also held to
/// (`packages/dag-model/src/human-items.test.ts`), so a rule the engine's
/// decoder gains or drops fails here first, and the corpus moving with it
/// fails the browser's half until its parsers judge the same.
#[test]
fn the_engine_judges_every_human_item_verdict_as_the_corpus_says() {
    use onepipeline::human_items::{HumanItemDetail, HumanItemView};

    let corpus: Value = serde_json::from_str(
        &fs::read_to_string(fixture_dir().join("human-items/verdicts.json"))
            .expect("the corpus reads"),
    )
    .expect("the corpus parses");
    let cases = corpus["cases"].as_array().expect("cases");
    assert!(
        cases.len() > 20,
        "the corpus judges {} records",
        cases.len()
    );
    for case in cases {
        let record = case["record"].clone();
        let accepted = match case["type"].as_str() {
            Some("HumanItemDetail") => serde_json::from_value::<HumanItemDetail>(record).is_ok(),
            Some("HumanItemView") => serde_json::from_value::<HumanItemView>(record).is_ok(),
            other => panic!("a verdict of an unknown type {other:?}"),
        };
        assert_eq!(
            accepted,
            case["accept"].as_bool().expect("a verdict"),
            "the engine judges {} otherwise",
            case["name"]
        );
    }
}

/// The browser/API corpus reads real host check fields and every classified state.
/// VCS exports Check and CheckState, but no journal payload schema; compare its
/// serialized fields and computed state rather than inventing a schema here.
#[test]
fn check_visibility_records_follow_the_host_check_contract() {
    let records: Vec<Value> = serde_json::from_str(include_str!(
        "../apps/dag-ui-e2e/fixtures/check-visibility.json"
    ))
    .expect("shared check visibility records");
    let mut states = std::collections::BTreeSet::new();
    for record in records
        .iter()
        .filter(|record| record["kind"] == "change-check")
    {
        let payload = &record["payload"];
        let check: onevcs::Check =
            serde_json::from_value(payload.clone()).expect("a producer check");
        let state = serde_json::to_value(check.state()).expect("producer state");
        assert_eq!(payload["state"], state, "{}", check.name);
        states.insert(state.as_str().unwrap().to_owned());
        let declared = serde_json::to_value(check).expect("producer fields");
        for (field, value) in payload.as_object().unwrap() {
            if field != "state" {
                assert_eq!(
                    declared.get(field),
                    Some(value),
                    "undeclared check field {field}"
                );
            }
        }
    }
    assert_eq!(
        states,
        onepipeline_ui::payload::vcs::CheckState::ALL
            .map(|state| state.as_str().to_owned())
            .into_iter()
            .collect()
    );
}

/// **The every-kind corpus is one record of every kind the linked engine writes,
/// each in the shape that engine publishes for it.** The browser journey that opens
/// each record's detail and finds every value of its payload there
/// (`apps/dag-ui-e2e/dag-ui-event-details.spec.ts`) is only as complete as this
/// corpus, so a kind the engine adds, or a payload it reshapes, fails here: every
/// `onepipeline::event::PIPELINE_KINDS` kind has a record, and each record's
/// payload passes the engine's own registry for that kind.
#[test]
fn the_every_kind_corpus_is_every_engine_kind_in_its_own_shape() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("apps/dag-ui-e2e/fixtures/every-kind.json");
    let corpus: Value = serde_json::from_str(&fs::read_to_string(&path).expect("the corpus reads"))
        .expect("the corpus parses");
    let records = corpus["records"].as_array().expect("records");
    let registry = onepipeline::payload::registry();
    let mut refused = Vec::new();
    for kind in onepipeline::event::PIPELINE_KINDS {
        let Some(record) = records
            .iter()
            .find(|record| record["source"] == "pipeline" && record["kind"] == kind.as_str())
        else {
            refused.push(format!("{}: no record", kind.as_str()));
            continue;
        };
        if let Err(why) =
            registry.check(&onepipeline::payload::schema_of(*kind), &record["payload"])
        {
            refused.push(format!("{}: {why}", kind.as_str()));
        }
    }
    assert!(
        refused.is_empty(),
        "{} does not hold the linked engine's kinds in their shapes:\n{}",
        path.display(),
        refused.join("\n")
    );
}

/// **Every engine record of the event-list and message-drawer corpora is in the
/// shape the linked engine publishes for its kind.** The journeys of
/// `apps/dag-ui-e2e/dag-ui-event-list.spec.ts` and `dag-ui-message-drawer.spec.ts`
/// read loops, surfaces, edits and commands off these records through the real read
/// API, so a record the engine would never write is a journey proving nothing about
/// a run it would.
#[test]
fn every_engine_record_of_the_recorded_corpora_is_in_its_own_shape() {
    for corpus in ["event-list.json", "message-drawer.json"] {
        holds_only_engine_records(corpus);
    }
}

/// The DAG view's headlines for the engine's own surface kinds are keyed by the
/// words the engine publishes: a kind it renames fails here rather than falling
/// back to the general headline unnoticed.
#[test]
fn every_surface_kind_the_engine_publishes_has_a_headline_of_its_own() {
    use onepipeline::channel::SurfaceKind;
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("apps/dag-ui/src/features/timeline/message-wording.json");
    let wordings: Value =
        serde_json::from_str(&fs::read_to_string(&path).expect("they read")).expect("they parse");
    for kind in [
        SurfaceKind::CHECK_IN,
        SurfaceKind::FINDING,
        SurfaceKind::EDIT_APPLIED,
        SurfaceKind::TITLE_UNVERIFIED,
        SurfaceKind::REVIEW_REPLY_PENDING,
        SurfaceKind::PROVISIONING_FAILED,
        SurfaceKind::ADOPTION_NEVER_COMPLETES,
        SurfaceKind::DECLINED_RULING,
    ] {
        assert!(
            wordings[kind]["says"].is_string(),
            "{} words no headline for `{kind}`",
            path.display()
        );
    }
}

fn holds_only_engine_records(corpus: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("apps/dag-ui-e2e/fixtures")
        .join(corpus);
    let corpus: Value = serde_json::from_str(&fs::read_to_string(&path).expect("the corpus reads"))
        .expect("the corpus parses");
    let registry = onepipeline::payload::registry();
    let mut refused = Vec::new();
    for (index, record) in corpus["records"]
        .as_array()
        .expect("records")
        .iter()
        .enumerate()
    {
        assert_eq!(
            record["source"], "pipeline",
            "record {index} is the engine's own"
        );
        let kind = onepipeline::event::PIPELINE_KINDS
            .iter()
            .find(|kind| record["kind"] == kind.as_str())
            .unwrap_or_else(|| {
                panic!(
                    "record {index} is no kind the engine writes: {}",
                    record["kind"]
                )
            });
        if let Err(why) =
            registry.check(&onepipeline::payload::schema_of(*kind), &record["payload"])
        {
            refused.push(format!("record {index} ({}): {why}", kind.as_str()));
        }
    }
    assert!(
        refused.is_empty(),
        "{}:\n{}",
        path.display(),
        refused.join("\n")
    );
}

/// What the judge that wrote `text` reads it as, by its own reader: the ruling's
/// word and the text it gives, or `None` where it reads no ruling.
fn producer_reading(judge: &str, text: &str) -> Option<(&'static str, String)> {
    match judge {
        "supervisor" => match onejudge::parse_supervisor(text) {
            onejudge::SupervisorOutcome::Completed { reason } => Some(("done", reason)),
            onejudge::SupervisorOutcome::Continue { message, .. } => Some(("not done", message)),
            onejudge::SupervisorOutcome::NoInstruction { reason } => Some(("not done", reason)),
            onejudge::SupervisorOutcome::Unparseable { .. } => None,
        },
        "verdict" => match onejudge::parse_verdict(onejudge::JudgeKind::Boolean, "judge", text) {
            Ok(onejudge::JudgeVerdict {
                value: onejudge::JudgeValue::Bool(met),
                reason,
                ..
            }) => Some((
                if met {
                    "criteria met"
                } else {
                    "criteria not met"
                },
                reason,
            )),
            Ok(_) | Err(_) => None,
        },
        other => panic!("a judge the fixture cannot name: {other}"),
    }
}

/// The ruling shapes `packages/dag-model`'s `readRuling` words are the judge's
/// own: each of `tests/fixtures/judge-rulings.json`'s texts reads, by
/// `onejudge`'s `parse_supervisor` and `parse_verdict`, as the ruling the fixture
/// says — and that ruling is the sentence and word the DAG view shows for it,
/// which `ruling.test.ts` holds `readRuling` to. A shape the producer changes
/// fails here before the view words a ruling the judge never gave.
#[test]
fn the_judge_rulings_the_view_words_are_the_ones_onejudge_reads() {
    let fixture: Value =
        serde_json::from_str(&read_fixture("judge-rulings.json")).expect("the fixture is JSON");
    let rulings = fixture["rulings"].as_array().expect("rulings");
    let lead = |word: &str| match word {
        "done" => "Done",
        "not done" => "Not done",
        "criteria met" => "Criteria met",
        "criteria not met" => "Criteria not met",
        other => panic!("a word the view does not show: {other}"),
    };
    let mut read = 0;
    for ruling in rulings {
        let judge = ruling["judge"].as_str().expect("a judge");
        let text = ruling["text"].as_str().expect("a text");
        let produced = producer_reading(judge, text);
        let expected = match &ruling["producer"] {
            Value::Null => None,
            producer => Some((
                producer["word"].as_str().expect("a word"),
                producer["said"].as_str().expect("what it said").to_owned(),
            )),
        };
        assert_eq!(
            produced.as_ref().map(|(word, said)| (*word, said.as_str())),
            expected.as_ref().map(|(word, said)| (*word, said.as_str())),
            "{text:?}"
        );
        match &expected {
            // A ruling the producer reads is the one the view words.
            Some((word, said)) => {
                read += 1;
                assert_eq!(ruling["word"], *word, "{text:?}");
                assert_eq!(
                    ruling["sentence"],
                    format!("{}: {said}", lead(word)),
                    "{text:?}"
                );
            }
            // Text it reads no ruling from is shown as recorded.
            None => assert_eq!(ruling["sentence"], text, "{text:?}"),
        }
    }
    assert!(
        read > 0 && read < rulings.len(),
        "the fixture holds both kinds"
    );
}

/// The skill-links corpus's runs, served: the graph's plan tasks of `run`, by id.
fn skill_link_tasks(run: &str) -> std::collections::BTreeMap<String, Value> {
    let (_workspace, root) = fixture_run::workspace();
    fixture_run::write_skill_links(&root);
    let served = store_over(&root)
        .run(
            &RunId::try_from(run).expect("valid"),
            &RunQuery {
                include_conversations: false,
                filter: None,
            },
        )
        .expect("the skill-links run serves");
    served.payload["graph"]["plan"]["tasks"]
        .as_array()
        .expect("the graph's plan tasks")
        .iter()
        .map(|task| {
            (
                task["id"].as_str().expect("a task id").to_owned(),
                task.clone(),
            )
        })
        .collect()
}

/// The `skills` of the corpus's `skills-linked` record for `node`'s dispatch
/// `attempt`, exactly as `SkillsLinked` wrote them.
fn recorded_skill_links(node: &str, attempt: u64) -> Value {
    let corpus: Value =
        serde_json::from_str(fixture_run::SKILL_LINKS_CORPUS).expect("the corpus is JSON");
    corpus["runs"]
        .as_array()
        .expect("the corpus's runs")
        .iter()
        .flat_map(|run| run["records"].as_array().expect("a run's records"))
        .find(|record| {
            record["kind"] == "skills-linked"
                && record["node"] == node
                && record["payload"]["attempt"] == attempt
        })
        .unwrap_or_else(|| panic!("the corpus records {node}'s dispatch {attempt}'s links"))
        ["payload"]["skills"]
        .clone()
}

/// **A node dispatched twice serves its skills in the order the plan names them,
/// each linked to the `SKILL.md` its second dispatch's worker received.** Both
/// dispatches recorded links, at different commits; the served links are the
/// second's, `skills_attempt` names it, and `dispatches` counts both. A node
/// dispatched once serves its one record's links under `skills_attempt` 1.
#[test]
fn a_node_dispatched_twice_serves_its_skills_linked_from_the_second_dispatch() {
    let tasks = skill_link_tasks(fixture_run::SKILL_LINKS_RUN);
    let retried = &tasks["retried"];
    assert_eq!(
        retried["skills"],
        recorded_skill_links("retried", 2),
        "{retried}"
    );
    assert_ne!(
        recorded_skill_links("retried", 1),
        recorded_skill_links("retried", 2),
        "the corpus's two dispatches link different commits, or this proves nothing"
    );
    let names: Vec<&Value> = retried["skills"]
        .as_array()
        .expect("skills")
        .iter()
        .map(|skill| &skill["name"])
        .collect();
    assert_eq!(names, [&json!("api-contract"), &json!("release-notes")]);
    assert_eq!(retried["skills_attempt"], json!(2), "{retried}");
    assert_eq!(retried["dispatches"], json!(2), "{retried}");

    let single = &tasks["single"];
    assert_eq!(
        single["skills"],
        recorded_skill_links("single", 1),
        "{single}"
    );
    assert_eq!(single["skills_attempt"], json!(1), "{single}");
    assert_eq!(single["dispatches"], json!(1), "{single}");
}

/// **Where a node's latest dispatch journalled no `skills-linked` record and an
/// earlier one did, the links and `skills_attempt` are the earlier record's**, and
/// `dispatches` still counts the later dispatch, which is how a reader is told the
/// links are not the latest dispatch's.
#[test]
fn a_dispatch_that_recorded_no_links_leaves_the_earlier_dispatchs_standing() {
    let tasks = skill_link_tasks(fixture_run::SKILL_LINKS_RUN);
    let earlier = &tasks["earlier"];
    assert_eq!(
        earlier["skills"],
        recorded_skill_links("earlier", 1),
        "{earlier}"
    );
    assert_eq!(earlier["skills_attempt"], json!(1), "{earlier}");
    assert_eq!(earlier["dispatches"], json!(2), "{earlier}");
}

/// Every reason onevcs records a skill unlinked, read off the schema the linked
/// engine publishes for `skills-linked` — onevcs's `UnlinkedReason` is
/// `#[non_exhaustive]`, so no match in this crate can list its variants, and the
/// engine states its wire form word for word.
fn unlinked_reasons() -> Vec<String> {
    let registry = onepipeline::payload::registry();
    let id = onepipeline::payload::schema_of(onepipeline::event::PipelineKind::SkillsLinked);
    let schema = registry
        .schema(&id)
        .unwrap_or_else(|| panic!("the engine publishes no schema under {id}"));
    let reasons: Vec<String> = schema["$defs"]["UnlinkedReason"]["oneOf"]
        .as_array()
        .unwrap_or_else(|| panic!("the unlinked reasons are a closed choice: {schema}"))
        .iter()
        .map(|reason| {
            reason["const"]
                .as_str()
                .expect("each reason is a constant")
                .to_owned()
        })
        .collect();
    assert!(!reasons.is_empty(), "{schema}");
    reasons
}

/// **Every reason onevcs records a skill unlinked is served intact**: one node per
/// reason the engine's schema names, each skill's `link` exactly the recorded
/// `{state: "unlinked", reason, path?}`, which reads back as onevcs's own
/// `FileLink::Unlinked` with that reason.
#[test]
fn every_unlinked_reason_is_served_with_its_reason_intact() {
    use onevcs::{FileLink, UnlinkedReason};
    let tasks = skill_link_tasks(fixture_run::SKILL_LINKS_RUN);
    for word in unlinked_reasons() {
        let reason: UnlinkedReason =
            serde_json::from_value(json!(word)).expect("onevcs reads its own reason");
        let node = format!("unlinked-{word}");
        let task = tasks
            .get(&node)
            .unwrap_or_else(|| panic!("the skill-links corpus has no node {node}"));
        assert_eq!(task["skills"], recorded_skill_links(&node, 1), "{task}");
        let link = &task["skills"][0]["link"];
        assert_eq!(link["state"], json!("unlinked"), "{task}");
        assert_eq!(link["reason"], json!(word), "{task}");
        let read: FileLink = serde_json::from_value(link.clone()).expect("onevcs reads the link");
        assert!(
            matches!(read, FileLink::Unlinked { reason: served, .. } if served == reason),
            "{node}: {link}"
        );
        assert_eq!(task["skills_attempt"], json!(1), "{task}");
    }
}

/// The browser's words for each unlinked reason are a copy of onevcs's vocabulary
/// TypeScript cannot read, so this is the gate on it: every reason the engine's
/// schema names has its own reader-facing words in the Task tab's table. The
/// browser journey takes its cases from the corpus's `unlinked-<reason>` nodes,
/// which [`every_unlinked_reason_is_served_with_its_reason_intact`] holds to the
/// same schema.
#[test]
fn the_browser_words_every_unlinked_reason_the_engine_records() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("apps/dag-ui/src/features/timeline/skill-links.ts");
    let words =
        fs::read_to_string(&path).unwrap_or_else(|err| panic!("read {}: {err}", path.display()));
    for reason in unlinked_reasons() {
        assert!(
            words.contains(&format!("\"{reason}\": \""))
                || words.contains(&format!("\n  {reason}: \"")),
            "skill-links.ts has no words for the unlinked reason `{reason}`, which the engine \
             records"
        );
    }
}

/// **A skills-bearing node with no `skills-linked` record serves its names and no
/// link**: one dispatched in a run recorded before the engine wrote the record, and
/// one never dispatched, which also carries no `skills_attempt` or `dispatches`. A
/// node naming no skills carries none of the three keys.
#[test]
fn a_node_without_a_skills_record_serves_its_names_alone() {
    let unrecorded = skill_link_tasks(fixture_run::SKILL_LINKS_UNRECORDED_RUN);
    let predates = &unrecorded["predates"];
    assert_eq!(
        predates["skills"],
        json!([{ "name": "api-contract" }, { "name": "release-notes" }]),
        "{predates}"
    );
    assert_eq!(predates.get("skills_attempt"), None, "{predates}");
    assert_eq!(predates["dispatches"], json!(1), "{predates}");

    let tasks = skill_link_tasks(fixture_run::SKILL_LINKS_RUN);
    let waiting = &tasks["waiting"];
    assert_eq!(
        waiting["skills"],
        json!([{ "name": "api-contract" }, { "name": "release-notes" }]),
        "{waiting}"
    );
    for key in ["skills_attempt", "dispatches"] {
        assert_eq!(waiting.get(key), None, "{key}: {waiting}");
    }
    let outline = &tasks["outline"];
    for key in ["skills", "skills_attempt", "dispatches"] {
        assert_eq!(outline.get(key), None, "{key}: {outline}");
    }
}

/// The member names a `z.strictObject({...})` block of the browser's model
/// declares at `indent`, in order: the top level of `sidebarRowSchema` at two
/// spaces, its `nodes` at four and its `group` at six.
fn declared_members(block: &str, indent: usize) -> Vec<String> {
    let prefix = " ".repeat(indent);
    block
        .lines()
        .filter_map(|line| {
            let rest = line.strip_prefix(&prefix)?;
            let name = rest.split(':').next()?;
            (!rest.starts_with(' ')
                && rest.contains(':')
                && !name.is_empty()
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
            .then(|| name.to_owned())
        })
        .collect()
}

/// `sidebarRowSchema`'s declaration in the browser's model, from its opening to
/// its close.
fn sidebar_row_schema_block() -> String {
    let source = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("packages/dag-model/src/index.ts"),
    )
    .expect("the model reads");
    let start = source
        .find("export const sidebarRowSchema = z.strictObject({")
        .expect("the model declares sidebarRowSchema");
    let end = source[start..]
        .find("\n});")
        .expect("the declaration closes");
    source[start..start + end].to_owned()
}

/// The keys of one JSON object, in order.
fn keys_of(value: &Value) -> Vec<String> {
    value
        .as_object()
        .unwrap_or_else(|| panic!("{value} is not an object"))
        .keys()
        .cloned()
        .collect()
}

/// **The sidebar rows the real server builds are the rows the browser's
/// `sidebarRowSchema` declares (schema 33).** Every run shape's row, built by
/// `payload::sidebar_row` over a run directory the SDK reads, and every row the
/// served subscription frames pinned in `tests/fixtures`, carries exactly the
/// members the schema declares — `nodes.waiting` and `group.own` among them — in
/// its order; `waiting` counts the run's waiting nodes, and `own` says whether
/// the run's launched project is its group.
#[test]
fn the_sidebar_rows_the_server_builds_are_the_ones_the_browser_declares() {
    let block = sidebar_row_schema_block();
    let top = declared_members(&block, 2);
    let nodes = declared_members(
        &block[block.find("  nodes: z.strictObject({").expect("nodes")..],
        4,
    )
    .into_iter()
    .take_while(|name| name != "updated_at")
    .collect::<Vec<_>>();
    let group = declared_members(&block[block.find("  group: z").expect("group")..], 6)
        .into_iter()
        .take(3)
        .collect::<Vec<_>>();
    assert_eq!(
        nodes,
        ["total", "done", "failed", "running", "waiting"],
        "{block}"
    );
    assert_eq!(group, ["project", "name", "own"], "{block}");
    let held_to = |row: &Value, at: &str| {
        let mut keys = keys_of(row);
        if row.get("started_at").is_none() {
            keys.insert(
                top.iter()
                    .position(|key| key == "started_at")
                    .expect("declared"),
                "started_at".to_owned(),
            );
        }
        assert_eq!(keys, top, "{at}: {row}");
        assert_eq!(keys_of(&row["nodes"]), nodes, "{at}: {row}");
        if !row["group"].is_null() {
            assert_eq!(keys_of(&row["group"]), group, "{at}: {row}");
            assert!(row["group"]["own"].is_boolean(), "{at}: {row}");
        }
    };

    let mut waited = false;
    let mut grouped = false;
    for (shape, write) in shapes() {
        let (_workspace, root) = fixture_run::workspace();
        let run = write(&root);
        let paths = RunPaths::under(&root, &run);
        let summary = RunSummary::of(&paths).unwrap_or_else(|err| panic!("{shape}: {err}"));
        let id = RunId::try_from(run.as_str()).expect("a usable run id");
        let row = onepipeline_ui::payload::sidebar_row(&id, &summary, &paths);
        held_to(&row, shape);
        waited |= row["nodes"]["waiting"].as_u64().expect("a count") > 0;
        if let Some(project) = summary.group.as_deref() {
            grouped = true;
            assert_eq!(
                row["group"]["own"],
                json!(summary.project == project),
                "{shape}: {row}"
            );
        }
    }
    assert!(waited, "no shape's row counted a waiting node");
    assert!(grouped, "no shape's row was in a project");

    let frames: Value =
        serde_json::from_str(&read_fixture("subscription-frames.json")).expect("the frames");
    let mut served = 0;
    for frame in frames.as_array().expect("frames") {
        let rows = match frame["type"].as_str() {
            Some("sidebar.snapshot") => frame["rows"].as_array().cloned().unwrap_or_default(),
            Some("run.changed") => vec![frame["row"].clone()],
            _ => Vec::new(),
        };
        for row in rows {
            held_to(&row, "subscription-frames.json");
            served += 1;
        }
    }
    assert!(served > 0, "the pinned frames carry no sidebar row");
}

/// **The outputs route's golden is the engine's `PlanOutputs`.** The route sits
/// under the project route, its body's top level is what the SDK serializes for
/// a listing, each entry and attestation carries the members `docs/contract.md`
/// names in that order, and every state and reason is one the SDK's own
/// `PlanOutputState` and `PlanOutputVoidReason` serialize to. The golden itself
/// is what the real route served (`tests/e2e/plan_outputs.rs`), which that
/// journey also holds to what `onepipeline plan outputs --json` prints.
#[test]
fn the_outputs_golden_is_the_engines_plan_outputs() {
    use onepipeline::templates::{PlanOutputState, PlanOutputVoidReason, TemplateOptions};

    assert_eq!(
        routes::PROJECT_OUTPUTS,
        format!("{}/outputs", routes::PROJECT)
    );
    let golden: Value =
        serde_json::from_str(&read_fixture("project-outputs.json")).expect("the golden");
    let project = golden["project"].as_str().expect("a project");
    ProjectId::try_from(project).expect("the golden names a qualified project");
    let dir = tempfile::tempdir().expect("a directory");
    let listed = onepipeline::verbs::plan_outputs(
        project,
        &TemplateOptions {
            working_dir: dir.path().to_path_buf(),
            ..TemplateOptions::default()
        },
    )
    .expect("a listing with no template root reads nothing");
    let listed = serde_json::to_value(&listed).expect("the listing serializes");
    assert_eq!(keys_of(&listed), keys_of(&golden));
    assert_eq!(listed["project"], golden["project"]);

    let contract = contract_text();
    let entry = [
        "id",
        "title",
        "template",
        "description",
        "template_digest",
        "url",
        "path",
        "attestations",
    ];
    let attestation = ["kind", "by", "at", "state", "reason"];
    assert!(contract.contains(
        "`{\"id\", \"title\", \"template\", \"description\", \"template_digest\", \"url\", \
         \"path\", \"attestations\": [{\"kind\", \"by\", \"at\", \"state\", \"reason\"}]}`"
    ));
    let states: Vec<Value> = [PlanOutputState::Valid, PlanOutputState::Void]
        .iter()
        .map(|state| serde_json::to_value(state).expect("a state"))
        .collect();
    let reasons: Vec<Value> = [
        PlanOutputVoidReason::ContentMoved,
        PlanOutputVoidReason::BarMoved,
        PlanOutputVoidReason::PlanChanged,
    ]
    .iter()
    .map(|reason| serde_json::to_value(reason).expect("a reason"))
    .collect();
    let outputs = golden["outputs"].as_array().expect("outputs");
    assert!(!outputs.is_empty(), "the golden pins some outputs");
    let mut void = false;
    for output in outputs {
        assert_eq!(keys_of(output), entry, "{output}");
        for held in output["attestations"].as_array().expect("attestations") {
            assert_eq!(keys_of(held), attestation, "{held}");
            assert!(states.contains(&held["state"]), "{held}");
            if held["state"] == json!("void") {
                void = true;
                assert!(reasons.contains(&held["reason"]), "{held}");
            } else {
                assert!(held["reason"].is_null(), "{held}");
            }
        }
    }
    assert!(void, "the golden pins a void attestation and its reason");
}
