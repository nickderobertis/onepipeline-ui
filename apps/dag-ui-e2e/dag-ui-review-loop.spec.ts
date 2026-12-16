import { expect, type Request, test } from "@playwright/test";
import { z } from "zod";
import { type FixtureServer, startFixtureServer } from "./fixture-server";
import { graphNodes } from "./observatory-locators";

/**
 * A stacked change set taken through review, read in the browser.
 *
 * The view knows none of the engine's stacking, rework and readjustment records
 * by name, and a reader still has to be shown the run and every node in it,
 * with nothing the page asked for refused and nothing thrown on the way.
 *
 * Its corpus is its own (`runs.mjs`'s review-loop corpus, the same records
 * `tests/e2e/server.rs` serves), served by a server this
 * file starts, because a run added to the shared one is counted by every
 * listing journey and photographed by the gallery.
 */

const factsSchema = z.object({
  run: z.string().min(1),
  replied_node: z.string().min(1),
});

const detailSchema = z.object({
  graph: z.object({
    plan: z.object({ tasks: z.array(z.object({ id: z.string().min(1) })) }),
    node_states: z.record(z.string(), z.string()),
  }),
});

let server: FixtureServer | undefined;

test.afterEach(async () => {
  await server?.stop();
  server = undefined;
});

test("renders a reworked, continued and readjusted stack and every node in it with nothing refused", async ({
  page,
}) => {
  server = await startFixtureServer("review-loop", ["--review-loop-corpus"]);
  const { origin } = server;
  const { run, replied_node: replied } = factsSchema.parse(server.facts);

  // Everything the page throws, and every request it makes that does not come
  // back answered, from the first navigation on.
  const thrown: string[] = [];
  const unanswered: string[] = [];
  page.on("pageerror", (error) => thrown.push(error.message));
  page.on("requestfailed", (request) =>
    unanswered.push(`${request.url()}: ${request.failure()?.errorText}`),
  );
  page.on("response", (response) => {
    if (response.status() >= 400)
      unanswered.push(`${response.url()}: ${response.status()}`);
  });

  // What the browser is handed, read as any HTTP client reads it: the
  // replacement in place of the node it reworked, beside the rest of the stack.
  const detail = detailSchema.parse(
    await (await page.request.get(`${origin}/api/v2/runs/${run}`)).json(),
  );
  const nodes = detail.graph.plan.tasks.map((task) => task.id);
  expect([...nodes].sort()).toEqual([
    "api",
    "cli",
    "docs",
    "helper",
    "schema",
    "ui-rework-1",
  ]);

  await page.goto(`${origin}/?run=${run}&view=graph`);
  // The heading a reader sees: the app draws its own behind the first screen,
  // hidden until it takes over, and a role query reads only the shown one.
  await expect(
    page.getByRole("heading", { name: "DAG Observatory" }),
  ).toBeVisible();
  await expect(graphNodes(page)).toHaveCount(nodes.length);
  for (const node of nodes) {
    await expect(
      page.getByRole("article", {
        name: `${node}: ${detail.graph.node_states[node]}`,
      }),
    ).toBeVisible();
  }

  for (const node of nodes) {
    // Every node's whole timeline is read, not only its region drawn: the region
    // shows before the node's stream is asked for, and the next navigation would
    // cut that read off. Its end, answered or not, is what the page is left at,
    // and one the page aborted itself is counted above with the rest.
    const streamed = new Promise<void>((settled) => {
      const settle = (request: Request) => {
        const url = new URL(request.url());
        if (
          !url.pathname.endsWith("/timeline/node-stream") ||
          url.searchParams.get("node") !== node
        )
          return;
        page.off("requestfinished", settle);
        page.off("requestfailed", settle);
        settled();
      };
      page.on("requestfinished", settle);
      page.on("requestfailed", settle);
    });
    await page.goto(`${origin}/?run=${run}&node=${node}`);
    await expect(
      page.getByRole("region", { name: `Timeline for ${node}` }),
    ).toBeVisible();
    await streamed;
  }

  // Harness sessions are read with the node whose dispatch or drafting they served.
  await page.goto(`${origin}/?run=${run}&node=${replied}`);
  const drafting = page.getByRole("region", {
    name: "Review reply drafter",
    exact: true,
  });
  await expect(drafting).toContainText(`review-reply-${replied}`);
  await expect(
    page.getByRole("tab", { name: "Agents", exact: true }),
  ).toHaveCount(0);

  expect(thrown).toEqual([]);
  expect(unanswered).toEqual([]);
});
