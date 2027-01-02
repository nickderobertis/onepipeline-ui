//! The error contract every route shares.
//!
//! One enum carries both halves of a failed response — the HTTP status and the
//! stable `code` in the [`ErrorEnvelope`] — so a route cannot serve a status and
//! a code that disagree. The codes are the ones the existing `/api/v2` clients
//! already branch on; the copied frontend re-points without touching them.

use axum::http::StatusCode;
use thiserror::Error;

use crate::contract::{
    ArtifactId, ConversationId, ErrorBody, ErrorEnvelope, FileChangeId, HumanItemId, NodeId,
    ProjectId, RunId,
};

/// A failure of a read route.
///
/// Every message here is safe to serve: it names what was wrong with the
/// request, never a filesystem path or the contents of a record.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[non_exhaustive]
pub enum ApiError {
    /// The path names no route this server serves.
    ///
    /// A route rather than a record: a client parsing every response the same
    /// way must not meet a framework's own 404 body when it mistypes a path.
    #[error("no such route")]
    NoSuchRoute,
    /// A browser supervision route removed from this release.
    #[error("route {0} was removed from API 2 at schema 22; serving binary release {version}", version = env!("CARGO_PKG_VERSION"))]
    RemovedRoute(String),
    /// Shutdown is restricted to the host.
    #[error("shutdown scope must be host, got {0}")]
    RemovedShutdownScope(String),
    /// A query parameter is not one this route accepts.
    #[error("invalid request: {0}")]
    InvalidRequest(String),
    /// The run identifier in the path is not a usable one.
    #[error("invalid run id: {0}")]
    InvalidRunId(String),
    /// The node identifier in the timeline query is not a usable one.
    #[error("invalid node id: {0}")]
    InvalidNodeId(String),
    /// The conversation identifier in the path is not a usable one.
    #[error("invalid conversation id: {0}")]
    InvalidConversationId(String),
    /// The artifact identifier in the path is not a usable one.
    #[error("invalid artifact id: {0}")]
    InvalidArtifactId(String),
    /// The file-change identifier in the path is not a usable one.
    #[error("invalid file change id: {0}")]
    InvalidFileChangeId(String),
    /// A payload carried a `dispatch_id` that is not a usable identifier.
    #[error("invalid dispatch id: {0}")]
    InvalidDispatchId(String),
    /// The project identifier in the path is not a usable one.
    #[error("invalid project id: {0}")]
    InvalidProjectId(String),
    /// The human-item identifier in the path is not a usable one.
    #[error("invalid human-item id: {0}")]
    InvalidHumanItemId(String),
    /// Human items are not enabled on this host: the engine's own
    /// `unavailable` refusal, answered when the effective `human_items`
    /// configuration does not enable them. Never fixture items in its place.
    #[error("{0}")]
    HumanItemsUnavailable(String),
    /// A plan's outputs could not be listed: the engine's own refusal of a
    /// template root, registration or plan store it cannot read, in its words.
    #[error("{0}")]
    PlanOutputsUnavailable(String),
    /// A node's budgets could not be judged: onebudgetspec's own words for a
    /// setting, a cache or a history it cannot read.
    #[error("{0}")]
    // llmlint: ignore[code_lands_in_the_domain_that_owns_it] this sum is the served error envelope's one map from a refusal to its code and status, which every route answers through and a consumer matches on; `budgets_unavailable` is one of those codes, as the human items' and the plan outputs' are.
    BudgetsUnavailable(String),
    /// No human item this session may read carries that identifier.
    #[error("no human item {0}")]
    HumanItemNotFound(HumanItemId),
    /// The human item belongs to another session: its content is not served
    /// and no write to it is made. The owner is not named, because naming it
    /// would be serving the content this refusal withholds.
    #[error("{0}")]
    HumanItemNotOwner(String),
    /// The engine refused the transition, in its own words: an item already
    /// resolved, an action that does not match the item's kind, a duplicate
    /// dedup key, or a design review whose document changed since it was raised.
    #[error("{0}")]
    HumanItemConflict(String),
    /// A subscription request the contract cannot read: a malformed view, an
    /// id or a cursor that does not parse, or members it does not name. `400`,
    /// not `422`: there is no baseline to guess at from a malformed cursor.
    #[error("invalid subscription: {0}")]
    InvalidSubscription(String),
    /// A node scope naming a node the run's graph does not carry.
    #[error("no node {0} in this run")]
    NodeNotFound(NodeId),
    /// A page named a span the timeline does not hold.
    #[error("no such span: {0}")]
    SpanNotFound(crate::contract::SpanId),
    /// `?filter=` named a profile the run being read does not have.
    ///
    /// Separate from [`InvalidRequest`](Self::InvalidRequest) because it is not
    /// a malformed request: the name is a usable one and the spec is well
    /// formed, and whether it resolves depends on the run. A reader who asked
    /// one run for a profile its launch config defined and then asked another
    /// has to be able to tell that from a typo.
    #[error("no such filter profile: {0}")]
    UnknownFilterProfile(String),
    /// No run is recorded under that identifier.
    #[error("no recorded run {0}")]
    RunNotFound(RunId),
    /// No group of the listing carries that project id.
    #[error("no recorded project {0}")]
    ProjectNotFound(ProjectId),
    /// The engine refused the verb, in its own words: a malformed envelope, an
    /// op the author is not granted, a reference nothing is waiting on, a run
    /// something is still driving. Served verbatim, never restated.
    #[error("{0}")]
    Refused(String),
    /// The run belongs to another session, and the verb was not forced.
    ///
    /// The owner is named as the engine names it to a caller that is not it —
    /// the launcher and an opaque digest of the session — so a manager can tell
    /// whose run they are looking at without the raw session id being served.
    #[error("run {run} belongs to {owner}, not to this session")]
    NotOwner {
        /// The run.
        run: RunId,
        /// How the engine names its owner.
        owner: String,
    },
    /// Nothing is driving the run, and the verb needed something to be.
    #[error("nothing is driving run {0}")]
    NothingDriving(RunId),
    /// Another writer holds the run's single-writer lock.
    #[error("{0}")]
    Locked(String),
    /// A stop that reached the run and could not end all of it: journaled, and
    /// not a stop, in the engine's own account of what it could not reach.
    #[error("{0}")]
    NotStopped(String),
    /// The engine failed underneath the verb: a ledger it could not read or
    /// write, or a sibling that refused.
    #[error("engine failure: {0}")]
    Engine(String),
    /// The run has no conversation under that identifier.
    #[error("no recorded conversation {0}")]
    ConversationNotFound(ConversationId),
    /// The run has no artifact under that identifier.
    #[error("no recorded artifact {0}")]
    ArtifactNotFound(ArtifactId),
    /// The run has no file change under that identifier.
    #[error("no recorded file change {0}")]
    FileChangeNotFound(FileChangeId),
    /// The run names the change, and the history file holding it is gone or
    /// cannot be read.
    #[error("the history holding file change {0} is gone or cannot be read")]
    FileChangeUnavailable(FileChangeId),
    /// The change is a sealed node's, whose content only its unseal route serves.
    #[error("file change {id} is sealed in {domain}")]
    FileChangeSealed {
        /// The change.
        id: FileChangeId,
        /// The domain its node ran in.
        domain: String,
    },
    /// The run records no launching session, or that session has no recorded
    /// history in the server's oneharness history directory.
    #[error("run {0} records no launching session with recorded history")]
    LaunchingSessionNotRecorded(RunId),
    /// The run's recorded state could not be projected into a payload.
    #[error("projection failed: {0}")]
    ProjectionFailed(String),
    /// Run storage could not be read.
    #[error("read failed: {0}")]
    Read(String),
}

impl ApiError {
    /// The engine's refusal of a verb about `run`, as this contract serves it.
    ///
    /// The one mapping from the SDK's error to the wire, so no route can serve
    /// a status and a code that disagree about what the engine said. The words
    /// are the engine's own on every arm: a refusal restated is a second thing
    /// to keep true, and the text is what a manager acts on.
    ///
    /// [`ApiError::from_engine`] takes the engine's own [`onepipeline::Error`],
    /// so this crate's public surface follows the linked `onepipeline` release:
    /// a consumer calling it has to hand it a value of the very type this crate
    /// links and recompile when that type's release changes. That is why
    /// `Cargo.toml` pins the engine with an exact `onepipeline = "=…"`
    /// requirement — it is what holds the two surfaces together — and why
    /// moving that requirement across a `0.x` minor release is a breaking
    /// change of this crate however its own signatures read, to be announced
    /// as one.
    #[must_use]
    pub fn from_engine(run: &RunId, error: onepipeline::Error) -> Self {
        match error {
            onepipeline::Error::NoSuchRun { .. } => Self::RunNotFound(run.clone()),
            onepipeline::Error::NotOwned { owner, .. } => Self::NotOwner {
                run: run.clone(),
                owner,
            },
            onepipeline::Error::NothingDriving { .. } => Self::NothingDriving(run.clone()),
            unscoped => Self::from_engine_unscoped(unscoped),
        }
    }

    /// The engine's refusal of a verb that names no one run, as this contract
    /// serves it.
    ///
    /// The arms of [`from_engine`](Self::from_engine) that do not need a run,
    /// so a verb over a whole project classifies what the engine said the same
    /// way the run beside it does rather than carrying a second reading of the
    /// same enum. A pointer file that is there and cannot be read is `Invalid`,
    /// which the contract calls the engine's refusal on every route that reads
    /// one — a `500` there would tell a client this server broke over a file
    /// the engine simply declined to read.
    ///
    /// The three run-scoped rulings reach the last arm, which is right for a
    /// caller that named no run: a listing over the root meeting one is a
    /// failure underneath the verb, not a ruling on the request.
    ///
    /// It takes the engine's own [`onepipeline::Error`] just as
    /// [`from_engine`](Self::from_engine) does, so this crate's public surface
    /// follows the linked engine's here too: moving the exact `onepipeline`
    /// requirement in `Cargo.toml` across an incompatible version leaves this
    /// signature spelled as before while the type it takes changes identity,
    /// which makes that move a breaking change of this crate.
    #[must_use]
    pub fn from_engine_unscoped(error: onepipeline::Error) -> Self {
        match error {
            // `Rejected` is a refusal the reconciler names by kind — a `decline`
            // naming a comment no read found, say — and prints and exits as
            // `Refused` does, so it is the same ruling on the request.
            refused @ (onepipeline::Error::Refused(_)
            | onepipeline::Error::Rejected(_)
            | onepipeline::Error::Invalid(_)) => Self::Refused(refused.to_string()),
            locked @ onepipeline::Error::Locked { .. } => Self::Locked(locked.to_string()),
            // `Queued`, `Sibling`, `Ledger`, and whatever a later engine adds
            // to its non-exhaustive enum: a failure underneath the verb rather
            // than a ruling on the request, served as the engine's own words.
            failed => Self::Engine(failed.to_string()),
        }
    }

    /// The stable code a client branches on.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::NoSuchRoute => "no_such_route",
            Self::RemovedRoute(_) => "removed_route",
            Self::RemovedShutdownScope(_) => "removed_shutdown_scope",
            Self::InvalidRequest(_) => "invalid_request",
            Self::InvalidRunId(_) => "invalid_run_id",
            Self::InvalidNodeId(_) => "invalid_node_id",
            Self::InvalidConversationId(_) => "invalid_conversation_id",
            Self::InvalidArtifactId(_) => "invalid_artifact_id",
            Self::InvalidFileChangeId(_) => "invalid_file_change_id",
            Self::InvalidDispatchId(_) => "invalid_dispatch_id",
            Self::InvalidProjectId(_) => "invalid_project_id",
            Self::InvalidHumanItemId(_) => "invalid_human_item_id",
            Self::HumanItemsUnavailable(_) => "human_items_unavailable",
            Self::PlanOutputsUnavailable(_) => "plan_outputs_unavailable",
            // llmlint: ignore[code_lands_in_the_domain_that_owns_it] the variant's own directive above says why this sum holds it, and every variant's code is given here.
            Self::BudgetsUnavailable(_) => "budgets_unavailable",
            Self::HumanItemNotFound(_) => "human_item_not_found",
            Self::HumanItemNotOwner(_) => "human_item_not_owner",
            Self::HumanItemConflict(_) => "human_item_conflict",
            Self::InvalidSubscription(_) => "invalid_subscription",
            Self::NodeNotFound(_) => "node_not_found",
            Self::SpanNotFound(_) => "span_not_found",
            Self::ProjectNotFound(_) => "project_not_found",
            Self::Refused(_) => "refused",
            Self::NotOwner { .. } => "not_owner",
            Self::NothingDriving(_) => "nothing_driving",
            Self::Locked(_) => "locked",
            Self::NotStopped(_) => "not_stopped",
            Self::Engine(_) => "engine_error",
            Self::UnknownFilterProfile(_) => "unknown_filter_profile",
            Self::RunNotFound(_) => "run_not_found",
            Self::ConversationNotFound(_) => "conversation_not_found",
            Self::ArtifactNotFound(_) => "artifact_not_found",
            Self::FileChangeNotFound(_) => "file_change_not_found",
            Self::FileChangeUnavailable(_) => "file_change_unavailable",
            Self::FileChangeSealed { .. } => "file_change_sealed",
            Self::LaunchingSessionNotRecorded(_) => "launching_session_not_recorded",
            Self::ProjectionFailed(_) => "projection_error",
            Self::Read(_) => "read_error",
        }
    }

    /// The HTTP status this failure is served with.
    ///
    /// The status type rather than a number: every arm here is a status that
    /// exists, and a route rebuilding one from an integer would have to decide
    /// what to do when it did not — a branch nothing can reach and nothing can
    /// test.
    #[must_use]
    pub fn status(&self) -> StatusCode {
        match self {
            Self::RemovedShutdownScope(_) | Self::InvalidSubscription(_) => StatusCode::BAD_REQUEST,
            Self::InvalidRequest(_)
            | Self::InvalidRunId(_)
            | Self::InvalidNodeId(_)
            | Self::InvalidConversationId(_)
            | Self::InvalidArtifactId(_)
            | Self::InvalidFileChangeId(_)
            | Self::InvalidDispatchId(_)
            | Self::InvalidProjectId(_)
            | Self::InvalidHumanItemId(_)
            | Self::Refused(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::RemovedRoute(_)
            | Self::NoSuchRoute
            | Self::RunNotFound(_)
            | Self::ProjectNotFound(_)
            | Self::NodeNotFound(_)
            | Self::SpanNotFound(_)
            | Self::ConversationNotFound(_)
            | Self::ArtifactNotFound(_)
            | Self::FileChangeNotFound(_)
            | Self::FileChangeUnavailable(_)
            | Self::LaunchingSessionNotRecorded(_)
            | Self::UnknownFilterProfile(_)
            | Self::HumanItemNotFound(_) => StatusCode::NOT_FOUND,
            Self::HumanItemNotOwner(_) | Self::FileChangeSealed { .. } => StatusCode::FORBIDDEN,
            Self::HumanItemsUnavailable(_)
            | Self::PlanOutputsUnavailable(_)
            // llmlint: ignore[code_lands_in_the_domain_that_owns_it] the variant's own directive above says why this sum holds it, and every variant's status is given here.
            | Self::BudgetsUnavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
            Self::ProjectionFailed(_)
            | Self::NotOwner { .. }
            | Self::NothingDriving(_)
            | Self::Locked(_)
            | Self::NotStopped(_)
            | Self::HumanItemConflict(_) => StatusCode::CONFLICT,
            Self::Read(_) | Self::Engine(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    /// The body this failure is served as.
    #[must_use]
    pub fn envelope(&self) -> ErrorEnvelope {
        ErrorEnvelope {
            error: ErrorBody {
                code: self.code().to_owned(),
                message: self.to_string(),
            },
        }
    }
}
