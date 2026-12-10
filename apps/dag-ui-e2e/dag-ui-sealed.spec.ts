import {
  type BrowserContext,
  expect,
  type Locator,
  type Page,
  test,
} from "@playwright/test";
import { z } from "zod";
import { type FixtureServer, startFixtureServer } from "./fixture-server";

/**
 * Nodes sealed in a confidentiality domain, read in the browser over the real
 * read API: a run written by `fixtures/runs.mjs`'s `buildSealedRuns`, whose two
 * sealed nodes share one domain and whose conversations are encrypted into that
 * domain's store, holding synthetic canaries. The view shows each sealed node by
 * its domain and shape. A person who enters the domain's key once reads every
 * node of that domain whole, through the server's unseal route alone, until the
 * key is forgotten or outlives the server's configured lifetime.
 *
 * Its corpus is its own, served by a server this file starts, because the key it
 * types is that corpus's.
 */

const factsSchema = z.object({
  run: z.string().min(1),
  domain: z.string().min(1),
  openNode: z.string().min(1),
  openWords: z.string().min(1),
  nodes: z
    .array(
      z.object({
        id: z.string().min(1),
        canaries: z.array(z.string().min(1)).min(4),
      }),
    )
    .length(2),
  key: z.string().regex(/^[0-9a-f]{64}$/u),
});
type Facts = z.infer<typeof factsSchema>;

const DAY_MS = 24 * 60 * 60 * 1000;

let server: FixtureServer | undefined;
let facts: Facts;

test.beforeAll(async () => {
  server = await startFixtureServer("sealed", ["--sealed-corpus"]);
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

const first = () => facts.nodes[0] ?? raise("the corpus seals two nodes");
const second = () => facts.nodes[1] ?? raise("the corpus seals two nodes");
const canaries = () => facts.nodes.flatMap((node) => node.canaries);

function raise(message: string): never {
  throw new Error(message);
}

/** Every canary is absent from all the page holds, hidden or shown. */
async function holdsNoCanary(page: Page): Promise<void> {
  const html = await page.content();
  for (const canary of canaries()) expect(html).not.toContain(canary);
}

const drawer = (page: Page): Locator =>
  page.getByRole("complementary", { name: "Item detail panel" });

const transcript = (page: Page): Locator =>
  page.getByRole("region", { name: "Node transcript" });

/** The worker turn's drawer, opened from the node's event list. */
async function openTurn(page: Page): Promise<Locator> {
  await transcript(page)
    .getByRole("button", { name: "Open Worker turn 1" })
    .first()
    .click();
  await expect(drawer(page)).toBeVisible();
  return drawer(page);
}

/** A sealed node's drawer, from an address naming the node. */
async function openSealed(
  page: Page,
  node: string,
  at: string = origin(),
): Promise<Locator> {
  await page.goto(`${at}/?run=${facts.run}&node=${node}`);
  return openTurn(page);
}

/** The drawer's form for the domain key, as a password manager reads it. */
const keyForm = (panel: Locator): Locator =>
  panel.getByRole("form", { name: `Unlock ${facts.domain}` });

async function unlock(panel: Locator, key: string): Promise<void> {
  await keyForm(panel).getByLabel("Domain key").fill(key);
  await keyForm(panel)
    .getByRole("button", { name: "Unlock and remember" })
    .click();
}

/** The drawer shows the node's sealed form alone: no word of its conversation. */
async function showsSealed(panel: Locator): Promise<void> {
  await expect(
    panel.getByRole("heading", { name: `Content sealed in ${facts.domain}` }),
  ).toBeVisible();
  await expect(keyForm(panel)).toBeVisible();
  await expect(
    panel.getByRole("list", { name: "Unsealed conversation" }),
  ).toHaveCount(0);
}

/** The drawer shows `node`'s whole conversation, and no form for a key. */
async function showsWhole(
  panel: Locator,
  node: Facts["nodes"][number],
): Promise<void> {
  const conversation = panel.getByRole("list", {
    name: "Unsealed conversation",
  });
  for (const canary of node.canaries)
    await expect(conversation).toContainText(canary);
  await expect(
    panel.getByText(`Unlocked with the ${facts.domain} key this browser holds`),
  ).toBeVisible();
  await expect(keyForm(panel)).toHaveCount(0);
  await expect(panel.getByLabel("Domain key")).toHaveCount(0);
}

interface Sent {
  readonly url: string;
  readonly method: string;
  readonly body: string | null;
  readonly headers: Readonly<Record<string, string>>;
}

/** Every request `context` sends from here on, as it left the browser. */
function recordRequests(context: BrowserContext): Sent[] {
  const sent: Sent[] = [];
  context.on("request", (request) => {
    sent.push({
      url: request.url(),
      method: request.method(),
      body: request.postData(),
      headers: request.headers(),
    });
  });
  return sent;
}

const unsealRequests = (sent: readonly Sent[]): readonly Sent[] =>
  sent.filter((request) => request.url.endsWith("/unsealed"));

/** The key left the browser only in the body of a POST to the unseal route. */
function keySentOnlyToUnseal(sent: readonly Sent[], key: string): void {
  for (const request of sent) {
    expect(request.url, "no URL carries the key").not.toContain(key);
    expect(
      Object.values(request.headers).join("\n"),
      `no header of ${request.url} carries the key`,
    ).not.toContain(key);
    if (request.body?.includes(key) === true) {
      expect(request.method).toBe("POST");
      expect(new URL(request.url).pathname).toMatch(
        /^\/api\/v2\/runs\/[^/]+\/nodes\/[^/]+\/unsealed$/u,
      );
    }
  }
  expect(
    sent.some((request) => request.body?.includes(key) === true),
    "the key was sent at all",
  ).toBe(true);
}

test("a sealed node reads as its domain and its shape, and none of its words reach the page", async ({
  page,
}) => {
  await page.goto(`${origin()}/?run=${facts.run}&view=graph`);

  // The graph: each sealed card names its domain beside its kind, and reads in
  // the same states and edges as any other node.
  for (const node of facts.nodes) {
    const card = page.getByRole("article", {
      name: new RegExp(`^${node.id}: `, "u"),
    });
    await expect(card).toHaveAccessibleName(`${node.id}: done`);
    await expect(card.getByRole("img", { name: "Sealed in" })).toBeVisible();
    await expect(card).toContainText(facts.domain);
  }
  await expect(
    page
      .getByRole("article", { name: new RegExp(`^${facts.openNode}: `, "u") })
      .getByRole("img", { name: "Sealed in" }),
  ).toHaveCount(0);
  await expect(
    page.getByRole("group", {
      name: `Edge from ${first().id} to ${second().id}`,
    }),
  ).toBeAttached();

  // The header's latest activity: the sealed node's record, by kind and domain.
  await expect(
    page.getByRole("button", {
      name: `${second().id}: message · sealed in ${facts.domain}`,
    }),
  ).toBeVisible();
  await holdsNoCanary(page);

  // The node's timeline: the banner, then each row by its kind and shape.
  await page.goto(`${origin()}/?run=${facts.run}&node=${first().id}`);
  await expect(transcript(page).getByRole("note")).toContainText(
    `Content sealed in ${facts.domain}`,
  );
  const turn = transcript(page).getByRole("region", { name: "Worker turn 1" });
  await expect(turn.getByRole("article", { name: "shell" })).toContainText(
    "Tool",
  );
  await expect(turn.getByRole("article", { name: "read" })).toContainText(
    "Tool",
  );
  await expect(
    turn.getByRole("article", { name: "34 characters" }),
  ).toContainText("Reasoning");
  await expect(
    turn.getByRole("article", { name: "38 characters" }),
  ).toContainText("Message");
  // The turn's header carries its usage beside its start and its length.
  await expect(
    turn.getByRole("button", { name: /^Worker turn 1 / }),
  ).toContainText("· 47s · 18,400 in · 2,310 out tokens");

  // The plot marks every record still, each by its shape, and hovering one
  // reads that shape and nothing more.
  const plot = page
    .getByRole("region", { name: "Node timeline" })
    .getByLabel(/^Timeline plot/u);
  const marks = [
    "34 characters",
    "shell",
    "shell result",
    "read",
    "38 characters",
  ];
  for (const mark of marks) {
    const marker = plot.getByRole("button", { name: `${mark}, marker` });
    await expect(marker).toBeVisible();
    await marker.hover();
    const popover = page.getByTestId("timeline-popover");
    await expect(popover).toBeVisible();
    await expect(popover).toContainText(mark);
    const read = (await popover.textContent()) ?? "";
    for (const canary of canaries()) expect(read).not.toContain(canary);
  }
  await page.mouse.move(0, 0);
  await holdsNoCanary(page);

  // The drawer: what is sealed, how much of it, and the form for its key.
  const panel = await openTurn(page);
  await showsSealed(panel);
  await expect(panel).toContainText(
    "Its conversation is recorded whole and encrypted at rest",
  );
  const counts = panel.getByRole("definition");
  const terms = panel.getByRole("term");
  await expect(terms).toHaveText([
    "Turns",
    "Tool calls",
    "Messages",
    "Reasoning",
    "Tokens",
    "Active",
    "Last activity",
  ]);
  await expect(counts.nth(0)).toHaveText("1");
  await expect(counts.nth(1)).toHaveText("2 · read 1, shell 1");
  await expect(counts.nth(2)).toHaveText("1");
  await expect(counts.nth(3)).toHaveText("1");
  await expect(counts.nth(4)).toHaveText("18,400 in · 2,310 out tokens");
  await expect(counts.nth(5)).toHaveText("47s");

  // A login form a password manager saves and fills: the domain as the
  // username, the key as the password, submitted as a form.
  const form = keyForm(panel);
  expect(await form.evaluate((element) => element.tagName)).toBe("FORM");
  const username = form.getByLabel("Domain", { exact: true });
  await expect(username).toHaveAttribute("name", "username");
  await expect(username).toHaveAttribute("autocomplete", "username");
  await expect(username).toHaveAttribute("readonly", "");
  await expect(username).toHaveValue(facts.domain);
  const password = form.getByLabel("Domain key");
  await expect(password).toHaveAttribute("type", "password");
  await expect(password).toHaveAttribute("name", "password");
  await expect(password).toHaveAttribute("autocomplete", "current-password");
  await expect(
    form.getByRole("button", { name: "Unlock and remember" }),
  ).toHaveAttribute("type", "submit");
  await holdsNoCanary(page);

  // The unsealed node beside them reads as it always has: its own words, and
  // no banner.
  await page.goto(`${origin()}/?run=${facts.run}&node=${facts.openNode}`);
  await expect(transcript(page)).toContainText(facts.openWords);
  await expect(transcript(page).getByRole("note")).toHaveCount(0);

  // The run's own view: its plot of every node and its own event list, with
  // the run's records read in.
  await page.goto(`${origin()}/?run=${facts.run}&view=overall`);
  const events = page.getByRole("region", { name: "Run events" });
  await expect(events.getByRole("heading", { name: "Events" })).toBeVisible();
  const load = page.getByRole("button", { name: "Load the run's own records" });
  if (await load.isVisible())
    await load.click({ timeout: 5_000 }).catch(() => undefined);
  await expect(
    events.getByRole("article", { name: "run-started" }),
  ).toBeVisible();
  await holdsNoCanary(page);
});

test("a domain's key, entered once, opens every node of that domain until it is forgotten, and leaves the browser only for the unseal route", async ({
  browser,
  page,
}) => {
  const context = page.context();
  const sent = recordRequests(context);

  // Entered once, in the first sealed node's drawer.
  await showsSealed(await openSealed(page, first().id));
  await unlock(drawer(page), facts.key);
  await showsWhole(drawer(page), first());

  // The second node of the domain, reached in the same page: whole, unasked.
  await page
    .getByRole("navigation", { name: "Breadcrumb" })
    .getByRole("button", { name: "Graph" })
    .click();
  await page.getByRole("article", { name: `${second().id}: done` }).click();
  await showsWhole(await openTurn(page), second());

  // After a reload, which keeps the drawer the address names open.
  await page.reload();
  await showsWhole(drawer(page), second());

  // In a second tab of the same browser.
  const tab = await context.newPage();
  await showsWhole(await openSealed(tab, second().id), second());

  // The key left the browser in the unseal request's body alone.
  keySentOnlyToUnseal(sent, facts.key);
  expect(unsealRequests(sent).length).toBeGreaterThan(0);

  // A browser that never held the key reads the sealed form alone.
  const stranger = await browser.newContext();
  try {
    const other = await stranger.newPage();
    await showsSealed(await openSealed(other, second().id));
    await holdsNoCanary(other);
  } finally {
    await stranger.close();
  }

  // Forgotten: both of the domain's drawers are sealed again, in either tab.
  await drawer(page).getByRole("button", { name: "Forget key" }).click();
  await showsSealed(drawer(page));
  await showsSealed(drawer(tab));
  await showsSealed(await openSealed(page, first().id));
  await holdsNoCanary(page);
  await tab.close();
});

test("a key the server refuses is reported and asked for again", async ({
  page,
}) => {
  const wrong = "0".repeat(64);
  // Typed: refused, reported, and nothing kept.
  const panel = await openSealed(page, first().id);
  await unlock(panel, wrong);
  await expect(panel.getByRole("alert")).toHaveText(
    `The server refused that key for ${facts.domain}. Enter the ${facts.domain} key again.`,
  );
  await showsSealed(panel);

  // Held already, from an earlier entry the domain no longer accepts: reported,
  // forgotten, and the form offered again.
  await page.evaluate(
    ({ domain, key }) =>
      window.localStorage.setItem(
        `onepipeline-ui.domain-key.${domain}`,
        JSON.stringify({ key, stored_at: Date.now() }),
      ),
    { domain: facts.domain, key: wrong },
  );
  const held = await openSealed(page, second().id);
  await expect(held.getByRole("alert")).toContainText(
    `The server refused that key for ${facts.domain}.`,
  );
  await showsSealed(held);
  await holdsNoCanary(page);

  // The right key still opens it from there.
  await unlock(held, facts.key);
  await showsWhole(held, second());
});

/**
 * Hold a key, then move the page's clock past `ttlDays` and read the node again:
 * the key is gone, the form is back, and nothing was sent to unseal it.
 */
async function outlives(
  page: Page,
  at: string,
  key: string,
  ttlDays: number,
): Promise<void> {
  const stored = Date.now();
  await page.clock.setFixedTime(stored);
  await unlock(await openSealed(page, first().id, at), key);
  await showsWhole(drawer(page), first());

  // Inside its lifetime, it still opens the node by itself; the address keeps
  // the drawer open across each reload.
  await page.clock.setFixedTime(stored + ttlDays * DAY_MS - 60_000);
  await page.reload();
  await showsWhole(drawer(page), first());

  // Past it: deleted by the read that found it, and never sent.
  const sent = recordRequests(page.context());
  await page.clock.setFixedTime(stored + ttlDays * DAY_MS + 60_000);
  await page.reload();
  await showsSealed(drawer(page));
  expect(unsealRequests(sent)).toEqual([]);
  await holdsNoCanary(page);
}

test("a held key outlives the server's default lifetime of 30 days only until the next read", async ({
  page,
}) => {
  await outlives(page, origin(), facts.key, 30);
});

test("a held key outlives a lifetime the server was started with only until the next read", async ({
  page,
}) => {
  const shorter = await startFixtureServer("sealed-ttl", [
    "--sealed-corpus",
    "--domain-key-ttl-days",
    "1",
  ]);
  try {
    const key = factsSchema.parse(shorter.facts).key;
    await outlives(page, shorter.origin, key, 1);
  } finally {
    await shorter.stop();
  }
});
