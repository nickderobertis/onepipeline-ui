#!/usr/bin/env node
// SPIKE MOCK (spike-visual, user-words-in-briefs): re-captures every image of the
// spike report. Throwaway, never lands.
//
//   node scripts/spike-visual-capture.mjs <out-dir> [--sidebar]
//
// Every run captures the sidebar's two afters: sidebar-after-opens.png (the sidebar
// as it opens) and sidebar-after-chosen.png (the page after choosing the first
// session's project holding the long-titled main run), composed side by side into the
// report's sidebar-after-projects.png; `--sidebar` captures only those.
//
// "Before" is the released onepipeline-api 0.92.0 (this branch's base, v0.92.0),
// whose embedded bundle is the unchanged base's view; "after" is a `vite preview`
// of this branch's mock bundle proxied to the same server. Both read the
// readability fixture corpus, whose 128-character run is the long-titled run.
import { execFileSync, spawn } from "node:child_process";
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync } from "node:fs";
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

  {
    // As it opens: sessions expanded to their project rows, every project collapsed.
    await open(`${AFTER}/`);
    const nav = page.getByRole("list", { name: "Runs", exact: true });
    await nav.waitFor();
    const box = await nav.evaluate((el) => {
      let n = el;
      while (n.parentElement && n.parentElement.getBoundingClientRect().width < 600) n = n.parentElement;
      const r = n.getBoundingClientRect();
      return { x: 0, y: 0, width: Math.ceil(r.right), height: 900 };
    });
    await page.mouse.move(1300, 850);
    await page.screenshot({ path: join(out, "sidebar-after-opens.png"), clip: box });
    // Choosing the first session's project holding the long-titled main run.
    await nav.getByRole("button", { name: /^observatory:launching-sessions 1 root runs$/ }).click();
    await page.getByRole("heading", { name: LONG }).first().waitFor();
    await page.waitForTimeout(1500);
    await page.evaluate(() => document.activeElement?.blur());
    await page.mouse.move(1300, 850);
    await shot("sidebar-after-chosen");
    // The report's one "after": the sidebar as it opens beside the page after choosing.
    const img = (name) => `data:image/png;base64,${readFileSync(join(out, `${name}.png`)).toString("base64")}`;
    const pane = (label, name) => `<figure style="margin:0"><figcaption style="color:#e6edf3;font:600 16px sans-serif;margin:0 0 8px">${label}</figcaption><img src="${img(name)}" style="display:block;border:1px solid #30363d"></figure>`;
    await page.setViewportSize({ width: 1900, height: 1000 });
    await page.setContent(`<body style="margin:0;background:#0d1117"><div id="pair" style="display:inline-flex;gap:24px;padding:16px">${pane("1. As it opens", "sidebar-after-opens")}${pane("2. After choosing observatory:launching-sessions: expanded, its newest run selected and open", "sidebar-after-chosen")}</div></body>`);
    await shot("sidebar-after-projects", page.locator("#pair"));
    await page.setViewportSize({ width: 1440, height: 900 });
  }
  if (!process.argv.includes("--sidebar")) for (const [side, origin] of [["before", BEFORE], ["after", AFTER]]) {
    await open(`${origin}/?run=${LONG}`);
    await page.getByRole("heading", { name: LONG }).first().waitFor();
    // Sidebar beside the header with the long title, as one frame (the afters are
    // the --sidebar captures).
    if (side === "before") await shot("sidebar-before");
    await shot(`header-${side}`, page.getByRole("region", { name: "Run header" }));
  }
  if (!process.argv.includes("--sidebar")) {
  await open(`${AFTER}/?session=1c9014b6`);
  await page.getByText("Answered action item").waitFor();
  await page.setViewportSize({ width: 1440, height: 1250 });
  await shot("session-conversation");

  const cli = (args) => execFileSync("node", [join(root, "scripts/spike-launching-session-cli.mjs"), ...args], { encoding: "utf8" });
  const esc = (t) => t.replace(/&/g, "&amp;").replace(/</g, "&lt;");
  const term = (cmd, text) => `<div style="padding:16px 22px;border-bottom:1px solid #30363d"><div style="color:#7ee787">$ ${cmd}</div><pre style="margin:0;font:inherit">${esc(text)}</pre></div>`;
  await page.setViewportSize({ width: 1200, height: 400 });
  await page.setContent(`<body style="margin:0;background:#0d1117"><div id="term" style="display:inline-block;background:#0d1117;color:#e6edf3;font:14px/1.5 'DejaVu Sans Mono',monospace">${term("onepipeline transcript user-words-in-briefs-planning-10 --launching-session", cli([]))}${term("onepipeline transcript readable-idle --launching-session", cli(["--none", "readable-idle"]))}</div></body>`);
  await shot("cli-launching-session", page.locator("#term"));
  }
} finally {
  await browser.close();
  for (const child of children) process.kill(-child.pid, "SIGTERM");
  rmSync(workspace, { recursive: true, force: true });
  rmSync(scratch, { recursive: true, force: true });
}
console.log(`spike-visual: images in ${out}`);
