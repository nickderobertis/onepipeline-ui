import { cn } from "@oneharness/ui";
import {
  CircleCheck,
  CircleDashed,
  CirclePause,
  CircleSlash,
  CircleX,
  Hand,
  LoaderCircle,
  type LucideIcon,
  OctagonMinus,
  Unplug,
} from "lucide-react";
import type { RunState, RunStateWord } from "./run-model";

/**
 * Each word's own icon — the one table naming a state's icon, which the badge
 * and the navigation's run rows both draw from. Its colour is `styles.css`'s,
 * keyed by the same slug, so no two words share a shape or a colour — two words
 * of one family (Failed and Driver dead, both red) differ in shade.
 */
const ICONS: Readonly<Record<RunStateWord, LucideIcon>> = {
  Complete: CircleCheck,
  Failed: CircleX,
  Stopped: OctagonMinus,
  Unfinished: CircleSlash,
  "Waiting on you": Hand,
  "Driver dead": Unplug,
  Idle: CirclePause,
  Running: LoaderCircle,
};

/**
 * The slug `styles.css` keys a state's colour by, on `data-run-state`: the word
 * lowercased with every other run of characters a hyphen, `unknown` for a word
 * no rule reads.
 */
export const runStateSlug = (state: RunState): string =>
  state.known
    ? state.word.toLowerCase().replaceAll(/[^a-z]+/gu, "-")
    : "unknown";

/**
 * A state's icon, named by its word for assistive technology. Running turns as
 * a working graph card's icon does, so a run in motion never reads as a frozen
 * one.
 */
export function RunStateIcon({
  state,
  size,
}: {
  readonly state: RunState;
  readonly size: number;
}) {
  const Icon = state.known ? ICONS[state.word] : CircleDashed;
  return (
    <Icon
      aria-label={state.word}
      className={cn(state.known && state.word === "Running" && "spin")}
      role="img"
      size={size}
    />
  );
}

/**
 * The run's one state as a word with its icon and colour, and — for a run that has
 * not ended — its failed nodes counted beside it in the failure colour.
 *
 * The icon carries the word as its accessible name and the drawn word is hidden
 * from the accessibility tree, so the state is read once.
 */
export function RunStateBadge({
  state,
  large = false,
}: {
  readonly state: RunState;
  readonly large?: boolean;
}) {
  const size = large ? 16 : 13;
  return (
    <span className="run-state-group" data-large={large}>
      {/* biome-ignore lint/a11y/useSemanticElements: one reading named as a whole; `fieldset` is for controls. */}
      <span
        aria-label="Run state"
        className="run-state"
        data-run-state={runStateSlug(state)}
        role="group"
        title={state.word}
      >
        <RunStateIcon size={size} state={state} />
        <span aria-hidden="true">{state.word}</span>
      </span>
      {state.failed > 0 && (
        <span className="run-failures" title={`${state.failed} failed nodes`}>
          <CircleX aria-hidden="true" size={size} />
          {state.failed} failed
        </span>
      )}
    </span>
  );
}
