//! Remembers how much later the user wants the words of each song.
use serde_json::{Map, Value};
use std::path::PathBuf;

pub struct Shifts {
    file: PathBuf,
}

impl Shifts {
    /// Version 1 kept its shifts in the same file.
    pub fn new() -> Self {
        let folder = PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("late-night-setup");
        Self { file: folder.join("lyric-shifts.json") }
    }

    fn read(&self) -> Map<String, Value> {
        std::fs::read(&self.file).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
    }

    pub fn get(&self, song: &str) -> f64 {
        self.read().get(song).and_then(Value::as_f64).unwrap_or(0.0)
    }

    /// Moves a song's words and returns their new shift.
    pub fn change(&self, song: &str, step: f64) -> f64 {
        let mut shifts = self.read();
        let shift = ((shifts.get(song).and_then(Value::as_f64).unwrap_or(0.0) + step) * 10.0).round() / 10.0;
        shifts.insert(song.into(), shift.into());
        let folder = self.file.parent().map_or(Ok(()), std::fs::create_dir_all);
        if let Err(error) = folder.and_then(|()| std::fs::write(&self.file, Value::Object(shifts).to_string())) {
            eprintln!("lyric shifts: {error}");
        }
        shift
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_song_keeps_its_own_shift_and_those_of_version_1_are_read() {
        let folder = std::env::temp_dir().join(format!("late-night-shifts-{}", std::process::id()));
        let shifts = Shifts { file: folder.join("lyric-shifts.json") };
        assert_eq!(shifts.get("a|b"), 0.0);
        assert_eq!(shifts.change("a|b", 0.1), 0.1);
        assert_eq!(shifts.change("a|b", 0.1), 0.2);
        assert_eq!(shifts.change("a|b", 0.1), 0.3);
        std::fs::write(&shifts.file, r#"{"ศิลปิน|เพลง":-0.4,"a|b":1}"#).unwrap();
        assert_eq!(shifts.change("ศิลปิน|เพลง", -0.1), -0.5);
        assert_eq!(shifts.get("a|b"), 1.0);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
