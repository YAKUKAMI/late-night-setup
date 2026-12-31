// Finds drops: a bass hit after a stretch where nothing was even a third as loud.
// Call it once per frame with the bass amplitude; only ratios matter, so the volume does not.
// Energy runs from 0 to 1 relative to the loudest recent part of the song.
function createDropDetector() {
  const BIN = 0.25;
  const LULL_BINS = 10;
  const LULL_RATIO = 0.35;
  const HIT_RATIO = 0.5;
  const COOLDOWN = 6;
  const SILENCE = 0.00005;
  const PEAK_DECAY = 0.015;
  // Loudest bass per quarter second, newest first. The two newest bins may already hold the hit itself.
  const bins = [0];
  let binAge = 0;
  let peak = 0;
  let heardBefore = 0;
  let average = 0;
  let loudest = 0;
  let sinceDrop = COOLDOWN;

  return (bass, dt) => {
    binAge += dt;
    if (binAge >= BIN) {
      binAge = 0;
      bins.unshift(0);
      if (bins.length > LULL_BINS + 2) heardBefore = Math.max(heardBefore, bins.pop());
    }
    bins[0] = Math.max(bins[0], bass);
    sinceDrop += dt;

    const lull = bins.length === LULL_BINS + 2 ? Math.max(...bins.slice(2)) : Infinity;
    // Sound from before the lull tells a drop from the start of a song.
    const drop = heardBefore > SILENCE && lull < bass * LULL_RATIO && bass > peak * HIT_RATIO && sinceDrop >= COOLDOWN;
    if (drop) sinceDrop = 0;

    peak = Math.max(bass, peak * (1 - PEAK_DECAY * dt));
    average += (bass - average) * Math.min(1, dt / 0.8);
    loudest = Math.max(average, loudest * (1 - PEAK_DECAY * dt));
    return { drop, energy: loudest > SILENCE ? average / loudest : 0 };
  };
}

if (typeof module !== 'undefined') module.exports = { createDropDetector };
