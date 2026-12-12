#!/usr/bin/env node
// Throwaway visual spike (plan-current-version-only): re-captures the mock's
// screenshots. The "before" pictures are taken from the unchanged base app — this
// branch's merge-base with origin/main, extracted with `git archive` — and the
// "after" ones from this branch's mock. Each app runs on its own Vite dev server in
// front of one read API over an empty runs root, and Playwright route interception
// puts the fixture runs (scripts/spike-plan-current-fixture.mjs) into the sidebar
// of every subscription answer, so both sides draw the same runs at one viewport.
// Usage: node scripts/spike-plan-current-screens.mjs [out-dir]
import { execSync, spawn, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readdirSync, rmSync, symlinkSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { chromium } from "playwright";
import { spikeRows } from "./spike-plan-current-fixture.mjs";

const root = resolve(import.meta.dirname, "..");
const out = resolve(process.argv[2] ?? join(root, "shots/local/spike-plan-current"));
mkdirSync(out, { recursive: true });
const API = 18790;
const PORTS = { before: 15198, after: 15199 };
const VIEWPORT = { width: 1440, height: 900 };

// The unchanged base app, sharing this checkout's installed dependencies.
const base = execSync("git merge-base HEAD origin/main", { cwd: root }).toString().trim();
const baseDir = mkdtempSync(join(tmpdir(), "spike-base-"));
execSync(`git archive ${base} apps packages package.json tsconfig.base.json | tar -x -C ${baseDir}`, { cwd: root });
for (const dir of ["", "packages/dag-model", "packages/telemetry-client", "packages/timeline-categories"])
  symlinkSync(join(root, dir, "node_modules"), join(baseDir, dir, "node_modules"));
// The app's own entries one by one, so the base's Vite keeps its own `.vite` cache.
mkdirSync(join(baseDir, "apps/dag-ui/node_modules"));
for (const entry of readdirSync(join(root, "apps/dag-ui/node_modules")))
  if (!entry.startsWith(".vite"))
    symlinkSync(join(root, "apps/dag-ui/node_modules", entry), join(baseDir, "apps/dag-ui/node_modules", entry));

const built = spawnSync("cargo", ["build", "--bin", "onepipeline-api"], { cwd: root, stdio: "inherit" });
if (built.status !== 0) process.exit(built.status ?? 1);
const runsRoot = mkdtempSync(join(tmpdir(), "spike-runs-"));
const api = spawn(join(root, "target/debug/onepipeline-api"), ["serve", "--runs-root", runsRoot, "--bind", `127.0.0.1:${API}`], { stdio: "inherit" });
const vite = (appRoot, port) =>
  spawn(join(root, "apps/dag-ui/node_modules/.bin/vite"), ["--port", String(port), "--strictPort"], {
    cwd: join(appRoot, "apps/dag-ui"),
    env: { ...process.env, DAG_UI_API_URL: `http://127.0.0.1:${API}` },
    stdio: "inherit",
  });
const uis = [vite(baseDir, PORTS.before), vite(root, PORTS.after)];
const stop = () => {
  api.kill();
  for (const ui of uis) ui.kill();
  rmSync(baseDir, { recursive: true, force: true });
  rmSync(runsRoot, { recursive: true, force: true });
};

async function waitFor(url) {
  for (let i = 0; i < 120; i++) {
    try { if ((await fetch(url)).status < 500) return; } catch {}
    await new Promise((r) => setTimeout(r, 500));
  }
  throw new Error(`${url} never answered`);
}

/** Every `sidebar` array in a subscription answer, replaced by the fixture rows. */
function withFixture(value, rows) {
  if (Array.isArray(value)) return value.map((v) => withFixture(v, rows));
  if (value === null || typeof value !== "object") return value;
  return Object.fromEntries(
    Object.entries(value).map(([k, v]) => [k, k === "sidebar" && Array.isArray(v) ? rows : withFixture(v, rows)]),
  );
}

async function openAll(page) {
  const nav = page.getByRole("navigation", { name: "Projects" });
  for (let i = 0; i < 20; i++) {
    const closed = nav.locator('button.project-toggle[aria-expanded="false"]');
    if ((await closed.count()) === 0) return;
    await closed.first().click();
  }
}

try {
  await waitFor(`http://127.0.0.1:${API}/healthz`);
  for (const port of Object.values(PORTS)) await waitFor(`http://127.0.0.1:${port}/`);
  const browser = await chromium.launch();
  // The paired shots are the navigation column alone: the Host page beside it
  // names this machine, and is the same on both sides.
  const NAV = { x: 0, y: 0, width: 280, height: VIEWPORT.height };
  const shot = async (mode, name, act, clip = NAV) => {
    const page = await browser.newPage({ viewport: VIEWPORT });
    const rows = spikeRows(mode);
    await page.route("**/api/v2/subscriptions", async (route) => {
      if (route.request().method() !== "POST") return route.continue();
      const response = await route.fetch();
      await route.fulfill({ response, json: withFixture(await response.json(), rows) });
    });
    // The Host page, so neither app selects a fixture run and reads it.
    const query = mode === "after" ? "?page=host&spike=after" : "?page=host";
    await page.goto(`http://127.0.0.1:${PORTS[mode]}/${query}`);
    await page.getByRole("navigation", { name: "Projects" }).locator(".project-row").first().waitFor();
    await openAll(page);
    await act?.(page);
    await page.waitForTimeout(400);
    await page.screenshot({ path: join(out, `${name}-${mode}.png`), ...(clip ? { clip } : {}) });
    await page.close();
  };
  const kinds = async (page) => {
    await page.locator("details.kind-filter > summary").click();
  };
  for (const mode of ["before", "after"]) {
    await shot(mode, "navigation");
    await shot(mode, "run-kinds", kinds);
  }
  await shot("after", "project-page", async (page) => {
    await page.locator("button.project-open", { hasText: "Plans checked" }).first().click();
    await page.getByRole("heading", { name: "Outputs" }).waitFor();
  }, null);
  await browser.close();
  console.log(`wrote ${out} (before from ${base})`);
} finally {
  stop();
}
