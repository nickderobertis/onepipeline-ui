import {
  ChevronRight,
  CornerLeftUp,
  Gavel,
  Power,
  SquareArrowOutUpRight,
  UserRound,
} from "lucide-react";
import { memo, useCallback, useId, useMemo } from "react";
import { Timestamp } from "../../lib/Timestamp";
import { formatDuration } from "../../lib/time";
import { ChangeLine } from "./ChangeLine";
import {
  cardTitle,
  type DispatchCard,
  groupTitle,
  type ListRow,
  rowsHeld,
  shownEntries,
  type TurnGroup,
} from "./dispatch-list";
import { CycleBlock } from "./EventList";
import { RowLabel, RowLabelIcon, type RowLabelKind } from "./event-category";

const ROLE_ICONS = {
  session: Power,
  worker: UserRound,
  supervisor: Gavel,
  verdict: Gavel,
} as const;

/** What the reader has done to the groups: which they opened or folded, and widened. */
export interface GroupState {
  readonly isOpen: (group: TurnGroup) => boolean;
  readonly onToggle: (group: TurnGroup, open: boolean) => void;
  readonly widened: ReadonlySet<string>;
  /** The first row shown of a group read from its newest rows back. */
  readonly from: ReadonlyMap<string, string>;
  readonly onWiden: (group: TurnGroup) => void;
  /** Which repeat blocks are open into every row they stand for. */
  readonly openBlocks: ReadonlySet<string>;
  readonly onToggleBlock: (id: string) => void;
}

/**
 * One dispatch, read as its turns: headed `Dispatch N` with when it began and how
 * many worker turns it took, and each turn a group that folds. A card another
 * record cut in two is followed by one marked as the rest of the same dispatch.
 */
export function DispatchCardView({
  card,
  groups,
  onOpen,
  onOpenJudgeRow,
  register,
  selectedItemId,
}: {
  readonly card: DispatchCard;
  readonly groups: GroupState;
  readonly onOpen: (id: string) => void;
  /**
   * What a row of a supervisor's or verdict judge's turn opens through, so the
   * drawer can tell a judge's own row from every other way an item is opened.
   */
  readonly onOpenJudgeRow: (id: string) => void;
  readonly register: (id: string, element: HTMLElement | null) => void;
  readonly selectedItemId?: string;
}) {
  return (
    <section
      aria-label={cardTitle(card)}
      className="dispatch-card"
      data-continued={card.continued}
    >
      <header className="dispatch-card-head">
        <h3>{card.label}</h3>
        {card.continued && <ContinuedMark />}
        <span className="dispatch-card-meta">
          {card.continued ? (
            <>
              same dispatch, from <Timestamp at={card.startedAt} />
            </>
          ) : (
            <>
              <Timestamp at={card.startedAt} /> ·{" "}
              {card.turns === 1 ? "1 turn" : `${card.turns} turns`}
            </>
          )}
        </span>
      </header>
      {card.groups.map((group) => (
        <TurnGroupView
          dispatch={card.label}
          from={groups.from.get(group.id)}
          group={group}
          key={group.id}
          onOpen={onOpen}
          onOpenJudgeRow={onOpenJudgeRow}
          open={groups.isOpen(group)}
          onToggle={groups.onToggle}
          onWiden={groups.onWiden}
          onToggleBlock={groups.onToggleBlock}
          openBlocks={groups.openBlocks}
          register={register}
          selectedItemId={selectedItemId}
          widened={groups.widened.has(group.id)}
        />
      ))}
    </section>
  );
}

/** Says that a card or a turn is the rest of the one above the record between them. */
function ContinuedMark() {
  return (
    <span className="continued-mark">
      <CornerLeftUp aria-hidden="true" size={10} />
      continued
    </span>
  );
}

/** Each kind a group's rows are, with how many rows are of it, in first-seen order. */
function kindCounts(rows: readonly ListRow[]) {
  const counts = new Map<RowLabelKind, number>();
  for (const row of rows)
    counts.set(row.label, (counts.get(row.label) ?? 0) + 1);
  return [...counts.entries()];
}

function TurnGroupView({
  dispatch,
  from,
  group,
  open,
  onToggle,
  onOpen,
  onOpenJudgeRow,
  onWiden,
  onToggleBlock,
  openBlocks,
  register,
  selectedItemId,
  widened,
}: {
  /** The dispatch the turn is of, which each of its rows names. */
  readonly dispatch: string;
  readonly from: string | undefined;
  readonly group: TurnGroup;
  readonly open: boolean;
  readonly onToggle: (group: TurnGroup, open: boolean) => void;
  readonly onOpen: (id: string) => void;
  readonly onOpenJudgeRow: (id: string) => void;
  readonly onWiden: (group: TurnGroup) => void;
  readonly onToggleBlock: (id: string) => void;
  readonly openBlocks: ReadonlySet<string>;
  readonly register: (id: string, element: HTMLElement | null) => void;
  readonly selectedItemId?: string;
  readonly widened: boolean;
}) {
  const title = groupTitle(group);
  const Icon = ROLE_ICONS[group.role];
  // A ruling's rows are its judge's own; the turn's header still opens as any does.
  const openRow =
    group.role === "supervisor" || group.role === "verdict"
      ? onOpenJudgeRow
      : onOpen;
  const counts = useMemo(() => kindCounts(group.rows), [group.rows]);
  // Cut by entries, and counted by the rows those entries hold: a block past the
  // cut is every row it stands for.
  const [start, end] = widened
    ? [0, group.entries.length]
    : shownEntries(group, from);
  const earlier = rowsHeld(group.entries.slice(0, start));
  const rest = rowsHeld(group.entries.slice(end));
  const duration =
    group.continued ||
    group.startedAt === undefined ||
    group.endedAt === undefined
      ? undefined
      : Date.parse(group.endedAt) - Date.parse(group.startedAt);
  const named = [
    group.word === undefined ? title : `${title} · ${group.word}`,
    ...(group.continued ? ["continued"] : []),
  ].join(", ");
  return (
    <section
      aria-current={
        selectedItemId !== undefined && selectedItemId === group.opener
          ? "true"
          : undefined
      }
      aria-label={named}
      className="turn-group"
      data-open={open}
      data-role={group.role}
      data-selected={
        selectedItemId !== undefined && selectedItemId === group.opener
      }
    >
      <div className="turn-group-bar">
        <button
          aria-expanded={open}
          className="turn-group-head"
          onClick={() => onToggle(group, !open)}
          type="button"
        >
          <ChevronRight
            aria-hidden="true"
            className="turn-group-chevron size-3"
          />
          <Icon aria-hidden="true" className="turn-group-role size-3" />
          <span className="turn-group-title">{title}</span>
          {group.word !== undefined && (
            <span className="turn-group-word">· {group.word}</span>
          )}
          {group.continued && <ContinuedMark />}
          {!open && counts.length > 0 && (
            <span className="turn-group-counts">
              {counts.map(([kind, count]) => (
                <span
                  className={`turn-group-count row-label-${kind}`}
                  data-kind={kind}
                  key={kind}
                >
                  <RowLabelIcon kind={kind} />
                  {count}
                </span>
              ))}
            </span>
          )}
          <span className="turn-group-meta">
            {group.startedAt !== undefined && (
              <Timestamp at={group.startedAt} />
            )}
            {duration !== undefined &&
              !Number.isNaN(duration) &&
              ` · ${formatDuration(Math.max(0, duration))}`}
            {group.sealedUsage !== undefined && ` · ${group.sealedUsage}`}
          </span>
        </button>
        {/* The turn itself, opened at its start: what a turn with no row of its
            own — its history lost, or not written yet — is reached by. */}
        {group.opener !== undefined && (
          <button
            aria-label={`Open ${title}`}
            className="turn-group-open"
            onClick={() => {
              if (group.opener !== undefined) onOpen(group.opener);
            }}
            title={`Open ${title}`}
            type="button"
          >
            <SquareArrowOutUpRight aria-hidden="true" className="size-3" />
          </button>
        )}
      </div>
      {/* Every row is in the list, and only the shown ones are drawn whole: a
          folded group's rows and those past the first few stay as bare hidden
          rows, named and worded, so the list still holds every record without a
          long node's thousands of unseen labels, glyphs and times weighing on
          its page. */}
      <div className="turn-group-rows" hidden={!open}>
        {open && earlier > 0 && (
          <button
            className="turn-group-more"
            onClick={() => onWiden(group)}
            type="button"
          >
            Show {earlier} earlier
          </button>
        )}
        {group.entries.map((entry, at) => {
          const shown = open && at >= start && at < end;
          const row = (listed: ListRow, visible: boolean) => (
            <GroupRow
              dispatch={dispatch}
              hidden={!visible}
              key={listed.id}
              onOpen={openRow}
              register={register}
              row={listed}
              selected={
                selectedItemId !== undefined &&
                (listed.id === selectedItemId ||
                  listed.aliases.includes(selectedItemId))
              }
            />
          );
          if (entry.kind === "row") return row(entry.row, shown);
          // A block past the cut, or in a folded group, still holds its rows.
          if (!shown) return entry.members.map((member) => row(member, false));
          const expanded = openBlocks.has(entry.block.id);
          const passed = new Set(entry.pass.map(({ id }) => id));
          return (
            <CycleBlock
              entry={{
                entryKind: "cycle",
                group: entry.block,
                entries: [],
                expanded,
              }}
              key={entry.block.id}
              onToggle={() => onToggleBlock(entry.block.id)}
            >
              {entry.members.map((member) =>
                row(member, expanded || passed.has(member.id)),
              )}
            </CycleBlock>
          );
        })}
        {open && rest > 0 && (
          <button
            className="turn-group-more"
            onClick={() => onWiden(group)}
            type="button"
          >
            Show {rest} more
          </button>
        )}
      </div>
    </section>
  );
}

/**
 * One row of a turn: its kind's label, what happened, and when — a tool call as
 * its tool, muted, the description its input gave and the command in monospace,
 * on one line cut with an ellipsis.
 */
const GroupRow = memo(function GroupRow({
  dispatch,
  hidden,
  row,
  selected,
  register,
  onOpen,
}: {
  readonly dispatch: string;
  /** Drawn but not shown: in a folded group, or past the rows a group shows. */
  readonly hidden: boolean;
  readonly row: ListRow;
  readonly selected: boolean;
  readonly register: (id: string, element: HTMLElement | null) => void;
  readonly onOpen: (id: string) => void;
}) {
  const { id } = row;
  // Only a shown row is a place the reading cursor can stand.
  const registered = useCallback(
    (element: HTMLElement | null) => register(id, hidden ? null : element),
    [register, id, hidden],
  );
  const labelId = useId();
  const failed = row.status === "failed";
  const journalSeq =
    row.row.rowKind === "event" ? row.row.event.seq : undefined;
  if (hidden)
    return (
      <article
        aria-label={row.title}
        className="transcript-item group-row"
        data-dispatch-group={dispatch}
        data-journal-seq={journalSeq}
        data-kind={row.label}
        data-row-id={row.id}
        data-status={row.status}
        hidden
        ref={registered}
      >
        {row.title}
      </article>
    );
  return (
    <article
      aria-current={selected ? "true" : undefined}
      aria-label={row.title}
      className="transcript-item group-row"
      data-dispatch-group={dispatch}
      data-kind={row.label}
      data-journal-seq={journalSeq}
      data-row-id={row.id}
      data-selected={selected}
      data-status={row.status}
      ref={registered}
    >
      <button
        aria-describedby={labelId}
        aria-label={`Open ${row.title}${failed ? " (failed)" : ""}`}
        onClick={() => onOpen(row.id)}
        type="button"
      >
        <RowLabel id={labelId} kind={row.label} />
        <span className="group-row-text" title={row.title}>
          {row.tool !== undefined && (
            <span className="group-row-tool">{row.tool}</span>
          )}
          {row.lead !== undefined && (
            <span className="group-row-lead">{row.lead}</span>
          )}
          {row.change !== undefined ? (
            <ChangeLine change={row.change} />
          ) : row.command !== undefined ? (
            <code className="group-row-command">{row.command}</code>
          ) : row.tool === undefined && row.lead === undefined ? (
            row.title
          ) : null}
          {failed && <span className="group-row-status">failed</span>}
          {row.row.rowKind === "span" && row.status !== undefined && (
            <span className="group-row-state">{row.status}</span>
          )}
        </span>
        <span className="group-row-time">
          {row.at !== undefined && <Timestamp at={row.at} />}
        </span>
      </button>
    </article>
  );
});
