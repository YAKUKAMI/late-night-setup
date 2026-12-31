#![windows_subsystem = "windows"]

mod audio;
mod colors;
mod desktop;
mod drops;
mod gpu;
mod lyrics;
mod media;
mod overlay;
mod picture;
mod random;

use std::sync::mpsc;
use std::time::{Duration, Instant};
use windows::core::{init_mta, Result};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::*;

use media::{Event, Track};

const PLACE_EVERY: Duration = Duration::from_millis(300);
const SHORTEST_FRAME: Duration = Duration::from_millis(1);

fn main() -> Result<()> {
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)? };
    init_mta()?;
    let gpu = gpu::Gpu::new()?;
    let artist = picture::Artist::new()?;
    let mut ear = audio::Ear::new();
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |time| time.as_nanos() as u64);
    let mut overlay = overlay::Overlay::new(&gpu, seed)?;
    let window = desktop::create_overlay()?;
    let (width, height) = desktop::screen_size();
    let surface = gpu::Surface::new(&gpu, window, width as u32, height as u32)?;

    let (sender, events) = mpsc::channel();
    media::start(sender);
    let nothing = Track { title: String::new(), artist: String::new(), duration: 0.0, playing: false, position: 0.0, at: Instant::now() };
    let mut track = nothing.clone();
    let (mut last, mut placed) = (Instant::now(), Instant::now());
    loop {
        unsafe {
            // Sleeps until the screen's next refresh. Waiting inside Present burns a whole core instead.
            let _ = DwmFlush();
            if last.elapsed() < SHORTEST_FRAME {
                // With the screen off there is nothing to wait for.
                std::thread::sleep(PLACE_EVERY);
            }
            let mut message = MSG::default();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                if message.message == WM_QUIT {
                    return Ok(());
                }
                DispatchMessageW(&message);
            }
        }
        for event in events.try_iter() {
            match event {
                Event::Track(next) => {
                    let next = next.unwrap_or_else(|| nothing.clone());
                    if next.key() != track.key() {
                        overlay.new_song();
                    }
                    track = next;
                }
                Event::Cover(cover) => overlay.set_cover(&gpu, &artist, &track, &cover, &cover.upload(&gpu)?)?,
                Event::Words(key, words) if key == track.key() => overlay.set_words(words),
                Event::Words(..) => {}
            }
        }
        if placed.elapsed() > PLACE_EVERY {
            placed = Instant::now();
            desktop::place_overlay(window);
        }
        let dt = last.elapsed().as_secs_f32().min(0.1);
        last = Instant::now();
        let (canvas, frame) = overlay.frame(&gpu, &artist, &track, &ear.listen(), surface.size, dt)?;
        surface.draw(&gpu, [0.0; 4], &canvas, &frame)?;
    }
}
