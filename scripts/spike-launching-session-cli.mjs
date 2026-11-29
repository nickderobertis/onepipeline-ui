#!/usr/bin/env node
// SPIKE MOCK (spike-visual, user-words-in-briefs): prints what
// `onepipeline transcript <run> --launching-session` would print, from the same
// fixture the UI mock draws, in the layout `onepipeline transcript` gives a
// dispatch's turns. `--none` prints a run with no recorded session. Throwaway.
import { readFileSync } from "node:fs";

const { session, cli } = JSON.parse(
  readFileSync(
    new URL("../apps/dag-ui/src/spike/launching-session.json", import.meta.url),
  ),
);
const ind = (n, text) => text.replace(/^/gm, " ".repeat(n));
const out = [];
if (process.argv.includes("--none")) {
  out.push(`${process.argv[3] ?? cli.run}  launching session`);
  out.push(
    ind(
      2,
      [
        "This run records no launching session history.",
        "Launching sessions are recorded by oneharness's hooks. Add these to the",
        "launcher's oneharness.toml, then install them with `oneharness sync`:",
        "",
        ...["user-prompt", "user-answer", "post-tool", "turn-end"].flatMap(
          (event) => [
            "  [[sync.hooks]]",
            `  event = "${event}"`,
            '  command = "oneharness history record {harness}"',
            "",
          ],
        ),
      ]
        .join("\n")
        .trimEnd(),
    ),
  );
} else {
  out.push(
    `${cli.run}  launching session ${session.launcher} ${session.key}`,
  );
  session.turns.forEach((turn, i) => {
    out.push(`  turn ${i + 1}  ${turn.timestamp}`);
    out.push("    user");
    out.push(ind(6, turn.user));
    for (const tool of turn.tools) {
      out.push(`    tool_call ${tool.name}  ${JSON.stringify(tool.input)}`);
      if (tool.output) out.push(`    tool_result   ${tool.output.split("\n").join(" ")}`);
    }
    if (turn.assistant) out.push(`    › ${turn.assistant}`);
  });
}
process.stdout.write(`${out.join("\n")}\n`);
