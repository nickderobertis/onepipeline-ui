import {
  API_V2_PATHS,
  API_V2_QUERY,
  API_V2_TIMELINE_SCOPES,
  type ArtifactContent,
  apiErrorSchema,
  artifactContentSchema,
  BUDGET_PATHS,
  budgetCountsSchema,
  budgetsRefreshedSchema,
  type CommitNodes,
  commitNodesSchema,
  type DagConversation,
  dagConversationSchema,
  type FileChangeContent,
  fileChangeContentSchema,
  type HostShutdownScope,
  HUMAN_ITEM_PATHS,
  type HumanItemBatchAnswer,
  type HumanItemBatchReceipt,
  type HumanItemDetail,
  type HumanItemFilter,
  type HumanItemList,
  type HumanItemReceipt,
  humanItemBatchReceiptSchema,
  humanItemDetailSchema,
  humanItemListSchema,
  humanItemReceiptSchema,
  LLMLINT_PATHS,
  type NodeBudgetsPage,
  type NodeBudgetsQuery,
  type NodeStreamLine,
  nodeBudgetsPageSchema,
  nodeStreamLineSchema,
  type ProjectAgents,
  type ProjectDetail,
  type ProjectList,
  type ProjectOutputs,
  projectAgentsSchema,
  projectDetailSchema,
  projectListSchema,
  projectOutputsSchema,
  type RenderedRoot,
  type RunAgents,
  type RunBudgets,
  type RunDetail,
  type RunList,
  type RunStatus,
  type RunTimeline,
  renderedRootSchema,
  runAgentsSchema,
  runBudgetsSchema,
  runDetailSchema,
  runListSchema,
  runStatusSchema,
  runTimelineSchema,
  type SessionLlmlint,
  type ShutdownReport,
  type SseEventName,
  type Stopped,
  type Subscribed,
  type SubscriptionView,
  sessionLlmlintSchema,
  shutdownReportSchema,
  sseEventDataSchema,
  sseEventNameSchema,
  stoppedSchema,
  subscribedSchema,
  type TimelineEventsPage,
  timelineEventsPageSchema,
  type Unsealed,
  type Unwatched,
  unsealedSchema,
  unwatchedSchema,
} from "@onepipeline-ui/dag-model";

import { READ_DEADLINE_MS, TelemetryDeadlineError } from "./deadline.js";
import { LiveView, type LiveViewOptions } from "./subscription.js";

export { READ_DEADLINE_MS, TelemetryDeadlineError } from "./deadline.js";
export type {
  LiveCause,
  LiveState,
  LiveViewOptions,
} from "./subscription.js";
export { LiveView } from "./subscription.js";

// llmlint: ignore-file[changed_behavior_has_e2e] client.e2e.test.ts crosses a real loopback HTTP
// boundary through the package export. Bun has no native browser EventSource implementation, so
// SSE is exercised at its public EventSource interface with real MessageEvents in index.test.ts;
// the injected factory is the browser boundary, not an internal client layer.

export class TelemetryClientError extends Error {
  constructor(
    message: string,
    readonly status?: number,
    readonly code?: string,
    options?: ErrorOptions,
  ) {
    super(message, options);
    this.name = "TelemetryClientError";
  }
}

/** What a proxy answers for a server that is not there. */
const GATEWAY_STATUSES: ReadonlySet<number> = new Set([502, 503, 504]);

/**
 * Whether a request failed because no server answered it: no response, or a proxy's
 * word that there was none behind it. An answer the server wrote is a refusal.
 */
function unreachable(error: unknown, late: boolean): boolean {
  if (!(error instanceof TelemetryClientError)) return false;
  if (error.code === "deadline") return late;
  if (error.code !== undefined) return false;
  return error.status === undefined || GATEWAY_STATUSES.has(error.status);
}

export interface TelemetryEvent {
  readonly id: string;
  readonly event: SseEventName;
  readonly data: RunList | Record<string, unknown>;
}

export interface TelemetrySubscription {
  close(): void;
}

export interface SubscribeOptions {
  readonly runId?: string;
  readonly after?: string;
  /**
   * Which events this connection is watching for, as a profile name or an inline
   * spec. A run whose only new records the filter excludes is not announced, so a
   * subscriber narrowed to decisions is not woken by every tool call.
   */
  readonly filter?: string;
  readonly onEvent: (event: TelemetryEvent) => void;
  readonly onError?: (error: unknown) => void;
}

/** How a shutdown is asked for. */
export interface ShutdownOptions {
  /**
   * How long, in whole seconds, a dispatch has to end itself once asked. Omitted,
   * the engine's own default (`SHUTDOWN_DEFAULT_GRACE_SECONDS`); `0` is the
   * engine's force path.
   */
  readonly grace?: number;
  /**
   * Skip the interrupt and the wait and go straight to the teardown: whatever a
   * worker had not committed is lost.
   */
  readonly force?: boolean;
}

type EventSourceFactory = (url: string) => EventSource;
type Fetch = (
  input: RequestInfo | URL,
  init?: RequestInit,
) => Promise<Response>;

export interface RunDetailOptions {
  /** Omit to accept the server default (`true`). */
  readonly includeConversations?: boolean;
  /**
   * Which events this reading carries: a built-in profile (`planner`, `monitor`),
   * one the run's own launch config defined, or an inline spec.
   *
   * A `string` rather than the built-in union, deliberately: a run may answer to
   * a name this client has never heard of, and refusing to send one would make
   * the browser the only reader that cannot use a profile its own run defined.
   */
  readonly filter?: string;
}

export interface TelemetryClientOptions {
  readonly fetch?: Fetch;
  readonly eventSource?: EventSourceFactory;
}

/** One page of a run's timeline rows, as `GET .../timeline/events` takes it. */
export interface TimelineEventsQuery {
  /** The node whose rows; absent for the run-level records. */
  readonly node?: string;
  /** The one span whose rows, answered with that span's whole fields. */
  readonly span?: string;
  readonly cursor?: string;
  /** RFC 3339, inclusive: a stretch of the plot not yet held. */
  readonly from?: string;
  readonly to?: string;
  readonly filter?: string;
  readonly limit?: number;
  /** `run` reads the Overall spans a span came from, `node` a node's own timeline. */
  readonly scope?: "run" | "node";
}

// Owned by `RUNS_PAGE_LIMIT` in the crate's src/contract.rs; sending it explicitly
// keeps continuation pages the same size as the first. TypeScript cannot read a Rust
// constant, so this line is a copy, and the copy is gated: `tests/contract.rs`'s
// `the_browser_clients_copy_of_the_page_bound_matches_this_one` reads this file and
// fails when the two numbers disagree, whichever side moved.
const RUNS_PAGE_LIMIT = 50;

export class TelemetryClient {
  readonly #baseUrl: URL;
  readonly #fetch: Fetch;
  readonly #eventSource?: EventSourceFactory;

  constructor(baseUrl: string | URL, options: TelemetryClientOptions = {}) {
    this.#baseUrl = new URL(baseUrl);
    this.#fetch = options.fetch ?? globalThis.fetch;
    this.#eventSource = options.eventSource;
  }

  async listRuns(
    includeSettled = false,
    cursor?: string,
    limit = RUNS_PAGE_LIMIT,
  ): Promise<RunList> {
    const url = this.#url(API_V2_PATHS.runs);
    url.searchParams.set(API_V2_QUERY.includeSettled, String(includeSettled));
    url.searchParams.set(API_V2_QUERY.limit, String(limit));
    if (cursor !== undefined) url.searchParams.set(API_V2_QUERY.cursor, cursor);
    return this.#request(url, runListSchema.parse);
  }

  /**
   * The rows for exactly the runs named, in the order the list serves them.
   *
   * What it is for: an invalidation names the run that moved, and refreshing that
   * one row must cost one row — so a live view never has to refetch the first page
   * and throw away the pages a reader scrolled to.
   *
   * It is a selection rather than a page, so nothing paging is sent with it: the
   * server refuses `include_settled`, `limit` and `cursor` beside it, answers no
   * cursor, and names the runs it could not find in `missing` rather than failing.
   * A comma separates the ids and needs no escaping — a run id on this wire is a
   * bare name — which is exactly why one carrying a comma is refused here rather
   * than being sent as two.
   */
  async selectRuns(runIds: readonly string[]): Promise<RunList> {
    if (runIds.length === 0)
      throw new TelemetryClientError("Invalid selection");
    for (const runId of runIds) {
      requireOpaqueId(runId, "run ID");
      if (runId.includes(",")) throw new TelemetryClientError("Invalid run ID");
    }
    const url = this.#url(API_V2_PATHS.runs);
    url.searchParams.set(API_V2_QUERY.select, runIds.join(","));
    return this.#request(url, runListSchema.parse);
  }

  /**
   * One run's detail.
   *
   * `includeConversations: false` asks the server for no transcripts, which it
   * serves as an empty `conversations` array. Prefer it alongside {@link getTimeline}
   * for a live view: transcripts dominate the payload and are refetched on every
   * invalidation, while a single conversation stays reachable via
   * {@link getConversation}.
   */
  async getRun(
    runId: string,
    options: RunDetailOptions = {},
  ): Promise<RunDetail> {
    requireOpaqueId(runId, "run ID");
    const url = this.#url(API_V2_PATHS.run(runId));
    if (options.includeConversations !== undefined) {
      url.searchParams.set(
        API_V2_QUERY.includeConversations,
        String(options.includeConversations),
      );
    }
    if (options.filter !== undefined) {
      url.searchParams.set(API_V2_QUERY.filter, options.filter);
    }
    return this.#request(url, runDetailSchema.parse);
  }

  /**
   * One node's timeline, or the run-level timeline when nodeId is omitted.
   *
   * `filter` narrows the events the served spans carry; the spans themselves,
   * their bounds and their statuses are what the run recorded either way.
   */
  async getTimeline(
    runId: string,
    nodeId?: string,
    filter?: string,
  ): Promise<RunTimeline> {
    requireOpaqueId(runId, "run ID");
    const url = this.#url(API_V2_PATHS.timeline(runId));
    if (filter !== undefined) url.searchParams.set(API_V2_QUERY.filter, filter);
    // The scope is always stated, and a node scope always names its node: the two
    // are one query the contract refuses to read half of.
    if (nodeId === undefined) {
      url.searchParams.set(API_V2_QUERY.scope, API_V2_TIMELINE_SCOPES.run);
    } else {
      url.searchParams.set(API_V2_QUERY.scope, API_V2_TIMELINE_SCOPES.node);
      url.searchParams.set(API_V2_QUERY.node, nodeId);
    }
    return this.#request(url, runTimelineSchema.parse);
  }

  async getConversation(
    runId: string,
    conversationId: string,
  ): Promise<DagConversation> {
    requireOpaqueId(runId, "run ID");
    requireOpaqueId(conversationId, "conversation ID");
    return this.#request(
      this.#url(API_V2_PATHS.conversation(runId, conversationId)),
      dagConversationSchema.parse,
    );
  }

  // llmlint: ignore[code_lands_in_the_domain_that_owns_it] this repository keeps every read-API record's parser in `@onepipeline-ui/dag-model` and every route call in `@onepipeline-ui/telemetry-client` — `docs/dag-ui.md` holds the app to declaring no schema or API path of its own — and this is one more route of the runs, read over the one private `#request` that validates an answer.
  /** One change a turn made to its files, its diff included. */
  async getFileChange(
    runId: string,
    changeId: string,
  ): Promise<FileChangeContent> {
    requireOpaqueId(runId, "run ID");
    requireOpaqueId(changeId, "file change ID");
    return this.#request(
      this.#url(API_V2_PATHS.fileChange(runId, changeId)),
      fileChangeContentSchema.parse,
    );
  }

  async getArtifact(
    runId: string,
    artifactId: string,
  ): Promise<ArtifactContent> {
    requireOpaqueId(runId, "run ID");
    requireOpaqueId(artifactId, "artifact ID");
    return this.#request(
      this.#url(API_V2_PATHS.artifact(runId, artifactId)),
      artifactContentSchema.parse,
    );
  }

  /**
   * One page of rows a span lists beyond what its payload holds, newest page first;
   * the next page by `next_cursor`. The client's one deadline applies.
   */
  async getTimelineEvents(
    runId: string,
    query: TimelineEventsQuery,
  ): Promise<TimelineEventsPage> {
    requireOpaqueId(runId, "run ID");
    if (query.node !== undefined) requireOpaqueId(query.node, "node ID");
    const url = this.#url(API_V2_PATHS.timelineEvents(runId));
    url.searchParams.set(
      API_V2_QUERY.scope,
      query.scope === "node" && query.node !== undefined
        ? API_V2_TIMELINE_SCOPES.node
        : API_V2_TIMELINE_SCOPES.run,
    );
    for (const [key, value] of [
      [API_V2_QUERY.node, query.node],
      [API_V2_QUERY.span, query.span],
      [API_V2_QUERY.cursor, query.cursor],
      [API_V2_QUERY.from, query.from],
      [API_V2_QUERY.to, query.to],
      [API_V2_QUERY.filter, query.filter],
      [
        API_V2_QUERY.limit,
        query.limit === undefined ? undefined : String(query.limit),
      ],
    ] as const)
      if (value !== undefined) url.searchParams.set(key, value);
    return this.#request(
      url,
      timelineEventsPageSchema.parse,
      undefined,
      "This page of the run's history",
    );
  }

  subscribe(options: SubscribeOptions): TelemetrySubscription {
    if (options.runId !== undefined) requireOpaqueId(options.runId, "run ID");
    if (options.after !== undefined) requireOpaqueId(options.after, "cursor");
    const url = this.#url(API_V2_PATHS.events);
    if (options.runId !== undefined)
      url.searchParams.set(API_V2_QUERY.runId, options.runId);
    if (options.after !== undefined)
      url.searchParams.set(API_V2_QUERY.after, options.after);
    if (options.filter !== undefined)
      url.searchParams.set(API_V2_QUERY.filter, options.filter);
    const source = this.#open(url);
    for (const eventName of sseEventNameSchema.options) {
      source.addEventListener(eventName, (rawEvent) => {
        try {
          // DOM's EventListener callback erases the MessageEvent subtype even though
          // EventSource listeners for named server events always receive one.
          const event = rawEvent as MessageEvent<string>;
          const decoded: unknown = JSON.parse(event.data);
          const data =
            eventName === "snapshot"
              ? runListSchema.parse(decoded)
              : sseEventDataSchema.parse(decoded);
          options.onEvent({
            id: event.lastEventId,
            event: eventName,
            data,
          });
        } catch (error) {
          options.onError?.(error);
        }
      });
    }
    source.onerror = (error) => options.onError?.(error);
    return { close: () => source.close() };
  }

  /**
   * Subscribe to the sidebar and one visible run view, kept current by what the
   * server pushes (`docs/contract.md`, "Subscriptions"). The returned view is
   * changed in place when the tab moves to another view, and closed when it
   * shows none.
   */
  live(options: LiveViewOptions): LiveView {
    return new LiveView(
      {
        subscribe: (body) => this.createSubscription(body),
        retire: (subscription, keepalive) =>
          this.retireSubscription(subscription, keepalive),
        open: (url) => this.#open(url),
        url: (path) => this.#url(path),
        parseSubscribed: (answer) => subscribedSchema.parse(answer),
        unreachable,
      },
      options,
    );
  }

  /** `POST /api/v2/subscriptions`: the subscription and its initial state. */
  /**
   * Every row of one node's own timeline, through `GET .../timeline/node-stream`:
   * each line of its newline-delimited body parsed as it arrives and yielded, the
   * `start` line first and the last `rows` line last. No deadline applies — the
   * body is read as it streams, which `signal` can end — and a body that ends
   * without its `end` line, or with an `error` line, throws.
   */
  async *streamNodeTimeline(
    runId: string,
    nodeId: string,
    signal?: AbortSignal,
  ): AsyncGenerator<Exclude<NodeStreamLine, { kind: "end" | "error" }>> {
    requireOpaqueId(runId, "run ID");
    requireOpaqueId(nodeId, "node ID");
    const url = this.#url(API_V2_PATHS.timelineNodeStream(runId));
    url.searchParams.set(API_V2_QUERY.scope, API_V2_TIMELINE_SCOPES.node);
    url.searchParams.set(API_V2_QUERY.node, nodeId);
    let response: Response;
    try {
      response = await this.#fetch(url, signal === undefined ? {} : { signal });
    } catch (error) {
      throw new TelemetryClientError(
        "Telemetry request failed",
        undefined,
        undefined,
        { cause: error },
      );
    }
    if (!response.ok || response.body === null) {
      const value: unknown = await response.json().catch(() => undefined);
      const parsed = apiErrorSchema.safeParse(value);
      throw new TelemetryClientError(
        parsed.success
          ? parsed.data.error.message
          : `Telemetry request failed with status ${response.status}`,
        response.status,
        parsed.success ? parsed.data.error.code : undefined,
      );
    }
    const reader = response.body
      .pipeThrough(new TextDecoderStream())
      .getReader();
    const lineOf = (text: string): NodeStreamLine => {
      try {
        return nodeStreamLineSchema.parse(JSON.parse(text));
      } catch (error) {
        throw new TelemetryClientError(
          "Telemetry response failed contract validation",
          response.status,
          undefined,
          { cause: error },
        );
      }
    };
    let buffered = "";
    try {
      for (;;) {
        let read: ReadableStreamReadResult<string>;
        try {
          read = await reader.read();
        } catch (error) {
          throw new TelemetryClientError(
            "The node's timeline was cut off",
            response.status,
            undefined,
            { cause: error },
          );
        }
        if (read.done) break;
        buffered += read.value;
        for (
          let newline = buffered.indexOf("\n");
          newline >= 0;
          newline = buffered.indexOf("\n")
        ) {
          const text = buffered.slice(0, newline);
          buffered = buffered.slice(newline + 1);
          if (text === "") continue;
          const line = lineOf(text);
          if (line.kind === "end") {
            // Read on to the body's own close rather than cancel it below: the end
            // line can arrive before the response's last bytes, and cancelling then
            // aborts a response the server sent whole.
            await drained(reader);
            return;
          }
          if (line.kind === "error")
            throw new TelemetryClientError(
              line.message,
              response.status,
              "node_stream_failed",
            );
          yield line;
        }
      }
    } finally {
      // A reader that stopped early leaves nothing of the body held open.
      await reader.cancel().catch(() => undefined);
    }
    throw new TelemetryClientError(
      "The node's timeline ended before its last line",
      response.status,
      "node_stream_cut_off",
    );
  }

  async createSubscription(body: {
    readonly view: SubscriptionView;
    readonly replaces?: string;
    readonly resume?: string;
  }): Promise<Subscribed> {
    return this.#request(
      this.#url(API_V2_PATHS.subscriptions),
      subscribedSchema.parse,
      json("POST", body),
      // What a person is waiting on: a run's history, or the page's own listing.
      body.view.type === "sidebar" || body.view.type === "human-items"
        ? "The read of this page"
        : "The read of this run's history",
    );
  }

  /** `DELETE /api/v2/subscriptions/{subscription}`: idempotent. */
  async retireSubscription(
    subscription: string,
    keepalive = false,
  ): Promise<void> {
    requireOpaqueId(subscription, "subscription ID");
    let response: Response;
    try {
      response = await this.#fetch(
        this.#url(API_V2_PATHS.subscription(subscription)),
        { method: "DELETE", ...(keepalive ? { keepalive } : {}) },
      );
    } catch (error) {
      throw new TelemetryClientError(
        "Telemetry request failed",
        undefined,
        undefined,
        { cause: error },
      );
    }
    if (!response.ok && response.status !== 204)
      throw new TelemetryClientError(
        `Retiring a subscription failed with status ${response.status}`,
        response.status,
      );
  }

  /**
   * The grouped listing: every project the root holds, newest activity first,
   * each with its runs newest first — the SDK's own order, never recomputed.
   */
  async listProjects(): Promise<ProjectList> {
    return this.#request(
      this.#url(API_V2_PATHS.projects),
      projectListSchema.parse,
    );
  }

  /**
   * One project's group. The `(no project)` group has no id and so no route of
   * its own; a reader of it takes it off {@link listProjects}.
   */
  async getProject(projectId: string): Promise<ProjectDetail> {
    requireOpaqueId(projectId, "project ID");
    return this.#request(
      this.#url(API_V2_PATHS.project(projectId)),
      projectDetailSchema.parse,
    );
  }

  /**
   * A plan's registered outputs, as the engine lists them. Each call is one
   * read of the plan store, so a page calls it when it opens and when the
   * person refreshes it — never on a live update.
   */
  async getProjectOutputs(projectId: string): Promise<ProjectOutputs> {
    requireOpaqueId(projectId, "project ID");
    return this.#request(
      this.#url(API_V2_PATHS.projectOutputs(projectId)),
      projectOutputsSchema.parse,
    );
  }

  /**
   * Stop the run as the acting session. A run another session owns is refused
   * `409 not_owner` naming the owner unless `force` is set, in which case the
   * stop is journalled forced with the owner it overrode.
   */
  async stop(runId: string, force = false): Promise<Stopped> {
    requireOpaqueId(runId, "run ID");
    return this.#request(
      this.#url(API_V2_PATHS.stop(runId)),
      stoppedSchema.parse,
      json("POST", { force }),
    );
  }

  // llmlint: ignore-block[code_lands_in_the_domain_that_owns_it] this repository keeps every read-API record's parser in `@onepipeline-ui/dag-model` and every route call in `@onepipeline-ui/telemetry-client` — `docs/dag-ui.md` holds the app to declaring no schema or API path of its own — and a sealed node's shape, its counts, the server's settings and the unseal route's answer are fields and an answer of the run and node records already parsed here; a confidentiality package of its own would be the only read-API domain split out of that layout.
  /**
   * A sealed node's whole conversation, unsealed with its domain's `key`. The key
   * travels in this request's body and in no other request, URL or header; a key
   * the domain refuses rejects with the server's `refused`.
   */
  // llmlint: ignore-block[secrets_stay_server_side] the task's design: the person who holds a confidentiality domain's key enters it in this view, which keeps it in this origin's storage keyed by domain beside when it was stored and sends it only in the body of the unseal route's request, so every node of the domain opens for them until it is forgotten or outlives the server's `domain_key_ttl_days`; the server never stores it, and no agent reads this view. This method is that one request.
  async unseal(runId: string, nodeId: string, key: string): Promise<Unsealed> {
    requireOpaqueId(runId, "run ID");
    requireOpaqueId(nodeId, "node ID");
    return this.#request(
      this.#url(API_V2_PATHS.unsealed(runId, nodeId)),
      unsealedSchema.parse,
      json("POST", { key }),
    );
  }
  // llmlint: ignore-end[secrets_stay_server_side]
  // llmlint: ignore-end[code_lands_in_the_domain_that_owns_it]

  // llmlint: ignore-block[code_lands_in_the_domain_that_owns_it] this repository keeps every read-API record's parser in `@onepipeline-ui/dag-model` and every route call in `@onepipeline-ui/telemetry-client` — the runs, host, agents and subscription records live here the same way, and `docs/dag-ui.md` holds the app to declaring no schema or API path of its own — and the plan names these two packages as the ones this change touches. A human-item package of its own would be the only API domain split out of that layout.
  /**
   * The host-wide action items the server's session owns, in the engine's order.
   *
   * Every selector is the engine's `HumanItemFilter` on the wire's vocabulary —
   * `priority` is `urgent`, never the label Critical — and an omitted one is not
   * sent, so an omitted `state` is the engine's default of open items.
   */
  async listHumanItems(filter: HumanItemFilter = {}): Promise<HumanItemList> {
    const url = this.#url(HUMAN_ITEM_PATHS.list);
    for (const [name, value] of Object.entries(filter))
      if (value !== undefined && value !== null)
        url.searchParams.set(name, String(value));
    return this.#request(url, humanItemListSchema.parse);
  }

  /** One action item and every step it blocks. */
  async getHumanItem(id: string): Promise<HumanItemDetail> {
    requireOpaqueId(id, "human-item ID");
    return this.#request(
      this.#url(HUMAN_ITEM_PATHS.item(id)),
      humanItemDetailSchema.parse,
    );
  }

  /**
   * Answer an open question with a choice's id, the person's words, or both
   * (a string is words alone); the engine's receipt, or its refusal.
   */
  async answerHumanItem(
    id: string,
    answer: string | Omit<HumanItemBatchAnswer, "id">,
  ): Promise<HumanItemReceipt> {
    requireOpaqueId(id, "human-item ID");
    return this.#request(
      this.#url(HUMAN_ITEM_PATHS.answer(id)),
      humanItemReceiptSchema.parse,
      json("POST", typeof answer === "string" ? { text: answer } : answer),
    );
  }

  /**
   * Answer several open questions as one batch. A well-formed batch is the
   * engine's receipt even when it refused every entry; only a malformed batch
   * or the server's own failure rejects.
   */
  async answerHumanItems(
    answers: readonly HumanItemBatchAnswer[],
  ): Promise<HumanItemBatchReceipt> {
    return this.#request(
      this.#url(HUMAN_ITEM_PATHS.answers),
      humanItemBatchReceiptSchema.parse,
      json("POST", { answers }),
    );
  }

  /**
   * Complete an open task. A design review completes the same way: the engine
   * uses the approval reference the task stored when it was raised.
   */
  async completeHumanItem(id: string): Promise<HumanItemReceipt> {
    requireOpaqueId(id, "human-item ID");
    return this.#request(
      this.#url(HUMAN_ITEM_PATHS.complete(id)),
      humanItemReceiptSchema.parse,
      json("POST", {}),
    );
  }

  /** Dismiss an open item; a blank or omitted reason is none. */
  async dismissHumanItem(
    id: string,
    reason?: string,
  ): Promise<HumanItemReceipt> {
    requireOpaqueId(id, "human-item ID");
    return this.#request(
      this.#url(HUMAN_ITEM_PATHS.dismiss(id)),
      humanItemReceiptSchema.parse,
      json("POST", reason?.trim() ? { reason } : {}),
    );
  }

  /**
   * Reopen a completed or dismissed item, taking its resolution back. A design
   * review's approval is taken back by its adapter's undo first; whether a reopen
   * would be accepted, and why not, is every view's `reopen`.
   */
  async reopenHumanItem(id: string): Promise<HumanItemReceipt> {
    requireOpaqueId(id, "human-item ID");
    return this.#request(
      this.#url(HUMAN_ITEM_PATHS.reopen(id)),
      humanItemReceiptSchema.parse,
      json("POST", {}),
    );
  }

  /**
   * Say something after the fact on a resolved item: a completed item's comment,
   * or a dismissed item's reason. Blank text is the engine's refusal.
   */
  async noteHumanItem(id: string, text: string): Promise<HumanItemReceipt> {
    requireOpaqueId(id, "human-item ID");
    return this.#request(
      this.#url(HUMAN_ITEM_PATHS.note(id)),
      humanItemReceiptSchema.parse,
      json("POST", { text }),
    );
  }
  // llmlint: ignore-end[code_lands_in_the_domain_that_owns_it]

  /** Shut down the entire host and read its report, including incomplete teardown. */
  async shutdown(
    scope: HostShutdownScope,
    options: ShutdownOptions = {},
  ): Promise<ShutdownReport> {
    return this.#request(
      this.#url(API_V2_PATHS.shutdown),
      shutdownReportSchema.parse,
      json("POST", { scope, ...shutdownBody(options) }),
    );
  }

  /** The runs the acting session owns that nothing is watching. */
  async unwatched(): Promise<Unwatched> {
    return this.#request(
      this.#url(API_V2_PATHS.unwatched),
      unwatchedSchema.parse,
    );
  }

  /** Every live dispatch on the host, as `onepipeline host` prints it. */
  async host(): Promise<RenderedRoot> {
    return this.#request(
      this.#url(API_V2_PATHS.host),
      renderedRootSchema.parse,
    );
  }

  async getStatus(runId: string): Promise<RunStatus> {
    requireOpaqueId(runId, "run ID");
    return this.#request(
      this.#url(API_V2_PATHS.status(runId)),
      runStatusSchema.parse,
    );
  }

  /**
   * Every oneharness session the run's launches wrote, off the run's own
   * pointer file. A run with no pointer file is an empty list.
   */
  async getAgents(runId: string): Promise<RunAgents> {
    requireOpaqueId(runId, "run ID");
    return this.#request(
      this.#url(API_V2_PATHS.agents(runId)),
      runAgentsSchema.parse,
    );
  }

  /** The sessions one node's dispatches wrote; a node that dispatched nothing is an empty list. */
  async getNodeAgents(runId: string, nodeId: string): Promise<RunAgents> {
    requireOpaqueId(runId, "run ID");
    requireOpaqueId(nodeId, "node ID");
    return this.#request(
      this.#url(API_V2_PATHS.nodeAgents(runId, nodeId)),
      runAgentsSchema.parse,
    );
  }

  // llmlint: ignore-block[code_lands_in_the_domain_that_owns_it] this client is where the app's every read-API request is made, the runs', channels', agents' and human items' alike, over the one private `#request` that validates an answer.
  /** What each node's change did to its repository's budgets; never in a run's detail. */
  async getRunBudgets(runId: string): Promise<RunBudgets> {
    requireOpaqueId(runId, "run ID");
    return this.#request(
      this.#url(BUDGET_PATHS.run(runId)),
      runBudgetsSchema.parse,
    );
  }

  /** One page of what one node's change did to its repository's budgets. */
  async getNodeBudgets(
    runId: string,
    nodeId: string,
    query: NodeBudgetsQuery = {},
  ): Promise<NodeBudgetsPage> {
    requireOpaqueId(runId, "run ID");
    requireOpaqueId(nodeId, "node ID");
    const url = this.#url(BUDGET_PATHS.node(runId, nodeId));
    for (const state of query.state ?? [])
      url.searchParams.append("state", state);
    if (query.search) url.searchParams.set("search", query.search);
    if (query.sort !== undefined) url.searchParams.set("sort", query.sort);
    if (query.cursor !== undefined)
      url.searchParams.set("cursor", query.cursor);
    if (query.limit !== undefined)
      url.searchParams.set("limit", String(query.limit));
    return this.#request(url, nodeBudgetsPageSchema.parse);
  }

  /**
   * Look for newer results of these repositories, and say which had any: the one
   * budget request that may reach a host.
   */
  async refreshBudgets(units: readonly string[]): Promise<readonly string[]> {
    const { changed } = await this.#request(
      this.#url(BUDGET_PATHS.refresh),
      budgetsRefreshedSchema.parse,
      json("POST", { units }),
    );
    return changed;
  }

  /**
   * How many budgets are worse and not yet fixed, over every repository the
   * mounted API answers for. It is the Budgets page's own first question, so
   * whichever asks first readies the other's answer.
   */
  async countOpenRegressions(since: string): Promise<number> {
    const url = this.#url(BUDGET_PATHS.list);
    for (const [key, value] of Object.entries({
      state: "worse",
      sort: "change",
      since,
      limit: "12",
    }))
      url.searchParams.set(key, value);
    return (await this.#request(url, budgetCountsSchema.parse)).totals.worse;
  }

  /** Which runs' nodes landed these commits; one no run here landed is left out. */
  async getCommitNodes(shas: readonly string[]): Promise<CommitNodes> {
    const url = this.#url(BUDGET_PATHS.commitNodes);
    for (const sha of shas) url.searchParams.append("sha", sha);
    return this.#request(url, commitNodesSchema.parse);
  }

  /** The llmlint run `session`, a oneharness session of `runId`, was a judge of. */
  async getSessionLlmlint(
    runId: string,
    session: string,
  ): Promise<SessionLlmlint> {
    requireOpaqueId(runId, "run ID");
    const url = this.#url(LLMLINT_PATHS.session(runId));
    url.searchParams.set("session", session);
    return this.#request(url, sessionLlmlintSchema.parse);
  }
  // llmlint: ignore-end[code_lands_in_the_domain_that_owns_it]

  /** The union over a project's runs, under the same id {@link getProject} takes. */
  async getProjectAgents(projectId: string): Promise<ProjectAgents> {
    requireOpaqueId(projectId, "project ID");
    return this.#request(
      this.#url(API_V2_PATHS.projectAgents(projectId)),
      projectAgentsSchema.parse,
    );
  }

  #url(path: string): URL {
    return new URL(path, this.#baseUrl);
  }

  #open(url: URL): EventSource {
    const create =
      this.#eventSource ??
      ((sourceUrl: string) => {
        if (typeof EventSource === "undefined") {
          throw new TelemetryClientError(
            "EventSource is unavailable; provide an eventSource factory",
          );
        }
        return new EventSource(sourceUrl);
      });
    return create(url.toString());
  }

  async #request<T>(
    url: URL,
    parse: (value: unknown) => T,
    init?: RequestInit,
    /** What the read is called when it misses the client's deadline; none has none. */
    deadline?: string,
  ): Promise<T> {
    const controller =
      deadline === undefined ? undefined : new AbortController();
    const timer =
      controller === undefined
        ? undefined
        : setTimeout(() => controller.abort(), READ_DEADLINE_MS);
    try {
      return await this.#answered(url, parse, {
        ...init,
        ...(controller === undefined ? {} : { signal: controller.signal }),
      });
    } catch (error) {
      if (controller?.signal.aborted === true && deadline !== undefined)
        throw new TelemetryClientError(
          new TelemetryDeadlineError(deadline).message,
          undefined,
          "deadline",
          { cause: error },
        );
      throw error;
    } finally {
      if (timer !== undefined) clearTimeout(timer);
    }
  }

  async #answered<T>(
    url: URL,
    parse: (value: unknown) => T,
    init: RequestInit,
  ): Promise<T> {
    let response: Response;
    try {
      response = await this.#fetch(url, init);
    } catch (error) {
      throw new TelemetryClientError(
        "Telemetry request failed",
        undefined,
        undefined,
        {
          cause: error,
        },
      );
    }
    const value: unknown = await response.json().catch((error: unknown) => {
      // A proxy's failure page is no JSON, and what it says is its status.
      if (!response.ok)
        throw new TelemetryClientError(
          `Telemetry request failed with status ${response.status}`,
          response.status,
          undefined,
          { cause: error },
        );
      throw new TelemetryClientError(
        "Telemetry server returned invalid JSON",
        response.status,
        undefined,
        { cause: error },
      );
    });
    if (!response.ok) {
      const parsed = apiErrorSchema.safeParse(value);
      throw new TelemetryClientError(
        parsed.success
          ? parsed.data.error.message
          : `Telemetry request failed with status ${response.status}`,
        response.status,
        parsed.success ? parsed.data.error.code : undefined,
      );
    }
    try {
      return parse(value);
    } catch (error) {
      throw new TelemetryClientError(
        "Telemetry response failed contract validation",
        response.status,
        undefined,
        { cause: error },
      );
    }
  }
}

/**
 * The body a shutdown sends: the grace when one was chosen, in whole seconds as
 * the route takes it, and the force exactly as given. An omitted grace is the
 * engine's own default.
 */
function shutdownBody(options: ShutdownOptions): {
  grace?: number;
  force: boolean;
} {
  const { grace, force = false } = options;
  if (grace === undefined) return { force };
  if (!Number.isSafeInteger(grace) || grace < 0)
    throw new TelemetryClientError("Invalid grace: whole seconds, 0 or more");
  return { grace, force };
}

/** A JSON request body with the header that says so. */
function json(method: string, body: unknown): RequestInit {
  return {
    method,
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  };
}

function requireOpaqueId(value: string, label: string): void {
  const hasControlCharacter = [...value].some(
    (character) => character.charCodeAt(0) < 32,
  );
  if (value.length === 0 || hasControlCharacter || /[/?#]/u.test(value)) {
    throw new TelemetryClientError(`Invalid ${label}`);
  }
}

/**
 * Read a body on to its close, keeping nothing: what a reader does once it holds
 * the last line it needs, so the response completes rather than being aborted.
 * A failure this late loses nothing the reader asked for, so it is not raised.
 */
async function drained(
  reader: ReadableStreamDefaultReader<string>,
): Promise<void> {
  try {
    while (!(await reader.read()).done);
  } catch {
    // Every line before the end line was already read and handed on.
  }
}
