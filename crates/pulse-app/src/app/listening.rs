//! Listening time: how long each song really played, day by day (pulse_listened:
//! {"days": {day number: {song id: seconds}}, "songs": {song id: the song}}). On repeat shows the
//! total and each song's time for the week / month / all time. Beside it, for Pulse Wrapped
//! (wrapped.rs), pulse_plays: {"days": {day: {"p:<song id>": plays, "k:<song id>": skips, "h:<hour>":
//! seconds, "s": sessions}}}. Days and hours are local.

use super::*;

pub(super) const DAY_MS: f64 = 86_400_000.0;

impl App {
    /// Every tick: counts the time the current song plays; saved every 30 s and when the song changes.
    /// A play is 30 seconds really heard (half of a shorter song), once per time through: pausing,
    /// seeking or starting again halfway doesn't make another. Leaving a song before that is a skip.
    pub(super) fn count_listening(&mut self) {
        let now = Instant::now();
        if self.wrap_was.is_some() {
            self.listen.0 = now;
            return;
        }
        let id = self.current.as_ref().map(canonical_id).unwrap_or_default();
        if id != self.listen.2 {
            self.save_listening();
            if self.heard.1 == 0 && self.heard.0 >= 1.0 {
                *self.tally.entry(format!("k:{}", self.listen.2)).or_default() += 1.0;
            }
            // Pulse just started, in the middle of a song that was counted before it closed
            let resumed = self.listen.2.is_empty() && self.p_position() >= 30.0;
            self.heard = (0.0, u32::from(resumed));
            self.listen.2 = id;
        }
        if self.p_is_playing() {
            // capped: a tick that comes late (app asleep) doesn't count the gap
            let secs = now.duration_since(self.listen.0).as_secs_f64().min(2.0);
            self.listen.1 += secs;
            self.heard.0 += secs;
            let len = js::num_or_zero(self.current.as_ref().and_then(|t| t.get("duration")));
            if play_due(self.heard, len) {
                self.heard.1 += 1;
                *self.tally.entry(format!("p:{}", self.listen.2)).or_default() += 1.0;
            }
        }
        self.listen.0 = now;
        if self.listen.1 >= 30.0 {
            self.save_listening();
        }
    }

    pub(super) fn save_listening(&mut self) {
        let secs = std::mem::take(&mut self.listen.1);
        let id = self.listen.2.clone();
        let heard = !id.is_empty() && secs >= 1.0;
        if !heard && self.tally.is_empty() {
            return;
        }
        let now = local_ms();
        let day = ((now / DAY_MS).floor() as i64).to_string();
        let mut tally = std::mem::take(&mut self.tally);
        if heard {
            tally.insert(format!("h:{}", (now % DAY_MS / 3_600_000.0).floor()), secs);
            // half an hour of quiet ends a session
            let last = js::num_or_zero(Some(&self.store.json("pulse_last_listen", json!(0))));
            if now - last > 1_800_000.0 + secs * 1000.0 {
                tally.insert("s".into(), 1.0);
            }
            self.store.set_json("pulse_last_listen", &json!(now));
            let mut all = self.store.json(LISTENED, json!({}));
            if !all.is_object() {
                all = json!({});
            }
            let before = all["days"][&day][&id].as_f64().unwrap_or(0.0);
            all["days"][&day][&id] = json!((before + secs).round());
            // the song may have moved on already: then it is in the history
            if let Some(t) = self.current.iter().chain(&self.store.list(HISTORY)).find(|t| canonical_id(t) == id) {
                all["songs"][&id] = t.clone();
            }
            self.store.set_json(LISTENED, &all);
        }
        let mut plays = self.store.json(PLAYS, json!({}));
        if !plays.is_object() {
            plays = json!({});
        }
        for (k, n) in tally {
            let before = plays["days"][&day][&k].as_f64().unwrap_or(0.0);
            plays["days"][&day][&k] = json!((before + n).round());
        }
        self.store.set_json(PLAYS, &plays);
        self.persist();
        self.refresh_home();
    }

    /// Seconds per song (most first) and in all, for the days `from..=to`.
    fn listened(&self, from: f64, to: f64) -> (f64, Vec<(Value, f64)>) {
        let all = self.store.json(LISTENED, json!({}));
        let mut per: HashMap<String, f64> = HashMap::new();
        if let Some(days) = all["days"].as_object() {
            for (d, songs) in days {
                if !d.parse::<f64>().is_ok_and(|d| d >= from && d <= to) {
                    continue;
                }
                for (id, s) in songs.as_object().into_iter().flatten() {
                    *per.entry(id.clone()).or_default() += s.as_f64().unwrap_or(0.0);
                }
            }
        }
        let total = per.values().sum();
        let mut songs: Vec<(Value, f64)> = per
            .into_iter()
            .filter_map(|(id, s)| Some((all["songs"].get(&id)?.clone(), s)))
            .collect();
        songs.sort_by(|a, b| b.1.total_cmp(&a.1));
        (total, songs)
    }

    /// On repeat, once there is listening time: the most played songs of the period with their
    /// time, and the total ("You listened 3 hr 12 min").
    pub(super) fn refresh_listening(&mut self, window: f64) {
        let today = (local_ms() / DAY_MS).floor();
        let from = if window.is_finite() { today - (window / DAY_MS).round() + 1.0 } else { f64::NEG_INFINITY };
        let (total, songs) = self.listened(from, today);
        self.ui.set_on_repeat_time(if total >= 60.0 {
            format!("You listened {} in all", playlist_edit::total_time(total)).into()
        } else {
            SharedString::new()
        });
        if songs.is_empty() {
            return;
        }
        let top: Vec<(Value, f64)> = songs.into_iter().take(5).collect();
        self.on_repeat = top.iter().map(|(t, _)| t.clone()).collect();
        let rows = self.timed_rows(&top);
        self.ui.set_on_repeat(rows);
    }

    /// Rows whose artist line ends in the time listened: "Artist · 12 min 4 sec".
    fn timed_rows(&mut self, songs: &[(Value, f64)]) -> ModelRc<TrackRow> {
        let list: Vec<Value> = songs.iter().map(|(t, _)| t.clone()).collect();
        let rows = self.rows(&list);
        let rows: Vec<TrackRow> = rows
            .iter()
            .zip(songs)
            .map(|(mut r, (_, s))| {
                let time = playlist_edit::total_time(*s);
                r.artist = if r.artist.is_empty() { time.into() } else { format!("{} · {time}", r.artist).into() };
                r
            })
            .collect();
        ModelRc::new(VecModel::from(rows))
    }
}

pub(super) fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Whether another play starts to count: `heard` is (seconds heard in a row, plays counted so far).
fn play_due(heard: (f64, u32), len: f64) -> bool {
    let need = if len > 0.0 { (len / 2.0).min(30.0) } else { 30.0 };
    if len > 0.0 { heard.0 >= f64::from(heard.1) * len + need } else { heard.1 == 0 && heard.0 >= need }
}

/// Now, on the clock on the wall: milliseconds since 1970-01-01 local time.
pub(super) fn local_ms() -> f64 {
    now_ms() + f64::from(chrono::Local::now().offset().local_minus_utc()) * 1000.0
}

#[cfg(test)]
mod tests {
    use super::play_due;

    #[test]
    fn plays() {
        // 200 s song: at 30 s, then once per time through (repeat one)
        assert_eq!([29.0, 30.0].map(|s| play_due((s, 0), 200.0)), [false, true]);
        assert_eq!([200.0, 229.0, 230.0].map(|s| play_due((s, 1), 200.0)), [false, false, true]);
        // a short one at half; unknown length only once
        assert_eq!([9.0, 10.0].map(|s| play_due((s, 0), 20.0)), [false, true]);
        assert_eq!([play_due((30.0, 0), 0.0), play_due((9000.0, 1), 0.0)], [true, false]);
    }
}
