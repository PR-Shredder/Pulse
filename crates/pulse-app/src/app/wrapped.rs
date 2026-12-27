//! Pulse Wrapped (Settings → About): the year as a story (ui/wrapped.slint). pulse-core's wrapped.rs
//! works the numbers out of what listening.rs recorded; here they become words, shapes and pictures.

use super::listening::{DAY_MS, local_ms};
use super::*;
use crate::{WrapData, WrapItem, WrapStage};
use pulse_core::wrapped::{self, MONTHS, Song, WEEKDAYS, Wrapped, date};

/// The pictures of all slides go in one: this wide each, this many next to each other.
const TILE_W: u32 = 540;
const TILES: usize = 5;

impl App {
    pub(super) fn open_wrapped(&mut self) {
        self.save_listening();
        let now = date(today()).0;
        let years = wrapped::years(&self.store.json(LISTENED, json!({})));
        self.load_wrapped(if years.contains(&now) { now } else { years.first().copied().unwrap_or(now) });
        self.ui.set_wrapped_open(true);
    }

    pub(super) fn load_wrapped(&mut self, year: i64) {
        let listened = self.store.json(LISTENED, json!({}));
        // artists in the library: the day their first song was added
        let mut known: HashMap<String, i64> = HashMap::new();
        let mut library = self.store.list(FAVORITES);
        for p in self.store.list(PLAYLISTS) {
            library.extend_from_slice(js::list(p.get("tracks")));
        }
        for t in &library {
            let day = (js::num_or_zero(t.get("addedAt")) / DAY_MS).floor() as i64;
            for a in wrapped::artists_of(t) {
                known.entry(a.to_lowercase()).and_modify(|d| *d = day.min(*d)).or_insert(day);
            }
        }
        let w = wrapped::wrapped(&listened, &self.store.json(PLAYS, json!({})), year, &known);
        let ui = self.ui.global::<WrapData>();
        ui.set_at(0);
        ui.set_still(false);
        ui.set_sound(true);
        ui.set_kinds(model(kinds(&w)));
        ui.set_year(year.to_string().into());
        ui.set_digits(model(year.to_string().chars().map(|c| SharedString::from(c.to_string())).collect()));
        let others = wrapped::years(&listened).into_iter().filter(|y| *y != year).take(3);
        ui.set_years(model(others.map(|y| SharedString::from(y.to_string())).collect()));
        self.wrapped = w;
        self.show_wrapped();
        App::wrapped_music();
    }

    /// Everything on the slides (again when a cover arrived).
    pub(super) fn show_wrapped(&mut self) {
        let w = std::mem::take(&mut self.wrapped);
        let most = w.songs.first().map_or(1, |s| s.plays.max(1));
        let top = w.songs.first().map(|s| WrapItem { stat: format!("{}, {}", plays(s), time(s.secs)).into(), ..self.wrap_song(s, most) }).unwrap_or_default();
        let songs: Vec<WrapItem> = w.songs.iter().take(5).map(|s| self.wrap_song(s, most)).collect();
        let artists: Vec<WrapItem> = w
            .artists
            .iter()
            .take(5)
            .map(|a| {
                let s = self.wrap_song(&a.top, most);
                WrapItem { title: a.name.as_str().into(), stat: format!("{} together", time(a.secs)).into(), art: s.art.clone(), song: s.title, song_stat: s.stat, song_art: s.art, ..Default::default() }
            })
            .collect();
        let album = w.album.as_ref().map(|a| {
            let s = self.wrap_song(&a.top, most);
            WrapItem {
                title: a.name.as_str().into(),
                sub: s.sub,
                stat: format!("{} of its songs, {} and {} of listening", a.songs, about(a.exact, a.plays), time(a.secs)).into(),
                art: s.art,
                ..Default::default()
            }
        });
        let new_artists: Vec<WrapItem> =
            w.new_artists.iter().take(5).map(|a| WrapItem { title: a.name.as_str().into(), ..self.wrap_song(&a.top, most) }).collect();
        let new_song = w.new_songs.first().map(|s| self.wrap_song(s, most)).unwrap_or_default();
        let regular = w.new_artists.iter().filter(|a| a.days >= 3).max_by_key(|a| a.days);
        let first_genre = w.genres.first().map_or(1.0, |g| g.1);
        let genres = w.genres.iter().take(5).map(|(g, s)| WrapItem { title: g.as_str().into(), k: (s / first_genre) as f32, share: *s as f32, ..Default::default() });
        let (persona, why) = wrapped::personality(&w).unwrap_or_default();
        let kinds = kinds(&w);

        let ui = self.ui.global::<WrapData>();
        let mins = (w.secs / 60.0).floor();
        ui.set_minutes(mins as i32);
        ui.set_intro(match w.since {
            _ if kinds.len() < 2 => "Nothing to unwrap yet. Play some music: Pulse keeps count from here.".into(),
            Some(d) => format!("Every beat since {}, when Pulse started counting, and what it says about you.", day_name(d)).into(),
            None => "Every beat you played this year, and what it says about you.".into(),
        });
        ui.set_time_line(time_line(mins).into());
        ui.set_top(top);
        ui.set_songs(model(songs));
        ui.set_artists(model(artists));
        ui.set_album(album.unwrap_or_default());
        ui.set_persona(persona.into());
        ui.set_persona_why(why.into());
        ui.set_genres(model(genres.collect()));
        ui.set_genre_note(if w.genre_known < 0.995 { format!("Counted over the {}% of your listening whose genre Pulse knows.", (w.genre_known * 100.0).round()).into() } else { SharedString::new() });
        ui.set_pulse_path(pulse_path(&w.weeks).into());
        ui.set_ring_path(spokes(&w.weeks, 47.0, 44.0, None).into());
        let hour = wrapped::peak(&w.hours).filter(|_| w.hours.iter().sum::<f64>() >= 1800.0);
        ui.set_dial_path(hour.map(|h| spokes(&w.hours, 50.0, 42.0, Some((h, false)))).unwrap_or_default().into());
        ui.set_dial_peak(hour.map(|h| spokes(&w.hours, 50.0, 42.0, Some((h, true)))).unwrap_or_default().into());
        ui.set_clock(hour.map(|h| format!("{h:02}:00")).unwrap_or_default().into());
        ui.set_clock_line(hour.map_or("How your year fell into place", part_of_day).into());
        ui.set_day(wrapped::peak(&w.weekdays).map_or("", |d| WEEKDAYS[d]).into());
        ui.set_days(model(shares(&w.weekdays)));
        ui.set_month(wrapped::peak(&w.months).map_or("", |m| MONTHS[m]).into());
        ui.set_months(model(shares(&w.months)));
        ui.set_facts(model(facts(&w).into_iter().map(SharedString::from).collect()));
        ui.set_new_title(match (w.new_artists.len(), w.new_songs.len()) {
            (0, n) => count(n as u32, "new song"),
            (n, _) => count(n as u32, "new artist"),
        }.into());
        ui.set_new_artists(model(new_artists));
        ui.set_new_song(new_song);
        ui.set_new_regular(regular.map(|a| format!("{} went from stranger to regular: {} together.", a.name, count(a.days, "day"))).unwrap_or_default().into());
        let item = |title: &str, stat: String| WrapItem { title: title.into(), stat: stat.into(), ..Default::default() };
        let mut summary = vec![
            item("Top artist", w.artists.first().map(|a| a.name.clone()).unwrap_or_default()),
            item("Minutes listened", listening::thousands(mins as u64)),
        ];
        if kinds.contains(&7) {
            summary.push(item("Favorite genre", w.genres[0].0.clone()));
        } else {
            summary.push(item("Different songs", listening::thousands(w.songs.len() as u64)));
        }
        summary.push(if persona.is_empty() { item("Days with music", w.active_days.to_string()) } else { item("You are", persona.to_string()) });
        ui.set_summary(model(summary));
        self.wrapped = w;
    }

    fn wrap_song(&mut self, s: &Song, most: u32) -> WrapItem {
        WrapItem {
            title: js::str_or_empty(s.track.get("title")).into(),
            sub: js::str_or_empty(s.track.get("artist")).into(),
            stat: plays(s).into(),
            art: self.big_art(&js::str_or_empty(s.track.get("thumbnail"))),
            k: s.plays as f32 / most as f32,
            ..Default::default()
        }
    }

    /// The slide or the sound button changed: its song, once the slide stays for a moment.
    pub(super) fn wrapped_music() {
        slint::Timer::single_shot(Duration::from_millis(300), || {
            with(App::play_wrapped);
        });
    }

    fn play_wrapped(&mut self) {
        let ui = self.ui.global::<WrapData>();
        let songs = tunes(&self.wrapped, &ui.get_kinds().iter().collect::<Vec<_>>());
        let i = ui.get_at().max(0) as usize;
        let Some(song) = songs.get(i).filter(|_| self.ui.get_wrapped_open()) else { return };
        if !ui.get_sound() {
            // also a song that is still loading
            self.token += 1;
            self.ui.set_busy(false);
            self.p_pause();
            return;
        }
        if self.wrap_was.is_none() {
            self.save_listening();
            let pos = if self.loaded { self.p_position() } else { self.resume.as_ref().map_or(0.0, |r| r.1) };
            let playing = self.p_is_playing() || self.ui.get_busy();
            self.wrap_was = Some((std::mem::take(&mut self.queue), self.index, pos, playing));
        } else if self.current.as_ref() == Some(song) && (self.p_is_playing() || self.ui.get_busy()) {
            return;
        }
        // past the intro, where the song is on its way
        self.resume = Some((canonical_id(song), js::num_or_zero(song.get("duration")) * 0.3));
        self.queue = songs;
        self.play_index(i);
    }

    /// Back to what was on before, playing or not.
    pub(super) fn close_wrapped(&mut self) {
        self.ui.set_wrapped_open(false);
        let Some((queue, index, pos, playing)) = self.wrap_was.take() else { return };
        self.p_pause();
        self.ui.set_busy(false);
        match index {
            Some(i) if i < queue.len() => {
                self.take_over(&json!({ "queue": queue, "index": i, "position": pos }));
                if playing {
                    self.play_index(i);
                }
            }
            _ => {
                self.player.stop();
                self.token += 1;
                self.loaded = false;
                self.resume = None;
                (self.queue, self.index, self.current) = (queue, None, None);
                self.ui.set_has_track(false);
            }
        }
    }

    /// Makes a picture of slide `which`, or of all of them (-1: to share, -2: to keep).
    pub(super) fn wrapped_picture(&mut self, which: i32, stage: &WrapStage) {
        let ui = self.ui.global::<WrapData>();
        let (at, slides) = (ui.get_at(), ui.get_kinds().row_count() as i32);
        // the slides as they look when everything has arrived, without buttons or a message on them
        self.ui.set_status(SharedString::new());
        ui.set_still(true);
        let shots: Result<Vec<_>, _> = (if which < 0 { 0..slides } else { which..which + 1 })
            .map(|i| {
                ui.set_at(i);
                self.ui.window().take_snapshot()
            })
            .collect();
        ui.set_at(at);
        ui.set_still(false);
        let shots = match shots {
            Ok(s) => s,
            Err(e) => return self.toast(&format!("Couldn't make the picture: {e}")),
        };
        let k = self.ui.window().scale_factor();
        let px = |v: f32| (v * k).round().max(0.0) as u32;
        let (x, y, w, h) = (px(stage.x), px(stage.y), px(stage.w), px(stage.h));
        let name = format!("pulse-wrapped-{}{}.png", ui.get_year(), if which < 0 { String::new() } else { format!("-{}", which + 1) });
        self.toast("Making your picture…");
        self.rt.spawn_blocking(move || {
            let png = picture(shots, (x, y, w, h));
            later(move |a| {
                let said = match png {
                    Err(e) => format!("Couldn't make the picture: {e}"),
                    Ok(png) if which == -2 => match (a.platform.save_file)(&name, &png) {
                        Ok(to) => format!("Saved {to}"),
                        Err(e) => format!("Couldn't save the picture: {e}"),
                    },
                    Ok(png) => (a.platform.share_image)(&name, &png),
                };
                a.toast(&said);
            });
        });
    }
}

/// Cuts `cut` (x, y, w, h) out of each shot; several go in one picture, side by side.
fn picture(shots: Vec<SharedPixelBuffer<Rgba8Pixel>>, cut: (u32, u32, u32, u32)) -> Result<Vec<u8>, String> {
    use image::{RgbaImage, imageops};
    let mut slides = shots.into_iter().map(|s| {
        let img = RgbaImage::from_raw(s.width(), s.height(), s.as_bytes().to_vec()).ok_or("the window has no picture")?;
        Ok::<_, String>(imageops::crop_imm(&img, cut.0, cut.1, cut.2, cut.3).to_image())
    });
    let first = slides.next().ok_or("nothing to show")??;
    let rest: Vec<RgbaImage> = slides.collect::<Result<_, _>>()?;
    let out = if rest.is_empty() {
        first
    } else {
        let n = rest.len() + 1;
        let tile_h = (u64::from(TILE_W) * u64::from(first.height()) / u64::from(first.width().max(1))) as u32;
        let (cols, gap) = (n.min(TILES) as u32, 12);
        let rows = n.div_ceil(TILES) as u32;
        let mut all = RgbaImage::from_pixel(cols * (TILE_W + gap) + gap, rows * (tile_h + gap) + gap, image::Rgba([20, 8, 40, 255]));
        for (i, s) in std::iter::once(first).chain(rest).enumerate() {
            let (c, r) = ((i % TILES) as u32, (i / TILES) as u32);
            // a last row that isn't full stands in the middle
            let short = if r + 1 == rows { (rows * TILES as u32 - n as u32).min(if rows == 1 { 0 } else { u32::MAX }) } else { 0 };
            let x = gap + c * (TILE_W + gap) + short * (TILE_W + gap) / 2;
            imageops::overlay(&mut all, &imageops::resize(&s, TILE_W, tile_h, imageops::FilterType::Triangle), i64::from(x), i64::from(gap + r * (tile_h + gap)));
        }
        all
    };
    let mut png = std::io::Cursor::new(Vec::new());
    out.write_to(&mut png, image::ImageFormat::Png).map_err(|e| e.to_string())?;
    Ok(png.into_inner())
}

/// The slides there is enough listening for (the numbers are ui/wrapped.slint's).
fn kinds(w: &Wrapped) -> Vec<i32> {
    let mut k = vec![1];
    if w.secs < 60.0 || w.songs.is_empty() {
        return k;
    }
    k.push(2);
    let more = [
        (3, !w.artists.is_empty()),
        (4, w.songs.len() >= 2),
        (5, w.album.is_some()),
        (6, wrapped::personality(w).is_some()),
        (7, w.genres.len() >= 2 && w.genre_known >= 0.2),
        (8, w.active_days >= 2),
        (9, !w.new_artists.is_empty() || !w.new_songs.is_empty()),
    ];
    k.extend(more.iter().filter(|m| m.1).map(|m| m.0));
    k.push(10);
    k
}

/// A song for each slide that fits what it tells, and another one every time while there are enough.
fn tunes(w: &Wrapped, kinds: &[i32]) -> Vec<Value> {
    let genre = w.genres.first().map(|g| g.0.to_lowercase());
    let fits = |kind: i32| -> Vec<&Song> {
        match kind {
            2 => w.songs.iter().take(1).collect(),
            3 => w.artists.iter().map(|a| &a.top).collect(),
            4 => w.songs.iter().take(5).collect(),
            5 => w.album.iter().map(|a| &a.top).chain(w.songs.iter().filter(|s| w.album.as_ref().is_some_and(|a| s.track["album"] == a.name.as_str()))).collect(),
            7 => w.songs.iter().filter(|s| s.track["genre"].as_str().map(str::to_lowercase) == genre).collect(),
            9 => w.new_songs.iter().chain(w.new_artists.iter().map(|a| &a.top)).collect(),
            _ => Vec::new(),
        }
    };
    let mut out: Vec<Option<&Song>> = vec![None; kinds.len()];
    let mut used: HashSet<String> = HashSet::new();
    // the slides about certain songs choose first
    for kind in [2, 9, 5, 3, 7, 4, 1, 10, 6, 8] {
        let Some(at) = kinds.iter().position(|k| *k == kind) else { continue };
        out[at] = fits(kind).into_iter().chain(&w.songs).find(|s| used.insert(canonical_id(&s.track)));
    }
    // fewer songs than slides: around again
    out.iter().enumerate().filter_map(|(i, s)| s.or(w.songs.get(i % w.songs.len().max(1)))).map(|s| s.track.clone()).collect()
}

fn today() -> i64 {
    (local_ms() / DAY_MS).floor() as i64
}

fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

fn count(n: u32, what: &str) -> String {
    format!("{} {what}{}", listening::thousands(u64::from(n)), if n == 1 { "" } else { "s" })
}

fn plays(s: &Song) -> String {
    about(s.exact, s.plays)
}

fn about(exact: bool, n: u32) -> String {
    format!("{}{}", if exact { "" } else { "about " }, count(n.max(1), "play"))
}

fn day_name(d: i64) -> String {
    let (_, m, d) = date(d);
    format!("{d} {}", MONTHS[m as usize - 1])
}

fn time(secs: f64) -> String {
    // seconds don't matter over a year
    playlist_edit::total_time(if secs >= 60.0 { (secs / 60.0).floor() * 60.0 } else { secs })
}

fn time_line(mins: f64) -> String {
    let (h, d) = ((mins / 60.0).floor(), mins / 1440.0);
    if d >= 2.0 {
        format!("minutes. That is {} hours, or {d:.1} days without a pause.", listening::thousands(h as u64))
    } else if h >= 1.0 {
        format!("minutes. That is {} of music.", count(h as u32, "hour"))
    } else {
        "minutes of music.".to_string()
    }
}

fn part_of_day(h: usize) -> &'static str {
    match h {
        5..=8 => "You start the day with it",
        9..=11 => "Mornings are your loudest",
        12..=16 => "The afternoon is yours",
        17..=21 => "Evenings belong to music",
        _ => "You come alive at night",
    }
}

fn facts(w: &Wrapped) -> Vec<String> {
    let mut f = Vec::new();
    if let Some(s) = w.session {
        f.push(format!("Once you press play, you stay for {} on average.", time(s)));
    }
    if w.best_day.1 >= 60.0 {
        f.push(format!("{} was your record: {} in one day.", day_name(w.best_day.0), time(w.best_day.1)));
    }
    if w.streak >= 3 {
        f.push(format!("You went {} without a silent one.", count(w.streak, "day")));
    }
    if w.skips >= 5 {
        f.push(format!("{} didn't make it past the intro.", count(w.skips, "song")));
    }
    f
}

/// Each next to the biggest.
fn shares(v: &[f64]) -> Vec<f32> {
    let most = v.iter().fold(0.0, |a: f64, b| a.max(*b));
    v.iter().map(|x| if most > 0.0 { (x / most) as f32 } else { 0.0 }).collect()
}

/// The year as a heartbeat: a beat per week as strong as its listening, a flat line without.
fn pulse_path(weeks: &[f64]) -> String {
    use std::fmt::Write;
    let mut p = "M0 62".to_string();
    for (i, k) in shares(weeks).into_iter().enumerate() {
        let x = i as f32 * 10.0;
        if k > 0.0 {
            // a quiet week still shows next to the loudest
            let k = 0.12 + 0.88 * k;
            let _ = write!(p, "L{:.1} 62L{:.1} {:.1}L{:.1} {:.1}L{:.1} 62", x + 2.5, x + 4.5, 62.0 - 58.0 * k, x + 6.5, 62.0 + 32.0 * k, x + 8.0);
        }
    }
    p + "L530 62"
}

/// The values as lines out of a circle (0 0 200 200), the first at the top, clockwise. `only`: just
/// that one (true) or all but it (false).
fn spokes(v: &[f64], from: f32, long: f32, only: Option<(usize, bool)>) -> String {
    use std::fmt::Write;
    let mut p = String::new();
    let n = v.len() as f32;
    for (i, k) in shares(v).into_iter().enumerate() {
        if only.is_some_and(|(o, just)| (o == i) != just) {
            continue;
        }
        let (s, c) = (i as f32 / n * std::f32::consts::TAU).sin_cos();
        let to = from + 1.0 + long * k;
        let _ = write!(p, "M{:.1} {:.1}L{:.1} {:.1}", 100.0 + s * from, 100.0 - c * from, 100.0 + s * to, 100.0 - c * to);
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_slides_with_something_to_say() {
        assert_eq!(kinds(&Wrapped::default()), [1]);
        let song = Song { track: json!({ "title": "A" }), secs: 90.0, plays: 1, exact: true };
        assert_eq!(kinds(&Wrapped { secs: 90.0, songs: vec![song], ..Default::default() }), [1, 2, 10]);
    }

    #[test]
    fn words_and_shapes() {
        assert_eq!(time_line(30.0), "minutes of music.");
        assert_eq!(time_line(61.0), "minutes. That is 1 hour of music.");
        assert!(time_line(14_400.0).starts_with("minutes. That is 240 hours, or 10.0 days"));
        assert_eq!(pulse_path(&[0.0; 53]), "M0 62L530 62");
        assert_eq!(spokes(&[1.0, 0.0], 50.0, 40.0, Some((0, true))), "M100.0 50.0L100.0 9.0");
    }

    #[test]
    fn slides_in_one_picture() {
        let shot = |c: u8| {
            let mut b = SharedPixelBuffer::<Rgba8Pixel>::new(30, 60);
            b.make_mut_slice().fill(Rgba8Pixel { r: c, g: c, b: c, a: 255 });
            b
        };
        let one = image::load_from_memory(&picture(vec![shot(9)], (5, 0, 20, 40)).unwrap()).unwrap();
        assert_eq!((one.width(), one.height()), (20, 40));
        let all = image::load_from_memory(&picture((0..7).map(shot).collect(), (0, 0, 30, 60)).unwrap()).unwrap();
        assert_eq!((all.width(), all.height()), (5 * 552 + 12, 2 * 1092 + 12));
        assert!(picture(vec![], (0, 0, 1, 1)).is_err());
    }

    #[test]
    fn every_slide_has_its_own_song() {
        let song = |i: u32| Song { track: json!({ "id": format!("s{i}"), "title": format!("S{i}") }), secs: 100.0, plays: 1, exact: true };
        let mut w = Wrapped { songs: (0..12).map(song).collect(), new_songs: vec![song(0), song(7)], ..Default::default() };
        let kinds: Vec<i32> = (1..=10).collect();
        let t = tunes(&w, &kinds);
        assert_eq!(t.len(), 10);
        assert_eq!(t[1]["id"], "s0"); // the song of the year
        assert_eq!(t[8]["id"], "s7"); // the new one that isn't playing already
        assert_eq!(t.iter().map(canonical_id).collect::<HashSet<_>>().len(), 10);
        w.songs.truncate(3);
        assert_eq!(tunes(&w, &kinds).len(), 10);
        assert!(tunes(&Wrapped::default(), &[1]).is_empty());
    }
}
