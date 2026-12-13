//! What a request actually cost, counted from the kernel's own record of it.
//!
//! The criteria this server is now held to are about **operations**, not about
//! elapsed time: bytes read from the runs root, file opens, filesystem metadata
//! lookups, and processes started. That choice is the whole reason this module
//! exists. A CPU measurement taken on a host that also runs every dispatch is a
//! property of the host — the operator's own figures were 19.8 CPU-seconds for
//! one idle stream and 2m44s for a page of one, and neither reproduces anywhere
//! — where the work a read does is a property of the finished tree and is the
//! same on every machine that runs it.
//!
//! **Nothing here is a double.** The real `onepipeline-api` binary is started,
//! over a real runs root, and driven over a real socket; what is added is
//! `strace`, which watches the syscalls it makes. So a journey cannot pass by
//! counting what a test harness *thinks* a read costs — it counts what the
//! kernel was actually asked for, including every byte the linked SDK read
//! without this crate's code being involved, which is precisely where the cost
//! being removed here lived.
//!
//! Linux only, and deliberately not skipped elsewhere: the module is compiled
//! away on the platforms whose gate legs do not run it, exactly as the coverage
//! floor is Linux-only, so nothing anywhere reports a cost journey as passing
//! when it did not run. `strace` must be installed for the same reason a journey
//! that quietly skipped would be guarding nothing — its absence is a named
//! failure telling the reader what to install.
//!
//! # How one request is separated from another
//!
//! By a **marker**, not by a clock. A trace is one chronological record of the
//! whole process, so a journey that wanted the cost of its third request needs
//! somewhere to start counting from — and correlating wall-clock stamps against
//! a test's own clock is a race waiting to be flaky. Instead the journey asks
//! the server about a run id that cannot exist, which makes the server look for
//! exactly that name and nothing else: an unmistakable, self-identifying
//! landmark in the trace, produced by a real request over the real route.

#![cfg(target_os = "linux")]
#![allow(dead_code)] // Each journey counts the operations it is about.

use std::io::{BufRead, BufReader};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use tempfile::TempDir;

use crate::fixture_run;
use crate::http;
use crate::serving::{address_of, ask_to_stop, wait_within, Stop, STOP_DEADLINE};

/// The syscalls a read of a runs root is made of.
///
/// Named rather than traced wholesale: sockets and futexes are noise this is
/// not about. Sleeps are included so the idle journey can distinguish waiting
/// from spinning without depending on how promptly a host schedules wakeups.
/// `statx` and `newfstatat` are both here because which one a metadata lookup compiles to is
/// the libc's business rather than this server's, and a count that saw only one
/// of them would report a lookup as free on half the machines that run it.
const TRACED: &str = "openat,read,pread64,newfstatat,statx,fstat,execve,clock_nanosleep";

/// How much of each string argument strace prints.
///
/// Long enough for a temporary directory's whole path, which is what every count
/// here is keyed by; a truncated path would silently stop matching the run it
/// belongs to and read as a cost nobody paid.
const STRING_LEN: usize = 400;

/// One thing the server asked the kernel for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    /// A file was opened.
    Open(PathBuf),
    /// Bytes were read from an open file.
    Read(PathBuf, u64),
    /// A path's metadata was looked up.
    Lookup(PathBuf),
    /// A directory was opened to list its entries.
    List(PathBuf),
    /// A program was started.
    Exec(String),
    /// The thread asked the kernel to sleep for this duration.
    Sleep(std::time::Duration),
}

impl Op {
    /// The path this operation was against, for the ones that have one.
    fn path(&self) -> Option<&Path> {
        match self {
            Self::Open(path) | Self::Read(path, _) | Self::Lookup(path) | Self::List(path) => {
                Some(path)
            }
            Self::Exec(_) | Self::Sleep(_) => None,
        }
    }
}

/// The three of the four operations that are **against a path**.
///
/// One value rather than three assertions side by side, so a journey that means
/// "nothing was done to this run" says so once and cannot leave one of them out
/// — which is exactly how an expensive operation goes uncounted. The fourth,
/// starting a process, is against no path and is counted by
/// [`Cost::processes_started`]; every journey that asserts one of these asserts
/// that one too.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Bytes read from files under the path counted.
    pub bytes: u64,
    /// Files opened under it.
    pub opens: usize,
    /// Metadata lookups against it or anything under it.
    pub lookups: usize,
}

impl Counts {
    /// Whether nothing at all was done.
    #[must_use]
    pub fn is_nothing(self) -> bool {
        self == Self::default()
    }
}

/// Everything one traced process did, in order.
#[derive(Debug, Clone)]
pub struct Cost {
    ops: Vec<Op>,
}

impl Cost {
    /// The four counts against `path` and anything under it.
    #[must_use]
    pub fn under(&self, path: &Path) -> Counts {
        let mut counts = Counts::default();
        for op in &self.ops {
            let Some(against) = op.path() else { continue };
            if !against.starts_with(path) {
                continue;
            }
            match op {
                Op::Open(_) => counts.opens += 1,
                Op::Read(_, bytes) => counts.bytes += bytes,
                Op::Lookup(_) => counts.lookups += 1,
                // A listing is neither an open nor a lookup: it is the one
                // operation a run-list read is allowed per tick, and counting it
                // as either would hide it inside a number that is allowed to be
                // non-zero.
                Op::List(_) | Op::Exec(_) | Op::Sleep(_) => {}
            }
        }
        counts
    }

    /// How many times `directory` itself was listed.
    #[must_use]
    pub fn listings_of(&self, directory: &Path) -> usize {
        self.ops
            .iter()
            .filter(|op| matches!(op, Op::List(listed) if listed == directory))
            .count()
    }

    /// Successful relative sleeps requesting at least one poll interval.
    ///
    /// Count the wait requested of the kernel, not when a loaded host finally
    /// woke the thread. A listing can straddle the opening marker, so journeys
    /// allow one listing beside these waits.
    pub fn poll_sleeps(&self) -> usize {
        self.ops
            .iter()
            .filter(|op| matches!(op, Op::Sleep(duration) if *duration >= std::time::Duration::from_millis(TRACED_POLL_MS)))
            .count()
    }

    /// How many programs this server started.
    ///
    /// The server's own `execve` is dropped where the trace is read rather than
    /// subtracted here: a count that took one off every slice would report the
    /// first process a *request* started as no process at all, which is exactly
    /// the thing these journeys are about.
    #[must_use]
    pub fn processes_started(&self) -> usize {
        self.ops
            .iter()
            .filter(|op| matches!(op, Op::Exec(_)))
            .count()
    }

    /// Everything done between two landmarks: after the last mention of `from`
    /// and before the first mention of `to`.
    ///
    /// What a journey comparing two requests needs — [`since`](Self::since) runs
    /// to the end of the trace, so measuring the first of two requests with it
    /// measures both.
    #[must_use]
    pub fn between(&self, from: &str, to: &str) -> Self {
        let after = self.since(from);
        let until = after
            .ops
            .iter()
            .position(|op| {
                op.path()
                    .is_some_and(|path| path.to_string_lossy().contains(to))
            })
            .unwrap_or(after.ops.len());
        Self {
            ops: after.ops[..until].to_vec(),
        }
    }

    /// Everything done **after** the last mention of `marker`.
    ///
    /// See this module's header: a marker is a run id the store cannot hold, so
    /// the server looks for exactly that name and nothing else, and the trace
    /// carries an unmistakable landmark at the moment the journey asked for one.
    #[must_use]
    pub fn since(&self, marker: &str) -> Self {
        let at = self
            .ops
            .iter()
            .rposition(|op| {
                op.path()
                    .is_some_and(|path| path.to_string_lossy().contains(marker))
            })
            .unwrap_or_else(|| {
                panic!(
                    "the trace carries no mention of the marker {marker:?}, so there is \
                        nothing to count from"
                )
            });
        Self {
            ops: self.ops[at + 1..].to_vec(),
        }
    }

    /// Every operation, for a journey that needs to say why a count is what it
    /// is when it fails.
    #[must_use]
    pub fn recorded(&self) -> &[Op] {
        &self.ops
    }
}

/// A real serving process whose every filesystem call is on the record.
///
/// The shape [`crate::serving::Serving`] has, plus the trace: same binary, same
/// arguments, same socket. What it does not have is `Serving`'s `Drop`, because
/// the trace is only complete once the process has exited — so a journey ends by
/// calling [`Traced::finish`], and forgetting to is a journey that never asserts
/// rather than one that asserts something wrong.
pub struct Traced {
    child: Child,
    /// The address the kernel gave it, read off its own first line of output.
    pub address: SocketAddr,
    /// The workspace holding the runs root it serves and the graph records
    /// beside it, kept alive for as long as it is.
    workspace: TempDir,
    traces: TempDir,
    /// The server's own program, so its own `execve` is not counted as a
    /// process it started.
    binary: PathBuf,
}

/// How often a traced server re-reads the runs root, unless a journey says
/// otherwise.
///
/// Long enough that the tracer can observe individual ticks without making
/// tracing overhead dominate the poll interval.
pub const TRACED_POLL_MS: u64 = 200;

impl Traced {
    /// Start a traced server over a fresh runs root.
    pub fn start(build: impl FnOnce(&Path)) -> Self {
        let (workspace, runs) = fixture_run::workspace();
        build(&runs);
        Self::start_in(workspace, TRACED_POLL_MS)
    }

    /// The same, over a workspace the caller already built, polling as it says.
    pub fn start_in(workspace: TempDir, poll_ms: u64) -> Self {
        Self::start_with_environment(workspace, poll_ms, &[])
    }

    /// The same, with `environment` set on the server.
    pub fn start_with_environment(
        workspace: TempDir,
        poll_ms: u64,
        environment: &[(&str, &Path)],
    ) -> Self {
        require_strace();
        let traces = tempfile::tempdir().expect("temp dir");
        let binary = assert_cmd::cargo::cargo_bin("onepipeline-api");
        let runs = workspace.path().join(fixture_run::RUNS_DIR);
        let mut child = Command::new("strace")
            // The tracer runs as a grandchild, so the process this journey
            // holds — and signals to stop — is the server itself rather than
            // strace standing in front of it.
            .arg("-D")
            // One file per thread, which is what makes the record parseable: a
            // single stream from a multi-threaded server interleaves syscalls
            // and splits them across `<unfinished ...>` continuations.
            .arg("-ff")
            // Render each descriptor as the path it was opened on, which is the
            // only way a `read` can be attributed to the run it is reading.
            .arg("-y")
            // Every line stamped with the instant it happened, which is the only
            // thing that puts one thread's record beside another's: `-ff` writes
            // a file per thread, and a server answers a request on one worker
            // while its open stream polls on a second.
            .arg("-ttt")
            .args(["-s", &STRING_LEN.to_string()])
            .args(["-e", &format!("trace={TRACED}")])
            .arg("-o")
            .arg(traces.path().join("trace"))
            .arg(&binary)
            .arg("serve")
            .arg("--runs-root")
            .arg(&runs)
            .args(["--bind", "127.0.0.1:0"])
            .args(["--poll-interval-ms", &poll_ms.to_string()])
            // Where the fixtures keep the graph records the server reads a run's
            // declared members from, exactly as `Serving` points it there.
            .env(
                onepipeline_ui::store::GRAPH_RECORDS_ENV,
                fixture_run::graph_records_for(&runs),
            )
            .envs(environment.iter().copied())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .expect("strace is installed and the binary is built");
        let address = address_of(&mut child);
        Self {
            child,
            address,
            workspace,
            traces,
            binary,
        }
    }

    /// The root it is serving.
    pub fn runs_root(&self) -> PathBuf {
        self.workspace.path().join(fixture_run::RUNS_DIR)
    }

    /// Where one run's state lives under that root.
    pub fn run_dir(&self, run: &str) -> PathBuf {
        self.runs_root().join(run)
    }

    /// Leave a landmark in the trace, and answer the name of it.
    ///
    /// A real request over the real route, naming a run this store cannot hold,
    /// so the server looks that name up and finds nothing. What comes back is
    /// asserted on, because a marker that silently stopped being made would be a
    /// journey counting from the beginning of time.
    pub fn mark(&self, name: &str) -> String {
        let answered = http::get(self.address, &format!("/api/v2/runs?select={name}")).json();
        assert_eq!(
            answered["missing"],
            serde_json::json!([name]),
            "the marker request did not name the run it could not find"
        );
        name.to_owned()
    }

    /// Whether every task followed by strace has an exit record. `-ff` follows
    /// children even when they daemonize or scrub their environment, so an
    /// orphan cannot disappear from this check by losing its parent.
    pub fn all_tasks_exited(&self) -> bool {
        let traces: Vec<_> = std::fs::read_dir(self.traces.path())
            .expect("the trace directory")
            .map(|entry| entry.expect("a trace entry").path())
            .collect();
        !traces.is_empty()
            && traces.iter().all(|path| {
                let trace = std::fs::read_to_string(path).expect("a trace file");
                trace.lines().last().is_some_and(|line| {
                    line.contains("+++ exited with ") || line.contains("+++ killed by ")
                })
            })
    }

    /// Stop the child and require all of its traced descendants to exit within
    /// ten seconds after it does. Only the child PID we spawned is signalled.
    pub fn stop_without_survivors(mut self, stop: Stop) {
        ask_to_stop(&mut self.child, stop);
        let status = wait_within(&mut self.child, STOP_DEADLINE);
        assert_eq!(status.code(), Some(0), "the server did not stop cleanly");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !self.all_tasks_exited() {
            assert!(
                std::time::Instant::now() < deadline,
                "a task started by the server has no exit record ten seconds after shutdown: {:?}",
                self.traces.path()
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    /// Operations observed so far, for a readiness wait on completed polls.
    ///
    /// A syscall still being written can be absent here; callers wait for more
    /// observations and use `finish` for the final cost assertions.
    pub fn cost_so_far(&self) -> Cost {
        Cost {
            ops: read_trace(self.traces.path(), &self.binary),
        }
    }

    /// Stop the server and read what it did.
    ///
    /// The trace is only whole once the process has exited, so this is the only
    /// way to a complete [`Cost`].
    pub fn finish(mut self) -> Cost {
        ask_to_stop(&mut self.child, Stop::Terminate);
        let status = wait_within(&mut self.child, STOP_DEADLINE);
        assert!(
            status.success(),
            "the traced server did not stop cleanly: {status}"
        );
        Cost {
            ops: read_trace(self.traces.path(), &self.binary),
        }
    }
}

/// Fail with what to do about it, rather than skipping.
fn require_strace() {
    let found = Command::new("strace")
        .arg("-V")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    assert!(
        found.is_ok_and(|status| status.success()),
        "these journeys count what the server asked the kernel for, and `strace` is how they \
         count it — install it (`apt-get install strace`) and run them again. Skipping would \
         report a cost bound as held when nothing measured it."
    );
}

/// Every operation the trace files under `dir` recorded, **in the order they
/// happened**.
///
/// One file per thread, and the order across those files is the whole
/// correctness of a marker: a server answers a request on one blocking worker
/// while its open stream polls on another, so concatenating the files by name
/// puts a landmark after work that came before it and a journey counting from
/// that landmark measures nothing. They are merged on the instant strace stamps
/// each line with instead.
fn read_trace(dir: &Path, binary: &Path) -> Vec<Op> {
    let mut stamped: Vec<(f64, Op)> = Vec::new();
    for entry in std::fs::read_dir(dir)
        .expect("the trace directory")
        .flatten()
    {
        let reading = BufReader::new(std::fs::File::open(entry.path()).expect("a trace file"));
        for line in reading.lines().map_while(Result::ok) {
            let Some((stamp, call)) = line.split_once(' ') else {
                continue;
            };
            let Ok(at) = stamp.parse::<f64>() else {
                continue;
            };
            if let Some(op) = parse(call) {
                stamped.push((at, op));
            }
        }
    }
    stamped.sort_by(|left, right| left.0.total_cmp(&right.0));
    stamped
        .into_iter()
        .map(|(_, op)| op)
        // The server becoming itself is not a process it started. Nothing else
        // in this stack execs this binary, so naming it is the whole filter.
        .filter(|op| !matches!(op, Op::Exec(program) if Path::new(program) == binary))
        .collect()
}

/// One traced line as the operation it records, or `None` for anything else —
/// a signal, an exit, a call that failed, or a syscall this is not about.
fn parse(line: &str) -> Option<Op> {
    let call = line.split('(').next()?;
    let returned = line.rsplit_once(" = ")?.1.trim();
    // A call that failed did nothing: an `openat` that found no file opened
    // none, and counting it would report a cost the kernel never paid. A lookup
    // is the exception and is counted whatever it answered — asking is the cost,
    // and "is this directory there" is a question a reader really does pay for.
    let failed = returned.starts_with('-');
    match call {
        // A directory opened for reading is a **listing**, and it is one however
        // many `getdents64` calls the C library then makes against it — which is
        // two for a directory that fits in one buffer, and more for one that does
        // not. Counting the opens is what makes "one listing of the runs root per
        // tick" a number rather than a number times however many runs there are.
        "openat" if line.contains("O_DIRECTORY") => {
            let path = PathBuf::from(quoted(line)?);
            (!failed).then_some(Op::List(path))
        }
        "openat" => {
            let path = PathBuf::from(quoted(line)?);
            (!failed).then_some(Op::Open(path))
        }
        "read" | "pread64" => {
            let bytes = returned.parse::<u64>().ok()?;
            Some(Op::Read(PathBuf::from(descriptor(line)?), bytes))
        }
        "newfstatat" | "statx" => Some(Op::Lookup(PathBuf::from(quoted(line)?))),
        // `fstat` names no path of its own; it describes a descriptor this trace
        // has already attributed, and counting it would double every open.
        "fstat" => None,
        "clock_nanosleep" if !failed && line.contains(", 0, {") => {
            let seconds = line.split_once("tv_sec=")?.1.split_once(',')?.0;
            let nanos = line.split_once("tv_nsec=")?.1.split_once('}')?.0;
            Some(Op::Sleep(std::time::Duration::new(
                seconds.parse().ok()?,
                nanos.parse().ok()?,
            )))
        }
        "execve" => Some(Op::Exec(quoted(line)?.to_owned())),
        _ => None,
    }
}

/// The first quoted string on a traced line, which for the calls that take a
/// path is the path.
fn quoted(line: &str) -> Option<&str> {
    let opened = line.find('"')? + 1;
    let rest = &line[opened..];
    Some(&rest[..rest.find('"')?])
}

/// The path strace rendered a descriptor as, which is the file that descriptor
/// is open on.
fn descriptor(line: &str) -> Option<&str> {
    let opened = line.find('<')? + 1;
    let rest = &line[opened..];
    Some(&rest[..rest.find('>')?])
}

/// One file or directory a traced process tree reached for: opened, or listed.
///
/// Recorded **whether or not the kernel granted it**, unlike [`Op`]. A cost
/// counts what was paid, and a refused open paid nothing; this records what was
/// *attempted*, because the question it answers is whether a process went
/// looking somewhere at all — a reader that tries an unreadable index, catches
/// the refusal and walks the store instead has already done the thing it must
/// not do on the first attempt.
#[derive(Debug, Clone, PartialEq)]
pub struct Access {
    /// The instant strace stamped the call with, on the realtime clock
    /// [`std::time::SystemTime`] reads, so a journey can bracket a phase.
    pub at: f64,
    /// Whether the call opened the path or listed it.
    pub kind: Reach,
    /// The path, made absolute against the descriptor it was opened under.
    pub path: PathBuf,
}

/// The two ways a process reaches into a directory tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// A file or directory was opened, or creating one was attempted.
    Open,
    /// A directory's entries were read: `getdents64` against a descriptor.
    List,
}

/// Every open and listing **this test process and every process it starts**
/// make, from the moment this returns until [`Watch::finish`].
///
/// Attached rather than launched, because the journeys that need it are about
/// work done in this process as well as in a server it starts: a session
/// recorded through the linked `HistoryWriter` runs here, and the claim under
/// test is about what that recording touched. `-f` follows every thread and
/// every child, so a server spawned while the watch is held is on the same
/// record from its own `execve` on.
pub struct Watch {
    tracer: Child,
    traces: TempDir,
    said: std::sync::Arc<std::sync::Mutex<String>>,
}

impl Watch {
    /// Attach to this process and wait until the tracer says it holds every
    /// thread of it.
    pub fn this_process() -> Self {
        require_strace();
        let traces = tempfile::tempdir().expect("temp dir");
        // The tracer is started held at a `read` and only then becomes strace,
        // under the pid it was spawned with — which is what lets this process
        // name exactly that pid as the one allowed to trace it before strace
        // tries to.
        let mut tracer = Command::new("sh")
            .args(["-c", r#"read -r go && exec strace "$@""#, "sh"])
            .arg("-f")
            // One file per thread, so no call is split across another thread's.
            .arg("-ff")
            .arg("-y")
            .arg("-ttt")
            .args(["-s", "4096"])
            .args(["-e", "trace=%file,getdents64"])
            .arg("-o")
            .arg(traces.path().join("trace"))
            .args(["-p", &std::process::id().to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .expect("a shell to start strace from");
        // Yama's default scope lets a process be traced only by its ancestors,
        // and the tracer is this process's child. This names that one child as
        // the only other process allowed to trace it.
        let tracer_pid = libc::c_ulong::from(tracer.id());
        // SAFETY: `prctl(PR_SET_PTRACER, pid)` takes integer arguments and
        // touches no memory of this process; a kernel without Yama refuses it
        // with `EINVAL`, and there it was not needed.
        unsafe {
            libc::prctl(libc::PR_SET_PTRACER, tracer_pid, 0, 0, 0);
        }
        {
            use std::io::Write;
            let mut go = tracer.stdin.take().expect("the tracer's stdin");
            writeln!(go, "go").expect("release the tracer");
        }
        let mut lines = BufReader::new(tracer.stderr.take().expect("the tracer's stderr")).lines();
        let mut said = String::new();
        loop {
            let line = lines
                .next()
                .and_then(Result::ok)
                .unwrap_or_else(|| panic!("the tracer never attached to this process: {said}"));
            said.push_str(&line);
            said.push('\n');
            if line.contains("attached") {
                break;
            }
        }
        // Drained for the rest of its life, so a tracer announcing each child it
        // follows never blocks on a full pipe with this process stopped under it.
        let said = std::sync::Arc::new(std::sync::Mutex::new(said));
        let kept = std::sync::Arc::clone(&said);
        std::thread::spawn(move || {
            for line in lines.map_while(Result::ok) {
                let mut kept = kept.lock().expect("the tracer's log");
                kept.push_str(&line);
                kept.push('\n');
            }
        });
        Self {
            tracer,
            traces,
            said,
        }
    }

    /// Detach, and answer everything recorded, in the order it happened.
    pub fn finish(mut self) -> Vec<Access> {
        let pid = libc::pid_t::try_from(self.tracer.id()).expect("a pid");
        // SAFETY: a plain signal to the tracer this watch started, by its pid.
        // `SIGINT` is how strace is asked to detach and leave its tracees running.
        unsafe {
            libc::kill(pid, libc::SIGINT);
        }
        let status = wait_within(&mut self.tracer, STOP_DEADLINE);
        assert!(
            status.success() || status.code() == Some(130) || status.code().is_none(),
            "the tracer did not detach cleanly ({status}): {}",
            self.said.lock().expect("the tracer's log")
        );
        self.accesses_so_far()
    }

    /// Completed calls already recorded by the tracer. A synchronous request
    /// has returned only after strace wrote the syscalls that made its reads.
    pub fn accesses_so_far(&self) -> Vec<Access> {
        let mut accesses = Vec::new();
        for entry in std::fs::read_dir(self.traces.path())
            .expect("the trace directory")
            .flatten()
        {
            let reading = BufReader::new(std::fs::File::open(entry.path()).expect("a trace file"));
            accesses.extend(
                reading
                    .lines()
                    .map_while(Result::ok)
                    .filter_map(|line| access(&line)),
            );
        }
        accesses.sort_by(|left, right| left.at.total_cmp(&right.at));
        accesses
    }
}

/// One traced line as the access it records, or `None` for a call that neither
/// opens nor lists — a lookup, a `mkdir`, an `execve`.
fn access(line: &str) -> Option<Access> {
    let (stamp, call) = line.split_once(' ')?;
    let at = stamp.parse::<f64>().ok()?;
    let (name, arguments) = call.split_once('(')?;
    let (kind, path) = match name {
        "getdents64" | "getdents" => (Reach::List, PathBuf::from(descriptor(arguments)?)),
        "open" | "creat" => (Reach::Open, PathBuf::from(quoted(arguments)?)),
        "openat" | "openat2" => {
            let (base, rest) = arguments.split_once(", ")?;
            let named = Path::new(quoted(rest)?);
            // Relative to the directory the first argument names, which `-y`
            // renders as the path that descriptor is open on.
            let path = if named.is_absolute() {
                named.to_path_buf()
            } else {
                Path::new(descriptor(base)?).join(named)
            };
            (Reach::Open, path)
        }
        _ => return None,
    };
    Some(Access { at, kind, path })
}
