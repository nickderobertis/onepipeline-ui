//! ci.yml's four jobs as their recipes run them: `just ci-lint`,
//! `ci-test-linux`, `ci-test-windows` and `ci-test-macos`, over a scratch copy of
//! this workspace with a committed change, asked what they select and made to
//! run it.
//!
//! What a pull request pays for, and on which runner, is decided by these four
//! selections, and a mistake in one is silent in the direction of passing: a
//! target a job never selects is a check that never ran. So each journey commits
//! a change, drives the real recipe through the real Nx, and reads the recipe's
//! own output — its `ci-job: <job> runs N task(s): ...` line and Nx's `nx run`
//! line for every task that ran.
//!
//! Two programs are stood in for, in the journey that runs tasks: `cargo` and
//! `docker`, which refuse. The crate's targets are minutes of compiling each in a
//! fresh copy — the wheel's inside a manylinux image — and a refusing toolchain
//! is also what makes a selected target fail, which is the half of the contract
//! a passing run cannot show. The TypeScript targets the same run selects run
//! for real, which is what shows which tasks ran. The sibling CLI's releases are
//! an empty local mirror, so provisioning it asks no network either.
//!
//! The Windows and macOS recipes are driven on this host too: their selection
//! through `--plan`, which prints the tasks and runs none, and their run with
//! the same refusing `cargo`.
#![cfg(unix)]

use std::collections::BTreeSet;
use std::fs;
use std::process::{Command, Output};

use crate::stub_bin;
use crate::workspace_copy::Workspace;

/// The variable a push build names its base commit with.
const BASE_SHA: &str = "ONEPIPELINE_UI_NX_BASE_SHA";

/// The one project the committed change reaches directly: a shared package
/// nothing but the browser view imports.
const CHANGED: &str = "packages/timeline-categories/src/index.ts";
const CHANGED_PROJECT: &str = "timeline-categories";

/// Packages the change does not reach: neither imports the changed one, and no
/// `implicitDependencies` joins them to it.
const UNREACHED: [&str; 3] = ["dag-layout", "telemetry-client", "pool-maintenance"];

/// The change the journey that runs tasks commits: a file of the crate's root
/// project that no tier reads (`cargo deny`'s policy), so what runs is the
/// crate's targets and the browser view's that depend on it.
const RUN_CHANGED: &str = "deny.toml";
const RUN_UNREACHED: [&str; 3] = ["dag-layout", "telemetry-client", "timeline-categories"];

/// Strip the terminal colours Nx writes even to a pipe.
fn plain(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for next in chars.by_ref() {
                if next.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// A recipe's run: its exit, and its stdout and stderr together, as a CI log
/// shows them.
struct Run {
    output: Output,
    log: String,
}

impl Run {
    /// The tasks the recipe said it selects, from its own first line.
    fn selected(&self, job: &str) -> BTreeSet<String> {
        let prefix = format!("ci-job: {job} runs ");
        let line = self
            .log
            .lines()
            .find(|line| line.starts_with(&prefix))
            .unwrap_or_else(|| panic!("the recipe did not say what {job} runs:\n{}", self.log));
        let (_, tasks) = line
            .split_once(": ")
            .and_then(|(_, rest)| rest.split_once(": "))
            .expect("a task list");
        tasks
            .split_whitespace()
            .filter(|task| *task != "none")
            .map(str::to_owned)
            .collect()
    }

    /// The tasks Nx says it ran, from its `> nx run <task>` lines.
    fn ran(&self) -> BTreeSet<String> {
        self.log
            .lines()
            .filter_map(|line| line.trim().strip_prefix("> nx run "))
            .map(|task| task.split_whitespace().next().unwrap_or(task).to_owned())
            .collect()
    }
}

/// A scratch workspace with `change` committed on top of its base: a path to
/// touch, or `None` for a commit that changes nothing.
fn workspace(change: Option<&str>) -> Workspace {
    let workspace = Workspace::for_selection();
    // Cached workflow-contract tests key the real Git baseline, just as CI does.
    workspace.git(&["update-ref", "refs/remotes/origin/main", &workspace.base]);
    match change {
        Some(path) => {
            workspace.change(path);
        }
        None => {
            workspace.git(&[
                "commit",
                "--quiet",
                "--no-verify",
                "--allow-empty",
                "-m",
                "nothing",
            ]);
        }
    }
    workspace
}

/// Run `just <recipe> <arguments>` in the workspace the way a push build does —
/// scoped against the base commit — with nothing else from the host running the
/// suite deciding its selection, and with `cargo` and `docker` refusing when
/// `refuse_toolchain`.
fn recipe(workspace: &Workspace, recipe: &str, arguments: &[&str], refuse_toolchain: bool) -> Run {
    let mut command = Command::new("just");
    command
        .arg(recipe)
        .args(arguments)
        .current_dir(workspace.root());
    for (name, _) in std::env::vars_os() {
        let name = name.to_string_lossy();
        if name.starts_with("NX_")
            || name.starts_with("GITHUB_")
            || ["CI", "ONEPIPELINE_UI_NX_BASE_REF", BASE_SHA].contains(&name.as_ref())
        {
            command.env_remove(name.as_ref());
        }
    }
    command
        .env("CI", "true")
        .env(BASE_SHA, &workspace.base)
        .env("NX_DAEMON", "false")
        .env("NO_COLOR", "1");
    let mirror = workspace.dir.path().join("no-releases");
    fs::create_dir_all(&mirror).expect("the empty release mirror");
    command.env("ONEPIPELINE_UI_SIBLING_RELEASES", &mirror);
    if refuse_toolchain {
        // A real bootstrap failure prevents this orchestration journey from
        // recursively running the cache-contract suite it selects. The directory
        // is occupied by a file, as the bootstrap recovery journey also proves.
        fs::create_dir_all(workspace.root().join(".tools")).expect("tool directory");
        fs::write(
            workspace.root().join(".tools/op-nx-cache"),
            "unavailable tool cache",
        )
        .expect("blocked sidecar cache");
        command.env("CI_JOBS_REAL_CARGO", env!("CARGO"));
        let stand_ins = workspace.dir.path().join("refusing-toolchain");
        // llmlint: ignore-block[e2e_not_mocked] the stand-ins are for `cargo` and
        // `docker`, below the layer under test: the recipe, its Nx selection and
        // every TypeScript target it runs are real, and the refusal is what makes
        // a selected target fail — the module header gives both reasons.
        stub_bin::install(
            &stand_ins,
            "docker",
            "#!/usr/bin/env bash\necho \"docker stand-in: refused $*\" >&2\nexit 1\n",
        );
        let path = stub_bin::install(
            &stand_ins,
            "cargo",
            "#!/usr/bin/env bash\nif [ \"$*\" = --version ] || [ \"$*\" = 'nextest --version' ]; then exec \"$CI_JOBS_REAL_CARGO\" \"$@\"; fi\necho \"cargo stand-in: refused $*\" >&2\nexit 1\n",
        );
        // llmlint: ignore-end[e2e_not_mocked]
        command.env("PATH", path);
    }
    let output = command.output().expect("just is on PATH");
    let log = plain(&output.stdout) + &plain(&output.stderr);
    Run { output, log }
}

fn tasks_of<'a>(tasks: &'a BTreeSet<String>, project: &str) -> Vec<&'a String> {
    tasks
        .iter()
        .filter(|task| task.split_once(':').map(|(p, _)| p) == Some(project))
        .collect()
}

/// What each job's selection owes the changed package, and what it must never
/// select at all on its platform.
fn expectations(job: &str) -> (Vec<&'static str>, Vec<&'static str>) {
    match job {
        // `dag-ui:build` is selected as the view the crate's lints embed; the
        // package's own build is not lint's.
        "lint" => (
            vec!["format-check", "lint", "typecheck"],
            vec![":test", ":check", "timeline-categories:build"],
        ),
        // Formatting, lints and type checks are `lint`'s, over the same set.
        "test-linux" => (
            vec!["test", "build"],
            vec![":format-check", ":lint", ":typecheck"],
        ),
        "test-windows" => (
            vec!["format-check", "lint"],
            vec![
                ":test-baseline",
                ":test-cost",
                ":coverage",
                ":wheel-smoke",
                "e2e:test-isolation",
            ],
        ),
        // `dag-ui:build` is selected as what the tiers' binary embeds; the
        // package's own build and type check are not macOS work.
        "test-macos" => (
            vec!["format-check", "lint"],
            vec![
                ":test-baseline",
                ":test-cost",
                ":coverage",
                ":wheel-smoke",
                "timeline-categories:build",
                "timeline-categories:typecheck",
            ],
        ),
        other => panic!("{other} is not one of the four jobs"),
    }
}

#[test]
fn each_job_selects_the_changed_project_and_its_dependents_and_no_unreached_package() {
    let workspace = workspace(Some(CHANGED));
    for job in ["lint", "test-linux", "test-windows", "test-macos"] {
        let run = recipe(&workspace, &format!("ci-{job}"), &["--plan"], false);
        assert!(
            run.output.status.success(),
            "ci-{job} --plan failed:\n{}",
            run.log
        );
        let selected = run.selected(job);
        let (owed, never) = expectations(job);
        for target in owed {
            let task = format!("{CHANGED_PROJECT}:{target}");
            assert!(
                selected.contains(&task),
                "ci-{job} does not select {task}: {selected:?}"
            );
        }
        // The browser view imports the package, so its tasks are selected too.
        assert!(
            !tasks_of(&selected, "dag-ui").is_empty(),
            "ci-{job} skips a dependent: {selected:?}"
        );
        for project in UNREACHED {
            assert!(
                tasks_of(&selected, project).is_empty(),
                "ci-{job} selects {project}, which the change does not reach: {selected:?}"
            );
        }
        for fragment in never {
            assert!(
                !selected.iter().any(|task| task.contains(fragment)),
                "ci-{job} selects a `{fragment}` task its job does not run: {selected:?}"
            );
        }
        assert!(run.ran().is_empty(), "--plan ran tasks: {:?}", run.ran());
    }
}

/// `test-linux` lists its targets rather than reaching them through `check`,
/// so that it leaves formatting, lints, type checks and docs to `lint`; this holds
/// the list to `check`'s own selection, so a target a project's `check` gains
/// is not silently dropped from the job.
#[test]
fn the_linux_job_runs_what_check_selects_less_what_lint_runs() {
    let workspace = workspace(Some("src/lib.rs"));
    let linux = recipe(&workspace, "ci-test-linux", &["--plan"], false);
    assert!(linux.output.status.success(), "{}", linux.log);
    let output = Command::new("bash")
        .args(["scripts/nx-affected.sh", "-t", "check", "--graph=stdout"])
        .current_dir(workspace.root())
        .env_remove("GITHUB_BASE_REF")
        .env("CI", "true")
        .env(BASE_SHA, &workspace.base)
        .env("NX_DAEMON", "false")
        .output()
        .expect("bash is on PATH");
    assert!(output.status.success(), "{}", plain(&output.stderr));
    let text = plain(&output.stdout);
    let graph: serde_json::Value =
        serde_json::from_str(&text[text.find('{').expect("a graph")..]).expect("a JSON graph");
    let lint_owned = [":format-check", ":lint", ":typecheck", ":doc", ":check"];
    let owed: BTreeSet<String> = graph["tasks"]["tasks"]
        .as_object()
        .expect("a task map")
        .keys()
        .filter(|task| !lint_owned.iter().any(|suffix| task.ends_with(suffix)))
        .cloned()
        .collect();
    let packaging = ["onepipeline-ui:install-smoke", "onepipeline-ui:wheel-smoke"];
    let selected: BTreeSet<String> = linux
        .selected("test-linux")
        .into_iter()
        .filter(|task| !packaging.contains(&task.as_str()))
        .collect();
    // dag-ui-read-latency's timings and journeys are the `budgets` job's
    // (`ci-read-latency`), not test-linux's; the rehearsal still reaches its
    // release compile. Held to that job's own selection, so a task `check`
    // gains is still owed by exactly one of the two.
    let read_latency = recipe(&workspace, "ci-read-latency", &["--plan"], false);
    assert!(read_latency.output.status.success(), "{}", read_latency.log);
    let elsewhere = read_latency.selected("read-latency");
    for task in &elsewhere {
        assert!(
            !selected.contains(task),
            "test-linux runs {task}, which the budgets job runs"
        );
    }
    let owed: BTreeSet<String> = owed.difference(&elsewhere).cloned().collect();
    // Only the project's dependencies remain of it in test-linux: none of its
    // own checks is lost between the two jobs.
    let leftover: Vec<&String> = owed
        .iter()
        .filter(|task| task.starts_with("dag-ui-read-latency:"))
        .filter(|task| !RELEASE_SERVER_TASKS.contains(&task.as_str()))
        .collect();
    assert!(
        leftover.is_empty(),
        "check owes {leftover:?}, which neither job runs"
    );
    assert_eq!(
        selected, owed,
        "test-linux's targets and `check`'s selection less lint's and the budgets job's have parted"
    );
}

/// dag-ui-read-latency's timings, its large-corpus journeys and the budgets over
/// them, which a pull request owes wherever a slower first screen could come
/// from: the project itself, the read API's live and first-screen server code,
/// and the browser view's first-screen and timeline client code. The `budgets`
/// job runs them (`ci-read-latency`), alone on its runner after the four jobs.
const LARGE_RUN_TASKS: [&str; 5] = [
    "dag-ui-read-latency:test",
    "dag-ui-read-latency:budgets",
    "dag-ui-read-latency:test-large",
    "dag-ui-read-latency:test-journeys",
    "dag-ui-read-latency:budgets-large",
];

/// The compile of the two programs that write llmlint's histories.
const HISTORIES: &str = "dag-ui-read-latency:compile-llmlint-histories";

/// What the `budgets` job's timings read that test-linux compiles and hands over:
/// the release server, and the programs that write the timed histories, staged beside it.
const RELEASE_SERVER_TASKS: [&str; 3] = [
    "dag-ui-read-latency:compile-release-server",
    HISTORIES,
    "dag-ui-read-latency:stage-corpus-writer",
];

/// The jobs ci.yml defines: the four a pull request's checks run in and the
/// `budgets` report after them. A large-run tier is not a job of its own.
const CI_JOBS: [&str; 5] = [
    "lint",
    "test-linux",
    "test-windows",
    "test-macos",
    "budgets",
];

/// A change that slows a large run's first screen is caught on the pull request
/// that makes it: the `budgets` job's read-latency step selects the timings,
/// journeys and budgets for every change that reaches the read paths they
/// measure, and on the release pull request's sweep, while test-linux leaves
/// them to it — inside the jobs ci.yml already has, the step itself in `budgets`.
#[test]
fn the_large_run_timings_journeys_and_budgets_run_wherever_the_read_paths_change() {
    let changes = [
        "apps/dag-ui-e2e/read-latency/large-run-workload.json",
        "src/live.rs",
        "src/live/progressive.rs",
        "apps/dag-ui/src/first-screen/FirstScreen.tsx",
        "apps/dag-ui/src/features/timeline/NodeTimelineView.tsx",
    ];

    let leaves_them = |run: &Run, case: &str| {
        let linux = run.selected("test-linux");
        for task in LARGE_RUN_TASKS {
            assert!(!linux.contains(task), "{case}: test-linux runs {task} too");
        }
        for task in RELEASE_SERVER_TASKS {
            assert!(
                linux.contains(task),
                "{case}: test-linux no longer runs {task}, which the timings read: {linux:?}"
            );
        }
    };
    for change in changes {
        let workspace = workspace(Some(change));
        let run = recipe(&workspace, "ci-read-latency", &["--plan"], false);
        assert!(run.output.status.success(), "{change}: {}", run.log);
        let selected = run.selected("read-latency");
        for task in LARGE_RUN_TASKS {
            assert!(
                selected.contains(task),
                "a pull request changing {change} does not run {task}: {selected:?}"
            );
        }
        let linux = recipe(&workspace, "ci-test-linux", &["--plan"], false);
        assert!(linux.output.status.success(), "{change}: {}", linux.log);
        leaves_them(&linux, change);
    }
    // A pull request changing only a first screen's read — the server's heads read
    // and node share, the payloads it builds a first answer from, and the page's
    // first answer and its check — runs the timings and the tests that read holds
    // itself to: the Rust journeys over a long run's first answers, and the unit
    // test and browser journey of the page's check.
    let first_screen = Workspace::for_selection();
    first_screen.git(&["update-ref", "refs/remotes/origin/main", &first_screen.base]);
    for path in [
        "src/live.rs",
        "src/live/history.rs",
        "src/live/first_screen.rs",
        "src/payload.rs",
        "src/payload/live.rs",
        "src/store.rs",
        "apps/dag-ui/src/main.tsx",
        "apps/dag-ui/src/first-screen/check.ts",
    ] {
        first_screen.change(path);
    }
    let run = recipe(&first_screen, "ci-read-latency", &["--plan"], false);
    assert!(run.output.status.success(), "{}", run.log);
    let selected = run.selected("read-latency");
    for task in LARGE_RUN_TASKS {
        assert!(
            selected.contains(task),
            "a pull request changing a first screen's read does not run {task}: {selected:?}"
        );
    }
    let linux = recipe(&first_screen, "ci-test-linux", &["--plan"], false);
    assert!(linux.output.status.success(), "{}", linux.log);
    leaves_them(&linux, "a first screen's read");
    let tests = linux.selected("test-linux");
    for task in ["onepipeline-ui-e2e:test", "dag-ui:test", "dag-ui-e2e:test"] {
        assert!(
            tests.contains(task),
            "a pull request changing a first screen's read does not run {task}: {tests:?}"
        );
    }

    let swept = workspace(None);
    let sweep = recipe(
        &swept,
        "ci-read-latency",
        &["--tier", "broader", "--plan"],
        false,
    );
    assert!(sweep.output.status.success(), "{}", sweep.log);
    let selected = sweep.selected("read-latency");
    for task in LARGE_RUN_TASKS {
        assert!(
            selected.contains(task),
            "the release pull request's sweep does not run {task}: {selected:?}"
        );
    }
    let linux = recipe(
        &swept,
        "ci-test-linux",
        &["--tier", "broader", "--plan"],
        false,
    );
    assert!(linux.output.status.success(), "{}", linux.log);
    leaves_them(&linux, "the release pull request's sweep");
    // A change that reaches no read path pays for none of it.
    let unreached = workspace(Some("pool-maintenance/measure.sh"));
    let none = recipe(&unreached, "ci-read-latency", &["--plan"], false);
    assert!(none.output.status.success(), "{}", none.log);
    assert!(
        none.selected("read-latency").is_empty(),
        "a change no read path reads runs the timings: {}",
        none.log
    );
    let workflow =
        fs::read_to_string(swept.root().join(".github/workflows/ci.yml")).expect("read ci.yml");
    let workflow: serde_json::Value = serde_saphyr::from_str(&workflow).expect("ci.yml is YAML");
    let jobs: BTreeSet<&str> = workflow["jobs"]
        .as_object()
        .expect("ci.yml names its jobs")
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        jobs,
        CI_JOBS.into_iter().collect::<BTreeSet<_>>(),
        "ci.yml defines a job beyond the four and the budgets report"
    );
}

#[test]
fn the_jobs_platform_split_is_what_each_selects_for_a_crate_change() {
    let workspace = workspace(Some("src/lib.rs"));
    let plan = |job: &str| {
        let run = recipe(&workspace, &format!("ci-{job}"), &["--plan"], false);
        assert!(
            run.output.status.success(),
            "ci-{job} --plan failed:\n{}",
            run.log
        );
        run.selected(job)
    };
    let linux = plan("test-linux");
    for task in [
        "onepipeline-ui:test",
        "onepipeline-ui:install-smoke",
        "onepipeline-ui:wheel-smoke",
        "onepipeline-ui-coverage:coverage",
        "onepipeline-ui-baseline:test-baseline",
        "onepipeline-ui-cost:test-cost",
        "dag-ui-e2e:test",
        "dag-ui-build-cache:test",
    ] {
        assert!(
            linux.contains(task),
            "test-linux does not select {task}: {linux:?}"
        );
    }
    for job in ["test-windows", "test-macos"] {
        let selected = plan(job);
        for task in [
            "onepipeline-ui:test-quick",
            "onepipeline-ui:install-smoke",
            "onepipeline-ui:lint",
        ] {
            assert!(
                selected.contains(task),
                "{job} does not select {task}: {selected:?}"
            );
        }
        assert!(
            !selected.contains("onepipeline-ui:test"),
            "{job} runs the instrumented tier: {selected:?}"
        );
    }
    assert!(
        plan("test-windows").contains("dag-ui:build"),
        "test-windows skips the browser build"
    );
    let lint = plan("lint");
    for task in [
        "onepipeline-ui:msrv",
        "onepipeline-ui:deps-check",
        "onepipeline-ui:lint",
        "onepipeline-ui:doc",
    ] {
        assert!(lint.contains(task), "lint does not select {task}: {lint:?}");
    }
    // The docs' dependency graph is the check-mode one `lint`'s clippy compiles;
    // test-linux would compile it again for `doc` alone.
    assert!(
        !linux.contains("onepipeline-ui:doc"),
        "test-linux documents the crate, which lint does over clippy's graph: {linux:?}"
    );
}

#[test]
fn a_change_to_nothing_runs_no_task_and_passes() {
    let workspace = workspace(None);
    for job in ["lint", "test-linux", "test-windows", "test-macos"] {
        let run = recipe(&workspace, &format!("ci-{job}"), &[], false);
        assert!(
            run.output.status.success(),
            "ci-{job} failed on an empty change:\n{}",
            run.log
        );
        assert!(
            run.selected(job).is_empty(),
            "ci-{job} selected tasks for nothing:\n{}",
            run.log
        );
        assert!(
            run.ran().is_empty(),
            "ci-{job} ran tasks for nothing: {:?}",
            run.ran()
        );
    }
}

/// A TypeScript task each job selects for the run journey's change, which runs
/// for real while the crate's toolchain refuses: `test-linux` builds the view,
/// the other three lint it.
fn real_task(job: &str) -> &'static str {
    if job == "test-linux" {
        "dag-ui:build"
    } else {
        "dag-ui:lint"
    }
}

/// The one unit test file of the browser view the run journey's copy keeps.
const KEPT_VIEW_TEST: &str = "apps/dag-ui/src/lib/budgetsRoute.test.ts";

/// A scratch workspace whose base has none of the frontend's tests but
/// `KEPT_VIEW_TEST`, with `change` committed on top of it.
///
/// The run journey asks which tasks a job runs, and its frontend targets run for
/// real. Over every spec that was the view's whole unit suite and three lints of
/// every browser journey, half of the journey's 235 CPU-seconds, for tests that
/// `dag-ui:test` and the `lint` job run themselves. Out of the base rather than in
/// the change, so what the change selects is what it selects in this repository.
fn workspace_with_one_frontend_test(change: &str) -> Workspace {
    let mut workspace = Workspace::new();
    let tests = workspace.git(&[
        "ls-files",
        "apps/*.test.ts",
        "apps/*.test.tsx",
        "apps/*.spec.ts",
    ]);
    let dropped: Vec<&str> = tests
        .lines()
        .filter(|path| *path != KEPT_VIEW_TEST)
        .collect();
    assert_eq!(
        dropped.len() + 1,
        tests.lines().count(),
        "{KEPT_VIEW_TEST} is not one of the frontend's tests: {tests}"
    );
    workspace.git(&[&["rm", "--quiet", "--"], dropped.as_slice()].concat());
    workspace.git(&["commit", "--quiet", "--no-verify", "-m", "the base"]);
    workspace.base = workspace.git(&["rev-parse", "HEAD"]);
    workspace.git(&["update-ref", "refs/remotes/origin/main", &workspace.base]);
    workspace.change(change);
    workspace
}

/// Every recipe runs what it selected, nothing of an unreached project, and
/// exits non-zero when a selected target fails — here every crate target, whose
/// toolchain refuses, while the TypeScript targets run for real.
#[test]
fn a_job_runs_what_it_selects_and_a_failing_target_fails_it() {
    let workspace = workspace_with_one_frontend_test(RUN_CHANGED);
    for job in ["lint", "test-windows", "test-macos", "test-linux"] {
        let run = recipe(&workspace, &format!("ci-{job}"), &[], true);
        assert!(
            !run.output.status.success(),
            "ci-{job} passed although its crate targets failed:\n{}",
            run.log
        );
        assert!(
            run.log.contains("cargo stand-in: refused"),
            "ci-{job} never reached cargo:\n{}",
            run.log
        );
        let ran = run.ran();
        let selected = run.selected(job);
        assert!(
            ran.iter().all(|task| selected.contains(task)),
            "ci-{job} ran a task it did not select: ran {ran:?}, selected {selected:?}"
        );
        assert!(
            ran.contains(real_task(job)),
            "ci-{job} did not run {}:\n{}",
            real_task(job),
            run.log
        );
        for project in RUN_UNREACHED {
            assert!(
                tasks_of(&ran, project).is_empty(),
                "ci-{job} ran {project}'s tasks: {ran:?}"
            );
        }
    }
}

/// The release pull request's tier is the sweep: every project, whatever the
/// diff reached, with the host-labelled budgets `just budgets` runs. `lint` and
/// `test-linux` run it between them, split as they split an affected tier, so
/// every task any project's `check` reaches is in one of the two (or in the
/// `budgets` job's read-latency sweep) and the crate is linted and documented
/// once. Its Linux wheel is the release rehearsal's, so `wheel-smoke` does not
/// build it again.
#[test]
fn the_broader_tier_sweeps_every_project_with_the_budgets() {
    let workspace = workspace(None);
    let sweep = |job: &str| {
        let run = recipe(
            &workspace,
            &format!("ci-{job}"),
            &["--tier", "broader", "--plan"],
            false,
        );
        assert!(
            run.output.status.success(),
            "{job}'s broader plan failed:\n{}",
            run.log
        );
        assert!(run.ran().is_empty(), "--plan ran tasks: {:?}", run.ran());
        run.selected(job)
    };
    let selected = sweep("test-linux");
    let lint = sweep("lint");
    for task in [
        "telemetry-client:test",
        "pool-maintenance:budgets-host",
        "github-workflows:budgets",
        "dag-ui-build-cache:test",
        "onepipeline-ui:install-smoke",
        "onepipeline-ui-release:test",
        "onepipeline-ui-coverage:coverage",
    ] {
        assert!(
            selected.contains(task),
            "the sweep does not select {task}: {selected:?}"
        );
    }
    assert!(
        !selected.contains("onepipeline-ui:wheel-smoke"),
        "the sweep builds the release rehearsal's wheel a second time: {selected:?}"
    );
    let compiled_by_lint = [":format-check", ":lint", ":typecheck", ":doc"];
    assert!(
        !selected
            .iter()
            .any(|task| compiled_by_lint.iter().any(|kind| task.ends_with(kind))),
        "test-linux's sweep repeats what lint's sweep of the same pull request runs: {selected:?}"
    );
    let elsewhere = sweep("read-latency");
    let graph = task_graph(&workspace, &["run-many", "-t", "check"]);
    let missed: Vec<&String> = graph["tasks"]["tasks"]
        .as_object()
        .expect("a task map")
        .keys()
        .filter(|task| !task.ends_with(":check"))
        .filter(|task| {
            ![&selected, &lint, &elsewhere]
                .iter()
                .any(|job| job.contains(*task))
        })
        .collect();
    assert!(
        missed.is_empty(),
        "the release pull request's sweep runs none of {missed:?}, which `just check` runs"
    );

    // The measurement seeds its private build tree by copying `target/debug`,
    // which every crate tier, lint and build of this sweep writes. Nx starts a
    // task whose `parallelism` is false only once no other task is running, and
    // starts nothing beside it, so no task of the job is writing that tree while
    // the measurement reads it. Release #910's sweep failed when one was: its
    // copy met a codegen unit the concurrent build had just removed (job
    // 142653245423).
    let graph = task_graph(&workspace, &["run", "pool-maintenance:budgets-host"]);
    assert_eq!(
        graph["tasks"]["tasks"]["pool-maintenance:budgets-host"]["parallelism"],
        serde_json::Value::Bool(false),
        "Nx may run the pool-maintenance measurement beside a build writing the tree it seeds from: {}",
        graph["tasks"]["tasks"]["pool-maintenance:budgets-host"]
    );
}

/// The task graph Nx plans for one invocation of it in this workspace.
fn task_graph(workspace: &Workspace, arguments: &[&str]) -> serde_json::Value {
    let output = Command::new("bash")
        .arg("scripts/nx.sh")
        .args(arguments)
        .arg("--graph=stdout")
        .current_dir(workspace.root())
        .env("NX_DAEMON", "false")
        .env("NO_COLOR", "1")
        .output()
        .expect("bash runs Nx");
    assert!(
        output.status.success(),
        "Nx could not plan {arguments:?}:\n{}",
        plain(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("Nx prints its task graph as JSON")
}

/// Every task `task` waits on in `graph`, directly or through another.
fn waits_on(graph: &serde_json::Value, task: &str) -> BTreeSet<String> {
    let mut reached = BTreeSet::new();
    let mut next = vec![task.to_owned()];
    while let Some(task) = next.pop() {
        for edge in graph["tasks"]["dependencies"][&task]
            .as_array()
            .unwrap_or_else(|| panic!("no dependency list for {task}: {graph}"))
        {
            let edge = edge.as_str().expect("a task id").to_owned();
            if reached.insert(edge.clone()) {
                next.push(edge);
            }
        }
    }
    reached
}

/// The two suites that end a cold job wait only on what they read. Cargo locks
/// the shared build directory for a whole build, so on a cold cache a browser
/// tier whose server queued behind the instrumented suite's compile, and a
/// release rehearsal whose wheel task went on to a debug build, each started 24
/// minutes in and ran the job past its cap (docs/linux-cold-cache-timing.md).
#[test]
fn a_cold_jobs_longest_suites_wait_on_no_build_they_do_not_read() {
    const SERVER: &str = "dag-ui:build-api-server";
    let workspace = workspace(None);
    // Every tier that compiles the crate's tests, read off the commands Nx would
    // run, so a tier added later is held to the same order.
    let linux = task_graph(
        &workspace,
        &["run-many", "-t", "test,test-baseline,test-cost"],
    );
    let compiling: Vec<&String> = linux["tasks"]["tasks"]
        .as_object()
        .expect("a task map")
        .keys()
        .filter(|task| {
            let (project, target) = task.split_once(':').expect("a project:target");
            linux["graph"]["nodes"][project]["data"]["targets"][target]["options"]["command"]
                .as_str()
                .is_some_and(|command| {
                    command.contains("_tier-test") || command.contains("cargo nextest")
                })
        })
        .collect();
    assert!(
        compiling.len() > 10,
        "the crate's tiers were not read off the graph: {compiling:?}"
    );
    for tier in compiling {
        assert!(
            waits_on(&linux, tier).contains(SERVER),
            "{tier} may take cargo's lock before the browser tier's server"
        );
    }
    let rehearsal = task_graph(&workspace, &["run", "onepipeline-ui-release:rehearse"]);
    for unread in [SERVER, HISTORIES] {
        assert!(
            !waits_on(&rehearsal, "onepipeline-ui-release:rehearse").contains(unread),
            "the release rehearsal waits on {unread}, which it does not read: {rehearsal}"
        );
    }
    // What the rehearsal stopped waiting on is still staged for the timings.
    let timings = task_graph(&workspace, &["run", "dag-ui-read-latency:test"]);
    let staged = waits_on(&timings, "dag-ui-read-latency:stage-corpus-writer");
    for built in [
        "dag-ui-read-latency:compile-release-server",
        HISTORIES,
        SERVER,
    ] {
        assert!(
            staged.contains(built),
            "the history writers are staged without {built}: {staged:?}"
        );
    }
}

/// One compile serves every task that reads the release's Linux wheel. Those tasks
/// share a target directory behind a lock, so without this edge the ones that lose
/// the race sleep on it for the whole compile, each holding one of the job's Nx
/// slots away from the tiers waiting to start.
#[test]
fn the_tasks_sharing_the_release_wheel_start_after_its_one_compile() {
    let workspace = workspace(None);
    for task in [
        "onepipeline-ui:wheel-smoke",
        "onepipeline-ui-release:rehearse",
    ] {
        let graph = task_graph(&workspace, &["run", task]);
        let compile = serde_json::json!("dag-ui-read-latency:compile-release-server");
        let edges = graph["tasks"]["dependencies"][task]
            .as_array()
            .unwrap_or_else(|| panic!("no dependency list for {task}: {graph}"));
        assert!(
            edges.contains(&compile),
            "{task} would sleep on the wheel's lock instead of following its compile: {edges:?}"
        );
    }
}

/// A lockfile the checkout no longer matches fails `test-linux` and names what
/// to do, even when the diff selected nothing to run; the other jobs leave that
/// question to it.
#[test]
fn a_lockfile_the_checkout_rewrote_fails_the_linux_job_alone() {
    let workspace = workspace(None);
    let lock = workspace.root().join("Cargo.lock");
    let mut bytes = fs::read(&lock).expect("read Cargo.lock");
    bytes.extend_from_slice(b"\n");
    fs::write(&lock, bytes).expect("rewrite Cargo.lock");

    let linux = recipe(&workspace, "ci-test-linux", &[], false);
    assert!(
        !linux.output.status.success(),
        "a rewritten lockfile passed:\n{}",
        linux.log
    );
    assert!(
        linux.log.contains("a committed lockfile differs") && linux.log.contains("ACTION:"),
        "the failure does not say a lockfile drifted and what to do:\n{}",
        linux.log
    );
    let lint = recipe(&workspace, "ci-lint", &[], false);
    assert!(
        lint.output.status.success(),
        "ci-lint judged the lockfile:\n{}",
        lint.log
    );
}

/// A project graph Nx cannot read stops a job before it runs anything, saying
/// so, rather than leaving it to pass on whatever it could plan.
#[test]
fn a_project_graph_nx_cannot_read_refuses_the_job() {
    let workspace = workspace(None);
    fs::write(
        workspace.root().join("packages/dag-layout/project.json"),
        "{ this is not JSON",
    )
    .expect("break a project definition");
    workspace.git(&[
        "commit",
        "--quiet",
        "--no-verify",
        "-am",
        "a broken project",
    ]);

    for job in ["lint", "test-linux"] {
        let run = recipe(&workspace, &format!("ci-{job}"), &[], false);
        assert!(
            !run.output.status.success(),
            "ci-{job} ran over a broken graph:\n{}",
            run.log
        );
        assert!(
            run.log.contains("Nx could not plan") && run.log.contains("ACTION:"),
            "ci-{job} did not say it could not plan:\n{}",
            run.log
        );
        assert!(run.ran().is_empty(), "ci-{job} ran tasks: {:?}", run.ran());
    }
}

/// The selection is read off a graph whose task map has to be there: a
/// document of any other shape is refused, never read as "nothing selected".
#[test]
fn a_graph_without_a_task_map_is_refused_not_read_as_an_empty_selection() {
    let decode = |document: &str| {
        let mut child = Command::new("node")
            .arg("scripts/ci-job-tasks.mjs")
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("node is on PATH");
        std::io::Write::write_all(child.stdin.as_mut().expect("stdin"), document.as_bytes())
            .expect("hand over the document");
        child.wait_with_output().expect("the decoder ends")
    };
    for (document, says) in [
        ("Nx printed this instead", "no JSON task graph"),
        ("{\"tasks\": {}}", "no task map"),
        ("{\"tasks\": {\"tasks\": []}}", "no task map"),
    ] {
        let output = decode(document);
        assert_eq!(
            output.status.code(),
            Some(1),
            "{document:?} was read as a selection"
        );
        let stderr = plain(&output.stderr);
        assert!(
            stderr.contains(says) && stderr.contains("ACTION:"),
            "{document:?} was refused without saying what to do: {stderr}"
        );
    }
    let output = decode("warming up\n{\"tasks\": {\"tasks\": {\"b:test\": {}, \"a:lint\": {}}}}");
    assert!(output.status.success(), "{}", plain(&output.stderr));
    assert_eq!(plain(&output.stdout), "a:lint b:test");
}

#[test]
fn a_job_or_tier_the_script_does_not_know_is_refused_with_its_usage() {
    let workspace = workspace(None);
    for arguments in [
        &["build"][..],
        &["test-macos", "--tier", "broader"],
        &["test-linux", "--tier", "all"],
    ] {
        let output = Command::new("bash")
            .arg("scripts/ci-job.sh")
            .args(arguments)
            .current_dir(workspace.root())
            .output()
            .expect("bash is on PATH");
        assert_eq!(
            output.status.code(),
            Some(2),
            "{arguments:?} was not refused as usage"
        );
        let stderr = plain(&output.stderr);
        assert!(stderr.contains("ACTION:"), "{arguments:?}: {stderr}");
    }
}
