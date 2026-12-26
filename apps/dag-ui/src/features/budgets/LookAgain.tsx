import { Hint } from "@onebudgetspec/ui/lists";
import { Button } from "@oneharness/ui";
import { RefreshCw } from "lucide-react";
import { Timestamp } from "../../lib/Timestamp";
import type { BudgetLooks } from "./useBudgetLooks";

/** When newer results were last looked for, and the button that looks now. */
export function LookAgain({ looks }: { readonly looks: BudgetLooks }) {
  // A run that was never read says so where its budgets would stand.
  const failed =
    looks.lookError ?? (looks.run === undefined ? undefined : looks.error);
  return (
    <span className="budget-look">
      <span role="status">
        {looks.looking ? (
          "Looking for newer results…"
        ) : looks.lookedAt === undefined ? null : (
          <>
            Looked <Timestamp at={looks.lookedAt} relative />
          </>
        )}
      </span>
      {failed !== undefined && (
        <span>
          Last look failed{" "}
          <Hint label="Why the last look failed">{failed.message}</Hint>
        </span>
      )}
      <Button
        aria-label="Look for newer budget results"
        disabled={looks.looking}
        onClick={looks.look}
        size="sm"
        type="button"
        variant="outline"
      >
        <RefreshCw size={14} />
      </Button>
    </span>
  );
}
