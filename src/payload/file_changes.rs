//! The files a turn changed, as `oneharness_core::domain::file_changes` records them.
//!
//! A change is an ordinary event of an invocation's history file whose kind is
//! [`KIND`]: a small summary and one unified diff. Every reading here but
//! [`open`] serves the summary alone, cut to [`LISTED_FILES`] files with its
//! totals, and [`open`] is the one that serves the diff.

use oneagentgraph::event::Transcript;
use oneharness_core::domain::file_changes::{FilesChanged, KIND};
use onepipeline::agents::{AgentScope, NODE_LABEL};
use onepipeline::event::Envelope;
use onepipeline::views::transcript::{Text, Why};
use onepipeline::views::{RunPaths, RunView};
use serde_json::{json, Map, Value};

use super::{calls, graph, referenced_id, relayed_history, relayed_location, transcript, Located};
use crate::contract::FileChangeId;

/// The most files a timeline row or a conversation turn lists of one change; the
/// route that opens it lists every file its history holds.
pub(crate) const LISTED_FILES: usize = 20;

/// Whether an activity record is a change rather than a call or words.
pub(crate) fn is_change(event: &Envelope) -> bool {
    event.payload.get(graph::KIND).and_then(Value::as_str) == Some(KIND)
}

fn listed(summary: &FilesChanged) -> Value {
    let mut listed = summary.clone();
    listed.files.truncate(LISTED_FILES);
    json!(listed)
}

/// Every call open at some moment of the change's window, each as what it ran:
/// all of them alike, since the record never says which one made the change.
fn during(
    summary: &FilesChanged,
    location: &Transcript,
    invocation: Option<&calls::Invocation>,
) -> Value {
    summary
        .tool_call_ids
        .iter()
        .map(|id| {
            let id = id.as_str();
            let mut call = json!({ "tool_call_id": id });
            let read = invocation
                .and_then(|run| run.call(id))
                .map(|index| transcript::entry(location, index));
            if let Some(text) = read.as_ref().and_then(transcript::Read::text) {
                call["name"] = json!(transcript::tool_name(text));
                call["description"] = json!(read.as_ref().map(transcript::Read::description));
            }
            call
        })
        .collect()
}

/// What one change reads as beside its id: `during` and its `summary`, which is
/// null where the history no longer holds it.
fn served(
    location: &Transcript,
    index: u64,
    read: &transcript::Read,
    invocation: Option<&calls::Invocation>,
) -> Map<String, Value> {
    let mut change = Map::new();
    let id = FileChangeId::of(&location.history_id.to_string(), index);
    change.insert("id".into(), json!(id));
    let summary = read.change();
    change.insert(
        "during".into(),
        summary.map_or_else(
            || json!([]),
            |summary| during(summary, location, invocation),
        ),
    );
    change.insert("summary".into(), json!(summary.map(listed)));
    change
}

/// A timeline row's `file_change`, off the record it stands for and what that
/// record reads as. `None` for any other record, and for a sealed one, which is
/// served as its shape and names no id to open.
pub(super) fn of_record(event: &Envelope, read: &transcript::Read) -> Option<Value> {
    if !is_change(event) || read.sealed().is_some() {
        return None;
    }
    let index = event.payload.get(graph::INDEX).and_then(Value::as_u64);
    let Some((location, index)) = transcript::referenced(event).zip(index) else {
        // A turn recorded with history off: only that something changed is known.
        return Some(json!({ "during": [], "summary": null }));
    };
    let invocation = read
        .change()
        .filter(|summary| !summary.tool_call_ids.is_empty())
        .and_then(|_| calls::invocation(&location));
    Some(Value::Object(served(
        &location,
        index,
        read,
        invocation.as_deref(),
    )))
}

/// A conversation turn's `fileChanges`: every change its invocations' history
/// files hold, then any the journal relayed from a file that is gone. A reason
/// nothing could be recorded is listed once however often the turn met it.
pub(super) fn of_turn(clocks: &[calls::Clock], relayed: &[&Envelope]) -> Vec<Value> {
    let mut changes: Vec<Value> = Vec::new();
    let mut why_not = std::collections::HashSet::new();
    for clock in clocks {
        let (Some(location), Some(invocation)) = (&clock.location, clock.invocation()) else {
            continue;
        };
        for (index, at) in clock.changes() {
            let read = transcript::entry(location, index);
            let repeated = read
                .change()
                .and_then(|summary| summary.unavailable.as_ref())
                .is_some_and(|why| !why_not.insert(why.as_str().to_owned()));
            if !repeated {
                let mut change = served(location, index, &read, Some(invocation));
                change.insert("index".into(), json!(index));
                change.insert("at".into(), json!(at));
                changes.push(Value::Object(change));
            }
        }
    }
    let read_from = |id: &str| {
        clocks.iter().any(|clock| {
            clock.invocation().is_some()
                && clock
                    .location
                    .as_ref()
                    .is_some_and(|location| location.history_id.to_string() == id)
        })
    };
    for event in relayed.iter().filter(|event| is_change(event)) {
        if referenced_id(event).is_some_and(read_from) {
            continue;
        }
        let Some(read) = transcript::read(event, None) else {
            continue;
        };
        if let Some(mut change) = of_record(event, &read) {
            change["index"] = json!(event.payload.get(graph::INDEX));
            change["at"] = json!(event.ts);
            changes.push(change);
        }
    }
    changes
}

/// Why one change's content is not served.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refused {
    /// No record of the run names a change by that id.
    NotFound,
    /// The run names it, and its history file is gone or cannot be read.
    Unavailable,
    /// Its node is sealed in this domain.
    Sealed(String),
}

/// Where the run says a change's invocation was recorded, and the node it ran at.
pub(crate) struct Named {
    location: Located,
    node: Option<String>,
    /// When the journal relayed the record naming it, for a change its history
    /// gives no time.
    at: Option<String>,
}

/// Where `invocation`, which a change's id names, was recorded: off the run's pointer
/// file, or `None` where that file does not name it. Asked before [`relayed`],
/// because it reads none of the run's journal.
pub(crate) fn pointed(paths: &RunPaths, invocation: &str) -> Option<Result<Named, Refused>> {
    let agents = onepipeline::verbs::agents(paths, AgentScope::Run).ok()?;
    agents.sessions.iter().find_map(|session| {
        if let Some(domain) = &session.domain {
            return (session.history_session == invocation)
                .then(|| Err(Refused::Sealed(domain.clone())));
        }
        let run = session
            .runs
            .iter()
            .find(|run| run.history_id.to_string() == invocation)?;
        let location = Located::of(
            Some(&session.history_dir),
            &session.history_project,
            &session.history_session,
            invocation,
        );
        Some(
            location
                .map(|location| Named {
                    location,
                    node: session.labels.as_map().get(NODE_LABEL).cloned(),
                    at: Some(run.started.to_string()),
                })
                .ok_or(Refused::Unavailable),
        )
    })
}

/// The same, off the run's own records.
pub(crate) fn relayed(view: &RunView, invocation: &str) -> Option<Result<Named, Refused>> {
    let event = view.events.iter().find(|event| {
        referenced_id(event) == Some(invocation) || relayed_history(event) == Some(invocation)
    })?;
    let location = match transcript::referenced(event) {
        Some(location) => Located::of(
            Some(&location.history_dir),
            &location.history_project,
            &location.history_session,
            invocation,
        ),
        None => relayed_location(event),
    };
    Some(
        location
            .map(|location| Named {
                location,
                node: event.labels.node.clone(),
                at: Some(event.ts.clone()),
            })
            .ok_or(Refused::Unavailable),
    )
}

/// One change whole, its diff included: `{id, node, at, during, summary, patch}`.
pub(crate) fn open(named: Named, index: u64) -> Result<Value, Refused> {
    let location = &named.location.0;
    let (summary, patch) = match transcript::whole(location, index) {
        Ok(Text::FileChanges { summary, patch }) => (summary, patch),
        // An entry of another kind is no change, as an index past the end is none.
        Ok(_) => return Err(Refused::NotFound),
        Err(unresolved) => {
            return Err(match unresolved.why {
                Why::MissingEntry => Refused::NotFound,
                Why::MissingFile | Why::Unreadable => Refused::Unavailable,
            })
        }
    };
    let ran = calls::invocation(location);
    Ok(json!({
        "id": FileChangeId::of(&location.history_id.to_string(), index),
        "node": named.node,
        "at": ran
            .as_deref()
            .and_then(|run| run.seen(index))
            .or(named.at),
        "during": during(&summary, location, ran.as_deref()),
        "summary": summary,
        "patch": patch,
    }))
}
