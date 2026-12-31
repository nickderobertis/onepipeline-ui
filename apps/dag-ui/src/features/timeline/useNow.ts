import { secondsToMilliseconds } from "date-fns";
import { useEffect, useState } from "react";

const TICK_MS = secondsToMilliseconds(1);

/**
 * The current time, kept moving only while something on screen counts from it,
 * so a view of finished things holds no timer at all.
 */
export function useNow(ticking: boolean): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!ticking) return;
    setNow(Date.now());
    const timer = setInterval(() => setNow(Date.now()), TICK_MS);
    return () => clearInterval(timer);
  }, [ticking]);
  return now;
}
