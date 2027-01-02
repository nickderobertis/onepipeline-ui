//! Projecting the onepipeline SDK's run records onto the wire shapes.
//!
//! The SDK owns the records — the launch record, the merged event store, the
//! folded run state, the run's plan and its one recorded result, and the
//! telemetry document
//! [`crate::telemetry`] reads. This module owns only the projection onto what
//! `docs/contract.md` serves: it renames nothing the SDK already names and
//! computes nothing the SDK already computes, and every place it does derive
//! something (a dispatch key, a session key, the time a turn spent in a model)
//! is listed in AGENTS.md as a computation proposed for the SDK, where the agent
//! reading the CLI would see it too.
//!
//! Everything here is a pure function of a [`RunView`], the run directory, and
//! that document, so a payload can be built and asserted without a server.

use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::Path;

use oneharness_core::domain::history::{HistoryRecord, HistoryShowEntry};
use oneharness_core::io::history;
use onepipeline::agents::{
    AgentScope, AgentSession, Agents, ATTEMPT_LABEL, NODE_LABEL, RUN_ID_LABEL, SCOPE_LABEL,
};
// Under the name of the library that writes them. Three vocabularies here are
// spelled alike and mean different things: `judge::Role` is who wrote a message,
// `judge::TelemetryRole` is which side ran, and this module's `Party` is what a
// member is to the pipeline.
use onejudge as judge;
use onepipeline::event::{Envelope, PipelineKind, Source};
use onepipeline::note::NoteTurn;
use onepipeline::plan::{Node, NodeKind, Plan};
use onepipeline::views::{liveness_word, DriverLiveness, RunPaths, RunSummary, RunView};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

use crate::contract::{
    ArtifactId, Confined, ConversationId, DispatchId, NamedStore, NodeId, PathSegment,
    ReferenceKind, RunId, StoreRoot, TIMELINE_SCHEMA_VERSION,
};
use crate::filter::EventFilter;
// The sibling's spending party is imported under a name of its own: this module
// also has a `Party`, and the two answer different questions — which side of a
// conversation produced a record, and whose tokens a run spent.
use crate::telemetry::{BucketName, Party as Spender, RunTelemetry};

/// One reading of a run: the view's paths, launch record and fold, over the
/// records a payload is built from.
///
/// Usually the whole merged store, exactly as [`RunView`] holds it. A timeline
/// over a run that relayed one producer record twice reads its canonical store
/// instead, and a live subscription rebuilding one owner's share of a payload
/// reads that owner's records — neither of which `RunView` can hold: the engine's
/// view is built only by reading a run, never from records a reader chose.
#[derive(Clone, Copy)]
pub struct Run<'a> {
    /// Where the run's state lives.
    pub paths: &'a RunPaths,
    /// The records this reading is built over, in merge order.
    pub events: &'a [Envelope],
    /// Each of `events`' position in the merged store, where `events` is one
    /// owner's share of it rather than the store itself.
    positions: Option<&'a [usize]>,
    /// The view itself: its launch record and its fold of the whole journal,
    /// whatever `events` holds, and what only the engine can answer about the
    /// whole run.
    pub whole: &'a RunView,
}

impl<'a> Run<'a> {
    /// The whole of what `view` read.
    #[must_use]
    pub fn of(view: &'a RunView) -> Self {
        Self {
            paths: &view.paths,
            events: &view.events,
            positions: None,
            whole: view,
        }
    }

    /// The same run, read over `events` instead.
    #[must_use]
    pub fn over(self, events: &'a [Envelope]) -> Self {
        Self {
            events,
            positions: None,
            ..self
        }
    }

    /// The same run, read over one owner's share of its merged store: `events`,
    /// each at the merged-store position `positions` names, so every address a
    /// payload serves for one of them — its `journal_order`, its `e{index}` id —
    /// is the one a reading of the whole store serves.
    #[must_use]
    pub(crate) fn share(self, events: &'a [Envelope], positions: &'a [usize]) -> Self {
        Self {
            events,
            positions: Some(positions),
            ..self
        }
    }

    /// How the run is being driven: the engine's answer about the whole run.
    fn liveness(&self) -> DriverLiveness {
        self.whole.liveness()
    }

    /// The surfaces nobody has read, off the run's own channel.
    fn unread_surfaces(&self) -> (usize, Option<u64>) {
        self.whole.unread_surfaces()
    }
}

mod calls;
pub(crate) mod file_changes;
pub(crate) mod launching;
pub(crate) mod live;
pub(crate) mod transcript;

/// The bound on an artifact body served in one response.
///
/// A tail rather than the whole file: an artifact is a recorded log, which has
/// no size a producer promised, and a read surface that streams an unbounded one
/// into a browser is a read surface that can be made to exhaust its own memory.
pub const ARTIFACT_TAIL_BYTES: usize = 64 * 1024;

/// The transport parties `transportRoleSchema` holds, and exactly those.
///
/// A session is served under a *pair*: the transport half is the side of the
/// conversation that produced the record, and the semantic half is what the
/// dispatch was for. Without the first half an agent chain that lost its provider
/// and a judge chain that lost its own read as the same sentence, which is the
/// diagnosis a whole night was once lost to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Party {
    /// The side that does the work, and the one side every dispatch has.
    Agent,
    /// The side that supervises it.
    Judge,
    /// The lint tier, which reads the work under the semantic role of whoever
    /// did it and is told apart from them by nothing else.
    Llmlint,
}

impl Party {
    /// The word the wire carries this party as.
    fn as_str(self) -> &'static str {
        match self {
            Self::Agent => "agent",
            Self::Judge => "judge",
            Self::Llmlint => "llmlint",
        }
    }

    /// The party one recorded word names, or `None` when it names none this
    /// crate can serve: the field is a closed vocabulary a client switches on,
    /// so a member called anything else is not a party at all.
    fn named(value: &str) -> Option<Self> {
        match value {
            "agent" => Some(Self::Agent),
            "judge" => Some(Self::Judge),
            "llmlint" => Some(Self::Llmlint),
            _ => None,
        }
    }
}

/// The members a run's recorded graph declarations name.
///
/// A session's `agent_role` is the **member name the run recorded for it**, and
/// it is served exactly when one of the run's own graphs declared that member:
/// the observer graph's run record and every node graph's carry the members
/// each declared, and `crate::store` reads those records off the run's launch
/// record and the streams its journal relayed. No member and no role word is
/// built into this crate — a host's `monitor` is served as `monitor`, its
/// `check-in` as `check-in`, and a member it named `sentinel` as `sentinel` —
/// so the lane vocabulary a client draws is the run's rather than one kept
/// here, and a host that names its members differently loses no lane to it.
///
/// A set of words and nothing more: a word is either one some graph of this run
/// declared or it is not, and that is the only question any reading asks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeclaredMembers {
    names: BTreeSet<MemberName>,
}

/// One member name a graph declared, in the grammar `oneagentgraph` holds a
/// member's name to: letters, digits, hyphens and underscores, and at least one
/// of them.
///
/// A run record is a file on disk read back by a later process, so what it
/// declares is external input like any other — and what this crate serves as an
/// `agent_role` is held by the client's `agentRoleSchema` to exactly that
/// grammar. Parsing at this boundary is what keeps the two in step: a word a
/// record declares that the grammar refuses is dropped here, so no session is
/// ever served a role the client would refuse the whole payload over.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[serde(transparent)]
pub struct MemberName(String);

impl MemberName {
    /// The name as the graph spelled it.
    fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Display for MemberName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for MemberName {
    type Error = String;

    /// The grammar is the sibling's own, called rather than restated.
    fn try_from(name: String) -> Result<Self, Self::Error> {
        if oneagentgraph::config::is_member_name(&name) {
            Ok(Self(name))
        } else {
            Err(format!(
                "{name:?} is not a member name: letters, digits, hyphens and underscores"
            ))
        }
    }
}

impl DeclaredMembers {
    /// The members `names` declares, in whichever order they arrive.
    ///
    /// A name the member grammar refuses is not a member and is dropped: see
    /// [`MemberName`].
    pub fn new(names: impl IntoIterator<Item = String>) -> Self {
        Self {
            names: names
                .into_iter()
                .filter_map(|name| MemberName::try_from(name).ok())
                .collect(),
        }
    }

    /// The member some graph of this run declared under `word`, if one did.
    ///
    /// What comes back is the declared name rather than the record's word: the
    /// two are equal, and the one that has been through the grammar is the one
    /// a caller may serve.
    fn named(&self, word: &str) -> Option<&MemberName> {
        self.names.iter().find(|name| name.as_str() == word)
    }

    /// The semantic role one record's session ran under.
    fn role_of(&self, event: &Envelope) -> Option<&MemberName> {
        self.agent_role(member_label(event), event.labels.persona.as_deref())
    }

    /// The semantic role a dispatched session ran under, from the first record
    /// it relayed and — for what that record left unsaid — from the
    /// `node-dispatched` that opened it.
    ///
    /// The session's own stamped member is the whole reading where there is
    /// one, exactly as [`Self::agent_role`] says: a member no graph declared is
    /// served as nothing, and the dispatch's persona is not a way around that.
    /// Only a session that stamped no member is read by a persona — its own
    /// record's first, and the dispatch's where its record carried none — and a
    /// dispatch that relayed nothing at all is read by the dispatch alone.
    fn role_of_dispatched(
        &self,
        first: Option<&Envelope>,
        dispatched: &Envelope,
    ) -> Option<&MemberName> {
        let Some(first) = first else {
            return self.role_of(dispatched);
        };
        match member_label(first) {
            Some(member) => self.agent_role(Some(member), None),
            None => self.agent_role(
                None,
                first
                    .labels
                    .persona
                    .as_deref()
                    .or(dispatched.labels.persona.as_deref()),
            ),
        }
    }

    /// The semantic role a run recorded for a session, from the member it named
    /// it and — only where it named none — from the persona it ran under.
    ///
    /// The member is the reading that survives a host naming its personas: a
    /// persona is a *style* a host invented, so `engineer` and `docs-writer` are
    /// the ordinary worker under two names, and reading a role off one drops
    /// every session a host did not happen to name after a role. The member is
    /// the run's own word for what the session *was*, and it is served as that
    /// word — when a graph of this run declared it. A stamped member decides the
    /// reading whether or not it was declared, and the persona beside it is
    /// never consulted: a record naming a member no declaration knows has said
    /// what the session was and said something this run cannot vouch for, while
    /// a persona that happens to read like a member would answer with a *style*
    /// over the run's own word. The persona is the reading for a record that
    /// stamped no member at all, which is what a `node-dispatched` is — and it
    /// is served only where a declaration names its word as a member, never
    /// through a list of persona words kept here.
    fn agent_role(&self, member: Option<&str>, persona: Option<&str>) -> Option<&MemberName> {
        match member {
            Some(member) => self.named(member),
            None => persona.and_then(|persona| self.named(persona)),
        }
    }
}

/// The kinds `onevcs` relays, as the wire strings that library writes.
///
/// The vocabulary is the sibling's rather than this crate's, so it is matched as
/// the strings the sibling emits rather than folded into an enum here — the same
/// reason the SDK keeps a relayed `EventKind` a wire string. What each payload
/// carries is `onevcs`'s own declaration, quoted where it is read.
///
/// That library's `event` module is private, but it re-exports `EventKind` from
/// its crate root, so the kinds below *are* reachable as a declaration and
/// `tests/contract.rs` holds this copy of them to it — a rename there fails
/// there, as it does for the `oneagentgraph` vocabulary beside this one. The
/// three payload *values* at the end of the module are the exception, and each
/// says so where it is declared.
pub mod vcs {
    /// `{token, identity, branch, base, worktree, clone, …}`.
    pub const SESSION_OPENED: &str = "session-opened";
    /// `{identity, elapsed, queue_position}` — one wait on one identity's lock.
    pub const LOCK_WAIT: &str = "lock-wait";
    /// `{verdict, command, output, preserved_log}`, with the log as an artifact.
    ///
    /// The one kind in this module with no variant behind it. `onevcs` **deleted**
    /// `gate-verdict` in its 0.11.0 rather than retiring it — its own `EventKind`
    /// documents both the deletion and what it cost — so there is no declaration
    /// left for `tests/contract.rs` to reconcile this copy against. It is still
    /// read here because the runs that recorded one are still runs an operator
    /// opens, and dropping the reading would take a verification span off every
    /// one of them. `tests/support/fixture_run.rs` writes the record as that
    /// library emitted it, which is the gate available.
    // llmlint: ignore[contracts_have_one_source_or_a_drift_gate] the producing library deleted this variant in 0.11.0 without retiring it, so — unlike every other kind in this module — no reachable declaration of it exists to be reconciled against, in this release or any later one. The wire is the only source left, and the fixture and goldens are the gate.
    pub const GATE_VERDICT: &str = "gate-verdict";
    /// `{branch, remote, accepted}`.
    pub const PUSH: &str = "push";
    /// `{url, host, id, base, author}`.
    pub const CHANGE_OPENED: &str = "change-opened";
    /// `{name, required, status, from_status, conclusion, state}`, with the
    /// settled check's log as an artifact. `state` is a [`CheckState`],
    /// and a record written before that library classified its checks carries
    /// none — [`check_state`] is how this crate reads either.
    pub const CHANGE_CHECK: &str = "change-check";
    /// `{url, id, base, kind, …}` — a change request is being held as a draft.
    /// `kind` is a caller's reason, or `awaiting-checks` for the draft every
    /// remote publication opens while its required checks run — served as
    /// recorded, so this crate keeps no copy of either.
    pub const CHANGE_DRAFTED: &str = "change-drafted";
    /// `{url, id, base}` — a draft was made ready for review.
    pub const DRAFT_LIFTED: &str = "draft-lifted";
    /// `{url, id, base, awaited, grace_seconds, warned}` — a draft lifted before
    /// any of its required checks had run on it, because the repository's checks
    /// skip drafts and nothing is in progress on the pushed head. Recorded beside
    /// the [`DRAFT_LIFTED`] every lift writes.
    pub const DRAFT_LIFTED_EARLY: &str = "draft-lifted-early";
    /// `{url, id, base}` — green checks left a `change-open` change whose
    /// approvals are required a draft, for its own user's review rather than the
    /// team's. The record behind a node settled `done` as `change-review-draft`.
    pub const DRAFT_KEPT_FOR_REVIEW: &str = "draft-kept-for-review";
    /// `{url, id, head, verdict, skipped}` — every required check stopped
    /// blocking: `verdict` is `passed`, or `passed-with-skipped` with `skipped`
    /// naming the required checks that concluded skipped. Served as recorded,
    /// so this crate keeps no copy of the verdict words.
    pub const CHECKS_SETTLED: &str = "checks-settled";
    /// What one review-bearing record's `review` reads from its payload, field by
    /// field and by the kind of value each field holds.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct ReviewRecord {
        /// The record's kind.
        pub kind: &'static str,
        /// Words, served when the record carried one that is not blank.
        pub words: &'static [&'static str],
        /// Lists of check names, served only when every entry names one.
        pub lists: &'static [&'static str],
        /// Booleans, served as recorded.
        pub flags: &'static [&'static str],
        /// Lengths of time in seconds, served when finite and not negative.
        pub durations: &'static [&'static str],
        /// Whether `state` is served, as [`check_state`] classifies the record —
        /// always present, because a record written before `onevcs` carried one
        /// is still classified from its `status` and `conclusion`.
        pub state: bool,
    }

    impl ReviewRecord {
        /// Every field name this record's `review` can carry.
        pub fn fields(&self) -> impl Iterator<Item = &'static str> {
            let state: &'static [&'static str] = if self.state {
                &["state", "requirement", "url"]
            } else {
                &[]
            };
            self.words
                .iter()
                .chain(self.lists)
                .chain(self.flags)
                .chain(self.durations)
                .chain(state)
                .copied()
        }
    }

    const fn review(kind: &'static str) -> ReviewRecord {
        ReviewRecord {
            kind,
            words: &[],
            lists: &[],
            flags: &[],
            durations: &[],
            state: false,
        }
    }

    /// The kinds whose events carry `review`, each with every field that
    /// record's `review` reads.
    ///
    /// The one table of them: the timeline reads a record through it, and the
    /// tests that hold the schema-11 paragraph of `docs/contract.md` and the
    /// base commit's timeline to those kinds read it too.
    // llmlint: ignore-block[contracts_have_one_source_or_a_drift_gate] the field names are `onevcs`'s payloads, which onevcs 0.36.0 declares only as `json!` literals at its private emission sites and in prose on `EventKind` — no type, schema or packaged contract document carries them, and onepipeline 0.57.0's packaged docs/contract.md does not name them either — so nothing reachable offline can be reconciled against. The kinds themselves are held to `onevcs::EventKind` by tests/contract.rs, every field of this table to docs/contract.md's schema-11 paragraph by the same file, and the fields to the producer's emitted shape by the review fixture the e2e journeys serve.
    pub const REVIEW_RECORDS: [ReviewRecord; 6] = [
        ReviewRecord {
            words: &["name"],
            flags: &["required"],
            state: true,
            ..review(CHANGE_CHECK)
        },
        ReviewRecord {
            words: &["kind", "base"],
            ..review(CHANGE_DRAFTED)
        },
        ReviewRecord {
            words: &["base"],
            ..review(DRAFT_LIFTED)
        },
        ReviewRecord {
            words: &["base"],
            lists: &["awaited"],
            flags: &["warned"],
            durations: &["grace_seconds"],
            ..review(DRAFT_LIFTED_EARLY)
        },
        ReviewRecord {
            words: &["base"],
            ..review(DRAFT_KEPT_FOR_REVIEW)
        },
        ReviewRecord {
            words: &["head", "verdict"],
            lists: &["skipped"],
            ..review(CHECKS_SETTLED)
        },
    ];
    // llmlint: ignore-end[contracts_have_one_source_or_a_drift_gate]
    /// `{url, sha}`.
    pub const CHANGE_MERGED: &str = "change-merged";
    /// `{identity, sha, base}` — the merge the host had queued completed.
    pub const MERGE_COMPLETED: &str = "merge-completed";
    /// `{branch, sha, provenance}` — work committed onto a preserved branch.
    pub const COMMIT_PRESERVED: &str = "commit-preserved";
    /// `{branch, base, attempts}` — the bounded resolve-and-requeue gave up.
    pub const SYNC_CONFLICT: &str = "sync-conflict";
    /// The worktree a dispatch was given has been taken away again, which is the
    /// last thing that can be said about what it was doing on it.
    pub const SESSION_CLOSED: &str = "session-closed";
    /// `{identity, …}` — the clone this library keeps was brought up to date,
    /// which it does both to cut a worktree and to publish from one.
    pub const FETCH: &str = "fetch";

    /// `{identity, target, form, outcome, version, elapsed_ms}` — one look at one
    /// **automated** release target, and what the registry answered. A human-step
    /// target is never probed: nothing but a person can say it is done.
    pub const RELEASE_PROBED: &str = "release-probed";
    /// `{identity, target, version, landing_commit, actor, superseded}` — a person
    /// said the human step they owed had been performed, naming the commit the
    /// release carried. `superseded` is a later acknowledgement having replaced it.
    pub const RELEASE_ACKNOWLEDGED: &str = "release-acknowledged";
    /// `{identity, target, style, version, landing_commit}` — a release is out.
    ///
    /// The one record this crate joins a node to, and it is joined by
    /// `landing_commit` rather than by a node label: a release is observed long
    /// after the dispatch that produced the work ended and outside any session, so
    /// nothing stamps this envelope with a node at all. `release_of`, in this
    /// module's parent, is that join.
    pub const RELEASE_OBSERVED: &str = "release-observed";

    /// `{branch, root, parents, head, outcome}` — a stack base was assembled: a
    /// branch cut from `root` carrying a merge of each parent, put on its origin
    /// with no change request. `outcome` is `created`, `advanced`, `unchanged` or
    /// `conflicted`. Not a [`PUSH`], because a stack base publishes nothing.
    pub const STACK_BASE_ASSEMBLED: &str = "stack-base-assembled";
    /// `{change_url, count, unchanged, marker_digest, cost}` — a change request's
    /// review feedback was read, with `cost` as `{graphql_points, rest_requests}`.
    pub const REVIEW_COMMENTS_READ: &str = "review-comments-read";
    /// `{change_url, comment, reply, url, threaded, key, existing}` — a reply to
    /// one review comment was posted, or found already posted under `key`.
    pub const REVIEW_REPLY_POSTED: &str = "review-reply-posted";
    /// `{repo, count, landed, cost}` — where a batch of one repository's change
    /// requests stand was read, with `landed` the ones whose landing it recorded.
    pub const CHANGE_STANDINGS_READ: &str = "change-standings-read";
    /// `{change_url, from, to, outcome, body_written}` — a change request moved
    /// onto another base (`retargeted`) or was found on it already (`unchanged`).
    pub const CHANGE_RETARGETED: &str = "change-retargeted";
    /// `{change_url, restored_base, at}` — a closed change request was reopened
    /// over the base branch restored on the origin at commit `at`.
    pub const CHANGE_REOPENED: &str = "change-reopened";
    /// `{branch, head, base, change_url}` — a publication found its change
    /// request open at the boundary its verification passed and resumed it at its
    /// hosted checks, pushing nothing. Precedes that publication's
    /// [`CHANGE_OPENED`]; not a [`PUSH`], because nothing was pushed.
    pub const PUBLICATION_RESUMED: &str = "publication-resumed";

    /// The relayed kinds that do not, on their own, say a publication began.
    ///
    /// A node that relayed nothing but these published nothing. Why the list is
    /// negative, and why a [`FETCH`] is on it, is in `src/AGENTS.md`.
    pub const SILENT_ON_PUBLICATION: [&str; 3] = [SESSION_OPENED, FETCH, SESSION_CLOSED];

    /// The command `onevcs` records for the gate that is git's own hook.
    ///
    /// A `pre-push` gate's verdict arrives as push output and nowhere else, so
    /// that library writes it under this exact command rather than a path; it is
    /// the only record of the hook having run at all.
    // llmlint: ignore[contracts_have_one_source_or_a_drift_gate] unlike the kinds above, this is a payload *value* that library builds inline in a private `publish` module and re-exports nothing of, so there is no declaration a consumer can reach and nothing to reconcile a copy against. `tests/support/fixture_run.rs` writes the record as that library emits it and the goldens pin what this crate makes of it, which is the whole of the gate available.
    pub const PRE_PUSH_COMMAND: &str = "the repository's pre-push hook";

    /// The verdict word a gate that passed is recorded with.
    // llmlint: ignore[contracts_have_one_source_or_a_drift_gate] the same reason as the command above: `onevcs` renders this word from a private `gate::Ruling` it re-exports nothing of, so the wire is the only declaration reachable and the goldens are the gate available.
    pub const GATE_PASSED: &str = "pass";

    /// The five states `onevcs` classifies one check into, as its `CheckState`
    /// declares them and in its order. `tests/contract.rs` holds this copy to
    /// that type, so a state added or renamed there fails there.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum CheckState {
        /// Concluded `success` or `neutral`.
        Passed,
        /// Concluded in a way that blocks a merge.
        Failed,
        /// Concluded `skipped`: it did not run, and is never read as passed.
        Skipped,
        /// Not settled yet.
        Pending,
        /// Concluded `cancelled` or `stale`: the host ended it with no verdict.
        NoVerdict,
    }

    impl CheckState {
        /// Every state, in the order that library declares them.
        pub const ALL: [Self; 5] = [
            Self::Passed,
            Self::Failed,
            Self::Skipped,
            Self::Pending,
            Self::NoVerdict,
        ];

        /// The word that library writes the state as.
        #[must_use]
        pub const fn as_str(self) -> &'static str {
            match self {
                Self::Passed => "passed",
                Self::Failed => "failed",
                Self::Skipped => "skipped",
                Self::Pending => "pending",
                Self::NoVerdict => "no-verdict",
            }
        }

        /// The state a written word names, or `None` for one this build does not know.
        #[must_use]
        pub fn from_wire(word: &str) -> Option<Self> {
            Self::ALL.into_iter().find(|state| state.as_str() == word)
        }

        /// Whether a record in this state reports nothing against the work: a
        /// check that passed reported for it and one still running has said
        /// nothing yet. A skipped check ran nothing, so it is held against the
        /// work rather than counted as a pass.
        #[must_use]
        pub const fn reports_nothing_against(self) -> bool {
            matches!(self, Self::Passed | Self::Pending)
        }
    }

    /// The state one [`CHANGE_CHECK`] record's check was in.
    ///
    /// The record's own `state` wherever it carries one this build knows — that
    /// library classified the check as it wrote it, and its reading is the one a
    /// reader is owed. A record written before that library carried `state` is
    /// read from its raw `status` and `conclusion` on the terms `onevcs::Check::
    /// state` reads them, which `tests/contract.rs` holds this reading to: a check
    /// is pending until its status is `completed`, `success` and `neutral` pass,
    /// `skipped` is skipped, `cancelled` and `stale` carry no verdict, and every
    /// other conclusion fails. So a skipped check is never read as passed, whoever
    /// wrote it — the copy of green conclusions this replaced counted `skipped`
    /// among them, which called a change verified that nothing had verified.
    #[must_use]
    pub fn check_state(payload: &serde_json::Map<String, serde_json::Value>) -> CheckState {
        if let Some(declared) = payload
            .get("state")
            .and_then(serde_json::Value::as_str)
            .and_then(CheckState::from_wire)
        {
            return declared;
        }
        let settled = payload
            .get("status")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|status| status.eq_ignore_ascii_case("completed"));
        if !settled {
            return CheckState::Pending;
        }
        match payload
            .get("conclusion")
            .and_then(serde_json::Value::as_str)
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("success" | "neutral") => CheckState::Passed,
            Some("skipped") => CheckState::Skipped,
            Some("cancelled" | "stale") => CheckState::NoVerdict,
            _ => CheckState::Failed,
        }
    }
}

/// The kinds `oneagentgraph` relays, and the keys the usage it relays is written
/// with, on the same terms as the `onevcs` vocabulary beside it: matched as the
/// wire strings that library writes, because the vocabulary is the sibling's.
///
/// Unlike `onevcs`, that library declares this vocabulary in a public module, so
/// `tests/contract.rs` holds the names here to the sibling's own types rather
/// than to a second reading of the wire. One of them it does not, and it says so
/// where it is declared.
pub mod graph {
    /// `{kind, name, detail, truncated, output, output_truncated, tool_call_id,
    /// index}` — one bounded tool summary, or the observation that answered one,
    /// published from inside a turn rather than after it.
    pub const TURN_ACTIVITY: &str = "turn-activity";
    /// A turn finished, carrying the [`USAGE`] it consumed and the interval it
    /// ran over.
    pub const TURN_COMPLETED: &str = "turn-completed";
    /// Where that usage sits on the payload.
    pub const USAGE: &str = "usage";
    /// Input tokens.
    ///
    /// The five keys here are `onejudge::Usage`'s, not `oneagentgraph`'s own
    /// `event::Usage`, which nothing writes — see `src/AGENTS.md`.
    /// `tests/contract.rs` holds them to the type that writes them.
    pub const INPUT_TOKENS: &str = "input_tokens";
    /// Output tokens.
    pub const OUTPUT_TOKENS: &str = "output_tokens";
    /// Tokens read from the prompt cache.
    pub const CACHE_READ_TOKENS: &str = "cache_read_tokens";
    /// Tokens written to the prompt cache.
    pub const CACHE_WRITE_TOKENS: &str = "cache_write_tokens";
    /// What the turn cost.
    pub const COST_USD: &str = "cost_usd";

    /// A turn began on one side of a member's conversation.
    pub const TURN_STARTED: &str = "turn-started";
    /// The producer's own 1-based number for the turn a [`TURN_STARTED`] opens.
    ///
    /// The one name in this module with no type behind it: `oneagentgraph` builds
    /// this payload inline, so `tests/contract.rs` holds the copy to the public
    /// `render::line` that reads it instead. Why a turn is joined by this number
    /// rather than by position is in `src/AGENTS.md`.
    pub const TURN: &str = "turn";
    /// `{member, delivered, input_bytes, reason}` — an operator asked a member's
    /// in-flight turn to do something else. Published for every interrupt,
    /// delivered or not, which is what makes "the lever was pulled and nothing
    /// happened" a thing a reader of the run can see.
    pub const TURN_INTERRUPTED: &str = "turn-interrupted";
    /// A member began: the first record of the session it is about to run, and
    /// the one moment a session has that its own messages cannot supply.
    pub const MEMBER_STARTED: &str = "member-started";
    /// A member's process died: whatever it was doing, it is not doing it now.
    pub const MEMBER_DIED: &str = "member-died";
    /// A member settled, which ends its turns.
    pub const MEMBER_SETTLED: &str = "member-settled";
    /// A member's periodic proof it is alive, which says nothing of what it is doing.
    pub const MEMBER_HEARTBEAT: &str = "member-heartbeat";
    /// The member a record is about, on a [`TURN_INTERRUPTED`] payload as well as
    /// in the labels.
    pub const MEMBER: &str = "member";
    /// Whether the run took ownership of the redirection.
    pub const DELIVERED: &str = "delivered";
    /// How many bytes of redirection were offered.
    pub const INPUT_BYTES: &str = "input_bytes";
    /// Why the delivery did not land — carried exactly when it did not.
    pub const REASON: &str = "reason";

    /// `{turn, role, text, truncated}` — one party's own words for one turn,
    /// published as the turn happens rather than kept until it settles.
    ///
    /// The names from here to the end of this module are the ones the producer
    /// added when it corrected what a live turn publishes, and they are the whole
    /// of what a dispatch still in flight can be read from. Every one of them is
    /// a field of `oneagentgraph::event::TurnStarted`, `TurnMessage`,
    /// `TurnCompleted` or `TurnActivity`, so `tests/contract.rs` holds each to
    /// the payload type that writes it — a key renamed there fails on that gate
    /// rather than in a live transcript that quietly stops carrying a reply.
    pub const TURN_MESSAGE: &str = "turn-message";
    /// Which party a turn record is about: `assistant`, `user` or `system`.
    ///
    /// Read as half of the key a turn is joined by, never as a word this crate
    /// switches on: the two sides of a conversation number their turns
    /// independently, so a number alone reads one side's turn as the other's.
    pub const ROLE: &str = "role";
    /// The party whose words a transcript serves as a turn's reply.
    ///
    /// A `role` is a `String` on the wire; `oneagentgraph::event::Party` is the
    /// closed set the producer mints one from, and this word is that type's own
    /// spelling of it.
    pub const ASSISTANT_ROLE: &str = "assistant";
    /// A party's own words on a [`TURN_MESSAGE`].
    pub const TEXT: &str = "text";
    /// Whether [`TEXT`] was cut to the producer's bound.
    pub const TRUNCATED: &str = "truncated";
    /// The message a [`TURN_STARTED`] says its turn answers.
    pub const INSTRUCTION: &str = "instruction";
    /// Whether [`INSTRUCTION`] was cut to the producer's bound.
    pub const INSTRUCTION_TRUNCATED: &str = "instruction_truncated";
    /// When a turn began, on the record that opened it and again on the one that
    /// closed it.
    pub const STARTED_AT: &str = "started_at";
    /// When a turn ended.
    pub const FINISHED_AT: &str = "finished_at";
    /// A tool event's own kind: [`TOOL_RESULT`], or a call.
    pub const KIND: &str = "kind";
    /// The tool a call named; absent on the observation that answers one.
    pub const NAME: &str = "name";
    /// The bounded summary of what a call was given.
    pub const DETAIL: &str = "detail";
    /// The observation kind, which answers a call rather than making one.
    ///
    /// The one name in this module with no field or variant behind it:
    /// `TurnActivity::kind` is a `String`, because a *call's* kind is the
    /// producing harness's own word and is served through verbatim. This is the
    /// one word the producer closes, and it closes it inline.
    // llmlint: ignore[contracts_have_one_source_or_a_drift_gate] `oneagentgraph::event::TurnActivity::kind` is a `String` rather than an enum — deliberately, so a call's kind can be the harness's own word — so this single closed spelling is declared by no type a consumer can reach. `tests/support/fixture_run.rs` writes the record as that library emits it and the goldens pin what this crate makes of it, which is the whole of the gate available.
    pub const TOOL_RESULT: &str = "tool_result";
    /// The agent's own text, published from inside a turn under a tool event's
    /// kind: no name, no input, and the words as its [`OUTPUT`].
    ///
    /// Held by `tests/contract.rs` to the `oneharness-core` history-record schema
    /// that declares it, beside [`REASONING`]: the two words that schema closes for
    /// an agent's words rather than its actions.
    pub const MESSAGE: &str = "message";
    /// The agent's own reasoning, published the way [`MESSAGE`] is.
    pub const REASONING: &str = "reasoning";
    /// What a tool returned, on the observation that carries it.
    pub const OUTPUT: &str = "output";
    /// Whether [`OUTPUT`] was cut to the producer's bound.
    pub const OUTPUT_TRUNCATED: &str = "output_truncated";
    /// The harness's own identity for a call, which is what an observation is
    /// joined back to it by where both carry one.
    pub const TOOL_CALL_ID: &str = "tool_call_id";
    /// A tool event's position within its turn, which is what an observation is
    /// joined by where no identity was published.
    pub const INDEX: &str = "index";

    /// `{turn, judge, kind, decision, reason}` — one judge of a stacked panel
    /// decided on one worker turn, published once per judge per supervisor turn.
    ///
    /// It names no session, so it is joined to the conversation it belongs to the
    /// way a settlement is — by `{stream}.{member}` — and to the row by [`TURN`],
    /// which is the worker's own turn number. Every key is a field of
    /// `oneagentgraph::event::JudgeDecided`, and `tests/contract.rs` holds each to
    /// it.
    pub const JUDGE_DECIDED: &str = "judge-decided";
    /// The judge's label within its panel, on a [`JUDGE_DECIDED`].
    pub const JUDGE: &str = "judge";
    /// What that judge decided, in onejudge's own spelling.
    pub const DECISION: &str = "decision";
}

/// The release kinds `onepipeline` writes about a node's own dependencies, as the
/// wire strings that library writes.
///
/// A sibling module to [`vcs`] rather than a re-export of
/// `onepipeline::event::PipelineKind`, on the terms that module's own kinds are
/// declared under: the vocabulary belongs to the producer and this is the copy
/// each payload's shape is documented beside. They are what a node *waiting on a
/// release* records — the other half of the sequencing the `onevcs` kinds are the
/// first half of, and `tests/contract.rs` holds all three to that library's own
/// `PipelineKind`.
///
/// This crate reads none of these three for a payload it computes; they are here
/// so the six kinds are declared in one place with the payload each carries, and
/// `tests/contract.rs` holds every one of them to the browser's own category
/// corpus too. The timeline serves each record's own fields through
/// `release_facts`.
pub mod pipeline {
    /// `{node, awaiting: [{dep, identity, target, style, action, since,
    /// waited_seconds, last_answer}]}` — a node is held until a dependency's
    /// release is out, one entry per thing it is held on.
    ///
    /// `style` is `automated` or `human-step`, and `action` is carried only on a
    /// human-step entry, because only that one is a thing somebody has to be told
    /// to do. `last_answer` is that library's own word for what the last look
    /// found: `not-released`, `awaiting-human-step`, `not-answered` or
    /// `not-landed`.
    pub const RELEASE_WAIT: &str = "release-wait";
    /// `{node, dep, identity, target, style, version}` — the release a node was
    /// held on is out, and the wait is over.
    pub const RELEASE_ARRIVED: &str = "release-arrived";
    /// `{node, delivery, versions: [{identity, target, version}]}` — the versions
    /// that arrived were written into the node's own context, `live` into the turn
    /// already running or `next` onto its next dispatch.
    pub const RELEASE_ADOPTED: &str = "release-adopted";
}

/// What one accepted live edit compiled to, as `onepipeline` writes it on an
/// `edit-committed` payload.
///
/// The SDK declares `edits::Operation` and `edits::Delivery` in a private module,
/// so — like the `onevcs` vocabulary above and unlike `oneagentgraph`'s — the wire
/// is the only declaration a consumer can reach. What is gated instead is what
/// is public beside it: the *submitted* `onepipeline::channel::Command`, and the
/// `onepipeline::note::Reached` disposition a `note-delivered` operation flattens
/// in, so `tests/contract.rs` holds this crate's reading of a note's delivery to
/// that library's own types, and `tests/support/fixture_run.rs` writes the
/// operations as the reconciler compiles them.
///
/// Two operations say where a note went, because two engines wrote them. The
/// `context` op compiled to [`CONTEXT_ADDED`] and is gone from the submitted
/// vocabulary; the `note` op that replaced it compiles to [`NOTE_DELIVERED`].
/// The engine still folds the older one and so does this crate — a run that
/// recorded a `context-added` is still a run an operator opens.
// llmlint: ignore[contracts_have_one_source_or_a_drift_gate] `onepipeline` declares `edits::Operation` and `edits::Delivery` in a private module, in 0.37.0 as in every release before it, so there is no type to generate from and nothing to compare a copy against. Making that module public is the proposal recorded in src/AGENTS.md; until it lands, the gate available is the public `channel::Command` and `note::Reached` beside it, which `tests/contract.rs` asserts, plus the goldens written from a real reconciler's output.
mod edits {
    /// The compiled mutations one accepted edit became.
    pub const OPERATIONS: &str = "operations";
    /// The tag each operation is discriminated by.
    pub const KIND: &str = "kind";
    /// `{node, note, delivery}` — a planner note reached a node, as the removed
    /// `context` op recorded it. Nothing writes this any more; runs that hold
    /// one are still read.
    pub const CONTEXT_ADDED: &str = "context-added";
    /// `{node, addressee, text, criterion?, reached, turn?, completion_reason?}` — a
    /// manager's note was delivered into a node's live conversation, or carried
    /// to that node's next dispatch because no turn of it took the note.
    pub const NOTE_DELIVERED: &str = "note-delivered";
    /// The node the note was for.
    pub const NODE: &str = "node";
    /// Where the note actually went: [`LIVE`] or [`DEFERRED`].
    pub const DELIVERY: &str = "delivery";
    /// Into the turn that was running when the edit arrived.
    pub const LIVE: &str = "live";
    /// Onto the node's next dispatch. Also what a record written before delivery
    /// had modes means, which is why an absent `delivery` reads as this one.
    pub const DEFERRED: &str = "deferred";
    /// Which party of the conversation took a delivered note — the tag
    /// `onepipeline::note::Reached` is flattened onto a [`NOTE_DELIVERED`] under.
    pub const REACHED: &str = "reached";
    /// The one disposition that means nobody read the note: it was carried to
    /// the node's next dispatch. Every other word that enum spells is a party
    /// of the running conversation having taken it — `queued` included, because
    /// the turn that opens next is that same conversation's.
    pub const CARRIED: &str = "carried";
    /// The words a delivered note's `reached` can carry, in the SDK's own order.
    /// Closed, as the enum is: a word outside it is a record this build cannot
    /// read and is dropped rather than relayed for a client to fail on.
    pub const REACHED_WORDS: [&str; 5] = ["queued", "worker", "supervisor", "judged-with", CARRIED];
    /// How the live turn that took a delivered note took it — the tag
    /// `onepipeline::note::NoteTurn` is written under beside a `worker` or
    /// `supervisor` [`REACHED`], and read back as that public enum. Absent from a
    /// record written before the field existed, which says nothing about it.
    pub const TURN: &str = "turn";
}

/// The party a record names as its own, when it names one this crate serves.
///
/// Read in the order the producing libraries stamp it: `oneagentgraph` writes a
/// `role` on the records that carry one, the graph member is the party a graph
/// declared a member for, and a persona names the side the member runs under. A
/// word outside `transportRoleSchema` names no party at all, so it is dropped
/// rather than served for a client to fail on.
fn named_transport_role(event: &Envelope) -> Option<Party> {
    let named = |value: Option<&str>| Party::named(value?);
    named(event.payload.get("role").and_then(Value::as_str))
        .or_else(|| named(event.labels.extra.get("role").and_then(Value::as_str)))
        .or_else(|| named(member_label(event)))
        .or_else(|| named(event.labels.persona.as_deref()))
}

/// The graph member a record was stamped for, wherever its producer put it.
///
/// The bus's envelope carries `member` in a typed slot of its own, which is
/// where every producer linked here writes it; a record written before that
/// slot existed carries it among the extras under the same key, and those runs
/// are still opened. A blank stamp is no stamp.
fn member_label(event: &Envelope) -> Option<&str> {
    event
        .labels
        .member
        .as_deref()
        .or_else(|| {
            event
                .labels
                .extra
                .get(graph::MEMBER)
                .and_then(Value::as_str)
        })
        .filter(|member| !member.trim().is_empty())
}

/// The party that produced one record.
///
/// [`Party::Agent`] is the answer for a record that names none, and a default
/// rather than a stamp: it is the party that is left when nothing else was
/// named, and it is the one side every dispatch has.
fn transport_role(event: &Envelope) -> Party {
    named_transport_role(event).unwrap_or(Party::Agent)
}

/// The party a group of records belongs to: the first of them that names one.
///
/// A session is one party's side of a conversation, and only some of its records
/// say so — a tool summary carries no `role` where the settle that follows it
/// does. Taking the first answer rather than each record's own keeps every span
/// and every link of one session under the one party that ran it.
fn relayed_transport_role<'a>(events: impl IntoIterator<Item = &'a Envelope>) -> Party {
    events
        .into_iter()
        .find_map(named_transport_role)
        .unwrap_or(Party::Agent)
}

/// Now, as the envelope's `observed_at`.
#[must_use]
pub fn now_rfc3339() -> String {
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .unwrap_or_else(|_| "1970-01-01T00:00:00Z".to_owned())
}

/// Epoch milliseconds as the stamp every other record in the stream is written
/// as: RFC 3339, millisecond precision, UTC.
///
/// Spelled out rather than left to the default rendering, which drops trailing
/// zeros: a derived instant has to be the same shape as a recorded one, or a
/// client comparing two stamps is comparing two spellings.
fn rfc3339_of(millis: i128) -> Option<String> {
    let format = time::macros::format_description!(
        "[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:3]Z"
    );
    OffsetDateTime::from_unix_timestamp_nanos(millis.checked_mul(1_000_000)?)
        .ok()?
        .format(&format)
        .ok()
}

/// An RFC 3339 timestamp as epoch milliseconds, or `None` if it is not one.
#[must_use]
pub fn millis_of(ts: &str) -> Option<i128> {
    OffsetDateTime::parse(ts, &Rfc3339)
        .ok()
        .map(|at| at.unix_timestamp_nanos() / 1_000_000)
}

/// The opaque, stable, irreversible name of the session that launched a run.
///
/// The raw launching session id may be sensitive and is never served; this is
/// what lets a client group runs by the planner that launched them without it.
pub(crate) fn session_key(session: &str) -> String {
    let digest = Sha256::digest(session.as_bytes());
    digest[..6].iter().fold(String::new(), |mut out, byte| {
        out.push_str(&format!("{byte:02x}"));
        out
    })
}

/// A launcher name from the closed vocabulary a client switches on.
fn launcher_word(launcher: &str) -> &'static str {
    match launcher {
        "claude-code" => "claude-code",
        "codex" => "codex",
        _ => "unknown",
    }
}

/// The per-node statuses the wire's vocabulary holds, and exactly those.
///
/// Closed because a client switches on it exhaustively: a word outside this set
/// has no rendering, and the run's recorded result can hold any word at all.
// llmlint: ignore-block[invalid_states_unrepresentable] the same filter, over a field the run's own result can hold any word at all in: `status_word` maps what the run wrote onto exactly this set, and `node_counts` still reports the raw word, which an enum would have destroyed.
const NODE_STATUSES: [&str; 14] = [
    "pending",
    "ready",
    "running",
    "waiting",
    "blocked",
    "skipped",
    "done",
    "not-completed",
    "failed",
    "parked",
    "cancelled",
    // Finished work waiting on a release before it may land: held as a draft
    // change request, or held unlanded on its origin where its publication opens
    // none. The engine's words since 0.95.0, served as themselves.
    "complete-but-draft",
    "complete-but-held",
    "unknown",
];
// llmlint: ignore-end[invalid_states_unrepresentable]

/// The status word a client renders, from whatever the run recorded.
///
/// The engine's own words pass through unchanged — `ready` among them, since
/// schema 24. Anything else the vocabulary does not hold is `unknown`, rather
/// than passed through for a client to fail on or mapped onto a neighbouring
/// meaning it does not have. The word itself is not lost: `node_counts` reports
/// what the engine said.
fn status_word(status: &str) -> &str {
    if NODE_STATUSES.contains(&status) {
        status
    } else {
        "unknown"
    }
}

/// Whether a status is one the journal can record for a node, as opposed to one
/// derived on every read. Only recorded ones belong in `node_states`.
fn is_recorded_state(status: &str) -> bool {
    matches!(
        status,
        "running"
            | "done"
            | "failed"
            | "waiting"
            | "parked"
            | "cancelled"
            | "complete-but-draft"
            | "complete-but-held"
    )
}

/// The key that groups the sessions of one node's dispatch.
///
/// Derived rather than recorded: the SDK's journal stamps a dispatch with its
/// run and node but mints no id for it, and schema 10 serves one. Execution is
/// continuous, so the pair is the whole of what identifies a dispatch — the
/// round that used to be its third part is not a thing any run has — and the
/// derived key is stable across reads and across processes.
///
/// A node that is re-dispatched keeps the key: the SDK re-asks a dispatch that
/// produced nothing and records each attempt as its own `node-dispatched`
/// carrying `attempt`, and every one of them is the same node's same work. The
/// key groups the sessions of a node's dispatch, which is what a reader telling
/// a worker's transcript from its judge's needs it for.
///
/// A [`DispatchId`] rather than a bare `String`, and `None` when the run and
/// node on disk cannot form one: a client reads `dispatch_id` to ask about the
/// dispatch, so minting one the contract's own boundary would reject is the
/// drift the newtype exists to prevent.
fn dispatch_key(run: &str, node: &str) -> Option<DispatchId> {
    DispatchId::try_from(format!("{run}.{node}")).ok()
}

/// Read one JSON document, or `None` if it is missing or unreadable.
///
/// A run directory is recorded, not curated: a half-written result is a file
/// this read skips, not a run it refuses to serve.
fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

/// One run, as `GET /api/v2/runs` lists it, out of a **fold** of its journal.
///
/// **No route serves this.** [`run_row`] is what a listing serves, out of the
/// run's bounded summary document, and this is the reading it is held equal to:
/// `tests/contract.rs`'s `a_row_read_from_the_summary_is_the_row_a_fold_produces`
/// serves the same run directories both ways and compares the two rows field by
/// field. Every derivation here reaches the SDK's own fold — `liveness_word`,
/// the projection's statuses, the run's recorded result — so a row read the
/// bounded way that stopped agreeing with the run is a failing test rather than
/// a row an operator has to disbelieve.
///
/// `telemetry` is what the sibling aggregated for this run, or `None` when it
/// could not be asked — in which case every timing the row carries is absent,
/// which is what an unknown clock is.
#[must_use]
pub(crate) fn run_summary_over(view: &Run<'_>, telemetry: Option<&RunTelemetry>) -> Value {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for recorded in node_statuses(view).values() {
        *counts.entry(recorded.status.clone()).or_insert(0) += 1;
    }
    let mut summary = Map::new();
    summary.insert("run_id".into(), json!(view.paths.run));
    summary.insert("state".into(), json!(state_word(view)));
    summary.insert("phase".into(), json!(phase_word(view)));
    summary.insert("last_event".into(), last_event(view));
    if let Some(at) = view.whole.state.last_write_at {
        summary.insert("last_progress_at".into(), json!(at / 1_000));
    }
    summary.insert("timing_quality".into(), json!(timing_quality(view)));
    summary.insert("linkage_quality".into(), json!("labelled"));
    summary.insert("timing".into(), timing(telemetry, &measured(view.events)));
    summary.insert("node_counts".into(), json!(counts));
    summary.insert("launch".into(), launch(view));
    if !view.whole.launch.labels.is_empty() {
        summary.insert("labels".into(), json!(view.whole.launch.labels));
    }
    if let Some(group) = &view.whole.launch.group {
        summary.insert("group".into(), json!(group));
    }
    // Schema 18: where the run belongs and whether anything waits on it, read
    // off the fold exactly as `run_row` reads them off the summary — the launch
    // record's project, the launched plan's name through the SDK's own loader
    // (which is where the summary reads it, so a run whose journal holds no
    // plan to fold still names it), the SDK's own liveness word, and the
    // channel's unread count.
    if !view.whole.launch.project.is_empty() {
        summary.insert("project".into(), json!(view.whole.launch.project));
    }
    if let Some(name) = onepipeline::views::plan_of(view.paths)
        .ok()
        .and_then(|plan| plan.name)
    {
        summary.insert("project_name".into(), json!(name));
    }
    summary.insert("liveness".into(), json!(view.liveness().as_str()));
    summary.insert("unread_surfaces".into(), json!(view.unread_surfaces().0));
    Value::Object(summary)
}

/// `run_summary`, over everything `view` read: the whole merged store.
#[must_use]
pub fn run_summary(view: &RunView, telemetry: Option<&RunTelemetry>) -> Value {
    run_summary_over(&Run::of(view), telemetry)
}

/// The same row, read from the run's **bounded summary** rather than from a fold
/// of its journal.
///
/// This is what `GET /api/v2/runs` serves. `RunSummary` is one fixed-size
/// document per run, kept current by whatever appends to that run's journal, so
/// a row costs the same read whether the run recorded ten records or ten
/// million — which is the whole reason a listing stopped being proportional to
/// the store behind it.
///
/// Three things are read beside it, and each is bounded and paid **only for a
/// row that is served**: the run's own recorded result, for the run whose
/// journal this host cannot fold and whose result is then the only account of
/// its nodes; the host reading behind [`crate::liveness`]; and the channel queue
/// that reading consults for a run already gone quiet.
///
/// `run` rather than the document's own `run_id`: a summary is read out of a
/// directory under the runs root, and a client turns the id on this row straight
/// back into `GET /api/v2/runs/{run}` — so what is served here is an id that
/// route would accept, and a directory the contract's own boundary refuses never
/// reaches this function at all.
///
/// `telemetry` is the run's clock — [`crate::telemetry::of_aggregate`] over the
/// document the summary carries — or `None` when it could not be read, in which
/// case every timing here is absent, which is what an unknown clock is.
#[must_use]
pub fn run_row(
    run: &RunId,
    summary: &RunSummary,
    paths: &RunPaths,
    telemetry: Option<&RunTelemetry>,
) -> Value {
    let mut row = Map::new();
    row.insert("run_id".into(), json!(run));
    row.insert("state".into(), json!(summary_state_word(summary)));
    row.insert("phase".into(), json!(summary_phase_word(summary)));
    row.insert(
        "last_event".into(),
        summary
            .last_event_kind
            .as_ref()
            .map_or(Value::Null, |kind| json!(kind)),
    );
    if let Some(at) = summary.last_write_at {
        row.insert("last_progress_at".into(), json!(at / 1_000));
    }
    row.insert(
        "timing_quality".into(),
        json!(summary_timing_quality(summary)),
    );
    row.insert("linkage_quality".into(), json!("labelled"));
    // Nothing in a run's records measures a tool call's own interval, so what
    // the fold contributes to a row's timing is nothing at all — see `Measured`.
    row.insert("timing".into(), timing(telemetry, &Measured::default()));
    row.insert(
        "node_counts".into(),
        json!(summary_node_counts(summary, paths)),
    );
    row.insert("launch".into(), summary_launch(run, summary));
    if !summary.labels.is_empty() {
        row.insert("labels".into(), json!(summary.labels));
    }
    if let Some(group) = &summary.group {
        row.insert("group".into(), json!(group));
    }
    // Schema 18, off the document and the two bounded reads beside it: the
    // project and name the summary records, the SDK's listing liveness over the
    // document, and the channel's unread count — `verbs::channel` over the
    // run, which is the queue the CLI's own `runs` line counts.
    if !summary.project.is_empty() {
        row.insert("project".into(), json!(summary.project));
    }
    if let Some(name) = &summary.name {
        row.insert("project_name".into(), json!(name));
    }
    row.insert(
        "liveness".into(),
        json!(crate::liveness::driver(summary).as_str()),
    );
    row.insert("unread_surfaces".into(), json!(unread_surfaces(paths)));
    Value::Object(row)
}

/// One run as the sidebar shows it, and nothing it does not: the run's
/// displayed name, the project group it sits under, its kind, its state, its
/// node counts, when it last recorded activity and when it was launched.
///
/// The trimmed row a subscription pushes for every run that moves, read off the
/// same bounded summary [`run_row`] is — never a fold of the journal — so a
/// change anywhere on the host costs one small document and one small frame.
/// `name` is the run's id, which is what the sidebar names a run by; the group's
/// `name` is the plan name the run recorded, and its id where it recorded none.
/// `started_at` is omitted for a launch that recorded no time, and `kind` is
/// `null` for a run with no `kind` label. `session` is `{key, launcher}` for a
/// run whose launching session's history the server's oneharness history
/// directory holds, else `null`; `parent` is the run id the effective
/// `labels.parent` names, else the run the engine recorded as having launched
/// this one, else `null`, and `parent_node` the node of that run that launched
/// it, where the engine recorded one (schema 36). Under schema 33 `nodes.waiting` counts
/// the nodes waiting on a person and `group.own` says whether the run was
/// launched from its group's project itself.
#[must_use]
pub fn sidebar_row(run: &RunId, summary: &RunSummary, paths: &RunPaths) -> Value {
    let counts = summary_node_counts(summary, paths);
    let count = |word: &str| counts.get(word).copied().unwrap_or(0);
    let mut row = Map::new();
    row.insert("id".into(), json!(run));
    row.insert("name".into(), json!(run));
    row.insert(
        "group".into(),
        summary.group.as_ref().map_or(Value::Null, |group| {
            // The engine's own name for a group: the launch's recorded name,
            // else the project's native id — the part after its source.
            let native = group
                .split_once(':')
                .map_or(group.as_str(), |(_, native)| native);
            json!({
                "project": group,
                "name": summary.name.as_deref().filter(|name| !name.is_empty()).unwrap_or(native),
                // Schema 33: whether the run was launched from this project
                // itself, rather than grouped into it by an explicit group or a
                // copy origin — so a planning run never relabels its plan.
                "own": summary.project == *group,
            })
        }),
    );
    row.insert(
        "kind".into(),
        summary
            .labels
            .get("kind")
            .map_or(Value::Null, |kind| json!(kind)),
    );
    row.insert("state".into(), json!(summary_state_word(summary)));
    row.insert(
        "nodes".into(),
        json!({
            "total": counts.values().sum::<u64>(),
            "done": count("done"),
            "failed": count("failed"),
            "running": count("running"),
            // Schema 33: from the same projection, so a row's state word agrees
            // with the run page's.
            "waiting": count("waiting"),
        }),
    );
    let started = summary
        .started_at
        .as_deref()
        .filter(|at| OffsetDateTime::parse(at, &Rfc3339).is_ok());
    let updated = summary
        .last_write_at
        .and_then(|at| rfc3339_of(i128::from(at)))
        .or_else(|| started.map(str::to_owned))
        .unwrap_or_else(|| rfc3339_of(0).unwrap_or_default());
    row.insert("updated_at".into(), json!(updated));
    if let Some(started) = started {
        row.insert("started_at".into(), json!(started));
    }
    // Schema 32: the session that launched the run, where its history is
    // recorded, and the run it was launched for, as the launcher labelled it.
    row.insert("session".into(), launching::row_session(summary));
    // Schema 36: a label is the launcher's own word and wins; where it names no
    // run, the run the engine saw launch this one. The launching node is that
    // run's, so it is served only beside it.
    let launcher = summary.launched_by.as_ref().and_then(|by| {
        let run = RunId::try_from(by.run_id.as_str()).ok()?;
        let node = by
            .node_id
            .as_deref()
            .and_then(|node| NodeId::try_from(node).ok());
        Some((run, node))
    });
    let (launching_run, launching_node) = launcher.unzip();
    let labelled = summary
        .labels
        .get("parent")
        .and_then(|parent| RunId::try_from(parent.as_str()).ok());
    let parent = labelled.or_else(|| launching_run.clone());
    let parent_node = launching_node.flatten().filter(|_| parent == launching_run);
    row.insert("parent".into(), json!(parent));
    row.insert("parent_node".into(), json!(parent_node));
    Value::Object(row)
}

/// How many surfaces the run has raised that nobody has read, off its channel.
///
/// The SDK's own queue, read through `verbs::channel` and counted the way the
/// listing counts it — every surface still waiting whose reader has not gone
/// away — so a row and the CLI's `runs` line say one number. A channel that
/// cannot be read counts nothing rather than failing the row: a listing that
/// refused a run over its queue would be a run that went missing for a reason
/// the row cannot carry.
///
/// A run with no channel directory has raised nothing, and this read makes no
/// directory in its place — the rule the SDK's own listing row keeps. It is
/// stated here because `verbs::channel` is the whole `channel queue` verb, and
/// opening every queue it reports creates the directory: a listing that reached
/// it for every row would write into every run it listed, and a run being
/// removed from under the server would come back as an empty directory.
#[must_use]
pub fn unread_surfaces(paths: &RunPaths) -> usize {
    if !paths.channel_dir().is_dir() {
        return 0;
    }
    onepipeline::verbs::channel(paths).map_or(0, |queue| {
        queue
            .waiting
            .iter()
            .filter(|surface| !surface.abandoned)
            .count()
    })
}

/// How the run is being driven, as one lowercase word, from its summary.
fn summary_state_word(summary: &RunSummary) -> String {
    crate::liveness::word(summary)
        .to_lowercase()
        .replace(' ', "-")
}

/// Which part of its loop the run is in, from its summary.
///
/// The same ordering [`phase_word`] reads off a fold, over the same facts: the
/// summary counts the projection's own statuses and carries every other input by
/// name.
fn summary_phase_word(summary: &RunSummary) -> &'static str {
    if summary.stop_recorded {
        return "finished";
    }
    if summary.node_counts.is_empty() {
        return "starting";
    }
    if crate::liveness::graph_complete(summary) {
        return "settled";
    }
    if summary.decisions_pending > 0 || summary.awaiting_human_action {
        return "deciding";
    }
    if summary.surfaces_queued > summary.surfaces_read {
        return "surfacing";
    }
    if summary.node_counts.contains_key("running") {
        return "dispatching";
    }
    "waiting"
}

/// How completely the run's own clock is accounted for, from its summary.
fn summary_timing_quality(summary: &RunSummary) -> &'static str {
    if summary.event_count == 0 {
        "legacy"
    } else if summary.stop_recorded || crate::liveness::graph_complete(summary) {
        "complete"
    } else {
        "partial"
    }
}

/// Each status word to the number of nodes carrying it, from the summary.
///
/// **The run's own recorded result is the whole account for a run whose graph
/// nothing folded** — a run this host cannot read a journal for records its
/// nodes nowhere else — so an empty count falls back to it, exactly as
/// [`node_statuses`] does for a node the graph does not name. A run whose
/// graph the summary counted is counted from the summary alone: those counts are
/// the projection's own statuses, which is what the graph payload renders from,
/// so a row and the graph it opens cannot describe different graphs.
fn summary_node_counts(summary: &RunSummary, paths: &RunPaths) -> BTreeMap<String, u64> {
    if !summary.node_counts.is_empty() {
        return summary.node_counts.clone();
    }
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    for (_, recorded) in recorded_result_at(paths) {
        *counts.entry(recorded.status).or_insert(0) += 1;
    }
    counts
}

/// The run's own attribution to the session that launched it, from its summary.
fn summary_launch(run: &RunId, summary: &RunSummary) -> Value {
    let mut record = Map::new();
    record.insert("launch_id".into(), json!(run));
    record.insert("launcher".into(), json!(launcher_word(&summary.launcher)));
    if let Some(at) = &summary.started_at {
        record.insert("started_at".into(), json!(at));
    }
    if !summary.session.is_empty() {
        record.insert("session_key".into(), json!(session_key(&summary.session)));
    }
    Value::Object(record)
}

/// Every node's status in the engine's own word, beside the outcome the run
/// recorded for it.
///
/// The same derivation the graph payload renders from, so a list row and the
/// graph it opens cannot describe different graphs — and the same word
/// `onepipeline status` and `results` print, because those are the engine's
/// `statuses()` too. Two views showing a node two different words is the failure
/// this exists to rule out, and the engine's reading is the authoritative one:
/// it is what decides what the run does next.
///
/// What the run *recorded* for a node is not lost. The outcome is the
/// settlement's own word where the fold kept one, and the recorded result's
/// where that holds one; a node whose recorded status differs from the engine's
/// (`not-completed`, `improvised`, a `blocked` the graph has since read as
/// `skipped`) carries that recorded word as its outcome when nothing else does.
/// `result.json` stays the whole account for a node the graph does not carry —
/// a run whose plan this host cannot read.
///
/// It is the same reading [`node_result`] keeps, so a node's status and its
/// result can never come from two different accounts of it.
///
/// The words are unmapped on purpose: a count reports what the engine said,
/// where a status a client switches on cannot.
fn node_statuses(view: &Run<'_>) -> BTreeMap<String, Recorded> {
    let document: BTreeMap<String, Recorded> = recorded_result(view).into_iter().collect();
    let mut statuses: BTreeMap<String, Recorded> = view
        .whole
        .state
        .statuses()
        .into_iter()
        .map(|(node, derived)| {
            let status = derived.as_str().to_owned();
            // What the run itself recorded for the node: the journal's settlement
            // first, then the document a driver wrote as it closed out.
            let recorded = view
                .whole
                .state
                .recorded
                .get(&node)
                .map(|settled| settled.status().as_str().to_owned())
                .or_else(|| document.get(&node).map(|entry| entry.status.clone()));
            let outcome = view
                .whole
                .state
                .outcomes
                .get(&node)
                .cloned()
                .or_else(|| document.get(&node).and_then(|entry| entry.outcome.clone()))
                .or_else(|| recorded.filter(|word| *word != status));
            (node, Recorded { status, outcome })
        })
        .collect();
    // A node the document names and the graph does not: a run whose plan this
    // host cannot read at all still counts what its result recorded.
    for (node, recorded) in document {
        statuses.entry(node).or_insert(recorded);
    }
    statuses
}

/// Every node the run's own recorded result has an entry for, in its words.
fn recorded_result(view: &Run<'_>) -> Vec<(String, Recorded)> {
    recorded_result_at(view.paths)
}

/// The same, located by the run's paths alone.
///
/// A row read from the bounded summary has no view to ask, and this document is
/// the one account a run whose journal nothing folded has of its nodes — so the
/// read is separated from the fold rather than duplicated beside it.
fn recorded_result_at(paths: &RunPaths) -> Vec<(String, Recorded)> {
    read_json(&paths.result())
        .and_then(|result| result["nodes"].as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|node| {
            Some((
                node["id"].as_str()?.to_owned(),
                Recorded {
                    status: node["status"].as_str()?.to_owned(),
                    outcome: node["outcome"].as_str().map(str::to_owned),
                },
            ))
        })
        .collect()
}

/// What one node's last account of itself said: its status word, and the outcome
/// word beside it when it recorded one.
///
/// Both are the run's own words, unmapped. The recorded result can hold any word
/// at all in either field, and `node_counts` reports exactly what it held; the
/// mapping onto the vocabulary a client switches on happens where a client is
/// being served, in [`status_word`] and [`failure_class`].
#[derive(Debug, Clone)]
// llmlint: ignore-block[invalid_states_unrepresentable] a narrower type here would refuse a word the run really did write, which is the one thing this must not do: it carries the account rather than deciding what it means.
struct Recorded {
    status: String,
    outcome: Option<String>,
}
// llmlint: ignore-end[invalid_states_unrepresentable]

/// The run's own attribution to the session that launched it.
fn launch(view: &Run<'_>) -> Value {
    let mut record = Map::new();
    record.insert("launch_id".into(), json!(view.paths.run));
    record.insert(
        "launcher".into(),
        json!(launcher_word(&view.whole.launch.launcher)),
    );
    if let Some(at) = view.whole.launch.launched_at() {
        record.insert("started_at".into(), json!(at));
    }
    if !view.whole.launch.session.is_empty() {
        record.insert(
            "session_key".into(),
            json!(session_key(&view.whole.launch.session)),
        );
    }
    Value::Object(record)
}

/// How the run is being driven, as one lowercase word.
fn state_word(view: &Run<'_>) -> String {
    liveness_word(view.whole).to_lowercase().replace(' ', "-")
}

/// Which part of its loop the run is in, derived from what it recorded.
///
/// The engine's loop is continuous, so these name what it is *doing* rather than
/// where in a batch it is. They are ordered by what a reader has to act on
/// soonest, and the first that holds wins: a stopped run is over whatever else it
/// records, a graph whose every node is done has nothing left to do, a decision
/// holds a subtree back until somebody answers it, an unread surface is a
/// question in a queue, and a run with work in flight is dispatching. `waiting`
/// is the honest last word — the loop is converging and nothing is dispatched
/// right now, which under rounds was a run between them and is now a run whose
/// frontier is empty. `starting` is the run that has no graph to converge on
/// yet, which is what a launch that has recorded nothing since really is.
fn phase_word(view: &Run<'_>) -> &'static str {
    if view.whole.state.stop_recorded() {
        return "finished";
    }
    let statuses = view.whole.state.statuses();
    // A run with no graph yet has not begun converging on anything: a launch that
    // has recorded nothing since, or one whose plan this host cannot read.
    if statuses.is_empty() {
        return "starting";
    }
    if statuses.values().all(|status| status.as_str() == "done") {
        return "settled";
    }
    if !view.whole.state.decisions_pending.is_empty() || view.whole.state.awaiting_human_action() {
        return "deciding";
    }
    if view.whole.state.surfaces_queued > view.whole.state.surfaces_read {
        return "surfacing";
    }
    if statuses.values().any(|status| status.as_str() == "running") {
        return "dispatching";
    }
    "waiting"
}

/// The kind of the run's most recent event, or `null` for a run that has
/// recorded none — which is how a just-launched run reads on disk.
fn last_event(view: &Run<'_>) -> Value {
    view.events
        .last()
        .map_or(Value::Null, |event| json!(event.kind.0))
}

/// How completely the run's own clock is accounted for.
///
/// A run still being driven is `partial` and one that has stopped driving is
/// `complete`, which is the same distinction the round-open flag used to draw:
/// what a run has not finished doing it has not finished measuring.
fn timing_quality(view: &Run<'_>) -> &'static str {
    if view.events.is_empty() {
        "legacy"
    } else if view.whole.state.stop_recorded() || graph_complete(view) {
        "complete"
    } else {
        "partial"
    }
}

/// Whether every node the run recorded has settled `done`.
fn graph_complete(view: &Run<'_>) -> bool {
    let statuses = view.whole.state.statuses();
    !statuses.is_empty() && statuses.values().all(|status| status.as_str() == "done")
}

/// What one node's own records *measured*, as against what the run's clock shows.
///
/// The wall clock is the sibling's to attribute — [`crate::telemetry`] reads the
/// document it aggregates — and this is what no fold of that clock can produce.
/// Every field is `None` until a record fills it, and `None` is not zero: a lane
/// nothing measured is a different fact from one measured at zero, and only the
/// second is a measurement.
#[derive(Debug, Default, Clone, Copy)]
struct Measured {
    /// Time inside a tool call. `turn-activity` reports *what* a turn did and
    /// carries no interval, so nothing measures this yet.
    tool_ms: Option<u64>,
    /// How many relayed records the lint party produced, so a party that
    /// recorded work with no timing on it is still visible as having run.
    lint_records: u64,
}

/// Seconds a record wrote as a float, as whole milliseconds.
fn seconds_as_ms(value: Option<&Value>) -> Option<u64> {
    let seconds = value?.as_f64()?;
    if seconds.is_finite() && seconds >= 0.0 {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        // Bounded above by any run's own clock, and non-negative by the guard.
        Some((seconds * 1_000.0) as u64)
    } else {
        None
    }
}

/// Everything the given records measured about their own turns, walked once.
fn measured<'a>(events: impl IntoIterator<Item = &'a Envelope>) -> Measured {
    let mut totals = Measured::default();
    for event in events {
        if event.source != Source::Agentgraph || event.kind.0 == graph::TURN_ACTIVITY {
            continue;
        }
        if transport_role(event) == Party::Llmlint {
            totals.lint_records += 1;
        }
    }
    totals
}

/// The run's timing, in the eight-way breakdown the wire carries.
///
/// The eight are the sibling's own: `onepipeline` attributes a run's wall clock
/// into exactly these buckets, keeps the invariant that the measured ones sum to
/// the whole, and serves a bucket nothing measures as absent. This reads that
/// document rather than folding the clock again, so the two readings of where a
/// run's time went cannot come apart.
///
/// The rest of the lanes the wire carries are ones no producer in this stack
/// measures — the per-party model clocks [`model_lanes`] names, the time inside
/// a tool call, the run's idle orchestration — and every one of them is served
/// `null`, here and in the fractions, rather than as a zero. A zero is a
/// measurement, and reading one for an absence is how a run comes to look
/// cheaper than it was.
fn timing(document: Option<&RunTelemetry>, measured: &Measured) -> Value {
    let wall = document.map(|document| document.wall_ms);
    let bucket = |name| document.and_then(|document| document.bucket(name));
    let seconds = |ms: Option<u64>| ms.map(|ms| ms / 1_000);
    let fraction = |part: Option<u64>| match (part, wall) {
        (Some(part), Some(wall)) => Some(if wall == 0 {
            0.0
        } else {
            #[allow(clippy::cast_precision_loss)]
            // A millisecond count; f64 is exact well past any run's.
            let ratio = part as f64 / wall as f64;
            ratio
        }),
        _ => None,
    };
    let mut timing = Map::new();
    for (lane, name) in [
        ("agent_seconds", BucketName::Agent),
        ("judge_seconds", BucketName::Judge),
        ("llmlint_seconds", BucketName::Llmlint),
        ("gate_seconds", BucketName::Gate),
        ("publication_wait_seconds", BucketName::PublicationWait),
        ("lock_wait_seconds", BucketName::LockWait),
        ("setup_seconds", BucketName::Setup),
        ("scheduling_seconds", BucketName::Scheduling),
    ] {
        timing.insert(lane.into(), json!(seconds(bucket(name))));
    }
    timing.insert("wall_seconds".into(), json!(seconds(wall)));
    timing.extend(model_lanes("_ms", &Value::Null));
    timing.insert("tool_ms".into(), json!(measured.tool_ms));
    // The wire keeps a lane for the run waiting on a planner or a person, and the
    // sibling's vocabulary folds both into `scheduling`. Nothing measures the two
    // apart, so this is absent rather than a share of a bucket that is not it.
    timing.insert("idle_orchestration_ms".into(), Value::Null);
    // What the wall clock has no measured home for. Computed from the document's
    // own invariant — its measured buckets sum exactly to the whole — so an
    // unmeasured bucket grows this rather than reading as a measured nothing.
    timing.insert(
        "unattributed_ms".into(),
        json!(document.map(|document| document.wall_ms.saturating_sub(document.measured_ms()))),
    );
    timing.insert("wall_ms".into(), json!(wall));

    let mut fractions = Map::new();
    fractions.extend(model_lanes("", &Value::Null));
    fractions.insert("tool".into(), json!(fraction(measured.tool_ms)));
    fractions.insert("idle_orchestration".into(), Value::Null);
    for (lane, name) in [
        ("lock_wait", BucketName::LockWait),
        ("setup", BucketName::Setup),
        ("scheduling", BucketName::Scheduling),
    ] {
        fractions.insert(lane.into(), json!(fraction(bucket(name))));
    }
    timing.insert("fractions".into(), Value::Object(fractions));
    Value::Object(timing)
}

/// The wire's three per-party model-time lanes, each served as unmeasured.
///
/// Nothing in this stack measures how long a party spent inside a model, and
/// `src/AGENTS.md` lists that gap with the upstream change that would fill it —
/// including why a turn's own elapsed time may not be folded into these.
///
/// One function because the same three lanes are named four times — the timings,
/// their fractions, the presence flags beside them, and the node-level rollup —
/// and four copies of that naming are four chances for two of them to disagree.
/// `suffix` is what the wire appends to the lane: `_ms` for a measurement,
/// nothing for a fraction of the clock.
fn model_lanes(suffix: &str, unmeasured: &Value) -> Vec<(String, Value)> {
    ["agent", "judge", "llmlint"]
        .into_iter()
        .map(|party| (format!("{party}_model{suffix}"), unmeasured.clone()))
        .collect()
}

/// What each party spent, as the sibling's document reports it.
///
/// Present whether or not anything was recorded, because the shape is required
/// and a missing party would read as "no cost" rather than "unknown" — and every
/// field of a party nothing reported for stays `null` for the same reason. The
/// split is the SDK's: it reads each side's own onejudge report, which is a
/// document this server has no business opening.
fn usage(document: Option<&RunTelemetry>) -> Value {
    let party = |party: Spender| {
        let spent = document
            .map(|document| document.usage_of(party))
            .unwrap_or_default();
        json!({
            "input_tokens": spent.input,
            "output_tokens": spent.output,
            "cache_read_tokens": spent.cache_read,
            "cache_write_tokens": spent.cache_write,
            "cost_usd": spent.cost_usd,
        })
    };
    json!({
        "agent": party(Spender::Agent),
        "judge": party(Spender::Judge),
        "llmlint": party(Spender::Llmlint),
        "total": party(Spender::Total),
    })
}

/// Which measured timings the records actually carried.
///
/// Kept beside the timings themselves, which are now absent when unmeasured: a
/// conforming client reads either, and a producer that measures a real zero says
/// so here rather than being indistinguishable from one that measured nothing.
fn timing_presence(measured: &Measured) -> Value {
    let mut presence: Map<String, Value> = model_lanes("_ms", &json!(false)).into_iter().collect();
    presence.insert("tool_ms".into(), json!(measured.tool_ms.is_some()));
    Value::Object(presence)
}

/// The sessions the merged event store shows doing one node's work.
///
/// A relayed agent-graph envelope carries the session it came from in its
/// labels; that is the whole of what the journal links, so a session appears
/// here exactly when one is recorded and never inferred from anything else.
fn sessions_of(view: &Run<'_>, node: &str, declared: &DeclaredMembers) -> Vec<Value> {
    let mut seen: BTreeMap<String, Vec<&Envelope>> = BTreeMap::new();
    for event in view.events {
        if event.source != Source::Agentgraph || event.labels.node.as_deref() != Some(node) {
            continue;
        }
        let Some(session) = event
            .labels
            .extra
            .get("session")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
        else {
            continue;
        };
        seen.entry(session.to_owned()).or_default().push(event);
    }
    seen.into_iter()
        .map(|(session, events)| {
            let first = events.first().copied();
            let mut link = Map::new();
            link.insert("session_id".into(), json!(session));
            // The party that ran this session, from the session's own records:
            // an agent chain that lost its provider and a judge chain that lost
            // its own are the same failure until this says which one it was.
            link.insert(
                "role".into(),
                json!(relayed_transport_role(events.iter().copied()).as_str()),
            );
            if let Some(role) = first.and_then(|event| declared.role_of(event)) {
                link.insert("agent_role".into(), json!(role));
            }
            if let Some(event) = first {
                link.insert("started_at".into(), json!(event.ts));
            }
            Value::Object(link)
        })
        .collect()
}

/// The statuses that mean this node's own work ran, or was cut short, without
/// finishing — the ones a reader is owed a reason for.
fn is_lost(status: &str) -> bool {
    matches!(status, "failed" | "not-completed" | "cancelled")
}

/// How a lost outcome failed, from the closed vocabulary a client switches on.
///
/// Derived from the outcome word the run recorded, because that is the only
/// classification a onepipeline journal carries: the categories a run can name
/// are what the wire's own `failureClassSchema` calls `gate`, `checks`,
/// `publication` and `timeout`. Anything else that ran and stopped is the
/// dispatch's own failure, and anything that never ran is `unknown` rather than
/// a category this crate picked for it.
///
/// This is one of the computations AGENTS.md proposes moving into the SDK: the
/// agent reading the CLI sees the outcome word and not the class.
fn failure_class(view: &Run<'_>, node: &str, recorded: &Recorded) -> Option<&'static str> {
    if !is_lost(status_word(&recorded.status)) {
        return None;
    }
    Some(match recorded.outcome.as_deref() {
        Some("gate-failed") => "gate",
        Some("checks-failed") => "checks",
        Some("publication-failed") => "publication",
        Some("timed-out") => "timeout",
        _ if view.whole.state.dispatched_at.contains_key(node) => "agent",
        _ => "unknown",
    })
}

/// Whether a relayed envelope is a turn of its session, rather than something
/// recorded from inside one.
///
/// `oneagentgraph` publishes a tool summary *during* a turn — that is the whole
/// point of `turn-activity`, which is streamed live rather than held back until
/// the turn is done — so counting one as a turn would report a turn that had not
/// happened. It is carried on the turn it belongs to instead; see
/// [`conversation_document`].
///
/// A `turn-interrupted` is published from inside a turn for exactly the same
/// reason and is excluded on exactly the same terms: it is the moment a planner
/// redirected the turn that was running, not a turn of its own, and counting one
/// would put a phantom turn in the transcript of every node anybody corrected.
/// It reaches a reader as the node's own timeline record instead, carrying the
/// redirection — see [`redirection`].
///
/// And a member's own lifecycle — its settlement, its death — is not a turn
/// either, which is a fact about the wire rather than a judgement: `oneagentgraph`
/// stamps a `session` label on the `turn-*` kinds and on no other, so a record
/// that is not one of those can never *be* a transcript turn. Admitting one here
/// counted a turn no transcript could show, and the count beside a node then
/// disagreed with the transcript a reader opens from it by one per settled
/// member. A settlement still reaches a reader — as the node's own evidence, and
/// as the report the transcript beside it is assembled from.
fn is_turn_record(event: &Envelope) -> bool {
    event.source == Source::Agentgraph
        && (event.kind.0 == graph::TURN_STARTED || event.kind.0 == graph::TURN_COMPLETED)
}

/// How many turns a node — or the whole run — has had.
///
/// Counted off the same [`Transcripts`] fold [`conversations`] serves and
/// [`turn_ids`] numbers, so the count beside a node and the transcript a reader
/// opens from it cannot disagree. A turn the producer both opened and closed is
/// two records and one turn, and counting the records instead doubled the number
/// beside every node whose member had finished a turn — and a turn only the
/// settled member's report holds is a row of that transcript too, so it is
/// counted here rather than leaving a node reading `1 turn` above fifty of them.
///
/// Grouped **per session**, because a turn is numbered within its own session and
/// a member's close must never reach across to another member's open. The
/// supervisor's own invocations are not counted, for the reason they are not
/// served: they are the other half of the agent's turns rather than turns beside
/// them, and counting them read a four-turn dispatch as an eight-turn one.
///
/// A judge conversation adds nothing: it is a conversation of its own, and
/// folding its report-bounded turns in would put the count one dispatch ahead of
/// every transcript a reader opens from the node.
fn turns_of(transcripts: &Transcripts<'_>, node: Option<&str>) -> usize {
    transcripts
        .sessions
        .iter()
        .filter(|session| {
            node.is_none_or(|node| session.node.as_ref().is_some_and(|at| at.as_str() == node))
        })
        .map(|session| session.rows.len())
        .sum()
}

/// The session one relayed record names, or `None` for a record that names none
/// this API could serve a transcript for.
///
/// The producer stamps this label on its `turn-*` kinds and on no other, so it is
/// exactly the set a turn can be read from — and the partition every reading of a
/// turn is grouped by, because two members number their turns independently.
///
/// **Validated here, once, rather than at each reading.** The label is another
/// process's bytes and it is what a client addresses a transcript by, so a value
/// the conversation route would refuse must not reach a listing, a turn id or a
/// count either: a `turns` beside a node that folded in a session nobody can open
/// is exactly the disagreement [`turns_of`] exists to prevent.
fn session_label(event: &Envelope) -> Option<&str> {
    let session = event.labels.extra.get("session").and_then(Value::as_str)?;
    ConversationId::try_from(session).ok()?;
    Some(session)
}

/// The events one node recorded, whichever library produced them.
fn events_of<'a>(view: &Run<'a>, node: &str) -> Vec<&'a Envelope> {
    view.events
        .iter()
        .filter(|event| event.labels.node.as_deref() == Some(node))
        .collect()
}

/// One node's telemetry row.
fn node_telemetry(
    view: &Run<'_>,
    node: &str,
    recorded: &Recorded,
    transcripts: &Transcripts<'_>,
) -> Value {
    let measurements = measured(events_of(view, node));
    let mut row = Map::new();
    row.insert("node".into(), json!(node));
    row.insert("status".into(), json!(status_word(&recorded.status)));
    if let Some(outcome) = &recorded.outcome {
        row.insert("outcome".into(), json!(outcome));
    }
    if let Some(branch) = view.whole.state.branches.get(node) {
        row.insert("branch".into(), json!(branch));
    }
    if let Some(class) = failure_class(view, node, recorded) {
        // The classification alone: onepipeline records no classified *detail*, so
        // serving one would be this crate writing the sentence. A client falls
        // through to the prose the settlement itself recorded instead.
        row.insert("failure".into(), json!({ "class": class }));
    }
    // No per-node usage: the sibling folds what a run spent, not what each of
    // its nodes did, and splitting it here would be this crate answering a
    // question with a second reading of the records the SDK already read.
    row.insert(
        "sessions".into(),
        json!(sessions_of(view, node, transcripts.declared)),
    );
    row.insert("turns".into(), json!(turns_of(transcripts, Some(node))));
    // What the lint transport recorded here, which is a party of the pair rather
    // than a producer of its own: a member the graph ran under that transport
    // relays its records like any other.
    row.insert("lint".into(), json!(measurements.lint_records));
    row.insert("timing_quality".into(), json!(timing_quality(view)));
    row.insert("linkage_quality".into(), json!("labelled"));
    row.insert("timing_presence".into(), timing_presence(&measurements));
    Value::Object(row)
}

/// The run's own telemetry document, as `GET /api/v2/runs/{run}` serves it.
fn run_telemetry(
    view: &Run<'_>,
    telemetry: Option<&RunTelemetry>,
    transcripts: &Transcripts<'_>,
) -> Value {
    let statuses = node_statuses(view);
    let nodes: Vec<Value> = statuses
        .iter()
        .map(|(node, recorded)| node_telemetry(view, node, recorded, transcripts))
        .collect();
    let measurements = measured(view.events);
    // What the run measured at a node, rather than across its whole clock: the
    // same records, filtered to the ones a node's own work produced.
    let at_nodes = measured(
        view.events
            .iter()
            .filter(|event| event.labels.node.is_some()),
    );
    let mut run = Map::new();
    run.insert("run_id".into(), json!(view.paths.run));
    run.insert("state".into(), json!(state_word(view)));
    run.insert("phase".into(), json!(phase_word(view)));
    run.insert("last_event".into(), last_event(view));
    if let Some(at) = view.whole.state.last_write_at {
        run.insert("last_progress_at".into(), json!(at / 1_000));
    }
    run.insert("timing".into(), timing(telemetry, &measurements));
    run.insert("nodes".into(), Value::Array(nodes));
    run.insert("usage".into(), usage(telemetry));
    run.insert("timing_quality".into(), json!(timing_quality(view)));
    run.insert("linkage_quality".into(), json!("labelled"));
    run.insert("timing_presence".into(), timing_presence(&measurements));
    run.insert("sources".into(), json!(["events.jsonl", "launch.json"]));
    // The same discipline one level down: a party that reported no turn at a
    // node has no time there, which is not zero of it.
    let mut work: Map<String, Value> = model_lanes("_ms", &Value::Null).into_iter().collect();
    work.insert("tool_ms".into(), json!(at_nodes.tool_ms));
    work.insert(
        "wall_ms".into(),
        json!(telemetry.map(|document| document.wall_ms)),
    );
    run.insert("node_work_ms".into(), Value::Object(work));
    run.insert("turns".into(), json!(turns_of(transcripts, None)));
    run.insert("lint".into(), json!(measurements.lint_records));
    Value::Object(run)
}

/// One plan node, projected onto the wire's plan-task shape.
///
/// Only the fields the wire's own schema names are carried across, and each is
/// carried as recorded. The SDK's node shape is wider than the wire's — a
/// `resume` there records a branch and the steps a continuation may skip, where
/// the wire's records a base branch and a change request too — so a field whose
/// recorded shape is not the wire's is left out rather than reshaped into a
/// claim the record does not make.
fn plan_task(node: &Node) -> Value {
    let mut task = Map::new();
    task.insert("id".into(), json!(node.id));
    task.insert("kind".into(), json!(kind_word(node)));
    // A command node's argv and deadline, as the plan states them: what it runs
    // is the whole of what such a node is, and it carries no prose of its own.
    if let Some(command) = node.command.as_ref().filter(|argv| !argv.is_empty()) {
        task.insert("command".into(), json!(command));
    }
    if let Some(timeout) = node.timeout_seconds {
        task.insert("timeout_seconds".into(), json!(timeout));
    }
    if let Some(persona) = &node.persona {
        task.insert("persona".into(), json!(persona));
    }
    let prose = node.rendered_task();
    if !prose.is_empty() {
        task.insert("task".into(), json!(prose));
    }
    if !node.deps.is_empty() {
        task.insert("deps".into(), json!(node.deps));
    }
    // Deliberately absent: `done_when`. Plan schema 2 retired it — the per-node
    // bar is the task's own `## Acceptance criteria`, which the judge reads as
    // the first message of the transcript it is given, and a plan still carrying
    // the field is refused by name where it is read. There is no such field on a
    // node to serve, and a client rendering one would be showing a bar nothing
    // judges against.
    if let Some(max_turns) = node.max_turns.filter(|turns| *turns > 0) {
        task.insert("max_turns".into(), json!(max_turns));
    }
    // The node's own ordered graph overrides, as the fold holds them after every
    // accepted `set-node-sets`: a step has none, so none is served on one.
    if !node.sets.is_empty() {
        task.insert("sets".into(), json!(node.sets));
    }
    // The repository skills the node's workers must use, one object per name in
    // the order the plan states them; [`skill_links`] adds what each dispatch
    // recorded of them. A node naming none carries no key.
    if !node.skills.is_empty() {
        let skills: Vec<Value> = node
            .skills
            .iter()
            .map(|name| json!({ "name": name }))
            .collect();
        task.insert("skills".into(), Value::Array(skills));
    }
    if node.expects_no_diff {
        task.insert("expects_no_diff".into(), json!(true));
    }
    if let Some(repo) = &node.repo {
        task.insert("repo".into(), json!(repo));
    }
    if let Some(branch) = &node.branch {
        task.insert("branch".into(), json!(branch));
    }
    if let Some(base) = &node.base_branch {
        task.insert("base_branch".into(), json!(base));
    }
    if let Some(title) = &node.title {
        task.insert("title".into(), json!(title));
    }
    if let Some(checkout) = &node.execution_checkout {
        task.insert("execution_checkout".into(), json!(checkout));
    }
    if let Some(steps) = &node.steps {
        let rendered: Vec<Value> = steps
            .iter()
            .map(|step| {
                let mut out = Map::new();
                out.insert("id".into(), json!(step.id));
                out.insert(
                    "kind".into(),
                    json!(if matches!(
                        serde_json::to_value(step.kind)
                            .ok()
                            .as_ref()
                            .and_then(Value::as_str),
                        Some("human")
                    ) {
                        "human"
                    } else {
                        "agent"
                    }),
                );
                if let Some(persona) = &step.persona {
                    out.insert("persona".into(), json!(persona));
                }
                // The planner's note is about the work, so it is rendered into
                // an agent step and never into a human one: an action a person
                // takes is served as written.
                let prose = if kind_word_of_step(step) == "human" {
                    step.task.clone().unwrap_or_default()
                } else {
                    step.rendered_task(node.context.as_deref())
                };
                // The wire requires prose on every step; a step recorded without
                // any is named by its id rather than served as a blank panel.
                out.insert(
                    "task".into(),
                    json!(if prose.is_empty() {
                        step.id.clone()
                    } else {
                        prose
                    }),
                );
                if !step.deps.is_empty() {
                    out.insert("deps".into(), json!(step.deps));
                }
                Value::Object(out)
            })
            .collect();
        if !rendered.is_empty() {
            task.insert("steps".into(), Value::Array(rendered));
        }
    }
    // A node with neither prose nor steps is one the wire has no shape for; it
    // is named by its id so the graph still draws it.
    if !task.contains_key("task") && !task.contains_key("steps") {
        task.insert("task".into(), json!(node.id.clone()));
    }
    Value::Object(task)
}

/// The node's kind in the wire's vocabulary: `human`, `command` or `agent`.
///
/// Matched on the engine's own enum rather than on its serialized spelling, so a
/// kind a later engine adds stops this compiling here instead of being served as
/// an agent — which is how a `kind: command` node was once drawn as one.
fn kind_word(node: &Node) -> &'static str {
    match node.kind {
        NodeKind::Human => "human",
        NodeKind::Command => "command",
        NodeKind::Agent => "agent",
    }
}

/// The graph the run is converging toward, with every committed live edit
/// applied.
///
/// One plan rather than one per round: the desired graph *is* the run's plan as
/// it now stands, and the SDK's fold applies every accepted edit to it. The file
/// on disk is the fallback for a run whose journal this host cannot fold — it is
/// the plan the run was launched with, so it carries no edit committed since.
///
/// The file is deserialized here rather than through a loader of the SDK's:
/// `onepipeline` now reads its plans out of the onetaskgraph store, which it
/// links in process and which reaches this crate only transitively through it,
/// and it no longer publishes one, but `RunPaths::plan()` still names the JSON document `start`
/// writes and `Plan` is still the published shape of it — so the deserialization
/// is this crate's while the *schema* stays the SDK's, which is the same terms
/// every other record here is read on.
fn plan_of(view: &Run<'_>) -> Option<Plan> {
    if let Some(source) = view.whole.state.plan.as_ref() {
        return Some(view.whole.state.graph.to_plan(source));
    }
    let text = std::fs::read_to_string(view.paths.plan()).ok()?;
    serde_json::from_str(&text).ok()
}

/// Whether one member is in a turn a planner's note could be delivered into.
///
/// The three records that end a member's turn and the three that can only have
/// been published from inside one, and nothing else: a heartbeat says the member
/// is alive rather than talking, and a fallback says which identity refused it.
/// Every name is one `oneagentgraph::event::EventKind` declares, so
/// `tests/contract.rs` gates each against that library's own vocabulary.
#[derive(Debug, Clone)]
enum TurnState {
    /// A turn is running and the run has an address for it.
    InFlight,
    /// There is nothing to redirect, and this is why — in the words of whoever
    /// said so, which for onejudge's own answer and for a refused delivery is
    /// the producing library's.
    Ended(String),
}

/// What the node's own relayed records say about redirecting its running turn.
///
/// This is the read-side answer to the question `onepipeline`'s reconciler
/// answers by pulling the lever: it keeps a `TurnAddress` per in-flight dispatch,
/// read off the sibling's relayed envelopes with the latest winning, and a
/// manager's note goes into a running turn only when there is one. A read surface
/// must not pull that lever — serving a run would then interrupt it — so what it
/// has instead is the same stream the engine reads the address from, plus the
/// record of every interrupt anybody has already pulled.
///
/// A recorded `turn-interrupted` is the strongest evidence there is, because it
/// is the lever's own account of itself: `oneagentgraph` publishes one for
/// **every** attempt, delivered or not, carrying its own reason — "the member's
/// run has no out-of-band turn control", "the member is between turns". Where
/// nobody has pulled it, the turn records say only whether a turn is running,
/// which is the whole of what this fold claims.
///
/// **It does not claim to know the harness's answer, and must not.** No published
/// component exposes an authoritative current-turn control state outside the
/// process running the turn — onejudge reports `control` only on the finished
/// run, its live provider accessor is in-process, `oneagentgraph`'s spawn-time
/// record is provisional for every member whatever its harness, and the control
/// protocol's only verb is `interrupt`, which costs the turn. `src/AGENTS.md`
/// walks each closed route and names the upstream change that opens one.
fn member_turn_states<'a>(view: &Run<'a>, node: &str) -> Vec<(&'a str, TurnState)> {
    let mut order: Vec<&str> = Vec::new();
    let mut states: BTreeMap<&str, TurnState> = BTreeMap::new();
    let relayed = view.events.iter().filter(|event| {
        event.source == Source::Agentgraph && event.labels.node.as_deref() == Some(node)
    });
    for event in relayed {
        // The address the engine keeps is the sibling's own run id and member, and
        // a record naming neither addresses nothing.
        let Some(member) = member_label(event)
            .or_else(|| event.payload.get(graph::MEMBER).and_then(Value::as_str))
            .filter(|member| !member.trim().is_empty())
        else {
            continue;
        };
        if event
            .labels
            .run_id
            .as_deref()
            .is_none_or(|run| run.trim().is_empty())
        {
            continue;
        }
        let state = match event.kind.0.as_str() {
            graph::TURN_STARTED | graph::TURN_ACTIVITY => TurnState::InFlight,
            graph::TURN_COMPLETED => TurnState::Ended(
                "its last turn completed, so the member is between turns".to_owned(),
            ),
            graph::MEMBER_DIED => TurnState::Ended("the member is no longer running".to_owned()),
            graph::MEMBER_SETTLED => TurnState::Ended("the member is no longer running".to_owned()),
            // A record that does not say whether it was delivered says nothing
            // about the turn either. Reading it as a refusal would report a node
            // as un-correctable on the strength of a record this build could not
            // read, and `delivered` is required on the sibling's own type.
            graph::TURN_INTERRUPTED => match delivered(event) {
                // A turn that has just taken a redirection is a controllable
                // turn, and is still running: that is what delivery means.
                Some(true) => TurnState::InFlight,
                Some(false) => TurnState::Ended(
                    // A reason the sibling wrote nothing into is no reason: the
                    // served `reason` is a sentence a planner reads, so an empty
                    // one is replaced by this crate's own account of the record.
                    non_empty(event.payload.get(graph::REASON).and_then(Value::as_str))
                        .unwrap_or("the last redirection this run offered it was not delivered")
                        .to_owned(),
                ),
                None => continue,
            },
            // Every other kind the sibling relays says something about the member
            // that is not about its turn, and must not be read as either answer.
            _ => continue,
        };
        if states.insert(member, state).is_none() {
            order.push(member);
        } else {
            order.retain(|seen| *seen != member);
            order.push(member);
        }
    }
    order
        .into_iter()
        .filter_map(|member| states.get(member).map(|state| (member, state.clone())))
        .collect()
}

/// One in-flight node's answer to "does this run have a turn it can address?".
///
/// Served for every node the run records as `running` and for no other:
/// `addressable` is never absent for a node in flight, and never present for a
/// node with no turn to have one. `reason` is carried exactly when `addressable`
/// is false, which is the discipline `turn-interrupted` itself keeps for its own.
///
/// The latest record wins, over the node's whole history rather than within a
/// round: a node that ran, was re-dispatched, and is running again is one node
/// with one current turn, and the records of the attempt that ended are exactly
/// the ones a later `turn-started` supersedes.
///
/// **`addressable`, not `interruptible`.** It says this run has a turn it can
/// address for the node — the engine's own precondition for delivering a note —
/// and that is the whole of what any of this can prove. Whether the harness will
/// take the redirection is onejudge's `control`, which no published component
/// exposes for a turn in flight; naming the field for the answer we cannot get
/// would be the overclaim a planner acts on.
fn node_control(view: &Run<'_>, node: &str) -> Value {
    let states = member_turn_states(view, node);
    // The latest member to have spoken wins, exactly as the engine's address does:
    // that is the turn a note aimed at this node now would be correcting.
    if let Some((member, _)) = states
        .iter()
        .rev()
        .find(|(_, state)| matches!(state, TurnState::InFlight))
    {
        return json!({ "addressable": true, "member": member });
    }
    match states.last() {
        Some((member, TurnState::Ended(reason))) => {
            json!({ "addressable": false, "member": member, "reason": reason })
        }
        // The engine's own words for a node it has no address for: a dispatch
        // that has reported no member yet, or no dispatch at all.
        _ => json!({
            "addressable": false,
            "reason": "nothing of its dispatch has reported a member yet",
        }),
    }
}

/// The run's continuous graph state, as the detail payload carries it.
///
/// One object rather than an array of rounds. Execution is continuous: a node
/// dispatches the moment its dependencies settle, nothing batches them, and
/// there is exactly one desired graph and one recorded result. The fold is the
/// account of it — nothing overwrites the fold now that no next round starts —
/// and the recorded result is the fallback for a run whose journal folded to
/// nothing.
fn graph_state(view: &Run<'_>) -> Option<Value> {
    let plan = plan_of(view)?;
    let task_ids: BTreeSet<&str> = plan.tasks.iter().map(|node| node.id.as_str()).collect();
    let result = read_json(&view.paths.result());

    // The same derivation the list row renders from — the fold per node, with the
    // recorded result filling the gaps — so a row and the graph it opens cannot
    // describe different graphs.
    let statuses: BTreeMap<String, String> = node_statuses(view)
        .into_iter()
        .map(|(node, recorded)| (node, status_word(&recorded.status).to_owned()))
        .collect();
    // Exactly one entry per plan task, so a client never invents a status for a
    // node or renders one for a node the graph does not carry.
    let node_status: Map<String, Value> = plan
        .tasks
        .iter()
        .map(|node| {
            let status = statuses
                .get(&node.id)
                .map_or("unknown", String::as_str)
                .to_owned();
            (node.id.clone(), json!(status))
        })
        .collect();

    let node_states: Map<String, Value> = statuses
        .iter()
        .filter(|(id, status)| task_ids.contains(id.as_str()) && is_recorded_state(status))
        .map(|(id, status)| (id.clone(), json!(status)))
        .collect();

    let node_gated_by: Map<String, Value> = plan
        .tasks
        .iter()
        .filter(|node| matches!(node_status[&node.id].as_str(), Some("blocked" | "skipped")))
        .map(|node| {
            let blockers: Vec<&String> = node
                .deps
                .iter()
                .filter(|dep| task_ids.contains(dep.as_str()))
                .collect();
            (node.id.clone(), json!(blockers))
        })
        .filter(|(_, blockers)| !blockers.as_array().is_some_and(Vec::is_empty))
        .collect();

    let engine = engine_words(view);
    let settled = settlements(view);
    let by_node = records_by_node(view);
    let node_results: Map<String, Value> = plan
        .tasks
        .iter()
        .filter_map(|node| {
            let mine = by_node.get(node.id.as_str()).map_or(&[][..], Vec::as_slice);
            node_result(view, &engine, &settled, mine, node, result.as_ref())
        })
        .collect();

    // Only work in flight has a turn to redirect, so this is one entry per node
    // the run records as `running` and none for any other.
    let node_control: Map<String, Value> = plan
        .tasks
        .iter()
        .filter(|node| node_status[&node.id].as_str() == Some("running"))
        .map(|node| (node.id.clone(), self::node_control(view, &node.id)))
        .collect();

    let mut plan_doc = plan_document(&plan);
    // The confidentiality domain each sealed node's dispatch recorded, and what
    // its records' shape says it has done — the engine's own `NodeActivity.domain`
    // and `NodeActivity.sealed`, passed through and never derived here. An
    // unsealed node carries neither.
    if let Some(tasks) = plan_doc.get_mut("tasks").and_then(Value::as_array_mut) {
        for task in tasks {
            let Some(activity) = task
                .get("id")
                .and_then(Value::as_str)
                .and_then(|id| view.whole.state.activity.get(id))
            else {
                continue;
            };
            if let Some(domain) = &activity.domain {
                task["domain"] = json!(domain);
            }
            if let Some(sealed) = &activity.sealed {
                task["sealed"] = json!(sealed);
            }
        }
    }
    skill_links(view, &plan, &mut plan_doc);
    let mut out = Map::new();
    out.insert("run_id".into(), json!(view.paths.run));
    out.insert("plan".into(), plan_doc);
    out.insert("node_states".into(), Value::Object(node_states));
    out.insert("node_status".into(), Value::Object(node_status));
    out.insert("node_gated_by".into(), Value::Object(node_gated_by));
    out.insert("node_control".into(), Value::Object(node_control));
    out.insert("node_results".into(), Value::Object(node_results));
    out.insert("decisions".into(), Value::Array(decisions(view)));
    // Absent rather than empty on a run that refused nothing, as `run_node_sets`.
    let rejected = rejected_edits(view);
    if !rejected.is_empty() {
        out.insert("rejected_edits".into(), Value::Array(rejected));
    }
    out.insert(
        "attestations".into(),
        json!(view.whole.state.attestations.iter().collect::<Vec<_>>()),
    );
    out.insert("result".into(), run_result(result.as_ref()));
    out.insert("last_seq".into(), json!(last_seq(view)));
    // The run-wide list the next node dispatch composes first: the latest
    // accepted `set-run-node-sets`, which replaces the launch's list — an empty
    // replacement included — and the launch's where no edit has.
    let run_node_sets = view
        .whole
        .state
        .run_node_sets
        .as_ref()
        .unwrap_or(&view.whole.launch.node_sets);
    if !run_node_sets.is_empty() {
        out.insert("run_node_sets".into(), json!(run_node_sets));
    }
    Some(Value::Object(out))
}

/// What the journal recorded of each skills-bearing node's dispatches, added to
/// that node's served plan task: `dispatches`, how many `node-dispatched` records
/// it has, and from the `skills-linked` record of its latest dispatch that wrote
/// one, `skills_attempt` and each named skill's `link` as recorded.
///
/// The record is read through the engine's own [`onepipeline::skills::SkillsLinked`]
/// and its `link` served as onevcs serialized it, linked or not, so an unlinked
/// skill keeps its recorded reason. A dispatch that journalled none — a run
/// recorded before the engine wrote the record — leaves an earlier dispatch's links
/// standing, and a node with no record carries no `skills_attempt` and no `link`.
/// Read from the whole journal, never a filtered share of it: a filter shapes the
/// events a payload lists, never what a node's task says it was given.
fn skill_links(view: &Run<'_>, plan: &Plan, document: &mut Value) {
    let skilled: BTreeSet<&str> = plan
        .tasks
        .iter()
        .filter(|node| !node.skills.is_empty())
        .map(|node| node.id.as_str())
        .collect();
    if skilled.is_empty() {
        return;
    }
    let mut dispatches: BTreeMap<&str, u64> = BTreeMap::new();
    let mut linked: BTreeMap<&str, onepipeline::skills::SkillsLinked> = BTreeMap::new();
    for event in &view.whole.events {
        let Some(node) = event
            .labels
            .node
            .as_deref()
            .filter(|node| event.source == Source::Pipeline && skilled.contains(node))
        else {
            continue;
        };
        match PipelineKind::from_wire(&event.kind) {
            Some(PipelineKind::NodeDispatched) => *dispatches.entry(node).or_default() += 1,
            Some(PipelineKind::SkillsLinked) => {
                let Ok(record) = serde_json::from_value::<onepipeline::skills::SkillsLinked>(
                    Value::Object(event.payload.clone()),
                ) else {
                    continue;
                };
                if linked
                    .get(node)
                    .is_none_or(|latest| record.attempt >= latest.attempt)
                {
                    linked.insert(node, record);
                }
            }
            _ => {}
        }
    }
    let Some(tasks) = document.get_mut("tasks").and_then(Value::as_array_mut) else {
        return;
    };
    for task in tasks {
        let Some(id) = task.get("id").and_then(Value::as_str).map(str::to_owned) else {
            continue;
        };
        if let Some(count) = dispatches.get(id.as_str()) {
            task["dispatches"] = json!(count);
        }
        let Some(record) = linked.get(id.as_str()) else {
            continue;
        };
        let Some(skills) = task.get_mut("skills").and_then(Value::as_array_mut) else {
            continue;
        };
        for skill in skills.iter_mut() {
            let named = skill.get("name").and_then(Value::as_str);
            if let Some(recorded) = record
                .skills
                .iter()
                .find(|recorded| Some(recorded.name.as_str()) == named)
            {
                skill["link"] = json!(recorded.link);
            }
        }
        task["skills_attempt"] = json!(record.attempt);
    }
}

/// The decision points holding subtrees back, in the run's own words.
///
/// The continuous engine pauses **only** at a decision point, and only the
/// subtree that depends on it: a blocking surface, or a ready human action
/// nobody has attested. Everything else keeps running beside it. That is the one
/// thing a reader of a stalled run has to be able to see, and under rounds there
/// was no such record to serve — a paused run read as a round that had not
/// finished.
///
/// Each entry is the decision's own kind and the nodes it unblocks when it is
/// cleared, which is exactly what `decision-pending` carries and what
/// `decision-cleared` will release.
fn decisions(view: &Run<'_>) -> Vec<Value> {
    view.whole
        .state
        .decisions_pending
        .iter()
        .map(|(id, pending)| {
            json!({
                "id": id,
                "kind": pending.kind,
                "unblocks": pending.unblocks,
            })
        })
        .collect()
}

/// The plan document the graph carries, in the wire's shape.
fn plan_document(plan: &Plan) -> Value {
    let mut document = Map::new();
    document.insert(
        "tasks".into(),
        Value::Array(plan.tasks.iter().map(plan_task).collect()),
    );
    document.insert("schema_version".into(), json!(plan.schema_version));
    if plan.concurrency > 0 {
        document.insert("concurrency".into(), json!(plan.concurrency));
    }
    if let Some(name) = plan.name.as_ref().filter(|name| !name.is_empty()) {
        document.insert("name".into(), json!(name));
    }
    if let Some(goal) = plan.goal.as_ref().filter(|goal| !goal.text.is_empty()) {
        // The wire's goal is identified as well as stated; the SDK records the
        // words alone, so the id is the digest of them — stable for the same
        // goal, and different for a goal the planner rewrote.
        document.insert(
            "goal".into(),
            json!({ "id": session_key(&goal.text), "text": goal.text }),
        );
    }
    Value::Object(document)
}

/// The fields of a recorded node result the wire carries, each as recorded.
///
/// Deliberately an allowlist rather than a passthrough: the run's result is a
/// wider record than `graphResultItemSchema` describes, and serving a key the
/// client has no meaning for would be this crate inventing contract.
const RESULT_FIELDS: &[&str] = &[
    "status",
    "outcome",
    "branch",
    "blocked_by",
    "unblocks",
    "human_actions",
    "detail",
    "error",
    "exit_code",
    "ok",
];

/// A `kind: command` node's log: `{path, content?, truncated?}`.
///
/// `path` is what the node's last `command-started` record names — the engine's
/// own account of where it kept the command's stdout and stderr, never a name
/// this crate derives — and `content` the end of that file, bounded as a log
/// artifact is, because a command promises no size for its output. The file is
/// read only where it lies inside the run's own directory: the path is a field
/// of a record, and a record naming somewhere else on the host is served the
/// name alone rather than having this route read whatever it names. A log that
/// is not there yet, or no longer, is likewise its name alone. A node whose
/// command never started has no record to name one, and is served no `log`.
fn command_log(view: &Run<'_>, node: &str) -> Option<Value> {
    let started = view.whole.events.iter().rev().find(|event| {
        event.source == Source::Pipeline
            && event.labels.node.as_deref() == Some(node)
            && PipelineKind::from_wire(&event.kind) == Some(PipelineKind::CommandStarted)
    })?;
    let path = started.payload.get("log").and_then(Value::as_str)?;
    let mut log = Map::new();
    log.insert("path".into(), json!(path));
    if let Some((content, truncated)) = log_tail(&view.paths.dir, Path::new(path)) {
        log.insert("content".into(), json!(content));
        log.insert("truncated".into(), json!(truncated));
    }
    Some(Value::Object(log))
}

/// The last [`ARTIFACT_TAIL_BYTES`] of `path`, and whether that left anything
/// out — `None` unless `path` resolves to a file inside `run_dir`.
fn log_tail(run_dir: &Path, path: &Path) -> Option<(String, bool)> {
    use std::io::{Read, Seek, SeekFrom};
    let inside = fs::canonicalize(run_dir).ok()?;
    let resolved = fs::canonicalize(path).ok()?;
    if !resolved.starts_with(&inside) {
        return None;
    }
    let mut file = fs::File::open(&resolved).ok()?;
    let length = file.metadata().ok()?.len();
    let bound = u64::try_from(ARTIFACT_TAIL_BYTES).unwrap_or(u64::MAX);
    let skipped = length.saturating_sub(bound);
    file.seek(SeekFrom::Start(skipped)).ok()?;
    let mut bytes = Vec::new();
    file.take(bound).read_to_end(&mut bytes).ok()?;
    Some((String::from_utf8_lossy(&bytes).into_owned(), skipped > 0))
}

/// Every plan edit the run refused, in the order the journal recorded them.
///
/// Each is the `edit-rejected` record's own fields — `author`, the `command` as
/// submitted, the `reason` (which names the plan-edit hook where one refused
/// it), and the `envelope`, `index` and `refusal` where the record carried them
/// — beside `at`, its stamp. Read over the whole journal: a refused correction
/// is a fact about the run, and a filter narrows events, never the run.
fn rejected_edits(view: &Run<'_>) -> Vec<Value> {
    view.whole
        .events
        .iter()
        .filter(|event| {
            event.source == Source::Pipeline
                && PipelineKind::from_wire(&event.kind) == Some(PipelineKind::EditRejected)
        })
        .map(|event| {
            let mut edit = Map::new();
            edit.insert("at".into(), json!(event.ts));
            for field in [
                "author", "command", "reason", "envelope", "index", "refusal",
            ] {
                if let Some(value) = event.payload.get(field) {
                    edit.insert(field.into(), value.clone());
                }
            }
            Value::Object(edit)
        })
        .collect()
}

/// The payload of the settlement the run last recorded for each node, by node.
///
/// The last one wins: a node that settled more than once is a node that was
/// retried or replaced, and the latest settlement is what happened. Read in one
/// pass for every node rather than once per node, because a long run's records
/// are counted in the hundred thousands.
fn settlements<'a>(view: &Run<'a>) -> HashMap<&'a str, &'a Map<String, Value>> {
    let mut settled = HashMap::new();
    for event in view.events {
        if event.source != Source::Pipeline
            || PipelineKind::from_wire(&event.kind) != Some(PipelineKind::NodeSettled)
        {
            continue;
        }
        if let Some(node) = event.labels.node.as_deref() {
            settled.insert(node, &event.payload);
        }
    }
    settled
}

/// Each node's own records, in the order the run holds them, by node: one pass
/// for every node rather than one per node.
fn records_by_node<'a>(view: &Run<'a>) -> HashMap<&'a str, Vec<&'a Envelope>> {
    let mut by_node: HashMap<&str, Vec<&Envelope>> = HashMap::new();
    for event in view.events {
        if let Some(node) = event.labels.node.as_deref() {
            by_node.entry(node).or_default().push(event);
        }
    }
    by_node
}

/// A node's status as the engine's `statuses()` words it.
///
/// The SDK keeps its status enum private, so the word is what crosses; the field
/// is private to this module, and [`engine_words`] is the one place a value is
/// made, so nothing but an engine word can reach a node's served status.
#[derive(Clone, Copy)]
struct EngineWord(&'static str);

/// Every node's [`EngineWord`], from the derivation every view serves.
fn engine_words(view: &Run<'_>) -> BTreeMap<String, EngineWord> {
    view.whole
        .state
        .statuses()
        .into_iter()
        .map(|(node, status)| (node, EngineWord(status.as_str())))
        .collect()
}

/// One node's result: what the live fold says, or — for a node the fold has
/// nothing for — what the run's own recorded result document held.
///
/// The fold leads, in the same order [`node_statuses`] reads them. There is
/// no closed round whose fold has moved on, so the fold is always the current
/// account; the recorded document is what a run whose journal this host cannot
/// fold still has, and it holds words no settlement carried. A node in neither is
/// a node the run has nothing to say about, and it is served no entry at all.
///
/// `settled` is every node's last settlement ([`settlements`]) and `mine` this
/// node's own records ([`records_by_node`]), each read once for all of a run's nodes.
fn node_result(
    view: &Run<'_>,
    engine: &BTreeMap<String, EngineWord>,
    settled: &HashMap<&str, &Map<String, Value>>,
    mine: &[&Envelope],
    node: &Node,
    result: Option<&Value>,
) -> Option<(String, Value)> {
    let mut item = Map::new();
    item.insert("kind".into(), json!(kind_word(node)));
    if let Some(status) = view.whole.state.recorded.get(&node.id) {
        let word = status_word(status.status().as_str());
        item.insert("status".into(), json!(word));
        item.insert("completed".into(), json!(word == "done"));
        // The words the settlement itself carried. The SDK's fold keeps a node's
        // status, outcome and branch but not the prose beside them, and a node
        // that stopped without them is a card that says only "failed" — which
        // tells a reader less than the run already knows.
        if let Some(&settled) = settled.get(node.id.as_str()) {
            for field in RESULT_FIELDS {
                if item.contains_key(*field) {
                    continue;
                }
                if let Some(value) = settled.get(*field) {
                    item.insert((*field).to_owned(), value.clone());
                }
            }
            if let Some(awaiting) = settled_awaiting(settled) {
                item.insert("awaiting".into(), awaiting);
            }
        }
        if let Some(outcome) = view.whole.state.outcomes.get(&node.id) {
            item.insert("outcome".into(), json!(outcome));
        }
        if let Some(branch) = view.whole.state.branches.get(&node.id) {
            item.insert("branch".into(), json!(branch));
        }
        if let Some(url) = view.whole.state.change_urls.get(&node.id) {
            item.insert("pr".into(), json!(url));
        }
    } else {
        // The document a driver wrote as it closed out, for a node the journal
        // this host can read says nothing about. It holds words no settlement
        // carried, which for a run predating the journal is the whole account —
        // and a node in neither is one the run has nothing to say about, which is
        // served no entry rather than an empty one.
        let recorded = result
            .and_then(|r| r["nodes"].as_array())
            .and_then(|nodes| nodes.iter().find(|entry| entry["id"] == json!(node.id)))?;
        for field in RESULT_FIELDS {
            if let Some(value) = recorded.get(field) {
                item.insert((*field).to_owned(), value.clone());
            }
        }
        if let Some(url) = recorded.get("change_url").and_then(Value::as_str) {
            item.insert("pr".into(), json!(url));
        }
        if let Some(status) = item.get("status").and_then(Value::as_str) {
            let word = status_word(status).to_owned();
            item.insert("completed".into(), json!(word == "done"));
            item.insert("status".into(), json!(word));
        }
    }
    // The engine's word for the node, which every other view of it serves too;
    // the word the run recorded, where it differs and no outcome was recorded,
    // rides as the outcome rather than being lost — see [`node_statuses`].
    if let Some(EngineWord(word)) = engine.get(&node.id).copied() {
        let recorded = view
            .whole
            .state
            .recorded
            .get(&node.id)
            .map(|settled| settled.status().as_str().to_owned())
            .or_else(|| {
                result
                    .and_then(|r| r["nodes"].as_array())
                    .and_then(|nodes| nodes.iter().find(|entry| entry["id"] == json!(node.id)))
                    .and_then(|entry| entry["status"].as_str())
                    .map(str::to_owned)
            })
            .filter(|recorded| recorded != word);
        if let Some(recorded) = recorded.filter(|_| !item.contains_key("outcome")) {
            item.insert("outcome".into(), json!(recorded));
        }
        item.insert("status".into(), json!(status_word(word)));
        item.insert("completed".into(), json!(word == "done"));
    }
    // The release that carried this node's work, beside the change request that
    // opened it — and absent, never null, for a node the run recorded no release
    // for, exactly as `pr` is absent for a node that opened no change request.
    // Joined through the commit the work landed as, which is the only thing a
    // `release-observed` and a node have in common; see [`release_of`].
    if let Some(release) = landing_commit(mine).and_then(|commit| release_of(view, commit)) {
        item.insert("release".into(), release);
    }
    // What a command node's command wrote, where its last start recorded it.
    if node.kind == NodeKind::Command {
        if let Some(log) = command_log(view, &node.id) {
            item.insert("log".into(), log);
        }
    }
    if let Some(finished) = view.whole.state.completed_steps.get(&node.id) {
        let steps: Vec<Value> = node
            .steps
            .iter()
            .flatten()
            .map(|step| {
                json!({
                    "id": step.id,
                    "kind": if matches!(kind_word_of_step(step), "human") { "human" } else { "agent" },
                    "persona": step.persona,
                    "status": if finished.contains(&step.id) { "done" } else { "pending" },
                })
            })
            .collect();
        if !steps.is_empty() {
            item.insert("steps".into(), Value::Array(steps));
        }
    }
    Some((node.id.clone(), Value::Object(item)))
}

/// The releases a settlement says its node still awaits, as the engine's
/// `node-settled` record lists them: `[{producer, target}]`, one per release, in
/// its order.
///
/// Read off the record rather than out of its `detail`, which is a sentence for a
/// person and names at most the first. An entry without both a producer and a
/// target names no release and is not served as one; a record with no readable
/// entry is served **no `awaiting` at all**, never an empty list that would read
/// as a node waiting on nothing.
fn settled_awaiting(settled: &Map<String, Value>) -> Option<Value> {
    let entries: Vec<Value> = settled
        .get("awaiting")?
        .as_array()?
        .iter()
        .filter_map(|entry| {
            let producer = non_empty(entry.get("producer").and_then(Value::as_str))?;
            let target = non_empty(entry.get("target").and_then(Value::as_str))?;
            Some(json!({ "producer": producer, "target": target }))
        })
        .collect();
    (!entries.is_empty()).then_some(Value::Array(entries))
}

fn kind_word_of_step(step: &onepipeline::plan::Step) -> &'static str {
    match serde_json::to_value(step.kind)
        .ok()
        .as_ref()
        .and_then(Value::as_str)
    {
        Some("human") => "human",
        _ => "agent",
    }
}

/// The run's own recorded result document, or `null` before a driver has closed
/// out and written one.
fn run_result(result: Option<&Value>) -> Value {
    let Some(result) = result else {
        return Value::Null;
    };
    let mut out = Map::new();
    if let Some(ok) = result.get("ok") {
        out.insert("ok".into(), ok.clone());
    }
    if let Some(state) = result.get("state") {
        out.insert("state".into(), state.clone());
    }
    if let Some(nodes) = result["nodes"].as_array() {
        out.insert(
            "started_order".into(),
            json!(nodes
                .iter()
                .filter_map(|node| node["id"].as_str())
                .collect::<Vec<_>>()),
        );
    }
    Value::Object(out)
}

/// The highest per-stream sequence number the run recorded.
fn last_seq(view: &Run<'_>) -> u64 {
    view.events.iter().map(|event| event.seq).max().unwrap_or(0)
}

/// The whole of `GET /api/v2/runs/{run}`'s payload.
///
/// `graph` is one object, not an array: the run has one continuous graph state,
/// and a client that used to index `rounds` is reading a schema this no longer
/// serves.
#[must_use]
pub(crate) fn run_detail_over(
    view: &Run<'_>,
    declared: &DeclaredMembers,
    include_conversations: bool,
    telemetry: Option<&RunTelemetry>,
    agents: Option<usize>,
    filter: &EventFilter,
) -> Value {
    let sdk_telemetry = json!(onepipeline::telemetry::of_run(view.paths, view.events));
    detail_document(
        view,
        declared,
        include_conversations,
        &live::DetailInputs {
            telemetry,
            sdk_telemetry: &sdk_telemetry,
            agents,
            activity: None,
        },
        filter,
    )
}

/// The detail, with the SDK's telemetry document already folded: the one part
/// of it that reads the whole journal however few records moved, which a live
/// reading folds on its own clock rather than on every change.
fn detail_document(
    view: &Run<'_>,
    declared: &DeclaredMembers,
    include_conversations: bool,
    inputs: &live::DetailInputs<'_>,
    filter: &EventFilter,
) -> Value {
    let live::DetailInputs {
        telemetry,
        sdk_telemetry,
        agents,
        activity,
    } = *inputs;
    let sdk_telemetry = sdk_telemetry.clone();
    let mut payload = Map::new();
    // One fold of the run's transcripts, read before anything that counts,
    // numbers or lists a turn: the count beside a node and the transcript a
    // reader opens from it are two readings of it, and reading it twice is how
    // they come to disagree.
    let transcripts = Transcripts::of(view, declared);
    // Everything below the transcripts is read from the whole journal, whatever
    // the filter said: the graph's statuses, the answer about each in-flight
    // node's turn, the evidence each node kept and the run's own clock are what
    // the *run* is, and a reader narrowing their attention must be shown the same
    // one. The transcripts are the detail's own event listing, and are the one
    // thing here a filter narrows.
    let mut run = run_telemetry(view, telemetry, &transcripts);
    // How many sessions `GET .../agents` answers for the run — zero for a run
    // with no pointer file, and absent only where the file is there and this
    // build could not read it, on the terms every unmeasured figure here is
    // served absent rather than as a zero.
    if let Some(count) = agents {
        run["agent_count"] = json!(count);
    }
    // What each node was last seen doing, over the whole journal whatever the
    // filter said: it is a fact about the run, which a filter never shapes.
    run["live_activity"] = activity.map_or_else(
        || json!(live_activity_over(view, &EventFilter::default())),
        |fold| json!(fold.entries()),
    );
    payload.insert("run".into(), run);
    payload.insert("telemetry".into(), sdk_telemetry);
    payload.insert("graph".into(), graph_state(view).unwrap_or(Value::Null));
    payload.insert(
        "conversations".into(),
        Value::Array(if include_conversations {
            conversations_under(view, &transcripts, filter)
        } else {
            Vec::new()
        }),
    );
    payload.insert("node_details".into(), node_details(view));
    payload.insert("launch".into(), launch(view));
    payload.insert("settings".into(), settings::get().to_value());
    Value::Object(payload)
}

/// The server's settings the page reads off a run's detail.
pub mod settings {
    use std::sync::OnceLock;

    use serde_json::{json, Value};

    /// How many days a browser keeps a domain's key by default: one month.
    pub const DEFAULT_DOMAIN_KEY_TTL_DAYS: u32 = 30;

    /// What the page is told about how this server was configured.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Settings {
        /// Days the browser keeps a domain's key before asking for it again;
        /// `0` keeps none past the page's session.
        pub domain_key_ttl_days: u32,
    }

    impl Default for Settings {
        fn default() -> Self {
            Self {
                domain_key_ttl_days: DEFAULT_DOMAIN_KEY_TTL_DAYS,
            }
        }
    }

    impl Settings {
        /// As the run detail's `settings` carries them.
        #[must_use]
        pub fn to_value(self) -> Value {
            json!({ "domain_key_ttl_days": self.domain_key_ttl_days })
        }
    }

    static INSTALLED: OnceLock<Settings> = OnceLock::new();

    /// Fix the settings this process serves, once, before it serves anything:
    /// the binary installs what its flags and config resolved to. A second call
    /// is ignored, so nothing can change what a page was already told.
    pub fn install(settings: Settings) {
        let _ = INSTALLED.set(settings);
    }

    /// The settings this process serves: what was installed, else the defaults.
    #[must_use]
    pub fn get() -> Settings {
        INSTALLED.get().copied().unwrap_or_default()
    }
}

/// Whether `node` is a task of the run's plan, as the detail's `graph.plan` lists
/// them, read without building the detail.
pub(crate) fn plan_names(view: &RunView, node: &str) -> bool {
    plan_of(&Run::of(view)).is_some_and(|plan| plan.tasks.iter().any(|task| task.id == node))
}

/// What a first screen draws of a detail, from the run's state alone: no fold of
/// its transcripts or its telemetry. The caller keeps what the contract names
/// of it; the wall clock is the one the telemetry fold would make it, a run's
/// first record's stamp to its last's, so a selective read serves the same
/// figure a complete one does.
pub(crate) fn first_detail(view: &RunView) -> Value {
    let run = Run::of(view);
    let nodes: Vec<Value> = node_statuses(&run)
        .iter()
        .map(|(node, recorded)| {
            let mut row = Map::new();
            row.insert("node".into(), json!(node));
            row.insert("status".into(), json!(status_word(&recorded.status)));
            if let Some(outcome) = &recorded.outcome {
                row.insert("outcome".into(), json!(outcome));
            }
            if let Some(class) = failure_class(&run, node, recorded) {
                row.insert("failure".into(), json!({ "class": class }));
            }
            Value::Object(row)
        })
        .collect();
    let mut detail = Map::new();
    detail.insert(
        "run".into(),
        json!({
            "run_id": view.paths.run,
            "state": state_word(&run),
            "phase": phase_word(&run),
            "last_event": last_event(&run),
            "timing": { "wall_seconds": wall_seconds(view) },
            "nodes": nodes,
        }),
    );
    detail.insert("graph".into(), graph_state(&run).unwrap_or(Value::Null));
    Value::Object(detail)
}

/// A run's wall clock from its records, first stamp to last, in the whole
/// seconds the fold reports; `None` where neither can be read.
pub(crate) fn wall_seconds(view: &RunView) -> Option<u64> {
    let first = view.events.first().and_then(|event| millis_of(&event.ts))?;
    let last = view.events.last().and_then(|event| millis_of(&event.ts))?;
    u64::try_from(last.saturating_sub(first))
        .ok()
        .map(|ms| ms / 1_000)
}

/// The rows a span lists, and where each ordered record is, `(stamp, place)`
/// — the order every list of one is in.
pub(crate) fn row_order(row: &Value) -> Option<(i128, u64)> {
    Some((
        millis_of(row["at"].as_str()?)?,
        row["journal_order"].as_u64()?,
    ))
}

/// `run_detail`, over everything `view` read: the whole merged store.
#[must_use]
pub fn run_detail(
    view: &RunView,
    declared: &DeclaredMembers,
    include_conversations: bool,
    telemetry: Option<&RunTelemetry>,
    agents: Option<usize>,
    filter: &EventFilter,
) -> Value {
    run_detail_over(
        &Run::of(view),
        declared,
        include_conversations,
        telemetry,
        agents,
        filter,
    )
}

/// One piece of evidence a node's work stored beside the stream.
///
/// onepipeline's own event vocabulary is closed and names no verification, so
/// what a node verified is read from what it *kept*: an [`ArtifactRef`] on the
/// event that reported the work. The reporting event supplies the verdict and
/// the bounded prose; the artifact id is how a reader — or `onepipeline`'s own
/// CLI — asks for the whole log.
///
/// `since` is the last thing the node recorded before it — the stretch of its
/// own record the evidence closes. The run stamps evidence at one instant and
/// never records when producing it began, and the two neighbouring events are
/// the tightest bracket it does record; widening that to the whole dispatch
/// would draw every node's evidence across the whole of its work.
///
/// This is one of the derivations AGENTS.md proposes moving into the SDK.
///
/// [`ArtifactRef`]: onepipeline::event::ArtifactRef
struct Evidence<'a> {
    artifact: &'a str,
    since: &'a str,
    at: &'a str,
    // llmlint: ignore[invalid_states_unrepresentable] the wire's own `verificationRecordSchema.ok` is a required bool, so there is no third state to carry: this says "nothing the run recorded reported a failure", which is the whole of what a journal with no verification kind can answer.
    ok: bool,
    output_tail: String,
}

/// Whether one record reported the work it describes as having gone well, in
/// the vocabulary of the library that wrote it.
///
/// Each producer has its own word for a verdict, and none of them is the
/// pipeline's `status`: `onevcs` rules a gate `pass` or `fail`, says whether a
/// push was `accepted`, and classifies a host check into a [`vcs::CheckState`]. Reading a check's `completed` as a
/// pipeline status is how every passing check came to look like a failure.
fn verdict_of(event: &Envelope) -> bool {
    if event.source == Source::Vcs {
        return match event.kind.0.as_str() {
            vcs::CHANGE_CHECK => vcs::check_state(&event.payload).reports_nothing_against(),
            vcs::GATE_VERDICT => {
                event.payload.get("verdict").and_then(Value::as_str) == Some(vcs::GATE_PASSED)
            }
            vcs::PUSH => event
                .payload
                .get("accepted")
                .and_then(Value::as_bool)
                .unwrap_or(true),
            vcs::SYNC_CONFLICT => false,
            _ => true,
        };
    }
    event
        .payload
        .get("status")
        .and_then(Value::as_str)
        .is_none_or(|status| status_word(status) == "done")
}

/// Whether an artifact a node's record stored is evidence of its work. A refused
/// edit's complete refusal is kept beside the record that names the node, and is
/// the refusal's text rather than anything the node verified.
fn is_evidence(artifact: &onepipeline::event::ArtifactRef) -> bool {
    ReferenceKind::of(&artifact.kind) != ReferenceKind::Refusal
}

/// Every artifact one node's events stored, oldest first.
fn evidence<'a>(view: &Run<'a>, node: &str) -> Vec<Evidence<'a>> {
    let mine: Vec<&Envelope> = view
        .events
        .iter()
        .filter(|event| event.labels.node.as_deref() == Some(node))
        .collect();
    mine.iter()
        .enumerate()
        .flat_map(|(position, event)| {
            // The event before this one, or this one itself when it is the first
            // thing the node recorded: a zero-length bracket is the honest answer
            // for evidence that arrived with nothing before it.
            let since = mine
                .get(position.saturating_sub(1))
                .map_or(event.ts.as_str(), |before| before.ts.as_str());
            let prose = event
                .payload
                .get("detail")
                .or_else(|| event.payload.get("error"))
                // `onevcs` keeps a gate's own output under the word that library
                // writes it as, which is the prose a reader of a failed gate
                // came for.
                .or_else(|| event.payload.get("output"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let ok = verdict_of(event);
            event
                .artifacts
                .iter()
                .filter(|artifact| is_evidence(artifact))
                .map(move |artifact| Evidence {
                    artifact: artifact.id.as_str(),
                    since,
                    at: event.ts.as_str(),
                    ok,
                    output_tail: prose.clone(),
                })
        })
        .collect()
}

/// The checks a host observed on one node's publication, latest state per check.
///
/// `onevcs` reports every transition of every check it waits on — a check that
/// queued, started and finished is three records of the same name — so what is
/// served is the last account of each, in the order the run first saw them.
/// `state` keeps the combined conclusion-or-status reading for existing clients.
/// Remote progress is served separately as `status` and `conclusion`, with the
/// check's own URL and producer timestamps where recorded. Its retained log is
/// still named so a failed check can be read rather than only counted.
fn observed_checks(events: &[&Envelope]) -> Vec<Value> {
    let mut order: Vec<&str> = Vec::new();
    let mut latest: BTreeMap<&str, Value> = BTreeMap::new();
    for event in events {
        if event.source != Source::Vcs || event.kind.0 != vcs::CHANGE_CHECK {
            continue;
        }
        let Some(name) = event.payload.get("name").and_then(Value::as_str) else {
            continue;
        };
        let status = event.payload.get("status").and_then(Value::as_str);
        let conclusion = event.payload.get("conclusion").and_then(Value::as_str);
        let mut check = Map::new();
        check.insert("name".into(), json!(name));
        check.insert(
            "state".into(),
            json!(conclusion.or(status).unwrap_or("unknown")),
        );
        check.insert(
            "required".into(),
            json!(event
                .payload
                .get("required")
                .and_then(Value::as_bool)
                .unwrap_or(false)),
        );
        check.insert(
            "requirement".into(),
            json!(onepipeline::vocabulary::requirement_label(
                check["required"].as_bool().unwrap_or(false)
            )),
        );
        check.insert("url".into(), Value::Null);
        if let Some(from) = event.payload.get("from_status").and_then(Value::as_str) {
            check.insert("from_state".into(), json!(from));
        }
        if let Some(status) = status {
            check.insert("status".into(), json!(status));
        }
        // The conclusion/time keys follow onevcs's change-check-times golden. The
        // existing optional check-address slot reads url only when a record has it;
        // absent/null/empty metadata stays absent. Host Check is not an event writer.
        // llmlint: ignore[contracts_have_one_source_or_a_drift_gate] onevcs 0.56.3 (Cargo.lock) declares no change-check payload schema, so there is no producer declaration for a drift gate; the producer-schema contract test explicitly skips VCS for that reason.
        for key in ["conclusion", "url", "started_at", "completed_at"] {
            if let Some(value) = event
                .payload
                .get(key)
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .filter(|value| match key {
                    "url" => url::Url::parse(value).is_ok(),
                    "started_at" | "completed_at" => OffsetDateTime::parse(value, &Rfc3339).is_ok(),
                    _ => true,
                })
            {
                check.insert(key.into(), json!(value));
            }
        }
        if let Some(artifact) = event.artifacts.first() {
            check.insert("artifact_id".into(), json!(artifact.id));
        }
        if latest.insert(name, Value::Object(check)).is_none() {
            order.push(name);
        }
    }
    order
        .into_iter()
        .filter_map(|name| latest.remove(name))
        .collect()
}

/// The last value one of a node's records carried under `key`.
fn last_recorded<'a>(events: &[&'a Envelope], kinds: &[&str], key: &str) -> Option<&'a str> {
    events
        .iter()
        .rev()
        .filter(|event| event.source == Source::Vcs && kinds.contains(&event.kind.0.as_str()))
        .find_map(|event| event.payload.get(key).and_then(Value::as_str))
}

/// Whether any of a node's records is one of `kinds`.
fn recorded_any(events: &[&Envelope], kinds: &[&str]) -> bool {
    events
        .iter()
        .any(|event| event.source == Source::Vcs && kinds.contains(&event.kind.0.as_str()))
}

/// The records that say a node's work reached the default branch.
const MERGED: [&str; 2] = [vcs::CHANGE_MERGED, vcs::MERGE_COMPLETED];

/// The commit one node's work landed as: the merge the host completed, or — for
/// work that was preserved rather than published — the commit it was preserved
/// on.
///
/// One derivation with two readers. The publication serves it as the node's own
/// `commit`, and [`release_of`] joins the node to a release by it, so a node
/// whose publication names one commit can never be shown a release that carried
/// another.
fn landing_commit<'a>(events: &[&'a Envelope]) -> Option<&'a str> {
    last_recorded(events, &MERGED, "sha")
        .or_else(|| last_recorded(events, &[vcs::COMMIT_PRESERVED], "sha"))
}

/// The release that carried one node's landed work, or `None` for a node the run
/// recorded no release for.
///
/// Joined by the commit rather than by the node, because a node is not something
/// a [`vcs::RELEASE_OBSERVED`] can carry: the release is observed long after the
/// dispatch that produced the work has settled and outside any session of it, so
/// nothing is there to stamp the envelope with one. A label lookup would find
/// nothing on every run, and this key would be silently absent rather than wrong,
/// which is the worse of the two failures. Where such an envelope does happen to
/// carry a node label it is corroboration and nothing is filtered on it.
///
/// The newest wins: a target released twice for one commit is a version that was
/// yanked and cut again, and the later one is what a reader would go and install.
///
/// Served only when the record named the three things a release *is* — who
/// published it, what was published, and which version — because a release
/// object missing any of them is a row a reader cannot act on and this crate
/// inventing the rest is worse than serving none. `style` is the one optional
/// field: an envelope written before that field existed carries none, and the
/// schema the browser holds this to says so.
fn release_of(view: &Run<'_>, commit: &str) -> Option<Value> {
    let observed = view.events.iter().rev().find(|event| {
        event.source == Source::Vcs
            && event.kind.0 == vcs::RELEASE_OBSERVED
            && event.payload.get("landing_commit").and_then(Value::as_str) == Some(commit)
    })?;
    let field = |key: &str| non_empty(observed.payload.get(key).and_then(Value::as_str));
    let mut release = Map::new();
    release.insert("identity".into(), json!(field("identity")?));
    release.insert("target".into(), json!(field("target")?));
    if let Some(style) = field("style") {
        release.insert("style".into(), json!(style));
    }
    release.insert("version".into(), json!(field("version")?));
    Some(Value::Object(release))
}

/// What one node's publication reached, from the records `onevcs` relayed for it.
///
/// `None` when the run recorded neither a branch for the node nor a publication
/// record of any kind: an absent publication is a node that published nothing,
/// where an empty one would read as a publication that reached nowhere.
fn publication_of(view: &Run<'_>, node: &str, events: &[&Envelope]) -> Option<Value> {
    const OPENED: [&str; 2] = [vcs::CHANGE_OPENED, vcs::CHANGE_MERGED];
    let branch = view
        .whole
        .state
        .branches
        .get(node)
        .map(String::as_str)
        .or_else(|| last_recorded(events, &[vcs::SESSION_OPENED], "branch"));
    let merged = recorded_any(events, &MERGED)
        || view
            .whole
            .state
            .outcomes
            .get(node)
            .is_some_and(|outcome| outcome == "merged");
    if branch.is_none() && !recorded_any(events, &[vcs::SESSION_OPENED, vcs::CHANGE_OPENED]) {
        return None;
    }
    let mut publication = Map::new();
    if let Some(branch) = branch {
        publication.insert("branch".into(), json!(branch));
    }
    publication.insert("merged".into(), json!(merged));
    if let Some(url) = view
        .whole
        .state
        .change_urls
        .get(node)
        .map(String::as_str)
        .or_else(|| last_recorded(events, &OPENED, "url"))
    {
        publication.insert("pr_url".into(), json!(url));
    }
    // The commit the work landed as, which is also what a release is joined to
    // this node by. Its *url* is the host's own and nothing records one, so none
    // is served.
    if let Some(sha) = landing_commit(events) {
        publication.insert("commit".into(), json!(sha));
    }
    if let Some(base) = last_recorded(events, &[vcs::MERGE_COMPLETED], "base")
        .or_else(|| last_recorded(events, &[vcs::SESSION_OPENED, vcs::CHANGE_OPENED], "base"))
    {
        publication.insert("base_branch".into(), json!(base));
    }
    Some(Value::Object(publication))
}

/// The publication and verification evidence each node left behind.
fn node_details(view: &Run<'_>) -> Value {
    let mut details: Map<String, Value> = Map::new();
    let mut nodes: BTreeSet<&str> = view
        .whole
        .state
        .branches
        .keys()
        .map(String::as_str)
        .collect::<BTreeSet<_>>();
    nodes.extend(
        view.events
            .iter()
            .filter(|event| event.artifacts.iter().any(is_evidence) || event.source == Source::Vcs)
            .filter_map(|event| event.labels.node.as_deref()),
    );
    for node in nodes {
        let mine: Vec<&Envelope> = view
            .events
            .iter()
            .filter(|event| event.labels.node.as_deref() == Some(node))
            .collect();
        let records: Vec<Value> = evidence(view, node)
            .into_iter()
            .map(|record| {
                json!({
                    "ok": record.ok,
                    "output_tail": record.output_tail,
                    "artifact_id": record.artifact,
                })
            })
            .collect();
        let mut verification = Map::new();
        let checks = observed_checks(&mine);
        let required: Vec<&Value> = checks
            .iter()
            .filter(|check| check["required"] == json!(true))
            .collect();
        if !required.is_empty() {
            verification.insert(
                "required_checks".into(),
                json!(required
                    .iter()
                    .map(|check| &check["name"])
                    .collect::<Vec<_>>()),
            );
        }
        // Recorded rather than defaulted: the hook leaves one trace, a gate
        // verdict under the command `onevcs` writes for it, and a node with no
        // such record says nothing here rather than saying the hook did not run.
        if mine.iter().any(|event| {
            event.source == Source::Vcs
                && event.kind.0 == vcs::GATE_VERDICT
                && event.payload.get("command").and_then(Value::as_str)
                    == Some(vcs::PRE_PUSH_COMMAND)
        }) {
            verification.insert("pre_push_hook".into(), json!(true));
        }
        if !checks.is_empty() {
            verification.insert("checks".into(), Value::Array(checks));
        }
        verification.insert("records".into(), Value::Array(records));
        let mut detail = Map::new();
        detail.insert("verification".into(), Value::Object(verification));
        if let Some(publication) = publication_of(view, node, &mine) {
            detail.insert("publication".into(), publication);
        }
        details.insert(node.to_owned(), Value::Object(detail));
    }
    Value::Object(details)
}

/// Every transcript the merged event store records for the run.
///
/// A conversation is one agent-graph session's relayed envelopes, in order, with
/// what each turn said and spent folded onto the turn it belongs to — out of the
/// settled member's stored report where the run holds one, and out of the
/// session's own records where it does not.
#[must_use]
pub(crate) fn conversations_over(view: &Run<'_>, declared: &DeclaredMembers) -> Vec<Value> {
    conversations_under(
        view,
        &Transcripts::of(view, declared),
        &EventFilter::default(),
    )
}

/// `conversations`, over everything `view` read: the whole merged store.
#[must_use]
pub fn conversations(view: &RunView, declared: &DeclaredMembers) -> Vec<Value> {
    conversations_over(&Run::of(view), declared)
}

/// The transcripts a reader's filter admits, each as the whole session it is.
///
/// A session whose every record the filter excluded is not served at all — an
/// empty transcript would say the session recorded nothing, which is a different
/// fact from "this reading is not about it".
fn conversations_under(
    view: &Run<'_>,
    transcripts: &Transcripts<'_>,
    filter: &EventFilter,
) -> Vec<Value> {
    transcripts
        .sessions
        .iter()
        .flat_map(|session| {
            // The listing the document is narrowed to; what each listed turn
            // *was* is read from the whole, below.
            let events: Vec<&Envelope> = session
                .records
                .iter()
                .copied()
                .filter(|event| filter.allows(event))
                .collect();
            if events.is_empty() {
                return Vec::new();
            }
            let mut served = vec![conversation_document(
                view,
                transcripts.declared,
                &transcripts.judges,
                session,
                &events,
            )];
            served.extend(judge_conversation_of(
                view,
                transcripts.declared,
                &transcripts.judges,
                session,
                &events,
            ));
            served
        })
        .collect()
}

/// Every session of one run, folded once into the rows its transcript serves.
///
/// **One fold, three readings.** The transcript route lists these rows,
/// [`turns_of`] counts them and [`turn_ids`] names the row a plotted record
/// belongs to; folding the same session twice is how the count beside a node, the
/// transcript opened from it and the id the timeline addresses it under come to
/// disagree. It is built once per read of a run, which is also the one place the
/// stored reports are read — a report is a file per settled member, and the
/// listing, the counting and the numbering all need what is in it.
struct Transcripts<'a> {
    sessions: Vec<SessionTranscript<'a>>,
    /// Where each session sits in `sessions`, by its id: a turn-level row looks
    /// its own session up once per row, and a run holds hundreds of sessions.
    by_session: BTreeMap<String, usize>,
    /// The members the run's graphs declared, which is what every session's
    /// `agent_role` is read against: folded beside the transcripts because it is
    /// the other half of what a session *is*, and read once for the same reason
    /// they are.
    declared: &'a DeclaredMembers,
    /// What every session's judge conversation is read from, read once.
    judges: JudgeSources<'a>,
}

/// What every judge reading of one run is taken from, each read at most once per
/// reading however many sessions ask, and grouped by session: the run's pointer
/// file and the members' judge `oneharness-session` records. A run's detail
/// builds every session's judge conversation, so reading either per session
/// made the read quadratic in the run's size: a run of thousands of sessions
/// parsed its pointer file thousands of times and never answered.
struct JudgeSources<'a> {
    view: Run<'a>,
    pointer: OnceCell<Option<onepipeline::verbs::Agents>>,
    /// The pointer file's onejudge calls, as indices into its sessions, by the
    /// worker session their labels name.
    pointed: OnceCell<HashMap<String, Vec<usize>>>,
    /// The members' `oneharness-session` records, by session and the side that ran.
    relayed: OnceCell<HashMap<(String, &'static str), Vec<&'a Envelope>>>,
    /// The `turn-activity` records of each oneharness invocation, by history id.
    activities: OnceCell<HashMap<&'a str, Vec<&'a Envelope>>>,
    /// The same records by the index the invocation numbered each event with.
    numbered: OnceCell<HashMap<&'a str, Vec<(u64, &'a Envelope)>>>,
}

impl<'a> JudgeSources<'a> {
    fn of(view: Run<'a>) -> Self {
        Self {
            view,
            pointer: OnceCell::new(),
            pointed: OnceCell::new(),
            relayed: OnceCell::new(),
            activities: OnceCell::new(),
            numbered: OnceCell::new(),
        }
    }

    /// The run's pointer file, or `None` where it cannot be read.
    fn pointer(&self) -> Option<&onepipeline::verbs::Agents> {
        self.pointer
            .get_or_init(|| onepipeline::verbs::agents(self.view.paths, AgentScope::Run).ok())
            .as_ref()
    }

    /// The pointer file's onejudge calls for `session`, in file order. Only a
    /// call onejudge stamped: without `judge`, `role: judge` may label the
    /// simulated user rather than the verdict judge.
    fn pointed(&self, session: &str) -> Vec<&onepipeline::verbs::AgentSession> {
        let Some(agents) = self.pointer() else {
            return Vec::new();
        };
        let grouped = self.pointed.get_or_init(|| {
            let mut grouped: HashMap<String, Vec<usize>> = HashMap::new();
            for (at, pointed) in agents.sessions.iter().enumerate() {
                let labels = pointed.labels.as_map();
                if labels.get("judge").is_none() {
                    continue;
                }
                if let Some(session) = labels.get("session") {
                    grouped.entry(session.clone()).or_default().push(at);
                }
            }
            grouped
        });
        grouped
            .get(session)
            .map(|at| {
                at.iter()
                    .filter_map(|at| agents.sessions.get(*at))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The member's own `oneharness-session` records for its `side`, in record
    /// order: `{role, turn, history_id}` and the location of each.
    fn relayed(&self, session: &str, side: Party) -> &[&'a Envelope] {
        let view = self.view;
        self.relayed
            .get_or_init(|| {
                let mut grouped: HashMap<(String, &'static str), Vec<&'a Envelope>> =
                    HashMap::new();
                for event in view.events {
                    let Some(side) = event
                        .payload
                        .get(graph::ROLE)
                        .and_then(Value::as_str)
                        .and_then(Party::named)
                    else {
                        continue;
                    };
                    if event.source != Source::Agentgraph
                        || !event.artifacts.iter().any(|artifact| {
                            ReferenceKind::of(&artifact.kind) == ReferenceKind::OneharnessSession
                        })
                    {
                        continue;
                    }
                    let Some(member) = member_label(event) else {
                        continue;
                    };
                    grouped
                        .entry((format!("{}.{member}", event.stream), side.as_str()))
                        .or_default()
                        .push(event);
                }
                grouped
            })
            .get(&(session.to_owned(), side.as_str()))
            .map_or(&[], Vec::as_slice)
    }

    /// When the events of the invocation at `location` happened, by its history file
    /// and the activities the journal relayed from it.
    fn clock(&self, location: &oneagentgraph::event::Transcript) -> calls::Clock {
        let activities = self
            .activities()
            .get(location.history_id.to_string().as_str())
            .map_or(&[][..], Vec::as_slice);
        calls::Clock::of(Some(location.clone()), None, activities, &[])
    }

    fn activities(&self) -> &HashMap<&'a str, Vec<&'a Envelope>> {
        self.activities
            .get_or_init(|| activities_by_invocation(self.view.events))
    }

    /// The events of the invocation `history_id` that any turn of the run relayed.
    fn numbered(&self, history_id: &str) -> &calls::Numbered<'a> {
        self.numbered
            .get_or_init(|| {
                self.activities()
                    .iter()
                    .map(|(id, relayed)| {
                        let mut numbered: Vec<(u64, &'a Envelope)> = relayed
                            .iter()
                            .filter_map(|event| {
                                let index = event.payload.get(graph::INDEX)?.as_u64()?;
                                Some((index, *event))
                            })
                            .collect();
                        numbered.sort_by_key(|(index, _)| *index);
                        (*id, numbered)
                    })
                    .collect()
            })
            .get(history_id)
            .map_or(&[], Vec::as_slice)
    }
}

/// The history id a turn record's `transcript` reference names.
fn referenced_id(event: &Envelope) -> Option<&str> {
    event.payload.get("transcript")?.get("history_id")?.as_str()
}

/// Every `turn-activity` record that names the invocation it was relayed from, by
/// that invocation's history id and in record order.
fn activities_by_invocation(events: &[Envelope]) -> HashMap<&str, Vec<&Envelope>> {
    let mut grouped: HashMap<&str, Vec<&Envelope>> = HashMap::new();
    for event in events {
        if event.kind.0 == graph::TURN_ACTIVITY {
            if let Some(id) = referenced_id(event) {
                grouped.entry(id).or_default().push(event);
            }
        }
    }
    grouped
}

/// One session, with everything any reading of its transcript is taken from.
struct SessionTranscript<'a> {
    /// The label the producer stamped, as the id a reader addresses it by —
    /// validated once, here, so no reading below can serve one a route refuses.
    session: ConversationId,
    /// The node it ran at, and `None` where its records name none this API could
    /// serve a timeline for.
    node: Option<NodeId>,
    /// Every record it relayed, whatever a reader's filter said.
    records: Vec<&'a Envelope>,
    /// What its settled member stored, where the run holds a readable report.
    stored: Option<StoredReport<'a>>,
    /// The rows its transcript serves, in the order it serves them.
    rows: Vec<TranscriptTurn<'a>>,
}

/// One settled member's report, with the settlement that stored it and the turns
/// read out of it.
///
/// The three arrive together or not at all — a report is located through its
/// settlement and its turns are read from the report — so they are one value
/// rather than three fields a reading could find half of.
struct StoredReport<'a> {
    /// The settlement that stored it, which is the only instant the report
    /// itself is stamped by.
    settlement: &'a Envelope,
    report: judge::Report,
    /// The turns it recorded, in the producer's own order.
    turns: Vec<ReportedTurn>,
}

impl<'a> Transcripts<'a> {
    /// Fold every session the run relayed, in the order it first relayed them.
    fn of(view: &Run<'a>, declared: &'a DeclaredMembers) -> Self {
        let mut order: Vec<&'a str> = Vec::new();
        let mut grouped: BTreeMap<&'a str, Vec<&'a Envelope>> = BTreeMap::new();
        for event in view.events {
            if event.source != Source::Agentgraph {
                continue;
            }
            let Some(session) = session_label(event) else {
                continue;
            };
            if !grouped.contains_key(session) {
                order.push(session);
            }
            grouped.entry(session).or_default().push(event);
        }
        let sessions: Vec<SessionTranscript<'a>> = order
            .into_iter()
            .filter_map(|session| {
                // Validated once here rather than at each reading: `session_label`
                // admits only what the conversation route resolves, and this is
                // the value every id, count and reference below is spelled from.
                let session_id = ConversationId::try_from(session).ok()?;
                let records = grouped.remove(session).unwrap_or_default();
                // Read once, used three times over: the report is a source of
                // this transcript's turns, it fills each of them, and it is the
                // whole of the judge conversation beside them.
                let stored = settlement_of(view, session).and_then(|settlement| {
                    let report = read_report(view, settlement)?;
                    let turns = reported_turns(&report);
                    Some(StoredReport {
                        settlement,
                        report,
                        turns,
                    })
                });
                // The report's presence, not its contents, is what decides which
                // reading a session gets.
                let rows = transcript_turns(
                    &records,
                    stored.as_ref().map(|stored| stored.turns.as_slice()),
                );
                Some(SessionTranscript {
                    session: session_id,
                    node: records
                        .first()
                        .and_then(|event| event.labels.node.as_deref())
                        .and_then(|node| NodeId::try_from(node).ok()),
                    records,
                    stored,
                    rows,
                })
            })
            .collect();
        let by_session = sessions
            .iter()
            .enumerate()
            .map(|(at, folded): (usize, &SessionTranscript<'a>)| {
                (folded.session.as_str().to_owned(), at)
            })
            .collect();
        Self {
            sessions,
            by_session,
            declared,
            judges: JudgeSources::of(*view),
        }
    }

    fn session(&self, session: &str) -> Option<&SessionTranscript<'a>> {
        self.sessions.get(*self.by_session.get(session)?)
    }
}

/// One row of a session's transcript, named for which account of the turn the
/// run holds.
///
/// The three variants are the three that exist, so a row with no account at all —
/// or a report-held turn with no place in the report — cannot be built.
enum TranscriptTurn<'a> {
    /// The journal's account alone: a turn no readable report says anything
    /// about, including a record that numbers no turn.
    Relayed {
        number: Option<u64>,
        turn: RelayedTurn<'a>,
    },
    /// Both accounts of one turn, joined on the producer's own number.
    Joined {
        number: u64,
        turn: RelayedTurn<'a>,
        /// Where the report's account of it sits among the report's turns.
        at: usize,
    },
    /// The report's account alone: a turn no record of the run ever named.
    Reported { number: u64, at: usize },
}

impl<'a> TranscriptTurn<'a> {
    /// The producer's own number for this turn, absent only for a relayed record
    /// that names none.
    fn number(&self) -> Option<u64> {
        match self {
            Self::Relayed { number, .. } => *number,
            Self::Joined { number, .. } | Self::Reported { number, .. } => Some(*number),
        }
    }

    /// What the journal relayed for this turn, and `None` for a row the report
    /// alone holds.
    fn relayed(&self) -> Option<&RelayedTurn<'a>> {
        match self {
            Self::Relayed { turn, .. } | Self::Joined { turn, .. } => Some(turn),
            Self::Reported { .. } => None,
        }
    }

    /// Where the report's account of this turn sits among the report's turns, and
    /// `None` for a row no report describes.
    fn reported(&self) -> Option<usize> {
        match self {
            Self::Relayed { .. } => None,
            Self::Joined { at, .. } | Self::Reported { at, .. } => Some(*at),
        }
    }

    /// The records that describe this row, and none at all for a row the report
    /// alone holds.
    fn records(&self) -> impl Iterator<Item = &'a Envelope> + '_ {
        self.relayed().into_iter().flat_map(RelayedTurn::records)
    }
}

/// The rows one session's transcript serves, in the order it serves them.
///
/// With no readable report, the session's own agent-side records are the whole
/// reading, in the order the journal relayed them. With one, the report is the
/// set of turns: every turn it recorded is a row, ordered by the producer's
/// 1-based number and joined to the relayed record that names that number — and
/// a record naming no turn is not one. `src/AGENTS.md` holds why each half is
/// that way.
///
/// The number is enough to join on **because [`relayed_turns`] has already
/// dropped the other party's records**: the two sides of a two-party member
/// number their turns independently, so joining the report by the number alone
/// over both sides matched each of the report's turns twice and served the
/// agent's prompt and reply on the supervisor's row as well as its own.
fn transcript_turns<'a>(
    records: &[&'a Envelope],
    reported: Option<&[ReportedTurn]>,
) -> Vec<TranscriptTurn<'a>> {
    let relayed = relayed_turns(records);
    let Some(reported) = reported else {
        return relayed
            .into_iter()
            .map(|turn| TranscriptTurn::Relayed {
                number: turn.numbered(),
                turn,
            })
            .collect();
    };
    let mut rows: Vec<TranscriptTurn<'a>> = Vec::new();
    for turn in relayed {
        let Some(number) = turn.numbered() else {
            continue;
        };
        rows.push(match reported_index(reported, number) {
            Some(at) => TranscriptTurn::Joined { number, turn, at },
            None => TranscriptTurn::Relayed {
                number: Some(number),
                turn,
            },
        });
    }
    // A turn the journal numbered is already a row; what is left is every turn
    // the report holds and no record of the run ever named.
    let claimed: BTreeSet<u64> = rows.iter().filter_map(TranscriptTurn::number).collect();
    for index in 0..reported.len() {
        let Ok(number) = u64::try_from(index + 1) else {
            continue;
        };
        if claimed.contains(&number) {
            continue;
        }
        rows.push(TranscriptTurn::Reported { number, at: index });
    }
    // Stable, so two rows a producer numbered the same — one party's turn and
    // the other's — keep the order the journal relayed them in.
    rows.sort_by_key(TranscriptTurn::number);
    rows
}

/// One turn as the settled member's stored report recorded it.
///
/// A turn is a prompt and the reply to it: the report's transcript alternates a
/// simulated user's message with the agent's, and its 1-based position is the
/// counter `telemetry.sessions` and `telemetry.attribution` both key on.
struct ReportedTurn {
    user: String,
    assistant: Option<String>,
    tools: Vec<Value>,
    words: Words,
}

/// The settlement one session's member left, by the `{stream}.{member}` id that
/// spells the session.
///
/// Returned rather than consumed here because it is also the moment the report
/// was written, which is the only stamp [`judge_conclusion`] can carry.
fn settlement_of<'a>(view: &Run<'a>, session: &str) -> Option<&'a Envelope> {
    view.events
        .iter()
        .find(|event| event.kind.0 == graph::MEMBER_SETTLED && spells_session(event, session))
}

/// Whether one relayed record belongs to `session` by the rule a session id is
/// minted by, `{stream}.{member}` — the join for every record that carries no
/// `session` label of its own.
fn spells_session(event: &Envelope, session: &str) -> bool {
    event.source == Source::Agentgraph
        && member_label(event).is_some_and(|member| format!("{}.{member}", event.stream) == session)
}

/// Each judge's decision on one session's agent turns, keyed by the turn number
/// they judged.
///
/// From the stored report where the run holds one, and from the session's own
/// [`graph::JUDGE_DECIDED`] records where it does not — the precedence every
/// other field of a row keeps, for the same reason. A report's entries are
/// `onejudge`'s own `JudgeDecision`, serialized by that library's derives; a
/// relayed record is read field by field, and one missing any of the four words
/// is not a decision this crate can state, so it is dropped rather than served
/// with a hole. Either way the order is the one recorded, which is the panel's.
fn judge_decisions(
    view: &Run<'_>,
    session: &str,
    report: Option<&judge::Report>,
) -> BTreeMap<u64, Vec<Value>> {
    let mut decided: BTreeMap<u64, Vec<Value>> = BTreeMap::new();
    if let Some(report) = report {
        for judged in &report.judge_decisions {
            let Ok(turn) = u64::try_from(judged.turn) else {
                continue;
            };
            decided.entry(turn).or_default().extend(
                judged
                    .decisions
                    .iter()
                    .filter_map(|decision| serde_json::to_value(decision).ok()),
            );
        }
        return decided;
    }
    let relayed = view
        .events
        .iter()
        .filter(|event| event.kind.0 == graph::JUDGE_DECIDED && spells_session(event, session));
    for event in relayed {
        let word = |key: &str| event.payload.get(key).and_then(Value::as_str);
        let (Some(turn), Some(judge), Some(kind), Some(decision), Some(reason)) = (
            event.payload.get(graph::TURN).and_then(Value::as_u64),
            word(graph::JUDGE),
            word(graph::KIND),
            word(graph::DECISION),
            word(graph::REASON),
        ) else {
            continue;
        };
        decided.entry(turn).or_default().push(json!({
            "judge": judge,
            "kind": kind,
            "decision": decision,
            "reason": reason,
        }));
    }
    decided
}

/// The report one settlement stored, refused unless the contract it was written
/// under is one this binary links and the bounds it carries are ones this crate
/// can order.
///
/// **Do not tighten this to equality.** onejudge bumps its version for an added
/// field, so every report stored before this binary was built is older than it
/// and reads perfectly well; only a document *ahead* of the linked contract may
/// mean something else by the fields the two share.
///
/// This is the trust boundary for a report: another process wrote it, and every
/// reading below takes what it says as fact. So the values are checked here and
/// nowhere else — a caller holding a `judge::Report` is holding one whose stamps
/// parse.
fn read_report(view: &Run<'_>, settlement: &Envelope) -> Option<judge::Report> {
    let bytes = fs::read(report_path(view, settlement)).ok()?;
    let report: judge::Report = serde_json::from_slice(&bytes).ok()?;
    (report.schema_version <= judge::SCHEMA_VERSION && well_stamped(&report)).then_some(report)
}

/// Whether every bound a report's session rows carry is a stamp this crate can
/// order.
///
/// The version above vouches for the document's *shape* and for nothing in it: a
/// `SessionLink`'s bounds are `String`s in onejudge's contract, so a report that
/// deserializes and versions cleanly can still spell an instant as anything at
/// all. This crate serves them as a turn's `startedAt`, `finishedAt` and
/// `timestamp`, and folds them into the interval the judge's lane is drawn over
/// — so a value that is not a timestamp becomes a duration no client can compute
/// and an ordering it renders wrong, which is worse than the absence the wire
/// already has a spelling for.
///
/// Refused whole rather than row by row, and for both sides' rows rather than the
/// ones a given reading happens to join: the rows are one document written by one
/// process, and a report half of whose clock is unreadable is not a clock. An
/// unobserved finish is `null` here and stays a readable report — that is the
/// contract's own way of saying a bound was never seen, and not a malformed one.
fn well_stamped(report: &judge::Report) -> bool {
    let Some(telemetry) = report.telemetry.as_ref() else {
        return true;
    };
    telemetry.sessions.iter().all(|link| {
        millis_of(&link.started_at).is_some()
            && link
                .finished_at
                .as_deref()
                .is_none_or(|finished| millis_of(finished).is_some())
    })
}

/// The turns one report's transcript recorded, in the producer's own order.
///
/// Keyed on the user's messages rather than the agent's, so a prompt whose reply
/// never came is still a turn — with the prompt it gave and no reply — instead of
/// vanishing from the transcript. A `system` message is neither party's turn and
/// opens none.
fn reported_turns(report: &judge::Report) -> Vec<ReportedTurn> {
    let mut turns: Vec<ReportedTurn> = Vec::new();
    for message in &report.transcript.messages {
        match message.role {
            judge::Role::User => {
                let mut words = Words::default();
                turns.push(ReportedTurn {
                    user: message.content.clone(),
                    assistant: None,
                    tools: reported_tools(message, &mut words),
                    words,
                });
            }
            judge::Role::Assistant => {
                // A reply with no prompt before it is still the agent's turn; it
                // opens one rather than joining the turn before it, which was
                // answered already.
                let open = match turns.last_mut() {
                    Some(open) if open.assistant.is_none() => open,
                    _ => {
                        turns.push(ReportedTurn {
                            user: String::new(),
                            assistant: None,
                            tools: Vec::new(),
                            words: Words::default(),
                        });
                        turns.last_mut().expect("the turn just pushed")
                    }
                };
                open.assistant = Some(message.content.clone());
                let tools = reported_tools(message, &mut open.words);
                open.tools.extend(tools);
            }
            judge::Role::System => {}
        }
    }
    turns
}

/// Where the report's account of one numbered turn sits among the turns it
/// recorded, and `None` where it recorded none for that number.
///
/// The producer's counter is 1-based and the report's turns are in its order, so
/// the number is the position — which is the join `docs/contract.md` states, and
/// the reason a turn the journal numbered can be read out of a report that never
/// mentions the journal.
fn reported_index(turns: &[ReportedTurn], turn: u64) -> Option<usize> {
    let index = usize::try_from(turn).ok()?.checked_sub(1)?;
    (index < turns.len()).then_some(index)
}

/// The invocation one turn actually ran, out of the chain of identities its
/// attribution records.
///
/// This is where a turn's own usage and a turn's own elapsed time are, for either
/// side — the report's top-level `usage` is the whole dispatch's total over both
/// of them. The candidates beside the one that ran are identities the chain fell
/// through, and none of them happened.
fn ran_candidate<'r>(
    report: &'r judge::Report,
    role: judge::TelemetryRole,
    turn: u32,
    judge: Option<&str>,
) -> Option<&'r judge::CandidateAttempt> {
    attributed(report, role, turn, judge)?
        .candidates
        .iter()
        .find(|candidate| candidate.ran)
}

/// A turn's `unknown` map with the chain of identities its invocation was
/// attributed to added, where the report attributes one.
///
/// Served whole and verbatim — `onejudge`'s own `HarnessAttribution`, by that
/// library's own derives — on the field this wire already carries a producer's
/// records on. The turn's `harness`, `model`, `status` and `failureKind` are
/// read off the candidate that **ran**, and a chain that fell through before it
/// is a fact those fields cannot carry: the identity that refused, the reason
/// it fell through and the kind oneharness classified are on the candidates
/// and the `fell_through` entries beside it and nowhere else. A model the
/// harness refused to run a turn under — `model_mismatch` on the candidate, and
/// `model-mismatch` as the fall-through's reason — is exactly that fact, and it
/// reaches a reader here or not at all. Nothing is restated: the words are the
/// linked contract's, serialized by it.
fn with_attribution(
    mut unknown: Map<String, Value>,
    entry: Option<&judge::HarnessAttribution>,
) -> Map<String, Value> {
    if let Some(chain) = entry.and_then(|entry| serde_json::to_value(entry).ok()) {
        unknown.insert("attribution".into(), chain);
    }
    unknown
}

/// The chain of identities one side's `turn` invocation recorded, or `None` where
/// the report attributes none to it.
///
/// The role is asked for rather than assumed: a report's `telemetry` keys both
/// its sessions and its attribution on the *pair* of a side and a turn number,
/// and the two sides number their turns independently — so a lookup by index
/// alone reads one side's invocation as the other's.
///
/// **And the judge is asked for too.** A stacked panel runs every judge on the
/// same supervisor turn, so its invocations share a side and a number and differ
/// only by the `judge` label onejudge stamps on each — a lookup by the pair alone
/// hands every judge the first judge's model, usage and chain. The label is
/// absent on the agent's records and on a panel of one, and absent matches absent.
fn attributed<'r>(
    report: &'r judge::Report,
    role: judge::TelemetryRole,
    turn: u32,
    judge: Option<&str>,
) -> Option<&'r judge::HarnessAttribution> {
    report
        .telemetry
        .as_ref()?
        .attribution
        .iter()
        .find(|attribution| {
            attribution.role == role
                && attribution.turn_index == turn
                && attribution.judge.as_deref() == judge
        })
}

/// The wall-clock bounds one **agent** turn's invocation was observed between.
///
/// Held to `role: agent` deliberately and not as a formality: a `SessionLink` is
/// recorded only for an invocation that reported both a session id and a start,
/// and a start comes from a provider-measured telemetry the judge side of this
/// host reports and the agent side does not. So the rows a report really holds
/// are the judge's, and matching an agent turn by its index alone would put the
/// judge's clock on the agent's turn. A turn with no row of its own is served
/// both bounds absent, which is what the report says about it.
fn agent_session(report: &judge::Report, turn: u64) -> Option<&judge::SessionLink> {
    let turn = u32::try_from(turn).ok()?;
    report
        .telemetry
        .as_ref()?
        .sessions
        .iter()
        .find(|link| link.role == judge::TelemetryRole::Agent && link.turn_index == turn)
}

/// Whether a tool event's kind is one of the agent's own words rather than
/// something it did: [`graph::MESSAGE`] or [`graph::REASONING`].
fn is_words(kind: &str) -> bool {
    kind == graph::MESSAGE || kind == graph::REASONING
}

/// What the agent said and reasoned inside one turn, each at the index the
/// producer published it under.
///
/// A harness streams these under a tool event's kind, so a reader who took every
/// event as a tool would show the agent's narration as calls with no name. They
/// are served as the turn's `agentEvents` instead, beside its tools and numbered
/// on the same index, so a reader interleaves the two in the order they
/// happened: folded into one string, every word read as if said before or after
/// every call. A turn that published neither is served as it was before either
/// word existed.
#[derive(Default, Clone)]
struct Words {
    events: Vec<AgentEvent>,
}

/// One of the agent's own words: a `message` or a `reasoning`, at the index its
/// producer numbered it with among the turn's tool events.
#[derive(Clone)]
struct AgentEvent {
    index: u64,
    kind: &'static str,
    text: String,
    /// When it was said, as far as any record places it.
    span: calls::Span,
}

impl Words {
    /// The words among one turn's relayed `turn-activity` summaries, each read
    /// whole through [`transcript::read`] — `reads` is that reading of
    /// `summaries`, position for position. A summary with no recorded index is
    /// placed at its position, as a tool call with none is.
    /// `when` places a word by the summary that relayed it.
    fn of(
        summaries: &[&Envelope],
        reads: &[Option<transcript::Read>],
        when: impl Fn(&Envelope, u64) -> calls::Span,
    ) -> Self {
        let mut words = Self::default();
        for (position, (event, read)) in (0_u64..).zip(summaries.iter().zip(reads)) {
            if let Some(kind) = event.payload.get(graph::KIND).and_then(Value::as_str) {
                let said = read.as_ref().map(transcript::Read::words);
                let index = event
                    .payload
                    .get(graph::INDEX)
                    .and_then(Value::as_u64)
                    .unwrap_or(position);
                words.took(kind, said.as_deref(), index, || when(event, index));
            }
        }
        words
    }

    /// The words one oneharness invocation recorded, read whole out of its
    /// history file, each at the index the file numbers it with.
    fn recorded(session: &transcript::Session) -> Self {
        let mut words = Self::default();
        for (index, event) in &session.events {
            if let Some(text) = event.text() {
                if transcript::tool_kind(text).is_none() && event.change().is_none() {
                    words.took(
                        transcript::words_kind(text),
                        Some(&event.words()),
                        *index,
                        calls::Span::default,
                    );
                }
            }
        }
        words
    }

    /// Keeps `text` if `kind` is one of the agent's words, and says whether it
    /// was — so a caller walking tool events drops exactly what this kept. Words
    /// with no text are still words, and are dropped rather than served as a call.
    fn took(
        &mut self,
        kind: &str,
        text: Option<&str>,
        index: u64,
        when: impl FnOnce() -> calls::Span,
    ) -> bool {
        let kind = match kind {
            graph::MESSAGE => graph::MESSAGE,
            graph::REASONING => graph::REASONING,
            _ => return false,
        };
        if let Some(text) = text.filter(|text| !text.is_empty()) {
            self.events.push(AgentEvent {
                index,
                kind,
                text: text.to_owned(),
                span: when(),
            });
        }
        true
    }

    fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    /// The same words, each placed when `said` places its index.
    fn placed(mut self, said: impl Fn(u64) -> calls::Span) -> Self {
        for event in &mut self.events {
            event.span = said(event.index);
        }
        self
    }

    /// The turn's `agentEvents` in index order, or `None` where it published
    /// none — which omits the field, so such a turn reads as it always did — and
    /// when the reply it closed with was said, where that is one of its words.
    ///
    /// The reply a turn closed with is its `assistant`, read after every event. A
    /// harness streams a final answer it also returns as its last message, so
    /// that message is left out here where nothing the turn recorded follows it,
    /// rather than shown twice.
    fn agent_events(
        &self,
        reply: Option<&str>,
        tools: &[Value],
    ) -> (Option<Value>, Option<String>) {
        let mut events: Vec<&AgentEvent> = self.events.iter().collect();
        events.sort_by_key(|event| event.index);
        let last_tool = tools
            .iter()
            .filter_map(|tool| tool.get("index").and_then(Value::as_u64))
            .max();
        let mut replied = None;
        if events.last().is_some_and(|last| {
            last.kind == graph::MESSAGE
                && reply == Some(last.text.as_str())
                && last_tool.is_none_or(|tool| tool < last.index)
        }) {
            replied = events
                .pop()
                .and_then(|last| last.span.finished.clone().or(last.span.started.clone()));
        }
        let served = (!events.is_empty()).then(|| {
            Value::Array(
                events
                    .into_iter()
                    .map(|event| {
                        let mut served = json!({
                            "index": event.index,
                            "kind": event.kind,
                            "text": event.text,
                        });
                        if let Some(started) = &event.span.started {
                            served["startedAt"] = json!(started);
                        }
                        if let Some(finished) = &event.span.finished {
                            served["finishedAt"] = json!(finished);
                        }
                        served
                    })
                    .collect(),
            )
        });
        (served, replied)
    }
}

/// One tool call a turn published, carrying the observation that answered it.
///
/// `turn-activity` is streamed from inside a turn: a call carries the tool's kind
/// and name and a bounded summary of what it was given, and the observation that
/// answers it is a record of its own, carrying the output and naming no tool.
/// This folds the second onto the first, so a reader of a turn still running sees
/// what its calls came back with. Which observation answers which call is
/// [`calls::relayed`]'s; one that answers no call this turn published is an entry
/// of its own rather than dropped: it is a thing the run recorded, and nothing else
/// may hold it yet.
fn live_tool(
    call: &calls::Relayed,
    summaries: &[&Envelope],
    ran: usize,
    read: &dyn Fn(usize) -> Option<transcript::Read>,
) -> calls::Entry {
    let at = call.anchor();
    let event = summaries[at];
    let field = |name: &str| event.payload.get(name).and_then(Value::as_str);
    // What a record holds, read whole: the call's input as the harness recorded it
    // and what the tool returned, or — for a reference that resolved to nothing —
    // the line saying so, in the output's place.
    let whole = |read: Option<&transcript::Read>| match read {
        Some(read) => match read.tool() {
            Some((input, output)) => (input.unwrap_or(Value::Null), json!(output)),
            None => (Value::Null, json!(read.words())),
        },
        None => (Value::Null, Value::Null),
    };
    // The recorder's own flags, served only on a copy it cut that nothing
    // whole could be found for — never on text read out of a history file.
    let cut = |read: Option<&transcript::Read>, event: &Envelope, flag: &str| {
        read.is_some_and(transcript::Read::cut) && truthy(event, flag)
    };
    let own = read(at);
    let (input, mut output) = whole(own.as_ref());
    let own_output = own
        .as_ref()
        .and_then(transcript::Read::tool)
        .is_some_and(|(_, output)| output.is_some());
    let mut output_cut = cut(own.as_ref(), event, graph::OUTPUT_TRUNCATED);
    let answer = call.answer().map(|at| {
        let observed = read(at);
        output = whole(observed.as_ref()).1;
        output_cut |= cut(observed.as_ref(), summaries[at], graph::OUTPUT_TRUNCATED);
        calls::index_of(summaries[at], at)
    });
    let mut entry = json!({
        "index": calls::index_of(event, at),
        "kind": field(graph::KIND).unwrap_or_default(),
        "name": field(graph::NAME),
        "input": input,
        "output": output,
    });
    if let Some(identity) = field(graph::TOOL_CALL_ID) {
        entry["toolCallId"] = json!(identity);
    }
    if output_cut {
        entry[graph::OUTPUT_TRUNCATED] = json!(true);
    }
    if cut(own.as_ref(), event, graph::TRUNCATED) {
        entry[INPUT_TRUNCATED] = json!(true);
    }
    calls::Entry::journalled(entry, ran, own_output, answer)
}

/// Whether the recorder cut a call's input summary, on a copy nothing whole could
/// be found for: the producer's own `truncated`, which on an activity is about
/// its `detail`, served beside the `input` that detail became.
const INPUT_TRUNCATED: &str = "input_truncated";

/// Which unanswered call one observation answers, as a position in `open`.
///
/// The two joins the producer offers, in the order it offers them: the harness's
/// own identity for the call, and — where neither side carries one — the ordering
/// index it recorded, which makes the answer the last call published before this
/// observation. `None` where the turn published no call this can be said to
/// answer.
fn answered(
    open: &[(usize, Option<String>, Option<u64>)],
    identity: Option<&str>,
    recorded: Option<u64>,
) -> Option<usize> {
    if let Some(identity) = identity {
        return open
            .iter()
            .position(|(_, call, _)| call.as_deref() == Some(identity));
    }
    let recorded = recorded?;
    open.iter()
        .enumerate()
        .rfind(|(_, (_, call, index))| call.is_none() && index.is_some_and(|at| at < recorded))
        .map(|(at, _)| at)
}

/// One bound a record stamped, and `None` unless it is an instant this crate can
/// order.
///
/// The trust boundary a live turn's clock crosses: these values are another
/// process's bytes, they are served as a turn's `startedAt` and `finishedAt` and
/// folded into its elapsed time, and a value that is not a timestamp would be a
/// duration no client can compute and an ordering it renders wrong. Held to the
/// same rule a stored report's bounds are held to — served absent, which is what
/// the wire already spells for a bound nobody observed.
fn instant<'a>(event: &'a Envelope, field: &str) -> Option<&'a str> {
    event
        .payload
        .get(field)
        .and_then(Value::as_str)
        .filter(|stamp| millis_of(stamp).is_some())
}

/// Whether one record flagged a field of its own true.
///
/// The producer omits every one of these flags rather than writing a `false`, so
/// an absent flag and a `false` one say the same thing and both read as "not
/// cut".
fn truthy(event: &Envelope, field: &str) -> bool {
    event.payload.get(field).and_then(Value::as_bool) == Some(true)
}

/// The tool calls and results one reported turn recorded, in the report's own
/// numbering.
///
/// `output` is `null` for a call rather than empty: the trace exposed no
/// observation for it, and a `tool_result` beside it is where the observation
/// is. `name` is `null` on a result for the same reason — that is what the
/// producing library records, and a result renamed after its call would claim a
/// pairing this crate did not read.
fn reported_tools(message: &judge::Message, words: &mut Words) -> Vec<Value> {
    message
        .events
        .iter()
        // A change is one of the turn's `fileChanges`, read out of its history.
        .filter(|event| event.kind != oneharness_core::domain::file_changes::KIND)
        .filter(|event| {
            !words.took(
                &event.kind,
                event.output.as_deref(),
                u64::try_from(event.index).unwrap_or(u64::MAX),
                calls::Span::default,
            )
        })
        .map(|event| {
            let mut entry = json!({
                "index": event.index,
                "kind": event.kind,
                "name": event.name,
                "input": event.input,
                "output": event.output,
            });
            if let Some(identity) = &event.tool_call_id {
                entry["toolCallId"] = json!(identity);
            }
            entry
        })
        .collect()
}

/// The usage figures one relayed record carries, in the wire's own spelling.
///
/// What they are an account *of* is the producer's answer and not this crate's.
/// The producer that corrected what a live turn publishes carries one turn's own
/// accounting on the `turn-completed` that closed it, keyed by the turn number
/// and the party beside it; the producer before it copied a settling member's
/// usage verbatim out of its report, so what reached the journal was the whole
/// dispatch's total over both sides. Either way this is served only where the
/// report's attribution says nothing about the turn — the journal's account is
/// then all the run holds.
///
/// A figure the provider never reported is `null` rather than a zero, which is
/// the difference between a turn nothing measured and a turn that cost nothing.
fn relayed_usage(event: &Envelope) -> Value {
    let Some(usage) = event
        .payload
        .get(graph::USAGE)
        .filter(|usage| usage.is_object())
    else {
        return Value::Object(Map::new());
    };
    let count = |key: &str| usage.get(key).and_then(Value::as_u64);
    json!({
        "inputTokens": count(graph::INPUT_TOKENS),
        "outputTokens": count(graph::OUTPUT_TOKENS),
        "cacheReadTokens": count(graph::CACHE_READ_TOKENS),
        "cacheWriteTokens": count(graph::CACHE_WRITE_TOKENS),
        "costUsd": usage.get(graph::COST_USD).and_then(Value::as_f64),
    })
}

/// What one *turn* consumed, as the invocation that ran it reported it.
///
/// The same five figures [`relayed_usage`] reads off a record, from the one place
/// they are recorded per turn rather than per dispatch: a report's own `usage` is
/// that dispatch's total, and serving it on a turn would repeat one total on
/// every one of them.
fn candidate_usage(usage: Option<&judge::Usage>) -> Value {
    let Some(usage) = usage else {
        return Value::Object(Map::new());
    };
    json!({
        "inputTokens": usage.input_tokens,
        "outputTokens": usage.output_tokens,
        "cacheReadTokens": usage.cache_read_tokens,
        "cacheWriteTokens": usage.cache_write_tokens,
        "costUsd": usage.cost_usd,
    })
}

/// One turn of a session as its own journal records describe it.
///
/// **Two records describe one turn, not two.** The corrected producer opens a
/// turn and closes it, keyed by the same pair, and serving a row for each hands a
/// reader one turn twice — the same instruction, the same reply, and the same
/// interval drawn as two spans lying over each other, which is a plot nothing can
/// be hovered or opened on. So the pair is grouped here and the turn is served
/// once, whichever of its records the run holds.
struct RelayedTurn<'a> {
    /// The record the journal opened this turn with: its `turn-started`, or the
    /// `turn-completed` where no start ever reached the journal.
    opened: &'a Envelope,
    /// The `turn-completed` that closed it, and `None` for a turn still running —
    /// which serves its usage and its end bound absent, because a turn nothing has
    /// measured yet is not a turn that measured zero.
    completed: Option<&'a Envelope>,
    /// The `turn-activity` summaries published from inside it.
    summaries: Vec<&'a Envelope>,
}

impl<'a> RelayedTurn<'a> {
    /// The state the run last recorded this turn in, which is the kind of the
    /// last of its records to reach the journal.
    fn status(&self) -> &'a str {
        self.completed.unwrap_or(self.opened).kind.0.as_str()
    }

    /// The producer's own number for this turn, from whichever of its records
    /// carries one.
    fn numbered(&self) -> Option<u64> {
        self.records()
            .find_map(|event| event.payload.get(graph::TURN).and_then(Value::as_u64))
    }

    /// The pair this turn is keyed by, or `None` where neither of its records
    /// names one — see [`turn_key`] for why half a key joins nothing.
    fn key(&self) -> Option<(u64, String)> {
        self.records().find_map(turn_key)
    }

    /// One field, from whichever of this turn's records carries it.
    fn field(&self, name: &str) -> Option<&'a str> {
        self.records()
            .find_map(|event| event.payload.get(name).and_then(Value::as_str))
    }

    /// The records that describe this turn, the one that opened it first.
    fn records(&self) -> impl Iterator<Item = &'a Envelope> {
        std::iter::once(self.opened).chain(self.completed)
    }
}

/// The turns one session relayed, each with the tool summaries published from
/// inside it.
///
/// `oneagentgraph` opens a turn *before* its activities and streams each summary
/// live, so a summary belongs to the turn record that precedes it — carrying one
/// on the next record instead put every journal-derived turn's tools one turn
/// late. A redirection is published from inside a turn too and is skipped for the
/// reason [`is_turn_record`] skips it, and it must be skipped in *both*, because
/// a turn's id is its position in this list and the timeline numbers the same
/// session by the same rule.
///
/// Summaries relayed before the session relayed any turn join the first turn it
/// does relay: they were published from inside a turn whose start never reached
/// the journal, and dropping them would lose the only record of it.
///
/// **Only the agent's own turns are rows of this transcript.** A two-party member
/// relays both sides, and the supervisor's records are its own invocation: what
/// it was *asked* is the reply it is answering and what it *said* is the next
/// instruction, so serving one as a row put the agent's reply on the user side of
/// a row of its own and doubled every count folded off this list. Its words reach
/// a reader where they belong — as the `user` of the agent turn they opened — and
/// a summary published from inside it is dropped rather than folded onto the
/// agent turn before it, which would bill one party's tools to the other. See
/// [`agent_turn`] for why a record naming no party is the agent's.
fn relayed_turns<'a>(events: &[&'a Envelope]) -> Vec<RelayedTurn<'a>> {
    let mut turns: Vec<RelayedTurn<'a>> = Vec::new();
    let mut open: Vec<&'a Envelope> = Vec::new();
    // The turn record a summary arriving now was published from inside, which is
    // the last one the producer relayed — and `None` until it has relayed any, so
    // a summary that arrived before the session's first turn record still joins
    // it. Kept as the record rather than as a flag read off it, because it is
    // what says *whose* turn the summary was published from.
    let mut published_from: Option<&'a Envelope> = None;
    for event in events.iter().copied() {
        if event.kind.0 == graph::TURN_ACTIVITY {
            // The supervisor's own tool calls are not the agent's turn's, and
            // there is no row of its own for them to land on.
            if published_from.is_none_or(agent_turn) {
                open.push(event);
            }
            continue;
        }
        if !is_turn_record(event) {
            continue;
        }
        // Flushed on every turn record, the other party's included: the summaries
        // held here were published from inside the turn before this one, and
        // holding them across a supervisor's turn would land them one turn late.
        if let Some(turn) = turns.last_mut() {
            turn.summaries.append(&mut open);
        }
        published_from = Some(event);
        if !agent_turn(event) {
            continue;
        }
        match closes(&turns, event) {
            Some(at) => turns[at].completed = Some(event),
            None => turns.push(RelayedTurn {
                opened: event,
                completed: None,
                summaries: std::mem::take(&mut open),
            }),
        }
    }
    if let Some(turn) = turns.last_mut() {
        turn.summaries.append(&mut open);
    }
    turns
}

/// Which turn already relayed a record closes, as a position in `turns`.
///
/// **The producer's own join and nothing else**: the pair of the turn number and
/// the party, which is what tells the supervisor's third turn from the agent's.
/// The producer that predates that pair publishes one `turn-completed` per
/// *dispatch* rather than per turn — it is emitted beside the settlement, and the
/// usage on it is the member's whole total — so a record carrying no pair closes
/// nothing and is served as the record it is, exactly as it always has been.
/// Guessing by proximity there would hand one turn a bill for all of them.
///
/// `None` for a `turn-completed` whose start never reached the journal too, which
/// makes it a turn of its own: a member that died mid-turn still had the turn.
fn closes(turns: &[RelayedTurn<'_>], event: &Envelope) -> Option<usize> {
    if event.kind.0 != graph::TURN_COMPLETED {
        return None;
    }
    let key = turn_key(event)?;
    turns.iter().rposition(|turn| {
        turn.opened.kind.0 == graph::TURN_STARTED
            && turn.completed.is_none()
            && turn.key().as_ref() == Some(&key)
    })
}

/// What one session's own journal records say about one turn of it.
///
/// The live half of a transcript: a dispatch that is still running has no stored
/// report and a dispatch whose member died never writes one, so for both of them
/// these records are the whole of what any reader can be shown — the instruction
/// the turn is answering, the reply it has produced, and that turn's own cost and
/// bounds.
struct LiveTurn<'a> {
    /// `turn-started`: the message this turn answers, and when it began.
    started: Option<&'a Envelope>,
    /// `turn-completed`: what the turn consumed, and the interval it ran over.
    completed: Option<&'a Envelope>,
    /// The `turn-message` records this party published for this turn.
    said: Vec<&'a Envelope>,
}

impl LiveTurn<'_> {
    /// When this turn began: the instant the producer stamped, from whichever of
    /// its two records carries one this crate can order.
    ///
    /// Both records stamp it, so one unreadable stamp is not a reason to serve a
    /// turn with no start when the other record stamped a readable one.
    fn started_at(&self) -> Option<&str> {
        self.completed
            .and_then(|event| instant(event, graph::STARTED_AT))
            .or_else(|| instant(self.started?, graph::STARTED_AT))
    }

    /// When this turn ended, or `None` for one still running.
    fn finished_at(&self) -> Option<&str> {
        instant(self.completed?, graph::FINISHED_AT)
    }

    /// How long this turn took, in whole milliseconds.
    ///
    /// The difference between the two instants the producer stamped, and absent
    /// unless the turn has both — an unmeasured turn is served without an elapsed
    /// time rather than with a zero. A finish before its own start is not a
    /// duration and is served as none.
    fn duration_ms(&self) -> Option<u64> {
        let started = millis_of(self.started_at()?)?;
        let finished = millis_of(self.finished_at()?)?;
        u64::try_from(finished.checked_sub(started)?).ok()
    }
}

/// The turns one session's journal records, keyed the way the producer numbers
/// them.
///
/// **By the pair of the turn number and the party**, never by the number alone:
/// the two sides of a conversation number their turns independently, so a lookup
/// by index reads the supervisor's turn as the agent's. It is the same pair the
/// stored report keys its own rows on.
///
/// Built over the session's **whole** record set rather than the listing a
/// reader's filter admitted, for the reason a report is read whole: a filter
/// narrows which turns a transcript lists and never what one of them said.
fn live_transcript<'a>(events: &[&'a Envelope]) -> BTreeMap<(u64, String), LiveTurn<'a>> {
    let mut turns: BTreeMap<(u64, String), LiveTurn<'a>> = BTreeMap::new();
    for event in events {
        let Some(key) = turn_key(event) else {
            continue;
        };
        let turn = turns.entry(key).or_insert_with(|| LiveTurn {
            started: None,
            completed: None,
            said: Vec::new(),
        });
        match event.kind.0.as_str() {
            graph::TURN_STARTED => turn.started = Some(event),
            graph::TURN_COMPLETED => turn.completed = Some(event),
            graph::TURN_MESSAGE => turn.said.push(event),
            _ => {}
        }
    }
    turns
}

/// The oneharness invocations one worker turn ran as, each with when its events
/// happened, in the order the run recorded them. A turn whose first candidate was
/// refused part way ran as more than one.
///
/// Found by the `transcript` references the turn's own records carry, and by the
/// member's `oneharness-session` records for the same turn number, which are the only
/// ones naming the invocation of a turn the journal never bracketed. A run recorded
/// before either is looked up, for a settled turn alone, by the prompt its record
/// copied ([`transcript::TurnSources`]), and only where one invocation answers to it.
fn invocations_of(
    judges: &JudgeSources<'_>,
    sources: &transcript::Sources<'_>,
    session: &str,
    number: Option<u64>,
    turn: Option<&RelayedTurn<'_>>,
    settled: bool,
) -> Vec<calls::Clock> {
    use transcript::Candidates as _;
    let mut found: Vec<(oneagentgraph::event::Transcript, Option<&str>)> = Vec::new();
    let summaries = turn.map_or(&[][..], |turn| &turn.summaries[..]);
    let opened = turn.map(|turn| turn.opened);
    let mut seen: HashSet<&str> = HashSet::new();
    for event in opened.into_iter().chain(summaries.iter().copied()) {
        if referenced_id(event).is_some_and(|id| seen.insert(id)) {
            if let Some(location) = transcript::referenced(event) {
                found.push((location, None));
            }
        }
    }
    let recorded = judges
        .relayed(session, Party::Agent)
        .iter()
        .copied()
        .filter(|event| number.is_some() && relayed_turn(event) == number);
    for event in recorded {
        let identity = event.payload.get("identity").and_then(Value::as_str);
        let id = relayed_history(event).unwrap_or_default();
        match found
            .iter_mut()
            .find(|(location, _)| location.history_id.to_string() == id)
        {
            Some((_, named)) => *named = identity,
            None => found.extend(relayed_location(event).map(|located| (located.0, identity))),
        }
    }
    if found.is_empty() && settled {
        if let Some(opened) = opened.filter(|event| event.kind.0 == graph::TURN_STARTED) {
            let ran = transcript::TurnSources::of(sources, Some(opened));
            if let [location] = ran.candidates() {
                found.push((location.clone(), None));
            }
        }
    }
    if found.is_empty() {
        return if summaries.is_empty() {
            Vec::new()
        } else {
            vec![calls::Clock::of(None, None, summaries, &[])]
        };
    }
    let last = found.len() - 1;
    found
        .into_iter()
        .enumerate()
        .map(|(at, (location, identity))| {
            let id = location.history_id.to_string();
            // An activity naming no invocation is the last one's: the one that ran.
            let own: Vec<&Envelope> = summaries
                .iter()
                .copied()
                .filter(|event| match referenced_id(event) {
                    Some(named) => named == id,
                    None => at == last,
                })
                .collect();
            calls::Clock::of(Some(location), identity, &own, judges.numbered(&id))
        })
        .collect()
}

/// Which of a turn's invocations relayed `event`, as a position among `clocks`.
fn relayed_from(clocks: &[calls::Clock], event: &Envelope) -> usize {
    referenced_id(event)
        .and_then(|id| {
            clocks.iter().position(|clock| {
                clock
                    .location
                    .as_ref()
                    .is_some_and(|location| location.history_id.to_string() == id)
            })
        })
        .unwrap_or_else(|| clocks.len().saturating_sub(1))
}

/// What a settled member's turn said and reasoned, read out of the oneharness
/// history file of the invocation that ran it, or `None` where the run names none or
/// it recorded no words.
///
/// The member's report is the source of everything it holds, and it holds only
/// tool activity: onejudge's settled report deliberately keeps no narration. The
/// history file oneharness wrote is the record of what the agent said, and it is
/// read through [`transcript::session`], the reader the harness-session artifact
/// serves the same invocation through. The invocation is the one the turn's own
/// `turn-started` names, else the last of [`invocations_of`].
fn narrated(
    clocks: &[calls::Clock],
    turn: Option<&RelayedTurn<'_>>,
) -> Option<(transcript::Session, usize)> {
    let at = match turn.and_then(|turn| referenced_id(turn.opened)) {
        Some(_) => relayed_from(clocks, turn?.opened),
        None => clocks.len().checked_sub(1)?,
    };
    let read = transcript::session(clocks.get(at)?.location.as_ref()?);
    Some((read, at))
}

/// This party's own words for one turn, in the order it published them.
///
/// Both member kinds publish at most one `turn-message` per turn per party. A
/// producer that published several wrote one reply in parts, so they are joined
/// in that order: serving one part would drop the rest, which is the one thing a
/// transcript may not do.
fn said_text(said: &[transcript::Read]) -> String {
    said.iter()
        .map(transcript::Read::words)
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The recorder's own flags for the two texts a turn serves, exactly where it
/// cut one and nothing whole of it could be found.
///
/// They ride the `unknown` map every turn has always carried. A turn read out of
/// its history file carries neither — the file holds the text whole — so they
/// appear only on a run recorded before turn records pointed at their transcript,
/// where neither the member's report nor a history file the run names holds the
/// whole text, and a reader has to be told that the copy is all there is.
fn recorder_cut(
    instruction: Option<&transcript::Read>,
    said: &[transcript::Read],
) -> Map<String, Value> {
    let mut flags = Map::new();
    if instruction.is_some_and(transcript::Read::cut) {
        flags.insert(graph::INSTRUCTION_TRUNCATED.into(), json!(true));
    }
    if said.iter().any(transcript::Read::cut) {
        flags.insert(graph::TRUNCATED.into(), json!(true));
    }
    flags
}

/// Whether one turn record is a turn of this transcript — the agent's own.
///
/// The party is read off the record rather than assumed, because a two-party
/// member relays both sides' turns into one session. The agent's side is the
/// transcript: its turns are the rows, its words are their replies, and the
/// supervisor's own invocation beside it is not a turn a reader is shown — its
/// instruction is the agent's last reply and its reply is the agent's next
/// instruction, both of which reach a reader on the agent's turns already.
///
/// A record naming **no** party is the agent's. The producer that predates the
/// party runs one side and relays it, so there is no other side for such a record
/// to belong to — and refusing it would empty the transcript of every session
/// recorded before that correction, which those runs still have to serve.
// llmlint: ignore-block[invalid_states_unrepresentable] the closed vocabulary is
// `oneagentgraph::event::Party`, and it belongs to the producer: that library
// publishes the field as a `String` on purpose — "that is the shape the wire has
// and a consumer reads" — mints one only where it writes a record, and exposes no
// parse back, so there is no type at this pin to parse into. Declaring one here
// would be this crate owning a record's vocabulary, which `AGENTS.md` forbids in
// as many words; `graph::ASSISTANT_ROLE` is that type's own spelling and
// `tests/contract.rs` holds it to the producer's declaration. It is the same
// answer `turn_key` below already carries for the same field, and an unrecognised
// party is not an invalid state here — it is a party this transcript has no rows
// for, which is what a reading that cannot know the producer's next word owes it.
fn agent_turn(event: &Envelope) -> bool {
    match event.payload.get(graph::ROLE).and_then(Value::as_str) {
        Some(role) => role == graph::ASSISTANT_ROLE,
        None => true,
    }
}
// llmlint: ignore-end[invalid_states_unrepresentable]

/// The turn one record belongs to, or `None` for a record that names none.
///
/// A record from the producer that predates the pair — it numbers a turn and says
/// nothing about who is taking it — joins nothing: half a key cannot be matched
/// to the other side's records without guessing which side wrote it, and a
/// transcript that guessed would put one party's words on the other's turn.
///
/// The party is carried as the producer's own word rather than as a vocabulary
/// this crate declares. It is only ever compared to another record's — two
/// records of one turn, or a turn's own words against it — and a word this crate
/// did not expect groups those records with each other exactly as one it did.
/// Holding it to a closed set instead would ungroup a party the producer added,
/// which is a worse answer than the same turn under an unfamiliar name.
// llmlint: ignore[boundary_inputs_validated] this is not a value that reaches storage, a path or a client: it is half a grouping key, compared only against another record's, and there is no type at this pin to validate it against — `oneagentgraph` 0.2 publishes no role at all (see the module note above `TURN_MESSAGE`).
// llmlint: ignore[invalid_states_unrepresentable] the closed vocabulary belongs to the producer, and declaring it here would be this crate owning a record's fields, which `AGENTS.md` forbids in as many words; an unrecognised party groups a turn with itself rather than becoming an invalid state.
fn turn_key(event: &Envelope) -> Option<(u64, String)> {
    if event.source != Source::Agentgraph {
        return None;
    }
    let turn = event.payload.get(graph::TURN).and_then(Value::as_u64)?;
    let role = event.payload.get(graph::ROLE).and_then(Value::as_str)?;
    Some((turn, role.to_owned()))
}

/// One relayed session's transcript, from the report its member stored where the
/// run holds one and from the session's own journal records where it does not.
///
/// **Where a session has both, the report wins every text and total of a turn it
/// holds.** A report is complete and unbounded where the journal is bounded, and a
/// reading that merged the two could disagree with itself about the same turn — a
/// text the journal cut against the whole of it, a total the producer copied
/// against that turn's own. What the report does not say is taken from the other
/// records and overrules nothing: when each call and message happened, the calls it
/// lacks, and the bounds it holds none of ([`calls`]).
///
/// `docs/contract.md` states the same precedence for a reader of the wire.
fn conversation_document(
    view: &Run<'_>,
    declared: &DeclaredMembers,
    judges: &JudgeSources<'_>,
    transcript: &SessionTranscript<'_>,
    events: &[&Envelope],
) -> Value {
    let session = transcript.session.as_str();
    let stored = transcript.stored.as_ref();
    let reported = stored.map(|stored| &stored.report);
    let first = events.first().copied();
    let last = events.last().copied();
    let started_at = first.map_or_else(now_rfc3339, |event| event.ts.clone());
    let node = first.and_then(|event| event.labels.node.clone());
    // The journal's own account of each turn. Where the run holds a report it is
    // read for the turn's bounds and its reply's time alone, which no report keeps.
    let journal = live_transcript(&transcript.records);
    // Where a cut copy of a run recorded before references is recovered whole
    // from, read only if one asks.
    let sources = transcript::Sources::of(view.paths, view.events, session, node.as_deref());
    // What each judge of a stacked panel decided, over the whole store rather than
    // the reader's listing, for the reason every other figure on a row is.
    let decided = judge_decisions(view, session, reported);
    // The judge turns that ruled on each worker turn, read from the same records
    // the judge conversation itself is (plan `a0`).
    let mut ruled = judged_by(judges, transcript);
    // Which turn records the reader's filter admitted, named the way one record is
    // named in a merged store. It decides which turns are **listed** and nothing
    // else: every turn below is grouped and read from the session's whole record
    // set, for the reason a report is read whole — a filter narrows which turns a
    // transcript lists and never what one of them was.
    let listed: BTreeSet<(&str, u64)> = events
        .iter()
        .filter(|event| is_turn_record(event))
        .map(|event| (event.stream.as_str(), event.seq))
        .collect();
    let turns: Vec<Value> = transcript
        .rows
        .iter()
        // Numbered over the whole session before the listing narrows it, which is
        // the numbering [`turn_ids`] hands a client from the timeline: an id that
        // moved with the reader's filter would name a different turn than the one
        // the transcript route serves under it.
        .enumerate()
        .filter(|(_, row)| match row.relayed() {
            // A turn the report alone holds carries no record for a filter to
            // rule on, so it is listed wherever the session itself is: excluding
            // it would let a reading narrowed to a kind change what the report
            // says the dispatch did.
            None => true,
            Some(_) => row
                .records()
                .any(|record| listed.contains(&(record.stream.as_str(), record.seq))),
        })
        .map(|(index, row)| {
            let turn = row.relayed();
            let event = turn.map(|turn| turn.opened);
            // The producer's own number for this turn, which is the counter the
            // report shares between its sessions and its attribution. A record
            // that names no turn — a settlement, a death — is not one of the
            // conversation's turns and takes nothing from the report.
            let numbered = row.number();
            let recorded = row
                .reported()
                .and_then(|at| stored.and_then(|stored| stored.turns.get(at)));
            // The same turn as the journal recorded it, for a session the run
            // holds no report for: `relayed` is empty whenever there is a report, so
            // no text below mixes the two. `journalled` gives only times.
            let journalled = turn
                .and_then(RelayedTurn::key)
                .and_then(|key| journal.get(&key));
            let relayed = journalled.filter(|_| reported.is_none());
            let ran = numbered
                .and_then(|turn| u32::try_from(turn).ok())
                .zip(reported)
                .and_then(|(turn, report)| {
                    ran_candidate(report, judge::TelemetryRole::Agent, turn, None)
                });
            let bounds = numbered
                .zip(reported)
                .and_then(|(turn, report)| agent_session(report, turn));
            let summaries = turn.map_or(&[][..], |turn| &turn.summaries[..]);
            // A sealed node's turn is its shape: when it ran, what it cost, and
            // one item per record saying what kind it was and how long — never a
            // word of what it said, and nothing is resolved to find out.
            if let Some(sealed) = turn.and_then(|turn| turn.records().find_map(transcript::sealed)) {
                let said = relayed.map_or(&[][..], |live| &live.said[..]);
                return sealed_turn(
                    &sealed.domain,
                    format!("{session}.{index}"),
                    turn,
                    relayed,
                    summaries.iter().chain(said).copied(),
                    &started_at,
                );
            }
            let clocks = invocations_of(
                judges,
                &sources,
                session,
                numbered,
                turn,
                recorded.is_some(),
            );
            // Every record of this turn read whole, for a session no report
            // holds; a report is the whole of the turn's texts where there is one.
            // A prompt is recovered from whichever invocation it is the head
            // of; what the turn said and did, only from that invocation.
            let ran_as =
                transcript::TurnSources::of(&sources, relayed.and_then(|live| live.started));
            let reads: Vec<Option<transcript::Read>> = match recorded {
                Some(_) => Vec::new(),
                None => summaries
                    .iter()
                    .map(|event| transcript::read(event, Some(&ran_as)))
                    .collect(),
            };
            let instruction = relayed
                .filter(|_| recorded.is_none())
                .and_then(|live| live.started)
                .and_then(|event| transcript::read(event, Some(&sources)));
            let said: Vec<transcript::Read> = relayed
                .filter(|_| recorded.is_none())
                .map(|live| {
                    live.said
                        .iter()
                        .filter_map(|event| transcript::read(event, Some(&ran_as)))
                        .collect()
                })
                .unwrap_or_default();
            // What the turn said and reasoned along the way. A settled member's
            // report keeps only its tool activity, so its words are read out of
            // the oneharness history file the journal names for the invocation
            // that ran the turn — the report's own, where it kept some and no
            // file is readable; a running turn's are the words it relayed.
            let said_at = |at: usize| {
                let clock = clocks.get(at);
                move |index: u64| clock.map(|clock| clock.said(index)).unwrap_or_default()
            };
            let last = clocks.len().saturating_sub(1);
            let words = match recorded {
                Some(reported) => narrated(&clocks, turn)
                    .map(|(read, at)| Words::recorded(&read).placed(said_at(at)))
                    .filter(|words| !words.is_empty())
                    .unwrap_or_else(|| reported.words.clone().placed(said_at(last))),
                // Each word on the clock of the invocation that relayed it: two of a
                // turn's invocations number their events alike.
                None => Words::of(summaries, &reads, |event, index| {
                    clocks
                        .get(relayed_from(&clocks, event))
                        .map(|clock| clock.said(index))
                        .unwrap_or_default()
                }),
            };
            let reply = match recorded {
                // Explicitly absent rather than empty: the report holds this
                // turn and it recorded no reply.
                Some(turn) => turn.assistant.clone(),
                // A turn's reply is what its own party published for it, and
                // only the agent's words are a transcript's reply — the
                // supervisor's reach a reader as the next turn's prompt, which
                // is what it was asked rather than what it said.
                None => relayed
                    .filter(|_| event.is_some_and(agent_turn) && !said.is_empty())
                    .map(|_| said_text(&said)),
            };
            // Every call any record of the turn holds, once each: the report's or
            // the relayed ones first, then what only the history files hold, then
            // what only the journal does.
            let ran_from = |event: &Envelope| relayed_from(&clocks, event);
            let mut calls = calls::Calls::of(recorded.map_or_else(Vec::new, |turn| {
                turn.tools
                    .iter()
                    .map(|tool| calls::Entry::recorded(tool.clone(), last))
                    .collect()
            }));
            let relay = |calls: &mut calls::Calls| {
                calls.add_relayed(summaries, ran_from, |call| {
                    live_tool(call, summaries, ran_from(summaries[call.anchor()]), &|at| {
                        match reads.get(at) {
                            Some(read) => read.clone(),
                            None => transcript::read(summaries[at], Some(&ran_as)),
                        }
                    })
                });
            };
            if recorded.is_none() {
                relay(&mut calls);
            }
            calls.add_recorded(&clocks);
            if recorded.is_some() {
                relay(&mut calls);
            }
            let tools = calls.timed(&clocks);
            let (agent_events, replied) = words.agent_events(reply.as_deref(), &tools);
            // Its own record places a reply the turn did not also stream as words.
            let replied = replied.or_else(|| {
                let message = journalled?.said.last()?;
                reply.as_ref().map(|_| message.ts.clone())
            });
            // The invocations' own bounds, for a turn no other record places.
            let ran_over = clocks
                .iter()
                .filter_map(calls::Clock::span)
                .find(|span| span.placed());
            let harness = reported
                .zip(numbered.and_then(|turn| u32::try_from(turn).ok()))
                .and_then(|(report, turn)| {
                    attributed(report, judge::TelemetryRole::Agent, turn, None)?
                        .ran
                        .clone()
                })
                .or_else(|| {
                    clocks
                        .iter()
                        .rev()
                        .find_map(calls::Clock::harness)
                        .map(str::to_owned)
                });
            let mut served = json!({
                "assistant": reply,
                "durationMs": match ran {
                    Some(candidate) => json!(candidate.duration_ms),
                    None => json!(journalled
                        .and_then(LiveTurn::duration_ms)
                        .or_else(|| ran_over.and_then(|span| span.duration_ms))),
                },
                // oneharness's own classified reason for the invocation that
                // ran, where the report attributes one — the same reading the
                // judge's turns get. A turn the journal alone describes has no
                // candidate to read one off.
                "failureKind": ran.and_then(|candidate| candidate.failure_kind.clone()),
                "finishedAt": match bounds {
                    Some(link) => json!(link.finished_at),
                    None => json!(journalled.and_then(LiveTurn::finished_at).or_else(|| {
                        // A turn the journal opened ends where the journal says it does.
                        ran_over
                            .filter(|_| turn.is_none())
                            .and_then(|span| span.finished.as_deref())
                    })),
                },
                // The identity that ran the turn: the report's own attribution of
                // it, else the invocation's record of itself.
                "harness": harness.as_deref().unwrap_or("unknown"),
                "id": format!("{session}.{index}"),
                // The identity the report attributes to the invocation that ran
                // this turn, and the producer's own field where the report
                // attributes none: a turn the journal never bracketed has no
                // record to read one off, and the report is the whole of what
                // the run holds about it.
                "model": match ran.and_then(|candidate| candidate.model.as_deref()) {
                    Some(model) => json!(model),
                    None => json!(turn.and_then(|turn| turn.field("model"))),
                },
                // Each reasoning is one of the turn's `agentEvents`, in its
                // place among the calls, rather than folded into this one field.
                "reasoning": Value::Null,
                "startedAt": match bounds {
                    Some(link) => json!(link.started_at),
                    None => json!(journalled
                        .and_then(LiveTurn::started_at)
                        .or_else(|| ran_over.and_then(|span| span.started.as_deref()))),
                },
                // The state the run last recorded the turn in, not the kind of
                // one of the two records that describe it. A turn the journal
                // never recorded is served the status oneharness gave the
                // invocation that ran it, and `unknown` where the report
                // attributes none — the same word every other unrecorded state
                // here is served as.
                "status": match turn {
                    Some(turn) => turn.status(),
                    None => ran.map_or("unknown", |candidate| candidate.status.as_str()),
                },
                // The record that describes this turn stamps it. A turn only the
                // report holds is stamped by its own observed bounds, and — where
                // the report observed none — by the settlement that stored the
                // report, which is the one instant any run holds for it.
                "timestamp": match event {
                    Some(event) => json!(event.ts),
                    None => json!(bounds
                        .and_then(|link| link.finished_at.clone().or_else(|| Some(link.started_at.clone())))
                        .or_else(|| stored.map(|stored| stored.settlement.ts.clone()))
                        .unwrap_or_else(|| started_at.clone())),
                },
                "tools": tools,
                "unknown": with_attribution(
                    recorder_cut(instruction.as_ref(), &said),
                    numbered
                        .and_then(|turn| u32::try_from(turn).ok())
                        .zip(reported)
                        .and_then(|(turn, report)| {
                            attributed(report, judge::TelemetryRole::Agent, turn, None)
                        }),
                ),
                "usage": match ran {
                    Some(candidate) => candidate_usage(candidate.usage.as_ref()),
                    // The record that closed this turn: a turn's cost is
                    // recorded once, on the `turn-completed`, and a turn nothing
                    // has closed yet is served without one. Read from the whole
                    // session ahead of the reader's own listing, for the reason
                    // every other figure on this row is. A turn no record and no
                    // attribution measured is served no figures at all rather
                    // than zeroes.
                    None => match relayed
                        .and_then(|live| live.completed)
                        .or_else(|| turn.and_then(|turn| turn.completed))
                        .or(event)
                    {
                        Some(record) => relayed_usage(record),
                        None => Value::Object(Map::new()),
                    },
                },
                // The prompt the simulated user gave, which is what the turn
                // answered. Never the dispatch's persona name, which is who was
                // asked and not what they were asked.
                "user": match recorded {
                    Some(turn) => turn.user.clone(),
                    None => instruction
                        .as_ref()
                        .map(transcript::Read::words)
                        .unwrap_or_default(),
                },
            });
            if let Some(events) = agent_events {
                served["agentEvents"] = events;
            }
            if let Some(replied) = replied {
                served["repliedAt"] = json!(replied);
            }
            let changes = file_changes::of_turn(&clocks, summaries);
            if !changes.is_empty() {
                served["fileChanges"] = Value::Array(changes);
            }
            // The decisions on the turn they judged, and no key at all on a turn
            // nothing decided on — a dispatch judged by a bare provider records
            // none, and is served exactly as it was before panels existed.
            if let (Some(judges), Value::Object(fields)) = (
                numbered
                    .and_then(|turn| decided.get(&turn))
                    .filter(|judges| !judges.is_empty()),
                &mut served,
            ) {
                fields.insert("judges".into(), Value::Array(judges.clone()));
            }
            // Absent, never empty, on a turn no judge turn names.
            if let Some(judged) = ruled.remove(&format!("{session}.{index}")) {
                served["judged_by"] = Value::Array(judged);
            }
            served
        })
        .collect();
    // Every harness that took a turn, in the order they did, by its own name: the
    // identity of a turn may also name the variant it ran under.
    let mut harnesses: Vec<&str> = Vec::new();
    for turn in &turns {
        let named = turn["harness"].as_str().unwrap_or_default();
        let named = named.split(':').next().unwrap_or(named);
        if !harnesses.contains(&named) {
            harnesses.push(named);
        }
    }
    let harnesses = json!(harnesses);
    let mut attribution = Map::new();
    attribution.insert("runId".into(), json!(view.paths.run));
    if let Some(step) = first.and_then(|event| event.labels.step.clone()) {
        // The step within a node that runs several in sequence on one branch —
        // which is what a continuous graph has where a round-numbered stack used
        // to be, and the one addressing a transcript of a lifecycle node needs.
        attribution.insert("stepId".into(), json!(step));
    }
    if let Some(node) = &node {
        attribution.insert("nodeId".into(), json!(node));
    }
    attribution.insert("launchId".into(), json!(view.paths.run));
    attribution.insert(
        "launcher".into(),
        json!(launcher_word(&view.whole.launch.launcher)),
    );
    attribution.insert(
        "transportRole".into(),
        json!(relayed_transport_role(events.iter().copied()).as_str()),
    );
    // Served only where the run recorded a member a graph of its own declared:
    // a session with no such word is served none rather than a default this
    // crate chose for it.
    if let Some(role) = first.and_then(|event| declared.role_of(event)) {
        attribution.insert("agentRole".into(), json!(role));
    }
    if let Some(persona) = first.and_then(|event| event.labels.persona.clone()) {
        attribution.insert("persona".into(), json!(persona));
    }
    attribution.insert(
        "finishedAt".into(),
        last.map_or(Value::Null, |event| json!(event.ts)),
    );
    json!({
        "conversation": {
            "canContinue": false,
            "harnesses": harnesses,
            "id": session,
            "name": node.clone().unwrap_or_else(|| view.paths.run.clone()),
            "project": view.paths.run,
            "startedAt": started_at,
            "state": last.map_or("unknown", |event| event.kind.0.as_str()),
            "turns": turns,
        },
        "attribution": Value::Object(attribution),
    })
}

/// One turn of a sealed node's session, as its records' shape alone describes it:
/// its bounds, its status and its token usage, and each record it relayed as
/// `{domain, kind, category?, chars?}` at its time — no prompt, reply or tool
/// content, which the records do not carry and nothing here resolves.
fn sealed_turn<'a>(
    domain: &str,
    id: String,
    turn: Option<&RelayedTurn<'a>>,
    relayed: Option<&LiveTurn<'a>>,
    records: impl Iterator<Item = &'a Envelope>,
    started_at: &str,
) -> Value {
    let items: Vec<Value> = records
        .filter_map(|event| {
            let mut item = transcript::sealed(event)?.to_value();
            if let Some(index) = event.payload.get(graph::INDEX).and_then(Value::as_u64) {
                item["index"] = json!(index);
            }
            item["at"] = json!(event.ts);
            Some(item)
        })
        .collect();
    let usage = relayed
        .and_then(|live| live.completed)
        .or_else(|| turn.and_then(|turn| turn.completed))
        .map_or_else(|| Value::Object(Map::new()), relayed_usage);
    json!({
        "assistant": Value::Null,
        "durationMs": relayed.and_then(LiveTurn::duration_ms),
        "failureKind": Value::Null,
        "finishedAt": relayed.and_then(LiveTurn::finished_at),
        "harness": "oneagentgraph",
        "id": id,
        "model": Value::Null,
        "reasoning": Value::Null,
        "sealed": { "domain": domain, "items": items },
        "startedAt": relayed.and_then(LiveTurn::started_at),
        "status": turn.map_or("unknown", RelayedTurn::status),
        "timestamp": turn.map_or_else(|| started_at.to_owned(), |turn| turn.opened.ts.clone()),
        "tools": [],
        "unknown": Value::Null,
        "usage": usage,
        "user": "",
    })
}

/// A sealed node's whole conversation, as the engine unsealed it for a person
/// holding its domain's key: every record of its sealed sessions in order, each
/// with its kind, its whole text or its tool call, and the engine's one line
/// describing it.
#[must_use]
// llmlint: ignore[secrets_stay_server_side] the task's design: this is the one answer of the unseal route, built only after the engine's `views::transcript::unseal` opened the node with the domain key the person sent in the request's body; it reaches the person who holds that key and is neither stored, logged nor cached here, and no other route ever carries a sealed node's content.
pub fn unsealed(
    view: &RunView,
    node: &NodeId,
    resolved: &[onepipeline::views::transcript::Resolved],
) -> Value {
    use onepipeline::views::transcript::Text;
    let items: Vec<Value> = resolved
        .iter()
        .filter_map(|resolved| {
            let entry = resolved.entry()?;
            let mut item = match &entry.text {
                Text::Instruction(text) => json!({ "kind": "instruction", "text": text }),
                Text::Message(text) => json!({ "kind": "message", "text": text }),
                Text::Reasoning(text) => json!({ "kind": "reasoning", "text": text }),
                Text::Tool {
                    kind,
                    name,
                    input,
                    output,
                } => json!({
                    "kind": transcript::kind_word(kind),
                    "name": name,
                    "input": input,
                    "output": output,
                }),
                Text::FileChanges { summary, patch } => json!({
                    "kind": oneharness_core::domain::file_changes::KIND,
                    "summary": summary,
                    "patch": patch,
                }),
                _ => return None,
            };
            item["description"] = json!(entry.description);
            Some(item)
        })
        .collect();
    let domain = view
        .state
        .activity
        .get(node.as_str())
        .and_then(|activity| activity.domain.clone());
    json!({
        "run_id": view.paths.run,
        "node": node,
        "domain": domain,
        "items": items,
    })
}

/// The party the judge's own lane and conversation run as: the transport half
/// of their pair, and only that half.
///
/// The judge is one *party* of a two-party member and not a member of its own:
/// no graph declares it, no record stamps a `member` for it, and the report
/// that is the whole of what a run holds about that side records it inside the
/// member's own. So its `agent_role` is **that member's** — read off the
/// dispatch it supervised exactly as the agent side's is, against the run's
/// declarations, and absent where that side is served none — and this word is
/// what tells the two sides apart, as it tells the lint tier from the work it
/// reads. It is the wire's, spelled once by [`Party::as_str`], never a role
/// word kept here: a `judge` lane would be a role this crate invented.
const JUDGE_PARTY: Party = Party::Judge;

/// The report's own rows for the side that supervised a dispatch, ordered by the
/// producer's 1-based turn counter — the join [`agent_session`] makes on the
/// other side, and not position, because a report lists the two interleaved.
///
/// A report that names no judge session row and still attributes judge calls —
/// as this host's onejudge writes for a dispatch whose judge kept no native
/// session — has one row read off each `role: judge` attribution: its turn, its
/// panel label, and the history record of the candidate that ran it. It carries
/// no observed bounds, so it opens no judge lane, and its turn's times are its
/// history record's.
fn judge_links(report: &judge::Report) -> Vec<Cow<'_, judge::SessionLink>> {
    let Some(telemetry) = report.telemetry.as_ref() else {
        return Vec::new();
    };
    let mut links: Vec<Cow<'_, judge::SessionLink>> = telemetry
        .sessions
        .iter()
        .filter(|link| link.role == judge::TelemetryRole::Judge)
        .map(Cow::Borrowed)
        .collect();
    if links.is_empty() {
        links = telemetry
            .attribution
            .iter()
            .filter(|row| row.role == judge::TelemetryRole::Judge)
            .map(|row| {
                let ran = row
                    .candidates
                    .iter()
                    .find(|candidate| candidate.ran)
                    .or_else(|| row.candidates.last());
                Cow::Owned(judge::SessionLink {
                    session_id: ran
                        .and_then(|candidate| candidate.session_id.clone())
                        .unwrap_or_default(),
                    role: judge::TelemetryRole::Judge,
                    turn_index: row.turn_index,
                    started_at: String::new(),
                    finished_at: None,
                    history_id: ran.and_then(|candidate| candidate.history_id.clone()),
                    judge: row.judge.clone(),
                })
            })
            .collect();
    }
    links.sort_by_key(|link| link.turn_index);
    links
}

/// The interval a settled dispatch's judge ran over, from [`judge_links`] and
/// nothing else — no record brackets it. `None` where the report holds no row.
///
/// A row whose end was never observed leaves the lane open, which is the rule
/// [`Category`] folds a category of sessions by.
fn judge_interval(report: &judge::Report) -> Option<(Moment, Option<Moment>)> {
    let links = judge_links(report);
    let opened = links
        .iter()
        .filter_map(|link| moment_at(&link.started_at))
        .min_by_key(|moment| moment.at)?;
    let mut ends: Vec<Moment> = Vec::with_capacity(links.len());
    for link in &links {
        let Some(ended) = link.finished_at.as_deref().and_then(moment_at) else {
            // One row the run never saw finish leaves the whole lane open,
            // whatever the rows beside it did.
            ends.clear();
            break;
        };
        ends.push(ended);
    }
    Some((opened, ends.into_iter().max_by_key(|moment| moment.at)))
}

/// The judge's own conversation for one settled dispatch, or `None` where the
/// report holds no `role: judge` row to serve one from.
///
/// Why the report is the only source, and why that gate rather than another:
/// `src/AGENTS.md`, under the report a settled member left.
fn judge_conversation(
    view: &Run<'_>,
    declared: &DeclaredMembers,
    judges: &JudgeSources<'_>,
    transcript: &SessionTranscript<'_>,
    events: &[&Envelope],
    stored: &StoredReport<'_>,
) -> Option<Value> {
    let report = &stored.report;
    let session = transcript.session.as_str();
    let links = judge_links(report);
    if links.is_empty() {
        return None;
    }
    // The bounds the report observed, or — where its rows were read off its
    // attribution and observed none — the settlement that stored it.
    let (opened, closed) = judge_interval(report).map_or_else(
        || {
            (
                stored.settlement.ts.clone(),
                Some(stored.settlement.ts.clone()),
            )
        },
        |(opened, closed)| (opened.ts, closed.map(|moment| moment.ts)),
    );
    let transport = JUDGE_PARTY;
    let id = judge_session(session);
    let first = events.first().copied();
    let node = first.and_then(|event| event.labels.node.clone());

    let plans = JudgePlan::of(judges, transcript, stored);
    let mut turns: Vec<Value> = plans
        .iter()
        .enumerate()
        .map(|(index, plan)| judge_turn(judges, &id, index, report, plan, &stored.settlement.ts))
        .collect();
    turns.push(judge_conclusion(
        &id,
        links.len(),
        stored.settlement,
        report,
        last_worker_turn(transcript),
    ));

    // The harnesses the judge's turns ran on, in the order it ran them. The
    // relayed side of a dispatch can only name the library that relayed it; a
    // report names the canonical harness each invocation actually ran, which is
    // what this field is for.
    let mut harnesses: Vec<Value> = Vec::new();
    for link in &links {
        let Some(ran) = ran_candidate(
            report,
            judge::TelemetryRole::Judge,
            link.turn_index,
            link.judge.as_deref(),
        ) else {
            continue;
        };
        let named = json!(ran.harness);
        if !harnesses.contains(&named) {
            harnesses.push(named);
        }
    }

    let mut attribution = Map::new();
    attribution.insert("runId".into(), json!(view.paths.run));
    if let Some(step) = first.and_then(|event| event.labels.step.clone()) {
        attribution.insert("stepId".into(), json!(step));
    }
    if let Some(node) = &node {
        attribution.insert("nodeId".into(), json!(node));
    }
    attribution.insert("launchId".into(), json!(view.paths.run));
    attribution.insert(
        "launcher".into(),
        json!(launcher_word(&view.whole.launch.launcher)),
    );
    attribution.insert("transportRole".into(), json!(transport.as_str()));
    // The member it supervised, read off the same record the agent side's role
    // is read off: the two sides of one dispatch are one member, and served
    // under one word — or under none, where the run declared none for it.
    if let Some(role) = first.and_then(|event| declared.role_of(event)) {
        attribution.insert("agentRole".into(), json!(role));
    }
    // The dispatch this conversation supervised. It is what names the two sides
    // one dispatch rather than two rows of equal weight, and a reader who opened
    // the judge has to be able to see which work it ruled on.
    attribution.insert("parentConversationId".into(), json!(session));
    attribution.insert(
        "finishedAt".into(),
        closed.as_ref().map_or(Value::Null, |ts| json!(ts)),
    );
    // No persona: a persona is the style the *dispatched member* was asked in,
    // and the judge was not dispatched.
    Some(json!({
        "conversation": {
            "canContinue": false,
            "harnesses": harnesses,
            "id": id,
            "name": node.unwrap_or_else(|| view.paths.run.clone()),
            "project": view.paths.run,
            "startedAt": opened,
            // The record that makes this conversation readable at all: the
            // settlement stored the report every turn of it is read from.
            "state": graph::MEMBER_SETTLED,
            "turns": turns,
        },
        "attribution": Value::Object(attribution),
    }))
}

/// The id one settled dispatch's judge conversation is served under: the worker
/// session's own with `.judge` after it, which `check_segment` admits as a bare
/// identifier, so the route resolves it through the same lookup as any other.
fn judge_session(session: &str) -> String {
    format!("{session}.{}", JUDGE_PARTY.as_str())
}

/// Which of the judge's turns one `<session>.judge` turn is (plan `a0`): a
/// supervisor's ruling on one worker turn, the verdict judge's on the dispatch,
/// or the closing turn this crate synthesizes from the report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JudgeTurnKind {
    Supervisor,
    Verdict,
    Conclusion,
}

impl JudgeTurnKind {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Supervisor => "supervisor",
            Self::Verdict => "verdict",
            Self::Conclusion => "conclusion",
        }
    }

    /// The kind onejudge's own word for the operation names: a history record's
    /// `labels.role`, or a report's `processes[].op` — `supervisor`, or `judge`
    /// for the verdict call. `None` for any other word, which names neither.
    fn of_word(word: &str) -> Option<Self> {
        match word {
            "supervisor" => Some(Self::Supervisor),
            "judge" => Some(Self::Verdict),
            _ => None,
        }
    }

    /// The kind a history record's labels name, read only where the record
    /// carries a `labels.judge` key: without one, `role: judge` may label the
    /// simulated user rather than the verdict judge, so it names nothing.
    fn labelled(record: Option<&HistoryRecord>) -> Option<Self> {
        let labels = serde_json::to_value(&record?.labels).ok()?;
        labels.get("judge")?;
        labels
            .get(graph::ROLE)
            .and_then(Value::as_str)
            .and_then(Self::of_word)
    }
}

/// The note a judge turn carries in its `assistant` where the run names no
/// history record for it at all; a record named and unreadable carries the
/// resolver's own `transcript unavailable` line instead.
const NO_JUDGE_HISTORY: &str =
    "transcript unavailable: the run names no oneharness history record for this judge turn";

/// The producer's turn number an `oneharness-session` record carries.
fn relayed_turn(event: &Envelope) -> Option<u64> {
    event.payload.get(graph::TURN).and_then(Value::as_u64)
}

/// The history record an `oneharness-session` record names.
fn relayed_history(event: &Envelope) -> Option<&str> {
    event.payload.get("history_id").and_then(Value::as_str)
}

/// What a judge turn of `kind` rules on (plan `a0`): a supervisor's Nth call on
/// worker turn N, the verdict judge and the conclusion on the member's last.
fn ruled_on(
    transcript: &SessionTranscript<'_>,
    kind: JudgeTurnKind,
    number: u64,
) -> Option<String> {
    match kind {
        JudgeTurnKind::Supervisor => worker_turn_numbered(transcript, number),
        JudgeTurnKind::Verdict | JudgeTurnKind::Conclusion => last_worker_turn(transcript),
    }
}

/// One judge turn of a settled dispatch before it is served: which kind it is,
/// the worker turn it ruled on, and where its oneharness history record is.
///
/// Built once for the judge conversation and once for the worker conversation's
/// `judged_by`, from the same records, so the two directions cannot disagree.
struct JudgePlan<'r> {
    link: Cow<'r, judge::SessionLink>,
    kind: JudgeTurnKind,
    /// The worker conversation's `turns[].id` it ruled on, where one is.
    rules_on: Option<String>,
    /// Its history record's location, where any source the run holds names one.
    located: Option<Located>,
    /// The record oneharness closed the call with, where its file holds one.
    record: Option<HistoryRecord>,
}

impl<'r> JudgePlan<'r> {
    /// Every judge turn `stored`'s report records, in the order the judge
    /// conversation serves them.
    ///
    /// **Which record is the turn's.** The report's `role: judge` row names its
    /// `history_id`; a report written before rows carried one is joined through
    /// the member's own `oneharness-session` records `{role: judge, turn}`, the
    /// nth row at a turn to the nth record at it. **Where the record is**: the
    /// file the row's attribution names (`history_file`), else the location that
    /// `oneharness-session` record names, else the run's pointer file — read at
    /// most once, and only when neither of the first two holds the record.
    ///
    /// **Which kind** (plan `a0`, `docs/contract.md`): the record's `labels.role`
    /// where it carries a `labels.judge` key, else the report's `processes[]` op
    /// for the same call, so the harness never decides it. A supervisor's turn
    /// number is read off its `oneharness-session` record, else its `turn_index`.
    fn of(
        judges: &JudgeSources<'_>,
        transcript: &SessionTranscript<'_>,
        stored: &'r StoredReport<'_>,
    ) -> Vec<Self> {
        let report = &stored.report;
        let relayed = judges.relayed(transcript.session.as_str(), JUDGE_PARTY);
        let mut at_turn: HashMap<u32, usize> = HashMap::new();
        let mut by_label: HashMap<Option<String>, usize> = HashMap::new();
        judge_links(report)
            .into_iter()
            .map(|link| {
                let nth = at_turn.entry(link.turn_index).or_default();
                let nth_at_turn = *nth;
                *nth += 1;
                let labelled = by_label.entry(link.judge.clone()).or_default();
                let nth_labelled = *labelled;
                *labelled += 1;
                let history_id = link
                    .history_id
                    .as_deref()
                    .or_else(|| {
                        relayed
                            .iter()
                            .filter(|event| relayed_turn(event) == Some(u64::from(link.turn_index)))
                            .nth(nth_at_turn)
                            .and_then(|event| relayed_history(event))
                    })
                    .and_then(|id| ArtifactId::try_from(id).ok());
                let (located, record) = match &history_id {
                    Some(id) => locate_judge_record(judges, report, &link, id, relayed),
                    None => (None, None),
                };
                let op_kind = report
                    .processes
                    .iter()
                    .filter(|process| {
                        process.role == judge::TelemetryRole::Judge
                            && process.judge.as_deref() == link.judge.as_deref()
                    })
                    .nth(nth_labelled)
                    .and_then(|process| JudgeTurnKind::of_word(&process.op));
                let kind = JudgeTurnKind::labelled(record.as_ref())
                    .or(op_kind)
                    .unwrap_or(JudgeTurnKind::Supervisor);
                let number = history_id
                    .as_ref()
                    .and_then(|id| {
                        relayed
                            .iter()
                            .find(|event| relayed_history(event) == Some(id.as_str()))
                    })
                    .and_then(|event| relayed_turn(event))
                    .unwrap_or_else(|| u64::from(link.turn_index));
                Self {
                    link,
                    kind,
                    rules_on: ruled_on(transcript, kind, number),
                    located,
                    record,
                }
            })
            .collect()
    }
}

/// Where one judge call's history record is, and its closing record where a
/// source holds one: each source in [`JudgePlan::of`]'s order, the first whose
/// file holds the record winning, and the first that named a location at all
/// kept otherwise, so an unreadable record is still said where it was looked for.
fn locate_judge_record(
    judges: &JudgeSources<'_>,
    report: &judge::Report,
    link: &judge::SessionLink,
    id: &ArtifactId,
    relayed: &[&Envelope],
) -> (Option<Located>, Option<HistoryRecord>) {
    let attributed_file = report.telemetry.as_ref().and_then(|telemetry| {
        telemetry.attribution.iter().find_map(|row| {
            let names_it = row.role == judge::TelemetryRole::Judge
                && row.turn_index == link.turn_index
                && row.judge.as_deref() == link.judge.as_deref()
                && row
                    .candidates
                    .iter()
                    .any(|candidate| candidate.history_id.as_deref() == Some(id.as_str()));
            names_it.then_some(row.history_file.as_deref()).flatten()
        })
    });
    let from_file = || attributed_file.and_then(|file| file_location(file, id));
    let from_record = || {
        relayed
            .iter()
            .find(|event| relayed_history(event) == Some(id.as_str()))
            .and_then(|event| relayed_location(event))
    };
    let from_pointer = || {
        judges
            .pointer()
            .and_then(|agents| pointed_in(agents, id))
            .map(|(located, _)| located)
    };
    let sources: [&dyn Fn() -> Option<Located>; 3] = [&from_file, &from_record, &from_pointer];
    let mut first = None;
    for source in sources {
        let Some(located) = source() else { continue };
        let record = located.closing_record(id);
        if record.is_some() {
            return (Some(located), record);
        }
        first.get_or_insert(located);
    }
    (first, None)
}

/// The location a report's `history_file` names, `<store>/<project>/<session>.jsonl`,
/// held to the same confinement every recorded location is ([`Located::of`]).
fn file_location(file: &str, id: &ArtifactId) -> Option<Located> {
    let path = Path::new(file);
    let session = path.file_stem()?.to_str()?;
    let project_dir = path.parent()?;
    let project = project_dir.file_name()?.to_str()?;
    let store = project_dir.parent()?.to_str()?;
    Located::of(Some(store), project, session, id.as_str())
}

/// The worker conversation's `turns[].id` for the turn its producer numbered
/// `number`, or `None` where no row of the transcript carries that number.
fn worker_turn_numbered(transcript: &SessionTranscript<'_>, number: u64) -> Option<String> {
    transcript
        .rows
        .iter()
        .position(|row| row.number() == Some(number))
        .map(|at| format!("{}.{at}", transcript.session.as_str()))
}

/// The worker conversation's `turns[].id` for the member's last worker turn —
/// the one the verdict judge and the conclusion rule on (plan `a0`).
fn last_worker_turn(transcript: &SessionTranscript<'_>) -> Option<String> {
    transcript
        .rows
        .iter()
        .enumerate()
        .filter_map(|(at, row)| row.number().map(|number| (number, at)))
        .max()
        .map(|(_, at)| format!("{}.{at}", transcript.session.as_str()))
}

/// A judge turn's `judge` field: its kind, and the worker turn it ruled on.
fn judge_field(kind: JudgeTurnKind, worker: &str, rules_on: Option<&str>) -> Value {
    let mut field = Map::new();
    field.insert("kind".into(), json!(kind.as_str()));
    if let Some(turn) = rules_on {
        field.insert(
            "rules_on".into(),
            json!({ "conversation": worker, "turn": turn }),
        );
    }
    Value::Object(field)
}

/// Every turn the judge conversation serves for `transcript`, as the kind and
/// the worker turn each rules on, in the conversation's order — or `None` where
/// the run serves no judge conversation for it. What `judged_by` is read from.
fn judge_rulings(
    judges: &JudgeSources<'_>,
    transcript: &SessionTranscript<'_>,
) -> Option<Vec<(JudgeTurnKind, Option<String>)>> {
    match transcript.stored.as_ref() {
        Some(stored) => {
            if judge_links(&stored.report).is_empty() {
                return None;
            }
            let mut rulings: Vec<(JudgeTurnKind, Option<String>)> =
                JudgePlan::of(judges, transcript, stored)
                    .into_iter()
                    .map(|plan| (plan.kind, plan.rules_on))
                    .collect();
            rulings.push((JudgeTurnKind::Conclusion, last_worker_turn(transcript)));
            Some(rulings)
        }
        None => {
            let live = LiveJudge::of(judges, transcript);
            (!live.is_empty()).then(|| {
                live.into_iter()
                    .map(|turn| (turn.kind, turn.rules_on))
                    .collect()
            })
        }
    }
}

/// Each worker turn's `judged_by`: every judge turn whose `rules_on` names it,
/// in the judge conversation's order, keyed by the worker turn's id.
fn judged_by(
    judges: &JudgeSources<'_>,
    transcript: &SessionTranscript<'_>,
) -> HashMap<String, Vec<Value>> {
    let mut judged: HashMap<String, Vec<Value>> = HashMap::new();
    let conversation = judge_session(transcript.session.as_str());
    for (place, (kind, rules_on)) in judge_rulings(judges, transcript)
        .unwrap_or_default()
        .into_iter()
        .enumerate()
    {
        if let Some(turn) = rules_on {
            judged.entry(turn).or_default().push(json!({
                "conversation": conversation,
                "turn": format!("{conversation}.{place}"),
                "kind": kind.as_str(),
            }));
        }
    }
    judged
}

/// One judge turn: measured from the report, and transcribed from the
/// oneharness history record the call wrote (plan `a0`) — its prompt, its text,
/// its tool calls and its words in their place, read through the reader the
/// artifact route serves the same record through. A turn whose record no
/// source names, or whose file cannot be read, keeps the report's bounds and
/// usage and says why in `assistant`.
fn judge_turn(
    judges: &JudgeSources<'_>,
    id: &str,
    index: usize,
    report: &judge::Report,
    plan: &JudgePlan<'_>,
    settled_at: &str,
) -> Value {
    let link = &plan.link;
    let entry = attributed(
        report,
        judge::TelemetryRole::Judge,
        link.turn_index,
        link.judge.as_deref(),
    );
    let ran = ran_candidate(
        report,
        judge::TelemetryRole::Judge,
        link.turn_index,
        link.judge.as_deref(),
    );
    let recorded = plan.located.as_ref().map(|located| {
        RecordedTurn::of(
            &transcript::session(&located.0),
            plan.record.as_ref(),
            judges.clock(&located.0),
        )
    });
    let (user, assistant, tools, agent_events, replied, file_changes) = match recorded {
        Some(RecordedTurn {
            prompt,
            said,
            tools,
            agent_events,
            replied,
            file_changes,
            unavailable: None,
        }) => (
            prompt,
            said.filter(|said| !said.is_empty()),
            tools,
            agent_events,
            replied,
            file_changes,
        ),
        Some(RecordedTurn {
            unavailable: Some(note),
            ..
        }) => (
            String::new(),
            Some(note),
            Vec::new(),
            None,
            None,
            Vec::new(),
        ),
        None => (
            String::new(),
            Some(NO_JUDGE_HISTORY.to_owned()),
            Vec::new(),
            None,
            None,
            Vec::new(),
        ),
    };
    // The bounds the report observed; where it observed none, the history
    // record's own, and the settlement where that holds none either.
    let observed = !link.started_at.is_empty();
    let started_at = if observed {
        Some(link.started_at.clone())
    } else {
        plan.record
            .as_ref()
            .and_then(|record| record.started_at.clone())
    };
    let finished_at = if observed {
        link.finished_at.clone()
    } else {
        plan.record
            .as_ref()
            .and_then(|record| record.finished_at.clone())
    };
    let timestamp = finished_at
        .clone()
        .or_else(|| started_at.clone())
        .unwrap_or_else(|| settled_at.to_owned());
    let mut turn = json!({
        "assistant": assistant,
        "durationMs": ran.and_then(|candidate| candidate.duration_ms),
        "failureKind": ran.and_then(|candidate| candidate.failure_kind.clone()),
        "finishedAt": finished_at,
        // The identity that ran this turn, as the report's own attribution
        // composed it. Empty where no candidate ran, which the report says by
        // recording none.
        "harness": entry.and_then(|entry| entry.ran.clone()).unwrap_or_default(),
        "id": format!("{id}.{index}"),
        "judge": judge_field(plan.kind, worker_of(id), plan.rules_on.as_deref()),
        "model": ran.and_then(|candidate| candidate.model.clone()),
        // Each reasoning is one of the turn's `agentEvents` (schema 30).
        "reasoning": Value::Null,
        "startedAt": started_at,
        // oneharness's own status token for the invocation, which is the only
        // account of how this turn ended that any record holds. `unknown` where
        // the report attributes no candidate to it — the same word this crate
        // serves for a state nothing recorded.
        "status": ran.map_or("unknown", |candidate| candidate.status.as_str()),
        "timestamp": timestamp,
        "tools": tools,
        "unknown": with_attribution(Map::new(), entry),
        "usage": candidate_usage(ran.and_then(|candidate| candidate.usage.as_ref())),
        "user": user,
    });
    if let Some(events) = agent_events {
        turn["agentEvents"] = events;
    }
    if let Some(replied) = replied {
        turn["repliedAt"] = json!(replied);
    }
    if !file_changes.is_empty() {
        turn["fileChanges"] = Value::Array(file_changes);
    }
    turn
}

/// The worker session a judge conversation's id was spelled from.
fn worker_of(judge: &str) -> &str {
    judge
        .strip_suffix(JUDGE_PARTY.as_str())
        .and_then(|head| head.strip_suffix('.'))
        .unwrap_or(judge)
}

/// The conclusion's text: the closing assessment, every criterion with its
/// verdict and reason, and why the supervisor completed — as Markdown, the way a
/// reader is shown a turn's text.
fn conclusion_text(report: &judge::Report) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(assessment) = report.assessment.as_deref().filter(|text| !text.is_empty()) {
        parts.push(assessment.to_owned());
    }
    if !report.verdicts.is_empty() {
        let lines: Vec<String> = report
            .verdicts
            .iter()
            .map(|named| {
                let verdict = match named.verdict.value {
                    judge::JudgeValue::Bool(true) => "met".to_owned(),
                    judge::JudgeValue::Bool(false) => "not met".to_owned(),
                    judge::JudgeValue::Number(score) => format!("scored {score}"),
                };
                format!(
                    "- {} — **{verdict}**: {}",
                    named.criterion, named.verdict.reason
                )
            })
            .collect();
        parts.push(format!("**Verdicts**\n\n{}", lines.join("\n")));
    }
    if let Some(reason) = report.completion_reason.as_deref() {
        parts.push(format!("**Completion reason:** {reason}"));
    }
    parts.join("\n\n")
}

/// The turn a judge conversation closes on: what the report keys to the
/// *dispatch* rather than to any turn of it.
///
/// Served whole — a report-backed read is not bounded the way an artifact's bytes
/// are — with bounds and usage absent, because a verdict call is not one of the
/// invocations the telemetry attributes to a turn. Its verdicts and completion
/// reason are its `assistant` text, and stay on `unknown` as they were served.
fn judge_conclusion(
    id: &str,
    index: usize,
    settlement: &Envelope,
    report: &judge::Report,
    rules_on: Option<String>,
) -> Value {
    let verdicts: Vec<Value> = report
        .verdicts
        .iter()
        .map(|named| {
            json!({
                "criterion": named.criterion,
                "kind": named.kind.as_str(),
                "value": named.verdict.value,
                "reason": named.verdict.reason,
            })
        })
        .collect();
    let text = conclusion_text(report);
    json!({
        "assistant": (!text.is_empty()).then_some(text),
        "durationMs": Value::Null,
        "failureKind": Value::Null,
        "finishedAt": Value::Null,
        "harness": "onejudge",
        "id": format!("{id}.{index}"),
        "judge": judge_field(JudgeTurnKind::Conclusion, worker_of(id), rules_on.as_deref()),
        "model": Value::Null,
        "reasoning": Value::Null,
        "startedAt": Value::Null,
        "status": graph::MEMBER_SETTLED,
        // The moment the report was written, which is the settlement's own: the
        // conclusion is stamped by nothing else, and the field is required.
        "timestamp": settlement.ts,
        "tools": Vec::<Value>::new(),
        "unknown": json!({
            "verdicts": verdicts,
            "completionReason": report.completion_reason,
            "stoppedEarly": report.stopped_early,
        }),
        "usage": Map::new(),
        "user": "",
    })
}

/// One judge call of a dispatch still running, before it is served: which kind
/// it is, the worker turn it rules on, where its oneharness history record is,
/// and when it began.
struct LiveJudge {
    kind: JudgeTurnKind,
    rules_on: Option<String>,
    history: Option<(ArtifactId, Located)>,
    at: String,
}

impl LiveJudge {
    /// Every judge call the member has begun so far, in the order each began —
    /// a supervisor's or the verdict judge's, finished or still running.
    ///
    /// Read first off the run's pointer file, whose line the engine writes as
    /// each call **begins**, under the labels onejudge stamps on it
    /// (`labels.role`, `labels.session`, `labels.turn`): it is the one record
    /// naming a call while it runs, which is what lets a reader watch the judge
    /// work as they watch the worker (the user's ruling on live judge
    /// conversations). A run whose pointer file names none for the session is
    /// read off its `oneharness-session` records instead, each a supervisor's
    /// unless its closing record names the verdict call.
    fn of(judges: &JudgeSources<'_>, transcript: &SessionTranscript<'_>) -> Vec<Self> {
        let pointed = Self::pointed(judges, transcript);
        if !pointed.is_empty() {
            return pointed;
        }
        judges
            .relayed(transcript.session.as_str(), JUDGE_PARTY)
            .iter()
            .copied()
            .map(|event| {
                let history = relayed_history(event)
                    .and_then(|id| ArtifactId::try_from(id).ok())
                    .zip(relayed_location(event));
                let kind = JudgeTurnKind::labelled(
                    history
                        .as_ref()
                        .and_then(|(id, located)| located.closing_record(id))
                        .as_ref(),
                )
                .unwrap_or(JudgeTurnKind::Supervisor);
                let number = relayed_turn(event).unwrap_or_default();
                Self {
                    kind,
                    rules_on: ruled_on(transcript, kind, number),
                    history,
                    at: event.ts.clone(),
                }
            })
            .collect()
    }

    /// The judge calls the run's pointer file names for this session, in the
    /// order they began.
    fn pointed(judges: &JudgeSources<'_>, transcript: &SessionTranscript<'_>) -> Vec<Self> {
        let mut calls: Vec<Self> = judges
            .pointed(transcript.session.as_str())
            .into_iter()
            .filter_map(|pointed| {
                let labels = pointed.labels.as_map();
                let kind = JudgeTurnKind::of_word(labels.get(graph::ROLE)?)?;
                let number = labels
                    .get(graph::TURN)
                    .and_then(|turn| turn.parse::<u64>().ok())
                    .unwrap_or_default();
                let run = pointed.runs.last()?;
                let id = ArtifactId::try_from(run.history_id.to_string().as_str()).ok()?;
                let located = Located::of(
                    Some(&pointed.history_dir),
                    &pointed.history_project,
                    &pointed.history_session,
                    id.as_str(),
                )?;
                Some(Self {
                    kind,
                    rules_on: ruled_on(transcript, kind, number),
                    history: Some((id, located)),
                    at: run.started.to_string(),
                })
            })
            .collect();
        calls.sort_by(|left, right| left.at.cmp(&right.at));
        calls
    }
}

/// The judge's conversation for a dispatch that has not settled, or `None`
/// where the member has recorded no judge call yet.
///
/// Each turn is its `oneharness-session` record's invocation, read whole through
/// the reader the artifact route serves it through — prompt, text, tools, words,
/// bounds, model and usage, as that history record holds them — and named for
/// the worker turn it rules on (plan `a0`). No conclusion: the report it is
/// read from does not exist until the member settles, and then the settled
/// reading replaces this one whole.
fn live_judge_conversation(
    view: &Run<'_>,
    declared: &DeclaredMembers,
    judges: &JudgeSources<'_>,
    transcript: &SessionTranscript<'_>,
    events: &[&Envelope],
) -> Option<Value> {
    let live = LiveJudge::of(judges, transcript);
    let last_kind = live.last()?.kind;
    let first_at = live.first()?.at.clone();
    let session = transcript.session.as_str();
    let id = judge_session(session);
    let first = events.first().copied();
    let mut harnesses: Vec<Value> = Vec::new();
    let mut running = false;
    let turns: Vec<Value> = live
        .into_iter()
        .enumerate()
        .map(|(index, judged)| {
            let served = judged.history.and_then(|(history, located)| {
                let clock = judges.clock(&located.0);
                harness_session(located, clock, &history, &judged.at)
            });
            let mut turn = served
                .and_then(|mut served| served["turns"].as_array_mut()?.pop())
                .unwrap_or_else(|| {
                    json!({
                        "assistant": NO_JUDGE_HISTORY,
                        "failureKind": Value::Null,
                        "harness": "oneharness",
                        "model": Value::Null,
                        "reasoning": Value::Null,
                        "status": "unknown",
                        "timestamp": judged.at,
                        "tools": [],
                        "unknown": {},
                        "usage": {},
                        "user": "",
                    })
                });
            running |= turn["status"] == json!("running");
            if !harnesses.contains(&turn["harness"]) {
                harnesses.push(turn["harness"].clone());
            }
            turn["id"] = json!(format!("{id}.{index}"));
            turn["judge"] = judge_field(judged.kind, session, judged.rules_on.as_deref());
            turn
        })
        .collect();
    let started_at = turns
        .first()
        .and_then(|turn| turn["startedAt"].as_str().map(str::to_owned))
        .unwrap_or(first_at);
    let mut attribution = Map::new();
    attribution.insert("runId".into(), json!(view.paths.run));
    if let Some(step) = first.and_then(|event| event.labels.step.clone()) {
        attribution.insert("stepId".into(), json!(step));
    }
    let node = first.and_then(|event| event.labels.node.clone());
    if let Some(node) = &node {
        attribution.insert("nodeId".into(), json!(node));
    }
    attribution.insert("launchId".into(), json!(view.paths.run));
    attribution.insert(
        "launcher".into(),
        json!(launcher_word(&view.whole.launch.launcher)),
    );
    attribution.insert("transportRole".into(), json!(JUDGE_PARTY.as_str()));
    if let Some(role) = first.and_then(|event| declared.role_of(event)) {
        attribution.insert("agentRole".into(), json!(role));
    }
    attribution.insert("parentConversationId".into(), json!(session));
    // Still running: nothing has closed the judge's side of the dispatch.
    attribution.insert("finishedAt".into(), Value::Null);
    Some(json!({
        "conversation": {
            "canContinue": false,
            "harnesses": harnesses,
            "id": id,
            "name": node.unwrap_or_else(|| view.paths.run.clone()),
            "project": view.paths.run,
            "startedAt": started_at,
            // A call still writing its record is the judge at work; otherwise
            // the last call's own kind of turn is what the judge last did.
            "state": if running { "running" } else { last_kind.as_str() },
            "turns": turns,
        },
        "attribution": Value::Object(attribution),
    }))
}

/// The judge conversation one session serves, settled or still running.
fn judge_conversation_of(
    view: &Run<'_>,
    declared: &DeclaredMembers,
    judges: &JudgeSources<'_>,
    transcript: &SessionTranscript<'_>,
    events: &[&Envelope],
) -> Option<Value> {
    match transcript.stored.as_ref() {
        Some(stored) => judge_conversation(view, declared, judges, transcript, events, stored),
        None => live_judge_conversation(view, declared, judges, transcript, events),
    }
}

/// One conversation by id, or `None` when the run records none by that name.
///
/// Only the asked-for conversation is built: every other session's turns, and
/// every other judge's history files, go unread. A worker session's own id wins
/// over a judge conversation spelled the same, which only a member literally
/// named for the judge transport could make.
#[must_use]
pub(crate) fn conversation_over(
    view: &Run<'_>,
    declared: &DeclaredMembers,
    id: &ConversationId,
) -> Option<Value> {
    let transcripts = Transcripts::of(view, declared);
    if let Some(session) = transcripts.session(id.as_str()) {
        return Some(conversation_document(
            view,
            declared,
            &transcripts.judges,
            session,
            &session.records,
        ));
    }
    let worker = id
        .as_str()
        .strip_suffix(JUDGE_PARTY.as_str())
        .and_then(|head| head.strip_suffix('.'))?;
    let session = transcripts.session(worker)?;
    judge_conversation_of(
        view,
        declared,
        &transcripts.judges,
        session,
        &session.records,
    )
}

/// `conversation`, over everything `view` read: the whole merged store.
#[must_use]
pub fn conversation(
    view: &RunView,
    declared: &DeclaredMembers,
    id: &ConversationId,
) -> Option<Value> {
    conversation_over(&Run::of(view), declared, id)
}

/// One recorded artifact's bounded tail, or `None` when the run records none.
///
/// The id has already crossed the trust boundary as an [`ArtifactId`], so it is
/// a bare path segment; it is still resolved only against the ids the run's own
/// records name — the artifacts its envelopes recorded, and the sessions its
/// pointer file names — so a well-formed id naming a file the run never
/// produced reads nothing.
#[must_use]
pub(crate) fn artifact_over(view: &Run<'_>, id: &ArtifactId) -> Option<Value> {
    let recorded = view.events.iter().find_map(|event| {
        event
            .artifacts
            .iter()
            .find(|artifact| wire_artifact_id(view.paths, &artifact.id) == id.as_str())
            .map(|artifact| (event, artifact))
    });
    let (kind, bytes) = match recorded {
        // A oneharness session is not bytes this crate tails: it is one
        // invocation read whole, entry by entry, through the engine's resolver,
        // and served as the conversation turn it was.
        Some((event, recorded))
            if ReferenceKind::of(&recorded.kind) == ReferenceKind::OneharnessSession =>
        {
            let located = relayed_location(event)?;
            let clock = JudgeSources::of(*view).clock(&located.0);
            return harness_session(located, clock, id, &event.ts);
        }
        // A refused edit's complete refusal, which the engine kept as a JSON
        // string in the run's reports directory: served whole, as the text it is.
        Some((_, recorded)) if ReferenceKind::of(&recorded.kind) == ReferenceKind::Refusal => {
            return refusal_text(view.paths, &recorded.id).map(|content| {
                json!({
                    "id": id.as_str(),
                    "kind": ReferenceKind::Refusal.as_str(),
                    "content": content,
                    "truncated": false,
                })
            });
        }
        Some((event, recorded)) => {
            let kind = ReferenceKind::of(&recorded.kind);
            (kind, artifact_bytes(view, event, id, kind)?)
        }
        // No envelope recorded it, so it is a session only the run's pointer
        // file names — a nested harness turn, or a judge's own — which the
        // agents routes serve an entry for and this resolves on the same terms
        // as a relayed one, through the three fields the pointer line spells
        // exactly as the `oneharness-session` record does.
        None => {
            let (location, started) = pointed_location(view.paths, id)?;
            let clock = JudgeSources::of(*view).clock(&location.0);
            return harness_session(location, clock, id, &started);
        }
    };
    // A transcript and a report are served whole; a log is served as its end,
    // because a producer promises no size for one.
    let whole = matches!(
        kind,
        ReferenceKind::Conversation | ReferenceKind::WorkerReport
    );
    let truncated = !whole && bytes.len() > ARTIFACT_TAIL_BYTES;
    let tail = if whole {
        &bytes[..]
    } else {
        &bytes[bytes.len().saturating_sub(ARTIFACT_TAIL_BYTES)..]
    };
    Some(json!({
        "id": id.as_str(),
        "kind": kind.as_str(),
        "content": String::from_utf8_lossy(tail),
        "truncated": truncated,
    }))
}

/// The id an envelope's artifact is served under.
///
/// A producing library's own id is opaque and served as recorded — except one the
/// engine kept itself: `Journal::artifact` records the absolute path of the file it
/// wrote in the run's reports directory, which no route can be asked for and which
/// is a location on the producing host. That one is named by its file name, unique
/// within the directory, and [`artifact_over`] resolves it back only against the
/// run's own envelopes, so a name the run never recorded reads nothing.
fn wire_artifact_id<'a>(paths: &RunPaths, recorded: &'a str) -> &'a str {
    kept_report(paths, recorded).unwrap_or(recorded)
}

/// The file name of a recorded artifact id that is a file the engine kept in a run's
/// reports directory: an absolute path whose parent is a directory of the name the
/// SDK gives that directory. Read only through [`refusal_text`], which looks for it
/// in this run's own reports directory and never at the path the record spelled, so
/// a run directory moved since it was written still serves what it kept.
fn kept_report<'a>(paths: &RunPaths, recorded: &'a str) -> Option<&'a str> {
    let path = Path::new(recorded);
    let reports = paths.reports_dir();
    let parent = path.parent()?;
    (path.is_absolute()
        && parent.file_name().is_some()
        && parent.file_name() == reports.file_name())
    .then(|| path.file_name()?.to_str())
    .flatten()
    .filter(|name| ArtifactId::try_from(*name).is_ok())
}

/// A refused edit's complete refusal: the JSON string the engine kept for it, read
/// from this run's reports directory under the name it was kept by, only where the
/// file resolves inside that directory, and `None` where it is missing or is not a
/// JSON string.
fn refusal_text(paths: &RunPaths, recorded: &str) -> Option<String> {
    let name = kept_report(paths, recorded)?;
    let reports = fs::canonicalize(paths.reports_dir()).ok()?;
    let resolved = fs::canonicalize(reports.join(name)).ok()?;
    if resolved.parent() != Some(reports.as_path()) {
        return None;
    }
    let bytes = fs::read(resolved).ok()?;
    serde_json::from_slice::<String>(&bytes).ok()
}

/// `artifact`, over everything `view` read: the whole merged store.
#[must_use]
pub fn artifact(view: &RunView, id: &ArtifactId) -> Option<Value> {
    artifact_over(&Run::of(view), id)
}

/// One recorded artifact's bytes, read from wherever the producing library said
/// it stored them.
///
/// A settled member's report is the one kind this run holds a copy of: the SDK
/// copies it into the run's own storage as the settlement is ingested, and
/// [`RunPaths::report_for`] is the published name of that copy — derived from
/// the envelope the artifact was recorded on, because **the artifact id names
/// the stream and not the seq**, so nothing about the id alone locates the file.
/// The sanitiser behind that name is private to `onepipeline` on purpose and is
/// never restated here: writer and reader share one implementation of it rather
/// than two that happen to agree.
///
/// A oneharness session is the kind whose bytes are *not* a file this crate
/// picks: they are one record inside the history store oneharness itself keeps,
/// read through that library — see [`harness_session`].
///
/// Everything else is a log the producing library stored beside the run, under
/// its own id.
///
/// [`RunPaths::report_for`]: onepipeline::views::RunPaths::report_for
fn artifact_bytes(
    view: &Run<'_>,
    event: &Envelope,
    id: &ArtifactId,
    kind: ReferenceKind,
) -> Option<Vec<u8>> {
    // Listed rather than defaulted: where a kind's bytes live is a decision, and
    // a kind added to the vocabulary must be made to answer it rather than
    // inheriting an answer that happens to compile.
    let path = match kind {
        ReferenceKind::WorkerReport => report_path(view, event),
        // Read whole by `artifact_over` before it asks for bytes.
        ReferenceKind::OneharnessSession | ReferenceKind::Refusal => return None,
        ReferenceKind::Conversation | ReferenceKind::GateLog | ReferenceKind::Pr => {
            view.paths.dir.join("artifacts").join(id.as_str())
        }
    };
    fs::read(&path).ok()
}

/// Where the run keeps its copy of the report one settlement stored.
///
/// The SDK's own published name for that copy, called on the envelope the report
/// was recorded on and never restated: **the artifact id names the stream and not
/// the seq**, so nothing about the id alone locates the file, and the sanitiser
/// behind the name is private to `onepipeline` on purpose. One function because
/// two readers want it — the artifact route serves its bytes, and a transcript
/// reads the document inside it.
fn report_path(view: &Run<'_>, settlement: &Envelope) -> std::path::PathBuf {
    view.paths.report_for(&settlement.stream, settlement.seq)
}

/// Where one relayed `oneharness-session` record says its invocation was recorded.
fn relayed_location(event: &Envelope) -> Option<Located> {
    let field = |name: &str| event.payload.get(name).and_then(Value::as_str);
    Located::of(
        field("history_dir"),
        field("history_project")?,
        field("history_session")?,
        field("history_id")?,
    )
}

/// Where the run's pointer file says the invocation `id` was recorded, and when it
/// began.
///
/// The pointer line carries `history_dir`, `history_project` and
/// `history_session` in the same spelling as the relayed record, so the one
/// reading serves both; the file is read through the SDK's own `verbs::agents`,
/// which opens the pointer file and nothing else. A run with no pointer file
/// names nothing, and so does a file this build cannot read: an artifact route
/// answers a session that is there or `404`, never the file's own refusal.
fn pointed_location(paths: &RunPaths, id: &ArtifactId) -> Option<(Located, String)> {
    let agents = onepipeline::verbs::agents(paths, AgentScope::Run).ok()?;
    pointed_in(&agents, id)
}

/// [`pointed_location`], over a pointer file already read.
fn pointed_in(agents: &onepipeline::verbs::Agents, id: &ArtifactId) -> Option<(Located, String)> {
    agents.sessions.iter().find_map(|session| {
        let run = session
            .runs
            .iter()
            .find(|run| run.history_id.to_string() == id.as_str())?;
        let located = Located::of(
            Some(&session.history_dir),
            &session.history_project,
            &session.history_session,
            id.as_str(),
        )?;
        Some((located, run.started.to_string()))
    })
}

/// A history location a record named, proved readable before anything reads it.
///
/// `history_project` and `history_session` come off a record, which is external
/// input exactly as a URL is: each is held to a bare name, and the file they name
/// is proved to land under the store the record named — a bare name still lands
/// anywhere if a component of it is a symlink — before the resolver opens it.
/// `src/AGENTS.md` holds why the record alone names the store and why this reads
/// without locking.
struct Located(oneagentgraph::event::Transcript);

impl Located {
    // llmlint: ignore-block[authorization_enforced_server_side] there is no principal to authorize: `docs/contract.md` defines an unauthenticated server acting as one session, so a check here would be an access model this crate invented for itself. Nothing a reader sends reaches this path — the id must be one the run's own envelopes or the run's own pointer file recorded, and the store, project and session are read off that record — and what the record names is confined below before it is opened.
    // llmlint: ignore[comments_earn_their_place] the sentence the rule objects to is the one the manager required survive: the checks are on how a record *spelled* a path, and a bare name that climbs nowhere still lands anywhere if a component is a symlink, so the resolved path is proved under a `StoreRoot` before it is opened. That sentence is what stops a future reader relaxing the confinement.
    /// **The one thing that must not be relaxed here:** the checks are on how a
    /// record *spelled* a path, and a bare name that climbs nowhere still lands
    /// anywhere if a component of it is a symlink, so the resolved path is proved
    /// under a [`StoreRoot`] before it is opened.
    fn of(
        history_dir: Option<&str>,
        history_project: &str,
        history_session: &str,
        history_id: &str,
    ) -> Option<Self> {
        // Checked first: it is what the refusal below is logged under, and a
        // record's bytes must not reach the operator's log unchecked.
        let history_id = ArtifactId::try_from(history_id).ok()?;
        // An empty value names no store, which is what oneharness itself reads
        // `history_dir = ""` as, so it falls back rather than being refused.
        let named = match history_dir.filter(|value| !value.is_empty()) {
            Some(named) => Some(NamedStore::try_from(named).ok()?),
            None => None,
        };
        let dir = history::resolve_dir(named.as_ref().map(NamedStore::as_str))?;
        let project = PathSegment::try_from(history_project).ok()?;
        let session = PathSegment::try_from(history_session).ok()?;
        if let Some(store) = StoreRoot::read(&dir) {
            if let Some(listed) =
                history::find_session_path(&dir, Some(project.as_str()), session.as_str())
                    .ok()
                    .flatten()
            {
                // Where it landed is deliberately absent — an operator needs to
                // know their journal carries a pointer that escapes, and a reader
                // must not be told what is on the host by reading the answer.
                if let Confined::Escaped = store.confine(&listed) {
                    eprintln!(
                        "onepipeline-api: artifact {}: refusing a oneharness session that resolves outside the store its record named",
                        history_id.as_str()
                    );
                    return None;
                }
            }
        }
        serde_json::from_value(json!({
            "history_dir": dir.to_string_lossy(),
            "history_project": project.as_str(),
            "history_session": session.as_str(),
            "history_id": history_id.as_str(),
        }))
        .ok()
        .map(Self)
    }
    // llmlint: ignore-end[authorization_enforced_server_side]

    /// The history file this names, proved to land under its store.
    fn file(&self) -> Option<std::path::PathBuf> {
        let location = &self.0;
        let store = StoreRoot::read(Path::new(&location.history_dir))?;
        let listed = history::find_session_path(
            Path::new(&location.history_dir),
            Some(&location.history_project),
            &location.history_session,
        )
        .ok()
        .flatten()?;
        match store.confine(&listed) {
            Confined::Under(path) => Some(path.as_path().to_owned()),
            Confined::Escaped | Confined::Missing => None,
        }
    }

    /// The record oneharness closed the invocation `id` with, read from the file
    /// this names ([`closing_record`]).
    fn closing_record(&self, id: &ArtifactId) -> Option<HistoryRecord> {
        closing_record(
            Some(&self.0.history_dir),
            &self.0.history_project,
            &self.0.history_session,
            id,
        )
    }
}

/// The history file `location` names, held to the confinement every history read is.
fn session_file(location: &oneagentgraph::event::Transcript) -> Option<std::path::PathBuf> {
    Located::of(
        Some(&location.history_dir),
        &location.history_project,
        &location.history_session,
        &location.history_id.to_string(),
    )?
    .file()
}

/// What one oneharness invocation's closing record says *about* it — when it
/// began and finished, the harness and model that ran it, how it ended and what
/// it spent — and `None` for an invocation that has not closed.
///
/// Facts only: what the invocation *said* is read through the engine's resolver
/// ([`harness_session`]), which carries none of these. Read through the same
/// confinement every history read here is, and through
/// [`history::read_session_display`], which takes no lock.
fn closing_record(
    history_dir: Option<&str>,
    history_project: &str,
    history_session: &str,
    id: &ArtifactId,
) -> Option<HistoryRecord> {
    let located = Located::of(history_dir, history_project, history_session, id.as_str())?;
    let path = located.file()?;
    // Only a finished run carries a `history_id`: an entry still in flight is
    // keyed by its `run_id` and has no closing stamps to read.
    history::read_session_display(path.as_path())
        .ok()?
        .into_iter()
        .find_map(|entry| match entry {
            HistoryShowEntry::Record(record) if record.history_id.to_string() == id.as_str() => {
                Some(record)
            }
            _ => None,
        })
}

/// What one oneharness invocation's history file recorded, as the fields of the
/// conversation turn it was: the one reading the artifact route and a judge turn
/// both serve, so the two cannot describe one invocation differently.
struct RecordedTurn {
    /// The prompt it was given, or the resolver's `transcript unavailable` line.
    prompt: String,
    /// What it closed with; `None` for an invocation still running.
    said: Option<String>,
    /// Every tool entry it recorded, in the wire's tool-event shape.
    tools: Vec<Value>,
    /// Its words in their place among those tools (schema 30).
    agent_events: Option<Value>,
    /// When it said what it closed with, where a record places that.
    replied: Option<String>,
    /// What changed on disk while it ran.
    file_changes: Vec<Value>,
    /// The resolver's line, where nothing at all of the invocation could be read.
    unavailable: Option<String>,
}

impl RecordedTurn {
    /// `read`, with each tool entry's terminal `status` and call identity taken
    /// from `record`'s events where the record carries them — the resolver
    /// reads neither, and a failed call must read as failed.
    /// Each call carries when it ran, off `clock`.
    fn of(read: &transcript::Session, record: Option<&HistoryRecord>, clock: calls::Clock) -> Self {
        let recorded = |index: u64| {
            record
                .and_then(|record| record.events.as_deref())
                .and_then(|events| {
                    events
                        .iter()
                        .find(|event| u64::try_from(event.index).ok() == Some(index))
                })
        };
        let unavailable = match (&read.instruction, &read.closed) {
            (transcript::Read::Unavailable(_), None | Some(transcript::Read::Unavailable(_)))
                if read.events.is_empty() =>
            {
                Some(read.instruction.description())
            }
            _ => None,
        };
        let words = Words::recorded(read).placed(|index| clock.said(index));
        let mut tools = Vec::new();
        for (index, event) in &read.events {
            match event.text() {
                // An entry that is not a tool's is one of the agent's words, which
                // [`Words::recorded`] read above.
                Some(text) => {
                    if let Some(kind) = transcript::tool_kind(text) {
                        let (input, output) = event.tool().unwrap_or_default();
                        let mut tool = json!({
                            "index": index,
                            "kind": transcript::kind_word(kind),
                            "name": transcript::tool_name(text),
                            "input": input,
                            "output": output,
                        });
                        if let Some(closed) = recorded(*index) {
                            if let Some(status) = closed
                                .status
                                .and_then(|status| serde_json::to_value(status).ok())
                            {
                                tool["status"] = status;
                            }
                            if let Some(identity) = &closed.tool_call_id {
                                tool["toolCallId"] = json!(identity);
                            }
                        }
                        tools.push(calls::Entry::recorded(tool, 0));
                    }
                }
                None => tools.push(calls::Entry::recorded(
                    json!({
                        "index": index,
                        "kind": graph::TOOL_RESULT,
                        "name": null,
                        "input": null,
                        "output": event.description(),
                    }),
                    0,
                )),
            }
        }
        let clocks = [clock];
        let file_changes = file_changes::of_turn(&clocks, &[]);
        let tools = calls::Calls::of(tools).timed(&clocks);
        let said = read.closed.as_ref().map(transcript::Read::words);
        let (agent_events, replied) =
            words.agent_events(said.as_deref().filter(|said| !said.is_empty()), &tools);
        Self {
            prompt: read.instruction.words(),
            said,
            tools,
            agent_events,
            replied,
            file_changes,
            unavailable,
        }
    }
}

/// One oneharness invocation served as the conversation turn it was, and what it
/// was read from: its prompt, what it closed with, and the resolver's line where
/// nothing of it could be read.
struct HarnessTurn {
    /// The turn, in the shape a conversation's `turns` hold.
    turn: Value,
    /// The prompt it was given.
    prompt: String,
    /// What it closed with, where it has closed.
    said: Option<String>,
    /// The resolver's line, where nothing at all of the invocation could be read.
    unavailable: Option<String>,
}

/// The invocation `location` names, read whole through the engine's resolver
/// and served as one conversation turn under `id`.
///
/// `record` is the invocation's closing record, which carries its facts — the
/// harness, model, status, timings and usage — and `None` for one still in
/// flight, whose turn is stamped `at` and reads as `running` until it closes.
fn harness_turn(
    location: &oneagentgraph::event::Transcript,
    record: Option<&HistoryRecord>,
    clock: calls::Clock,
    id: &str,
    at: &str,
) -> HarnessTurn {
    let read = transcript::session(location);
    let RecordedTurn {
        prompt,
        said,
        tools,
        agent_events,
        replied,
        file_changes,
        unavailable,
    } = RecordedTurn::of(&read, record, clock);
    let fact = |name: &str| {
        record
            .and_then(|record| serde_json::to_value(record).ok())
            .and_then(|record| record.get(name).cloned())
            .unwrap_or(Value::Null)
    };
    let mut turn = json!({
        "assistant": said.clone().filter(|said| !said.is_empty()),
        "durationMs": fact("duration_ms"),
        "failureKind": fact("failure_kind"),
        "finishedAt": fact("finished_at"),
        "harness": record.map_or("oneharness", |record| record.harness_id.as_str()),
        "id": id,
        "model": fact("model"),
        "reasoning": Value::Null,
        "startedAt": fact("started_at"),
        "status": match record {
            Some(_) => fact("status"),
            None if read.closed.is_none() => json!("running"),
            None => json!("unknown"),
        },
        "timestamp": record.map_or(at, |record| record.timestamp.as_str()),
        "tools": tools,
        "unknown": {},
        "usage": record.map_or_else(|| json!({}), |record| json!({
            "inputTokens": record.usage.input_tokens,
            "outputTokens": record.usage.output_tokens,
            "cacheReadTokens": record.usage.cache_read_tokens,
            "cacheWriteTokens": record.usage.cache_write_tokens,
            "costUsd": record.usage.cost_usd,
        })),
        "user": prompt,
    });
    if let Some(events) = agent_events {
        turn["agentEvents"] = events;
    }
    if let Some(replied) = replied {
        turn["repliedAt"] = json!(replied);
    }
    if !file_changes.is_empty() {
        turn["fileChanges"] = Value::Array(file_changes);
    }
    HarnessTurn {
        turn,
        prompt,
        said,
        unavailable,
    }
}

/// The oneharness invocation one `oneharness_session` artifact names, read whole
/// through the engine's resolver and served as the one conversation turn it was:
/// the prompt it was given, every event it recorded, and what it closed with.
///
/// `turns` is that turn, structured and whole. `content` is the invocation's own
/// closing record — its harness, model, status, timings and usage — as JSON,
/// whole and never tailed, with its prompt and reply the resolver's and its
/// events left to `turns`. A pointer at a file or an entry the store no longer holds is
/// served, not refused: its turn says `transcript unavailable: <path>: <why>` in
/// the prompt's place, which is the resolver's own line, so a reader is told what
/// is gone rather than shown nothing. `None` only for a pointer this API will not
/// follow — one that climbs, carries a separator or resolves out of its store.
fn harness_session(
    located: Located,
    clock: calls::Clock,
    id: &ArtifactId,
    at: &str,
) -> Option<Value> {
    let location = &located.0;
    let record = closing_record(
        Some(&location.history_dir),
        &location.history_project,
        &location.history_session,
        id,
    );
    let HarnessTurn {
        turn,
        prompt,
        said,
        unavailable,
    } = harness_turn(location, record.as_ref(), clock, id.as_str(), at);
    // The invocation's own record of itself, whole: its facts as oneharness
    // closed it, and its prompt and reply as the resolver reads them — its
    // events are the turn's, structured, rather than a second copy here.
    let mut content = match &record {
        Some(record) => serde_json::to_value(record).ok()?,
        None => json!({ "history_id": id.as_str(), "status": "running" }),
    };
    if let Value::Object(fields) = &mut content {
        fields.shift_remove("events");
        fields.insert("prompt".into(), json!(prompt));
        // A run that closed saying nothing recorded no text, which the resolver
        // reads as an empty one; the record's own `null` is the truer answer.
        let silent = record.as_ref().is_some_and(|record| record.text.is_none());
        fields.insert(
            "text".into(),
            match said {
                Some(said) if !(silent && said.is_empty()) => json!(said),
                _ => Value::Null,
            },
        );
    }
    let mut served = json!({
        "id": id.as_str(),
        "kind": ReferenceKind::OneharnessSession.as_str(),
        "content": serde_json::to_string_pretty(&content).ok()?,
        "truncated": false,
        "turns": [turn],
    });
    if let Some(unavailable) = unavailable {
        served["unavailable"] = json!(unavailable);
    }
    Some(served)
}

/// The scope a timeline request asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope<'a> {
    /// The run and the nodes under it.
    Run,
    /// One node's own work.
    Node(&'a NodeId),
}

/// What a span's event list is built through: the turn numbering, and the
/// reader's filter.
///
/// The filter reaches exactly here and nowhere else in the timeline. **Which
/// spans exist, where they start and end, and what status each carries are what
/// the run recorded**, and a filter must not be able to hide a node from its own
/// timeline or move the ends of a dispatch — that would be a reader's attention
/// deciding what the run did. What it narrows is the records listed inside them.
///
/// The turn numbering is likewise built over the whole store: a turn's id is its
/// position in its session's transcript, so numbering a filtered store would
/// hand a client an id that names a different turn than the one the transcript
/// route serves under it.
struct Lens<'a> {
    /// The run's paths: an artifact the engine kept under the run's reports
    /// directory is named on the wire by its file name ([`wire_artifact_id`]).
    paths: &'a RunPaths,
    turns: &'a [Option<Turn>],
    /// What the run's surfaces came to, over the whole reading rather than the
    /// records this lens lists.
    surfaces: &'a SurfaceStates,
    filter: &'a EventFilter,
    /// The run's transcripts, folded once: the judge lane is drawn over the same
    /// stored report the turns beside it were read from.
    transcripts: &'a Transcripts<'a>,
    /// Where each record of the reading sits in the merged store, when the
    /// reading is one owner's share of it.
    positions: Option<&'a [usize]>,
    /// The entries a live reading has already rendered, by merged-store
    /// position: a record is rendered into an entry once, when it arrives, and
    /// again only when the turn it belongs to is renumbered.
    rendered: Option<&'a std::cell::RefCell<Rendered>>,
    /// How much of each span's list is rendered; the rest is left out here so
    /// a window's cost follows the window, not the span.
    window: ItemsWindow,
    /// Under [`ItemsWindow::Latest`], the earliest row the share's window holds,
    /// as rows are ordered: every span lists its own rows from here on.
    since: Option<(Option<i128>, usize)>,
}

/// How much of a span's event list a reading renders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ItemsWindow {
    /// Every event, as the complete documents hold them.
    All,
    /// The latest `n` events the filter admits across every span of the share,
    /// each span listing those of them that are its own, in order, and how many
    /// it admits in all.
    Latest(usize),
    /// None at all: a span's bounds and status are read off the records, not
    /// its list.
    Nothing,
    /// None listed, and how many the filter admits counted: Overall once its
    /// rest has arrived, whose spans carry `events_total` and no rows.
    Counted,
    /// One history page's rows and those just older, across every span: rows
    /// strictly older than `before`, within `from` and `to`, the latest `limit`
    /// and one more of them. Every row the bounds admit is counted, rendered or
    /// not, into the reading's [`Rendered::counted`].
    Page {
        /// Older than this row's `(at, journal order)`.
        before: Option<(i128, u64)>,
        /// At or after this instant.
        from: Option<i128>,
        /// At or before this instant.
        to: Option<i128>,
        /// How many rows the page holds.
        limit: usize,
    },
}

/// Timeline entries a live reading has rendered, by merged-store position,
/// with the turn each was rendered under.
#[derive(Debug, Default)]
pub(crate) struct Rendered {
    pub(crate) entries: std::collections::HashMap<usize, (Option<String>, Value)>,
    /// Under [`ItemsWindow::Page`], the record of every row its bounds admit but
    /// the cursor: what its `total` counts. By record rather than row `id`, which
    /// a turn's opening and its close share.
    pub(crate) counted: HashSet<String>,
    /// Under [`ItemsWindow::Page`], the record of every row older than its cursor:
    /// the page and every page after it.
    pub(crate) older: HashSet<String>,
    /// How many entries were rendered rather than reused, since this was made.
    pub(crate) fresh: usize,
}

impl Lens<'_> {
    /// Where a record stands among history rows: its stamp, and its place in the
    /// journal, as a cursor names it.
    fn page_key(&self, index: usize, event: &Envelope) -> Option<(i128, u64)> {
        let position = self
            .positions
            .and_then(|positions| positions.get(index).copied())
            .unwrap_or(index);
        Some((millis_of(&event.ts)?, u64::try_from(position).ok()?))
    }

    /// The record a row reads, as its `record_id` names it: what a page counts its
    /// rows by, so two records served under one row `id` are two rows.
    fn row_record(event: &Envelope) -> String {
        format!("{}.{}", event.stream, event.seq)
    }

    /// The events of one span, as the reader asked for them, into `span`:
    /// its `events`, and `events_total` where the list is a window of them.
    fn fill(&self, span: &mut Map<String, Value>, events: &[(usize, &Envelope)]) {
        let (items, total) = self.listing(events);
        span.insert("events".into(), Value::Array(items));
        if let Some(total) = total {
            span.insert("events_total".into(), json!(total));
        }
    }

    /// The window's rows of one span, and how many it holds when that is not
    /// all of them.
    fn listing(&self, events: &[(usize, &Envelope)]) -> (Vec<Value>, Option<usize>) {
        if self.window == ItemsWindow::Nothing {
            return (Vec::new(), None);
        }
        if self.window == ItemsWindow::Counted {
            let total = events
                .iter()
                .filter(|(_, event)| self.filter.allows(event))
                .count();
            return (Vec::new(), Some(total));
        }
        let mut ordered = events.to_vec();
        ordered.sort_by_key(|(index, event)| (millis_of(&event.ts), *index));
        let mut total = None;
        if let ItemsWindow::Page {
            before, from, to, ..
        } = self.window
        {
            ordered.retain(|(index, event)| {
                self.filter.allows(event)
                    && self.page_key(*index, event).is_some_and(|(at, _)| {
                        from.is_none_or(|from| at >= from) && to.is_none_or(|to| at <= to)
                    })
            });
            if let Some(rendered) = self.rendered {
                let mut rendered = rendered.borrow_mut();
                for (_, event) in &ordered {
                    rendered.counted.insert(Self::row_record(event));
                }
            }
            ordered.retain(|(index, event)| {
                self.page_key(*index, event)
                    .is_some_and(|key| before.is_none_or(|before| key < before))
            });
            if let Some(rendered) = self.rendered {
                let mut rendered = rendered.borrow_mut();
                for (_, event) in &ordered {
                    rendered.older.insert(Self::row_record(event));
                }
            }
            if let Some(since) = self.since {
                ordered.retain(|(index, event)| (millis_of(&event.ts), *index) >= since);
            }
        }
        if let ItemsWindow::Latest(latest) = self.window {
            ordered.retain(|(_, event)| self.filter.allows(event));
            total = Some(ordered.len());
            match self.since {
                Some(since) => {
                    ordered.retain(|(index, event)| (millis_of(&event.ts), *index) >= since);
                }
                None => {
                    ordered.drain(..ordered.len().saturating_sub(latest));
                }
            }
        }
        let items = ordered
            .iter()
            .filter(|(_, event)| self.filter.allows(event))
            .map(|(index, event)| {
                let position = self
                    .positions
                    .and_then(|positions| positions.get(*index).copied())
                    .unwrap_or(*index);
                let Some(rendered) = self.rendered else {
                    return timeline_event(*index, position, event, self);
                };
                // A surface's entry changes when a later record of it arrives, so
                // it is rendered afresh rather than read back.
                if may_belong_to_surface(event) {
                    return timeline_event(*index, position, event, self);
                }
                let turn = self
                    .turns
                    .get(*index)
                    .and_then(Option::as_ref)
                    .map(|turn| turn.id.clone());
                let mut rendered = rendered.borrow_mut();
                if let Some((held, entry)) = rendered.entries.get(&position) {
                    if *held == turn {
                        return entry.clone();
                    }
                }
                let entry = timeline_event(*index, position, event, self);
                rendered.fresh += 1;
                rendered.entries.insert(position, (turn, entry.clone()));
                entry
            })
            .collect();
        (items, total)
    }
}

/// The whole of `GET /api/v2/runs/{run}/timeline`'s payload.
#[must_use]
pub(crate) fn timeline_over(
    view: &Run<'_>,
    declared: &DeclaredMembers,
    scope: &Scope<'_>,
    filter: &EventFilter,
) -> Value {
    // Continued sessions can relay one producer record repeatedly. Canonicalize
    // before transcript numbering and all span folds, so duplicate journal lines
    // affect neither event addresses nor counts nor intervals.
    let mut seen = BTreeSet::new();
    let repeated = view
        .events
        .iter()
        .any(|event| !seen.insert((&event.stream, event.seq)));
    let canonical: Option<Vec<Envelope>> = repeated.then(|| {
        let mut identities = BTreeSet::new();
        view.events
            .iter()
            .filter(|event| identities.insert((&event.stream, event.seq)))
            .cloned()
            .collect()
    });
    let canonical_run = canonical.as_deref().map(|events| view.over(events));
    let view = canonical_run.as_ref().unwrap_or(view);
    let ends = Ends::of(view);
    let mut spans = timeline_spans(view, declared, scope, filter, &ends);
    for span in &mut spans {
        ends.close(span);
    }
    json!({
        "timeline_schema_version": TIMELINE_SCHEMA_VERSION,
        "run_id": view.paths.run,
        "spans": spans,
    })
}

/// The spans one timeline scope draws over `view`, before the run's end closes
/// any of them.
///
/// `view` is the whole canonical store, or one owner's share of it: the run's
/// unattached records for the run-level spans, or one node's records for its
/// spans at either scope. The transcripts every turn is numbered by are folded
/// over the same records, which hold every record of the sessions they number.
fn timeline_spans(
    view: &Run<'_>,
    declared: &DeclaredMembers,
    scope: &Scope<'_>,
    filter: &EventFilter,
    ends: &Ends,
) -> Vec<Value> {
    let transcripts = Transcripts::of(view, declared);
    let turns = turn_ids(view, &transcripts);
    let surfaces = SurfaceStates::of(&view.whole.events);
    let lens = Lens {
        paths: view.paths,
        turns: &turns,
        surfaces: &surfaces,
        filter,
        transcripts: &transcripts,
        positions: view.positions,
        rendered: None,
        window: ItemsWindow::All,
        since: None,
    };
    match scope {
        Scope::Run => run_spans(view, &lens, ends),
        Scope::Node(node) => node_spans(view, node.as_str(), &lens),
    }
}

/// Which share of a run a live timeline rebuilds, and the spans it draws.
pub(crate) enum Share<'a> {
    /// The run's own span and its unattached sessions, over the records that
    /// name no node; `first` is the first record of the whole store.
    RunLevel {
        /// Where the run started.
        first: &'a Envelope,
    },
    /// One node's spans on the run timeline.
    NodeLevel(&'a str),
    /// One node's own timeline.
    NodeScope(&'a NodeId),
}

/// The spans one share of a run draws, before the run's end closes any of them:
/// the same spans [`timeline_over`] draws for those records.
// Each argument is one input a share's build reads, all borrowed from the one
// reading; bundling them would be a struct built only to pass.
#[allow(clippy::too_many_arguments)]
pub(crate) fn share_spans(
    view: &Run<'_>,
    declared: &DeclaredMembers,
    share: &Share<'_>,
    filter: &EventFilter,
    ends: &Ends,
    rendered: &std::cell::RefCell<Rendered>,
    window: ItemsWindow,
    surfaces: &SurfaceStates,
) -> Vec<Value> {
    // A span's own fields read no transcript, so a reading that renders no list
    // does not fold one.
    let no_records = matches!(window, ItemsWindow::Nothing | ItemsWindow::Counted);
    let transcripts = if no_records {
        Transcripts::of(&(*view).over(&[]), declared)
    } else {
        Transcripts::of(view, declared)
    };
    let mut turns = if no_records {
        Vec::new()
    } else {
        turn_ids(view, &transcripts)
    };
    // A turn is numbered over its node's records, which the run's share does not hold:
    // a node's record it lists names no turn there.
    if matches!(share, Share::RunLevel { .. }) {
        for (turn, event) in turns.iter_mut().zip(view.events) {
            if event.labels.node.is_some() {
                *turn = None;
            }
        }
    }
    let since = match window {
        ItemsWindow::Page {
            before,
            from,
            to,
            limit,
        } => {
            let mut keys: Vec<(Option<i128>, usize)> = view
                .events
                .iter()
                .enumerate()
                .filter(|(index, event)| {
                    let position = view
                        .positions
                        .and_then(|positions| positions.get(*index).copied())
                        .unwrap_or(*index);
                    filter.allows(event)
                        && millis_of(&event.ts).is_some_and(|at| {
                            before.is_none_or(|before| {
                                (at, u64::try_from(position).unwrap_or(u64::MAX)) < before
                            }) && from.is_none_or(|from| at >= from)
                                && to.is_none_or(|to| at <= to)
                        })
                })
                .map(|(index, event)| (millis_of(&event.ts), index))
                .collect();
            keys.sort_unstable();
            keys.len()
                .checked_sub(limit + 1)
                .and_then(|from| keys.get(from).copied())
        }
        ItemsWindow::Latest(latest) => {
            let mut keys: Vec<(Option<i128>, usize)> = view
                .events
                .iter()
                .enumerate()
                .filter(|(_, event)| filter.allows(event))
                .map(|(index, event)| (millis_of(&event.ts), index))
                .collect();
            keys.sort_unstable();
            keys.len()
                .checked_sub(latest)
                .and_then(|from| keys.get(from).copied())
        }
        _ => None,
    };
    let lens = Lens {
        paths: view.paths,
        turns: &turns,
        surfaces,
        filter,
        transcripts: &transcripts,
        positions: view.positions,
        rendered: Some(rendered),
        window,
        since,
    };
    match share {
        Share::RunLevel { first } => run_level_spans(view, &lens, first, ends),
        Share::NodeLevel(node) => {
            node_level_spans(view, node, &format!("run.{}", view.paths.run), &lens)
        }
        Share::NodeScope(node) => node_spans(view, node.as_str(), &lens),
    }
}

/// How the run's end reaches a timeline: where it stopped, if it has, and
/// whether anything still drives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ends {
    /// The execution boundary's stamp, once there is one.
    pub(crate) end: Option<String>,
    /// Whether a driver is driving the run, or parked on it.
    pub(crate) driven: bool,
}

impl Ends {
    /// The run's end over its whole store.
    fn of(view: &Run<'_>) -> Self {
        Self {
            end: timeline_end(view).map(|end| end.ts),
            driven: matches!(
                view.liveness(),
                onepipeline::views::DriverLiveness::Driving
                    | onepipeline::views::DriverLiveness::Parked
            ),
        }
    }

    /// The run's end, from the facts a live reading keeps without re-reading
    /// the store: the latest settlement, and the last record of the kinds that
    /// decide whether a historical exit still holds.
    pub(crate) fn from_parts(
        view: &Run<'_>,
        latest_settlement: Option<(i128, &str)>,
        last_boundary: Option<&Envelope>,
    ) -> Self {
        let statuses = view.whole.state.statuses();
        let settled = !statuses.is_empty()
            && statuses.values().all(|status| {
                matches!(status.as_str(), "done" | "failed" | "cancelled" | "skipped")
            });
        let end = if settled {
            latest_settlement.map(|(_, ts)| ts.to_owned())
        } else {
            last_boundary
                .filter(|event| {
                    matches!(
                        event.kind.0.as_str(),
                        "run-stopped" | "host-shutdown" | "driver-exited"
                    )
                })
                .and_then(Moment::of)
                .map(|end| end.ts)
        };
        Self {
            end,
            driven: matches!(
                view.liveness(),
                onepipeline::views::DriverLiveness::Driving
                    | onepipeline::views::DriverLiveness::Parked
            ),
        }
    }

    /// Close one span the way the run's end closes it: an open span ends where
    /// the run did, a running one that the end cut off was stopped, and a
    /// running one nothing drives any more is undriven.
    pub(crate) fn close(&self, span: &mut Value) {
        if let Some(end) = &self.end {
            if span["ended_at"].is_null() {
                span["ended_at"] = json!(end);
                if span["status"] == "running" {
                    span["status"] = json!("stopped");
                }
            }
        }
        if !self.driven && span["ended_at"].is_null() && span["status"] == "running" {
            span["status"] = json!("undriven");
        }
    }
}

/// Whether a record is one [`timeline_end`] reads as the last word on whether a
/// historical exit still holds.
pub(crate) fn is_end_boundary(event: &Envelope) -> bool {
    event.source == Source::Pipeline
        && matches!(
            event.kind.0.as_str(),
            "run-stopped"
                | "host-shutdown"
                | "driver-exited"
                | "driver-adopted"
                | "driver-taken-over"
                | "node-dispatched"
        )
}

/// Whether a record is a node's settlement, which bounds a settled run's end.
pub(crate) fn is_settlement(event: &Envelope) -> bool {
    event.source == Source::Pipeline && event.kind.0 == "node-settled"
}

/// The epoch milliseconds a record orders by, where it can be ordered.
pub(crate) fn moment_of(event: &Envelope) -> Option<i128> {
    Moment::of(event).map(|moment| moment.at)
}

/// `timeline`, over everything `view` read: the whole merged store.
#[must_use]
pub fn timeline(
    view: &RunView,
    declared: &DeclaredMembers,
    scope: &Scope<'_>,
    filter: &EventFilter,
) -> Value {
    timeline_over(&Run::of(view), declared, scope, filter)
}

/// Add the harness sessions the SDK's pointer-file listing knows about, including
/// sessions no graph envelope relayed. Transcript references use the same bounded
/// artifact route as the former Agents tabs.
#[must_use]
pub(crate) fn timeline_harnesses_over(
    payload: Value,
    view: &Run<'_>,
    scope: &Scope<'_>,
    agents: &Agents,
) -> Value {
    let mut payload = match scope {
        Scope::Run => harnesses_where(payload, view, agents, |_| true),
        Scope::Node(wanted) => {
            harnesses_where(payload, view, agents, |node| node == Some(wanted.as_str()))
        }
    };
    if let Scope::Node(node) = scope {
        stamp_dispatch_groups(view, node.as_str(), &mut payload);
    }
    payload
}

/// The sessions a share of the run timeline holds, laid as the run timeline lays
/// them: with no `node`, the run's own — an observer graph's monitor among them —
/// and with one, that node's under its dispatches. A history page reads a share, and
/// every span the run timeline draws has to answer one.
#[must_use]
pub(crate) fn share_harnesses_over(
    payload: Value,
    view: &Run<'_>,
    node: Option<&NodeId>,
    agents: &Agents,
) -> Value {
    harnesses_where(payload, view, agents, |labelled| {
        labelled == node.map(NodeId::as_str)
    })
}

/// The sessions whose node label `keep` admits, laid after `payload`'s spans, each
/// under the latest of its node's dispatches that it started after.
fn harnesses_where(
    mut payload: Value,
    view: &Run<'_>,
    agents: &Agents,
    keep: impl Fn(Option<&str>) -> bool,
) -> Value {
    let Some(spans) = payload["spans"].as_array_mut() else {
        return payload;
    };
    // Each node's dispatches, read once: a run's thousands of sessions each find
    // their parent among them, and a scan of every span per session was most of
    // what a large run's Overall cost.
    let mut dispatches: HashMap<String, Vec<(String, Value, String)>> = HashMap::new();
    for span in spans.iter() {
        if span["kind"] == "dispatch" && span.get("harness_scope").is_none() {
            if let (Some(node), Some(started), Some(id)) = (
                span["node_id"].as_str(),
                span["started_at"].as_str(),
                span["id"].as_str(),
            ) {
                dispatches.entry(node.to_owned()).or_default().push((
                    started.to_owned(),
                    span["agent_role"].clone(),
                    id.to_owned(),
                ));
            }
        }
    }
    for session in &agents.sessions {
        let labels = session.labels.as_map();
        let node = labels.get(NODE_LABEL);
        if !keep(node.map(String::as_str)) {
            continue;
        }
        let launch_scope = labels.get(SCOPE_LABEL).map_or("observer", String::as_str);
        for run in &session.runs {
            let recorded = ArtifactId::try_from(run.history_id.to_string().as_str())
                .ok()
                .and_then(|id| {
                    closing_record(
                        Some(&session.history_dir),
                        &session.history_project,
                        &session.history_session,
                        &id,
                    )
                });
            let valid_time = |stamp: &&str| OffsetDateTime::parse(stamp, &Rfc3339).is_ok();
            let stated_start = recorded.as_ref().and_then(|record| {
                record
                    .started_at
                    .as_deref()
                    .filter(valid_time)
                    .or_else(|| Some(record.timestamp.as_str()).filter(valid_time))
            });
            let started = stated_start.map_or_else(
                || serde_json::to_value(&run.started).unwrap_or(Value::Null),
                |stamp| json!(stamp),
            );
            let ended = recorded
                .as_ref()
                .and_then(|record| record.finished_at.as_deref())
                .filter(valid_time)
                .filter(|end| millis_of(end) >= started.as_str().and_then(millis_of));
            let no_recorded_end = ended.is_none();
            let parent = node.map_or_else(
                || format!("run.{}", view.paths.run),
                |node| {
                    dispatches
                        .get(node.as_str())
                        .into_iter()
                        .flatten()
                        .filter(|(began, role, _)| {
                            Some(began.as_str()) <= started.as_str()
                                && match launch_scope {
                                    "pr-author" | "review-reply" => *role == launch_scope,
                                    _ => *role != "pr-author" && *role != "review-reply",
                                }
                        })
                        .max_by_key(|(began, ..)| began.as_str())
                        .map_or_else(|| format!("node.{node}"), |(.., id)| id.clone())
                },
            );
            let mut span = json!({
                "id": format!("harness.{}", run.history_id), "kind": "dispatch",
                "label": if no_recorded_end { format!("{} · no recorded end", session.name) } else { session.name.clone() }, "started_at": started,
                "ended_at": ended.map_or_else(|| started.clone(), |stamp| json!(stamp)),
                "status": if no_recorded_end { "no-recorded-end" } else { "done" },
                "parent_id": parent, "harness_scope": launch_scope,
                "reference": { "kind": "oneharness_session", "value": run.history_id }, "events": [],
            });
            if let Some(attempt) = labels.get(ATTEMPT_LABEL) {
                span["dispatch_attempt"] = json!(attempt);
            }
            if let Some(node) = node {
                span["node_id"] = json!(node);
                // Optional on the wire: a run and node too long to form a key
                // serve none, never a `null` the contract's schema refuses.
                if let Some(key) = dispatch_key(&view.paths.run, node) {
                    span["dispatch_id"] = json!(key);
                }
            }
            spans.push(span);
        }
    }
    payload
}

/// `timeline_harnesses`, over everything `view` read: the whole merged store.
#[must_use]
pub fn timeline_harnesses(
    payload: Value,
    view: &RunView,
    scope: &Scope<'_>,
    agents: &Agents,
) -> Value {
    timeline_harnesses_over(payload, &Run::of(view), scope, agents)
}

/// The three owners of records within one node dispatch.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum DispatchRole {
    Worker,
    ChangeRequest,
    ReviewReply,
}

impl DispatchRole {
    fn of(persona: &str) -> Self {
        match persona {
            "pr-author" => Self::ChangeRequest,
            "review-reply" => Self::ReviewReply,
            _ => Self::Worker,
        }
    }

    fn is_drafter(self) -> bool {
        self != Self::Worker
    }

    fn order(self) -> usize {
        match self {
            Self::Worker => 0,
            Self::ChangeRequest => 1,
            Self::ReviewReply => 2,
        }
    }
}

/// Group identity is folded before filtering; a reading can hide records without
/// changing which dispatch or drafter owns the sessions that remain.
fn stamp_dispatch_groups(view: &Run<'_>, node: &str, payload: &mut Value) {
    let Some(key) = dispatch_key(&view.paths.run, node) else {
        return;
    };
    let Some(spans) = payload["spans"].as_array_mut() else {
        return;
    };
    let mut identities = BTreeSet::new();
    let mut events: Vec<_> = view
        .events
        .iter()
        .filter(|event| identities.insert((&event.stream, event.seq)))
        .enumerate()
        // The canonical store's position, whichever reading this is: a group's
        // order is where its opening sits in the whole run, not in a share of it.
        .map(|(index, event)| {
            let position = view
                .positions
                .and_then(|positions| positions.get(index).copied())
                .unwrap_or(index);
            (position, event)
        })
        .filter(|(_, event)| event.labels.node.as_deref() == Some(node))
        .collect();
    let event_key = |index: usize, event: &Envelope| (millis_of(&event.ts), index);
    events.sort_by_key(|(index, event)| event_key(*index, event));
    let openings: Vec<_> = events
        .iter()
        .copied()
        .filter(|(_, event)| {
            event.source == Source::Pipeline
                && PipelineKind::from_wire(&event.kind) == Some(PipelineKind::NodeDispatched)
        })
        .collect();
    if openings.is_empty() {
        return;
    }
    let opening_keys: Vec<_> = openings
        .iter()
        .map(|(index, event)| event_key(*index, event))
        .collect();
    let settlements: Vec<_> = events
        .iter()
        .filter(|(_, event)| {
            event.source == Source::Pipeline
                && PipelineKind::from_wire(&event.kind) == Some(PipelineKind::NodeSettled)
        })
        .map(|(index, event)| event_key(*index, event))
        .collect();
    let closings: Vec<_> = opening_keys
        .iter()
        .map(|opened| {
            settlements
                .get(settlements.partition_point(|settled| settled <= opened))
                .copied()
        })
        .collect();
    let owner = |at: (Option<i128>, usize), drafting: bool| {
        let group = opening_keys
            .partition_point(|opened| *opened <= at)
            .checked_sub(1)?;
        (drafting || closings[group].is_none_or(|end| at <= end)).then_some(group)
    };
    let rank = DispatchRole::of;
    let roles: BTreeMap<String, String> = spans
        .iter()
        .filter(|span| span["kind"] == "dispatch" && span.get("harness_scope").is_none())
        .filter_map(|span| {
            Some((
                span["reference"]["value"].as_str()?.to_owned(),
                span["agent_role"].as_str()?.to_owned(),
            ))
        })
        .collect();
    let event_rank = |event: &Envelope| {
        if let Some(persona) = event
            .labels
            .extra
            .get("onepipeline.persona")
            .and_then(Value::as_str)
            .or(event.labels.persona.as_deref())
        {
            return rank(persona);
        }
        session_label(event)
            .and_then(|session| roles.get(session).map(String::as_str))
            .or_else(|| member_label(event))
            .map_or(DispatchRole::Worker, rank)
    };
    let mut sessions = BTreeMap::new();
    let mut streams: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    let mut stream_ranks: BTreeMap<String, BTreeSet<DispatchRole>> = BTreeMap::new();
    let mut primaries: BTreeMap<usize, ((Option<i128>, usize), String)> = BTreeMap::new();
    for (session, records) in relayed_sessions(&events) {
        let Some((index, first)) = records
            .iter()
            .min_by_key(|(index, event)| event_key(*index, event))
        else {
            continue;
        };
        let role = records
            .iter()
            .map(|(_, event)| event_rank(event))
            .find(|role| role.is_drafter())
            .unwrap_or_else(|| {
                roles
                    .get(session)
                    .map_or(DispatchRole::Worker, |role| rank(role))
            });
        let at = event_key(*index, first);
        let Some(group) = owner(at, role.is_drafter()) else {
            continue;
        };
        sessions.insert(session.to_owned(), (group, role));
        for (_, event) in &records {
            streams
                .entry(event.stream.clone())
                .or_default()
                .insert(group);
            stream_ranks
                .entry(event.stream.clone())
                .or_default()
                .insert(role);
        }
        if role == DispatchRole::Worker
            && primaries.get(&group).is_none_or(|(known, _)| at < *known)
        {
            primaries.insert(group, (at, first.stream.clone()));
        }
    }
    let presentation = |group: usize, role: DispatchRole| {
        let (opening_index, opening) = openings[group];
        let stream = primaries
            .get(&group)
            .map_or(opening.stream.as_str(), |(_, stream)| stream.as_str());
        let base = format!("{key}:{stream}:{}:{}", opening.stream, opening.seq);
        let (id, label) = match role {
            DispatchRole::ChangeRequest => (
                format!("{base}:pr-author"),
                "Change request drafter".to_owned(),
            ),
            DispatchRole::ReviewReply => (
                format!("{base}:review-reply"),
                "Review reply drafter".to_owned(),
            ),
            DispatchRole::Worker => (base, format!("Dispatch {}", group + 1)),
        };
        json!({ "id": id, "label": label, "order": opening_index * 3 + role.order(), "started_at": opening.ts })
    };
    let mut record_groups = BTreeMap::new();
    for (index, event) in &events {
        let mut role = event_rank(event);
        if role == DispatchRole::Worker {
            if let Some(ranks) = stream_ranks
                .get(&event.stream)
                .filter(|ranks| ranks.len() == 1)
            {
                role = *ranks.first().expect("one rank");
            }
        }
        let Some(mut group) = owner(event_key(*index, event), role.is_drafter()) else {
            continue;
        };
        if event.source == Source::Agentgraph {
            if let Some(owners) = streams
                .get(&event.stream)
                .filter(|owners| owners.len() == 1)
            {
                group = *owners.first().expect("one owner");
            }
        }
        record_groups.insert(format!("{}.{}", event.stream, event.seq), (group, role));
    }
    // Each group's presentation is built once, the first time a span's event
    // names it: a long node holds thousands of records in a handful of groups.
    let mut presented: BTreeMap<(usize, DispatchRole), Value> = BTreeMap::new();
    for span in spans {
        for event in span["events"].as_array_mut().into_iter().flatten() {
            if let Some(&(group, role)) = event["record_id"]
                .as_str()
                .and_then(|id| record_groups.get(id))
            {
                event["dispatch_group"] = presented
                    .entry((group, role))
                    .or_insert_with(|| presentation(group, role))
                    .clone();
            }
        }
        if span["kind"] == "node" {
            continue;
        }
        let role = span["harness_scope"]
            .as_str()
            .or_else(|| span["agent_role"].as_str())
            .map_or(DispatchRole::Worker, rank);
        let named = span["reference"]["value"]
            .as_str()
            .and_then(|session| sessions.get(session))
            .copied();
        let attempted = span["dispatch_attempt"].as_str().and_then(|attempt| {
            openings
                .iter()
                .enumerate()
                .position(|(index, (_, opening))| {
                    opening
                        .payload
                        .get("attempt")
                        .map_or_else(|| (index + 1).to_string(), Value::to_string)
                        .trim_matches('"')
                        == attempt
                })
        });
        let at = (span["started_at"].as_str().and_then(millis_of), usize::MAX);
        if let Some((group, role)) = named.or_else(|| {
            attempted
                .or_else(|| owner(at, role.is_drafter()))
                .map(|group| (group, role))
        }) {
            span["dispatch_group"] = presentation(group, role);
        }
    }
}

/// The transcript turn one relayed envelope became.
struct Turn {
    session: ConversationId,
    id: String,
    /// How the record belongs to the turn.
    held: Held,
}

/// How one record belongs to the turn it is numbered under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    /// One of the two records that describe the turn: its event *is* the turn,
    /// and is served under the turn's id.
    Describes,
    /// Published from inside the turn — a `turn-activity`. It names the turn it
    /// sits in and the conversation it belongs to, and keeps an id of its own: it
    /// is one event of the turn and not the turn.
    Inside,
}

/// The turn each envelope of the run became, indexed by its place in the merged
/// store, and `None` for anything that is not a relayed turn.
///
/// [`conversations`] numbers a session's turns by their order *within that
/// session*, so a timeline event naming one has to carry the same id: that
/// pairing is the whole of how a client opens a plotted moment and finds the turn
/// behind it. Computed once per timeline rather than per event, because the
/// number is a position in the run and not a property of the envelope.
fn turn_ids(view: &Run<'_>, transcripts: &Transcripts<'_>) -> Vec<Option<Turn>> {
    // The turn each of a session's records belongs to, taken from the fold
    // [`conversations`] serves: **both** records of one turn name the same turn,
    // so a reader who opened the moment the turn closed and one who opened the
    // moment it began are handed the same transcript row — and a row the stored
    // report alone holds shifts the ones after it here exactly as it does there.
    let mut named: BTreeMap<(&str, u64), (String, Held)> = BTreeMap::new();
    for session in &transcripts.sessions {
        for (index, row) in session.rows.iter().enumerate() {
            let id = format!("{}.{index}", session.session);
            for record in row.records() {
                named.insert(
                    (record.stream.as_str(), record.seq),
                    (id.clone(), Held::Describes),
                );
            }
            // What the turn published from inside it, which a reader opens to
            // that turn of the conversation, at that call.
            for summary in row.relayed().map_or(&[][..], |turn| &turn.summaries[..]) {
                named
                    .entry((summary.stream.as_str(), summary.seq))
                    .or_insert_with(|| (id.clone(), Held::Inside));
            }
        }
    }
    view.events
        .iter()
        .map(|event| {
            let (id, held) = named.get(&(event.stream.as_str(), event.seq))?;
            Some(Turn {
                session: ConversationId::try_from(session_label(event)?).ok()?,
                id: id.clone(),
                held: *held,
            })
        })
        .collect()
}

/// The redirection one record was, when it was one.
///
/// Two records in the merged store describe the same act from the two sides that
/// know different halves of it, and both are served under one shape so a reader
/// does not have to know which producer they are looking at:
///
/// - `oneagentgraph`'s `turn-interrupted` is the lever itself. It is published
///   for **every** interrupt, delivered or not, and says which member was
///   addressed, how many bytes were offered, and — exactly when the running turn
///   did not take them — why it did not.
/// - `onepipeline`'s `edit-committed` carries the compiled operation a note
///   became: a `note-delivered`, whose `reached` is that library's own word for
///   which party of the running conversation took the note — or `carried`, the
///   one word that says none did and it rides the node's next dispatch — or,
///   on a run an older engine recorded, a `context-added`, whose `delivery`
///   said the same thing as a pair: into the running turn, or onto the next
///   dispatch.
///
/// `delivered` is the field all three fill, because it is the one thing a reader
/// of a turn that changed behaviour is asking: did this note reach the turn that
/// was running. `delivery` is served for both of the engine's records, so a
/// client reads one pair whichever engine wrote the run, and `reached` beside it
/// where the record named a party. `reason` is carried only beside a `false`,
/// which is the discipline `TurnInterrupted` itself keeps — a served redirection
/// can never be read as having had a reason to fail.
///
/// Every reading is validated before anything is served, and a record that
/// fails one is served as **no redirection at all** rather than as a
/// redirection that did not land: `delivered` is required on the sibling's own
/// type, `delivery` is a closed pair and `reached` a closed set. A malformed
/// record read as `false` would tell a planner their note is still owed to a
/// node it may already have reached, which is worse than the record being
/// absent.
fn redirection(event: &Envelope) -> Option<Value> {
    let mut record = Map::new();
    match (event.source, event.kind.0.as_str()) {
        (Source::Agentgraph, graph::TURN_INTERRUPTED) => {
            let delivered = delivered(event)?;
            record.insert("delivered".into(), json!(delivered));
            // Each of the three strings below is served only when the record
            // actually carries one: the wire types them non-empty, so a blank
            // field is a record that said nothing and must be absent rather than
            // present and empty.
            if let Some(member) =
                non_empty(event.payload.get(graph::MEMBER).and_then(Value::as_str))
                    .or_else(|| member_label(event))
            {
                record.insert("member".into(), json!(member));
            }
            if let Some(bytes) = event
                .payload
                .get(graph::INPUT_BYTES)
                .and_then(Value::as_u64)
            {
                record.insert("input_bytes".into(), json!(bytes));
            }
            if !delivered {
                if let Some(reason) =
                    non_empty(event.payload.get(graph::REASON).and_then(Value::as_str))
                {
                    record.insert("reason".into(), json!(reason));
                }
            }
        }
        (Source::Pipeline, _)
            if PipelineKind::from_wire(&event.kind) == Some(PipelineKind::EditCommitted) =>
        {
            let (kind, note) = note_operation(event)?;
            let delivery = match kind {
                // Absent is `deferred`, which is what a record written before
                // delivery had modes means and the only thing those records
                // did. A word outside the pair is a record this build cannot
                // read, and is dropped rather than relayed for a client to fail
                // on.
                edits::CONTEXT_ADDED => match note.get(edits::DELIVERY).and_then(Value::as_str) {
                    None | Some(edits::DEFERRED) => edits::DEFERRED,
                    Some(edits::LIVE) => edits::LIVE,
                    Some(_) => return None,
                },
                // The disposition is required on the sibling's own type and
                // closed there, so a record naming none, or a word outside the
                // set, is one this build cannot read.
                _ => {
                    let reached = note
                        .get(edits::REACHED)
                        .and_then(Value::as_str)
                        .filter(|word| edits::REACHED_WORDS.contains(word))?;
                    record.insert("reached".into(), json!(reached));
                    // Optional on the sibling's type, and closed there: absent is a
                    // record that does not say, and a word its enum does not spell
                    // is one this build cannot read.
                    if let Some(turn) = note.get(edits::TURN) {
                        let turn = NoteTurn::deserialize(turn).ok()?;
                        record.insert("turn".into(), json!(turn.as_str()));
                    }
                    if reached == edits::CARRIED {
                        edits::DEFERRED
                    } else {
                        edits::LIVE
                    }
                }
            };
            record.insert("delivered".into(), json!(delivery == edits::LIVE));
            record.insert("delivery".into(), json!(delivery));
            if let Some(node) = non_empty(note.get(edits::NODE).and_then(Value::as_str)) {
                record.insert("node_id".into(), json!(node));
            }
        }
        _ => return None,
    }
    Some(Value::Object(record))
}

/// What one surface record said about the surface, when the record is one.
///
/// Two pipeline kinds carry a surface: `planner-surface-queued`, the moment it
/// was sent, and `planner-surfaced`, the moment a reader took it. Both carry the
/// same four facts — the `kind` a host raised it as, its `message`, the `source`
/// that raised it and whether it is `blocking` — and every one of them is served
/// exactly where the record carried it, on the discipline `release_facts` keeps:
/// a field this crate filled in would be this crate saying something no record
/// did. A record that carried none of them serves no surface at all.
///
/// The kind is an **open** word, served as spelled. The engine declares and acts
/// on two of its own and raises a third, and relays every other well-formed kind
/// a host defines unchanged — so a closed list here would be the one thing in
/// this stack that drops a surface a host raised, on the field that says what
/// it was. The same goes for `source`: it is whatever author the run's bus
/// configuration declared, in that author's own word.
fn surface_facts(event: &Envelope) -> Option<Value> {
    if event.source != Source::Pipeline
        || !matches!(
            PipelineKind::from_wire(&event.kind),
            Some(PipelineKind::PlannerSurfaceQueued | PipelineKind::PlannerSurfaced)
        )
    {
        return None;
    }
    let mut record = Map::new();
    for key in ["kind", "message", "source"] {
        if let Some(value) = non_empty(event.payload.get(key).and_then(Value::as_str)) {
            record.insert(key.to_owned(), json!(value));
        }
    }
    if let Some(blocking) = event.payload.get("blocking").and_then(Value::as_bool) {
        record.insert("blocking".into(), json!(blocking));
    }
    (!record.is_empty()).then_some(Value::Object(record))
}

/// What one record of a change request's review phase said, when it is one of
/// the six this crate reads.
///
/// `onevcs` opens every remote change request as a draft while its required
/// checks run, watches them, and then lifts the draft, lifts it early because the
/// checks skip drafts and nothing is in progress on the pushed head, or keeps it
/// a draft for its own user's review. Each step is a record whose kind alone says
/// which step it was and whose fields say the
/// rest, so they are served here as the record carried them rather than left as a
/// bare kind and a link: a reader cannot tell a draft kept for review from one
/// still awaiting its checks, or a settlement that passed from one that passed
/// with a required check skipped, from the kind word alone.
///
/// A [`vcs::CHANGE_CHECK`] is served the check's [`vcs::check_state`], which is
/// how a skipped check reads as skipped rather than as the passing conclusion a
/// host may group it with. Every other field is present exactly where the record
/// carried it, on the discipline [`release_facts`] keeps, and a record that
/// carried none of them serves no `review` at all.
fn review_facts(event: &Envelope) -> Option<Value> {
    if event.source != Source::Vcs {
        return None;
    }
    let read = vcs::REVIEW_RECORDS
        .iter()
        .find(|record| record.kind == event.kind.0)?;
    let mut record = Map::new();
    for key in read.words {
        if let Some(value) = non_empty(event.payload.get(*key).and_then(Value::as_str)) {
            record.insert((*key).to_owned(), json!(value));
        }
    }
    // The checks a list names, kept even when empty: a settlement that skipped
    // no required check says so with an empty list, and that is a reading. A list
    // with any entry that is not a check's name is no reading at all, so it is
    // served as absent rather than shortened into one that names fewer checks.
    for key in read.lists {
        let names: Option<Vec<&str>> = event
            .payload
            .get(*key)
            .and_then(Value::as_array)
            .and_then(|names| names.iter().map(|name| non_empty(name.as_str())).collect());
        if let Some(names) = names {
            record.insert((*key).to_owned(), json!(names));
        }
    }
    // A length of time, so a negative or non-finite one is no reading of how
    // long anything waited and is served as none at all.
    for key in read.durations {
        if let Some(seconds) = event
            .payload
            .get(*key)
            .and_then(Value::as_f64)
            .filter(|seconds| seconds.is_finite() && *seconds >= 0.0)
        {
            record.insert((*key).to_owned(), json!(seconds));
        }
    }
    for key in read.flags {
        if let Some(flag) = event.payload.get(*key).and_then(Value::as_bool) {
            record.insert((*key).to_owned(), json!(flag));
        }
    }
    if read.state {
        let required = event
            .payload
            .get("required")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        record.insert(
            "requirement".into(),
            json!(onepipeline::vocabulary::requirement_label(required)),
        );
        record.insert(
            "url".into(),
            event
                .payload
                .get("url")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty() && url::Url::parse(value).is_ok())
                .map_or(Value::Null, |value| json!(value)),
        );
        record.insert(
            "state".into(),
            json!(vcs::check_state(&event.payload).as_str()),
        );
    }
    (!record.is_empty()).then_some(Value::Object(record))
}

/// The release facts one record carried, when it is one of the six that carry any.
///
/// The six are two producers' halves of one sequencing: `onepipeline` records a
/// node being **held** on a dependency's release, the release **arriving**, and
/// the versions being **adopted** into the node's context; `onevcs` records the
/// **probe** of an automated target, a person **acknowledging** a human step, and
/// the release being **observed**. A reader meets them in one timeline, in order,
/// so they are served under one shape rather than six.
///
/// Every field is optional and each is present exactly when the record carried
/// it — the same discipline the redirection above keeps, and for the same reason:
/// the two producers know different halves, and a field defaulted here would be
/// this crate saying something no record did. What decides the shape is which of
/// the six the record is, and each kind's own payload is quoted where it is
/// declared, in [`vcs`] and [`pipeline`].
///
/// A record that carried none of them is served **no release at all** rather than
/// an empty object: an empty one would read as a release nobody could name.
fn release_facts(event: &Envelope) -> Option<Value> {
    let recognized: &[&str] = match (event.source, event.kind.0.as_str()) {
        (Source::Vcs, vcs::RELEASE_PROBED) => &["identity", "target", "form", "outcome", "version"],
        (Source::Vcs, vcs::RELEASE_ACKNOWLEDGED) => {
            &["identity", "target", "version", "landing_commit", "actor"]
        }
        (Source::Vcs, vcs::RELEASE_OBSERVED) => {
            &["identity", "target", "style", "version", "landing_commit"]
        }
        (Source::Pipeline, pipeline::RELEASE_WAIT) => &[],
        (Source::Pipeline, pipeline::RELEASE_ARRIVED) => {
            &["dep", "identity", "target", "style", "version"]
        }
        (Source::Pipeline, pipeline::RELEASE_ADOPTED) => &["delivery"],
        _ => return None,
    };
    let mut record = Map::new();
    for key in recognized {
        if let Some(value) = non_empty(event.payload.get(*key).and_then(Value::as_str)) {
            record.insert((*key).to_owned(), json!(value));
        }
    }
    // The two numbers and the flag, each read as what its own type is so a
    // recorded string can never reach a client that types them.
    if let Some(elapsed) = event.payload.get("elapsed_ms").and_then(Value::as_u64) {
        record.insert("elapsed_ms".into(), json!(elapsed));
    }
    if let Some(superseded) = event.payload.get("superseded").and_then(Value::as_bool) {
        record.insert("superseded".into(), json!(superseded));
    }
    // What the node is held on, one entry per thing. A wait with no readable
    // entry is a wait this build cannot describe, so it serves none rather than
    // an empty list that would read as a node held on nothing.
    let awaiting: Vec<Value> = event
        .payload
        .get("awaiting")
        .and_then(Value::as_array)
        .map(|entries| entries.iter().filter_map(awaited).collect())
        .unwrap_or_default();
    if !awaiting.is_empty() {
        record.insert("awaiting".into(), Value::Array(awaiting));
    }
    // The versions an adoption wrote into the node's context, under the
    // producer's own name for the list.
    let versions: Vec<Value> = event
        .payload
        .get("versions")
        .and_then(Value::as_array)
        .map(|entries| entries.iter().filter_map(released_version).collect())
        .unwrap_or_default();
    if !versions.is_empty() {
        record.insert("versions".into(), Value::Array(versions));
    }
    (!record.is_empty()).then(|| Value::Object(record))
}

/// One thing a node is being held on, from a [`pipeline::RELEASE_WAIT`] entry.
///
/// `action` is served exactly where the record carried one, which is exactly the
/// **human-step** entries: it is what somebody has to go and do, and it is the
/// difference between a wait that will clear itself and a wait that needs a
/// person told. An entry naming nothing it waits on is dropped.
fn awaited(entry: &Value) -> Option<Value> {
    let entry = entry.as_object()?;
    // Served in the order the record declares them, so a reader of the wire meets
    // the entry the way the producer's own contract spells it.
    let mut waited = Map::new();
    for key in ["dep", "identity", "target", "style", "action"] {
        if let Some(value) = non_empty(entry.get(key).and_then(Value::as_str)) {
            waited.insert(key.to_owned(), json!(value));
        }
    }
    // The one string here that is not free text: `since` is when the wait began,
    // the wire types it as an instant, and a client that types it refuses the
    // whole timeline over one entry a producer wrote a word into. So it is served
    // only where it parses as one, and a wait whose start this crate cannot read
    // is served without it rather than with something no reader can plot.
    if let Some(since) = non_empty(entry.get("since").and_then(Value::as_str))
        .filter(|since| millis_of(since).is_some())
    {
        waited.insert("since".into(), json!(since));
    }
    if let Some(seconds) = entry.get("waited_seconds").and_then(Value::as_u64) {
        waited.insert("waited_seconds".into(), json!(seconds));
    }
    if let Some(answer) = non_empty(entry.get("last_answer").and_then(Value::as_str)) {
        waited.insert("last_answer".into(), json!(answer));
    }
    waited.contains_key("dep").then(|| Value::Object(waited))
}

/// One `{identity, target, version}` an adoption wrote, or `None` when the entry
/// names no version — which is an entry a reader could not go and look up.
fn released_version(entry: &Value) -> Option<Value> {
    let entry = entry.as_object()?;
    let field = |key: &str| non_empty(entry.get(key).and_then(Value::as_str));
    Some(json!({
        "identity": field("identity")?,
        "target": field("target")?,
        "version": field("version")?,
    }))
}

/// One recorded string, or `None` when what was recorded is blank.
///
/// Every string the redirection and the control reading serve is typed non-empty
/// on the wire, so a producer that wrote a field and left it blank has said
/// nothing rather than said something empty — and absent is what nothing is.
fn non_empty(value: Option<&str>) -> Option<&str> {
    value.filter(|recorded| !recorded.trim().is_empty())
}

/// Whether one `turn-interrupted` says the running turn took the redirection.
///
/// `None` when the record does not say — which is not the same as saying no.
/// `TurnInterrupted::delivered` is a required `bool` on the sibling's own type,
/// so a record missing it, or carrying anything else there, is one this build
/// cannot read; both readers of it treat that as the record having said nothing
/// rather than as a delivery that failed.
fn delivered(event: &Envelope) -> Option<bool> {
    event.payload.get(graph::DELIVERED)?.as_bool()
}

/// The operation carrying a note that one `edit-committed` compiled to, if it
/// did, with the kind it was found under.
///
/// The first is the whole of it: the reconciler emits one `edit-committed` per
/// submitted command, and only a note compiles to either of these operations.
/// The note itself is deliberately not read — it is the planner's prose, it is
/// bounded by nothing this crate can promise, and what a reader of the timeline
/// is asking is *whether* the turn took it rather than what it said.
fn note_operation(event: &Envelope) -> Option<(&'static str, &Map<String, Value>)> {
    event
        .payload
        .get(edits::OPERATIONS)?
        .as_array()?
        .iter()
        .filter_map(Value::as_object)
        .find_map(|operation| {
            let kind = match operation.get(edits::KIND).and_then(Value::as_str)? {
                edits::CONTEXT_ADDED => edits::CONTEXT_ADDED,
                edits::NOTE_DELIVERED => edits::NOTE_DELIVERED,
                _ => return None,
            };
            Some((kind, operation))
        })
}

/// The payload key a `source: vcs` record carries its session credential
/// under: `onevcs`'s `session-opened` hands the session's token back on it.
/// It is the one key a timeline event never serves.
const VCS_SESSION_TOKEN: &str = "token";

/// Every fact a record's payload carried, under its own wire key and as the
/// record carried it, nested objects and lists included — a reader opening the
/// event is shown what the producer wrote rather than a selection of it, and the
/// browser humanizes the keys. A value that says nothing (`null`, `""`, `[]`,
/// `{}`) is left out, and so is a session credential: the `token` of a
/// `source: vcs` record.
fn record_fields(event: &Envelope) -> Map<String, Value> {
    event
        .payload
        .iter()
        .filter(|(key, _)| !(event.source == Source::Vcs && key.as_str() == VCS_SESSION_TOKEN))
        .filter(|(_, value)| !says_nothing(value))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

/// Whether a payload value carries nothing a reader could be shown.
fn says_nothing(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Object(members) => members.is_empty(),
        Value::Bool(_) | Value::Number(_) => false,
    }
}

/// The kinds of record that belong to a surface by naming its id under
/// `surface`: the two the channel writes as it is sent and taken, and the three
/// the engine raises one as.
fn names_surface(event: &Envelope) -> bool {
    event.source == Source::Pipeline
        && matches!(
            PipelineKind::from_wire(&event.kind),
            Some(
                PipelineKind::PlannerSurfaceQueued
                    | PipelineKind::PlannerSurfaced
                    | PipelineKind::QuietWorker
                    | PipelineKind::CheckFailed
                    | PipelineKind::ChecksUnfollowed
            )
        )
}

/// Whether a record is a `planner-replied`: the verdict half of a reply, which
/// belongs to the surface whose correlation it echoes.
fn is_reply(event: &Envelope) -> bool {
    event.source == Source::Pipeline
        && PipelineKind::from_wire(&event.kind) == Some(PipelineKind::PlannerReplied)
}

/// Whether a record may belong to a surface, and so whether its timeline entry
/// reads the run's [`SurfaceStates`]: such an entry is never served from a live
/// reading's cache, because a later record — the surface taken, its question
/// answered — changes it.
pub(crate) fn may_belong_to_surface(event: &Envelope) -> bool {
    names_surface(event) || is_reply(event)
}

/// The surface id a record names, on the kinds that name one.
pub(crate) fn surface_id(event: &Envelope) -> Option<u64> {
    names_surface(event)
        .then(|| event.payload.get("surface").and_then(Value::as_u64))
        .flatten()
}

/// The correlation a record was sent, taken or answered under, on the three
/// kinds that carry one, where it is not null.
fn record_correlation(event: &Envelope) -> Option<&str> {
    let carries = event.source == Source::Pipeline
        && matches!(
            PipelineKind::from_wire(&event.kind),
            Some(
                PipelineKind::PlannerSurfaceQueued
                    | PipelineKind::PlannerSurfaced
                    | PipelineKind::PlannerReplied
            )
        );
    carries.then(|| correlation_of(&event.payload)).flatten()
}

fn correlation_of(payload: &Map<String, Value>) -> Option<&str> {
    non_empty(payload.get("correlation").and_then(Value::as_str))
}

/// The record that sent, took or answered a surface, as far as the fold keeps it.
#[derive(Debug, Clone)]
struct SurfaceRecord {
    ts: String,
    node: Option<String>,
    payload: Map<String, Value>,
}

impl SurfaceRecord {
    fn of(event: &Envelope) -> Self {
        Self {
            ts: event.ts.clone(),
            node: event.labels.node.clone(),
            payload: event.payload.clone(),
        }
    }
}

// llmlint: ignore-block[code_lands_in_the_domain_that_owns_it] the surface fold belongs in the onepipeline SDK, but engine 0.113.6 publishes none, and the event list's one row per surface needs the reply the driver journals under no node joined to the node's question; kept here on the manager's ruling a9 until the engine publishes the fold asked for in https://github.com/nickderobertis/onepipeline/issues/1702, when this becomes a call to it (src/AGENTS.md says the same).
/// What each of a run's surfaces came to, folded over every record a reading
/// holds — never the share or the filtered list being served, so a filter
/// cannot change it.
///
/// A surface is joined across its records by its id (`surface`), and a
/// `planner-replied` reaches it through the `correlation` it echoes. The first
/// record of each kind is the one read: a surface is sent once, taken once and
/// answered once, and a record the journal holds twice is the same record.
#[derive(Debug, Default, Clone)]
pub(crate) struct SurfaceStates {
    queued: HashMap<u64, SurfaceRecord>,
    surfaced: HashMap<u64, SurfaceRecord>,
    correlations: HashMap<String, u64>,
    replies: HashMap<String, SurfaceRecord>,
    /// Which owners — `None` for the run, else a node label — hold a record of
    /// each surface, by id, and of each correlation's reply.
    owners: HashMap<u64, BTreeSet<Option<String>>>,
    reply_owners: HashMap<String, BTreeSet<Option<String>>>,
}

impl SurfaceStates {
    pub(crate) fn of<'e>(events: impl IntoIterator<Item = &'e Envelope>) -> Self {
        let mut states = Self::default();
        for event in events {
            states.absorb(event);
        }
        states
    }

    /// Take one record in, and answer the owners whose timeline entries it may
    /// have changed: every owner holding a record of the surface it belongs to.
    pub(crate) fn absorb(&mut self, event: &Envelope) -> BTreeSet<Option<String>> {
        // Nearly every record of a long run is no surface's, and a first answer
        // folds every one: those are passed over before anything is copied.
        if !may_belong_to_surface(event) {
            return BTreeSet::new();
        }
        let owner = event.labels.node.clone();
        if is_reply(event) {
            let Some(correlation) = correlation_of(&event.payload) else {
                return BTreeSet::new();
            };
            self.replies
                .entry(correlation.to_owned())
                .or_insert_with(|| SurfaceRecord::of(event));
            self.reply_owners
                .entry(correlation.to_owned())
                .or_default()
                .insert(owner);
            return self
                .correlations
                .get(correlation)
                .map_or_else(BTreeSet::new, |id| self.owners_of(*id));
        }
        let Some(id) = surface_id(event) else {
            return BTreeSet::new();
        };
        match PipelineKind::from_wire(&event.kind) {
            Some(PipelineKind::PlannerSurfaceQueued) => {
                self.queued
                    .entry(id)
                    .or_insert_with(|| SurfaceRecord::of(event));
            }
            Some(PipelineKind::PlannerSurfaced) => {
                self.surfaced
                    .entry(id)
                    .or_insert_with(|| SurfaceRecord::of(event));
            }
            _ => {}
        }
        if let Some(correlation) = record_correlation(event) {
            // A quiet worker or a check names its surface and no correlation,
            // so only the two channel records reach this.
            self.correlations
                .entry(correlation.to_owned())
                .or_insert(id);
        }
        self.owners.entry(id).or_default().insert(owner);
        self.owners_of(id)
    }

    /// Every owner holding a record of surface `id`, its reply's included.
    fn owners_of(&self, id: u64) -> BTreeSet<Option<String>> {
        let mut owners = self.owners.get(&id).cloned().unwrap_or_default();
        if let Some(replied) = self
            .correlation(id)
            .and_then(|correlation| self.reply_owners.get(correlation))
        {
            owners.extend(replied.iter().cloned());
        }
        owners
    }

    /// The correlation surface `id` was sent or taken under.
    fn correlation(&self, id: u64) -> Option<&str> {
        [self.queued.get(&id), self.surfaced.get(&id)]
            .into_iter()
            .flatten()
            .find_map(|record| correlation_of(&record.payload))
    }

    /// The surface a record belongs to, as one object, or `None` for a record
    /// that belongs to none: a reply with no correlation, or one no surface the
    /// reading holds was sent or taken under.
    pub(crate) fn state_of(&self, event: &Envelope) -> Option<Value> {
        let id = if is_reply(event) {
            *self.correlations.get(correlation_of(&event.payload)?)?
        } else {
            surface_id(event)?
        };
        let queued = self.queued.get(&id);
        let surfaced = self.surfaced.get(&id);
        let said = [queued, surfaced];
        let mut state = Map::new();
        state.insert("id".into(), json!(id));
        let correlation = self.correlation(id);
        if let Some(correlation) = correlation {
            state.insert("correlation".into(), json!(correlation));
        }
        if let Some(node) = queued.and_then(|queued| queued.node.as_deref()) {
            state.insert("node".into(), json!(node));
        }
        for key in ["kind", "message", "source"] {
            if let Some(value) = said
                .iter()
                .flatten()
                .find_map(|record| non_empty(record.payload.get(key).and_then(Value::as_str)))
            {
                state.insert(key.to_owned(), json!(value));
            }
        }
        if let Some(blocking) = said
            .iter()
            .flatten()
            .find_map(|record| record.payload.get("blocking").and_then(Value::as_bool))
        {
            state.insert("blocking".into(), json!(blocking));
        }
        if let Some(queued) = queued {
            state.insert("queued_at".into(), json!(queued.ts));
        }
        if let Some(surfaced) = surfaced {
            state.insert("read_at".into(), json!(surfaced.ts));
        }
        if let Some(reply) = correlation.and_then(|correlation| self.replies.get(correlation)) {
            state.insert("replied_at".into(), json!(reply.ts));
            let mut said = Map::new();
            for key in ["author", "message", "reason", "provenance"] {
                if let Some(value) = non_empty(reply.payload.get(key).and_then(Value::as_str)) {
                    said.insert(key.to_owned(), json!(value));
                }
            }
            if let Some(completion) = reply.payload.get("completion").and_then(Value::as_bool) {
                said.insert("completion".into(), json!(completion));
            }
            if !said.is_empty() {
                state.insert("reply".into(), Value::Object(said));
            }
        }
        Some(Value::Object(state))
    }
}
// llmlint: ignore-end[code_lands_in_the_domain_that_owns_it]

/// Which part of a conversation turn a timeline row stands for (timeline schema 18).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TurnPart {
    /// The turn's prompt: what it was asked.
    Prompt,
    /// The turn's final answer.
    Answer,
    /// Where the turn ended: its usage and any failure.
    End,
}

impl TurnPart {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Prompt => "prompt",
            Self::Answer => "answer",
            Self::End => "end",
        }
    }
}

// llmlint: ignore-block[code_lands_in_the_domain_that_owns_it] the turn ids this names — `<session>.<N-1>` and `<session>.judge.<place>` — are numbered by this crate's own transcript fold in this file (`transcript_turns`, `judge_conversation`), which the SDK neither serves nor defines; computing the item beside that fold is what keeps the two from drifting, and the task and the manager's ruling `a1` (timeline schema 18, `docs/contract.md`) place it in the server.
/// The conversation item one row or span stands for: `conversation_item` on the
/// wire, and the conversation its `reference` names. The turn is held as its
/// 0-based position in that conversation, so its id — the conversation's own with
/// the position after it — cannot name a turn of another conversation.
struct ConversationItem {
    conversation: ConversationId,
    position: u64,
    part: TurnPart,
    /// Whether the transcript row at `turn` records a different turn than the
    /// one named — a session whose journal relayed a later turn before an
    /// earlier one, so a later turn sits at that position. Served only when
    /// true, so a reader marks nothing there rather than the wrong turn.
    gap: bool,
}

impl ConversationItem {
    fn to_value(&self) -> Value {
        let mut item = json!({
            "conversation": self.conversation.as_str(),
            "turn": format!("{}.{}", self.conversation, self.position),
            "part": self.part.as_str(),
        });
        if self.gap {
            item["gap"] = json!(true);
        }
        item
    }

    /// A conversation span's item: the prompt of the first turn of the
    /// conversation it draws, or `None` for an id no route could be asked for.
    fn first_of(conversation: &str) -> Option<Self> {
        Some(Self {
            conversation: ConversationId::try_from(conversation).ok()?,
            position: 0,
            part: TurnPart::Prompt,
            gap: false,
        })
    }

    fn insert_first_of(span: &mut Map<String, Value>, conversation: &str) {
        if let Some(item) = Self::first_of(conversation) {
            span.insert("conversation_item".into(), item.to_value());
        }
    }
}

/// The conversation item a turn-level record stands for, read off the record's
/// own session and turn number (`docs/contract.md`, timeline schema 18).
///
/// **From the record, never from whether the transcript holds the turn**, so a
/// live turn the history store has not written yet, and one it no longer holds,
/// is still named: turn `N` of a session is the transcript row the fold numbers
/// `<session>.<N-1>`, because [`transcript_turns`] orders a session's rows by
/// that number. An agent's three records are its turn's prompt, answer and end.
/// A supervisor's are the other party's (`role` other than the agent's): its
/// `turn-message` is the prompt of the agent turn after the one it judged, and
/// its `turn-started` and `turn-completed` are its own Nth invocation — the
/// judge conversation's turn the fold numbers for it where the run serves that
/// conversation, and otherwise the end of the agent reply being judged.
///
/// `None` for anything else, a `turn-activity` included: it is placed by its
/// `tool`, as schema 14 says.
fn conversation_item(event: &Envelope, transcripts: &Transcripts<'_>) -> Option<ConversationItem> {
    if event.source != Source::Agentgraph {
        return None;
    }
    let kind = event.kind.0.as_str();
    if ![
        graph::TURN_STARTED,
        graph::TURN_MESSAGE,
        graph::TURN_COMPLETED,
    ]
    .contains(&kind)
    {
        return None;
    }
    let session = session_label(event)?;
    let conversation = ConversationId::try_from(session).ok()?;
    let number = event
        .payload
        .get(graph::TURN)
        .and_then(Value::as_u64)
        .filter(|number| *number >= 1)?;
    let agent = |position: u64, part: TurnPart| ConversationItem {
        conversation: conversation.clone(),
        position,
        part,
        gap: holds_another_turn(transcripts, session, position),
    };
    if agent_turn(event) {
        let part = match kind {
            graph::TURN_STARTED => TurnPart::Prompt,
            graph::TURN_MESSAGE => TurnPart::Answer,
            _ => TurnPart::End,
        };
        return Some(agent(number - 1, part));
    }
    if kind == graph::TURN_MESSAGE {
        return Some(agent(number, TurnPart::Prompt));
    }
    let part = if kind == graph::TURN_STARTED {
        TurnPart::Prompt
    } else {
        TurnPart::End
    };
    let judged = judge_turn_of(transcripts, session, number).and_then(|index| {
        Some(ConversationItem {
            conversation: ConversationId::try_from(judge_session(session)).ok()?,
            position: u64::try_from(index).ok()?,
            part,
            gap: false,
        })
    });
    Some(judged.unwrap_or_else(|| agent(number - 1, TurnPart::End)))
}

/// Whether `session`'s transcript serves, at the 0-based `position`, a row that
/// is not the producer's turn `position + 1` — the mark of a gap in what the
/// journal relayed, which shifts every later turn to an earlier position. A row
/// that records no number counts as another turn: nothing says it is this one.
/// `false` where no row sits there, which is a turn the transcript lacks.
fn holds_another_turn(transcripts: &Transcripts<'_>, session: &str, position: u64) -> bool {
    let Some(folded) = transcripts.session(session) else {
        return false;
    };
    usize::try_from(position)
        .ok()
        .and_then(|at| folded.rows.get(at))
        .is_some_and(|row| row.number() != Some(position + 1))
}

/// Where the judge conversation [`judge_conversation`] serves for `session`
/// numbers the supervisor's `number`th invocation, or `None` where the run serves
/// no judge conversation for it — a member still running, or one whose report
/// holds no `role: judge` row for that invocation.
///
/// A stacked panel runs several judges on one invocation, each a turn of its
/// own; the first of them is the one a supervisor's record opens.
fn judge_turn_of(transcripts: &Transcripts<'_>, session: &str, number: u64) -> Option<usize> {
    let report = &transcripts.session(session)?.stored.as_ref()?.report;
    judge_links(report)
        .iter()
        .position(|link| u64::from(link.turn_index) == number)
}

// llmlint: ignore-end[code_lands_in_the_domain_that_owns_it]

/// One journal envelope as a timeline event.
fn timeline_event(index: usize, position: usize, event: &Envelope, lens: &Lens<'_>) -> Value {
    let Lens {
        paths,
        turns,
        surfaces,
        ..
    } = lens;
    let turn = turns.get(index).and_then(Option::as_ref);
    let mut item = Map::new();
    item.insert(
        "id".into(),
        json!(turn
            .filter(|turn| turn.held == Held::Describes)
            .map_or_else(|| format!("e{position}"), |turn| turn.id.clone())),
    );
    item.insert(
        "record_id".into(),
        json!(format!("{}.{}", event.stream, event.seq)),
    );
    item.insert("stream".into(), json!(event.stream));
    item.insert("seq".into(), json!(event.seq));
    item.insert("journal_order".into(), json!(position));
    if let Some(persona) = &event.labels.persona {
        item.insert("persona".into(), json!(persona));
    }
    if let Some(node) = event.labels.node.as_deref() {
        if let Some(run) = event
            .labels
            .extra
            .get("onepipeline.run_id")
            .and_then(Value::as_str)
            .or(event.labels.run_id.as_deref())
        {
            if let Some(key) = dispatch_key(run, node) {
                item.insert("dispatch_id".into(), json!(key));
            }
        }
    }
    let fields = record_fields(event);
    if !fields.is_empty() {
        item.insert("fields".into(), Value::Object(fields));
    }
    // A turn record's one line, as the engine's resolver describes the entry it
    // points at — a shell call's command, a file tool's verb and path, a search's
    // pattern, a message's first line — or its `transcript unavailable` line. The
    // browser shows this and never derives its own.
    //
    // A sealed node's record is its shape and nothing else: `sealed` carries its
    // domain, kind, tool category and length, and no description is served,
    // because there is no content to describe.
    if let Some(read) = transcript::read(event, None) {
        match read.sealed() {
            Some(sealed) => {
                item.insert("sealed".into(), sealed.to_value());
            }
            None => {
                item.insert("description".into(), json!(read.description()));
            }
        }
        if let Some(change) = file_changes::of_record(event, &read) {
            item.insert("file_change".into(), change);
        }
    }
    // Where a tool event sits in the conversation it is a turn of: the producer's
    // own index and, where the harness minted one, the call's identity — what a
    // reader opening the row is focused on.
    if event.kind.0 == graph::TURN_ACTIVITY {
        if let Some(index) = event.payload.get(graph::INDEX).and_then(Value::as_u64) {
            let mut tool = Map::new();
            tool.insert("index".into(), json!(index));
            if let Some(turn) = turn.filter(|turn| turn.held == Held::Inside) {
                tool.insert("turn".into(), json!(turn.id));
            }
            if let Some(identity) = event
                .payload
                .get(graph::TOOL_CALL_ID)
                .and_then(Value::as_str)
            {
                tool.insert("tool_call_id".into(), json!(identity));
            }
            item.insert("tool".into(), Value::Object(tool));
        }
    }
    item.insert("kind".into(), json!(event.kind.0));
    item.insert("at".into(), json!(event.ts));
    if let Some(node) = &event.labels.node {
        item.insert("node_id".into(), json!(node));
    }
    if let Some(step) = &event.labels.step {
        item.insert("step_id".into(), json!(step));
    }
    if let Some(status) = event.payload.get("status").and_then(Value::as_str) {
        item.insert("status".into(), json!(status));
    }
    // Who submitted an accepted live edit. The SDK carries an `author` on every
    // `edit-committed`, and the run's bus configuration grants each author its
    // own ops — the planner every op, and each author the launch declared a
    // narrower set — so an edit that changed the graph and an edit an observer
    // self-applied are two different facts about the same run, and a reader that
    // could not tell them apart was reading the second as the planner's own
    // decision. The word is open: it is whatever the launch declared, served as
    // the record spelled it.
    if let Some(author) = event.payload.get("author").and_then(Value::as_str) {
        item.insert("author".into(), json!(author));
    }
    if let Some(redirection) = redirection(event) {
        item.insert("redirection".into(), redirection);
    }
    // What one release record said about itself. A node held on a release, the
    // person who ended that wait, the release arriving and the versions being
    // adopted are four different facts, and without the record's own fields a
    // reader meets four rows that differ only in the word at the front.
    if let Some(release) = release_facts(event) {
        item.insert("release".into(), release);
    }
    // What one surface said, as the record carried it. A surface is the one
    // thing a run raises *to* somebody, and its kind is a host's own word: a
    // reader met its record as a kind and a stamp and had to guess what was
    // asked, of whom, and whether anything waited on the answer.
    if let Some(surface) = surface_facts(event) {
        item.insert("surface".into(), surface);
    }
    // Which surface the record belongs to, and what that surface came to over
    // the whole reading: a surface's records are written by different parties
    // at different times — the reply that answers a question names no node —
    // so a reader of any one of them is told it was read and answered here.
    if let Some(id) = surface_id(event) {
        item.insert("surface_id".into(), json!(id));
    }
    if let Some(correlation) = record_correlation(event) {
        item.insert("correlation".into(), json!(correlation));
    }
    if let Some(state) = surfaces.state_of(event) {
        item.insert("surface_state".into(), state);
    }
    // Where a change request's review stood, on the records that say so: a
    // draft opened for its checks, kept for review or lifted, and the verdict
    // its checks settled on.
    if let Some(review) = review_facts(event) {
        item.insert("review".into(), review);
    }
    // Where the event's own heavy content lives, never inlined: the transcript it
    // is a turn of, the change it published, or the first evidence it stored. A
    // reader opens the record and the client fetches that one thing.
    //
    // A turn-level record names its item first: the conversation it opens may be
    // the judge's rather than the session it was relayed on, and a `turn-message`
    // or a supervisor's record is not a row of the fold at all.
    if let Some(opened) = conversation_item(event, lens.transcripts) {
        item.insert(
            "reference".into(),
            json!({ "kind": "conversation", "value": opened.conversation }),
        );
        item.insert("conversation_item".into(), opened.to_value());
    } else if let Some(turn) = turn {
        item.insert(
            "reference".into(),
            json!({ "kind": "conversation", "value": turn.session }),
        );
    } else if let Some(url) = event.payload.get("url").and_then(Value::as_str) {
        item.insert("reference".into(), json!({ "kind": "pr", "value": url }));
    } else if let Some(artifact) = event.artifacts.first() {
        item.insert(
            "reference".into(),
            json!({
                "kind": ReferenceKind::of(&artifact.kind).as_str(),
                "value": wire_artifact_id(paths, &artifact.id),
            }),
        );
    }
    Value::Object(item)
}

/// The execution boundary, independently of commands recorded after execution.
fn timeline_end(view: &Run<'_>) -> Option<Moment> {
    let statuses = view.whole.state.statuses();
    let settled = !statuses.is_empty()
        && statuses
            .values()
            .all(|status| matches!(status.as_str(), "done" | "failed" | "cancelled" | "skipped"));
    if settled {
        return view
            .events
            .iter()
            .filter(|e| e.source == Source::Pipeline && e.kind.0 == "node-settled")
            .filter_map(Moment::of)
            .max_by_key(|m| m.at);
    }
    // A historical exit does not close a later adoption or redispatch.
    view.events
        .iter()
        .rev()
        .find(|e| {
            e.source == Source::Pipeline
                && matches!(
                    e.kind.0.as_str(),
                    "run-stopped"
                        | "host-shutdown"
                        | "driver-exited"
                        | "driver-adopted"
                        | "driver-taken-over"
                        | "node-dispatched"
                )
        })
        .filter(|e| {
            matches!(
                e.kind.0.as_str(),
                "run-stopped" | "host-shutdown" | "driver-exited"
            )
        })
        .and_then(Moment::of)
}

/// The run, with the nodes it is executing beneath it.
///
/// One root span, not one per round. Execution is continuous, so what the run is
/// doing is one unbroken stretch from its first record to its last, and the
/// nodes under it overlap freely: a node dispatches the moment its dependencies
/// settle and independent branches proceed beside a decision that is holding
/// another subtree back. Under rounds the top of this list was a stack of
/// batches, which is a shape nothing in the engine has any more.
fn run_spans(view: &Run<'_>, lens: &Lens<'_>, ends: &Ends) -> Vec<Value> {
    let Some(first) = view.events.first() else {
        return Vec::new();
    };
    let run_id = format!("run.{}", view.paths.run);
    let mut spans = run_level_spans(view, lens, first, ends);
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for node in view
        .events
        .iter()
        .filter_map(|event| event.labels.node.as_deref())
    {
        if seen.insert(node) {
            spans.extend(node_level_spans(view, node, &run_id, lens));
        }
    }
    spans
}

/// Whether `event` is a refused live edit, which the run's own span lists whatever
/// node it names: it changed nothing at that node and is the run's edit as every
/// edit record is, while the node's own timeline lists it by its label.
pub(crate) fn is_refused_edit(event: &Envelope) -> bool {
    event.source == Source::Pipeline && event.kind.0 == PipelineKind::EditRejected.as_str()
}

/// Whether the run's own span lists `event` whatever node it names, as that node's
/// does: a refused live edit, or a change a turn made to files.
///
/// A reading that holds a change as its head alone cannot tell it from a tool call,
/// so a page of the run's own rows holds them whole first (`Headed::hold_changes`).
pub(crate) fn is_also_the_runs(event: &Envelope) -> bool {
    is_refused_edit(event) || file_changes::is_change(event)
}

/// The run's own span and the sessions it relayed at no node: everything a run
/// timeline draws above the nodes.
///
/// Read over the records that name no node — the whole store, or that share of
/// it — and `first`, the first record of the whole store, which is where the run
/// started whichever share this is read over.
fn run_level_spans(view: &Run<'_>, lens: &Lens<'_>, first: &Envelope, ends: &Ends) -> Vec<Value> {
    let mut spans: Vec<Value> = Vec::new();
    let events: Vec<(usize, &Envelope)> = view.events.iter().enumerate().collect();
    let run_id = format!("run.{}", view.paths.run);
    // A run ends when it stops being driven, and only then. A graph that has
    // completed and a run that recorded a stop are both over; anything else is
    // still open, however quiet it has gone.
    let closed = ends.end.is_some();
    let ended = ends.end.as_ref().map_or(Value::Null, |end| json!(end));
    spans.push(json!({
        "id": run_id,
        "kind": "run",
        "label": view.paths.run,
        "started_at": first.ts,
        "ended_at": ended,
        "phase": phase_word(view),
        // What the run itself recorded: the relayed turns belong to the
        // sessions below, and carrying them here too would draw every one
        // of them on the run's row twice.
        "events": [],
    }));
    let own: Vec<(usize, &Envelope)> = events
        .iter()
        .filter(|(_, event)| {
            (event.labels.node.is_some() && is_also_the_runs(event))
                || (event.labels.node.is_none() && event.source != Source::Agentgraph)
        })
        .copied()
        .collect();
    if let Some(Value::Object(run_span)) = spans.first_mut() {
        lens.fill(run_span, &own);
    }
    // The sessions relayed at no node: the run's own driving conversations,
    // which belong to the run rather than to any of its work. Left open until
    // the run closes, because a session that has stopped talking has not
    // necessarily stopped.
    let unattached: Vec<(usize, &Envelope)> = events
        .iter()
        .filter(|(_, event)| event.labels.node.is_none())
        .copied()
        .collect();
    for (session, relayed) in relayed_sessions(&unattached) {
        let mut span = Map::new();
        span.insert("id".into(), json!(format!("run-session.{session}")));
        span.insert("kind".into(), json!("dispatch"));
        span.insert("label".into(), json!(session));
        span.insert(
            "started_at".into(),
            json!(relayed.first().map(|(_, event)| &event.ts)),
        );
        span.insert(
            "ended_at".into(),
            if closed {
                json!(relayed.last().map(|(_, event)| &event.ts))
            } else {
                Value::Null
            },
        );
        span.insert("parent_id".into(), json!(run_id));
        // Running for as long as the run it is driving is: nothing closes a
        // run-level session of its own, so the run's own end is the only thing
        // that can speak for it, and "unknown" would be this crate declining to
        // say what the run already said.
        span.insert(
            "status".into(),
            json!(if closed { "done" } else { "running" }),
        );
        span.insert(
            "transport_role".into(),
            json!(relayed_transport_role(relayed.iter().map(|(_, event)| *event)).as_str()),
        );
        // A graph-started record can precede this session's member records
        // without stamping any member itself. Read the session's stamp across
        // its records; an undeclared member still rules out a persona fallback.
        let member = relayed.iter().find_map(|(_, event)| member_label(event));
        let persona = relayed
            .first()
            .and_then(|(_, event)| event.labels.persona.as_deref());
        if let Some(role) = lens.transcripts.declared.agent_role(member, persona) {
            span.insert("agent_role".into(), json!(role));
        }
        span.insert(
            "reference".into(),
            json!({ "kind": "conversation", "value": session }),
        );
        ConversationItem::insert_first_of(&mut span, session);
        lens.fill(&mut span, &relayed);
        spans.push(Value::Object(span));
    }
    spans
}

/// One node's spans on the run timeline: the node itself, then what it did as
/// categories rather than as records — the graph draws one lane per category and
/// opens the node for the rest.
///
/// Read over the node's own records alone, whichever reading holds them.
fn node_level_spans(view: &Run<'_>, node: &str, run_id: &str, lens: &Lens<'_>) -> Vec<Value> {
    let mut spans = vec![node_span(view, node, Some(run_id), lens)];
    let node_id = format!("node.{node}");
    let mine: Vec<(usize, &Envelope)> = view
        .events
        .iter()
        .enumerate()
        .filter(|(_, event)| event.labels.node.as_deref() == Some(node))
        .collect();
    let settled = mine.iter().find(|(_, event)| {
        event.source == Source::Pipeline
            && PipelineKind::from_wire(&event.kind) == Some(PipelineKind::NodeSettled)
    });
    spans.extend(waiting_span(view, settled, &node_id, node));
    spans.extend(queued_spans(&mine, &node_id, node, lens.positions));
    spans.extend(role_rollups(
        &mine,
        &node_id,
        node,
        lens.transcripts.declared,
    ));
    spans.extend(kept_spans(view, &mine, &node_id, node));
    spans
}

/// One node's span.
fn node_span(view: &Run<'_>, node: &str, parent: Option<&str>, lens: &Lens<'_>) -> Value {
    let events: Vec<(usize, &Envelope)> = view
        .events
        .iter()
        .enumerate()
        .filter(|(_, event)| event.labels.node.as_deref() == Some(node))
        .collect();
    // The node's own timeline lists, beside its refused edits, the records the
    // run raised for each of them, which is what says whether a refusal was read.
    let listed = if parent.is_none() {
        raised_for_refusals(view, &events)
    } else {
        events.clone()
    };
    let started = events
        .first()
        .map_or_else(now_rfc3339, |(_, event)| event.ts.clone());
    // The *last* settlement, not the first: a node the planner retried settles
    // more than once, and the span has to close where the node's work actually
    // ended rather than where its superseded attempt did.
    let settled = events.iter().rev().find(|(_, event)| {
        event.source == Source::Pipeline
            && PipelineKind::from_wire(&event.kind) == Some(PipelineKind::NodeSettled)
    });
    let mut span = Map::new();
    span.insert("id".into(), json!(format!("node.{node}")));
    span.insert("kind".into(), json!("node"));
    span.insert("label".into(), json!(node));
    span.insert("started_at".into(), json!(started));
    span.insert(
        "ended_at".into(),
        settled.map_or(Value::Null, |(_, event)| json!(event.ts)),
    );
    if let Some(parent) = parent {
        span.insert("parent_id".into(), json!(parent));
    }
    span.insert("node_id".into(), json!(node));
    if let Some(status) = settled
        .and_then(|(_, event)| event.payload.get("status"))
        .and_then(Value::as_str)
    {
        span.insert("status".into(), json!(status_word(status)));
    }
    lens.fill(&mut span, &listed);
    Value::Object(span)
}

/// `events`, a node's records, with every record of the run that names no node and
/// records, as `rejection`, one of those records' refused edits as the one it was
/// raised for: the reconciler's surface about a refusal, journalled at no node.
/// Nothing is attributed to the node that does not name one of its refusals so.
fn raised_for_refusals<'a>(
    view: &Run<'a>,
    events: &[(usize, &'a Envelope)],
) -> Vec<(usize, &'a Envelope)> {
    let refusals: HashSet<(&str, u64)> = events
        .iter()
        .filter(|(_, event)| is_refused_edit(event))
        .map(|(_, event)| (event.stream.as_str(), event.seq))
        .collect();
    if refusals.is_empty() {
        return events.to_vec();
    }
    let mut listed: Vec<(usize, &Envelope)> = events.to_vec();
    listed.extend(view.events.iter().enumerate().filter(|(_, event)| {
        event.labels.node.is_none()
            && rejection_of(event).is_some_and(|refusal| refusals.contains(&refusal))
    }));
    listed.sort_by_key(|(index, _)| *index);
    listed
}

/// The refused edit a record says it was raised for: its `rejection`, the
/// refusal's stream and seq, as the reconciler's surface records it.
pub(crate) fn rejection_of(event: &Envelope) -> Option<(&str, u64)> {
    let rejection = event.payload.get("rejection")?;
    Some((
        rejection.get("stream")?.as_str()?,
        rejection.get("seq")?.as_u64()?,
    ))
}

/// The agent-graph sessions a slice of a run's events relayed, each with its own
/// envelopes, in the order the slice first mentioned them.
///
/// A session id that could not survive a round trip through a route is dropped
/// rather than served: the client fetches a transcript by it, so an id it cannot
/// ask for is an id this crate must not offer.
fn relayed_sessions<'a>(
    events: &[(usize, &'a Envelope)],
) -> Vec<(&'a str, Vec<(usize, &'a Envelope)>)> {
    let mut sessions: Vec<(&str, Vec<(usize, &Envelope)>)> = Vec::new();
    // Where each session sits in `sessions`: a long run relays thousands of them,
    // and a search of the list per record would compare every record's session
    // with every one before it.
    let mut placed: HashMap<&str, usize> = HashMap::new();
    let mut named: Option<NamedSessions<'a>> = None;
    for (index, event) in events {
        if event.source != Source::Agentgraph {
            continue;
        }
        let session = event
            .labels
            .extra
            .get("session")
            .and_then(Value::as_str)
            .or_else(|| {
                named
                    .get_or_insert_with(|| NamedSessions::of(events))
                    .of_unnamed(event)
            });
        let Some(session) = session else {
            continue;
        };
        match placed.get(session) {
            Some(&at) => sessions[at].1.push((*index, event)),
            // Checked the first time it is met; one already placed was checked.
            None if ConversationId::try_from(session).is_ok() => {
                placed.insert(session, sessions.len());
                sessions.push((session, vec![(*index, event)]));
            }
            None => {}
        }
    }
    sessions
}

/// The session a record that names none of its own is attributed to: the first one
/// named, in the slice's order, by a record on its stream, and of its member where it
/// has one.
///
/// Held as an index made in one pass rather than found by a search of the slice per
/// record: a long run's run-level heartbeats name no session, and the first record of
/// their stream and member that does can lie tens of thousands of records in, so a
/// search per heartbeat compared over a hundred million records on a 76,000-record
/// journal and held Overall's first answer for seconds.
struct NamedSessions<'a> {
    /// The first session named on each stream.
    by_stream: HashMap<&'a str, &'a str>,
    /// The first session named on each stream by each member.
    by_member: HashMap<(&'a str, &'a str), &'a str>,
}

impl<'a> NamedSessions<'a> {
    fn of(events: &[(usize, &'a Envelope)]) -> Self {
        let mut by_stream = HashMap::new();
        let mut by_member = HashMap::new();
        for (_, candidate) in events {
            examined_by_fallback();
            let Some(session) = candidate
                .labels
                .extra
                .get("session")
                .and_then(Value::as_str)
            else {
                continue;
            };
            let stream = candidate.stream.as_str();
            by_stream.entry(stream).or_insert(session);
            if let Some(member) = member_label(candidate) {
                by_member.entry((stream, member)).or_insert(session);
            }
        }
        Self {
            by_stream,
            by_member,
        }
    }

    /// The session `event`'s stream, or its member on that stream, first named.
    fn of_unnamed(&self, event: &'a Envelope) -> Option<&'a str> {
        let stream = event.stream.as_str();
        match member_label(event) {
            None => self.by_stream.get(stream).copied(),
            Some(member) => self.by_member.get(&(stream, member)).copied(),
        }
    }
}

/// Counts one record the session fallback examined, in a test build only, so a test
/// can hold the fallback to one pass over its slice rather than a search per record.
#[inline]
fn examined_by_fallback() {
    #[cfg(test)]
    tests::FALLBACK_EXAMINED.with(|examined| examined.set(examined.get() + 1));
}

/// One recorded moment: the epoch milliseconds a reading orders by, and the stamp
/// the wire is served.
#[derive(Clone)]
struct Moment {
    at: i128,
    ts: String,
}

impl Moment {
    /// The moment one record was written, or `None` for a stamp this crate cannot
    /// order — which is a record it must not draw a span from.
    fn of(event: &Envelope) -> Option<Self> {
        moment_at(&event.ts)
    }
}

/// One stamp as a moment, or `None` where it cannot be ordered.
///
/// From a string rather than an envelope, because a report's `SessionLink` rows
/// are bounds no record carries and a span is drawn over them all the same.
fn moment_at(ts: &str) -> Option<Moment> {
    millis_of(ts).map(|at| Moment {
        at,
        ts: ts.to_owned(),
    })
}

/// A session's own first and last records bound its lane. External closure
/// proves it ended, but does not add the time another session spent to its work.
fn session_interval(
    index: &SessionIndex<'_>,
    session: &str,
    relayed: &[(usize, &Envelope)],
) -> (Moment, Option<Moment>) {
    let mut seen: HashSet<*const Envelope> = HashSet::new();
    let mut held: Vec<(usize, &Envelope)> = index
        .members
        .get(session)
        .into_iter()
        .flatten()
        .copied()
        .chain(relayed.iter().copied())
        .filter(|(_, event)| seen.insert(std::ptr::from_ref::<Envelope>(*event)))
        .collect();
    // In the node's own order first, so records stamped alike keep it.
    held.sort_by_key(|(position, _)| *position);
    let mut own: Vec<Moment> = held
        .into_iter()
        .filter_map(|(_, event)| Moment::of(event))
        .collect();
    own.sort_by_key(|moment| moment.at);
    let started = own.first().cloned().unwrap_or_else(|| Moment {
        at: 0,
        ts: now_rfc3339(),
    });
    let last = own.last().cloned().unwrap_or_else(|| started.clone());
    let reaches = |at: Option<i128>| at.is_some_and(|at| at >= last.at);
    let closed = reaches(index.closers)
        || reaches(index.member_closers.get(session).copied())
        || relayed
            .iter()
            .any(|(_, own)| reaches(index.graph_settled.get(own.stream.as_str()).copied()));
    (started, closed.then_some(last))
}

/// One pass over a node's records for what [`session_interval`] asks of each of
/// its sessions: a node runs hundreds of sessions over thousands of records, and
/// asking every record about every session was seconds of a node's timeline.
struct SessionIndex<'a> {
    /// Each session's own records, by `{stream}.{member}`.
    members: HashMap<String, Vec<(usize, &'a Envelope)>>,
    /// The latest record that closes every session: a settlement, a dispatch, or
    /// a session the forge closed.
    closers: Option<i128>,
    /// The latest record that closes one session: its member settling or dying.
    member_closers: HashMap<String, i128>,
    /// The latest graph settlement on each stream.
    graph_settled: HashMap<&'a str, i128>,
}

impl<'a> SessionIndex<'a> {
    fn of(events: &[(usize, &'a Envelope)]) -> Self {
        let mut index = Self {
            members: HashMap::new(),
            closers: None,
            member_closers: HashMap::new(),
            graph_settled: HashMap::new(),
        };
        let later = |held: Option<i128>, at: Option<i128>| match (held, at) {
            (Some(held), Some(at)) => Some(held.max(at)),
            (held, at) => held.or(at),
        };
        // Each `{stream}.{member}` spelled once per session rather than once per
        // record: a long run relays a hundred thousand records of a few thousand.
        let mut spelled: HashMap<(&'a str, &'a str), String> = HashMap::new();
        for &(position, event) in events {
            let key = member_label(event).map(|member| {
                spelled
                    .entry((event.stream.as_str(), member))
                    .or_insert_with(|| format!("{}.{member}", event.stream))
                    .as_str()
            });
            let kind = event.kind.0.as_str();
            if event.source == Source::Pipeline
                && matches!(kind, "node-settled" | "node-dispatched")
                || event.source == Source::Vcs && kind == vcs::SESSION_CLOSED
            {
                index.closers = later(index.closers, millis_of(&event.ts));
            }
            if event.source == Source::Agentgraph {
                if kind == "graph-settled" {
                    if let Some(at) = millis_of(&event.ts) {
                        let held = index
                            .graph_settled
                            .entry(event.stream.as_str())
                            .or_insert(at);
                        *held = (*held).max(at);
                    }
                }
                if [graph::MEMBER_SETTLED, graph::MEMBER_DIED].contains(&kind) {
                    if let (Some(key), Some(at)) = (key, millis_of(&event.ts)) {
                        match index.member_closers.get_mut(key) {
                            Some(held) => *held = (*held).max(at),
                            None => {
                                index.member_closers.insert(key.to_owned(), at);
                            }
                        }
                    }
                }
            }
            if let Some(key) = key {
                match index.members.get_mut(key) {
                    Some(records) => records.push((position, event)),
                    None => {
                        index
                            .members
                            .insert(key.to_owned(), vec![(position, event)]);
                    }
                }
            }
        }
        index
    }
}

/// The branch a node opened and what became of it, from the records `onevcs`
/// relayed for it.
///
/// Both ends are relayed records, so the interval is recorded rather than
/// derived. A node that did no publication work contributes none, and one
/// nothing closed is served open-ended. It opens at publication work rather than
/// at the worktree the dispatch was cut into — see [`vcs::SILENT_ON_PUBLICATION`]
/// and `src/AGENTS.md`.
fn publication_span(events: &[(usize, &Envelope)], parent: &str, node: &str) -> Option<Value> {
    let relayed = |kinds: &[&str]| {
        events
            .iter()
            .find(|(_, event)| {
                event.source == Source::Vcs && kinds.contains(&event.kind.0.as_str())
            })
            .map(|(_, event)| *event)
    };
    let last_relayed = |kinds: &[&str]| {
        events
            .iter()
            .rev()
            .find(|(_, event)| {
                event.source == Source::Vcs && kinds.contains(&event.kind.0.as_str())
            })
            .map(|(_, event)| *event)
    };
    let opened = events
        .iter()
        .find(|(_, event)| {
            event.source == Source::Vcs
                && !vcs::SILENT_ON_PUBLICATION.contains(&event.kind.0.as_str())
        })
        .map(|(_, event)| *event)?;
    let merged = last_relayed(&[vcs::CHANGE_MERGED, vcs::MERGE_COMPLETED]);
    let conflicted = last_relayed(&[vcs::SYNC_CONFLICT]);
    let change = last_relayed(&[vcs::CHANGE_MERGED, vcs::CHANGE_OPENED]);
    // A change left open is watched until its checks settle and its draft is
    // lifted or kept for review, so the run's part in it ends at the last of
    // those rather than at the moment it was opened.
    let left_open = last_relayed(&[
        vcs::CHANGE_MERGED,
        vcs::CHANGE_OPENED,
        vcs::CHECKS_SETTLED,
        vcs::DRAFT_LIFTED,
        vcs::DRAFT_LIFTED_EARLY,
        vcs::DRAFT_KEPT_FOR_REVIEW,
    ])
    .filter(|_| change.is_some());
    // What closed the publication, in the order those records mean: a merge ends
    // it, a conflict ends it without one, a change left open ends the run's part
    // in it, and the worktree going away ends it whatever became of the branch —
    // last, because it says only that nothing more can happen on it. Nothing
    // closing it is an in-flight publication, not an error.
    let closed = merged
        .or(conflicted)
        .or(left_open)
        .or_else(|| last_relayed(&[vcs::SESSION_CLOSED]));
    let branch = relayed(&[vcs::SESSION_OPENED])
        .unwrap_or(opened)
        .payload
        .get("branch")
        .and_then(Value::as_str)
        .unwrap_or(node);
    let mut span = Map::new();
    span.insert("id".into(), json!(format!("publication.{node}")));
    span.insert("kind".into(), json!("publication"));
    span.insert("label".into(), json!(branch));
    span.insert("started_at".into(), json!(opened.ts));
    span.insert(
        "ended_at".into(),
        closed.map_or(Value::Null, |event| json!(event.ts)),
    );
    span.insert("parent_id".into(), json!(parent));
    span.insert("node_id".into(), json!(node));
    // What became of the branch, and served only where a record said: a
    // publication whose worktree simply went away is over without the run having
    // ruled on it, and a status invented for that would be this crate answering
    // a question nothing asked.
    if let Some(status) = merged
        .map(|_| "merged")
        .or_else(|| conflicted.map(|_| "conflict"))
        .or_else(|| change.map(|_| "open"))
    {
        span.insert("status".into(), json!(status));
    }
    if let Some(url) = change
        .and_then(|event| event.payload.get("url"))
        .and_then(Value::as_str)
    {
        span.insert("reference".into(), json!({ "kind": "pr", "value": url }));
    }
    span.insert("events".into(), Value::Array(Vec::new()));
    Some(Value::Object(span))
}

/// The contention one node met on the locks its publication had to take, as one
/// summary rather than as one span per wait.
///
/// `onevcs` times every wait itself and relays it with the identity it queued on
/// — a real publication takes thousands of them, and a graph that drew one span
/// each would be a download rather than a reading. What is served is the count
/// and the total the run actually waited, which is the pair the client's own
/// aggregate lane plots; a reader who wants the individual waits opens the node,
/// where each `lock-wait` is still an event of its own.
///
/// The interval is the recorded one read backwards: the record is written when
/// the turn came, and carries how long it had been waiting for it.
fn lock_wait_rollup(events: &[(usize, &Envelope)], parent: &str, node: &str) -> Option<Value> {
    let waits: Vec<(&Envelope, u64)> = events
        .iter()
        .filter(|(_, event)| event.source == Source::Vcs && event.kind.0 == vcs::LOCK_WAIT)
        .filter_map(|(_, event)| seconds_as_ms(event.payload.get("elapsed")).map(|ms| (*event, ms)))
        .collect();
    let first = waits.first()?;
    let last = waits.last()?;
    let total: u64 = waits.iter().map(|(_, ms)| *ms).sum();
    let started = millis_of(&first.0.ts)
        .map(|at| at.saturating_sub(i128::from(first.1)))
        .and_then(rfc3339_of)
        .unwrap_or_else(|| first.0.ts.clone());
    Some(json!({
        "id": format!("rollup.{node}.lock-wait"),
        "kind": "rollup",
        // The kind it summarizes, which is how a client reads its lane: a rollup
        // is never named for being one.
        "label": vcs::LOCK_WAIT,
        "started_at": started,
        "ended_at": last.0.ts,
        "parent_id": parent,
        "node_id": node,
        "count": waits.len(),
        "total_duration_ms": total,
        "events": Vec::<Value>::new(),
    }))
}

/// The wait on a person a node's settlement records, when it recorded one.
///
/// Real recorded time, drawn as its own span rather than as silence — including
/// for a human action, which is never dispatched at all and would otherwise
/// contribute no span but its own settlement.
fn waiting_span(
    view: &Run<'_>,
    settled: Option<&(usize, &Envelope)>,
    parent: &str,
    node: &str,
) -> Option<Value> {
    let (_, wait_start) = settled.filter(|(_, event)| {
        event.payload.get("status").and_then(Value::as_str) == Some("waiting")
    })?;
    let attested = view.events.iter().find(|event| {
        event.source == Source::Pipeline
            && PipelineKind::from_wire(&event.kind) == Some(PipelineKind::HumanAttested)
            && event.labels.node.as_deref() == Some(node)
    });
    Some(json!({
        "id": format!("human-wait.{node}"),
        "kind": "human-wait",
        "label": format!("{node} awaiting a person"),
        "started_at": wait_start.ts,
        "ended_at": attested.map_or(Value::Null, |event| json!(event.ts)),
        "parent_id": parent,
        "node_id": node,
        "events": Vec::<Value>::new(),
    }))
}

/// Which of the loop's two hold records one envelope is.
///
/// Both bound a span — a hold that changed opens the next one and closes the one
/// before it, and the clearance closes the last — so what separates them is not
/// *whether* they matter but which end they are. A `bool` here read as neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HoldMark {
    /// `node-held`: the loop is not running this node, and these are the reasons.
    Held,
    /// `node-unheld`: the hold cleared.
    Cleared,
}

/// Why the loop was not running this node, drawn as the spans it recorded.
///
/// The engine writes `node-held` when a hold **begins** and again whenever what
/// the node is held by **changes**, and `node-unheld` when it clears — never on a
/// pass where a node is held by what it was already held by. Those transitions are
/// what makes the queue legible: a node behind three running nodes is held first
/// by all three, then by the two that are left, then by the last, and then it
/// dispatches. So each record opens a span that closes at the next record of
/// either kind, and the last one closes at the `node-unheld` — which is why a
/// reader meets three successive spans naming three shrinking sets rather than one
/// bar naming whatever was ahead of it first.
///
/// A node still held serves the last span with a null `ended_at`, on the rule every
/// unclosed span here is served by. **A run recorded before the engine wrote any of
/// this serves no queued span at all**: the gap it shows today is the gap it goes
/// on showing, because a span inferred from a dispatch that came late would be
/// indistinguishable from one the run actually recorded.
fn queued_spans(
    events: &[(usize, &Envelope)],
    parent: &str,
    node: &str,
    positions: Option<&[usize]>,
) -> Vec<Value> {
    let marks: Vec<(usize, &Envelope, HoldMark)> = events
        .iter()
        .filter_map(|(index, event)| {
            if event.source != Source::Pipeline {
                return None;
            }
            match PipelineKind::from_wire(&event.kind) {
                Some(PipelineKind::NodeHeld) => Some((*index, *event, HoldMark::Held)),
                Some(PipelineKind::NodeUnheld) => Some((*index, *event, HoldMark::Cleared)),
                _ => None,
            }
        })
        .collect();
    let mut spans: Vec<Value> = Vec::new();
    for (position, (index, event, mark)) in marks.iter().enumerate() {
        if *mark != HoldMark::Held {
            continue;
        }
        let reasons = hold_reasons(event.payload.get("reasons"));
        // A record whose every entry this build could not read says nothing a
        // reader can act on, and a span carrying no reason would draw the empty
        // interval back as an explanation nobody wrote.
        if reasons.is_empty() {
            continue;
        }
        let mut span = Map::new();
        // Keyed by the record that opened it, because a node is held several
        // times over and the *hold* is what each span identifies.
        span.insert(
            "id".into(),
            json!(format!(
                "queued.{node}.{}",
                positions
                    .and_then(|positions| positions.get(*index).copied())
                    .unwrap_or(*index)
            )),
        );
        span.insert("kind".into(), json!("queued"));
        span.insert("label".into(), json!(node));
        span.insert("started_at".into(), json!(event.ts));
        span.insert(
            "ended_at".into(),
            marks
                .get(position + 1)
                .map_or(Value::Null, |(_, next, _)| json!(next.ts)),
        );
        span.insert("parent_id".into(), json!(parent));
        span.insert("node_id".into(), json!(node));
        span.insert("reasons".into(), Value::Array(reasons));
        span.insert("events".into(), json!(Vec::<Value>::new()));
        spans.push(Value::Object(span));
    }
    spans
}

/// The `reasons` array one hold record carried, as the wire serves it.
///
/// `kind` is the one thing an entry must carry and it is served **open**, on the
/// terms a timeline event's own `kind` is: the vocabulary is the engine's and it
/// is released on its own schedule, so a reason a later engine writes reaches a
/// reader as its own distinct reason rather than being dropped — which is what
/// keeps "held by two things" from reading as "held by one". Every other field is
/// served exactly where the record carried one this build could read, on the same
/// discipline [`release_facts`] keeps: nothing here is defaulted, because a field
/// filled in here would be this crate saying something no record did.
///
/// The four the engine writes today are `dependencies` (`blocking`, the
/// dependencies that have not settled), `concurrency` (`ahead`, the dispatches in
/// flight, and the run's `limit`), `decision` (`reference`, the decision point
/// holding the subtree) and `release` (`awaiting`, the dependencies whose releases
/// have not happened). What a decision or a release *is* stays on the
/// `decision-pending` and `release-wait` records beside it; these name only which
/// one holds the node.
fn hold_reasons(reasons: Option<&Value>) -> Vec<Value> {
    let Some(entries) = reasons.and_then(Value::as_array) else {
        return Vec::new();
    };
    entries.iter().filter_map(hold_reason).collect()
}

/// One entry of that array, or `None` for one that names no reason at all.
fn hold_reason(entry: &Value) -> Option<Value> {
    let entry = entry.as_object()?;
    let mut reason = Map::new();
    reason.insert(
        "kind".into(),
        json!(non_empty(entry.get("kind").and_then(Value::as_str))?),
    );
    for key in ["blocking", "ahead", "awaiting"] {
        let named: Vec<Value> = entry
            .get(key)
            .and_then(Value::as_array)
            .map(|ids| {
                ids.iter()
                    .filter_map(|id| non_empty(id.as_str()))
                    .map(|id| json!(id))
                    .collect()
            })
            .unwrap_or_default();
        if !named.is_empty() {
            reason.insert(key.to_owned(), Value::Array(named));
        }
    }
    if let Some(limit) = entry.get("limit").and_then(Value::as_u64) {
        reason.insert("limit".into(), json!(limit));
    }
    if let Some(reference) = non_empty(entry.get("reference").and_then(Value::as_str)) {
        reason.insert("reference".into(), json!(reference));
    }
    Some(Value::Object(reason))
}

/// What a node kept: one span per artifact it stored, and the branch it published.
fn kept_spans(
    view: &Run<'_>,
    events: &[(usize, &Envelope)],
    parent: &str,
    node: &str,
) -> Vec<Value> {
    let mut kept: Vec<Value> = evidence(view, node)
        .into_iter()
        .map(|record| {
            json!({
                "id": format!("verification.{node}.{}", record.artifact),
                "kind": "verification",
                "label": record.artifact,
                "started_at": record.since,
                "ended_at": record.at,
                "parent_id": parent,
                "node_id": node,
                "status": if record.ok { "ok" } else { "failed" },
                "detail": {
                    "ok": record.ok,
                    "output_tail": record.output_tail,
                    "artifact_id": record.artifact,
                },
                "events": Vec::<Value>::new(),
            })
        })
        .collect();
    kept.extend(publication_span(events, parent, node));
    kept.extend(lock_wait_rollup(events, parent, node));
    kept
}

/// One node's dispatched sessions, summarized one span per category.
///
/// The graph-level reading of a run is a reading rather than a download: a node
/// that dispatched two hundred sessions is two hundred spans at node scope and
/// one per category here, carrying the pair that names the category and the count
/// it stands for. No events, no references, no bodies — a reader who wants those
/// opens the node.
///
/// The category is the *pair* and not either half of it: the party that ran
/// the sessions and the member word the run's graph declared them as. On this
/// host the lint member is its own word under its own transport, and a session
/// that ran under one member's word on another party's transport — the pair
/// under which a lint side used to borrow the worker's word — is still told
/// apart from the worker by the transport half alone.
fn role_rollups(
    events: &[(usize, &Envelope)],
    parent: &str,
    node: &str,
    declared: &DeclaredMembers,
) -> Vec<Value> {
    let dispatched = events.iter().find(|(_, event)| {
        event.source == Source::Pipeline
            && PipelineKind::from_wire(&event.kind) == Some(PipelineKind::NodeDispatched)
    });
    let Some((_, start)) = dispatched else {
        return Vec::new();
    };
    // The *last* settlement, for the same reason [`node_span`] takes it: a node
    // the planner retried settles more than once, and a category still running
    // under the attempt in flight is not closed by the record that closed the
    // attempt it superseded.
    let settled = events.iter().rev().find(|(_, event)| {
        event.source == Source::Pipeline
            && PipelineKind::from_wire(&event.kind) == Some(PipelineKind::NodeSettled)
    });
    let mut counted: Vec<Category> = Vec::new();
    let index = SessionIndex::of(events);
    for (session, relayed) in relayed_sessions(events) {
        let Some(role) = declared.role_of_dispatched(
            relayed
                .iter()
                .find(|(_, e)| e.labels.extra.get("session").is_some())
                .or_else(|| relayed.first())
                .map(|(_, event)| *event),
            start,
        ) else {
            continue;
        };
        let pair = (
            relayed_transport_role(relayed.iter().map(|(_, e)| *e)),
            role,
        );
        // A category runs for as long as the sessions in it did, and not for as
        // long as the node that ran them: a drafting turn inside a node that
        // worked for four hours took a minute, and a lane drawn over the node's
        // window says the drafting was what the node was doing all along.
        let (began, over) = session_interval(&index, session, &relayed);
        match counted.iter_mut().find(|category| category.pair == pair) {
            Some(category) => category.fold(began, over),
            None => counted.push(Category::of(pair, began, over)),
        }
        // The judge that supervised the session, in a category of its own: one
        // party of the same member, bounded by the supervisor's own turn records
        // relayed on the session (`role: user`) — the one account of the judge a
        // journal holds — so the graph reads the rulings beside the work rather
        // than as more of it, as the node view's judge lane does.
        if let Some((judged_from, judged_until)) = supervised(&relayed) {
            let judged = (JUDGE_PARTY, role);
            match counted.iter_mut().find(|category| category.pair == judged) {
                Some(category) => category.fold(judged_from, judged_until),
                None => counted.push(Category::of(judged, judged_from, judged_until)),
            }
        }
    }
    if counted.is_empty() {
        // Dispatched and nothing relayed: still one category, because the node
        // was dispatched and the row has to say so. Nothing bounds it but the
        // node's own window, which is all the run said about it.
        if let Some(role) = declared.role_of(start) {
            counted.extend(Moment::of(start).map(|began| {
                Category::of(
                    (transport_role(start), role),
                    began,
                    settled.and_then(|(_, event)| Moment::of(event)),
                )
            }));
        }
    }
    counted
        .into_iter()
        .map(|category| {
            let (transport, role) = category.pair;
            let (started, count) = (category.started.ts.clone(), category.count);
            let ended = category.ended();
            json!({
                "id": format!("rollup.{node}.{}.{role}", transport.as_str()),
                "kind": "rollup",
                "label": "dispatch",
                "started_at": started,
                "ended_at": ended.map_or(Value::Null, |moment| json!(moment.ts)),
                "parent_id": parent,
                "node_id": node,
                "count": count,
                "agent_role": role,
                "transport_role": transport.as_str(),
                "events": Vec::<Value>::new(),
            })
        })
        .collect()
}

/// When a session's supervisor first took a turn and when it last finished one,
/// from its `role: user` turn records; the end is open while a supervisor turn
/// has started and not completed. `None` for a session no supervisor judged.
fn supervised(relayed: &[(usize, &Envelope)]) -> Option<(Moment, Option<Moment>)> {
    let supervisor = |event: &Envelope| {
        event.payload.get(graph::ROLE).and_then(Value::as_str) == Some(SUPERVISOR_ROLE)
    };
    let mut opened: Option<Moment> = None;
    let mut closed: Option<Moment> = None;
    let mut open = 0_usize;
    for (_, event) in relayed {
        if !supervisor(event) {
            continue;
        }
        if event.kind.0 == graph::TURN_STARTED {
            open += 1;
            if opened.is_none() {
                opened = Moment::of(event);
            }
        } else if event.kind.0 == graph::TURN_COMPLETED {
            open = open.saturating_sub(1);
            closed = Moment::of(event);
        }
    }
    let opened = opened?;
    Some((opened, if open > 0 { None } else { closed }))
}

/// The party word a supervisor's turn records carry: the other side of the pair,
/// relayed on the worker's own session.
const SUPERVISOR_ROLE: &str = "user";

/// How far a category of sessions has got.
///
/// The two states are exclusive by construction rather than by agreement between
/// a flag and a moment: a category holding a session the run has not ended has no
/// latest end to serve, whatever the sessions beside it did. Where every session
/// ended, what [`Reach::Ended`] carries is the latest of their ends.
enum Reach {
    Ended(Moment),
    Running,
}

/// One category of a node's sessions, and the interval they ran over between
/// them: the transport-and-semantic pair that names it, the earliest start
/// among them, and how far their ends have got.
struct Category<'r> {
    /// The party that ran the sessions and the member the run's graph declared
    /// them as — borrowed from the run's declarations, because the word is the
    /// run's own and this crate keeps no copy of it.
    pair: (Party, &'r MemberName),
    count: usize,
    started: Moment,
    reach: Reach,
}

impl<'r> Category<'r> {
    fn of(pair: (Party, &'r MemberName), started: Moment, ended: Option<Moment>) -> Self {
        Self {
            pair,
            count: 1,
            started,
            reach: ended.map_or(Reach::Running, Reach::Ended),
        }
    }

    fn fold(&mut self, started: Moment, ended: Option<Moment>) {
        self.count += 1;
        if started.at < self.started.at {
            self.started = started;
        }
        self.reach = match (std::mem::replace(&mut self.reach, Reach::Running), ended) {
            (Reach::Running, _) | (Reach::Ended(_), None) => Reach::Running,
            (Reach::Ended(latest), Some(moment)) => Reach::Ended(if moment.at > latest.at {
                moment
            } else {
                latest
            }),
        };
    }

    fn ended(self) -> Option<Moment> {
        match self.reach {
            Reach::Ended(moment) => Some(moment),
            Reach::Running => None,
        }
    }
}

/// One node's own work: the node span, then a dispatch span per session.
///
/// One pass rather than one per round. A node's records are its records: the
/// engine dispatches it when its dependencies settle and re-asks a dispatch that
/// produced nothing, and every attempt is the same node doing the same work, so
/// the node has one span and the sessions under it are all of the sessions it
/// ran.
fn node_spans(view: &Run<'_>, node: &str, lens: &Lens<'_>) -> Vec<Value> {
    let mut spans: Vec<Value> = Vec::new();
    let events: Vec<(usize, &Envelope)> = view
        .events
        .iter()
        .enumerate()
        .filter(|(_, event)| event.labels.node.as_deref() == Some(node))
        .collect();
    if events.is_empty() {
        return spans;
    }
    let node_id = format!("node.{node}");
    spans.push(node_span(view, node, None, lens));
    // The last settlement, for the same reason [`node_span`] takes it: a node the
    // planner retried settled once already, and the attempt that is running now
    // is not closed by the record that closed the one it superseded.
    let settled = events.iter().rev().find(|(_, event)| {
        event.source == Source::Pipeline
            && PipelineKind::from_wire(&event.kind) == Some(PipelineKind::NodeSettled)
    });

    spans.extend(waiting_span(view, settled, &node_id, node));
    spans.extend(queued_spans(&events, &node_id, node, lens.positions));

    // The evidence the node kept and the branch it published: both sit inside
    // the dispatch they were recorded during, so both are appended after it.
    // The plot paints in the order it is given, and a segment underneath one
    // that covers it is a segment no pointer can reach.
    let mut inside = kept_spans(view, &events, &node_id, node);

    let dispatched = events.iter().find(|(_, event)| {
        event.source == Source::Pipeline
            && PipelineKind::from_wire(&event.kind) == Some(PipelineKind::NodeDispatched)
    });
    let Some((_, start)) = dispatched else {
        spans.append(&mut inside);
        return spans;
    };
    let key = dispatch_key(&view.paths.run, node);
    // A node whose latest settlement is older than its latest dispatch was
    // re-asked and is running again; one the run has not settled at all is
    // running for the first time. Both are a state the run is asserting rather
    // than one this crate is guessing, and leaving it absent would leave a reader
    // with "unknown" for the one case they can see is in flight.
    let settled_position = settled.map(|(index, _)| *index);
    let redispatched = events
        .iter()
        .rev()
        .find(|(_, event)| {
            event.source == Source::Pipeline
                && PipelineKind::from_wire(&event.kind) == Some(PipelineKind::NodeDispatched)
        })
        .is_some_and(|(index, _)| settled_position.is_none_or(|settled| *index > settled));
    let status = if redispatched {
        "running"
    } else {
        settled
            .and_then(|(_, event)| event.payload.get("status"))
            .and_then(Value::as_str)
            .map_or("running", status_word)
    };

    // One span per session the node ran under, all carrying the same
    // `dispatch_id`: that key is what groups them back into the one dispatch
    // they are, and a node that ran a worker, a judge and a check-in at once
    // is three transcripts an operator has to be able to tell apart. A
    // dispatch that relayed no session at all is still one span, because the
    // node was dispatched and that is a fact of its own.
    let index = SessionIndex::of(&events);
    let mut sessions = relayed_sessions(&events);
    if sessions.is_empty() {
        sessions.push((node, Vec::new()));
    }

    for (session, relayed) in sessions {
        let named = relayed.is_empty().then(|| format!("{node} dispatch"));
        let mut span = Map::new();
        span.insert("id".into(), json!(format!("dispatch.{session}")));
        span.insert("kind".into(), json!("dispatch"));
        span.insert(
            "label".into(),
            json!(named.clone().unwrap_or_else(|| session.to_owned())),
        );
        // What this session ran over, and not what the node did: a node dispatched
        // three times ran three of these and a lifecycle node runs several in
        // sequence, so the node's window is the window of all of them and answers
        // nothing about any one. A dispatch that relayed no session is the one
        // exception — there is nothing to bracket, so the node's own window is
        // all the run said about it.
        let (began, over) = if named.is_some() {
            (
                Moment::of(start),
                (!redispatched)
                    .then(|| settled.and_then(|(_, event)| Moment::of(event)))
                    .flatten(),
            )
        } else {
            let (began, over) = session_interval(&index, session, &relayed);
            (Some(began), over)
        };
        span.insert(
            "started_at".into(),
            began.map_or_else(|| json!(start.ts), |moment| json!(moment.ts)),
        );
        span.insert(
            "ended_at".into(),
            over.map_or(Value::Null, |moment| json!(moment.ts)),
        );
        span.insert("parent_id".into(), json!(node_id));
        span.insert("node_id".into(), json!(node));
        if let Some(step) = relayed
            .first()
            .and_then(|(_, event)| event.labels.step.as_deref())
        {
            // Which step of a lifecycle node this session ran: the node runs
            // several in sequence on one branch, and the label is the only thing
            // that tells one of their transcripts from the next.
            span.insert("step_id".into(), json!(step));
        }
        if let Some(key) = &key {
            span.insert("dispatch_id".into(), json!(key));
        }
        // The party that ran this session, not the party the node was
        // dispatched under: the two differ exactly when the dispatch ran a
        // supervising or a lint chain beside its worker, which is the pair a
        // reader needs to tell three concurrent transcripts apart.
        span.insert(
            "transport_role".into(),
            json!(if relayed.is_empty() {
                transport_role(start).as_str()
            } else {
                relayed_transport_role(relayed.iter().map(|(_, event)| *event)).as_str()
            }),
        );
        if let Some(role) = lens.transcripts.declared.role_of_dispatched(
            relayed
                .iter()
                .find(|(_, e)| e.labels.extra.get("session").is_some())
                .or_else(|| relayed.first())
                .map(|(_, event)| *event),
            start,
        ) {
            span.insert("agent_role".into(), json!(role));
        }
        span.insert("status".into(), json!(status));
        if named.is_none() {
            span.insert(
                "reference".into(),
                json!({ "kind": "conversation", "value": session }),
            );
            ConversationItem::insert_first_of(&mut span, session);
        }
        lens.fill(&mut span, &relayed);
        let sibling = judge_span(lens.transcripts, session, &span);
        spans.push(Value::Object(span));
        // Pushed straight after the dispatch it supervised, and as its sibling
        // rather than its child: a client gathers a judge lane under the most
        // recent agent session opened in the same scope, which is exactly this
        // pairing.
        spans.extend(sibling);
    }
    spans.append(&mut inside);
    spans
}

/// The judge's lane beside one dispatch, or `None` where the report holds no
/// judge turn to draw it over.
///
/// Everything but the interval, the party and the events is the worker's span:
/// the two ran under one dispatch, at one node, in one step, as one member —
/// so the `agent_role` is the dispatch's own, kept rather than rewritten — and
/// a lane that disagreed about any of those would be an unrelated row beside it.
fn judge_span(
    transcripts: &Transcripts<'_>,
    session: &str,
    dispatch: &Map<String, Value>,
) -> Option<Value> {
    let report = transcripts
        .sessions
        .iter()
        .find(|folded| folded.session.as_str() == session)?
        .stored
        .as_ref()
        .map(|stored| &stored.report)?;
    let (opened, closed) = judge_interval(report)?;
    let transport = JUDGE_PARTY;
    let id = judge_session(session);
    let mut span = dispatch.clone();
    span.insert("id".into(), json!(format!("dispatch.{id}")));
    span.insert("label".into(), json!(id));
    span.insert("started_at".into(), json!(opened.ts));
    span.insert(
        "ended_at".into(),
        closed.map_or(Value::Null, |moment| json!(moment.ts)),
    );
    span.insert("transport_role".into(), json!(transport.as_str()));
    span.insert(
        "reference".into(),
        json!({ "kind": "conversation", "value": id }),
    );
    ConversationItem::insert_first_of(&mut span, &id);
    span.insert("events".into(), json!(Vec::<Value>::new()));
    Some(Value::Object(span))
}

/// What each of a run's nodes was last seen doing from inside a turn.
///
/// `oneagentgraph` publishes a bounded tool summary while the turn is still
/// running — that is what `turn-activity` is for, and it is streamed rather than
/// held back — so a run being watched has something in flight to report between
/// turns. One entry per node, carrying its latest summary and how many it has
/// recorded, oldest first: a reader takes the last of them as what the run is
/// doing now.
///
/// A summary stamped at no node is not served, and neither is one whose node is
/// a name a route would refuse: the client's own record requires the node, and it
/// reads the node's timeline by it — so a node it cannot ask for is a node this
/// crate must not offer. Neither is one the reader's filter excluded: an activity
/// summary is a record like any other, and this is the listing of them.
#[must_use]
pub(crate) fn live_activity_over(view: &Run<'_>, filter: &EventFilter) -> Vec<Value> {
    let mut fold = ActivityFold::default();
    for event in view.events {
        fold.absorb(event, filter);
    }
    fold.settle();
    fold.entries()
}

/// The fold behind [`live_activity_over`], one record at a time, so a live
/// reading keeps it current from the records a refresh appended alone.
#[derive(Debug, Default, Clone)]
pub(crate) struct ActivityFold {
    order: Vec<String>,
    latest: BTreeMap<String, (i128, Value)>,
    identities: HashSet<(String, u64)>,
    /// Each node's latest record, its description read only when the entries
    /// are: a fold over a run's whole journal resolves one transcript per node
    /// rather than one per record.
    unresolved: HashMap<String, Envelope>,
}

impl ActivityFold {
    /// Take one record into the fold: a repeated producer identity is counted
    /// once, and anything but a node's `turn-activity` the filter admits is
    /// passed over.
    pub(crate) fn absorb(&mut self, event: &Envelope, filter: &EventFilter) {
        if !self.identities.insert((event.stream.clone(), event.seq)) {
            return;
        }
        if event.source != Source::Agentgraph
            || event.kind.0 != graph::TURN_ACTIVITY
            || !filter.allows(event)
        {
            return;
        }
        // One entry per node, keyed by the node alone: a node is dispatched once
        // per readiness and re-asked in place, so what it is doing now is one
        // answer rather than one per batch it belonged to.
        let (Some(node), Some(at)) = (
            event
                .labels
                .node
                .as_deref()
                .and_then(|node| NodeId::try_from(node).ok()),
            millis_of(&event.ts),
        ) else {
            return;
        };
        let node = node.as_str().to_owned();
        let counted = self
            .latest
            .get(&node)
            .and_then(|(_, seen)| seen["events"].as_u64())
            .unwrap_or(0);
        #[allow(clippy::cast_precision_loss)]
        // Epoch milliseconds, which f64 carries exactly past any date a run
        // records; the client reads this as its own clock.
        let stamp = at as f64;
        let mut entry = Map::new();
        entry.insert("node".into(), json!(node));
        entry.insert(
            "event_id".into(),
            json!(format!("{}.{}", event.stream, event.seq)),
        );
        // The step within a lifecycle node, when the record names one: the node
        // runs several in sequence on one branch, and which of them is talking is
        // what a reader watching it needs.
        if let Some(step) = event.labels.step.as_deref() {
            entry.insert("step".into(), json!(step));
        }
        entry.insert("at".into(), json!(stamp));
        // The call in one line, as the engine's resolver describes it; read
        // for the record that stays latest, in `settle`.
        entry.insert("description".into(), json!(""));
        for field in ["kind", "name", "detail"] {
            entry.insert(
                field.into(),
                json!(event
                    .payload
                    .get(field)
                    .and_then(Value::as_str)
                    .unwrap_or_default()),
            );
        }
        entry.insert("events".into(), json!(counted + 1));
        self.unresolved.insert(node.clone(), event.clone());
        if self
            .latest
            .insert(node.clone(), (at, Value::Object(entry)))
            .is_none()
        {
            self.order.push(node);
        }
    }

    /// Read the description of each node's latest record, once, however many
    /// records came before it.
    pub(crate) fn settle(&mut self) {
        for (node, event) in std::mem::take(&mut self.unresolved) {
            if let Some((_, entry)) = self.latest.get_mut(&node) {
                let read = transcript::read(&event, None);
                // A sealed node's latest record is its shape: what it is, never
                // what it said.
                if let Some(sealed) = read.as_ref().and_then(transcript::Read::sealed) {
                    entry["sealed"] = sealed.to_value();
                    entry["description"] = json!("");
                } else {
                    entry["description"] =
                        json!(read.map(|read| read.description()).unwrap_or_default());
                }
            }
        }
    }

    /// One entry per node, oldest first.
    pub(crate) fn entries(&self) -> Vec<Value> {
        let mut activity: Vec<&(i128, Value)> = self
            .order
            .iter()
            .filter_map(|key| self.latest.get(key))
            .collect();
        activity.sort_by_key(|(at, _)| *at);
        activity
            .into_iter()
            .map(|(_, entry)| entry.clone())
            .collect()
    }
}

/// `live_activity`, over everything `view` read: the whole merged store.
#[must_use]
pub fn live_activity(view: &RunView, filter: &EventFilter) -> Vec<Value> {
    live_activity_over(&Run::of(view), filter)
}

/// A change token for one run, as one connection sees it.
///
/// How many events the run has recorded that this connection is watching for,
/// and when it last wrote. The round it was in used to lead this tuple, and there
/// is no round — which costs the token nothing, because a run that moved recorded
/// something and both remaining halves say so.
///
/// The filter is what makes this token the *connection's*: the stream
/// invalidates rather than restating state, so a run whose only new records this
/// reader excluded has not moved as far as they are concerned and is not
/// announced.
///
/// **Both halves have to come from the admitted events, not one of them.** The
/// run's own `last_write_at` moves on every record it writes, admitted or not, so
/// a token that kept it would change on the very events the filter exists to
/// suppress — and the filter would narrow the payloads while announcing every
/// movement anyway. A filtered connection is therefore keyed on how many records
/// it admitted and when the last of them was stamped.
#[must_use]
pub(crate) fn signature_over(view: &Run<'_>, filter: &EventFilter) -> Signature {
    if filter.admits_everything() {
        return (
            view.events.len(),
            view.whole.state.last_write_at.unwrap_or(0),
        );
    }
    let admitted: Vec<&Envelope> = view
        .events
        .iter()
        .filter(|event| filter.allows(event))
        .collect();
    let last = admitted
        .last()
        .and_then(|event| millis_of(&event.ts))
        .and_then(|at| u64::try_from(at).ok())
        .unwrap_or(0);
    (admitted.len(), last)
}

/// `signature`, over everything `view` read: the whole merged store.
#[must_use]
pub fn signature(view: &RunView, filter: &EventFilter) -> Signature {
    signature_over(&Run::of(view), filter)
}

/// What [`signature`] compares: how much the run has recorded, and when it last
/// did.
pub type Signature = (usize, u64);

/// A change token for one run's transcripts, so a watcher can tell an edited
/// turn from a new one.
///
/// Taken over the transcripts this reader is being *served*, for the same reason
/// [`signature`] counts only admitted events: a connection narrowed to decisions
/// is served no transcripts at all, so a turn arriving in one is not a change to
/// anything it is watching — and a digest over the whole store would wake it on
/// every tool call the filter exists to keep out of its way.
#[must_use]
pub(crate) fn conversation_signature_over(
    view: &Run<'_>,
    declared: &DeclaredMembers,
    filter: &EventFilter,
) -> String {
    let mut hasher = Sha256::new();
    for document in conversations_under(view, &Transcripts::of(view, declared), filter) {
        hasher.update(document.to_string().as_bytes());
    }
    hasher
        .finalize()
        .iter()
        .take(8)
        .fold(String::new(), |mut out, byte| {
            out.push_str(&format!("{byte:02x}"));
            out
        })
}

/// `conversation_signature`, over everything `view` read: the whole merged store.
#[must_use]
pub fn conversation_signature(
    view: &RunView,
    declared: &DeclaredMembers,
    filter: &EventFilter,
) -> String {
    conversation_signature_over(&Run::of(view), declared, filter)
}

/// The grouped listing `verbs::runs` answers, projected: one entry per group in
/// the SDK's own order, each carrying the rows [`run_row`] serves.
///
/// `rows` builds one row per run, because building a row is the store's — it
/// is where the run id is validated and the clock is read — and this module
/// projects what it is handed. A run whose directory this API cannot name is
/// dropped from its group and reported on `unreadable` by the store, on the
/// terms the run list reports one.
#[must_use]
pub fn projects(
    projects: &onepipeline::views::Projects,
    rows: &dyn Fn(&RunSummary) -> Option<Value>,
    agents: &dyn Fn(&onepipeline::views::ProjectGroup) -> Option<usize>,
) -> Value {
    Value::Array(
        projects
            .groups
            .iter()
            .map(|group| project_group(group, rows, agents))
            .collect(),
    )
}

/// One group of the grouped listing: `{project, name, last_write_at, runs,
/// agent_count}`.
///
/// `project` is `null` for the runs whose summary recorded none — the
/// `(no project)` group, an ordinary group — and `name` is the plan's name off
/// the newest run that recorded one, as the SDK reads it for the group's header.
/// `agent_count` is how many sessions `GET /api/v2/projects/{project}/agents`
/// answers for the group, absent only where a pointer file of its runs could
/// not be read.
#[must_use]
pub fn project_group(
    group: &onepipeline::views::ProjectGroup,
    rows: &dyn Fn(&RunSummary) -> Option<Value>,
    agents: &dyn Fn(&onepipeline::views::ProjectGroup) -> Option<usize>,
) -> Value {
    let mut payload = json!({
        "project": group.project,
        "name": group.name,
        "last_write_at": group.last_write_at,
        "runs": group.runs.iter().filter_map(rows).collect::<Vec<Value>>(),
    });
    if let Some(count) = agents(group) {
        payload["agent_count"] = json!(count);
    }
    payload
}

/// `verbs::agents` or `verbs::project_agents`, projected: one entry per
/// oneharness session as the SDK serves it, and the lines it counted and did
/// not read.
///
/// Each entry is the SDK's own record — the session's id, name, store, project
/// slug, file, working directory, start, labels and harness runs — with one
/// field beside it: `run_id`, the run whose pointer file the line is in, which
/// is the run `GET /api/v2/runs/{run}/artifacts/{history_id}` opens each harness
/// run's transcript through. A run's or a node's listing already knows it; a
/// project's is the union over its runs, so there it is read off the
/// `onepipeline.run_id` label the engine stamps on every launch, and left off an
/// entry that carries none — a session with no run to open it through.
///
/// # Errors
///
/// A record of the SDK's that does not serialize, which no session it reads
/// back can be.
pub fn agents(scope: &AgentsScope<'_>, agents: &Agents) -> Result<Value, serde_json::Error> {
    let mut payload = Map::new();
    match scope {
        AgentsScope::Run { run, node } => {
            payload.insert("run_id".into(), json!(run));
            if let Some(node) = node {
                payload.insert("node".into(), json!(node));
            }
        }
        AgentsScope::Project(project) => {
            payload.insert("project".into(), json!(project));
        }
    }
    let sessions = agents
        .sessions
        .iter()
        .map(|session| agent_entry(scope, session))
        .collect::<Result<Vec<Value>, _>>()?;
    payload.insert("sessions".into(), Value::Array(sessions));
    payload.insert("skipped".into(), json!(agents.skipped));
    Ok(Value::Object(payload))
}

/// Which listing the agents payload is: a run's (or one node's of it), which
/// names the run every entry is under, or a project's, which does not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentsScope<'a> {
    /// The run's pointer file, whole or at one node.
    Run {
        /// The run.
        run: &'a RunId,
        /// The node, where the listing is one node's.
        node: Option<&'a NodeId>,
    },
    /// The union over a project's runs.
    Project(&'a crate::contract::ProjectId),
}

fn agent_entry(
    scope: &AgentsScope<'_>,
    session: &AgentSession,
) -> Result<Value, serde_json::Error> {
    // llmlint: ignore[secrets_stay_server_side] the record is served whole on purpose: `history_dir`, `history_file` and `project` are the SDK's own `AgentSession` fields, which `docs/contract.md` names one by one and `onepipeline agents RUN` prints to the same operator on the same host — they locate the operator's own transcripts, not a credential, and the rule this crate keeps is that the agent reading the CLI sees at least what the human here sees. Nothing opens a file by them: a transcript is opened through the artifact route, which resolves the pointer's fields through the confined `session_record` and never a path a reader sent.
    let mut entry = serde_json::to_value(session)?;
    let run = match scope {
        AgentsScope::Run { run, .. } => Some(run.as_str().to_owned()),
        AgentsScope::Project(_) => session
            .labels
            .as_map()
            .get(RUN_ID_LABEL)
            .and_then(|stamped| RunId::try_from(stamped.as_str()).ok())
            .map(|run| run.as_str().to_owned()),
    };
    if let Some(run) = run {
        entry["run_id"] = json!(run);
    }
    Ok(entry)
}

/// The SDK's own text for one of its rendered verbs, beside the run it is about.
///
/// `status`, `results`, `goals` and `transcript` answer a folded view and a
/// renderer over it, and the renderer is the presentation the SDK computed: an
/// agent reading the CLI and a person reading the route read one text.
#[must_use]
pub fn rendered(run: &RunId, rendered: String) -> Value {
    json!({ "run_id": run, "rendered": rendered })
}

/// `verbs::status(Some(run))`, projected: the run's driver liveness, its unread
/// surfaces, every node's status as the run last settled it, its one-line
/// summary, and the text `onepipeline status RUN` prints.
///
/// It takes the engine's own [`onepipeline::verbs::RunStatus`], so this crate's
/// public surface follows the linked `onepipeline` release's types here too;
/// [`ApiError::from_engine`](crate::error::ApiError::from_engine) says why
/// moving that requirement across a pre-1.0 minor breaks this crate: a consumer
/// passing a `RunStatus` here must depend on the same `onepipeline` minor this
/// crate links. Each such move is recorded in `docs/engine-dependency-history.md`.
#[must_use]
pub fn status(run: &RunId, status: &onepipeline::verbs::RunStatus, rendered: String) -> Value {
    let (count, oldest_seconds) = status.view.unread_surfaces();
    json!({
        "run_id": run,
        "liveness": status.view.liveness().as_str(),
        "unread_surfaces": { "count": count, "oldest_seconds": oldest_seconds },
        // Each node's word as the engine writes and renders it. Not the status's
        // own serialization, which lowercases a variant's name and so spells
        // `complete-but-held` as `completeheld`: a word no other view serves.
        "node_status": status
            .view
            .state
            .statuses()
            .into_iter()
            .map(|(node, status)| (node, status.as_str()))
            .collect::<BTreeMap<_, _>>(),
        "summary": status.view.summary(),
        "rendered": rendered,
    })
}

/// A verb rendered over the whole root — `host`, `goals` given no run — with
/// the roots it refused beside the text, on the terms the run list reports one.
#[must_use]
pub fn rendered_root(rendered: String, skipped: &[onepipeline::views::Skipped]) -> Value {
    let mut payload = Map::new();
    payload.insert("rendered".into(), json!(rendered));
    if !skipped.is_empty() {
        payload.insert(
            "unreadable".into(),
            Value::Array(
                skipped
                    .iter()
                    .map(|root| {
                        json!({
                            "path": root.path.to_string_lossy(),
                            "reason": root.reason,
                        })
                    })
                    .collect(),
            ),
        );
    }
    Value::Object(payload)
}

/// What `verbs::stop` did, projected field for field from the SDK's own result.
#[must_use]
pub fn stopped(run: &RunId, stopped: &onepipeline::verbs::Stopped) -> Value {
    json!({
        "run_id": run,
        "stopped": stopped.clean,
        "owner": stopped.owner,
        "forced": stopped.forced,
        "teardown": stopped.teardown,
    })
}

/// The report `verbs::shutdown` answered, field for field.
///
/// Every value here is the engine's: which runs it acted on and whose they
/// are, each dispatch's answer and ending, each teardown in `stop`'s own words,
/// each branch's preservation, and the host's other unpublished branches. The
/// words for an ending and a preservation are the ones the engine journals the
/// same facts under on `dispatch-stopped` and `host-shutdown`, matched
/// exhaustively so an ending a later engine adds is a compile error here rather
/// than a word nobody spelled. `complete` is the engine's own exit status read
/// as a flag — nothing here re-decides it — and `rendered` is the report its
/// binary prints.
#[must_use]
pub fn shutdown(shutdown: &onepipeline::verbs::Shutdown) -> Value {
    use onepipeline::verbs::{DispatchEnding, Preserved, ShutdownScope};
    let scope = match &shutdown.scope {
        ShutdownScope::Run(_) => "run",
        ShutdownScope::Mine => "mine",
        ShutdownScope::Host => "host",
    };
    let ended = |ending: DispatchEnding| match ending {
        DispatchEnding::Graceful => "graceful",
        DispatchEnding::Killed => "killed",
        DispatchEnding::StillRunning => "still-running",
    };
    let result = |outcome: Preserved| match outcome {
        Preserved::Pushed => "pushed",
        Preserved::AlreadyOnOrigin => "already-on-origin",
        Preserved::NoRemote => "no-remote",
        Preserved::Refused => "refused",
    };
    json!({
        "scope": scope,
        "root": shutdown.root.display().to_string(),
        "grace_seconds": shutdown.grace.as_secs(),
        "forced": shutdown.forced,
        "complete": shutdown.exit_code() == onepipeline::error::EXIT_SUCCESS,
        "runs": shutdown.runs.iter().map(|run| json!({
            "run_id": run.run,
            "owner": run.owner,
            "forced_over_owner": run.forced_over_owner,
            "dispatches": run.dispatches.iter().map(|stopped| json!({
                "node": stopped.node,
                "pid": stopped.pid,
                "interrupt": stopped.interrupt,
                "detail": stopped.detail,
                "ended": ended(stopped.ended),
                "waited_ms": u64::try_from(stopped.waited.as_millis()).unwrap_or(u64::MAX),
            })).collect::<Vec<Value>>(),
            "teardown": run.teardown,
            "branches": run.branches.iter().map(|branch| json!({
                "identity": branch.identity,
                "branch": branch.branch,
                "result": result(branch.outcome),
                "remote": branch.remote,
                "commit": branch.commit,
                "detail": branch.detail,
            })).collect::<Vec<Value>>(),
        })).collect::<Vec<Value>>(),
        "not_pushed": shutdown.not_pushed.iter().map(|(identity, branch)| json!({
            "identity": identity,
            "branch": branch,
        })).collect::<Vec<Value>>(),
        "not_pushed_unread": shutdown.not_pushed_unread,
        "rendered": onepipeline::verbs::render_shutdown(shutdown),
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use onepipeline::event::{Envelope, ENVELOPE_VERSION};
    use serde_json::json;

    use super::{relayed_sessions, Deserialize};

    thread_local! {
        /// The records the session fallback examined on this thread.
        pub(super) static FALLBACK_EXAMINED: Cell<u64> = const { Cell::new(0) };
    }

    /// The relayed run `apps/dag-ui-e2e/read-latency/large-run-workload.json` states,
    /// which `load/corpus.mjs` generates the read-latency tier's `load-relayed-settled`
    /// run from: the members of it its run-level records are laid out by.
    #[derive(Deserialize)]
    struct Relayed {
        driver_streams: usize,
        run_level_records: usize,
        records_before_long_driver: usize,
        heartbeats_per_turn: usize,
        named_per_turn: usize,
        second_member_every: usize,
    }

    #[derive(Deserialize)]
    struct Workload {
        relayed: Relayed,
    }

    fn relayed_workload() -> Relayed {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("apps/dag-ui-e2e/read-latency/large-run-workload.json");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        serde_json::from_str::<Workload>(&text)
            .expect("the large-run workload states a relayed run")
            .relayed
    }

    /// That run's run-level records in journal order, laid out as `writeRelayedRun`
    /// lays them: its `run-started`, then each driver stream's share in turn, the
    /// last driver holding the rest.
    fn relayed_run_level(relayed: &Relayed) -> Vec<Envelope> {
        let early = relayed.driver_streams - 1;
        let before = relayed.records_before_long_driver;
        let quota = |at: usize| {
            if at < early {
                before / early + usize::from(at < before % early)
            } else {
                relayed.run_level_records - before
            }
        };
        let turn_records = relayed.heartbeats_per_turn + relayed.named_per_turn;
        let envelope = |seq: usize, stream: &str, source: &str, kind: &str, labels| {
            serde_json::from_value::<Envelope>(json!({
                "v": ENVELOPE_VERSION,
                "ts": "2026-09-09T04:00:00.000Z",
                "stream": stream,
                "seq": seq,
                "source": source,
                "kind": kind,
                "labels": labels,
            }))
            .expect("a generated record parses")
        };
        let mut records = vec![envelope(1, "run", "pipeline", "run-started", json!({}))];
        for at in 0..relayed.driver_streams {
            let stream = format!("run-driver-{at:02}");
            let mut places = [0_usize; 2];
            for index in 0..quota(at) {
                let which = usize::from(
                    index % relayed.second_member_every == relayed.second_member_every - 1,
                );
                let member = ["monitor", "llmlint"][which];
                let place = places[which];
                places[which] += 1;
                let (kind, labels) = if place % turn_records < relayed.heartbeats_per_turn {
                    ("member-heartbeat", json!({"member": member}))
                } else {
                    (
                        "turn-activity",
                        json!({"member": member, "session": format!("{stream}.{member}")}),
                    )
                };
                records.push(envelope(index + 1, &stream, "agentgraph", kind, labels));
            }
        }
        assert_eq!(records.len(), relayed.run_level_records + 1);
        records
    }

    #[test]
    fn overall_attributes_a_relayed_runs_session_less_records_in_one_pass() {
        let relayed = relayed_workload();
        let records = relayed_run_level(&relayed);
        let slice: Vec<(usize, &Envelope)> = records.iter().enumerate().collect();
        FALLBACK_EXAMINED.with(|examined| examined.set(0));
        let sessions = relayed_sessions(&slice);
        let examined = FALLBACK_EXAMINED.with(Cell::get);
        // Every heartbeat joins its driver's member's session, and nothing else
        // relays one: each record but the run's own lands in exactly one.
        assert_eq!(sessions.len(), 2 * relayed.driver_streams);
        assert_eq!(
            sessions
                .iter()
                .map(|(_, relayed)| relayed.len())
                .sum::<usize>(),
            relayed.run_level_records
        );
        let long = format!("run-driver-{:02}.monitor", relayed.driver_streams - 1);
        let long_driver = relayed.run_level_records - relayed.records_before_long_driver;
        let (_, relayed_by_long) = sessions
            .iter()
            .find(|(session, _)| *session == long)
            .expect("the long driver's session");
        assert_eq!(
            relayed_by_long.len(),
            long_driver - long_driver / relayed.second_member_every
        );
        // The fallback reads the slice at most once, however many of its records
        // name no session: a search per such record read over a hundred million.
        assert!(
            examined <= slice.len() as u64,
            "the session fallback examined {examined} records over a slice of {}",
            slice.len()
        );
    }
}
