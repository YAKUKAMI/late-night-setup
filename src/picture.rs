//! Turns text, covers and snowflakes into pixels for the GPU.
use windows::core::{h, w, Result, HSTRING};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

use crate::colors::Rgb;
use crate::gpu::{with_alpha, Canvas, Gpu, Kind, Quad, Texture};
use crate::random::Random;

// Relative to the font size.
const HALO: f32 = 0.09;
const GLOW: f32 = 0.19;
const MARGIN: f32 = 0.55;

/// Blurs with three box passes, which comes close to a Gaussian.
pub fn blur(pixels: &[f32], width: usize, height: usize, sigma: f32) -> Vec<f32> {
    let radius = ((sigma * sigma * 4.0 + 1.0).sqrt() / 2.0).round().max(1.0) as usize;
    let mut now = pixels.to_vec();
    let mut line = vec![];
    let mut pass = |now: &mut [f32], start: usize, step: usize, count: usize| {
        line.clear();
        line.extend((0..count).map(|i| now[start + i * step]));
        let mut sum: f32 = line[..radius.min(count)].iter().sum();
        for i in 0..count {
            sum += line.get(i + radius).copied().unwrap_or(0.0);
            now[start + i * step] = sum / (2 * radius + 1) as f32;
            sum -= if i >= radius { line[i - radius] } else { 0.0 };
        }
    };
    for _ in 0..3 {
        (0..height).for_each(|y| pass(&mut now, y * width, 1, width));
        (0..width).for_each(|x| pass(&mut now, x, width, height));
    }
    now
}

/// Packs a shape with its tight halo and wide glow into one texture.
fn glowing(gpu: &Gpu, shape: &[f32], width: usize, height: usize, halo: f32, glow: f32) -> Result<Texture> {
    let (halo, glow) = (blur(shape, width, height, halo), blur(shape, width, height, glow));
    let byte = |v: f32| (v * 255.0).round() as u8;
    let rgba: Vec<u8> = (0..shape.len()).flat_map(|i| [byte(shape[i]), byte(halo[i]), byte(glow[i]), 255]).collect();
    gpu.texture(width as u32, height as u32, &rgba)
}

/// A piece of text, ready to be drawn at any size.
pub struct Label {
    texture: Texture,
    font_size: f32,
    /// Width of the text itself at the size it was made.
    width: f32,
}

pub struct LabelStyle {
    pub size: f32,
    pub color: Rgb,
    pub alpha: f32,
    pub glow: Rgb,
    pub glow_strength: f32,
    pub halo: f32,
}

impl Label {
    pub fn width_at(&self, size: f32) -> f32 {
        self.width * size / self.font_size
    }

    pub fn draw(&self, canvas: &mut Canvas, center: [f32; 2], style: &LabelStyle) {
        let scale = style.size / self.font_size / 2.0;
        let half = [self.texture.width * scale, self.texture.height * scale];
        let mut quad = Quad::new(Kind::Glyphs, center, half, style.color, style.alpha);
        quad.parameter = style.halo;
        quad.glow = with_alpha(style.glow, style.glow_strength);
        canvas.add_textured(quad, &self.texture);
    }
}

pub struct Artist {
    write: IDWriteFactory,
    direct2d: ID2D1Factory,
    imaging: IWICImagingFactory,
}

pub const TEXT_FONT: &HSTRING = h!("Segoe UI Variable Display");
pub const ICON_FONT: &HSTRING = h!("Segoe MDL2 Assets");

impl Artist {
    pub fn new() -> Result<Self> {
        unsafe {
            Ok(Self {
                write: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
                direct2d: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
                imaging: imaging()?,
            })
        }
    }

    /// Text wider than the limit ends in an ellipsis.
    pub fn label(&self, gpu: &Gpu, text: &str, font: &HSTRING, weight: i32, size: f32, max_width: f32) -> Result<Label> {
        let units: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let format = self.write.CreateTextFormat(
                font,
                None,
                DWRITE_FONT_WEIGHT(weight),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!(""),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let trimming = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
            format.SetTrimming(&trimming, &self.write.CreateEllipsisTrimmingSign(&format)?)?;
            let mut metrics = DWRITE_TEXT_METRICS::default();
            self.write.CreateTextLayout(&units, &format, max_width, size * 4.0)?.GetMetrics(&mut metrics)?;

            let margin = (size * MARGIN).ceil();
            let width = (metrics.width + 2.0 * margin).ceil() as usize + 1;
            let height = (metrics.height + 2.0 * margin).ceil() as usize;
            let bitmap = self.imaging.CreateBitmap(width as u32, height as u32, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
            let properties = D2D1_RENDER_TARGET_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            };
            let target = self.direct2d.CreateWicBitmapRenderTarget(&bitmap, &properties)?;
            let white = D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
            let brush = target.CreateSolidColorBrush(&white, None)?;
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            target.BeginDraw();
            target.Clear(None);
            let area = D2D_RECT_F { left: margin, top: margin, right: margin + metrics.width.min(max_width) + 1.0, bottom: height as f32 };
            target.DrawText(&units, &format, &area, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE, DWRITE_MEASURING_MODE_NATURAL);
            target.EndDraw(None, None)?;

            let mut pixels = vec![0u8; width * height * 4];
            bitmap.CopyPixels(std::ptr::null(), width as u32 * 4, &mut pixels)?;
            let shape: Vec<f32> = pixels.chunks_exact(4).map(|pixel| pixel[3] as f32 / 255.0).collect();
            let texture = glowing(gpu, &shape, width, height, size * HALO, size * GLOW)?;
            Ok(Label { texture, font_size: size, width: metrics.width })
        }
    }
}

fn imaging() -> Result<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

/// A decoded cover.
#[derive(Clone, PartialEq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

impl Picture {
    pub fn decode(file: &[u8]) -> Result<Self> {
        unsafe {
            let imaging = imaging()?;
            let stream = imaging.CreateStream()?;
            stream.InitializeFromMemory(file)?;
            let frame = imaging.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?.GetFrame(0)?;
            let converter = imaging.CreateFormatConverter()?;
            converter.Initialize(&frame, &GUID_WICPixelFormat32bppRGBA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
            let (mut width, mut height) = (0, 0);
            converter.GetSize(&mut width, &mut height)?;
            let mut rgba = vec![0; (width * height * 4) as usize];
            converter.CopyPixels(std::ptr::null(), width * 4, &mut rgba)?;
            Ok(Self { width: width as usize, height: height as usize, rgba })
        }
    }

    /// Averages the picture down to a grid of colours.
    pub fn shrink(&self, side: usize) -> Vec<Rgb> {
        let span = |i: usize, length: usize| (i * length / side, ((i + 1) * length / side).max(i * length / side + 1));
        (0..side * side)
            .map(|i| {
                let ((left, right), (top, bottom)) = (span(i % side, self.width), span(i / side, self.height));
                let mut sum = [0f32; 3];
                for y in top..bottom {
                    for x in left..right {
                        let at = (y * self.width + x) * 4;
                        (0..3).for_each(|c| sum[c] += self.rgba[at + c] as f32);
                    }
                }
                sum.map(|v| v / 255.0 / ((right - left) * (bottom - top)) as f32)
            })
            .collect()
    }

    pub fn blurred(&self, sigma: f32) -> Self {
        // Outside the picture there is nothing, which would darken its edges.
        let share = blur(&vec![1.0; self.width * self.height], self.width, self.height, sigma);
        let channels: [Vec<f32>; 3] = std::array::from_fn(|c| {
            let plane: Vec<f32> = self.rgba.iter().skip(c).step_by(4).map(|&v| v as f32).collect();
            blur(&plane, self.width, self.height, sigma).iter().zip(&share).map(|(v, share)| v / share).collect()
        });
        let rgba = (0..self.width * self.height).flat_map(|i| [channels[0][i] as u8, channels[1][i] as u8, channels[2][i] as u8, 255]).collect();
        Self { rgba, ..*self }
    }

    pub fn upload(&self, gpu: &Gpu) -> Result<Texture> {
        gpu.texture(self.width as u32, self.height as u32, &self.rgba)
    }
}

pub const FLAKE_SHAPES: usize = 10;
/// Size of a sheet cell relative to the crystal in it; the rest is room for the glow.
pub const FLAKE_ROOM: f32 = 1.4;

/// Grows ice crystals side by side: a random arm with side branches, repeated six times.
pub fn flake_sheet(gpu: &Gpu, random: &mut Random) -> Result<Texture> {
    const CELL: usize = 224;
    let arm = CELL as f32 / FLAKE_ROOM * 0.44;
    let mut shape = vec![0f32; CELL * FLAKE_SHAPES * CELL];
    let (sin60, cos60) = (std::f32::consts::FRAC_PI_3.sin(), 0.5);
    for cell in 0..FLAKE_SHAPES {
        // Lines of one arm along the y axis: from, to, half width.
        let mut lines = vec![([0.0, 0.0], [0.0, arm], 2.25)];
        let count = 3 + (random.unit() * 3.0) as usize;
        for i in 0..count {
            let part = i as f32 / count as f32;
            let at = (0.25 + 0.62 * part + random.unit() * 0.08) * arm;
            let length = (0.14 + 0.24 * random.unit()) * arm * (1.1 - 0.5 * part);
            lines.push(([0.0, at], [length * sin60, at + length * cos60], 1.5));
        }
        if random.unit() < 0.5 {
            let plate = (0.12 + 0.14 * random.unit()) * arm;
            lines.push(([0.0, plate], [plate * sin60, plate * cos60], 1.5));
        }
        for i in 0..CELL * CELL {
            let (x, y) = ((i % CELL) as f32 + 0.5 - CELL as f32 / 2.0, (i / CELL) as f32 + 0.5 - CELL as f32 / 2.0);
            // Fold the plane into half of one arm.
            let sector = std::f32::consts::FRAC_PI_3;
            let angle = x.atan2(y);
            let angle = (angle - (angle / sector).round() * sector).abs();
            // Long branches reach past the fold, so look from the next arm too.
            let distance = [angle, sector - angle]
                .into_iter()
                .flat_map(|angle| {
                    let p = [x.hypot(y) * angle.sin(), x.hypot(y) * angle.cos()];
                    lines.iter().map(move |&(a, b, half)| to_segment(p, a, b) - half)
                })
                .fold(f32::MAX, f32::min);
            shape[(i / CELL) * CELL * FLAKE_SHAPES + cell * CELL + i % CELL] = (0.5 - distance).clamp(0.0, 1.0);
        }
    }
    glowing(gpu, &shape, CELL * FLAKE_SHAPES, CELL, 2.5, 13.0)
}

fn to_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (ab, ap) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let t = ((ap[0] * ab[0] + ap[1] * ab[1]) / (ab[0] * ab[0] + ab[1] * ab[1])).clamp(0.0, 1.0);
    (ap[0] - ab[0] * t).hypot(ap[1] - ab[1] * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blur_spreads_light_evenly_without_losing_it() {
        let mut dot = vec![0.0; 41 * 41];
        dot[20 * 41 + 20] = 1.0;
        let soft = blur(&dot, 41, 41, 3.0);
        assert!((soft.iter().sum::<f32>() - 1.0).abs() < 0.01);
        assert!((soft[20 * 41 + 15] - soft[20 * 41 + 25]).abs() < 1e-6 && (soft[15 * 41 + 20] - soft[20 * 41 + 15]).abs() < 1e-6);
        assert!(soft[20 * 41 + 20] < 0.05);
    }

    #[test]
    fn shrinking_averages_areas() {
        let rgba = [[255, 0, 0, 255], [0, 0, 0, 255], [0, 0, 255, 255], [0, 0, 255, 255]].concat();
        let picture = Picture { width: 4, height: 1, rgba };
        assert_eq!(picture.shrink(2)[..2], [[0.5, 0.0, 0.0], [0.0, 0.0, 1.0]]);
    }

    #[test]
    fn a_blurred_cover_keeps_its_brightness_at_the_edges() {
        let gray = Picture { width: 60, height: 60, rgba: [200, 200, 200, 255].repeat(60 * 60) };
        assert!(gray.blurred(4.0).rgba.iter().step_by(4).all(|&v| v >= 198));
    }
}
