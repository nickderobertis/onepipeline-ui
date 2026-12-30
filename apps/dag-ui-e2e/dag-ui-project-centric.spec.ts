import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import {
  API_V2_PATHS,
  projectListSchema,
  runListSchema,
  subscriptionFrameSchema,
  TELEMETRY_SCHEMA_VERSION,
} from "@onepipeline-ui/dag-model";
import { expect, type Locator, type Page, test } from "@playwright/test";
import { z } from "zod";
import { startFixtureServer } from "./fixture-server";
import { appendRecords } from "./load/journal";
import {
  expandProjects,
  navigationTakesRowsLive,
} from "./observatory-locators";
import { recordProjectOutputs, type TabReads } from "./project-outputs";

test("groups effective labels and copy origins, filters open kinds in the URL, and orders by activity", async ({
  page,
}) => {
  const server = await startFixtureServer("projects", [
    "--project-centric-corpus",
  ]);
  try {
    const listed = runListSchema.parse(
      await (
        await page.request.get(
          `${server.origin}/api/v2/runs?include_settled=true`,
        )
      ).json(),
    );
    const projects = projectListSchema.parse(
      await (await page.request.get(`${server.origin}/api/v2/projects`)).json(),
    );
    expect(
      listed.runs.find((run) => run.run_id === "project-before-labels")?.state,
    ).toBe("ended-stopped");
    expect(listed.telemetry_schema_version).toBe(TELEMETRY_SCHEMA_VERSION);
    const main = listed.runs.find((run) => run.run_id === "project-main");
    expect(main).toMatchObject({
      project: "local-md:board-copy",
      group: "local-md:project-centric",
      labels: { kind: "main" },
    });
    expect(
      listed.runs.find((run) => run.run_id === "project-before-labels"),
    ).toMatchObject({
      group: "local-md:overlay-project",
      labels: { kind: "spike-brief" },
    });
    expect(
      JSON.parse(
        readFileSync(
          join(server.workspace, "runs/project-before-labels/labels.json"),
          "utf8",
        ),
      ),
    ).toHaveProperty("labels.kind", "spike-brief");
    expect(
      projects.projects.find((group) => group.project === main?.group)?.runs,
    ).toHaveLength(6);
    await page.goto(server.origin);
    await navigationTakesRowsLive(page);
    await expect(page).toHaveURL(/run=project-follow-ups/);
    const nav = page.getByRole("navigation", { name: "Projects" });
    const openProject = nav.getByRole("button", {
      name: /^project-centric \d+ shown runs$/,
    });
    await expect(openProject).toBeVisible();
    await nav.getByText(/^Run kinds:/).click();
    await expect(
      nav.getByRole("group", { name: "Run kinds", exact: true }),
    ).toBeVisible();
    for (const kind of [
      "main",
      "planning",
      "spikes",
      "finalize",
      "design",
      "follow-ups",
      "field-research",
      "spike-brief",
    ])
      await expect(
        nav.getByRole("checkbox", { name: kind, exact: true }),
      ).toBeChecked();
    const group = nav.getByRole("group", {
      name: "Project project-centric",
      exact: true,
    });
    await expect(group.getByRole("button")).toHaveCount(8);
    // A run's tooltip is its whole id, then its kind — never a tag on its one
    // line.
    await expect(group.getByRole("note")).toHaveCount(0);
    const titles = await group
      .getByRole("list")
      .getByRole("button")
      .evaluateAll((rows) => rows.map((row) => row.getAttribute("title")));
    expect(titles.map((title) => title?.split(" · ")[0])).toEqual(
      ["follow-ups", "design", "finalize", "main", "spikes", "planning"].map(
        (kind) => `project-${kind}`,
      ),
    );
    expect(titles.map((title) => title?.split(" · ")[1])).toEqual([
      "follow-ups",
      "design",
      "finalize",
      "main",
      "spikes",
      "planning",
    ]);
    // A reader may close the selected run's project; a Refresh leaves it closed.
    await group
      .getByRole("button", { name: "Collapse project-centric", exact: true })
      .click();
    await expect(
      group.getByRole("button", { name: /project-main$/ }),
    ).toHaveCount(0);
    await page.getByRole("button", { name: "Refresh", exact: true }).click();
    await expect(
      group.getByRole("button", { name: /project-main$/ }),
    ).toHaveCount(0);
    await group
      .getByRole("button", { name: "Expand project-centric", exact: true })
      .click();
    await expect(
      group.getByRole("button", { name: /project-main$/ }),
    ).toBeVisible();
    // Each row shows its id less the project's name it starts with.
    expect(
      await group.getByRole("list").getByRole("button").allTextContents(),
    ).toEqual([
      "follow-ups",
      "design",
      "finalize",
      "main",
      "spikes",
      "planning",
    ]);
    // The project row's name opens the project's page, from the keyboard too.
    await openProject.focus();
    await page.keyboard.press("Enter");
    await expect(page).toHaveURL(/[?&]project=local-md%3Aproject-centric(&|$)/);
    await expect(
      page.getByRole("heading", { level: 2, name: "project-centric" }),
    ).toBeVisible();
    await group.getByRole("button", { name: / project-follow-ups$/ }).click();
    await expect(page).toHaveURL(/run=project-follow-ups/);
    await page.getByRole("tab", { name: "Overall" }).click();
    await expect(
      page
        .getByRole("group", { name: "Run details" })
        .getByRole("definition")
        .first(),
    ).toHaveText(/^Claude session/u);
    await expect(nav.getByText(/session/)).toHaveCount(0);
    await expect(
      nav.getByRole("button", { name: /Shut down|^Runs$|^Projects$/ }),
    ).toHaveCount(0);
    await expect(
      page.getByRole("tab", { name: "Reads", exact: true }),
    ).toHaveCount(0);
    for (const kind of ["planning", "spikes", "follow-ups"])
      await nav.getByRole("checkbox", { name: kind, exact: true }).uncheck();
    await expect(page).toHaveURL(/run=project-design/);
    await page.reload();
    const filteredLanding = new URL(page.url());
    filteredLanding.searchParams.delete("run");
    await page.goto(filteredLanding.href);
    await expect(page).toHaveURL(/[?&]project=local-md%3Aproject-centric(&|$)/);
    expect(new URL(page.url()).searchParams.has("run")).toBe(false);
    expect(new URL(page.url()).searchParams.getAll("hide-kind")).toEqual([
      "planning",
      "spikes",
      "follow-ups",
    ]);
    await expect(
      page.getByRole("heading", {
        level: 2,
        name: "project-centric",
        exact: true,
      }),
    ).toBeVisible();
    await nav.getByText(/^Run kinds:/).click();
    await expandProjects(page);
    await group.getByRole("button", { name: / project-design$/ }).click();
    for (const kind of ["planning", "spikes", "follow-ups"]) {
      await expect(
        nav.getByRole("checkbox", { name: kind, exact: true }),
      ).not.toBeChecked();
      await expect(
        nav.getByRole("button", {
          name: new RegExp(`project-${kind}$`),
        }),
      ).toHaveCount(0);
    }
    const other = nav.getByRole("group", {
      name: "Project Other runs",
      exact: true,
    });
    await expect(other.getByText("Other runs", { exact: true })).toBeVisible();
    await expect(
      other.getByRole("button", { name: /project-ungrouped/ }),
    ).toBeVisible();
    await expect(
      other
        .getByRole("button", { name: /project-ungrouped/ })
        .getByRole("note"),
    ).toHaveCount(0);
    await expect(
      nav.getByRole("button", { name: /project-before-labels$/ }),
    ).toBeVisible();
    for (const kind of ["main", "finalize", "design"])
      await nav.getByRole("checkbox", { name: kind, exact: true }).uncheck();
    await expect(group.getByRole("status")).toHaveText(
      "No runs of the shown kinds.",
    );
    await expect(page).toHaveURL(/run=project-design/);
    await expect(
      page
        .getByRole("heading", { name: "project-design", exact: true })
        .first(),
    ).toBeVisible();
    await nav.getByRole("checkbox", { name: "design", exact: true }).check();
    await expect(group.getByRole("status")).toHaveCount(0);
    const ordering = nav.getByRole("group", {
      name: "Project ordering",
      exact: true,
    });
    const expectedOrder = [
      "order-tied-active",
      "order-tied-a",
      "order-tied-b",
      "order-undated-active",
      "order-undated-old",
    ];
    for (const [index, id] of expectedOrder.entries())
      await expect(
        ordering.getByRole("list").getByRole("button").nth(index),
      ).toHaveAccessibleName(new RegExp(` ${id}$`));
    await ordering.getByRole("button", { name: /shown runs$/ }).click();
    await expect(page).toHaveURL(/[?&]project=local-md%3Aordering(&|$)/);
    await openProject.click();
    const oldRun = join(server.workspace, "runs/project-planning/events.jsonl");
    appendRecords(oldRun, [
      {
        v: 1,
        ts: new Date().toISOString(),
        stream: "late-old-run",
        seq: 0,
        source: "pipeline",
        kind: "completion-requested",
        labels: { run_id: "project-planning" },
        payload: {},
      },
    ]);
    await page.reload();
    await expect(
      nav.getByRole("group", { name: "Project project-centric", exact: true }),
    ).toBeVisible();
    await nav.getByText(/^Run kinds:/).click();
    await nav.getByRole("checkbox", { name: "planning", exact: true }).check();
    // A late write to an older run does not put it before a newer launch.
    await openProject.click();
    await expect(
      group.getByRole("list").getByRole("button").first(),
    ).toHaveAccessibleName(/ project-design$/);
    const path = join(server.workspace, "runs/project-unfamiliar/events.jsonl");
    appendRecords(path, [
      {
        v: 1,
        ts: new Date().toISOString(),
        stream: "project-activity",
        seq: 0,
        source: "pipeline",
        kind: "run-started",
        labels: { run_id: "project-unfamiliar" },
        payload: {},
      },
    ]);
    await expect(
      nav.getByRole("group", { name: /^Project / }).first(),
    ).toHaveAccessibleName("Project another-project");
    await page.context().setOffline(true);
    await page.getByRole("button", { name: "Refresh", exact: true }).click();
    // A server the page cannot reach is said in a toast, and beside the updates.
    const lost = page
      .getByRole("region", { name: "Connection" })
      .getByRole("alert");
    const offline = page.getByRole("status").filter({ hasText: /^Offline/ });
    await expect(lost).toContainText("Lost the server.");
    await expect(offline).toBeVisible();
    await page.context().setOffline(false);
    await page.getByRole("button", { name: "Refresh", exact: true }).click();
    await expect(lost).toHaveCount(0);
    await expect(offline).toHaveCount(0);
    await expect(openProject).toBeVisible();
  } finally {
    await server.stop();
  }
});

const outputsFactsSchema = z.object({
  outputs: z.object({
    plan: z.string().min(1),
    listed: z
      .array(
        z.object({
          title: z.string(),
          description: z.string(),
          url: z.string().url(),
          editedAfterReview: z.boolean().optional(),
        }),
      )
      .length(4),
    empty: z.string().min(1),
    refused: z.string().min(1),
  }),
});

/** The project page of `project`, as its address names it. */
const projectAddress = (origin: string, project: string) =>
  `${origin}/?project=${encodeURIComponent(project)}`;

const outputsSection = (page: Page): Locator =>
  page.getByRole("region", { name: "Outputs", exact: true });

/**
 * One tab's reads as the journey drives it: its outputs requests counted as the
 * page sends them, and its `run.changed` frames for `project` counted as the
 * browser receives them on the subscription stream.
 */
async function watchTab(page: Page, project: string): Promise<TabReads> {
  const reads = { opens: 0, refreshes: 0, frames: 0, outputs_requests: 0 };
  const outputs = API_V2_PATHS.projectOutputs(project);
  page.on("request", (request) => {
    if (new URL(request.url()).pathname === outputs)
      reads.outputs_requests += 1;
  });
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Network.enable");
  cdp.on("Network.eventSourceMessageReceived", (event) => {
    if (event.eventName !== "run.changed") return;
    const frame = subscriptionFrameSchema.safeParse(JSON.parse(event.data));
    if (
      frame.success &&
      frame.data.type === "run.changed" &&
      frame.data.row.group?.project === project
    )
      reads.frames += 1;
  });
  return reads;
}

/** Open the project page in `page` and wait for its listing to land. */
async function openPage(
  page: Page,
  reads: TabReads,
  address: string,
): Promise<void> {
  const subscribed = page.waitForResponse(
    (response) =>
      response.headers()["content-type"]?.startsWith("text/event-stream") ===
      true,
  );
  await page.goto(address);
  reads.opens += 1;
  await expect(
    outputsSection(page).getByRole("list", { name: "Plan outputs" }),
  ).toBeVisible();
  await subscribed;
}

/** Refresh the Outputs section from its own control and wait for the read. */
async function refreshOutputs(page: Page, reads: TabReads): Promise<void> {
  const read = page.waitForResponse((response) =>
    new URL(response.url()).pathname.endsWith("/outputs"),
  );
  await outputsSection(page)
    .getByRole("button", { name: "Refresh outputs" })
    .click();
  reads.refreshes += 1;
  await read;
}

test("a project's page lists its plan's outputs, says when there are none, and shows a refusal in its section", async ({
  page,
}) => {
  const server = await startFixtureServer("project-page", [
    "--project-centric-corpus",
  ]);
  try {
    const { outputs } = outputsFactsSchema.parse(server.facts);
    const reads = await watchTab(page, outputs.plan);
    await page.goto(`${server.origin}/?page=host`);
    const nav = page.getByRole("navigation", { name: "Projects" });

    // The project row's name opens the page at the project's address, headed by
    // the row's label.
    await nav
      .getByRole("button", { name: /^project-centric \d+ shown runs$/ })
      .click();
    reads.opens += 1;
    await expect
      .poll(() => new URL(page.url()).searchParams.get("project"))
      .toBe(outputs.plan);
    await expect(
      page.getByRole("heading", {
        level: 2,
        name: "project-centric",
        exact: true,
      }),
    ).toBeVisible();

    // Each output: its title linked to its address, its registration's
    // description as its label, each attestation's kind and state, and why a
    // void one is void.
    const list = outputsSection(page).getByRole("list", {
      name: "Plan outputs",
    });
    await expect(
      list.getByRole("listitem").filter({
        has: page.getByRole("link"),
      }),
    ).toHaveCount(4);
    for (const output of outputs.listed) {
      const row = list.getByRole("listitem", {
        name: output.title,
        exact: true,
      });
      await expect(
        row.getByRole("link", { name: output.title, exact: true }),
      ).toHaveAttribute("href", output.url);
      await expect(
        row.getByText(output.description, { exact: true }),
      ).toBeVisible();
      await expect(
        row.getByRole("list", { name: `Attestations of ${output.title}` }),
      ).toHaveText(
        output.editedAfterReview === true
          ? "approval void (content-moved)"
          : "approval valid",
      );
    }
    // The page reads the listing once as it opens, and again only on refresh.
    expect(reads.outputs_requests).toBe(1);
    await refreshOutputs(page, reads);
    expect(reads.outputs_requests).toBe(2);
    await expect(
      list.getByRole("listitem").filter({
        has: page.getByRole("link"),
      }),
    ).toHaveCount(4);
    recordProjectOutputs("page-reads", [reads]);

    // A plan the store holds with no registered output says so.
    await page.goto(projectAddress(server.origin, outputs.empty));
    await expect(
      outputsSection(page).getByText("This plan has no registered outputs."),
    ).toBeVisible();
    await expect(outputsSection(page).getByRole("list")).toHaveCount(0);

    // A listing the engine refuses: its message in the section, and the rest
    // of the page — its heading, the section's own control, the navigation —
    // as it is.
    await page.goto(projectAddress(server.origin, outputs.refused));
    const refusal = outputsSection(page).getByRole("alert");
    await expect(refusal).toContainText('no source named "github"');
    await expect(
      page.getByRole("heading", { level: 2, name: outputs.refused }),
    ).toBeVisible();
    await expect(
      outputsSection(page).getByRole("button", { name: "Refresh outputs" }),
    ).toBeEnabled();
    await expect(
      nav.getByRole("button", { name: /^project-centric \d+ shown runs$/ }),
    ).toBeVisible();
  } finally {
    await server.stop();
  }
});

test("outputs without a web address show their path and unsafe links recover on refresh", async ({
  page,
}) => {
  const server = await startFixtureServer("project-output-addresses", [
    "--project-centric-corpus",
  ]);
  try {
    const { outputs } = outputsFactsSchema.parse(server.facts);
    const documents = join(
      server.workspace,
      "plan-host/plan-store/documents/project-centric",
    );
    const design = join(documents, "design.md");
    const spike = join(documents, "spike.md");
    const original = readFileSync(spike, "utf8");
    const rollout = join(documents, "rollout.md");
    writeFileSync(
      rollout,
      readFileSync(rollout, "utf8").replace(
        /^url:.*$/m,
        'url: "not an address"',
      ),
    );
    writeFileSync(
      design,
      readFileSync(design, "utf8")
        .replace(/^url:.*\n/m, "")
        .replace(/^ {2}"onetaskgraph.attestations":.*\n/m, ""),
    );
    writeFileSync(
      spike,
      original.replace(/^url:.*$/m, 'url: "javascript:alert(1)"'),
    );
    const network = await page.context().newCDPSession(page);
    await network.send("Network.enable");
    await network.send("Network.emulateNetworkConditions", {
      offline: false,
      latency: 1000,
      downloadThroughput: -1,
      uploadThroughput: -1,
    });
    await page.goto(projectAddress(server.origin, outputs.plan));
    await expect(outputsSection(page).getByRole("status")).toHaveText(
      "Reading the plan's outputs…",
    );
    const list = outputsSection(page).getByRole("list", {
      name: "Plan outputs",
    });
    const designRow = list.getByRole("listitem", {
      name: "The design",
      exact: true,
    });
    await expect(designRow.getByText(design, { exact: true })).toBeVisible();
    await expect(designRow.getByRole("link")).toHaveCount(0);
    await expect(
      designRow.getByRole("list", { name: "Attestations of The design" }),
    ).toHaveCount(0);
    await network.detach();
    const spikeRow = list.getByRole("listitem", {
      name: "What the spike found",
      exact: true,
    });
    await expect(
      spikeRow.getByText("What the spike found", { exact: true }),
    ).toBeVisible();
    await expect(spikeRow.getByRole("link")).toHaveCount(0);
    const rolloutRow = list.getByRole("listitem", {
      name: "The rollout",
      exact: true,
    });
    await expect(
      rolloutRow.getByText("The rollout", { exact: true }),
    ).toBeVisible();
    await expect(rolloutRow.getByRole("link")).toHaveCount(0);
    writeFileSync(spike, original.replace("https://", "http://"));
    await outputsSection(page)
      .getByRole("button", { name: "Refresh outputs" })
      .click();
    await expect(
      spikeRow.getByRole("link", { name: "What the spike found" }),
    ).toHaveAttribute("href", "http://docs.example.com/project-centric/spike");
    const registration = join(
      server.workspace,
      "plan-host/template-host/templates.yaml",
    );
    const registered = readFileSync(registration, "utf8");
    writeFileSync(registration, "templates: [broken\n");
    await outputsSection(page)
      .getByRole("button", { name: "Refresh outputs" })
      .click();
    await expect(outputsSection(page).getByRole("alert")).toBeVisible();
    await expect(designRow.getByText(design, { exact: true })).toBeVisible();
    writeFileSync(registration, registered);
    await outputsSection(page)
      .getByRole("button", { name: "Refresh outputs" })
      .click();
    await expect(outputsSection(page).getByRole("alert")).toHaveCount(0);
    await expect(spikeRow.getByRole("link")).toHaveAttribute(
      "href",
      "http://docs.example.com/project-centric/spike",
    );
  } finally {
    await server.stop();
  }
});

/** The compressed hour's shape: per tab, opens, refreshes and frames. */
const HOUR = { opens: 6, refreshes: 4, frames: 300 } as const;

test("an hour of two tabs on a plan's project page reads its outputs once per open or refresh, never per live update", async ({
  page,
}) => {
  test.setTimeout(300_000);
  const server = await startFixtureServer("project-outputs-hour", [
    "--project-centric-corpus",
    "--project-outputs-hour",
  ]);
  try {
    const { outputs } = outputsFactsSchema.parse(server.facts);
    const second = await page.context().newPage();
    const tabs = [
      { page, reads: await watchTab(page, outputs.plan) },
      { page: second, reads: await watchTab(second, outputs.plan) },
    ];
    // The plan's live run: its journal grows, and each record it takes is a
    // `run.changed` frame for the plan in every tab.
    const journal = join(server.workspace, "runs/project-main/events.jsonl");
    let seq = 0;
    // Each later than the last: a host's clock can step back between two, and a record
    // no newer than the one before it changes nothing a tab is told of.
    let at = 0;
    const append = () => {
      at = Math.max(Date.now(), at + 1);
      appendRecords(journal, [
        {
          v: 1,
          ts: new Date(at).toISOString(),
          stream: "an-hour-of-activity",
          seq,
          source: "pipeline",
          kind: "completion-requested",
          labels: { run_id: "project-main" },
          payload: {},
        },
      ]);
      seq += 1;
    };
    const address = projectAddress(server.origin, outputs.plan);
    const perOpen = HOUR.frames / HOUR.opens;
    for (let open = 0; open < HOUR.opens; open += 1) {
      for (const tab of tabs) await openPage(tab.page, tab.reads, address);
      // Both streams are open before writing, and both receive each update
      // before the next append, so coalescing cannot shorten the workload.
      for (let frame = 0; frame < perOpen; frame += 1) {
        const before = tabs.map((tab) => tab.reads.frames);
        append();
        await expect
          .poll(
            () =>
              tabs.every(
                (tab, at) => tab.reads.frames === (before[at] ?? 0) + 1,
              ),
            { timeout: 5_000, intervals: [20, 50] },
          )
          .toBe(true);
      }
      if (open < HOUR.refreshes)
        for (const tab of tabs) await refreshOutputs(tab.page, tab.reads);
    }
    const counted = tabs.map((tab) => tab.reads);
    recordProjectOutputs("hour-of-two-tabs", counted);
    for (const reads of counted) {
      expect(reads.opens).toBe(HOUR.opens);
      expect(reads.refreshes).toBe(HOUR.refreshes);
      expect(reads.frames).toBe(HOUR.frames);
      // One listing per open and per refresh, and none for any frame.
      expect(reads.outputs_requests).toBe(HOUR.opens + HOUR.refreshes);
    }
  } finally {
    await server.stop();
  }
});
