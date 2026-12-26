#!/usr/bin/env node
// The cache program the budget journeys give onebudgetspec where a host's settings
// name one: its real protocol, one JSON request on stdin and one JSON answer on
// stdout, over a file for each key in the directory it is passed.
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const directory = process.argv[2];
/** Refuse what this cache cannot answer, as one that was asked the wrong thing. */
const refuse = (why) => {
  process.stderr.write(`budget-cache-program: ${why}\n`);
  process.exit(2);
};
if (directory === undefined) refuse("pass the directory to keep values in");
const request = JSON.parse(readFileSync(0, "utf8"));
const text = (field) =>
  typeof request?.[field] === "string"
    ? request[field]
    : refuse(`${request?.op} names no ${field}`);
const file = () =>
  join(directory, createHash("sha256").update(text("key")).digest("hex"));

const answers = {
  get: () =>
    existsSync(file()) ? { value: readFileSync(file(), "utf8") } : {},
  put: () => {
    mkdirSync(directory, { recursive: true });
    writeFileSync(file(), text("value"));
    return {};
  },
  claim: () => ({ state: "unsupported" }),
};
if (!Object.hasOwn(answers, request?.op))
  refuse(`no such question: ${request?.op}`);
process.stdout.write(JSON.stringify(answers[request.op]()));
