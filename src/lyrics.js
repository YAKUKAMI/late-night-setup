const WORDS_PER_SCENE = 10;
// Fitted against songs with real word times: singers fill about three quarters of a line's slot.
const PACE_PERCENTILE = 0.6;
const LINE_FILL = 0.75;
// Measured on two Thai songs: phrase times come about 0.4 s before the voice, and the words fill the whole phrase.
const PHRASE_DELAY = 0.4;
const PHRASE_FILL = 0.95;
const LAST_WORD_HOLD = 0.8;
const MAX_CHORUS_SHARE = 0.75;
const MAX_LENGTH_MISMATCH = 4;
const UNSPACED_SCRIPT = /[\u0E00-\u0EFF\u1000-\u109F\u1780-\u17FF\u3040-\u30FF\u3400-\u9FFF]/;
const LETTER = /[\p{L}\p{M}\p{N}]/u;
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

// The Thai mark ๆ means "sing the word before it again", so that word takes its place.
function repeatMarked(parts, before = '') {
  const bare = (word) => word.replace(/^[^\p{L}\p{M}\p{N}]+|[^\p{L}\p{M}\p{N}]+$/gu, '');
  let last = bare(before);
  return parts.flatMap((part) => {
    const word = part.replaceAll('ๆ', '');
    const marks = part.length - word.length;
    if (LETTER.test(word)) {
      last = bare(word);
      return [word, ...Array(marks).fill(last)];
    }
    if (!marks || !last) return [part];
    return [...Array(marks - 1).fill(last), last + word];
  });
}

// Punctuation stays with the word before it, an opening bracket with the one after.
function splitWords(text) {
  return repeatMarked(text.split(/\s+/).filter(Boolean).flatMap((token) => {
    if (!UNSPACED_SCRIPT.test(token)) return [token];
    const parts = [];
    for (const { segment, isWordLike } of segmenter.segment(token)) {
      if (!parts.length || ((isWordLike || /^[([（「]/.test(segment)) && LETTER.test(parts.at(-1)))) parts.push(segment);
      else parts[parts.length - 1] += segment;
    }
    return parts;
  }));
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
    else if (field[1].length === 4) {
      if (field[3] === 'start_ms') line.words.at(-1).start = field[4] / 1000;
    }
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

function estimateWords(texts, start, slot, pace, fill) {
  const scale = Math.min(pace, slot / totalLength(texts)) * fill;
  let at = start;
  return texts.map((text) => {
    const word = { text, start: at };
    at += spokenLength(text) * scale;
    return word;
  });
}

// Uploads often have one time for a whole phrase. Its first word keeps that time, the others are estimated.
function splitPhrases(timed, lineEnd, pace) {
  const words = [];
  for (const [i, { text, start }] of timed.entries()) {
    const next = timed[i + 1]?.start ?? lineEnd;
    const texts = repeatMarked(splitWords(text), words.at(-1)?.text);
    words.push(...estimateWords(texts, start, Math.max(0, next - start), pace, PHRASE_FILL));
  }
  return words;
}

// Whether the pieces with a time are mostly Thai phrases of several words. Other languages were not measured.
function hasThaiPhrases(lines) {
  const pieces = lines.flatMap((line) => joinSplitWords(line.words ?? []));
  return pieces.filter(({ text }) => /[\u0E00-\u0E7F]/.test(text) && splitWords(text).length > 1).length * 2 > pieces.length;
}

function delay(lines, by) {
  return lines.map((line) => ({
    ...line,
    start: line.start + by,
    end: line.end === undefined ? undefined : line.end + by,
    words: line.words?.map((word) => ({ ...word, start: word.start + by })),
  }));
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

function toWords(given, duration) {
  const lines = hasThaiPhrases(given) ? delay(given, PHRASE_DELAY) : given;
  const rows = lines.map((line, i) => ({
    start: line.start,
    end: line.end,
    next: lines[i + 1]?.start ?? Math.max(duration, line.start + 5),
    timed: joinSplitWords(line.words ?? []),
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
    const timed = row.timed.length
      ? splitPhrases(row.timed, Math.min(row.end ?? row.next, row.next), pace)
      : estimateWords(row.texts, row.start, row.next - row.start, pace, LINE_FILL);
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

// Without the artist only the title and the length tell songs apart, so both must match closely.
function sameSong(results, title, duration) {
  const key = (name) => cleanTitle(name).toLowerCase();
  return results.filter((r) => r.trackName && key(r.trackName) === key(title) && Math.abs(r.duration - duration) <= 2);
}

async function search(query) {
  const response = await fetch(`https://lrclib.net/api/search?${new URLSearchParams(query)}`, { signal: AbortSignal.timeout(15000) });
  if (!response.ok) throw new Error(`lrclib answered ${response.status}`);
  return response.json();
}

async function fetchWords({ title, artist, duration }) {
  const byTitle = { track_name: cleanTitle(title) };
  const name = artist.split(/[,;]/)[0].trim();
  let lines = pickLyrics(await search({ ...byTitle, artist_name: name }), duration);
  // Spotify translates artist names (โบกี้ไลอ้อน), but lrclib mostly has the original (BOWKYLION).
  if (!lines.length && UNSPACED_SCRIPT.test(name)) {
    lines = pickLyrics(sameSong(await search(byTitle), title, duration), duration);
  }
  return toWords(lines, duration);
}

module.exports = { parseLrc, parseWordSync, splitWords, toWords, pickLyrics, cleanTitle, sameSong, fetchWords };
