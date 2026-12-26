import { routeOf } from "@onebudgetspec/ui";
import { describe, expect, it } from "vitest";
import { budgetHref } from "./budgetsRoute";

describe("a budget's address", () => {
  it("is the one the explorer reads the same budget from", () => {
    const budget = {
      unit: "acme/app",
      file: "apps/web ui/budgets.yaml",
      id: "first-view#seconds",
    };
    expect(routeOf(new URL(budgetHref(budget), "http://x").hash)).toEqual({
      page: "budget",
      ...budget,
    });
  });
});
