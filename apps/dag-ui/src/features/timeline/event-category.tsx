// llmlint: ignore-file[feature_code_colocated] the vocabulary is not this feature's to keep: `apps/dag-ui-e2e` reads the same categories to assert what the timeline plots, and a workspace project may not reach into another's source — so a copy here would be a second declaration of one closed set, and the two would drift silently in the direction of a journey that still passes. What is genuinely this feature's, the glyph and the styling each category is drawn as, is declared in this file and nowhere else; the import and the re-export below are one decision rather than two, which is why this is answered for the module rather than at either site.
import {
  EVENT_CATEGORIES,
  type EventCategory,
  type EventType,
  eventCategoryLabel,
  isRowKind,
  type RowKind,
  rowKindWord,
} from "@onepipeline-ui/timeline-categories";
import {
  Brain,
  Circle,
  ClipboardList,
  FileDiff,
  GitBranch,
  GitPullRequest,
  Hourglass,
  type LucideIcon,
  MessageSquareText,
  MessagesSquare,
  Milestone,
  Power,
  RotateCcw,
  ShieldCheck,
  TriangleAlert,
  UserRoundCheck,
  Wrench,
} from "lucide-react";

/**
 * The category scheme, re-exported so this app's modules read it from the place
 * they already read the drawing from.
 *
 * The vocabulary itself is `@onepipeline-ui/timeline-categories`, shared with the
 * journeys that count it; what is declared here is what draws it.
 */
export {
  DEFAULT_EVENT_CATEGORY,
  EVENT_CATEGORIES,
  type EventCategory,
  eventCategory,
  eventCategoryLabel,
} from "@onepipeline-ui/timeline-categories";

/**
 * The glyph each category is drawn as, keyed by the closed vocabulary above so a
 * category added there fails to compile until it has one of its own.
 */
const CATEGORY_ICONS: Readonly<Record<EventCategory, LucideIcon>> = {
  recovery: RotateCcw,
  failure: TriangleAlert,
  human: UserRoundCheck,
  planning: ClipboardList,
  contention: Hourglass,
  verification: ShieldCheck,
  publication: GitPullRequest,
  repository: GitBranch,
  session: MessagesSquare,
  lifecycle: Milestone,
  activity: Circle,
};

/**
 * One category's glyph, wherever the reader meets a record of it.
 *
 * Presentational on purpose: the marker it sits in is a button that already carries
 * the record's own name, and the transcript row beside it is an article with the
 * same name, so an accessible name here would announce the same record twice and say
 * nothing the label does not.
 *
 * It carries no attribute naming its category either. There would be nothing for a
 * reader in one, and a journey that read it would be asserting the label rather than
 * the drawing — passing on a glyph swapped for the wrong one. So the journeys compare
 * the shapes drawn inside the `svg`, which is what the reader is actually looking at.
 */
export function EventCategoryIcon({
  category,
  className = "size-3",
}: {
  readonly category: EventCategory;
  readonly className?: string;
}) {
  const Icon = CATEGORY_ICONS[category];
  return <Icon aria-hidden="true" className={className} />;
}

/**
 * The glyph each of a dispatch's row kinds is drawn as — each its own, and
 * none a category's, so a row's kind is told by its glyph as well as its colour.
 */
const ROW_KIND_ICONS: Readonly<Record<RowKind, LucideIcon>> = {
  tool: Wrench,
  message: MessageSquareText,
  reasoning: Brain,
  "file-change": FileDiff,
  "session-record": Power,
};

/** What one row's label is read under: a row kind, or another record's category. */
export type RowLabelKind = RowKind | Exclude<EventCategory, "session">;

/**
 * One row's label: its glyph before its whole word, both in its kind's colour,
 * in the small uppercase type the base `EVENT` label is set in. A category other
 * than a row kind keeps its own glyph and the base label's colour.
 *
 * The word is the label's accessible text; the glyph is presentational, as every
 * category glyph here is. On a phone the glyph is all that is painted, and the word
 * stays for a screen reader (`.row-label-word`).
 */
export function RowLabel({
  kind,
  className = "",
  id,
}: {
  readonly kind: RowLabelKind;
  readonly className?: string;
  /** What a row's button names this by, as its description. */
  readonly id?: string;
}) {
  const Icon = isRowKind(kind) ? ROW_KIND_ICONS[kind] : CATEGORY_ICONS[kind];
  return (
    <span
      className={`eyebrow row-label row-label-${kind} ${className}`.trim()}
      id={id}
    >
      <Icon aria-hidden="true" className="size-3" />
      <span className="row-label-word">
        {isRowKind(kind) ? rowKindWord(kind) : eventCategoryLabel(kind)}
      </span>
    </span>
  );
}

/**
 * A span row's glyph, by the type its filter knows it by: painted where the row's
 * word is not (`.row-icon-narrow`).
 */
export function RowIcon({ type }: { readonly type: EventType }) {
  const category = EVENT_CATEGORIES.find((name) => name === type);
  const Icon = isRowKind(type)
    ? ROW_KIND_ICONS[type]
    : CATEGORY_ICONS[category ?? "activity"];
  return <Icon aria-hidden="true" className="row-icon-narrow size-3" />;
}

/** A row kind's glyph alone, for a folded group's per-kind counts. */
export function RowLabelIcon({ kind }: { readonly kind: RowLabelKind }) {
  const Icon = isRowKind(kind) ? ROW_KIND_ICONS[kind] : CATEGORY_ICONS[kind];
  return <Icon aria-hidden="true" className="size-[11px]" />;
}
