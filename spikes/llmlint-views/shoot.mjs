// Photographs every mock page in this directory into out/. Run by capture.sh.
import { readdirSync } from "node:fs";
import { createRequire } from "node:module";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

const here = import.meta.dirname;
const { chromium } = createRequire(join(here, "../../apps/dag-ui-e2e/package.json"))("@playwright/test");
const browser = await chromium.launch();
await Promise.all(
  readdirSync(here).filter((f) => f.endsWith(".html")).map(async (f) => {
    const phone = f.includes("phone");
    const page = await browser.newPage({
      viewport: phone ? { width: 390, height: 844 } : { width: 1440, height: f.startsWith("12") ? 600 : 900 },
      deviceScaleFactor: 2,
    });
    await page.goto(pathToFileURL(join(here, f)).href);
    const wide = await page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
    if (wide > 0) console.log(`${f}: ${wide}px wider than its page`);
    await page.screenshot({ path: join(here, "out", f.replace(".html", ".png")), fullPage: true });
  }),
);
await browser.close();
