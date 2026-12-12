import { expect, type Locator, type Page, test } from "@playwright/test";
import { z } from "zod";
import { type FixtureServer, startFixtureServer } from "./fixture-server";
import corpusDocument from "./fixtures/skill-links.json" with { type: "json" };

/**
 * A node's required skills on its Task tab, read in the browser over the real read
 * API: each name a link to the `SKILL.md` exactly as the node's latest
 * skill-recording dispatch received it, opening in a new tab, or the name as plain
 * text beside why there is no faithful link.
 *
 * Its corpus is its own (`runs.mjs`'s skill-links corpus, the records
 * `tests/contract.rs` writes through the engine's own `SkillsLinked` and serves),
 * served by a server this file starts, because a run added to the shared one is
 * counted by every listing journey.
 */

const factsSchema = z.object({
  run: z.string().min(1),
  unrecorded: z.string().min(1),
});
type Facts = z.infer<typeof factsSchema>;

/**
 * The reader-facing words for each reason onevcs records a skill unlinked. The
 * cases below are the corpus's, which `tests/contract.rs` holds to every reason the
 * engine's schema names, so a reason missing here fails its case rather than going
 * untested.
 */
const UNLINKED_WORDS: Readonly<Record<string, string>> = {
  "not-on-host": "not on GitHub at that commit",
  "no-web-host": "the repository has no GitHub host",
  "outside-repository": "outside the repository",
  unreadable: "unreadable",
};
const NOT_DISPATCHED = "not dispatched yet";
const PREDATES_RECORDING = "this run recorded no skill links";

let server: FixtureServer | undefined;
let facts: Facts;

test.beforeAll(async () => {
  server = await startFixtureServer("skill-links", ["--skill-links-corpus"]);
  facts = factsSchema.parse(server.facts);
});

test.afterAll(async () => {
  await server?.stop();
  server = undefined;
});

function origin(): string {
  if (server === undefined) throw new Error("the fixture server is not up");
  return server.origin;
}

/** The corpus's `skills-linked` records, the only ones this file reads. */
const linkRecords = z
  .object({
    runs: z.array(
      z.object({
        records: z.array(
          z.object({
            kind: z.string(),
            node: z.string().optional(),
            payload: z.record(z.string(), z.unknown()),
          }),
        ),
      }),
    ),
  })
  .parse(corpusDocument)
  .runs.flatMap((run) => run.records)
  .filter((record) => record.kind === "skills-linked")
  .map((record) => ({
    node: record.node,
    ...z
      .object({
        attempt: z.number(),
        skills: z.array(
          z.object({
            name: z.string(),
            link: z.object({
              url: z.string().optional(),
              reason: z.string().optional(),
            }),
          }),
        ),
      })
      .parse(record.payload),
  }));

/** The URLs the corpus's `skills-linked` record of `node`'s dispatch `attempt` holds. */
function recordedUrls(node: string, attempt: number): string[] {
  const record = linkRecords.find(
    (candidate) => candidate.node === node && candidate.attempt === attempt,
  );
  if (record === undefined) {
    throw new Error(`the corpus records no links for ${node}'s ${attempt}`);
  }
  return record.skills.map((skill) => {
    if (skill.link.url === undefined) {
      throw new Error(`${node}'s ${skill.name} is not linked in the corpus`);
    }
    return skill.link.url;
  });
}

/** Open `node`'s Task tab in `run` and return the tab's panel. */
async function openTask(page: Page, run: string, node: string) {
  await page.goto(`${origin()}/?run=${run}&node=${node}&tab=task`);
  const panel = page.getByRole("tabpanel", { name: "Task" });
  await expect(
    panel.getByRole("term").filter({ hasText: /^Skills$/u }),
  ).toBeVisible();
  return panel;
}

/** The Skills fact's definition on a Task tab. */
async function skillsFact(panel: Locator): Promise<Locator> {
  const terms = await panel.getByRole("term").allTextContents();
  expect(terms).toContain("Skills");
  return panel.getByRole("definition").nth(terms.indexOf("Skills"));
}

/** Each skill of the Skills list, in order. */
function skillItems(panel: Locator): Locator {
  return panel.getByRole("list", { name: "Skills" }).getByRole("listitem");
}

test("a node dispatched twice links each skill as its second dispatch received it, in a new tab", async ({
  page,
  context,
}) => {
  // The links name github.com; answer them here so following one stays offline.
  await context.route("https://github.com/**", (route) =>
    route.fulfill({ contentType: "text/plain", body: "SKILL.md" }),
  );
  const panel = await openTask(page, facts.run, "retried");
  const urls = recordedUrls("retried", 2);
  expect(urls).not.toEqual(recordedUrls("retried", 1));
  const items = skillItems(panel);
  await expect(items).toHaveCount(2);
  for (const [index, name] of ["api-contract", "release-notes"].entries()) {
    const link = items.nth(index).getByRole("link", { name });
    await expect(link).toHaveAttribute("href", urls[index] ?? "");
    await expect(link).toHaveAttribute("target", "_blank");
  }
  await expect(panel.getByText("As dispatch 2 received it")).toBeVisible();
  await expect(
    panel.getByRole("list", { name: "Skills" }),
  ).toHaveAccessibleDescription("As dispatch 2 received it");

  // Following a name opens the recorded page in a tab of its own, leaving this one.
  const opened = page.waitForEvent("popup");
  await items.first().getByRole("link", { name: "api-contract" }).click();
  const tab = await opened;
  await expect(tab).toHaveURL(urls[0] ?? "");
  await expect(page).toHaveURL(/node=retried/u);
});

test("a node dispatched once links its skills without naming the dispatch", async ({
  page,
}) => {
  const panel = await openTask(page, facts.run, "single");
  const [url] = recordedUrls("single", 1);
  await expect(
    skillItems(panel).getByRole("link", { name: "api-contract" }),
  ).toHaveAttribute("href", url ?? "");
  await expect(panel.getByText(/received it$/u)).toHaveCount(0);
});

test("links an earlier dispatch recorded are labelled with that dispatch", async ({
  page,
}) => {
  const panel = await openTask(page, facts.run, "earlier");
  const urls = recordedUrls("earlier", 1);
  const items = skillItems(panel);
  await expect(items).toHaveCount(2);
  for (const [index, name] of ["api-contract", "release-notes"].entries()) {
    await expect(items.nth(index).getByRole("link", { name })).toHaveAttribute(
      "href",
      urls[index] ?? "",
    );
  }
  await expect(panel.getByText("As dispatch 1 received it")).toBeVisible();
});

/** Each node of the corpus whose one skill was recorded unlinked, with its reason. */
const unlinkedCases = linkRecords.flatMap((record) => {
  const reason = record.skills[0]?.link.reason;
  return record.node === undefined || reason === undefined
    ? []
    : [{ node: record.node, reason }];
});

test("the corpus records a skill unlinked for each reason this view words", () => {
  expect(unlinkedCases.map((unlinked) => unlinked.reason).sort()).toEqual(
    Object.keys(UNLINKED_WORDS).sort(),
  );
});

for (const { node, reason } of unlinkedCases) {
  test(`a skill recorded unlinked (${reason}) shows its name as plain text and why`, async ({
    page,
  }) => {
    const words = UNLINKED_WORDS[reason];
    expect(words, `no reader-facing words for ${reason}`).toBeDefined();
    const panel = await openTask(page, facts.run, node);
    const item = skillItems(panel);
    await expect(item).toHaveCount(1);
    await expect(item).toHaveText(`release-notes (${words})`);
    await expect(item.getByRole("link")).toHaveCount(0);
  });
}

test("a run recorded before skill links shows each name and says the run recorded none", async ({
  page,
}) => {
  const panel = await openTask(page, facts.unrecorded, "predates");
  const items = skillItems(panel);
  await expect(items).toHaveText([
    `api-contract (${PREDATES_RECORDING})`,
    `release-notes (${PREDATES_RECORDING})`,
  ]);
  await expect(items.getByRole("link")).toHaveCount(0);
});

test("a node never dispatched shows each name as not dispatched yet", async ({
  page,
}) => {
  expect(NOT_DISPATCHED).not.toBe(PREDATES_RECORDING);
  const panel = await openTask(page, facts.run, "waiting");
  const items = skillItems(panel);
  await expect(items).toHaveText([
    `api-contract (${NOT_DISPATCHED})`,
    `release-notes (${NOT_DISPATCHED})`,
  ]);
  await expect(items.getByRole("link")).toHaveCount(0);
});

test("a node naming no skills says so", async ({ page }) => {
  const panel = await openTask(page, facts.run, "outline");
  await expect(await skillsFact(panel)).toHaveText("None");
  await expect(panel.getByRole("list", { name: "Skills" })).toHaveCount(0);
});
