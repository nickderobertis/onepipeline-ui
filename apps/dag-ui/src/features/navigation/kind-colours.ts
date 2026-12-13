import { useCallback, useSyncExternalStore } from "react";

/**
 * The colours a run kind defaults to: distinguishable from one another, and
 * each more saturated than any state colour `styles.css` declares, so a row's
 * kind line is its one strong colour and its state icon reads second.
 */
export const KIND_PALETTE: readonly string[] = [
  "#d6453d",
  "#e07b1f",
  "#c9a01a",
  "#5ea524",
  "#1fa67a",
  "#1e9bb8",
  "#3b6fd9",
  "#7a4fd6",
  "#b73fd6",
  "#d6417f",
];

/** The neutral grey of runs with no kind: outside the palette, so no kind defaults to it. */
export const NO_KIND_COLOUR = "#8b919c";

/** Where a browser remembers a kind's colour, keyed by the kind's own text. */
const KIND_KEY_PREFIX = "dag-ui.kind-colour.";
/**
 * Where it remembers the colour of runs with no kind: a key that does not start
 * with {@link KIND_KEY_PREFIX}, so no kind's text can name it.
 */
const NO_KIND_KEY = "dag-ui.no-kind-colour";

const storageKey = (kind: string | null): string =>
  kind === null ? NO_KIND_KEY : `${KIND_KEY_PREFIX}${kind}`;

/**
 * A kind's default colour, taken from its text alone (FNV-1a over its UTF-16
 * units), so one kind reads the same on every page and in every browser until a
 * person picks another.
 */
export function defaultKindColour(kind: string | null): string {
  if (kind === null) return NO_KIND_COLOUR;
  let hash = 0x811c9dc5;
  for (let index = 0; index < kind.length; index += 1) {
    hash ^= kind.charCodeAt(index);
    hash = Math.imul(hash, 0x01000193) >>> 0;
  }
  return KIND_PALETTE[hash % KIND_PALETTE.length] ?? NO_KIND_COLOUR;
}

/** A stored colour, read as what `<input type="color">` takes: `#rrggbb`. */
const HEX = /^#[0-9a-f]{6}$/u;

function stored(kind: string | null): string | undefined {
  try {
    const value = window.localStorage.getItem(storageKey(kind));
    return value !== null && HEX.test(value) ? value : undefined;
  } catch {
    return undefined;
  }
}

/** Every mounted reader of a colour, told when one is chosen here. */
const listeners = new Set<() => void>();
/** Bumped on every choice, so a reader re-reads storage. */
let version = 0;

/** Choices this page made that storage refused to keep, held for its lifetime. */
const unstored = new Map<string | null, string>();

function subscribe(onChange: () => void): () => void {
  listeners.add(onChange);
  // A choice made in another tab of this view applies here too.
  const elsewhere = () => {
    version += 1;
    onChange();
  };
  window.addEventListener("storage", elsewhere);
  return () => {
    listeners.delete(onChange);
    window.removeEventListener("storage", elsewhere);
  };
}

/** The colour each kind is drawn in, and the one way a person changes it. */
export interface KindColours {
  /** A kind's colour — `null` for runs with no kind: its chosen one, else its default. */
  readonly colourOf: (kind: string | null) => string;
  /** Choose `colour` for `kind`, at once for every row and swatch, and across a reload. */
  readonly choose: (kind: string | null, colour: string) => void;
}

/** Read and choose the colours kinds are drawn in. */
export function useKindColours(): KindColours {
  // Re-rendered whenever a colour is chosen, here or in another tab.
  const current = useSyncExternalStore(
    subscribe,
    () => version,
    () => version,
  );
  // A new function for every choice, so whatever was handed the old one redraws.
  // biome-ignore lint/correctness/useExhaustiveDependencies: `current` is the choice the colours are read under.
  const colourOf = useCallback(
    (kind: string | null) =>
      stored(kind) ?? unstored.get(kind) ?? defaultKindColour(kind),
    [current],
  );
  const choose = useCallback((kind: string | null, colour: string) => {
    const value = colour.toLowerCase();
    if (!HEX.test(value)) return;
    try {
      window.localStorage.setItem(storageKey(kind), value);
    } catch {
      // Refused storage costs the memory across a reload and nothing else.
      unstored.set(kind, value);
    }
    version += 1;
    for (const listener of listeners) listener();
  }, []);
  return { colourOf, choose };
}
