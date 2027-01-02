//! The axum server: `docs/contract.md`'s routes, and nothing else — unless it
//! was started with `--ui`, in which case every path those routes do not own is
//! the browser view's ([`crate::ui`]).
//!
//! Every handler is the same three steps — validate the path, the query and
//! the body at the trust boundary, ask the [`RunApi`] for the payload, render
//! the envelope or the error contract — so a route cannot serve a status and a
//! code that disagree, and a raw `String` from a URL never reaches storage.
//!
//! Reads block: a run list walks the whole root and a detail folds a journal.
//! None of that runs on the async runtime. Each handler defers its read to a
//! blocking worker, and the two streams — the event stream and a watch — drive
//! their whole (blocking) frame iterators on one, forwarding through a channel
//! — so one slow scan occupies a worker rather than the runtime every other
//! connection shares. A write is a read on the same terms: the engine's verbs
//! block on the run's own files and locks.

use std::collections::HashMap;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Uri};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

use crate::api::RunApi;
use crate::budgets::{Budgets, NodeBudgetsQuery};
use crate::contract::{
    routes, ArtifactId, CommitSha, ConversationId, Envelope, EventId, EventsPageLimit, EventsQuery,
    FileChangeId, HumanItemAnswerRequest, HumanItemAnswersRequest, HumanItemCompleteRequest,
    HumanItemDismissRequest, HumanItemId, HumanItemNoteRequest, HumanItemReopenRequest, NodeId,
    NodeStreamLine, PageCursor, PageLimit, PageOwner, ProjectId, RunId, RunQuery, RunSelection,
    RunsPage, RunsQuery, ShutdownRequest, SpanId, StopRequest, SubscribeRequest, SubscriptionId,
    TimelineEventsQuery, TimelineQuery, TimelineScope, TranscriptQuery,
};
use crate::error::ApiError;
use crate::filter::FilterSpec;
use crate::human_items::{Act, HumanItemList};
use crate::live::Hub;
use crate::llmlint::{session_query, Llmlint};
use crate::store::{RunStore, HEARTBEAT_INTERVAL};
use crate::ui::View;

/// The environment variable naming a file the server appends one JSON line to
/// per request: its method and URI, its status and how long its response took
/// to begin, and — for a read deferred to a blocking worker — how long it waited
/// for one and how long the read itself took. Passive, as [`crate::live::TRACE_ENV`]
/// is: nothing reads it back, and unset it costs nothing. It is what tells a read
/// that waited behind others from one that was slow itself.
pub const REQUEST_TRACE_ENV: &str = "ONEPIPELINE_UI_REQUEST_TRACE";

tokio::task_local! {
    /// The request a handler is answering, for [`answer`]'s line of the trace.
    static TRACED_REQUEST: String;
}

/// Where [`REQUEST_TRACE_ENV`] names a file, that file; read once.
fn request_trace() -> Option<&'static std::path::Path> {
    static PATH: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    PATH.get_or_init(|| std::env::var_os(REQUEST_TRACE_ENV).map(std::path::PathBuf::from))
        .as_deref()
}

/// Append `line` to the request trace whole, one line at a time whatever other
/// threads are tracing.
fn trace_request(line: &Value) {
    static TRACING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let Some(path) = request_trace() else { return };
    let rendered = format!("{line}\n");
    let _tracing = TRACING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        use std::io::Write;
        let _ = file.write_all(rendered.as_bytes());
    }
}

/// Milliseconds from `from` to `to`.
fn ms(from: std::time::Instant, to: std::time::Instant) -> f64 {
    to.duration_since(from).as_secs_f64() * 1000.0
}

/// The request trace's middleware: names the request for [`answer`], and says
/// when its response began. A no-op where no trace is named.
async fn trace_requests(request: axum::extract::Request, next: axum::middleware::Next) -> Response {
    if request_trace().is_none() {
        return next.run(request).await;
    }
    let named = format!("{} {}", request.method(), request.uri());
    let started = std::time::Instant::now();
    let response = TRACED_REQUEST.scope(named.clone(), next.run(request)).await;
    trace_request(&serde_json::json!({
        "request": named,
        "status": response.status().as_u16(),
        "response_ms": ms(started, std::time::Instant::now()),
    }));
    response
}

/// Run `work` on a blocking worker, tracing how long it waited for one and how
/// long it took where [`REQUEST_TRACE_ENV`] names a file.
async fn blocking<F, T>(work: F) -> Result<T, tokio::task::JoinError>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    if request_trace().is_none() {
        return tokio::task::spawn_blocking(work).await;
    }
    let asked = std::time::Instant::now();
    let done = tokio::task::spawn_blocking(move || {
        let began = std::time::Instant::now();
        let answered = work();
        (answered, began, std::time::Instant::now())
    })
    .await?;
    let (answered, began, ended) = done;
    trace_request(&serde_json::json!({
        "request": TRACED_REQUEST.try_with(Clone::clone).unwrap_or_default(),
        "queued_ms": ms(asked, began),
        "work_ms": ms(began, ended),
    }));
    Ok(answered)
}

/// How many frames the stream may buffer ahead of the client.
///
/// Small on purpose: the blocking reader parks on a full channel, so a client
/// that stopped reading stops the reads being made for it instead of queueing
/// an unbounded backlog of them in this process.
const FRAME_BUFFER: usize = 8;

/// What every handler shares: the store, whether this process has been asked
/// to stop, and the browser view — if it was asked to serve one.
#[derive(Clone)]
struct Serving {
    store: Arc<RunStore>,
    /// Set once, when the process is asked to stop. An open event stream watches
    /// it, so a shutdown is not held open by a browser that is still subscribed.
    stopping: Arc<AtomicBool>,
    /// What answers every path the API does not own: the view under `--ui`,
    /// and the error contract's 404 without it.
    view: Option<Arc<View>>,
    /// Every subscription this process holds.
    hub: Hub,
    /// What each node's change did to its repository's budgets.
    budgets: Budgets,
    /// What llmlint decided in the sessions its judges had.
    llmlint: Llmlint,
}

/// The router serving one runs root, ending its streams when `stopping` is set,
/// and serving `view` at every path the contract's routes do not own.
// llmlint: ignore-block[authorization_enforced_server_side] there is no authorization to
// enforce here and no place to enforce it from. This is `docs/contract.md`'s whole surface
// over a directory of runs, with no accounts and no principal but the **one** session the
// whole server acts as — `--session`, resolved once at startup, which the engine's own
// ownership rule judges every stop by — and the CLI's `--bind` defaults to
// loopback, so an operator who exposes it wider puts whatever their host uses in front of
// it, exactly as they would in front of a shell holding `onepipeline`. Adding an
// authentication layer would be a change to the contract this crate is the Rust rendering
// of, which that document's owner decides and this repository is forbidden from editing to
// suit the code. The trust boundary this surface *does* have is validated at every handler
// above: each `{...}` a route interpolates is an identifier newtype, every query and every
// body is parsed before a run is opened, and no raw `String` reaches storage.
fn router_stopping_on(store: RunStore, stopping: Arc<AtomicBool>, view: Option<View>) -> Router {
    let store = Arc::new(store);
    let budgets = Budgets::over(Arc::clone(&store), Arc::clone(&stopping));
    let llmlint = Llmlint::of_this_host();
    Router::new()
        .route(routes::HEALTHZ, get(healthz))
        .route(routes::RUNS, get(runs))
        .route(routes::RUN, get(run))
        .route(routes::RUN_TIMELINE, get(timeline))
        .route(routes::RUN_TIMELINE_EVENTS, get(timeline_events))
        .route(routes::RUN_TIMELINE_NODE_STREAM, get(node_stream))
        .route(routes::RUN_CONVERSATION, get(conversation))
        .route(routes::RUN_ARTIFACT, get(artifact))
        .route(routes::RUN_FILE_CHANGE, get(file_change))
        .route(routes::EVENTS, get(events))
        .route(routes::PROJECTS, get(projects))
        .route(routes::PROJECT, get(project))
        .route(routes::PROJECT_OUTPUTS, get(project_outputs))
        .route(routes::RUN_STOP, post(stop))
        .route(routes::SHUTDOWN, post(shutdown))
        .route(routes::UNWATCHED, get(unwatched))
        .route(routes::HOST, get(host))
        .route(routes::RUN_STATUS, get(status))
        .route(routes::RUN_RESULTS, get(results))
        .route(routes::GOALS, get(goals))
        .route(routes::RUN_GOALS, get(run_goals))
        .route(routes::RUN_TRANSCRIPT, get(transcript))
        .route(routes::RUN_TELEMETRY, get(telemetry))
        .route(routes::RUN_AGENTS, get(agents))
        .route(routes::RUN_NODE_AGENTS, get(node_agents))
        .route(routes::RUN_NODE_UNSEALED, post(unsealed))
        .route(routes::PROJECT_AGENTS, get(project_agents))
        .route(routes::RUN_BUDGETS, get(run_budgets))
        .route(routes::RUN_NODE_BUDGETS, get(node_budgets))
        .route(routes::COMMIT_NODES, get(commit_nodes))
        .nest_service(routes::BUDGETS, budgets.router())
        .route(routes::RUN_LLMLINT, get(run_llmlint))
        .nest_service(routes::LLMLINT, llmlint.router())
        .route(routes::SUBSCRIPTIONS, post(subscribe))
        .route(routes::SUBSCRIPTION, delete(unsubscribe))
        .route(routes::HUMAN_ITEMS, get(human_items).post(raise_human_item))
        .route(routes::HUMAN_ITEM, get(human_item))
        .route(routes::HUMAN_ITEM_ANSWERS, post(answer_human_items))
        .route(routes::HUMAN_ITEM_ANSWER, post(answer_human_item))
        .route(routes::HUMAN_ITEM_COMPLETE, post(complete_human_item))
        .route(routes::HUMAN_ITEM_DISMISS, post(dismiss_human_item))
        .route(routes::HUMAN_ITEM_REOPEN, post(reopen_human_item))
        .route(routes::HUMAN_ITEM_NOTE, post(note_human_item))
        .fallback(fallback)
        .with_state(Serving {
            hub: Hub::new(RunStore::clone(&store), Arc::clone(&stopping)),
            store,
            stopping,
            budgets,
            llmlint,
            view: view.map(Arc::new),
        })
        .layer(axum::middleware::from_fn(crate::encoding::negotiate))
        .layer(axum::middleware::from_fn(trace_requests))
}
// llmlint: ignore-end[authorization_enforced_server_side]

/// Take `address`, so a caller can report the port before the accept loop
/// starts — and learn which port it was given when it asked for `:0`.
///
/// # Errors
///
/// Returns the address the bind failed on and why. Separate from [`serve`]
/// because it is the one failure a caller can act on, and acting on it means
/// saying which address was refused.
pub async fn bind(address: SocketAddr) -> Result<TcpListener, String> {
    TcpListener::bind(address)
        .await
        .map_err(|err| format!("cannot bind {address}: {err}"))
}

/// Serve `store` on an already-bound listener until the process is asked to
/// stop, then finish the requests already in flight and return.
///
/// A read surface is something a supervisor restarts, so being asked to stop is
/// the *normal* end of this process, not a failure: `SIGTERM` and `Ctrl-C` both
/// end it cleanly and it exits `0`. Killing it instead would cut a response
/// mid-body and, in a coverage build, throw away what the run measured.
///
/// # Errors
///
/// Returns why the accept loop ended when it ended for any other reason.
pub async fn serve(store: RunStore, listener: TcpListener, stop: StopSignal) -> Result<(), String> {
    serve_with_view(store, listener, stop, None).await
}

/// [`serve`], with the browser view served beside the API when `view` is one.
///
/// The view answers every path the contract's routes do not own — and only
/// those: the routes are matched first, and the fallback below hands the API's
/// prefixes to the error contract rather than to the view, so a request under
/// `/api` or for `/healthz` is never answered by a bundle, and a request for
/// the bundle is never answered by the API.
///
/// # Errors
///
/// As [`serve`].
pub async fn serve_with_view(
    store: RunStore,
    listener: TcpListener,
    stop: StopSignal,
    view: Option<View>,
) -> Result<(), String> {
    let stopping = Arc::new(AtomicBool::new(false));
    let router = router_stopping_on(store, Arc::clone(&stopping), view);
    let shutdown = async move {
        stop.asked().await;
        stopping.store(true, Ordering::Relaxed);
        // A question of llmlint-test or a discovery plugin may run for minutes, and an
        // open request waits for it: end them, on a thread of their own because that
        // waits for each to go.
        std::thread::spawn(llmlint_ui::end_programs);
    };
    let ended = axum::serve(listener, router)
        .with_graceful_shutdown(shutdown)
        .await
        .map_err(|err| format!("the server stopped: {err}"));
    // With no request open this is reached before that thread is done, and one running
    // behind an answer would be left running once this process is gone.
    llmlint_ui::end_programs();
    ended
}

/// The handlers this process stops on, installed the moment this is built.
///
/// Built *before* the server announces its address, and deliberately not inside
/// the shutdown future: a signal handler is installed when the stream is
/// created, so registering it at first poll leaves a window in which a
/// supervisor that connected on the announced address and immediately said stop
/// is answered by the default disposition — which kills the process rather than
/// letting it finish, and in a coverage build throws away what the run measured.
///
/// A supervisor sends `SIGTERM`; a terminal sends `SIGINT`. Both mean the same
/// thing here, and a server that honoured only one of them would be killed by
/// whichever it ignored. A host that will give the process neither leaves this
/// empty, and the server stays startable rather than refusing to run.
#[derive(Debug)]
pub struct StopSignal {
    #[cfg(unix)]
    signals: Vec<tokio::signal::unix::Signal>,
}

impl StopSignal {
    /// Install them. Call from inside the runtime the server will run on.
    #[must_use]
    pub fn install() -> Self {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{signal, SignalKind};
            Self {
                signals: [SignalKind::terminate(), SignalKind::interrupt()]
                    .into_iter()
                    .filter_map(|kind| signal(kind).ok())
                    .collect(),
            }
        }
        #[cfg(not(unix))]
        {
            Self {}
        }
    }

    /// Resolves the first time this process is asked to stop.
    async fn asked(self) {
        #[cfg(unix)]
        {
            let mut waits: Vec<_> = self.signals.into_iter().collect();
            if waits.is_empty() {
                std::future::pending::<()>().await;
                return;
            }
            let mut pending: futures_core::future::BoxFuture<'_, ()> =
                Box::pin(std::future::pending());
            for signal in &mut waits {
                let next: futures_core::future::BoxFuture<'_, ()> = Box::pin(async {
                    signal.recv().await;
                });
                let previous = pending;
                pending = Box::pin(async move {
                    tokio::select! {
                        () = previous => {}
                        () = next => {}
                    }
                });
            }
            pending.await;
        }
        #[cfg(not(unix))]
        {
            let _ = tokio::signal::ctrl_c().await;
        }
    }
}

/// The shared state every handler holds.
type Store = State<Serving>;

/// Render a failed read as the error contract, whatever produced it.
impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = self.status();
        (status, Json(self.envelope())).into_response()
    }
}

/// A path no route serves: the browser view's, when one is being served and
/// the path is not the API's, and the contract's 404 otherwise.
///
/// The body of that 404 is still the error contract: a client parsing every
/// response the same way must not meet a framework's own — and under `--ui`
/// a client under `/api` must not meet a page.
async fn fallback(State(serving): Store, uri: Uri) -> Response {
    let parts: Vec<_> = uri.path().split('/').collect();
    if matches!(
        parts.as_slice(),
        ["", "api", "v2", "runs", _, "watch" | "adopt" | "shutdown"]
    ) {
        return ApiError::RemovedRoute(uri.path().to_owned()).into_response();
    }
    match &serving.view {
        Some(view) if !crate::ui::is_api_path(uri.path()) => {
            prepare_named_run(&serving.hub, &uri);
            view.answer(uri.path()).await
        }
        _ => ApiError::NoSuchRoute.into_response(),
    }
}

/// Start opening the run a page's address names — `?run=`, with the node of
/// `?node=` — so that its reading is under way while the browser loads the page
/// and before the page's subscription asks for it ([`Hub::prepare`]). An address
/// naming no run, or a run that is not a valid identifier, starts nothing, and a
/// node that is not one is left out, the run opened as for a page naming no node;
/// the page is served the same either way, and whatever the subscription is then
/// refused is its own refusal. Only a document is asked for with an address: the
/// bundle's hashed files are not.
fn prepare_named_run(hub: &Hub, uri: &Uri) {
    if uri.path().starts_with("/assets/") {
        return;
    }
    let Ok(Query(address)) = Query::<HashMap<String, String>>::try_from_uri(uri) else {
        return;
    };
    let Some(Ok(run)) = address.get("run").cloned().map(RunId::try_from) else {
        return;
    };
    let node = address
        .get("node")
        .cloned()
        .and_then(|node| NodeId::try_from(node).ok());
    hub.prepare(run, node);
}

async fn healthz(State(serving): Store) -> Json<crate::contract::Health> {
    Json(serving.store.health())
}

/// Run one blocking call — a read, or a verb that writes to the run — on a
/// worker, and render whatever it produced.
async fn answer<F>(work: F) -> Response
where
    F: FnOnce() -> Result<Envelope<Value>, ApiError> + Send + 'static,
{
    match blocking(work).await {
        Ok(Ok(envelope)) => Json(envelope).into_response(),
        Ok(Err(error)) => error.into_response(),
        // The worker panicked. The panic itself can name a path or a record, so
        // it reaches the process's own stderr and the client gets the contract's
        // opaque read failure.
        Err(_) => ApiError::Read("unexpected read failure".to_owned()).into_response(),
    }
}

/// [`answer`] for the routes that serve the engine's own record unenveloped:
/// the human-item routes, whose bodies are the engine's exported schemas.
async fn answer_record<F, T>(work: F) -> Response
where
    F: FnOnce() -> Result<T, ApiError> + Send + 'static,
    T: serde::Serialize + Send + 'static,
{
    match blocking(work).await {
        Ok(Ok(record)) => Json(record).into_response(),
        Ok(Err(error)) => error.into_response(),
        Err(_) => ApiError::Read("unexpected read failure".to_owned()).into_response(),
    }
}

async fn runs(State(serving): Store, Query(raw): Query<HashMap<String, String>>) -> Response {
    let query = match runs_query(&raw) {
        Ok(query) => query,
        Err(error) => return error.into_response(),
    };
    answer(move || serving.store.runs(&query)).await
}

async fn run(
    State(serving): Store,
    Path(run): Path<String>,
    Query(raw): Query<HashMap<String, String>>,
) -> Response {
    let run = match RunId::try_from(run.as_str()) {
        Ok(run) => run,
        Err(error) => return error.into_response(),
    };
    let include_conversations = match flag(&raw, "include_conversations", true) {
        Ok(value) => value,
        Err(error) => return error.into_response(),
    };
    let filter = match filter_spec(&raw) {
        Ok(filter) => filter,
        Err(error) => return error.into_response(),
    };
    let query = RunQuery {
        include_conversations,
        filter,
    };
    answer(move || serving.store.run(&run, &query)).await
}

async fn timeline(
    State(serving): Store,
    Path(run): Path<String>,
    Query(raw): Query<HashMap<String, String>>,
) -> Response {
    let run = match RunId::try_from(run.as_str()) {
        Ok(run) => run,
        Err(error) => return error.into_response(),
    };
    let query = match timeline_query(&raw) {
        Ok(query) => query,
        Err(error) => return error.into_response(),
    };
    answer(move || serving.store.timeline(&run, &query)).await
}

async fn conversation(State(serving): Store, Path((run, id)): Path<(String, String)>) -> Response {
    let run = match RunId::try_from(run.as_str()) {
        Ok(run) => run,
        Err(error) => return error.into_response(),
    };
    let id = match ConversationId::try_from(id.as_str()) {
        Ok(id) => id,
        Err(error) => return error.into_response(),
    };
    answer(move || serving.store.conversation(&run, &id)).await
}

async fn artifact(State(serving): Store, Path((run, id)): Path<(String, String)>) -> Response {
    let run = match RunId::try_from(run.as_str()) {
        Ok(run) => run,
        Err(error) => return error.into_response(),
    };
    let id = match ArtifactId::try_from(id.as_str()) {
        Ok(id) => id,
        Err(error) => return error.into_response(),
    };
    answer(move || serving.hub.artifact(&run, &id)).await
}

/// `GET /api/v2/runs/{run}/file-changes/{id}` — one change whole, its diff included.
// llmlint: ignore[authorization_enforced_server_side] this is the read surface the artifact route beside it is: `docs/contract.md` has no caller principal, the history read is the one this run's own records name, held to its store before it is opened, and a sealed node's change is refused here.
async fn file_change(State(serving): Store, Path((run, id)): Path<(String, String)>) -> Response {
    let run = match run_id(&run) {
        Ok(run) => run,
        Err(error) => return error.into_response(),
    };
    let id = match FileChangeId::try_from(id.as_str()) {
        Ok(id) => id,
        Err(error) => return error.into_response(),
    };
    answer(move || serving.hub.file_change(&run, &id)).await
}

async fn events(
    State(serving): Store,
    headers: HeaderMap,
    Query(raw): Query<HashMap<String, String>>,
) -> Response {
    if raw.contains_key("subscription") {
        return subscription_events(&serving, &raw, &headers);
    }
    let query = match events_query(&raw, &headers) {
        Ok(query) => query,
        Err(error) => return error.into_response(),
    };
    let frames = match serving.store.events(&query) {
        Ok(frames) => frames,
        Err(error) => return error.into_response(),
    };
    let (tx, rx) = mpsc::channel::<Result<Event, Infallible>>(FRAME_BUFFER);
    // The frame iterator blocks and would otherwise never end, so it runs on a
    // blocking worker and is given the two reasons to stop: the client went
    // away, or this process was asked to. Both are checked once a poll, which is
    // what keeps a disconnected subscriber from being read for indefinitely, and
    // a shutdown from waiting on a subscriber that is still connected.
    let closed = tx.clone();
    let stopping = Arc::clone(&serving.stopping);
    let frames = frames.stopping_when(Arc::new(move || {
        closed.is_closed() || stopping.load(Ordering::Relaxed)
    }));
    tokio::task::spawn_blocking(move || {
        for frame in frames {
            let event = Event::default()
                .id(frame.id.to_string())
                .event(frame.event.as_str())
                .data(frame.data.to_string());
            if tx.blocking_send(Ok(event)).is_err() {
                return;
            }
        }
    });
    Sse::new(ReceiverStream::new(rx))
        .keep_alive(KeepAlive::new().interval(HEARTBEAT_INTERVAL))
        .into_response()
}

/// `GET /api/v2/events?subscription=ID&after=EVENT-ID`: one subscription's
/// frames after the cursor, then each as it is emitted.
///
/// A non-empty `Last-Event-ID` — what a browser's `EventSource` sends on its own
/// reconnect — takes precedence over `after`. A malformed id or cursor is `400`,
/// never guessed at; a subscription this process no longer holds is `410` with
/// `{code: "subscription-unavailable", reason}`, which a client answers by
/// recreating the same view.
fn subscription_events(
    serving: &Serving,
    raw: &HashMap<String, String>,
    headers: &HeaderMap,
) -> Response {
    let read = || -> Result<(SubscriptionId, Option<EventId>), ApiError> {
        if let Some(extra) = raw
            .keys()
            .find(|key| !["subscription", "after"].contains(&key.as_str()))
        {
            return Err(ApiError::InvalidSubscription(format!(
                "a subscription's stream takes no {extra}: its view says what it shows"
            )));
        }
        let subscription = SubscriptionId::try_from(
            raw.get("subscription")
                .map(String::as_str)
                .unwrap_or_default(),
        )?;
        let header = headers
            .get("last-event-id")
            .map(|value| {
                value.to_str().map_err(|_| {
                    ApiError::InvalidSubscription("Last-Event-ID is not text".to_owned())
                })
            })
            .transpose()?
            .filter(|value| !value.is_empty());
        let after = header
            .or_else(|| raw.get("after").map(String::as_str))
            .map(EventId::try_from)
            .transpose()?;
        Ok((subscription, after))
    };
    let (subscription, after) = match read() {
        Ok(read) => read,
        Err(error) => return error.into_response(),
    };
    match serving.hub.connect(subscription, after) {
        Err(unavailable) => (
            axum::http::StatusCode::GONE,
            Json(serde_json::json!({
                "code": "subscription-unavailable",
                "reason": unavailable.as_str(),
            })),
        )
            .into_response(),
        Ok(stream) => {
            use tokio_stream::StreamExt;
            let frames = tokio_stream::iter(stream.replay)
                .chain(ReceiverStream::new(stream.frames))
                .map(Ok::<_, Infallible>);
            Sse::new(frames)
                .keep_alive(KeepAlive::new().interval(HEARTBEAT_INTERVAL))
                .into_response()
        }
    }
}

/// `POST /api/v2/subscriptions`: the subscription and its initial state, `201`.
// llmlint: ignore[authorization_enforced_server_side] a subscription is a read: it serves exactly what the read routes beside it serve — the run list's rows, a run's detail and timeline — to the same caller those routes serve, under `docs/contract.md`'s one surface with no principal but the server's one `--session` and `--bind` on loopback by default, and it creates read state only, never ownership of a run. What this handler owes is the boundary it keeps: the body, the view, the filter and every id are parsed and refused before anything is opened.
async fn subscribe(State(serving): Store, raw: String) -> Response {
    let request = match SubscribeRequest::parse(&raw) {
        Ok(request) => request,
        Err(error) => return error.into_response(),
    };
    let hub = serving.hub.clone();
    // Serialized on the blocking thread that built it, rather than on the runtime.
    match blocking(move || hub.subscribe_serialized(&request)).await {
        Ok(Ok(subscribed)) => (
            axum::http::StatusCode::CREATED,
            [(
                axum::http::header::CONTENT_TYPE,
                axum::http::HeaderValue::from_static("application/json"),
            )],
            subscribed,
        )
            .into_response(),
        Ok(Err(error)) => error.into_response(),
        Err(_) => ApiError::Read("unexpected read failure".to_owned()).into_response(),
    }
}

/// `DELETE /api/v2/subscriptions/{subscription}`: `204`, whether or not it was
/// still held.
async fn unsubscribe(State(serving): Store, Path(subscription): Path<String>) -> Response {
    match SubscriptionId::try_from(subscription.as_str()) {
        Ok(subscription) => {
            serving.hub.retire(subscription);
            axum::http::StatusCode::NO_CONTENT.into_response()
        }
        Err(error) => error.into_response(),
    }
}

/// A boolean query parameter, or the contract's refusal of what was sent.
fn flag(raw: &HashMap<String, String>, name: &str, default: bool) -> Result<bool, ApiError> {
    match raw.get(name).map(String::as_str) {
        None => Ok(default),
        Some("true") => Ok(true),
        Some("false") => Ok(false),
        Some(other) => Err(ApiError::InvalidRequest(format!(
            "{name} must be true or false, got {other:?}"
        ))),
    }
}

fn runs_query(raw: &HashMap<String, String>) -> Result<RunsQuery, ApiError> {
    let limit = match raw.get("limit") {
        None => PageLimit::default(),
        Some(value) => PageLimit::clamping(value.parse::<usize>().map_err(|_| {
            ApiError::InvalidRequest(format!("limit must be a whole number, got {value:?}"))
        })?),
    };
    let cursor = match raw.get("cursor") {
        None => None,
        Some(value) => Some(RunId::try_from(value.as_str())?),
    };
    // Parsed here, at the boundary, so a name that is not a usable run id and a
    // selection larger than a page are both refused before a run is opened —
    // and so no raw `String` reaches storage, on the same terms every other
    // `{...}` this server interpolates crosses.
    let Some(select) = raw.get("select") else {
        return Ok(RunsQuery::Page(RunsPage {
            include_settled: flag(raw, "include_settled", false)?,
            limit,
            cursor,
        }));
    };
    // A selection answers exactly the runs it names, so a paging parameter sent
    // beside one is a request whose two halves disagree about what was asked.
    // Refused rather than resolved: serving the selection and dropping the rest
    // would leave a caller who asked for the second page of three named runs
    // reading the first three as though that were the answer.
    let paging: Vec<&str> = ["include_settled", "limit", "cursor"]
        .into_iter()
        .filter(|name| raw.contains_key(*name))
        .collect();
    if !paging.is_empty() {
        return Err(ApiError::InvalidRequest(format!(
            "select answers the runs it names, so it takes no {}",
            paging.join(", ")
        )));
    }
    Ok(RunsQuery::Selected(RunSelection::parse(select)?))
}

async fn timeline_events(
    State(serving): Store,
    Path(run): Path<String>,
    Query(raw): Query<HashMap<String, String>>,
) -> Response {
    let run = match RunId::try_from(run.as_str()) {
        Ok(run) => run,
        Err(error) => return error.into_response(),
    };
    let query = match timeline_events_query(&raw) {
        Ok(query) => query,
        Err(error) => return error.into_response(),
    };
    answer(move || serving.hub.timeline_events(&run, &query)).await
}

/// `GET .../timeline/node-stream?scope=node&node=N`: every row of the node's own
/// timeline as [`NodeStreamLine`]s, one JSON object per line. The node is read and
/// built before anything is written, so a run or node the store cannot answer is
/// refused with the usual error body; once the start line is out, a line that
/// cannot be written is answered as an `error` line, which ends the body.
async fn node_stream(
    State(serving): Store,
    Path(run): Path<String>,
    Query(raw): Query<HashMap<String, String>>,
) -> Response {
    let run = match RunId::try_from(run.as_str()) {
        Ok(run) => run,
        Err(error) => return error.into_response(),
    };
    let node = match node_stream_node(&raw) {
        Ok(node) => node,
        Err(error) => return error.into_response(),
    };
    let built = match blocking(move || serving.hub.node_stream(&run, &node)).await {
        Ok(Ok(built)) => built,
        Ok(Err(error)) => return error.into_response(),
        Err(_) => return ApiError::Read("unexpected read failure".to_owned()).into_response(),
    };
    let (tx, rx) = mpsc::channel::<Result<String, Infallible>>(2);
    tokio::task::spawn_blocking(move || {
        let start = NodeStreamLine::Start {
            total: built.rows.len(),
            split: built.split,
        };
        let lines = std::iter::once(start)
            .chain(
                built
                    .rows
                    .chunks(crate::contract::NODE_STREAM_ROWS_PER_LINE)
                    .map(|rows| NodeStreamLine::Rows {
                        rows: rows.to_vec(),
                    }),
            )
            .chain(std::iter::once(NodeStreamLine::End));
        for line in lines {
            // Each line is serialized as the one before it is read, so the reader
            // draws a batch while the next is written.
            let written = node_stream_line(&line);
            let failed = written.is_err();
            let text = written.unwrap_or_else(|message| {
                node_stream_line(&NodeStreamLine::Error { message })
                    .unwrap_or_else(|_| "{\"kind\":\"error\",\"message\":\"\"}\n".to_owned())
            });
            if tx.blocking_send(Ok(text)).is_err() || failed {
                return;
            }
        }
    });
    (
        [(axum::http::header::CONTENT_TYPE, "application/x-ndjson")],
        axum::body::Body::from_stream(ReceiverStream::new(rx)),
    )
        .into_response()
}

/// One node-stream line and its newline, or why it could not be written.
fn node_stream_line(line: &NodeStreamLine) -> Result<String, String> {
    serde_json::to_string(line)
        .map(|text| format!("{text}\n"))
        .map_err(|error| format!("a line of the node's rows could not be written: {error}"))
}

/// The node `?scope=node&node=N` names: the stream reads one node's own timeline
/// and nothing else, so any other scope is refused before the run is opened.
fn node_stream_node(raw: &HashMap<String, String>) -> Result<NodeId, ApiError> {
    match (raw.get("scope").map(String::as_str), raw.get("node")) {
        (Some("node"), Some(node)) => NodeId::try_from(node.as_str()),
        (Some("node"), None) => Err(ApiError::InvalidNodeId(
            "scope=node needs the node it scopes to".to_owned(),
        )),
        (scope, _) => Err(ApiError::InvalidRequest(format!(
            "the node stream reads scope=node only, got {:?}",
            scope.unwrap_or_default()
        ))),
    }
}

/// The query of a page of timeline rows, refused before any run is opened.
fn timeline_events_query(raw: &HashMap<String, String>) -> Result<TimelineEventsQuery, ApiError> {
    let node = raw
        .get("node")
        .map(|node| NodeId::try_from(node.as_str()))
        .transpose()?;
    let owner = match (raw.get("scope").map(String::as_str), node) {
        (Some("run"), None) => PageOwner::Run,
        (Some("run"), Some(node)) => PageOwner::RunNode(node),
        (Some("node"), Some(node)) => PageOwner::Node(node),
        (Some("node"), None) => {
            return Err(ApiError::InvalidNodeId(
                "scope=node needs the node it scopes to".to_owned(),
            ))
        }
        (scope, _) => {
            return Err(ApiError::InvalidRequest(format!(
                "scope must be run or node, got {:?}",
                scope.unwrap_or_default()
            )))
        }
    };
    let moment = |name: &str| -> Result<Option<i128>, ApiError> {
        raw.get(name)
            .map(|stamp| {
                crate::payload::millis_of(stamp)
                    .ok_or_else(|| ApiError::InvalidRequest(format!("{name} must be RFC 3339")))
            })
            .transpose()
    };
    let limit = match raw.get("limit") {
        None => EventsPageLimit::default(),
        Some(limit) => EventsPageLimit::try_from(limit.parse::<usize>().map_err(|_| {
            ApiError::InvalidRequest(format!("limit must be a number, got {limit:?}"))
        })?)?,
    };
    Ok(TimelineEventsQuery {
        owner,
        span: raw
            .get("span")
            .map(|span| SpanId::try_from(span.as_str()))
            .transpose()?,
        cursor: raw
            .get("cursor")
            .map(|cursor| PageCursor::try_from(cursor.as_str()))
            .transpose()?,
        from: moment("from")?,
        to: moment("to")?,
        filter: filter_spec(raw)?,
        limit,
    })
}

/// `?scope=run`, or `?scope=node&node=ID`. The pair is parsed into the variant
/// it names, so `scope=node` with no node — and `scope=run` with one — are both
/// refused here rather than served as something the caller did not ask for.
fn timeline_query(raw: &HashMap<String, String>) -> Result<TimelineQuery, ApiError> {
    let scope = match (raw.get("scope").map(String::as_str), raw.get("node")) {
        (Some("run"), None) => TimelineScope::Run,
        (Some("node"), Some(node)) => TimelineScope::Node {
            node: NodeId::try_from(node.as_str())?,
        },
        (Some("node"), None) => {
            return Err(ApiError::InvalidNodeId(
                "scope=node needs the node it scopes to".to_owned(),
            ))
        }
        (Some("run"), Some(_)) => {
            return Err(ApiError::InvalidNodeId(
                "scope=run covers the whole run and takes no node".to_owned(),
            ))
        }
        (scope, _) => {
            return Err(ApiError::InvalidRequest(format!(
                "scope must be run or node, got {:?}",
                scope.unwrap_or_default()
            )))
        }
    };
    Ok(TimelineQuery {
        scope,
        filter: filter_spec(raw)?,
    })
}

/// `?filter=`, as either the profile it names or the spec it carries.
///
/// Parsed here, at the boundary, rather than carried to the store as the string
/// it arrived as: a malformed spec is a bad request whichever run it was sent
/// about, and refusing it before a run is opened is what keeps a crafted one from
/// reaching a read at all. Whether a *name* resolves is the run's answer, not
/// this one's, so a name is only checked for being a usable name here.
fn filter_spec(raw: &HashMap<String, String>) -> Result<Option<FilterSpec>, ApiError> {
    raw.get("filter")
        .map(|value| FilterSpec::parse(value))
        .transpose()
}

/// The stream's query, and the resume point a reconnecting browser sends.
///
/// A `Last-Event-ID` this process could not have issued — unparseable, or
/// negative — is ignored rather than refused: a crafted header must not be able
/// to stop a client reconnecting, and the connection opens with a fresh snapshot
/// either way.
fn events_query(
    raw: &HashMap<String, String>,
    headers: &HeaderMap,
) -> Result<EventsQuery, ApiError> {
    let run_id = match raw.get("run_id") {
        None => None,
        Some(value) => Some(RunId::try_from(value.as_str())?),
    };
    let after = match raw.get("after") {
        Some(value) => value.parse::<u64>().ok(),
        None => headers
            .get("last-event-id")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok()),
    };
    Ok(EventsQuery {
        run_id,
        after,
        filter: filter_spec(raw)?,
    })
}

async fn projects(State(serving): Store) -> Response {
    answer(move || serving.store.projects()).await
}

async fn project(State(serving): Store, Path(project): Path<String>) -> Response {
    // The router has already percent-decoded the segment, so this is the id as
    // the engine records it, checked before anything is compared against it.
    let project = match ProjectId::try_from(project.as_str()) {
        Ok(project) => project,
        Err(error) => return error.into_response(),
    };
    answer(move || serving.store.project(&project)).await
}

/// The run a verb route is about, validated.
fn run_id(run: &str) -> Result<RunId, ApiError> {
    RunId::try_from(run)
}

/// A JSON body, or the contract's refusal of what was sent.
///
/// Parsed by hand rather than through axum's `Json` extractor so a body the
/// route does not accept is the error contract — a client parsing every
/// response the same way must not meet a framework's own rejection.
fn body<T: serde::de::DeserializeOwned>(what: &str, body: &str) -> Result<T, ApiError> {
    serde_json::from_str(body)
        .map_err(|error| ApiError::InvalidRequest(format!("the body is not {what}: {error}")))
}

// llmlint: ignore[authorization_enforced_server_side] there is no principal to authenticate against: `docs/contract.md` fixes this surface with **one** acting session for the whole server, resolved once at startup from `--session`, and every write this handler makes is judged by the engine's own ownership rule under that session — exactly as a shell holding `onepipeline` is — with `--bind` on loopback by default and whatever the host puts in front of a wider bind. An authentication layer is a change to the contract this crate is the Rust rendering of, which its owner decides; what this handler owes is the trust boundary it keeps, validating the path and the body before the engine is asked.
async fn stop(State(serving): Store, Path(run): Path<String>, raw: String) -> Response {
    let run = match run_id(&run) {
        Ok(run) => run,
        Err(error) => return error.into_response(),
    };
    // An empty body is a stop that forces nothing, which is what the CLI's bare
    // `stop RUN` is.
    let request: StopRequest = if raw.trim().is_empty() {
        StopRequest::default()
    } else {
        match body("{force?}", &raw) {
            Ok(request) => request,
            Err(error) => return error.into_response(),
        }
    };
    answer(move || serving.store.stop(&run, &request)).await
}

// llmlint: ignore[authorization_enforced_server_side] there is no principal to authenticate against: `docs/contract.md` fixes this surface with **one** acting session for the whole server, resolved once at startup from `--session`, and every write this handler makes is judged by the engine's own ownership rule under that session — exactly as a shell holding `onepipeline` is — with `--bind` on loopback by default and whatever the host puts in front of a wider bind. An authentication layer is a change to the contract this crate is the Rust rendering of, which its owner decides; what this handler owes is the trust boundary it keeps, validating the path and the body before the engine is asked.
async fn shutdown(State(serving): Store, raw: String) -> Response {
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(&raw) {
        if let Some(scope) = value.get("scope") {
            if scope != "host" {
                return ApiError::RemovedShutdownScope(scope.to_string()).into_response();
            }
        }
    }
    let request: ShutdownRequest = match body("{scope, grace?, force?}", &raw) {
        Ok(request) => request,
        Err(error) => return error.into_response(),
    };
    answer(move || serving.store.shutdown(&request)).await
}

async fn unwatched(State(serving): Store) -> Response {
    answer(move || serving.store.unwatched()).await
}

async fn host(State(serving): Store) -> Response {
    answer(move || serving.store.host()).await
}

async fn status(State(serving): Store, Path(run): Path<String>) -> Response {
    let run = match run_id(&run) {
        Ok(run) => run,
        Err(error) => return error.into_response(),
    };
    answer(move || serving.store.status(&run)).await
}

async fn results(State(serving): Store, Path(run): Path<String>) -> Response {
    let run = match run_id(&run) {
        Ok(run) => run,
        Err(error) => return error.into_response(),
    };
    answer(move || serving.store.results(&run)).await
}

async fn goals(State(serving): Store) -> Response {
    answer(move || serving.store.goals()).await
}

async fn run_goals(State(serving): Store, Path(run): Path<String>) -> Response {
    let run = match run_id(&run) {
        Ok(run) => run,
        Err(error) => return error.into_response(),
    };
    answer(move || serving.store.run_goals(&run)).await
}

async fn transcript(
    State(serving): Store,
    Path(run): Path<String>,
    Query(raw): Query<HashMap<String, String>>,
) -> Response {
    let run = match run_id(&run) {
        Ok(run) => run,
        Err(error) => return error.into_response(),
    };
    let node = match raw.get("node") {
        None => None,
        Some(node) => match NodeId::try_from(node.as_str()) {
            Ok(node) => Some(node),
            Err(error) => return error.into_response(),
        },
    };
    let query = TranscriptQuery { node };
    answer(move || serving.store.transcript(&run, &query)).await
}

async fn telemetry(State(serving): Store, Path(run): Path<String>) -> Response {
    let run = match run_id(&run) {
        Ok(run) => run,
        Err(error) => return error.into_response(),
    };
    answer(move || serving.store.telemetry(&run)).await
}

async fn agents(State(serving): Store, Path(run): Path<String>) -> Response {
    let run = match run_id(&run) {
        Ok(run) => run,
        Err(error) => return error.into_response(),
    };
    answer(move || serving.store.agents(&run)).await
}

async fn node_agents(State(serving): Store, Path((run, node)): Path<(String, String)>) -> Response {
    let run = match run_id(&run) {
        Ok(run) => run,
        Err(error) => return error.into_response(),
    };
    let node = match NodeId::try_from(node.as_str()) {
        Ok(node) => node,
        Err(error) => return error.into_response(),
    };
    answer(move || serving.store.node_agents(&run, &node)).await
}

/// `POST /api/v2/runs/{run}/nodes/{node}/unsealed` — a sealed node's whole
/// conversation, opened with the domain key the body carries.
///
/// The key arrives in the body and nowhere else, is held only for the engine's
/// read, and is never written, logged, traced or cached: the request trace names
/// the method and path alone, and a body this refuses is refused without being
/// quoted. Every other route answers a sealed node with its shape.
// llmlint: ignore[authorization_enforced_server_side] the key in the body is the authorization: the engine opens the domain's store with it and refuses a request whose key the store does not authenticate, so a caller without the domain key reads nothing — there is no principal beyond that to check, for the reason the stop route gives.
async fn unsealed(
    State(serving): Store,
    Path((run, node)): Path<(String, String)>,
    raw: String,
) -> Response {
    let run = match run_id(&run) {
        Ok(run) => run,
        Err(error) => return error.into_response(),
    };
    let node = match NodeId::try_from(node.as_str()) {
        Ok(node) => node,
        Err(error) => return error.into_response(),
    };
    // Read by hand rather than through `body`, whose refusal quotes what serde
    // could not read: a body that is not `{key}` is refused naming the shape only.
    let key = match serde_json::from_str::<serde_json::Value>(&raw)
        .ok()
        .as_ref()
        .and_then(|body| body.get("key"))
        .and_then(serde_json::Value::as_str)
    {
        Some(text) => match crate::contract::DomainKeyText::try_from(text) {
            Ok(key) => key,
            Err(error) => return error.into_response(),
        },
        None => {
            return ApiError::InvalidRequest("the body is not {key}".to_owned()).into_response()
        }
    };
    drop(raw);
    answer(move || serving.store.unseal(&run, &node, &key)).await
}

async fn project_agents(State(serving): Store, Path(project): Path<String>) -> Response {
    // Decoded by the router and parsed here, exactly as the project route does.
    let project = match ProjectId::try_from(project.as_str()) {
        Ok(project) => project,
        Err(error) => return error.into_response(),
    };
    answer(move || serving.store.project_agents(&project)).await
}

/// `GET /api/v2/projects/{project}/outputs`: the engine's listing, served as
/// the SDK serializes it. Its one read of the plan store is this request's.
// llmlint: ignore[authorization_enforced_server_side] This is the same host-wide read surface as the project route: `docs/contract.md` has no caller principal, and the server binds to loopback by default. The host controls access to a wider bind; this handler validates the project id before asking the SDK to read its configured plan store.
async fn project_outputs(Path(project): Path<String>) -> Response {
    // Decoded by the router and parsed here, exactly as the project route does.
    let project = match ProjectId::try_from(project.as_str()) {
        Ok(project) => project,
        Err(error) => return error.into_response(),
    };
    answer_record(move || crate::plan_outputs::list(&project)).await
}

/// `GET /api/v2/runs/{run}/budgets`: what each node's change did, and the
/// largest of what the run did.
// llmlint: ignore[authorization_enforced_server_side] This is the same host-wide read surface as the run's other routes: `docs/contract.md` has no caller principal, and the server binds to loopback by default. The run is a validated id before any journal is opened.
async fn run_budgets(State(serving): Store, Path(run): Path<String>) -> Response {
    let run = match RunId::try_from(run.as_str()) {
        Ok(run) => run,
        Err(error) => return error.into_response(),
    };
    answer(move || serving.budgets.of_run(&run)).await
}

/// `GET /api/v2/runs/{run}/nodes/{node}/budgets`: one page of one node's.
// llmlint: ignore[authorization_enforced_server_side] As `run_budgets`: a host-wide read with no caller principal, its path and its whole query validated before any journal is opened.
async fn node_budgets(
    State(serving): Store,
    Path((run, node)): Path<(String, String)>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let asked = RunId::try_from(run.as_str()).and_then(|run| {
        let node = NodeId::try_from(node.as_str())?;
        Ok((run, node, NodeBudgetsQuery::parse(raw.as_deref())?))
    });
    let (run, node, query) = match asked {
        Ok(asked) => asked,
        Err(error) => return error.into_response(),
    };
    answer(move || serving.budgets.of_node(&run, &node, &query)).await
}

/// `GET /api/v2/commit-nodes`: which run's node landed each commit asked about.
// llmlint: ignore[authorization_enforced_server_side] As `run_budgets`: a host-wide read with no caller principal, every commit a validated hash.
async fn commit_nodes(
    State(serving): Store,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let mut shas = Vec::new();
    for (key, value) in url::form_urlencoded::parse(raw.unwrap_or_default().as_bytes()) {
        if key != "sha" {
            return ApiError::InvalidRequest(format!("unknown parameter {key}")).into_response();
        }
        match CommitSha::try_from(&*value) {
            Ok(sha) => shas.push(sha),
            Err(error) => return error.into_response(),
        }
    }
    if !(1..=CommitSha::MOST).contains(&shas.len()) {
        return ApiError::InvalidRequest(format!("ask about 1 to {} commits", CommitSha::MOST))
            .into_response();
    }
    answer(move || serving.budgets.commit_nodes(&shas)).await
}

/// `GET /api/v2/runs/{run}/llmlint`: the llmlint run one session was a judge of.
// llmlint: ignore[authorization_enforced_server_side] As `run_budgets`: a host-wide read with no caller principal, its path and its whole query validated before any history is opened.
async fn run_llmlint(
    State(serving): Store,
    Path(run): Path<String>,
    axum::extract::RawQuery(raw): axum::extract::RawQuery,
) -> Response {
    let asked =
        RunId::try_from(run.as_str()).and_then(|run| Ok((run, session_query(raw.as_deref())?)));
    let (run, session) = match asked {
        Ok(asked) => asked,
        Err(error) => return error.into_response(),
    };
    let store = Arc::clone(&serving.store);
    match blocking(move || store.present(&run).map(drop)).await {
        Ok(Ok(())) => Json(serving.llmlint.of_session(&session).await).into_response(),
        Ok(Err(error)) => error.into_response(),
        Err(_) => ApiError::Read("unexpected read failure".to_owned()).into_response(),
    }
}

/// The item a human-item route is about, validated.
fn human_item_id(id: &str) -> Result<HumanItemId, ApiError> {
    HumanItemId::try_from(id)
}

/// `GET /api/human-items`: the engine's own `HumanItemFilter`, decoded from the
/// query by its own declaration, so a selector this route accepted and the
/// CLI's `list` did not — or the reverse — cannot exist.
async fn human_items(State(serving): Store, uri: Uri) -> Response {
    let filter = match Query::<onepipeline::human_items::HumanItemFilter>::try_from_uri(&uri) {
        Ok(Query(filter)) => filter,
        Err(rejection) => {
            return ApiError::InvalidRequest(rejection.body_text()).into_response();
        }
    };
    answer_record(move || {
        let (items, _) = serving.store.human_items();
        items.list(&filter).map(|items| HumanItemList { items })
    })
    .await
}

async fn human_item(State(serving): Store, Path(id): Path<String>) -> Response {
    let id = match human_item_id(&id) {
        Ok(id) => id,
        Err(error) => return error.into_response(),
    };
    answer_record(move || {
        let (items, _) = serving.store.human_items();
        items.detail(&id)
    })
    .await
}

// llmlint: ignore[authorization_enforced_server_side] there is no principal to authenticate against: `docs/contract.md` fixes this surface with **one** acting session for the whole server, resolved once at startup from `--session`. What this handler enforces server-side is that session's authority, the ownership rule `stop` keeps: `HumanItems::raise` refuses an item whose owner is any other session, and the body is decoded by the engine's own `HumanItemInput` before anything is written.
async fn raise_human_item(State(serving): Store, raw: String) -> Response {
    let input: onepipeline::human_items::HumanItemInput =
        match body("the engine's HumanItemInput", &raw) {
            Ok(input) => input,
            Err(error) => return error.into_response(),
        };
    answer_record(move || {
        let (items, session) = serving.store.human_items();
        items.raise(session, input)
    })
    .await
}

/// One write to any owner’s item `id`, attributed by the server.
async fn act_on_human_item(serving: Serving, id: &str, act: Result<Act, ApiError>) -> Response {
    let (id, act) = match human_item_id(id).and_then(|id| act.map(|act| (id, act))) {
        Ok(pair) => pair,
        Err(error) => return error.into_response(),
    };
    answer_record(move || {
        let (items, session) = serving.store.human_items();
        items.act(session, &id, act)
    })
    .await
}

// llmlint: ignore[authorization_enforced_server_side] `docs/contract.md` deliberately permits host-wide resolutions, including approvals, without authentication or an acting session. `HumanItems::act` applies the engine’s validation and approval authority and supplies session:<id> or browser attribution; the body cannot supply actor or on_behalf_of.
async fn answer_human_item(State(serving): Store, Path(id): Path<String>, raw: String) -> Response {
    let act = body::<HumanItemAnswerRequest>("{choice?, text?}", &raw).map(|request| Act::Answer {
        choice: request.choice,
        text: request.text,
    });
    act_on_human_item(serving, &id, act).await
}

// llmlint: ignore[authorization_enforced_server_side] `docs/contract.md` deliberately permits host-wide resolutions without authentication or an acting session. `HumanItems::answer_batch` validates the batch at this boundary, applies the engine's own rules per entry and supplies browser:session:<id> or browser attribution; the body cannot supply actor or on_behalf_of.
async fn answer_human_items(State(serving): Store, raw: String) -> Response {
    let request = match body::<HumanItemAnswersRequest>("{answers: [{id, choice?, text?}]}", &raw) {
        Ok(request) => request,
        Err(error) => return error.into_response(),
    };
    answer_record(move || {
        let (items, session) = serving.store.human_items();
        items.answer_batch(session, request.answers)
    })
    .await
}

// llmlint: ignore[authorization_enforced_server_side] `docs/contract.md` deliberately permits host-wide resolutions, including approvals, without authentication or an acting session. `HumanItems::act` applies the engine’s validation and approval authority and supplies session:<id> or browser attribution; the body cannot supply actor or on_behalf_of.
async fn complete_human_item(
    State(serving): Store,
    Path(id): Path<String>,
    raw: String,
) -> Response {
    // An empty body is the `{}` this route takes, as a bare `stop` is.
    let act = if raw.trim().is_empty() {
        Ok(Act::Complete)
    } else {
        body::<HumanItemCompleteRequest>("{}", &raw).map(|_| Act::Complete)
    };
    act_on_human_item(serving, &id, act).await
}

// llmlint: ignore[authorization_enforced_server_side] `docs/contract.md` deliberately permits host-wide resolutions, including approvals, without authentication or an acting session. `HumanItems::act` applies the engine’s validation and approval authority and supplies session:<id> or browser attribution; the body cannot supply actor or on_behalf_of.
async fn dismiss_human_item(
    State(serving): Store,
    Path(id): Path<String>,
    raw: String,
) -> Response {
    let act = if raw.trim().is_empty() {
        Ok(Act::Dismiss(None))
    } else {
        body::<HumanItemDismissRequest>("{reason?}", &raw)
            .map(|request| Act::Dismiss(request.reason))
    };
    act_on_human_item(serving, &id, act).await
}

// llmlint: ignore[authorization_enforced_server_side] `docs/contract.md` deliberately permits host-wide resolutions, including approvals, without authentication or an acting session. `HumanItems::act` applies the engine’s validation and approval authority, including an approval adapter's undo, and supplies browser:session:<id> or browser attribution; the body cannot supply actor or on_behalf_of.
async fn reopen_human_item(State(serving): Store, Path(id): Path<String>, raw: String) -> Response {
    // An empty body is the `{}` this route takes, as a bare `complete` is.
    let act = if raw.trim().is_empty() {
        Ok(Act::Reopen)
    } else {
        body::<HumanItemReopenRequest>("{}", &raw).map(|_| Act::Reopen)
    };
    act_on_human_item(serving, &id, act).await
}

// llmlint: ignore[authorization_enforced_server_side] `docs/contract.md` deliberately permits host-wide resolutions, including approvals, without authentication or an acting session. `HumanItems::act` applies the engine’s validation and supplies browser:session:<id> or browser attribution; the body cannot supply actor or on_behalf_of.
async fn note_human_item(State(serving): Store, Path(id): Path<String>, raw: String) -> Response {
    let act = body::<HumanItemNoteRequest>("{text}", &raw).map(|request| Act::Note(request.text));
    act_on_human_item(serving, &id, act).await
}
