import { useState } from "react";

/**
 * Put `text` on the clipboard, and say whether it got there: a page served from an
 * address the browser does not trust has no clipboard at all.
 */
export function useCopy(text: string): {
  readonly copy: () => void;
  readonly outcome?: "copied" | "refused";
} {
  const [outcome, setOutcome] = useState<"copied" | "refused">();
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(text);
      setOutcome("copied");
    } catch {
      setOutcome("refused");
    }
  };
  return {
    copy: () => void copy(),
    ...(outcome === undefined ? {} : { outcome }),
  };
}
