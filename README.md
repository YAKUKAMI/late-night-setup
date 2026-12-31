# Late Night Setup

A music-reactive desktop for Windows. While Spotify plays, the words appear on your desktop as they are sung, a light runs around the edge of the screen, snow falls, and the background takes the colours of the album cover. Everything stays behind your windows, so it never covers what you are working on.

![The app on a desktop: sung words joined like a constellation, snow, sound bars, and the song's cover and title](docs/screenshot.png)

*Demo image with a made-up song. The app shows whatever you are playing.*

> **Version 2 is written in Rust.** It replaces the Electron version and does the same things with far less of your computer. To get it, see [Install](#install). If you have version 1, see [Update](#update).

| While a song plays | Version 1 (Electron) | Version 2 (Rust) |
| --- | --- | --- |
| Graphics card | 10 to 23% | About 1% |
| Processor | About 14% | About 0.5% |
| Memory | About 840 MB | About 75 MB |
| Download | About 160 MB | 0.4 MB |

*Measured on one PC: RTX 3050, 12-thread processor, 1920×1080 at 75 Hz. Version 2 also stops drawing while music is paused or windows cover the screen.*

## Contents

- [What it does](#what-it-does)
- [Requirements](#requirements)
- [Install](#install)
- [Use](#use)
- [Start with Windows](#start-with-windows)
- [Update](#update)
- [Uninstall](#uninstall)
- [Troubleshooting](#troubleshooting)
- [Privacy](#privacy)
- [Known limits](#known-limits)
- [Run or build from source](#run-or-build-from-source)

## What it does

- **Sung words.** Each word appears as it is sung, joined to the last one like a constellation. The last word of a line is larger, and held notes keep growing.
- **Edge light.** A band of light travels around the whole screen and pulses with the words. Between lines it follows the bass.
- **Snow and aurora.** Snow falls behind the words. When the bass drops back in after a quiet part, it is blown outwards.
- **Chorus.** Colours widen and words grow while the chorus plays.
- **Background.** The cover's colour, live sound bars, and the cover, title and artist sit behind your desktop icons.
- **New song card.** Each new song opens with its cover.
- **Full-screen player.** Large cover art, a clock and playback controls.

## Requirements

| | |
| --- | --- |
| System | 64-bit (x64) Windows 11. Built and tested on build 26300 only; other versions are untested. |
| Player | The Spotify desktop app. If Spotify is not running, the app follows whichever player Windows shows in its media controls. |
| Graphics | A graphics card or chip that supports Direct3D 11 |
| Disk space | Less than 1 MB |
| Memory | About 75 MB while running |
| Internet | Needed to fetch lyrics. Without it, everything except the words still works. |

You do not need Spotify Premium, a Spotify login or an API key.

## Install

1. Open the [latest release](https://github.com/YAKUKAMI/late-night-setup/releases/latest).
2. Under **Assets**, download `Late-Night-Setup-<version>-win-x64.zip`. The two "Source code" files are not the app.
3. Right-click the zip, choose **Extract All**, and pick a permanent place, such as `C:\Apps`. Do not run the app from inside the zip.
4. Open the extracted `Late Night Setup` folder and double-click `Late Night Setup.exe`.

There is no installer, and administrator rights are not needed. You do not need to install Rust.

### If Windows shows a warning

The app is not code-signed, so Windows SmartScreen may say "Windows protected your PC". Download it only from this repository's releases page. To check that the file arrived intact, run this in PowerShell from your download folder and compare the result with the SHA256 value in the release notes:

```powershell
Get-FileHash .\Late-Night-Setup-*-win-x64.zip -Algorithm SHA256
```

If they match and you trust the source, choose **More info**, then **Run anyway**. If you would rather not run an unsigned program, [run it from source](#run-or-build-from-source).

## Use

1. Start the app. It has no main window. Look for a pink square outline in the system tray, next to the clock. It may be behind the `^` arrow.
2. Play a song in Spotify.
3. Show your desktop with `Win+D`. The words appear when the singing starts.

Right-click the tray icon to turn parts on or off, or to quit.

### Shortcuts

These work from any app.

| Shortcut | Action |
| --- | --- |
| `Ctrl+Alt+P` | Open or close the full-screen player. In it, `Esc` closes it, `Space` plays or pauses, and the left and right arrows change the song. |
| `Ctrl+Alt+E` | Edge light, snow and aurora on or off |
| `Ctrl+Alt+L` | Words on or off |
| `Ctrl+Alt+B` | Background on or off. Off shows your normal wallpaper. |
| `Ctrl+Alt+[` | Show the words 0.1 seconds earlier |
| `Ctrl+Alt+]` | Show the words 0.1 seconds later |

### Match the words to the singing

If the words appear before they are sung, press `Ctrl+Alt+]`. If they appear after, press `Ctrl+Alt+[`. Each press moves them by 0.1 seconds and shows the total near the bottom of the screen. The app remembers the setting for each song.

### Use your own wallpaper

Press `Ctrl+Alt+B` to hide the app's background. The words, light and snow then play over your own wallpaper, including an animated one from Wallpaper Engine. The background is on again the next time the app starts.

## Start with Windows

1. Right-click `Late Night Setup.exe` and choose **Show more options**, then **Create shortcut**.
2. Press `Win+R`, type `shell:startup` and press Enter.
3. Move the shortcut into the folder that opens.

To stop it, delete the shortcut. If you move the app's folder later, make a new shortcut.

## Update

These steps also take you from version 1 to version 2.

1. Quit the app from its tray icon.
2. Delete the old `Late Night Setup` folder.
3. Extract the new release to the same place.

Your saved word timings are kept, including those from version 1, because they are stored elsewhere. A startup shortcut keeps working if the folder is in the same place.

## Uninstall

1. Quit the app from its tray icon.
2. Delete the `Late Night Setup` folder and the startup shortcut, if you made one.
3. To remove saved word timings too, delete `%APPDATA%\late-night-setup`.

## Troubleshooting

**Nothing appears.**
Check that the tray icon is there and that music is playing. The effects stop while music is paused, and while windows cover nearly the whole screen. They are also behind your windows, so press `Win+D`.

**The light works, but there are no words.**
Not every song has synced lyrics on lrclib.net. Try a well-known song. If that works, the first song has no lyrics there. Also check that **Lyrics** is ticked in the tray menu.

**The words are out of time.**
Use `Ctrl+Alt+[` and `Ctrl+Alt+]`. If only some words are off, the song probably has no word times, so the app estimates them. See [Known limits](#known-limits).

**The sound bars do not move.**
The app listens to your default Windows output device. Check that Spotify plays through it.

**A shortcut does nothing.**
Another program may already use it. The tray menu has the same actions.

**The background covers the desktop icons or looks wrong.**
Press `Ctrl+Alt+B` to turn it off. The desktop is built differently in other Windows versions, and those are untested.

## Privacy

- The title and artist of each song are sent to [lrclib.net](https://lrclib.net) to find lyrics. Nothing else is sent.
- The app listens to your computer's sound output to drive the effects. The sound is processed in memory and is never saved or sent. The microphone is not used and the screen is not recorded.
- Word timings you adjust are saved on your computer with the song's title and artist, in `%APPDATA%\late-night-setup\lyric-shifts.json`.

## Known limits

- Many songs have real word times. For the rest, the app estimates them from line times. Estimates are typically off by 0.2 to 0.5 seconds, and sometimes by more than a second.
- A chorus is recognised by lines that repeat, so a song that repeats almost everything has none.
- The app uses the main screen only.
- White snow is harder to see on a very light wallpaper.

## Run or build from source

You need [Rust](https://rustup.rs) and [Git](https://git-scm.com). Rust's installer also offers the Microsoft C++ build tools it needs. The released program was built with the `x86_64-pc-windows-gnu` toolchain.

```powershell
git clone https://github.com/YAKUKAMI/late-night-setup.git
cd late-night-setup
cargo run --release
```

| Command | What it does |
| --- | --- |
| `cargo test` | Tests the lyric timing, bass drops, sound analysis and drawing. It also saves test pictures as raw pixels in `target`. |
| `powershell -ExecutionPolicy Bypass -File scripts/package.ps1` | Builds the release zip in `dist` |

### How it is put together

| File | Role |
| --- | --- |
| `src/main.rs` | The main loop: what is drawn, and when |
| `src/desktop.rs` | Keeps the windows on the desktop layer and notices when apps cover them |
| `src/media.rs` | Reads the current song and its cover from Windows |
| `src/audio.rs`, `src/drops.rs` | Listen to the sound output and detect bass drops |
| `src/lyrics.rs` | Finds lyrics, picks the best match and works out word times |
| `src/overlay.rs` | Words, edge light, snow, aurora and drops |
| `src/backdrop.rs` | The background behind the icons |
| `src/player.rs` | The full-screen player |
| `src/gpu.rs`, `src/shaders.hlsl`, `src/picture.rs` | Drawing with Direct3D 11, text and covers |
| `src/tray.rs`, `src/shifts.rs` | Tray menu, shortcuts and saved timings |

## Credits

Lyrics come from [LRCLIB](https://lrclib.net). The app is written in [Rust](https://www.rust-lang.org) with [windows-rs](https://github.com/microsoft/windows-rs) and [Serde JSON](https://github.com/serde-rs/json). It is not affiliated with Spotify.

## License

[MIT](LICENSE). The libraries it uses and the lyrics from LRCLIB are covered by their own terms. The release includes the libraries' licenses.
