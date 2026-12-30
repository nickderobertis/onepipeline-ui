// llmlint: ignore-file[changed_behavior_has_e2e] every path a conforming server reaches is driven against the real `onepipeline-api serve` by apps/dag-ui-e2e/dag-ui-live-updates.spec.ts in a real browser: the opening snapshot, row and patch frames applied in order, a view replaced and retired, a dropped stream resumed from its last frame, a restarted server recovered through `resume` and its reset, and a page's unload retiring it. What is left are the refusals — a frame, reset, response or patched payload that breaks the contract — which only a broken peer produces and the real server, which validates what it serves, cannot be made to; they are proven at the client's `EventSource` and `fetch` boundary in subscription.test.ts, the boundary this package already takes as injectable because Node ships no `EventSource`.
import {
  API_V2_PATHS,
  API_V2_QUERY,
  applyPatch,
  humanItemsVisibleSchema,
  liveRunDetailSchema,
  type ResetFrame,
  runTimelineSchema,
  type SidebarRow,
  SUBSCRIPTION_FRAME_TYPES,
  type Subscribed,
  type SubscriptionFrame,
  type SubscriptionSnapshot,
  type SubscriptionView,
  subscriptionFrameSchema,
  type VisibleState,
} from "@onepipeline-ui/dag-model";
import { READ_DEADLINE_MS, TelemetryDeadlineError } from "./deadline.js";

/**
 * What a tab holds of the server: the sidebar's rows and the one visible view,
 * as of the frame `applied` names.
 */
export interface LiveState {
  /** Absent until the rows arrive: a run view's come as its stream's first frame. */
  readonly sidebar: readonly SidebarRow[] | undefined;
  readonly visible: VisibleState;
  /** The id of the snapshot or frame this state is as of. */
  readonly applied: string;
}

/** Why a state was handed over. */
export type LiveCause =
  | { readonly kind: "snapshot" }
  | { readonly kind: "frame"; readonly frame: SubscriptionFrame }
  | { readonly kind: "reset"; readonly reason: ResetFrame["reason"] };

export interface LiveViewOptions {
  readonly view: SubscriptionView;
  /** Every state the tab moves to, in order. */
  readonly onState: (state: LiveState, cause: LiveCause) => void;
  /**
   * A protocol error — a frame or patch this client cannot apply — after which
   * nothing more is applied, or a failure to subscribe at all.
   */
  readonly onError?: (error: Error) => void;
  /**
   * The server was lost: once for an outage, however many attempts it takes to get
   * it back. The view keeps trying until it is reached or paused.
   */
  readonly onDisconnected?: () => void;
  /** The stream is connected again after a loss. */
  readonly onConnected?: () => void;
  /**
   * The server is already lost, as a view this one takes over from found: a creation
   * that cannot reach it is tried again rather than an error.
   */
  readonly disconnected?: boolean;
  /** Start with the stream closed, until `resume`: the state is still answered. */
  readonly paused?: boolean;
  /**
   * The creation's answer a caller already holds for this view: taken as this
   * subscription's, in place of creating one. Read through the contract's own parser,
   * so a first screen drawn from it is refused here if it was not a valid answer.
   */
  readonly initial?: unknown;
}

/** The parts of the client a live view needs. */
export interface LiveTransport {
  subscribe(body: {
    view: SubscriptionView;
    replaces?: string;
    resume?: string;
  }): Promise<Subscribed>;
  /** `keepalive` lets the retirement outlive a page being unloaded. */
  retire(subscription: string, keepalive?: boolean): Promise<void>;
  open(url: URL): EventSource;
  url(path: string): URL;
  /** The contract's parse of a creation's answer. */
  parseSubscribed(answer: unknown): Subscribed;
  /**
   * Whether a request failed because no server answered it; `late` counts one that
   * outlived its deadline too.
   */
  unreachable(error: unknown, late: boolean): boolean;
}

/** How long a stream that dropped waits before it is opened again. */
const RECONNECT_MS = 1_000;

/** An event id's epoch and sequence, the sequence read without losing digits. */
function seqOf(id: string): { epoch: string; seq: bigint } {
  const at = id.lastIndexOf(":");
  return { epoch: id.slice(0, at), seq: BigInt(id.slice(at + 1)) };
}

/**
 * One tab's subscription, kept current from what the server pushes.
 *
 * Created with the view the tab shows, it is answered with that view's state at
 * one publication boundary and then reads the stream for the changes after it.
 * Frames are applied in order and only onto the frame they name as their base;
 * one that is already applied is ignored, and one whose base is not the applied
 * cursor is not applied — the stream is opened again from the applied cursor,
 * which is what keeps a replayed append from landing twice. A stream the server
 * no longer serves (`410`, which an `EventSource` reports by closing) is
 * recreated with `resume`, and its explicit reset is applied once.
 *
 * `change` replaces the subscription for a new view and retires the old one, so
 * a view the tab stopped showing is no longer read; `close` retires it. `pause`
 * closes the stream alone, for a tab holding everything, and `resume` picks the
 * applied cursor back up.
 */
export class LiveView {
  readonly #transport: LiveTransport;
  readonly #options: LiveViewOptions;
  #view: SubscriptionView;
  #subscription?: string;
  #state?: LiveState;
  #source?: EventSource;
  #retry?: ReturnType<typeof setTimeout>;
  #opening?: ReturnType<typeof setTimeout>;
  #closed = false;
  #failed = false;
  /** Bumped by every `change`, so a creation it overtook is dropped. */
  #generation = 0;
  /** Asked to keep its stream closed: nothing more arrives until `resume`. */
  #paused: boolean;
  /** The server is lost, and nothing has been heard from it since. */
  #away: boolean;
  /** A creation no server answered, waiting to be tried again. */
  #owed?: { replaces?: string; resume?: string };
  readonly #offline = () => {
    this.#disconnect();
    this.#lost();
  };
  readonly #online = () => {
    if (this.#owed === undefined) this.#connect();
    else void this.#create(this.#owed);
  };
  /** A page going away retires its subscription rather than leaving it to expire. */
  readonly #pagehide = () => this.close(true);

  constructor(transport: LiveTransport, options: LiveViewOptions) {
    this.#transport = transport;
    this.#options = options;
    this.#view = options.view;
    this.#paused = options.paused ?? false;
    this.#away = options.disconnected ?? false;
    globalThis.addEventListener?.("offline", this.#offline);
    globalThis.addEventListener?.("online", this.#online);
    globalThis.addEventListener?.("pagehide", this.#pagehide);
    const initial = options.initial;
    if (initial === undefined) void this.#create({});
    else {
      // Never before this constructor returns: `onState` is the caller's, and it
      // may read the subscription it is being assigned, as `#create`'s answer can.
      const generation = ++this.#generation;
      queueMicrotask(() => {
        if (generation === this.#generation && !this.#closed)
          this.#adopt(initial);
      });
    }
  }

  /** The view this subscription shows. */
  get view(): SubscriptionView {
    return this.#view;
  }

  /** Show `view` instead, retiring the subscription for the old one. */
  change(view: SubscriptionView): void {
    if (this.#closed || sameView(view, this.#view)) return;
    this.#view = view;
    this.#failed = false;
    this.#disconnect();
    void this.#create(
      this.#subscription === undefined ? {} : { replaces: this.#subscription },
    );
  }

  /**
   * Close the stream and keep everything needed to come back: the subscription,
   * which is left for the server to expire, and the applied cursor. A view
   * changed meanwhile still answers its state; only its stream waits.
   */
  pause(): void {
    if (this.#paused) return;
    this.#paused = true;
    this.#away = false;
    this.#disconnect();
  }

  /**
   * Open the stream again from the applied cursor, under the contract's own
   * rules: a retained cursor replays every frame after it, one that is not is
   * answered with a reset, and a subscription the server no longer serves is
   * recreated with `resume`.
   */
  resume(): void {
    if (!this.#paused) return;
    this.#paused = false;
    if (this.#owed === undefined) this.#connect();
    else void this.#create(this.#owed);
  }

  /** End the subscription: its stream closes and the server stops reading for it. */
  close(unloading = false): void {
    if (this.#closed) return;
    this.#closed = true;
    this.#generation += 1;
    globalThis.removeEventListener?.("offline", this.#offline);
    globalThis.removeEventListener?.("online", this.#online);
    globalThis.removeEventListener?.("pagehide", this.#pagehide);
    this.#disconnect();
    if (this.#subscription !== undefined)
      void this.#transport
        .retire(this.#subscription, unloading)
        .catch(() => undefined);
  }

  async #create(options: { replaces?: string; resume?: string }) {
    const generation = ++this.#generation;
    this.#owed = undefined;
    if (this.#retry !== undefined) clearTimeout(this.#retry);
    this.#retry = undefined;
    let subscribed: Subscribed;
    try {
      subscribed = await this.#transport.subscribe({
        view: this.#view,
        ...options,
      });
    } catch (caught) {
      if (generation !== this.#generation) return;
      // A tab that had the server keeps asking for it; one that never did says so.
      if (
        (this.#away || this.#state !== undefined) &&
        this.#transport.unreachable(caught, this.#away)
      ) {
        this.#owed = options;
        if (this.#paused) return;
        this.#lost();
        this.#retry = setTimeout(() => {
          this.#retry = undefined;
          void this.#create(options);
        }, RECONNECT_MS);
        return;
      }
      this.#options.onError?.(asError(caught));
      return;
    }
    if (generation !== this.#generation || this.#closed) {
      // Overtaken by another view or closed while being made: nobody shows it.
      void this.#transport
        .retire(subscribed.subscription)
        .catch(() => undefined);
      return;
    }
    this.#begin(subscribed);
  }

  /** A creation's answer a first screen already took, adopted rather than repeated. */
  #adopt(answer: unknown) {
    let subscribed: Subscribed;
    try {
      subscribed = this.#transport.parseSubscribed(answer);
    } catch (caught) {
      this.#options.onError?.(
        new Error(
          `The first answer failed contract validation: ${message(caught)}`,
        ),
      );
      return;
    }
    this.#begin(subscribed);
  }

  /** Take a creation's answer and open its stream. */
  #begin(subscribed: Subscribed) {
    const mismatch = disagreement(this.#view, subscribed);
    if (mismatch !== undefined) {
      this.#fail(new Error(`The subscription answered ${mismatch}`));
      return;
    }
    this.#subscription = subscribed.subscription;
    const initial = subscribed.initial;
    if (initial.type === "snapshot") {
      this.#take(initial.snapshot, { kind: "snapshot" });
    } else if (
      initial.subscription !== subscribed.subscription ||
      initial.snapshot.id !== initial.id
    ) {
      // A recreation's reset belongs to the subscription it made and is its
      // own snapshot's boundary; one that is not is no state to resume from.
      this.#fail(
        new Error("A recreated subscription's reset is not its own snapshot"),
      );
      return;
    } else {
      this.#take(initial.snapshot, { kind: "reset", reason: initial.reason });
    }
    this.#connect();
  }

  #take(snapshot: SubscriptionSnapshot, cause: LiveCause) {
    this.#state = {
      // A run view's snapshot holds no rows; those already held stay until its
      // stream's first frame replaces them.
      sidebar: snapshot.sidebar ?? this.#state?.sidebar,
      visible: snapshot.visible,
      applied: snapshot.id,
    };
    this.#options.onState(this.#state, cause);
  }

  #connect() {
    if (
      this.#closed ||
      this.#failed ||
      this.#paused ||
      this.#source !== undefined ||
      this.#subscription === undefined ||
      this.#state === undefined
    )
      return;
    if (this.#retry !== undefined) clearTimeout(this.#retry);
    this.#retry = undefined;
    const url = this.#transport.url(API_V2_PATHS.events);
    url.searchParams.set(API_V2_QUERY.subscription, this.#subscription);
    url.searchParams.set(API_V2_QUERY.after, this.#state.applied);
    const source = this.#transport.open(url);
    this.#source = source;
    this.#opening = setTimeout(() => {
      // One opened while the server is lost is the browser's to keep retrying.
      if (this.#source !== source || this.#away) return;
      this.#fail(new TelemetryDeadlineError("Opening the live stream"));
    }, READ_DEADLINE_MS);
    source.onopen = () => this.#opened();
    for (const type of SUBSCRIPTION_FRAME_TYPES) {
      source.addEventListener(type, (raw) => {
        if (this.#source !== source) return;
        // A named server-sent event is always delivered as a `MessageEvent`
        // whose data is the frame's text; anything else is not a frame.
        if (raw instanceof MessageEvent && typeof raw.data === "string") {
          this.#opened();
          this.#receive(raw.data, type, raw.lastEventId);
        }
      });
    }
    source.onerror = () => {
      if (this.#source !== source) return;
      // A connection the browser is retrying is left to retry, from the last
      // frame it received; one it gave up on was refused — the subscription is
      // gone, and something answered to say so — and is recreated from the last
      // frame this tab applied.
      if (source.readyState !== 2) {
        this.#lost();
        return;
      }
      this.#source = undefined;
      this.#retry = setTimeout(() => {
        this.#retry = undefined;
        if (this.#closed || this.#failed || this.#state === undefined) return;
        void this.#create({ resume: this.#state.applied });
      }, RECONNECT_MS);
    };
  }

  /** Say once that the server is lost. */
  #lost() {
    if (this.#away) return;
    this.#away = true;
    this.#options.onDisconnected?.();
  }

  /** The stream answered: it is open, and a server that was lost is back. */
  #opened() {
    this.#clearOpening();
    if (!this.#away) return;
    this.#away = false;
    this.#options.onConnected?.();
  }

  #clearOpening() {
    if (this.#opening !== undefined) clearTimeout(this.#opening);
    this.#opening = undefined;
  }

  #disconnect() {
    this.#clearOpening();
    this.#source?.close();
    this.#source = undefined;
    if (this.#retry !== undefined) clearTimeout(this.#retry);
    this.#retry = undefined;
  }

  /** Open the stream again from the applied cursor. */
  #resume() {
    this.#disconnect();
    this.#connect();
  }

  #receive(data: string, event: string, lastEventId: string) {
    const state = this.#state;
    if (state === undefined || this.#failed) return;
    let frame: SubscriptionFrame;
    try {
      frame = subscriptionFrameSchema.parse(JSON.parse(data));
    } catch (caught) {
      this.#fail(
        new Error(`A frame failed contract validation: ${message(caught)}`),
      );
      return;
    }
    if (frame.subscription !== this.#subscription) return;
    // The SSE event and id are the frame's own type and id, or the browser's
    // reconnect cursor would disagree with the one this tab applied.
    if (frame.type !== event || frame.id !== lastEventId) {
      this.#fail(
        new Error(
          "A frame's SSE event or id is not the frame's own type and id",
        ),
      );
      return;
    }
    const applied = seqOf(state.applied);
    const incoming = seqOf(frame.id);
    if (incoming.epoch === applied.epoch && incoming.seq <= applied.seq) return;
    if (frame.type === "reset") {
      // A reset is its own snapshot's boundary; one naming another is no base
      // to resume from.
      if (frame.snapshot.id !== frame.id) {
        this.#fail(
          new Error("A reset frame names a snapshot other than itself"),
        );
        return;
      }
      const mismatch = stateDisagreement(this.#view, frame.snapshot);
      if (mismatch !== undefined) {
        this.#fail(new Error(`A reset frame re-sent ${mismatch}`));
        return;
      }
      this.#take(frame.snapshot, { kind: "reset", reason: frame.reason });
      return;
    }
    // Every frame but a reset is issued by the process that issued the state
    // it patches; one from another epoch patches state it never served.
    if (incoming.epoch !== applied.epoch) {
      this.#fail(new Error("A frame names another server's epoch"));
      return;
    }
    if (frame.base !== state.applied) {
      this.#resume();
      return;
    }
    let next: LiveState;
    try {
      next = { ...applyFrame(state, frame, this.#view), applied: frame.id };
    } catch (caught) {
      this.#fail(new Error(`A patch could not be applied: ${message(caught)}`));
      return;
    }
    this.#state = next;
    this.#options.onState(next, { kind: "frame", frame });
  }

  #fail(error: Error) {
    this.#failed = true;
    this.#disconnect();
    this.#options.onError?.(error);
  }
}

/** The state after one non-reset frame. */
function applyFrame(
  state: LiveState,
  frame: Exclude<SubscriptionFrame, ResetFrame>,
  asked: SubscriptionView,
): Omit<LiveState, "applied"> {
  switch (frame.type) {
    case "sidebar.snapshot":
      return { sidebar: frame.rows, visible: state.visible };
    case "run.changed": {
      const held = state.sidebar ?? [];
      const at = held.findIndex((row) => row.id === frame.row.id);
      const sidebar =
        at === -1
          ? [...held, frame.row]
          : held.map((row, index) => (index === at ? frame.row : row));
      return { sidebar, visible: state.visible };
    }
    case "run.removed":
      return {
        sidebar: state.sidebar?.filter((row) => row.id !== frame.run_id),
        visible: state.visible,
      };
    default:
      return {
        sidebar: state.sidebar,
        visible: patched(state.visible, frame, asked),
      };
  }
}

/**
 * `held` with `ops` applied, read back through the payload's own schema: a
 * patch that applies but leaves no valid payload is refused, never published.
 */
function patchedAs<T>(
  schema: {
    safeParse: (
      value: unknown,
    ) => { success: true; data: T } | { success: false };
  },
  held: T,
  ops: Parameters<typeof applyPatch>[1],
  what: string,
): T {
  const parsed = schema.safeParse(applyPatch(held, ops));
  if (!parsed.success)
    throw new Error(`the patched ${what} failed contract validation`);
  return parsed.data;
}

/**
 * The visible state with one patch applied — to the payload of exactly the
 * view the frame names, its run, its scope and its node, or not at all.
 */
function patched(
  visible: VisibleState,
  frame: Extract<
    SubscriptionFrame,
    {
      type: "detail.patch" | "timeline.patch" | "human-items.patch";
    }
  >,
  asked: SubscriptionView,
): VisibleState {
  const refused = (what: string) =>
    new Error(`a ${frame.type} for ${what} this tab does not show`);
  // llmlint: ignore[code_lands_in_the_domain_that_owns_it] the plan names this package as what delivers the view: `docs/contract.md`'s subscription protocol is one closed set of frames, each applied here to the payload it names and read back through that payload's schema, exactly as the run views' are in the same function; the record schema it reads through lives with the human-item domain in `@onepipeline-ui/dag-model`.
  if (frame.type === "human-items.patch") {
    if (visible.type !== "human-items") throw refused("human items");
    const next = patchedAs(
      humanItemsVisibleSchema,
      visible,
      frame.ops,
      "human items",
    );
    if (detailOfAnotherItem(asked, next))
      throw new Error("a human-items.patch moved its detail to another item");
    return next;
  }
  if (
    visible.type === "sidebar" ||
    visible.type === "human-items" ||
    visible.run_id !== frame.run_id
  )
    throw refused("a run");
  // A patch keeps its payload the run's: one that moved it to another run is
  // no patch of this view.
  const ofRun = <T extends { run_id: string }>(payload: T): T => {
    if (payload.run_id !== visible.run_id)
      throw new Error(`a ${frame.type} moved its payload to another run`);
    return payload;
  };
  switch (frame.type) {
    case "detail.patch":
      return {
        ...visible,
        detail: (() => {
          const detail = patchedAs(
            liveRunDetailSchema,
            visible.detail,
            frame.ops,
            "detail",
          );
          ofRun(detail.run);
          return detail;
        })(),
      };
    case "timeline.patch": {
      if (visible.type !== "timeline" || visible.scope !== frame.scope)
        throw refused("a timeline");
      if (
        frame.scope === "node" &&
        (visible.scope !== "node" || visible.node !== frame.node)
      )
        throw refused("a node's timeline");
      return {
        ...visible,
        timeline: ofRun(
          patchedAs(runTimelineSchema, visible.timeline, frame.ops, "timeline"),
        ),
      };
    }
  }
}

/** A view's identity: its type, run, scope and node. */
function identity(view: {
  type: string;
  run_id?: string;
  scope?: string;
  node?: string;
}): string {
  return [view.type, view.run_id, view.scope, view.node].join("\u0000");
}

/** `value` with every object's members in key order. */
function sorted(value: unknown): unknown {
  return Array.isArray(value)
    ? value.map(sorted)
    : typeof value === "object" && value !== null
      ? Object.fromEntries(
          Object.entries(value)
            .sort(([left], [right]) => left.localeCompare(right))
            .map(([key, member]) => [key, sorted(member)]),
        )
      : value;
}

/**
 * A filter as the server writes it back: a profile by its name, and an inline
 * spec or a human-item view's selectors as their members in key order — the
 * server re-serializes both.
 */
function filterKey(filter: unknown): string | undefined {
  if (filter === undefined) return undefined;
  if (typeof filter !== "string") return JSON.stringify(sorted(filter));
  if (!filter.startsWith("{")) return filter;
  try {
    return JSON.stringify(sorted(JSON.parse(filter)));
  } catch {
    return filter;
  }
}

/**
 * Whether a human-items state holds a detail of anything but the item `asked`
 * names: a detail is that item's or `null`, and a view naming none holds `null`.
 */
function detailOfAnotherItem(
  asked: SubscriptionView,
  visible: Extract<VisibleState, { type: "human-items" }>,
): boolean {
  if (visible.detail === null) return false;
  return !("item" in asked) || visible.detail.item.id !== asked.item;
}

/**
 * What a snapshot shows that `asked` does not: another view's state, a detail
 * of another item, or a payload of another run — or `undefined` when it is
 * `asked`'s throughout.
 */
function stateDisagreement(
  asked: SubscriptionView,
  snapshot: SubscriptionSnapshot,
): string | undefined {
  const visible = snapshot.visible;
  if (identity(visible) !== identity(asked)) return "the state of another view";
  if (visible.type === "human-items")
    return detailOfAnotherItem(asked, visible)
      ? "the detail of another item"
      : undefined;
  if (visible.type === "sidebar") return undefined;
  const runs = [
    visible.detail.run.run_id,
    "timeline" in visible ? visible.timeline.run_id : visible.run_id,
  ];
  return runs.every((run) => run === visible.run_id)
    ? undefined
    : "a payload of another run";
}

/**
 * What a subscription's answer says that the view asked for does not: its view
 * or its filter, or a state {@link stateDisagreement} refuses.
 */
function disagreement(
  asked: SubscriptionView,
  answer: Subscribed,
): string | undefined {
  if (identity(answer.view) !== identity(asked)) return "another view";
  const filterOf = (view: SubscriptionView) =>
    "filter" in view ? view.filter : undefined;
  if (filterKey(filterOf(answer.view)) !== filterKey(filterOf(asked)))
    return "another filter";
  const itemOf = (view: SubscriptionView) =>
    "item" in view ? view.item : undefined;
  if (itemOf(answer.view) !== itemOf(asked)) return "another item";
  return stateDisagreement(asked, answer.initial.snapshot);
}

function sameView(left: SubscriptionView, right: SubscriptionView): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

function message(value: unknown): string {
  return value instanceof Error ? value.message : String(value);
}

function asError(value: unknown): Error {
  return value instanceof Error ? value : new Error(String(value));
}
