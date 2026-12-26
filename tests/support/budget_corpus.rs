//! Budget results as a repository's CI would have published them, for journeys
//! over what a run's changes did to its budgets.
//!
//! The figures, the commits and the saved files are onebudgetspec's own, from its
//! seeded `testing` generator and its own packing, described by a [`Spec`]; what
//! is written is a directory `budget-provider.mjs` answers from as a host's
//! provider program would. Publishing again with more commits or more changes is
//! time passing: the same history, further on.

#![allow(dead_code)] // Each program that includes this uses the part it needs.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use onebudgetspec_core::history::{pack_append, Commit, HistoryPack};
use onebudgetspec_core::measured::SavedAnalysis;
use onebudgetspec_core::testing::{BudgetScenario, Event, Scenario};
use onebudgetspec_core::Direction;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use time::format_description::well_known::Rfc3339;
use time::{Duration, OffsetDateTime};

/// One repository's history and the changes measured against it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    /// `owner/name`.
    pub repository: String,
    /// How many commits the whole story takes, an hour apart, the last one now.
    pub commits: usize,
    /// How many of them the base branch holds yet; every one when absent.
    #[serde(default)]
    pub landed: Option<usize>,
    /// Whether the base branch saves results at all.
    #[serde(default = "yes")]
    pub saves: bool,
    /// Its budgets.
    pub budgets: Vec<Budget>,
    /// The results its changes saved, oldest first.
    #[serde(default)]
    pub changes: Vec<ChangeResult>,
    /// What its project file's `analysis` states.
    #[serde(default)]
    pub analysis: Option<SavedAnalysis>,
    /// Other repositories that published the very same under their own names, which
    /// the provider answers with: a host of many large repositories for the cost, and
    /// the disk, of one.
    #[serde(default)]
    pub alike: Vec<String>,
    /// Figures of two decimals, all recorded as their run ended: how 200 whole runs
    /// of 10,000 budgets fit the 64 MB a reader takes, past which the oldest runs are
    /// folded away.
    #[serde(default)]
    pub short_figures: bool,
}

/// Whether `repository` is `owner/name`, each part one a directory can be named by.
fn named(repository: &str) -> bool {
    let part = |text: &str| {
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"._-".contains(&byte);
        !["", ".", ".."].contains(&text) && text.bytes().all(plain)
    };
    matches!(repository.split_once('/'), Some((owner, name)) if part(owner) && part(name))
}

fn yes() -> bool {
    true
}

/// One budget, or `count` alike.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    /// Its id; with a `count`, each one's number is added.
    pub id: String,
    /// Its level before anything happens to it.
    pub mean: f64,
    /// How far one reading strays from its level.
    pub noise: f64,
    #[serde(default)]
    pub count: Option<usize>,
    #[serde(default)]
    pub file: Option<String>,
    #[serde(default)]
    pub unit: Option<String>,
    /// Whether higher is better.
    #[serde(default)]
    pub higher_is_better: bool,
    #[serde(default)]
    pub limit: Option<f64>,
    #[serde(default = "yes")]
    pub commit_related: bool,
    #[serde(default)]
    pub samples: usize,
    #[serde(default)]
    pub link: bool,
    #[serde(default)]
    pub events: Vec<Happening>,
}

/// Something that happens to a budget at a commit, counted from the oldest.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Happening {
    /// Its level moves by `by` times its noise.
    Shift { at: usize, by: f64 },
    /// Its level goes back to where it began.
    Fix { at: usize },
    /// Its limit changes.
    Limit { at: usize, to: f64 },
    /// It is measured in another unit, its figures `factor` times as large.
    Unit {
        at: usize,
        unit: String,
        factor: f64,
    },
    /// It is no longer declared.
    Remove { at: usize },
}

/// One change's saved result: what the commit it is to land as measures, on the
/// change's own branch and head.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeResult {
    /// The branch the run that saved it was of.
    #[serde(rename = "ref")]
    pub reference: String,
    /// Its head commit.
    pub head: String,
    /// The base commit whose figures it has.
    pub at: usize,
    /// Figures of its own, by budget id.
    #[serde(default)]
    pub values: BTreeMap<String, f64>,
    /// Keep only this many results; the rest are declared and not measured.
    #[serde(default)]
    pub measured: Option<usize>,
    /// The budgets, by id, the change no longer declares.
    #[serde(default)]
    pub undeclared: Vec<String>,
}

impl Spec {
    /// Why this cannot be published as it says, where it cannot.
    pub fn fault(&self) -> Option<String> {
        let (name, commits) = (&self.repository, self.commits);
        let past = |at: usize| at >= commits;
        if let Some(name) = [name]
            .into_iter()
            .chain(&self.alike)
            .find(|name| !named(name))
        {
            return Some(format!("{name:?} is not owner/name"));
        }
        if commits == 0 {
            return Some(format!("{name} has no commit"));
        }
        if self.landed.is_some_and(|landed| landed > commits) {
            return Some(format!("{name} landed more than its {commits} commits"));
        }
        for budget in &self.budgets {
            let id = &budget.id;
            if !budget.mean.is_finite() || !budget.noise.is_finite() || budget.noise < 0.0 {
                return Some(format!("{id} of {name} has no such level and noise"));
            }
            if budget.events.iter().any(|event| past(event.at())) {
                return Some(format!("something happens to {id} past {name}'s commits"));
            }
        }
        let change = self.changes.iter().find(|change| past(change.at))?;
        Some(format!("{} is of no commit of {name}", change.reference))
    }

    fn scenario(&self) -> Scenario {
        let mut scenario = Scenario::new(7, self.commits);
        scenario.repository.clone_from(&self.repository);
        for budget in &self.budgets {
            let ids: Vec<String> = match budget.count {
                None => vec![budget.id.clone()],
                Some(count) => (0..count).map(|n| format!("{}-{n}", budget.id)).collect(),
            };
            for id in ids {
                let mut made = BudgetScenario::new(id, budget.mean, budget.noise);
                if let Some(file) = &budget.file {
                    made.file.clone_from(file);
                }
                if let Some(unit) = &budget.unit {
                    made.unit.clone_from(unit);
                }
                if budget.higher_is_better {
                    made.direction = Direction::Min;
                    made.threshold = budget.mean / 2.0;
                }
                if let Some(limit) = budget.limit {
                    made.threshold = limit;
                }
                made.commit_related = budget.commit_related;
                made.samples = budget.samples;
                made.link = budget.link;
                made.events = budget.events.iter().map(Happening::event).collect();
                scenario.budgets.push(made);
            }
        }
        scenario
    }

    /// The hash of base commit `at`, counted from the oldest.
    pub fn commit(&self, at: usize) -> String {
        self.base_commits().swap_remove(at)
    }

    /// The hash of every base commit, oldest first.
    pub fn base_commits(&self) -> Vec<String> {
        let base = self.scenario().base();
        base.commits
            .into_iter()
            .rev()
            .map(|commit| commit.sha)
            .collect()
    }
}

impl Happening {
    fn at(&self) -> usize {
        match self {
            Self::Shift { at, .. }
            | Self::Fix { at }
            | Self::Limit { at, .. }
            | Self::Unit { at, .. }
            | Self::Remove { at } => *at,
        }
    }

    fn event(&self) -> Event {
        match self.clone() {
            Self::Shift { at, by } => Event::Shift { at, by },
            Self::Fix { at } => Event::Fix { at },
            Self::Limit { at, to } => Event::Limit { at, threshold: to },
            Self::Unit { at, unit, factor } => Event::Unit { at, unit, factor },
            Self::Remove { at } => Event::Remove { at },
        }
    }
}

/// How many runs are packed at once, which bounds what is held in memory.
const PACKED_AT_ONCE: usize = 50;

/// Write what `spec`'s repository has published so far under `root`, in place of
/// what it had before.
pub fn publish(root: &Path, spec: &Spec) {
    let directory = root.join(spec.repository.replace('/', "__"));
    fs::create_dir_all(directory.join("files")).expect("the repository's directory");
    let scenario = spec.scenario();
    let base = scenario.base();
    let mut oldest_first: Vec<Commit> = base.commits.clone();
    oldest_first.reverse();
    let clock = Clock::of(&directory, spec.commits);
    let landed = spec.landed.unwrap_or(spec.commits).min(spec.commits);

    let mut results = Vec::new();
    let mut packed: Option<HistoryPack> = None;
    let mut batch = Vec::new();
    for (at, mut run) in scenario.stream().enumerate() {
        if let Some(analysis) = &spec.analysis {
            run.analysis = Some(analysis.clone());
        }
        if spec.short_figures {
            shorten(&mut run);
        }
        for (index, change) in spec.changes.iter().enumerate() {
            if change.at == at {
                results.push((index, clock.shifted(&json!(as_change(&run, change)))));
            }
        }
        if at < landed && spec.saves {
            batch.push(run);
            if batch.len() == PACKED_AT_ONCE {
                packed = Some(pack(packed.as_ref(), &batch, &oldest_first[..landed]));
                batch.clear();
            }
        }
    }
    if !batch.is_empty() {
        packed = Some(pack(packed.as_ref(), &batch, &oldest_first[..landed]));
    }

    let mut histories = Vec::new();
    if let Some(packed) = packed {
        let key = format!("history-{landed}");
        write(
            &directory
                .join("files")
                .join(&key)
                .join("budget-history.json"),
            &clock.shifted(&json!(packed)),
        );
        let newest = clock.shifted(&json!(oldest_first[landed - 1]));
        histories.push(json!({
            "key": key,
            "ref": base.base_ref,
            "head_sha": newest["sha"],
            "created_at": newest["committed_at"],
        }));
    }
    results.sort_by_key(|(index, _)| std::cmp::Reverse(*index));
    let mut saved = Vec::new();
    for (index, result) in results {
        let change = &spec.changes[index];
        let key = format!("result-{index}");
        write(
            &directory.join("files").join(&key).join("budget-run.json"),
            &result,
        );
        saved.push(json!({
            "key": key,
            "ref": change.reference,
            "head_sha": change.head,
            "created_at": clock.now(index),
        }));
    }
    let commits: Vec<Value> = oldest_first[..landed]
        .iter()
        .rev()
        .map(|commit| {
            let mut commit = clock.shifted(&json!(commit));
            commit["parents"] = json!([]);
            commit
        })
        .collect();
    write(&directory.join("commits.json"), &json!(commits));
    // The listings last: a provider asked meanwhile lists nothing it cannot give.
    write(&directory.join("budget-history.json"), &json!(histories));
    write(&directory.join("budget-results.json"), &json!(saved));
    for other in &spec.alike {
        let directory = root.join(other.replace('/', "__"));
        fs::create_dir_all(&directory).expect("the repository's directory");
        fs::write(directory.join("same-as"), &spec.repository).expect("write");
    }
}

fn pack(
    before: Option<&HistoryPack>,
    runs: &[onebudgetspec_core::measured::MeasuredRun],
    commits: &[Commit],
) -> HistoryPack {
    pack_append(before, runs, commits)
        .expect("a history")
        .history
}

fn shorten(run: &mut onebudgetspec_core::measured::MeasuredRun) {
    let ended = run.run.completed_at.parse().expect("a time");
    for measured in &mut run.run.results.results {
        measured.started_at = ended;
        measured.ended_at = ended;
        if let Some(value) = measured.actual {
            read_as(measured, (value * 100.0).round() / 100.0);
        }
    }
}

/// Have `measured` say `value`, with the verdict that gives it.
fn read_as(measured: &mut onebudgetspec_core::CheckResult, value: f64) {
    let (verdict, headroom, percent) =
        onebudgetspec_core::judge(measured.direction, measured.threshold, value);
    measured.actual = Some(value);
    measured.verdict = verdict;
    measured.headroom = Some(headroom);
    measured.headroom_percent = percent;
    measured.error = None;
}

/// The base run `run` as `change`'s own result.
fn as_change(
    run: &onebudgetspec_core::measured::MeasuredRun,
    change: &ChangeResult,
) -> onebudgetspec_core::measured::MeasuredRun {
    let mut result = run.clone();
    result.run.head_sha.clone_from(&change.head);
    result.run.run_id = format!("{}-{}", result.run.run_id, change.at + 1);
    for measured in &mut result.run.results.results {
        if let Some(value) = change.values.get(&measured.id) {
            read_as(measured, *value);
        }
    }
    let declared = |id: &String| !change.undeclared.contains(id);
    result.run.catalog.retain(|budget| declared(&budget.id));
    let measured = &mut result.run.results.results;
    measured.retain(|measured| declared(&measured.id));
    if let Some(kept) = change.measured {
        result.run.results.results.truncate(kept);
    }
    result
}

/// How the generator's own times, which begin at a fixed instant, are moved so
/// that the last commit is now.
struct Clock {
    by: Duration,
    first: OffsetDateTime,
}

impl Clock {
    /// The one `directory` was first published by, else one that ends now.
    fn of(directory: &Path, commits: usize) -> Self {
        let kept: PathBuf = directory.join("published-at");
        let ends = fs::read_to_string(&kept).map_or_else(
            |_| {
                let now = OffsetDateTime::now_utc()
                    .replace_nanosecond(0)
                    .expect("a whole second");
                fs::write(&kept, now.format(&Rfc3339).expect("a time")).expect("the clock");
                now
            },
            |text| OffsetDateTime::parse(&text, &Rfc3339).expect("the clock"),
        );
        let generated = OffsetDateTime::from_unix_timestamp(1_767_225_600).expect("a time");
        let hours = i64::try_from(commits).expect("a history of commits");
        Self {
            by: ends - (generated + Duration::hours(hours)),
            first: ends,
        }
    }

    /// When the change result numbered `index` was saved.
    fn now(&self, index: usize) -> String {
        (self.first + Duration::seconds(i64::try_from(index).expect("a few changes")))
            .format(&Rfc3339)
            .expect("a time")
    }

    /// `value` with every time in it moved.
    fn shifted(&self, value: &Value) -> Value {
        match value {
            Value::String(text) if text.len() >= 20 && text.as_bytes()[10] == b'T' => {
                match OffsetDateTime::parse(text, &Rfc3339) {
                    Ok(at) => json!((at + self.by).format(&Rfc3339).expect("a time")),
                    Err(_) => value.clone(),
                }
            }
            Value::Array(values) => values.iter().map(|value| self.shifted(value)).collect(),
            Value::Object(members) => members
                .iter()
                .map(|(key, value)| (key.clone(), self.shifted(value)))
                .collect(),
            _ => value.clone(),
        }
    }
}

/// Write `value` whole or not at all, as a provider may be reading.
fn write(path: &Path, value: &Value) {
    fs::create_dir_all(path.parent().expect("a directory")).expect("the directory");
    let partial = path.with_extension("partial");
    fs::write(&partial, serde_json::to_vec(value).expect("JSON")).expect("write");
    fs::rename(&partial, path).expect("publish");
}
