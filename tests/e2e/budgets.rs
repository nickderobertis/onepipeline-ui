//! The budget routes: what each node's change did to its repository's budgets,
//! served by the real binary.
//!
//! The runs are journals as the engine and `onevcs` write them, the histories
//! and results are onebudgetspec's own files from its own generator, and the
//! server asks for them through onebudgetspec's own provider protocol, answered
//! by a program over a directory rather than by GitHub. So a journey can publish
//! a result late, or the host can stop answering, exactly as they do.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::time::Duration;

use onebudgetspec_core::history::cache::{HostCache, Program};
use onebudgetspec_core::history::provider::ProgramProvider;
use onebudgetspec_core::history::{self, Store, Unit};
use serde_json::{json, Value};

use crate::budget_corpus::Spec;
use crate::budget_host::{
    asked, cache_program, check, edit, elsewhere, head, land, provider, reopen, settle, write_run,
    Host, Node,
};
use crate::http;
use crate::serving::Serving;

const RUN: &str = "budget-run";
const REPOSITORY: &str = "github.com/acme/app";
/// The base commit the followed change lands as.
const LANDS: usize = 25;
/// How long a look keeps answering from what it held, shortened from a minute so
/// that the minute can pass here on the server's own clock.
const QUIET: (&str, &str) = ("ONEBUDGETSPEC_UI_QUIET_SECONDS", "1");
const PAST_QUIET: Duration = Duration::from_millis(1_100);
/// How long an answer read through a cache program may take.
const PROGRAM_PATIENCE: Duration = Duration::from_secs(60);

/// A repository of 40 commits whose change, landing as [`LANDS`], did one of
/// everything a change can do.
fn story() -> Spec {
    let later = LANDS + 6;
    serde_json::from_value(json!({
        "repository": "acme/app",
        "commits": 40,
        "budgets": [
            { "id": "still-worse", "mean": 190.0, "noise": 5.0, "unit": "ms", "samples": 5, "link": true,
              "events": [{ "shift": { "at": LANDS, "by": 9.0 } }] },
            { "id": "fixed-later", "mean": 100.0, "noise": 2.0,
              "events": [{ "shift": { "at": LANDS, "by": 9.0 } }, { "fix": { "at": later } }] },
            { "id": "partly-fixed", "mean": 100.0, "noise": 2.0,
              "events": [{ "shift": { "at": LANDS, "by": 20.0 } }, { "shift": { "at": later, "by": -8.0 } }] },
            { "id": "accepted-later", "mean": 100.0, "noise": 2.0, "limit": 110.0,
              "events": [{ "shift": { "at": LANDS, "by": 9.0 } }, { "limit": { "at": later, "to": 150.0 } }] },
            { "id": "accepted-itself", "mean": 100.0, "noise": 2.0, "limit": 110.0,
              "events": [{ "shift": { "at": LANDS, "by": 9.0 } }, { "limit": { "at": LANDS, "to": 150.0 } }] },
            { "id": "remeasured-later", "mean": 100.0, "noise": 2.0,
              "events": [{ "shift": { "at": LANDS, "by": 9.0 } },
                         { "unit": { "at": later, "unit": "ms", "factor": 1000.0 } }] },
            { "id": "remeasured-early", "mean": 100.0, "noise": 2.0,
              "events": [{ "unit": { "at": LANDS + 1, "unit": "ms", "factor": 1000.0 } }] },
            { "id": "removed-later", "mean": 100.0, "noise": 2.0,
              "events": [{ "shift": { "at": LANDS, "by": 9.0 } }, { "remove": { "at": later } }] },
            { "id": "unconfirmed", "mean": 100.0, "noise": 2.0 },
            { "id": "frames", "mean": 58.0, "noise": 0.5, "unit": "fps", "higher_is_better": true,
              "events": [{ "shift": { "at": LANDS, "by": -10.0 } }] },
            { "id": "better", "mean": 100.0, "noise": 2.0,
              "events": [{ "shift": { "at": LANDS, "by": -9.0 } }] },
            { "id": "weather", "mean": 100.0, "noise": 2.0, "commit_related": false,
              "events": [{ "shift": { "at": LANDS, "by": 9.0 } }] },
            { "id": "steady", "mean": 100.0, "noise": 2.0, "count": 12, "file": "apps/web/budgets.yaml" },
        ],
        "changes": [
            { "ref": "work/lands", "head": head('a'), "at": LANDS,
              "values": { "unconfirmed": 125.0, "remeasured-early": 125.0 } },
        ],
    }))
    .expect("the story")
}

fn serve(host: Host, environment: &[(&str, &str)]) -> Serving {
    Serving::start_in(host.workspace, environment)
}

fn budgets_of(server: &Serving, run: &str) -> Value {
    let response = http::get(server.address, &format!("/api/v2/runs/{run}/budgets"));
    assert_eq!(response.status, 200, "{}", response.body);
    let mut budgets = response.json();
    // When it was served, which two answers alike differ in.
    budgets["observed_at"].take();
    budgets
}

fn node_page(server: &Serving, node: &str, query: &str) -> Value {
    let path = format!("/api/v2/runs/{RUN}/nodes/{node}/budgets{query}");
    let response = http::get(server.address, &path);
    assert_eq!(response.status, 200, "{}", response.body);
    response.json()
}

/// Each node's state, by node.
fn states(budgets: &Value) -> BTreeMap<String, String> {
    budgets["nodes"]
        .as_array()
        .expect("nodes")
        .iter()
        .map(|node| {
            let said = |key: &str| node[key].as_str().expect(key).to_owned();
            (said("node"), said("state"))
        })
        .collect()
}

fn node<'a>(budgets: &'a Value, id: &str) -> &'a Value {
    budgets["nodes"]
        .as_array()
        .expect("nodes")
        .iter()
        .find(|node| node["node"] == id)
        .unwrap_or_else(|| panic!("no node {id} in {budgets}"))
}

/// The rows of `change`, by id.
fn rows(page: &Value) -> BTreeMap<String, Value> {
    page["change"]["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| (row["id"].as_str().expect("an id").to_owned(), row.clone()))
        .collect()
}

fn refresh(server: &Serving) -> Value {
    let response = http::post(server.address, "/api/v2/budgets/refresh", "{}");
    assert_eq!(response.status, 200, "{}", response.body);
    response.json()
}

#[test]
fn a_run_says_where_each_nodes_budgets_stand_and_nothing_of_a_node_with_none() {
    let host = Host::new();
    let mut spec = story();
    spec.landed = Some(LANDS);
    // The same change at the head before it, a branch of another node, and a
    // stranger's fork whose branch has the node's own name: none is this node's.
    let wild = |reference: &str, digit: char| {
        json!({ "ref": reference, "head": head(digit), "at": LANDS - 1,
                "values": { "steady-0": 900.0, "steady-1": 900.0 } })
    };
    for other in [
        wild("work/measured", '1'),
        wild("work/another", '2'),
        wild("work/measured", '3'),
    ] {
        spec.changes
            .push(serde_json::from_value(other).expect("a result"));
    }
    spec.changes.push(
        serde_json::from_value(
            json!({ "ref": "work/measured", "head": head('b'), "at": LANDS - 1,
                                       "values": { "steady-3": 160.0, "weather": 190.0 } }),
        )
        .expect("a result"),
    );
    host.publish(&spec);
    let mut measured = Node::new("measured", REPOSITORY, &head('1'));
    measured.heads.push(head('b'));
    let mut working = Node::new("working", REPOSITORY, &head('c'));
    working.settled = false;
    let mut checking = Node::new("checking", REPOSITORY, &head('d'));
    checking.checked = Some(false);
    let mut thinking = Node::new("thinking", REPOSITORY, &head('e'));
    thinking.repository = None;
    host.run(
        RUN,
        &[
            measured,
            working,
            checking,
            Node::new("ended", REPOSITORY, &head('e')),
            Node::new("no-budgets-there", "github.com/acme/docs", &head('f')),
            Node::new("elsewhere", "gitlab.com/acme/app", &head('b')),
            thinking,
        ],
    );
    let server = serve(host, &[]);
    let budgets = budgets_of(&server, RUN);

    let expected = [
        ("checking", "pending"),
        ("ended", "unmeasured"),
        ("measured", "measured"),
        ("working", "pending"),
    ];
    assert_eq!(
        states(&budgets),
        expected
            .map(|(node, state)| (node.to_owned(), state.to_owned()))
            .into()
    );
    let measured = node(&budgets, "measured");
    assert_eq!(measured["unit"], "acme/app");
    assert_eq!(measured["ref"], "work/measured");
    assert_eq!(measured["head"], head('b'));
    assert_eq!(measured["url"], "https://github.com/acme/app/pull/7");
    assert_eq!(measured["totals"]["worse"], 1, "{measured}");
    assert!(node(&budgets, "ended")["reason"]
        .as_str()
        .is_some_and(|reason| reason.contains("no result for")));
    assert_eq!(budgets["totals"], measured["totals"]);
    let moved = budgets["moved"].as_array().expect("moved");
    assert_eq!(moved.len(), 1, "{moved:?}");
    assert_eq!(budgets["moved_total"], 1);
    assert_eq!(moved[0]["id"], "steady-3");
    assert_eq!(moved[0]["node"], "measured");
    assert_eq!(moved[0]["current"], 160.0);
}

#[test]
fn what_a_node_made_worse_is_followed_after_it_lands() {
    let host = Host::new();
    let spec = story();
    let (landed, later, next) = (
        spec.commit(LANDS),
        spec.commit(LANDS + 6),
        spec.commit(LANDS + 1),
    );
    host.publish(&spec);
    host.run(
        RUN,
        &[Node::new("lands", REPOSITORY, &head('a')).landed(landed.clone())],
    );
    let server = serve(host, &[]);
    let page = node_page(&server, "lands", "?limit=100");
    let rows = rows(&page);
    let state = |id: &str| rows[id]["state"].as_str().expect("a state").to_owned();
    let closed_by = |id: &str| rows[id]["regression"]["closed_by"]["commits"][0]["sha"].clone();

    assert_eq!(page["commit"], json!(landed));
    assert_eq!(state("still-worse"), "worse");
    assert_eq!(state("partly-fixed"), "worse");
    assert_eq!(state("frames"), "worse");
    assert_eq!(state("better"), "better");
    assert_eq!(state("fixed-later"), "fixed");
    assert_eq!(closed_by("fixed-later"), json!(later));
    assert_eq!(state("accepted-later"), "accepted");
    assert_eq!(closed_by("accepted-later"), json!(later));
    assert_eq!(state("accepted-itself"), "accepted");
    for accepted in ["accepted-later", "accepted-itself"] {
        let limit = &rows[accepted]["regression"]["limit"];
        assert_eq!(limit, &json!({ "from": 110.0, "to": 150.0 }), "{accepted}");
    }
    for (remeasured, by) in [("remeasured-later", &later), ("remeasured-early", &next)] {
        assert_eq!(state(remeasured), "normal", "{}", rows[remeasured]);
        let row = &rows[remeasured];
        assert_eq!(row["remeasured"]["commits"]["commits"][0]["sha"], json!(by));
        assert!(row["change"]["amount"].as_f64().is_some_and(|by| by > 0.0));
    }
    assert_eq!(state("removed-later"), "normal");
    assert_eq!(
        rows["removed-later"]["removed"]["commits"]["commits"][0]["sha"],
        json!(later)
    );
    assert_eq!(state("unconfirmed"), "normal");
    assert_eq!(rows["unconfirmed"]["unconfirmed"]["value"], 125.0);
    assert!(rows["unconfirmed"]["unconfirmed"]["later"]["mean"]
        .as_f64()
        .is_some_and(|later| (later - 100.0).abs() < 3.0));
    // No commit causes the weather, so it is on no node.
    assert_eq!(state("weather"), "normal");

    // Only what is still worse is counted, on the node and over the run.
    let budgets = budgets_of(&server, RUN);
    assert_eq!(budgets["totals"]["worse"], 3, "{}", budgets["totals"]);
    assert_eq!(node(&budgets, "lands")["totals"], page["change"]["totals"]);
    let moved: Vec<&str> = budgets["moved"]
        .as_array()
        .expect("moved")
        .iter()
        .filter_map(|row| row["id"].as_str())
        .collect();
    for followed in [
        "fixed-later",
        "accepted-later",
        "remeasured-early",
        "removed-later",
    ] {
        assert!(moved.contains(&followed), "{followed} is not in {moved:?}");
    }
    assert!(!moved.contains(&"unconfirmed"), "{moved:?}");
    assert_eq!(budgets["moved_total"], moved.len());
}

#[test]
fn a_nodes_budgets_are_searched_sorted_and_paged() {
    let host = Host::new();
    let spec = story();
    host.publish(&spec);
    host.run(
        RUN,
        &[Node::new("lands", REPOSITORY, &head('a')).landed(spec.commit(LANDS))],
    );
    let server = serve(host, &[]);
    let ids = |page: &Value| -> Vec<String> {
        page["change"]["rows"]
            .as_array()
            .expect("rows")
            .iter()
            .map(|row| row["id"].as_str().expect("an id").to_owned())
            .collect()
    };

    // Every page in turn is the whole list once, largest change first.
    let whole = ids(&node_page(&server, "lands", "?limit=100"));
    assert_eq!(whole.len(), 24);
    let mut paged = Vec::new();
    let mut query = "?limit=7".to_owned();
    loop {
        let page = node_page(&server, "lands", &query);
        paged.extend(ids(&page));
        match page["change"]["next_cursor"].as_str() {
            Some(cursor) => query = format!("?limit=7&cursor={cursor}"),
            None => break,
        }
    }
    assert_eq!(paged, whole);
    assert_eq!(whole[0], "partly-fixed");

    assert_eq!(
        ids(&node_page(&server, "lands", "?search=STEADY-11&sort=name")),
        ["steady-11"]
    );
    assert_eq!(
        ids(&node_page(
            &server,
            "lands",
            "?state=better&state=fixed&sort=name"
        )),
        ["better", "fixed-later"]
    );

    let path = |rest: &str| format!("/api/v2/runs/{RUN}/nodes/lands/budgets{rest}");
    for (query, named) in [
        ("?state=dreadful", "state"),
        ("?sort=size", "sort"),
        ("?limit=0", "limit"),
        ("?limit=501", "limit"),
        ("?cursor=next", "cursor"),
        ("?cursor=99", "cursor"),
        ("?search=a&search=b", "search"),
        ("?filter=a", "filter"),
    ] {
        let refused = http::get(server.address, &path(query));
        assert_eq!(refused.status, 422, "{query}: {}", refused.body);
        let error = &refused.json()["error"];
        assert_eq!(error["code"], "invalid_request", "{query}");
        assert!(
            error["message"].as_str().is_some_and(|m| m.contains(named)),
            "{query}: {error}"
        );
    }
    for (path, code) in [
        (
            format!("/api/v2/runs/{RUN}/nodes/nobody/budgets"),
            "node_not_found",
        ),
        (
            "/api/v2/runs/no-such-run/budgets".to_owned(),
            "run_not_found",
        ),
        (
            "/api/v2/runs/no-such-run/nodes/a/budgets".to_owned(),
            "run_not_found",
        ),
    ] {
        let refused = http::get(server.address, &path);
        assert_eq!(
            (refused.status, refused.json()["error"]["code"].as_str()),
            (404, Some(code))
        );
    }
}

#[test]
fn a_result_published_late_is_found_by_the_next_look_and_only_by_a_look() {
    let host = Host::new();
    let mut spec = story();
    spec.landed = Some(LANDS);
    let late = std::mem::take(&mut spec.changes);
    host.publish(&spec);
    let mut waiting = Node::new("lands", REPOSITORY, &head('a'));
    waiting.settled = false;
    waiting.checked = Some(false);
    host.run(RUN, &[waiting]);
    let (published, dir) = (host.published.clone(), host.runs.join(RUN));
    let server = serve(host, &[QUIET]);
    let state = || {
        let budgets = budgets_of(&server, RUN);
        states(&budgets)["lands"].clone()
    };
    assert_eq!(state(), "pending");
    check(&dir, REPOSITORY, "lands", true);
    settle(&dir, "lands");
    assert_eq!(state(), "unmeasured");

    // Published once the node has settled, with nothing more to be recorded.
    spec.changes = late;
    crate::budget_corpus::publish(&published, &spec);
    let before = asked(&published);
    assert_eq!(state(), "unmeasured");
    assert_eq!(
        asked(&published),
        before,
        "reading a run asks the host nothing"
    );
    std::thread::sleep(PAST_QUIET);
    assert_eq!(refresh(&server)["changed"], json!(["acme/app"]));
    let budgets = budgets_of(&server, RUN);
    assert_eq!(states(&budgets)["lands"], "measured");
    assert!(
        budgets["totals"]["worse"].as_u64().is_some_and(|n| n > 3),
        "{}",
        budgets["totals"]
    );

    // A look that finds nothing leaves what was judged standing, and one right
    // after it, within the quiet time, sends nothing.
    std::thread::sleep(PAST_QUIET);
    assert_eq!(refresh(&server)["changed"], json!([]));
    let before = asked(&published);
    refresh(&server);
    assert_eq!(asked(&published), before);
    assert_eq!(budgets_of(&server, RUN), budgets);
}

#[test]
fn a_later_base_result_takes_a_fixed_and_an_accepted_regression_out_of_an_ended_run() {
    let host = Host::new();
    let mut spec = story();
    spec.landed = Some(LANDS + 5);
    host.publish(&spec);
    host.run(
        RUN,
        &[Node::new("lands", REPOSITORY, &head('a')).landed(spec.commit(LANDS))],
    );
    let published = host.published.clone();
    let server = serve(host, &[QUIET]);
    let state = |id: &str| rows(&node_page(&server, "lands", "?limit=100"))[id]["state"].clone();
    let before = budgets_of(&server, RUN);
    assert_eq!(
        (state("fixed-later"), state("accepted-later")),
        (json!("worse"), json!("worse"))
    );

    spec.landed = None;
    crate::budget_corpus::publish(&published, &spec);
    std::thread::sleep(PAST_QUIET);
    refresh(&server);
    let after = budgets_of(&server, RUN);
    assert_eq!(
        (state("fixed-later"), state("accepted-later")),
        (json!("fixed"), json!("accepted"))
    );
    assert_eq!(after["totals"]["worse"], 3, "{}", after["totals"]);
    assert!(before["totals"]["worse"].as_u64() > after["totals"]["worse"].as_u64());
}

#[test]
fn a_change_is_judged_by_its_own_results_settings_until_a_variable_says_otherwise() {
    let host = Host::new();
    let mut spec = story();
    spec.landed = Some(LANDS);
    host.publish(&spec);
    // The same results, in a repository whose project file asks for more certainty.
    spec.repository = "acme/strict".to_owned();
    let strict = json!({ "confidence": 0.999_999_9 });
    spec.analysis = Some(serde_json::from_value(strict).expect("an analysis"));
    host.publish(&spec);
    let nodes = || {
        [
            Node::new("lands", REPOSITORY, &head('a')),
            Node::new("strict", "github.com/acme/strict", &head('a')),
        ]
    };
    host.run(RUN, &nodes()[..1]);
    let mut strict = nodes();
    strict[1].id = "lands";
    host.run("strict-run", &strict[1..]);
    let environment: Vec<(&str, &str)> = Vec::new();
    let server = serve(host, &environment);
    let default = budgets_of(&server, RUN);
    let saved = budgets_of(&server, "strict-run");
    let confidence = |budgets: &Value| node(budgets, "lands")["analysis"]["confidence"].clone();
    assert_eq!(confidence(&default)["layer"], "default", "{default}");
    assert_eq!(confidence(&saved)["layer"], "project");
    assert_eq!(confidence(&saved)["value"], 0.999_999_9);
    let worse = |budgets: &Value| budgets["totals"]["worse"].as_u64().expect("a count");
    assert!(worse(&saved) < worse(&default), "{saved}");

    let (_, workspace) = server.stop_keeping_workspace(crate::serving::Stop::Terminate);
    let variable = ("ONEBUDGETSPEC_ANALYSIS__CONFIDENCE", "0.99999999999");
    let server = Serving::start_in(workspace, &[variable]);
    for run in [RUN, "strict-run"] {
        let told = budgets_of(&server, run);
        assert_eq!(confidence(&told)["layer"], "environment", "{run}");
        assert_eq!(confidence(&told)["value"], 0.999_999_999_99);
        assert!(worse(&told) < worse(&saved), "{told}");
    }
}

#[test]
fn a_host_that_cannot_be_reached_leaves_what_was_judged_and_says_so_of_the_rest() {
    let host = Host::new();
    let spec = story();
    host.publish(&spec);
    host.run(
        RUN,
        &[Node::new("lands", REPOSITORY, &head('a')).landed(spec.commit(LANDS))],
    );
    host.reachable(false);
    let published = host.published.clone();
    let server = serve(host, &[]);
    let budgets = budgets_of(&server, RUN);
    assert_eq!(states(&budgets)["lands"], "unavailable");
    let reason = node(&budgets, "lands")["reason"].clone();
    assert!(
        reason
            .as_str()
            .is_some_and(|why| why.contains("cannot be reached")),
        "{reason}"
    );
    let refused = http::get(
        server.address,
        &format!("/api/v2/runs/{RUN}/nodes/lands/budgets"),
    );
    assert_eq!(refused.status, 503);
    assert_eq!(refused.json()["error"]["code"], "budgets_unavailable");

    std::fs::remove_file(published.join("down")).expect("up again");
    let judged = budgets_of(&server, RUN);
    assert_eq!(states(&judged)["lands"], "measured");

    // Another server on this host answers from what was judged, asking nothing.
    std::fs::write(published.join("down"), "").expect("down");
    let (_, workspace) = server.stop_keeping_workspace(crate::serving::Stop::Terminate);
    let before = asked(&published);
    let server = Serving::start_in(workspace, &[]);
    assert_eq!(budgets_of(&server, RUN), judged);
    assert_eq!(asked(&published), before);
}

#[test]
fn a_commit_names_the_node_that_landed_it_and_the_mounted_routes_answer_beside_it() {
    let host = Host::new();
    let spec = story();
    host.publish(&spec);
    let landed = spec.commit(LANDS);
    host.run(
        RUN,
        &[Node::new("lands", REPOSITORY, &head('a')).landed(landed.clone())],
    );
    let server = serve(host, &[]);
    let stranger = spec.commit(3);
    let named = http::get(
        server.address,
        &format!("/api/v2/commit-nodes?sha={landed}&sha={stranger}"),
    );
    assert_eq!(
        named.json()["commits"],
        json!([{ "sha": landed, "run": RUN, "node": "lands" }])
    );
    for query in ["", "?sha=abc", "?commit=abc"] {
        let refused = http::get(server.address, &format!("/api/v2/commit-nodes{query}"));
        assert_eq!(refused.status, 422, "{query}");
    }
    let many = format!("sha={landed}&").repeat(201);
    let refused = http::get(
        server.address,
        &format!("/api/v2/commit-nodes?{many}sha={landed}"),
    );
    assert_eq!(refused.status, 422);

    // onebudgetspec's own documents, unenveloped, over the repository the run
    // changed, which no setting names.
    let units = http::get(server.address, "/api/v2/budgets/units").json();
    assert_eq!(units["units"][0]["unit"], "acme/app", "{units}");
    let unknown = http::get(server.address, "/api/v2/budgets/list?unit=acme/other");
    assert_eq!(
        (unknown.status, unknown.json()["error"]["code"].as_str()),
        (404, Some("unknown_unit"))
    );
}

/// A change landed from outside its node's own session is recorded without the
/// node's name: by its change request or its branch it is still that node's.
#[test]
fn a_change_landed_from_outside_its_nodes_session_is_still_that_nodes() {
    let host = Host::new();
    let spec = story();
    host.publish(&spec);
    let (by_url, by_branch) = (spec.commit(LANDS), spec.commit(LANDS + 1));
    host.run(RUN, &[Node::new("by-url", REPOSITORY, &head('a'))]);
    host.run(
        "other-run",
        &[Node::new("by-branch", REPOSITORY, &head('b'))],
    );
    let [first, other] = [RUN, "other-run"].map(|run| host.runs.join(run));
    let server = serve(host, &[]);
    let landed = || {
        let asked = format!("/api/v2/commit-nodes?sha={by_url}&sha={by_branch}");
        http::get(server.address, &asked).json()["commits"].clone()
    };
    assert_eq!(landed(), json!([]));

    let url = format!("https://{REPOSITORY}/pull/7");
    elsewhere(
        &first,
        "landing",
        REPOSITORY,
        "change-merged",
        json!({ "url": url, "sha": by_url }),
    );
    // Its first record names the branch, and the ones after it only their stream.
    let branch = json!({ "branch": "work/by-branch", "head": head('b'), "accepted": true });
    elsewhere(&other, "landing", REPOSITORY, "push", branch);
    elsewhere(
        &other,
        "landing",
        REPOSITORY,
        "merge-completed",
        json!({ "sha": by_branch }),
    );
    // Another repository's branch of the same name is nobody's here.
    let stranger = json!({ "branch": "work/by-url", "head": head('c'), "accepted": true });
    elsewhere(
        &first,
        "stranger",
        "github.com/acme/other",
        "push",
        stranger,
    );

    assert_eq!(
        landed(),
        json!([
            { "sha": by_url, "run": RUN, "node": "by-url" },
            { "sha": by_branch, "run": "other-run", "node": "by-branch" },
        ])
    );
    let kept = budgets_of(&server, RUN);
    assert_eq!(node(&kept, "by-url")["head"], head('a'));
}

/// An edited plan moves what its nodes' changes count for: a dropped node has
/// none, one added back has its own again, and a requeued one is awaited again.
#[test]
fn a_node_dropped_added_or_requeued_is_counted_as_the_plan_has_it() {
    let host = Host::new();
    host.publish(&story());
    host.run(
        RUN,
        &[
            Node::new("lands", REPOSITORY, &head('a')),
            Node::new("again", REPOSITORY, &head('d')),
        ],
    );
    let run = host.runs.join(RUN);
    let server = serve(host, &[]);
    let expect = |states_now: &[(&str, &str)]| {
        let want = states_now
            .iter()
            .map(|(node, state)| ((*node).to_owned(), (*state).to_owned()))
            .collect();
        assert_eq!(states(&budgets_of(&server, RUN)), want);
    };
    expect(&[("again", "unmeasured"), ("lands", "measured")]);

    edit(&run, "drop", "node-dropped", "lands");
    edit(&run, "retry", "node-requeued", "again");
    expect(&[("again", "pending")]);

    edit(&run, "add", "node-added", "lands");
    expect(&[("again", "pending"), ("lands", "measured")]);
}

/// The base branch's results arrive some time after a landing. Until its history
/// holds the commit, a node's budgets are the ones its own head measured.
#[test]
fn a_change_just_landed_is_judged_by_its_head_until_the_base_history_holds_it() {
    let host = Host::new();
    host.publish(&story());
    host.run(
        RUN,
        &[Node::new("lands", REPOSITORY, &head('a')).landed(head('f'))],
    );
    let server = serve(host, &[]);
    assert_eq!(
        node(&budgets_of(&server, RUN), "lands")["state"],
        "measured"
    );
    let page = node_page(&server, "lands", "?limit=500");
    assert_eq!(page["commit"], head('f'));
    // Nothing later is held to have confirmed or ended what the head read.
    let unconfirmed = &rows(&page)["unconfirmed"];
    assert_eq!(unconfirmed["state"], "worse", "{unconfirmed}");
}

/// Settings that cannot be read stop no run from being shown: its nodes and the
/// mounted routes each say why there are no budgets.
#[test]
fn settings_that_cannot_be_read_are_said_wherever_budgets_would_be() {
    let host = Host::new();
    host.publish(&story());
    host.run(RUN, &[Node::new("lands", REPOSITORY, &head('a'))]);
    let server = serve(host, &[("ONEBUDGETSPEC_ANALYSIS__CONFIDENCE", "plenty")]);
    let lands = node(&budgets_of(&server, RUN), "lands").clone();
    assert_eq!(lands["state"], "unavailable");
    let refused = http::get(server.address, "/api/v2/budgets/list");
    assert_eq!(refused.status, 500);
    let error = &refused.json()["error"];
    assert_eq!(error["code"], "settings");
    for said in [&lands["reason"], &error["message"]] {
        let said = said.as_str().expect("a reason");
        assert!(said.contains("confidence"), "{said}");
    }
}

/// A host whose runs changed no repository has no budgets: the directory the server
/// was started in is not one it answers for, so no question reaches the provider,
/// which would answer for that directory.
#[test]
fn a_host_whose_runs_changed_no_repository_asks_nothing_and_lists_no_budgets() {
    use history::{HistoryList, HistoryShifts};

    let host = Host::new();
    let published = host.published.clone();
    let server = serve(host, &[]);
    let ask = |question: &str| {
        let answer = http::get(server.address, &format!("/api/v2/budgets/{question}"));
        assert_eq!(asked(&published), 0, "{question} asked the provider");
        answer
    };
    let answered = |question: &str| {
        let answer = ask(question);
        assert_eq!(answer.status, 200, "{question}: {}", answer.body);
        answer.body
    };
    for question in [
        "units",
        "units?since=2026-09-01",
        "units?since=2026-09-01%2000:00:00Z",
        "list",
        "list?state=worse&state=fixed&since=2026-09-01T00:00:00Z",
        "list?unit=&path=&label=a&label=b&search=&state=&sort=name&limit=5&cursor=0",
    ] {
        let list: HistoryList =
            serde_json::from_str(&answered(question)).expect("onebudgetspec's own list");
        assert!(list.units.is_empty() && list.rows.is_empty(), "{question}");
        assert_eq!(list.totals.budgets, 0, "{question}");
    }
    for question in ["shifts", "shifts?unit=&since=2026-09-01&until=2026-09-08"] {
        let shifts: HistoryShifts =
            serde_json::from_str(&answered(question)).expect("onebudgetspec's own shifts");
        assert!(
            shifts.units.is_empty() && shifts.shifts.is_empty(),
            "{question}"
        );
    }
    let dated: HistoryShifts =
        serde_json::from_str(&answered("shifts?since=2026-09-01&until=2026-09-08"))
            .expect("onebudgetspec's own shifts");
    assert_eq!(
        json!(dated.window),
        json!({ "since": "2026-09-01T00:00:00Z", "until": "2026-09-08T00:00:00Z" })
    );

    // What it takes and refuses is onebudgetspec-ui's to say: a host that measured a
    // repository, whose every question reaches the library, is held to the same.
    let host = Host::new();
    let spec = story();
    host.publish(&spec);
    host.run(
        RUN,
        &[Node::new("lands", REPOSITORY, &head('a')).landed(spec.commit(LANDS))],
    );
    let measuring = serve(host, &[]);
    let library =
        |question: &str| http::get(measuring.address, &format!("/api/v2/budgets/{question}"));
    for route in ["units", "list", "shifts"] {
        let refused = library(&format!("{route}?none=such")).json();
        let said = refused["error"]["message"].as_str().expect("a message");
        let (_, takes) = said.split_once("it takes ").expect("what the route takes");
        for parameter in takes.split(", ") {
            answered(&format!("{route}?{parameter}="));
        }
    }
    for question in [
        "list?unit=acme/other",
        "list?since=yesterday",
        "list?since=2026-09-08&until=2026-09-01",
        "list?since=2999-01-01",
        "list?state=dreadful",
        "list?limit=0",
        "list?limit=many",
        "list?sort=size",
        "list?sort=change&sort=name",
        "list?sort=&sort=",
        "list?cursor=next",
        "list?cursor=99999",
        "list?none=such",
        "units?state=worse",
        "units?state=",
        "units?since=2999-01-01",
        "shifts?unit=acme/other",
        "shifts?since=2999-01-01",
        "shifts?state=worse",
        "tree",
        "tree?unit=acme/other",
        "budget?unit=acme/other&id=frames",
        "change?unit=acme/other&ref=work/lands",
    ] {
        let (refused, held_to) = (ask(question), library(question));
        assert!(held_to.status >= 400, "{question}: {}", held_to.body);
        assert_eq!(
            (refused.status, &refused.json()["error"]["code"]),
            (held_to.status, &held_to.json()["error"]["code"]),
            "{question}: {} against {}",
            refused.body,
            held_to.body
        );
    }
    let looked = http::post(server.address, "/api/v2/budgets/refresh", "{}");
    assert_eq!(looked.status, 200, "{}", looked.body);
    assert_eq!(asked(&published), 0, "a look asked the provider");
}

/// The Budgets page's first question reads every budget of every repository, so a
/// server started again answers it from what the last one was asked.
#[test]
fn the_budgets_pages_first_answer_outlives_the_server_until_its_history_changes() {
    const OPENING: &str =
        "/api/v2/budgets/list?state=worse&sort=change&limit=12&since=2026-01-01T00:00:00Z";
    let host = Host::new();
    let mut spec = story();
    spec.landed = Some(LANDS + 5);
    host.publish(&spec);
    host.run(
        RUN,
        &[Node::new("lands", REPOSITORY, &head('a')).landed(spec.commit(LANDS))],
    );
    let published = host.published.clone();
    let ask = |server: &Serving, path: &str| {
        let response = http::get(server.address, path);
        assert_eq!(response.status, 200, "{}", response.body);
        response.json()
    };
    let server = serve(host, &[QUIET]);
    ask(&server, OPENING);
    let asked = ask(&server, OPENING);

    let (_, workspace) = server.stop_keeping_workspace(crate::serving::Stop::Terminate);
    let server = Serving::start_in(workspace, &[QUIET]);
    // The very answer, down to when it was read.
    assert_eq!(ask(&server, OPENING), asked);
    // Another window, or a question the page does not open on, is read for itself.
    for other in [
        OPENING.replace("2026-01-01", "2026-02-01"),
        format!("{OPENING}&search=frames"),
    ] {
        let read = ask(&server, &other);
        assert_ne!(read["observed_at"], asked["observed_at"], "{other}");
    }

    spec.landed = None;
    crate::budget_corpus::publish(&published, &spec);
    std::thread::sleep(PAST_QUIET);
    refresh(&server);
    let after = ask(&server, OPENING);
    let worse = |answer: &Value| answer["totals"]["worse"].as_u64().expect("a count");
    assert!(worse(&after) < worse(&asked), "{}", after["totals"]);
}

/// A tab opens on the largest rows alone, which a server just started answers with
/// the very page the whole judgement gives.
#[test]
fn a_nodes_opening_rows_are_the_first_of_its_whole_judgement_also_after_a_restart() {
    let host = Host::new();
    let mut spec = story();
    let mut more = spec.budgets[0].clone();
    more.id = "more".to_owned();
    more.count = Some(120);
    spec.budgets.push(more);
    host.publish(&spec);
    host.run(
        RUN,
        &[Node::new("lands", REPOSITORY, &head('a')).landed(spec.commit(LANDS))],
    );
    let server = serve(host, &[]);
    let whole = node_page(&server, "lands", "?limit=500");
    let all = whole["change"]["rows"].as_array().expect("rows").clone();
    assert!(all.len() > 101, "{} rows", all.len());

    let (_, workspace) = server.stop_keeping_workspace(crate::serving::Stop::Terminate);
    let server = Serving::start_in(workspace, &[]);
    for rows in [30, 100] {
        let opening = node_page(&server, "lands", &format!("?limit={rows}"));
        assert_eq!(opening["change"]["rows"], json!(all[..rows]));
        assert_eq!(opening["change"]["next_cursor"], json!(rows.to_string()));
        assert_eq!(opening["change"]["totals"], whole["change"]["totals"]);
        assert_eq!(opening["commit"], whole["commit"]);
        let next = node_page(&server, "lands", &format!("?limit=10&cursor={rows}"));
        assert_eq!(next["change"]["rows"], json!(all[rows..rows + 10]));
    }
    // One row further than is kept apart is a question of the whole.
    let past = node_page(&server, "lands", "?limit=101");
    assert_eq!(past["change"]["rows"], json!(all[..101]));
}

/// The goldens the browser's own schemas are held to, over a history whose last
/// commit is a fixed instant; `UPDATE_CONTRACT_FIXTURES=1` rewrites them.
#[test]
fn the_budget_routes_serve_what_their_goldens_pin() {
    let host = Host::new();
    let mut spec = story();
    spec.budgets.retain(|budget| budget.id != "steady");
    let directory = host.published.join("acme__app");
    std::fs::create_dir_all(&directory).expect("the repository's directory");
    std::fs::write(directory.join("published-at"), "2026-08-07T12:00:00Z").expect("the clock");
    host.publish(&spec);
    let landed = spec.commit(LANDS);
    host.run(
        RUN,
        &[
            Node::new("lands", REPOSITORY, &head('a')).landed(landed.clone()),
            Node::new("ended", REPOSITORY, &head('e')),
        ],
    );
    let server = serve(host, &[]);
    for (name, path) in [
        ("run-budgets.json", format!("/api/v2/runs/{RUN}/budgets")),
        (
            "run-node-budgets.json",
            format!("/api/v2/runs/{RUN}/nodes/lands/budgets?limit=100"),
        ),
        (
            "commit-nodes.json",
            format!("/api/v2/commit-nodes?sha={landed}"),
        ),
        ("budgets-units.json", "/api/v2/budgets/units".to_owned()),
    ] {
        let served = http::get(server.address, &path);
        assert_eq!(served.status, 200, "{path}: {}", served.body);
        let mut served = served.json();
        pinned_instants(&mut served);
        let golden = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        if std::env::var_os("UPDATE_CONTRACT_FIXTURES").is_some() {
            let written = serde_json::to_string_pretty(&served).expect("JSON") + "\n";
            std::fs::write(&golden, written).expect("write the golden");
            continue;
        }
        let held = std::fs::read_to_string(&golden).expect("the golden");
        let held: Value = serde_json::from_str(&held).expect("the golden is JSON");
        let differ = difference(&served, &held, "");
        assert_eq!(
            differ, None,
            "{path} differs from {name}; rerun with UPDATE_CONTRACT_FIXTURES=1 if meant"
        );
    }
}

/// Where `served` first differs from `held`, and by what.
///
/// The figures come of logarithms and cosines, whose last digit each platform's own
/// mathematics library rounds its own way, so two fractions within a billionth of
/// each other are one figure. Nothing else has any slack.
fn difference(served: &Value, held: &Value, at: &str) -> Option<String> {
    match (served, held) {
        (Value::Object(ours), Value::Object(theirs)) if ours.keys().eq(theirs.keys()) => ours
            .iter()
            .find_map(|(key, value)| difference(value, &theirs[key], &format!("{at}.{key}"))),
        (Value::Array(ours), Value::Array(theirs)) if ours.len() == theirs.len() => ours
            .iter()
            .zip(theirs)
            .enumerate()
            .find_map(|(n, (one, other))| difference(one, other, &format!("{at}[{n}]"))),
        (Value::Number(one), Value::Number(other)) if one.is_f64() && other.is_f64() => {
            let (one, other) = (one.as_f64()?, other.as_f64()?);
            let slack = 1e-9 * one.abs().max(other.abs()).max(1.0);
            ((one - other).abs() > slack).then(|| format!("{at}: {one} for {other}"))
        }
        _ => (served != held).then(|| format!("{at}: {served} for {held}")),
    }
}

/// The instants of the read itself, as the goldens name them.
fn pinned_instants(value: &mut Value) {
    match value {
        Value::Object(members) => {
            for (key, member) in members {
                match key.as_str() {
                    "observed_at" | "refreshed_at" => *member = json!("2026-08-07T12:00:00Z"),
                    "window" => {
                        *member = json!({ "since": "2026-07-31T12:00:00Z", "until": "2026-08-07T12:00:00Z" });
                    }
                    _ => pinned_instants(member),
                }
            }
        }
        Value::Array(values) => values.iter_mut().for_each(pinned_instants),
        _ => {}
    }
}

/// A journal written again from its start holds another story: nothing the one
/// before it said of a node is still said.
#[test]
fn a_journal_written_again_leaves_nothing_of_what_it_said_before() {
    let host = Host::new();
    let spec = story();
    host.publish(&spec);
    let lands = || Node::new("lands", REPOSITORY, &head('a')).landed(spec.commit(LANDS));
    host.run(RUN, &[lands(), Node::new("gone", REPOSITORY, &head('d'))]);
    let runs = host.runs.clone();
    let server = serve(host, &[]);
    assert_eq!(
        budgets_of(&server, RUN)["nodes"].as_array().map(Vec::len),
        Some(2)
    );

    write_run(&runs, RUN, &[Node::new("instead", REPOSITORY, &head('d'))]);
    let budgets = budgets_of(&server, RUN);
    let want = [("instead".to_owned(), "unmeasured".to_owned())];
    assert_eq!(states(&budgets), want.into());
    let asked = format!("/api/v2/commit-nodes?sha={}", spec.commit(LANDS));
    assert_eq!(
        http::get(server.address, &asked).json()["commits"],
        json!([])
    );
}

/// A node that starts over on another branch makes another change: the head, the
/// checks, the landing and the change request of the one before are not its own.
#[test]
fn a_node_starting_over_on_another_branch_has_none_of_the_change_before() {
    let host = Host::new();
    let spec = story();
    host.publish(&spec);
    host.run(
        RUN,
        &[Node::new("lands", REPOSITORY, &head('a')).landed(spec.commit(LANDS))],
    );
    let run = host.runs.join(RUN);
    let server = serve(host, &[]);
    assert_eq!(states(&budgets_of(&server, RUN))["lands"], "measured");

    reopen(&run, REPOSITORY, "lands", "work/again");
    assert_eq!(budgets_of(&server, RUN)["nodes"], json!([]));

    // It lands with neither a check nor a head recorded.
    let request = "https://github.com/acme/app/pull/8";
    let landed = spec.commit(LANDS + 1);
    land(&run, REPOSITORY, "lands", request, &landed);
    let budgets = budgets_of(&server, RUN);
    let again = node(&budgets, "lands");
    assert_eq!(again["ref"], "work/again");
    assert_eq!(again["url"], request);
    assert_eq!(again["head"], Value::Null);
    assert_eq!(again["state"], "unmeasured", "{again}");
    assert!(again["reason"]
        .as_str()
        .is_some_and(|reason| reason.contains(&landed)));
}

/// The cache is the host's: a look another program of onebudgetspec's took is seen
/// by the next reading, which judges by the history it brought.
#[test]
fn a_look_another_program_took_is_judged_by_at_the_next_reading() {
    let host = Host::new();
    let mut spec = story();
    spec.landed = Some(LANDS + 5);
    host.publish(&spec);
    host.run(
        RUN,
        &[Node::new("lands", REPOSITORY, &head('a')).landed(spec.commit(LANDS))],
    );
    let (published, workspace) = (host.published.clone(), host.workspace.path().to_owned());
    let command = provider(&published);
    let server = serve(host, &[]);
    let fixed = || rows(&node_page(&server, "lands", "?limit=100"))["fixed-later"]["state"].clone();
    assert_eq!(fixed(), json!("worse"));

    spec.landed = None;
    crate::budget_corpus::publish(&published, &spec);
    let store = Store::new(
        ProgramProvider::new(Program::new(command).expect("a program")),
        HostCache::new(workspace.join("cache/onebudgetspec")),
    );
    history::refresh(&store, &[Unit::new("acme/app").on("main")]).expect("a look");
    assert_eq!(fixed(), json!("fixed"));
}

/// The host's own settings name repositories beside the ones its runs changed. One
/// both name is listed once, on the base branch the settings give it.
#[test]
fn the_settings_repositories_are_listed_beside_the_ones_runs_changed() {
    let host = Host::new();
    let mut spec = story();
    for repository in ["acme/app", "acme/settled", "acme/changed"] {
        spec.repository = repository.to_owned();
        host.publish(&spec);
    }
    let settings = json!({
        "provider": provider(&host.published),
        "repositories": [
            { "repository": "acme/settled" },
            { "repository": "acme/app", "base_ref": "trunk" },
        ],
    });
    let path = host
        .workspace
        .path()
        .join("config/onebudgetspec/config.yaml");
    std::fs::write(path, settings.to_string()).expect("the settings");
    host.run(
        RUN,
        &[
            Node::new("lands", REPOSITORY, &head('a')),
            Node::new("other", "github.com/acme/changed", &head('a')),
        ],
    );
    let server = serve(host, &[]);
    let units = http::get(server.address, "/api/v2/budgets/units").json();
    let listed: BTreeMap<&str, bool> = units["units"]
        .as_array()
        .expect("units")
        .iter()
        .map(|unit| {
            let runs = unit["runs"].as_u64().expect("runs");
            (unit["unit"].as_str().expect("a unit"), runs > 0)
        })
        .collect();
    // Nothing was published for `trunk`, which only the settings say.
    let want = [
        ("acme/app", false),
        ("acme/changed", true),
        ("acme/settled", true),
    ];
    assert_eq!(listed, want.into(), "{units}");
    assert_eq!(units["units"].as_array().map(Vec::len), Some(3));
}

/// A request to look that onebudgetspec refuses asks the host nothing first.
#[test]
fn a_refused_look_asks_the_host_nothing() {
    let host = Host::new();
    host.publish(&story());
    host.run(RUN, &[Node::new("lands", REPOSITORY, &head('a'))]);
    let published = host.published.clone();
    let server = serve(host, &[]);
    for (path, body, status) in [
        ("refresh", "{", 400),
        ("refresh", r#"{"units":"acme/app"}"#, 400),
        ("refresh", r#"{"units":["acme/app",""]}"#, 404),
        ("refresh", r#"{"units":["acme/app","acme/unknown"]}"#, 404),
        ("refresh?since=yesterday", "{}", 400),
        ("list", "{}", 405),
    ] {
        let refused = http::post(server.address, &format!("/api/v2/budgets/{path}"), body);
        assert_eq!(refused.status, status, "{path} {body}: {}", refused.body);
        assert_eq!(asked(&published), 0, "{path} {body}");
    }
    for body in ["", "{}", r#"{"units":null}"#, r#"{"units":["acme/app"]}"#] {
        let looked = http::post(server.address, "/api/v2/budgets/refresh", body);
        assert_eq!(looked.status, 200, "{body}: {}", looked.body);
        assert!(asked(&published) > 0, "{body}");
    }
}

/// A node's budgets by name stand in the order onebudgetspec lists the repository's.
#[test]
fn a_nodes_budgets_by_name_stand_as_onebudgetspec_lists_them() {
    let host = Host::new();
    let budget =
        |id: &str, file: &str| json!({ "id": id, "mean": 100.0, "noise": 2.0, "file": file });
    let spec = serde_json::from_value(json!({
        "repository": "acme/app",
        "commits": 12,
        "budgets": [
            budget("beta", "budgets.yaml"),
            budget("alpha", "web/budgets.yaml"),
            budget("alpha", "api/budgets.yaml"),
            budget("alpha-2", "budgets.yaml"),
            budget("alpha-10", "budgets.yaml"),
        ],
        "changes": [{ "ref": "work/lands", "head": head('a'), "at": 11 }],
    }));
    host.publish(&spec.expect("the repository"));
    host.run(RUN, &[Node::new("lands", REPOSITORY, &head('a'))]);
    let server = serve(host, &[]);
    let named = |rows: &Value| -> Vec<(String, String)> {
        let said = |row: &Value, key: &str| row[key].as_str().expect(key).to_owned();
        rows.as_array()
            .expect("rows")
            .iter()
            .map(|row| (said(row, "id"), said(row, "file")))
            .collect()
    };
    let list = "/api/v2/budgets/list?unit=acme/app&sort=name&limit=100";
    let listed = named(&http::get(server.address, list).json()["rows"]);
    assert_eq!(listed.len(), 5);
    let page = node_page(&server, "lands", "?sort=name&limit=100");
    assert_eq!(named(&page["change"]["rows"]), listed);
}

/// One repository is read on one base branch: the one most of its changes were made
/// against, whichever its stacked changes name.
#[test]
fn a_repository_is_read_on_the_base_most_of_its_changes_were_made_against() {
    let host = Host::new();
    host.publish(&story());
    let on = |id, base| Node::new(id, REPOSITORY, &head('a')).onto(base);
    host.run(
        RUN,
        &[on("lands", "main"), on("next", "main"), on("top", "work/z")],
    );
    let runs = host.runs.clone();
    let server = serve(host, &[]);
    let measured_runs = || {
        let units = http::get(server.address, "/api/v2/budgets/units").json();
        let listed = units["units"].as_array().expect("units").clone();
        assert_eq!(listed.len(), 1, "{units}");
        listed[0]["runs"].as_u64().expect("runs")
    };
    assert!(measured_runs() > 0);

    // Only `main` has saved results, so a repository read on another base has none.
    write_run(
        &runs,
        "stacked-run",
        &[on("one", "work/z"), on("two", "work/z")],
    );
    assert_eq!(measured_runs(), 0);
}

/// A record is read once it is whole: half of one says nothing yet, and what it says
/// counts when the rest of it is written.
#[test]
fn a_record_still_being_written_counts_once_it_is_whole() {
    let host = Host::new();
    host.publish(&story());
    let mut lands = Node::new("lands", REPOSITORY, &head('d'));
    lands.settled = false;
    host.run(RUN, &[lands]);
    let run = host.runs.join(RUN);
    let journal = run.join("events.jsonl");
    let server = serve(host, &[]);
    let state = || states(&budgets_of(&server, RUN))["lands"].clone();
    assert_eq!(state(), "pending");

    let before = std::fs::read(&journal).expect("the journal");
    settle(&run, "lands");
    let whole = std::fs::read(&journal).expect("the journal");
    let half = before.len() + (whole.len() - before.len()) / 2;
    std::fs::write(&journal, &whole[..half]).expect("half a record");
    assert_eq!(state(), "pending");

    let mut rest = std::fs::OpenOptions::new()
        .append(true)
        .open(&journal)
        .expect("the journal");
    rest.write_all(&whole[half..]).expect("the rest of it");
    assert_eq!(state(), "unmeasured");
}

/// What is kept of a judgement only saves working it out: a host that cannot keep
/// one, or finds what it kept unreadable, answers the same.
#[test]
fn a_judgement_that_cannot_be_kept_or_read_back_is_worked_out_again() {
    let host = Host::new();
    let spec = story();
    host.publish(&spec);
    host.run(
        RUN,
        &[Node::new("lands", REPOSITORY, &head('a')).landed(spec.commit(LANDS))],
    );
    let ours = host
        .workspace
        .path()
        .join("cache/onebudgetspec/onepipeline-ui");
    // A file where its directory would be made is one nothing can be kept in.
    let parent = ours.parent().expect("onebudgetspec's own cache");
    std::fs::create_dir_all(parent).expect("the cache");
    std::fs::write(&ours, "").expect("a file");
    let server = serve(host, &[]);
    let answer = |server: &Serving| {
        let mut page = node_page(server, "lands", "?limit=100");
        page["observed_at"].take();
        (budgets_of(server, RUN), page)
    };
    let unkept = answer(&server);
    assert_eq!(unkept.0["totals"]["worse"], 3, "{}", unkept.0["totals"]);
    assert_eq!(answer(&server), unkept);

    let (_, workspace) = server.stop_keeping_workspace(crate::serving::Stop::Terminate);
    std::fs::remove_file(&ours).expect("a cache again");
    let server = Serving::start_in(workspace, &[]);
    assert_eq!(answer(&server), unkept);
    let (_, workspace) = server.stop_keeping_workspace(crate::serving::Stop::Terminate);
    let kept: Vec<_> = crate::serving::tree(&ours).into_keys().collect();
    let files: Vec<_> = kept
        .iter()
        .map(|path| ours.join(path))
        .filter(|path| path.is_file())
        .collect();
    assert!(!files.is_empty(), "nothing was kept: {kept:?}");
    for file in files {
        std::fs::write(file, "{ torn").expect("a torn file");
    }
    let server = Serving::start_in(workspace, &[]);
    assert_eq!(answer(&server), unkept);
}

/// A host whose settings keep onebudgetspec's cache in a program of its own is read
/// through that program: a look that brought something is judged by it there too.
#[test]
fn a_host_whose_cache_is_a_program_is_judged_by_what_that_program_keeps() {
    let host = Host::new();
    let mut spec = story();
    spec.landed = Some(LANDS + 5);
    host.publish(&spec);
    let cache = host.workspace.path().join("a-cache-of-its-own");
    let settings = json!({
        "provider": provider(&host.published),
        "cache": { "command": cache_program(&cache) },
    });
    let path = host
        .workspace
        .path()
        .join("config/onebudgetspec/config.yaml");
    std::fs::write(path, settings.to_string()).expect("the settings");
    host.run(
        RUN,
        &[Node::new("lands", REPOSITORY, &head('a')).landed(spec.commit(LANDS))],
    );
    let published = host.published.clone();
    let server = serve(host, &[QUIET]);
    // Every read of this cache is a process started for it, dozens for an answer, so a
    // busy runner owes one later than it does any other. More rows than a tab opens on
    // is one question, where an opening goes on to a second behind its answer.
    let path = format!("/api/v2/runs/{RUN}/nodes/lands/budgets?limit=500");
    let fixed = || {
        let page = http::get_within(server.address, &path, PROGRAM_PATIENCE);
        assert_eq!(page.status, 200, "{}", page.body);
        rows(&page.json())["fixed-later"]["state"].clone()
    };
    assert_eq!(fixed(), json!("worse"));
    assert!(cache.read_dir().is_ok_and(|kept| kept.count() > 0));

    spec.landed = None;
    crate::budget_corpus::publish(&published, &spec);
    std::thread::sleep(PAST_QUIET);
    let looked = http::post_within(
        server.address,
        "/api/v2/budgets/refresh",
        "{}",
        PROGRAM_PATIENCE,
    );
    assert_eq!(looked.status, 200, "{}", looked.body);
    assert_eq!(looked.json()["changed"], json!(["acme/app"]));
    assert_eq!(fixed(), json!("fixed"));
}
