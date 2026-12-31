import { useEffect, useState } from "react";
import type { Toast } from "./useHumanItems";

/** The note being written in a write's toast: whether its field is open, and its text. */
export function useToastNote({ key, followUp }: Toast) {
  const [writing, setWriting] = useState(false);
  const [text, setText] = useState("");

  // A new write's toast starts with nothing typed and no editor open.
  // biome-ignore lint/correctness/useExhaustiveDependencies: `key` is the trigger.
  useEffect(() => {
    setWriting(false);
    setText("");
  }, [key]);

  useEffect(() => {
    if (followUp?.kind === "note" && followUp.phase === "done") {
      setWriting(false);
      setText("");
    }
  }, [followUp]);

  return { writing, setWriting, text, setText };
}
