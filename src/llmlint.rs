//! What llmlint decided in the sessions a run's judges had, and the pages over
//! everything it recorded on this host.
//!
//! Every document is llmlint's or llmlint-test's own, asked of [`LlmlintApi`]. What
//! this module adds is which llmlint run one of our sessions belongs to
//! (`docs/contract.md`, "llmlint results"): by the oneharness session recorded for
//! the judge call, among this machine's own runs, and by nothing else.

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use axum::Router;
use llmlint_ui::{LlmlintApi, TestProgram, TestRunRef};
use serde::Serialize;
use serde_json::{json, Value};

use crate::contract::{Envelope, PathSegment};
use crate::error::ApiError;
use crate::store::RunStore;

/// The source llmlint names this machine's own history by.
const LOCAL: &str = "local";

/// llmlint-test's setting that asks no discovery plugin, for a question whose answer
/// may only be this machine's.
const NO_DISCOVERY: &str = "history.discovery=[]";

/// Why nothing names a session, as the person who opened it reads it.
const NOT_RECORDED: &str = "Neither llmlint nor llmlint-test has a record of this session: \
     an older llmlint or llmlint-test judged it, or its history was off.";

/// `GET /api/v2/runs/{run}/llmlint`.
#[derive(Debug, Serialize)]
struct SessionResult<'a> {
    session: &'a str,
    #[serde(flatten)]
    found: Found,
}

/// Whether a session's llmlint run is known, in the contract's words, and what is said
/// of it then.
#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "kebab-case")]
enum Found {
    Recorded {
        /// Which of the run's conversations the session is.
        conversation: u32,
        run: Value,
        #[serde(skip_serializing_if = "Option::is_none")]
        test: Option<TestRunRef>,
    },
    NotRecorded {
        reason: &'static str,
    },
    Unavailable {
        reason: String,
    },
}

/// llmlint's history on this host, or why its settings could not be read.
#[derive(Clone)]
pub(crate) struct Llmlint {
    /// Everything the host's settings cover, its discovery plugins included.
    pages: Result<LlmlintApi, String>,
    /// This machine's own runs alone: a session another machine recorded could carry
    /// the name of one of ours.
    local: Result<LlmlintApi, String>,
}

impl Llmlint {
    /// Over the history llmlint and llmlint-test themselves would use, found from this
    /// process's environment and each tool's user-level config.
    pub(crate) fn of_this_host() -> Self {
        let pages = LlmlintApi::builder().build();
        let local = LlmlintApi::builder()
            .discovery(Vec::new())
            .tests(TestProgram::Found {
                set: vec![NO_DISCOVERY.to_owned()],
            })
            .build();
        if let Err(error) = &pages {
            eprintln!("onepipeline-api: llmlint's history is unavailable: {error}");
        }
        Self {
            pages: pages.map_err(|error| error.to_string()),
            local: local.map_err(|error| error.to_string()),
        }
    }

    /// llmlint-ui's own routes, to mount as they are. They remove nothing.
    // llmlint: ignore[authorization_enforced_server_side] As every read here: `docs/contract.md` has no caller principal, and the server binds to loopback by default. These routes only read: the one write the mounted router has, a removal, is refused because the API is built without it.
    pub(crate) fn router(&self) -> Router {
        match &self.pages {
            Ok(api) => api.router(),
            Err(reason) => Router::new()
                .fallback(settings_unread)
                .with_state(reason.clone()),
        }
    }

    /// The llmlint run `session` was a judge of.
    pub(crate) async fn of_session(&self, session: &PathSegment) -> Envelope<Value> {
        let session = session.as_str();
        let answer = match &self.local {
            Ok(api) => api
                .session(session)
                .await
                .map_err(|error| error.to_string()),
            Err(reason) => Err(reason.clone()),
        };
        let found = match answer {
            Ok(Some(answer)) => {
                let run = json!(answer.run);
                if run["discovered_by"] == LOCAL {
                    Found::Recorded {
                        conversation: answer.conversation,
                        run,
                        test: answer.test,
                    }
                } else {
                    Found::NotRecorded {
                        reason: NOT_RECORDED,
                    }
                }
            }
            Ok(None) => Found::NotRecorded {
                reason: NOT_RECORDED,
            },
            Err(reason) => Found::Unavailable { reason },
        };
        RunStore::envelope(json!(SessionResult { session, found }))
    }
}

/// Every mounted route's answer while llmlint's settings cannot be read, in the shape
/// its own errors take.
async fn settings_unread(State(reason): State<String>) -> Response {
    (
        axum::http::StatusCode::INTERNAL_SERVER_ERROR,
        axum::Json(json!({ "error": { "code": "failed", "message": reason } })),
    )
        .into_response()
}

/// The one parameter of a session's question: `session`, given once.
pub(crate) fn session_query(raw: Option<&str>) -> Result<PathSegment, ApiError> {
    let invalid = |why: String| Err(ApiError::InvalidRequest(why));
    let mut session = None;
    for (key, value) in url::form_urlencoded::parse(raw.unwrap_or_default().as_bytes()) {
        if key != "session" {
            return invalid(format!("unknown parameter {key}"));
        }
        if session.is_some() {
            return invalid("session is given twice".to_owned());
        }
        session = Some(PathSegment::try_from(&*value).map_err(|_| {
            ApiError::InvalidRequest("session is not the name of a oneharness session".to_owned())
        })?);
    }
    session.ok_or_else(|| {
        ApiError::InvalidRequest("session names the oneharness session asked about".to_owned())
    })
}
