// Renders the README artwork in landing.html to PNGs with Playwright.
//   node scripts/readme-art/render.js SHOTS_DIR WALLPAPER OUT_DIR
// SHOTS_DIR holds raw demo screenshots (scripts/readme-shots.sh makes them).
// Also writes OUT_DIR/mac-window.json: where the app window sits in mac.png,
// for scripts/readme-art/demo-gif.sh to paste the demo's frames into.
const fs = require('fs');
const path = require('path');
const { chromium } = require('playwright');
const [shots, wall, out] = process.argv.slice(2).map(p => path.resolve(p));
(async () => {
  const browser = await chromium.launch();
  const page = await browser.newPage({ viewport: { width: 1700, height: 1200 }, deviceScaleFactor: 1 });
  for (const part of ['hero', 'mac', 'lights', 'themes', 'features']) {
    const url = 'file://' + path.join(__dirname, 'landing.html') + `?part=${part}&shots=file://${shots}&wall=file://${wall}`;
    await page.goto(url);
    await page.evaluate(() => document.fonts.ready);
    await page.waitForLoadState('networkidle');
    const art = page.locator('#art');
    await art.screenshot({ path: path.join(out, `${part}.png`), omitBackground: true });
    if (part === 'mac') {
      const a = await art.boundingBox();
      const w = await page.locator('#appwin').boundingBox();
      const bar = 26; // the window's title bar, above the app
      fs.writeFileSync(path.join(out, 'mac-window.json'), JSON.stringify({
        x: Math.round(w.x - a.x), y: Math.round(w.y - a.y + bar), w: Math.round(w.width), h: Math.round(w.height - bar) }));
    }
  }
  await browser.close();
})();
