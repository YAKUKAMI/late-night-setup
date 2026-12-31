const WORDS_PER_SCENE = 10;
// Fitted against songs with real word times: singers fill about three quarters of a line's slot.
const PACE_PERCENTILE = 0.6;
const LINE_FILL = 0.75;
const LAST_WORD_HOLD = 0.8;
const MAX_CHORUS_SHARE = 0.75;
const MAX_LENGTH_MISMATCH = 4;
const UNSPACED_SCRIPT = /[\u0E00-\u0EFF\u1000-\u109F\u1780-\u17FF\u3040-\u30FF\u3400-\u9FFF]/;
const segmenter = new Intl.Segmenter(undefined, { granularity: 'word' });

function parseLrc(lrc) {
  const lines = [];
  for (const row of lrc.split(/\r?\n/)) {
    const stamps = [...row.matchAll(/\[(\d+):(\d+(?:\.\d+)?)\]/g)];
    const text = row.replace(/\[[^\]]*\]/g, '').trim();
    for (const [, minutes, seconds] of stamps) lines.push({ start: minutes * 60 + Number(seconds), text });
  }
  return lines.sort((a, b) => a.start - b.start);
}

function splitWords(text) {
  return text.split(/\s+/).filter(Boolean).flatMap((token) => {
    if (!UNSPACED_SCRIPT.test(token)) return [token];
    const parts = [];
    for (const { segment, isWordLike } of segmenter.segment(token)) {
      if (isWordLike || !parts.length) parts.push(segment);
      else parts[parts.length - 1] += segment;
    }
    return parts;
  });
}

function unquote(value) {
  if (value.startsWith("'")) return value.slice(1, -1).replaceAll("''", "'");
  return value.startsWith('"') ? JSON.parse(value) : value;
}

// Reads the "lines" of lrclib's lyricsfile. Only its fixed layout is supported, not YAML in general.
function parseWordSync(file) {
  const lines = [];
  let line = null;
  for (const row of file.split(/\r?\n/)) {
    const field = row.match(/^( *)(- )?(text|start_ms|end_ms): (.*)$/);
    if (/^- text:/.test(row)) lines.push(line = { text: unquote(field[4]), words: [] });
    else if (/^\S/.test(row)) line = null;
    else if (!line || !field) continue;
    else if (field[2]) line.words.push({ text: unquote(field[4]) });
    else if (field[1].length === 4) line.words.at(-1).start = field[4] / 1000;
    else line[field[3] === 'start_ms' ? 'start' : 'end'] = field[4] / 1000;
  }
  return lines;
}

function joinSplitWords(pieces) {
  const words = [];
  let open = false;
  for (const { text, start } of pieces) {
    if (open && !UNSPACED_SCRIPT.test(text)) words.at(-1).text += text.trimEnd();
    else words.push({ text: text.trim(), start });
    open = !/\s$/.test(text);
  }
  return words.filter((word) => word.text);
}

const spokenLength = (text) => 0.22 + 0.05 * Math.min(text.length, 12);
const totalLength = (texts) => texts.reduce((sum, text) => sum + spokenLength(text), 0);

function estimateWords(texts, start, slot, pace) {
  const scale = Math.min(pace, slot / totalLength(texts)) * LINE_FILL;
  let at = start;
  return texts.map((text) => {
    const word = { text, start: at };
    at += spokenLength(text) * scale;
    return word;
  });
}

// A chorus line comes back later in the song together with a neighbouring line.
function findChorus(texts) {
  const keys = texts.map((text) => text.toLowerCase().replace(/[^\p{L}\p{M}\p{N}]+/gu, ' ').trim());
  const pairs = keys.slice(0, -1).map((key, i) => `${key}\n${keys[i + 1]}`);
  const comesBack = (pair) => pairs.indexOf(pair) !== pairs.lastIndexOf(pair);
  const chorus = keys.map((_, i) => (i > 0 && comesBack(pairs[i - 1])) || (i < pairs.length && comesBack(pairs[i])));
  const share = chorus.filter(Boolean).length / chorus.length;
  return share > MAX_CHORUS_SHARE ? chorus.fill(false) : chorus;
}

function toWords(lines, duration) {
  const rows = lines.map((line, i) => ({
    start: line.start,
    end: line.end,
    next: lines[i + 1]?.start ?? Math.max(duration, line.start + 5),
    timed: line.words?.length ? joinSplitWords(line.words) : null,
    text: line.text,
    texts: splitWords(line.text),
  })).filter((row) => row.texts.length);
  const paces = rows.map((row) => (row.next - row.start) / totalLength(row.texts)).sort((a, b) => a - b);
  const pace = paces[Math.floor((paces.length - 1) * PACE_PERCENTILE)];

  const chorus = findChorus(rows.map((row) => row.text));
  const words = [];
  let scene = -1;
  let inScene = WORDS_PER_SCENE;
  for (const [i, row] of rows.entries()) {
    const timed = row.timed ?? estimateWords(row.texts, row.start, row.next - row.start, pace);
    if (inScene + timed.length > WORDS_PER_SCENE) { scene++; inScene = 0; }
    timed.forEach(({ text, start }, j) => {
      if (inScene === WORDS_PER_SCENE) { scene++; inScene = 0; }
      const big = j === timed.length - 1;
      const sungUntil = Math.max(row.end ?? 0, start + spokenLength(text));
      const end = big ? Math.max(start, Math.min(row.next, sungUntil + LAST_WORD_HOLD)) : timed[j + 1].start;
      words.push({ text, start, end, scene, big, chorus: chorus[i] });
      inScene++;
    });
  }
  return words;
}

// Compares line starts, which every kind of upload has.
function sameTiming(a, b) {
  const starts = b.map((line) => line.start);
  const close = a.filter((line) => starts.some((start) => Math.abs(start - line.start) < 0.15));
  return close.length > a.length * 0.6;
}

function pickLyrics(results, duration) {
  const usable = results
    .filter((r) => r.syncedLyrics && Math.abs(r.duration - duration) <= MAX_LENGTH_MISMATCH)
    .map((r) => {
      const lines = r.hasWordSync ? parseWordSync(r.lyricsfile) : parseLrc(r.syncedLyrics);
      const first = lines.find((line) => line.text);
      return {
        lines,
        // Some uploads have the whole song squeezed into its last part.
        late: Boolean(first && first.start > duration * 0.4),
        wordSync: Boolean(r.hasWordSync),
        gap: Math.abs(r.duration - duration),
      };
    })
    .map((candidate, _i, all) => ({ ...candidate, votes: all.filter((other) => sameTiming(candidate.lines, other.lines)).length }))
    .sort((a, b) => a.late - b.late || b.wordSync - a.wordSync || b.votes - a.votes || a.gap - b.gap);
  return usable[0]?.lines ?? [];
}

function cleanTitle(title) {
  return title.replace(/\s+-\s+.*$/, '').replace(/\s*[([](feat|ft|with)\b.*?[)\]]/i, '').trim() || title;
}

async function fetchWords({ title, artist, duration }) {
  const query = new URLSearchParams({ track_name: cleanTitle(title), artist_name: artist.split(/[,;]/)[0].trim() });
  const response = await fetch(`https://lrclib.net/api/search?${query}`, { signal: AbortSignal.timeout(15000) });
  if (!response.ok) throw new Error(`lrclib answered ${response.status}`);
  return toWords(pickLyrics(await response.json(), duration), duration);
}

module.exports = { parseLrc, parseWordSync, toWords, pickLyrics, cleanTitle, fetchWords };
