//! When each tool call of a turn ran, and every call the run recorded for it.
//!
//! Three records can describe one call: the member's stored report, the oneharness
//! history file of the invocation that made it, and the journal's `turn-activity`
//! records. Their calls are joined by call id, or by the event index one invocation
//! numbers them on where either record carries no id, so a call is served once
//! however many of them hold it. `docs/contract.md` (schema 37) states the times' order.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

use oneagentgraph::event::Transcript;
use oneharness_core::domain::events::ActionEvent;
use oneharness_core::domain::file_changes::KIND;
use oneharness_core::domain::history::HistoryLine;
use onepipeline::event::Envelope;
use serde_json::{json, Value};

use super::{answered, file_changes, graph, is_words, millis_of, transcript};

/// The harness whose call is one finished record rather than a call and its result.
const CODEX: &str = "codex";

/// The harness whose call record is always written as the call begins.
const CLAUDE_CODE: &str = "claude-code";

/// Which record a call's times were taken from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TimingSource {
    /// oneharness measured them, in the invocation's history file.
    History,
    /// They are when the journal recorded the call and its result.
    Journal,
    /// No record of the run holds a time for the call.
    None,
}

impl TimingSource {
    const fn as_str(self) -> &'static str {
        match self {
            Self::History => "history",
            Self::Journal => "journal",
            Self::None => "none",
        }
    }
}

/// When something ran, as far as one record says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Span {
    pub(super) started: Option<String>,
    pub(super) finished: Option<String>,
    pub(super) duration_ms: Option<u64>,
}

impl Span {
    /// `started` and `finished` where they are instants this crate can order.
    fn read(
        started: Option<&String>,
        finished: Option<&String>,
        duration_ms: Option<u128>,
    ) -> Self {
        let instant =
            |stamp: Option<&String>| stamp.filter(|stamp| millis_of(stamp).is_some()).cloned();
        Self {
            started: instant(started),
            finished: instant(finished),
            duration_ms: duration_ms.and_then(|length| u64::try_from(length).ok()),
        }
    }

    pub(super) fn placed(&self) -> bool {
        self.started.is_some() || self.finished.is_some()
    }
}

/// One event of an invocation's history file: what it is and when it ran.
struct RecordedEvent {
    kind: String,
    /// Whether it is a call or an observation, rather than words or a later kind.
    tool: bool,
    id: Option<String>,
    span: Span,
}

/// Which half of a tool use a record is.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Side {
    Call,
    Result,
}

impl Side {
    /// The half a record of `kind` is: every kind but the observation's is a call.
    fn of(kind: Option<&str>) -> Self {
        if kind == Some(graph::TOOL_RESULT) {
            Self::Result
        } else {
            Self::Call
        }
    }
}

/// One oneharness invocation, as far as its history file says when it ran and what
/// ran it. What it *said* is read through [`transcript`].
#[derive(Default)]
pub(super) struct Invocation {
    /// The composed identity that ran it, e.g. `codex:primary`.
    harness: Option<String>,
    pub(super) span: Span,
    /// A sealed domain's file, whose times are not served beside its shape.
    sealed: bool,
    events: BTreeMap<u64, RecordedEvent>,
    /// Where the event of each call id is in `events`: the call's, and its result's.
    by_id: HashMap<(String, Side), u64>,
}

impl Invocation {
    /// The index of the call named `id`, where the file holds it.
    pub(super) fn call(&self, id: &str) -> Option<u64> {
        self.by_id.get(&(id.to_owned(), Side::Call)).copied()
    }

    /// When the event at `index` was over, or began where no end is recorded.
    pub(super) fn seen(&self, index: u64) -> Option<String> {
        let span = &self.events.get(&index)?.span;
        span.finished.clone().or_else(|| span.started.clone())
    }

    fn take(&mut self, event: &ActionEvent) {
        let Ok(index) = u64::try_from(event.index) else {
            return;
        };
        if let Some(id) = &event.tool_call_id {
            let side = Side::of(Some(&event.kind));
            self.by_id.insert((id.clone(), side), index);
        }
        self.events.insert(
            index,
            RecordedEvent {
                kind: event.kind.clone(),
                tool: event.is_tool_activity(),
                id: event.tool_call_id.clone(),
                span: Span::read(
                    event.started_at.as_ref(),
                    event.finished_at.as_ref(),
                    event.duration_ms,
                ),
            },
        );
    }
}

/// Every invocation one history file holds, by history id.
type Invocations = Arc<HashMap<String, Arc<Invocation>>>;

/// How many history files' readings are kept.
const FILES_KEPT: usize = 1024;

/// The readings already made, each good while its file's length and modification
/// time stand: a live view asks for the same files on every read.
#[derive(Default)]
struct Kept {
    files: HashMap<PathBuf, ((u64, SystemTime), Invocations)>,
    order: VecDeque<PathBuf>,
}

fn kept() -> &'static Mutex<Kept> {
    static KEPT: OnceLock<Mutex<Kept>> = OnceLock::new();
    KEPT.get_or_init(Mutex::default)
}

/// The invocations of the history file at `path`, which the caller has confined.
fn invocations(path: &Path) -> Option<Invocations> {
    // Taken before the read, so a file that grows meanwhile is read again.
    let metadata = std::fs::metadata(path).ok()?;
    let stamp = (metadata.len(), metadata.modified().ok()?);
    if let Ok(kept) = kept().lock() {
        if let Some((held, read)) = kept.files.get(path) {
            if *held == stamp {
                return Some(Arc::clone(read));
            }
        }
    }
    let text = std::fs::read_to_string(path).ok()?;
    let mut found: HashMap<String, Invocation> = HashMap::new();
    // A line still being written does not parse, and is read once it is whole.
    for line in text
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
    {
        match line {
            HistoryLine::RunStarted(opened) => {
                let run = found.entry(opened.history_id.to_string()).or_default();
                run.harness = Some(opened.harness_id.to_string());
                run.span.started = Some(opened.started.to_string());
                run.sealed |= opened.domain.is_some();
            }
            HistoryLine::Event(line) => {
                let run = found.entry(line.run_id.to_string()).or_default();
                run.harness = line.harness_id.or(Some(line.harness));
                run.take(&line.event);
            }
            HistoryLine::Run(closed) => {
                let run = found.entry(closed.history_id.to_string()).or_default();
                run.harness = closed.harness_id.or(Some(closed.harness));
                run.sealed |= closed.domain.is_some();
                let span = Span::read(
                    closed.started_at.as_ref(),
                    closed.finished_at.as_ref(),
                    closed.duration_ms,
                );
                run.span = Span {
                    started: span.started.or(run.span.started.take()),
                    ..span
                };
            }
        }
    }
    let read: Invocations = Arc::new(
        found
            .into_iter()
            .map(|(id, run)| (id, Arc::new(run)))
            .collect(),
    );
    if let Ok(mut kept) = kept().lock() {
        if kept
            .files
            .insert(path.to_owned(), (stamp, Arc::clone(&read)))
            .is_none()
        {
            kept.order.push_back(path.to_owned());
        }
        while kept.order.len() > FILES_KEPT {
            if let Some(oldest) = kept.order.pop_front() {
                kept.files.remove(&oldest);
            }
        }
    }
    Some(read)
}

/// The invocation `location` names, where its file is there to read and not sealed.
pub(super) fn invocation(location: &Transcript) -> Option<Arc<Invocation>> {
    let path = super::session_file(location)?;
    invocations(&path)?
        .get(&location.history_id.to_string())
        .filter(|run| !run.sealed)
        .cloned()
}

/// One call the journal relayed, as positions among the activities it was read from.
#[derive(Clone, Copy)]
pub(super) enum Relayed {
    /// The call's record, and nothing that answered it.
    Call(usize),
    /// The call's record and the record that answered it.
    Answered { call: usize, result: usize },
    /// An answer to no call the journal relayed.
    Result(usize),
}

impl Relayed {
    /// The record the call is known by: its own, or an answer to no call relayed.
    pub(super) const fn anchor(self) -> usize {
        match self {
            Self::Call(at) | Self::Answered { call: at, .. } | Self::Result(at) => at,
        }
    }

    /// The record that answered the call, where the call itself was relayed too.
    pub(super) const fn answer(self) -> Option<usize> {
        match self {
            Self::Answered { result, .. } => Some(result),
            Self::Call(_) | Self::Result(_) => None,
        }
    }
}

fn text<'a>(event: &'a Envelope, field: &str) -> Option<&'a str> {
    event.payload.get(field).and_then(Value::as_str)
}

/// The index the producer numbered an activity with, or its position where the
/// record carries none.
pub(super) fn index_of(event: &Envelope, position: usize) -> u64 {
    event
        .payload
        .get(graph::INDEX)
        .and_then(Value::as_u64)
        .unwrap_or(position as u64)
}

/// The calls among `activities`, each with the observation that answered it.
///
/// **Joined by what the producer published and never by position**: the identity
/// the harness minted where both sides carry one, else the recorded ordering index
/// ([`answered`]). An observation that answers no call relayed stands on its own.
pub(super) fn relayed(activities: &[&Envelope]) -> Vec<Relayed> {
    let mut calls: Vec<Relayed> = Vec::new();
    // Each unanswered call's place in `calls`, with what an observation is joined by.
    let mut open: Vec<(usize, Option<String>, Option<u64>)> = Vec::new();
    for (position, event) in activities.iter().enumerate() {
        let kind = text(event, graph::KIND);
        if kind.is_some_and(is_words) || file_changes::is_change(event) {
            continue;
        }
        let recorded = event.payload.get(graph::INDEX).and_then(Value::as_u64);
        let identity = text(event, graph::TOOL_CALL_ID);
        // llmlint: ignore[boundary_inputs_validated] `oneagentgraph::event::TurnActivity::kind` is a `String` and not an enum, so there is no closed vocabulary to validate a call's kind against; the one closed word, the observation's, is what this branches on.
        // llmlint: ignore[invalid_states_unrepresentable] same reason: a call's kind is the producing harness's own word, served through verbatim, and a closed enum here would be a second declaration of a vocabulary this crate does not own.
        if kind == Some(graph::TOOL_RESULT) {
            match answered(&open, identity, recorded) {
                Some(at) => {
                    let place = open.remove(at).0;
                    calls[place] = Relayed::Answered {
                        call: calls[place].anchor(),
                        result: position,
                    };
                }
                None => calls.push(Relayed::Result(position)),
            }
            continue;
        }
        open.push((calls.len(), identity.map(str::to_owned), recorded));
        calls.push(Relayed::Call(position));
    }
    calls
}

/// When the journal recorded one call and its result.
struct Seen {
    called: Option<String>,
    answered: Option<String>,
}

/// The journal's calls of one invocation, found by call id or by event index.
#[derive(Default)]
struct SeenCalls {
    calls: Vec<Seen>,
    by_id: HashMap<String, usize>,
    /// Calls by index, each with whether its record carried an id.
    by_index: HashMap<u64, (usize, bool)>,
}

impl SeenCalls {
    fn of(activities: &[&Envelope]) -> Self {
        let mut seen = Self::default();
        let at = |position: usize| Some(activities[position].ts.clone());
        for call in relayed(activities) {
            let anchor = activities[call.anchor()];
            let place = seen.calls.len();
            let id = text(anchor, graph::TOOL_CALL_ID);
            if let Some(id) = id {
                seen.by_id.insert(id.to_owned(), place);
            }
            seen.by_index
                .insert(index_of(anchor, call.anchor()), (place, id.is_some()));
            let (called, answered) = match call {
                Relayed::Call(call) => (at(call), None),
                Relayed::Answered { call, result } => (at(call), at(result)),
                Relayed::Result(result) => (None, at(result)),
            };
            seen.calls.push(Seen { called, answered });
        }
        seen
    }

    fn get(&self, index: u64, id: Option<&str>) -> Option<&Seen> {
        let place = match id.and_then(|id| self.by_id.get(id)) {
            Some(place) => *place,
            None => {
                let (place, named) = *self.by_index.get(&index)?;
                // Two ids that differ are two calls, whatever index they share.
                if named && id.is_some() {
                    return None;
                }
                place
            }
        };
        self.calls.get(place)
    }
}

/// The events of one invocation the journal relayed, by index, across every turn.
pub(super) type Numbered<'a> = [(u64, &'a Envelope)];

/// Which of an invocation's events are one turn's, as ranges of their indices.
///
/// An event is the turn's that relayed it, and one no turn relayed is the turn's
/// that relayed the event before it: a history file several turns share would
/// otherwise serve every turn the calls of all the others.
fn owned(own: &[&Envelope], everyone: &Numbered<'_>) -> Vec<Range<u64>> {
    if everyone.is_empty() {
        return std::iter::once(0..u64::MAX).collect();
    }
    let own: HashSet<(&str, u64)> = own
        .iter()
        .map(|event| (event.stream.as_str(), event.seq))
        .collect();
    let mut ranges = Vec::new();
    let mut from = 0;
    let mut at = everyone.chunk_by(|a, b| a.0 == b.0).peekable();
    while let Some(relays) = at.next() {
        let to = at.peek().map_or(u64::MAX, |next| next[0].0);
        let (_, relayed) = relays[0];
        if own.contains(&(relayed.stream.as_str(), relayed.seq)) {
            ranges.push(from..to);
        }
        from = to;
    }
    ranges
}

/// When the events of one invocation happened: its history file's measurements, and
/// the journal's records of the same events.
pub(super) struct Clock {
    /// Where the invocation is recorded; absent for activities that name none.
    pub(super) location: Option<Transcript>,
    /// The identity the run's own records name for it.
    identity: Option<String>,
    history: Option<Arc<Invocation>>,
    owned: Vec<Range<u64>>,
    calls: SeenCalls,
    /// When the journal recorded each of the agent's own words, by index.
    words: HashMap<u64, String>,
}

impl Clock {
    /// The invocation at `location`, whose events the journal relayed as `activities`
    /// for one turn, and as `everyone` for all of them.
    pub(super) fn of(
        location: Option<Transcript>,
        identity: Option<&str>,
        activities: &[&Envelope],
        everyone: &Numbered<'_>,
    ) -> Self {
        let history = location.as_ref().and_then(invocation);
        let words = activities
            .iter()
            .enumerate()
            .filter(|(_, event)| text(event, graph::KIND).is_some_and(is_words))
            .map(|(position, event)| (index_of(event, position), event.ts.clone()))
            .collect();
        Self {
            location,
            identity: identity.map(str::to_owned),
            history,
            owned: owned(activities, everyone),
            calls: SeenCalls::of(activities),
            words,
        }
    }

    /// The composed identity that ran the invocation, where any record names it.
    pub(super) fn harness(&self) -> Option<&str> {
        self.history
            .as_ref()
            .and_then(|run| run.harness.as_deref())
            .or(self.identity.as_deref())
    }

    /// When the invocation itself ran, as its history file says.
    pub(super) fn span(&self) -> Option<&Span> {
        self.history.as_ref().map(|run| &run.span)
    }

    /// The invocation as its history file holds it, where that was read.
    pub(super) fn invocation(&self) -> Option<&Invocation> {
        self.history.as_deref()
    }

    /// The turn's own file changes in the invocation's history, each with when it
    /// was seen: the end of its window.
    pub(super) fn changes(&self) -> Vec<(u64, Option<String>)> {
        let Some(run) = &self.history else {
            return Vec::new();
        };
        self.owned
            .iter()
            .flat_map(|range| run.events.range(range.clone()))
            .filter(|(_, event)| event.kind == KIND)
            .map(|(index, _)| (*index, run.seen(*index)))
            .collect()
    }

    /// When the agent said or reasoned the words at `index`.
    pub(super) fn said(&self, index: u64) -> Span {
        let measured = self
            .history
            .as_ref()
            .and_then(|run| run.events.get(&index))
            .map(|event| event.span.clone())
            .filter(Span::placed);
        // An item of words is relayed once it is finished.
        measured.unwrap_or_else(|| Span {
            finished: self.words.get(&index).cloned(),
            ..Span::default()
        })
    }

    /// The history file's entry for a call, or for for its result.
    fn measured(&self, index: u64, id: Option<&str>, side: Side) -> Option<&RecordedEvent> {
        let run = self.history.as_ref()?;
        if let Some(at) = id.and_then(|id| run.by_id.get(&(id.to_owned(), side))) {
            return run.events.get(at);
        }
        run.events
            .get(&index)
            .filter(|event| Side::of(Some(&event.kind)) == side)
            .filter(|event| id.is_none() || event.id.is_none())
    }

    /// Writes onto `entry` when it ran and which record says so.
    pub(super) fn stamp(&self, entry: &mut Value, own_output: bool) {
        let index = entry["index"].as_u64().unwrap_or_default();
        let id = entry["toolCallId"].as_str().map(str::to_owned);
        let side = Side::of(entry["kind"].as_str());
        let measured = self
            .measured(index, id.as_deref(), side)
            .map(|event| event.span.clone())
            .unwrap_or_default();
        let (span, source) = if measured.placed() {
            (measured, TimingSource::History)
        } else {
            match self.calls.get(index, id.as_deref()) {
                Some(seen) => (
                    self.journalled(seen, measured.duration_ms, own_output),
                    TimingSource::Journal,
                ),
                None => (Span::default(), TimingSource::None),
            }
        };
        if let Some(started) = span.started {
            entry["startedAt"] = json!(started);
        }
        if let Some(finished) = span.finished {
            entry["finishedAt"] = json!(finished);
        }
        if let Some(length) = span.duration_ms {
            entry["durationMs"] = json!(length);
        }
        entry["timingSource"] = json!(source.as_str());
    }

    /// A call's times as the journal's records of it and of its result give them.
    ///
    /// A harness that writes one record per call writes it once the call is over, so
    /// that record's time is the call's end; `length` is what history measured, if
    /// anything did.
    fn journalled(&self, seen: &Seen, length: Option<u64>, own_output: bool) -> Span {
        let one_record = match self.harness().and_then(|named| named.split(':').next()) {
            Some(CODEX) => true,
            Some(CLAUDE_CODE) => false,
            _ => own_output,
        };
        match (&seen.called, &seen.answered) {
            (Some(called), None) if one_record => Span {
                started: None,
                finished: Some(called.clone()),
                duration_ms: length,
            },
            (started, finished) => Span {
                duration_ms: started
                    .as_deref()
                    .and_then(millis_of)
                    .zip(finished.as_deref().and_then(millis_of))
                    .and_then(|(from, to)| u64::try_from(to.checked_sub(from)?).ok()),
                started: started.clone(),
                finished: finished.clone(),
            },
        }
    }
}

/// One entry of a turn's `tools`, with what it is joined to the other records by.
pub(super) struct Entry {
    value: Value,
    /// Which of the turn's invocations made it, as a position among its clocks.
    ran: usize,
    /// Whether the record of the call itself carries what the call returned.
    own_output: bool,
    /// The index of the observation folded onto it, where one was.
    answer: Option<u64>,
}

impl Entry {
    /// An entry read whole out of a report or a history file.
    pub(super) fn recorded(value: Value, ran: usize) -> Self {
        Self {
            own_output: value["output"].is_string(),
            value,
            ran,
            answer: None,
        }
    }

    /// An entry folded from the journal's records of a call, with the index of the
    /// observation that answered it.
    pub(super) fn journalled(
        value: Value,
        ran: usize,
        own_output: bool,
        answer: Option<u64>,
    ) -> Self {
        Self {
            value,
            ran,
            own_output,
            answer,
        }
    }

    fn id(&self) -> Option<&str> {
        self.value["toolCallId"].as_str()
    }

    fn index(&self) -> u64 {
        self.value["index"].as_u64().unwrap_or_default()
    }

    fn side(&self) -> Side {
        Side::of(self.value["kind"].as_str())
    }
}

/// The entries of a turn's `tools` while its records are joined, found by call id
/// or, where either record carries none, by the invocation and event index.
#[derive(Default)]
pub(super) struct Calls {
    entries: Vec<Entry>,
    by_id: HashMap<(String, Side), usize>,
    by_index: HashMap<(usize, u64, Side), usize>,
}

impl Calls {
    pub(super) fn of(entries: impl IntoIterator<Item = Entry>) -> Self {
        let mut calls = Self::default();
        for entry in entries {
            calls.push(entry);
        }
        calls
    }

    fn push(&mut self, entry: Entry) {
        let at = self.entries.len();
        let side = entry.side();
        let id = entry.id().map(str::to_owned);
        self.by_index.insert((entry.ran, entry.index(), side), at);
        if let Some(answer) = entry.answer {
            self.by_index.insert((entry.ran, answer, Side::Result), at);
            if let Some(id) = &id {
                self.by_id.insert((id.clone(), Side::Result), at);
            }
        }
        if let Some(id) = id {
            self.by_id.insert((id, side), at);
        }
        self.entries.push(entry);
    }

    /// Where the entry already serving an event another record describes is.
    fn holding(&self, ran: usize, index: u64, id: Option<&str>, side: Side) -> Option<usize> {
        if let Some(at) = id.and_then(|id| self.by_id.get(&(id.to_owned(), side))) {
            return Some(*at);
        }
        let at = *self.by_index.get(&(ran, index, side))?;
        (id.is_none() || self.entries[at].id().is_none()).then_some(at)
    }

    /// Adds every call of the turn its history files hold and no entry serves yet.
    pub(super) fn add_recorded(&mut self, clocks: &[Clock]) {
        for (ran, clock) in clocks.iter().enumerate() {
            let (Some(location), Some(history)) = (&clock.location, &clock.history) else {
                continue;
            };
            let recorded = clock
                .owned
                .iter()
                .flat_map(|range| history.events.range(range.clone()))
                .filter(|(_, event)| event.tool);
            for (&index, event) in recorded {
                let side = Side::of(Some(&event.kind));
                let id = event.id.as_deref();
                if let Some(at) = self.holding(ran, index, id, side) {
                    // Known by its id from here on, so the journal's record of the
                    // same call, which names it, joins this entry too.
                    if let (None, Some(id)) = (self.entries[at].id(), id) {
                        self.entries[at].value["toolCallId"] = json!(id);
                        self.by_id.insert((id.to_owned(), side), at);
                    }
                    continue;
                }
                let read = transcript::entry(location, index);
                let (input, output) = read
                    .tool()
                    .unwrap_or_else(|| (None, Some(read.description())));
                let mut value = json!({
                    "index": index,
                    "kind": event.kind,
                    "name": read.text().and_then(transcript::tool_name),
                    "input": input,
                    "output": output,
                });
                if let Some(id) = id {
                    value["toolCallId"] = json!(id);
                }
                self.push(Entry::recorded(value, ran));
            }
        }
    }

    /// Adds every call the journal relayed and no entry serves yet, each built by
    /// `read` from its records.
    pub(super) fn add_relayed(
        &mut self,
        activities: &[&Envelope],
        ran: impl Fn(&Envelope) -> usize,
        read: impl Fn(&Relayed) -> Entry,
    ) {
        for call in relayed(activities) {
            let event = activities[call.anchor()];
            let index = index_of(event, call.anchor());
            let id = text(event, graph::TOOL_CALL_ID);
            let side = match call {
                Relayed::Call(_) | Relayed::Answered { .. } => Side::Call,
                Relayed::Result(_) => Side::Result,
            };
            if self.holding(ran(event), index, id, side).is_none() {
                self.push(read(&call));
            }
        }
    }

    /// The wire's `tools`: in the order the turn made them, each call carrying when
    /// it ran. An observation served beside its call carries no time of its own,
    /// because the call's span already ends with it.
    pub(super) fn timed(mut self, clocks: &[Clock]) -> Vec<Value> {
        self.entries.sort_by_key(|entry| (entry.ran, entry.index()));
        let called: HashSet<String> = self
            .entries
            .iter()
            .filter(|entry| entry.side() == Side::Call)
            .filter_map(|entry| entry.id().map(str::to_owned))
            .collect();
        // Calls that named no id and are still to be answered by a later entry.
        let mut unnamed = 0_usize;
        self.entries
            .into_iter()
            .map(|mut entry| {
                let answers = match (entry.side(), entry.id()) {
                    (Side::Result, Some(id)) => called.contains(id),
                    (Side::Result, None) => {
                        let open = unnamed > 0;
                        unnamed = unnamed.saturating_sub(1);
                        open
                    }
                    (Side::Call, None) if entry.answer.is_none() && !entry.own_output => {
                        unnamed += 1;
                        false
                    }
                    _ => false,
                };
                if !answers {
                    match clocks.get(entry.ran) {
                        Some(clock) => clock.stamp(&mut entry.value, entry.own_output),
                        None => {
                            entry.value["timingSource"] = json!(TimingSource::None.as_str());
                        }
                    }
                }
                entry.value
            })
            .collect()
    }
}
