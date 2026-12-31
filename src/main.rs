#![windows_subsystem = "windows"]

mod audio;
mod backdrop;
mod colors;
mod desktop;
mod drops;
mod gpu;
mod lyrics;
mod media;
mod overlay;
mod picture;
mod player;
mod random;
mod shifts;
mod tray;

use std::sync::atomic::Ordering;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};
use windows::core::{init_mta, w, Result, HSTRING};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HWND};
use windows::Win32::Graphics::Dwm::DwmFlush;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::*;

use desktop::Input;
use gpu::{Gpu, Surface, Texture};
use media::{Command, Event, Track};
use picture::{Artist, Picture};
use player::{Button, Player};
use tray::Action;

const CHECK_EVERY: Duration = Duration::from_millis(300);
const SHORTEST_FRAME: Duration = Duration::from_millis(1);
/// The wallpaper and the player change slowly, so they are drawn less often than the show.
const SLOW_FRAME: f32 = 1.0 / 32.0;
/// While the music is paused, drawing goes on this long after the last change, so that fades finish.
const SETTLE_TIME: Duration = Duration::from_secs(3);
/// A graphics driver update stops every drawing program. Failing sooner than this is another problem.
const WORTH_RESTARTING: Duration = Duration::from_secs(30);

fn main() {
    let started = Instant::now();
    let lock = unsafe { CreateMutexW(None, false, w!("LateNightSetup")) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return;
    }
    let result = run();
    tray::stop();
    let Err(error) = result else { return };
    eprintln!("{error}");
    if started.elapsed() > WORTH_RESTARTING {
        if let Ok(lock) = lock {
            let _ = unsafe { CloseHandle(lock) };
        }
        std::thread::sleep(Duration::from_secs(2));
        let _ = std::env::current_exe().and_then(|program| std::process::Command::new(program).spawn());
    } else {
        let text = HSTRING::from(format!("Late Night Setup could not start.\n\n{error}"));
        unsafe { MessageBoxW(None, &text, w!("Late Night Setup"), MB_ICONERROR) };
    }
}

/// A window and its picture.
struct Layer {
    window: HWND,
    surface: Surface,
}

impl Layer {
    fn new(gpu: &Gpu, window: Option<HWND>) -> Option<Self> {
        let window = window?;
        let (width, height) = desktop::screen_size();
        match Surface::new(gpu, window, width as u32, height as u32) {
            Ok(surface) => Some(Self { window, surface }),
            Err(error) => {
                eprintln!("window: {error}");
                desktop::close(window);
                None
            }
        }
    }

    fn is_usable(&self) -> bool {
        let (width, height) = desktop::screen_size();
        desktop::exists(self.window) && self.surface.size == [width as f32, height as f32]
    }
}

impl Drop for Layer {
    fn drop(&mut self) {
        desktop::close(self.window);
    }
}

struct App {
    gpu: Gpu,
    artist: Artist,
    track: Track,
    cover: Option<(Picture, Texture)>,
    shifts: shifts::Shifts,
    commands: Sender<Command>,
    overlay: overlay::Overlay,
    overlay_layer: Option<Layer>,
    backdrop: backdrop::Backdrop,
    backdrop_layer: Option<Layer>,
    player: Option<(Player, Layer)>,
    /// Apps hide the whole screen.
    covered: bool,
    /// When something last changed on screen.
    changed: Instant,
}

fn nothing_playing() -> Track {
    Track { title: String::new(), artist: String::new(), duration: 0.0, playing: false, position: 0.0, at: Instant::now() }
}

fn run() -> Result<()> {
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)? };
    init_mta()?;
    let gpu = Gpu::new()?;
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |time| time.as_nanos() as u64);
    let (event_sender, events) = mpsc::channel();
    let (action_sender, actions) = mpsc::channel();
    let (commands, command_receiver) = mpsc::channel();
    let app = App {
        artist: Artist::new()?,
        track: nothing_playing(),
        cover: None,
        shifts: shifts::Shifts::new(),
        commands,
        overlay: overlay::Overlay::new(&gpu, seed)?,
        overlay_layer: None,
        backdrop: backdrop::Backdrop::new(),
        backdrop_layer: None,
        player: None,
        covered: false,
        changed: Instant::now(),
        gpu,
    };
    media::start(event_sender, command_receiver);
    tray::start(action_sender);
    app.run(events, actions)
}

impl App {
    fn run(mut self, events: Receiver<Event>, actions: Receiver<Action>) -> Result<()> {
        let mut ear = audio::Ear::new();
        let mut last = Instant::now();
        let mut checked: Option<Instant> = None;
        let mut slow = 0.0;
        loop {
            let drawing = self.player.is_some() || (!self.covered && self.changed.elapsed() < SETTLE_TIME);
            self.wait(drawing, last);
            for event in events.try_iter() {
                self.on_media(event)?;
            }
            for action in actions.try_iter() {
                if action == Action::Quit {
                    return Ok(());
                }
                self.on_action(action)?;
            }
            for input in desktop::take_inputs() {
                self.on_input(input);
            }
            if checked.is_none_or(|checked| checked.elapsed() > CHECK_EVERY) {
                checked = Some(Instant::now());
                self.check_windows();
            }
            let dt = last.elapsed().as_secs_f32().min(0.1);
            last = Instant::now();
            if drawing {
                slow += dt;
                let slow_step = (slow >= SLOW_FRAME).then(|| std::mem::take(&mut slow));
                self.draw(&ear.listen(), dt, slow_step)?;
            }
        }
    }

    /// Sleeps until the next frame and lets the windows handle their messages.
    fn wait(&self, drawing: bool, last: Instant) {
        unsafe {
            // Waiting inside Present would burn a whole processor core instead. With the screen off
            // there is no refresh to wait for and this returns at once.
            let refreshed = drawing && DwmFlush().is_ok() && last.elapsed() > SHORTEST_FRAME;
            if !refreshed {
                // The desktop shares its input queue with our windows, so messages must not wait.
                MsgWaitForMultipleObjectsEx(None, 100, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            }
            let mut message = MSG::default();
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
        }
    }

    fn on_media(&mut self, event: Event) -> Result<()> {
        match event {
            Event::Track(track) => {
                let track = track.unwrap_or_else(nothing_playing);
                if track.playing || track.playing != self.track.playing || track.key() != self.track.key() {
                    self.changed = Instant::now();
                }
                if track.key() != self.track.key() {
                    self.overlay.new_song();
                    self.overlay.set_shift(self.shifts.get(&track.key()));
                    self.cover = None;
                    if let Some((player, _)) = &mut self.player {
                        player.set_cover(&self.gpu, None)?;
                    }
                }
                self.track = track;
            }
            Event::Cover(picture) => {
                self.changed = Instant::now();
                let texture = picture.upload(&self.gpu)?;
                let visible = !self.covered || self.player.is_some();
                self.overlay.set_cover(&self.gpu, &self.artist, &self.track, &picture, &texture, visible)?;
                self.backdrop.set_cover(&picture, &texture);
                if let Some((player, _)) = &mut self.player {
                    player.set_cover(&self.gpu, Some((&picture, &texture)))?;
                }
                self.cover = Some((picture, texture));
            }
            Event::Words(key, words) if key == self.track.key() => self.overlay.set_words(words),
            Event::Words(..) => {}
        }
        Ok(())
    }

    fn on_action(&mut self, action: Action) -> Result<()> {
        self.changed = Instant::now();
        match action {
            Action::Player => match self.player.take() {
                Some(_) => self.check_windows(),
                None => self.open_player()?,
            },
            Action::Light => self.overlay.show_light = !tray::LIGHT.fetch_xor(true, Ordering::Relaxed),
            Action::Lyrics => self.overlay.show_lyrics = !tray::LYRICS.fetch_xor(true, Ordering::Relaxed),
            Action::Background => {
                tray::BACKGROUND.fetch_xor(true, Ordering::Relaxed);
                self.check_windows();
            }
            Action::Earlier | Action::Later if !self.track.title.is_empty() => {
                let step = if action == Action::Later { 0.1 } else { -0.1 };
                self.overlay.set_shift(self.shifts.change(&self.track.key(), step));
                self.overlay.announce_shift(&self.gpu, &self.artist)?;
            }
            Action::Earlier | Action::Later | Action::Quit => {}
        }
        Ok(())
    }

    fn open_player(&mut self) -> Result<()> {
        if let Some(layer) = Layer::new(&self.gpu, desktop::create_player()) {
            let mut player = Player::new(&self.gpu, &self.artist, layer.surface.size[1])?;
            player.set_cover(&self.gpu, self.cover.as_ref().map(|(picture, texture)| (picture, texture)))?;
            self.player = Some((player, layer));
            self.check_windows();
        }
        Ok(())
    }

    fn on_input(&mut self, input: Input) {
        let Some((player, layer)) = &mut self.player else { return };
        let button = match input {
            Input::Move(at) => {
                player.mouse = at;
                None
            }
            Input::Click(at) => player::button_at(at, layer.surface.size),
            Input::Command(command) => Some(Button::Media(command)),
            Input::Close => Some(Button::Close),
        };
        match button {
            Some(Button::Media(command)) => drop(self.commands.send(command)),
            Some(Button::Close) => {
                self.player = None;
                self.check_windows();
            }
            None => {}
        }
    }

    /// Makes missing windows, puts them where they belong, and looks at what covers them.
    fn check_windows(&mut self) {
        self.overlay_layer.take_if(|layer| !layer.is_usable());
        if self.overlay_layer.is_none() {
            self.overlay_layer = Layer::new(&self.gpu, desktop::create_overlay());
            self.changed = Instant::now();
        }
        let wanted = tray::BACKGROUND.load(Ordering::Relaxed);
        self.backdrop_layer.take_if(|layer| !wanted || !layer.is_usable() || !desktop::backdrop_fits(layer.window));
        if wanted && self.backdrop_layer.is_none() {
            self.backdrop_layer = Layer::new(&self.gpu, desktop::create_backdrop());
            self.changed = Instant::now();
        }
        self.player.take_if(|(_, layer)| !layer.is_usable());

        let above_player = self.player.as_ref().is_some_and(|(_, layer)| desktop::is_foreground(layer.window));
        if let Some(layer) = &self.overlay_layer {
            desktop::place_overlay(layer.window, above_player);
        }
        if let Some(layer) = &self.backdrop_layer {
            desktop::place_backdrop(layer.window);
        }
        let covered = desktop::is_covered();
        if self.covered && !covered {
            // The windows still show the moment they were covered.
            self.changed = Instant::now();
        }
        self.covered = covered;
    }

    /// Draws the show, and in a slow step also the wallpaper and the player.
    fn draw(&mut self, heard: &audio::Heard, dt: f32, slow_step: Option<f32>) -> Result<()> {
        let (gpu, artist, track) = (&self.gpu, &self.artist, &self.track);
        if let Some(layer) = &self.overlay_layer {
            let (canvas, frame) = self.overlay.frame(gpu, artist, track, heard, layer.surface.size, dt)?;
            layer.surface.draw(gpu, [0.0; 4], &canvas, &frame)?;
        }
        let Some(dt) = slow_step else { return Ok(()) };
        if let Some(layer) = self.backdrop_layer.as_ref().filter(|_| !self.covered) {
            let (background, canvas, frame) = self.backdrop.frame(gpu, artist, track, &heard.bars, layer.surface.size, dt)?;
            layer.surface.draw(gpu, background, &canvas, &frame)?;
        }
        if let Some((player, layer)) = &mut self.player {
            let (canvas, frame) = player.frame(gpu, artist, track, layer.surface.size, dt)?;
            layer.surface.draw(gpu, [0.0, 0.0, 0.0, 1.0], &canvas, &frame)?;
        }
        Ok(())
    }
}
