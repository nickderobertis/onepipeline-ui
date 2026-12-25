//! Judgements kept on disk beside onebudgetspec's own cache, so that opening a
//! run again judges nothing that still stands.
//!
//! A judgement is the change's result, its repository's base history and the
//! settings, so it answers while all three are what it was judged from. The
//! history's part of that is when it last *changed*, not when it was last looked
//! at: a look that found nothing leaves every judgement standing. A look this
//! server did not make says nothing of what it found, so it ends them.
//!
//! Losing any of this costs a judgement made again and nothing else, which is why
//! a value that cannot be read or written is one that is not held.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use onebudgetspec_core::config::Sources;
use onebudgetspec_core::history::cache::{Cache, HostCache, ProgramCache};
use onebudgetspec_core::history::provider::{
    CommitListing, CommitsQuery, Downloaded, EntriesQuery, Listing, Provider, ProviderError,
    Workspace,
};
use onebudgetspec_core::history::{
    self, BudgetRow, BudgetState, CacheChoice, ChangeState, HistoryChange, HistorySetup, Store,
    Totals, Unit,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::contract::CommitSha;

use super::changes::{Change, Repository};
use super::{lock, Document, MOVED_ROWS};

/// The version of what is kept here: another build's is judged again.
const LAYOUT: &str = concat!("v2/", env!("CARGO_PKG_VERSION"));

/// What a change did, with no more than its largest rows.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Judgement {
    pub state: ChangeState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    pub analysis: Value,
    pub totals: Totals,
    /// The largest of the rows that changed, ranked.
    pub moved: Vec<BudgetRow>,
    /// How many changed.
    pub moved_total: usize,
}

impl Judgement {
    pub fn of(change: &HistoryChange) -> Self {
        // A row that changed keeps its change, also once a later commit fixed,
        // accepted, measured differently or removed it. One whose first reading
        // later results did not confirm reads normal like any other.
        let moved = |row: &&BudgetRow| {
            row.unconfirmed.is_none()
                && (row.change.is_some()
                    || matches!(
                        row.state,
                        BudgetState::Worse
                            | BudgetState::Fixed
                            | BudgetState::Accepted
                            | BudgetState::Better
                    ))
        };
        Self {
            state: change.state,
            reason: change.reason.clone(),
            analysis: json!(change.analysis),
            totals: change.totals,
            moved: change
                .rows
                .iter()
                .filter(moved)
                .take(MOVED_ROWS)
                .cloned()
                .collect(),
            moved_total: change.rows.iter().filter(moved).count(),
        }
    }
}

/// What a kept value was judged from, held beside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Basis {
    layout: String,
    epoch: DateTime<Utc>,
    settings: String,
    head: Option<CommitSha>,
    commit: Option<CommitSha>,
}

/// A value beside what it was read from, which it stands for only as long as that
/// is still so.
#[derive(Serialize, Deserialize)]
struct Entry<T, B = Basis> {
    basis: B,
    value: T,
}

/// What a page's opening answer was read from: the question, the settings, and when
/// each repository's history last changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct OpeningBasis {
    layout: String,
    query: String,
    settings: String,
    units: Vec<ReadUnit>,
}

/// One repository an opening answer was read from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ReadUnit {
    /// The repository and its base branch, as [`looks_key`] names the two.
    looks: String,
    epoch: DateTime<Utc>,
}

/// Whether a repository ever saved a result.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Saves {
    /// None is known of, which says nothing against there being one.
    #[default]
    Unknown,
    Known,
}

/// What a look at a repository brought.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Brought {
    Newer,
    Nothing,
}

/// What is remembered of one repository's looks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Looks {
    /// The look its history last changed at.
    epoch: Option<DateTime<Utc>>,
    /// The newest look known to have found nothing newer than that.
    seen: Option<DateTime<Utc>>,
    #[serde(default)]
    saves: Saves,
}

/// The judgements kept for one host.
pub(super) struct Kept {
    /// onebudgetspec's own cache, read for when each repository was looked at.
    looks: Store,
    /// Where judgements go, where the host names a cache directory.
    cache: Option<HostCache>,
    /// The repositories a change was asked of since this process started.
    asked: Mutex<HashSet<Repository>>,
    /// The whole judgement read last: its pages and searches read it again.
    last: Mutex<Option<(String, Basis, Arc<Document>)>>,
    /// Held while one repository's looks are read and written.
    writing: Mutex<()>,
}

/// The provider of a store that is only ever read.
struct Unasked;

impl Unasked {
    fn refuse<T>() -> Result<T, ProviderError> {
        Err(ProviderError::new("only onebudgetspec's own API looks"))
    }
}

impl Provider for Unasked {
    fn workspace(&self, _: &std::path::Path) -> Result<Workspace, ProviderError> {
        Self::refuse()
    }

    fn entries(&self, _: &EntriesQuery) -> Result<Listing, ProviderError> {
        Self::refuse()
    }

    fn entry(&self, _: &str, _: &str, _: &std::path::Path) -> Result<Downloaded, ProviderError> {
        Self::refuse()
    }

    fn commits(&self, _: &CommitsQuery) -> Result<CommitListing, ProviderError> {
        Self::refuse()
    }
}

impl Kept {
    /// Beside the cache `setup` names, in a directory of its own.
    pub fn beside(setup: &HistorySetup, sources: &Sources) -> Self {
        let directory = HostCache::default_directory(&sources.environment);
        let looks = match (&setup.cache, &directory) {
            (CacheChoice::Program { command }, _) => {
                Store::new(Unasked, ProgramCache::new(command.clone()))
            }
            (_, Some(directory)) => Store::new(Unasked, HostCache::new(directory)),
            (_, None) => Store::new(Unasked, HostCache::new(std::env::temp_dir())),
        };
        Self {
            looks,
            cache: directory.map(|directory| HostCache::new(directory.join("onepipeline-ui"))),
            asked: Mutex::default(),
            last: Mutex::default(),
            writing: Mutex::default(),
        }
    }

    fn get<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let bytes = self.cache.as_ref()?.get(key).ok()??;
        serde_json::from_slice(&bytes).ok()
    }

    fn put(&self, key: &str, value: &impl Serialize) {
        let (Some(cache), Ok(bytes)) = (&self.cache, serde_json::to_vec(value)) else {
            return;
        };
        if let Err(unkept) = cache.put(key, &bytes) {
            eprintln!("onepipeline-api: a budget judgement was not kept: {unkept}");
        }
    }

    /// When onebudgetspec's cache last looked at `unit`.
    pub fn read_at(&self, unit: &Unit) -> Option<DateTime<Utc>> {
        history::refreshed_at(&self.looks, unit).ok().flatten()
    }

    /// The look `unit`'s history last changed at, `None` for one never looked at.
    pub fn epoch(&self, unit: &Unit) -> Option<DateTime<Utc>> {
        let read = self.read_at(unit)?;
        let _writing = lock(&self.writing);
        let mut looks = self.looks_of(unit);
        if looks.seen != Some(read) {
            // Another program looked and did not say what it found.
            looks.epoch = Some(read);
            looks.seen = Some(read);
            self.put(&looks_key(unit), &looks);
        }
        looks.epoch
    }

    /// After a look at `unit`, read last at `before`, which `brought` this.
    pub fn looked(&self, unit: &Unit, before: Option<DateTime<Utc>>, brought: Brought) {
        let Some(read) = self.read_at(unit) else {
            return;
        };
        let _writing = lock(&self.writing);
        let mut looks = self.looks_of(unit);
        if brought == Brought::Newer || looks.seen != before {
            looks.epoch = Some(read);
        }
        looks.seen = Some(read);
        self.put(&looks_key(unit), &looks);
    }

    fn looks_of(&self, unit: &Unit) -> Looks {
        self.get(&looks_key(unit)).unwrap_or_default()
    }

    /// Whether `unit` is known to have saved a result.
    pub fn has_saved(&self, unit: &Unit) -> bool {
        self.looks_of(unit).saves == Saves::Known
    }

    /// Remember that `unit` saved one, which nothing later undoes.
    pub fn saved(&self, unit: &Unit) {
        let _writing = lock(&self.writing);
        let mut looks = self.looks_of(unit);
        if looks.saves != Saves::Known {
            looks.saves = Saves::Known;
            self.put(&looks_key(unit), &looks);
        }
    }

    /// Whether a change of `unit` was asked about before, which this asking makes
    /// so.
    pub fn asked(&self, unit: &Unit) -> bool {
        !lock(&self.asked).insert(Repository::of(unit))
    }

    fn basis(&self, unit: &Unit, change: &Change, settings: &str) -> Option<Basis> {
        Some(Basis {
            layout: LAYOUT.to_owned(),
            epoch: self.epoch(unit)?,
            settings: settings.to_owned(),
            head: change.head.clone(),
            commit: change.commit.clone(),
        })
    }

    pub fn summary(&self, unit: &Unit, change: &Change, settings: &str) -> Option<Judgement> {
        let basis = self.basis(unit, change, settings)?;
        let entry: Entry<Judgement> = self.get(&key(Part::Summary, change))?;
        (entry.basis == basis).then_some(entry.value)
    }

    pub fn document(&self, unit: &Unit, change: &Change, settings: &str) -> Option<Arc<Document>> {
        let basis = self.basis(unit, change, settings)?;
        let key = key(Part::Document, change);
        if let Some((held, of, document)) = &*lock(&self.last) {
            if *held == key && *of == basis {
                return Some(Arc::clone(document));
            }
        }
        let entry: Entry<HistoryChange> = self.get(&key)?;
        (entry.basis == basis).then(|| {
            let document = Arc::new(Document::from(entry.value));
            *lock(&self.last) = Some((key, basis, Arc::clone(&document)));
            document
        })
    }

    /// The largest rows of a kept judgement, which are read without the thousands
    /// after them.
    pub fn opening_of(
        &self,
        unit: &Unit,
        change: &Change,
        settings: &str,
    ) -> Option<Arc<Document>> {
        let basis = self.basis(unit, change, settings)?;
        let entry: Entry<HistoryChange> = self.get(&key(Part::OpeningRows, change))?;
        (entry.basis == basis).then(|| Arc::new(Document::from(entry.value)))
    }

    /// Keep what `change` was judged to be while `unit`'s history was at `epoch`.
    pub fn keep(
        &self,
        unit: &Unit,
        change: &Change,
        settings: &str,
        epoch: DateTime<Utc>,
        judgement: &Judgement,
        document: &Document,
    ) {
        let basis = Basis {
            layout: LAYOUT.to_owned(),
            epoch,
            settings: settings.to_owned(),
            head: change.head.clone(),
            commit: change.commit.clone(),
        };
        let mut whole = document.about.clone();
        whole.rows.clone_from(&document.rows);
        // The rows first: a summary held without them would name rows no page has.
        self.put(
            &key(Part::Document, change),
            &Entry {
                basis: basis.clone(),
                value: whole,
            },
        );
        self.put(
            &key(Part::OpeningRows, change),
            &Entry {
                basis: basis.clone(),
                value: document.opening(),
            },
        );
        self.put(
            &key(Part::Summary, change),
            &Entry {
                basis,
                value: judgement,
            },
        );
        self.saved(unit);
    }
}

impl Kept {
    /// What an answer to `query` over `units` is read from, `None` while one of them
    /// has never been read.
    pub fn opening_basis(
        &self,
        units: &[Unit],
        query: &str,
        settings: &str,
    ) -> Option<OpeningBasis> {
        Some(OpeningBasis {
            layout: LAYOUT.to_owned(),
            query: query.to_owned(),
            settings: settings.to_owned(),
            units: units
                .iter()
                .map(|unit| {
                    Some(ReadUnit {
                        looks: looks_key(unit),
                        epoch: self.epoch(unit)?,
                    })
                })
                .collect::<Option<_>>()?,
        })
    }

    pub fn opening(&self, slot: &str, basis: &OpeningBasis) -> Option<Value> {
        let entry: Entry<Value, OpeningBasis> = self.get(&opening_key(slot))?;
        (entry.basis == *basis).then_some(entry.value)
    }

    pub fn keep_opening(&self, slot: &str, basis: OpeningBasis, answer: &Value) {
        let value = answer;
        self.put(&opening_key(slot), &Entry { basis, value });
    }
}

fn opening_key(slot: &str) -> String {
    format!("opening/{slot}")
}

fn looks_key(unit: &Unit) -> String {
    format!("looks/{}/{}", unit.repository, unit.base_ref)
}

/// What is kept of one change's judgement, each read without the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Part {
    /// Its counts and largest rows.
    Summary,
    /// The rows its tab opens on.
    OpeningRows,
    /// Every row.
    Document,
}

impl Part {
    fn as_str(self) -> &'static str {
        match self {
            Self::Summary => "summary",
            Self::OpeningRows => "opening-rows",
            Self::Document => "document",
        }
    }
}

/// One entry a branch: a newer head's judgement takes the place of the one
/// before it, so what is kept does not grow with every push.
fn key(part: Part, change: &Change) -> String {
    format!(
        "{}/{}/{}",
        part.as_str(),
        change.unit.as_str(),
        change.reference.as_str()
    )
}
