#!/usr/bin/env node
// Stands in for the `claude` program, the one part of a judge call that is billed:
// the released llmlint, llmlint-test and oneharness are all real around it. It answers
// the schema it is given, each rule as LLMLINT_WORLD_VERDICTS says and everything not
// named there as holding.
import { readFileSync } from "node:fs";

const args = process.argv.slice(2);
if (args.includes("--version")) {
  process.stdout.write("2.0.0 (Claude Code)\n");
  process.exit(0);
}
readFileSync(0);
const given = args[args.indexOf("--json-schema") + 1];
if (!args.includes("--json-schema") || given === undefined) {
  process.stderr.write("claude.mjs: no --json-schema to answer\n");
  process.exit(2);
}
const verdicts = JSON.parse(
  readFileSync(process.env.LLMLINT_WORLD_VERDICTS, "utf8"),
);

/** What the judge says of the rule or the expectation `name` is about. */
function answered(name, schema) {
  if (!("holds" in (schema.properties ?? {})))
    return { reason: "The rationale says so.", met: true };
  const verdict = verdicts[name] ?? {};
  return {
    name,
    ...("relevant" in schema.properties
      ? { relevant: verdict.relevant ?? true }
      : {}),
    rationale: verdict.rationale ?? "Nothing in the change breaks it.",
    holds: verdict.holds ?? true,
    violations: verdict.violations ?? [],
  };
}

const { properties } = JSON.parse(given);
const answer = Object.fromEntries(
  Object.entries(properties).map(([name, schema]) => [
    name,
    answered(name, schema),
  ]),
);
process.stdout.write(
  `${JSON.stringify({
    type: "result",
    subtype: "success",
    is_error: false,
    result: JSON.stringify(answer),
    structured_output: answer,
    session_id: `claude-${process.pid}`,
    usage: { input_tokens: 1200, output_tokens: 80 },
  })}\n`,
);
