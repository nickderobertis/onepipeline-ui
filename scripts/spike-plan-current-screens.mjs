#!/usr/bin/env node
// Throwaway visual spike (plan-current-version-only): re-captures the mock's
// screenshots. Starts the read API over an empty runs root and the dag-ui dev
// server in front of it, then drives Chromium over `?spike=before|after`, whose
// fixture runs the app hard-codes (apps/dag-ui/src/spike/fixture.ts).
// Usage: node scripts/spike-plan-current-screens.mjs [out-dir]
import { spawn, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { chromium } from "playwright";

const root = resolve(import.meta.dirname, "..");
const out = resolve(process.argv[2] ?? join(root, "shots/local/spike-plan-current"));
mkdirSync(out, { recursive: true });
const API = 18790;
const UI = 15199;
const VIEWPORT = { width: 1440, height: 900 };

const built = spawnSync("cargo", ["build", "--bin", "onepipeline-api"], { cwd: root, stdio: "inherit" });
if (built.status !== 0) process.exit(built.status ?? 1);
const runsRoot = mkdtempSync(join(tmpdir(), "spike-runs-"));
const api = spawn(join(root, "target/debug/onepipeline-api"), ["serve", "--runs-root", runsRoot, "--bind", `127.0.0.1:${API}`], { stdio: "inherit" });
const ui = spawn(join(root, "apps/dag-ui/node_modules/.bin/vite"), ["--port", String(UI), "--strictPort"], {
  cwd: join(root, "apps/dag-ui"),
  env: { ...process.env, DAG_UI_API_URL: `http://127.0.0.1:${API}` },
  stdio: "inherit",
});
const stop = () => { api.kill(); ui.kill(); };

async function waitFor(url) {
  for (let i = 0; i < 120; i++) {
    try { if ((await fetch(url)).status < 500) return; } catch {}
    await new Promise((r) => setTimeout(r, 500));
  }
  throw new Error(`${url} never answered`);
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
  await waitFor(`http://127.0.0.1:${UI}/`);
  const browser = await chromium.launch();
  const shot = async (mode, name, act) => {
    const page = await browser.newPage({ viewport: VIEWPORT });
    await page.goto(`http://127.0.0.1:${UI}/?spike=${mode}`);
    await page.getByRole("navigation", { name: "Projects" }).locator(".project-row").first().waitFor();
    await openAll(page);
    await act?.(page);
    await page.waitForTimeout(400);
    await page.screenshot({ path: join(out, `${name}-${mode}.png`) });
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
  });
  await browser.close();
  console.log(`wrote ${out}`);
} finally {
  stop();
}
