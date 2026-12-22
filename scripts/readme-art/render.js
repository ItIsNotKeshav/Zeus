// Renders the README artwork in landing.html to PNGs with Playwright.
//   node scripts/readme-art/render.js SHOTS_DIR HERO_STILL OUT_DIR
// SHOTS_DIR holds raw demo screenshots (scripts/readme-shots.sh makes them);
// HERO_STILL is still-dock.png from stills.py.
const path = require('path');
const { chromium } = require('playwright');
const [shots, still, out] = process.argv.slice(2).map(p => path.resolve(p));
(async () => {
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1700, height: 1200 }, deviceScaleFactor: 2 });
  for (const part of ['hero', 'lights', 'reader', 'themes', 'features']) {
    const url = 'file://' + path.join(__dirname, 'landing.html') + `?part=${part}&shots=file://${shots}&still=file://${still}`;
    await page.goto(url);
    await page.evaluate(() => document.fonts.ready);
    await page.waitForLoadState('networkidle');
    await page.locator('#art').screenshot({ path: path.join(out, `${part}.png`), omitBackground: true });
  }
  await browser.close();
})();
