//! Follows what Windows says is playing, and fetches the cover and the lyrics of each new song.
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::{init_mta, Result};
use windows::Media::Control::*;
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};

use crate::lyrics::{self, Word};
use crate::picture::Picture;

const POLL: Duration = Duration::from_millis(300);
/// The cover can arrive a moment after the title, so it is checked this many times.
const COVER_CHECKS: u32 = 12;

#[derive(Clone, Debug)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub duration: f64,
    pub playing: bool,
    pub position: f64,
    /// When the position was right.
    pub at: Instant,
}

impl Track {
    /// Names the song in the file of saved lyric shifts.
    pub fn key(&self) -> String {
        format!("{}|{}", self.artist, self.title)
    }

    pub fn now(&self) -> f64 {
        self.position + if self.playing { self.at.elapsed().as_secs_f64() } else { 0.0 }
    }
}

pub enum Event {
    Track(Option<Track>),
    Cover(Picture),
    /// The song's key and its words.
    Words(String, Vec<Word>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Previous,
    Toggle,
    Next,
}

pub fn start(events: Sender<Event>, commands: Receiver<Command>) {
    std::thread::spawn(move || {
        let _ = init_mta();
        loop {
            // Ends only on an error; a new session manager recovers from it.
            if let Err(error) = follow(&events, &commands) {
                eprintln!("media: {error}");
            }
            std::thread::sleep(POLL);
        }
    });
}

fn follow(events: &Sender<Event>, commands: &Receiver<Command>) -> Result<()> {
    let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()?.join()?;
    let latest: Arc<Mutex<Option<Track>>> = Default::default();
    let mut key = None;
    let mut cover: Option<Vec<u8>> = None;
    let mut checks = 0;
    loop {
        let session = pick_session(&manager);
        let mut thumbnail = None;
        let track = match &session {
            Some(session) => {
                let properties = session.TryGetMediaPropertiesAsync()?.join()?;
                thumbnail = properties.Thumbnail().ok();
                Some(read_track(session, &properties)?)
            }
            None => None,
        };
        if let Ok(mut latest) = latest.lock() {
            *latest = track.clone();
        }
        let _ = events.send(Event::Track(track.clone()));

        let now = track.as_ref().map(Track::key);
        if now != key {
            key = now;
            cover = None;
            checks = 0;
            if let Some(key) = key.clone() {
                let (events, latest) = (events.clone(), latest.clone());
                std::thread::spawn(move || load_words(key, &latest, &events));
            }
        }
        if let Some(thumbnail) = thumbnail.filter(|_| checks < COVER_CHECKS) {
            checks += 1;
            match read_cover(&thumbnail) {
                Ok(file) if !file.is_empty() && cover.as_ref() != Some(&file) => {
                    match Picture::decode(&file) {
                        Ok(picture) => drop(events.send(Event::Cover(picture))),
                        Err(error) => eprintln!("cover: {error}"),
                    }
                    cover = Some(file);
                }
                Ok(_) => {}
                Err(error) => eprintln!("cover: {error}"),
            }
        }
        if let (Ok(command), Some(session)) = (commands.recv_timeout(POLL), session) {
            match command {
                Command::Previous => session.TrySkipPreviousAsync()?.join()?,
                Command::Toggle => session.TryTogglePlayPauseAsync()?.join()?,
                Command::Next => session.TrySkipNextAsync()?.join()?,
            };
        }
    }
}

fn pick_session(manager: &GlobalSystemMediaTransportControlsSessionManager) -> Option<GlobalSystemMediaTransportControlsSession> {
    let is_spotify = |session: &GlobalSystemMediaTransportControlsSession| {
        session.SourceAppUserModelId().is_ok_and(|id| id.to_string_lossy().to_lowercase().contains("spotify"))
    };
    let spotify = manager.GetSessions().ok().and_then(|sessions| sessions.into_iter().find(is_spotify));
    spotify.or_else(|| manager.GetCurrentSession().ok())
}

fn read_track(
    session: &GlobalSystemMediaTransportControlsSession,
    properties: &GlobalSystemMediaTransportControlsSessionMediaProperties,
) -> Result<Track> {
    let timeline = session.GetTimelineProperties()?;
    let playing = session.GetPlaybackInfo()?.PlaybackStatus()? == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
    let seconds = |ticks: i64| ticks as f64 / 1e7;
    let mut position = seconds(timeline.Position()?.ticks());
    // Apps report the position only now and then, so advance it by its age.
    let updated = timeline.LastUpdatedTime()?;
    if playing && updated.year() > 2000 {
        position += seconds(windows_now() - updated.ticks());
    }
    let duration = seconds(timeline.EndTime()?.ticks());
    if duration > 0.0 {
        position = position.min(duration);
    }
    Ok(Track {
        title: properties.Title()?.to_string_lossy(),
        artist: properties.Artist()?.to_string_lossy(),
        duration,
        playing,
        position: position.max(0.0),
        at: Instant::now(),
    })
}

/// The current time in the unit and epoch WinRT uses.
fn windows_now() -> i64 {
    const UNIX_EPOCH: i64 = 116_444_736_000_000_000;
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    UNIX_EPOCH + (since.as_nanos() / 100) as i64
}

fn read_cover(thumbnail: &IRandomAccessStreamReference) -> Result<Vec<u8>> {
    let stream = thumbnail.OpenReadAsync()?.join()?;
    let size = stream.Size()? as u32;
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    let loaded = reader.LoadAsync(size)?.join()?;
    let mut file = vec![0; loaded as usize];
    reader.ReadBytes(&mut file)?;
    Ok(file)
}

fn load_words(key: String, latest: &Mutex<Option<Track>>, events: &Sender<Event>) {
    let _ = init_mta();
    // Players update the title before the duration, and the duration picks the right lyrics.
    std::thread::sleep(Duration::from_secs(1));
    for _ in 0..3 {
        let track = latest.lock().ok().and_then(|latest| latest.clone()).filter(|track| track.key() == key);
        let Some(track) = track else { return };
        match lyrics::fetch(&track.title, &track.artist, track.duration) {
            Ok(words) => return drop(events.send(Event::Words(key, words))),
            Err(error) => eprintln!("lyrics: {error}"),
        }
        std::thread::sleep(Duration::from_secs(3));
    }
}
