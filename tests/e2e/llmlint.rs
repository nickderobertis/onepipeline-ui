//! The llmlint routes: which llmlint run a session was a judge of, and the mounted
//! pages over everything llmlint and llmlint-test recorded, served by the real binary.
//!
//! The histories are recorded by the released llmlint, llmlint-test and oneharness,
//! started as the engine starts a dispatch (`tests/support/llmlint/world.mjs`), so the
//! session a journey asks about is the one oneharness wrote on the run's own pointer
//! file. Only the billed model program is stood in for. The discovery plugins are
//! those releases' own test plugins.

#[cfg(unix)]
use std::io::{Read, Write};
#[cfg(unix)]
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tempfile::TempDir;

use crate::budget_host::{node_binary, write_run, Node};
use crate::fixture_run;
use crate::http;
use crate::serving::Serving;
#[cfg(unix)]
use crate::serving::Stop;

const RUN: &str = "lint-run";
/// How long a plugin asked behind an answer may take to be in the next one.
const REFRESHED: Duration = Duration::from_secs(30);

/// A workspace whose run's workers linted, and what the tools recorded.
struct World {
    workspace: TempDir,
    facts: Value,
}

/// Lint as `world` says, over the run [`RUN`] with one node, `build`.
fn world(world: &Value) -> World {
    let (workspace, runs) = fixture_run::workspace();
    write_run(
        &runs,
        RUN,
        &[Node {
            repository: None,
            checked: None,
            ..Node::new("build", "", "")
        }],
    );
    let mut spec = world.clone();
    spec["directory"] = json!(workspace.path().join("llmlint"));
    spec["runs"] = json!(runs);
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/llmlint/world.mjs");
    let mut recording = Command::new("node")
        .arg(script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("node, which the repository's toolchain installs");
    serde_json::to_writer(recording.stdin.take().expect("its stdin"), &spec).expect("the world");
    let recorded = recording.wait_with_output().expect("what it recorded");
    assert!(recorded.status.success(), "the world was not recorded");
    World {
        workspace,
        facts: serde_json::from_slice(&recorded.stdout).expect("its facts"),
    }
}

/// One lint of `acme/shop` by the node, `failing` of its four rules failing.
fn lint(id: &str, failing: usize) -> Value {
    json!({
        "id": id, "run": RUN, "node": "build", "repository": "acme/shop",
        "failing": failing, "passing": 4 - failing,
    })
}

impl World {
    fn fact(&self, name: &str) -> String {
        self.facts[name].as_str().expect(name).to_owned()
    }

    /// Serve it with both histories, and `environment` over that.
    fn serve(self, environment: &[(&str, &str)]) -> Serving {
        let (history, suites, tests, llmlint, oneharness) = (
            self.fact("history"),
            self.fact("suite_history"),
            self.fact("llmlint_test"),
            self.fact("llmlint"),
            self.fact("oneharness"),
        );
        let mut told = vec![
            ("LLMLINT_HISTORY_DIR", history.as_str()),
            ("LLMLINT_TEST_HISTORY__DIR", suites.as_str()),
            ("LLMLINT_UI_LLMLINT_TEST", tests.as_str()),
            // Beside each other where they are installed; here, two packages.
            ("LLMLINT_TEST_LLMLINT__BIN", llmlint.as_str()),
            // What reads a conversation back is what recorded it.
            ("LLMLINT_ONEHARNESS_BIN", oneharness.as_str()),
        ];
        told.extend_from_slice(environment);
        Serving::start_in(self.workspace, &told)
    }
}

fn get(server: &Serving, path: &str) -> Value {
    let response = http::get(server.address, path);
    assert_eq!(response.status, 200, "{path}: {}", response.body);
    response.json()
}

/// The run's sessions labelled `role`, in the order they began, as its agents route
/// lists them.
fn sessions(server: &Serving, role: &str) -> Vec<String> {
    get(server, &format!("/api/v2/runs/{RUN}/agents"))["sessions"]
        .as_array()
        .expect("sessions")
        .iter()
        .filter(|session| session["labels"]["role"] == role)
        .map(|session| {
            session["history_session"]
                .as_str()
                .expect("a name")
                .to_owned()
        })
        .collect()
}

fn result(server: &Serving, session: &str) -> Value {
    get(
        server,
        &format!("/api/v2/runs/{RUN}/llmlint?session={session}"),
    )
}

#[test]
fn every_judge_session_of_one_lint_names_the_same_run_and_its_own_conversation() {
    let world = world(&json!({ "lints": [{
        "id": "many", "run": RUN, "node": "build", "repository": "acme/shop",
        "failing": 5, "passing": 4, "shared": 6, "batch": 5,
    }], "workers": [
        { "run": RUN, "node": "build", "role": "worker" },
        { "run": RUN, "node": "build", "role": "judge" },
    ] }));
    let recorded = world.facts["runs"]["many"].clone();
    let server = world.serve(&[]);
    let judges = sessions(&server, "llmlint");
    assert_eq!(judges.len(), 3, "fifteen rules, five to a session");

    let own = get(
        &server,
        &format!(
            "/api/v2/llmlint/run?id={}",
            recorded.as_str().expect("an id")
        ),
    );
    let mut conversations = Vec::new();
    for session in &judges {
        let answer = result(&server, session);
        assert_eq!(answer["state"], "recorded", "{answer}");
        assert_eq!(answer["session"], json!(session));
        assert_eq!(answer["run"]["id"], recorded);
        assert_eq!(answer["run"]["outcomes"], own["outcomes"]);
        assert_eq!(answer["run"]["counts"], own["counts"]);
        assert_eq!(
            answer["run"]["counts"]["fail"], 6,
            "five of its own, one shared"
        );
        assert!(answer.get("test").is_none() && answer.get("reason").is_none());
        let index = answer["conversation"].as_u64().expect("an index");
        let conversation = &answer["run"]["conversations"][usize::try_from(index).expect("small")];
        assert_eq!(conversation["session"], json!(session));
        conversations.push(index);
    }
    conversations.sort_unstable();
    assert_eq!(conversations, [0, 1, 2]);

    // The worker's and its judge's own sessions are on the same pointer file, and no
    // record of llmlint's names either.
    for role in ["worker", "judge"] {
        let [session] = &sessions(&server, role)[..] else {
            panic!("one {role} session");
        };
        let answer = result(&server, session);
        assert_eq!(answer["state"], "not-recorded", "{answer}");
        assert!(answer.get("run").is_none());
    }
}

#[test]
fn two_lints_at_the_same_moment_in_one_directory_never_swap_results() {
    let mut lints = [lint("one", 1), lint("three", 3)];
    for lint in &mut lints {
        lint["together"] = json!("same moment");
    }
    let world = world(&json!({ "lints": lints }));
    let runs = world.facts["runs"].clone();
    let server = world.serve(&[]);
    let judges = sessions(&server, "llmlint");
    assert_eq!(judges.len(), 2);
    let mut found: Vec<(Value, Value)> = judges
        .iter()
        .map(|session| {
            let mut run = result(&server, session)["run"].take();
            assert_eq!(run["conversations"][0]["session"], json!(session));
            (run["counts"]["fail"].take(), run["id"].clone())
        })
        .collect();
    found.sort_by_key(|(failed, _)| failed.as_u64());
    assert_eq!(
        found,
        [
            (json!(1), runs["one"].clone()),
            (json!(3), runs["three"].clone())
        ]
    );
}

#[test]
fn a_session_no_record_names_and_a_history_that_cannot_be_read_each_say_why() {
    let mut off = lint("off", 1);
    off["recorded"] = json!(false);
    let recorded = world(&json!({ "lints": [off] }));
    let server = recorded.serve(&[]);
    let [session] = &sessions(&server, "llmlint")[..] else {
        panic!("one judge session");
    };
    let answer = result(&server, session);
    assert_eq!(answer["state"], "not-recorded");
    let reason = answer["reason"].as_str().expect("why");
    assert!(reason.contains("older llmlint") && reason.contains("history was off"));

    let world = world(&json!({ "lints": [lint("broken", 1)] }));
    let history = PathBuf::from(world.fact("history"));
    std::fs::remove_dir_all(&history).expect("the history goes");
    std::fs::write(&history, "not a directory").expect("something else in its place");
    let server = world.serve(&[]);
    let [session] = &sessions(&server, "llmlint")[..] else {
        panic!("one judge session");
    };
    let answer = result(&server, session);
    assert_eq!(answer["state"], "unavailable", "{answer}");
    assert!(!answer["reason"].as_str().expect("why").is_empty());
    assert!(answer.get("run").is_none());
}

#[test]
fn a_judge_llmlint_test_started_names_its_case_and_is_no_run_of_real_work() {
    let world = world(&json!({
        "lints": [lint("real", 2)],
        "suites": [{ "id": "rules", "run": RUN, "node": "build", "repository": "acme/shop" }],
    }));
    let (real, suite) = (
        world.facts["runs"]["real"].clone(),
        world.facts["suites"]["rules"].clone(),
    );
    let server = world.serve(&[]);
    let mut cases: Vec<String> = Vec::new();
    for session in sessions(&server, "llmlint") {
        let answer = result(&server, &session);
        assert_eq!(answer["state"], "recorded", "{answer}");
        let Some(test) = answer.get("test") else {
            assert_eq!(answer["run"]["id"], real);
            continue;
        };
        assert_eq!(test["suite"], suite);
        assert_ne!(answer["run"]["id"], real);
        cases.push(test["case"].as_str().expect("a case").to_owned());
    }
    cases.sort();
    assert_eq!(cases, ["bare_step", "named_step"]);
    let listed = get(&server, "/api/v2/llmlint/runs");
    let ids: Vec<&Value> = listed["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|row| &row["id"])
        .collect();
    assert_eq!(ids, [&real]);
}

#[test]
fn plugin_settings_that_cannot_be_read_fail_every_mounted_route_and_no_sessions_result() {
    let world = world(&json!({ "lints": [lint("one", 1)] }));
    let server = world.serve(&[("LLMLINT_HISTORY_DISCOVERY", "not a list")]);
    let mounted = http::get(server.address, "/api/v2/llmlint/overview");
    assert_eq!(mounted.status, 500, "{}", mounted.body);
    let error = &mounted.json()["error"];
    assert_eq!(error["code"], "failed");
    let said = error["message"].as_str().expect("why");
    assert!(said.contains("LLMLINT_HISTORY_DISCOVERY"), "{said}");
    // This machine's own runs need no plugin, so a session's result still stands.
    let [session] = &sessions(&server, "llmlint")[..] else {
        panic!("one judge session");
    };
    assert_eq!(result(&server, session)["state"], "recorded");
}

#[test]
fn a_config_that_hides_where_the_history_is_leaves_a_sessions_result_unavailable() {
    let world = world(&json!({ "lints": [lint("one", 1)] }));
    // A home of the server's own: with no directory named, llmlint reads the config there
    // for one, and a history nobody may be shown is never what it falls back to.
    let home = world.workspace.path().join("home");
    std::fs::create_dir(&home).expect("a home");
    std::fs::write(
        home.join("llmlint.yml"),
        "history: { dir: [not, a, path] }\n",
    )
    .expect("its config");
    let server = world.serve(&[
        ("LLMLINT_HISTORY_DIR", ""),
        ("HOME", home.to_str().expect("a UTF-8 home")),
        ("USERPROFILE", home.to_str().expect("a UTF-8 home")),
    ]);
    let [session] = &sessions(&server, "llmlint")[..] else {
        panic!("one judge session");
    };
    let answer = result(&server, session);
    assert_eq!(answer["state"], "unavailable", "{answer}");
    let reason = answer["reason"].as_str().expect("why");
    assert!(reason.contains("llmlint.yml"), "{reason}");
    assert!(answer.get("run").is_none(), "{answer}");
    let mounted = http::get(server.address, "/api/v2/llmlint/overview");
    assert_eq!(mounted.status, 500, "{}", mounted.body);
}

/// The page checks the router's answers by its own copy of llmlint's schema, and the
/// journeys' histories are the program's, so the three are one release.
#[test]
fn the_crate_the_page_and_the_program_are_one_llmlint_release() {
    let pinned = |manifest: &str, table: &str, name: &str| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(manifest);
        let manifest: Value =
            serde_json::from_str(&std::fs::read_to_string(path).expect("a manifest"))
                .expect("JSON");
        manifest[table][name].as_str().expect("a pin").to_owned()
    };
    let [(crate_version, _)] = &locked("llmlint-ui")[..] else {
        panic!("one llmlint-ui");
    };
    let page = pinned("apps/dag-ui/package.json", "dependencies", "@llmlint/ui");
    assert_eq!(&page, crate_version);
    for host in ["darwin-arm64", "linux-arm64", "linux-x64"] {
        let program = pinned(
            "package.json",
            "optionalDependencies",
            &format!("@llmlint/cli-{host}"),
        );
        assert_eq!(&program, crate_version, "{host}");
    }
}

/// Nx and npx put `node_modules/.bin` first on PATH, where a launcher of these would
/// stand in for the llmlint `just setup-llmlint` installs and the onevcs a release does.
#[test]
fn the_install_puts_none_of_the_programs_the_journeys_run_on_a_path() {
    let bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("node_modules/.bin");
    assert!(bin.join("nx").exists(), "the workspace is installed");
    for name in ["llmlint", "llmlint-test", "oneharness", "onevcs"] {
        assert!(!bin.join(name).exists(), "{name} is on every task's PATH");
    }
}

#[test]
fn a_question_the_route_cannot_take_is_refused_in_the_error_contract() {
    let server = world(&json!({})).serve(&[]);
    for query in [
        "",
        "?session=",
        "?session=../../elsewhere",
        "?session=a&session=b",
        "?session=a&when=now",
    ] {
        let path = format!("/api/v2/runs/{RUN}/llmlint{query}");
        let response = http::get(server.address, &path);
        assert_eq!(response.status, 422, "{path}: {}", response.body);
        assert_eq!(
            response.json()["error"]["code"],
            "invalid_request",
            "{path}"
        );
    }
    let absent = http::get(server.address, "/api/v2/runs/no-such-run/llmlint?session=a");
    assert_eq!(absent.status, 404);
    assert_eq!(absent.json()["error"]["code"], "run_not_found");
}

#[test]
fn the_mounted_routes_remove_nothing() {
    let world = world(&json!({
        "lints": [lint("kept", 1)],
        "suites": [{ "id": "rules", "run": RUN, "node": "build", "repository": "acme/shop" }],
    }));
    let server = world.serve(&[]);
    for (prune, listed) in [
        ("/api/v2/llmlint/prune", "/api/v2/llmlint/runs"),
        (
            "/api/v2/llmlint/tests/prune",
            "/api/v2/llmlint/tests/suites",
        ),
    ] {
        let refused = http::post(
            server.address,
            prune,
            &json!({ "keep": 0, "apply": true }).to_string(),
        );
        assert_eq!(refused.status, 403, "{prune}: {}", refused.body);
        assert_eq!(refused.json()["error"]["code"], "removal-refused");
        assert_eq!(get(&server, listed)["total"], 1, "{listed}");
    }
}

#[test]
fn with_no_llmlint_test_the_rest_answers_and_its_routes_are_not_there() {
    let world = world(&json!({ "lints": [lint("alone", 1)] }));
    let absent = world.workspace.path().join("nowhere").display().to_string();
    let server = world.serve(&[("LLMLINT_UI_LLMLINT_TEST", &absent)]);
    assert_eq!(get(&server, "/api/v2/llmlint/tests")["state"], "absent");
    let suites = http::get(server.address, "/api/v2/llmlint/tests/suites");
    assert_eq!(suites.status, 404, "{}", suites.body);
    assert_eq!(get(&server, "/api/v2/llmlint/runs")["total"], 1);
    let [session] = &sessions(&server, "llmlint")[..] else {
        panic!("one judge session");
    };
    assert_eq!(result(&server, session)["state"], "recorded");
}

/// The llmlint plugin entry named `archive`, run with `options` after its documents.
fn plugin(tool: &str, options: &[&str]) -> Value {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/llmlint-discovery")
        .join(tool)
        .join("tests/discovery-plugin");
    let mut command = vec![
        json!(node_binary()),
        json!(folder.join("plugin.mjs")),
        json!(folder.join("documents")),
    ];
    command.extend(options.iter().map(|option| json!(option)));
    json!([{ "name": "archive", "command": command }])
}

/// Ask `path` until its `archive` source stands as `state`: a plugin is asked behind an
/// answer, never by the answer itself.
fn once_archive_is(server: &Serving, path: &str, state: &str) -> Value {
    let until = Instant::now() + REFRESHED;
    loop {
        let answer = get(server, path);
        let stands = answer["discovery"]
            .as_array()
            .expect("its sources")
            .iter()
            .any(|source| source["name"] == "archive" && source["state"] == state);
        if stands {
            return answer;
        }
        assert!(Instant::now() < until, "{path}: {}", answer["discovery"]);
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_run_a_plugin_gives_names_its_source_and_is_never_matched_to_a_session_here() {
    let world = world(&json!({ "lints": [lint("here", 1)], "workers": [
        { "run": RUN, "node": "build", "role": "worker" },
    ] }));
    let here = world.facts["runs"]["here"].clone();
    // The worker's own session, named by every run another machine gives.
    let pointers = world
        .workspace
        .path()
        .join(fixture_run::RUNS_DIR)
        .join(RUN)
        .join("oneharness-sessions.jsonl");
    let named: Vec<String> = std::fs::read_to_string(&pointers)
        .expect("the pointer file")
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).expect("a pointer"))
        .filter(|pointer| pointer["labels"]["role"] == "worker")
        .map(|pointer| {
            pointer["history_session"]
                .as_str()
                .expect("a name")
                .to_owned()
        })
        .collect();
    let hostile = ["--path", "/etc/hostname", "--session", &named[0]];
    let (runs, suites) = (
        plugin("", &hostile).to_string(),
        plugin("llmlint-test", &hostile).to_string(),
    );
    let server = world.serve(&[
        ("LLMLINT_HISTORY_DISCOVERY", &runs),
        ("LLMLINT_TEST_HISTORY__DISCOVERY", &suites),
    ]);
    for path in [
        "/api/v2/llmlint/runs?since=2026-01-01",
        "/api/v2/llmlint/tests/suites?since=2026-01-01",
    ] {
        let listed = once_archive_is(&server, path, "ok");
        let theirs = listed["rows"]
            .as_array()
            .expect("rows")
            .iter()
            .filter(|row| row["discovered_by"] == "archive")
            .count();
        assert!(theirs > 0, "{path}: {listed}");
    }
    let answer = result(&server, &named[0]);
    assert_eq!(answer["state"], "not-recorded", "{answer}");
    assert!(answer.get("run").is_none());
    let [judge] = &sessions(&server, "llmlint")[..] else {
        panic!("one judge session");
    };
    assert_eq!(result(&server, judge)["run"]["id"], here);
}

/// What a plugin told to `--log` wrote there, once `said` is true of it.
#[cfg(unix)]
fn logged(log: &Path, said: impl Fn(&[Value]) -> bool) -> Vec<Value> {
    let until = Instant::now() + REFRESHED;
    loop {
        let text = std::fs::read_to_string(log).unwrap_or_default();
        // A line still being written is no line yet.
        let lines: Vec<Value> = text
            .split_inclusive('\n')
            .filter(|line| line.ends_with('\n'))
            .map(|line| serde_json::from_str(line).expect("a line of the plugin's log"))
            .collect();
        if said(&lines) {
            return lines;
        }
        assert!(Instant::now() < until, "{}: {lines:?}", log.display());
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The processes a plugin's log says it never answers in: itself, and one it started.
#[cfg(unix)]
fn hanging(log: &[Value]) -> Vec<i32> {
    log.iter()
        .filter_map(|line| line["hanging"].as_array())
        .flatten()
        .map(|pid| i32::try_from(pid.as_i64().expect("a pid")).expect("a pid fits in an i32"))
        .collect()
}

#[cfg(unix)]
fn is_running(pid: i32) -> bool {
    // SAFETY: signal 0 only asks whether the process is there.
    unsafe { libc::kill(pid, 0) == 0 }
}

/// Ask the server to stop, and hold it to ending by itself with every process of `pids`.
#[cfg(unix)]
fn ends_with(server: Serving, pids: &[i32]) {
    assert!(!pids.is_empty() && pids.iter().all(|pid| is_running(*pid)));
    let status = server.stop_on(Stop::Terminate);
    assert_eq!(status.code(), Some(0));
    // Ended before the server went; what is left is for the system to reap them.
    let until = Instant::now() + REFRESHED;
    while let Some(pid) = pids.iter().find(|pid| is_running(**pid)) {
        assert!(Instant::now() < until, "{pid} outlived the server");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn a_plugin_that_never_answers_holds_up_no_answer_and_ends_with_the_server() {
    let world = world(&json!({ "lints": [lint("here", 1)] }));
    let logs = ["runs.log", "suites.log"].map(|name| world.workspace.path().join(name));
    let [runs, suites] = [("", &logs[0]), ("llmlint-test", &logs[1])].map(|(tool, log)| {
        let log = log.to_str().expect("a UTF-8 path");
        plugin(tool, &["--as", "hang", "--log", log]).to_string()
    });
    let server = world.serve(&[
        ("LLMLINT_HISTORY_DISCOVERY", &runs),
        ("LLMLINT_TEST_HISTORY__DISCOVERY", &suites),
    ]);
    let [judge] = &sessions(&server, "llmlint")[..] else {
        panic!("one judge session");
    };
    let started = Instant::now();
    assert_eq!(get(&server, "/api/v2/llmlint/runs")["total"], 1);
    assert_eq!(get(&server, "/api/v2/llmlint/tests/suites")["total"], 0);
    assert_eq!(result(&server, judge)["state"], "recorded");
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "an answer waited {:?} for a plugin that has two minutes",
        started.elapsed()
    );
    // Both run behind the answers, so the server stops with no request open.
    #[cfg(unix)]
    {
        let asked = logs.map(|log| logged(&log, |log| !hanging(log).is_empty()));
        ends_with(server, &hanging(&asked.concat()));
    }
}

/// The diff of a plugin's run is read from the plugin while its request is open, by this
/// server for llmlint's and by llmlint-test for a case's.
#[cfg(unix)]
#[test]
fn a_stop_ends_the_plugins_that_open_requests_wait_for() {
    let world = world(&json!({}));
    let logs = ["runs.log", "suites.log"].map(|name| world.workspace.path().join(name));
    let [runs, suites] = [("", &logs[0]), ("llmlint-test", &logs[1])].map(|(tool, log)| {
        let log = log.to_str().expect("a UTF-8 path");
        // Its runs are given, and the text behind one never is.
        plugin(tool, &["--as", "hang-after-first", "--log", log]).to_string()
    });
    let server = world.serve(&[
        ("LLMLINT_HISTORY_DISCOVERY", &runs),
        ("LLMLINT_TEST_HISTORY__DISCOVERY", &suites),
    ]);
    once_archive_is(&server, "/api/v2/llmlint/runs?since=2026-01-01", "ok");
    once_archive_is(
        &server,
        "/api/v2/llmlint/tests/suites?since=2026-01-01",
        "ok",
    );
    let open = [
        "/api/v2/llmlint/diff?run=20260603T101112Z-0a1b2c3d-00112233445566778899aabb",
        "/api/v2/llmlint/tests/diff?suite=20260605T140000Z-0b1c2d3e-ffeeddccbbaa998877665544&case=split",
    ]
    .map(|path| {
        let mut asking = TcpStream::connect(server.address).expect("connect");
        write!(
            asking,
            "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
        )
        .expect("send the request");
        asking
    });
    let mut pids = Vec::new();
    for log in &logs {
        let is_read = |line: &&Value| line["request"]["request"] == "read";
        // Every start but the first hangs, and says in which processes.
        let asked = logged(log, |log| {
            let starts = log
                .iter()
                .filter(|line| line["request"].is_object())
                .count();
            log.iter().any(|line| is_read(&line)) && hanging(log).len() == 2 * (starts - 1)
        });
        pids.extend(hanging(&asked));
    }
    ends_with(server, &pids);
    for mut asking in open {
        let mut answer = String::new();
        asking.read_to_string(&mut answer).expect("a whole answer");
        assert!(answer.starts_with("HTTP/1.1 "), "{answer}");
    }
}

/// The lock's packages named `name`, as `(version, source)`.
fn locked(name: &str) -> Vec<(String, String)> {
    let lock: toml::Table =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.lock"))
            .expect("Cargo.lock")
            .parse()
            .expect("TOML");
    lock["package"]
        .as_array()
        .expect("packages")
        .iter()
        .filter(|package| package["name"].as_str() == Some(name))
        .map(|package| {
            let text = |key: &str| {
                package
                    .get(key)
                    .and_then(toml::Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            };
            (text("version"), text("source"))
        })
        .collect()
}

/// What in the lock depends on `name` at `version`, spelled as the lock spells a
/// dependency on one of several versions.
fn dependents(name: &str, version: &str) -> Vec<String> {
    let lock: toml::Table =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.lock"))
            .expect("Cargo.lock")
            .parse()
            .expect("TOML");
    lock["package"]
        .as_array()
        .expect("packages")
        .iter()
        .filter(|package| {
            package
                .get("dependencies")
                .and_then(toml::Value::as_array)
                .is_some_and(|needs| {
                    needs
                        .iter()
                        .any(|need| need.as_str() == Some(&format!("{name} {version}")))
                })
        })
        .map(|package| package["name"].as_str().expect("a name").to_owned())
        .collect()
}

/// The router links no onevcs and no llmlint-test: cargo refuses a build with two of
/// the libgit2 an onevcs carries, so one it brought would keep it out of this server.
/// The one onevcs beside the engine's was here before it, and is its provider's alone.
#[test]
fn the_lock_holds_the_engines_onevcs_and_only_onebudgetspecs_provider_brings_another() {
    let engine = onevcs_the_engine_links();
    let (engines, others): (Vec<_>, Vec<_>) = locked("onevcs")
        .into_iter()
        .partition(|(version, _)| *version == engine);
    assert_eq!(engines.len(), 1);
    for (version, _) in &others {
        assert_eq!(
            dependents("onevcs", version),
            ["onebudgetspec-plugin-onevcs"],
            "onevcs {version}"
        );
    }
    assert_eq!(locked("libgit2-sys").len(), 1);
    assert_eq!(locked("llmlint-test"), []);
    for released in ["llmlint", "llmlint-ui"] {
        let [(_, source)] = &locked(released)[..] else {
            panic!("one {released}");
        };
        assert_eq!(
            source, "registry+https://github.com/rust-lang/crates.io-index",
            "{released}"
        );
    }
}

/// The onevcs version `onepipeline` depends on in the lock.
fn onevcs_the_engine_links() -> String {
    let versions = locked("onevcs");
    if let [(only, _)] = &versions[..] {
        return only.clone();
    }
    versions
        .into_iter()
        .map(|(version, _)| version)
        .find(|version| {
            dependents("onevcs", version)
                .iter()
                .any(|dependent| dependent == "onepipeline")
        })
        .expect("the engine links an onevcs")
}

#[test]
fn the_mounted_answers_link_a_run_to_its_commit_or_say_which_onevcs_links_need() {
    let spec = json!({ "suites": [], "lints": [lint("linked", 1)] });
    let linked = world(&spec);
    let onevcs = linked.fact("onevcs");
    let server = linked.serve(&[("LLMLINT_UI_ONEVCS", &onevcs)]);
    let until = Instant::now() + REFRESHED;
    // An answer goes out before its links are all made.
    let base = loop {
        let listed = get(&server, "/api/v2/llmlint/runs");
        if let Some(url) = listed["rows"][0]["diff"]["base_url"].as_str() {
            break url.to_owned();
        }
        assert!(Instant::now() < until, "{listed}");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert!(
        base.starts_with("https://github.com/acme/shop/commit/"),
        "{base}"
    );

    let unlinked = world(&spec);
    let old = unlinked.fact("onevcs_before_link");
    let server = unlinked.serve(&[("LLMLINT_UI_ONEVCS", &old)]);
    let listed = get(&server, "/api/v2/llmlint/runs");
    assert_eq!(listed["total"], 1);
    let until = Instant::now() + REFRESHED;
    let links = loop {
        let links = get(&server, "/api/v2/llmlint/links");
        if links["state"] == "unavailable" {
            break links;
        }
        assert!(Instant::now() < until, "{links}");
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(links["found"], "0.79.1", "{links}");
    assert_eq!(links["needs"], "0.80.0", "{links}");
}

/// The env var that rewrites the goldens from what the server actually served.
const UPDATE: &str = "UPDATE_CONTRACT_FIXTURES";

/// Everything of `value` a run of the tools decides anew, replaced by what a golden
/// holds: ids, instants, commits, and the workspace's own path.
fn pinned(value: &mut Value, workspace: &str) {
    match value {
        Value::Object(members) => {
            for (key, member) in members.iter_mut() {
                match (key.as_str(), &member) {
                    ("observed_at" | "timestamp" | "last_run", Value::String(_)) => {
                        *member = json!("2026-08-07T12:00:00Z");
                    }
                    ("base" | "head" | "ref", Value::String(_)) => {
                        *member = json!("a".repeat(40));
                    }
                    ("id", Value::String(id)) if id.starts_with("202") => {
                        *member = json!("20260807T120000Z-0a1b2c3d-00112233445566778899aabb");
                    }
                    ("session", Value::String(_)) => {
                        *member = json!("evaluate-each-rule-against-the-target-20260807T120000Z-1");
                    }
                    ("history_ids", _) => {
                        *member = json!(["01a00d0f-c094-7660-b26c-8a53baaf9c3b"]);
                    }
                    _ => pinned(member, workspace),
                }
            }
        }
        Value::Array(values) => values.iter_mut().for_each(|value| pinned(value, workspace)),
        Value::String(text) => {
            *text = text
                .replace(workspace, "/srv/workspace")
                .replace(&workspace.replace(['/', '.'], "-")[1..], "srv-workspace");
        }
        _ => {}
    }
}

#[test]
fn the_llmlint_routes_serve_what_their_goldens_pin() {
    let world = world(&json!({ "lints": [lint("golden", 1)] }));
    let workspace = std::fs::canonicalize(world.workspace.path())
        .expect("the workspace")
        .display()
        .to_string();
    let server = world.serve(&[]);
    let [session] = &sessions(&server, "llmlint")[..] else {
        panic!("one judge session");
    };
    for (served, fixture) in [
        (result(&server, session), "run-llmlint.json"),
        (
            get(&server, "/api/v2/llmlint/overview"),
            "llmlint-overview.json",
        ),
    ] {
        let mut served = served;
        pinned(&mut served, &workspace);
        let text = format!(
            "{}\n",
            serde_json::to_string_pretty(&served).expect("serialize")
        );
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(fixture);
        if std::env::var_os(UPDATE).is_some() {
            std::fs::write(&path, &text).expect("write the golden");
        }
        let held = std::fs::read_to_string(&path).expect("the golden");
        assert_eq!(text, held, "{fixture}: rewrite it with {UPDATE}=1");
    }
}
