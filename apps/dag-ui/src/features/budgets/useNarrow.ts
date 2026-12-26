import { useSyncExternalStore } from "react";

/** The width at which this app's stylesheet turns to its phone layout. */
export const PHONE = "(max-width: 640px)";

function subscribe(onChange: () => void): () => void {
  const query = window.matchMedia(PHONE);
  query.addEventListener("change", onChange);
  return () => query.removeEventListener("change", onChange);
}

const narrow = () => window.matchMedia(PHONE).matches;

/** Whether the page is as narrow as a phone. */
export function useNarrow(): boolean {
  return useSyncExternalStore(subscribe, narrow);
}
