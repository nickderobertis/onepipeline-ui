/**
 * The launching sessions at the top of the sidebar, over the runs they
 * launched, and each session's conversation — against the built view and the
 * real read API over the shared corpus, whose oneharness history records three
 * sessions (`fixtures/launching-history`, recorded through oneharness itself by
 * `tests/e2e/launching_session.rs`).
 *
 * The corpus (`fixtures/runs.mjs`): session S (`claude-code`) launched R1 in
 * alpha and R2, a planning run, in beta; R2's spikes run C2, in gamma, has a
 * child C3, and R1's follow-ups runs C1 and C1b are in delta. R1 carries a
 * title longer than a sidebar line, so C1's and C1b's `labels.parent` names a
 * run id of over 64 characters. Sessions T and U (both `codex`) launched T1
 * then T2 in alpha, and U1 in beta. W in alpha names a
 * session with no recorded history, Q in alpha names none and has a child, and
 * O's parent is a run that does not exist.
 *
 * Each project is drawn once, under the session of its newest root launch: Q,
 * which recorded no session, is alpha's, so alpha is drawn among the projects
 * of no session; U1 is beta's, so beta is drawn under U with R2 and its
 * children; O is gamma's only root. S and T keep their rows with no project
 * under them.
 */

import {
  dagConversationSchema,
  runListSchema,
} from "@onepipeline-ui/dag-model";
import {
  type APIRequestContext,
  expect,
  type Locator,
  type Page,
  test,
} from "@playwright/test";
import { z } from "zod";
import { fixture } from "./fixture-facts";
import { startFixtureServer } from "./fixture-server";
import { expandProjects } from "./observatory-locators";

const launched = () => fixture().launched;
const run = (key: string): string => {
  const id = launched().runs[key];
  if (id === undefined) throw new Error(`the corpus launched no ${key}`);
  return id;
};
const started = (key: string): string => {
  const at = launched().started[key];
  if (at === undefined) throw new Error(`the corpus launched no ${key}`);
  return at;
};
const literal = (text: string): string =>
  text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

const navigation = (page: Page): Locator =>
  page.getByRole("navigation", { name: "Projects" });
const session = (page: Page, label: string): Locator =>
  navigation(page).getByRole("group", {
    name: `Session ${label}`,
    exact: true,
  });
const sessionButton = (page: Page, label: string): Locator =>
  session(page, label).getByRole("button", { name: label, exact: true });
const projectIn = (scope: Locator, label: string): Locator =>
  scope.getByRole("group", { name: `Project ${label}`, exact: true });
/**
 * The project group of the runs with no recorded session: the last group of
 * that name, because every session's groups are drawn before them.
 */
const plainProject = (page: Page, label: string): Locator =>
  projectIn(navigation(page), label).last();
/** A project row's own button: its name and how many runs it draws. */
const projectOpen = (group: Locator, label: string, count: number): Locator =>
  group.getByRole("button", {
    name: `${label} ${count} shown runs`,
    exact: true,
  });
const projectToggle = (group: Locator, label: string): Locator =>
  group.getByRole("button", {
    name: new RegExp(`^(Expand|Collapse) ${literal(label)}$`),
  });
/** A run's row: its state word, then its whole id. */
const runRow = (scope: Locator, id: string): Locator =>
  scope
    .getByRole("button", {
      name: new RegExp(`^[A-Za-z ]+ ${literal(id)}$`),
    })
    .filter({ has: scope.page().getByRole("img") });
/** Every run row under `scope`, chevrons left out. */
const runRows = (scope: Locator): Locator =>
  scope
    .getByRole("button", { name: /^[A-Za-z ]+ dag-ui-session-/ })
    .filter({ has: scope.page().getByRole("img") });
const runsOf = (scope: Locator, label: string): Locator =>
  scope.getByRole("list", { name: `Runs of ${label}`, exact: true });
const childrenOf = (scope: Locator, id: string): Locator =>
  scope.getByRole("list", { name: `Child runs of ${id}`, exact: true });
const runChevron = (scope: Locator, id: string): Locator =>
  scope.getByRole("button", {
    name: new RegExp(`^(Expand|Collapse) ${literal(id)}$`),
  });
const runHeading = (page: Page, id: string): Locator =>
  page
    .getByRole("region", { name: "Run header" })
    .getByRole("heading", { name: id, exact: true });

/** The session keys the run list serves for these runs' launching sessions. */
async function sessionKeys(
  request: APIRequestContext,
  keys: readonly string[],
): Promise<Record<string, string>> {
  const response = await request.get(
    `/api/v2/runs?select=${keys.map(run).join(",")}`,
  );
  expect(response.status(), await response.text()).toBe(200);
  const listed = runListSchema.parse(await response.json());
  return Object.fromEntries(
    keys.map((key) => {
      const sessionKey = listed.runs.find((row) => row.run_id === run(key))
        ?.launch?.session_key;
      if (sessionKey === undefined)
        throw new Error(`${key} is listed with no session key`);
      return [key, sessionKey];
    }),
  );
}

const codexLabel = (key: string | undefined) =>
  `codex ${(key ?? "").slice(0, 4)}`;

async function openHost(page: Page, query = ""): Promise<void> {
  await page.goto(`/?page=host${query}`);
  await expect(sessionButton(page, "claude-code")).toBeVisible();
}

test("the sidebar is one list: each session by its newest activity, then the projects of the runs with no recorded session", async ({
  page,
  request,
}) => {
  const keys = await sessionKeys(request, ["r1", "t1", "u1", "w"]);
  const tLabel = codexLabel(keys.t1);
  const uLabel = codexLabel(keys.u1);
  await openHost(page);
  const nav = navigation(page);

  // S, U, T by their runs' latest activity — though T2 was launched after
  // every run of S — with a key suffix only where a launcher word is shared.
  expect(
    await nav
      .getByRole("group", { name: /^Session / })
      .evaluateAll((groups) =>
        groups.map((group) => group.getAttribute("aria-label")),
      ),
  ).toStrictEqual([
    "Session claude-code",
    `Session ${uLabel}`,
    `Session ${tLabel}`,
  ]);
  await expect(sessionButton(page, "claude-code")).toHaveText("claude-code");
  await expect(sessionButton(page, uLabel)).toHaveText(uLabel);
  await expect(sessionButton(page, tLabel)).toHaveText(tLabel);
  // Then the project groups, straight after, with no heading or separator:
  // the navigation's only heading is its brand.
  await expect(nav.getByRole("heading")).toHaveText(["DAG Observatory"]);
  const lastSession = await session(page, tLabel).boundingBox();
  const firstPlain = await plainProject(page, "alpha").boundingBox();
  expect(lastSession).not.toBeNull();
  expect(firstPlain).not.toBeNull();
  if (lastSession === null || firstPlain === null) return;
  expect(firstPlain.y).toBeGreaterThanOrEqual(
    lastSession.y + lastSession.height,
  );

  // A session's tooltip names its key and its newest run's launch time: R2 is
  // S's newest launch, though R1 was active later, and T2 is T's.
  const sTitle = await sessionButton(page, "claude-code").getAttribute("title");
  expect(sTitle).toContain(keys.r1);
  expect(sTitle).toContain(started("r2"));
  const tTitle = await sessionButton(page, tLabel).getAttribute("title");
  expect(tTitle).toContain(keys.t1);
  expect(tTitle).toContain(started("t2"));

  // Sessions start expanded and every project row collapsed, to its count of
  // the runs drawn directly under it. Each project is drawn once, under the
  // session of its newest root launch: beta's is U1, so beta — R2 of S's
  // included — is U's; alpha's is Q, which recorded no session.
  const s = session(page, "claude-code");
  await expect(s.getByRole("group", { name: /^Project / })).toHaveCount(0);
  const t = session(page, tLabel);
  await expect(t.getByRole("group", { name: /^Project / })).toHaveCount(0);
  const u = session(page, uLabel);
  await expect(u.getByRole("group", { name: /^Project / })).toHaveCount(1);
  await expect(projectOpen(projectIn(u, "beta"), "beta", 2)).toBeVisible();
  await expect(runRows(u)).toHaveCount(0);
  await expect(projectIn(nav, "alpha")).toHaveCount(1);
  await expect(projectIn(nav, "beta")).toHaveCount(1);
  // R1, T1, T2, W, whose session has no history, and Q — not Q's child.
  const alpha = plainProject(page, "alpha");
  await expect(projectOpen(alpha, "alpha", 5)).toBeVisible();
  await expect(runRows(alpha)).toHaveCount(0);

  // No row stands for W's session, whose history was never recorded, and W
  // is drawn beside Q.
  const wKey = keys.w ?? "";
  expect(wKey).not.toBe("");
  await expandProjects(page);
  await expect(nav).not.toContainText(wKey);
  for (const button of await nav.getByRole("button").all())
    expect((await button.getAttribute("title")) ?? "").not.toContain(wKey);
  await expect(runRow(runsOf(alpha, "alpha"), run("w"))).toBeVisible();
  await expect(runRow(runsOf(alpha, "alpha"), run("q"))).toBeVisible();
});

test("a project row's name opens its project page and its chevron only opens or closes it", async ({
  page,
  request,
}) => {
  const keys = await sessionKeys(request, ["u1"]);
  await openHost(page);
  const u = session(page, codexLabel(keys.u1));

  // U's beta row: its page, headed by its name, with no run chosen, and the
  // row open on its runs — U1, its newest launch, then S's R2.
  await projectOpen(projectIn(u, "beta"), "beta", 2).click();
  await expect(page).toHaveURL(/[?&]project=local-md%3Abeta(&|$)/);
  expect(new URL(page.url()).searchParams.get("run")).toBeNull();
  await expect(
    page.getByRole("heading", { level: 2, name: "beta", exact: true }),
  ).toBeVisible();
  await expect(runRows(runsOf(u, "beta"))).toHaveText([run("u1"), run("r2")]);
  await expect(projectOpen(projectIn(u, "beta"), "beta", 2)).toHaveAttribute(
    "aria-current",
    "page",
  );
  expect(
    await runRows(u).evaluateAll((rows) =>
      rows.map((row) => row.getAttribute("aria-current")),
    ),
  ).not.toContain("page");

  // A chevron opens and closes, and chooses nothing: alpha's roots, newest
  // launch first, whichever session launched each.
  const alpha = plainProject(page, "alpha");
  const before = page.url();
  await projectToggle(alpha, "alpha").click();
  await expect(runRows(runsOf(alpha, "alpha"))).toHaveText([
    run("q"),
    run("w"),
    run("t2"),
    run("t1"),
    run("r1"),
  ]);
  expect(page.url()).toBe(before);
  await projectToggle(alpha, "alpha").click();
  await expect(runRows(alpha)).toHaveCount(0);
  expect(page.url()).toBe(before);
});

test("an address naming a nested run opens every row over it, and nothing else", async ({
  page,
  request,
}) => {
  const keys = await sessionKeys(request, ["u1"]);
  await page.goto(`/?run=${run("c3")}&view=graph`);
  const s = session(page, codexLabel(keys.u1));
  const c3 = runRow(childrenOf(s, run("c2")), run("c3"));
  await expect(c3).toBeVisible();
  await expect(c3).toHaveAttribute("aria-current", "page");
  for (const over of ["r2", "c2"])
    await expect(runChevron(s, run(over))).toHaveAttribute(
      "aria-expanded",
      "true",
    );
  // U's beta row is the one project row open.
  await expect(
    navigation(page).getByRole("button", { name: /^Collapse [a-z]+$/ }),
  ).toHaveCount(1);
  await expect(projectToggle(projectIn(s, "beta"), "beta")).toHaveAttribute(
    "aria-expanded",
    "true",
  );
});

test("returning to a run after a session's page opens the rows over it again", async ({
  page,
  request,
}) => {
  const keys = await sessionKeys(request, ["u1"]);
  await page.goto(`/?run=${run("c3")}&view=graph`);
  const s = session(page, codexLabel(keys.u1));
  const c3 = runRow(childrenOf(s, run("c2")), run("c3"));
  await expect(c3).toBeVisible();
  // The reader closes the rows over C3, then leaves the run for S's page.
  await projectToggle(projectIn(s, "beta"), "beta").click();
  await expect(c3).toHaveCount(0);
  await sessionButton(page, codexLabel(keys.u1)).click();
  await expect(page).toHaveURL(/[?&]session=/);

  // Back on C3, its project row and the runs it is nested under open again.
  await page.goBack();
  await expect(page).toHaveURL(new RegExp(`[?&]run=${run("c3")}(&|$)`));
  await expect(c3).toBeVisible();
  await expect(c3).toHaveAttribute("aria-current", "page");
  await expect(projectToggle(projectIn(s, "beta"), "beta")).toHaveAttribute(
    "aria-expanded",
    "true",
  );
});

test("every row is one line of names, and child runs nest under the run they were launched for", async ({
  page,
  request,
}) => {
  const keys = await sessionKeys(request, ["u1"]);
  await openHost(page);
  await expandProjects(page);
  const nav = navigation(page);

  // One line each, the long title cut short rather than wrapped.
  const buttons = await nav
    .getByRole("group", { name: /^(Session|Project) / })
    .getByRole("button")
    .all();
  expect(buttons.length).toBeGreaterThan(30);
  for (const button of buttons) {
    const found = await button.boundingBox();
    if (found !== null) expect(found.height).toBeLessThan(36);
  }
  const long = runRow(nav, run("r1")).getByText(run("r1"), { exact: true });
  expect(
    await long.evaluate((name) => name.scrollWidth > name.clientWidth),
  ).toBe(true);

  // A run row is its kind line, its state icon and its name: no project,
  // time, kind tag or count; its id, kind, state and counts are its tooltip.
  // No id here starts with its project's name, so each is shown whole.
  for (const key of Object.keys(launched().runs)) {
    const row = runRow(nav, run(key));
    await expect(row).toHaveText(run(key));
    await expect(row.getByRole("note")).toHaveCount(0);
  }
  await expect(runRow(nav, run("c2"))).toHaveAttribute(
    "title",
    new RegExp(`^${run("c2")} · spikes · `),
  );

  // Each run is drawn once, under the run it was launched for: newest launch
  // first, though C1 was active after C1b.
  for (const key of ["c1", "c1b", "c2", "c3", "q_child"])
    await expect(runRow(nav, run(key))).toHaveCount(1);
  const alpha = plainProject(page, "alpha");
  const u = session(page, codexLabel(keys.u1));
  await expect(runRows(childrenOf(alpha, run("r1")))).toHaveText([
    run("c1b"),
    run("c1"),
  ]);
  await expect(runRows(childrenOf(u, run("r2")))).toHaveText([
    run("c2"),
    run("c3"),
  ]);
  await expect(runRows(childrenOf(u, run("c2")))).toHaveText([run("c3")]);
  await expect(
    runRows(childrenOf(plainProject(page, "alpha"), run("q"))),
  ).toHaveText([run("q_child")]);
  // O names a run nobody holds, so it is a root of its own project.
  await expect(
    runRows(runsOf(plainProject(page, "gamma"), "gamma")),
  ).toHaveText([run("o")]);
});

test("a child whose parent label names a run id past 64 characters nests under it, drawn as a short id's parent is", async ({
  page,
}) => {
  // R1's id is past what a label value held before onepipeline 0.123.1, and
  // C1 and C1b name it as the run they were launched for; Q's, in the same
  // project, is short.
  expect(run("r1").length).toBeGreaterThanOrEqual(99);
  expect(run("q").length).toBeLessThanOrEqual(64);
  await openHost(page);
  const s = plainProject(page, "alpha");
  await projectToggle(s, "alpha").click();

  // Each parent's row: its chevron, then its dot and name, collapsed, one line.
  const drawn = async (id: string) => {
    const row = runRow(s, id);
    await expect(row).toHaveText(id);
    await expect(runChevron(s, id)).toHaveAttribute("aria-expanded", "false");
    const box = await row.boundingBox();
    expect(box).not.toBeNull();
    expect(box?.height ?? Number.POSITIVE_INFINITY).toBeLessThan(36);
    // Drawn at the same depth, as a chevron and a button holding one icon.
    return {
      left: Math.round(box?.x ?? Number.NaN),
      dots: await row.getByRole("img").count(),
      chevrons: await runChevron(s, id).count(),
    };
  };
  expect(await drawn(run("r1"))).toStrictEqual(await drawn(run("q")));

  // Opened, the long id's children are under it, and only there.
  await runChevron(s, run("r1")).click();
  await expect(runRows(childrenOf(s, run("r1")))).toHaveText([
    run("c1b"),
    run("c1"),
  ]);
  for (const key of ["c1", "c1b"])
    await expect(runRow(navigation(page), run(key))).toHaveCount(1);
});

test("runs with children start collapsed and open one level at a time", async ({
  page,
  request,
}) => {
  const keys = await sessionKeys(request, ["u1"]);
  const uLabel = codexLabel(keys.u1);
  await openHost(page);
  const s = session(page, uLabel);
  await projectToggle(projectIn(s, "beta"), "beta").click();
  const alpha = plainProject(page, "alpha");
  await projectToggle(alpha, "alpha").click();
  // R1, R2 and Q show a chevron and no count, and their children are closed.
  for (const [scope, id] of [
    [alpha, run("r1")],
    [s, run("r2")],
    [alpha, run("q")],
  ] as const) {
    await expect(runChevron(scope, id)).toHaveAttribute(
      "aria-expanded",
      "false",
    );
    await expect(childrenOf(scope, id)).toHaveCount(0);
    await expect(runRow(scope, id)).toHaveText(id);
  }
  await runChevron(alpha, run("r1")).click();
  await expect(runRows(childrenOf(alpha, run("r1")))).toHaveText([
    run("c1b"),
    run("c1"),
  ]);
  await runChevron(s, run("r2")).click();
  await expect(runRows(childrenOf(s, run("r2")))).toHaveText([run("c2")]);
  await expect(runChevron(s, run("c2"))).toHaveAttribute(
    "aria-expanded",
    "false",
  );
  await runChevron(s, run("c2")).click();
  await expect(runRow(s, run("c3"))).toBeVisible();
  await runChevron(s, run("r2")).click();
  await expect(runRow(s, run("c2"))).toHaveCount(0);
  await expect(runRow(s, run("c3"))).toHaveCount(0);
  await s
    .getByRole("button", { name: `Collapse session ${uLabel}`, exact: true })
    .click();
  await expect(s.getByRole("group")).toHaveCount(0);
  await expect(runRows(s)).toHaveCount(0);
});

test("a hidden kind's runs give their place to their shown children, and are counted there", async ({
  page,
  request,
}) => {
  const keys = await sessionKeys(request, ["u1"]);
  await openHost(page, "&hide-kind=spikes");
  const s = session(page, codexLabel(keys.u1));
  await expandProjects(page);
  await expect(runRow(s, run("c2"))).toHaveCount(0);
  await expect(runRows(childrenOf(s, run("r2")))).toHaveText([run("c3")]);

  await openHost(page, "&hide-kind=planning");
  const beta = projectIn(s, "beta");
  await expect(projectOpen(beta, "beta", 2)).toBeVisible();
  await projectToggle(beta, "beta").click();
  await expect(runRow(s, run("r2"))).toHaveCount(0);
  await expect(runRows(runsOf(beta, "beta"))).toHaveText([
    run("u1"),
    run("c2"),
  ]);
});

for (const key of ["c1", "c3", "r2", "w"])
  test(`choosing ${key} opens its run page`, async ({ page }) => {
    await openHost(page);
    await expandProjects(page);
    await runRow(navigation(page), run(key)).click();
    await expect(page).toHaveURL(new RegExp(`[?&]run=${run(key)}(&|$)`));
    await expect(runHeading(page, run(key))).toBeVisible();
  });

test("choosing a session opens its conversation, read on its newest run", async ({
  page,
  request,
}) => {
  const keys = await sessionKeys(request, ["r1", "t1"]);
  await openHost(page);
  const asked = page.waitForRequest((sent) =>
    sent.url().includes("/conversations/launching-session"),
  );
  await sessionButton(page, "claude-code").click();
  expect(new URL((await asked).url()).pathname).toBe(
    `/api/v2/runs/${run("r2")}/conversations/launching-session`,
  );
  await expect(page).toHaveURL(new RegExp(`[?&]session=${keys.r1}(&|$)`));
  await expect(sessionButton(page, "claude-code")).toHaveAttribute(
    "aria-current",
    "page",
  );

  // The view a dispatch's conversation opens in, its turns in order.
  const detail = page.getByRole("region", { name: "Timeline item detail" });
  // Each turn's opening words, before any markdown the card renders them with.
  const turns = [
    launched().prompt.slice(0, 26),
    "Large",
    "Roughly oval, with one flat edge",
    launched().answer.split("\n")[0] ?? "",
  ];
  const tops: number[] = [];
  for (const [index, words] of turns.entries()) {
    // The two answers are whole paragraphs of their own; the first prompt and
    // the item's answer run on past the words matched here.
    const exact = index === 1 || index === 2;
    const found = detail.getByText(words, { exact }).first();
    await expect(found).toBeVisible();
    tops.push((await found.boundingBox())?.y ?? Number.NaN);
  }
  expect([...tops].sort((a, b) => a - b)).toStrictEqual(tops);
  // And the document it read is the route's conversation document.
  const served = dagConversationSchema.parse(
    await (
      await request.get(
        `/api/v2/runs/${run("r2")}/conversations/launching-session`,
      )
    ).json(),
  );
  expect(served.conversation.turns.map((turn) => turn.user)).toStrictEqual([
    launched().prompt,
    "Large",
    "Roughly oval, with one flat edge",
    launched().answer,
  ]);
  expect(
    served.conversation.turns[0]?.tools.some((tool) => tool.name === "Bash"),
  ).toBe(true);

  // T's conversation is read through T2, its newest launch.
  const tLabel = codexLabel(keys.t1);
  const askedT = page.waitForRequest((sent) =>
    sent.url().includes("/conversations/launching-session"),
  );
  await sessionButton(page, tLabel).click();
  expect(new URL((await askedT).url()).pathname).toBe(
    `/api/v2/runs/${run("t2")}/conversations/launching-session`,
  );
});

test("on a phone, choosing a session closes the drawer, and Host leaves the session", async ({
  page,
}) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto("/?page=host");
  const menu = page.getByRole("button", { name: "Open navigation" });
  await menu.click();
  await expect(menu).toHaveAttribute("aria-expanded", "true");
  await sessionButton(page, "claude-code").click();
  await expect(page).toHaveURL(/[?&]session=/);
  await expect(menu).toHaveAttribute("aria-expanded", "false");
  await expect(sessionButton(page, "claude-code")).toBeHidden();
  await expect(
    page.getByRole("region", { name: "Timeline item detail" }),
  ).toBeVisible();

  // Host, from the drawer, is a page of its own: the session is left behind.
  await menu.click();
  await navigation(page)
    .getByRole("button", { name: "Host", exact: true })
    .click();
  await expect(page).toHaveURL(/[?&]page=host(&|$)/);
  expect(new URL(page.url()).searchParams.get("session")).toBeNull();
  await expect(menu).toHaveAttribute("aria-expanded", "false");
  await expect(
    page.getByRole("region", { name: "Timeline item detail" }),
  ).toHaveCount(0);
});

test("the long-titled run's header carries what any run's does, and no session control", async ({
  page,
}) => {
  const controls = async (id: string) => {
    await page.goto(`/?run=${id}&view=graph`);
    const header = page.getByRole("region", { name: "Run header" });
    await expect(runHeading(page, id)).toBeVisible();
    await expect(header.getByRole("tab", { name: /Graph/ })).toBeVisible();
    const named: string[] = [];
    for (const role of [
      "heading",
      "button",
      "tab",
      "combobox",
      "link",
    ] as const)
      for (const element of await header.getByRole(role).all())
        named.push(
          `${role}:${((await element.getAttribute("aria-label")) ?? (await element.textContent()) ?? "").replace(id, "<title>")}`,
        );
    return named;
  };
  // W was launched from a session with no history: a run's header as it was
  // before any session could be shown.
  const plain = await controls(run("w"));
  expect(run("r1").length).toBeGreaterThanOrEqual(120);
  const long = await controls(run("r1"));
  expect(long).toStrictEqual(plain);
  expect(long.join("\n")).not.toMatch(/session/i);
  await expect(runHeading(page, run("r1"))).toHaveAttribute("title", run("r1"));
});

test("an address naming a session the sidebar does not list lands where an address naming nothing does", async ({
  page,
}) => {
  const asked: string[] = [];
  page.on("request", (sent) => {
    if (sent.url().includes("/conversations/launching-session"))
      asked.push(sent.url());
  });
  // A well-formed key no listed session has: W's session, whose history was
  // never recorded, is the one a stale or hand-made link would name.
  await page.goto("/?session=0123456789ab&view=graph");
  await expect(page).toHaveURL(/[?&]run=/);
  expect(new URL(page.url()).searchParams.get("session")).toBeNull();
  await expect(page.getByRole("region", { name: "Run header" })).toBeVisible();
  await expect(
    page.getByRole("region", { name: "Timeline item detail" }),
  ).toHaveCount(0);
  // The page on screen is a run's: no session row is the current page.
  await expect(sessionButton(page, "claude-code")).not.toHaveAttribute(
    "aria-current",
    "page",
  );
  await expect
    .poll(() =>
      navigation(page)
        .getByRole("button")
        .evaluateAll(
          (buttons) =>
            buttons.filter(
              (button) => button.getAttribute("aria-current") === "page",
            ).length,
        ),
    )
    .toBe(1);
  expect(asked).toStrictEqual([]);
});

const loopFactsSchema = z.object({
  project: z.string().min(1),
  runs: z.tuple([z.string().min(1), z.string().min(1)]),
  self: z.string().min(1),
});

test("runs whose parent labels name each other are each drawn once, one under the other", async ({
  page,
}) => {
  const server = await startFixtureServer("parent-loop", [
    "--parent-loop-corpus",
  ]);
  try {
    const { project, runs: loop, self } = loopFactsSchema.parse(server.facts);
    await page.goto(`${server.origin}/?page=host`);
    const group = projectIn(navigation(page), project);
    // The pair's one root drawn under the project, the other nested under it,
    // and the run labelled as its own parent a root beside it.
    await expect(projectOpen(group, project, 2)).toBeVisible();
    await expandProjects(page);
    await expect(runRow(runsOf(group, project), self)).toHaveCount(1);
    await expect(runChevron(group, self)).toHaveCount(0);
    await expect(childrenOf(group, self)).toHaveCount(0);
    for (const id of loop) await expect(runRow(group, id)).toHaveCount(1);
    for (const id of loop)
      await expect(runRow(runsOf(group, project), id)).toHaveCount(1);
    // Which of the two the loop is opened at is the sidebar's to say; that it
    // is opened at exactly one, with the other under it, is what is held.
    const [first, second] = loop;
    const firstIsRoot = (await childrenOf(group, first).count()) > 0;
    const rootId = firstIsRoot ? first : second;
    const childId = firstIsRoot ? second : first;
    await expect(runRow(childrenOf(group, rootId), childId)).toHaveCount(1);
    await expect(runRow(childrenOf(group, rootId), rootId)).toHaveCount(0);
    await expect(childrenOf(group, childId)).toHaveCount(0);

    // And each opens its own page.
    for (const id of loop) {
      await runRow(group, id).click();
      await expect(page).toHaveURL(new RegExp(`[?&]run=${id}(&|$)`));
      await expect(runHeading(page, id)).toBeVisible();
    }
  } finally {
    await server.stop();
  }
});
