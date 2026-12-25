#!/usr/bin/env node
// The provider program budget journeys give onebudgetspec: its real protocol, one
// JSON request on stdin and one JSON answer on stdout, over the directory
// `budget_corpus.rs` publishes to, where a host's own would ask GitHub.
//
// As a host does, it charges for a listing that found something newer and for each
// download, and for a listing nothing changed in it charges nothing. Every request
// is added to `asked.log`, so a journey can tell a page that looked from one that
// did not. A file named `down` in the directory is a host that cannot be reached.
import { createHash } from "node:crypto";
import { appendFileSync, copyFileSync, existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

const root = process.argv[2];
const request = JSON.parse(readFileSync(0, "utf8"));
appendFileSync(join(root, "asked.log"), `${JSON.stringify(request)}\n`);
if (existsSync(join(root, "down"))) {
  process.stderr.write("the host cannot be reached\n");
  process.exit(1);
}

const directory = join(root, (request.repository ?? "").replace("/", "__"));
const read = (name) => {
  const path = join(directory, name);
  return existsSync(path) ? readFileSync(path, "utf8") : "[]";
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
      return { entries: [], complete: true, revision, unchanged: true, cost: { requests: 1, charged: 0 } };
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
      copyFileSync(join(from, file), join(request.output, file));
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
