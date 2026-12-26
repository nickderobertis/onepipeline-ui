#!/usr/bin/env node
// The provider program budget journeys give onebudgetspec: its real protocol, one
// JSON request on stdin and one JSON answer on stdout, over the directory
// `budget_corpus.rs` publishes to, where a host's own would ask GitHub.
//
// As a host does, it charges for a listing that found something newer and for each
// download, and for a listing nothing changed in it charges nothing. Every request
// is added to `asked.log`, so a journey can tell a page that looked from one that
// did not. A file named `down` in the directory is a host that cannot be reached,
// one named `slow` a host whose answer takes the milliseconds it holds to arrive,
// and a repository whose own holds `same-as` published what the one it names did,
// under its own name.
import { createHash } from "node:crypto";
import {
  appendFileSync,
  existsSync,
  readdirSync,
  readFileSync,
  writeFileSync,
} from "node:fs";
import { isAbsolute, join } from "node:path";

const root = process.argv[2];
/** Refuse a request this provider cannot answer, as one that named the wrong thing. */
const refuse = (why) => {
  process.stderr.write(`budget-provider: ${why}\n`);
  process.exit(2);
};
if (root === undefined || !existsSync(root))
  refuse("pass the directory the results were published to");
const request = JSON.parse(readFileSync(0, "utf8"));
// No part is `.` or `..`, which would name a directory outside the one published to.
const NAME = /^(?!\.{1,2}$)[\w.-]+$/u;
const REPOSITORY = /^(?!\.{1,2}\/)[\w.-]+\/(?!\.{1,2}$)[\w.-]+$/u;
const matching = (shape) => (value) =>
  typeof value === "string" && shape.test(value);
const whole = (value) => Number.isSafeInteger(value) && value >= 0;
const directoryPath = (value) => typeof value === "string" && isAbsolute(value);
/** What each question must name, and what it may: some become file names. */
const ASKED = {
  workspace: { must: {} },
  entries: {
    must: { repository: matching(REPOSITORY), artifact: matching(NAME) },
    may: { after: matching(NAME), revision: matching(NAME), newest: whole },
  },
  entry: {
    must: {
      repository: matching(REPOSITORY),
      key: matching(NAME),
      output: directoryPath,
    },
  },
  commits: {
    must: { repository: matching(REPOSITORY) },
    may: { after: matching(NAME) },
  },
};
const { must, may = {} } = Object.hasOwn(ASKED, request?.op)
  ? ASKED[request.op]
  : refuse(`no such question: ${request?.op}`);
for (const [field, taken] of Object.entries({ ...must, ...may })) {
  const value = request[field];
  const left = Object.hasOwn(may, field) && (value ?? null) === null;
  if (!left && !taken(value))
    refuse(`${request.op} names no ${field} this holds: ${value}`);
}
appendFileSync(join(root, "asked.log"), `${JSON.stringify(request)}\n`);
if (existsSync(join(root, "down"))) {
  process.stderr.write("the host cannot be reached\n");
  process.exit(1);
}

const repository = request.repository ?? "";
const directoryOf = (name) => join(root, name.replace("/", "__"));
const sameAs = join(directoryOf(repository), "same-as");
const published = existsSync(sameAs)
  ? readFileSync(sameAs, "utf8")
  : repository;
if (repository !== "" && !REPOSITORY.test(published))
  refuse(`${sameAs} names no repository: ${published}`);
const directory = directoryOf(published);
const text = (path) => {
  const written = readFileSync(path, "utf8");
  return published === repository
    ? written
    : written.replaceAll(published, repository);
};
const read = (name) => {
  const path = join(directory, name);
  return existsSync(path) ? text(path) : "[]";
};
/** What the list `written` as `name` holds, each naming itself by `field`. */
const listOf = (name, written, field) => {
  const every = JSON.parse(written);
  const named = (one) => typeof one?.[field] === "string";
  if (!Array.isArray(every) || !every.every(named))
    refuse(`${name} of ${published} is no list of what has a ${field}`);
  return every;
};

const answers = {
  workspace: () => {
    process.stderr.write("the server's directory is no checkout\n");
    process.exit(1);
  },
  entries: () => {
    const name = `${request.artifact}.json`;
    const listing = read(name);
    const revision = createHash("sha256").update(listing).digest("hex");
    if (request.revision === revision) {
      return {
        entries: [],
        complete: true,
        revision,
        unchanged: true,
        cost: { requests: 1, charged: 0 },
      };
    }
    const every = listOf(name, listing, "key");
    const held = every.findIndex((entry) => entry.key === request.after);
    const newer = held === -1 ? every : every.slice(0, held);
    return {
      entries: newer.slice(0, request.newest ?? newer.length),
      complete: true,
      revision,
      cost: { requests: 1, charged: 1 },
    };
  },
  entry: () => {
    const from = join(directory, "files", request.key);
    const files = readdirSync(from);
    for (const file of files) {
      writeFileSync(join(request.output, file), text(join(from, file)));
    }
    return { files, cost: { requests: 1, charged: 1 } };
  },
  commits: () => {
    const every = listOf("commits.json", read("commits.json"), "sha");
    const held = every.findIndex((commit) => commit.sha === request.after);
    return {
      commits: held === -1 ? every : every.slice(0, held),
      complete: true,
      cost: { requests: 1, charged: 0 },
    };
  },
};
const answer = JSON.stringify(answers[request.op]());
const slow = join(root, "slow");
if (existsSync(slow)) {
  const milliseconds = Number(readFileSync(slow, "utf8"));
  if (!Number.isSafeInteger(milliseconds) || milliseconds < 0)
    refuse(`${slow} is a number of milliseconds, not ${milliseconds}`);
  await new Promise((resolve) => setTimeout(resolve, milliseconds));
}
process.stdout.write(answer);
