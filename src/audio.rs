//! Listens to what the computer plays. Nothing is stored beyond the last few milliseconds.
use std::f32::consts::{PI, TAU};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{init_mta, Result};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};

const WINDOW: usize = 1024;
const SMOOTHING: f32 = 0.55;
const SILENCE_AFTER: Duration = Duration::from_millis(100);
const DEVICE_CHECK: Duration = Duration::from_secs(2);
pub const BARS: usize = 72;

/// The newest samples, as a ring.
struct Samples {
    ring: [f32; WINDOW],
    next: usize,
    heard: Instant,
}

/// What one frame of the show hears.
pub struct Heard {
    /// Loudness of the bass on a decibel scale, 0 to 1.
    pub bass: f32,
    /// Real amplitude of the bass.
    pub amplitude: f32,
    /// Loudness per band, 0 to 1, spaced so that low and high notes get equally many bars.
    pub bars: [f32; BARS],
}

pub struct Ear {
    samples: Arc<Mutex<Samples>>,
    spectrum: [f32; WINDOW / 2],
}

impl Ear {
    pub fn new() -> Self {
        let samples = Arc::new(Mutex::new(Samples { ring: [0.0; WINDOW], next: 0, heard: Instant::now() }));
        let shared = samples.clone();
        std::thread::spawn(move || {
            let _ = init_mta();
            loop {
                // Ends when the output device changes or goes away.
                if let Err(error) = record(&shared) {
                    eprintln!("audio: {error}");
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        });
        Self { samples, spectrum: [0.0; WINDOW / 2] }
    }

    pub fn listen(&mut self) -> Heard {
        let mut window = [0.0; WINDOW];
        if let Ok(samples) = self.samples.lock() {
            // Windows sends nothing at all while nothing plays.
            if samples.heard.elapsed() < SILENCE_AFTER {
                window.iter_mut().enumerate().for_each(|(i, v)| *v = samples.ring[(samples.next + i) % WINDOW]);
            }
        }
        for (smooth, now) in self.spectrum.iter_mut().zip(spectrum(&window)) {
            *smooth = SMOOTHING * *smooth + (1.0 - SMOOTHING) * now;
        }
        let bass = &self.spectrum[1..=5];
        Heard {
            bass: bass.iter().map(|&v| loudness(v)).sum::<f32>() / 5.0,
            amplitude: bass.iter().sum::<f32>() / 5.0,
            bars: bars(&self.spectrum),
        }
    }
}

/// Maps -100 to -30 dB onto 0 to 1.
fn loudness(amplitude: f32) -> f32 {
    ((20.0 * amplitude.max(1e-10).log10() + 100.0) / 70.0).clamp(0.0, 1.0)
}

fn bars(spectrum: &[f32]) -> [f32; BARS] {
    let top = spectrum.len() as f32 * 0.62;
    let edge = |i: usize| (top.powf(i as f32 / BARS as f32) + i as f32 * 0.35) as usize;
    std::array::from_fn(|i| {
        let from = edge(i).min(spectrum.len() - 1);
        let to = edge(i + 1).max(from + 1).min(spectrum.len());
        loudness(spectrum[from..to].iter().copied().fold(0.0, f32::max))
    })
}

/// Amplitude per frequency, seen through a Blackman window.
fn spectrum(samples: &[f32; WINDOW]) -> [f32; WINDOW / 2] {
    let mut re = [0.0; WINDOW];
    let mut im = [0.0; WINDOW];
    let bits = WINDOW.trailing_zeros();
    for (i, sample) in samples.iter().enumerate() {
        let x = i as f32 / WINDOW as f32;
        let weight = 0.42 - 0.5 * (TAU * x).cos() + 0.08 * (2.0 * TAU * x).cos();
        re[i.reverse_bits() >> (usize::BITS - bits)] = sample * weight;
    }
    let mut size = 2;
    while size <= WINDOW {
        let half = size / 2;
        for k in 0..half {
            let (sin, cos) = (-PI * k as f32 / half as f32).sin_cos();
            for a in (k..WINDOW).step_by(size) {
                let b = a + half;
                let (r, i) = (re[b] * cos - im[b] * sin, re[b] * sin + im[b] * cos);
                (re[b], im[b]) = (re[a] - r, im[a] - i);
                (re[a], im[a]) = (re[a] + r, im[a] + i);
            }
        }
        size *= 2;
    }
    std::array::from_fn(|i| re[i].hypot(im[i]) / WINDOW as f32)
}

/// Returns when the default output device is no longer the one being recorded.
fn record(samples: &Mutex<Samples>) -> Result<()> {
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let current = || -> Result<(IMMDevice, String)> {
            let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let id = device.GetId()?;
            let name = id.to_string().unwrap_or_default();
            CoTaskMemFree(Some(id.0.cast()));
            Ok((device, name))
        };
        let (device, id) = current()?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        // Shared mode always mixes in 32-bit float.
        let format = client.GetMixFormat()?;
        let channels = (*format).nChannels as usize;
        let started = client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, 1_000_000, 0, format, None);
        CoTaskMemFree(Some(format.cast()));
        started?;
        let capture: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        let mut checked = Instant::now();
        loop {
            while capture.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0, 0);
                capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                if let Ok(mut samples) = samples.lock() {
                    let all = std::slice::from_raw_parts(data.cast::<f32>(), frames as usize * channels);
                    for frame in all.chunks_exact(channels) {
                        let next = samples.next;
                        samples.ring[next] = if silent { 0.0 } else { frame.iter().sum::<f32>() / channels as f32 };
                        samples.next = (next + 1) % WINDOW;
                    }
                    samples.heard = Instant::now();
                }
                capture.ReleaseBuffer(frames)?;
            }
            if checked.elapsed() > DEVICE_CHECK {
                checked = Instant::now();
                if current()?.1 != id {
                    return Ok(());
                }
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pure_tone_shows_up_at_its_own_frequency() {
        let tone = std::array::from_fn(|i| (TAU * 40.0 * i as f32 / WINDOW as f32).sin());
        let heard = spectrum(&tone);
        let loudest = (0..heard.len()).max_by(|&a, &b| heard[a].total_cmp(&heard[b])).unwrap();
        assert_eq!(loudest, 40);
        assert!((heard[40] - 0.21).abs() < 0.01, "{}", heard[40]);
        assert!(heard[100] < 1e-4);
    }

    #[test]
    fn bars_cover_the_bands_from_low_to_high() {
        let mut low = [0.0; WINDOW / 2];
        low[1] = 1.0;
        let bars = bars(&low);
        assert_eq!(bars[0], 1.0);
        assert_eq!(bars[BARS - 1], 0.0);
        assert_eq!((loudness(0.0), loudness(1.0)), (0.0, 1.0));
    }
}
