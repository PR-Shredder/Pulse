//! Lyrics: lrclib lookups (server.js fetchLyricsDirect) and LRC parsing (app.js loadLyrics,
//! lyrics-sources.js parseEnhancedLrcWords).
use std::sync::LazyLock;

use pulse_core::lyrics_match::{self, LyricsQuery};
use regex::Regex;
use serde::Serialize;
use serde_json::Value;

use crate::http::Net;

const LRCLIB_UA: &str = "Pulse";
static LRC_LINE: LazyLock<Regex> =
    LazyLock::new(|| pulse_core::js::re(r"\[(\d+):(\d+(\.\d+)?)\](.*)"));
static WORD_TAG: LazyLock<Regex> = LazyLock::new(|| pulse_core::js::re(r"<(\d+):(\d+(?:\.\d+)?)>"));
static NO_PUNCT: LazyLock<Regex> = LazyLock::new(|| Regex::new("[,&]").expect("literal"));

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Word {
    pub text: String,
    pub start: f64,
    pub end: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Line {
    /// Seconds; -1 for an unsynced line.
    pub time: f64,
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub words: Option<Vec<Word>>,
}

/// "<00:12.34>word <00:12.80>word" inside an LRC line -> words, or `None` without word tags.
pub fn parse_enhanced_words(line: &str, line_end: f64) -> Option<Vec<Word>> {
    let tags: Vec<(f64, usize, usize)> = WORD_TAG
        .captures_iter(line)
        .map(|c| {
            let m = c.get(0).map_or(0..0, |m| m.range());
            let t = pulse_core::js::parse_int(&c[1]) * 60.0 + c[2].parse::<f64>().unwrap_or(0.0);
            (t, m.start, m.end)
        })
        .collect();
    let mut words: Vec<Word> = Vec::new();
    for (i, &(time, _, to)) in tags.iter().enumerate() {
        let next = tags.get(i + 1);
        let raw = &line[to..next.map_or(line.len(), |n| n.1)];
        let end = next.map_or(
            if line_end > time {
                line_end
            } else {
                time + 0.5
            },
            |n| n.0,
        );
        // each word keeps the space after it: the words are drawn side by side
        for part in raw.split_inclusive(pulse_core::js::is_ws) {
            let text = pulse_core::js::trim(part);
            if text.is_empty() {
                if let Some(w) = words.last_mut().filter(|w| !w.text.ends_with(' ')) {
                    w.text.push(' ');
                }
                continue;
            }
            let space = if text.len() < part.len() { " " } else { "" };
            // a word timed by syllable stays one word, so it can't be broken over two lines
            // (scripts written without spaces keep their pieces)
            let letter = |c: Option<char>| c.is_some_and(|c| c.is_alphabetic() && c < '\u{2E80}');
            match words.last_mut() {
                Some(w) if letter(w.text.chars().last()) && letter(text.chars().next()) => {
                    w.text.push_str(text);
                    w.text.push_str(space);
                    w.end = end;
                }
                _ => words.push(Word {
                    text: format!("{text}{space}"),
                    start: time,
                    end,
                }),
            }
        }
    }
    if let Some(w) = words.last_mut() {
        w.text.truncate(w.text.trim_end().len());
    }
    (!words.is_empty()).then_some(words)
}

/// LRC (or plain) lyrics text -> lines; synced lines carry their time, plain ones -1.
pub fn parse_lrc(raw: &str) -> Vec<Line> {
    let mut out = Vec::new();
    for line in raw.split('\n') {
        if let Some(m) = LRC_LINE.captures(line) {
            let time = pulse_core::js::parse_int(&m[1]) * 60.0 + m[2].parse::<f64>().unwrap_or(0.0);
            let body = pulse_core::js::trim(&m[4]);
            let words = if body.contains('<') {
                parse_enhanced_words(body, time + 4.0)
            } else {
                None
            };
            let text = if words.is_some() {
                let t = pulse_core::js::re(r"<\d+:\d+(?:\.\d+)?>")
                    .replace_all(body, "")
                    .into_owned();
                pulse_core::js::trim(&pulse_core::js::collapse_ws(&t)).to_string()
            } else {
                body.to_string()
            };
            if !text.is_empty() {
                out.push(Line { time, text, words });
            }
        } else if !pulse_core::js::trim(line).is_empty() {
            out.push(Line {
                time: -1.0,
                text: pulse_core::js::trim(line).to_string(),
                words: None,
            });
        }
    }
    out
}

/// A line as LRC text, with its word times when it has them.
pub fn to_lrc(line: &Line) -> String {
    let at = |t: f64| format!("{}:{:06.3}", (t / 60.0).floor(), t % 60.0);
    let body = match &line.words {
        Some(w) if !w.is_empty() => {
            let words: String = w.iter().map(|w| format!("<{}>{}", at(w.start), w.text)).collect();
            format!("{words}<{}>", at(w[w.len() - 1].end))
        }
        _ => line.text.clone(),
    };
    if line.time >= 0.0 { format!("[{}]{body}", at(line.time)) } else { body }
}

/// lrclib's "lyricsfile" (YAML) -> LRC text with word times; `None` when it has no word times.
fn from_lyricsfile(yaml: &str) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct File {
        lines: Vec<FileLine>,
    }
    #[derive(serde::Deserialize)]
    struct FileLine {
        text: String,
        start_ms: f64,
        end_ms: Option<f64>,
        #[serde(default)]
        words: Vec<FileWord>,
    }
    #[derive(serde::Deserialize)]
    struct FileWord {
        text: String,
        start_ms: f64,
    }
    let file: File = serde_yaml_ng::from_str(yaml).ok()?;
    if file.lines.iter().all(|l| l.words.is_empty()) {
        return None;
    }
    let lines: Vec<String> = file
        .lines
        .into_iter()
        .filter(|l| !l.text.trim().is_empty())
        .map(|l| {
            let last = l.words.last().map_or(0.0, |w| w.start_ms + 500.0);
            let ends: Vec<f64> =
                l.words.iter().skip(1).map(|w| w.start_ms).chain([l.end_ms.unwrap_or(last)]).collect();
            let words: Vec<Word> = l
                .words
                .into_iter()
                .zip(ends)
                .map(|(w, end)| Word { text: w.text, start: w.start_ms / 1000.0, end: end / 1000.0 })
                .collect();
            to_lrc(&Line { time: l.start_ms / 1000.0, text: l.text, words: Some(words) })
        })
        .collect();
    Some(lines.join("\n"))
}

/// The line playing at `t` seconds (the last synced line at or before it).
pub fn current_line(lines: &[Line], t: f64) -> Option<usize> {
    lines.iter().rposition(|l| l.time >= 0.0 && l.time <= t)
}

async fn lrclib(net: &Net, path_and_query: &str) -> Option<Value> {
    let r = net
        .client
        .get(format!("https://lrclib.net{path_and_query}"))
        .header("User-Agent", LRCLIB_UA)
        .timeout(std::time::Duration::from_secs(5))
        .send()
        .await
        .ok()?;
    if r.status().as_u16() != 200 {
        return None;
    }
    r.json().await.ok()
}

fn query(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .filter(|(_, v)| !v.is_empty())
        .map(|(k, v)| {
            format!(
                "{k}={}",
                url::form_urlencoded::byte_serialize(v.as_bytes())
                    .collect::<String>()
                    .replace('+', "%20")
            )
        })
        .collect::<Vec<_>>()
        .join("&")
}

/// Lyrics with word times when lrclib has them for a recording of this length, else synced by line, else plain ones: exact lookups first (with the length when
/// known), then searches where only a real match counts.
pub async fn fetch(net: &Net, title: &str, artist: &str, duration: f64) -> Option<String> {
    let want: LyricsQuery = lyrics_match::parse_for_lyrics(title, artist);
    let t0 = want.titles.first()?.clone();
    let t1 = want.titles.get(1).cloned().unwrap_or_default();
    let a0 = want.artists.first().cloned().unwrap_or_default();
    let a1 = want.artists.get(1).cloned().unwrap_or_default();
    let dur = if duration > 0.0 {
        pulse_core::js::round(duration)
    } else {
        0.0
    };
    let d = if dur > 0.0 {
        pulse_core::js::num_to_string(dur)
    } else {
        String::new()
    };
    let tries = [
        (&t0, &a0, d.as_str()),
        (&t0, &a0, ""),
        (&t0, &a1, ""),
        (&t1, &a0, ""),
    ];
    let tries: Vec<_> = tries
        .iter()
        .enumerate()
        .filter(|(i, (t, a, _))| !t.is_empty() && !a.is_empty() && (*i != 1 || dur > 0.0))
        .map(|(_, x)| *x)
        .collect();
    let exact = futures::future::join_all(tries.iter().map(|(t, a, d)| {
        let q = query(&[("track_name", t), ("artist_name", a), ("duration", d)]);
        async move { lrclib(net, &format!("/api/get?{q}")).await }
    }))
    .await;
    let mut plain: Option<String> = None;
    let text = |v: &Value, k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let fits = |v: &Value| {
        let d = v.get("duration").and_then(Value::as_f64).unwrap_or(0.0);
        dur == 0.0 || (d - dur).abs() <= 2.0
    };
    let by_word = |v: &Value| text(v, "lyricsfile").filter(|_| fits(v)).and_then(|f| from_lyricsfile(&f));
    let mut synced: Option<String> = None;
    for hit in exact.iter().flatten() {
        if let Some(s) = by_word(hit) {
            return Some(s);
        }
        if synced.is_none() {
            synced = text(hit, "syncedLyrics");
        }
        if plain.is_none() {
            plain = text(hit, "plainLyrics");
        }
    }
    let primary = want
        .artists
        .iter()
        .find(|a| !NO_PUNCT.is_match(a))
        .cloned()
        .unwrap_or(a0);
    let both = pulse_core::js::trim(&format!("{primary} {t0}")).to_string();
    let mut searches = futures::future::join_all([
        lrclib(
            net,
            &format!(
                "/api/search?{}",
                query(&[("track_name", &t0), ("artist_name", &primary)])
            ),
        ),
        lrclib(net, &format!("/api/search?{}", query(&[("q", &both)]))),
    ])
    .await;
    let best = |list: &Option<Value>| {
        list.as_ref()
            .and_then(Value::as_array)
            .and_then(|l| lyrics_match::pick_best(l, &want, dur).cloned())
    };
    // another entry of the same recording may have the word times
    for list in searches.iter().flatten().filter_map(Value::as_array) {
        let timed: Vec<Value> = list
            .iter()
            .filter(|v| dur > 0.0 && v.get("hasWordSync") == Some(&Value::Bool(true)) && fits(v))
            .cloned()
            .collect();
        if let Some(s) = lyrics_match::pick_best(&timed, &want, dur).and_then(by_word) {
            return Some(s);
        }
    }
    if synced.is_some() {
        return synced;
    }
    if plain.is_none() && !searches.iter().any(|l| best(l).is_some()) {
        searches.push(
            lrclib(
                net,
                &format!("/api/search?{}", query(&[("track_name", &t0)])),
            )
            .await,
        );
    }
    for list in &searches {
        if let Some(b) = best(list) {
            if let Some(s) = text(&b, "syncedLyrics") {
                return Some(s);
            }
            if plain.is_none() {
                plain = text(&b, "plainLyrics");
            }
        }
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lrc_lines_and_words() {
        let l = parse_lrc(
            "[ar:x]\n[00:01.50]Hello world\n[00:03.00]<00:03.00>Word <00:03.50>by word\nplain line\n[01:02]\n\n",
        );
        assert_eq!(l.len(), 4, "{l:?}");
        // "[ar:x]" has no digits: a plain line, as in the original; "[01:02]" has no text: dropped
        assert_eq!((l[0].time, l[0].text.as_str()), (-1.0, "[ar:x]"));
        assert_eq!((l[1].time, l[1].text.as_str()), (1.5, "Hello world"));
        let w = l[2].words.as_ref().unwrap();
        assert_eq!(l[2].text, "Word by word");
        assert_eq!(
            w.iter()
                .map(|w| (w.text.as_str(), w.start, w.end))
                .collect::<Vec<_>>(),
            [("Word ", 3.0, 3.5), ("by ", 3.5, 7.0), ("word", 3.5, 7.0)]
        );
        assert_eq!((l[3].time, l[3].text.as_str()), (-1.0, "plain line"));
        assert_eq!(current_line(&l, 3.2), Some(2));
        assert_eq!(current_line(&l, 0.5), None);
    }

    #[test]
    fn lyricsfile_words() {
        let yaml = "version: '1.0'\nlines:\n- text: I'm beautiful, me\n  start_ms: 61500\n  end_ms: 64000\n  words:\n  - text: 'I''m '\n    start_ms: 61500\n  - text: beau\n    start_ms: 62000\n  - text: 'tiful, '\n    start_ms: 62250\n  - text: me\n    start_ms: 63000\n- text: ''\n  start_ms: 64000\n- text: no words here\n  start_ms: 70000\n";
        let lrc = from_lyricsfile(yaml).unwrap();
        let l = parse_lrc(&lrc);
        assert_eq!(l.len(), 2, "{lrc}");
        assert_eq!((l[0].time, l[0].text.as_str()), (61.5, "I'm beautiful, me"));
        assert_eq!(
            l[0].words.as_ref().unwrap().iter().map(|w| (w.text.as_str(), w.start, w.end)).collect::<Vec<_>>(),
            [("I'm ", 61.5, 62.0), ("beautiful, ", 62.0, 63.0), ("me", 63.0, 64.0)]
        );
        assert_eq!((l[1].text.as_str(), &l[1].words), ("no words here", &None));
        assert_eq!(l.iter().map(to_lrc).collect::<Vec<_>>().join("\n"), parse_lrc(&lrc).iter().map(to_lrc).collect::<Vec<_>>().join("\n"));
        assert_eq!(from_lyricsfile("lines:\n- text: a\n  start_ms: 1\n"), None);
        assert_eq!(from_lyricsfile("not: [yaml"), None);
    }
}
