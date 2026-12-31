const test = require('node:test');
const assert = require('node:assert/strict');
const { parseLrc, parseWordSync, splitWords, toWords, pickLyrics, cleanTitle, sameSong, fetchWords } = require('../src/lyrics');

test('parseLrc sorts lines, expands repeated stamps and skips metadata', () => {
  const lines = parseLrc('[ar:Someone]\n[00:10.50] second\n[00:01.00][01:02.25] hook\nno stamp');
  assert.deepEqual(lines, [
    { start: 1, text: 'hook' },
    { start: 10.5, text: 'second' },
    { start: 62.25, text: 'hook' },
  ]);
});

test('words stay in order and inside their own line', () => {
  const words = toWords([{ start: 10, text: 'one two three' }, { start: 11, text: 'next' }], 60);
  assert.deepEqual(words.map((w) => w.text), ['one', 'two', 'three', 'next']);
  assert.equal(words[0].start, 10);
  for (let i = 1; i < words.length; i++) assert.ok(words[i].start >= words[i - 1].end - 1e-9);
  assert.ok(words[2].end <= 11 + 1e-9);
});

test('a line before a long gap is not stretched over the gap', () => {
  const lines = [0, 2, 4, 6, 36, 38].map((start) => ({ start, text: 'short line' }));
  const beforeGap = toWords(lines, 40)[7];
  assert.ok(beforeGap.start < 8 && beforeGap.end < 9);
});

test('an empty line ends the line before it', () => {
  const words = toWords([{ start: 0, text: 'a b c d' }, { start: 1, text: '' }, { start: 9, text: 'x' }], 20);
  assert.ok(words[3].end <= 1 + 1e-9);
});

test('Thai text is split into words without losing characters', () => {
  const words = toWords([{ start: 0, text: 'ฉันรักเธอ มากมาย' }], 20);
  assert.ok(words.length >= 4);
  assert.equal(words.map((w) => w.text).join(''), 'ฉันรักเธอมากมาย');
});

test('scenes hold at most ten words and never go backwards', () => {
  const lines = [0, 5, 10, 15].map((start) => ({ start, text: 'a b c d e f' }));
  lines.push({ start: 20, text: 'w '.repeat(23) });
  const words = toWords(lines, 40);
  const counts = {};
  words.forEach((w, i) => {
    counts[w.scene] = (counts[w.scene] || 0) + 1;
    if (i) assert.ok(w.scene >= words[i - 1].scene);
  });
  assert.ok(Math.max(...Object.values(counts)) <= 10);
});

test('pickLyrics takes the synced result nearest in length, or nothing', () => {
  const results = [
    { duration: 200, syncedLyrics: null },
    { duration: 212, syncedLyrics: '[00:01.00] far' },
    { duration: 201, syncedLyrics: '[00:01.00] near' },
  ];
  assert.equal(pickLyrics(results, 200.4)[0].text, 'near');
  assert.deepEqual(pickLyrics(results, 150), []);
  assert.deepEqual(pickLyrics([], 200), []);
});

test('cleanTitle drops release suffixes but keeps real titles', () => {
  assert.equal(cleanTitle('Sunflower - Spider-Man: Into the Spider-Verse'), 'Sunflower');
  assert.equal(cleanTitle('Song (feat. Someone)'), 'Song');
  assert.equal(cleanTitle('(I Can’t Get No) Satisfaction'), '(I Can’t Get No) Satisfaction');
});

test('the last word of a line is big and held, without passing the next line', () => {
  const roomy = toWords([{ start: 0, text: 'take a cruise' }, { start: 10, text: 'x' }], 20);
  assert.deepEqual(roomy.slice(0, 3).map((w) => w.big), [false, false, true]);
  assert.ok(roomy[2].end - roomy[2].start > 1);
  const tight = toWords([{ start: 0, text: 'take a cruise' }, { start: 1, text: 'x' }], 20);
  assert.ok(tight[2].end <= 1 + 1e-9);
});

test('pickLyrics avoids lyrics bunched at the end of the song, unless there is nothing else', () => {
  const bunched = { duration: 198, syncedLyrics: '[02:18.59] first\n[03:16.46] last' };
  const good = { duration: 197, syncedLyrics: '[00:09.51] first\n[02:47.05] last' };
  assert.equal(pickLyrics([bunched, good], 198.082)[0].start, 9.51);
  assert.equal(pickLyrics([bunched], 198.082)[0].start, 138.59);
});

const WORD_SYNC = `version: '1.0'
metadata:
  title: Song
lines:
- text: Why don't you
  start_ms: 7300
  end_ms: 10783
  words:
  - text: 'Why '
    start_ms: 7300
  - text: 'don''t '
    start_ms: 8043
  - text: "yo"
    start_ms: 9737
  - text: u
    start_ms: 10000
- text: next
  start_ms: 12000
  end_ms: 12500
plain: |-
  Why don't you
`;

test('real word times are used as given, and split words are joined', () => {
  const words = toWords(parseWordSync(WORD_SYNC), 30);
  assert.deepEqual(words.map((w) => [w.text, w.start]), [['Why', 7.3], ["don't", 8.043], ['you', 9.737], ['next', 12]]);
  assert.equal(words[0].end, 8.043);
  assert.ok(words[2].end > 10.783 && words[2].end <= 12);
});

test('a word that also has an end time keeps its start time', () => {
  const file = WORD_SYNC.replace(/^( {4}start_ms: )(\d+)$/gm, (row, _name, ms) => `${row}\n    end_ms: ${Number(ms) + 200}`);
  assert.deepEqual(parseWordSync(file), parseWordSync(WORD_SYNC));
});

test('a line whose timed pieces are blank still shows its words', () => {
  const words = toWords([{ text: 'รัก', start: 10, words: [{ text: ' ', start: 10 }] }], 20);
  assert.deepEqual(words.map((w) => w.text), ['รัก']);
});

test('pickLyrics prefers real word times over a closer length', () => {
  const plain = { duration: 200, syncedLyrics: '[00:07.30] plain' };
  const synced = { duration: 201, syncedLyrics: '[00:07.30] x', hasWordSync: true, lyricsfile: WORD_SYNC };
  assert.equal(pickLyrics([plain, synced], 200)[0].text, "Why don't you");
});

test('estimated words follow the pace of a slow song', () => {
  const slow = [0, 8, 16, 24].map((start) => ({ start, text: 'one two three four' }));
  const words = toWords(slow, 32);
  assert.ok(words[3].start > 3.5, `last word starts at ${words[3].start}`);
});

test('among timings that disagree, the one most uploads share wins', () => {
  const at = (time, duration) => ({ duration, syncedLyrics: `[${time}] words here` });
  const results = [at('00:09.10', 198), at('00:09.78', 199), at('00:09.80', 199), at('00:09.75', 197)];
  assert.ok(Math.abs(pickLyrics(results, 198)[0].start - 9.78) < 0.05);
});

test('the chorus is the group of lines that comes back', () => {
  const song = ['verse one', 'more verse', 'sing it loud', 'sing it proud', 'verse two', 'other words', 'sing it loud', 'sing it proud', 'the end'];
  const words = toWords(song.map((text, i) => ({ start: i * 3, text })), 30);
  const chorusLines = new Set(words.filter((w) => w.chorus).map((w) => Math.floor(w.start / 3)));
  assert.deepEqual([...chorusLines], [2, 3, 6, 7]);
});

test('a song that repeats itself throughout has no chorus', () => {
  const words = toWords(Array.from({ length: 12 }, (_, i) => ({ start: i * 3, text: i % 2 ? 'b b' : 'a a' })), 40);
  assert.ok(words.every((w) => !w.chorus));
});

const phrase = (text) => ({ text, start: 10, end: 14, words: [{ text, start: 10 }] });
const near = (actual, expected) => assert.ok(Math.abs(actual - expected) < 1e-9, `${actual} is not ${expected}`);

test('Thai phrases with one time are shown word by word', () => {
  const line = {
    text: 'คืนนี้คงหนาว กว่าคืนไหน',
    start: 10,
    end: 16,
    words: [{ text: 'คืนนี้คงหนาว ', start: 10 }, { text: 'กว่าคืนไหน', start: 13 }],
  };
  const words = toWords([line], 20);
  assert.deepEqual(words.map((w) => w.text), splitWords(line.text));
  // Such uploads run ahead of the singing.
  near(words[0].start, 10.4);
  const second = splitWords('คืนนี้คงหนาว').length;
  near(words[second].start, 13.4);
  // The last word of a phrase comes near its end, not after three quarters of it.
  assert.ok(words[second - 1].start >= 12.4 && words[second - 1].start < 13.4, `${words[second - 1].start}`);
  for (let i = 1; i < words.length; i++) assert.ok(words[i].start > words[i - 1].start);
  assert.ok(words.at(-1).start < 16);
});

test('an opening bracket stays with the Thai word after it', () => {
  assert.deepEqual(splitWords('(ในคืน)'), ['(ใน', 'คืน)']);
  assert.deepEqual(splitWords('มา(ในคืน)'), ['มา', '(ใน', 'คืน)']);
});

test('only Thai phrases are delayed', () => {
  for (const text of ['古びた思い出の', '月亮代表我的心']) {
    const words = toWords([phrase(text)], 20);
    assert.ok(words.length > 1);
    assert.equal(words[0].start, 10);
  }
  near(toWords([phrase('คืนนี้คงหนาว')], 20)[0].start, 10.4);
});

test('the Thai repeat mark becomes the word sung again', () => {
  assert.deepEqual(splitWords('ไหน ๆ'), ['ไหน', 'ไหน']);
  assert.deepEqual(splitWords('จริงๆ นะ'), ['จริง', 'จริง', 'นะ']);
  assert.deepEqual(splitWords('มาก)ๆๆ'), ['มาก)', 'มาก', 'มาก']);
  assert.deepEqual(splitWords('ๆ'), ['ๆ']);
  assert.deepEqual(splitWords('(มาก ๆ)'), ['(มาก', 'มาก)']);
  const across = { text: 'มาก) ๆ', start: 1, end: 3, words: [{ text: 'มาก) ', start: 1 }, { text: 'ๆ', start: 2 }] };
  assert.deepEqual(toWords([across], 9).map((w) => w.text), ['มาก)', 'มาก']);
  const words = toWords([{
    text: 'แค่ผ่าน ๆ ไป',
    start: 25,
    end: 29,
    words: [{ text: 'แค่ผ่าน ', start: 25 }, { text: 'ๆ ', start: 27 }, { text: 'ไป', start: 28 }],
  }], 40);
  assert.deepEqual(words.map((w) => w.text), ['แค่', 'ผ่าน', 'ผ่าน', 'ไป']);
  assert.deepEqual([words[2].start, words[3].start], [27, 28]); // One phrase in three: not a phrase upload.
});

test('a search without the artist keeps only the same title and length', () => {
  const song = (trackName, duration) => ({ trackName, duration });
  const results = [song('ฝนตกไหม', 261), song('ฝนตกไหม', 236), song('ฝนตกไหม นะ', 261), song('ฝนตกไหม (feat. A)', 260)];
  assert.deepEqual(sameSong(results, 'ฝนตกไหม', 260.6).map((r) => r.duration), [261, 260]);
});

test('an artist name Spotify translated is left out of a second search', async (t) => {
  const song = { trackName: 'ฝนตกไหม', duration: 261, syncedLyrics: '[00:01.00] x' };
  const asked = [];
  t.mock.method(globalThis, 'fetch', async (url) => {
    const artist = new URL(url).searchParams.get('artist_name');
    asked.push(artist);
    return { ok: true, json: async () => (artist ? [] : [song]) };
  });
  assert.equal((await fetchWords({ title: 'ฝนตกไหม', artist: 'ทรีแมนดาวน์', duration: 261 }))[0].text, 'x');
  assert.deepEqual(asked, ['ทรีแมนดาวน์', null]);
  assert.deepEqual(await fetchWords({ title: 'ฝนตกไหม', artist: 'Three Man Down', duration: 261 }), []);
  assert.equal(asked.length, 3);
});
