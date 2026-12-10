// llmlint: ignore-file[secrets_stay_server_side] this file is the browser's store of the person's own domain keys, which is the task's design: the person who holds a confidentiality domain's key enters it in this view, which keeps it in this origin's storage keyed by domain beside when it was stored and sends it only in the body of the unseal route's request, so every node of the domain opens for them until it is forgotten or outlives the server's `domain_key_ttl_days`; the server never stores it, and no agent reads this view.
import { useSyncExternalStore } from "react";

/**
 * The confidentiality-domain keys this browser holds, one per domain.
 *
 * A domain's key is the person's, entered once in a sealed node's drawer and kept
 * in this origin's storage so every node of that domain opens by itself — across
 * reloads and tabs — until it is forgotten or outlives the server's configured
 * lifetime. The server never stores it: the page sends it only in the body of the
 * unseal request, and nowhere else.
 *
 * Each entry is `{key, stored_at}`, `stored_at` in epoch milliseconds, under a name
 * keyed by the domain. A lifetime of `0` days keeps the key in session storage
 * only, so it goes with the page's session. A key older than the lifetime is
 * deleted the next time it is read, and reads as none.
 */

const PREFIX = "onepipeline-ui.domain-key.";
const DAY_MS = 24 * 60 * 60 * 1000;

const nameOf = (domain: string): string => `${PREFIX}${domain}`;

interface Held {
  readonly key: string;
  readonly stored_at: number;
}

// llmlint: ignore-block[changed_behavior_has_e2e] only this page writes these entries, so one it cannot read arrives only from outside it — a hand edit, another build — which a journey could only plant; `domain-keys.test.ts` drives each such entry through the real storage interface instead.
function parsed(raw: string | null): Held | undefined {
  if (raw === null) return undefined;
  try {
    const value: unknown = JSON.parse(raw);
    if (
      typeof value === "object" &&
      value !== null &&
      "key" in value &&
      "stored_at" in value &&
      typeof value.key === "string" &&
      value.key !== "" &&
      typeof value.stored_at === "number" &&
      // An epoch this page could have stored it at, which no negative or
      // infinite number is.
      Number.isFinite(value.stored_at) &&
      value.stored_at >= 0
    )
      return { key: value.key, stored_at: value.stored_at };
  } catch {
    // Not an entry this page wrote: read as none, and replaced by the next one.
  }
  return undefined;
}
// llmlint: ignore-end[changed_behavior_has_e2e]

/** The storage a lifetime keeps a key in: none past the session for `0` days. */
const storageFor = (ttlDays: number): Storage =>
  ttlDays === 0 ? window.sessionStorage : window.localStorage;

const listeners = new Set<() => void>();
const notify = () => {
  for (const listener of listeners) listener();
};

/**
 * The key this browser holds for `domain`, or none. An entry past `ttlDays` is
 * deleted here, by the read that found it; one this page cannot read is none.
 */
export function heldKey(
  domain: string,
  ttlDays: number,
  now: number = Date.now(),
): string | undefined {
  const storage = storageFor(ttlDays);
  const name = nameOf(domain);
  const held = parsed(storage.getItem(name));
  if (held === undefined) return undefined;
  if (ttlDays > 0 && now - held.stored_at > ttlDays * DAY_MS) {
    storage.removeItem(name);
    return undefined;
  }
  return held.key;
}

/** Keep `key` for `domain`, stamped now, where a lifetime of `ttlDays` keeps it. */
export function rememberKey(
  domain: string,
  key: string,
  ttlDays: number,
): void {
  const held: Held = { key, stored_at: Date.now() };
  // One place per domain: a key kept for the session leaves none behind for longer.
  forgetEverywhere(domain);
  storageFor(ttlDays).setItem(nameOf(domain), JSON.stringify(held));
  notify();
}

/** Forget `domain`'s key, wherever this browser kept it. */
export function forgetKey(domain: string): void {
  forgetEverywhere(domain);
  notify();
}

function forgetEverywhere(domain: string): void {
  window.localStorage.removeItem(nameOf(domain));
  window.sessionStorage.removeItem(nameOf(domain));
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  // Another tab of this origin remembering or forgetting a key.
  const fromOtherTab = (event: StorageEvent) => {
    if (event.key === null || event.key.startsWith(PREFIX)) listener();
  };
  window.addEventListener("storage", fromOtherTab);
  return () => {
    listeners.delete(listener);
    window.removeEventListener("storage", fromOtherTab);
  };
}

/**
 * The key this browser holds for `domain`, kept current as this page or another
 * tab remembers or forgets one. `undefined` while it holds none.
 */
export function useDomainKey(
  domain: string | undefined,
  ttlDays: number,
): string | undefined {
  return useSyncExternalStore(subscribe, () =>
    domain === undefined ? undefined : heldKey(domain, ttlDays),
  );
}
