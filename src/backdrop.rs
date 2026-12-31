//! The wallpaper: the cover's colour, sound bars, and the cover with its title.
use windows::core::Result;

use crate::audio::BARS;
use crate::colors::{self, from_hsl, mix, to_hsl, Rgb, WHITE};
use crate::gpu::{with_alpha, Canvas, Frame, Gpu, Kind, Quad, Texture};
use crate::media::Track;
use crate::picture::{Artist, Label, LabelStyle, Picture, TEXT_FONT};

/// Sounds quieter than this draw no bar.
const FLOOR: f32 = 0.235;
const COLOR_FADE: f32 = 1.5;
const IDLE_FADE: f32 = 0.6;

#[derive(Clone, Copy)]
struct Tones {
    background: Rgb,
    border: Rgb,
    bars: Rgb,
}

impl Tones {
    fn of([hue, saturation]: [f32; 2]) -> Self {
        let tone = |light| from_hsl(hue, saturation, light);
        Self { background: tone(0.17), border: tone(0.36), bars: tone(0.5) }
    }

    fn mix(self, other: Self, t: f32) -> Self {
        Self {
            background: mix(self.background, other.background, t),
            border: mix(self.border, other.border, t),
            bars: mix(self.bars, other.bars, t),
        }
    }
}

const SLATE: [f32; 2] = [218.0, 0.2];

pub struct Backdrop {
    from: Tones,
    to: Tones,
    fade: f32,
    cover: Option<Texture>,
    /// The song and screen height the labels were made for.
    labelled: (String, f32),
    labels: Option<(Label, Label)>,
    heights: [f32; BARS],
    shown: f32,
}

impl Backdrop {
    pub fn new() -> Self {
        let slate = Tones::of(SLATE);
        Self { from: slate, to: slate, fade: 1.0, cover: None, labelled: Default::default(), labels: None, heights: [0.0; BARS], shown: 0.0 }
    }

    pub fn set_cover(&mut self, cover: &Picture, texture: &Texture) {
        // A cover without a clear colour gets slate.
        let tones = colors::of_cover(&cover.shrink(48)).map_or(SLATE, |found| [to_hsl(found[0])[0], 0.62]);
        self.from = self.from.mix(self.to, self.fade);
        self.to = Tones::of(tones);
        self.fade = 0.0;
        self.cover = Some(texture.clone());
    }

    /// Returns the background colour, what to draw on it, and the settings.
    pub fn frame(&mut self, gpu: &Gpu, artist: &Artist, track: &Track, bars: &[f32; BARS], size: [f32; 2], dt: f32) -> Result<([f32; 4], Canvas, Frame)> {
        let [w, h] = size;
        self.fade = (self.fade + dt / COLOR_FADE).min(1.0);
        let tones = self.from.mix(self.to, self.fade * self.fade * (3.0 - 2.0 * self.fade));
        let playing = !track.title.is_empty();
        self.shown = (self.shown + if playing { dt } else { -dt } / IDLE_FADE).clamp(0.0, 1.0);

        let mut canvas = Canvas::default();
        canvas.add(Quad::new(Kind::Blob, [w * 0.5, h * 0.3], [w * 0.48, h * 0.54], WHITE, 0.07));
        let mut shade = Quad::rect([0.0, h * 0.55], [w, h * 0.45], [0.0; 3], 0.0);
        shade.glow = [0.0, 0.0, 0.0, 0.33];
        canvas.add(shade);

        let slot = w * 0.86 / BARS as f32;
        let line = 3.0 * h / 1080.0;
        for (i, (height, bar)) in self.heights.iter_mut().zip(bars).enumerate() {
            let goal = ((bar - FLOOR) / (1.0 - FLOOR)).max(0.0).powf(1.4);
            let speed = if goal > *height { 48.0 } else { 9.0 };
            *height += (goal - *height) * (1.0 - (-dt * speed).exp());
            let tall = line + *height * (h * 0.11 - line);
            let left = (w * 0.07 + i as f32 * slot).round();
            canvas.add(Quad::rect([left, h * 0.76 - tall], [(slot * 0.68).round(), tall], tones.bars, 1.0));
        }

        let key = track.key();
        let side = h * 0.11;
        let text = w * 0.07 + side + h * 0.016;
        if playing && self.labelled != (key.clone(), h) {
            let room = w * 0.93 - text;
            self.labels = Some((
                artist.label(gpu, &track.title, TEXT_FONT, 700, h * 0.042, room)?,
                artist.label(gpu, &track.artist, TEXT_FONT, 500, h * 0.024, room)?,
            ));
            self.labelled = (key, h);
        }
        if self.shown > 0.0 {
            let center = [w * 0.07 + side / 2.0, h * 0.77 + side / 2.0];
            canvas.add(Quad::rect([w * 0.07, h * 0.77], [side; 2], tones.border, self.shown));
            if let Some(cover) = &self.cover {
                canvas.add_textured(Quad::new(Kind::Image, center, [side / 2.0 - h * 0.005; 2], WHITE, self.shown), cover);
            }
            if let Some((title, artist)) = &self.labels {
                for (label, size, y, alpha) in [(title, h * 0.042, -h * 0.0145, 1.0), (artist, h * 0.024, h * 0.0265, 0.8)] {
                    let style = LabelStyle { size, color: WHITE, alpha: alpha * self.shown, glow: [0.0; 3], glow_strength: 0.0, halo: 0.0 };
                    label.draw(&mut canvas, [text + label.width_at(size) / 2.0, center[1] + y], &style);
                }
            }
        }
        Ok((with_alpha(tones.background, 1.0), canvas, Frame { size, ..Default::default() }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// Also writes the picture to target/backdrop.rgba, for looking at.
    #[test]
    fn loud_bands_get_tall_bars_and_the_cover_sets_the_colour() {
        windows::core::init_mta().unwrap();
        let gpu = Gpu::new().unwrap();
        let artist = Artist::new().unwrap();
        let mut backdrop = Backdrop::new();
        let red = Picture { width: 64, height: 64, rgba: [200, 30, 40, 255].repeat(64 * 64) };
        backdrop.set_cover(&red, &red.upload(&gpu).unwrap());
        let track =
            Track { title: "เพลงกลางคืน Late Night".into(), artist: "Someone".into(), duration: 60.0, playing: true, position: 1.0, at: Instant::now() };
        let mut bars = [0.0; BARS];
        bars[..36].fill(0.9);
        let mut last = None;
        for _ in 0..90 {
            last = Some(backdrop.frame(&gpu, &artist, &track, &bars, [1920.0, 1080.0], 1.0 / 30.0).unwrap());
        }
        let (background, canvas, frame) = last.unwrap();
        let pixels = gpu.snapshot(background, &canvas, &frame).unwrap();
        std::fs::write("target/backdrop.rgba", &pixels).unwrap();
        let at = |x: usize, y: usize| &pixels[(y * 1920 + x) * 4..][..3];
        assert!(at(20, 540)[0] > 2 * at(20, 540)[2], "{:?}", at(20, 540));
        // Height 750 is inside a tall bar and above a flat one.
        assert!(at(140, 750)[0] > at(1700, 750)[0] + 60);
    }
}
