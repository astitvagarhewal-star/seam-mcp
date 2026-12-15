// Renders frames of the composition to PNG via Playwright.
// Usage: node render.js <mode>   where mode = "stills" | "frames"
// stills: captures one still per scene plus mid-transition stills
// frames: captures every frame (0..N-1) into work/frames/
const { chromium } = require('playwright');
const fs = require('fs');
const path = require('path');
const { pathToFileURL } = require('url');

const work = __dirname;
const W = 1920, H = 1080, FPS = 30, DUR = 20;
const TOTAL = Math.round(DUR * FPS);

(async () => {
  const mode = process.argv[2] || 'stills';
  const browser = await chromium.launch({ args: ['--force-color-profile=srgb', '--font-render-hinting=none'] });
  const page = await browser.newPage({ viewport: { width: W, height: H }, deviceScaleFactor: 1 });

  await page.goto(pathToFileURL(path.join(work, 'composition.html')).href);
  await page.waitForFunction(() => window.__fontsReady === true, { timeout: 20000 });

  const scenes = await page.evaluate(() => window.SCENE_INFO);

  if (mode === 'stills') {
    const dir = path.join(work, 'stills');
    fs.rmSync(dir, { recursive: true, force: true });
    fs.mkdirSync(dir, { recursive: true });
    const marks = [];
    for (const s of scenes) {
      // settled frame inside the scene (after reveals, before fade-out)
      marks.push({ t: s.start + Math.min(s.dur * 0.72, s.dur - 0.35), name: `${s.id}-settled` });
      // early frame
      marks.push({ t: s.start + 0.18, name: `${s.id}-early` });
    }
    // mid-transition stills: last 2 frames of each scene + first 2 of next
    for (let i = 0; i < scenes.length - 1; i++) {
      const a = scenes[i], b = scenes[i + 1];
      marks.push({ t: a.end - 0.05, name: `trans-${a.id}-out` });
      marks.push({ t: b.start + 0.05, name: `trans-${b.id}-in` });
    }
    for (const m of marks) {
      await page.evaluate(t => window.setTime(t), m.t);
      await page.waitForTimeout(30);
      await page.screenshot({ path: path.join(dir, `${m.name}.png`) });
    }
    console.log(`stills: ${marks.length} captured -> ${dir}`);
  } else {
    const dir = path.join(work, 'frames');
    fs.rmSync(dir, { recursive: true, force: true });
    fs.mkdirSync(dir, { recursive: true });
    for (let f = 0; f < TOTAL; f++) {
      const t = f / FPS;
      await page.evaluate(t => window.setTime(t), t);
      await page.screenshot({ path: path.join(dir, `f${String(f).padStart(4, '0')}.png`) });
      if (f % 60 === 0) console.log('frame', f, '/', TOTAL);
    }
    console.log('frames:', TOTAL, '->', dir);
  }
  await browser.close();
})();
