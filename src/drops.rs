//! Finds drops: a bass hit after a stretch where nothing was even a third as loud.
//! Only ratios matter, so the volume does not.
use std::collections::VecDeque;

const BIN: f32 = 0.25;
const LULL_BINS: usize = 10;
const LULL_RATIO: f32 = 0.35;
const HIT_RATIO: f32 = 0.5;
const COOLDOWN: f32 = 6.0;
const SILENCE: f32 = 0.00005;
const PEAK_DECAY: f32 = 0.015;

pub struct DropDetector {
    /// Loudest bass per quarter second, newest first. The two newest may already hold the hit itself.
    bins: VecDeque<f32>,
    bin_age: f32,
    peak: f32,
    heard_before: f32,
    average: f32,
    loudest: f32,
    since_drop: f32,
}

pub struct Heard {
    pub drop: bool,
    /// 0 to 1, relative to the loudest recent part of the song.
    pub energy: f32,
}

impl DropDetector {
    pub fn new() -> Self {
        Self {
            bins: VecDeque::from([0.0]),
            bin_age: 0.0,
            peak: 0.0,
            heard_before: 0.0,
            average: 0.0,
            loudest: 0.0,
            since_drop: COOLDOWN,
        }
    }

    /// Call once per frame with the bass amplitude.
    pub fn hear(&mut self, bass: f32, dt: f32) -> Heard {
        self.bin_age += dt;
        if self.bin_age >= BIN {
            self.bin_age = 0.0;
            self.bins.push_front(0.0);
            if self.bins.len() > LULL_BINS + 2 {
                self.heard_before = self.heard_before.max(self.bins.pop_back().unwrap_or(0.0));
            }
        }
        self.bins[0] = self.bins[0].max(bass);
        self.since_drop += dt;

        let lull = if self.bins.len() == LULL_BINS + 2 {
            self.bins.iter().skip(2).copied().fold(0.0, f32::max)
        } else {
            f32::INFINITY
        };
        // Sound from before the lull tells a drop from the start of a song.
        let drop = self.heard_before > SILENCE
            && lull < bass * LULL_RATIO
            && bass > self.peak * HIT_RATIO
            && self.since_drop >= COOLDOWN;
        if drop {
            self.since_drop = 0.0;
        }

        self.peak = bass.max(self.peak * (1.0 - PEAK_DECAY * dt));
        self.average += (bass - self.average) * (dt / 0.8).min(1.0);
        self.loudest = self.average.max(self.loudest * (1.0 - PEAK_DECAY * dt));
        let energy = if self.loudest > SILENCE { self.average / self.loudest } else { 0.0 };
        Heard { drop, energy }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f32 = 1.0 / 60.0;
    type Bass = fn(f32) -> f32;

    fn run(sections: &[(f32, Bass)], volume: f32) -> Vec<f32> {
        let mut detector = DropDetector::new();
        let mut drops = vec![];
        let mut time = 0.0;
        for (seconds, bass_at) in sections {
            for i in 0..(seconds / FRAME) as usize {
                if detector.hear(bass_at(i as f32 * FRAME) * volume, FRAME).drop {
                    drops.push(time);
                }
                time += FRAME;
            }
        }
        drops
    }

    const LOUD: Bass = |t| if t % 0.5 < 0.2 { 0.9 } else { 0.5 };
    const QUIET: Bass = |_| 0.12;
    const SILENT: Bass = |_| 0.0;

    #[test]
    fn a_drop_is_loud_bass_returning_after_a_quiet_stretch() {
        let drops = run(&[(10.0, LOUD), (5.0, QUIET), (8.0, LOUD)], 1.0);
        assert_eq!(drops.len(), 1);
        assert!((14.9..15.3).contains(&drops[0]), "at {}", drops[0]);
    }

    #[test]
    fn steady_beats_silence_and_short_breaks_are_not_drops() {
        assert!(run(&[(30.0, LOUD)], 1.0).is_empty());
        assert!(run(&[(20.0, SILENT)], 1.0).is_empty());
        assert!(run(&[(10.0, LOUD), (0.6, QUIET), (10.0, LOUD)], 1.0).is_empty());
    }

    #[test]
    fn energy_is_low_in_the_quiet_part_and_high_in_the_loud_part() {
        let mut detector = DropDetector::new();
        let mut energy = 0.0;
        for i in 0..600 {
            energy = detector.hear(LOUD(i as f32 * FRAME), FRAME).energy;
        }
        assert!(energy > 0.7);
        for _ in 0..300 {
            energy = detector.hear(0.12, FRAME).energy;
        }
        assert!(energy < 0.35);
    }

    #[test]
    fn low_volume_does_not_hide_a_drop() {
        assert_eq!(run(&[(10.0, LOUD), (5.0, QUIET), (8.0, LOUD)], 0.002).len(), 1);
    }

    #[test]
    fn the_beat_after_a_soft_intro_is_a_drop_but_the_first_sound_is_not() {
        assert_eq!(run(&[(8.0, QUIET), (8.0, LOUD)], 1.0).len(), 1);
        assert!(run(&[(5.0, SILENT), (8.0, LOUD)], 1.0).is_empty());
    }

    #[test]
    fn a_slow_song_with_a_kick_every_two_seconds_has_no_drops() {
        assert!(run(&[(40.0, |t| if t % 2.0 < 0.15 { 0.9 } else { 0.05 })], 1.0).is_empty());
    }
}
