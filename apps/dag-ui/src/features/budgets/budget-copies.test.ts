import { readFileSync } from "node:fs";
import { join } from "node:path";
import { DEFAULT_WINDOW_DAYS } from "@onebudgetspec/ui/data";
import { expect, it } from "vitest";
import { OPENING_DAYS } from "./budget-window";
import { PHONE } from "./useNarrow";

/** What the budget places repeat of another module, held to what it says. */

it("counts open regressions over the days the explorer opens on", () => {
  expect(OPENING_DAYS).toBe(DEFAULT_WINDOW_DAYS);
});

it("folds rows at the width the stylesheet lays folded rows out at", () => {
  const css = readFileSync(
    join(import.meta.dirname, "../../styles.css"),
    "utf8",
  );
  const [before] = css.split(".budget-fold {");
  expect(before).toBeDefined();
  expect(before?.slice(before.lastIndexOf("@media"))).toMatch(
    new RegExp(`^@media ${PHONE.replace(/[()]/gu, "\\$&")} \\{`, "u"),
  );
});
