//! The human-item routes: the engine's `onepipeline::human_items` runtime,
//! served over the host's own journal.
//!
//! Nothing here is a second implementation of the lifecycle. Every query is
//! the engine's `HumanItems::query` or `show` and every write its `apply` — the
//! calls `onepipeline human-items` makes — over the journal the engine keeps
//! beneath the runs root (`onepipeline::human_items::JOURNAL_PATH`), under the
//! effective configuration the engine loads for the directory this server was
//! started in. Persistence, ordering, blocked-step derivation, bus delivery to
//! the owning session's watch and to the runs of an item's project, approval
//! authorities and a run's end retiring its holds are all the engine's. What this module owns is what the engine's
//! store does not: host-wide read and resolution authority, attribution of
//! resolutions, and owner-only raises.
//!
//! A host whose effective configuration does not enable human items is served
//! the engine's own `unavailable` refusal on every route.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use onepipeline::human_items::{
    Actor, HumanItemAction, HumanItemBatchAnswer, HumanItemBatchReceipt, HumanItemDetail,
    HumanItemExpirySweep, HumanItemFilter, HumanItemInput, HumanItemReceipt, HumanItemRefusal,
    HumanItemState, HumanItemView, HumanItems as Engine, MAX_BATCH_ANSWERS,
};
use onepipeline::provenance::Provenance;
use serde::{Deserialize, Serialize};

use crate::cli::SessionId;
use crate::contract::HumanItemId;
use crate::error::ApiError;

/// The body of `GET /api/human-items`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HumanItemList {
    /// The matching items, in the engine's order: blocking first, then
    /// urgent, high, medium and low, then by when and which.
    pub items: Vec<HumanItemView>,
}

/// What the human-item routes read and act on: the engine's store under one
/// runs root, configured from one directory.
///
/// The store is opened for every request rather than once, so a configuration
/// enabled, disabled or edited while the server runs is the one the next
/// request acts under — exactly as each `onepipeline human-items` invocation
/// reads it afresh. The engine serializes writers under its journal's own
/// append lock, so this server and any CLI writing the same journal never
/// interleave.
#[derive(Debug, Clone)]
pub(crate) struct HumanItems {
    root: PathBuf,
    /// Where the human-items configuration is read from, or why the directory
    /// the server was started in could not be named.
    dir: Result<PathBuf, String>,
}

/// A write to one item, as its route's body carried it. The actor is never in
/// here: the server attributes the write when it is made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Act {
    /// Answer a question with a choice's id, the person's words, or both.
    // llmlint: ignore[invalid_states_unrepresentable] this carries the route's body straight to the engine's flat `HumanItemAction::Answer`, whose `apply` is the one place that refuses an answer naming neither, in its own words and as the 409 the contract states; an enum here would refuse first and restate that rule in this crate.
    Answer {
        /// The picked choice's id.
        choice: Option<String>,
        /// The person's own words.
        text: Option<String>,
    },
    /// Complete a task, with the approval reference it stored.
    Complete,
    /// Dismiss an item, with an optional reason.
    Dismiss(Option<String>),
    /// Take a completed or dismissed item's resolution back.
    Reopen,
    /// Comment on a completed item, or state a dismissed one's reason.
    Note(String),
}

impl HumanItems {
    /// The routes over the journal beneath `root`, configured from `dir`, or
    /// refused with its error when there is no such directory to read.
    pub(crate) fn live(root: &Path, dir: std::io::Result<PathBuf>) -> Self {
        Self {
            root: root.to_path_buf(),
            dir: dir.map_err(|err| err.to_string()),
        }
    }

    fn engine(&self) -> Result<Engine, ApiError> {
        // No fallback: an empty path would read some other directory's
        // configuration and serve its items as this host's.
        let dir = self.dir.as_deref().map_err(|reason| {
            ApiError::HumanItemsUnavailable(format!(
                "the directory this server was started in cannot be read ({reason}), \
                 so neither can the human-items configuration in it; restart the \
                 server from a directory that exists"
            ))
        })?;
        Engine::open(&self.root, dir).map_err(refusal)
    }

    /// Every item `filter` selects, in the engine's order.
    pub(crate) fn list(&self, filter: &HumanItemFilter) -> Result<Vec<HumanItemView>, ApiError> {
        self.engine()?.query(filter).map_err(refusal)
    }

    /// One item and every step it blocks, independent of its owner.
    pub(crate) fn detail(&self, id: &HumanItemId) -> Result<HumanItemDetail, ApiError> {
        readable(&self.engine()?, id)
    }

    /// What one human-items subscription shows, from one store: the items
    /// `filter` selects, and `item`'s detail where one was named and still reads.
    ///
    /// The list is read first, so a store that cannot be read at all is refused
    /// here, and what is left of a refused `show` is an item that does not read:
    /// `null` to the view rather than a refusal. `held`'s search of every state is
    /// not owed, because nothing here tells a missing item from any other.
    pub(crate) fn view(
        &self,
        filter: &HumanItemFilter,
        item: Option<&HumanItemId>,
    ) -> Result<(Vec<HumanItemView>, Option<HumanItemDetail>), ApiError> {
        let engine = self.engine()?;
        let items = engine.query(filter).map_err(refusal)?;
        let detail = item.and_then(|id| engine.show(id.as_str()).ok());
        Ok((items, detail))
    }

    /// The engine's one expiry sweep: every open item whose time, run or node
    /// condition holds, or whose due check answers that it holds, is expired. What
    /// is due, and the claim that keeps two sweepers from running one check twice,
    /// are the engine's.
    pub(crate) fn expire_due(&self) -> Result<HumanItemExpirySweep, ApiError> {
        self.engine()?.expire_due().map_err(refusal)
    }

    /// The journal the engine keeps every item in, which moves on every write.
    pub(crate) fn journal(&self) -> PathBuf {
        self.root.join(onepipeline::human_items::JOURNAL_PATH)
    }

    /// Raise an item owned by `session`.
    pub(crate) fn raise(
        &self,
        session: Option<&SessionId>,
        input: HumanItemInput,
    ) -> Result<HumanItemReceipt, ApiError> {
        // A host with human items disabled refuses a raise as it refuses every
        // other human-item route, before any ownership is judged.
        let engine = self.engine()?;
        if !owns(session, &input.owner.session) {
            return Err(ApiError::HumanItemNotOwner(
                "a human item is raised only as its owner: owner.session must be the session \
                 this server acts as"
                    .to_owned(),
            ));
        }
        engine.apply(HumanItemAction::Raise(input)).map_err(refusal)
    }

    /// Make `act` on any owner’s item `id`, attributed to a press in the browser.
    pub(crate) fn act(
        &self,
        session: Option<&SessionId>,
        id: &HumanItemId,
        act: Act,
    ) -> Result<HumanItemReceipt, ApiError> {
        let engine = self.engine()?;
        readable(&engine, id)?;
        // Over HTTP a write is a person's press in the browser, recorded so
        // it reads apart from a manager's own CLI action; nobody is acted for,
        // and the words are the user's own (`docs/contract.md`, "Human items").
        let actor = actor(session);
        let id = id.as_str().to_owned();
        let action = match act {
            Act::Answer { choice, text } => HumanItemAction::Answer {
                id,
                choice,
                text,
                actor,
                on_behalf_of: None,
                provenance: Provenance::User,
            },
            Act::Complete => HumanItemAction::Complete {
                id,
                actor,
                on_behalf_of: None,
                provenance: Provenance::User,
            },
            Act::Dismiss(reason) => HumanItemAction::Dismiss {
                id,
                reason,
                actor,
                on_behalf_of: None,
                provenance: Provenance::User,
            },
            Act::Reopen => HumanItemAction::Reopen {
                id,
                actor,
                on_behalf_of: None,
                provenance: Provenance::User,
            },
            Act::Note(text) => HumanItemAction::Note {
                id,
                text,
                actor,
                on_behalf_of: None,
                provenance: Provenance::User,
            },
        };
        engine.apply(action).map_err(refusal)
    }

    /// Answer several questions as the engine's one batch, attributed as every
    /// other write through this server is. A batch that is malformed as a whole
    /// is `invalid_request` with nothing written; whether each well-formed entry
    /// is accepted is the receipt's to say.
    pub(crate) fn answer_batch(
        &self,
        session: Option<&SessionId>,
        answers: Vec<HumanItemBatchAnswer>,
    ) -> Result<HumanItemBatchReceipt, ApiError> {
        let engine = self.engine()?;
        malformed_batch(&answers).map_or(Ok(()), |why| Err(ApiError::InvalidRequest(why)))?;
        engine
            .apply_batch(
                answers,
                Actor {
                    actor: actor(session),
                    on_behalf_of: None,
                    provenance: Provenance::User,
                },
            )
            .map_err(refusal)
    }
}

/// Why `answers` cannot be a batch at all, if it cannot: the shape the route
/// refuses whole, before anything reaches the journal.
fn malformed_batch(answers: &[HumanItemBatchAnswer]) -> Option<String> {
    if answers.is_empty() {
        return Some("a batch carries at least one answer".to_owned());
    }
    if answers.len() > MAX_BATCH_ANSWERS {
        return Some(format!(
            "a batch carries at most {MAX_BATCH_ANSWERS} answers, and this one has {}",
            answers.len()
        ));
    }
    let mut seen = BTreeSet::new();
    for answer in answers {
        if let Err(error) = HumanItemId::try_from(answer.id.as_str()) {
            return Some(format!("{:?} is not a human-item id: {error}", answer.id));
        }
        if !seen.insert(answer.id.as_str()) {
            return Some(format!(
                "a batch answers each item once, and {} repeats",
                answer.id
            ));
        }
        let names = |value: &Option<String>| value.as_deref().is_some_and(|v| !v.trim().is_empty());
        if !names(&answer.choice) && !names(&answer.text) {
            return Some(format!(
                "the answer to {} names neither a choice nor text",
                answer.id
            ));
        }
    }
    None
}

/// Who a write through this server is recorded as: a press in the browser,
/// suffixed with the session the server acts as when it acts as one.
fn actor(session: Option<&SessionId>) -> String {
    session.map_or_else(
        || "browser".to_owned(),
        |session| format!("browser:session:{}", session.as_str()),
    )
}

/// Whether `session` may raise an item for `owner`; an unattributed server may not.
fn owns(session: Option<&SessionId>, owner: &str) -> bool {
    session.is_some_and(|session| session.as_str() == owner)
}

/// Item `id` and every step it blocks, or the HTTP not-found refusal.
fn readable(engine: &Engine, id: &HumanItemId) -> Result<HumanItemDetail, ApiError> {
    // The engine answers an id it holds no item for with the same `Conflict`
    // a store it cannot read is answered with, so whether the id is held is
    // asked of the journal first: an id no item in any state carries is the
    // error contract's `404`, never a conflict.
    if !held(engine, id)? {
        return Err(ApiError::HumanItemNotFound(id.clone()));
    }
    engine.show(id.as_str()).map_err(refusal)
}

/// Whether any item, in any state and of any owner, carries `id`.
///
/// Every state is the engine's own declaration of them — the vocabulary its
/// CLI's `--state` parses — so a state the engine gains is searched too.
fn held(engine: &Engine, id: &HumanItemId) -> Result<bool, ApiError> {
    for state in <HumanItemState as clap::ValueEnum>::value_variants() {
        let filter = HumanItemFilter {
            state: Some(*state),
            ..HumanItemFilter::default()
        };
        if engine
            .query(&filter)
            .map_err(refusal)?
            .iter()
            .any(|view| view.item.id == id.as_str())
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The engine's typed refusal, as the error contract serves it.
fn refusal(refusal: HumanItemRefusal) -> ApiError {
    match refusal {
        unavailable @ HumanItemRefusal::Unavailable => {
            ApiError::HumanItemsUnavailable(unavailable.to_string())
        }
        HumanItemRefusal::Conflict { reason } => ApiError::HumanItemConflict(reason),
    }
}
