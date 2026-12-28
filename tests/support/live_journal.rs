//! Appending to a run's journal through the one fixture writer every test and
//! the load workload append with.
//!
//! The engine exports no appender, so the crate's journeys hand every append
//! to `apps/dag-ui-e2e/load/journal.ts` — which says what a receipt is and why
//! a long-lived reader needs one — rather than keeping a second writer here;
//! `tests/e2e/live.rs` holds what it writes to receipts the linked engine wrote.

#![allow(dead_code)] // Each test binary uses the part of the harness it needs.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::{Mutex, PoisonError};

use serde_json::{json, Map, Value};

/// The receipt beside one journal.
pub fn receipt_path(journal: &Path) -> PathBuf {
    journal.with_extension("append.json")
}

/// The fixture writer, from this crate's root.
fn writer() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("apps/dag-ui-e2e/load/journal.ts")
}

fn node() -> Command {
    let mut command = Command::new("node");
    command.arg(writer());
    command
}

/// Leave a receipt for a journal written whole, as a writer that has just
/// appended its last record leaves one.
pub fn receipt_for(journal: &Path) {
    ask(&json!({ "receipt": [journal] }));
}

/// This test process's one long-lived writer, and what it is asked and answers
/// through. Starting node cost more than the append it was started for, and a journey
/// appends up to a hundred times. It ends when this process does, whose end of the
/// pipe it reads closes with it.
struct Served {
    child: Child,
    stdout: BufReader<ChildStdout>,
}
static SERVED: Mutex<Option<Served>> = Mutex::new(None);

/// Have the long-lived writer carry out one request, on disk once this returns.
fn ask(request: &Value) {
    let mut held = SERVED.lock().unwrap_or_else(PoisonError::into_inner);
    let served = held.get_or_insert_with(|| {
        let mut child = node()
            .arg("serve")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("node runs the fixture writer");
        let stdout = BufReader::new(child.stdout.take().expect("a pipe"));
        Served { child, stdout }
    });
    let mut answer = String::new();
    let sent = writeln!(served.child.stdin.as_mut().expect("a pipe"), "{request}");
    let read = served.stdout.read_line(&mut answer);
    assert!(
        sent.is_ok() && read.is_ok() && answer == "done\n",
        "the fixture writer refused {request}: it says why above ({sent:?}, {read:?}, {answer:?})"
    );
}

/// What one append asks of a writer: each journal and its lines, in order.
fn requested(appends: &[(&Path, &[String])]) -> Value {
    let mut input = Map::new();
    for (journal, lines) in appends {
        input.insert(
            journal.to_str().expect("a utf-8 journal path").to_owned(),
            Value::Array(lines.iter().cloned().map(Value::String).collect()),
        );
    }
    Value::Object(input)
}

/// Append `lines` to `journal` in one write and publish the receipt the
/// engine's writer would.
pub fn append_lines(journal: &Path, lines: &[String]) {
    append_many(&[(journal, lines)]);
}

/// [`append_lines`] for several journals in one request to the writer —
/// each journal still in one write of its own, in the order given.
pub fn append_many(appends: &[(&Path, &[String])]) {
    ask(&json!({ "append": requested(appends) }));
}

/// A fixture writer started ahead of its append, for a journey that must
/// append at a moment of its choosing: the writer has said it is ready — node
/// started and the writer loaded — by the time it is handed its lines, so the
/// append does not wait on a starting process.
pub struct Writer(Child);

impl Writer {
    pub fn start() -> Self {
        Self::start_many(1).pop().expect("one writer")
    }

    /// `count` writers, started side by side so their starts overlap, each
    /// returned once it is ready.
    pub fn start_many(count: usize) -> Vec<Self> {
        let started: Vec<Child> = (0..count)
            .map(|_| {
                node()
                    .arg("append")
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .spawn()
                    .expect("node runs the fixture writer")
            })
            .collect();
        started
            .into_iter()
            .map(|mut child| {
                let mut ready = String::new();
                BufReader::new(child.stdout.as_mut().expect("a pipe"))
                    .read_line(&mut ready)
                    .expect("read the writer's readiness");
                assert_eq!(
                    ready, "ready\n",
                    "the fixture writer exited or said something else before it was ready"
                );
                Self(child)
            })
            .collect()
    }

    /// [`append_lines`], through this writer.
    pub fn append_lines(self, journal: &Path, lines: &[String]) {
        self.append_many(&[(journal, lines)]);
    }

    /// [`append_many`], through this writer.
    pub fn append_many(mut self, appends: &[(&Path, &[String])]) {
        self.0
            .stdin
            .take()
            .expect("a pipe")
            .write_all(requested(appends).to_string().as_bytes())
            .expect("hand the writer its lines");
        assert!(
            self.0.wait().expect("the writer exits").success(),
            "the fixture writer refused the append"
        );
    }
}

/// A writer never handed its lines is ended rather than left to read an empty
/// input and refuse it.
impl Drop for Writer {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Split a journal written whole into the first `keep` records, which stay on
/// disk with a receipt, and the rest, handed back to be appended one by one.
pub fn hold_back(journal: &Path, keep: usize) -> Vec<String> {
    let text = fs::read_to_string(journal).expect("read the journal");
    let lines: Vec<String> = text
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    let (kept, rest) = lines.split_at(keep.min(lines.len()));
    let mut body = kept.join("\n");
    body.push('\n');
    fs::write(journal, body).expect("rewrite the journal");
    receipt_for(journal);
    rest.to_vec()
}
