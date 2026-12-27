#!/usr/bin/env node
// Stands in for the billed `claude` program where a worker or its judge, not a rule's
// judge, is what is running: it reads its prompt and says it is done.
import { readFileSync } from "node:fs";

if (process.argv.includes("--version")) {
  process.stdout.write("2.0.0 (Claude Code)\n");
  process.exit(0);
}
readFileSync(0);
process.stdout.write(
  `${JSON.stringify({ type: "result", subtype: "success", is_error: false, result: "The step is done.", session_id: `worker-${process.pid}`, usage: { input_tokens: 10, output_tokens: 5 } })}\n`,
);
