// Runs the real app against whatever is playing: npx electron test/smoke.js <output dir>
const { app, BrowserWindow, Menu } = require('electron');
const fs = require('node:fs');
const path = require('node:path');
const out = process.argv[2];
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

let menu;
const build = Menu.buildFromTemplate;
Menu.buildFromTemplate = (template) => { menu = template; return build(template); };
require('../src/main.js');

app.whenReady().then(async () => {
  await wait(7000);
  const find = (page) => BrowserWindow.getAllWindows().find((win) => win.webContents.getURL().endsWith(page));
  const overlay = find('overlay.html');
  const run = (code) => overlay.webContents.executeJavaScript(code);
  const save = async (win, name) => fs.writeFileSync(path.join(out, name), (await win.webContents.capturePage()).toPNG());
  menu.find((item) => item.label === 'Full-screen player').click();
  await wait(2500);
  const player = find('player.html');
  await save(player, 'player.png');
  const levels = [];
  for (let i = 0; i < 4; i++) {
    levels.push(await run('level'));
    await save(overlay, `overlay${i}.png`);
    await wait(1300);
  }
  const fps = await run(`new Promise((done) => { let n = 0; const t0 = performance.now();
    (function step() { n++; performance.now() - t0 < 2000 ? requestAnimationFrame(step) : done(n / 2); })(); })`);
  console.log(JSON.stringify(await run('({ track, words: words.length, colors, audio: !!analyser })')));
  console.log(JSON.stringify({ levels, fps }));
  const darkRed = await run(`(async () => { const c = document.createElement('canvas'); c.width = c.height = 300;
    const g = c.getContext('2d'); g.fillStyle = '#050505'; g.fillRect(0, 0, 300, 300);
    g.fillStyle = '#3a0508'; g.fillRect(0, 200, 300, 60); return readColors(c); })()`);
  console.log(JSON.stringify({ darkRed }));

  const click = (selector) => player.webContents.executeJavaScript(`document.querySelector('${selector}').click()`);
  const playing = () => run('track.playing');
  const before = await playing();
  await click('[data-command=toggle]');
  await wait(1200);
  const paused = await playing();
  await click('[data-command=toggle]');
  await wait(1200);
  console.log(JSON.stringify({ before, afterToggle: paused, afterSecondToggle: await playing() }));

  const layer = (label) => menu.find((item) => item.label === label).click();
  const litPixels = () => run(`new Promise((done) => requestAnimationFrame(() => {
    const { data } = ctx.getImageData(0, 0, canvas.width, canvas.height);
    let n = 0; for (let i = 3; i < data.length; i += 4) if (data[i]) n++; done(n); }))`);
  const litOn = await litPixels();
  layer('Edge light');
  layer('Lyrics');
  await wait(200);
  console.log(JSON.stringify({ litOn, litOff: await litPixels() }));
  await click('#close');
  await wait(500);
  console.log(JSON.stringify({ playerClosed: player.isDestroyed(), overlayAlive: !overlay.isDestroyed() }));
  app.quit();
});
