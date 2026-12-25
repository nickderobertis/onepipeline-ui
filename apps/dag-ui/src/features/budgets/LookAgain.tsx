import { Hint } from "@onebudgetspec/ui/lists";
import { Button } from "@oneharness/ui";
import { RefreshCw } from "lucide-react";
import { Timestamp } from "../../lib/Timestamp";
import type { BudgetLooks } from "./useBudgetLooks";

/** When newer results were last looked for, and the button that looks now. */
export function LookAgain({ looks }: { readonly looks: BudgetLooks }) {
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
      {looks.lookError !== undefined && (
        <span>
          Last look failed{" "}
          <Hint label="Why the last look failed">
            {looks.lookError.message}
          </Hint>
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
