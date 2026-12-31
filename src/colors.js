// Colour helpers shared by the overlay and the backdrop.
const DEFAULT_COLORS = [[205, 85, 235], [85, 50, 255]];

function toHsl(r, g, b) {
  const max = Math.max(r, g, b), min = Math.min(r, g, b), d = max - min;
  const l = (max + min) / 510;
  if (!d) return [0, 0, l];
  const h = max === r ? ((g - b) / d + 6) % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
  return [h * 60, d / 255 / (1 - Math.abs(2 * l - 1)), l];
}

function fromHsl(h, s, l) {
  const f = (n) => {
    const k = (n + h / 30) % 12;
    return 255 * (l - s * Math.min(l, 1 - l) * Math.max(-1, Math.min(k - 3, 9 - k, 1)));
  };
  return [f(0), f(8), f(4)];
}

// Two strongest hues of the cover, brightened enough to read as light.
function readColors(image) {
  const small = new OffscreenCanvas(48, 48).getContext('2d');
  small.drawImage(image, 0, 0, 48, 48);
  const { data } = small.getImageData(0, 0, 48, 48);
  const hues = new Array(24).fill(0);
  for (let i = 0; i < data.length; i += 4) {
    const [h, s, l] = toHsl(data[i], data[i + 1], data[i + 2]);
    if (s > 0.25 && l > 0.05 && l < 0.92) hues[Math.floor(h / 15) % 24] += s * (1 - Math.abs(2 * l - 1));
  }
  const first = hues.indexOf(Math.max(...hues));
  if (hues[first] < 5) return DEFAULT_COLORS;
  const others = hues.map((v, i) => {
    const gap = Math.min(Math.abs(i - first), 24 - Math.abs(i - first));
    return gap >= 2 ? v : 0;
  });
  const strongest = Math.max(...others);
  const second = strongest > hues[first] * 0.08 ? others.indexOf(strongest) : (first + 22) % 24;
  return [fromHsl(first * 15 + 7, 0.95, 0.62), fromHsl(second * 15 + 7, 0.95, 0.56)];
}
