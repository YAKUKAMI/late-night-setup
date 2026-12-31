// Sparks, snow, drop blasts, aurora and the new-song card. Shares the helpers and colours of overlay.js.
const MAX_SPARKS = 900;
const FLAKE_COUNT = 90;
const FLAKE_SHAPES = 10;
const FLAKE_PIXELS = 160;
const BLAST_TIME = 1.6;
const CARD_TIME = 3.6;
const CARD_MIN_TIME = 1.2;
const CARD_DOTS = 22;

let sparks = [];
let blastAge = Infinity;
let hype = 0;
let card = null;

// Grows one ice crystal: a random arm with side branches, repeated six times.
function growFlake() {
  const flake = new OffscreenCanvas(FLAKE_PIXELS, FLAKE_PIXELS);
  const pen = flake.getContext('2d');
  const arm = FLAKE_PIXELS * 0.44;
  const count = 3 + Math.floor(Math.random() * 3);
  const branches = Array.from({ length: count }, (_, i) => ({
    at: (0.25 + (0.62 * i) / count + Math.random() * 0.08) * arm,
    length: (0.14 + 0.24 * Math.random()) * arm * (1.1 - (0.5 * i) / count),
  }));
  const plate = Math.random() < 0.5 ? (0.12 + 0.14 * Math.random()) * arm : 0;
  pen.translate(FLAKE_PIXELS / 2, FLAKE_PIXELS / 2);
  pen.strokeStyle = '#fff';
  pen.lineCap = 'round';
  // A faint dark rim keeps the crystal visible on a light wallpaper.
  pen.shadowColor = 'rgba(20,40,80,0.55)';
  pen.shadowBlur = 5;
  for (let side = 0; side < 6; side++) {
    pen.lineWidth = 4.5;
    pen.beginPath();
    pen.moveTo(0, 0);
    pen.lineTo(0, -arm);
    pen.stroke();
    pen.lineWidth = 3;
    for (const { at, length } of branches) {
      for (const lean of [-1, 1]) {
        pen.beginPath();
        pen.moveTo(0, -at);
        pen.lineTo(lean * length * Math.sin(Math.PI / 3), -at - length * Math.cos(Math.PI / 3));
        pen.stroke();
      }
    }
    if (plate) {
      pen.beginPath();
      pen.moveTo(0, -plate);
      pen.lineTo(plate * Math.sin(Math.PI / 3), -plate * Math.cos(Math.PI / 3));
      pen.stroke();
    }
    pen.rotate(Math.PI / 3);
  }
  return flake;
}

const flakeShapes = Array.from({ length: FLAKE_SHAPES }, growFlake);
// Sorted by depth, so near flakes are drawn over far ones.
const flakes = Array.from({ length: FLAKE_COUNT }, () => ({
  x: Math.random(), y: Math.random(), depth: Math.random() ** 2.2, seed: Math.random() * 100,
  shape: flakeShapes[Math.floor(Math.random() * FLAKE_SHAPES)], turn: (Math.random() - 0.5) * 0.9, tumble: 0.4 + Math.random(),
})).sort((a, b) => a.depth - b.depth);

function drawSnow(w, h, dt, time, unit) {
  const blast = blastPower();
  const wind = 0.012 * Math.sin(time * 0.17) + 0.008 * Math.sin(time * 0.43);
  const tint = lightColors().body;
  ctx.save();
  ctx.shadowColor = rgba(tint, 1);
  for (const flake of flakes) {
    const near = 0.35 + flake.depth;
    // A drop throws the snow outwards from the centre before it settles again.
    flake.x += ((wind + 0.01 * Math.sin(time * 0.9 + flake.seed)) * near + (flake.x - 0.5) * blast * 0.9) * dt;
    flake.y += ((0.028 + 0.012 * hype) * near + (flake.y - 0.5) * blast * 0.9) * dt;
    if (flake.y > 1.05 || flake.y < -0.08) { flake.y = -0.05; flake.x = Math.random(); }
    if (flake.x > 1.05) flake.x = -0.04;
    else if (flake.x < -0.05) flake.x = 1.04;

    const size = (13 + 52 * flake.depth) * unit * (1 + 0.12 * level);
    const face = Math.cos(time * flake.tumble * 0.7 + flake.seed);
    // Flat crystals glint when they turn towards the viewer.
    const glint = Math.abs(face) ** 6;
    ctx.save();
    ctx.translate(flake.x * w, flake.y * h);
    ctx.rotate(time * flake.turn + flake.seed);
    ctx.scale(0.25 + 0.75 * Math.abs(face), 1);
    ctx.globalAlpha = clamp((0.35 + 0.25 * flake.depth) + 0.25 * glint + 0.25 * level);
    ctx.shadowBlur = (4 + 14 * level + 8 * glint) * unit;
    ctx.drawImage(flake.shape, -size / 2, -size / 2, size, size);
    ctx.restore();
  }
  ctx.restore();
}

function addSpark(x, y, vx, vy, size, life, color) {
  if (sparks.length < MAX_SPARKS) sparks.push({ x, y, vx, vy, size, life, age: 0, color });
}

function drawSparks(dt, unit) {
  sparks = sparks.filter((spark) => (spark.age += dt) < spark.life);
  for (const spark of sparks) {
    const drag = Math.exp(-1.6 * dt);
    spark.vx *= drag;
    spark.vy = spark.vy * drag - 14 * dt * unit;
    spark.x += spark.vx * dt;
    spark.y += spark.vy * dt;
    const left = 1 - spark.age / spark.life;
    const trail = 0.045;
    ctx.strokeStyle = rgba(spark.color, left);
    ctx.lineWidth = spark.size * (0.4 + 0.6 * left);
    ctx.beginPath();
    ctx.moveTo(spark.x, spark.y);
    ctx.lineTo(spark.x - spark.vx * trail - 0.5, spark.y - spark.vy * trail - 0.5);
    ctx.stroke();
  }
}

function startBlast(w, h, unit) {
  blastAge = 0;
  const { body, tip } = lightColors();
  const point = edgePath(w, h);
  for (let i = 0; i < 260; i++) {
    const [x, y] = point(Math.random());
    const angle = Math.atan2(h / 2 - y, w / 2 - x) + (Math.random() - 0.5) * 1.3;
    const speed = (250 + 1100 * Math.random() ** 2) * unit;
    const color = mix(Math.random() < 0.7 ? body : tip, [255, 255, 255], Math.random() * 0.6);
    addSpark(x, y, Math.cos(angle) * speed, Math.sin(angle) * speed, (1.5 + 3.5 * Math.random()) * unit, 0.8 + 1.4 * Math.random(), color);
  }
}

// Strength of the current blast, for effects that surge along with it.
const blastPower = () => clamp(1 - blastAge / BLAST_TIME) ** 2;

function drawBlast(w, h, dt, unit) {
  blastAge += dt;
  if (blastAge >= BLAST_TIME) return;
  const { body } = lightColors();
  const t = blastAge / BLAST_TIME;
  const reach = Math.hypot(w, h) / 2;
  const radius = Math.max(1, reach * 1.25 * (1 - (1 - t) ** 3));
  const band = 260 * unit;
  const inner = Math.max(0, radius - band);
  const wave = ctx.createRadialGradient(w / 2, h / 2, inner, w / 2, h / 2, radius);
  wave.addColorStop(0, rgba(body, 0));
  wave.addColorStop(0.8, rgba(body, 0.45 * (1 - t)));
  wave.addColorStop(0.97, rgba(mix(body, [255, 255, 255], 0.7), 0.8 * (1 - t)));
  wave.addColorStop(1, rgba(body, 0));
  ctx.fillStyle = wave;
  ctx.fillRect(0, 0, w, h);
}

// Curtains of light. The canvas is tiny and blurred by CSS, so this stays cheap.
function drawAurora(dt, time) {
  const { width: w, height: h } = auroraCanvas;
  aurora.clearRect(0, 0, w, h);
  aurora.globalCompositeOperation = 'lighter';
  const { body, tip } = lightColors();
  const strength = 0.2 + 0.16 * swell + 0.3 * hype + 0.35 * blastPower();
  for (let layer = 0; layer < 3; layer++) {
    const color = mix(body, tip, layer / 2);
    for (let x = 0; x < w; x += 2) {
      const u = x / w;
      const sway = Math.sin(u * 5 + time * 0.22 + layer * 2.1) + 0.6 * Math.sin(u * 11 - time * 0.31 + layer);
      const top = h * (0.1 + 0.09 * layer + 0.08 * sway);
      const tall = h * (0.38 + 0.12 * Math.sin(u * 7 + time * 0.4 + layer * 3) + 0.12 * level);
      const folds = 0.55 + 0.45 * Math.sin(u * 38 + time * 0.9 + 3 * Math.sin(u * 6 + time * 0.2) + layer);
      const curtain = aurora.createLinearGradient(0, top, 0, top + tall);
      curtain.addColorStop(0, rgba(color, 0));
      curtain.addColorStop(0.25, rgba(color, strength * folds));
      curtain.addColorStop(1, rgba(color, 0));
      aurora.fillStyle = curtain;
      aurora.fillRect(x, top, 2, tall);
    }
  }
  aurora.globalCompositeOperation = 'source-over';
}

// The card leaves early when singing starts, so it never covers the words.
function showCard(image, title, artist) {
  card = { image, title, artist, age: 0 };
}

function drawCard(dt, untilWords, w, h, unit) {
  if (!card) return;
  card.age += dt;
  const size = 340 * unit;
  const x = w / 2 - size / 2;
  const y = h * 0.42 - size / 2;
  if (card.age > CARD_TIME || (card.age > CARD_MIN_TIME && untilWords < 0.5)) {
    scatterCard(card.image, x, y, size, unit);
    card = null;
    return;
  }
  const enter = clamp(card.age / 0.6);
  const zoom = 0.7 + 0.3 * pop(enter);
  ctx.save();
  ctx.globalAlpha = enter;
  ctx.translate(w / 2, y + size / 2);
  ctx.scale(zoom, zoom);
  ctx.shadowColor = rgba(colors[0], 1);
  ctx.shadowBlur = (50 + 50 * level) * unit;
  ctx.fillStyle = '#000';
  ctx.beginPath();
  ctx.roundRect(-size / 2, -size / 2, size, size, 24 * unit);
  ctx.fill();
  ctx.shadowBlur = 0;
  ctx.clip();
  ctx.drawImage(card.image, -size / 2, -size / 2, size, size);
  ctx.restore();

  ctx.save();
  ctx.globalAlpha = clamp((card.age - 0.35) / 0.5);
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  ctx.shadowColor = '#000';
  ctx.shadowBlur = 16 * unit;
  ctx.fillStyle = '#fff';
  ctx.font = `700 ${54 * unit}px "Segoe UI Variable Display", "Segoe UI", "Leelawadee UI", sans-serif`;
  ctx.fillText(card.title, w / 2, y + size + 62 * unit, w * 0.8);
  ctx.font = `500 ${28 * unit}px "Segoe UI Variable Display", "Segoe UI", "Leelawadee UI", sans-serif`;
  ctx.fillText(card.artist, w / 2, y + size + 112 * unit, w * 0.8);
  ctx.restore();
}

function scatterCard(image, x, y, size, unit) {
  const small = new OffscreenCanvas(CARD_DOTS, CARD_DOTS).getContext('2d');
  small.drawImage(image, 0, 0, CARD_DOTS, CARD_DOTS);
  const { data } = small.getImageData(0, 0, CARD_DOTS, CARD_DOTS);
  for (let i = 0; i < CARD_DOTS * CARD_DOTS; i++) {
    const [column, row] = [i % CARD_DOTS, Math.floor(i / CARD_DOTS)];
    const angle = Math.atan2(row - CARD_DOTS / 2, column - CARD_DOTS / 2) + (Math.random() - 0.5);
    const speed = (80 + 480 * Math.random()) * unit;
    const color = mix([...data.slice(i * 4, i * 4 + 3)], colors[0], 0.25);
    addSpark(x + ((column + 0.5) / CARD_DOTS) * size, y + ((row + 0.5) / CARD_DOTS) * size,
      Math.cos(angle) * speed, Math.sin(angle) * speed, (3 + 5 * Math.random()) * unit, 0.7 + 1.3 * Math.random(), color);
  }
}

function shatterWord(word, w, h, unit) {
  const count = word.big ? 70 : 14;
  const wide = word.text.length * (word.big ? 26 : 14) * unit;
  const y = word.y * h + (word.y < 0.5 ? 1 : -1) * 45 * unit;
  for (let i = 0; i < count; i++) {
    const angle = Math.random() * 2 * Math.PI;
    const speed = (40 + 330 * Math.random() ** 2) * (word.big ? 1.4 : 1) * unit;
    addSpark(word.x * w + (Math.random() - 0.5) * wide, y + (Math.random() - 0.5) * 34 * unit,
      Math.cos(angle) * speed, Math.sin(angle) * speed, (1.5 + 2.5 * Math.random()) * unit, 0.5 + Math.random(), mix(colors[0], [255, 255, 255], Math.random() * 0.7));
  }
}
