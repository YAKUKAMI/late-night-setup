const { app, BrowserWindow, Tray, Menu, globalShortcut, ipcMain, nativeImage, screen } = require('electron');
const { spawn } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');
const readline = require('node:readline');
const { fetchWords } = require('./lyrics');

const COMMANDS = new Set(['toggle', 'next', 'prev']);
const show = { light: true, lyrics: true };
let overlay, player, backdrop, tray, media;
let quitting = false;
let trackKey = null;
let snapshot = { track: { active: false }, art: null, words: [], shift: 0 };

function broadcast(channel, payload) {
  for (const win of [overlay, player, backdrop]) {
    if (win && !win.isDestroyed()) win.webContents.send(channel, payload);
  }
}

// The overlay lives on the wallpaper, below every app, and rises only above the full-screen player.
function screenArea() {
  const { x, y, width, height } = screen.dipToScreenRect(null, screen.getPrimaryDisplay().bounds);
  return `${x} ${y} ${width} ${height}`;
}

function placeOverlay() {
  if (overlay.isDestroyed()) return;
  const abovePlayer = Boolean(player?.isFocused());
  const handle = abovePlayer ? 0 : overlay.getNativeWindowHandle().readBigUInt64LE();
  media.stdin.write(`wallpaper ${handle} ${screenArea()}\n`);
  overlay.setAlwaysOnTop(abovePlayer, 'screen-saver');
}

function onMedia(update) {
  const { art, ...track } = update;
  track.at = Date.now();
  snapshot.track = track;

  const key = track.active ? `${track.artist}|${track.title}` : null;
  if (key !== trackKey) {
    trackKey = key;
    snapshot.art = null;
    snapshot.words = [];
    broadcast('art', null);
    snapshot.shift = readShifts()[key] ?? 0;
    broadcast('shift', { value: snapshot.shift });
    broadcast('words', []);
    if (key) loadWords(key);
  }
  broadcast('track', track);
  if (art) {
    snapshot.art = art;
    broadcast('art', art);
  }
}

async function loadWords(key) {
  // Players update the title before the duration, and the duration picks the right lyrics.
  await new Promise((resolve) => setTimeout(resolve, 1000));
  for (let attempt = 0; attempt < 3 && key === trackKey; attempt++) {
    try {
      const words = await fetchWords(snapshot.track);
      if (key !== trackKey) return;
      snapshot.words = words;
      broadcast('words', words);
      return;
    } catch (error) {
      console.error('lyrics:', error.message);
      await new Promise((resolve) => setTimeout(resolve, 3000));
    }
  }
}

function startMedia() {
  const script = path.join(__dirname, 'media.ps1');
  media = spawn('powershell.exe', ['-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', script], { windowsHide: true });
  readline.createInterface({ input: media.stdout }).on('line', (line) => {
    try { onMedia(JSON.parse(line)); } catch (error) { console.error('media:', error.message); }
  });
  media.stderr.on('data', (data) => console.error('media:', String(data).trim()));
  media.stdin.on('error', () => {});
  media.on('error', (error) => console.error('media:', error.message));
  media.on('close', () => { if (!quitting) setTimeout(() => { startMedia(); placeOverlay(); placeBackdrop(); }, 2000); });
}

function pageOptions() {
  return { preload: path.join(__dirname, 'preload.js'), backgroundThrottling: false };
}

function createOverlay() {
  overlay = new BrowserWindow({
    ...screen.getPrimaryDisplay().bounds,
    transparent: true, frame: false, thickFrame: false, resizable: false, movable: false, focusable: false,
    skipTaskbar: true, hasShadow: false, show: false, webPreferences: pageOptions(),
  });
  overlay.setIgnoreMouseEvents(true);
  // Windows closes the overlay along with its owner when Explorer restarts.
  overlay.on('closed', () => { if (!quitting) setTimeout(createOverlay, 3000); });

  const { session } = overlay.webContents;
  // Audio only: the page's own frame stands in for the video, so the screen is never captured.
  session.setDisplayMediaRequestHandler((request, callback) => callback({ video: request.frame, audio: 'loopback' }));
  overlay.webContents.on('did-finish-load', () => {
    overlay.showInactive();
    placeOverlay();
    // getDisplayMedia needs a user gesture, which a click-through window never gets.
    overlay.webContents.executeJavaScript('startAudio()', true).catch((error) => console.error('audio:', error.message));
  });
  overlay.loadFile(path.join(__dirname, 'overlay.html'));
}

// The app's own wallpaper: cover colour, sound bars, cover and title, behind the desktop icons.
function createBackdrop() {
  backdrop = new BrowserWindow({
    ...screen.getPrimaryDisplay().bounds,
    frame: false, thickFrame: false, resizable: false, focusable: false, skipTaskbar: true, hasShadow: false,
    show: false, backgroundColor: '#161a22', webPreferences: pageOptions(),
  });
  backdrop.on('closed', () => {
    // Null means it was switched off; anything else is Explorer restarting.
    if (!backdrop || quitting) return;
    backdrop = null;
    setTimeout(createBackdrop, 3000);
  });
  backdrop.webContents.on('did-finish-load', () => {
    placeBackdrop();
    backdrop.showInactive();
  });
  backdrop.loadFile(path.join(__dirname, 'backdrop.html'));
}

function placeBackdrop() {
  if (backdrop) media.stdin.write(`behind-icons ${backdrop.getNativeWindowHandle().readBigUInt64LE()} ${screenArea()}\n`);
}

function toggleBackdrop() {
  if (backdrop) {
    const window = backdrop;
    backdrop = null;
    media.stdin.write(`behind-icons 0 ${screenArea()}\n`);
    window.destroy();
  } else createBackdrop();
  tray.setContextMenu(buildMenu());
}

function togglePlayer() {
  if (player) return player.close();
  player = new BrowserWindow({
    ...screen.getPrimaryDisplay().bounds,
    fullscreen: true, frame: false, backgroundColor: '#000000', title: 'Late Night Setup', webPreferences: pageOptions(),
  });
  player.on('focus', placeOverlay);
  player.on('blur', placeOverlay);
  player.on('closed', () => { player = null; placeOverlay(); });
  player.loadFile(path.join(__dirname, 'player.html'));
}

const shiftFile = () => path.join(app.getPath('userData'), 'lyric-shifts.json');

function readShifts() {
  try { return JSON.parse(fs.readFileSync(shiftFile(), 'utf8')); } catch { return {}; }
}

// Positive values show the words later. Each song keeps its own shift.
function shiftLyrics(step) {
  if (!trackKey) return;
  const shifts = readShifts();
  snapshot.shift = shifts[trackKey] = Math.round(((shifts[trackKey] ?? 0) + step) * 10) / 10;
  fs.writeFileSync(shiftFile(), JSON.stringify(shifts));
  broadcast('shift', { value: snapshot.shift, announce: true });
}

function toggleLayer(name) {
  show[name] = !show[name];
  broadcast('show', show);
  tray.setContextMenu(buildMenu());
}

function buildMenu() {
  return Menu.buildFromTemplate([
    { label: 'Full-screen player', accelerator: 'Ctrl+Alt+P', click: togglePlayer },
    { label: 'Edge light', type: 'checkbox', checked: show.light, accelerator: 'Ctrl+Alt+E', click: () => toggleLayer('light') },
    { label: 'Lyrics', type: 'checkbox', checked: show.lyrics, accelerator: 'Ctrl+Alt+L', click: () => toggleLayer('lyrics') },
    { label: 'Background', type: 'checkbox', checked: Boolean(backdrop), accelerator: 'Ctrl+Alt+B', click: toggleBackdrop },
    { type: 'separator' },
    { label: 'Words 0.1 s earlier', accelerator: 'Ctrl+Alt+[', click: () => shiftLyrics(-0.1) },
    { label: 'Words 0.1 s later', accelerator: 'Ctrl+Alt+]', click: () => shiftLyrics(0.1) },
    { type: 'separator' },
    { label: 'Quit', click: () => app.quit() },
  ]);
}

function trayIcon() {
  const size = 32;
  const pixels = Buffer.alloc(size * size * 4);
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      const edge = Math.min(x, y, size - 1 - x, size - 1 - y);
      if (edge >= 3 && edge < 8) pixels.set([255, 90, 200, 255], (y * size + x) * 4);
    }
  }
  return nativeImage.createFromBitmap(pixels, { width: size, height: size });
}

ipcMain.handle('snapshot', () => ({ ...snapshot, show }));
ipcMain.on('command', (_event, name) => { if (COMMANDS.has(name)) media.stdin.write(`${name}\n`); });
ipcMain.on('bars', (_event, levels) => backdrop?.webContents.send('bars', levels));
ipcMain.on('close-player', () => player?.close());

if (!app.requestSingleInstanceLock()) {
  app.quit();
} else {
  app.on('before-quit', () => { quitting = true; media?.stdin.end(); });
  app.on('window-all-closed', () => {});
  app.whenReady().then(() => {
    tray = new Tray(trayIcon());
    tray.setToolTip('Late Night Setup');
    tray.setContextMenu(buildMenu());
    startMedia();
    createBackdrop();
    createOverlay();
    tray.setContextMenu(buildMenu());
    screen.on('display-metrics-changed', () => {
      placeOverlay();
      placeBackdrop();
    });
    const shortcuts = {
      'Ctrl+Alt+P': togglePlayer,
      'Ctrl+Alt+E': () => toggleLayer('light'),
      'Ctrl+Alt+L': () => toggleLayer('lyrics'),
      'Ctrl+Alt+B': toggleBackdrop,
      'Ctrl+Alt+[': () => shiftLyrics(-0.1),
      'Ctrl+Alt+]': () => shiftLyrics(0.1),
    };
    for (const [keys, action] of Object.entries(shortcuts)) {
      if (!globalShortcut.register(keys, action)) console.error(`shortcut ${keys} is taken by another app`);
    }
  });
}
