//! Write what the browser journeys and the read-latency timings show budgets
//! over: runs whose nodes changed repositories, and the results those
//! repositories published, through the same writers this crate's own journeys use.
//!
//! One JSON [`World`] on stdin, and on stdout the commits each repository's base
//! branch goes through, oldest first. Asked again it adds: a repository is
//! published further on, and a check or a settlement is appended to a run already
//! written, as time passing would.
//!
//! It exits `0` once everything is written, `2` for a [`World`] it cannot read or
//! that contradicts itself, naming what on stderr, and `1` for any other failure.

#[path = "../tests/support/budget_corpus.rs"]
mod budget_corpus;
#[path = "../tests/support/budget_host.rs"]
mod budget_host;
#[path = "../tests/support/fixture_run.rs"]
mod fixture_run;

use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::thread;

use budget_corpus::Spec;
use onepipeline_ui::contract::{CommitSha, NodeId, RunId};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct World {
    /// The directory `budget-provider.mjs` answers from.
    published: PathBuf,
    #[serde(default)]
    repositories: Vec<Spec>,
    runs_root: PathBuf,
    #[serde(default)]
    runs: Vec<Run>,
    /// A check of a run already written, as next seen.
    #[serde(default)]
    checks: Vec<Checked>,
    /// Nodes of runs already written that settle.
    #[serde(default)]
    settled: Vec<NodeOf>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Run {
    run: RunId,
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Node {
    id: NodeId,
    /// Absent for a node that changed nothing.
    change: Option<NodeChange>,
    standing: Standing,
    /// Its one check; absent for none seen.
    check: Option<Check>,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Standing {
    Working,
    Settled,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Check {
    Running,
    Finished,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NodeChange {
    repository: HostedRepository,
    #[serde(default)]
    heads: Vec<CommitSha>,
    /// Which commit of its repository it landed as, counted from the oldest.
    landed_at: Option<usize>,
}

/// A repository as a run's records label one: its host, then its name there.
#[derive(Deserialize)]
#[serde(try_from = "String")]
struct HostedRepository(String);

impl TryFrom<String> for HostedRepository {
    type Error = String;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        let parts: Vec<&str> = text.split('/').collect();
        if parts.len() == 3 && parts.iter().all(|part| !part.trim().is_empty()) {
            Ok(Self(text))
        } else {
            Err(format!("{text:?} is not host/owner/name"))
        }
    }
}

/// The name a repository's results are published under.
#[derive(PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
struct Published(String);

impl HostedRepository {
    /// Its name on its host, as the results are published under.
    fn name(&self) -> Published {
        let name = self.0.split_once('/').map_or(&*self.0, |(_, name)| name);
        Published(name.to_owned())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Checked {
    run: RunId,
    node: NodeId,
    repository: HostedRepository,
    check: Check,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NodeOf {
    run: RunId,
    node: NodeId,
}

/// Why nothing, or not everything, was written.
enum Failure {
    /// The world asked for cannot be written as it is.
    World(String),
    /// What could not be written; its writer said why on stderr.
    Writing(String),
    Answer(std::io::Error),
}

fn main() -> ExitCode {
    let (said, code) = match write_world() {
        Ok(()) => return ExitCode::SUCCESS,
        Err(Failure::World(said)) => (said, 2),
        Err(Failure::Writing(what)) => (format!("{what} was not written"), 1),
        Err(Failure::Answer(error)) => (format!("could not answer: {error}"), 1),
    };
    eprintln!("budget-corpus: {said}");
    ExitCode::from(code)
}

/// Run `write`, one of the journeys' own writers, which panic where a file cannot be
/// written: in a thread of its own, so that it is this program's failure to answer.
fn written<T: Send>(what: &str, write: impl FnOnce() -> T + Send) -> Result<T, Failure> {
    thread::scope(|scope| scope.spawn(write).join()).map_err(|_| Failure::Writing(what.to_owned()))
}

fn write_world() -> Result<(), Failure> {
    let world: World = serde_json::from_reader(std::io::stdin().lock())
        .map_err(|error| Failure::World(format!("stdin holds no world: {error}")))?;
    let published = &world.published;
    if let Some(fault) = world.repositories.iter().find_map(Spec::fault) {
        return Err(Failure::World(fault));
    }
    thread::scope(|scope| {
        let publishing: Vec<_> = world
            .repositories
            .iter()
            .map(|spec| {
                scope.spawn(move || {
                    written(&spec.repository, || budget_corpus::publish(published, spec))
                })
            })
            .collect();
        publishing.into_iter().try_for_each(|one| {
            one.join()
                .unwrap_or_else(|_| Err(Failure::Writing("a repository".to_owned())))
        })
    })?;
    let mut commits: BTreeMap<Published, Vec<CommitSha>> = BTreeMap::new();
    for spec in &world.repositories {
        let base = spec
            .base_commits()
            .iter()
            .map(|commit| CommitSha::try_from(commit.as_str()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| Failure::World(error.to_string()))?;
        for other in &spec.alike {
            commits.insert(Published(other.clone()), base.clone());
        }
        commits.insert(Published(spec.repository.clone()), base);
    }
    for run in &world.runs {
        let mut nodes = Vec::with_capacity(run.nodes.len());
        for node in &run.nodes {
            let change = node.change.as_ref();
            nodes.push(budget_host::Node {
                id: node.id.as_str(),
                repository: change.map(|change| &*change.repository.0),
                heads: change.map_or_else(Vec::new, |change| {
                    let heads = change.heads.iter();
                    heads.map(|head| head.as_str().to_owned()).collect()
                }),
                landed: match change.and_then(|change| Some((change, change.landed_at?))) {
                    Some((change, at)) => {
                        let name = change.repository.name();
                        let commit = commits.get(&name).and_then(|commits| commits.get(at));
                        Some(
                            commit
                                .map(|commit| commit.as_str().to_owned())
                                .ok_or_else(|| {
                                    Failure::World(format!(
                                        "{} landed as commit {at} of {}, which this world has not",
                                        node.id, name.0
                                    ))
                                })?,
                        )
                    }
                    None => None,
                },
                settled: node.standing == Standing::Settled,
                base: "main",
                checked: node.check.map(|check| check == Check::Finished),
            });
        }
        written(run.run.as_str(), || {
            budget_host::write_run(&world.runs_root, run.run.as_str(), &nodes);
        })?;
    }
    for one in &world.checks {
        let directory = world.runs_root.join(one.run.as_str());
        written("a check", || {
            budget_host::check(
                &directory,
                &one.repository.0,
                one.node.as_str(),
                one.check == Check::Finished,
            );
        })?;
    }
    for one in &world.settled {
        written("a settlement", || {
            budget_host::settle(&world.runs_root.join(one.run.as_str()), one.node.as_str());
        })?;
    }
    let mut answer = std::io::stdout().lock();
    serde_json::to_writer(&mut answer, &commits).map_err(|error| Failure::Answer(error.into()))?;
    writeln!(answer).map_err(Failure::Answer)
}
