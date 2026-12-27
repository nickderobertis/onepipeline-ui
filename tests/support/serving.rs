//! A real `onepipeline-api serve` process, on a real port.
//!
//! The journeys that use it drive the compiled binary the way an operator does —
//! spawn it, read the address it says it took, and make requests over a socket.
//! Nothing about the server is constructed in-process, so a change that breaks
//! argument parsing, the runtime, the bind, or the router breaks these.

#![allow(dead_code)] // Each test binary uses the part of the harness it needs.

use std::io::{BufRead, BufReader};
use std::net::SocketAddr;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use tempfile::TempDir;

use crate::fixture_run;
use crate::journal_schema;

/// How long a process asked to stop may take before a journey calls it hung.
///
/// A shutdown here is bounded work — stop accepting, finish the requests in
/// flight, end the open streams — so the number only has to separate "a loaded
/// CI runner" from "never". Generous for the first, and far inside the patience
/// of anything supervising this process: `systemd` waits 90 seconds by default
/// and `docker stop` 10 before they escalate to `SIGKILL`, which is the outcome
/// this bound exists to catch before a release does.
pub const STOP_DEADLINE: Duration = Duration::from_secs(20);

/// The flag that sets how often a server polls its runs root.
pub const POLL_INTERVAL_FLAG: &str = "--poll-interval-ms";

/// How often [`wait_within`] looks. Short enough that the assertion is about the
/// server's shutdown rather than about this poll.
const WAIT_POLL: Duration = Duration::from_millis(10);

/// The variable `onevcs` reads its state root from.
pub const ONEVCS_HOME_ENV: &str = "ONEVCS_HOME";

/// Where under a served workspace that state root is.
pub const ONEVCS_HOME_DIR: &str = "onevcs-home";

/// The two ways a caller asks this process to stop.
///
/// Both mean the same thing to the server, and it installs a handler for each:
/// a supervisor sends the first, a terminal the second. They are a journey's
/// parameter because a server honouring only one of them is killed by whichever
/// it ignored, and that is invisible to a test that only ever sends the other.
#[derive(Debug, Clone, Copy)]
pub enum Stop {
    /// What `systemd`, `docker stop`, and `kill` with no argument send.
    Terminate,
    /// What a terminal sends on Ctrl-C.
    Interrupt,
}

#[cfg(unix)]
impl Stop {
    fn signal(self) -> libc::c_int {
        match self {
            Self::Terminate => libc::SIGTERM,
            Self::Interrupt => libc::SIGINT,
        }
    }
}

/// The variable oneharness's history verbs, and so this server, resolve the
/// history directory from.
pub const HISTORY_DIR_ENV: &str = "ONEHARNESS_HISTORY_DIR";

/// Where in its workspace a server here reads oneharness history from.
pub const HISTORY_DIR: &str = "history";

/// A serving process, stopped when it goes out of scope.
pub struct Serving {
    child: Child,
    /// The address the kernel gave it, read off its own first line of output.
    pub address: SocketAddr,
    /// The workspace holding the runs root it serves and the graph records
    /// beside it, kept alive for as long as it is.
    workspace: TempDir,
    /// What it has said on its own log, when a journey asked for that to be
    /// captured rather than inherited.
    log: Option<Arc<Mutex<String>>>,
    stopped: bool,
    engine_environment: Vec<(std::ffi::OsString, Option<std::ffi::OsString>)>,
    engine_session: Option<String>,
}

impl Serving {
    /// Start a server over a fresh runs root and wait until it names its port.
    ///
    /// `--bind 127.0.0.1:0` asks the kernel for a free port rather than guessing
    /// one, which is what lets these journeys run beside each other — and beside
    /// another checkout doing the same thing.
    pub fn start(build: impl FnOnce(&Path)) -> Self {
        let (workspace, runs) = fixture_run::workspace();
        build(&runs);
        Self::start_in(workspace, &[])
    }

    /// The same, with the server's environment changed.
    ///
    /// What a journey says about that environment is what the engine reads out
    /// of it — the launching session, or how long a run may be quiet before it
    /// reads as parked — so a server can be started in the shape of a
    /// planner's shell.
    pub fn start_with_env(build: impl FnOnce(&Path), environment: &[(&str, &str)]) -> Self {
        let (workspace, runs) = fixture_run::workspace();
        build(&runs);
        Self::start_in(workspace, environment)
    }

    /// The same, acting as `session`: `--session ID` on the command line, which
    /// is the one identity every write the server makes carries.
    pub fn start_as(build: impl FnOnce(&Path), session: &str) -> Self {
        let (workspace, runs) = fixture_run::workspace();
        build(&runs);
        Self::spawn_as(workspace, &[], false, None, Some(session), &[])
    }

    /// The same, acting as `session` in an environment changed by
    /// `environment`.
    pub fn start_as_with_env(
        build: impl FnOnce(&Path),
        session: &str,
        environment: &[(&str, &str)],
    ) -> Self {
        let (workspace, runs) = fixture_run::workspace();
        build(&runs);
        Self::spawn_as(workspace, environment, false, None, Some(session), &[])
    }

    /// The same, with `arguments` after the ones every server here is started
    /// with — `--ui`, and what qualifies it — read off the address it announces
    /// like any other.
    pub fn start_with_args(build: impl FnOnce(&Path), arguments: &[&str]) -> Self {
        let (workspace, runs) = fixture_run::workspace();
        build(&runs);
        Self::spawn_as(workspace, &[], false, None, None, arguments)
    }

    /// The same, in an environment changed by `environment`.
    pub fn start_with_env_and_args(
        build: impl FnOnce(&Path),
        environment: &[(&str, &str)],
        arguments: &[&str],
    ) -> Self {
        let (workspace, runs) = fixture_run::workspace();
        build(&runs);
        Self::spawn_as(workspace, environment, false, None, None, arguments)
    }

    /// The same, acting as `session`, with `arguments` after the ones every
    /// server here is started with.
    pub fn start_as_with_args(
        build: impl FnOnce(&Path),
        session: &str,
        arguments: &[&str],
    ) -> Self {
        let (workspace, runs) = fixture_run::workspace();
        build(&runs);
        Self::spawn_as(workspace, &[], false, None, Some(session), arguments)
    }

    /// The same, served by `binary` rather than the one this suite was built
    /// beside — a build of this crate from another tree, such as one that never
    /// had the browser view to embed.
    pub fn start_binary_with_args(
        binary: &Path,
        build: impl FnOnce(&Path),
        arguments: &[&str],
    ) -> Self {
        let (workspace, runs) = fixture_run::workspace();
        build(&runs);
        Self::spawn_from(binary, workspace, &[], &[], false, None, None, arguments)
    }

    /// The same, served by `binary` acting as `session` over a workspace the
    /// caller already built, in an environment changed by `environment` — an
    /// installed server, whose file a journey can replace while it runs.
    pub fn start_binary_in_as_with_env(
        binary: &Path,
        workspace: TempDir,
        session: &str,
        environment: &[(&str, &str)],
    ) -> Self {
        Self::spawn_from(
            binary,
            workspace,
            environment,
            &[],
            false,
            None,
            Some(session),
            &[],
        )
    }

    /// The same, acting as `session` over a workspace the caller already built.
    pub fn start_in_as(workspace: TempDir, session: &str) -> Self {
        Self::spawn_as(workspace, &[], false, None, Some(session), &[])
    }

    /// The same, in an environment changed by `environment`.
    ///
    /// [`start_as_with_env`](Self::start_as_with_env)'s counterpart for a
    /// workspace the caller already built, which is what a journey holds when
    /// the fixture's own directory is what the environment has to name.
    pub fn start_in_as_with_env(
        workspace: TempDir,
        session: &str,
        environment: &[(&str, &str)],
    ) -> Self {
        Self::spawn_as(workspace, environment, false, None, Some(session), &[])
    }

    /// The same, with every variable `removed` names taken out of the
    /// environment first — for a journey whose server starts processes that read
    /// variables this suite's own dispatch exported, and that must meet none of
    /// them.
    pub fn start_in_as_with_env_removing(
        workspace: TempDir,
        session: &str,
        environment: &[(&str, &str)],
        removed: &[String],
    ) -> Self {
        let binary = assert_cmd::cargo::cargo_bin("onepipeline-api");
        Self::spawn_from(
            &binary,
            workspace,
            environment,
            removed,
            false,
            None,
            Some(session),
            &[],
        )
    }

    /// [`start_in_as_with_env_removing`](Self::start_in_as_with_env_removing),
    /// reading the server's own log, for a journey where what the operator is
    /// told is the behaviour under test.
    pub fn start_in_as_with_env_removing_logged(
        workspace: TempDir,
        session: &str,
        environment: &[(&str, &str)],
        removed: &[String],
    ) -> Self {
        let binary = assert_cmd::cargo::cargo_bin("onepipeline-api");
        Self::spawn_from(
            &binary,
            workspace,
            environment,
            removed,
            true,
            None,
            Some(session),
            &[],
        )
    }

    /// [`start_in_as_with_env_removing`](Self::start_in_as_with_env_removing),
    /// with `arguments` after the ones every server here is started with.
    pub fn start_in_as_with_env_removing_and_args(
        workspace: TempDir,
        session: &str,
        environment: &[(&str, &str)],
        removed: &[String],
        arguments: &[&str],
    ) -> Self {
        let binary = assert_cmd::cargo::cargo_bin("onepipeline-api");
        Self::spawn_from(
            &binary,
            workspace,
            environment,
            removed,
            false,
            None,
            Some(session),
            arguments,
        )
    }

    /// [`start_in_as_with_env_removing`](Self::start_in_as_with_env_removing)'s
    /// unattributed counterpart: a server that acts as nobody.
    pub fn start_in_with_env_removing(
        workspace: TempDir,
        environment: &[(&str, &str)],
        removed: &[String],
    ) -> Self {
        let binary = assert_cmd::cargo::cargo_bin("onepipeline-api");
        Self::spawn_from(
            &binary,
            workspace,
            environment,
            removed,
            false,
            None,
            None,
            &[],
        )
    }

    /// The same, reading the server's own log rather than letting it through to
    /// the terminal.
    ///
    /// For the journeys where what the operator is *told* is part of the
    /// behaviour under test. Inherited otherwise, so a failing journey still
    /// prints the server's own account of what it did.
    pub fn start_with_log(build: impl FnOnce(&Path)) -> Self {
        let (workspace, runs) = fixture_run::workspace();
        build(&runs);
        Self::spawn(workspace, &[], true, None)
    }

    /// Start a server over a workspace the caller already built — one
    /// [`fixture_run::workspace`] laid out, whose runs root is what it serves.
    pub fn start_in(workspace: TempDir, environment: &[(&str, &str)]) -> Self {
        Self::spawn(workspace, environment, false, None)
    }

    /// The same, told nothing about where the graph records are and given
    /// `home` as its home directory instead — the host an operator's own
    /// server runs on, where the engine wrote the records under `HOME` and
    /// nothing set the variable that would name them.
    pub fn start_under_home(workspace: TempDir, home: &Path) -> Self {
        Self::spawn(workspace, &[], false, Some(home))
    }

    fn spawn(
        workspace: TempDir,
        environment: &[(&str, &str)],
        capture: bool,
        home: Option<&Path>,
    ) -> Self {
        Self::spawn_as(workspace, environment, capture, home, None, &[])
    }

    fn spawn_as(
        workspace: TempDir,
        environment: &[(&str, &str)],
        capture: bool,
        home: Option<&Path>,
        session: Option<&str>,
        arguments: &[&str],
    ) -> Self {
        let binary = assert_cmd::cargo::cargo_bin("onepipeline-api");
        Self::spawn_from(
            &binary,
            workspace,
            environment,
            &[],
            capture,
            home,
            session,
            arguments,
        )
    }

    /// Start an unattributed server over a workspace the caller already built,
    /// started in `dir` — the directory the engine discovers the plan store and
    /// the human-items configuration from — in an environment changed by
    /// `environment`.
    pub fn start_in_dir_with_env(
        workspace: TempDir,
        dir: &Path,
        environment: &[(&str, &str)],
    ) -> Self {
        let binary = assert_cmd::cargo::cargo_bin("onepipeline-api");
        Self::spawn_in(
            &binary,
            workspace,
            Some(dir),
            environment,
            &[],
            false,
            None,
            None,
            &[],
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "every way a journey shapes the one process it starts, passed on as given"
    )]
    fn spawn_from(
        binary: &Path,
        workspace: TempDir,
        environment: &[(&str, &str)],
        removed: &[String],
        capture: bool,
        home: Option<&Path>,
        session: Option<&str>,
        arguments: &[&str],
    ) -> Self {
        Self::spawn_in(
            binary,
            workspace,
            None,
            environment,
            removed,
            capture,
            home,
            session,
            arguments,
        )
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "every way a journey shapes the one process it starts, passed on as given"
    )]
    fn spawn_in(
        binary: &Path,
        workspace: TempDir,
        dir: Option<&Path>,
        environment: &[(&str, &str)],
        removed: &[String],
        capture: bool,
        home: Option<&Path>,
        session: Option<&str>,
        arguments: &[&str],
    ) -> Self {
        let runs = workspace.path().join(fixture_run::RUNS_DIR);
        std::fs::create_dir_all(workspace.path().join(ONEVCS_HOME_DIR))
            .expect("an empty onevcs state root");
        let mut command = Command::new(binary);
        if let Some(dir) = dir {
            command.current_dir(dir);
        }
        command
            .arg("serve")
            .arg("--runs-root")
            .arg(&runs)
            .args(["--bind", "127.0.0.1:0"])
            // Unattributed unless the journey says otherwise: this suite runs
            // inside a planner's own dispatch, whose environment names that
            // planner's session, and a server that inherited it would own the
            // planner's runs. A journey that wants a session names one.
            .env_remove(onepipeline_ui::cli::SESSION_ENV)
            // Nor the planner's wake budget, which `unwatched` asks under: a
            // journey that wants one sets it.
            .env_remove(onepipeline::cli::WAKE_BUDGET_ENV)
            // The `onevcs` state root a host shutdown's preserving push and its
            // enumeration of this host's unpublished branches read: this
            // workspace's own, empty, rather than the operator's — a journey
            // that shuts a fixture run down must never push, or list, a branch
            // of the host running it.
            .env(ONEVCS_HOME_ENV, workspace.path().join(ONEVCS_HOME_DIR))
            // Nor the operator's cache, where a server keeps the name it retains
            // each adopted driver from — a link to, or a copy of, the image it
            // runs: this workspace's own, removed with it.
            .env("XDG_CACHE_HOME", workspace.path().join("cache"))
            // Nor the operator's plan-store configuration: the store an adopted
            // driver links reads its user layer under `XDG_CONFIG_HOME`, and a
            // host that declares private sources there has every task the
            // driver could dispatch held on asking them. This workspace's own,
            // where nothing is configured; a journey that wants a user layer
            // names one.
            .env("XDG_CONFIG_HOME", workspace.path().join("config"))
            // Nor what llmlint and llmlint-test recorded on this host, nor any program
            // that adds to it: this workspace's own, empty, and nothing to ask, unless
            // a journey names one.
            .envs(crate::llmlint_host::unasked(workspace.path()))
            // Nor the operator's oneharness history, which the server reads the
            // session that launched a run from: this workspace's own, empty
            // until a journey records a session there ([`HISTORY_DIR`]).
            .env(HISTORY_DIR_ENV, workspace.path().join(HISTORY_DIR))
            // Nor the operator's harnesses: a run's status carries the engine's
            // provider block, which probes every harness it finds on `PATH` —
            // the operator's own subscriptions, for up to a minute each, which
            // ran past a journey's read timeout. A journey that names a `PATH`
            // of its own replaces this one.
            .env("PATH", path_without_harnesses());
        if let Some(session) = session {
            command.args(["--session", session]);
        }
        // Fast enough that a journey asserting on a live append finishes in
        // about a second, and still a real poll of the real runs root. A journey
        // naming its own is one that needs the poll out of its way.
        if !arguments.contains(&POLL_INTERVAL_FLAG) {
            command.args([POLL_INTERVAL_FLAG, "50"]);
        }
        command.args(arguments);
        match home {
            // Where the fixtures keep the graph records the server reads a run's
            // declared members from: the same variable the engine and the
            // sibling CLI read, pointed at this workspace's rather than at the
            // host's own.
            None => command.env(
                onepipeline_ui::store::GRAPH_RECORDS_ENV,
                fixture_run::graph_records_for(&runs),
            ),
            // Or nothing at all, so the server resolves them as the engine does
            // on a host that configured nothing: under the home it is given.
            Some(home) => command
                .env_remove(onepipeline_ui::store::GRAPH_RECORDS_ENV)
                .env("HOME", home),
        };
        // Nor the operator's plan-store settings in the environment, which the
        // store an adopted driver links merges over the user layer above.
        for name in fixture_run::host_plan_store_variables()
            .iter()
            .chain(removed)
        {
            command.env_remove(name);
        }
        command.envs(environment.iter().copied());
        let engine_environment = command
            .get_envs()
            .map(|(key, value)| (key.to_owned(), value.map(std::ffi::OsStr::to_owned)))
            .collect();
        let mut child = command
            .stdout(Stdio::piped())
            .stderr(if capture {
                Stdio::piped()
            } else {
                Stdio::inherit()
            })
            .spawn()
            .expect("the binary is built and runnable");

        // Drained by a thread rather than read on demand: a captured pipe
        // nobody empties fills, and a server blocked writing to it would be a
        // hang in the journey rather than the answer it was asked for.
        let log = child.stderr.take().map(|stderr| {
            let said = Arc::new(Mutex::new(String::new()));
            let writing = Arc::clone(&said);
            std::thread::spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    let mut said = writing.lock().expect("the log is not poisoned");
                    said.push_str(&line);
                    said.push('\n');
                }
            });
            said
        });

        let address = address_of(&mut child);
        Self {
            child,
            address,
            workspace,
            log,
            stopped: false,
            engine_environment,
            engine_session: session.map(str::to_owned),
        }
    }

    /// Produce records with the pinned engine CLI, then test this server's reads.
    pub fn drive_fixture(&self, run: &str) -> u32 {
        let mut command = Command::new(crate::sibling::binary());
        command.args(["adopt", run, "--attach"]);
        for (key, value) in &self.engine_environment {
            match value {
                Some(value) => {
                    command.env(key, value);
                }
                None => {
                    command.env_remove(key);
                }
            }
        }
        command.env(onepipeline_ui::store::RUNS_DIR_ENV, self.runs_root());
        if let Some(session) = &self.engine_session {
            command.env(onepipeline_ui::cli::SESSION_ENV, session);
        }
        let mut child = command
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("the pinned engine starts the fixture driver");
        let pid = child.id();
        // Own and reap this setup process here, independently of the read API.
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        pid
    }

    /// The serving process's pid, for a journey that reads what the kernel
    /// says about it.
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Everything the server has said on its log so far.
    ///
    /// Only a server started by [`Serving::start_with_log`] has one to read;
    /// asking any other is the journey's own mistake rather than an empty log.
    pub fn said(&self) -> String {
        self.log
            .as_ref()
            .expect("this server's log is captured")
            .lock()
            .expect("the log is not poisoned")
            .clone()
    }

    /// Wait until the server has said `line`, or fail the journey.
    ///
    /// A bounded wait rather than an immediate read: the server writes its log
    /// before it answers, but this side reads it through a pipe and a thread, so
    /// the two are ordered only by the deadline. Bounded so a line that never
    /// comes is a named failure rather than a suite that hangs.
    pub fn wait_until_said(&self, line: &str) -> String {
        let asked = Instant::now();
        loop {
            let said = self.said();
            if said.contains(line) {
                return said;
            }
            assert!(
                asked.elapsed() < STOP_DEADLINE,
                "the server never said {line:?}; it said: {said}"
            );
            std::thread::sleep(WAIT_POLL);
        }
    }

    /// The run directory of `run` under this server's root.
    pub fn run_dir(&self, run: &str) -> std::path::PathBuf {
        self.runs_root().join(run)
    }

    /// The root it is serving, for a journey that asks the sibling about the same
    /// runs this server is reading.
    pub fn runs_root(&self) -> std::path::PathBuf {
        self.workspace.path().join(fixture_run::RUNS_DIR)
    }

    /// The oneharness history directory it reads, unless a journey named
    /// another through [`HISTORY_DIR_ENV`]. Not created until something is
    /// recorded there.
    pub fn history_dir(&self) -> std::path::PathBuf {
        self.workspace.path().join(HISTORY_DIR)
    }

    /// Take `run` out of the root in one rename, beside the root, and return
    /// where it went.
    ///
    /// One step rather than a recursive delete in place, because a delete is many
    /// steps and the server reads the run between them: a run whose summary is
    /// gone and whose journal is not is one the engine folds again, and its read
    /// writes `summary.json` and `checkpoint.json` back — test-macos reported
    /// `DirectoryNotEmpty` from exactly that. Once renamed, no path the server
    /// reads reaches the directory, so whatever deletes it afterwards has no
    /// writer to race. The caller still owes the run being settled first (see
    /// [`fixture_run::summarize`]), so that no read is mid-fold at the rename.
    pub fn take_out(&self, run: &str) -> std::path::PathBuf {
        let taken = self.workspace.path().join(format!("{run}.taken-out"));
        let source = self.run_dir(run);
        if let Err(original) = std::fs::rename(&source, &taken) {
            // Windows can deny the rename while the server's poll holds a read
            // handle. Wait briefly for that reader, but retain the first error
            // if the handle never closes; other failures are not transient.
            let deadline = Instant::now() + Duration::from_secs(2);
            assert_eq!(
                original.kind(),
                std::io::ErrorKind::PermissionDenied,
                "the run leaves the root: {original}"
            );
            loop {
                std::thread::sleep(WAIT_POLL);
                match std::fs::rename(&source, &taken) {
                    Ok(()) => break,
                    Err(error)
                        if error.kind() == std::io::ErrorKind::PermissionDenied
                            && Instant::now() < deadline => {}
                    Err(error) => {
                        panic!("the run leaves the root: {original}; last rename error: {error}")
                    }
                }
            }
        }
        taken
    }

    /// Ask the server to stop and go on at once, for what a client does while it
    /// is stopping; [`Serving::stop_on`] then waits it out.
    #[cfg(unix)]
    pub fn begin_stop(&mut self, stop: Stop) {
        ask_to_stop(&mut self.child, stop);
    }

    /// Ask the server to stop the given way, and return the status it exited
    /// with — or fail the journey if it has not exited [`STOP_DEADLINE`] later.
    ///
    /// This is the journey for the clean-shutdown path: a signalled server
    /// finishes and exits `0` rather than being killed, and does it in bounded
    /// time. Both halves matter — a shutdown that never completes is answered by
    /// a supervisor's `SIGKILL`, which is the same non-zero status by a slower
    /// route. Unix only — see [`ask_to_stop`] for what a parent can and cannot
    /// say on Windows.
    #[cfg(unix)]
    pub fn stop_on(mut self, stop: Stop) -> ExitStatus {
        ask_to_stop(&mut self.child, stop);
        let status = wait_within(&mut self.child, STOP_DEADLINE);
        self.stopped = true;
        status
    }

    /// The same stop, keeping the workspace it served so another server can be
    /// started over the same runs — the journey for a driver that outlives the
    /// server that retained it.
    ///
    /// Everywhere, unlike [`Serving::stop_on`]: a second server over the same
    /// files is asked for on Windows too, where the first is ended rather than
    /// asked and its status says nothing about it.
    pub fn stop_keeping_workspace(mut self, stop: Stop) -> (ExitStatus, TempDir) {
        ask_to_stop(&mut self.child, stop);
        let status = wait_within(&mut self.child, STOP_DEADLINE);
        self.stopped = true;
        // Moved out rather than dropped with `self`: a `TempDir` deletes its
        // directory when it goes, and the whole point is that it does not.
        let placeholder = tempfile::tempdir().expect("a placeholder workspace");
        let workspace = std::mem::replace(&mut self.workspace, placeholder);
        (status, workspace)
    }
}

/// The address a serving process names on its own first line of output.
///
/// Reading it rather than choosing it is what lets `--bind 127.0.0.1:0` be the
/// rule here: the kernel picks a free port, so journeys run beside each other
/// and beside another checkout doing the same thing.
pub fn address_of(child: &mut Child) -> SocketAddr {
    let stdout = child.stdout.take().expect("stdout is piped");
    let mut line = String::new();
    BufReader::new(stdout)
        .read_line(&mut line)
        .expect("the server names the address it took");
    line.rsplit_once("http://")
        .and_then(|(_, rest)| rest.trim().parse().ok())
        .unwrap_or_else(|| panic!("the server did not name an address: {line:?}"))
}

/// Send the platform's "please stop" to a child.
///
/// On Unix that is a signal the server handles by finishing what it was doing.
/// Windows offers a parent no equivalent: `kill` there is `TerminateProcess`,
/// which ends the process unconditionally and reports a status the server never
/// chose. That is why the clean-shutdown journeys are asserted on Unix alone — a
/// Windows assertion would be about the harness's own termination, not the
/// server's shutdown. `scripts/smoke-published.sh` draws the same line, for the
/// same reason.
pub fn ask_to_stop(child: &mut Child, stop: Stop) {
    #[cfg(unix)]
    {
        // SAFETY: `child` is a live process this test started, and both signals
        // are ones the server installs a handler for.
        unsafe {
            libc::kill(
                i32::try_from(child.id()).expect("a pid fits in an i32"),
                stop.signal(),
            );
        }
    }
    #[cfg(not(unix))]
    {
        let _ = stop;
        let _ = child.kill();
    }
}

/// Wait for `child` to exit, failing the journey if it takes longer than
/// `deadline`.
///
/// Bounded rather than `wait()`: a process that was asked to stop and never
/// does is the failure these journeys exist to catch, and an unbounded wait
/// reports it as a suite that hangs — no status, no message, and on CI a job
/// killed minutes later with nothing said about which test it was in.
pub fn wait_within(child: &mut Child, deadline: Duration) -> ExitStatus {
    wait_or_kill(child, deadline).unwrap_or_else(|| {
        panic!("the process was asked to stop and had still not exited {deadline:?} later")
    })
}

/// The same wait, but killing rather than failing — what a cleanup path needs.
fn wait_or_kill(child: &mut Child, deadline: Duration) -> Option<ExitStatus> {
    let asked = Instant::now();
    loop {
        match child.try_wait().expect("the child is waitable") {
            Some(status) => return Some(status),
            None if asked.elapsed() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            None => std::thread::sleep(WAIT_POLL),
        }
    }
}

impl Drop for Serving {
    fn drop(&mut self) {
        if !self.stopped {
            // Asked to stop rather than killed, so a journey that ends without
            // calling `stop_on` still leaves the process to finish what it was
            // doing — and, under coverage, to write what it measured. Bounded
            // all the same: a wedged server must not turn the whole suite into
            // a hang, and a `Drop` cannot report the failure anyway.
            ask_to_stop(&mut self.child, Stop::Terminate);
            let _ = wait_or_kill(&mut self.child, STOP_DEADLINE);
        }
        // Every pipeline record the journey served, whoever wrote it, held to
        // the schema the linked engine publishes for its kind — once nothing is
        // writing any more. Not while unwinding: the journey already failed,
        // and a second panic would abort before it said why.
        if !std::thread::panicking() {
            journal_schema::assert_conforms(&self.runs_root());
        }
    }
}

/// A serving process this build did not compile, over a runs root it does not
/// own.
///
/// [`Serving`] is the shape every other journey needs: one binary, this build's,
/// over a directory it created for the test. The baseline comparison needs
/// neither — it starts the **base commit's** binary over the **same** directory
/// this build's server is already reading, because a store served twice is the
/// only way to ask whether the two served the same thing. So the two pieces
/// `Serving` owns are the two this one deliberately borrows.
pub struct ForeignServing {
    child: Child,
    /// The address the kernel gave it, read off its own first line of output.
    pub address: SocketAddr,
}

impl ForeignServing {
    /// Start `binary` over `root`, and wait until it names its port.
    pub fn start(binary: &Path, root: &Path, environment: &[(&str, &str)]) -> Self {
        let mut child = Command::new(binary)
            .arg("serve")
            .arg("--runs-root")
            .arg(root)
            .args(["--bind", "127.0.0.1:0"])
            .args(["--poll-interval-ms", "50"])
            // Unattributed, as `Serving` is and for its reason: a server that
            // inherited a planner dispatch's session would serve that session's
            // key where the build it is compared with serves none.
            .env_remove(onepipeline_ui::cli::SESSION_ENV)
            .env(
                onepipeline_ui::store::GRAPH_RECORDS_ENV,
                fixture_run::graph_records_for(root),
            )
            .envs(environment.iter().copied())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap_or_else(|err| panic!("start {}: {err}", binary.display()));
        let address = address_of(&mut child);
        Self { child, address }
    }
}

impl Drop for ForeignServing {
    fn drop(&mut self) {
        ask_to_stop(&mut self.child, Stop::Terminate);
        let _ = wait_or_kill(&mut self.child, STOP_DEADLINE);
    }
}

/// This process's `PATH` without every directory holding a harness binary
/// oneharness's own registry names, so the engine's provider sweep — which finds
/// each harness on `PATH` — finds none and probes nothing. Read off the
/// registry rather than a list kept here, so a harness it adds is left off too.
/// The browser fixture applies this same rule using harness-binaries.json, held
/// to this registry by tests/contract.rs.
/// Configuration is left alone: a harness a config file names by its own path
/// is still found, and would still be probed.
fn path_without_harnesses() -> std::ffi::OsString {
    let bins: Vec<&str> = oneharness_core::domain::harness::all()
        .iter()
        .map(|spec| spec.default_bin)
        .collect();
    std::env::join_paths(
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .filter(|dir| !bins.iter().any(|bin| dir.join(bin).exists())),
    )
    .expect("a PATH")
}

/// Every entry under `dir` and what it holds — a file's bytes and modification
/// time, a directory's modification time (and no bytes) — so a journey can say
/// that nothing wrote into a run between two points, byte for byte.
///
/// `dir`'s own entry is left out: renaming it out of the root is the one change
/// a journey makes to it on purpose.
///
/// Each entry's metadata is read from the entry itself rather than from the
/// listing: on Windows a listing reports the timestamps NTFS keeps in the
/// parent's index, which it brings up to date lazily, so a directory written
/// into before the first reading can show a later time at the second though
/// nothing touched it in between.
pub fn tree(dir: &Path) -> std::collections::BTreeMap<std::path::PathBuf, (Vec<u8>, SystemTime)> {
    let mut found = std::collections::BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).expect("a readable directory") {
            let entry = entry.expect("a directory entry");
            let path = entry.path();
            let about = std::fs::symlink_metadata(&path).expect("an entry's metadata");
            if about.is_dir() {
                pending.push(path.clone());
            }
            let bytes = if about.is_dir() {
                Vec::new()
            } else {
                std::fs::read(&path).expect("a readable file")
            };
            found.insert(
                path.strip_prefix(dir).expect("under dir").to_path_buf(),
                (bytes, about.modified().expect("a modification time")),
            );
        }
    }
    found
}
