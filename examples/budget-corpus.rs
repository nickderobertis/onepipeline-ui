//! Write what the browser journeys and the read-latency timings show budgets
//! over: runs whose nodes changed repositories, and the results those
//! repositories published, through the same writers this crate's own journeys use.
//!
//! One JSON [`World`] on stdin, and on stdout the commits each repository's base
//! branch goes through, oldest first. Asked again it adds: a repository is
//! published further on, and a check or a settlement is appended to a run already
//! written, as time passing would.

#[path = "../tests/support/budget_corpus.rs"]
mod budget_corpus;
#[path = "../tests/support/budget_host.rs"]
mod budget_host;
#[path = "../tests/support/fixture_run.rs"]
mod fixture_run;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::thread;

use budget_corpus::Spec;
use serde::Deserialize;

/// What to write.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct World {
    /// The directory `budget-provider.mjs` answers from.
    published: PathBuf,
    #[serde(default)]
    repositories: Vec<Spec>,
    /// The runs root.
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
    run: String,
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Node {
    id: String,
    /// The change's repository, host first; absent for a node that made none.
    repository: Option<String>,
    #[serde(default)]
    heads: Vec<String>,
    /// Which commit of its repository it landed as, counted from the oldest.
    landed_at: Option<usize>,
    settled: bool,
    checked: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Checked {
    run: String,
    node: String,
    repository: String,
    finished: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NodeOf {
    run: String,
    node: String,
}

fn main() {
    let world: World = serde_json::from_reader(std::io::stdin().lock()).expect("a world");
    let published = &world.published;
    thread::scope(|scope| {
        for spec in &world.repositories {
            scope.spawn(move || budget_corpus::publish(published, spec));
        }
    });
    let mut commits: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for spec in &world.repositories {
        let base = spec.base_commits();
        for other in &spec.alike {
            commits.insert(other, base.clone());
        }
        commits.insert(&spec.repository, base);
    }
    for run in &world.runs {
        let nodes: Vec<budget_host::Node> = run
            .nodes
            .iter()
            .map(|node| budget_host::Node {
                id: &node.id,
                repository: node.repository.as_deref(),
                heads: node.heads.clone(),
                landed: node.landed_at.map(|at| {
                    let repository = node
                        .repository
                        .as_deref()
                        .expect("a landed node's repository");
                    let (_, name) = repository.split_once('/').expect("a host first");
                    commits[name][at].clone()
                }),
                settled: node.settled,
                checked: node.checked,
            })
            .collect();
        budget_host::write_run(&world.runs_root, &run.run, &nodes);
    }
    for one in &world.checks {
        let directory = world.runs_root.join(&one.run);
        budget_host::check(&directory, &one.repository, &one.node, one.finished);
    }
    for one in &world.settled {
        budget_host::settle(&world.runs_root.join(&one.run), &one.node);
    }
    println!("{}", serde_json::to_string(&commits).expect("commits"));
}
