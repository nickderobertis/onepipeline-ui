import { chromium } from "@playwright/test";
const [base, address, rate, idPat] = process.argv.slice(2);
const browser = await chromium.launch();
const page = await browser.newPage();
const cdp = await page.context().newCDPSession(page);
await cdp.send("Emulation.setCPUThrottlingRate", { rate: Number(rate) });
const reqs = [];
page.on("requestfinished", (r) => { if (r.url().includes("/api/")) reqs.push([Date.now(), r.url().split("/api/")[1].slice(0, 110)]); });
const t0 = Date.now();
await page.goto(base + address);
const region = page.getByRole("region", { name: "Timeline item detail" });
const arts = region.getByRole("article", { name: new RegExp(`^Turn ${idPat}\\.\\d+ from `) });
let last = "";
for (let i = 0; i < 40; i++) {
  const n = await arts.count();
  const rc = await region.count();
  const any = await region.getByRole("article").count();
  const line = `regions=${rc} matching=${n} articles=${any}`;
  if (line !== last) { console.log(((Date.now() - t0) / 1000).toFixed(1) + "s", line); last = line; }
  if (n > 0) break;
  await page.waitForTimeout(500);
}
if (await arts.count() === 0) {
  console.log(await page.getByRole("complementary", { name: "Item detail panel" }).ariaSnapshot().catch((e) => "no panel: " + e.message));
}
for (const [t, u] of reqs) console.log(((t - t0) / 1000).toFixed(1), u);
await browser.close();
