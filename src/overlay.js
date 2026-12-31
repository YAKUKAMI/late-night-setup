const canvas = document.getElementById('stage');
const ctx = canvas.getContext('2d');
const glowCanvas = document.getElementById('glow');
const glow = glowCanvas.getContext('2d');
const auroraCanvas = document.getElementById('aurora');
const aurora = auroraCanvas.getContext('2d');
const GLOW_SCALE = 0.25;
const CORNER = 26;
const LEAD = 0.1;
const WORD_FADE_IN = 0.16;
const BAR_COUNT = 72;
const BARS_INTERVAL = 30;
const HELD_NOTE = 0.9;
const SCENE_FADE = 0.35;
const SCENE_LINGER = 3;

let track = { active: false };
let words = [];
let scenes = new Map();
let colors = DEFAULT_COLORS;
let show = { light: true, lyrics: true };
let analyser, spectrum, decibels;
let level = 0;
let bassLevel = 0;
let ceiling = 0.2;
let swell = 0;
let energy = 1;
let detectDrop = createDropDetector();
let announced = null;
let travel = 0;
let shift = 0;
let noticeUntil = 0;
let barsSentAt = 0;
let lastFrame = performance.now();

const clamp = (n, low = 0, high = 1) => Math.min(high, Math.max(low, n));
const rgba = ([r, g, b], alpha) => `rgba(${r | 0},${g | 0},${b | 0},${alpha})`;
const mix = (a, b, t) => a.map((v, i) => v + (b[i] - v) * t);

function resize() {
  canvas.width = innerWidth * devicePixelRatio;
  canvas.height = innerHeight * devicePixelRatio;
  ctx.setTransform(devicePixelRatio, 0, 0, devicePixelRatio, 0, 0);
  glowCanvas.width = innerWidth * GLOW_SCALE;
  glowCanvas.height = innerHeight * GLOW_SCALE;
  glow.setTransform(GLOW_SCALE, 0, 0, GLOW_SCALE, 0, 0);
}

async function startAudio() {
  const stream = await navigator.mediaDevices.getDisplayMedia({ video: true, audio: true });
  stream.getVideoTracks().forEach((t) => { t.enabled = false; });
  const audio = new AudioContext();
  analyser = audio.createAnalyser();
  analyser.fftSize = 1024;
  analyser.smoothingTimeConstant = 0.55;
  spectrum = new Uint8Array(analyser.frequencyBinCount);
  decibels = new Float32Array(analyser.frequencyBinCount);
  audio.createMediaStreamSource(new MediaStream(stream.getAudioTracks())).connect(analyser);
}

// Bass energy relative to the recent peak, so quiet and loud songs both pulse.
function updateLevel(dt) {
  let bass = 0;
  let amplitude = 0;
  if (analyser) {
    analyser.getByteFrequencyData(spectrum);
    analyser.getFloatFrequencyData(decibels);
    for (let i = 1; i <= 5; i++) {
      bass += spectrum[i] / 255 / 5;
      amplitude += 10 ** (decibels[i] / 20) / 5;
    }
  }
  // The byte spectrum squeezes loud and quiet together, so drops are judged on real amplitude.
  const heard = detectDrop(amplitude, dt);
  energy += (Math.sqrt(heard.energy) - energy) * clamp(dt * 2);
  ceiling = Math.max(0.2, bass, ceiling - dt * 0.03);
  const target = (bass / ceiling) ** 3;
  bassLevel += (target - bassLevel) * clamp(dt * (target > bassLevel ? 22 : 6));
  swell += (bassLevel - swell) * clamp(dt * 1.5);
  return heard.drop;
}

async function setArt(art) {
  if (!art) return;
  try {
    const image = new Image();
    image.src = art;
    await image.decode();
    colors = readColors(image);
    if (card) card.image = image;
    const key = `${track.artist}|${track.title}`;
    if (track.active && announced !== null && key !== announced) showCard(image, track.title, track.artist);
    announced = key;
  } catch (error) {
    console.error('cover colours:', error.message);
  }
}

// The light's body is the hue halfway between the cover's two colours; its tips are the second one.
function lightColors() {
  const [h1] = toHsl(...colors[0]);
  const [h2] = toHsl(...colors[1]);
  const turn = ((h2 - h1 + 540) % 360) - 180;
  // The chorus gets a wider, more saturated pair of colours.
  return {
    body: fromHsl((h1 + turn / 2 - 25 * hype + 360) % 360, 0.85 + 0.15 * hype, 0.7 - 0.06 * hype),
    tip: fromHsl((h2 + 35 * hype) % 360, 1, 0.56),
  };
}

function edgePath(w, h) {
  const r = CORNER;
  const quarter = (Math.PI * r) / 2;
  const sides = [
    [w - 2 * r, (d) => [r + d, 0]],
    [quarter, (d) => [w - r + r * Math.sin(d / r), r - r * Math.cos(d / r)]],
    [h - 2 * r, (d) => [w, r + d]],
    [quarter, (d) => [w - r + r * Math.cos(d / r), h - r + r * Math.sin(d / r)]],
    [w - 2 * r, (d) => [w - r - d, h]],
    [quarter, (d) => [r - r * Math.sin(d / r), h - r + r * Math.cos(d / r)]],
    [h - 2 * r, (d) => [0, h - r - d]],
    [quarter, (d) => [r - r * Math.cos(d / r), r - r * Math.sin(d / r)]],
  ];
  const length = sides.reduce((sum, [size]) => sum + size, 0);
  const point = (at) => {
    let d = (((at % 1) + 1) % 1) * length;
    for (const [size, locate] of sides) {
      if (d <= size) return locate(d);
      d -= size;
    }
    return [r, 0];
  };
  return point;
}

function drawLight(w, h, dt, time) {
  travel += dt * (0.1 + swell * 0.2 + hype * 0.15 + blastPower() * 0.5);
  const { body, tip } = lightColors();
  const calm = clamp(0.3 + 0.7 * energy + blastPower());
  const point = edgePath(w, h);
  const length = Math.min(1, 0.35 + 0.25 * calm + swell * 0.3 + hype * 0.15 + blastPower() * 0.4);
  const steps = 360;
  const unit = Math.min(w / 1920, h / 1080);
  for (let i = 0; i < steps * length; i++) {
    const along = i / (steps * length);
    const at = travel - length + i / steps;
    const taper = Math.sin(Math.PI * along) ** 0.45;
    const wave = 1 + 0.28 * Math.sin(at * 46 + time * 2.4) + 0.2 * Math.sin(at * 83 - time * 3.7);
    const thickness = (16 + 24 * level + 8 * hype + 45 * blastPower()) * calm * taper * wave * unit;
    const color = mix(tip, body, clamp(taper * 2.6 - 1.4));
    const from = point(at);
    const to = point(at + 1.3 / steps);
    for (const [target, width, alpha] of [[glow, thickness * 3 + 16, 0.85], [ctx, thickness * 1.2, 1]]) {
      target.strokeStyle = rgba(color, alpha * calm * clamp(taper * 2));
      target.lineWidth = width;
      target.beginPath();
      target.moveTo(...from);
      target.lineTo(...to);
      target.stroke();
    }
  }
}

function random(seed) {
  const x = Math.sin(seed * 127.1 + 311.7) * 43758.5453;
  return x - Math.floor(x);
}

function setWords(next) {
  words = next;
  scenes = new Map();
  for (const word of words) {
    if (!scenes.has(word.scene)) scenes.set(word.scene, []);
    scenes.get(word.scene).push(word);
  }
  for (const [id, list] of scenes) placeWords(list, id * 1000);
}

// Scatter the stars: far from each other, but within reach of the previous one.
function placeWords(list, seed) {
  list.forEach((word, i) => {
    let best = -Infinity;
    for (let k = 0; k < 40; k++) {
      const x = 0.12 + 0.76 * random(seed + i * 80 + k * 2);
      const y = 0.22 + 0.42 * random(seed + i * 80 + k * 2 + 1);
      let gap = 0.4;
      for (let j = 0; j < i; j++) gap = Math.min(gap, Math.hypot(x - list[j].x, (y - list[j].y) * 1.1));
      const jump = i ? Math.hypot(x - list[i - 1].x, y - list[i - 1].y) : 0.3;
      const score = gap - Math.max(0, jump - 0.38);
      if (score > best) { best = score; word.x = x; word.y = y; }
    }
  });
}

function drawStar(x, y, size, color, alpha) {
  ctx.beginPath();
  for (let i = 0; i < 8; i++) {
    const r = i % 2 ? size * 0.32 : size;
    ctx.lineTo(x + r * Math.sin((i * Math.PI) / 4), y - r * Math.cos((i * Math.PI) / 4));
  }
  ctx.closePath();
  ctx.fillStyle = rgba(color, alpha);
  ctx.fill();
}

// Overshoots past 1 and settles, so words land with a bounce.
function pop(t) {
  return 1 + 2.7 * (t - 1) ** 3 + 1.7 * (t - 1) ** 2;
}

function drawScene(list, now, fade, w, h) {
  const accent = colors[0];
  const pale = mix(accent, [255, 255, 255], 0.42);
  const unit = Math.min(w / 1920, h / 1080);
  const visible = list.filter((word) => word.start - LEAD <= now);

  for (let i = 1; i < visible.length; i++) {
    const [a, b] = [visible[i - 1], visible[i]];
    const reach = clamp((now - b.start + LEAD) / LEAD);
    const fresh = 1 - clamp((now - b.end) / 0.6);
    ctx.strokeStyle = rgba(pale, (0.5 + 0.5 * fresh) * fade);
    ctx.lineWidth = (1.6 + 1.6 * fresh) * unit;
    ctx.beginPath();
    ctx.moveTo(a.x * w, a.y * h);
    ctx.lineTo((a.x + (b.x - a.x) * reach) * w, (a.y + (b.y - a.y) * reach) * h);
    ctx.stroke();
  }

  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  for (const word of visible) {
    const x = word.x * w;
    const y = word.y * h;
    const arrive = clamp((now - word.start + LEAD) / LEAD);
    const focus = arrive * (1 - clamp((now - word.end) / 0.4));
    const boost = (word.big ? 1.5 : 1) * (word.chorus ? 1.2 : 1);
    // Held notes keep growing while they are sung.
    const held = word.end - word.start > HELD_NOTE ? clamp((now - word.start) / (word.end - word.start)) : 0;

    ctx.shadowColor = rgba(accent, fade);
    ctx.shadowBlur = 34 * focus * unit;
    drawStar(x, y, (12 + (12 + 7 * level) * focus) * boost * pop(arrive) * unit, mix(pale, accent, focus), fade * (0.75 + 0.25 * focus));
    if (focus > 0) {
      ctx.lineWidth = 2.5 * unit;
      ctx.strokeStyle = rgba(accent, 0.85 * focus * fade);
      ctx.beginPath();
      ctx.arc(x, y, (27 + 7 * level) * boost * arrive * unit, 0, 2 * Math.PI);
      ctx.stroke();
    }
    const blast = clamp((now - word.start) / 0.7);
    if (blast > 0 && blast < 1) {
      ctx.lineWidth = 3 * (1 - blast) * unit;
      ctx.strokeStyle = rgba(accent, 0.8 * (1 - blast) * fade);
      ctx.beginPath();
      ctx.arc(x, y, (30 + 95 * (1 - (1 - blast) ** 3)) * boost * unit, 0, 2 * Math.PI);
      ctx.stroke();
    }

    // Half the entrance happens before the word is sung, so it reads as on time.
    const enter = clamp((now - word.start) / WORD_FADE_IN + 0.5);
    if (enter > 0) {
      const small = word.big ? 44 : 25;
      const large = word.big ? 112 : 54;
      const size = (small + (large - small) * focus) * (0.5 + 0.5 * pop(enter)) * (word.chorus ? 1.2 : 1) * (1 + 0.35 * held * focus) * unit;
      ctx.font = `700 ${size}px "Segoe UI Variable Display", "Segoe UI", "Leelawadee UI", sans-serif`;
      const side = word.y < 0.5 ? 1 : -1;
      const half = ctx.measureText(word.text).width / 2 + 30 * unit;
      const textX = half * 2 > w ? w / 2 : clamp(x, half, w - half);
      const textY = y + side * ((20 + 14 * focus) * boost * unit + size * 0.6);
      ctx.fillStyle = rgba(pale, enter * fade * (0.75 + 0.25 * focus));
      // The dark halo keeps words readable on a light desktop; the accent glow goes on top.
      for (const [color, blur] of [['0,0,0', 9], [accent.map(Math.round).join(), (38 + 40 * held) * focus]]) {
        ctx.shadowColor = `rgba(${color},${fade})`;
        ctx.shadowBlur = blur * unit;
        ctx.fillText(word.text, textX, textY);
      }
    }
    ctx.shadowBlur = 0;
  }
}

function drawLyrics(now, w, h) {
  for (const [id, list] of scenes) {
    const start = list[0].start - LEAD;
    if (now < start) continue;
    const next = scenes.get(id + 1)?.[0].start - LEAD || Infinity;
    const end = Math.min(next, list.at(-1).end + SCENE_LINGER);
    const fade = 1 - clamp((now - end) / SCENE_FADE);
    if (now < end) list.shattered = false;
    else if (!list.shattered) {
      list.shattered = true;
      if (fade > 0) list.forEach((word) => shatterWord(word, w, h, Math.min(w / 1920, h / 1080)));
    }
    if (fade > 0) drawScene(list, now, fade, w, h);
  }
}

// Loudness per band, spaced so that low and high notes get equally many bars.
function readBars() {
  const top = spectrum.length * 0.62;
  return Array.from({ length: BAR_COUNT }, (_, i) => {
    const from = Math.floor(top ** (i / BAR_COUNT) + i * 0.35);
    const to = Math.max(from + 1, Math.floor(top ** ((i + 1) / BAR_COUNT) + (i + 1) * 0.35));
    return Math.max(...spectrum.subarray(from, to));
  });
}

// While someone sings, everything pulses on the words; between lines it follows the bass.
function pulseAt(now) {
  const word = words.findLast((candidate) => candidate.start <= now);
  if (!word || now > word.end + 1) return bassLevel;
  const hit = (word.big ? 1 : 0.75) * Math.exp(-(now - word.start) / 0.16);
  return Math.max(hit, bassLevel * 0.25);
}

// 1 while a chorus is sung, also across the short gaps between its lines.
function inChorus(now) {
  return words.some((word) => word.chorus && now > word.start - 0.3 && now < word.end + 2.5);
}

function frame(time) {
  const dt = Math.min(0.1, (time - lastFrame) / 1000);
  lastFrame = time;
  const w = innerWidth;
  const h = innerHeight;
  ctx.clearRect(0, 0, w, h);
  glow.clearRect(0, 0, w, h);
  auroraCanvas.style.visibility = track.active && track.playing && show.light ? 'visible' : 'hidden';
  if (track.active && track.playing) {
    const unit = Math.min(w / 1920, h / 1080);
    const now = track.position + (Date.now() - track.at) / 1000 - shift;
    const drop = updateLevel(dt);
    level = pulseAt(now);
    if (analyser && time - barsSentAt > BARS_INTERVAL) {
      barsSentAt = time;
      setup.bars(readBars());
    }
    hype += (inChorus(now) - hype) * clamp(dt * 2.5);
    if (show.light) {
      if (drop) startBlast(w, h, unit);
      drawAurora(dt, time / 1000);
      drawBlast(w, h, dt, unit);
      drawLight(w, h, dt, time / 1000);
      drawSnow(w, h, dt, time / 1000, unit);
    }
    const nextWord = words.find((word) => word.end > now);
    if (show.light || show.lyrics) {
      drawCard(dt, nextWord ? nextWord.start - now : Infinity, w, h, unit);
      drawSparks(dt, unit);
    } else card = null;
    if (time < noticeUntil) {
      ctx.font = '600 28px "Segoe UI", sans-serif';
      ctx.textAlign = 'center';
      ctx.fillStyle = '#fff';
      ctx.shadowColor = '#000';
      ctx.shadowBlur = 10;
      ctx.fillText(`Lyrics ${shift > 0 ? '+' : ''}${shift.toFixed(1)} s`, w / 2, h * 0.9);
      ctx.shadowBlur = 0;
    }
    if (show.lyrics) drawLyrics(now, w, h);
  }
  requestAnimationFrame(frame);
}

addEventListener('resize', resize);
resize();
setup.on('track', (value) => {
  if (value.title !== track.title) detectDrop = createDropDetector();
  track = value;
});
setup.on('art', setArt);
setup.on('words', setWords);
setup.on('shift', ({ value, announce }) => {
  shift = value;
  if (announce) noticeUntil = performance.now() + 1500;
});
setup.on('show', (value) => { show = value; });
setup.snapshot().then((s) => {
  track = s.track;
  show = s.show;
  shift = s.shift;
  setWords(s.words);
  setArt(s.art);
  requestAnimationFrame(frame);
});
