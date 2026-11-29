#!/usr/bin/env node
// SPIKE MOCK (spike-visual, user-words-in-briefs): prints what
// `onepipeline transcript <run> --launching-session` would print, from the same
// fixture the UI mock draws. Throwaway, never lands.
import { readFileSync } from "node:fs";
const { entries } = JSON.parse(
  readFileSync(new URL("../apps/dag-ui/src/spike/launching-session.json", import.meta.url)),
);
const blocks = entries.map((e) => {
  const head = [e.at, e.kind];
  if (e.item) head.push(`${e.item.id} "${e.item.title}"`);
  if (e.tool) head.push(e.tool);
  const body = [e.question ? `Q: ${e.question}` : undefined, e.text]
    .filter(Boolean)
    .join("\n");
  return `${head.join("  ")}\n${body.replace(/^/gm, "    ")}`;
});
process.stdout.write(`${blocks.join("\n\n")}\n`);
