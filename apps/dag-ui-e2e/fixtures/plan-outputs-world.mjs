/**
 * A host whose plans have registered outputs, as the engine lists them: a
 * `local-md` plan store configured in the directory a read API is started in, a
 * template root registering document names with `plan_output: true`, documents
 * rendered from those names filed under a plan, and each reviewed through the
 * pinned engine's own `plan review` — so `GET /api/v2/projects/{project}/outputs`
 * reads exactly what a host that rendered and reviewed those documents holds.
 *
 * Nothing here writes an attestation itself: `plan review` offers every open
 * record to a plan-edit hook that passes it, and the engine records each pass.
 * A document edited after its review is what makes that review void.
 */

import { execFileSync } from "node:child_process";
import {
  appendFileSync,
  chmodSync,
  mkdirSync,
  writeFileSync,
} from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const REPO_ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "../../..");

/** The pinned engine `just bootstrap` provisions, at the version the lock links. */
export const ENGINE = join(
  REPO_ROOT,
  ".tools",
  "bin",
  process.platform === "win32" ? "onepipeline.exe" : "onepipeline",
);

/** The store's one source, which every plan id here is qualified by. */
const SOURCE = "local-md";

/** The bar and kind every review here is recorded under. */
export const REVIEW = { kind: "approval", bar: "design-review" };

/**
 * Write a plan host under `dir` and answer what a server started in it needs:
 * the directory itself and the template root `ONEPIPELINE_TEMPLATE_ROOT` names.
 *
 * `plans` maps each plan's native id to its outputs, each `{file, template,
 * description, title, url?, editedAfterReview?}`: the document's file name, the
 * name it is rendered from and that name's registered description, its title,
 * the link its front matter carries, and whether it was edited after its
 * review. A plan with none is a plan the store holds whose listing is empty.
 */
export function writePlanHost(dir, plans) {
  const store = join(dir, "plan-store");
  const templateRoot = join(dir, "template-host");
  mkdirSync(join(store, "projects"), { recursive: true });
  mkdirSync(templateRoot, { recursive: true });
  writeFileSync(
    join(dir, "onetaskgraph.yaml"),
    [
      "sources:",
      `  ${SOURCE}:`,
      "    plugin: local-md",
      "    config:",
      `      root: ${JSON.stringify(store)}`,
      "",
    ].join("\n"),
  );
  const templates = new Map();
  for (const outputs of Object.values(plans))
    for (const output of outputs)
      templates.set(output.template, output.description);
  writeFileSync(
    join(templateRoot, "templates.yaml"),
    [
      "onepipeline_templates: 1",
      "templates:",
      ...[...templates].flatMap(([name, description]) => [
        `  ${name}:`,
        "    role: document",
        `    description: ${JSON.stringify(description)}`,
        "    plan_output: true",
      ]),
      "",
    ].join("\n"),
  );
  for (const name of templates.keys())
    writeFileSync(join(templateRoot, `${name}.md.j2`), `# ${name}\n`);

  // The plan-edit hook a review asks: it passes every record it is offered.
  const hook = join(dir, "pass-review.sh");
  writeFileSync(hook, "#!/bin/sh\ncat >/dev/null\nexit 0\n");
  chmodSync(hook, 0o755);

  const environment = {
    ...process.env,
    ONEPIPELINE_TEMPLATE_ROOT: templateRoot,
    // The operator's own plan-store sources are theirs, not this host's.
    XDG_CONFIG_HOME: join(dir, "config"),
  };
  for (const [plan, outputs] of Object.entries(plans)) {
    writeFileSync(
      join(store, "projects", `${plan}.md`),
      [
        "---",
        `title: ${JSON.stringify(plan)}`,
        "metadata:",
        "  onepipeline.schema_version: 2",
        `  onepipeline.goal: {"text": ${JSON.stringify(`Carry out ${plan}`)}}`,
        "  onepipeline.concurrency: 1",
        "---",
        "",
      ].join("\n"),
    );
    // A plan is at least one node: one approval, which the review passes too.
    mkdirSync(join(store, "tasks", plan), { recursive: true });
    writeFileSync(
      join(store, "tasks", plan, "000-approve.md"),
      [
        "---",
        'title: "Approve the change"',
        `project: ${plan}`,
        "metadata:",
        '  onepipeline.id: "approve"',
        '  onepipeline.kind: "human"',
        "---",
        "",
        "Approve the change.",
        "",
      ].join("\n"),
    );
    const folder = join(store, "documents", plan);
    mkdirSync(folder, { recursive: true });
    for (const output of outputs)
      writeFileSync(
        join(folder, `${output.file}.md`),
        [
          "---",
          `title: ${JSON.stringify(output.title)}`,
          `project: ${plan}`,
          ...(output.url === undefined
            ? []
            : [`url: ${JSON.stringify(output.url)}`]),
          "metadata:",
          `  onetaskgraph.template: {"template": "onepipeline:${output.template}"}`,
          "---",
          "",
          `# ${output.title}`,
          "",
        ].join("\n"),
      );
    if (outputs.length === 0) continue;
    execFileSync(
      ENGINE,
      [
        "plan",
        "review",
        "--kind",
        REVIEW.kind,
        "--bar",
        REVIEW.bar,
        "--by",
        "a-reviewer",
        "--plan-edit-hook",
        hook,
        `${SOURCE}:${plan}`,
      ],
      { cwd: dir, env: environment, stdio: "pipe" },
    );
    // Edited after its review, the record the store wrote left as it is: the
    // review no longer clears what the document holds.
    for (const output of outputs.filter((each) => each.editedAfterReview))
      appendFileSync(
        join(folder, `${output.file}.md`),
        "\nAnd more, written after the review.\n",
      );
  }
  return { dir, templateRoot };
}

/** A plan's qualified id. */
export const planId = (plan) => `${SOURCE}:${plan}`;
