import { afterEach, describe, expect, it } from "vitest";
import { forgetKey, heldKey, rememberKey } from "./domain-keys";

const DAY_MS = 24 * 60 * 60 * 1000;
const NAME = "onepipeline-ui.domain-key.vault";
const KEY = "ab".repeat(32);

afterEach(() => {
  window.localStorage.clear();
  window.sessionStorage.clear();
});

describe("the keys this browser holds", () => {
  it("keeps a key for its lifetime and deletes it on the first read past it", () => {
    rememberKey("vault", KEY, 30);
    const stored = JSON.parse(window.localStorage.getItem(NAME) ?? "{}");
    expect(heldKey("vault", 30, stored.stored_at + 30 * DAY_MS)).toBe(KEY);
    expect(heldKey("vault", 30, stored.stored_at + 30 * DAY_MS + 1)).toBe(
      undefined,
    );
    expect(window.localStorage.getItem(NAME)).toBeNull();
  });

  it("keeps a key for the session alone under a lifetime of 0 days", () => {
    rememberKey("vault", KEY, 0);
    expect(window.localStorage.getItem(NAME)).toBeNull();
    expect(heldKey("vault", 0)).toBe(KEY);
    // A longer lifetime reads lasting storage, which holds nothing of it.
    expect(heldKey("vault", 30)).toBeUndefined();
    forgetKey("vault");
    expect(heldKey("vault", 0)).toBeUndefined();
  });

  it("reads an entry it could not have written as no key", () => {
    for (const raw of [
      "not json",
      JSON.stringify({ key: KEY }),
      JSON.stringify({ key: "", stored_at: 1 }),
      JSON.stringify({ key: KEY, stored_at: -1 }),
      // 1e309 parses to Infinity, which would never expire.
      `{"key":"${KEY}","stored_at":1e309}`,
    ]) {
      window.localStorage.setItem(NAME, raw);
      expect(heldKey("vault", 30), raw).toBeUndefined();
    }
  });
});
