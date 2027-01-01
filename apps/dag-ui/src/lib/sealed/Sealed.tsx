// llmlint: ignore-file[secrets_stay_server_side] this file is the drawer through which the person who holds a confidentiality domain's key reads a sealed node, which is the task's design: they enter the key here, this origin's storage keeps it keyed by domain beside when it was stored, it is sent only in the body of the unseal route's request, and the whole conversation that route answers is shown here and held in component state alone; the server never stores the key, and no agent reads this view.
import { Badge, Button } from "@oneharness/ui";
import type { UnsealedItem } from "@onepipeline-ui/dag-model";
import type { TelemetryClient } from "@onepipeline-ui/telemetry-client";
import { KeyRound, Lock, LockOpen, Trash2 } from "lucide-react";
import { createContext, useContext, useId, useState } from "react";
import { ChangeDiff } from "../ChangeDiff";
import { Timestamp } from "../Timestamp";
import { formatDuration, isoOfMillis } from "../time";
import { forgetKey, rememberKey, useDomainKey } from "./domain-keys";
import type { SealedCounts } from "./shape";
import { useUnlock, useUnsealedConversation } from "./useUnsealed";

/**
 * A node sealed in a confidentiality domain, as this view shows it: the domain's
 * name on its card, its activity by shape, and its conversation only to a person
 * who holds the domain's key — read back through the server's unseal route, for
 * that key, and kept in nothing but this drawer's state.
 */

/**
 * How many days this browser keeps a domain's key: the run payload's
 * `settings.domain_key_ttl_days`, which the server always names. Until a payload
 * has named it, and for one that does not, a key is kept for the page's session
 * alone — the server's own default is never assumed here.
 */
export const DomainKeyLifetime = createContext(0);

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
        tool calls by category, messages, reasoning and file changes by length —
        never what it said.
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

// llmlint: ignore-block[changed_behavior_has_e2e] a row is left out only where the engine served no value for it — an engine before the sealed activity counts, or a turn not yet closed — which no corpus of the released engine writes; `shape.test.ts` holds those absences, and `dag-ui-sealed.spec.ts` every row the engine serves.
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
// llmlint: ignore-end[changed_behavior_has_e2e]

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
  const { pending, submit } = useUnlock({
    client,
    domain,
    nodeId,
    onRefused,
    onUnlocked,
    runId,
  });
  return (
    <form
      aria-label={`Unlock ${domain}`}
      className="sealed-unlock"
      method="post"
      onSubmit={(event) => {
        // The page's submit, so the key goes only into the unseal request's body;
        // a password manager still sees a login form submitted.
        event.preventDefault();
        // The field is `required`, so a submit always carries what was typed,
        // which the server alone judges.
        submit(String(new FormData(event.currentTarget).get("password")));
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
  const reading = useUnsealedConversation({
    client,
    domain,
    heldKey,
    nodeId,
    onRefused,
    runId,
  });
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
  files_changed: "File change",
};

// llmlint: ignore-block[changed_behavior_has_e2e] the unseal route answers the engine's instruction, message, reasoning, tool call and tool result items, each of which `dag-ui-sealed.spec.ts` reads whole; the kind word and a call with no input fall back to what the server served rather than to a blank, for an item a later engine adds.
function UnsealedEntry({ item }: { readonly item: UnsealedItem }) {
  const word = ITEM_WORDS[item.kind] ?? item.kind;
  const title =
    item.name === undefined || item.name === null || item.name === ""
      ? word
      : `${word} · ${item.name}`;
  // A call reads as what it was given, whole; every other item is the engine's
  // own line for it, which for words is the words themselves.
  const body =
    item.kind === "tool_call" && item.input !== undefined && item.input !== null
      ? JSON.stringify(item.input, null, 2)
      : item.description;
  return (
    <article aria-label={title} className="sealed-entry">
      <h4>{title}</h4>
      {item.summary === undefined ? (
        <pre>{body}</pre>
      ) : (
        <ChangeDiff patch={item.patch ?? null} summary={item.summary} />
      )}
    </article>
  );
}
// llmlint: ignore-end[changed_behavior_has_e2e]
