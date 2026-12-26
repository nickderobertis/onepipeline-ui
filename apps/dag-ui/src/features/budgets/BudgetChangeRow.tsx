import {
  formatChange,
  formatSigma,
  formatTime,
  formatValue,
} from "@onebudgetspec/ui";
import { RangeStrip } from "@onebudgetspec/ui/charts";
import { Hint } from "@onebudgetspec/ui/lists";
import type { BudgetRow } from "@onepipeline-ui/dag-model";
import { ChevronRight } from "lucide-react";
import { type ReactNode, useState } from "react";
import { type Verdict, verdictOf } from "./budget-model";
import { BudgetLink, HostLink } from "./links";
import { useNarrow } from "./useNarrow";

/**
 * What one node did to one budget: its baseline and its own value beside where
 * they stand in the expected range, the change and its size, and what became of
 * it since. On a phone a row folds to its name and how much it changed.
 */
export function BudgetChangeRow({
  row,
  children,
}: {
  readonly row: BudgetRow;
  /** What the place that lists it adds, such as the node that made the change. */
  readonly children?: ReactNode;
}) {
  const narrow = useNarrow();
  const [open, setOpen] = useState(false);
  const verdict = verdictOf(row);
  const change = row.change
    ? formatChange(row.change, row.measure_unit)
    : undefined;
  const summary = (
    <span className="budget-change">
      {change !== undefined && <span>{change}</span>}
      <span>
        <VerdictMark row={row} />
        {verdict.word}
        {row.change ? ` · ${formatSigma(row.change.noise_ratio)}` : ""}
        {/* A folded row is a button, which holds no other. */}
        {!narrow && <Why row={row} verdict={verdict} />}
      </span>
    </span>
  );
  const facts = (
    <>
      <div className="budget-figures">
        <Figures row={row} />
        {row.current !== undefined && row.current !== null && (
          <RangeStrip row={row} />
        )}
      </div>
      {!narrow && summary}
      <div className="budget-facts">
        <Since row={row} verdict={verdict} />
        {narrow && <Why row={row} verdict={verdict} />}
        {row.measured_at && (
          <time dateTime={row.measured_at}>{formatTime(row.measured_at)}</time>
        )}
        <OwnLink row={row} />
        {children}
      </div>
    </>
  );
  return (
    <li className="budget-row" data-budget={row.id} data-state={row.state}>
      {narrow ? (
        <>
          <button
            aria-expanded={open}
            className="budget-fold"
            onClick={() => setOpen(!open)}
            type="button"
          >
            <ChevronRight aria-hidden="true" data-open={open} size={14} />
            <span className="budget-name">{row.id}</span>
            {summary}
          </button>
          {open && (
            <div className="budget-opened">
              <BudgetLink row={row} />
              <Where row={row} />
              {facts}
            </div>
          )}
        </>
      ) : (
        <>
          <div className="budget-title">
            <BudgetLink row={row} />
            <Where row={row} />
          </div>
          {facts}
        </>
      )}
    </li>
  );
}

/** Which way worse lies, over the drawings of the rows below it. */
export function BudgetAxis() {
  return (
    <div aria-hidden="true" className="budget-axis">
      <span className="budget-axis-sides">
        <span>← better</span>
        <span>worse →</span>
      </span>
    </div>
  );
}

function Where({ row }: { readonly row: BudgetRow }) {
  return <span className="budget-where">{row.path.join("/") || row.file}</span>;
}

/** The baseline and this change's own value, in one unit. */
function Figures({ row }: { readonly row: BudgetRow }) {
  const { baseline, current, measure_unit: unit } = row;
  if (current === undefined || current === null)
    return <span className="budget-values">No result</span>;
  return (
    <span className="budget-values">
      {baseline && (
        <>
          <span>{formatValue(baseline.mean, unit)}</span>
          <span aria-hidden="true"> → </span>
          <span className="sr-only"> to </span>
        </>
      )}
      <strong>{formatValue(current, unit)}</strong>
    </span>
  );
}

/** The one coloured mark of a verdict: every word beside it stays plain. */
function VerdictMark({ row }: { readonly row: BudgetRow }) {
  if (row.state !== "worse" && row.state !== "better") return null;
  return (
    <span aria-hidden="true" className={`obs-glyph obs-glyph-${row.state}`}>
      {row.state === "worse" ? "▲ " : "▼ "}
    </span>
  );
}

/** What became of the change since. */
function Since({
  row,
  verdict,
}: {
  readonly row: BudgetRow;
  readonly verdict: Verdict;
}) {
  const { regression, measure_unit: unit } = row;
  const limit = row.state === "accepted" ? regression?.limit : undefined;
  return (
    <>
      {limit && (
        <span>
          Limit {formatValue(limit.from, unit)} → {formatValue(limit.to, unit)}
        </span>
      )}
      {verdict.commit !== undefined && (
        <HostLink
          label={`Commit ${verdict.commit.sha.slice(0, 7)}: ${verdict.commit.summary}`}
          url={verdict.commit.url}
        >
          <code>{verdict.commit.sha.slice(0, 7)}</code>
        </HostLink>
      )}
    </>
  );
}

/** Why a row reads as it does, where its word alone does not say. */
function Why({
  row,
  verdict,
}: {
  readonly row: BudgetRow;
  readonly verdict: Verdict;
}) {
  const { unconfirmed, reason, measure_unit: unit } = row;
  return (
    <>
      {unconfirmed && (
        <Hint label={`Why ${row.id} reads normal`}>
          It read worse at first: {formatValue(unconfirmed.value, unit)} at{" "}
          {formatTime(unconfirmed.measured_at)}. Later base results did not
          confirm it: their level is {formatValue(unconfirmed.later.mean, unit)}{" "}
          over {unconfirmed.later.measurements} measurements.
        </Hint>
      )}
      {reason && (
        <Hint label={`Why ${row.id} is ${verdict.word.toLowerCase()}`}>
          {reason}
        </Hint>
      )}
    </>
  );
}

/** The result's own link, else its budget's. */
function OwnLink({ row }: { readonly row: BudgetRow }) {
  const link = row.result_link ?? row.link;
  if (!link) return null;
  return <HostLink url={link.url}>{link.label}</HostLink>;
}
