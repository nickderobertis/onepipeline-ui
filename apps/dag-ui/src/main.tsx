// `styles.css` imports the @oneharness/ui stylesheet through this app's Tailwind
// build, so the design system's tokens, variants and layers arrive with the app's
// own CSS rather than as raw text injected after first paint.
import "./styles.css";
import {
  READ_DEADLINE_MS,
  TelemetryDeadlineError,
} from "@onepipeline-ui/telemetry-client/deadline";
import { createRoot } from "react-dom/client";
import {
  type FirstAddress,
  firstAddress,
  isOpaqueId,
} from "./first-screen/address";
import { checkFirstAnswer } from "./first-screen/check";
import {
  type FirstAnswer,
  FirstScreen,
  FirstScreenLoading,
} from "./first-screen/FirstScreen";
import {
  FIRST_SUBSCRIPTIONS_PATH,
  firstConversationPath,
} from "./first-screen/paths";

/**
 * The transcript of the conversation the address opens, read while the app's code
 * loads so the panel need not wait on the app's start to ask for it. The panel takes
 * this read over as its first, so the page still asks for the transcript once.
 */
export interface FirstTranscript {
  readonly runId: string;
  readonly conversationId: string;
  /** The read's body, where it had landed by the time the app mounted. */
  readonly landed?: { readonly body: unknown };
  /** The read itself: its body, or why there is none. */
  readonly read: Promise<unknown>;
}

/** How the first read went, handed to the app that takes it over. */
export interface FirstRead {
  readonly address: FirstAddress;
  readonly answer?: unknown;
  readonly error?: Error;
  readonly transcript?: FirstTranscript;
}

/**
 * The conversation the address's item opens, where the first answer names it: a
 * span the timeline served under that id, whose reference is a conversation. An
 * event row's reference is not among what the first screen checks, so a turn the
 * address names is read by its panel as before.
 */
function openedConversation(
  address: FirstAddress,
  answer: FirstAnswer,
): string | undefined {
  const { itemId } = address;
  if (itemId === undefined) return undefined;
  const span = answer.initial.snapshot.visible.timeline?.spans.find(
    ({ id }) => id === itemId,
  );
  const reference = span?.reference;
  return reference?.kind === "conversation" && isOpaqueId(reference.value)
    ? reference.value
    : undefined;
}

/** Start reading one transcript, and say whether it has landed whenever asked. */
function readTranscript(
  runId: string,
  conversationId: string,
): () => FirstTranscript {
  let landed: { readonly body: unknown } | undefined;
  // The client's deadline, held over the body too: a read that never ends would
  // keep the panel waiting on it rather than asking again through the client.
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), READ_DEADLINE_MS);
  const read = (async () => {
    try {
      const response = await fetch(
        firstConversationPath(runId, conversationId),
        { signal: controller.signal },
      );
      // A refusal is the panel's to read in the server's words, through its client.
      if (!response.ok)
        throw new Error(`transcript read failed with ${response.status}`);
      const body: unknown = await response.json();
      landed = { body };
      return body;
    } catch (error) {
      if (controller.signal.aborted)
        throw new TelemetryDeadlineError("The transcript");
      throw error;
    } finally {
      clearTimeout(timer);
    }
  })();
  // Whoever takes the read over reads its failure; nothing else may report it.
  read.catch(() => undefined);
  return () => ({
    runId,
    conversationId,
    read,
    ...(landed === undefined ? {} : { landed }),
  });
}

/** The `{error: {code, message}}` a refusal carries, in the server's own words. */
function refusalOf(
  body: unknown,
): { readonly code?: string; readonly message?: string } | undefined {
  if (typeof body !== "object" || body === null || !("error" in body))
    return undefined;
  const error = (body as { error: unknown }).error;
  if (typeof error !== "object" || error === null) return undefined;
  const { code, message } = error as { code?: unknown; message?: unknown };
  return {
    ...(typeof code === "string" ? { code } : {}),
    ...(typeof message === "string" ? { message } : {}),
  };
}

async function firstRead(address: FirstAddress): Promise<FirstRead> {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), READ_DEADLINE_MS);
  try {
    const response = await fetch(FIRST_SUBSCRIPTIONS_PATH, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ view: address.view }),
      signal: controller.signal,
    });
    if (!response.ok) {
      const refused = await response.json().then(
        (body: unknown) => refusalOf(body),
        () => undefined,
      );
      // A run or node the address names that is not served is the app's to
      // answer, as it always has: by opening what is served instead.
      if (
        refused?.code === "run_not_found" ||
        refused?.code === "node_not_found"
      )
        return { address };
      return {
        address,
        error: new Error(
          refused?.message ??
            `Telemetry request failed with status ${response.status}`,
        ),
      };
    }
    return { address, answer: await response.json() };
  } catch (caught) {
    return {
      address,
      error: controller.signal.aborted
        ? new TelemetryDeadlineError("The read of this run's history")
        : caught instanceof Error
          ? caught
          : new Error(String(caught)),
    };
  } finally {
    clearTimeout(timer);
  }
}

/** Set while a page loads again for the app's code, so that it does so once. */
const LOADING_AGAIN = "dag-ui-loading-again";

/**
 * The rest of the app. Its code can be lost on the way, as every request in flight is
 * when the reader's machine changes network, and a browser answers a module it failed
 * to fetch with that failure for as long as the page lives: only loading the page again
 * asks for it again. It does so once, and a second failure is thrown.
 */
async function loadApp(): Promise<typeof import("./app/mount")> {
  try {
    const app = await import("./app/mount");
    window.sessionStorage.removeItem(LOADING_AGAIN);
    return app;
  } catch (caught) {
    const again = window.sessionStorage.getItem(LOADING_AGAIN) === null;
    if (!again) {
      window.sessionStorage.removeItem(LOADING_AGAIN);
      throw caught;
    }
    window.sessionStorage.setItem(LOADING_AGAIN, "true");
    window.location.reload();
    // The page is on its way out: nothing is to be drawn in it.
    return new Promise(() => {});
  }
}

/**
 * The page's entry. A run's address draws its first screen from one read and then
 * fetches the rest of the app, the canvas and sidebar included, which takes that same
 * read over and replaces the screen; any other address goes straight to the app.
 */
async function start(): Promise<void> {
  const element = document.getElementById("root");
  if (!element) throw new Error("DAG UI root element is missing");
  const address = firstAddress(
    window.location.search,
    window.location.pathname,
  );
  if (address === undefined) {
    const { mountApp } = await loadApp();
    mountApp(element, undefined, undefined);
    return;
  }
  const drawn = createRoot(element);
  drawn.render(<FirstScreenLoading address={address} />);
  let read = await firstRead(address);
  // Every field the first screen draws is checked before it is drawn; the app holds
  // the same answer to the full contract when it takes it over. One that fails is
  // the app's to show, as the contract failure it is, and no screen is drawn from it.
  let transcript: (() => FirstTranscript) | undefined;
  if (read.answer !== undefined) {
    const checked = checkFirstAnswer(read.answer);
    if (checked instanceof Error) read = { address, error: checked };
    else {
      const conversationId = openedConversation(address, checked);
      if (conversationId !== undefined)
        transcript = readTranscript(address.runId, conversationId);
      drawn.render(<FirstScreen address={address} answer={checked} />);
    }
  }
  const { mountApp } = await loadApp();
  mountApp(
    element,
    transcript === undefined ? read : { ...read, transcript: transcript() },
    drawn,
  );
}

void start();
