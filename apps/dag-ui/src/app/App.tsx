// llmlint: ignore-file[stateful_logic_extracted_to_hooks] this app was copied whole from
// the repository it was written in, and its implementation is the spec — see
// apps/dag-ui/AGENTS.md. Its effects and subscriptions sit beside render because that is
// where they were written; lifting them into hooks would be rewriting behaviour this
// repository imported precisely so as not to reimplement it, with nothing but the copied
// journeys to catch what moved. The two hooks it does have — useConversation and
// useStickyBottom — are the ones that were extracted upstream.
import {
  Alert,
  AlertDescription,
  AlertTitle,
  Button,
  Skeleton,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
  TooltipProvider,
} from "@oneharness/ui";
import { TelemetryClient } from "@onepipeline-ui/telemetry-client";
import {
  Menu,
  RefreshCw,
  Route,
  Satellite,
  TriangleAlert,
  Workflow,
} from "lucide-react";
import {
  type ReactNode,
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  BudgetsPage,
  useBudgetLooks,
  useOpenRegressions,
  WorseBadge,
} from "../features/budgets";
import { RunActions } from "../features/control/RunActions";
import { useRunControl } from "../features/control/useRunControl";
import { DagGraph } from "../features/graph/DagGraph";
import { HostPage } from "../features/host/HostPage";
import { useHostListing } from "../features/host/useHostListing";
import { HumanItemsPage } from "../features/human-items/HumanItemsPage";
import { useHumanItemsSelection } from "../features/human-items/useHumanItems";
import { RulesPage } from "../features/llmlint";
import { RunNavigation } from "../features/navigation/RunNavigation";
import { useNavigationDrawer } from "../features/navigation/useNavigationDrawer";
import { ProjectPage } from "../features/projects/ProjectPage";
import { ConnectionStatus, ConnectionToast } from "../features/runs/Connection";
import { useDagTelemetry } from "../features/runs/useDagTelemetry";
import {
  HostShutdownButtons,
  useHostShutdowns,
} from "../features/shutdown/ShutdownControls";
import { ShutdownStatus } from "../features/shutdown/ShutdownStatus";
import { NodeTimelineView } from "../features/timeline/NodeTimelineView";
import { OverallView } from "../features/timeline/OverallView";
import { ConversationDetail } from "../features/timeline/TimelineItemDetail";
import { TimelinePopoverLayer } from "../features/timeline/TimelinePopover";
import { runPageKind } from "../first-screen/address";
import { useBudgetsRoute } from "../lib/budgetsRoute";
import { useHumanItemsRoute } from "../lib/humanItemsRoute";
import { HISTORY_LOADING_TEXT, loaded } from "../lib/loading";
import { useRulesRoute } from "../lib/rulesRoute";
import { graphOf, nodeViews, openedNode, runState } from "../lib/run-model";
import { DomainKeyLifetime } from "../lib/sealed/Sealed";
import { navigationTree, sidebarGroups } from "../lib/sidebar-model";
import { Timestamp } from "../lib/Timestamp";
import { UpdateSetting } from "../lib/UpdateSetting";
import { useUpdateSettings } from "../lib/update-settings";
import { NO_PROJECT_KEY, useUrlSelection } from "../lib/useUrlSelection";
import type { FirstRead } from "../main";
import {
  nodeTabBudgets,
  overallBudgets,
  useGraphBudgets,
} from "./budget-places";
import { useLaunchPlaces } from "./launch-places";

const defaultClient = new TelemetryClient(window.location.origin, {
  fetch: window.fetch.bind(window),
});

/** How many times `value` has changed identity since this component mounted. */
function useChangeCount(value: unknown): number {
  const held = useRef<{ value: unknown; count: number }>({ value, count: 0 });
  if (held.current.value !== value)
    held.current = { value, count: held.current.count + 1 };
  return held.current.count;
}

/** The conversation id the read API reserves for the session that launched a run. */
const LAUNCHING_SESSION_CONVERSATION = "launching-session";

/** The Host page's listing is read whole, so there is never another page. */
const noMorePages = () => Promise.resolve();

export function App({
  client = defaultClient,
  first,
  onDrawn,
}: {
  readonly client?: TelemetryClient;
  /** The read the page's entry already made, taken over rather than repeated. */
  readonly first?: FirstRead;
  /** Called once the app has drawn what the first screen stood in for. */
  readonly onDrawn?: () => void;
}) {
  const selection = useUrlSelection();
  // The action-items page is a view of the host's attention rather than of a
  // run, so while it is open nothing picks a run: its subscription carries the
  // sidebar and the items, and nothing of any run.
  const humanItems = useHumanItemsRoute();
  // So is the Budgets page: it reads every repository's history, and no run.
  const budgetsPage = useBudgetsRoute();
  // And the Rules page, which reads what llmlint recorded on this host.
  const rulesPage = useRulesRoute();
  const ownPage = humanItems.active || budgetsPage.active || rulesPage.active;
  // A launching session's conversation is a page of its own, as the Host page
  // is: nothing beneath it picks a run.
  const sessionPage =
    !selection.host && !ownPage && selection.sessionKey !== undefined;
  // A project's own page, as the address names it with no run open beneath it;
  // the runs with no project have no page.
  const projectPage =
    !selection.host &&
    !ownPage &&
    !sessionPage &&
    selection.runId === undefined &&
    selection.projectKey !== undefined &&
    selection.projectKey !== NO_PROJECT_KEY
      ? selection.projectKey
      : undefined;
  const runless =
    selection.host || ownPage || sessionPage || projectPage !== undefined;
  const humanItemsSelection = useHumanItemsSelection(humanItems.active);
  const updates = useUpdateSettings();
  const drawer = useNavigationDrawer();
  const telemetry = useDagTelemetry(client, {
    runId: selection.runId,
    view: runPageKind(selection.view, selection.nodeId),
    nodeId: selection.nodeId,
    // An address naming no run opens the newest one served, except on the Host
    // page, which picks none itself; a run the address already names stays read.
    selectFirst: !runless,
    host: runless,
    humanItems: humanItemsSelection.view,
    navigationUpdates: updates.navigation,
    mainUpdates: updates.main,
    ...(first === undefined ? {} : { first }),
  });
  const rows = telemetry.rows;
  const launching = useMemo(
    () =>
      selection.sessionKey === undefined || rows === undefined
        ? undefined
        : navigationTree(rows, []).sessions.find(
            (session) => session.key === selection.sessionKey,
          ),
    [selection.sessionKey, rows],
  );
  // The project page is headed by the label its navigation row carries.
  const projectLabel = useMemo(() => {
    if (projectPage === undefined) return undefined;
    const tree = navigationTree(rows ?? [], []);
    return (
      [
        ...tree.sessions.flatMap((session) => session.projects),
        ...tree.groups,
      ].find((branch) => branch.project === projectPage)?.label ?? projectPage
    );
  }, [projectPage, rows]);
  // A session the sidebar does not list has no recorded history to show, so an
  // address naming one is not a page: it lands where an address naming nothing
  // does.
  useEffect(() => {
    if (!sessionPage || rows === undefined || launching !== undefined) return;
    const params = new URLSearchParams(window.location.search);
    params.delete("session");
    window.history.replaceState(
      null,
      "",
      `${window.location.pathname}?${params}`,
    );
    window.dispatchEvent(new PopStateEvent("popstate"));
  }, [sessionPage, rows, launching]);
  const selectedRunId = sessionPage ? undefined : telemetry.runId;
  const lastActivity = telemetry.activity.at(-1);
  const detail = telemetry.detail;
  const nodes = useMemo(() => (detail ? nodeViews(detail) : []), [detail]);
  const control = useRunControl(client, selectedRunId);
  // Read off the streamed detail alone: its `run.state` is the driver's liveness
  // word wherever the run has not ended, and the stream patches it as the driver
  // parks, resumes or dies, under the main area's Updates setting like the rest
  // of the detail. The control's status is read only on open, Refresh or a stop,
  // so letting it override that word froze the badge at whatever it said then —
  // and before the first detail there is no badge for it to stand in for.
  const state = useMemo(
    () =>
      detail === undefined
        ? undefined
        : runState({
            state: detail.run.state,
            statuses: detail.graph?.node_status ?? {},
          }),
    [detail],
  );
  // Held here rather than under the run's view: a shutdown is minutes long, and
  // what it is doing stays on screen whichever run or list the reader moves to.
  const hostShutdowns = useHostShutdowns(client);
  // The full listing is the Host page's own read, taken when it opens and on its
  // refresh control: nothing else on the page needs more than the sidebar rows.
  // While a host shutdown is out, it is also what the shutdown's progress is
  // read off, so it is read again whenever a pushed row says a run moved.
  const [hostRefresh, setHostRefresh] = useState(0);
  const shuttingDown = hostShutdowns.host.state.phase === "sending";
  const rowChanges = useChangeCount(rows);
  // The rows as of the last frame, not the navigation's copy: a hold on what the
  // navigation shows does not hold a shutdown's progress.
  const { list: hostList, error: hostListError } = useHostListing(
    client,
    selection.host || shuttingDown,
    hostRefresh + (shuttingDown ? rowChanges : 0),
  );
  const graph = detail === undefined ? undefined : graphOf(detail);
  const runLoaded = loaded(detail?.progress);
  const pageKind = runPageKind(selection.view, selection.nodeId);
  const budgets = useBudgetLooks({
    client,
    loaded: runLoaded,
    nodes,
    ...(runless || detail === undefined || selectedRunId === undefined
      ? {}
      : {
          runId: selectedRunId,
          place: [
            pageKind,
            ...(pageKind === "node"
              ? [selection.nodeId, selection.nodeTab === "budgets"]
              : []),
          ].join(" "),
        }),
  });
  const graphBudgets = useGraphBudgets(budgets);
  const launches = useLaunchPlaces(
    telemetry.runRows,
    runless ? undefined : selectedRunId,
  );
  // The page's own looks count beside a run's: either may move the number.
  const [pageFound, setPageFound] = useState(0);
  const onPageFound = useCallback(() => setPageFound((was) => was + 1), []);
  const worseBudgets = useOpenRegressions(
    client,
    rows !== undefined &&
      (runless || budgets.run !== undefined || budgets.error !== undefined),
    budgets.found + pageFound,
  );
  const historyFailed =
    detail?.progress?.failed ?? telemetry.timeline?.progress?.failed;
  const historyLoading =
    !runless &&
    (detail?.progress?.complete === false ||
      telemetry.timeline?.progress?.complete === false);
  const readFailed =
    !runless && detail === undefined && telemetry.error !== undefined;
  const drawnOnce = useRef(false);
  useLayoutEffect(() => {
    if (drawnOnce.current) return;
    if (detail !== undefined || telemetry.error !== undefined) {
      drawnOnce.current = true;
      onDrawn?.();
    }
  }, [detail, telemetry.error, onDrawn]);
  const selectedNode = openedNode(detail, nodes, selection.nodeId);
  useEffect(() => {
    if (runless || !rows) return;
    const groups = sidebarGroups(rows);
    const currentGroup = groups.find((group) =>
      group.rows.some((row) => row.id === selection.runId),
    );
    const current = currentGroup?.rows.find(
      (row) => row.id === selection.runId,
    );
    const candidates =
      currentGroup?.rows ?? groups.flatMap((group) => group.rows);
    const visible = candidates.filter(
      (row) => !row.kind || !selection.hiddenKinds.includes(row.kind),
    );
    if (
      (!selection.runId ||
        (current?.kind && selection.hiddenKinds.includes(current.kind))) &&
      visible[0]
    )
      selection.selectRun(visible[0].id);
  }, [rows, selection, runless]);

  useEffect(() => {
    if (selectedRunId && selection.runId && selection.runId !== selectedRunId) {
      const params = new URLSearchParams(window.location.search);
      params.set("run", selectedRunId);
      params.delete("node");
      params.delete("event");
      // The bookmarked node belonged to a run nobody is serving, but the reading it
      // was written for survives the fallback: an address that named one is rewritten
      // to that run's graph, not to the view an address naming nothing lands on.
      params.set("view", selection.view);
      window.history.replaceState(
        null,
        "",
        `${window.location.pathname}?${params}`,
      );
      window.dispatchEvent(new PopStateEvent("popstate"));
    }
  }, [selection.runId, selectedRunId, selection.view]);

  const title = humanItems.active
    ? "Action items"
    : budgetsPage.active
      ? "Budgets"
      : rulesPage.active
        ? "llmlint"
        : selection.host
          ? "Host"
          : sessionPage
            ? `Launching session ${launching?.label ?? ""}`.trim()
            : (selectedRunId ?? "No DAG selected");
  const runIds = useMemo(
    () => (rows === undefined ? undefined : new Set(rows.map(({ id }) => id))),
    [rows],
  );
  /**
   * The one bar above every view: the title, the run's state and actions, its last
   * activity, the run's views where there are any, and the update setting.
   */
  const header = (views: ReactNode) => (
    <section
      aria-label={selectedRunId && !runless ? "Run header" : "Workspace header"}
      className={`topbar${selectedRunId && !runless ? " run-topbar" : ""}`}
    >
      <button
        aria-controls="run-navigation"
        aria-expanded={drawer.open}
        aria-label="Open navigation"
        className="nav-menu"
        onClick={drawer.toggle}
        ref={drawer.menuButton}
        type="button"
      >
        <Menu aria-hidden="true" size={18} />
      </button>
      <div className="topbar-title">
        <div>
          <p className="eyebrow">Execution telemetry</p>
          {/* A run id is up to 128 characters, and the bar truncates it: the
              whole of it is the heading's tooltip, and its accessible name. */}
          <h2 title={title}>{title}</h2>
        </div>
      </div>
      <div className="topbar-actions">
        {!runless && selectedRunId !== undefined && (
          <RunActions
            control={control}
            runId={selectedRunId}
            ended={
              detail !== undefined &&
              (detail.run.state === "settled" ||
                detail.run.state.startsWith("ended-"))
            }
            {...(state === undefined ? {} : { state })}
          />
        )}
        {/* The Rules page reads nothing on a push: its own Refresh says when it
            last looked. */}
        {!rulesPage.active && (
          <span className="connection">
            <Satellite size={15} />
            {telemetry.lastUpdated === undefined ? (
              "Waiting for first update"
            ) : (
              <>
                Last updated <Timestamp at={telemetry.lastUpdated} relative />
              </>
            )}
          </span>
        )}
        {!runless && lastActivity !== undefined && (
          <button
            className="last-activity connection"
            type="button"
            title={`${lastActivity.node}: ${activityLine(lastActivity)}`}
            onClick={() => {
              selection.selectNode(lastActivity.node);
              selection.selectItem(lastActivity.event_id);
            }}
          >
            {lastActivity.node}: {activityLine(lastActivity)}
          </button>
        )}
      </div>
      {views}
      {(!rulesPage.active || telemetry.lost) && (
        <div className="main-updates">
          {telemetry.lost && (
            <ConnectionStatus
              {...(telemetry.lastUpdated === undefined
                ? {}
                : { lastUpdated: telemetry.lastUpdated })}
            />
          )}
          {!rulesPage.active && (
            <>
              <UpdateSetting
                caption="Updates"
                name="Main area updates"
                onChange={updates.setMain}
                setting={updates.main}
                waiting={telemetry.mainWaiting}
              />
              <Button
                onClick={() => {
                  setHostRefresh((value) => value + 1);
                  telemetry.refresh();
                  // The status is read on request, never on a change: Refresh is one.
                  if (!runless) control.reread();
                }}
                size="sm"
                type="button"
                variant="outline"
              >
                <RefreshCw size={14} /> Refresh
              </Button>
            </>
          )}
        </div>
      )}
    </section>
  );
  /** What the page says about its reads and the host's shutdown, under the bar. */
  const notices = (
    <>
      {telemetry.error && !readFailed && (
        // `Alert` carries `role="alert"` itself, so the banner keeps announcing
        // itself the moment a read fails.
        <Alert
          className="live-issue rounded-none border-x-0 border-t-0"
          variant="destructive"
        >
          <TriangleAlert />
          <AlertTitle>Live telemetry issue</AlertTitle>
          <AlertDescription>
            {telemetry.error.message}{" "}
            <Button
              onClick={telemetry.refresh}
              size="sm"
              type="button"
              variant="outline"
            >
              Try again
            </Button>
          </AlertDescription>
        </Alert>
      )}
      {historyFailed !== undefined && (
        <Alert
          className="live-issue rounded-none border-x-0 border-t-0"
          variant="destructive"
        >
          <TriangleAlert />
          <AlertTitle>The rest of this run's history did not load</AlertTitle>
          <AlertDescription>
            {historyFailed}{" "}
            <Button
              onClick={telemetry.refresh}
              size="sm"
              type="button"
              variant="outline"
            >
              Try again
            </Button>
          </AlertDescription>
        </Alert>
      )}
      <ShutdownStatus
        label="Shutdown of the entire host"
        onDismiss={hostShutdowns.host.dismiss}
        rows={hostList?.runs ?? []}
        state={hostShutdowns.host.state}
      />
    </>
  );
  return (
    <DomainKeyLifetime.Provider
      value={
        // The server names its lifetime; until it has, a key is kept for the
        // session alone.
        // llmlint: ignore[changed_behavior_has_e2e] every payload of this server names `settings.domain_key_ttl_days`, and the drawer only renders once a payload has landed; the fallback answers a server from before the setting, which no corpus here serves, and the safest answer is the one that keeps nothing past the session.
        detail?.settings?.domain_key_ttl_days ?? 0
      }
    >
      <TooltipProvider>
        <TimelinePopoverLayer>
          <div className="app-shell">
            <RunNavigation
              rows={telemetry.navigationRows}
              failed={
                telemetry.rows === undefined && telemetry.error !== undefined
              }
              selectedRunId={selectedRunId}
              onSelect={(run) => {
                selection.selectRun(run);
                drawer.close();
              }}
              onOpenProject={(project) => {
                selection.selectProject(project);
                drawer.close();
              }}
              {...(projectPage === undefined
                ? {}
                : { projectCurrent: projectPage })}
              onOpenSession={(key) => {
                selection.selectSession(key);
                drawer.close();
              }}
              {...(sessionPage && selection.sessionKey !== undefined
                ? { sessionCurrent: selection.sessionKey }
                : {})}
              onHost={() => {
                selection.selectHost();
                drawer.close();
              }}
              hostCurrent={selection.host && !ownPage}
              onActionItems={() => {
                humanItems.open();
                drawer.close();
              }}
              actionItemsCurrent={humanItems.active}
              onBudgets={() => {
                budgetsPage.open();
                drawer.close();
              }}
              budgetsCurrent={budgetsPage.active}
              budgetsBadge={
                worseBudgets ? <WorseBadge count={worseBudgets} /> : undefined
              }
              onRules={() => {
                rulesPage.open();
                drawer.close();
              }}
              rulesCurrent={rulesPage.active}
              hiddenKinds={selection.hiddenKinds}
              onKindsChange={selection.selectKinds}
              drawerOpen={drawer.open}
              drawerRef={drawer.drawer}
              updates={
                <UpdateSetting
                  caption="Navigation"
                  name="Navigation updates"
                  onChange={updates.setNavigation}
                  setting={updates.navigation}
                  waiting={telemetry.navigationWaiting}
                />
              }
            />
            {drawer.open && (
              <button
                aria-label="Close navigation"
                className="nav-scrim"
                onClick={drawer.close}
                type="button"
              />
            )}
            <main className="workspace" inert={drawer.open}>
              {runless ? (
                <>
                  {header(undefined)}
                  {notices}
                  {sessionPage ? (
                    launching === undefined ? (
                      <div aria-live="polite" className="loading-state">
                        <Skeleton className="h-2 w-48" />
                        Loading the launching session…
                      </div>
                    ) : (
                      // Read on the run the sidebar orders first among the
                      // session's, in the view a dispatch's conversation opens in.
                      <ConversationDetail
                        client={client}
                        conversationId={LAUNCHING_SESSION_CONVERSATION}
                        key={launching.newest.id}
                        runId={launching.newest.id}
                      />
                    )
                  ) : projectPage !== undefined ? (
                    <ProjectPage
                      client={client}
                      key={projectPage}
                      label={projectLabel ?? projectPage}
                      projectId={projectPage}
                    />
                  ) : budgetsPage.active ? (
                    <BudgetsPage client={client} onFound={onPageFound} />
                  ) : rulesPage.active ? (
                    <RulesPage
                      {...(runIds === undefined ? {} : { runs: runIds })}
                    />
                  ) : humanItems.active ? (
                    <HumanItemsPage
                      client={client}
                      live={telemetry.humanItems}
                      choice={humanItemsSelection.choice}
                      setChoice={humanItemsSelection.setChoice}
                      selectedId={humanItemsSelection.selectedId}
                      setSelectedId={humanItemsSelection.setSelectedId}
                    />
                  ) : (
                    <HostPage
                      client={client}
                      listError={hostListError}
                      onRefresh={() => setHostRefresh((value) => value + 1)}
                      list={hostList}
                      rows={telemetry.hostRows}
                    >
                      <HostShutdownButtons
                        list={hostList}
                        loadMore={noMorePages}
                        loadingMore={false}
                        shutdowns={hostShutdowns}
                      />
                    </HostPage>
                  )}
                </>
              ) : (
                // The tab set holds the run bar too, because the run's views are
                // selected in that bar: one band above the view rather than a strip of
                // tabs under the header.
                <Tabs
                  className="min-h-0 flex-1 gap-0"
                  onValueChange={(value) =>
                    value === "overall"
                      ? selection.showOverall()
                      : selection.selectNode(undefined)
                  }
                  value={selection.view}
                >
                  {header(
                    <div className="view-tabs">
                      <TabsList aria-label="DAG views" variant="line">
                        <TabsTrigger value="graph">
                          <Workflow size={15} /> Graph
                        </TabsTrigger>
                        <TabsTrigger value="overall">
                          <Route size={15} /> Overall
                        </TabsTrigger>
                      </TabsList>
                    </div>,
                  )}
                  {launches.back}
                  {notices}
                  {/* One content region for whichever view is selected: the other tab's
                panel is unmounted by the primitive, exactly as it is for any tab set. */}
                  <TabsContent className="min-h-0" value={selection.view}>
                    {/* A run is selected but its detail has not arrived yet — still loading. The
                  empty state means the server serves no run at all, so it is reached only
                  once the list is known and holds none. */}
                    {readFailed && telemetry.error ? (
                      <div className="loading-state">
                        <div className="read-failed" role="alert">
                          <strong>This run's history did not load</strong>
                          <p>{telemetry.error.message}</p>
                          <button onClick={telemetry.refresh} type="button">
                            Try again
                          </button>
                        </div>
                      </div>
                    ) : !detail &&
                      (telemetry.loading || selectedRunId !== undefined) ? (
                      <div aria-live="polite" className="loading-state">
                        <Skeleton className="h-2 w-48" />
                        <Skeleton className="h-2 w-32" />
                        Loading execution history…
                      </div>
                    ) : detail && selectedRunId ? (
                      selection.view === "overall" ? (
                        <OverallView
                          budgets={overallBudgets(budgets, selectedRunId)}
                          client={client}
                          detail={detail}
                          hiddenTypes={selection.hiddenEventTypes}
                          key={selectedRunId}
                          onHiddenTypesChange={selection.selectEventTypes}
                          journalSeq={graph?.last_seq}
                          nodes={nodes}
                          onRetry={telemetry.refresh}
                          state={state}
                          status={control.status}
                          timeline={telemetry.timeline}
                          timelineError={telemetry.timelineError}
                          onSelectNode={selection.selectNode}
                          onSelectItem={selection.selectItem}
                          selectedItemId={selection.itemId}
                        />
                      ) : selectedNode ? (
                        // Opening a node hands it the whole working area: the graph stays
                        // one breadcrumb away rather than one narrow column beside it.
                        <NodeTimelineView
                          budgets={nodeTabBudgets(
                            client,
                            budgets,
                            selectedRunId,
                            selectedNode.id,
                          )}
                          client={client}
                          hiddenTypes={selection.hiddenEventTypes}
                          key={`${selectedRunId}:${selectedNode.id}`}
                          launched={launches.panel(selectedNode.id)}
                          onHiddenTypesChange={selection.selectEventTypes}
                          runLoaded={runLoaded}
                          onRetry={telemetry.refresh}
                          node={selectedNode}
                          nodes={nodes}
                          decisions={graph?.decisions ?? []}
                          onBack={() => selection.selectNode(undefined)}
                          onSelectItem={selection.selectItem}
                          runId={selectedRunId}
                          selectedItemId={selection.itemId}
                          selectedTab={selection.nodeTab}
                          onSelectTab={selection.selectNodeTab}
                          timeline={telemetry.timeline}
                          timelineError={telemetry.timelineError}
                        />
                      ) : (
                        <DagGraph
                          budgets={graphBudgets}
                          journalSeq={graph?.last_seq}
                          launches={launches.cards}
                          nodes={nodes}
                          selectedNodeId={selection.nodeId}
                          onSelectNode={selection.selectNode}
                        />
                      )
                    ) : (
                      <div className="empty-state">
                        <Workflow size={34} />
                        <h2>No DAG runs found</h2>
                        <p>Start an orchestrated run to see it appear here.</p>
                      </div>
                    )}
                  </TabsContent>
                </Tabs>
              )}
            </main>
            {telemetry.connection !== undefined && (
              <ConnectionToast
                message={telemetry.connection}
                onClose={telemetry.dismissConnection}
                {...(telemetry.lastUpdated === undefined
                  ? {}
                  : { lastUpdated: telemetry.lastUpdated })}
              />
            )}
            {historyLoading && historyFailed === undefined && (
              <p className="history-loading" role="status">
                {HISTORY_LOADING_TEXT}
              </p>
            )}
          </div>
        </TimelinePopoverLayer>
      </TooltipProvider>
    </DomainKeyLifetime.Provider>
  );
}

/**
 * What a node was last seen doing, in the one line the server's transcript
 * resolver described the call in — never derived here, so the header and
 * `onepipeline monitor` say the same thing about the same call.
 */
function activityLine(activity: {
  readonly description: string;
  readonly kind: string;
  readonly sealed?: { readonly domain: string; readonly kind: string };
}): string {
  // A sealed node's latest record is served as its shape: its kind, and where.
  if (activity.sealed !== undefined)
    return `${activity.sealed.kind} · sealed in ${activity.sealed.domain}`;
  return activity.description || activity.kind;
}
