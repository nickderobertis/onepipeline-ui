import {
  API_V2_PATHS,
  API_V2_QUERY,
  projectListSchema,
  type SidebarRow,
  type SubscriptionView,
  sidebarRowSchema,
  subscriptionViewSchema,
} from "@onepipeline-ui/dag-model";
import { TelemetryClient } from "@onepipeline-ui/telemetry-client";
import { vi } from "vitest";
import { z } from "zod";
import {
  HISTORY_RUN,
  harnessTranscript,
  LIVE_RUN,
  LONG_SESSION,
  longConversation,
  nodeAgents,
  projectAgents,
  projectList,
  runAgents,
  runDetail,
  runList,
  runScopeTimeline,
  runStatus,
  runTimeline,
  unwatched,
  verbBody,
} from "./fixtures";

/**
 * The browser `EventSource` the telemetry client opens, implemented over a real
 * `EventTarget` so the client's own listeners and `MessageEvent`s run unchanged.
 * jsdom ships no `EventSource`, and this is the browser boundary the client
 * deliberately takes as an injectable factory — not a layer of the app under test.
 */
export class FakeEventSource extends EventTarget {
  onopen: ((event: Event) => void) | null = null;
  onerror: ((event: Event) => void) | null = null;
  closed = false;

  constructor(readonly url: string) {
    super();
    // It opens, as a served stream does: one that never did would run out the
    // client's real deadline under any journey slow enough to reach it.
    queueMicrotask(() => {
      if (!this.closed) this.onopen?.(new Event("open"));
    });
  }

  close(): void {
    this.closed = true;
  }

  /** Deliver one server-sent frame exactly as the browser would. */
  emit(event: string, data: unknown, lastEventId = "1"): void {
    this.dispatchEvent(
      new MessageEvent(event, { data: JSON.stringify(data), lastEventId }),
    );
  }

  /** Drop the stream the way a browser reports a lost connection. */
  fail(): void {
    this.onerror?.(new Event("error"));
  }
}

export interface TelemetryHarness {
  readonly client: TelemetryClient;
  readonly sources: FakeEventSource[];
  readonly fetch: ReturnType<typeof vi.fn>;
  /**
   * Push one frame of `type` onto the newest subscription's open stream, with
   * the id after the last one it was sent and that one as its base — what a
   * conforming server sends next.
   */
  readonly push: (type: string, members: Record<string, unknown>) => void;
  /** The views the page has subscribed to, in order. */
  readonly views: SubscriptionView[];
}

/** The epoch every subscription this harness answers is issued under. */
export const HARNESS_EPOCH = "0198a5b3-2c4d-4e60-8f01-00000000e90c";

type Responder = (url: URL, init?: RequestInit) => Response | Promise<Response>;

/** True for the run-list path the packages publish, whatever it is. */
export const isRunList = (url: URL): boolean =>
  url.pathname === API_V2_PATHS.runs;

/**
 * The runs a `?select=` names, or `undefined` for a page read.
 *
 * A selection and a page are two answers to different questions on one route, so
 * everything here that answers the run list has to tell them apart the way the
 * server does.
 */
export const selectedRuns = (url: URL): string[] | undefined => {
  const select = url.searchParams.get(API_V2_QUERY.select);
  return select === null ? undefined : select.split(",");
};

/**
 * The selection answer for a list, under the server's own rules: the rows for the
 * runs named, in the order the list serves them, the ones it could not find in
 * `missing`, and no cursor.
 */
export const selectionOf = (
  list: { runs: { run_id: string }[] },
  named: readonly string[],
): Record<string, unknown> => {
  const runs = list.runs.filter(({ run_id }) => named.includes(run_id));
  const missing = named.filter(
    (runId) => !runs.some(({ run_id }) => run_id === runId),
  );
  return {
    ...list,
    runs,
    next_cursor: undefined,
    ...(missing.length > 0 ? { missing } : {}),
  };
};

/**
 * True for a single run's detail path, whatever run it names — the run route itself
 * and nothing beneath it, so a route added under `/runs/<id>/` is not mistaken for
 * the detail read.
 */
export const isRunDetail = (url: URL): boolean =>
  url.pathname.startsWith(`${API_V2_PATHS.runs}/`) &&
  !url.pathname.slice(API_V2_PATHS.runs.length + 1).includes("/");

/** True for a run's timeline path, whatever run it names. */
export const isTimeline = (url: URL): boolean =>
  url.pathname.endsWith("/timeline");

/**
 * True for the whole-run scope of that path. It is a different payload rather than a
 * subset of the node one — each node reduced to its root and one bounded summary per
 * category — so a view that reads it is answered with it.
 */
export const isRunScopeTimeline = (url: URL): boolean =>
  isTimeline(url) && url.searchParams.get(API_V2_QUERY.scope) === "run";

/** True for a node's streamed timeline, whatever run it names. */
export const isNodeStream = (url: URL): boolean =>
  url.pathname.endsWith("/timeline/node-stream");

/**
 * The node stream's body over a node timeline: every row its spans list, once per
 * record and newest first, between the start and end lines the route writes.
 */
export function nodeStreamBody(timeline: {
  readonly spans: readonly {
    readonly id: string;
    readonly events: readonly {
      readonly id: string;
      readonly record_id?: string | null;
      readonly at: string;
      readonly journal_order?: number | null;
    }[];
  }[];
}): string {
  const rows = new Map<string, Record<string, unknown>>();
  for (const span of timeline.spans)
    for (const event of span.events) {
      const key = event.record_id ?? event.id;
      if (!rows.has(key)) rows.set(key, { ...event, span_id: span.id });
    }
  const order = (row: Record<string, unknown>) =>
    [Date.parse(String(row.at)), Number(row.journal_order ?? 0)] as const;
  const newest = [...rows.values()].sort((left, right) => {
    const [leftAt, leftOrder] = order(left);
    const [rightAt, rightOrder] = order(right);
    return rightAt - leftAt || rightOrder - leftOrder;
  });
  return [
    {
      kind: "start",
      total: newest.length,
      split: { heads_s: 0, fetch_s: 0, build_s: 0 },
    },
    ...(newest.length === 0 ? [] : [{ kind: "rows", rows: newest }]),
    { kind: "end" },
  ]
    .map((line) => `${JSON.stringify(line)}\n`)
    .join("");
}

/** True for one transcript's path, whatever run and conversation it names. */
export const isConversation = (url: URL): boolean =>
  url.pathname.includes("/conversations/");

/** True for a dispatch's judge conversation, which a node's event list reads. */
export const isJudgeConversation = (url: URL): boolean =>
  isConversation(url) && url.pathname.endsWith(".judge");

/**
 * The recorded run whose payloads stand in for the run a `/api/v2/runs/...` path
 * names. Two runs are recorded, and any other identifier — including one the app
 * asks for from a stale bookmark — is answered with the live run's shape, exactly
 * as a server that still holds that run would.
 */
export const fixtureRunFor = (url: URL): string =>
  url.pathname.split("/")[4] === HISTORY_RUN ? HISTORY_RUN : LIVE_RUN;

/**
 * The read API a browser would see: list, detail, timeline, one transcript, and the
 * SSE stream. Detail honours `include_conversations` exactly as the server does — it
 * serves the field empty rather than omitting it — so a client that opts out here is
 * opting out of the same payload it would opt out of in production.
 */
/** True for the grouped project listing. */
export const isProjectList = (url: URL): boolean =>
  url.pathname === API_V2_PATHS.projects;

/** The project a `/api/v2/projects/<id>` path names, decoded, or `undefined`. */
export const projectOf = (url: URL): string | undefined =>
  url.pathname.startsWith(`${API_V2_PATHS.projects}/`)
    ? decodeURIComponent(url.pathname.slice(API_V2_PATHS.projects.length + 1))
    : undefined;

/** The verb a `/api/v2/runs/<id>/<verb>` path names — `status`, `nodes/<id>/agents` — or `undefined`. */
export const verbOf = (url: URL): string | undefined => {
  const parts = url.pathname.split("/");
  return parts[3] === "runs" && parts.length > 5
    ? parts.slice(5).join("/")
    : undefined;
};

/**
 * The wrapped verbs, answered the way the server answers them over the two
 * recorded runs: the projects, the status of a run and the acting session's
 * unwatched runs.
 */
function verbResponder(url: URL): Response | undefined {
  if (isProjectList(url)) return Response.json(projectList);
  const project = projectOf(url);
  if (project !== undefined) {
    // The project's agents, or the group itself: `<id>/agents` names the union
    // over the group's runs, and the id alone names the group.
    const [id, verb] = project.split("/");
    const group = projectList.projects.find((g) => g.project === id);
    if (group === undefined)
      return Response.json(
        { error: { code: "project_not_found", message: "no such project" } },
        { status: 404 },
      );
    if (verb === "outputs")
      return Response.json({ project: id ?? "", outputs: [] });
    return verb === "agents"
      ? Response.json(projectAgents(id ?? ""))
      : Response.json({ ...projectList, ...group });
  }
  if (url.pathname === API_V2_PATHS.unwatched)
    return Response.json(unwatched());
  if (url.pathname === API_V2_PATHS.host)
    return Response.json({
      ...unwatched(),
      reported: undefined,
      unresolved: undefined,
      rendered: "host a-host\n  no live dispatches\n",
    });
  const verb = verbOf(url);
  const runId = fixtureRunFor(url);
  if (verb?.startsWith("nodes/") && verb.endsWith("/agents"))
    return Response.json(nodeAgents(runId, verb.split("/")[1] ?? ""));
  if (verb?.startsWith("artifacts/"))
    return Response.json(harnessTranscript(verb.slice("artifacts/".length)));
  switch (verb) {
    case "agents":
      return Response.json(runAgents(runId));
    case "status":
      return Response.json(runStatus(runId));
    case "results":
    case "goals":
      return Response.json({
        ...verbBody(runId),
        rendered: `${runId}  rendered ${verb}\n`,
      });
    case "transcript":
      return Response.json({
        ...verbBody(runId),
        node: url.searchParams.get("node"),
        rendered: `${runId}  transcript\n`,
      });
    case "telemetry":
      return Response.json({
        ...verbBody(runId),
        telemetry: { schema_version: 2, run_id: runId },
      });
    default:
      return undefined;
  }
}

export function defaultResponder(url: URL): Response {
  const verb = verbResponder(url);
  if (verb !== undefined) return verb;
  if (isRunList(url)) {
    const named = selectedRuns(url);
    return Response.json(
      named === undefined ? runList : selectionOf(runList, named),
    );
  }
  const runId = fixtureRunFor(url);
  if (isNodeStream(url))
    return new Response(nodeStreamBody(runTimeline(runId)), {
      headers: { "content-type": "application/x-ndjson" },
    });
  if (isTimeline(url))
    return Response.json(
      isRunScopeTimeline(url) ? runScopeTimeline(runId) : runTimeline(runId),
    );
  if (isConversation(url)) {
    const wanted = decodeURIComponent(url.pathname.split("/").at(-1) ?? "");
    if (wanted === LONG_SESSION) return Response.json(longConversation());
    const found = runDetail(runId).conversations.find(
      ({ conversation }) => conversation.id === wanted,
    );
    return found
      ? Response.json(found)
      : Response.json(
          {
            error: { code: "conversation_not_found", message: "no transcript" },
          },
          { status: 404 },
        );
  }
  const detail = runDetail(runId);
  return Response.json(
    url.searchParams.get(API_V2_QUERY.includeConversations) === "false"
      ? { ...detail, conversations: [] }
      : detail,
  );
}

/**
 * A sidebar row as the server trims one: the fields the sidebar renders, read
 * off the grouped listing's row for the same run.
 */
export function sidebarRowOf(run: {
  run_id: string;
  state: string;
  project?: string | null;
  project_name?: string | null;
  labels?: Record<string, string> | null;
  node_counts?: Record<string, number>;
  last_progress_at?: number | null;
  launch?: { started_at?: string } | null;
  /**
   * The launching session whose history the server holds, which no listing row
   * carries: a responder standing in for a recorded session adds it.
   */
  session?: unknown;
}): SidebarRow {
  const counts = run.node_counts ?? {};
  const count = (word: string) => counts[word] ?? 0;
  return {
    id: run.run_id,
    name: run.run_id,
    group:
      run.project === undefined || run.project === null
        ? null
        : {
            project: run.project,
            name: run.project_name ?? run.project,
            own: true,
          },
    kind: run.labels?.kind ?? null,
    state: run.state,
    nodes: {
      total: Object.values(counts).reduce((sum, value) => sum + value, 0),
      done: count("done"),
      failed: count("failed"),
      running: count("running"),
      waiting: count("waiting"),
    },
    updated_at: new Date((run.last_progress_at ?? 0) * 1000).toISOString(),
    ...(run.launch?.started_at === undefined
      ? {}
      : { started_at: run.launch.started_at }),
    session: sidebarRowSchema.shape.session.catch(null).parse(run.session),
    parent: run.labels?.parent ?? null,
    parent_node: null,
  };
}

/**
 * `POST /api/v2/subscriptions`, answered by composing what the same responder
 * serves on the read routes: the sidebar from the grouped listing, and the
 * visible view from the detail and timeline reads it names — so a test
 * that answers one of those differently is answered differently here too, and a
 * read it refuses refuses the subscription.
 */
async function subscriptionResponder(
  responder: Responder,
  body: unknown,
  next: () => number,
  views: SubscriptionView[],
): Promise<Response> {
  const parsed = z
    .object({ view: subscriptionViewSchema })
    .transform(({ view }) => view)
    .safeParse(body);
  if (!parsed.success)
    return Response.json(
      { error: { code: "invalid_subscription", message: "a malformed view" } },
      { status: 400 },
    );
  const view = parsed.data;
  views.push(view);
  const read = async (
    path: string,
    query: Record<string, string | undefined> = {},
  ) => {
    const url = new URL(path, window.location.origin);
    for (const [key, value] of Object.entries(query))
      if (value !== undefined) url.searchParams.set(key, value);
    return responder(url);
  };
  const projects = await read(API_V2_PATHS.projects);
  if (!projects.ok) return projects;
  const sidebar = projectListSchema
    .parse(await projects.json())
    .projects.flatMap((group) => group.runs.map(sidebarRowOf));
  const filter =
    "filter" in view && typeof view.filter === "string"
      ? { filter: view.filter }
      : {};
  let visible: Record<string, unknown> = { type: "sidebar" };
  if (view.type === "human-items") {
    visible = { type: "human-items", items: [], detail: null };
  } else if (view.type !== "sidebar") {
    const detail = await read(API_V2_PATHS.run(view.run_id), {
      [API_V2_QUERY.includeConversations]: "false",
      ...filter,
    });
    if (!detail.ok) return detail;
    visible = { ...view, detail: await detail.json() };
    delete visible.filter;
    if (view.type === "timeline") {
      const timeline = await read(API_V2_PATHS.timeline(view.run_id), {
        [API_V2_QUERY.scope]: view.scope,
        ...(view.scope === "node" ? { [API_V2_QUERY.node]: view.node } : {}),
        ...filter,
      });
      if (!timeline.ok) return timeline;
      visible.timeline = await timeline.json();
    }
  }
  const subscription = `${HARNESS_EPOCH.slice(0, 24)}${String(next()).padStart(12, "0")}`;
  return Response.json(
    {
      subscription,
      view,
      initial: {
        type: "snapshot",
        snapshot: { id: `${HARNESS_EPOCH}:${next()}`, sidebar, visible },
      },
    },
    { status: 201 },
  );
}

/** A real `TelemetryClient` wired to a doubled network and event stream. */
export function telemetryHarness(
  responder: Responder = defaultResponder,
): TelemetryHarness {
  const sources: FakeEventSource[] = [];
  const views: SubscriptionView[] = [];
  let sequence = 0;
  const next = () => ++sequence;
  const fetchDouble = vi.fn(
    async (input: URL | RequestInfo, init?: RequestInit) => {
      const url = new URL(String(input), window.location.origin);
      if (url.pathname === API_V2_PATHS.subscriptions)
        return subscriptionResponder(
          responder,
          JSON.parse(String(init?.body ?? "{}")),
          next,
          views,
        );
      if (url.pathname.startsWith(`${API_V2_PATHS.subscriptions}/`))
        return new Response(null, { status: 204 });
      return responder(url, init);
    },
  );
  const client = new TelemetryClient(window.location.origin, {
    // `typeof fetch` carries overloads and a `preconnect` property that no
    // double can implement and the client never reaches for; the harness only
    // has to answer the one call signature above.
    fetch: fetchDouble as unknown as typeof fetch,
    eventSource: (url) => {
      const source = new FakeEventSource(url);
      sources.push(source);
      // `EventSource` is a DOM class jsdom does not implement. What the client
      // uses of it is the listener/close surface `FakeEventSource` provides,
      // and the test drives that surface directly to deliver events.
      return source as unknown as EventSource;
    },
  });
  /** The last frame each stream was sent, which the next names as its base. */
  const bases = new Map<FakeEventSource, string>();
  const push = (type: string, members: Record<string, unknown>) => {
    const source = sources.at(-1);
    if (source === undefined) throw new Error("no stream is open to push to");
    const url = new URL(source.url, window.location.origin);
    const subscription = url.searchParams.get(API_V2_QUERY.subscription);
    const base = bases.get(source) ?? url.searchParams.get(API_V2_QUERY.after);
    const id = `${HARNESS_EPOCH}:${next()}`;
    bases.set(source, id);
    source.emit(type, { id, base, subscription, type, ...members }, id);
  };
  return { client, sources, fetch: fetchDouble, push, views };
}
