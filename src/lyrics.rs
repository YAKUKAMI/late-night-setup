//! Finds synced lyrics on lrclib.net and works out when each word is sung.
use serde_json::Value;
use windows::core::{Result, HSTRING};
use windows::Foundation::Uri;
use windows::Web::Http::HttpClient;
use windows::Win32::Globalization::{ubrk_close, ubrk_getRuleStatus, ubrk_next, ubrk_open, UBRK_WORD, UBRK_WORD_NONE_LIMIT, U_ZERO_ERROR};

const WORDS_PER_SCENE: usize = 10;
// Fitted against songs with real word times: singers fill about three quarters of a line's slot.
const PACE_PERCENTILE: f64 = 0.6;
const LINE_FILL: f64 = 0.75;
// Measured on two Thai songs: phrase times come about 0.4 s before the voice, and the words fill the whole phrase.
const PHRASE_DELAY: f64 = 0.4;
const PHRASE_FILL: f64 = 0.95;
const LAST_WORD_HOLD: f64 = 0.8;
const MAX_CHORUS_SHARE: f64 = 0.75;
const MAX_LENGTH_MISMATCH: f64 = 4.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    pub start: f64,
    pub end: f64,
    pub scene: usize,
    /// The last word of its line.
    pub big: bool,
    pub chorus: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Line {
    start: f64,
    end: Option<f64>,
    text: String,
    /// Pieces with real times. A piece ends in a space when its word is complete.
    pieces: Vec<(String, f64)>,
}

fn parse_stamp(stamp: &str) -> Option<f64> {
    let (minutes, seconds) = stamp.split_once(':')?;
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    if !digits(minutes) || !digits(seconds) {
        return None;
    }
    Some(minutes.parse::<u32>().ok()? as f64 * 60.0 + seconds.parse::<f64>().ok()?)
}

fn parse_lrc(lrc: &str) -> Vec<Line> {
    let mut lines = vec![];
    for row in lrc.lines() {
        let (mut stamps, mut text, mut rest) = (vec![], String::new(), row);
        while let Some((open, close)) = rest.find('[').and_then(|open| Some((open, open + rest[open..].find(']')?))) {
            text += &rest[..open];
            stamps.extend(parse_stamp(&rest[open + 1..close]));
            rest = &rest[close + 1..];
        }
        text += rest;
        lines.extend(stamps.into_iter().map(|start| Line { start, text: text.trim().into(), ..Default::default() }));
    }
    lines.sort_by(|a, b| a.start.total_cmp(&b.start));
    lines
}

/// Thai, Lao, Burmese, Khmer, Japanese and Chinese are written without spaces between words.
fn is_unspaced(c: char) -> bool {
    matches!(c, '\u{0E00}'..='\u{0EFF}' | '\u{1000}'..='\u{109F}' | '\u{1780}'..='\u{17FF}' | '\u{3040}'..='\u{30FF}' | '\u{3400}'..='\u{9FFF}')
}

/// Splits with the word breaker built into Windows. Punctuation stays with the word before it, an opening bracket with the one after.
fn split_unspaced(token: &str) -> Vec<String> {
    let units: Vec<u16> = token.encode_utf16().collect();
    let mut parts: Vec<String> = vec![];
    let mut status = U_ZERO_ERROR;
    unsafe {
        let breaker = ubrk_open(UBRK_WORD, windows::core::s!("th"), units.as_ptr(), units.len() as i32, &mut status);
        if status.0 > 0 || breaker.is_null() {
            return vec![token.into()];
        }
        let mut from = 0;
        loop {
            let to = ubrk_next(breaker);
            if to < 0 {
                break;
            }
            let part = String::from_utf16_lossy(&units[from..to as usize]);
            let is_word = ubrk_getRuleStatus(breaker) >= UBRK_WORD_NONE_LIMIT.0;
            match parts.last_mut() {
                Some(last) if !(is_word || part.starts_with(['(', '[', '（', '「'])) || !last.contains(char::is_alphanumeric) => *last += &part,
                _ => parts.push(part),
            }
            from = to as usize;
        }
        ubrk_close(breaker);
    }
    parts
}

/// The Thai mark ๆ means "sing the word before it again", so that word takes its place.
fn repeat_marked(parts: Vec<String>, before: &str) -> Vec<String> {
    let is_letter = |c: char| c.is_alphanumeric() || is_unspaced(c);
    let bare = |word: &str| word.trim_matches(|c| !is_letter(c)).to_string();
    let mut last = bare(before);
    let mut words = vec![];
    for part in parts {
        let marks = part.matches('ๆ').count();
        let word = part.replace('ๆ', "");
        if word.contains(is_letter) {
            last = bare(&word);
            words.push(word);
            words.extend(vec![last.clone(); marks]);
        } else if marks == 0 || last.is_empty() {
            words.push(part);
        } else {
            words.extend(vec![last.clone(); marks - 1]);
            words.push(last.clone() + &word);
        }
    }
    words
}

fn split_words(text: &str) -> Vec<String> {
    let parts = text
        .split_whitespace()
        .flat_map(|token| if token.contains(is_unspaced) { split_unspaced(token) } else { vec![token.into()] })
        .collect();
    repeat_marked(parts, "")
}

fn unquote(value: &str) -> String {
    if value.len() >= 2 && value.starts_with('\'') {
        return value[1..value.len() - 1].replace("''", "'");
    }
    if value.starts_with('"') {
        return serde_json::from_str(value).unwrap_or_default();
    }
    value.into()
}

/// Reads the "lines" of lrclib's lyricsfile. Only its fixed layout is supported, not YAML in general.
fn parse_word_sync(file: &str) -> Vec<Line> {
    let mut lines: Vec<Line> = vec![];
    let mut inside = false;
    for row in file.lines() {
        if let Some(text) = row.strip_prefix("- text: ") {
            lines.push(Line { text: unquote(text), ..Default::default() });
            inside = true;
            continue;
        }
        if !row.starts_with(' ') {
            inside &= row.is_empty();
            continue;
        }
        let Some(line) = lines.last_mut().filter(|_| inside) else { continue };
        let field = row.trim_start();
        let indent = row.len() - field.len();
        let Some((name, value)) = field.split_once(": ") else { continue };
        let seconds = || value.parse::<f64>().unwrap_or(0.0) / 1000.0;
        match (indent, name) {
            (_, "- text") => line.pieces.push((unquote(value), 0.0)),
            (4, "start_ms") => {
                if let Some(piece) = line.pieces.last_mut() {
                    piece.1 = seconds();
                }
            }
            (2, "start_ms") => line.start = seconds(),
            (2, "end_ms") => line.end = Some(seconds()),
            _ => {}
        }
    }
    lines
}

fn join_split_words(pieces: &[(String, f64)]) -> Vec<(String, f64)> {
    let mut words: Vec<(String, f64)> = vec![];
    let mut open = false;
    for (text, start) in pieces {
        match words.last_mut() {
            Some(last) if open && !text.contains(is_unspaced) => last.0 += text.trim_end(),
            _ => words.push((text.trim().into(), *start)),
        }
        open = !text.ends_with(char::is_whitespace);
    }
    words.retain(|(text, _)| !text.is_empty());
    words
}

fn spoken_length(text: &str) -> f64 {
    0.22 + 0.05 * text.encode_utf16().count().min(12) as f64
}

fn total_length(texts: &[String]) -> f64 {
    texts.iter().map(|text| spoken_length(text)).sum()
}

fn estimate_words(texts: &[String], start: f64, slot: f64, pace: f64, fill: f64) -> Vec<(String, f64)> {
    let scale = pace.min(slot / total_length(texts)) * fill;
    let mut at = start;
    texts
        .iter()
        .map(|text| {
            let word = (text.clone(), at);
            at += spoken_length(text) * scale;
            word
        })
        .collect()
}

/// Thai uploads often have one time for a whole phrase. Its first word keeps that time, the others are estimated.
fn split_phrases(timed: Vec<(String, f64)>, line_end: f64, pace: f64) -> Vec<(String, f64)> {
    let next = timed.iter().skip(1).map(|(_, start)| *start).chain([line_end]).collect::<Vec<_>>();
    let mut words: Vec<(String, f64)> = vec![];
    for ((text, start), next) in timed.iter().zip(next) {
        let texts = repeat_marked(split_words(text), words.last().map_or("", |(last, _)| last));
        words.extend(estimate_words(&texts, *start, (next - start).max(0.0), pace, PHRASE_FILL));
    }
    words
}

/// A chorus line comes back later in the song together with a neighbouring line.
fn find_chorus(texts: &[&str]) -> Vec<bool> {
    let keys: Vec<String> = texts
        .iter()
        .map(|text| {
            let plain: String = text.to_lowercase().chars().map(|c| if c.is_alphanumeric() || is_unspaced(c) { c } else { ' ' }).collect();
            plain.split_whitespace().collect::<Vec<_>>().join(" ")
        })
        .collect();
    let pairs: Vec<_> = keys.windows(2).collect();
    let comes_back = |i: usize| pairs.iter().filter(|pair| **pair == pairs[i]).count() > 1;
    let chorus: Vec<bool> =
        (0..keys.len()).map(|i| (i > 0 && comes_back(i - 1)) || (i < pairs.len() && comes_back(i))).collect();
    let share = chorus.iter().filter(|&&is| is).count() as f64 / chorus.len().max(1) as f64;
    if share > MAX_CHORUS_SHARE { vec![false; chorus.len()] } else { chorus }
}

/// Whether the pieces with a time are mostly Thai phrases of several words. Other languages were not measured.
fn has_thai_phrases(lines: &[Line]) -> bool {
    let pieces: Vec<_> = lines.iter().flat_map(|line| join_split_words(&line.pieces)).collect();
    pieces.iter().filter(|(text, _)| text.contains(|c| matches!(c, '\u{0E00}'..='\u{0E7F}')) && split_words(text).len() > 1).count() * 2 > pieces.len()
}

fn delay(lines: &[Line], by: f64) -> Vec<Line> {
    let mut lines = lines.to_vec();
    for line in &mut lines {
        line.start += by;
        line.end = line.end.map(|end| end + by);
        line.pieces.iter_mut().for_each(|(_, start)| *start += by);
    }
    lines
}

fn to_words(lines: &[Line], duration: f64) -> Vec<Word> {
    let lines = &delay(lines, if has_thai_phrases(lines) { PHRASE_DELAY } else { 0.0 });
    struct Row<'a> {
        line: &'a Line,
        next: f64,
        texts: Vec<String>,
    }
    let rows: Vec<Row> = lines
        .iter()
        .enumerate()
        .map(|(i, line)| Row {
            line,
            next: lines.get(i + 1).map_or(duration.max(line.start + 5.0), |next| next.start),
            texts: split_words(&line.text),
        })
        .filter(|row| !row.texts.is_empty())
        .collect();
    let mut paces: Vec<f64> = rows.iter().map(|row| (row.next - row.line.start) / total_length(&row.texts)).collect();
    paces.sort_by(f64::total_cmp);
    let Some(&pace) = paces.get((paces.len().saturating_sub(1) as f64 * PACE_PERCENTILE) as usize) else { return vec![] };

    let chorus = find_chorus(&rows.iter().map(|row| row.line.text.as_str()).collect::<Vec<_>>());
    let mut words: Vec<Word> = vec![];
    let (mut scene, mut in_scene) = (0, 0);
    for (row, chorus) in rows.iter().zip(chorus) {
        let line_end = row.line.end.map_or(row.next, |end| end.min(row.next));
        let mut timed = split_phrases(join_split_words(&row.line.pieces), line_end, pace);
        if timed.is_empty() {
            timed = estimate_words(&row.texts, row.line.start, row.next - row.line.start, pace, LINE_FILL);
        }
        if in_scene > 0 && in_scene + timed.len() > WORDS_PER_SCENE {
            scene += 1;
            in_scene = 0;
        }
        for (j, (text, start)) in timed.iter().enumerate() {
            if in_scene == WORDS_PER_SCENE {
                scene += 1;
                in_scene = 0;
            }
            let end = match timed.get(j + 1) {
                Some((_, next)) => *next,
                None => {
                    let sung_until = row.line.end.unwrap_or(0.0).max(start + spoken_length(text));
                    row.next.min(sung_until + LAST_WORD_HOLD).max(*start)
                }
            };
            words.push(Word { text: text.clone(), start: *start, end, scene, big: j + 1 == timed.len(), chorus });
            in_scene += 1;
        }
    }
    words
}

/// Compares line starts, which every kind of upload has.
fn same_timing(a: &[Line], b: &[Line]) -> bool {
    let close = a.iter().filter(|line| b.iter().any(|other| (other.start - line.start).abs() < 0.15)).count();
    close as f64 > a.len() as f64 * 0.6
}

fn pick_lyrics(results: &Value, duration: f64) -> Vec<Line> {
    struct Candidate {
        lines: Vec<Line>,
        late: bool,
        word_sync: bool,
        gap: f64,
    }
    let candidates: Vec<Candidate> = results
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|result| {
            let gap = (result["duration"].as_f64()? - duration).abs();
            let synced = result["syncedLyrics"].as_str().filter(|lrc| !lrc.is_empty() && gap <= MAX_LENGTH_MISMATCH)?;
            let word_sync = result["hasWordSync"].as_bool().unwrap_or(false);
            let lines = match result["lyricsfile"].as_str() {
                Some(file) if word_sync => parse_word_sync(file),
                _ => parse_lrc(synced),
            };
            // Some uploads have the whole song squeezed into its last part.
            let late = lines.iter().find(|line| !line.text.is_empty()).is_some_and(|first| first.start > duration * 0.4);
            Some(Candidate { lines, late, word_sync, gap })
        })
        .collect();
    let votes = |c: &Candidate| candidates.iter().filter(|other| same_timing(&c.lines, &other.lines)).count();
    candidates
        .iter()
        .min_by(|a, b| {
            a.late
                .cmp(&b.late)
                .then(b.word_sync.cmp(&a.word_sync))
                .then_with(|| votes(b).cmp(&votes(a)))
                .then(a.gap.total_cmp(&b.gap))
        })
        .map_or(vec![], |best| best.lines.clone())
}

/// Drops release suffixes such as " - Remastered" and "(feat. Someone)".
fn clean_title(title: &str) -> String {
    let mut clean = title.to_string();
    if let Some(dash) = title.match_indices('-').map(|(i, _)| i).find(|&i| {
        title[..i].ends_with(char::is_whitespace) && title[i + 1..].starts_with(char::is_whitespace)
    }) {
        clean.truncate(dash);
    }
    let guest = clean.char_indices().filter(|(_, c)| matches!(c, '(' | '[')).map(|(i, _)| i).find(|&i| {
        let word: String = clean[i + 1..].chars().take_while(|c| c.is_alphanumeric()).collect();
        matches!(word.to_lowercase().as_str(), "feat" | "ft" | "with")
    });
    if let Some((open, close)) = guest.and_then(|open| Some((open, open + clean[open..].find([')', ']'])?))) {
        clean = format!("{}{}", clean[..open].trim_end(), &clean[close + 1..]);
    }
    let clean = clean.trim();
    if clean.is_empty() { title.into() } else { clean.into() }
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

/// Without the artist only the title and the length tell songs apart, so both must match closely.
fn same_song(results: &Value, title: &str, duration: f64) -> Vec<Value> {
    let same = |other: &str| clean_title(other).to_lowercase() == clean_title(title).to_lowercase();
    results
        .as_array()
        .into_iter()
        .flatten()
        .filter(|result| result["trackName"].as_str().is_some_and(same))
        .filter(|result| result["duration"].as_f64().is_some_and(|length| (length - duration).abs() <= 2.0))
        .cloned()
        .collect()
}

fn search(query: &str) -> Result<Value> {
    let url = format!("https://lrclib.net/api/search?{query}");
    let response = HttpClient::new()?.GetAsync(&Uri::CreateUri(&HSTRING::from(url))?)?.join()?.EnsureSuccessStatusCode()?;
    let body = response.Content()?.ReadAsStringAsync()?.join()?.to_string_lossy();
    Ok(serde_json::from_str(&body).unwrap_or(Value::Null))
}

/// Blocks until lrclib answers. An error is worth another try; an empty list means there are no lyrics.
pub fn fetch(title: &str, artist: &str, duration: f64) -> Result<Vec<Word>> {
    let artist = artist.split([',', ';']).next().unwrap_or("").trim();
    let by_title = format!("track_name={}", encode(&clean_title(title)));
    let mut lines = pick_lyrics(&search(&format!("{by_title}&artist_name={}", encode(artist)))?, duration);
    // Spotify translates artist names (โบกี้ไลอ้อน), but lrclib mostly has the original (BOWKYLION).
    if lines.is_empty() && artist.contains(is_unspaced) {
        lines = pick_lyrics(&same_song(&search(&by_title)?, title, duration).into(), duration);
    }
    Ok(to_words(&lines, duration))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn line(start: f64, text: &str) -> Line {
        Line { start, text: text.into(), ..Default::default() }
    }

    fn texts(words: &[Word]) -> Vec<&str> {
        words.iter().map(|word| word.text.as_str()).collect()
    }

    #[test]
    fn lrc_sorts_lines_expands_repeated_stamps_and_skips_metadata() {
        let lines = parse_lrc("[ar:Someone]\n[00:10.50] second\n[00:01.00][01:02.25] hook\nno stamp");
        assert_eq!(lines, [line(1.0, "hook"), line(10.5, "second"), line(62.25, "hook")]);
    }

    #[test]
    fn words_stay_in_order_and_inside_their_own_line() {
        let words = to_words(&[line(10.0, "one two three"), line(11.0, "next")], 60.0);
        assert_eq!(texts(&words), ["one", "two", "three", "next"]);
        assert_eq!(words[0].start, 10.0);
        assert!(words.windows(2).all(|pair| pair[1].start >= pair[0].end - 1e-9));
        assert!(words[2].end <= 11.0 + 1e-9);
    }

    #[test]
    fn a_line_before_a_long_gap_is_not_stretched_over_the_gap() {
        let lines: Vec<Line> = [0.0, 2.0, 4.0, 6.0, 36.0, 38.0].map(|start| line(start, "short line")).into();
        let before_gap = &to_words(&lines, 40.0)[7];
        assert!(before_gap.start < 8.0 && before_gap.end < 9.0);
    }

    #[test]
    fn an_empty_line_ends_the_line_before_it() {
        let words = to_words(&[line(0.0, "a b c d"), line(1.0, ""), line(9.0, "x")], 20.0);
        assert!(words[3].end <= 1.0 + 1e-9);
    }

    #[test]
    fn thai_text_is_split_into_words_without_losing_characters() {
        let words = to_words(&[line(0.0, "ฉันรักเธอ มากมาย")], 20.0);
        assert!(words.len() >= 4, "{:?}", texts(&words));
        assert_eq!(texts(&words).concat(), "ฉันรักเธอมากมาย");
    }

    #[test]
    fn scenes_hold_at_most_ten_words_and_never_go_backwards() {
        let mut lines: Vec<Line> = [0.0, 5.0, 10.0, 15.0].map(|start| line(start, "a b c d e f")).into();
        lines.push(line(20.0, &"w ".repeat(23)));
        let words = to_words(&lines, 40.0);
        assert!(words.windows(2).all(|pair| (pair[0].scene..=pair[0].scene + 1).contains(&pair[1].scene)));
        for scene in 0..=words.last().unwrap().scene {
            assert!((1..=10).contains(&words.iter().filter(|word| word.scene == scene).count()));
        }
    }

    #[test]
    fn the_synced_result_nearest_in_length_is_picked_or_nothing() {
        let results = json!([
            { "duration": 200, "syncedLyrics": null },
            { "duration": 212, "syncedLyrics": "[00:01.00] far" },
            { "duration": 201, "syncedLyrics": "[00:01.00] near" },
        ]);
        assert_eq!(pick_lyrics(&results, 200.4)[0].text, "near");
        assert!(pick_lyrics(&results, 150.0).is_empty());
        assert!(pick_lyrics(&json!([]), 200.0).is_empty());
        assert!(pick_lyrics(&json!({ "message": "slow down" }), 200.0).is_empty());
    }

    #[test]
    fn titles_lose_release_suffixes_but_keep_real_brackets() {
        assert_eq!(clean_title("Sunflower - Spider-Man: Into the Spider-Verse"), "Sunflower");
        assert_eq!(clean_title("Song (feat. Someone)"), "Song");
        assert_eq!(clean_title("Song [With Someone] Live"), "Song Live");
        assert_eq!(clean_title("(I Can’t Get No) Satisfaction"), "(I Can’t Get No) Satisfaction");
    }

    #[test]
    fn the_last_word_of_a_line_is_big_and_held_without_passing_the_next_line() {
        let roomy = to_words(&[line(0.0, "take a cruise"), line(10.0, "x")], 20.0);
        assert_eq!(roomy[..3].iter().map(|word| word.big).collect::<Vec<_>>(), [false, false, true]);
        assert!(roomy[2].end - roomy[2].start > 1.0);
        let tight = to_words(&[line(0.0, "take a cruise"), line(1.0, "x")], 20.0);
        assert!(tight[2].end <= 1.0 + 1e-9);
    }

    #[test]
    fn lyrics_bunched_at_the_end_are_used_only_when_there_is_nothing_else() {
        let bunched = json!({ "duration": 198, "syncedLyrics": "[02:18.59] first\n[03:16.46] last" });
        let good = json!({ "duration": 197, "syncedLyrics": "[00:09.51] first\n[02:47.05] last" });
        assert_eq!(pick_lyrics(&json!([bunched, good]), 198.082)[0].start, 9.51);
        assert_eq!(pick_lyrics(&json!([bunched]), 198.082)[0].start, 138.59);
    }

    const WORD_SYNC: &str = "version: '1.0'
metadata:
  title: Song
lines:
- text: Why don't you
  start_ms: 7300
  end_ms: 10783
  words:
  - text: 'Why '
    start_ms: 7300
  - text: 'don''t '
    start_ms: 8043
  - text: \"yo\"
    start_ms: 9737
  - text: u
    start_ms: 10000
- text: next
  start_ms: 12000
  end_ms: 12500
plain: |-
  Why don't you
";

    #[test]
    fn real_word_times_are_used_as_given_and_split_words_are_joined() {
        let words = to_words(&parse_word_sync(WORD_SYNC), 30.0);
        let given: Vec<_> = words.iter().map(|word| (word.text.as_str(), word.start)).collect();
        assert_eq!(given, [("Why", 7.3), ("don't", 8.043), ("you", 9.737), ("next", 12.0)]);
        assert_eq!(words[0].end, 8.043);
        assert!(words[2].end > 10.783 && words[2].end <= 12.0);
    }

    #[test]
    fn thai_phrases_with_one_time_are_shown_word_by_word() {
        let phrases = Line {
            text: "คืนนี้คงหนาว กว่าคืนไหน".into(),
            start: 10.0,
            end: Some(16.0),
            pieces: vec![("คืนนี้คงหนาว ".into(), 10.0), ("กว่าคืนไหน".into(), 13.0)],
        };
        let words = to_words(&[phrases], 20.0);
        let texts: Vec<_> = words.iter().map(|word| word.text.clone()).collect();
        assert_eq!(texts, split_words("คืนนี้คงหนาว กว่าคืนไหน"));
        // Such uploads run ahead of the singing.
        assert_eq!(words[0].start, 10.4);
        let second = split_words("คืนนี้คงหนาว").len();
        assert_eq!(words[second].start, 13.4);
        // The last word of a phrase comes near its end, not after three quarters of it.
        assert!((12.4..13.4).contains(&words[second - 1].start), "{}", words[second - 1].start);
        assert!(words.windows(2).all(|pair| pair[0].start < pair[1].start));
        assert!(words.last().unwrap().start < 16.0);
    }

    #[test]
    fn an_opening_bracket_stays_with_the_thai_word_after_it() {
        assert_eq!(split_words("(ในคืน)"), ["(ใน", "คืน)"]);
        assert_eq!(split_words("มา(ในคืน)"), ["มา", "(ใน", "คืน)"]);
    }

    #[test]
    fn only_thai_phrases_are_delayed() {
        let phrase = |text: &str| Line { text: text.into(), start: 10.0, end: Some(14.0), pieces: vec![(text.into(), 10.0)] };
        for text in ["古びた思い出の", "月亮代表我的心"] {
            let words = to_words(&[phrase(text)], 20.0);
            assert!(words.len() > 1);
            assert_eq!(words[0].start, 10.0, "{text}");
        }
        assert_eq!(to_words(&[phrase("คืนนี้คงหนาว")], 20.0)[0].start, 10.4);
    }

    #[test]
    fn the_thai_repeat_mark_becomes_the_word_sung_again() {
        assert_eq!(split_words("ไหน ๆ"), ["ไหน", "ไหน"]);
        assert_eq!(split_words("จริงๆ นะ"), ["จริง", "จริง", "นะ"]);
        assert_eq!(split_words("มาก)ๆๆ"), ["มาก)", "มาก", "มาก"]);
        assert_eq!(split_words("ๆ"), ["ๆ"]);
        assert_eq!(split_words("(มาก ๆ)"), ["(มาก", "มาก)"]);
        assert_eq!(repeat_marked(vec!["ๆ".into()], "มาก)"), ["มาก"]);
        let line = Line {
            text: "แค่ผ่าน ๆ ไป".into(),
            start: 25.0,
            end: Some(29.0),
            pieces: vec![("แค่ผ่าน ".into(), 25.0), ("ๆ ".into(), 27.0), ("ไป".into(), 28.0)],
        };
        let words = to_words(&[line], 40.0);
        let texts: Vec<_> = words.iter().map(|word| word.text.as_str()).collect();
        assert_eq!(texts, ["แค่", "ผ่าน", "ผ่าน", "ไป"]);
        assert_eq!((words[2].start, words[3].start), (27.0, 28.0)); // One phrase in three: not a phrase upload.
    }

    #[test]
    fn real_word_times_win_over_a_closer_length() {
        let results = json!([
            { "duration": 200, "syncedLyrics": "[00:07.30] plain" },
            { "duration": 201, "syncedLyrics": "[00:07.30] x", "hasWordSync": true, "lyricsfile": WORD_SYNC },
        ]);
        assert_eq!(pick_lyrics(&results, 200.0)[0].text, "Why don't you");
    }

    #[test]
    fn estimated_words_follow_the_pace_of_a_slow_song() {
        let slow: Vec<Line> = [0.0, 8.0, 16.0, 24.0].map(|start| line(start, "one two three four")).into();
        assert!(to_words(&slow, 32.0)[3].start > 3.5);
    }

    #[test]
    fn among_timings_that_disagree_the_one_most_uploads_share_wins() {
        let at = |time: &str, duration: u32| json!({ "duration": duration, "syncedLyrics": format!("[{time}] words here") });
        let results = json!([at("00:09.10", 198), at("00:09.78", 199), at("00:09.80", 199), at("00:09.75", 197)]);
        assert!((pick_lyrics(&results, 198.0)[0].start - 9.78).abs() < 0.05);
    }

    #[test]
    fn the_chorus_is_the_group_of_lines_that_comes_back() {
        let song = ["verse one", "more verse", "sing it loud", "sing it proud", "verse two", "other words", "Sing it, loud!", "sing it proud", "the end"];
        assert_eq!(find_chorus(&song), [false, false, true, true, false, false, true, true, false]);
    }

    #[test]
    fn a_song_that_repeats_itself_throughout_has_no_chorus() {
        assert!(find_chorus(&["a a", "b b"].repeat(6)).iter().all(|is| !is));
    }

    #[test]
    fn a_search_without_the_artist_keeps_only_the_same_title_and_length() {
        let song = |name: &str, duration: f64| json!({ "trackName": name, "duration": duration, "syncedLyrics": "[00:01.00] x" });
        let results = json!([song("ฝนตกไหม", 261.0), song("ฝนตกไหม", 236.0), song("ฝนตกไหม นะ", 261.0), song("ฝนตกไหม (feat. A)", 260.0)]);
        let lengths: Vec<_> = same_song(&results, "ฝนตกไหม", 260.6).iter().map(|song| song["duration"].as_f64().unwrap()).collect();
        assert_eq!(lengths, [261.0, 260.0]);
    }

    #[test]
    fn search_text_is_escaped() {
        assert_eq!(encode("Don’t & go"), "Don%E2%80%99t%20%26%20go");
    }
}
