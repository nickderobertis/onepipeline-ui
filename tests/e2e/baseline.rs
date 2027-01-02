//! What this branch's base commit served, served again.
//!
//! A change that moves what a payload is *read from* — an engine adoption, a
//! record's shape, a repair to how a conversation is assembled — moves a great
//! deal under this crate at once, and the failure mode that would not show up
//! anywhere else is a *quiet* one: a field that stopped being served because the
//! record it was read from moved, on a route whose golden nobody thought to look
//! at. A fixture cannot catch that, because a fixture is editable by the change
//! it is meant to hold — so the baseline here is read from version control.
//!
//! **What these journeys assert is a property of the pair, not of any one
//! change.** An earlier form of them asserted the movement a particular branch
//! made: that `/healthz` reported a *different* release than its base, and that
//! four launch-record shapes went from unreadable to readable. Both held while
//! that adoption was a branch and could not hold once it *became* the base,
//! because there is then no movement left to assert — so they passed on the
//! change request and failed on `main` forever after. Nothing here may name a
//! release, a shape or a count that one commit introduced; what is asserted is
//! only that this build serves what its base served, whatever that was.
//!
//! The journeys start the base commit's own `onepipeline-api` beside this build's
//! over **one** runs root and ask both the same questions. What they compare is
//! what the criterion is about: every route the older binary answered is answered
//! now, and every field it served on each of them is served now. Values are
//! deliberately not compared — repairing what a conversation is *read from* is
//! the whole point of changes like these, and a value that improved is a change
//! a branch's own record states rather than one a comparison should refuse.
//!
//! **The timeline is the one exception, because its contract is the opposite.**
//! `docs/contract.md` declares which fields each timeline schema adds and which
//! bounds it corrects. Every other span and event stays byte-for-byte what the
//! schema before served, so a value that moved without a bump saying so is
//! exactly what a comparison should refuse.
//! [`every_span_and_event_the_base_commits_timeline_served_is_served_unchanged`]
//! compares those bytes, with the fields a newer schema declared set aside.
//!
//! **`/healthz` is no exception to that, and must not be made one.** It names the
//! engine the binary links, so the two sides report the same release on a branch
//! that did not move the SDK pin and different ones on a branch that did — which
//! makes either an equality or an inequality here a statement about *one* branch,
//! failing on every other. What the served release must be is
//! `server::healthz_answers_without_reading_run_storage`, against
//! `onepipeline::VERSION`, and `contract::the_health_body_round_trips_and_names_the_release_this_crate_links`
//! against the golden that moves with the pin. The comparison here owes that
//! route only what it owes every other: the fields.
//!
//! **Neither journey builds anything.** Compiling another commit's whole
//! dependency graph is the expensive half of this, and it lives behind the
//! `onepipeline-ui:ensure-baseline` Nx target — the same arrangement the sibling
//! CLI has, and for the same reason: a change to a workflow, a script or a
//! document must not make the crate's tests build a second server. These
//! journeys are the only ones that edge is declared for: they are a project of
//! their own, `onepipeline-ui-baseline`, and no other tier's profile selects them,
//! so nothing but the comparison pays for the comparison. `check` runs every tier. What
//! reaches here is a provisioned binary and the commit it was stamped with, and a
//! stamp naming anything but this branch's base fails the journey rather than
//! comparing this build against something that is not what it replaced.

use std::collections::BTreeSet;
use std::fs;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Command;

use onepipeline_ui::contract::routes;
use onepipeline_ui::payload;
use serde_json::Value;

use crate::fixture_run;
use crate::http;
use crate::serving::{ForeignServing, Serving};
use crate::sibling;
use crate::timeline_schema::{
    TIMELINE_DOCUMENT_ADDITIONS, TIMELINE_EVENT_ADDITIONS, TIMELINE_KIND_ADDITIONS,
    WIRE_KEYED_FIELDS,
};

/// The environment variable naming the provisioned baseline server.
///
/// Exported by the justfile beside the sibling CLI's, so every tier that runs
/// this suite reaches the one binary the `ensure-baseline` target built rather
/// than whatever a checkout happens to hold.
const BASELINE_BIN_ENV: &str = "ONEPIPELINE_UI_BASELINE_BIN";

/// This repository's own checkout, which is where the base commit is read from.
fn repository() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// One `git` invocation in this checkout, or the reason it could not be made.
fn git(arguments: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repository())
        .args(arguments)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .filter(|answer| !answer.is_empty())
}

/// The commit this branch forked from, as version control records it.
///
/// `origin/main` first and `main` after it: a clone made by the harness has the
/// remote ref and a working checkout has both, and a merge base against either is
/// the same commit. Not `HEAD~`, which is this branch's previous commit rather
/// than its base, and would compare a change against itself the moment the branch
/// carried two.
pub(crate) fn base_commit() -> String {
    ["origin/main", "main"]
        .into_iter()
        .find_map(|reference| git(&["merge-base", "HEAD", reference]))
        .unwrap_or_else(|| {
            panic!(
                "this checkout resolves neither `origin/main` nor `main`, so there is no base \
                 commit to compare against and this journey is guarding nothing"
            )
        })
}

/// The base commit's own server binary, as `just _ensure-baseline` provisioned
/// it, and the commit it was built from.
///
/// The stamp is read rather than trusted: the recipe rebuilds when the base
/// moves, and a stamp that names something else means this journey is about to
/// compare against a commit that is not the one this branch forked from — which
/// says nothing while looking exactly like a comparison that did.
fn baseline_binary(base: &str) -> PathBuf {
    let provisioned = repository().join(".tools/bin").join(format!(
        "onepipeline-api-baseline{}",
        std::env::consts::EXE_SUFFIX
    ));
    let binary =
        std::env::var_os(BASELINE_BIN_ENV).map_or_else(|| provisioned.clone(), PathBuf::from);
    // The variable says *which* provisioned binary, not which program: this
    // journey spawns what it names, and the one path this repository provisions to
    // is derivable here. So a value that is anything else is refused rather than
    // run, on the same terms `scripts/ensure-baseline-api.sh` refuses one before
    // deleting and writing at it — a whole path compared, because a prefix test
    // admits `.tools/bin/../../something`.
    assert_eq!(
        binary, provisioned,
        "{BASELINE_BIN_ENV} names a path this clone does not provision to; run the \
         `onepipeline-ui:ensure-baseline` target, which exports the one it writes"
    );
    assert!(
        binary.is_file(),
        "{} is not provisioned: run `just _ensure-baseline`, which is the \
         `onepipeline-ui:ensure-baseline` target every test tier depends on",
        binary.display()
    );
    let stamp = fs::read_to_string(format!("{}.commit", binary.display()))
        .unwrap_or_else(|err| panic!("{}.commit: {err}", binary.display()));
    assert_eq!(
        stamp.trim(),
        base,
        "the provisioned baseline was built from another commit; run \
         `just _ensure-baseline`"
    );
    binary
}

/// The runs root both servers are asked about.
///
/// Five recorded runs between them — a settled one with reports and artifacts, a
/// re-asked node's lanes, a publication that never landed, a run with no journal
/// at all, and a driver stopped mid-flight — so the comparison covers the payload
/// rather than a corner of it.
///
/// Every launch record in it is rewritten into the shape the base commit's engine
/// could read. That is not a convenience: that engine refused a record naming a
/// project or carrying any key it had no field for, so the runs it can serve at
/// all are these, and a store it refuses would compare two empty lists.
///
/// Every stored report is restamped on the same terms: a build refuses a report
/// stamped ahead of the `onejudge` contract it links and reads that session from
/// the journal instead, so a report the base cannot read would compare this
/// build's reading of a report against the base's reading of none.
fn shared_store(root: &Path) {
    fixture_run::write(root, fixture_run::RUN_ID);
    fixture_run::write_lanes(root, fixture_run::LANES_RUN_ID);
    fixture_run::write_preserved(root, "run-baseline-preserved");
    fixture_run::write_recorded_only(root, "run-baseline-recorded");
    fixture_run::write_stopped_mid_flight(root, "run-baseline-stopped");
    for run in fs::read_dir(root).expect("the runs root") {
        let run = run.expect("a run directory").path();
        fixture_run::make_launch_record_legacy(&run);
        fixture_run::make_reports_legacy(&run);
    }
}

/// Every path a run is asked for, with the selections the contract requires and
/// the route each one exercises.
///
/// The paths are built from `contract::routes` rather than spelled again here.
/// Spelled again, this list and the route table would be two declarations of one
/// set, and a renamed route would leave *both* servers asked for the old path —
/// two 404s, compared, agreeing, and saying nothing about what was dropped. The
/// route beside each path is what
/// [`the_comparison_asks_for_every_route_the_contract_defines`] reads back.
fn asked(run: &str) -> Vec<(&'static str, String)> {
    let for_run = |route: &str| route.replace("{run}", run);
    let detail = for_run(routes::RUN);
    let timeline = for_run(routes::RUN_TIMELINE);
    vec![
        (routes::HEALTHZ, routes::HEALTHZ.to_owned()),
        (
            routes::RUNS,
            format!("{}?include_settled=true", routes::RUNS),
        ),
        (routes::RUN, detail.clone()),
        (routes::RUN, format!("{detail}?include_conversations=true")),
        (routes::RUN_TIMELINE, format!("{timeline}?scope=run")),
        (
            routes::RUN_TIMELINE,
            format!("{timeline}?scope=node&node={}", fixture_run::NODE_ID),
        ),
        (
            routes::RUN_CONVERSATION,
            for_run(routes::RUN_CONVERSATION).replace("{id}", fixture_run::CONVERSATION_ID),
        ),
        (
            routes::RUN_ARTIFACT,
            for_run(routes::RUN_ARTIFACT).replace("{id}", fixture_run::ARTIFACT_ID),
        ),
        // The verb routes, which a base commit from before them does not answer
        // and every base commit after them must go on answering.
        (routes::PROJECTS, routes::PROJECTS.to_owned()),
        (
            routes::PROJECT,
            routes::PROJECT.replace("{project}", fixture_run::PLAN_PROJECT),
        ),
        (
            routes::PROJECT_OUTPUTS,
            routes::PROJECT_OUTPUTS.replace("{project}", fixture_run::PLAN_PROJECT),
        ),
        (routes::UNWATCHED, routes::UNWATCHED.to_owned()),
        (routes::HOST, routes::HOST.to_owned()),
        (routes::RUN_STATUS, for_run(routes::RUN_STATUS)),
        (routes::RUN_RESULTS, for_run(routes::RUN_RESULTS)),
        (routes::GOALS, routes::GOALS.to_owned()),
        (routes::RUN_GOALS, for_run(routes::RUN_GOALS)),
        (routes::RUN_TRANSCRIPT, for_run(routes::RUN_TRANSCRIPT)),
        (routes::RUN_TELEMETRY, for_run(routes::RUN_TELEMETRY)),
        (routes::RUN_AGENTS, for_run(routes::RUN_AGENTS)),
        (
            routes::RUN_NODE_AGENTS,
            for_run(routes::RUN_NODE_AGENTS).replace("{node}", fixture_run::NODE_ID),
        ),
        (
            routes::PROJECT_AGENTS,
            routes::PROJECT_AGENTS.replace("{project}", fixture_run::PLAN_PROJECT),
        ),
        // The human-item routes, asked so this covers every route a reader
        // opens. Over a runs root they answer the engine's `unavailable`, which
        // the comparison — holding only what a base commit answered `200` —
        // skips, as it skips them against a base commit from before them.
        (routes::HUMAN_ITEMS, routes::HUMAN_ITEMS.to_owned()),
        (
            routes::HUMAN_ITEM,
            routes::HUMAN_ITEM.replace("{id}", "task-build"),
        ),
    ]
}

/// Every route the contract defines is one this comparison asks for.
///
/// Deriving the paths closes the renamed route; what it does not close is a route
/// *added* to the contract and not added here, which is a route the comparison
/// stops covering — silently, and in the direction of passing. So the list is
/// read back against `routes::ALL`, which is what makes it a reading of that
/// source rather than a second copy of it.
#[test]
fn the_comparison_asks_for_every_route_the_contract_defines() {
    let exercised: BTreeSet<&str> = asked(fixture_run::RUN_ID)
        .into_iter()
        .map(|(route, _)| route)
        .collect();
    for route in routes::TABLE {
        // The event stream stays open rather than answering once, and opens
        // with the run list this already asks for. Server journeys cover it.
        // A write route answers what the engine did, and retiring a
        // subscription answers a bodiless 204; asking two servers to do either
        // would perform the operation twice and compare no field.
        //
        // A history page is new with this schema, so a base commit answers it
        // 404 and there is no field of its to hold; the node stream is new with
        // this change and is lines rather than one document, held by its golden. `live::` journeys hold its
        // rows to the complete timeline's, on both sides of the rest arriving.
        //
        // The budget routes are new with schema 34, so a base commit has no field
        // of theirs to hold either; `budgets::` journeys pin what they serve.
        if [
            routes::RUN_BUDGETS,
            routes::RUN_NODE_BUDGETS,
            routes::COMMIT_NODES,
            // And llmlint's with schema 35, which `llmlint::` journeys pin.
            routes::RUN_LLMLINT,
            // And a file change's with schema 38, which `file_changes::` journeys pin.
            routes::RUN_FILE_CHANGE,
        ]
        .contains(&route.path)
        {
            continue;
        }
        if route.path == routes::EVENTS
            || route.path == routes::RUN_TIMELINE_EVENTS
            || route.path == routes::RUN_TIMELINE_NODE_STREAM
            || route.method != routes::Method::Get
        {
            continue;
        }
        let route = route.path;
        assert!(
            exercised.contains(route),
            "`{route}` is a route the contract defines and this comparison never asks \
             for, so nothing holds this build to what the base commit served on it"
        );
    }
}

/// Every field one response carries, as a path from its root.
///
/// An array index is written `[]` rather than as its position, so a field only
/// one element of a list carries is still a field the response served — which is
/// what a comparison of *fields* has to mean when the two sides may hold
/// different numbers of turns or spans.
///
/// `observed_at` is dropped: it is when the response was read, so the two sides
/// carry different values for it by construction and neither is a fact about the
/// run.
fn fields(body: &Value) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    walk(body, String::new(), &mut found);
    found.remove("observed_at");
    found
}

fn walk(value: &Value, at: String, found: &mut BTreeSet<String>) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                let path = if at.is_empty() {
                    key.clone()
                } else {
                    format!("{at}.{key}")
                };
                found.insert(path.clone());
                walk(child, path, found);
            }
        }
        Value::Array(items) => {
            for item in items {
                walk(item, format!("{at}[]"), found);
            }
        }
        _ => {}
    }
}

/// Whether `field` is a key inside a timeline event's `fields`, on a span's
/// events or on a history page's rows.
fn is_event_field(field: &str) -> bool {
    field.contains("events[].fields.") || field.contains("rows[].fields.")
}

/// The `onepipeline` this clone provisioned, as an older server may need it.
///
/// This build runs no `onepipeline` process; a base commit from before that may
/// still ask one for a run's clock, and it reads the path under the variable the
/// justfile still exports. Read from the environment because that is how
/// `_ensure-sibling` hands it over, and held to the path that recipe writes for
/// the reason `baseline_binary` holds its own: what this names is a *program
/// these journeys start*, and one that is anything but the provisioned sibling
/// makes the comparison about a server asking a different CLI for a run's clock.
/// Empty when nothing named one, which is what a tier that provisioned nothing
/// looks like and is passed through as such.
fn provisioned_sibling() -> String {
    let Some(named) = std::env::var_os(sibling::BINARY_ENV) else {
        return String::new();
    };
    let provisioned = repository()
        .join(".tools/bin")
        .join(format!("onepipeline{}", std::env::consts::EXE_SUFFIX));
    assert_eq!(
        PathBuf::from(&named),
        provisioned,
        "{} names a path this clone does not provision to; run the \
         `onepipeline-ui:ensure-sibling` target, which exports the one it writes",
        sibling::BINARY_ENV
    );
    named.to_string_lossy().into_owned()
}

#[test]
fn every_field_the_base_commit_served_is_served_by_this_build() {
    let base = base_commit();
    let baseline = baseline_binary(&base);

    let serving = Serving::start(shared_store);
    // The older server may ask the provisioned `onepipeline` for a run's clock
    // where this one folds it in-process; both read the engine's own document,
    // so a difference in what they serve is this crate's rather than the
    // sibling's.
    let sibling = provisioned_sibling();
    let older = ForeignServing::start(
        &baseline,
        &serving.runs_root(),
        &[(sibling::BINARY_ENV, sibling.as_str())],
    );

    let mut compared = 0;
    for run in [
        fixture_run::RUN_ID,
        fixture_run::LANES_RUN_ID,
        "run-baseline-preserved",
        "run-baseline-recorded",
        "run-baseline-stopped",
    ] {
        for (_, path) in asked(run) {
            let before = http::get(older.address, &path);
            let after = http::get(serving.address, &path);
            if before.status != 200 {
                // A route the base commit did not answer for this run says
                // nothing about what this build must serve; the ones it did are
                // the whole of the baseline.
                continue;
            }
            assert_eq!(
                after.status, 200,
                "{path}: the base commit answered it and this build does not: {}",
                after.body
            );
            let (before, after) = (before.json(), after.json());
            // Schema 16 keys an event's `fields` by wire key rather than label, so
            // a labelled key the base served is not served under that name now;
            // that every value it held still is, on the same event, is what
            // `every_span_and_event_the_base_commits_timeline_served_is_served_unchanged`
            // holds.
            let rekeyed = before["timeline_schema_version"]
                .as_u64()
                .is_some_and(|schema| schema < WIRE_KEYED_FIELDS)
                && after["timeline_schema_version"]
                    .as_u64()
                    .is_some_and(|schema| schema >= WIRE_KEYED_FIELDS);
            let dropped: Vec<String> = fields(&before)
                .difference(&fields(&after))
                .filter(|field| !(rekeyed && is_event_field(field)))
                .cloned()
                .collect();
            assert!(
                dropped.is_empty(),
                "{path} served {dropped:?} at {base} and does not now"
            );
            compared += 1;
        }
    }
    assert!(
        compared > 20,
        "{compared} responses is fewer than the base commit answers for this store; this \
         journey is comparing almost nothing"
    );

    // And the stream, which opens on a snapshot of every run rather than on one.
    let mut before = http::stream(older.address, "/api/v2/events", None);
    let mut after = http::stream(serving.address, "/api/v2/events", None);
    assert_eq!(before.status, 200);
    assert_eq!(after.status, 200);
    let dropped: Vec<String> = fields(&before.frames(1).remove(0).json())
        .difference(&fields(&after.frames(1).remove(0).json()))
        .cloned()
        .collect();
    assert!(
        dropped.is_empty(),
        "the event stream's snapshot served {dropped:?} at {base} and does not now"
    );
}

#[test]
fn every_run_the_base_commit_listed_is_listed_now() {
    // The comparison above shares one store whose every launch record has been
    // rewritten into the shape the base commit's engine could read, because a
    // record either side refuses is a run neither serves and two empty lists
    // agree about nothing. So it never asks the other question an operator
    // depends on: that a record written the way the engine writes one *today*
    // still reaches the list, and still opens, on both sides. This does, over the
    // five shapes `write_launch_shapes` holds — the plan path the engine used to
    // name, the project it names now, both across the change, neither, and a key
    // recorded by a build later than this one.
    //
    // What each of those shapes must serve *this* build is
    // `server::every_launch_record_shape_this_reader_must_accept_is_listed`,
    // which is where a claim about one build belongs. This one is only about the
    // pair, and it is the whole of what the pair can be asked here: which shapes
    // the older side reads is a property of the engine that side links, so a
    // journey naming them would be stating one release's answer as a permanent
    // fact and would fail on the branch after the one that moved it.
    let base = base_commit();
    let baseline = baseline_binary(&base);

    let mut shapes = Vec::new();
    let serving = Serving::start(|root| {
        shapes = fixture_run::write_launch_shapes(root);
    });
    let older = ForeignServing::start(&baseline, &serving.runs_root(), &[]);

    let listed = |address| -> BTreeSet<String> {
        http::get(address, "/api/v2/runs?include_settled=true").json()["runs"]
            .as_array()
            .expect("the rows")
            .iter()
            .filter_map(|row| row["run_id"].as_str().map(str::to_owned))
            .collect()
    };
    let before = listed(older.address);
    let after = listed(serving.address);

    assert!(
        !before.is_empty(),
        "the base commit lists none of the {} shapes written here, so this journey is \
         holding this build to nothing",
        shapes.len()
    );
    let dropped: Vec<&String> = before.difference(&after).collect();
    assert!(
        dropped.is_empty(),
        "{dropped:?} were listed at {base} and are not now: {after:?}"
    );

    // And they are not merely rows: each one the base commit opened opens now,
    // which is what an operator does with the run they came looking for.
    for run in &before {
        let path = format!("/api/v2/runs/{run}");
        if http::get(older.address, &path).status != 200 {
            continue;
        }
        let response = http::get(serving.address, &path);
        assert_eq!(
            response.status, 200,
            "{run} opened at {base} and does not now: {}",
            response.body
        );
    }
}

/// `timeline` with every event field a schema newer than `base_schema` added
/// removed, which is what the base commit's schema served of it. Once a bump
/// *is* the base nothing is stripped and the comparison is plain equality.
fn as_served_at(mut timeline: Value, base_schema: u64) -> Value {
    let added: Vec<&str> = TIMELINE_EVENT_ADDITIONS
        .iter()
        .filter(|(schema, _)| *schema > base_schema)
        .map(|(_, field)| *field)
        .collect();
    for span in timeline["spans"].as_array_mut().into_iter().flatten() {
        // Schema 13 adds ownership to spans as well as events.
        if base_schema < 13 {
            span.as_object_mut().expect("span").remove("dispatch_group");
        }
        // Schema 18 names the item a conversation span opens on, as it does an
        // event's.
        if base_schema < 18 {
            span.as_object_mut()
                .expect("span")
                .remove("conversation_item");
        }
        for event in span["events"].as_array_mut().into_iter().flatten() {
            // Schema 18 gives a supervisor's turn start and close — the other
            // party's, `role: user` — the conversation `reference` an agent's
            // carried already.
            if base_schema < 18
                && ["turn-started", "turn-completed"]
                    .contains(&event["kind"].as_str().unwrap_or(""))
                && event["fields"]["role"] == "user"
            {
                event.as_object_mut().expect("event").remove("reference");
            }
            // Schema 14 gives a `turn-activity` the `reference` the other turn
            // records already carried, so the field is new on that kind alone.
            if base_schema < 14 && event["kind"] == "turn-activity" {
                event.as_object_mut().expect("event").remove("reference");
            }
            for (schema, kind, field) in TIMELINE_KIND_ADDITIONS {
                if base_schema < *schema && event["kind"] == *kind {
                    event.as_object_mut().expect("event").remove(*field);
                }
            }
            for field in &added {
                // A dotted field was added inside an object the event already
                // carried, and only the leaf is newer than the base.
                let (parents, leaf) = field.rsplit_once('.').unwrap_or(("", field));
                let holder = parents
                    .split('.')
                    .filter(|key| !key.is_empty())
                    .try_fold(&mut *event, |held, key| held.get_mut(key));
                if let Some(holder) = holder.and_then(Value::as_object_mut) {
                    holder.remove(leaf);
                }
            }
        }
    }
    timeline
}

/// The current contract's ordering and group ownership, before compatibility
/// projection removes fields or reorders the older schema's event arrays.
fn assert_record_order(timeline: &Value) {
    let mut groups: Vec<&Value> = Vec::new();
    for span in timeline["spans"].as_array().expect("spans") {
        let events = span["events"].as_array().expect("events");
        for pair in events.windows(2) {
            let key = |event: &Value| {
                (
                    event["at"].as_str().expect("timestamp").to_owned(),
                    event["journal_order"].as_u64().expect("journal order"),
                )
            };
            assert!(
                key(&pair[0]) <= key(&pair[1]),
                "records out of order: {pair:?}"
            );
        }
        for event in events {
            if let Some(group) = event.get("dispatch_group") {
                if let Some(owner) = span.get("dispatch_group") {
                    assert_eq!(group, owner, "record in another session's group: {event}");
                }
                if let Some(previous) = groups.iter().find(|held| held["id"] == group["id"]) {
                    assert_eq!(*previous, group, "inconsistent group ownership");
                } else {
                    groups.push(group);
                }
            }
        }
    }
    groups.sort_by_key(|group| group["order"].as_u64().expect("group order"));
    for pair in groups.windows(2) {
        assert!(
            pair[0]["started_at"].as_str() <= pair[1]["started_at"].as_str(),
            "groups out of opening order: {pair:?}"
        );
    }
}

/// Validate the envelope independently of the timeline's additive schema.
fn telemetry_schemas_are_compatible(before: &Value, after: &Value) -> Result<(), String> {
    let version = |body: &Value, side: &str| {
        body["telemetry_schema_version"]
            .as_u64()
            .filter(|value| *value > 0 && u32::try_from(*value).is_ok())
            .ok_or_else(|| format!("{side} declares an invalid telemetry schema: {body}"))
    };
    let base = version(before, "base commit")?;
    let current = version(after, "this build")?;
    if current < base {
        return Err(format!(
            "this build serves telemetry schema {current}, older than the base commit's {base}"
        ));
    }
    Ok(())
}

#[test]
fn invalid_or_regressed_telemetry_schemas_fail_the_timeline_comparison() {
    let serving = Serving::start(compared_store);
    let path = timeline_paths(fixture_run::RUN_ID, &[])[0].clone();
    let response = http::get(serving.address, &path);
    assert_eq!(response.status, 200);
    let mut before = response.json();
    let mut after = before.clone();
    before["telemetry_schema_version"] = 21.into();
    after["telemetry_schema_version"] = 24.into();
    assert_eq!(telemetry_schemas_are_compatible(&before, &after), Ok(()));
    assert!(telemetry_schemas_are_compatible(&after, &before).is_err());
    let mut missing = after.clone();
    missing
        .as_object_mut()
        .expect("a timeline")
        .remove("telemetry_schema_version");
    assert!(telemetry_schemas_are_compatible(&before, &missing).is_err());
    assert!(telemetry_schemas_are_compatible(&missing, &after).is_err());
    for invalid in [
        Value::Null,
        serde_json::json!("22"),
        serde_json::json!(-1),
        serde_json::json!(0),
        serde_json::json!(22.5),
        serde_json::json!(u64::from(u32::MAX) + 1),
    ] {
        let mut broken = after.clone();
        broken["telemetry_schema_version"] = invalid.clone();
        assert!(
            telemetry_schemas_are_compatible(&before, &broken).is_err(),
            "current schema {invalid}"
        );
        assert!(
            telemetry_schemas_are_compatible(&broken, &after).is_err(),
            "base schema {invalid}"
        );
    }
}

/// One timeline as two servers answered it, with what is a property of the
/// response rather than of the run — when it was read, and the schema it
/// declares — set aside.
fn timelines(older: SocketAddr, newer: SocketAddr, path: &str) -> (Value, Value, u64) {
    let before = http::get(older, path);
    let after = http::get(newer, path);
    assert_eq!(
        before.status, 200,
        "{path} at the base commit: {}",
        before.body
    );
    assert_eq!(after.status, 200, "{path} now: {}", after.body);
    timelines_of(before.json(), after.json(), newer, path)
}

/// [`timelines`], over two bodies already read; `newer` is asked again for the
/// run's own timeline where a node's needs it.
fn timelines_of(
    mut before: Value,
    mut after: Value,
    newer: SocketAddr,
    path: &str,
) -> (Value, Value, u64) {
    telemetry_schemas_are_compatible(&before, &after)
        .unwrap_or_else(|error| panic!("{path}: {error}"));
    let base_schema = before["timeline_schema_version"]
        .as_u64()
        .unwrap_or_else(|| panic!("{path} at the base commit declares no schema: {before}"));
    let schema = after["timeline_schema_version"].as_u64().expect("a schema");
    assert!(
        schema >= base_schema,
        "{path} serves timeline schema {schema}, older than the base commit's {base_schema}"
    );
    assert!(
        schema == base_schema
            || TIMELINE_EVENT_ADDITIONS
                .iter()
                .any(|(added, _)| *added == schema)
            || TIMELINE_KIND_ADDITIONS
                .iter()
                .any(|(added, _, _)| *added == schema)
            || TIMELINE_DOCUMENT_ADDITIONS
                .iter()
                .any(|(added, _)| *added == schema),
        "{path} serves timeline schema {schema} and `TIMELINE_EVENT_ADDITIONS` says \
         nothing about what it added"
    );
    if schema >= 13 {
        assert_record_order(&after);
    }
    // The execution boundary is also a schema 13 correction. Derive it from
    // the records served, then exempt only the run and spans that were open.
    if base_schema < 13 && schema >= 13 {
        let run_timeline = if path.contains("scope=node") {
            let run_path = format!(
                "{}?scope=run",
                path.split('?').next().expect("timeline path")
            );
            http::get(newer, &run_path).json()
        } else {
            after.clone()
        };
        let spans = run_timeline["spans"].as_array().expect("spans");
        if let Some(run) = spans.iter().find(|span| span["kind"] == "run") {
            let nodes: Vec<&Value> = spans.iter().filter(|span| span["kind"] == "node").collect();
            let settlement = (!nodes.is_empty()
                && nodes
                    .iter()
                    .all(|node| node["status"].is_string() && node["ended_at"].is_string()))
            .then(|| {
                nodes
                    .iter()
                    .filter_map(|node| node["ended_at"].as_str())
                    .max()
            })
            .flatten();
            let terminal = spans
                .iter()
                .flat_map(|span| span["events"].as_array().expect("events"))
                .filter(|event| {
                    ["run-stopped", "host-shutdown", "driver-exited"]
                        .contains(&event["kind"].as_str().unwrap_or_default())
                })
                .filter_map(|event| event["at"].as_str())
                .max();
            let expected = settlement.or(terminal);
            assert_eq!(
                run["ended_at"].as_str(),
                expected,
                "execution ends at settlement or termination"
            );
            if let Some(end) = expected.map(str::to_owned) {
                for old in before["spans"].as_array_mut().expect("spans") {
                    if let Some(new) = after["spans"]
                        .as_array_mut()
                        .expect("spans")
                        .iter_mut()
                        .find(|new| new["id"] == old["id"])
                    {
                        if old["kind"] == "run"
                            || (old["ended_at"].is_null() && new["ended_at"] == end)
                        {
                            if old["status"] == "running" {
                                assert_eq!(new["status"], "stopped", "closed dispatch status");
                                old.as_object_mut().expect("span").remove("status");
                                new.as_object_mut().expect("span").remove("status");
                            }
                            old.as_object_mut().expect("span").remove("ended_at");
                            new.as_object_mut().expect("span").remove("ended_at");
                        }
                    }
                }
            }
        }
    }
    // Schema 13 corrects session bounds to their own records. Compare all
    // remaining fields, and retain exact bound comparisons once 13 is the base.
    if base_schema < 13 && schema >= 13 {
        for body in [&mut before, &mut after] {
            for span in body["spans"].as_array_mut().expect("spans") {
                // Compare the same records across the ordering correction,
                // preserving ties. The current order is asserted above.
                span["events"]
                    .as_array_mut()
                    .expect("events")
                    .sort_by_key(|event| event["at"].as_str().expect("timestamp").to_owned());
                if (span["kind"] == "dispatch" && span["reference"]["kind"] == "conversation")
                    || (span["kind"] == "rollup" && span["label"] == "dispatch")
                {
                    let span = span.as_object_mut().expect("span");
                    span.remove("started_at");
                    span.remove("ended_at");
                }
            }
        }
    }
    // Schema 16 keys `fields` by the record's wire key and serves every one of
    // them where the base served a selection under English labels. Every value
    // the base served is still served on the same event; the keys are compared
    // no further.
    if base_schema < WIRE_KEYED_FIELDS && schema >= WIRE_KEYED_FIELDS {
        rekeyed_fields_still_carry_the_base(&mut before, &mut after, path);
    }
    // Schema 19 reads the judge that supervised a session as a run-scope
    // category of its own beside the member's: a judge category the base commit
    // did not serve is the one span the bump adds. One the base did serve — a
    // member that runs as the judge transport — is compared as ever.
    if base_schema < 19 && schema >= 19 {
        let served: Vec<Value> = before["spans"]
            .as_array()
            .map(|spans| spans.iter().map(|span| span["id"].clone()).collect())
            .unwrap_or_default();
        if let Some(spans) = after["spans"].as_array_mut() {
            spans.retain(|span| {
                !(span["kind"] == "rollup"
                    && span["transport_role"] == "judge"
                    && !served.contains(&span["id"]))
            });
        }
    }
    for body in [&mut before, &mut after] {
        let body = body.as_object_mut().expect("a timeline");
        body.remove("observed_at");
        body.remove("timeline_schema_version");
        // The envelope's telemetry schema is validated above independently:
        // live-activity additions can advance it without changing the timeline.
        body.remove("telemetry_schema_version");
    }
    (before, as_served_at(after, base_schema), base_schema)
}

/// Hold every value a base event served under a labelled `fields` key to being
/// served among the same event's wire-keyed `fields` now, then set both aside.
fn rekeyed_fields_still_carry_the_base(before: &mut Value, after: &mut Value, path: &str) {
    let served_now: std::collections::HashMap<String, Value> = after["spans"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|span| span["events"].as_array().into_iter().flatten())
        .filter_map(|event| Some((event["id"].as_str()?.to_owned(), event["fields"].clone())))
        .collect();
    for event in before["spans"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|span| span["events"].as_array().into_iter().flatten())
    {
        let Some(labelled) = event["fields"].as_object() else {
            continue;
        };
        let id = event["id"].as_str().unwrap_or_default();
        let now = served_now
            .get(id)
            .and_then(Value::as_object)
            .unwrap_or_else(|| {
                panic!("{path}: event {id} lost the fields the base served: {event}")
            });
        for (label, value) in labelled {
            assert!(
                now.values().any(|served| served == value),
                "{path}: event {id} no longer serves the base's {label} = {value}: {now:?}"
            );
        }
    }
    for body in [before, after] {
        for span in body["spans"].as_array_mut().into_iter().flatten() {
            for event in span["events"].as_array_mut().into_iter().flatten() {
                if let Some(event) = event.as_object_mut() {
                    event.remove("fields");
                }
            }
        }
    }
}

/// What `path` serves now that the base commit's schema served differently, as
/// the failure to report — or nothing, when every span and event is the same.
fn served_differently(older: SocketAddr, newer: SocketAddr, path: &str) -> Option<String> {
    let (before, after, base_schema) = timelines(older, newer, path);
    (after != before).then(|| {
        format!(
            "{path}: this build serves a span or event the base commit's schema \
             {base_schema} served differently\n  base: {before}\n  this: {after}"
        )
    })
}

/// [`served_differently`], between two servers of this build over two stores
/// written alike: each store's own location, which a record names where it
/// keeps a file under it — a report's path — is set aside on both sides, so
/// what is compared is what the two stores recorded.
fn served_differently_between(older: &Serving, newer: &Serving, path: &str) -> Option<String> {
    let read = |serving: &Serving| -> Value {
        let answer = http::get(serving.address, path);
        assert_eq!(answer.status, 200, "{path}: {}", answer.body);
        let root = serving.runs_root();
        let workspace = root.parent().expect("a store's workspace");
        let text = answer
            .body
            .replace(&workspace.display().to_string(), "{workspace}");
        serde_json::from_str(&text).expect("a timeline")
    };
    let (before, after, base_schema) = timelines_of(read(older), read(newer), newer.address, path);
    (after != before).then(|| {
        format!(
            "{path}: this build serves a span or event the base commit's schema \
             {base_schema} served differently\n  base: {before}\n  this: {after}"
        )
    })
}

/// Every fixture run whose timeline is compared, with the nodes it is also
/// asked for one at a time.
const COMPARED_RUNS: &[(&str, &[&str])] = &[
    (fixture_run::RUN_ID, &[fixture_run::NODE_ID]),
    (fixture_run::LANES_RUN_ID, &[fixture_run::NODE_ID]),
    ("run-baseline-preserved", &[fixture_run::NODE_ID]),
    ("run-baseline-recorded", &[fixture_run::NODE_ID]),
    ("run-baseline-stopped", &[fixture_run::NODE_ID]),
    (
        fixture_run::REVIEW_DRAFT_RUN_ID,
        &[fixture_run::KEPT_NODE_ID, fixture_run::LIFTED_NODE_ID],
    ),
];

/// Every timeline path asked of `run`: the whole run, then each of `nodes`.
fn timeline_paths(run: &str, nodes: &[&str]) -> Vec<String> {
    let timeline = routes::RUN_TIMELINE.replace("{run}", run);
    std::iter::once(format!("{timeline}?scope=run"))
        .chain(
            nodes
                .iter()
                .map(|node| format!("{timeline}?scope=node&node={node}")),
        )
        .collect()
}

/// The shared store with the review-draft run beside it, every launch record in
/// the shape the base commit's engine could read.
fn compared_store(root: &Path) {
    shared_store(root);
    let review = fixture_run::write_review_draft(root, fixture_run::REVIEW_DRAFT_RUN_ID);
    fixture_run::make_launch_record_legacy(&review);
    fixture_run::make_reports_legacy(&review);
}

/// Every span and event of every compared run, the review-draft run's included,
/// is what the base commit served, once the fields a newer schema added to an
/// event are set aside.
///
/// What a schema bump changed beyond an event's fields — schema 11 served a
/// skipped check's verification record `ok: false` and closed an open
/// publication where the run's watch of it ended — is a movement of one change,
/// and is held where it is a property of this build rather than of the pair:
/// `server::a_green_change_kept_a_draft_for_review_is_served_done_with_its_change_request`
/// and `server::a_draft_lifted_before_its_checks_ran_is_served_with_what_it_waited_for`.
/// Asserted here, it held only on the change that made it and failed on every
/// change after, whose base already served it.
#[test]
fn every_span_and_event_the_base_commits_timeline_served_is_served_unchanged() {
    let base = base_commit();
    let baseline = baseline_binary(&base);

    let serving = Serving::start(compared_store);
    let sibling = provisioned_sibling();
    let older = ForeignServing::start(
        &baseline,
        &serving.runs_root(),
        &[(sibling::BINARY_ENV, sibling.as_str())],
    );

    // These sessions first speak after their node dispatch. Assert the new
    // bounds positively, rather than merely exempting them from old-schema equality.
    for (node, session, start, end) in [
        (
            fixture_run::NODE_ID,
            fixture_run::CONVERSATION_ID,
            "2026-08-07T12:00:03.000Z",
            "2026-08-07T12:00:05.500Z",
        ),
        (
            "review",
            fixture_run::REVIEW_CONVERSATION_ID,
            "2026-08-07T12:00:22.000Z",
            "2026-08-07T12:00:26.000Z",
        ),
    ] {
        for scope in ["run", "node"] {
            let path = format!(
                "/api/v2/runs/{}/timeline?scope={scope}{}",
                fixture_run::RUN_ID,
                if scope == "node" {
                    format!("&node={node}")
                } else {
                    String::new()
                }
            );
            let body = http::get(serving.address, &path).json();
            let spans = body["spans"].as_array().expect("spans");
            let span = spans
                .iter()
                .find(|span| {
                    if scope == "node" {
                        span["id"] == format!("dispatch.{session}")
                    } else {
                        span["node_id"] == node
                            && span["kind"] == "rollup"
                            && span["label"] == "dispatch"
                    }
                })
                .expect("the session lane");
            assert_eq!(span["started_at"], start, "{path}: first own record");
            assert_eq!(span["ended_at"], end, "{path}: last own record");
        }
    }

    for (run, nodes) in COMPARED_RUNS {
        for path in timeline_paths(run, nodes) {
            if let Some(difference) = served_differently(older.address, serving.address, &path) {
                panic!("{difference}");
            }
        }
    }

    // The comparison holds the review kinds only if the base commit served them:
    // every kind whose events carry `review` — the payload's own table of them.
    let timeline = routes::RUN_TIMELINE.replace("{run}", fixture_run::REVIEW_DRAFT_RUN_ID);
    let before = http::get(older.address, &format!("{timeline}?scope=run")).json();
    for kind in payload::vcs::REVIEW_RECORDS.map(|record| record.kind) {
        assert!(
            before["spans"]
                .as_array()
                .expect("spans")
                .iter()
                .flat_map(|span| span["events"].as_array().into_iter().flatten())
                .any(|event| event["kind"] == kind),
            "the base commit served no `{kind}` event of the review run, so this \
             comparison holds none: {before}"
        );
    }
}

/// The comparison above, made between two servers of this build — one reading
/// the store as written and one reading it with a record changed — refuses every
/// span or event served differently, and passes the store served as it was.
///
/// Both sides declare one schema, which is what every base from schema 11 on
/// serves the review-draft run as: so this is the comparison's verdict on a pair
/// whose base already serves what this build does, without the base commit's
/// binary.
#[test]
fn a_span_or_event_served_differently_from_the_base_fails_the_comparison() {
    let unchanged = Serving::start(compared_store);
    // A second server of this build over the very same store: a record may name
    // a file the store keeps beside it by its absolute path, which a second store
    // written alike would name elsewhere.
    let same = ForeignServing::start(
        &crate::answered::server_binary(),
        &unchanged.runs_root(),
        &[],
    );
    for (run, nodes) in COMPARED_RUNS {
        for path in timeline_paths(run, nodes) {
            assert_eq!(
                served_differently(unchanged.address, same.address, &path),
                None,
                "the same store served twice"
            );
        }
    }

    // One event of the review-draft run: its settled checks' verdict.
    let rewritten = |from: &str, to: &str| {
        let (from, to) = (from.to_owned(), to.to_owned());
        Serving::start(move |root| {
            compared_store(root);
            let journal = root
                .join(fixture_run::REVIEW_DRAFT_RUN_ID)
                .join("events.jsonl");
            let text = fs::read_to_string(&journal).expect("the journal");
            assert!(text.contains(&from), "{from} in the review-draft journal");
            fs::write(&journal, text.replace(&from, &to)).expect("the rewritten journal");
        })
    };
    let review_run = timeline_paths(fixture_run::REVIEW_DRAFT_RUN_ID, &[])[0].clone();
    let verdict = rewritten("passed-with-skipped", "passed");
    let refused = served_differently_between(&unchanged, &verdict, &review_run)
        .expect("a review event served with another verdict is refused");
    assert!(refused.contains("passed-with-skipped"), "{refused}");
    // One span of it: the kept draft's publication, ending where the run's watch
    // of it ended, which moves with the record that watch ended on.
    let watch = rewritten("2026-08-07T12:00:11.000Z", "2026-08-07T12:00:11.250Z");
    let refused = served_differently_between(&unchanged, &watch, &review_run)
        .expect("a publication served ending elsewhere is refused");
    assert!(refused.contains("2026-08-07T12:00:11.250Z"), "{refused}");

    // Every other run with a journal, by the last record it holds.
    let truncated = Serving::start(|root| {
        compared_store(root);
        for (run, _) in COMPARED_RUNS {
            let journal = root.join(run).join("events.jsonl");
            let text = fs::read_to_string(&journal).unwrap_or_default();
            let mut lines: Vec<&str> = text.lines().collect();
            if lines.pop().is_some() {
                fs::write(&journal, lines.join("\n") + "\n").expect("the shortened journal");
            }
        }
    });
    let mut refused_runs = Vec::new();
    for (run, nodes) in COMPARED_RUNS {
        let refused = timeline_paths(run, nodes)
            .iter()
            .any(|path| served_differently_between(&unchanged, &truncated, path).is_some());
        if refused {
            refused_runs.push(*run);
        }
    }
    assert_eq!(
        refused_runs,
        COMPARED_RUNS
            .iter()
            .map(|(run, _)| *run)
            .filter(|run| *run != "run-baseline-recorded")
            .collect::<Vec<_>>(),
        "every run whose journal lost a record is refused; the one with no \
         journal has none to lose"
    );
}
