import type { NodeBudgets } from "@onepipeline-ui/dag-model";
import { NodeBudgetsLine } from "./BudgetCounts";

/**
 * What a card's node did to its repository's budgets, in the one line the layout
 * grew the card by. Its explanation opens without opening the node under it.
 */
export function BudgetCardLine({
  budgets,
  lookedAt,
}: {
  readonly budgets: NodeBudgets;
  readonly lookedAt?: string;
}) {
  return (
    // biome-ignore lint/a11y/noStaticElementInteractions: it takes no action of its own; it only keeps a press on the line's own tooltip button from also being a press on the card behind it.
    // biome-ignore lint/a11y/useKeyWithClickEvents: the card behind it opens on a pointer press alone, so there is no key press to keep from it.
    <span
      className="node-budgets nodrag nopan"
      onClick={(event) => {
        if (event.target instanceof Element && event.target.closest("button"))
          event.stopPropagation();
      }}
    >
      <NodeBudgetsLine
        budgets={budgets}
        {...(lookedAt === undefined ? {} : { lookedAt })}
      />
    </span>
  );
}
