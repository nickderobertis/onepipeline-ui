// MOCK (spike-visual, confidentiality domains). Throwaway: a hard-coded domain per
// node and the shape a sealed node's activity would be served as. The real build
// reads both from the SDK; nothing here lands.
import { Badge, Button } from "@oneharness/ui";
import { KeyRound, Lock, LockOpen, Trash2 } from "lucide-react";
import { createContext, useContext, useState } from "react";

const SEALED: Readonly<Record<string, string>> = { "phi-reconcile": "phi" };

export const sealedDomain = (node: string): string | undefined => SEALED[node];

// The browser holds a domain's key once; every sealed node of that domain then
// unlocks by itself, across reloads and tabs, until the key is forgotten.
const keyName = (domain: string) => `onepipeline.domain-key.${domain}`;
export const heldKey = (domain: string): boolean =>
  window.localStorage.getItem(keyName(domain)) !== null;
export const rememberKey = (domain: string, key: string): void =>
  window.localStorage.setItem(keyName(domain), key);
export const forgetKey = (domain: string): void =>
  window.localStorage.removeItem(keyName(domain));

export const SealedDomain = createContext<string | undefined>(undefined);
export const useSealedDomain = () => useContext(SealedDomain);

const TOOL_CATEGORY: Readonly<Record<string, string>> = {
  Read: "file read",
  Glob: "file search",
  Grep: "file search",
  Bash: "shell",
  Edit: "file edit",
  Write: "file edit",
};

/** What one sealed row shows: its shape, never its content. */
export function sealedShape(tool: string | undefined, text: string): string {
  if (tool !== undefined)
    return `${TOOL_CATEGORY[tool] ?? "other"} call`;
  return `${text.length.toLocaleString("en-US")} characters`;
}

/** The sealed turn's usage, as the shape record would carry it. */
export const SEALED_TURN_USAGE = "18,400 in · 2,310 out tokens";

const COUNTS: readonly (readonly [string, string])[] = [
  ["Turns", "1 (ended)"],
  ["Tool calls", "3 · file read 1, shell 1, file search 1"],
  ["Messages", "3"],
  ["Reasoning", "2"],
  ["Tokens", SEALED_TURN_USAGE],
  ["Active", "1m 19s · last activity 08:52:01"],
];

export function DomainBadge({ domain }: { readonly domain: string }) {
  return (
    <Badge
      aria-label={`Sealed in domain ${domain}`}
      className="sealed-domain-badge"
      variant="outline"
    >
      <Lock aria-hidden="true" size={10} />
      {domain}
    </Badge>
  );
}

/** The drawer for an item of a sealed node: shape, counts, and the lock. */
export function SealedDrawer({
  domain,
  onUnlock,
}: {
  readonly domain: string;
  readonly onUnlock: () => void;
}) {
  const [key, setKey] = useState("");
  return (
    <section aria-label={`Sealed in ${domain}`} className="sealed-drawer">
      <h3>
        <Lock aria-hidden="true" size={16} /> Content sealed in{" "}
        <DomainBadge domain={domain} />
      </h3>
      <p>
        This node ran in the confidentiality domain <strong>{domain}</strong>.
        Its conversation is recorded whole and encrypted at rest; the manager,
        the monitor, other workers and this view see only that it is active and
        the shape of what it did.
      </p>
      <dl className="sealed-counts">
        {COUNTS.map(([term, value]) => (
          <div key={term}>
            <dt>{term}</dt>
            <dd>{value}</dd>
          </div>
        ))}
      </dl>
      <form
        className="sealed-unlock"
        onSubmit={(event) => {
          event.preventDefault();
          if (key.trim() === "") return;
          rememberKey(domain, key.trim());
          onUnlock();
        }}
      >
        <label htmlFor="sealed-key">
          <KeyRound aria-hidden="true" size={14} /> Set the {domain} domain key
          in this browser to read this node and every other {domain} node
        </label>
        <div>
          <input
            aria-label={`Domain key for ${domain}`}
            autoComplete="off"
            id="sealed-key"
            onChange={(event) => setKey(event.target.value)}
            placeholder="AGE-SECRET-KEY-…"
            type="password"
            value={key}
          />
          <Button type="submit">
            <KeyRound aria-hidden="true" /> Remember key
          </Button>
        </div>
        <small>
          Set once: this browser keeps the key and opens every {domain} node by
          itself, across reloads and tabs, until you forget it.
        </small>
      </form>
    </section>
  );
}

export function UnlockedBar({
  domain,
  onForget,
}: {
  readonly domain: string;
  readonly onForget: () => void;
}) {
  return (
    <div className="sealed-unlocked" role="status">
      <LockOpen aria-hidden="true" size={14} />
      <span>
        Unlocked automatically with the {domain} key this browser holds
      </span>
      <Button
        onClick={() => {
          forgetKey(domain);
          onForget();
        }}
        size="sm"
        variant="ghost"
      >
        <Trash2 aria-hidden="true" /> Forget key
      </Button>
    </div>
  );
}
