//! End-to-end journeys: the compiled binary and the committed npm launcher,
//! driven the way a user drives them.
//!
//! Nothing here is stubbed. `baseline` serves one runs root through the binary
//! this branch forked from and through this one, comparing what each answered;
//! `ensure_baseline` drives the recipe that provisions the first of those two;
//! `cost` counts what the real binary asks the kernel for while it serves, which
//! is how the bounds on what a read costs are held; `cli` spawns the real binary
//! as a subprocess and
//! asserts on its exit code, stdout, and stderr; `server` starts that binary on
//! a real port over a directory the onepipeline SDK itself writes and reads the
//! bytes it serves; `budgets` does so over onebudgetspec's own histories, asked
//! for through its provider protocol; `llmlint` does so over histories the released
//! llmlint and llmlint-test recorded; `linked_report` builds that binary with `cargo auditable`
//! and reads back the dependency record it embedded, and serves a run the
//! linked engine drove; `packaging` assembles the real npm packages with
//! `scripts/npm-build.mjs` and runs the real launcher under node, resolving the
//! platform package through node's own resolution, and refuses under the real
//! node release `ensure_node_without_execve` provisions; `judged_tier` runs the
//! gate's own llmlint recipe through the real Nx and the installed llmlint over
//! a real git repository, `deps_audit` runs the supply-chain audit's blocking
//! and informational halves through their recipes over a real crate and the real
//! cargo-deny, offline, `release_status` runs
//! the release's demotion step over a real GitHub Release's notes,
//! `semver_check` runs the reading the release takes of this crate's public
//! surface, `release_probe` runs the probe a consumer waiting on a release of
//! this repository asks, `nx_affected` asks the affected tier's own selection
//! what a committed change would run, `ci_tier` runs the step that tells a CI
//! build which tier of the gate it owes beside the workflow wiring that obeys
//! it, `ensure_sibling` runs the recipe
//! the gate provisions the sibling CLI with, plus the task graph Nx itself builds
//! for `test`, `linux_wheel` runs the one Linux wheel build both workflows share
//! up to the container it hands that build to, `workspace_install` runs the
//! script every recipe installs the TypeScript workspace through over a fresh
//! copy of this checkout, and `ui` starts the binary with `--ui` and reads the browser view
//! it serves beside the API against the bundle it embedded.
//!
//! What is under test in every one of them is the real script, recipe or binary,
//! over a real tree. Where a journey cannot let one of them reach a program for
//! real — because it bills a model call, rewrites a public Release, or compiles a
//! second CLI — the module that does so names it in its own header, beside the
//! directive that permits it and the reason it is the narrowest cut available.

mod baseline;
mod baseline_reuse;
mod budgets;
mod ci_jobs;
mod ci_tier;
mod cli;
mod conversation_items;
mod cost;
// llmlint: ignore[expensive_tests_stay_behind_their_own_edge] measured, not assumed: 30 journeys in 4.5 s under nextest (10.2 s on one thread), the slowest 3.8 s, offline over a fixture advisory database and vendored crates, against 11.5 s for `nx_affected` already in this tier. Everything they exercise (`scripts/deps-audit.mjs`, the justfile's recipes, `deny.toml`, their fixtures) is keyed to the repo-tooling tier already, so an edge of their own would be a tier project for one script.
mod deps_audit;
mod deps_audit_toolchain;
mod ensure_baseline;
mod ensure_node_without_execve;
mod ensure_sibling;
mod file_changes;
mod human_items;
mod judge_conversation;
mod judged_tier;
mod launching_session;
mod linked_report;
mod live;
#[cfg(unix)]
mod llmlint;
// llmlint: ignore-block[e2e_not_mocked] the real `docker run` is a manylinux
// image compiling the whole release binary, minutes per target, which ci.yml's
// `test-linux` runs for real (its `wheel-smoke` target) — then installs and
// smoke-tests — on every pull request that reaches the crate. The module stands in for `docker` and the image's tools
// at the PATH boundary only, and drives the real recipe and script.
// llmlint: ignore-block[tests_mirror_real_usage] the same substitution read by
// the other rule that names it: with the runtime stood in for, what the script
// asked it to run is the only place the image and prerequisites can be read, and
// every journey still drives `just wheel-linux` and asserts on its exit and
// stderr. The module header states both reasons in full.
// llmlint: ignore[expensive_tests_stay_behind_their_own_edge] nothing in this suite is expensive: it never starts Docker or compiles anything, and all of it runs in well under a second (17 journeys, 0.11s under nextest). The expensive half — the real build in the manylinux image — is already behind an edge of its own: `just wheel-linux`, run by the crate's `wheel-smoke` target (ci.yml's `test-linux`) and never by `test`.
mod linux_wheel;
// llmlint: ignore-end[tests_mirror_real_usage]
// llmlint: ignore-end[e2e_not_mocked]
mod nx_affected;
mod nx_worker_startup;
mod packaging;
mod plan_outputs;
mod release_probe;
mod release_status;
mod request_trace;
mod semver_check;
mod server;
mod surface_records;
mod transcripts;
mod turn_times;
mod ui;
mod workspace_install;

#[path = "../support/answered.rs"]
mod answered;
#[path = "../support/budget_corpus.rs"]
mod budget_corpus;
#[path = "../support/budget_host.rs"]
mod budget_host;
#[path = "../support/cost.rs"]
mod cost_support;
#[path = "../support/fixture_run.rs"]
mod fixture_run;
#[path = "../support/harness_history.rs"]
mod harness_history;
#[path = "../support/http.rs"]
mod http;
#[path = "../support/journal_schema.rs"]
mod journal_schema;
#[path = "../support/launching_sessions.rs"]
mod launching_sessions;
#[path = "../support/listings.rs"]
mod listings;
#[path = "../support/live_journal.rs"]
mod live_journal;
#[path = "../support/llmlint_host.rs"]
mod llmlint_host;
#[path = "../support/plan_outputs.rs"]
mod plan_outputs_support;
#[path = "../support/release_declaration.rs"]
mod release_declaration;
#[path = "../support/scratch_repo.rs"]
mod scratch_repo;
#[path = "../support/sealed_run.rs"]
mod sealed_run;
#[path = "../support/serving.rs"]
mod serving;
#[path = "../support/sibling.rs"]
mod sibling;
#[path = "../support/stub_bin.rs"]
mod stub_bin;
#[path = "../support/timeline_schema.rs"]
mod timeline_schema;
#[cfg(target_os = "linux")]
#[path = "../support/workflow.rs"]
mod workflow;
#[cfg(unix)]
#[path = "../support/workspace_copy.rs"]
mod workspace_copy;

#[cfg(unix)]
#[path = "../support/github_board.rs"]
mod github_board;
#[cfg(unix)]
#[path = "../support/linear_workspace.rs"]
mod linear_workspace;
