//! Pulse Wrapped: one year of listening, worked out from what Pulse recorded.
//!
//! `listened` is {"days": {day: {song id: seconds}}, "songs": {song id: the song}}. `plays` is
//! {"days": {day: {"p:<song id>": plays, "k:<song id>": skips, "h:<hour>": seconds, "s": sessions}}}.
//! A day is the number of local days since 1970-01-01. Plays are recorded only since Pulse 2.3.2: for
//! listening from before (or from an older Pulse on another device) a song's plays are its time
//! divided by its length, and `exact` is false. What the data can't tell is None or empty.

use crate::js;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub const MONTHS: [&str; 12] =
    ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
pub const WEEKDAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Song {
    pub track: Value,
    pub secs: f64,
    pub plays: u32,
    pub exact: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Artist {
    pub name: String,
    pub secs: f64,
    pub plays: u32,
    /// their most played song
    pub top: Song,
    /// days in the year with them
    pub days: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Album {
    pub name: String,
    pub secs: f64,
    pub plays: u32,
    pub songs: u32,
    pub exact: bool,
    /// its most played song (for the artist and the cover)
    pub top: Song,
}

#[derive(Clone, Debug, Default)]
pub struct Wrapped {
    pub secs: f64,
    /// the first day Pulse kept count, when that was well into the year
    pub since: Option<i64>,
    /// most played first
    pub songs: Vec<Song>,
    /// most listened first
    pub artists: Vec<Artist>,
    pub album: Option<Album>,
    /// (genre, its part of the time whose genre is known)
    pub genres: Vec<(String, f64)>,
    /// the part of the listening time whose genre is known
    pub genre_known: f64,
    /// seconds per week / month / weekday (Monday first) / hour
    pub weeks: Vec<f64>,
    pub months: [f64; 12],
    pub weekdays: [f64; 7],
    pub hours: [f64; 24],
    pub active_days: u32,
    pub streak: u32,
    /// (day, seconds)
    pub best_day: (i64, f64),
    /// average length of a listening session in seconds
    pub session: Option<f64>,
    pub skips: u32,
    /// first heard this year (the most listened first)
    pub new_artists: Vec<Artist>,
    pub new_songs: Vec<Song>,
}

/// Everyone named on a song ("A, B"; "A & B" is one act: the sources join names with commas).
pub fn artists_of(t: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in js::str_or_empty(t.get("artist")).split(',').map(str::trim).filter(|n| !n.is_empty()) {
        if !out.iter().any(|o| o.eq_ignore_ascii_case(n)) {
            out.push(n.to_string());
        }
    }
    out
}

fn days_of(v: &Value) -> impl Iterator<Item = (i64, &serde_json::Map<String, Value>)> {
    v["days"].as_object().into_iter().flatten().filter_map(|(d, m)| Some((d.parse().ok()?, m.as_object()?)))
}

/// The years with listening, newest first.
pub fn years(listened: &Value) -> Vec<i64> {
    days_of(listened).filter(|(_, m)| !m.is_empty()).map(|(d, _)| date(d).0).collect::<BTreeSet<_>>().into_iter().rev().collect()
}

#[derive(Default)]
struct Sum {
    secs: f64,
    plays: u32,
    guessed: bool,
    days: BTreeSet<i64>,
}

/// `known`: artists (lower case) with a song in the library, and the day the first was added (0 when
/// that isn't known): they aren't a discovery of a later day.
pub fn wrapped(listened: &Value, plays: &Value, year: i64, known: &HashMap<String, i64>) -> Wrapped {
    let (from, to) = (first_day_of(year), first_day_of(year + 1));
    let mut w = Wrapped { weeks: vec![0.0; 53], ..Default::default() };
    let mut per: HashMap<&str, Sum> = HashMap::new();
    let mut daily: BTreeMap<i64, f64> = BTreeMap::new();
    let mut first_song: HashMap<&str, i64> = HashMap::new();
    let mut start = i64::MAX;
    let song = |id: &str| listened["songs"].get(id);
    for (d, songs) in days_of(listened) {
        start = start.min(d);
        for id in songs.keys() {
            first_song.entry(id).and_modify(|f| *f = d.min(*f)).or_insert(d);
        }
        if !(from..to).contains(&d) {
            continue;
        }
        let secs_of = |v: &Value| v.as_f64().unwrap_or(0.0).max(0.0);
        let total: f64 = songs.values().map(secs_of).sum();
        let rec = &plays["days"][d.to_string()];
        let counted: f64 = (0..24).map(|h| secs_of(&rec[format!("h:{h}")])).sum();
        // counted as it played (rounding and the last seconds before closing aside)
        let whole = counted >= total * 0.95 - 5.0;
        for (id, s) in songs {
            let s = secs_of(s);
            let n = rec[format!("p:{id}")].as_f64().unwrap_or(0.0) as u32;
            let e = per.entry(id).or_default();
            let len = js::num_or_zero(song(id).and_then(|t| t.get("duration")));
            let by_time = if whole || len <= 0.0 { 0 } else { (s / len).round() as u32 };
            e.guessed |= by_time > n;
            e.plays += n.max(by_time);
            e.secs += s;
            e.days.insert(d);
        }
        *daily.entry(d).or_default() += total;
        w.secs += total;
        w.weeks[((d - from) / 7) as usize] += total;
        w.months[date(d).1 as usize - 1] += total;
        w.weekdays[(d + 3).rem_euclid(7) as usize] += total;
    }
    w.since = (from + 7..to).contains(&start).then_some(start);
    let mut sessions = 0.0;
    for (_, rec) in days_of(plays).filter(|(d, _)| (from..to).contains(d)) {
        for (k, v) in rec {
            let v = v.as_f64().unwrap_or(0.0).max(0.0);
            match k.split_once(':') {
                Some(("h", h)) => {
                    if let Some(x) = h.parse::<usize>().ok().and_then(|h| w.hours.get_mut(h)) {
                        *x += v;
                    }
                }
                Some(("k", _)) => w.skips += v as u32,
                None if k == "s" => sessions += v,
                _ => {}
            }
        }
    }
    let recorded: f64 = w.hours.iter().sum();
    w.session = (sessions > 0.0 && recorded >= 60.0).then(|| recorded / sessions);

    // days, the longest run of them, the biggest one (under a minute doesn't make a day)
    let mut run = (0, i64::MIN);
    for (&d, &s) in daily.iter().filter(|(_, s)| **s >= 60.0) {
        run = (if run.1 + 1 == d { run.0 + 1 } else { 1 }, d);
        w.streak = w.streak.max(run.0);
        w.active_days += 1;
        if s > w.best_day.1 {
            w.best_day = (d, s);
        }
    }

    // new: heard for the first time this year, and not in the first week Pulse kept count (then
    // everything is a first time)
    let is_new = |first: i64| first >= from && first >= start.saturating_add(7);
    let mut artists: HashMap<String, (Artist, BTreeSet<i64>, i64)> = HashMap::new();
    let mut albums: HashMap<String, Album> = HashMap::new();
    let mut genres: HashMap<String, (String, f64)> = HashMap::new();
    let mut known_secs = 0.0;
    // artists by any day they were heard, not only this year's
    let mut first_artist: HashMap<String, i64> = HashMap::new();
    for (id, d) in &first_song {
        for a in song(id).map(artists_of).unwrap_or_default() {
            first_artist.entry(a.to_lowercase()).and_modify(|f| *f = (*f).min(*d)).or_insert(*d);
        }
    }
    let better = |a: &Song, b: &Song| (a.plays, a.secs) > (b.plays, b.secs);
    for (id, sum) in per {
        let Some(track) = song(id) else { continue };
        let s = Song { track: track.clone(), secs: sum.secs, plays: sum.plays, exact: !sum.guessed };
        for name in artists_of(track) {
            let key = name.to_lowercase();
            let first = first_artist.get(&key).copied().unwrap_or(0);
            let a = artists.entry(key).or_insert_with(|| (Artist { name, top: s.clone(), ..Default::default() }, BTreeSet::new(), first));
            a.0.secs += s.secs;
            a.0.plays += s.plays;
            a.1.extend(&sum.days);
            if better(&s, &a.0.top) {
                a.0.top = s.clone();
            }
        }
        let album = js::str_or_empty(track.get("album"));
        if !album.trim().is_empty() {
            let by = artists_of(track).first().cloned().unwrap_or_default();
            let a = albums.entry(format!("{}|{}", album.to_lowercase(), by.to_lowercase())).or_insert_with(|| Album {
                name: album,
                secs: 0.0,
                plays: 0,
                songs: 0,
                exact: true,
                top: s.clone(),
            });
            a.secs += s.secs;
            a.plays += s.plays;
            a.songs += 1;
            a.exact &= s.exact;
            if better(&s, &a.top) {
                a.top = s.clone();
            }
        }
        let genre = js::str_or_empty(track.get("genre"));
        let genre = genre.trim();
        if !genre.is_empty() {
            known_secs += s.secs;
            genres.entry(genre.to_lowercase()).or_insert_with(|| (genre.to_string(), 0.0)).1 += s.secs;
        }
        if is_new(first_song[id]) {
            w.new_songs.push(s.clone());
        }
        w.songs.push(s);
    }
    let by_plays = |a: &Song, b: &Song| {
        (b.plays.cmp(&a.plays)).then(b.secs.total_cmp(&a.secs)).then_with(|| js::str_or_empty(a.track.get("title")).cmp(&js::str_or_empty(b.track.get("title"))))
    };
    w.songs.sort_by(by_plays);
    w.new_songs.sort_by(by_plays);
    let mut all: Vec<(Artist, i64)> = artists.into_values().map(|(a, days, first)| (Artist { days: days.len() as u32, ..a }, first)).collect();
    all.sort_by(|a, b| b.0.secs.total_cmp(&a.0.secs).then_with(|| a.0.name.cmp(&b.0.name)));
    w.new_artists = all
        .iter()
        .filter(|(a, first)| is_new(*first) && known.get(&a.name.to_lowercase()).is_none_or(|added| added >= first))
        .map(|(a, _)| a.clone())
        .collect();
    w.artists = all.into_iter().map(|(a, _)| a).collect();
    // one song isn't an album listened to
    w.album = albums.into_values().filter(|a| a.songs >= 2).max_by(|a, b| a.secs.total_cmp(&b.secs).then_with(|| b.name.cmp(&a.name)));
    if known_secs > 0.0 {
        w.genre_known = known_secs / w.secs;
        w.genres = genres.into_values().map(|(g, s)| (g, s / known_secs)).collect();
        w.genres.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    }
    w
}

/// The index of the biggest value; None when all are 0.
pub fn peak(v: &[f64]) -> Option<usize> {
    let i = (0..v.len()).max_by(|a, b| v[*a].total_cmp(&v[*b]).then(b.cmp(a)))?;
    (v[i] > 0.0).then_some(i)
}

/// A title for how the person listens and the numbers it comes from: the habit that stands out the
/// most. None with too little listening to tell (under 30 minutes or 5 songs).
pub fn personality(w: &Wrapped) -> Option<(&'static str, String)> {
    if w.secs < 1800.0 || w.songs.len() < 5 {
        return None;
    }
    let pct = |x: f64| format!("{}%", (x * 100.0).round());
    let recorded: f64 = w.hours.iter().sum();
    let hours = |r: &[usize]| if recorded >= 1800.0 { r.iter().map(|h| w.hours[*h]).sum::<f64>() / recorded } else { 0.0 };
    let (night, morning) = (hours(&[22, 23, 0, 1, 2, 3, 4]), hours(&[5, 6, 7, 8, 9]));
    let weekend = if w.active_days >= 14 { (w.weekdays[5] + w.weekdays[6]) / w.secs } else { 0.0 };
    let top = &w.songs[0];
    let title = js::str_or_empty(top.track.get("title"));
    let one = top.secs / w.secs;
    let artist = w.artists.first();
    let loyal = artist.map_or(0.0, |a| a.secs / w.secs);
    let plays: u32 = w.songs.iter().map(|s| s.plays).sum();
    let skip = if w.skips >= 10 { f64::from(w.skips) / f64::from(w.skips + plays) } else { 0.0 };
    let wide = if w.artists.len() >= 15 { w.artists.len() as f64 / w.songs.len() as f64 } else { 0.0 };
    let session = w.session.unwrap_or(0.0);
    // how far past "usual" each habit is
    let all: [(f64, &'static str, String); 8] = [
        (night / 0.35, "The Afterglow", format!("{} of your listening happened between 10 at night and 5 in the morning. The world goes quiet and you press play.", pct(night))),
        (morning / 0.3, "The First Light", format!("{} of your listening was over before 10 in the morning. Your day doesn't start until a song does.", pct(morning))),
        (one / 0.2, "The Orbiter", format!("One song took {} of all your listening. You found \u{201c}{title}\u{201d} and never really left.", pct(one))),
        (loyal / 0.35, "The Devotee", format!("{} of your listening went to {}. When you love an artist, you love them properly.", pct(loyal), artist.map_or("", |a| &a.name))),
        (weekend / 0.45, "The Weekend Engine", format!("{} of your listening landed on Saturday and Sunday. Five days of waiting, two days of volume.", pct(weekend))),
        (wide / 0.6, "The Wanderer", format!("{} artists across {} songs. You would rather hear someone new than hear someone twice.", w.artists.len(), w.songs.len())),
        (session / 5400.0, "The Deep Diver", format!("Once you press play, you stay for {} minutes on average. You don't sample music, you move in.", (session / 60.0).round())),
        (skip / 0.4, "The Hunter", format!("You skipped {} songs to find the ones worth keeping. You know within seconds.", w.skips)),
    ];
    let best = all.into_iter().max_by(|a, b| a.0.total_cmp(&b.0)).filter(|b| b.0 >= 1.0);
    Some(best.map_or_else(
        || {
            (
                "The Steady Beat",
                format!("{} songs, {} artists, music on {} days, and no single habit in charge. You are at home everywhere.", w.songs.len(), w.artists.len(), w.active_days),
            )
        },
        |b| (b.1, b.2),
    ))
}

/// (year, month 1-12, day of the month) of a day number (days since 1970-01-01), proleptic Gregorian
/// (Howard Hinnant's civil_from_days).
pub fn date(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m as u32, (doy - (153 * mp + 2) / 5 + 1) as u32)
}

/// Day number of 1 January of `year`.
pub fn first_day_of(year: i64) -> i64 {
    let y = year - 1;
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    // 1 January is day 306 of the March-based year before
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + 306;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn calendar() {
        assert_eq!(date(0), (1970, 1, 1));
        assert_eq!(first_day_of(1970), 0);
        assert_eq!(first_day_of(2026), 20_454);
        assert_eq!(date(20_453), (2025, 12, 31));
        assert_eq!(date(20_454), (2026, 1, 1));
        assert_eq!(first_day_of(2024) + 366, first_day_of(2025));
        assert_eq!(date(first_day_of(2024) + 59), (2024, 2, 29));
        // 27 December 2026 is a Sunday
        assert_eq!(WEEKDAYS[(first_day_of(2027) - 5 + 3).rem_euclid(7) as usize], "Sunday");
    }

    fn data() -> (Value, Value) {
        let t = |title: &str, artist: &str, x: Value| {
            let mut t = json!({ "title": title, "artist": artist, "duration": 200 });
            for (k, v) in x.as_object().unwrap() {
                t[k] = v.clone();
            }
            t
        };
        let d = |n: i64| (first_day_of(2026) + n).to_string();
        let listened = json!({
            "days": {
                (first_day_of(2026) - 1).to_string(): { "old": 9999 },
                d(0): { "a": 400, "old": 100 },
                d(1): { "a": 600, "b": 700, "gone": 10 },
                d(20): { "c": 300, "b": 200 },
            },
            "songs": {
                "a": t("A", "Ann", json!({ "album": "LP", "genre": "Pop" })),
                "b": t("B", "Ann, Bo", json!({ "album": "LP", "genre": "pop" })),
                "c": t("C", "Cy", json!({ "genre": "Rock", "album": "Single" })),
                "old": t("Old", "Olga", json!({})),
            }
        });
        let plays = json!({ "days": {
            // before 2.3.2 day 0 wasn't counted at all; day 1 was, wholly
            d(1): { "p:a": 2, "p:b": 5, "k:c": 1, "h:23": 1000, "h:9": 310, "s": 2 },
            d(20): { "p:c": 1, "p:b": 1, "h:9": 500, "s": 1 },
        } });
        (listened, plays)
    }

    #[test]
    fn a_year() {
        let (l, p) = data();
        let w = wrapped(&l, &p, 2026, &HashMap::new());
        assert_eq!(w.secs, 2310.0);
        let songs: Vec<_> = w.songs.iter().map(|s| (js::str_or_empty(s.track.get("title")), s.plays, s.secs, s.exact)).collect();
        // a: day 0 by its time (400 s / 200 s = 2), day 1 as counted
        assert_eq!(songs, [("B".into(), 6, 900.0, true), ("A".into(), 4, 1000.0, false), ("C".into(), 1, 300.0, true), ("Old".into(), 1, 100.0, false)]);
        let artists: Vec<_> = w.artists.iter().map(|a| (a.name.as_str(), a.secs, a.plays, js::str_or_empty(a.top.track.get("title")), a.days)).collect();
        assert_eq!(artists, [("Ann", 1900.0, 10, "B".into(), 3), ("Bo", 900.0, 6, "B".into(), 2), ("Cy", 300.0, 1, "C".into(), 1), ("Olga", 100.0, 1, "Old".into(), 1)]);
        let al = w.album.clone().unwrap();
        assert_eq!((al.name.as_str(), al.songs, al.plays, al.secs), ("LP", 2, 10, 1900.0));
        let genres: Vec<_> = w.genres.iter().map(|(g, s)| (g.to_lowercase(), *s)).collect();
        assert_eq!(genres, [("pop".to_string(), 1900.0 / 2200.0), ("rock".to_string(), 300.0 / 2200.0)]);
        assert_eq!((w.skips, w.session, w.active_days, w.streak), (1, Some(1810.0 / 3.0), 3, 2));
        assert_eq!(w.best_day, (first_day_of(2026) + 1, 1310.0));
        assert_eq!((peak(&w.hours), peak(&w.months), peak(&[0.0, 0.0])), (Some(23), Some(0), None));
        // Olga was heard the year before, Ann and Bo in the first week: only Cy is new
        assert_eq!(w.new_artists.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["Cy"]);
        assert_eq!(w.new_songs.len(), 1);
        // already in the library before: not a discovery
        assert!(wrapped(&l, &p, 2026, &HashMap::from([("cy".into(), 0)])).new_artists.is_empty());
        assert_eq!(years(&l), [2026, 2025]);
        assert_eq!(w.since, None);
        let late = json!({ "days": { (first_day_of(2026) + 40).to_string(): { "a": 90 } }, "songs": {} });
        assert_eq!(wrapped(&late, &p, 2026, &HashMap::new()).since, Some(first_day_of(2026) + 40));
    }

    #[test]
    fn nothing_and_little() {
        let w = wrapped(&json!({}), &Value::Null, 2026, &HashMap::new());
        assert!(w.songs.is_empty() && w.artists.is_empty() && w.album.is_none() && w.session.is_none() && personality(&w).is_none());
        let (l, _) = data();
        // no plays recorded: by time, and no hours or sessions
        let w = wrapped(&l, &json!({}), 2026, &HashMap::new());
        assert_eq!((w.songs[0].plays, w.songs[0].exact, w.session, peak(&w.hours)), (5, false, None, None));
    }

    #[test]
    fn personalities() {
        let song = |n: usize, secs: f64| Song { track: json!({ "title": format!("S{n}"), "artist": format!("A{n}") }), secs, plays: 3, exact: true };
        let mut w = Wrapped { secs: 10_000.0, songs: (0..10).map(|n| song(n, 1000.0)).collect(), ..Default::default() };
        w.artists = (0..10).map(|n| Artist { name: format!("A{n}"), secs: 1000.0, ..Default::default() }).collect();
        assert_eq!(personality(&w).unwrap().0, "The Steady Beat");
        w.hours[23] = 9000.0;
        w.hours[12] = 1000.0;
        let (t, why) = personality(&w).unwrap();
        assert_eq!(t, "The Afterglow");
        assert!(why.starts_with("90%"));
    }
}
