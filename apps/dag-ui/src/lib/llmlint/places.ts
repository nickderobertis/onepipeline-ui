import { createElement } from "react";
import { place } from "../place";

/** Fetched with the first result there is to draw, so it weighs on no first screen. */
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
