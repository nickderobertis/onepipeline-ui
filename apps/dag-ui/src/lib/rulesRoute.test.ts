import { describe, expect, it } from "vitest";
import {
  isRulesPath,
  ruleHref,
  rulesPlace,
  runConversationHref,
  runDiffHref,
  runHref,
} from "./rulesRoute";

const hashOf = (href: string) => new URL(href, "http://x").hash;

describe("an address of the Rules page", () => {
  it("keeps a rule's id whole, slashes and hash included", () => {
    const rule = "github.com/acme/shared/rules/shared.yml#errors_say";
    const { pathname, hash } = new URL(ruleHref(rule), "http://x");
    expect(isRulesPath(pathname)).toBe(true);
    expect(decodeURIComponent(hash)).toBe(`#/rules/${rule}`);
    expect(hash.split("/")).toHaveLength(3);
  });

  it("names the run it opens, whichever part of it", () => {
    for (const href of [
      runHref({ run: "r 1" }),
      runHref({ run: "r 1" }, { path: "src/a b.rs", line: 4 }),
      runConversationHref({ run: "r 1" }, 0, "x#y"),
    ])
      expect(rulesPlace(hashOf(href))).toEqual({ run: "r 1", diff: false });
    expect(rulesPlace(hashOf(runDiffHref({ run: "r 1" })))).toEqual({
      run: "r 1",
      diff: true,
    });
  });

  it("names the suite run a test's lint run is under", () => {
    const place = { suite: "s1", case: "bare/word" };
    expect(rulesPlace(hashOf(runDiffHref(place)))).toEqual({
      suite: "s1",
      diff: true,
    });
    expect(runConversationHref(place, 2)).toBe(
      "/rules#/cases/suites/s1/bare%2Fword/2",
    );
  });

  it("names nothing where the hash is no address of the page's", () => {
    for (const hash of ["", "#/overview", "#/runs", "#/cases/suites", "#/%"])
      expect(rulesPlace(hash)).toEqual({ diff: false });
  });
});
