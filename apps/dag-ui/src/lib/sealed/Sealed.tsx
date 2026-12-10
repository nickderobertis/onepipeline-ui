import { Badge, Button } from "@oneharness/ui";
import type { Unsealed, UnsealedItem } from "@onepipeline-ui/dag-model";
import {
  type TelemetryClient,
  TelemetryClientError,
} from "@onepipeline-ui/telemetry-client";
import { KeyRound, Lock, LockOpen, Trash2 } from "lucide-react";
import {
  createContext,
  useContext,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import { Timestamp } from "../../lib/Timestamp";
import { formatDuration, isoOfMillis } from "../../lib/time";
import { forgetKey, rememberKey, useDomainKey } from "./domain-keys";
import type { SealedCounts } from "./shape";

/**
 * A node sealed in a confidentiality domain, as this view shows it: the domain's
 * name on its card, its activity by shape, and its conversation only to a person
 * who holds the domain's key — read back through the server's unseal route, for
 * that key, and kept in nothing but this drawer's state.
 */

/** The server's default, for a payload from a server that names none. */
export const DEFAULT_DOMAIN_KEY_TTL_DAYS = 30;

/** How many days this browser keeps a domain's key: the run payload's setting. */
export const DomainKeyLifetime = createContext(DEFAULT_DOMAIN_KEY_TTL_DAYS);

/** The lock and the domain's name a sealed node carries wherever it is named. */
export function DomainBadge({ domain }: { readonly domain: string }) {
  return (
    <Badge className="sealed-domain-badge" variant="outline">
      <Lock aria-label="Sealed in" role="img" size={10} />
      {domain}
    </Badge>
  );
}

/** What opens a sealed node's event list: its rows are shapes, not content. */
export function SealedBanner({ domain }: { readonly domain: string }) {
  return (
    <p className="sealed-banner" role="note">
      <DomainBadge domain={domain} />
      <span>
        Content sealed in {domain}: each row shows its kind, time and shape —
        tool calls by category, messages and reasoning by length — never what it
        said.
      </span>
    </p>
  );
}

/**
 * A sealed node's drawer: what is sealed and how much of it there is, then its
 * whole conversation for the key this browser holds, or the form that takes one.
 */
export function SealedDrawer({
  client,
  counts,
  domain,
  nodeId,
  runId,
}: {
  readonly client: TelemetryClient;
  readonly counts: SealedCounts;
  readonly domain: string;
  readonly nodeId: string;
  readonly runId: string;
}) {
  const ttlDays = useContext(DomainKeyLifetime);
  const key = useDomainKey(domain, ttlDays);
  // Why the form is offered again, when a key was refused.
  const [refusal, setRefusal] = useState<string>();
  return (
    <section aria-label={`Sealed in ${domain}`} className="sealed-drawer">
      <h3 aria-label={`Content sealed in ${domain}`}>
        <Lock aria-hidden="true" size={16} /> Content sealed in{" "}
        <DomainBadge domain={domain} />
      </h3>
      {key === undefined ? (
        <>
          <p>
            This node ran in the confidentiality domain{" "}
            <strong>{domain}</strong>. Its conversation is recorded whole and
            encrypted at rest; this view, and every agent reading the run, sees
            only its shape.
          </p>
          <SealedCountList counts={counts} />
          {refusal !== undefined && (
            <p className="sealed-refused" role="alert">
              {refusal}
            </p>
          )}
          <UnlockForm
            client={client}
            domain={domain}
            nodeId={nodeId}
            onRefused={setRefusal}
            onUnlocked={(typed) => {
              setRefusal(undefined);
              rememberKey(domain, typed, ttlDays);
            }}
            runId={runId}
          />
        </>
      ) : (
        <UnsealedConversation
          client={client}
          domain={domain}
          heldKey={key}
          nodeId={nodeId}
          onRefused={(why) => {
            setRefusal(why);
            forgetKey(domain);
          }}
          runId={runId}
        />
      )}
    </section>
  );
}

function SealedCountList({ counts }: { readonly counts: SealedCounts }) {
  const rows: (readonly [string, string])[] = [];
  if (counts.turns !== undefined) rows.push(["Turns", String(counts.turns)]);
  rows.push([
    "Tool calls",
    counts.categories.length === 0
      ? String(counts.toolCalls)
      : `${counts.toolCalls} · ${counts.categories
          .map(([category, calls]) => `${category} ${calls}`)
          .join(", ")}`,
  ]);
  rows.push(["Messages", String(counts.messages)]);
  rows.push(["Reasoning", String(counts.reasoning)]);
  if (counts.tokens !== undefined) rows.push(["Tokens", counts.tokens]);
  if (counts.activeMs !== undefined)
    rows.push(["Active", formatDuration(counts.activeMs)]);
  return (
    <dl aria-label="Sealed activity" className="sealed-counts">
      {rows.map(([term, value]) => (
        <div key={term}>
          <dt>{term}</dt>
          <dd>{value}</dd>
        </div>
      ))}
      {counts.lastAt !== undefined && (
        <div>
          <dt>Last activity</dt>
          <dd>
            <Timestamp at={isoOfMillis(counts.lastAt)} />
          </dd>
        </div>
      )}
    </dl>
  );
}

/** Why a key did not unseal, in the drawer's words; never the key itself. */
function refusalOf(domain: string, error: unknown): string {
  if (error instanceof TelemetryClientError && error.code === "refused")
    return `The server refused that key for ${domain}. Enter the ${domain} key again.`;
  if (error instanceof TelemetryClientError && error.code === "invalid_request")
    return `That is not a domain key: ${domain}'s key is 64 hexadecimal digits.`;
  return `The conversation could not be read: ${
    error instanceof Error ? error.message : String(error)
  }`;
}

/**
 * The domain key's form, built as a login form so a password manager saves and
 * fills it: the domain as the username, the key as the password. Its submit is
 * the page's — the key goes only into the unseal request's body.
 */
function UnlockForm({
  client,
  domain,
  nodeId,
  onRefused,
  onUnlocked,
  runId,
}: {
  readonly client: TelemetryClient;
  readonly domain: string;
  readonly nodeId: string;
  readonly onRefused: (why: string) => void;
  readonly onUnlocked: (key: string) => void;
  readonly runId: string;
}) {
  const id = useId();
  const [pending, setPending] = useState(false);
  return (
    <form
      aria-label={`Unlock ${domain}`}
      className="sealed-unlock"
      method="post"
      onSubmit={(event) => {
        event.preventDefault();
        const form = event.currentTarget;
        const typed = new FormData(form).get("password");
        if (typeof typed !== "string" || typed.trim() === "") return;
        const key = typed.trim();
        setPending(true);
        client.unseal(runId, nodeId, key).then(
          () => {
            setPending(false);
            onUnlocked(key);
          },
          (error: unknown) => {
            setPending(false);
            form.reset();
            onRefused(refusalOf(domain, error));
          },
        );
      }}
    >
      <p>
        <KeyRound aria-hidden="true" size={14} /> Enter the {domain} key to read
        this node. This browser keeps it and opens every {domain} node by itself
        until you forget it.
      </p>
      <label htmlFor={`${id}-domain`}>Domain</label>
      <input
        autoComplete="username"
        id={`${id}-domain`}
        name="username"
        readOnly
        type="text"
        value={domain}
      />
      <label htmlFor={`${id}-key`}>Domain key</label>
      <input
        autoComplete="current-password"
        id={`${id}-key`}
        name="password"
        required
        spellCheck={false}
        type="password"
      />
      <Button disabled={pending} type="submit">
        <KeyRound aria-hidden="true" /> Unlock and remember
      </Button>
    </form>
  );
}

type Reading =
  | { readonly state: "reading" }
  | { readonly state: "read"; readonly conversation: Unsealed }
  | { readonly state: "failed"; readonly why: string };

/**
 * The node's whole conversation, unsealed with the key this browser holds. A
 * key the server refuses is reported and forgotten, which offers the form again.
 */
function UnsealedConversation({
  client,
  domain,
  heldKey,
  nodeId,
  onRefused,
  runId,
}: {
  readonly client: TelemetryClient;
  readonly domain: string;
  readonly heldKey: string;
  readonly nodeId: string;
  readonly onRefused: (why: string) => void;
  readonly runId: string;
}) {
  const [reading, setReading] = useState<Reading>({ state: "reading" });
  // The latest handler, so a new one each render does not read the node again.
  const refused = useRef(onRefused);
  refused.current = onRefused;
  useEffect(() => {
    let current = true;
    setReading({ state: "reading" });
    client.unseal(runId, nodeId, heldKey).then(
      (conversation) => {
        if (current) setReading({ state: "read", conversation });
      },
      (error: unknown) => {
        if (!current) return;
        if (
          error instanceof TelemetryClientError &&
          (error.code === "refused" || error.code === "invalid_request")
        )
          refused.current(refusalOf(domain, error));
        else setReading({ state: "failed", why: refusalOf(domain, error) });
      },
    );
    return () => {
      current = false;
    };
  }, [client, runId, nodeId, heldKey, domain]);
  return (
    <>
      <div className="sealed-unlocked" role="status">
        <LockOpen aria-hidden="true" size={14} />
        <span>Unlocked with the {domain} key this browser holds</span>
        <Button onClick={() => forgetKey(domain)} size="sm" variant="ghost">
          <Trash2 aria-hidden="true" /> Forget key
        </Button>
      </div>
      {reading.state === "reading" && (
        <p aria-busy="true" className="sealed-reading">
          Unsealing the conversation…
        </p>
      )}
      {reading.state === "failed" && (
        <p className="sealed-refused" role="alert">
          {reading.why}
        </p>
      )}
      {reading.state === "read" && (
        <ol aria-label="Unsealed conversation" className="sealed-conversation">
          {reading.conversation.items.map((item, index) => (
            <li
              // The engine's order is the conversation's; nothing reorders it.
              // biome-ignore lint/suspicious/noArrayIndexKey: an unsealed item has no id of its own, and the list is replaced whole, never edited.
              key={index}
            >
              <UnsealedEntry item={item} />
            </li>
          ))}
        </ol>
      )}
    </>
  );
}

const ITEM_WORDS: Readonly<Record<string, string>> = {
  instruction: "Instruction",
  message: "Message",
  reasoning: "Reasoning",
  tool_call: "Tool call",
  tool_result: "Tool result",
};

function UnsealedEntry({ item }: { readonly item: UnsealedItem }) {
  const word = ITEM_WORDS[item.kind] ?? item.kind;
  const title =
    item.name === undefined || item.name === null || item.name === ""
      ? word
      : `${word} · ${item.name}`;
  const body =
    item.text ??
    (item.kind === "tool_call" &&
    item.input !== undefined &&
    item.input !== null
      ? JSON.stringify(item.input, null, 2)
      : (item.output ?? item.description));
  return (
    <article aria-label={title} className="sealed-entry">
      <h4>{title}</h4>
      <pre>{body}</pre>
    </article>
  );
}
