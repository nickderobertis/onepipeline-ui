#!/usr/bin/env node
// The provider program budget journeys give onebudgetspec: its real protocol, one
// JSON request on stdin and one JSON answer on stdout, over the directory
// `budget_corpus.rs` publishes to, where a host's own would ask GitHub.
//
// As a host does, it charges for a listing that found something newer and for each
// download, and for a listing nothing changed in it charges nothing. Every request
// is added to `asked.log`, so a journey can tell a page that looked from one that
// did not. A file named `down` in the directory is a host that cannot be reached,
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
import { join } from "node:path";

const root = process.argv[2];
/** Refuse a request this provider cannot answer, as one that named the wrong thing. */
const refuse = (why) => {
  process.stderr.write(`budget-provider: ${why}\n`);
  process.exit(2);
};
if (root === undefined || !existsSync(root))
  refuse("pass the directory the results were published to");
const request = JSON.parse(readFileSync(0, "utf8"));
/** The fields each question names, and what each can be: all become file names. */
// No part is `.` or `..`, which would name a directory outside the one published to.
const NAME = /^(?!\.{1,2}$)[\w.-]+$/u;
const REPOSITORY = /^(?!\.{1,2}\/)[\w.-]+\/(?!\.{1,2}$)[\w.-]+$/u;
const ASKED = {
  workspace: {},
  entries: { repository: REPOSITORY, artifact: NAME },
  entry: { repository: REPOSITORY, key: NAME, output: /^\//u },
  commits: { repository: REPOSITORY },
};
const fields = Object.hasOwn(ASKED, request?.op)
  ? ASKED[request.op]
  : refuse(`no such question: ${request?.op}`);
for (const [field, shape] of Object.entries(fields))
  if (typeof request[field] !== "string" || !shape.test(request[field]))
    refuse(`${request.op} names no ${field} this holds: ${request[field]}`);
if (
  "newest" in request &&
  !(Number.isSafeInteger(request.newest) && request.newest >= 0)
)
  refuse(`newest is a number of entries, not ${request.newest}`);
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

const answers = {
  workspace: () => {
    process.stderr.write("the server's directory is no checkout\n");
    process.exit(1);
  },
  entries: () => {
    const listing = read(`${request.artifact}.json`);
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
    const every = JSON.parse(listing);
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
    const every = JSON.parse(read("commits.json"));
    const held = every.findIndex((commit) => commit.sha === request.after);
    return {
      commits: held === -1 ? every : every.slice(0, held),
      complete: true,
      cost: { requests: 1, charged: 0 },
    };
  },
};
process.stdout.write(JSON.stringify(answers[request.op]()));
