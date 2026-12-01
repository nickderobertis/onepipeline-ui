//! A real oneharness history store, written by the library that writes one.
//!
//! The bytes an `oneharness_session` artifact resolves to are not the run's:
//! oneharness keeps them in its own store, and `oneagentgraph` publishes only a
//! pointer at them. So a journey that proves the read has to have a store to
//! read, and this writes one the only honest way — through
//! `oneharness_core::io::history::HistoryWriter`, which is the writer whose
//! layout, line format and session naming the server reads back through.
//! Nothing here spells a file name, a project slug or a record shape: each one
//! is asked of the writer afterwards, so a store built this way cannot pass
//! while the two sides disagree about any of them.
//!
//! No `oneharness` process is ever started. The library is linked, here as in
//! `src/payload.rs`.

#![allow(dead_code)] // Each test binary uses the part of the store it needs.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use oneharness_core::domain::harness::HarnessIdentity;
use oneharness_core::domain::history::{parse_labels, HistoryLabels};
use oneharness_core::domain::mode::PermissionMode;
use oneharness_core::domain::report::RunResult;
use oneharness_core::domain::signals::FailureKind;
use oneharness_core::io::history::HistoryWriter;
use serde_json::json;

/// One oneharness invocation that was written down, in the terms
/// `oneagentgraph` publishes a pointer at it: the record's own id, and the three
/// path fields that locate the file it landed in.
///
/// Every one of them is read back off the writer rather than chosen here — the
/// session stem carries the writer's own clock and pid, and the project slug is
/// its own sanitiser's answer.
#[derive(Clone)]
pub struct Recorded {
    /// Also the artifact id the event carries.
    pub history_id: String,
    /// The store, in the spelling the writer records it in — which is the
    /// resolved one, because `HistoryWriter::open` canonicalizes the directory
    /// it opens and every path it writes down is under that. Not the caller's
    /// argument: a temporary directory reached through a symlink is spelled
    /// two ways, and macOS reaches `/var/folders/…` through one, so a caller
    /// holding the path it passed in holds the spelling the pointer line does
    /// not carry.
    pub dir: PathBuf,
    pub project: String,
    pub session: String,
    pub path: PathBuf,
    /// The run a session still has in flight after its finished one, by the
    /// id its closing record will carry, where one was begun.
    pub in_flight: Option<String>,
}

impl Recorded {
    /// The session file's size, which is what the producer records as the
    /// artifact's `bytes`.
    pub fn bytes(&self) -> u64 {
        fs::metadata(&self.path).map_or(0, |file| file.len())
    }
}

/// What the harness said about the model it ran a turn under, and whether it
/// ran the turn at all.
///
/// The three shapes the linked `oneharness` records, in its own terms. A turn
/// that ran carries the model it was asked for and, where the harness's protocol
/// names one before a token is spent, the model the harness itself said it
/// would run under; a path that reports none records none rather than copying
/// the requested one. And where the two differ the turn is **refused** — the
/// `model_mismatch` kind, on a run that spent nothing — which is the one record
/// this reader could not read at all before it linked the core that writes it.
#[derive(Debug, Clone, Copy)]
pub enum Model<'a> {
    /// The harness reported the model it would run under, and it was the one
    /// asked for.
    Observed(&'a str),
    /// The harness's path reports no model of its own.
    Unreported,
    /// The harness reported it would run under `observed` when `requested` was
    /// asked for, and oneharness refused the turn.
    Refused {
        requested: &'a str,
        observed: &'a str,
    },
}

/// Record one harness invocation into the store at `dir`, exactly as a
/// oneharness run records itself.
///
/// `name` is the session's human-meaningful name, `prompt` what the invocation
/// was asked, and `text` the final assistant text it reported — the three fields
/// a reader opens a transcript to read. The harness reported no model of its
/// own; [`record_under`] is the same with the model the harness reported.
pub fn record(dir: &Path, name: &str, prompt: &str, text: &str) -> Recorded {
    record_under(dir, name, prompt, text, Model::Unreported)
}

/// [`record`], with what the harness said about the model it ran under.
pub fn record_under(
    dir: &Path,
    name: &str,
    prompt: &str,
    text: &str,
    model: Model<'_>,
) -> Recorded {
    record_session(
        dir,
        name,
        prompt,
        text,
        &Shape {
            model,
            ..Shape::default()
        },
    )
}

/// [`record`], and then a second harness run of the same session that has
/// published `said` as its one event and has not finished.
///
/// What a session file holds while a turn is running: the closing record of
/// the run before, and the event lines of the one that has no closing record
/// yet — which the core renders as an in-flight entry beside the record.
pub fn record_beside_in_flight(
    dir: &Path,
    name: &str,
    prompt: &str,
    text: &str,
    said: &str,
) -> Recorded {
    record_session(
        dir,
        name,
        prompt,
        text,
        &Shape {
            in_flight: Some(said),
            ..Shape::default()
        },
    )
}

/// [`record`], for a harness that ran in `project` rather than in a directory
/// beside the store, and that streamed `text` as an event before it finished.
///
/// oneharness slugs the directory a harness ran in into the store's project
/// layer, so sessions recorded from different directories land in different
/// project directories — and a store a journey means to leave untouched but for
/// what was recorded is not given a working directory of its own to hold. The
/// event is what a live turn appends to the store's event segment, so a
/// recording made this way writes both of its run's dated segments.
pub fn record_from(dir: &Path, project: &Path, name: &str, prompt: &str, text: &str) -> Recorded {
    record_session(
        dir,
        name,
        prompt,
        text,
        &Shape {
            project: Some(project),
            streamed: true,
            ..Shape::default()
        },
    )
}

/// [`record`], for a run that made one shell call — `command`, answered with
/// `output` — before it closed on `text`: the call at index 0 and its result at
/// index 1, both under [`TOOL_CALL_ID`], appended by the writer as a live run
/// appends them.
pub fn record_with_tool(
    dir: &Path,
    name: &str,
    prompt: &str,
    command: &str,
    output: &str,
    text: &str,
) -> Recorded {
    record_session(
        dir,
        name,
        prompt,
        text,
        &Shape {
            tool: Some((command, output)),
            ..Shape::default()
        },
    )
}

/// [`record`], for a run that streamed `events` — oneharness's own event shape,
/// each with its `index` — before it closed on `text`: what a harness records
/// when its agent talks, reasons and calls tools in turn.
pub fn record_with_events(
    dir: &Path,
    name: &str,
    prompt: &str,
    events: &[serde_json::Value],
    text: &str,
) -> Recorded {
    record_session(
        dir,
        name,
        prompt,
        text,
        &Shape {
            events,
            ..Shape::default()
        },
    )
}

/// One judge call onejudge makes, as the history record it leaves describes it.
pub struct JudgeCall<'a> {
    /// The directory the judge ran in, slugged into the store's project layer.
    pub project: &'a Path,
    /// The session's human-meaningful name.
    pub name: &'a str,
    /// The composed identity that ran it: `codex:primary`, `claude-code:alternate`.
    pub harness: &'a str,
    /// The history labels onejudge stamps on the call (`role`, `judge`, `session`,
    /// `turn`, …), which the run's pointer line carries as well.
    pub labels: &'a [(&'a str, &'a str)],
    /// The run's pointer file, where the engine names the call there as it begins.
    pub pointer_file: Option<&'a Path>,
    pub prompt: &'a str,
    /// What it streamed, in oneharness's own event shape.
    pub events: &'a [serde_json::Value],
}

/// Record one judge call that finished on `text`: what a supervisor's or a
/// verdict judge's invocation leaves.
pub fn record_judged(dir: &Path, call: &JudgeCall<'_>, text: &str) -> Recorded {
    let composed = composed_labels(call.labels);
    let pointed = call.pointer_file.map(|pointer_file| Pointed {
        pointer_file,
        labels: &composed,
    });
    record_session(
        dir,
        call.name,
        call.prompt,
        text,
        &Shape {
            project: Some(call.project),
            harness: call.harness,
            labels: Some(call.labels),
            pointed: pointed.as_ref(),
            events: call.events,
            measured: true,
            ..Shape::default()
        },
    )
}

/// A judge call still running: begun, its events so far appended, and no
/// closing record — what its history file holds while the judge works.
pub struct Judging {
    writer: HistoryWriter,
    history_id: oneharness_core::domain::history::HistoryId,
    harness: String,
    /// Where it is being written, as [`Recorded`] names a finished one.
    pub recorded: Recorded,
}

impl Judging {
    /// Append one more event the judge streamed, as oneharness appends it.
    pub fn append(&self, event: &serde_json::Value) {
        self.writer
            .append_event(
                self.history_id,
                &self.harness,
                serde_json::from_value(event.clone()).expect("the event oneharness streams"),
            )
            .expect("append the event the judge streamed");
    }
}

/// Begin one judge call and append `call.events`, leaving it running.
pub fn begin_judging(dir: &Path, call: &JudgeCall<'_>) -> Judging {
    fs::create_dir_all(call.project).expect("the project the judge ran in");
    let labels = HistoryLabels::new(
        call.labels
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect(),
    )
    .expect("the labels onejudge stamps");
    let writer = HistoryWriter::open(dir, call.project, call.name, labels)
        .expect("open the history store")
        .with_pointer_file(call.pointer_file.map(Path::to_path_buf));
    let identity: HarnessIdentity = call.harness.parse().expect("an identity");
    let history_id = writer.begin_harness_run(&identity, call.prompt);
    let path = writer.path().to_path_buf();
    let judging = Judging {
        history_id,
        harness: call.harness.to_owned(),
        recorded: Recorded {
            history_id: history_id.to_string(),
            dir: fs::canonicalize(dir).expect("the store the writer opened"),
            project: named(path.parent().expect("the project directory")),
            session: path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .expect("the session file's stem")
                .to_owned(),
            path,
            in_flight: Some(history_id.to_string()),
        },
        writer,
    };
    for event in call.events {
        judging.append(event);
    }
    judging
}

/// A label set in oneharness's `key=value,…` wire format.
fn composed_labels(labels: &[(&str, &str)]) -> String {
    labels
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join(",")
}

/// The identity the harness minted for the call [`record_with_tool`] records.
pub const TOOL_CALL_ID: &str = "toolu_01RecordedCall";

/// A session launched under a run the engine stamped: the labels the launch
/// carried, and the pointer file every harness run of it appends a line to.
///
/// What the engine overlays on every dispatch, in the writer's own terms —
/// `ONEHARNESS_HISTORY_LABELS` as the session's labels and
/// `ONEHARNESS_HISTORY_POINTER_FILE` as the file the run's `agents` verb reads
/// — so a store written this way is what a run the engine launched leaves
/// behind, and nothing here spells a pointer line: the writer does.
pub struct Pointed<'a> {
    /// The run's pointer file, `RunPaths::oneharness_sessions()`.
    pub pointer_file: &'a Path,
    /// oneharness's wire format for a label set: `key=value`, comma-separated,
    /// which is what `onepipeline::agents::compose_labels` renders.
    pub labels: &'a str,
}

/// [`record`], for one harness run of a session launched under a run.
///
/// The line the writer appends names the store, the project slug and the
/// session stem exactly as [`Recorded`] reads them back, which is what lets a
/// journey open the served entry to the file the writer wrote.
pub fn record_pointed(
    dir: &Path,
    pointed: &Pointed<'_>,
    name: &str,
    prompt: &str,
    text: &str,
) -> Recorded {
    record_session(
        dir,
        name,
        prompt,
        text,
        &Shape {
            pointed: Some(pointed),
            ..Shape::default()
        },
    )
}

/// Everything about a recorded session beyond what it was asked and said, each
/// left as an ordinary run has it unless an entry point above sets it.
struct Shape<'a> {
    /// The directory the harness ran in; beside the store when `None`.
    project: Option<&'a Path>,
    model: Model<'a>,
    pointed: Option<&'a Pointed<'a>>,
    /// Whether the run streamed what it said as an event before it finished.
    streamed: bool,
    /// What a second, unfinished run of the session has said so far.
    in_flight: Option<&'a str>,
    /// One shell call the run made, and what it returned.
    tool: Option<(&'a str, &'a str)>,
    /// Events the run streamed, in oneharness's own shape.
    events: &'a [serde_json::Value],
    /// The composed identity that ran it.
    harness: &'a str,
    /// The history labels it was recorded under, where not a pointed launch's.
    labels: Option<&'a [(&'a str, &'a str)]>,
    /// Whether the run closed with its provider and tool time measured, as a
    /// trace-capable harness (codex) closes every run and as every run whose
    /// tool calls carry their own timing must.
    measured: bool,
}

impl Default for Shape<'_> {
    fn default() -> Self {
        Self {
            project: None,
            model: Model::Unreported,
            pointed: None,
            streamed: false,
            in_flight: None,
            tool: None,
            events: &[],
            harness: "claude-code:alternate",
            labels: None,
            measured: false,
        }
    }
}

fn record_session(dir: &Path, name: &str, prompt: &str, text: &str, shape: &Shape<'_>) -> Recorded {
    let Shape {
        project,
        model,
        pointed,
        streamed,
        in_flight,
        tool,
        events,
        harness,
        labels: stamped,
        measured,
    } = *shape;
    // The directory the harness ran in. oneharness canonicalizes it and slugs
    // the result into the store's project layer, so it has to be a real one.
    let project = project.map_or_else(|| dir.join("project"), Path::to_path_buf);
    fs::create_dir_all(&project).expect("the project the harness ran in");
    let labels = match (pointed, stamped) {
        (Some(pointed), _) => parse_labels(pointed.labels.split(',').map(str::trim))
            .expect("the labels the engine composed"),
        (None, Some(stamped)) => HistoryLabels::new(
            stamped
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect(),
        )
        .expect("the labels onejudge stamps"),
        (None, None) => HistoryLabels::new(BTreeMap::new()).expect("no labels"),
    };
    let writer = HistoryWriter::open(dir, &project, name, labels)
        .expect("open the history store")
        .with_pointer_file(pointed.map(|pointed| pointed.pointer_file.to_path_buf()));
    // The identity the fixture result below reports, begun the way oneharness
    // begins one: this is what appends the pointer line.
    let identity: HarnessIdentity = harness.parse().expect("an identity");
    let history_id = writer.begin_harness_run(&identity, prompt);
    if streamed {
        writer
            .append_event(history_id, harness, message(text))
            .expect("append the event the run streamed");
    }
    if let Some((command, output)) = tool {
        for event in [
            json!({ "kind": "tool_call", "name": "Bash", "input": { "command": command },
                    "index": 0, "tool_call_id": TOOL_CALL_ID }),
            json!({ "kind": "tool_result", "name": "Bash", "output": output,
                    "index": 1, "tool_call_id": TOOL_CALL_ID }),
        ] {
            writer
                .append_event(
                    history_id,
                    harness,
                    serde_json::from_value(event).expect("the event oneharness streams"),
                )
                .expect("append the call the run made");
        }
    }
    for event in events {
        writer
            .append_event(
                history_id,
                harness,
                serde_json::from_value(event.clone()).expect("the event oneharness streams"),
            )
            .expect("append the event the run streamed");
    }
    let result = result(harness, prompt, text, model, measured);
    writer
        .append_streamed(
            history_id,
            PermissionMode::Default,
            result.model.as_deref(),
            prompt,
            &result,
            &BTreeSet::new(),
        )
        .expect("append the run oneharness had");
    let in_flight = in_flight.map(|said| {
        let running = writer.begin_harness_run(&identity, prompt);
        writer
            .append_event(running, harness, message(said))
            .expect("append the event of the run in flight");
        running.to_string()
    });
    let path = writer.path().to_path_buf();
    Recorded {
        history_id: history_id.to_string(),
        // The writer's own step, over a directory it has now made: the store as
        // every path it records spells it.
        dir: fs::canonicalize(dir).expect("the store the writer opened"),
        project: named(path.parent().expect("the project directory")),
        session: path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .expect("the session file's stem")
            .to_owned(),
        path,
        in_flight,
    }
}

/// The first message event a harness streams, saying `said`.
fn message(said: &str) -> oneharness_core::domain::events::ActionEvent {
    serde_json::from_value(json!({
        "kind": "message",
        "output": said,
        "index": 0,
    }))
    .expect("the event oneharness streams")
}

/// The last component of a path, as the store holds it.
fn named(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .expect("a named directory")
        .to_owned()
}

/// One finished harness run, as oneharness normalizes one.
///
/// Built as the document that library serializes and parsed back into its own
/// type, so a field it renames or requires fails here rather than producing a
/// store the reader silently makes nothing of. The refusal is spelled with that
/// library's own `FailureKind`, so the token this store carries is the one the
/// linked contract declares and not a copy of it.
fn result(
    harness_id: &str,
    prompt: &str,
    text: &str,
    model: Model<'_>,
    measured: bool,
) -> RunResult {
    let (harness, variant) = harness_id
        .split_once(':')
        .expect("a composed identity names its variant");
    let (requested, observed, refused) = match model {
        Model::Observed(model) => (model, Some(model), false),
        Model::Unreported => ("a-model", None, false),
        Model::Refused {
            requested,
            observed,
        } => (requested, Some(observed), true),
    };
    let mut result = json!({
        "harness": harness,
        "variant": variant,
        "harness_id": harness_id,
        "bin": harness,
        "available": true,
        "status": "ok",
        "prompt": Option::<String>::None,
        "model": requested,
        "observed_model": observed,
        "exit_code": 0,
        "duration_ms": 4_200,
        "telemetry": Option::<String>::None,
        "command": [harness, "-p", prompt],
        "output_format": "json",
        "text": text,
        "text_source": "json:result",
        "usage": {
            "input_tokens": 1_200,
            "output_tokens": 340,
            "cache_read_tokens": 800,
            "cache_write_tokens": 120,
            "cost_usd": 0.42,
        },
        "usage_source": "json",
        "session_id": "54e7ad34-ce6d-4979-8b4d-531b88026e15",
        "events": Option::<String>::None,
        "events_source": Option::<String>::None,
        "structured": Option::<String>::None,
        "schema_valid": Option::<bool>::None,
        "schema_attempts": Option::<u32>::None,
        "schema_error": Option::<String>::None,
        "failure_kind": Option::<String>::None,
        "failure_kind_source": Option::<String>::None,
        "stdout": "",
        "stderr": "",
        "error": Option::<String>::None,
    });
    if measured {
        // The run's wall clock and its provider/tool split, as oneharness closes
        // a traced run: the split never exceeds the run, which is 4.2 s.
        result["telemetry"] = json!({
            "source": "provider_measured",
            "started_at": "2026-08-07T12:00:40.000Z",
            "finished_at": "2026-08-07T12:00:44.200Z",
            "model_ms": 3_000,
            "tool_ms": 400,
            "time_to_first_token_ms": 300,
        });
    }
    if refused {
        // Refused before the turn started: no exit code, no text, nothing
        // spent, and the classified kind beside the harness's own words for
        // which model it would have run under.
        result["status"] = json!("nonzero");
        result["exit_code"] = json!(Option::<i32>::None);
        result["text"] = json!(Option::<String>::None);
        result["text_source"] = json!(Option::<String>::None);
        result["usage"] = json!({});
        result["usage_source"] = json!(Option::<String>::None);
        result["failure_kind"] = json!(FailureKind::ModelMismatch);
        result["failure_kind_source"] = json!("jsonrpc:codex-app-server");
        result["error"] = json!(format!(
            "codex would run this turn under \"{}\"",
            observed.unwrap_or_default()
        ));
    }
    serde_json::from_value(result).expect("the run result oneharness normalizes")
}

/// What an `oneharness_session` artifact's `content` is for one finished run:
/// the record oneharness closed it with, whole, less the events — those are the
/// served turn's, read entry by entry through the engine's resolver.
pub fn served_record(record: &impl serde::Serialize) -> String {
    let mut record = serde_json::to_value(record).expect("a record serializes");
    record
        .as_object_mut()
        .expect("a record is an object")
        .shift_remove("events");
    serde_json::to_string_pretty(&record).expect("a record prints")
}
