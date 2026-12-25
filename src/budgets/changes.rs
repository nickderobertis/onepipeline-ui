//! Which node made which change: the repository, branch, head and landed commit
//! each node's publication recorded, for every run under the runs root.
//!
//! Read off the runs' own journals and nothing else — never matched by a time, a
//! title or a run's name. A journal only grows, so each is read once and then
//! from where the last reading ended: asking again costs one listing of the root
//! and one metadata lookup per run.
//!
//! `tests/contract.rs` holds the `onevcs` record kinds read here ([`vcs`]) to that
//! library's own, and the budget journeys hold each of the engine's records they
//! serve to the schema it publishes for the kind (`tests/support/journal_schema.rs`).
//! `onevcs` publishes neither a type nor a schema for a payload, so the members
//! read of one (`url`, `head`, `sha`, `branch`) are held to nothing but its source.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use onebudgetspec_core::history::Unit;
use onepipeline::event::{Envelope, Source};
use onepipeline::views::RunPaths;
use serde::{Deserialize, Serialize};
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
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub(super) struct Repository(String);

impl TryFrom<String> for Repository {
    type Error = String;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        match name.split_once('/') {
            Some((owner, rest)) if !owner.trim().is_empty() && !rest.trim().is_empty() => {
                Ok(Self(name))
            }
            _ => Err(format!("{name:?} is not owner/name")),
        }
    }
}

impl From<Repository> for String {
    fn from(repository: Repository) -> Self {
        repository.0
    }
}

impl Repository {
    /// The one `path` starts with, as an address on the host does.
    fn at(path: &str) -> Option<Self> {
        let mut parts = path.split('/').filter(|part| !part.trim().is_empty());
        Some(Self(format!("{}/{}", parts.next()?, parts.next()?)))
    }

    /// The one a unit is of.
    pub fn of(unit: &Unit) -> Self {
        Self(unit.repository.clone())
    }

    /// The one a record is labelled with, host first; `None` for another host's.
    fn labelled(event: &Envelope) -> Option<Self> {
        let identity = event.labels.extra.get("identity")?.as_str()?;
        Self::at(identity.strip_prefix(HOST)?.strip_prefix('/')?)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A branch, as a record names one: never blank.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
pub(super) struct Branch(String);

impl Branch {
    fn named(name: &str) -> Option<Self> {
        (!name.trim().is_empty()).then(|| Self(name.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A check of a change, by the name its host lists it under.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct CheckName(String);

/// The stream a record was relayed on.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Stream(String);

/// Whether a change's result may still be on its way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Results {
    /// The node has not settled, or a check of its change was last seen unfinished.
    Awaited,
    /// Nothing the run records will bring one.
    Over,
}

/// Where a node stands in its run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Standing {
    #[default]
    Working,
    Settled,
}

/// Whether the plan still has a node.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Membership {
    #[default]
    Planned,
    Dropped,
}

/// A check as it was last seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Check {
    Running,
    Finished,
}

/// One node's change, as its run recorded it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Change {
    pub node: NodeId,
    pub unit: Repository,
    /// The node's branch.
    pub reference: Branch,
    /// The last head commit the run recorded for the change.
    pub head: Option<CommitSha>,
    /// The commit it landed as.
    pub commit: Option<CommitSha>,
    /// The change request.
    pub url: Option<Url>,
    pub results: Results,
}

/// What one node's records said so far.
#[derive(Debug, Default)]
struct NodeFold {
    branch: Option<Branch>,
    base: Option<Branch>,
    /// What its records are labelled with.
    repository: Option<Repository>,
    url: Option<Url>,
    head: Option<CommitSha>,
    landed: Option<CommitSha>,
    standing: Standing,
    membership: Membership,
    /// Each check of the newest head.
    checks: HashMap<CheckName, Check>,
}

/// One run's journal as far as it has been read.
#[derive(Debug, Default)]
struct RunFold {
    read: u64,
    modified: Option<SystemTime>,
    nodes: BTreeMap<NodeId, NodeFold>,
    /// The node each stream relayed without a node label belongs to: a change
    /// landed outside its node's own session is recorded so.
    streams: HashMap<Stream, NodeId>,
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
        let mut bases: BTreeMap<Repository, BTreeMap<&Branch, usize>> = BTreeMap::new();
        for (node, fold) in self.runs.values().flat_map(|fold| &fold.nodes) {
            if let Some(change) = fold.change(node) {
                let votes = bases.entry(change.unit).or_default();
                if let Some(base) = &fold.base {
                    *votes.entry(base).or_default() += 1;
                }
            }
        }
        bases
            .into_iter()
            .map(|(repository, votes)| {
                let unit = Unit::new(repository.0);
                match votes.into_iter().max_by_key(|(_, count)| *count) {
                    Some((base, _)) => unit.on(base.as_str()),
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
                .find(|(_, node)| {
                    node.membership == Membership::Planned && node.landed.as_ref() == Some(sha)
                })
                .map(|(node, _)| (run, node))
        })
    }
}

// llmlint: ignore-block[contracts_have_one_source_or_a_drift_gate] `onevcs` writes each payload read below from inline values and publishes neither a type nor a schema for one, so there is no producer's declaration to read them through or hold them to; `tests/contract.rs` holds each kind to its `EventKind`, and every member is optional here, so one that moved leaves a node with no budgets rather than another's.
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
        let stream = Stream(event.stream.clone());
        if let Some(node) = self.streams.get(&stream) {
            return Some(node.clone());
        }
        let said = |key: &str| event.payload.get(key).and_then(Value::as_str);
        let url = said("url").and_then(|url| Url::parse(url).ok());
        let branch = said("branch").and_then(Branch::named);
        let repository = Repository::labelled(event);
        let node = self
            .nodes
            .iter()
            .find(|(_, node)| {
                (url.is_some() && node.url == url)
                    || (branch.is_some()
                        && node.branch == branch
                        && repository.is_some()
                        && node.repository == repository)
            })
            .map(|(node, _)| node.clone())?;
        self.streams.insert(stream, node.clone());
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
                        self.nodes.entry(node).or_default().membership = Membership::Dropped;
                    }
                    "node-added" => {
                        self.nodes.entry(node).or_default().membership = Membership::Planned;
                    }
                    "node-requeued" => {
                        self.nodes.entry(node).or_default().standing = Standing::Working;
                    }
                    _ => {}
                }
            }
            return;
        }
        let standing = match kind {
            "node-settled" => Standing::Settled,
            "node-dispatched" => Standing::Working,
            _ => return,
        };
        if let Some(Ok(node)) = event.labels.node.as_deref().map(NodeId::try_from) {
            self.nodes.entry(node).or_default().standing = standing;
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
        if let Some(repository) = Repository::labelled(event) {
            self.repository = Some(repository);
        }
        if kind == vcs::SESSION_OPENED {
            if let Some(branch) = said("branch").and_then(Branch::named) {
                // Another branch is another change: nothing recorded for the one
                // before is this one's.
                if self.branch.as_ref() != Some(&branch) {
                    let (standing, membership) = (self.standing, self.membership);
                    let repository = self.repository.take();
                    *self = Self {
                        branch: Some(branch),
                        repository,
                        standing,
                        membership,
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
            if let Some(base) = said("base").and_then(Branch::named) {
                self.base = Some(base);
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
                    .as_ref()
                    .is_some_and(|recorded| recorded.as_str() != branch)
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
                let check = if finished {
                    Check::Finished
                } else {
                    Check::Running
                };
                self.checks.insert(CheckName(name.to_owned()), check);
            }
        }
    }

    // llmlint: ignore-end[contracts_have_one_source_or_a_drift_gate]

    /// This node's change, or `None` for one that made none on [`HOST`].
    fn change(&self, node: &NodeId) -> Option<Change> {
        if self.membership == Membership::Dropped || (self.url.is_none() && self.landed.is_none()) {
            return None;
        }
        let running = self.checks.values().any(|check| *check == Check::Running);
        Some(Change {
            node: node.clone(),
            unit: self.repository()?,
            reference: self.branch.clone()?,
            head: self.head.clone(),
            commit: self.landed.clone(),
            url: self.url.clone(),
            results: if self.standing == Standing::Working || running {
                Results::Awaited
            } else {
                Results::Over
            },
        })
    }

    /// The repository: the one the change request's address names, else the one
    /// the records were labelled with.
    fn repository(&self) -> Option<Repository> {
        match &self.url {
            Some(url) if url.host_str() == Some(HOST) => Repository::at(url.path()),
            Some(_) => None,
            None => self.repository.clone(),
        }
    }
}
