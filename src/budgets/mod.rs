//! What each node's change did to its repository's budgets.
//!
//! Every judgement is onebudgetspec's own, asked of [`BudgetApi`] by the node's
//! branch, its last recorded head and the commit it landed as. What this module
//! adds is which node made which change ([`changes`]) and what a state means
//! beside the run (`docs/contract.md`, "Budgets"); it computes no statistic.
//! Nothing here reaches GitHub or version control: only the mounted API does.
//!
//! Judging one change of a large repository costs about a second, so what was
//! judged is kept beside onebudgetspec's own cache ([`kept`]) and answers until
//! that repository's history or the settings change.

mod changes;
mod kept;

use std::collections::HashSet;
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::Method;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::Router;
use chrono::{DateTime, NaiveDate, Utc};
use onebudgetspec_core::config::{self, Sources};
use onebudgetspec_core::history::{
    self, BudgetRow, BudgetState, ChangeQuery, ChangeRowsQuery, ChangeState, Cursor, Filter,
    HistoryChange, ListQuery, QueryError, Sort, Totals, Unit, Window, PAGE_ROWS,
};
use onebudgetspec_core::model::SCHEMA_VERSION;
use onebudgetspec_ui::{BudgetApi, Refreshed, UnitSource};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use url::Url;

use crate::contract::{CommitSha, Envelope, NodeId, RunId, NODE_BUDGETS_PAGE_MAX};
use crate::error::ApiError;
use crate::store::RunStore;

use changes::{Branch, Change, Index, Repository, Results};
use kept::{Brought, Judgement, Kept};

/// How many of a run's changed budgets its summary lists.
const MOVED_ROWS: usize = 20;

/// The most rows of a question a page opens on, which bounds what is kept of one.
const OPENING_ROWS: u32 = 100;

/// The largest refresh request read, which names the repositories to look at.
const REFRESH_BYTES: usize = 1 << 20;

/// The variable onebudgetspec's own server shortens a refresh's quiet time with,
/// honoured here so that one host's setting means the same in both.
// llmlint: ignore[contracts_have_one_source_or_a_drift_gate] onebudgetspec-ui 0.3.1 declares it in a private module, so there is no item to import; the late-result journey sets it and fails if the look it shortens still answers from what it held.
const QUIET_ENV: &str = "ONEBUDGETSPEC_UI_QUIET_SECONDS";

/// Where a node's budgets stand, in the contract's words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum NodeState {
    Measured,
    Pending,
    Unmeasured,
    Unavailable,
}

/// One node of `GET /api/v2/runs/{run}/budgets`.
#[derive(Debug, Serialize)]
struct NodeBudgets {
    node: NodeId,
    state: NodeState,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
    unit: Repository,
    #[serde(rename = "ref")]
    reference: Branch,
    #[serde(skip_serializing_if = "Option::is_none")]
    head: Option<CommitSha>,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<Url>,
    #[serde(skip_serializing_if = "Option::is_none")]
    analysis: Option<Value>,
    totals: Totals,
}

/// What a page of one node's budgets was asked for, as its route's query said it.
#[derive(Debug, Clone, Default)]
pub(crate) struct NodeBudgetsQuery {
    search: Option<String>,
    states: Vec<BudgetState>,
    sort: Sort,
    /// The row the page starts at, which `next_cursor` of the page before names.
    cursor: Option<usize>,
    limit: Option<NonZeroU32>,
}

impl NodeBudgetsQuery {
    /// Whether it is what a tab opens on: the largest rows of all, and no more of
    /// them than are kept apart for it.
    fn opens(&self) -> bool {
        self.search.is_none()
            && self.states.is_empty()
            && self.sort == Sort::Change
            && self.cursor.is_none()
            && self.limit.unwrap_or(PAGE_ROWS).get() <= OPENING_ROWS
    }

    /// Parse a raw query string.
    ///
    /// # Errors
    ///
    /// [`ApiError::InvalidRequest`] naming the parameter that is unknown, repeated
    /// or not a value it can be.
    pub(crate) fn parse(raw: Option<&str>) -> Result<Self, ApiError> {
        let invalid = |why: String| Err(ApiError::InvalidRequest(why));
        let mut query = Self::default();
        let mut seen = Vec::new();
        for (key, value) in url::form_urlencoded::parse(raw.unwrap_or_default().as_bytes()) {
            if key != "state" {
                if seen.contains(&key) {
                    return invalid(format!("{key} is given twice"));
                }
                seen.push(key.clone());
            }
            match &*key {
                "search" => query.search = Some(value.into_owned()),
                "state" => match serde_json::from_value(json!(value)) {
                    Ok(state) => query.states.push(state),
                    Err(_) => return invalid(format!("state is not a budget's state: {value}")),
                },
                "sort" => {
                    query.sort = match &*value {
                        "change" => Sort::Change,
                        "name" => Sort::Name,
                        _ => return invalid(format!("sort is change or name, got {value}")),
                    }
                }
                "cursor" => match value.parse() {
                    Ok(cursor) => query.cursor = Some(cursor),
                    Err(_) => return invalid(format!("cursor is not one a page gave: {value}")),
                },
                "limit" => match value.parse::<NonZeroU32>() {
                    Ok(limit) if limit.get() <= NODE_BUDGETS_PAGE_MAX => query.limit = Some(limit),
                    _ => {
                        return invalid(format!(
                            "limit is 1 to {NODE_BUDGETS_PAGE_MAX}, got {value}"
                        ))
                    }
                },
                _ => return invalid(format!("unknown parameter {key}")),
            }
        }
        Ok(query)
    }
}

/// The budgets of every change the runs under one root made.
#[derive(Clone)]
pub(crate) struct Budgets {
    store: Arc<RunStore>,
    /// Set once this process is asked to stop: a run's judging stops with it.
    stopping: Arc<AtomicBool>,
    index: Arc<Mutex<Index>>,
    /// The repositories answered for, as last read from the runs and the settings.
    units: Arc<RwLock<Vec<UnitSource>>>,
    /// onebudgetspec, or why its settings could not be read.
    judge: Result<Judge, String>,
}

/// What a change is judged with.
#[derive(Clone)]
struct Judge {
    api: BudgetApi,
    sources: Arc<Sources>,
    kept: Arc<Kept>,
    /// Held while one change is judged, so that two questions about one judge it
    /// once.
    judging: Arc<Mutex<()>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Budgets {
    /// Over the runs of `store`, with onebudgetspec's settings read where this
    /// process was started, as its own commands read them.
    pub(crate) fn over(store: Arc<RunStore>, stopping: Arc<AtomicBool>) -> Self {
        let units = Arc::new(RwLock::new(Vec::new()));
        let judge = Judge::build(Arc::clone(&units));
        if let Err(reason) = &judge {
            eprintln!("onepipeline-api: budgets are unavailable: {reason}");
        }
        Self {
            store,
            stopping,
            index: Arc::default(),
            units,
            judge,
        }
    }

    /// onebudgetspec's own routes over these repositories, to mount as they are.
    // llmlint: ignore[authorization_enforced_server_side] As the run's budget routes: `docs/contract.md` has no caller principal, and the server binds to loopback by default. These routes only read, a look included: it asks the host for newer results of the repositories already answered for, and is refused for any other.
    pub(crate) fn router(&self) -> Router {
        let routes = match &self.judge {
            Ok(judge) => judge.api.router(),
            Err(_) => Router::new()
                .fallback(settings_unread)
                .with_state(self.clone()),
        };
        routes.layer(axum::middleware::from_fn_with_state(self.clone(), looked))
    }

    fn judge(&self) -> Result<&Judge, ApiError> {
        self.judge
            .as_ref()
            .map_err(|reason| ApiError::BudgetsUnavailable(reason.clone()))
    }

    /// Read what the runs recorded since, and which repositories that makes.
    fn refresh(&self) -> Result<(), ApiError> {
        let mut index = lock(&self.index);
        index
            .refresh(self.store.root())
            .map_err(|error| ApiError::Read(error.kind().to_string()))?;
        let mut units = match &self.judge {
            Ok(judge) => judge.configured()?,
            Err(_) => Vec::new(),
        };
        for unit in index.units() {
            if !units.iter().any(|held| held.repository == unit.repository) {
                units.push(unit);
            }
        }
        *self.units.write().unwrap_or_else(PoisonError::into_inner) = units;
        Ok(())
    }

    /// The answer over every repository on a host that has none. onebudgetspec
    /// answers that question for the repository of the directory it runs in, which
    /// here is only where the server was started.
    fn nothing_measured(
        &self,
        request: &Request,
    ) -> Option<Result<Value, onebudgetspec_ui::ApiError>> {
        let none = self
            .units
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .is_empty();
        if !none || !matches!(*request.method(), Method::GET | Method::HEAD) {
            return None;
        }
        let (_, route) = request.uri().path().rsplit_once('/')?;
        nothing_in(route, request.uri().query().unwrap_or_default(), Utc::now())
    }

    fn unit(&self, repository: &str) -> Unit {
        self.units
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .find(|unit| unit.repository == repository)
            .cloned()
            .unwrap_or_else(|| Unit::new(repository))
    }

    /// `GET /api/v2/runs/{run}/budgets`.
    pub(crate) fn of_run(&self, run: &RunId) -> Result<Envelope<Value>, ApiError> {
        self.store.present(run)?;
        self.refresh()?;
        let changes = lock(&self.index).of_run(run);
        let mut judged = Vec::with_capacity(changes.len());
        for change in changes {
            if self.stopping.load(Ordering::Relaxed) {
                return Err(ApiError::Read("the server is stopping".to_owned()));
            }
            let judgement = self
                .judge()
                .and_then(|judge| judge.summary(&self.unit(change.unit.as_str()), &change));
            judged.push((change, judgement));
        }
        let mut nodes = Vec::new();
        let mut totals = Totals::default();
        let mut moved = Vec::new();
        let mut moved_total = 0;
        for (change, judgement) in judged {
            let judgement = match judgement {
                Ok(judgement) => judgement,
                Err(error) => {
                    nodes.push(change.unread(error.to_string()));
                    continue;
                }
            };
            if judgement.state != ChangeState::Measured
                && !self.judge()?.ever_saved(&self.unit(change.unit.as_str()))
            {
                continue;
            }
            add(&mut totals, &judgement.totals);
            moved_total += judgement.moved_total;
            moved.extend(
                judgement
                    .moved
                    .iter()
                    .map(|row| (row.clone(), change.node.clone())),
            );
            nodes.push(change.judged(judgement));
        }
        moved.sort_by(|(left, _), (right, _)| history::compare_rows(left, right));
        moved.truncate(MOVED_ROWS);
        let moved: Vec<Value> = moved
            .into_iter()
            .map(|(row, node)| {
                let mut row = json!(row);
                row["node"] = json!(node);
                row
            })
            .collect();
        Ok(RunStore::envelope(json!({
            "nodes": nodes,
            "totals": totals,
            "moved": moved,
            "moved_total": moved_total,
        })))
    }

    /// `GET /api/v2/runs/{run}/nodes/{node}/budgets`.
    pub(crate) fn of_node(
        &self,
        run: &RunId,
        node: &NodeId,
        query: &NodeBudgetsQuery,
    ) -> Result<Envelope<Value>, ApiError> {
        self.store.present(run)?;
        self.refresh()?;
        let change = lock(&self.index)
            .of_run(run)
            .into_iter()
            .find(|change| change.node == *node)
            .ok_or_else(|| ApiError::NodeNotFound(node.clone()))?;
        let (judge, unit) = (self.judge()?, self.unit(change.unit.as_str()));
        let document = if query.opens() {
            let opening = judge.opening(&unit, &change)?;
            // The rest is what a search or a scroll asks for next, and reading
            // thousands of rows is what they would otherwise wait on.
            let (judge, unit, change) = (judge.clone(), unit.clone(), change.clone());
            tokio::runtime::Handle::current().spawn_blocking(move || {
                drop(judge.document(&unit, &change));
            });
            opening
        } else {
            judge.document(&unit, &change)?
        }
        .page(query)?;
        let mut payload = json!({ "node": change.node, "change": document });
        if let Some(url) = change.url {
            payload["url"] = json!(url);
        }
        if let Some(commit) = change.commit {
            payload["commit"] = json!(commit);
        }
        Ok(RunStore::envelope(payload))
    }

    /// `GET /api/v2/commit-nodes`: the nodes that landed `shas`, in the order
    /// asked; a commit no run here landed is left out.
    pub(crate) fn commit_nodes(&self, shas: &[CommitSha]) -> Result<Envelope<Value>, ApiError> {
        self.refresh()?;
        let index = lock(&self.index);
        let commits: Vec<Value> = shas
            .iter()
            .filter_map(|sha| {
                let (run, node) = index.landed(sha)?;
                Some(json!({ "sha": sha.as_str(), "run": run.as_str(), "node": node }))
            })
            .collect();
        Ok(RunStore::envelope(json!({ "commits": commits })))
    }
}

/// Every route's answer while onebudgetspec's settings cannot be read, in the
/// shape its own errors take.
async fn settings_unread(State(budgets): State<Budgets>) -> Response {
    let reason = budgets.judge.err().unwrap_or_default();
    (
        axum::http::StatusCode::INTERNAL_SERVER_ERROR,
        axum::Json(json!({ "error": { "code": "settings", "message": reason } })),
    )
        .into_response()
}

/// `route`'s own document over no repository at all, or what refuses its question
/// once its repositories are read; `None` where the mounted route refuses it before
/// that, in its own words, or is not one that answers for every repository.
fn nothing_in(
    route: &str,
    query: &str,
    now: DateTime<Utc>,
) -> Option<Result<Value, onebudgetspec_ui::ApiError>> {
    let takes: &[&str] = match route {
        "units" => &["since", "until"],
        "shifts" => &["unit", "since", "until"],
        "list" => &[
            "unit", "path", "label", "search", "state", "sort", "since", "until", "cursor", "limit",
        ],
        _ => return None,
    };
    let (mut since, mut until) = (None, None);
    let mut beyond = None;
    let mut once = HashSet::new();
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        let repeats = matches!(&*key, "unit" | "label" | "state");
        if !takes.contains(&&*key) || !(repeats || once.insert(key.clone())) {
            return None;
        }
        // A parameter given empty is one not given.
        if value.is_empty() {
            continue;
        }
        match &*key {
            "unit" => return None,
            "since" => since = Some(date(&value)?),
            "until" => until = Some(date(&value)?),
            "state" => drop(serde_json::from_value::<BudgetState>(json!(value)).ok()?),
            "sort" => drop(Sort::ALL.into_iter().find(|sort| sort.name() == value)?),
            "limit" => drop(value.parse::<NonZeroU32>().ok()?),
            "cursor" => beyond = Some(value.parse::<Cursor>().ok()?.to_string()),
            _ => {}
        }
    }
    let refused = |why: String| Some(Err(QueryError::Invalid(why).into()));
    let window = match (since, until) {
        (Some(since), Some(until)) if since > until => return None,
        (Some(since), None) if since > now => {
            return refused(format!(
                "the window would start at {} after it ends at {}; give a start no later than its end",
                since.to_rfc3339(),
                now.to_rfc3339()
            ));
        }
        (Some(since), until) => Window::new(since, until.unwrap_or(now)),
        (None, until) => Window::ending(until.unwrap_or(now)),
    };
    // A page of no rows starts at the first of them or nowhere.
    if let Some(cursor) = beyond.filter(|cursor| cursor != "0") {
        return refused(format!(
            "{cursor:?} is not a cursor this question gave; start again without one"
        ));
    }
    Some(Ok(if route == "shifts" {
        json!({
            "schema_version": SCHEMA_VERSION,
            "window": window,
            "units": [],
            "shifts": [],
        })
    } else {
        json!({
            "schema_version": SCHEMA_VERSION,
            "observed_at": now,
            "window": window,
            "units": [],
            "totals": Totals::default(),
            "rows": [],
            "notes": [],
        })
    }))
}

/// A date as the mounted routes read one: a day, from its midnight, or a time.
fn date(text: &str) -> Option<DateTime<Utc>> {
    let day = || {
        Some(
            text.parse::<NaiveDate>()
                .ok()?
                .and_hms_opt(0, 0, 0)?
                .and_utc(),
        )
    };
    DateTime::parse_from_rfc3339(text).map_or_else(|_| day(), |time| Some(time.into()))
}

/// Around every mounted route: the repositories the runs changed are read again
/// before it answers, and what a look found decides which judgements stand.
async fn looked(State(budgets): State<Budgets>, request: Request, next: Next) -> Response {
    let refreshing = budgets.clone();
    let refreshed = tokio::task::spawn_blocking(move || refreshing.refresh()).await;
    match refreshed {
        Ok(Ok(())) => {}
        Ok(Err(error)) => return error.into_response(),
        Err(_) => return ApiError::Read("unexpected read failure".to_owned()).into_response(),
    }
    let Ok(judge) = budgets.judge.clone() else {
        return next.run(request).await;
    };
    if let Some(nothing) = budgets.nothing_measured(&request) {
        return match nothing {
            Ok(document) => axum::Json(document).into_response(),
            Err(refused) => refused.into_response(),
        };
    }
    if let Some(opening) = Opening::of(&request) {
        return opened(budgets, judge, opening, request, next).await;
    }
    let refresh = request.uri().path().ends_with("/refresh") && request.uri().query().is_none();
    if request.method() != Method::POST || !refresh {
        return next.run(request).await;
    }
    let (parts, body) = request.into_parts();
    let Ok(asked) = axum::body::to_bytes(body, REFRESH_BYTES).await else {
        return ApiError::InvalidRequest("the refresh request is too large".to_owned())
            .into_response();
    };
    let looking = budgets.looking_at(&asked);
    let before = {
        let (judge, budgets) = (judge.clone(), budgets.clone());
        tokio::task::spawn_blocking(move || judge.before_look(&budgets, looking))
            .await
            .unwrap_or_default()
    };
    let response = next
        .run(Request::from_parts(parts, Body::from(asked)))
        .await;
    if !response.status().is_success() {
        return response;
    }
    let (parts, body) = response.into_parts();
    // The answer is a list of repositories the server itself wrote.
    let Ok(answer) = axum::body::to_bytes(body, usize::MAX).await else {
        return ApiError::Read("unexpected read failure".to_owned()).into_response();
    };
    if let Ok(found) = serde_json::from_slice::<Refreshed>(&answer) {
        let done = tokio::task::spawn_blocking(move || judge.after_look(before, &found)).await;
        drop(done);
    }
    Response::from_parts(parts, Body::from(answer))
}

/// A question a page opens on: the first rows over every repository at once. It is
/// the one whose answer reads every budget of all of them, which a server just
/// started has none of in memory, so its answer is kept as a judgement is.
struct Opening {
    /// The question without its window, whose newest answer takes the place of the
    /// one before.
    slot: String,
    query: String,
}

impl Opening {
    fn of(request: &Request) -> Option<Self> {
        if request.method() != Method::GET || !request.uri().path().ends_with("/list") {
            return None;
        }
        let query = request.uri().query().unwrap_or_default().to_owned();
        let mut slot: Vec<(String, String)> = Vec::new();
        for (key, value) in url::form_urlencoded::parse(query.as_bytes()).into_owned() {
            match &*key {
                "since" => {}
                "state" | "sort" => slot.push((key, value)),
                "limit" if value.parse::<u32>().is_ok_and(|rows| rows <= OPENING_ROWS) => {
                    slot.push((key, value));
                }
                _ => return None,
            }
        }
        slot.iter().any(|(key, _)| key == "limit").then(|| Self {
            slot: json!(slot).to_string(),
            query,
        })
    }
}

/// Answer `opening` from what is kept of it, else from onebudgetspec, keeping that.
async fn opened(
    budgets: Budgets,
    judge: Judge,
    opening: Opening,
    request: Request,
    next: Next,
) -> Response {
    let opening = Arc::new(opening);
    let basis = {
        let (judge, opening) = (judge.clone(), Arc::clone(&opening));
        move || {
            let units = budgets
                .units
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            judge
                .kept
                .opening_basis(&units, &opening.query, &judge.settings().ok()?)
        }
    };
    let asked = {
        let (judge, opening, basis) = (judge.clone(), Arc::clone(&opening), basis.clone());
        tokio::task::spawn_blocking(move || {
            let basis = basis()?;
            let held = judge.kept.opening(&opening.slot, &basis);
            Some((basis, held))
        })
        .await
        .ok()
        .flatten()
    };
    let before = match asked {
        Some((_, Some(answer))) => return axum::Json(answer).into_response(),
        Some((basis, None)) => Some(basis),
        None => None,
    };
    let response = next.run(request).await;
    if !response.status().is_success() {
        return response;
    }
    let (parts, body) = response.into_parts();
    // The answer is a page of rows the server itself wrote.
    let Ok(answer) = axum::body::to_bytes(body, usize::MAX).await else {
        return ApiError::Read("unexpected read failure".to_owned()).into_response();
    };
    let written = answer.clone();
    let done = tokio::task::spawn_blocking(move || {
        // An answer a look landed in the middle of is of neither history.
        let basis = basis().filter(|after| before.as_ref() == Some(after))?;
        let answer: Value = serde_json::from_slice(&written).ok()?;
        judge.kept.keep_opening(&opening.slot, basis, &answer);
        Some(())
    })
    .await;
    drop(done);
    Response::from_parts(parts, Body::from(answer))
}

/// The body `POST /refresh` takes, as far as this module reads it.
#[derive(Default, Deserialize)]
struct RefreshRequest {
    /// Only ever compared with the names of the repositories already known.
    #[serde(default)]
    units: Option<Vec<Repository>>,
}

impl Budgets {
    /// The repositories a refresh request names, every one when it names none, and
    /// none when the mounted route will refuse it: nothing is asked for a request
    /// that cannot be read or names a repository not answered for.
    fn looking_at(&self, asked: &[u8]) -> Vec<Unit> {
        let request = if asked.iter().all(u8::is_ascii_whitespace) {
            RefreshRequest::default()
        } else {
            match serde_json::from_slice(asked) {
                Ok(request) => request,
                Err(_) => return Vec::new(),
            }
        };
        let named = request.units.unwrap_or_default();
        let units = self.units.read().unwrap_or_else(PoisonError::into_inner);
        let known: Vec<Repository> = units.iter().map(Repository::of).collect();
        if !named.iter().all(|name| known.contains(name)) {
            return Vec::new();
        }
        units
            .iter()
            .zip(&known)
            .filter(|(_, name)| named.is_empty() || named.contains(name))
            .map(|(unit, _)| unit.clone())
            .collect()
    }
}

impl Judge {
    fn build(units: Arc<RwLock<Vec<UnitSource>>>) -> Result<Self, String> {
        let sources = Sources::from_process(Vec::new(), None).map_err(|error| error.to_string())?;
        let configuration = config::resolve(&sources).map_err(|error| error.to_string())?;
        let mut builder = BudgetApi::builder()
            .config(sources.clone())
            .units(move || units.read().unwrap_or_else(PoisonError::into_inner).clone());
        if let Some(text) = std::env::var_os(QUIET_ENV) {
            let seconds = text
                .to_str()
                .and_then(|text| text.parse::<u64>().ok())
                .ok_or_else(|| format!("{QUIET_ENV} must be a whole number of seconds"))?;
            builder = builder.quiet(Duration::from_secs(seconds));
        }
        let api = builder
            .build()
            .map_err(|error| error.message().to_owned())?;
        Ok(Self {
            api,
            kept: Arc::new(Kept::beside(configuration.history(), &sources)),
            sources: Arc::new(sources),
            judging: Arc::default(),
        })
    }

    /// The repositories the settings name, read afresh as a change's settings are.
    fn configured(&self) -> Result<Vec<Unit>, ApiError> {
        config::resolve(&self.sources)
            .map(|configuration| configuration.history().repositories.clone())
            .map_err(|error| ApiError::BudgetsUnavailable(error.to_string()))
    }

    /// What `change` did, without its rows.
    fn summary(&self, unit: &Unit, change: &Change) -> Result<Judgement, ApiError> {
        let settings = self.settings()?;
        let basis = self.kept.basis(unit, change, &settings);
        if let Some(judgement) = basis.and_then(|basis| self.kept.summary(change, &basis)) {
            return Ok(judgement);
        }
        self.judged(unit, change, &settings)
            .map(|(judgement, _)| judgement)
    }

    /// The whole judgement of `change`.
    fn document(&self, unit: &Unit, change: &Change) -> Result<Arc<Document>, ApiError> {
        let settings = self.settings()?;
        let basis = self.kept.basis(unit, change, &settings);
        if let Some(document) = basis.and_then(|basis| self.kept.document(change, &basis)) {
            return Ok(document);
        }
        self.judged(unit, change, &settings)
            .map(|(_, document)| document)
    }

    /// As much of the judgement of `change` as a question that [opens] is a page of.
    ///
    /// [opens]: NodeBudgetsQuery::opens
    fn opening(&self, unit: &Unit, change: &Change) -> Result<Arc<Document>, ApiError> {
        let settings = self.settings()?;
        let basis = self.kept.basis(unit, change, &settings);
        let kept = basis.and_then(|basis| {
            self.kept
                .opening_of(change, &basis)
                .or_else(|| self.kept.document(change, &basis))
        });
        match kept {
            Some(document) => Ok(document),
            None => self
                .judged(unit, change, &settings)
                .map(|(_, document)| document),
        }
    }

    /// Every setting a change is judged by but its own result's.
    fn settings(&self) -> Result<String, ApiError> {
        config::resolve_for_unit(&self.sources, None, "no saved result")
            .map(|settings| json!(settings).to_string())
            .map_err(|error| ApiError::BudgetsUnavailable(error.to_string()))
    }

    fn judged(
        &self,
        unit: &Unit,
        change: &Change,
        settings: &str,
    ) -> Result<(Judgement, Arc<Document>), ApiError> {
        let _judging = lock(&self.judging);
        // Another question may have judged it while this one waited.
        let basis = self.kept.basis(unit, change, settings);
        if let Some(basis) = &basis {
            if let (Some(judgement), Some(document)) = (
                self.kept.summary(change, basis),
                self.kept.document(change, basis),
            ) {
                return Ok((judgement, document));
            }
        }
        let judged = self.ask(unit, change)?;
        let judgement = Judgement::of(&judged);
        let document = Arc::new(Document::from(judged));
        if judgement.state == ChangeState::Measured {
            // The first question about a repository is what fetches it, so there
            // was no reading to be of until now.
            if let Some(basis) = basis.or_else(|| self.kept.basis(unit, change, settings)) {
                self.kept.keep(unit, change, basis, &judgement, &document);
            }
        }
        Ok((judgement, document))
    }

    /// onebudgetspec's own judgement: followed from the commit it landed as,
    /// and until the base history holds that commit, as it stood before landing.
    fn ask(&self, unit: &Unit, change: &Change) -> Result<HistoryChange, ApiError> {
        let mut query = ChangeQuery::new(change.reference.as_str());
        if let Some(head) = &change.head {
            query = query.head(head.as_str());
        }
        let Some(commit) = &change.commit else {
            return self.question(unit, query);
        };
        let followed = self.question(unit, query.clone().landed(commit.as_str()))?;
        if followed.state != ChangeState::Unavailable
            || followed.past_fold_limit.is_some()
            || followed.listing_incomplete.is_some()
            || change.head.is_none()
        {
            return Ok(followed);
        }
        let before = self.question(unit, query)?;
        Ok(if before.state == ChangeState::Unavailable {
            followed
        } else {
            before
        })
    }

    fn question(&self, unit: &Unit, change: ChangeQuery) -> Result<HistoryChange, ApiError> {
        let mut query = ChangeRowsQuery::new(unit.repository.clone(), change);
        query.limit = Some(NonZeroU32::MAX);
        tokio::runtime::Handle::current()
            .block_on(self.api.change(query))
            .map_err(|error| ApiError::BudgetsUnavailable(error.message().to_owned()))
    }

    /// Whether `unit` ever saved a result: one of a change, or one of its base
    /// branch. A history that cannot be read is one that may have.
    fn ever_saved(&self, unit: &Unit) -> bool {
        if self.kept.has_saved(unit) {
            return true;
        }
        let mut query = ListQuery::new();
        query.units = vec![unit.repository.clone()];
        query.limit = Some(NonZeroU32::MIN);
        let saved = tokio::runtime::Handle::current()
            .block_on(self.api.list(query))
            .map_or(true, |list| list.units.iter().any(|unit| unit.runs > 0));
        if saved {
            self.kept.saved(unit);
        }
        saved
    }

    /// Before `units` are looked at: when each was last read. A look lists the
    /// results of changes only for a repository some change was asked of, so one
    /// no run asked about yet is asked first.
    fn before_look(
        &self,
        budgets: &Budgets,
        units: Vec<Unit>,
    ) -> Vec<(Unit, Option<DateTime<Utc>>)> {
        for unit in &units {
            if self.kept.asked(unit) {
                continue;
            }
            let changed = lock(&budgets.index)
                .units()
                .iter()
                .any(|held| held.repository == unit.repository);
            if changed {
                // A question nothing can answer, asked for the listing it makes.
                let probe = ChangeQuery::new("onepipeline-ui").head("0".repeat(40));
                drop(self.question(unit, probe));
            }
        }
        units
            .into_iter()
            .map(|unit| {
                let read = self.kept.read_at(&unit);
                (unit, read)
            })
            .collect()
    }

    fn after_look(&self, before: Vec<(Unit, Option<DateTime<Utc>>)>, found: &Refreshed) {
        for (unit, read) in before {
            let brought = if found.changed.contains(&unit.repository) {
                Brought::Newer
            } else {
                Brought::Nothing
            };
            self.kept.looked(&unit, read, brought);
        }
    }
}

impl Change {
    /// This node, its judgement read in the run's own words.
    fn judged(self, judgement: Judgement) -> NodeBudgets {
        let state = match judgement.state {
            ChangeState::Measured => NodeState::Measured,
            ChangeState::Unavailable => NodeState::Unavailable,
            // `Pending`, `Unmeasured` and whatever a later onebudgetspec adds:
            // no value yet, which is final to nobody.
            _ if self.results == Results::Awaited => NodeState::Pending,
            _ => NodeState::Unmeasured,
        };
        NodeBudgets {
            node: self.node,
            state,
            reason: judgement.reason,
            unit: self.unit,
            reference: self.reference,
            head: self.head,
            url: self.url,
            analysis: Some(judgement.analysis),
            totals: judgement.totals,
        }
    }

    /// This node, its budgets not read, for `reason`.
    fn unread(self, reason: String) -> NodeBudgets {
        NodeBudgets {
            node: self.node,
            state: NodeState::Unavailable,
            reason: Some(reason),
            unit: self.unit,
            reference: self.reference,
            head: self.head,
            url: self.url,
            analysis: None,
            totals: Totals::default(),
        }
    }
}

/// A whole judgement, its rows apart so that a page clones only what it holds.
#[derive(Debug)]
struct Document {
    about: HistoryChange,
    rows: Vec<BudgetRow>,
}

impl From<HistoryChange> for Document {
    fn from(mut about: HistoryChange) -> Self {
        let rows = std::mem::take(&mut about.rows);
        Self { about, rows }
    }
}

impl Document {
    /// Its largest rows: those a question that opens gives, and one more, by which
    /// its page says that others follow.
    fn opening(&self) -> HistoryChange {
        let mut opening = self.about.clone();
        opening.rows = self
            .rows
            .iter()
            .take(OPENING_ROWS as usize + 1)
            .cloned()
            .collect();
        opening
    }

    /// The page `query` asks for, by onebudgetspec's own filter and order.
    fn page(&self, query: &NodeBudgetsQuery) -> Result<HistoryChange, ApiError> {
        let mut filter = Filter::new();
        filter.search.clone_from(&query.search);
        let mut rows: Vec<&BudgetRow> = self
            .rows
            .iter()
            .filter(|row| query.states.is_empty() || query.states.contains(&row.state))
            .filter(|row| filter.keeps(row))
            .collect();
        if query.sort == Sort::Name {
            rows.sort_by_cached_key(|row| (row.id.to_lowercase(), &row.id, &row.file));
        }
        let start = query.cursor.unwrap_or_default();
        if start > rows.len() {
            return Err(ApiError::InvalidRequest(
                "cursor is past the end of this question's rows".to_owned(),
            ));
        }
        let limit = usize::try_from(query.limit.unwrap_or(PAGE_ROWS).get()).unwrap_or(usize::MAX);
        let end = start.saturating_add(limit).min(rows.len());
        let mut page = self.about.clone();
        page.rows = rows[start..end].iter().map(|row| (*row).clone()).collect();
        page.next_cursor = (end < rows.len()).then(|| end.to_string());
        Ok(page)
    }
}

fn add(sum: &mut Totals, more: &Totals) {
    sum.budgets += more.budgets;
    sum.worse += more.worse;
    sum.fixed += more.fixed;
    sum.accepted += more.accepted;
    sum.better += more.better;
    sum.normal += more.normal;
    sum.learning += more.learning;
    sum.unmeasured += more.unmeasured;
    sum.over_limit += more.over_limit;
}
