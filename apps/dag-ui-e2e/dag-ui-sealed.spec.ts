import { readFileSync } from "node:fs";
import { join } from "node:path";
import {
  type BrowserContext,
  expect,
  type Locator,
  type Page,
  test,
} from "@playwright/test";
import { z } from "zod";
import { type FixtureServer, startFixtureServer } from "./fixture-server";
import { FIXTURE_FACTS_NAME } from "./fixtures/facts-file";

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
        change: z.string().min(1),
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

/** Every canary is absent from the page's DOM: its markup, shown or hidden. */
async function domHoldsNoCanary(page: Page): Promise<void> {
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
  await domHoldsNoCanary(page);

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
  // A change to files is its kind and its size: no file is named or counted.
  const change = turn.getByRole("article", {
    name: "file change · 312 characters",
  });
  await expect(change).toContainText("Change");
  // The turn's header carries its usage beside its start and its length.
  await expect(
    turn.getByRole("button", { name: /^Worker turn 1 / }),
  ).toContainText("· 56s · 18,400 in · 2,310 out tokens");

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
    "file change · 312 characters",
    "38 characters",
  ];
  for (const mark of marks) {
    const marker = plot.getByRole("button", { name: `${mark}, marker` });
    await expect(marker).toBeVisible();
    await marker.hover();
    // llmlint: ignore[e2e_uses_accessible_selectors] the hover popover is drawn `aria-hidden`, a sighted reading of the marker whose accessible name the line above already selects it by; the criterion is what that popover shows, so it is read by the package's own mark of it.
    const popover = page.getByTestId("timeline-popover");
    await expect(popover).toBeVisible();
    await expect(popover).toContainText(mark);
    const read = (await popover.textContent()) ?? "";
    for (const canary of canaries()) expect(read).not.toContain(canary);
  }
  await page.mouse.move(0, 0);
  await domHoldsNoCanary(page);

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
  await expect(counts.nth(5)).toHaveText("56s");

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
  await domHoldsNoCanary(page);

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
  await domHoldsNoCanary(page);
});

test("no route tells a sealed node's change before its key, and its diff is read after", async ({
  page,
}) => {
  const node = first();
  const run = `${origin()}/api/v2/runs/${facts.run}`;
  const reads = [
    run,
    `${run}/timeline?scope=run`,
    `${run}/timeline?scope=node&node=${node.id}`,
    `${run}/timeline/events?scope=run&limit=500`,
    `${run}/timeline/events?scope=node&node=${node.id}&limit=500`,
    `${run}/timeline/node-stream?scope=node&node=${node.id}`,
    `${run}/file-changes/${node.change}`,
  ];
  for (const read of reads) {
    const answered = await page.request.get(read);
    const body = await answered.text();
    for (const canary of canaries())
      expect(body, `${read} holds ${canary}`).not.toContain(canary);
    expect(answered.ok(), read).toBe(!read.includes("/file-changes/"));
  }

  // The change's own drawer says it is sealed, and asks the server for nothing.
  await page.goto(`${origin()}/?run=${facts.run}&node=${node.id}`);
  await transcript(page)
    .getByRole("button", { name: "Open file change · 312 characters" })
    .click();
  await expect(drawer(page)).toContainText(`sealed in ${facts.domain}`);
  await domHoldsNoCanary(page);

  // Its own address, shared by someone who holds the key, asks for the key, and reads
  // the change with its diff drawn once it is given.
  await page.goto(
    `${origin()}/?run=${facts.run}&node=${node.id}&event=~change~${node.change}`,
  );
  const panel = drawer(page);
  await showsSealed(panel);
  await domHoldsNoCanary(page);
  await unlock(panel, facts.key);
  await showsWhole(panel, node);
  await expect(
    panel
      .getByRole("region", { name: "File changes" })
      .getByText(/FILE-NAME\.ts$/)
      .first(),
  ).toBeVisible();
});

test("a domain's key, entered once, opens every node of that domain until it is forgotten, and leaves the browser only for the unseal route", async ({
  browser,
  page,
}) => {
  const context = page.context();
  const sent = recordRequests(context);

  // A second tab of the same browser, already open on the other sealed node.
  const tab = await context.newPage();
  await showsSealed(await openSealed(tab, second().id));

  // Entered once, in the first sealed node's drawer.
  await showsSealed(await openSealed(page, first().id));
  await unlock(drawer(page), facts.key);
  await showsWhole(drawer(page), first());

  // The open tab's drawer opens by itself, without being reloaded.
  await showsWhole(drawer(tab), second());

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

  // And the second tab, reloaded.
  await tab.reload();
  await showsWhole(drawer(tab), second());

  // The key left the browser in the unseal request's body alone.
  keySentOnlyToUnseal(sent, facts.key);
  expect(unsealRequests(sent).length).toBeGreaterThan(0);

  // A browser that never held the key reads the sealed form alone.
  const stranger = await browser.newContext();
  try {
    const other = await stranger.newPage();
    await showsSealed(await openSealed(other, second().id));
    await domHoldsNoCanary(other);
  } finally {
    await stranger.close();
  }

  // Forgotten: both of the domain's drawers are sealed again, in either tab.
  await drawer(page).getByRole("button", { name: "Forget key" }).click();
  await showsSealed(drawer(page));
  await showsSealed(drawer(tab));
  await showsSealed(await openSealed(page, first().id));
  await domHoldsNoCanary(page);
  await tab.close();
});

test("a key the server refuses is reported and asked for again, and nothing is kept", async ({
  page,
}) => {
  const panel = await openSealed(page, first().id);
  // Not a key at all.
  await unlock(panel, "not-a-key");
  await expect(panel.getByRole("alert")).toHaveText(
    `That is not a domain key: ${facts.domain}'s key is 64 hexadecimal digits.`,
  );
  await showsSealed(panel);
  // A key, but not the domain's.
  await unlock(panel, "0".repeat(64));
  await expect(panel.getByRole("alert")).toHaveText(
    `The server refused that key for ${facts.domain}. Enter the ${facts.domain} key again.`,
  );
  await showsSealed(panel);
  // Neither was kept: the domain's other node asks for its key too.
  await showsSealed(await openSealed(page, second().id));
  await domHoldsNoCanary(page);
  // The domain's key still opens it from there.
  await unlock(drawer(page), facts.key);
  await showsWhole(drawer(page), second());
});

/** What a server's corpus says of itself now, read again after a rebuild. */
const factsOf = (served: FixtureServer): Facts =>
  factsSchema.parse(
    JSON.parse(
      readFileSync(join(served.workspace, FIXTURE_FACTS_NAME), "utf8"),
    ),
  );

test("a held key is kept through a read the server did not answer, and asked for again once its domain's key is replaced", async ({
  page,
}) => {
  const served = await startFixtureServer("sealed-rotated", [
    "--sealed-corpus",
  ]);
  try {
    const before = factsOf(served);
    await unlock(await openSealed(page, first().id, served.origin), before.key);
    await showsWhole(drawer(page), first());

    // The server stops answering: the drawer says so, and keeps the key.
    await served.stopServing();
    await drawer(page).getByRole("button", { name: "Close detail" }).click();
    const unanswered = await openTurn(page);
    await expect(unanswered.getByRole("alert")).toContainText(
      "The conversation could not be read",
    );
    await expect(
      unanswered.getByRole("button", { name: "Forget key" }),
    ).toBeVisible();
    await expect(keyForm(unanswered)).toHaveCount(0);

    // Back with the domain's key replaced: the held key is refused, reported
    // and forgotten, and the form is offered again.
    await served.serveRebuilt();
    const rotated = factsOf(served);
    expect(rotated.key).not.toBe(before.key);
    await page.reload();
    await expect(drawer(page).getByRole("alert")).toHaveText(
      `The server refused that key for ${facts.domain}. Enter the ${facts.domain} key again.`,
    );
    await showsSealed(drawer(page));

    // A typed key the server does not answer for is reported, and not kept.
    await served.stopServing();
    await unlock(drawer(page), rotated.key);
    await expect(drawer(page).getByRole("alert")).toContainText(
      "The conversation could not be read",
    );
    await showsSealed(drawer(page));

    // Answering again, under a key replaced once more, the new key opens it.
    await served.serveRebuilt();
    const current = factsOf(served);
    await unlock(drawer(page), current.key);
    await showsWhole(drawer(page), first());
  } finally {
    await served.stop();
  }
});

test("a lifetime of 0 days keeps the key for the page's session alone", async ({
  page,
}) => {
  const served = await startFixtureServer("sealed-session", [
    "--sealed-corpus",
    "--domain-key-ttl-days",
    "0",
  ]);
  try {
    await unlock(
      await openSealed(page, first().id, served.origin),
      factsOf(served).key,
    );
    await showsWhole(drawer(page), first());
    // The same session, after a reload: still held.
    await page.reload();
    await showsWhole(drawer(page), first());
    // Another tab is another session, and nothing outlasted this one's.
    const tab = await page.context().newPage();
    await showsSealed(await openSealed(tab, second().id, served.origin));
    await domHoldsNoCanary(tab);
    await tab.close();
  } finally {
    await served.stop();
  }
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
  await domHoldsNoCanary(page);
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
