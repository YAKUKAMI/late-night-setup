const test = require('node:test');
const assert = require('node:assert/strict');
const { createDropDetector } = require('../src/drops');

const FRAME = 1 / 60;
function run(sections, volume = 1) {
  const detect = createDropDetector();
  const drops = [];
  let time = 0;
  for (const [seconds, bassAt] of sections) {
    for (let t = 0; t < seconds; t += FRAME, time += FRAME) {
      if (detect(bassAt(t) * volume, FRAME).drop) drops.push(time);
    }
  }
  return drops;
}
const loud = (t) => (t % 0.5 < 0.2 ? 0.9 : 0.5);
const quiet = () => 0.12;

test('a drop is loud bass returning after a quiet stretch', () => {
  const drops = run([[10, loud], [5, quiet], [8, loud]]);
  assert.equal(drops.length, 1);
  assert.ok(drops[0] >= 15 && drops[0] < 15.3, `at ${drops[0]}`);
});

test('steady beats, silence and short breaks are not drops', () => {
  assert.deepEqual(run([[30, loud]]), []);
  assert.deepEqual(run([[20, () => 0]]), []);
  assert.deepEqual(run([[10, loud], [0.6, quiet], [10, loud]]), []);
});

test('energy is low in the quiet part and high in the loud part', () => {
  const detect = createDropDetector();
  let energy;
  for (let t = 0; t < 10; t += FRAME) ({ energy } = detect(loud(t), FRAME));
  assert.ok(energy > 0.7);
  for (let t = 0; t < 5; t += FRAME) ({ energy } = detect(quiet(), FRAME));
  assert.ok(energy < 0.35);
});

test('low volume does not hide a drop', () => {
  assert.equal(run([[10, loud], [5, quiet], [8, loud]], 0.002).length, 1);
});

test('the beat entering after a soft intro is a drop, the first sound of a song is not', () => {
  assert.equal(run([[8, quiet], [8, loud]]).length, 1);
  assert.deepEqual(run([[5, () => 0], [8, loud]]), []);
});

test('a slow song with a kick every two seconds has no drops', () => {
  assert.deepEqual(run([[40, (t) => (t % 2 < 0.15 ? 0.9 : 0.05)]]), []);
});
