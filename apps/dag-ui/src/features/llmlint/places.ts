import { createElement } from "react";
import { place } from "../../lib/place";

export const RunResult = place(
  async () => (await import("./RunResult")).RunResult,
  {
    missing: () =>
      createElement("p", { role: "status" }, "Results unavailable"),
    waiting: createElement(
      "p",
      { role: "status" },
      "Reading llmlint’s result…",
    ),
  },
);

export const RulesPage = place(
  async () => (await import("./RulesPage")).RulesPage,
  {
    missing: () =>
      createElement(
        "div",
        { className: "loading-state", role: "alert" },
        "The Rules page did not load. Reload to try again.",
      ),
    waiting: createElement(
      "div",
      { "aria-live": "polite", className: "loading-state" },
      "Loading rules…",
    ),
  },
);
