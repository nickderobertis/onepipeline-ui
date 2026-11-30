import { chromium } from "@playwright/test";
const [base, address, rate] = process.argv.slice(2);
const browser = await chromium.launch();
const page = await browser.newPage();
const cdp = await page.context().newCDPSession(page);
await cdp.send("Emulation.setCPUThrottlingRate", { rate: Number(rate) });
const t0 = Date.now();
await page.goto(base + address);
const region = page.getByRole("region", { name: "Timeline item detail" });
for (let i = 0; i < 200; i++) {
  if (await page.getByRole("article").count() > 0) break;
  await page.waitForTimeout(100);
}
console.log(((Date.now()-t0)/1000).toFixed(1), "regions", await region.count());
const art = page.getByRole("article").first();
console.log("article name:", await art.getAttribute("aria-label"));
console.log(await page.locator("body").ariaSnapshot().then(s => s.split("\n").filter(l => /region|article|complementary|heading|dialog|Item detail|Loading|alert|status/i.test(l)).join("\n")));
await browser.close();
