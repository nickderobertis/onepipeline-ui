// Photographs every view of index.html into images/. Run through capture.sh.
import { chromium } from "playwright";
import { copyFileSync, mkdirSync } from "node:fs";
const here = new URL("./", import.meta.url);
const views = [
  ["all", "01-all-repositories"], ["repo", "02-one-repository"], ["budget", "03-one-budget"],
  ["phoneList", "04-phone-list", 390, 844], ["phoneBudget", "05-phone-budget", 390, 844],
  ["cms", "06-other-design"], ["graph", "07-graph-cards-after"], ["overall", "08-overall-after"],
  ["node", "09-node-budgets-tab"], ["obudgets", "10-budgets-page"],
];
mkdirSync(new URL("images/", here), { recursive: true });
const browser = await chromium.launch();
for (const [hash, name, width = 1440, height = 900] of views) {
  const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor: 2 });
  page.on("pageerror", (e) => { console.error(hash, e.message); process.exitCode = 1; });
  await page.goto(`${new URL("index.html", here)}#${hash}`);
  await page.screenshot({ path: new URL(`images/${name}.png`, here).pathname, fullPage: true });
  await page.close();
}
await browser.close();
copyFileSync(new URL("before/04-graph-1440x900.png", here), new URL("images/07-graph-cards-before.png", here));
copyFileSync(new URL("before/01-run-list-overall-1440x900.png", here), new URL("images/08-overall-before.png", here));
