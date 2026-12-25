//! Which node made which change: the repository, branch, head and landed commit
//! each node's publication recorded, for every run under the runs root.
//!
//! Read off the runs' own journals and nothing else — never matched by a time, a
//! title or a run's name. A journal only grows, so each is read once and then
//! from where the last reading ended: asking again costs one listing of the root
//! and one metadata lookup per run.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use onebudgetspec_core::history::Unit;
use onepipeline::event::{Envelope, Source};
use onepipeline::views::RunPaths;
use serde::Serialize;
use serde_json::Value;
use url::Url;

use crate::contract::{CommitSha, NodeId, RunId};
use crate::payload::vcs;

/// The host whose repositories budgets are read of.
const HOST: &str = "github.com";

/// The records that name a change's head commit under `head`.
const HEADS: [&str; 4] = [
    vcs::PUSH,
    vcs::CHECKS_SETTLED,
    vcs::CHANGE_MERGED,
    vcs::PUBLICATION_RESUMED,
];

/// What a line must hold to be worth parsing: the journal's other records say
/// nothing about a change, and a run relays a hundred thousand of them.
const TELLING: [&str; 4] = [
    "\"vcs\"",
    "\"node-settled\"",
    "\"node-dispatched\"",
    "\"edit-committed\"",
];

/// A repository on [`HOST`], as onebudgetspec names one: `owner/name`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub(super) struct Repository(String);

impl Repository {
    /// The one `path` starts with, as an address on the host does.
    fn at(path: &str) -> Option<Self> {
        let mut parts = path.split('/').filter(|part| !part.is_empty());
        let name = format!("{}/{}", parts.next()?, parts.next()?);
        Unit::new(name.clone())
            .problem()
            .is_none()
            .then_some(Self(name))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// One node's change, as its run recorded it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Change {
    pub node: NodeId,
    pub unit: Repository,
    /// The node's branch.
    pub reference: String,
    /// The last head commit the run recorded for the change.
    pub head: Option<CommitSha>,
    /// The commit it landed as.
    pub commit: Option<CommitSha>,
    /// The change request.
    pub url: Option<Url>,
    /// Whether a result may still be on its way: the node has not settled, or a
    /// check of its change was last seen unfinished.
    pub awaited: bool,
}

/// What one node's records said so far.
#[derive(Debug, Default)]
struct NodeFold {
    branch: Option<String>,
    base: Option<String>,
    identity: Option<String>,
    url: Option<Url>,
    head: Option<CommitSha>,
    landed: Option<CommitSha>,
    settled: bool,
    dropped: bool,
    /// Each check of the newest head, and whether it was last seen finished.
    checks: HashMap<String, bool>,
}

/// One run's journal as far as it has been read.
#[derive(Debug, Default)]
struct RunFold {
    read: u64,
    modified: Option<SystemTime>,
    nodes: BTreeMap<NodeId, NodeFold>,
    /// The node each stream relayed without a node label belongs to: a change
    /// landed outside its node's own session is recorded so.
    streams: HashMap<String, NodeId>,
}

/// Every change the runs under one root made.
#[derive(Debug, Default)]
pub(super) struct Index {
    runs: BTreeMap<RunId, RunFold>,
}

impl Index {
    /// Read whatever the runs under `root` recorded since this was last asked.
    ///
    /// A run whose journal cannot be read keeps what was read of it: this says
    /// which changes are known, and a run's own routes are where an unreadable
    /// one is reported.
    pub fn refresh(&mut self, root: &Path) -> std::io::Result<()> {
        let mut held = BTreeMap::new();
        for entry in std::fs::read_dir(root)?.flatten() {
            let Some(run) = entry
                .file_name()
                .to_str()
                .and_then(|name| RunId::try_from(name.to_owned()).ok())
            else {
                continue;
            };
            let journal: PathBuf = RunPaths::under(root, run.as_str()).journal();
            let Ok(metadata) = std::fs::metadata(&journal) else {
                continue;
            };
            let mut fold = self.runs.remove(&run).unwrap_or_default();
            let modified = metadata.modified().ok();
            if metadata.len() < fold.read {
                fold = RunFold::default();
            }
            if metadata.len() != fold.read || modified != fold.modified {
                if let Err(unread) = fold.read_on(&journal) {
                    eprintln!("onepipeline-api: no newer changes read for {run}: {unread}");
                }
                fold.modified = modified;
            }
            held.insert(run, fold);
        }
        self.runs = held;
        Ok(())
    }

    /// The changes of `run`'s nodes, by node.
    pub fn of_run(&self, run: &RunId) -> Vec<Change> {
        self.runs
            .get(run)
            .into_iter()
            .flat_map(|fold| &fold.nodes)
            .filter_map(|(node, fold)| fold.change(node))
            .collect()
    }

    /// Every repository these changes are of, each on the base branch most of
    /// its changes were made against.
    pub fn units(&self) -> Vec<Unit> {
        let mut bases: BTreeMap<Repository, BTreeMap<&str, usize>> = BTreeMap::new();
        for (node, fold) in self.runs.values().flat_map(|fold| &fold.nodes) {
            if let Some(change) = fold.change(node) {
                let votes = bases.entry(change.unit).or_default();
                if let Some(base) = fold.base.as_deref() {
                    *votes.entry(base).or_default() += 1;
                }
            }
        }
        bases
            .into_iter()
            .map(|(repository, votes)| {
                let unit = Unit::new(repository.0);
                match votes.into_iter().max_by_key(|(_, count)| *count) {
                    Some((base, _)) => unit.on(base),
                    None => unit,
                }
            })
            .collect()
    }

    /// The run and node that landed `sha`, the newest run by name where several
    /// recorded it.
    pub fn landed(&self, sha: &CommitSha) -> Option<(&RunId, &NodeId)> {
        self.runs.iter().rev().find_map(|(run, fold)| {
            fold.nodes
                .iter()
                .find(|(_, node)| !node.dropped && node.landed.as_ref() == Some(sha))
                .map(|(node, _)| (run, node))
        })
    }
}

/// The repository a record is labelled with, host first.
fn identity_of(event: &Envelope) -> Option<&str> {
    event.labels.extra.get("identity").and_then(Value::as_str)
}

impl RunFold {
    /// Fold every whole line past what was read. A line still being written has
    /// no newline yet and is left for the next reading.
    fn read_on(&mut self, journal: &Path) -> std::io::Result<()> {
        let mut file = std::fs::File::open(journal)?;
        file.seek(SeekFrom::Start(self.read))?;
        let mut lines = BufReader::with_capacity(1 << 16, file);
        let mut line = Vec::new();
        loop {
            line.clear();
            let read = lines.read_until(b'\n', &mut line)?;
            if line.last() != Some(&b'\n') {
                return Ok(());
            }
            self.read += read as u64;
            let Ok(text) = std::str::from_utf8(&line) else {
                continue;
            };
            if TELLING.iter().any(|word| text.contains(word)) {
                if let Ok(event) = serde_json::from_str::<Envelope>(text) {
                    self.fold(&event);
                }
            }
        }
    }

    fn fold(&mut self, event: &Envelope) {
        if event.source == Source::Pipeline {
            self.fold_engine(event);
            return;
        }
        if event.source != Source::Vcs {
            return;
        }
        let node = match event.labels.node.as_deref() {
            Some(node) => match NodeId::try_from(node) {
                Ok(node) => node,
                Err(_) => return,
            },
            None => match self.node_of(event) {
                Some(node) => node,
                None => return,
            },
        };
        self.nodes.entry(node).or_default().fold(event);
    }

    /// The node an unlabelled record is about: the one whose change request or
    /// branch it names, and from then on every record of the same stream.
    fn node_of(&mut self, event: &Envelope) -> Option<NodeId> {
        if let Some(node) = self.streams.get(&event.stream) {
            return Some(node.clone());
        }
        let said = |key: &str| event.payload.get(key).and_then(Value::as_str);
        let url = said("url").and_then(|url| Url::parse(url).ok());
        let branch = said("branch");
        let identity = identity_of(event);
        let node = self
            .nodes
            .iter()
            .find(|(_, node)| {
                (url.is_some() && node.url == url)
                    || (branch.is_some()
                        && node.branch.as_deref() == branch
                        && node.identity.as_deref() == identity)
            })
            .map(|(node, _)| node.clone())?;
        self.streams.insert(event.stream.clone(), node.clone());
        Some(node)
    }

    /// The engine's own word on where a node stands.
    fn fold_engine(&mut self, event: &Envelope) {
        let kind = event.kind.0.as_str();
        if kind == "edit-committed" {
            let operations = event.payload.get("operations").and_then(Value::as_array);
            for operation in operations.into_iter().flatten() {
                let said = |key: &str| operation.get(key).and_then(Value::as_str);
                let node = said("node").and_then(|node| NodeId::try_from(node).ok());
                let (Some(kind), Some(node)) = (said("kind"), node) else {
                    continue;
                };
                match kind {
                    "node-dropped" => {
                        self.nodes.entry(node).or_default().dropped = true;
                    }
                    "node-added" => {
                        self.nodes.entry(node).or_default().dropped = false;
                    }
                    "node-requeued" => {
                        self.nodes.entry(node).or_default().settled = false;
                    }
                    _ => {}
                }
            }
            return;
        }
        let settled = match kind {
            "node-settled" => true,
            "node-dispatched" => false,
            _ => return,
        };
        if let Some(Ok(node)) = event.labels.node.as_deref().map(NodeId::try_from) {
            self.nodes.entry(node).or_default().settled = settled;
        }
    }
}

impl NodeFold {
    fn fold(&mut self, event: &Envelope) {
        let said = |key: &str| {
            event
                .payload
                .get(key)
                .and_then(Value::as_str)
                .filter(|value| !value.trim().is_empty())
        };
        let kind = event.kind.0.as_str();
        if let Some(identity) = identity_of(event) {
            self.identity = Some(identity.to_owned());
        }
        if kind == vcs::SESSION_OPENED {
            if let Some(branch) = said("branch") {
                // Another branch is another change: nothing recorded for the one
                // before is this one's.
                if self.branch.as_deref() != Some(branch) {
                    let (settled, dropped) = (self.settled, self.dropped);
                    let identity = self.identity.take();
                    *self = Self {
                        branch: Some(branch.to_owned()),
                        identity,
                        settled,
                        dropped,
                        ..Self::default()
                    };
                }
            }
        }
        if [
            vcs::SESSION_OPENED,
            vcs::CHANGE_OPENED,
            vcs::MERGE_COMPLETED,
        ]
        .contains(&kind)
        {
            if let Some(base) = said("base") {
                self.base = Some(base.to_owned());
            }
        }
        if [vcs::CHANGE_OPENED, vcs::CHANGE_MERGED].contains(&kind) {
            if let Some(url) = said("url").and_then(|url| Url::parse(url).ok()) {
                self.url = Some(url);
            }
        }
        if HEADS.contains(&kind) {
            let elsewhere = said("branch").is_some_and(|branch| {
                self.branch
                    .as_deref()
                    .is_some_and(|recorded| recorded != branch)
            });
            let head = said("head").and_then(|head| CommitSha::try_from(head).ok());
            if let (false, Some(head)) = (elsewhere, head) {
                if self.head.as_ref() != Some(&head) {
                    self.head = Some(head);
                    self.checks.clear();
                }
            }
        }
        if [vcs::CHANGE_MERGED, vcs::MERGE_COMPLETED].contains(&kind) {
            if let Some(sha) = said("sha").and_then(|sha| CommitSha::try_from(sha).ok()) {
                self.landed = Some(sha);
            }
        }
        if kind == vcs::CHANGE_CHECK {
            if let Some(name) = said("name") {
                let finished = said("conclusion").is_some() || said("status") == Some("completed");
                self.checks.insert(name.to_owned(), finished);
            }
        }
    }

    /// This node's change, or `None` for one that made none on [`HOST`].
    fn change(&self, node: &NodeId) -> Option<Change> {
        if self.dropped || (self.url.is_none() && self.landed.is_none()) {
            return None;
        }
        Some(Change {
            node: node.clone(),
            unit: self.repository()?,
            reference: self.branch.clone()?,
            head: self.head.clone(),
            commit: self.landed.clone(),
            url: self.url.clone(),
            awaited: !self.settled || self.checks.values().any(|finished| !finished),
        })
    }

    /// The repository: the one the change request's address names, else the one
    /// the records were labelled with.
    fn repository(&self) -> Option<Repository> {
        match &self.url {
            Some(url) if url.host_str() == Some(HOST) => Repository::at(url.path()),
            Some(_) => None,
            None => {
                let path = self.identity.as_deref()?.strip_prefix(HOST)?;
                Repository::at(path.strip_prefix('/')?)
            }
        }
    }
}
