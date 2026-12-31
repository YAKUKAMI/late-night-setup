//! The full-screen player: the cover, a clock, the title and three buttons.
use windows::core::Result;
use windows::Win32::System::SystemInformation::GetLocalTime;

use crate::colors::WHITE;
use crate::gpu::{Canvas, Frame, Gpu, Kind, Quad, Texture};
use crate::media::{Command, Track};
use crate::picture::{Artist, Label, LabelStyle, Picture, ICON_FONT, TEXT_FONT};

const COVER_FADE: f32 = 0.8;
const BLACK: [f32; 3] = [0.0; 3];
const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button {
    Media(Command),
    Close,
}

const BUTTONS: [Button; 4] =
    [Button::Media(Command::Previous), Button::Media(Command::Toggle), Button::Media(Command::Next), Button::Close];

struct Art {
    cover: Texture,
    sides: Texture,
    /// Bright covers are dimmed so the clock and title stay readable.
    brightness: f32,
    age: f32,
}

pub struct Player {
    art: Option<Art>,
    /// What the labels say, to notice when they need to be made again.
    said: [String; 4],
    labels: Vec<Label>,
    icons: Vec<Label>,
    pub mouse: [f32; 2],
}

/// Centre and radius of a button.
fn place(button: Button, [w, h]: [f32; 2]) -> ([f32; 2], f32) {
    let radius = h * 0.025;
    let x = h * 0.065;
    let step = h * 0.064;
    let center = match button {
        Button::Media(Command::Previous) => [x, h / 2.0 - step],
        Button::Media(Command::Toggle) => [x, h / 2.0],
        Button::Media(Command::Next) => [x, h / 2.0 + step],
        Button::Close => [w - h * 0.055, h * 0.055],
    };
    (center, radius)
}

pub fn button_at([x, y]: [f32; 2], size: [f32; 2]) -> Option<Button> {
    BUTTONS.into_iter().find(|&button| {
        let (center, radius) = place(button, size);
        (x - center[0]).hypot(y - center[1]) <= radius
    })
}

impl Player {
    pub fn new(gpu: &Gpu, artist: &Artist, height: f32) -> Result<Self> {
        let icons = ["\u{E892}", "\u{E768}", "\u{E893}", "\u{E8BB}", "\u{E769}"];
        let icons = icons.iter().map(|icon| artist.label(gpu, icon, ICON_FONT, 400, height * 0.02, 1000.0)).collect::<Result<_>>()?;
        Ok(Self { art: None, said: Default::default(), labels: vec![], icons, mouse: [-1.0; 2] })
    }

    pub fn set_cover(&mut self, gpu: &Gpu, cover: Option<(&Picture, &Texture)>) -> Result<()> {
        self.art = match cover {
            Some((picture, texture)) => {
                let mut sides = picture.blurred(picture.height as f32 * 0.026);
                for pixel in sides.rgba.chunks_exact_mut(4) {
                    let gray = 0.21 * pixel[0] as f32 + 0.72 * pixel[1] as f32 + 0.07 * pixel[2] as f32;
                    pixel[..3].iter_mut().for_each(|v| *v = (gray + (*v as f32 - gray) * 1.2) as u8);
                }
                let light = picture.shrink(16).iter().map(|[r, g, b]| 0.21 * r + 0.72 * g + 0.07 * b).sum::<f32>() / 256.0;
                Some(Art { cover: texture.clone(), sides: sides.upload(gpu)?, brightness: (0.33 / light.max(0.01)).min(1.0), age: 0.0 })
            }
            None => None,
        };
        Ok(())
    }

    fn make_labels(&mut self, gpu: &Gpu, artist: &Artist, track: &Track, [w, h]: [f32; 2]) -> Result<()> {
        let now = unsafe { GetLocalTime() };
        let nothing = track.title.is_empty();
        let said = [
            format!("{}, {} {}", DAYS[now.wDayOfWeek as usize % 7], MONTHS[(now.wMonth as usize + 11) % 12], now.wDay),
            format!("{}:{:02}", now.wHour, now.wMinute),
            if nothing { "Nothing playing".into() } else { track.title.clone() },
            track.artist.clone(),
        ];
        if self.said != said {
            let looks = [(600, 0.022), (700, 0.11), (700, 0.026), (400, 0.018)];
            self.labels = said
                .iter()
                .zip(looks)
                .map(|(text, (weight, size))| artist.label(gpu, text, TEXT_FONT, weight, h * size, w * 0.6))
                .collect::<Result<_>>()?;
            self.said = said;
        }
        Ok(())
    }

    pub fn frame(&mut self, gpu: &Gpu, artist: &Artist, track: &Track, size: [f32; 2], dt: f32) -> Result<(Canvas, Frame)> {
        let [w, h] = size;
        self.make_labels(gpu, artist, track, size)?;
        let mut canvas = Canvas::default();
        if let Some(art) = &mut self.art {
            art.age += dt;
            let alpha = (art.age / COVER_FADE).min(1.0);
            let light = [art.brightness; 3];
            for side in [-0.92, 0.92] {
                let mut mirror = Quad::new(Kind::Image, [w / 2.0 + side * h, h / 2.0], [h / 2.0; 2], light, alpha);
                mirror.extra = [1.0, 0.0, 0.0, 1.0];
                canvas.add_textured(mirror, &art.sides);
            }
            let mut cover = Quad::new(Kind::Image, [w / 2.0, h / 2.0], [h / 2.0; 2], light, alpha);
            cover.glow[0] = 0.05;
            canvas.add_textured(cover, &art.cover);
        }
        let mut shade = Quad::rect([0.0; 2], [w, h * 0.25], BLACK, 0.4);
        shade.glow = [0.0; 4];
        canvas.add(shade);
        let mut shade = Quad::rect([0.0, h * 0.7], [w, h * 0.3], BLACK, 0.0);
        shade.glow = [0.0, 0.0, 0.0, 0.73];
        canvas.add(shade);

        for (label, (size, y, alpha)) in self.labels.iter().zip([(0.022, 0.064, 1.0), (0.11, 0.137, 0.7), (0.026, 0.906, 1.0), (0.018, 0.938, 0.75)]) {
            let style = LabelStyle { size: h * size, color: WHITE, alpha, glow: BLACK, glow_strength: 0.7, halo: 0.3 };
            label.draw(&mut canvas, [w / 2.0, h * y], &style);
        }

        let hovered = button_at(self.mouse, size);
        for (i, button) in BUTTONS.into_iter().enumerate() {
            let (center, radius) = place(button, size);
            let hover = hovered == Some(button);
            let mut face = Quad::new(Kind::Box, center, [radius + 1.0; 2], BLACK, if hover { 0.8 } else { 0.6 });
            face.parameter = radius;
            face.extra = [radius, radius, 0.0, 0.0];
            canvas.add(face);
            let mut rim = Quad::new(Kind::Ring, center, [radius + 1.0; 2], WHITE, if hover { 1.0 } else { 0.27 });
            rim.parameter = radius - 0.5;
            rim.extra = [0.5, 0.0, 0.0, 0.0];
            canvas.add(rim);
            let icon = if button == Button::Media(Command::Toggle) && track.playing { 4 } else { i };
            let style = LabelStyle { size: h * 0.02, color: WHITE, alpha: 1.0, glow: BLACK, glow_strength: 0.0, halo: 0.0 };
            self.icons[icon].draw(&mut canvas, center, &style);
        }
        Ok((canvas, Frame { size, ..Default::default() }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn clicks_find_the_button_under_them() {
        let size = [1920.0, 1080.0];
        for button in BUTTONS {
            assert_eq!(button_at(place(button, size).0, size), Some(button));
        }
        assert_eq!(button_at([960.0, 540.0], size), None);
    }

    /// Also writes the picture to target/player.rgba, for looking at.
    #[test]
    fn the_player_fills_the_screen_with_the_cover() {
        windows::core::init_mta().unwrap();
        let gpu = Gpu::new().unwrap();
        let artist = Artist::new().unwrap();
        let mut player = Player::new(&gpu, &artist, 1080.0).unwrap();
        let rgba = (0..300 * 300).flat_map(|i| [(i % 300 * 255 / 300) as u8, (i / 300 * 255 / 300) as u8, 180, 255]).collect();
        let cover = Picture { width: 300, height: 300, rgba };
        player.set_cover(&gpu, Some((&cover, &cover.upload(&gpu).unwrap()))).unwrap();
        let track = Track { title: "เพลงกลางคืน".into(), artist: "Someone".into(), duration: 60.0, playing: true, position: 1.0, at: Instant::now() };
        player.mouse = [70.0, 540.0];
        let (canvas, frame) = player.frame(&gpu, &artist, &track, [1920.0, 1080.0], 1.0).unwrap();
        let pixels = gpu.snapshot([0.0, 0.0, 0.0, 1.0], &canvas, &frame).unwrap();
        std::fs::write("target/player.rgba", &pixels).unwrap();
        for x in [300, 960, 1600] {
            assert!(pixels[(540 * 1920 + x) * 4 + 2] > 60, "{x}");
        }
    }
}
