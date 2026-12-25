/**
 * The days the Budgets page opens on. The explorer says so itself, in a module too
 * heavy for the sidebar's count to load; `budget-copies.test.ts` holds the two equal.
 */
export const OPENING_DAYS = 7;

/**
 * The hour a window's start falls in. Every question about the same days then
 * names the same start, and the server answers a repeated one from what it holds.
 */
export function hourOf(at: string): string {
  const time = Date.parse(at);
  if (Number.isNaN(time)) return at;
  return new Date(time - (time % 3_600_000))
    .toISOString()
    .replace(".000Z", "Z");
}
