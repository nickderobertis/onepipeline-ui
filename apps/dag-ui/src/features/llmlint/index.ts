import { createElement } from "react";
import { place } from "../../lib/place";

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
