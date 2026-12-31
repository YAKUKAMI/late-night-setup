//! The show over the wallpaper: sung words, edge light, snow, aurora, drops and the new-song card.
use std::collections::HashMap;
use std::f32::consts::TAU;
use std::ops::Range;
use std::time::Instant;
use windows::core::Result;

use crate::audio::Heard;
use crate::colors::{self, from_hsl, mix, to_hsl, Rgb, WHITE};
use crate::drops::DropDetector;
use crate::gpu::{with_alpha, Canvas, Frame, Gpu, Kind, Quad, Texture};
use crate::lyrics::Word;
use crate::picture::{flake_sheet, Artist, Label, LabelStyle, Picture, FLAKE_ROOM, FLAKE_SHAPES, TEXT_FONT};
use crate::random::Random;
use crate::media::Track;

/// How long before a word is sung its star starts to appear, in seconds.
const LEAD: f64 = 0.1;
const WORD_FADE_IN: f32 = 0.16;
const HELD_NOTE: f64 = 0.9;
const SCENE_FADE: f64 = 0.35;
const SCENE_LINGER: f64 = 3.0;
/// Words get their picture this long before they are needed, one per frame.
const PREPARE_AHEAD: f64 = 4.0;
const MAX_SPARKS: usize = 900;
const FLAKE_COUNT: usize = 90;
const BLAST_TIME: f32 = 1.6;
const CARD_TIME: f32 = 3.6;
const CARD_MIN_TIME: f32 = 1.2;
const CARD_DOTS: usize = 22;
const NOTICE_TIME: f32 = 1.5;
/// Height of the text the labels are made at, for normal and big words.
const LABEL_SIZE: (f32, f32) = (64.0, 128.0);

struct Scene {
    words: Range<usize>,
    shattered: bool,
}

struct Flake {
    x: f32,
    y: f32,
    depth: f32,
    seed: f32,
    shape: usize,
    turn: f32,
    tumble: f32,
}

struct Spark {
    at: [f32; 2],
    speed: [f32; 2],
    size: f32,
    life: f32,
    age: f32,
    color: Rgb,
}

struct Card {
    cover: Texture,
    dots: Vec<Rgb>,
    title: Label,
    artist: Label,
    age: f32,
}

pub struct Overlay {
    pub show_light: bool,
    pub show_lyrics: bool,
    words: Vec<Word>,
    spots: Vec<[f32; 2]>,
    scenes: Vec<Scene>,
    labels: HashMap<usize, Label>,
    label_unit: f32,
    colors: [Rgb; 2],
    shift: f64,
    notice: Option<(Label, f32)>,
    random: Random,
    flakes: Vec<Flake>,
    flake_sheet: Texture,
    sparks: Vec<Spark>,
    card: Option<Card>,
    announced: Option<String>,
    detector: DropDetector,
    started: Instant,
    /// Pulse of the moment, 0 to 1.
    level: f32,
    bass: f32,
    bass_ceiling: f32,
    swell: f32,
    energy: f32,
    hype: f32,
    travel: f64,
    blast_age: f32,
}

fn clamp(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

/// Overshoots past 1 and settles, so words land with a bounce.
fn pop(t: f32) -> f32 {
    1.0 + 2.7 * (t - 1.0).powi(3) + 1.7 * (t - 1.0).powi(2)
}

fn unit_of([w, h]: [f32; 2]) -> f32 {
    (w / 1920.0).min(h / 1080.0)
}

/// The same place for the same seed, so a song looks the same each time.
fn scatter(seed: f64) -> f32 {
    let x = (seed * 127.1 + 311.7).sin() * 43758.5453;
    (x - x.floor()) as f32
}

/// Scatters the stars of one scene: far from each other, but within reach of the previous one.
fn place_words(count: usize, seed: f64) -> Vec<[f32; 2]> {
    let mut spots: Vec<[f32; 2]> = vec![];
    for i in 0..count {
        let mut best = (f32::NEG_INFINITY, [0.5, 0.5]);
        for k in 0..40 {
            let seed = seed + (i * 80 + k * 2) as f64;
            let [x, y] = [0.12 + 0.76 * scatter(seed), 0.22 + 0.42 * scatter(seed + 1.0)];
            let gap = spots.iter().map(|spot| (x - spot[0]).hypot((y - spot[1]) * 1.1)).fold(0.4, f32::min);
            let jump = spots.last().map_or(0.3, |last| (x - last[0]).hypot(y - last[1]));
            let score = gap - (jump - 0.38).max(0.0);
            if score > best.0 {
                best = (score, [x, y]);
            }
        }
        spots.push(best.1);
    }
    spots
}

impl Overlay {
    pub fn new(gpu: &Gpu, seed: u64) -> Result<Self> {
        let mut random = Random::new(seed);
        let flake_sheet = flake_sheet(gpu, &mut random)?;
        let mut flakes: Vec<Flake> = (0..FLAKE_COUNT)
            .map(|_| Flake {
                x: random.unit(),
                y: random.unit(),
                depth: random.unit().powf(2.2),
                seed: random.unit() * 100.0,
                shape: (random.unit() * FLAKE_SHAPES as f32) as usize,
                turn: random.centered() * 0.9,
                tumble: 0.4 + random.unit(),
            })
            .collect();
        // Near flakes are drawn over far ones.
        flakes.sort_by(|a, b| a.depth.total_cmp(&b.depth));
        Ok(Self {
            show_light: true,
            show_lyrics: true,
            words: vec![],
            spots: vec![],
            scenes: vec![],
            labels: HashMap::new(),
            label_unit: 0.0,
            colors: colors::DEFAULT,
            shift: 0.0,
            notice: None,
            random,
            flakes,
            flake_sheet,
            sparks: vec![],
            card: None,
            announced: None,
            detector: DropDetector::new(),
            started: Instant::now(),
            level: 0.0,
            bass: 0.0,
            bass_ceiling: 0.2,
            swell: 0.0,
            energy: 1.0,
            hype: 0.0,
            travel: 0.0,
            blast_age: f32::INFINITY,
        })
    }

    pub fn new_song(&mut self) {
        self.detector = DropDetector::new();
        self.set_words(vec![]);
    }

    pub fn set_words(&mut self, words: Vec<Word>) {
        self.labels.clear();
        self.spots.clear();
        self.scenes.clear();
        let mut from = 0;
        while from < words.len() {
            let count = words[from..].iter().take_while(|word| word.scene == words[from].scene).count();
            self.spots.extend(place_words(count, words[from].scene as f64 * 1000.0));
            self.scenes.push(Scene { words: from..from + count, shattered: false });
            from += count;
        }
        self.words = words;
    }

    /// Positive values show the words later.
    pub fn set_shift(&mut self, shift: f64) {
        self.shift = shift;
    }

    pub fn announce_shift(&mut self, gpu: &Gpu, artist: &Artist) -> Result<()> {
        let sign = if self.shift > 0.0 { "+" } else { "" };
        let label = artist.label(gpu, &format!("Lyrics {sign}{:.1} s", self.shift), TEXT_FONT, 600, 56.0, 2000.0)?;
        self.notice = Some((label, NOTICE_TIME));
        Ok(())
    }

    /// Takes the new cover's colours. A song that starts while the show is visible also gets its card.
    pub fn set_cover(&mut self, gpu: &Gpu, artist: &Artist, track: &Track, cover: &Picture, texture: &Texture, announce: bool) -> Result<()> {
        self.colors = colors::of_cover(&cover.shrink(48)).unwrap_or(colors::DEFAULT);
        let key = track.key();
        if announce && self.announced.as_ref().is_some_and(|announced| *announced != key) {
            self.card = Some(Card {
                cover: texture.clone(),
                dots: cover.shrink(CARD_DOTS),
                title: artist.label(gpu, &track.title, TEXT_FONT, 700, 72.0, 2000.0)?,
                artist: artist.label(gpu, &track.artist, TEXT_FONT, 500, 48.0, 2600.0)?,
                age: 0.0,
            });
        } else if let Some(card) = &mut self.card {
            card.cover = texture.clone();
        }
        self.announced = Some(key);
        Ok(())
    }

    /// The light's body is the hue halfway between the cover's two colours; its tips are the second one.
    fn light_colors(&self) -> (Rgb, Rgb) {
        let [h1, ..] = to_hsl(self.colors[0]);
        let [h2, ..] = to_hsl(self.colors[1]);
        let turn = (h2 - h1 + 540.0) % 360.0 - 180.0;
        // The chorus gets a wider, more saturated pair of colours.
        let hype = self.hype;
        (
            from_hsl((h1 + turn / 2.0 - 25.0 * hype + 360.0) % 360.0, 0.85 + 0.15 * hype, 0.7 - 0.06 * hype),
            from_hsl((h2 + 35.0 * hype) % 360.0, 1.0, 0.56),
        )
    }

    /// Strength of the current blast, for effects that surge along with it.
    fn blast_power(&self) -> f32 {
        clamp(1.0 - self.blast_age / BLAST_TIME).powi(2)
    }

    /// Follows the bass relative to its recent peak, so quiet and loud songs both pulse. True on a drop.
    fn listen(&mut self, heard: &Heard, now: f64, dt: f32) -> bool {
        // Loudness in decibels squeezes loud and quiet together, so drops are judged on real amplitude.
        let song = self.detector.hear(heard.amplitude, dt);
        self.energy += (song.energy.sqrt() - self.energy) * clamp(dt * 2.0);
        self.bass_ceiling = (self.bass_ceiling - dt * 0.03).max(heard.bass).max(0.2);
        let target = (heard.bass / self.bass_ceiling).powi(3);
        self.bass += (target - self.bass) * clamp(dt * if target > self.bass { 22.0 } else { 6.0 });
        self.swell += (self.bass - self.swell) * clamp(dt * 1.5);

        // While someone sings, everything pulses on the words; between lines it follows the bass.
        let sung = self.words.partition_point(|word| word.start <= now).checked_sub(1).map(|i| &self.words[i]);
        self.level = match sung.filter(|word| now <= word.end + 1.0) {
            Some(word) => {
                let hit = if word.big { 1.0 } else { 0.75 } * (-(now - word.start) as f32 / 0.16).exp();
                hit.max(self.bass * 0.25)
            }
            None => self.bass,
        };
        // The chorus also covers the short gaps between its lines.
        let chorus = self.words.iter().any(|word| word.chorus && now > word.start - 0.3 && now < word.end + 2.5);
        self.hype += (chorus as u8 as f32 - self.hype) * clamp(dt * 2.5);
        song.drop
    }

    pub fn frame(&mut self, gpu: &Gpu, artist: &Artist, track: &Track, heard: &Heard, size: [f32; 2], dt: f32) -> Result<(Canvas, Frame)> {
        if !track.playing {
            return Ok((Canvas::default(), Frame { size, ..Default::default() }));
        }
        let [w, h] = size;
        let unit = unit_of(size);
        let time = self.started.elapsed().as_secs_f32();
        let now = track.now() - self.shift;
        let drop = self.listen(heard, now, dt);
        let mut canvas = Canvas::default();

        if self.show_light {
            if drop {
                self.start_blast(size, unit);
            }
            let aurora = Quad::new(Kind::Aurora, [w / 2.0, h / 2.0], [w / 2.0, h / 2.0], WHITE, 1.0);
            canvas.add(aurora);
            self.draw_blast(&mut canvas, size, unit, dt);
            self.draw_edge_light(&mut canvas, size, unit);
            self.draw_snow(&mut canvas, size, unit, time, dt);
        }
        if self.show_light || self.show_lyrics {
            let next = self.words.iter().find(|word| word.end > now).map_or(f64::INFINITY, |word| word.start - now);
            self.draw_card(&mut canvas, size, unit, next, dt);
            self.draw_sparks(&mut canvas, unit, dt);
        } else {
            self.card = None;
        }
        if let Some((label, left)) = &mut self.notice {
            let style = LabelStyle { size: 28.0 * unit, color: WHITE, alpha: 1.0, glow: [0.0; 3], glow_strength: 0.0, halo: 1.0 };
            label.draw(&mut canvas, [w / 2.0, h * 0.9], &style);
            *left -= dt;
            if *left <= 0.0 {
                self.notice = None;
            }
        }
        if self.show_lyrics {
            self.prepare_labels(gpu, artist, now, unit)?;
            self.draw_lyrics(&mut canvas, now, size, unit);
        }
        let frame = self.settings(size, unit, time, dt);
        Ok((canvas, frame))
    }

    fn settings(&mut self, size: [f32; 2], unit: f32, time: f32, dt: f32) -> Frame {
        let blast = self.blast_power();
        self.travel += (dt * (0.1 + self.swell * 0.2 + self.hype * 0.15 + blast * 0.5)) as f64;
        let calm = clamp(0.3 + 0.7 * self.energy + blast);
        let length = (0.35 + 0.25 * calm + self.swell * 0.3 + self.hype * 0.15 + blast * 0.4).min(1.0);
        let start = self.travel - length as f64;
        let phase = |waves: f64, speed: f64| ((start * waves + time as f64 * speed) % std::f64::consts::TAU) as f32;
        let (body, tip) = self.light_colors();
        Frame {
            size,
            unit,
            corner: 26.0 * unit,
            body: with_alpha(body, 1.0),
            tip: with_alpha(tip, 1.0),
            light_start: start.rem_euclid(1.0) as f32,
            light_length: length,
            thickness: (16.0 + 24.0 * self.level + 8.0 * self.hype + 45.0 * blast) * calm * unit,
            calm,
            wave_phase: [phase(46.0, 2.4), phase(83.0, -3.7)],
            glow_size: 20.0 * unit,
            time,
            aurora_strength: if self.show_light { 0.2 + 0.16 * self.swell + 0.3 * self.hype + 0.35 * blast } else { 0.0 },
            level: self.level,
            unused: [0.0; 2],
        }
    }

    /// The light only touches the borders, so only they are drawn.
    fn draw_edge_light(&self, canvas: &mut Canvas, [w, h]: [f32; 2], unit: f32) {
        let thickest = (24.0 + 24.0 * self.level + 45.0 * self.blast_power()) * 1.48 * unit;
        let deep = (thickest * 1.5 + 90.0 * unit).min(h / 2.0);
        let strips = [
            ([0.0, 0.0], [w, deep]),
            ([0.0, h - deep], [w, deep]),
            ([0.0, deep], [deep, h - 2.0 * deep]),
            ([w - deep, deep], [deep, h - 2.0 * deep]),
        ];
        for ([x, y], [wide, tall]) in strips {
            canvas.add(Quad::new(Kind::EdgeLight, [x + wide / 2.0, y + tall / 2.0], [wide / 2.0, tall / 2.0], WHITE, 1.0));
        }
    }

    fn draw_snow(&mut self, canvas: &mut Canvas, [w, h]: [f32; 2], unit: f32, time: f32, dt: f32) {
        let blast = self.blast_power();
        let wind = 0.012 * (time * 0.17).sin() + 0.008 * (time * 0.43).sin();
        let (body, _) = self.light_colors();
        for flake in &mut self.flakes {
            let near = 0.35 + flake.depth;
            // A drop throws the snow outwards from the centre before it settles again.
            let push = blast * 0.9;
            flake.x += ((wind + 0.01 * (time * 0.9 + flake.seed).sin()) * near + (flake.x - 0.5) * push) * dt;
            flake.y += ((0.028 + 0.012 * self.hype) * near + (flake.y - 0.5) * push) * dt;
            if !(-0.08..=1.05).contains(&flake.y) {
                flake.y = -0.05;
                flake.x = self.random.unit();
            }
            if flake.x > 1.05 {
                flake.x = -0.04;
            } else if flake.x < -0.05 {
                flake.x = 1.04;
            }

            let size = (13.0 + 52.0 * flake.depth) * unit * (1.0 + 0.12 * self.level) * FLAKE_ROOM;
            let face = (time * flake.tumble * 0.7 + flake.seed).cos().abs();
            // Flat crystals glint when they turn towards the viewer.
            let glint = face.powi(6);
            let alpha = clamp(0.35 + 0.25 * flake.depth + 0.25 * glint + 0.25 * self.level);
            let half = [size / 2.0 * (0.25 + 0.75 * face), size / 2.0];
            let mut quad = Quad::new(Kind::Glyphs, [flake.x * w, flake.y * h], half, WHITE, alpha);
            let (sin, cos) = (time * flake.turn + flake.seed).sin_cos();
            quad.turn = [cos, sin];
            // A faint dark rim keeps the crystal visible on a light wallpaper.
            quad.parameter = 0.55;
            quad.extra = [flake.shape as f32 / FLAKE_SHAPES as f32, 0.0, (flake.shape + 1) as f32 / FLAKE_SHAPES as f32, 1.0];
            quad.glow = with_alpha(body, 0.4 + 1.2 * self.level + 0.8 * glint);
            canvas.add_textured(quad, &self.flake_sheet);
        }
    }

    fn add_spark(&mut self, at: [f32; 2], angle: f32, speed: f32, size: f32, life: f32, color: Rgb) {
        if self.sparks.len() < MAX_SPARKS {
            self.sparks.push(Spark { at, speed: [angle.cos() * speed, angle.sin() * speed], size, life, age: 0.0, color });
        }
    }

    fn draw_sparks(&mut self, canvas: &mut Canvas, unit: f32, dt: f32) {
        self.sparks.retain_mut(|spark| {
            spark.age += dt;
            spark.age < spark.life
        });
        let drag = (-1.6 * dt).exp();
        for spark in &mut self.sparks {
            spark.speed = [spark.speed[0] * drag, spark.speed[1] * drag - 14.0 * dt * unit];
            spark.at = [spark.at[0] + spark.speed[0] * dt, spark.at[1] + spark.speed[1] * dt];
            let left = 1.0 - spark.age / spark.life;
            let tail = [spark.at[0] - spark.speed[0] * 0.045 - 0.5, spark.at[1] - spark.speed[1] * 0.045 - 0.5];
            canvas.add(Quad::line(spark.at, tail, spark.size * (0.4 + 0.6 * left), spark.color, left));
        }
    }

    fn start_blast(&mut self, [w, h]: [f32; 2], unit: f32) {
        self.blast_age = 0.0;
        let (body, tip) = self.light_colors();
        for _ in 0..260 {
            let along = self.random.unit() * 2.0 * (w + h);
            let at = if along < w {
                [along, 0.0]
            } else if along < w + h {
                [w, along - w]
            } else if along < 2.0 * w + h {
                [along - w - h, h]
            } else {
                [0.0, along - 2.0 * w - h]
            };
            let angle = (h / 2.0 - at[1]).atan2(w / 2.0 - at[0]) + self.random.centered() * 1.3;
            let speed = (250.0 + 1100.0 * self.random.unit().powi(2)) * unit;
            let base = if self.random.unit() < 0.7 { body } else { tip };
            let color = mix(base, WHITE, self.random.unit() * 0.6);
            let (size, life) = ((1.5 + 3.5 * self.random.unit()) * unit, 0.8 + 1.4 * self.random.unit());
            self.add_spark(at, angle, speed, size, life, color);
        }
    }

    fn draw_blast(&mut self, canvas: &mut Canvas, [w, h]: [f32; 2], unit: f32, dt: f32) {
        self.blast_age += dt;
        if self.blast_age >= BLAST_TIME {
            return;
        }
        let t = self.blast_age / BLAST_TIME;
        let mut wave = Quad::new(Kind::Wave, [w / 2.0, h / 2.0], [w / 2.0, h / 2.0], self.light_colors().0, 1.0);
        wave.parameter = (w.hypot(h) / 2.0 * 1.25 * (1.0 - (1.0 - t).powi(3))).max(1.0);
        wave.extra = [260.0 * unit, 1.0 - t, 0.0, 0.0];
        canvas.add(wave);
    }

    /// The card leaves early when singing starts, so it never covers the words.
    fn draw_card(&mut self, canvas: &mut Canvas, [w, h]: [f32; 2], unit: f32, until_words: f64, dt: f32) {
        let Some(card) = &mut self.card else { return };
        card.age += dt;
        let size = 340.0 * unit;
        let center = [w / 2.0, h * 0.42];
        if card.age > CARD_TIME || (card.age > CARD_MIN_TIME && until_words < 0.5) {
            let dots = self.card.take().map_or(vec![], |card| card.dots);
            self.scatter_card(&dots, center, size, unit);
            return;
        }
        let enter = clamp(card.age / 0.6);
        let side = size * (0.7 + 0.3 * pop(enter)) / 2.0;
        let reach = (50.0 + 50.0 * self.level) * unit;
        let mut glow = Quad::new(Kind::Box, center, [side + reach; 2], [0.0; 3], enter);
        glow.parameter = 24.0 * unit;
        glow.extra = [side, side, reach, 0.0];
        glow.glow = with_alpha(self.colors[0], 0.7 * enter);
        canvas.add(glow);
        let mut cover = Quad::new(Kind::Image, center, [side; 2], WHITE, enter);
        cover.parameter = 24.0 * unit;
        canvas.add_textured(cover, &card.cover);

        let alpha = clamp((card.age - 0.35) / 0.5);
        for (label, size_, below) in [(&card.title, 54.0, 62.0), (&card.artist, 28.0, 112.0)] {
            // Long titles shrink to fit.
            let size_ = size_ * unit * (w * 0.8 / label.width_at(size_ * unit)).min(1.0);
            let style = LabelStyle { size: size_, color: WHITE, alpha, glow: [0.0; 3], glow_strength: 0.6, halo: 1.0 };
            label.draw(canvas, [center[0], center[1] + size / 2.0 + below * unit], &style);
        }
    }

    fn scatter_card(&mut self, dots: &[Rgb], center: [f32; 2], size: f32, unit: f32) {
        for (i, &dot) in dots.iter().enumerate() {
            let place = |i: usize| (i as f32 + 0.5) / CARD_DOTS as f32 - 0.5;
            let [x, y] = [place(i % CARD_DOTS), place(i / CARD_DOTS)];
            let angle = y.atan2(x) + self.random.centered();
            let speed = (80.0 + 480.0 * self.random.unit()) * unit;
            let (thick, life) = ((3.0 + 5.0 * self.random.unit()) * unit, 0.7 + 1.3 * self.random.unit());
            self.add_spark([center[0] + x * size, center[1] + y * size], angle, speed, thick, life, mix(dot, self.colors[0], 0.25));
        }
    }

    fn shatter_word(&mut self, i: usize, [w, h]: [f32; 2], unit: f32) {
        let (word, [x, y]) = (&self.words[i], self.spots[i]);
        let big = word.big;
        let wide = word.text.chars().count() as f32 * if big { 26.0 } else { 14.0 } * unit;
        let y = y * h + if y < 0.5 { 45.0 } else { -45.0 } * unit;
        for _ in 0..if big { 70 } else { 14 } {
            let angle = self.random.unit() * TAU;
            let speed = (40.0 + 330.0 * self.random.unit().powi(2)) * if big { 1.4 } else { 1.0 } * unit;
            let at = [x * w + self.random.centered() * wide, y + self.random.centered() * 34.0 * unit];
            let (size, life) = ((1.5 + 2.5 * self.random.unit()) * unit, 0.5 + self.random.unit());
            let color = mix(self.colors[0], WHITE, self.random.unit() * 0.7);
            self.add_spark(at, angle, speed, size, life, color);
        }
    }

    /// Makes at most one label per frame, except for words that are already due.
    fn prepare_labels(&mut self, gpu: &Gpu, artist: &Artist, now: f64, unit: f32) -> Result<()> {
        if self.label_unit != unit {
            self.labels.clear();
            self.label_unit = unit;
        }
        let words = &self.words;
        self.labels.retain(|&i, _| words[i].start > now - 60.0 && words[i].start < now + 60.0);
        let first = words.partition_point(|word| word.end < now - 2.0 * SCENE_LINGER);
        for (i, word) in words.iter().enumerate().skip(first).take_while(|(_, word)| word.start < now + PREPARE_AHEAD) {
            if self.labels.contains_key(&i) {
                continue;
            }
            let size = if word.big { LABEL_SIZE.1 } else { LABEL_SIZE.0 } * unit;
            self.labels.insert(i, artist.label(gpu, &word.text, TEXT_FONT, 700, size, 8000.0)?);
            if word.start - LEAD > now {
                break;
            }
        }
        Ok(())
    }

    fn draw_lyrics(&mut self, canvas: &mut Canvas, now: f64, size: [f32; 2], unit: f32) {
        for i in 0..self.scenes.len() {
            let range = self.scenes[i].words.clone();
            if now < self.words[range.start].start - LEAD {
                break;
            }
            let next = self.scenes.get(i + 1).map_or(f64::INFINITY, |next| self.words[next.words.start].start - LEAD);
            let end = next.min(self.words[range.end - 1].end + SCENE_LINGER);
            let fade = 1.0 - clamp(((now - end) / SCENE_FADE) as f32);
            if now < end {
                self.scenes[i].shattered = false;
            } else if !self.scenes[i].shattered {
                self.scenes[i].shattered = true;
                if fade > 0.0 {
                    range.clone().for_each(|word| self.shatter_word(word, size, unit));
                }
            }
            if fade > 0.0 {
                self.draw_scene(canvas, range, now, fade, size, unit);
            }
        }
    }

    fn draw_scene(&self, canvas: &mut Canvas, range: Range<usize>, now: f64, fade: f32, [w, h]: [f32; 2], unit: f32) {
        let accent = self.colors[0];
        let pale = mix(accent, WHITE, 0.42);
        let sung = range.start + self.words[range.clone()].iter().take_while(|word| word.start - LEAD <= now).count();
        let spot = |i: usize| [self.spots[i][0] * w, self.spots[i][1] * h];

        for i in range.start + 1..sung {
            let (word, a, b) = (&self.words[i], spot(i - 1), spot(i));
            let reach = clamp(((now - word.start + LEAD) / LEAD) as f32);
            let fresh = 1.0 - clamp(((now - word.end) / 0.6) as f32);
            let to = [a[0] + (b[0] - a[0]) * reach, a[1] + (b[1] - a[1]) * reach];
            canvas.add(Quad::line(a, to, (1.6 + 1.6 * fresh) * unit, pale, (0.5 + 0.5 * fresh) * fade));
        }

        for i in range.start..sung {
            let (word, [x, y]) = (&self.words[i], spot(i));
            let since = (now - word.start) as f32;
            let arrive = clamp(((now - word.start + LEAD) / LEAD) as f32);
            let focus = arrive * (1.0 - clamp(((now - word.end) / 0.4) as f32));
            let loud = if word.chorus { 1.2 } else { 1.0 };
            let boost = if word.big { 1.5 } else { 1.0 } * loud;
            // Held notes keep growing while they are sung.
            let long = word.end - word.start;
            let held = if long > HELD_NOTE { clamp(since / long as f32) } else { 0.0 };

            let radius = (12.0 + (12.0 + 7.0 * self.level) * focus) * boost * pop(arrive) * unit;
            let reach = 34.0 * focus * unit;
            let mut star = Quad::new(Kind::Star, [x, y], [radius + reach + 1.0; 2], mix(pale, accent, focus), fade * (0.75 + 0.25 * focus));
            star.parameter = radius;
            star.extra = [reach, 0.0, 0.0, 0.0];
            star.glow = with_alpha(accent, 0.7 * focus * fade);
            canvas.add(star);

            let mut ring = |radius: f32, width: f32, alpha: f32, reach: f32| {
                let mut ring = Quad::new(Kind::Ring, [x, y], [radius + width + reach + 1.0; 2], accent, alpha * fade);
                ring.parameter = radius;
                ring.extra = [width / 2.0, reach, 0.0, 0.0];
                ring.glow = with_alpha(accent, 0.3 * alpha * fade);
                canvas.add(ring);
            };
            if focus > 0.0 {
                ring((27.0 + 7.0 * self.level) * boost * arrive * unit, 2.5 * unit, 0.85 * focus, reach / 2.0);
            }
            let wave = clamp(since / 0.7);
            if wave > 0.0 && wave < 1.0 {
                ring((30.0 + 95.0 * (1.0 - (1.0 - wave).powi(3))) * boost * unit, 3.0 * (1.0 - wave) * unit, 0.8 * (1.0 - wave), 0.0);
            }

            // Half the entrance happens before the word is sung, so it reads as on time.
            let enter = clamp(since / WORD_FADE_IN + 0.5);
            let Some(label) = self.labels.get(&i).filter(|_| enter > 0.0) else { continue };
            let (small, large) = if word.big { (44.0, 112.0) } else { (25.0, 54.0) };
            let size = (small + (large - small) * focus) * (0.5 + 0.5 * pop(enter)) * loud * (1.0 + 0.35 * held * focus) * unit;
            let half = label.width_at(size) / 2.0 + 30.0 * unit;
            let text_x = if half * 2.0 > w { w / 2.0 } else { x.clamp(half, w - half) };
            let side = if self.spots[i][1] < 0.5 { 1.0 } else { -1.0 };
            let text_y = y + side * ((20.0 + 14.0 * focus) * boost * unit + size * 0.6);
            // The dark halo keeps words readable on a light desktop.
            let style = LabelStyle {
                size,
                color: pale,
                alpha: enter * fade * (0.75 + 0.25 * focus),
                glow: accent,
                glow_strength: (1.0 + 0.8 * held) * focus,
                halo: 0.9,
            };
            label.draw(canvas, [text_x, text_y], &style);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stars_keep_their_distance_and_stay_on_screen() {
        for scene in 0..50 {
            let spots = place_words(10, scene as f64 * 1000.0);
            for (i, a) in spots.iter().enumerate() {
                assert!((0.12..=0.88).contains(&a[0]) && (0.22..=0.64).contains(&a[1]));
                assert!(spots[..i].iter().all(|b| (a[0] - b[0]).hypot(a[1] - b[1]) > 0.05));
            }
        }
        assert_eq!(place_words(10, 3000.0), place_words(10, 3000.0));
    }

    #[test]
    fn words_land_with_a_bounce() {
        assert!(pop(0.0).abs() < 1e-6 && pop(0.6) > 1.0 && pop(1.0) == 1.0);
    }

    /// Draws a busy moment to target/overlay.rgba, for looking at.
    #[test]
    fn a_busy_moment_is_drawn_on_every_edge() {
        const SIZE: (usize, usize) = (1920, 1080);
        windows::core::init_mta().unwrap();
        let gpu = Gpu::new().unwrap();
        let artist = Artist::new().unwrap();
        let mut overlay = Overlay::new(&gpu, 7).unwrap();
        let word = |i: usize, text: &str| Word {
            text: text.into(),
            start: 10.0 + i as f64 * 0.4,
            end: 10.4 + i as f64 * 0.4,
            scene: 0,
            big: i == 5,
            chorus: true,
        };
        overlay.set_words(["late", "night", "คืนนี้", "you", "and", "forever"].iter().enumerate().map(|(i, text)| word(i, text)).collect());
        let mut track = Track { title: "Song".into(), artist: "Someone".into(), duration: 60.0, playing: true, position: 12.0, at: Instant::now() };
        let heard = Heard { bass: 0.8, amplitude: 0.1, bars: [0.5; crate::audio::BARS] };
        let mut pixels = vec![];
        for i in 0..40 {
            track.position = 11.4 + i as f64 / 60.0;
            track.at = Instant::now();
            if i == 30 {
                overlay.start_blast([1920.0, 1080.0], 1.0);
            }
            let (canvas, frame) = overlay.frame(&gpu, &artist, &track, &heard, [1920.0, 1080.0], 1.0 / 60.0).unwrap();
            if i == 39 {
                pixels = gpu.snapshot([0.03, 0.04, 0.08, 1.0], &canvas, &frame).unwrap();
            }
        }
        std::fs::write("target/overlay.rgba", &pixels).unwrap();
        let bright = |x: usize, y: usize| pixels[(y * SIZE.0 + x) * 4..][..3].iter().any(|&v| v > 120);
        for share in [0.25, 0.5, 0.75] {
            let (x, y) = ((SIZE.0 as f32 * share) as usize, (SIZE.1 as f32 * share) as usize);
            let lit = [bright(x, 2), bright(x, SIZE.1 - 1), bright(1, y), bright(SIZE.0 - 2, y)];
            assert!(lit.iter().filter(|&&lit| lit).count() >= 2, "{share} {lit:?}");
        }

        track.playing = false;
        let (canvas, frame) = overlay.frame(&gpu, &artist, &track, &heard, [1920.0, 1080.0], 1.0 / 60.0).unwrap();
        let pixels = gpu.snapshot([0.0; 4], &canvas, &frame).unwrap();
        assert!(pixels.iter().all(|&v| v == 0), "something shows while the music is paused");
    }
}
