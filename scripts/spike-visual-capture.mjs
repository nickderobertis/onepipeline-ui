#!/usr/bin/env node
// SPIKE MOCK (spike-visual, user-words-in-briefs): re-captures every image of the
// spike report. Throwaway, never lands.
//
//   node scripts/spike-visual-capture.mjs <out-dir>
//
// "Before" is the released onepipeline-api 0.92.0 (this branch's base, v0.92.0),
// whose embedded bundle is the unchanged base's view; "after" is a `vite preview`
// of this branch's mock bundle proxied to the same server. Both read the
// readability fixture corpus, whose 128-character run is the long-titled run.
import { execFileSync, spawn } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, realpathSync, rmSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { chromium } from "@playwright/test";

const root = resolve(import.meta.dirname, "..");
const out = resolve(process.argv[2] ?? "");
if (!process.argv[2]) throw new Error("pass the directory the images go to");
mkdirSync(out, { recursive: true });
const LONG =
  "readable-driver-dead-with-the-longest-run-id-the-read-api-admits-so-the-header-truncates-it-beside-its-badge-and-the-updates-128";

// The base's server: the released 0.92.0 binary, under the layout serve-fixture reads.
const scratch = mkdtempSync(join(process.env.ONEPIPELINE_NODE_SCRATCH_DIR ?? "/tmp", "spike-"));
const launcher = realpathSync(execFileSync("sh", ["-c", "command -v onepipeline-api"], { encoding: "utf8" }).trim());
mkdirSync(join(scratch, "debug"));
copyFileSync(
  join(dirname(launcher), "../../onepipeline-api-cli-linux-x64/bin/onepipeline-api"),
  join(scratch, "debug/onepipeline-api"),
);
execFileSync(join(scratch, "debug/onepipeline-api"), ["--version"], { stdio: "inherit" });
execFileSync("npx", ["vite", "build"], { cwd: join(root, "apps/dag-ui"), stdio: "ignore" });

const API = 18931 + Math.floor(Math.random() * 500);
const UI = API + 1000;
const workspace = mkdtempSync("/tmp/dag-ui-e2e-spike-");
const children = [
  spawn("node", [join(root, "apps/dag-ui-e2e/fixtures/serve-fixture.mjs"), "--workspace", workspace, "--port", String(API), "--ui", "--readability-corpus"], { env: { ...process.env, CARGO_TARGET_DIR: scratch }, stdio: "inherit", detached: true }),
  spawn("npx", ["vite", "preview", "--host", "127.0.0.1", "--port", String(UI), "--strictPort"], { cwd: join(root, "apps/dag-ui"), env: { ...process.env, DAG_UI_API_URL: `http://127.0.0.1:${API}` }, stdio: "ignore", detached: true }),
];
const up = async (url) => {
  for (let i = 0; i < 60; i++) {
    try { if ((await fetch(url)).ok) return; } catch {}
    await new Promise((r) => setTimeout(r, 1000));
  }
  throw new Error(`${url} never answered`);
};
const BEFORE = `http://127.0.0.1:${API}`;
const AFTER = `http://127.0.0.1:${UI}`;

const browser = await chromium.launch();
try {
  await up(`${BEFORE}/healthz`);
  await up(`${AFTER}/`);
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  const open = async (url) => {
    await page.goto(url);
    await page.locator("[data-first-screen]").waitFor({ state: "detached" });
    await page.waitForTimeout(2000);
  };
  const shot = (name, locator) =>
    (locator ?? page).screenshot({ path: join(out, `${name}.png`) });

  for (const [side, origin] of [["before", BEFORE], ["after", AFTER]]) {
    await open(`${origin}/?run=${LONG}`);
    await page.getByRole("heading", { name: LONG }).first().waitFor();
    // Today's grouping below the session, opened as the base shows it.
    if (side === "after") await page.getByRole("button", { name: "Expand Other runs" }).click();
    // Sidebar beside the header with the long title, as one frame.
    await shot(`sidebar-${side}`);
    await shot(`header-${side}`, page.getByRole("region", { name: "Run header" }));
  }
  await open(`${AFTER}/?session=1c9014b6`);
  await page.getByText("Answered action item").waitFor();
  await page.setViewportSize({ width: 1440, height: 1250 });
  await shot("session-conversation");
  await page.setViewportSize({ width: 1440, height: 900 });
  await open(`${AFTER}/?session=none`);
  await page.getByText("This session has no recorded history.").waitFor();
  await shot("session-no-history");

  const cli = (args) => execFileSync("node", [join(root, "scripts/spike-launching-session-cli.mjs"), ...args], { encoding: "utf8" });
  const esc = (t) => t.replace(/&/g, "&amp;").replace(/</g, "&lt;");
  const term = (cmd, text) => `<div style="padding:16px 22px;border-bottom:1px solid #30363d"><div style="color:#7ee787">$ ${cmd}</div><pre style="margin:0;font:inherit">${esc(text)}</pre></div>`;
  await page.setViewportSize({ width: 1200, height: 400 });
  await page.setContent(`<body style="margin:0;background:#0d1117"><div id="term" style="display:inline-block;background:#0d1117;color:#e6edf3;font:14px/1.5 'DejaVu Sans Mono',monospace">${term("onepipeline transcript user-words-in-briefs-planning-10 --launching-session", cli([]))}${term("onepipeline transcript readable-idle --launching-session", cli(["--none", "readable-idle"]))}</div></body>`);
  await shot("cli-launching-session", page.locator("#term"));
} finally {
  await browser.close();
  for (const child of children) process.kill(-child.pid, "SIGTERM");
  rmSync(workspace, { recursive: true, force: true });
  rmSync(scratch, { recursive: true, force: true });
}
console.log(`spike-visual: images in ${out}`);
