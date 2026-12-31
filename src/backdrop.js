const byId = (id) => document.getElementById(id);
const canvas = byId('bars');
const pen = canvas.getContext('2d');
const FLOOR = 60;
const css = ([r, g, b]) => `rgb(${r | 0}, ${g | 0}, ${b | 0})`;

let accent = [120, 130, 150];
let targets = [];
let heights = [];
let heardAt = 0;

function resize() {
  canvas.width = canvas.clientWidth * devicePixelRatio;
  canvas.height = canvas.clientHeight * devicePixelRatio;
}

function setTrack(track) {
  byId('media').classList.toggle('idle', !track.active);
  if (!track.active) return;
  byId('title').textContent = track.title;
  byId('artist').textContent = track.artist;
}

function setArt(art) {
  if (art) byId('cover').src = art;
}

byId('cover').addEventListener('load', () => {
  const found = readColors(byId('cover'));
  // A cover without a clear colour gets slate instead of the overlay's default purple.
  const [hue, saturation] = found === DEFAULT_COLORS ? [218, 0.2] : [toHsl(...found[0])[0], 0.62];
  accent = fromHsl(hue, saturation, 0.5);
  document.body.style.backgroundColor = css(fromHsl(hue, saturation, 0.17));
  document.body.style.setProperty('--accent', css(fromHsl(hue, saturation, 0.36)));
});

function frame(time) {
  const quiet = time - heardAt > 200;
  pen.clearRect(0, 0, canvas.width, canvas.height);
  pen.fillStyle = css(accent);
  const slot = canvas.width / (targets.length || 1);
  const line = 3 * devicePixelRatio;
  targets.forEach((target, i) => {
    const goal = quiet ? 0 : Math.max(0, (target - FLOOR) / (255 - FLOOR)) ** 1.4;
    heights[i] = (heights[i] ?? 0) + (goal - (heights[i] ?? 0)) * (goal > (heights[i] ?? 0) ? 0.55 : 0.14);
    const height = line + heights[i] * (canvas.height - line);
    pen.fillRect(i * slot, canvas.height - height, slot * 0.68, height);
  });
  requestAnimationFrame(frame);
}

addEventListener('resize', resize);
resize();
setup.on('track', setTrack);
setup.on('art', setArt);
setup.on('bars', (levels) => { targets = levels; heardAt = performance.now(); });
setup.snapshot().then((s) => { setTrack(s.track); setArt(s.art); });
requestAnimationFrame(frame);
