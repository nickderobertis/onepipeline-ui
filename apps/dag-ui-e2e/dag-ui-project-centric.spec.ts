import { readFileSync } from "node:fs";
import { join } from "node:path";
import {
  projectListSchema,
  runListSchema,
  TELEMETRY_SCHEMA_VERSION,
} from "@onepipeline-ui/dag-model";
import { expect, test } from "@playwright/test";
import { startFixtureServer } from "./fixture-server";
import { appendRecords } from "./load/journal";
import {
  expandProjects,
  navigationTakesRowsLive,
} from "./observatory-locators";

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
    // A run's kind is its tooltip's first word, never a tag on its one line.
    await expect(group.getByRole("note")).toHaveCount(0);
    expect(
      (
        await group
          .getByRole("list")
          .getByRole("button")
          .evaluateAll((rows) => rows.map((row) => row.getAttribute("title")))
      ).map((title) => title?.split(" · ")[0]),
    ).toEqual([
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
    const rows = await group
      .getByRole("list")
      .getByRole("button")
      .allTextContents();
    expect(
      rows.map(
        (text) =>
          text.match(
            /^project-(follow-ups|design|finalize|main|spikes|planning)/,
          )?.[1],
      ),
    ).toEqual([
      "follow-ups",
      "design",
      "finalize",
      "main",
      "spikes",
      "planning",
    ]);
    await openProject.focus();
    await page.keyboard.press("Enter");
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
    await expect(page).toHaveURL(/run=project-design/);
    await nav.getByText(/^Run kinds:/).click();
    await expandProjects(page);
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
      ).toContainText(id);
    await ordering.getByRole("button", { name: /shown runs$/ }).click();
    await expect(page).toHaveURL(/run=order-tied-active/);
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
    await openProject.click();
    await expect(page).toHaveURL(/run=project-design/);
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
    await expect(
      page.getByRole("alert").filter({ hasText: "Live telemetry issue" }),
    ).toBeVisible();
    await page.context().setOffline(false);
    await page.getByRole("button", { name: "Refresh", exact: true }).click();
    await expect(
      page.getByRole("alert").filter({ hasText: "Live telemetry issue" }),
    ).toHaveCount(0);
    await expect(openProject).toBeVisible();
  } finally {
    await server.stop();
  }
});
