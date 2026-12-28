import { RunConversation } from "@llmlint/ui/transcript";
import { type ComponentProps, createElement } from "react";
import { place } from "../../lib/place";
import type { RulesPage as Page } from "./RulesPage";

/** What draws a run's transcript, which the app draws its own conversations with. */
const renderConversation = (props: ComponentProps<typeof RunConversation>) =>
  createElement(RunConversation, props);

/**
 * The page, in a chunk of its own but for the transcript it draws: that code is the
 * app's already, and a chunk importing it too would have the bundler lift React out of
 * the entry, one more fetch ahead of a run's first screen.
 */
export const RulesPage = place(
  async () => {
    const { RulesPage: Loaded } = await import("./RulesPage");
    return (props: Omit<ComponentProps<typeof Page>, "renderConversation">) =>
      createElement(Loaded, { ...props, renderConversation });
  },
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
