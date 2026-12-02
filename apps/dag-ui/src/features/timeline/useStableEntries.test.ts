import { renderHook } from "@testing-library/react";
import { describe, expect, test } from "vitest";
import { useStableEntries } from "./useStableEntries";

const listed = () => [
  { id: "turn-1", time: 1_000 },
  { id: "turn-2", time: 2_000 },
];

describe("useStableEntries", () => {
  test("a render listing the same entries keeps the array the reader sync was handed", () => {
    const first = listed();
    const { result, rerender } = renderHook(
      ({ entries }) => useStableEntries(entries),
      { initialProps: { entries: first } },
    );
    rerender({ entries: listed() });
    expect(result.current).toBe(first);
    // A stamp no clock could read is the same entry on every render too.
    const unread = [{ id: "turn-1", time: Number.NaN }];
    rerender({ entries: unread });
    rerender({ entries: [{ id: "turn-1", time: Number.NaN }] });
    expect(result.current).toBe(unread);
  });

  test("an entry added, moved or re-timed is handed on as the new array", () => {
    const { result, rerender } = renderHook(
      ({ entries }) => useStableEntries(entries),
      { initialProps: { entries: listed() } },
    );
    for (const changed of [
      [...listed(), { id: "turn-3", time: 3_000 }],
      [...listed()].reverse(),
      [
        { id: "turn-1", time: 1_000 },
        { id: "turn-2", time: 2_500 },
      ],
      [],
    ]) {
      rerender({ entries: changed });
      expect(result.current).toBe(changed);
    }
  });
});
