import { readFileSync } from "node:fs";
import { join } from "node:path";
import {
  DEFAULT_WINDOW_DAYS,
  LOOK_AGAIN_AFTER_MS as LIBRARY_LOOKS_AGAIN_AFTER_MS,
} from "@onebudgetspec/ui/data";
import { expect, it } from "vitest";
import { CARD_LINE_HEIGHT } from "./budget-model";
import { OPENING_DAYS } from "./budget-window";
import { LOOK_AGAIN_AFTER_MS } from "./useBudgetLooks";
import { PHONE } from "./useNarrow";

/** What the budget places repeat of another module, held to what it says. */

it("counts open regressions over the days the explorer opens on", () => {
  expect(OPENING_DAYS).toBe(DEFAULT_WINDOW_DAYS);
});

it("looks again on a return after as long as the Budgets page does", () => {
  expect(LOOK_AGAIN_AFTER_MS).toBe(LIBRARY_LOOKS_AGAIN_AFTER_MS);
});

const css = readFileSync(join(import.meta.dirname, "../../styles.css"), "utf8");

it("grows a card by exactly the line the stylesheet draws in it", () => {
  const [, line] = /\.dag-node \.node-budgets \{([^}]*)\}/u.exec(css) ?? [];
  const pixels = (property: string) =>
    Number(
      new RegExp(`\\n  ${property}: (\\d+)px;`, "u").exec(line ?? "")?.[1],
    );
  expect(pixels("height") + pixels("margin-top")).toBe(CARD_LINE_HEIGHT);
});

it("folds rows at the width the stylesheet lays folded rows out at", () => {
  const [before] = css.split(".budget-fold {");
  expect(before).toBeDefined();
  expect(before?.slice(before.lastIndexOf("@media"))).toMatch(
    new RegExp(`^@media ${PHONE.replace(/[()]/gu, "\\$&")} \\{`, "u"),
  );
});
