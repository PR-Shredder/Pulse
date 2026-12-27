//! Settings → Sync: the "Sync now" button on the phone and on the computer makes their playlists,
//! favorites, history, listening time and theme the same (pulse_core::playlist_sync decides how). They find each other and are encrypted as in Show
//! on Discord (discord.rs): same Wi-Fi, same 6-digit code.
//!
//! The phone always opens the door: it listens on a port and tells the computer which, and the
//! computer connects to it (Windows Firewall stops connections coming in, not going out). The
//! computer's button asks the phone to do that. The phone sends its library; the computer merges it
//! with its own and sends the result back.

use super::*;
use crate::{SyncData, SyncPart};
use pulse_core::{playlist_sync, presence};
use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};

/// the phone's library is ready on a port: {"port"}
pub(super) const KIND_READY: u8 = 3;
/// the computer's button: {"ask": when it was pressed}
const KIND_ASK: u8 = 4;
/// {"ids" (the phone's) or "id" (the computer's), "name", "asked": the computer's button started it, and the parts of `App::library`}
const KIND_LIBRARY: u8 = 5;

/// How long the two look for each other.
const LOOKING: Duration = Duration::from_secs(8);
/// What the Theme page sets, but for the background picture (a file) and what belongs to it.
const THEME: &[&str] = &[
    "pulse_theme_mode",
    "pulse_palette_style",
    "pulse_theme_accent",
    "pulse_theme_intensity",
    "pulse_adv_intensity_bg",
    "pulse_theme_brightness",
    "pulse_highlight_buttons",
    "pulse_text_alpha",
    "pulse_adv_cover_bg",
    "pulse_cover_bg_brightness",
];
/// The computer: the library as its last syncs left it, newest first ([{"id", ...}]): one for each
/// phone. The phone keeps the ids of its syncs, so the computer knows which one was theirs.
const BASES: &str = "pulse_sync_bases";
const IDS: &str = "pulse_sync_ids";
/// Settings → Sync: which way each part goes (see `playlist_sync::way`).
const WAYS: &str = "pulse_sync_ways";
/// {"at", "who"}
const LAST: &str = "pulse_last_sync";
/// The choices of a part, as the page lists them.
const CHOICES: [&str; 4] = ["both", "phone", "pc", "off"];
/// What the page lists: the part, its name, its icon, what both ways means for it, and the switch it had
/// before there were ways.
const PARTS: [(&str, &str, &str, &str, &str); 6] = [
    ("playlists", "Playlists", "M4 6H20M4 12H13M4 18H11M17 18V11L21 10M17 18a2 2 0 1 1-4 0a2 2 0 0 1 4 0", "The same playlists on both", "sync_library"),
    ("favorites", "Favorites", "M19 14c1.49-1.46 3-3.21 3-5.5A5.5 5.5 0 0 0 16.5 3c-1.76 0-3 .5-4.5 2c-1.5-1.5-2.74-2-4.5-2A5.5 5.5 0 0 0 2 8.5c0 2.3 1.5 4.05 3 5.5l7 7Z", "The same liked songs on both", "sync_library"),
    ("history", "History", "M22 12a10 10 0 1 1-20 0a10 10 0 1 1 20 0M12 6L12 12L16 14", "What you played on either", "sync_history"),
    ("stats", "Listening stats", "M5 20V13M12 20V5M19 20V10", "The time of both added up", "sync_history"),
    ("theme", "Theme", "M12 3C9 7 6 10 6 14.5a6 6 0 0 0 12 0C18 10 15 7 12 3Z", "The look you changed last", "sync_theme"),
    ("resume", "Continue listening", "M22 12a10 10 0 1 1-20 0a10 10 0 1 1 20 0M10 8.5L15.5 12L10 15.5Z", "Your last song, at the same spot", "sync_resume"),
];
/// shortcut: a phone not among the last 4 syncs counts as new (its listening time is added again);
/// keep one per device if more phones ever sync
const KEPT: usize = 4;

/// This is the phone ($PULSE_PHONE: a second Pulse on a computer plays the phone, for testing).
pub(super) fn is_phone() -> bool {
    cfg!(target_os = "android") || std::env::var_os("PULSE_PHONE").is_some()
}

fn send(s: &mut TcpStream, code: &str, body: &Value) -> std::io::Result<()> {
    let p = presence::seal(code, KIND_LIBRARY, body);
    s.write_all(&(p.len() as u32).to_le_bytes())?;
    s.write_all(&p)
}

fn receive(s: &mut TcpStream, code: &str) -> std::io::Result<Value> {
    let mut len = [0u8; 4];
    s.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len);
    if len > 64 << 20 {
        return Err(std::io::Error::other("too big"));
    }
    let mut p = vec![0u8; len as usize];
    s.read_exact(&mut p)?;
    match presence::open::<Value>(code, &p) {
        Some((KIND_LIBRARY, v)) => Ok(v),
        _ => Err(std::io::Error::other("the code is different")),
    }
}

fn patient(s: &TcpStream) -> std::io::Result<()> {
    s.set_nonblocking(false)?;
    s.set_read_timeout(Some(Duration::from_secs(20)))?;
    s.set_write_timeout(Some(Duration::from_secs(20)))
}

fn shout() -> std::io::Result<UdpSocket> {
    let u = UdpSocket::bind("0.0.0.0:0")?;
    u.set_broadcast(true)?;
    Ok(u)
}

/// The phone: opens the door, calls the computer until it comes, sends `mine`, gets the result.
fn meet(code: &str, to: &[SocketAddr], mine: &Value) -> Result<Value, String> {
    let e = |e: std::io::Error| format!("Sync stopped: {e}");
    let door = TcpListener::bind(("0.0.0.0", presence::PORT)).or_else(|_| TcpListener::bind("0.0.0.0:0")).map_err(e)?;
    door.set_nonblocking(true).map_err(e)?;
    let port = door.local_addr().map_err(e)?.port();
    let u = shout().map_err(e)?;
    let started = Instant::now();
    let mut called: Option<Instant> = None;
    while started.elapsed() < LOOKING {
        if called.is_none_or(|t| t.elapsed() > Duration::from_secs(1)) {
            called = Some(Instant::now());
            for a in to {
                let _ = u.send_to(&presence::seal(code, KIND_READY, &json!({ "port": port })), a);
            }
        }
        match door.accept() {
            Ok((mut s, _)) => {
                patient(&s).map_err(e)?;
                send(&mut s, code, mine).map_err(e)?;
                return receive(&mut s, code).map_err(e);
            }
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    Err("Couldn't find Pulse on your computer. Open it there, on the same Wi-Fi, and check the code".into())
}

/// The computer: the phone at `phone` is ready. On a thread of its own.
pub(super) fn answer(code: String, phone: SocketAddr) {
    later(|a| a.sync_looking.store(false, Ordering::Release));
    let r = (|| -> std::io::Result<()> {
        let mut s = TcpStream::connect_timeout(&phone, Duration::from_secs(5))?;
        patient(&s)?;
        let theirs = receive(&mut s, &code)?;
        let (tx, rx) = std::sync::mpsc::channel();
        later(move |a| {
            let _ = tx.send(a.sync_merge(&theirs));
        });
        let (mine, merged, for_phone) = rx.recv().map_err(std::io::Error::other)?;
        send(&mut s, &code, &for_phone)?;
        later(move |a| a.sync_adopt(&mine, &merged, "your phone"));
        Ok(())
    })();
    if let Err(e) = r {
        journal(&format!("sync: {e}"));
        later(move |a| a.sync_failed(&format!("Sync stopped: {e}")));
    }
}

/// Songs that are files on one device can't play on the other: they stay out of the sync.
fn is_file(t: &Value) -> bool {
    t.get("path").is_some() || t.get("isLocal").is_some_and(js::truthy)
}

/// Playlists as they travel: without files and pictures of this device.
fn shared(pls: &[Value]) -> Vec<Value> {
    pls.iter()
        .cloned()
        .map(|mut p| {
            p["tracks"] = js::list(p.get("tracks")).iter().filter(|t| !is_file(t)).cloned().collect();
            if js::str_or_empty(p.get("cover")).starts_with("file://")
                && let Some(o) = p.as_object_mut()
            {
                o.remove("cover");
            }
            p
        })
        .collect()
}

/// This device's own files back in a synced list, at their places.
fn with_files(merged: &[Value], own: &[Value]) -> Vec<Value> {
    let mut tracks = merged.to_vec();
    for (i, t) in own.iter().enumerate().filter(|(_, t)| is_file(t)) {
        tracks.insert(i.min(tracks.len()), t.clone());
    }
    tracks
}

/// The synced playlists with this device's own files and pictures back in.
fn with_own(merged: &[Value], old: &[Value]) -> Vec<Value> {
    let is = |p: &Value, q: &Value, k: &str| js::str_or_empty(p.get(k)).trim().to_lowercase() == js::str_or_empty(q.get(k)).trim().to_lowercase();
    merged
        .iter()
        .cloned()
        .map(|mut p| {
            // (the first sync gives a playlist the other side's id: then its name tells)
            let own = old
                .iter()
                .find(|o| is(o, &p, "id"))
                .or_else(|| old.iter().find(|o| is(o, &p, "name") && !merged.iter().any(|m| is(m, o, "id"))));
            let Some(own) = own else { return p };
            if js::str_or_empty(own.get("cover")).starts_with("file://") {
                p["cover"] = own["cover"].clone();
            }
            p["tracks"] = json!(with_files(js::list(p.get("tracks")), js::list(own.get("tracks"))));
            p
        })
        .collect()
}

impl App {
    /// The code both sides know: typed in on the phone, made on the computer.
    fn sync_code(&self) -> String {
        if is_phone() { self.discord_code() } else { presence::clean_code(self.store.get("pulse_discord_host_code").unwrap_or("")) }
    }

    /// "Sync now".
    pub(super) fn sync_now(&mut self) {
        self.sync_begin(None);
    }

    /// Which way each part goes, all of them named.
    fn sync_ways(&self) -> Value {
        let set = self.store.json(WAYS, json!({}));
        PARTS
            .iter()
            .map(|p| (p.0.to_string(), json!(if set[p.0].is_null() && !self.adv(p.4, true) { "off" } else { playlist_sync::way(&set, p.0) })))
            .collect::<serde_json::Map<_, _>>()
            .into()
    }

    /// The page: part `i` (-1: every part that is on) goes the way `CHOICES[way]`.
    pub(super) fn set_sync_way(&mut self, i: i32, way: i32) {
        let mut ways = self.sync_ways();
        let all_off = PARTS.iter().all(|p| ways[p.0] == "off");
        let to = json!(CHOICES[way.clamp(0, 3) as usize]);
        for (n, p) in PARTS.iter().enumerate() {
            if n as i32 == i || (i < 0 && (all_off || ways[p.0] != "off")) {
                ways[p.0] = to.clone();
            }
        }
        self.store.set_json(WAYS, &ways);
        self.persist();
        self.show_sync_page("");
    }

    /// Settings → Sync as it is now; `said`: what went wrong, instead of when the last sync was.
    pub(super) fn show_sync_page(&self, said: &str) {
        let ways = self.sync_ways();
        let parts: Vec<SyncPart> = PARTS
            .iter()
            .map(|p| {
                let way = CHOICES.iter().position(|c| ways[p.0] == *c).unwrap_or(0);
                let what = [p.3, "Goes to your PC, your phone stays as it is", "Goes to your phone, your PC stays as it is", "Not synced"][way];
                SyncPart { icon: p.2.into(), name: p.1.into(), what: what.into(), way: way as i32 }
            })
            .collect();
        let on: Vec<i32> = parts.iter().map(|p| p.way).filter(|w| *w != 3).collect();
        let last = self.store.json(LAST, json!({}));
        let status = if self.syncing {
            format!("Looking for your {}…", if is_phone() { "PC" } else { "phone" })
        } else if !said.is_empty() {
            said.to_string()
        } else if self.sync_code().len() != 6 {
            "Enter the code from your PC below to connect the two".to_string()
        } else if let Some(at) = last["at"].as_f64().and_then(|ms| chrono::DateTime::from_timestamp_millis(ms as i64)) {
            format!("Last synced with {} on {}", js::str_or_empty(last.get("who")), at.with_timezone(&chrono::Local).format("%-d %B at %H:%M"))
        } else {
            "Open Pulse on both, on the same Wi-Fi".to_string()
        };
        let ui = self.ui.global::<SyncData>();
        ui.set_all(on.first().copied().filter(|w| on.iter().all(|o| o == w)).unwrap_or(if on.is_empty() { 3 } else { -1 }));
        ui.set_parts(ModelRc::new(VecModel::from(parts)));
        ui.set_on_phone(is_phone());
        ui.set_busy(self.syncing);
        ui.set_status(status.into());
    }

    /// `asked`: the phone answers the computer's button, and does what is chosen there.
    fn sync_begin(&mut self, asked: Option<Value>) {
        let code = self.sync_code();
        if code.len() != 6 {
            self.toast("First enter the 6-digit code that Pulse on your computer shows here");
            return;
        }
        if self.syncing {
            return;
        }
        let ways = asked.clone().filter(Value::is_object).unwrap_or_else(|| self.sync_ways());
        if PARTS.iter().all(|p| playlist_sync::way(&ways, p.0) == "off") {
            self.toast("Everything is off. Choose what to sync first");
            return;
        }
        self.syncing = true;
        self.show_sync_page("");
        let to = self.link_targets();
        if is_phone() {
            self.toast("Looking for your computer…");
            let mine = self.library(&ways);
            let mut body = mine.clone();
            body["ids"] = json!(self.store.list(IDS));
            body["asked"] = json!(asked.is_some());
            body["ways"] = ways;
            std::thread::spawn(move || {
                let r = meet(&code, &to, &body);
                later(move |a| match r {
                    Ok(v) => a.sync_adopt(&mine, &v, &js::str_or_empty(v.get("name"))),
                    Err(e) => a.sync_failed(&e),
                });
            });
            return;
        }
        self.toast("Looking for your phone…");
        let looking = Arc::new(AtomicBool::new(true));
        self.sync_looking = looking.clone();
        std::thread::spawn(move || {
            let body = json!({ "ask": now_ms(), "ways": ways });
            let started = Instant::now();
            while looking.load(Ordering::Acquire) && started.elapsed() < LOOKING {
                if let Ok(u) = shout() {
                    for a in &to {
                        let _ = u.send_to(&presence::seal(&code, KIND_ASK, &body), a);
                    }
                }
                std::thread::sleep(Duration::from_secs(1));
            }
            if looking.load(Ordering::Acquire) {
                later(|a| a.sync_failed("Couldn't reach your phone. Open Pulse on it, on the same Wi-Fi, or press Sync now there"));
            }
        });
    }

    /// The phone: listens for the computer's button.
    pub(super) fn listen_for_sync(&self) {
        if !is_phone() {
            return;
        }
        std::thread::spawn(|| {
            let Ok(u) = UdpSocket::bind(("0.0.0.0", presence::PORT)) else { return };
            let mut buf = [0u8; 2048];
            loop {
                let Ok((n, from)) = u.recv_from(&mut buf) else {
                    std::thread::sleep(Duration::from_secs(1));
                    continue;
                };
                let p = buf[..n].to_vec();
                later(move |a| a.sync_asked(&p, from.ip()));
            }
        });
    }

    fn sync_asked(&mut self, packet: &[u8], from: IpAddr) {
        let Some((KIND_ASK, v)) = presence::open::<Value>(&self.sync_code(), packet) else { return };
        // it asks once a second until the phone answers: once is enough
        let ask = js::num_or_zero(v.get("ask"));
        if ask != self.sync_asked_at {
            self.sync_asked_at = ask;
            self.link.bridge = Some(SocketAddr::new(from, presence::PORT));
            self.sync_begin(Some(v["ways"].clone()));
        }
    }

    /// What travels: the parts that are on, without this device's own files.
    fn library(&mut self, ways: &Value) -> Value {
        let on = |part: &str| playlist_sync::way(ways, part) != "off";
        self.save_listening();
        let songs = |k: &str| -> Vec<Value> { self.store.list(k).into_iter().filter(|t| !is_file(t)).collect() };
        let theme: serde_json::Map<String, Value> = THEME.iter().map(|k| (k.to_string(), json!(self.store.get(k)))).collect();
        let mut out = json!({});
        if on("playlists") {
            out["playlists"] = json!(shared(&self.store.list(PLAYLISTS)));
        }
        if on("favorites") {
            out["favorites"] = json!(songs(FAVORITES));
        }
        if on("history") {
            out["history"] = json!(songs(HISTORY));
        }
        if on("stats") {
            out["listened"] = self.store.json(LISTENED, json!({}));
            out["plays"] = self.store.json(PLAYS, json!({}));
        }
        if on("theme") {
            out["theme"] = json!(theme);
        }
        if on("resume") {
            out["resume"] = self.left_off();
        }
        out
    }

    /// Continue listening: the queue, the song, how far, and when it was started ({} for a file).
    fn left_off(&self) -> Value {
        let Some(t) = self.current.as_ref().filter(|t| !is_file(t) && self.wrap_was.is_none()) else { return json!({}) };
        let from = self.index.map_or(0, |i| i.saturating_sub(250));
        let queue: Vec<&Value> = self.queue.iter().skip(from).take(500).filter(|t| !is_file(t)).collect();
        let id = canonical_id(t);
        json!({
            "index": queue.iter().position(|q| canonical_id(q) == id),
            "queue": queue,
            "position": if self.loaded { self.p_position() } else { self.resume.as_ref().map_or(0.0, |r| r.1) },
            "at": self.store.list(HISTORY).first().map_or(0.0, |t| js::num_or_zero(t.get("playedAt"))),
        })
    }

    /// The other device's song and queue, ready to play from where it was.
    pub(super) fn take_over(&mut self, r: &Value) {
        let queue = js::list(r.get("queue")).to_vec();
        let Some(i) = r["index"].as_u64().map(|i| i as usize).filter(|i| *i < queue.len()) else { return };
        let (t, pos) = (queue[i].clone(), js::num_or_zero(r.get("position")));
        self.player.stop();
        self.token += 1;
        (self.loaded, self.ended) = (false, false);
        self.queue = queue;
        self.index = Some(i);
        self.resume = Some((canonical_id(&t), pos));
        self.current = Some(t.clone());
        self.show_now(&t);
        self.ui.set_position(pos as f32);
        self.ui.set_position_text(clock_text(pos).into());
        self.load_lyrics(&t);
        self.save_queue();
    }

    /// The computer: its library as it is, what changes in it, and what goes back to the phone.
    fn sync_merge(&mut self, theirs: &Value) -> (Value, Value, Value) {
        // (an older Pulse on the phone sends no ways)
        let ways = theirs.get("ways").cloned().unwrap_or_else(|| self.sync_ways());
        let mine = self.library(&ways);
        // only a sync both sides remember tells what was removed since
        let base = self.store.list(BASES).into_iter().find(|b| js::list(theirs.get("ids")).contains(&b["id"]));
        // the theme of the device whose button was pressed, when both have their own
        let phone_theme = !theirs.get("asked").is_some_and(js::truthy);
        let (mut merged, mut for_phone, next) = playlist_sync::sync(base.as_ref(), &mine, theirs, &ways, phone_theme, &canonical_id);
        merged["next"] = next;
        if let Some(b) = &base {
            merged["base"] = b["id"].clone();
        }
        let id = json!(pulse_core::backup::new_playlist_id(now_ms() as u64, self.seed));
        for v in [&mut merged, &mut for_phone] {
            v["id"] = id.clone();
            v["ways"] = ways.clone();
        }
        for_phone["name"] = json!(std::env::var("COMPUTERNAME").unwrap_or_else(|_| "your PC".into()));
        (mine, merged, for_phone)
    }

    /// Both: the merged library takes the place of this device's, which was `sent`.
    fn sync_adopt(&mut self, sent: &Value, merged: &Value, who: &str) {
        self.syncing = false;
        let old = self.store.list(PLAYLISTS);
        let open = self.playlist.and_then(|i| old.get(i)).map(|p| js::str_or_empty(p.get("id")));
        // what changed here since it was sent stays
        // (an older Pulse on the computer sends no ways)
        let ways = merged.get("ways").cloned().unwrap_or_else(|| self.sync_ways());
        let now = self.library(&ways);
        // chosen on one device, shown on both
        self.store.set_json(WAYS, &ways);
        self.store.set_json(LAST, &json!({ "at": now_ms(), "who": who }));
        let new = playlist_sync::merge_library(Some(sent), &now, merged, false, &canonical_id);
        if is_phone() {
            let mut ids = self.store.list(IDS);
            ids.insert(0, merged["id"].clone());
            ids.truncate(KEPT);
            self.store.set_json(IDS, &Value::Array(ids));
        } else {
            let mut bases = self.store.list(BASES);
            // a part that is switched off now keeps its last state
            let mut base = bases.iter().find(|b| b["id"] == merged["base"]).cloned().unwrap_or(json!({}));
            for (k, v) in merged["next"].as_object().into_iter().flatten().filter(|(k, _)| *k != "resume") {
                base[k] = v.clone();
            }
            base["id"] = merged["id"].clone();
            bases.retain(|b| b["id"] != merged["base"]);
            bases.insert(0, base);
            bases.truncate(KEPT);
            self.store.set_json(BASES, &Value::Array(bases));
        }
        for k in [FAVORITES, HISTORY] {
            let part = if k == HISTORY { "history" } else { "favorites" };
            let Some(l) = new.get(part) else { continue };
            let mut l = with_files(js::list(Some(l)), &self.store.list(k));
            if k == HISTORY {
                l = playlist_sync::sort_history(l, &canonical_id);
                l.truncate(HISTORY_CAP);
            }
            self.store.set_json(k, &Value::Array(l));
        }
        for (part, k) in [("listened", LISTENED), ("plays", PLAYS)] {
            if let Some(l) = new.get(part) {
                self.store.set_json(k, l);
            }
        }
        if let Some(t) = new.get("theme") {
            for k in THEME {
                match t[k].as_str() {
                    Some(v) => self.store.set(k, v),
                    None => self.store.remove(k),
                }
            }
            self.apply_theme();
            self.apply_prefs();
        }
        if let Some(t) = &self.current {
            self.ui.set_now_favorite(self.favorite_keys().contains(&track_sort::favorite_track_key(t)));
        }
        let resume = if playlist_sync::way(&ways, "resume") == "both" { &new } else { merged };
        if let Some(r) = resume.get("resume").filter(|r| now.get("resume") != Some(r) && !self.p_is_playing() && !self.ui.get_busy()) {
            self.take_over(r);
        }
        let pls = new.get("playlists").map_or(old.clone(), |p| with_own(js::list(Some(p)), &old));
        self.playlist = open.and_then(|id| pls.iter().position(|p| js::str_or_empty(p.get("id")) == id));
        if self.playlist.is_none() && self.ui.get_page() == 5 {
            self.nav(0);
        }
        let done = format!("Synced with {who}: {}, {}", plural(pls.len(), "playlist"), plural(self.store.list(FAVORITES).len(), "favorite"));
        self.save_playlists(pls);
        self.refresh_settings();
        journal(&done);
        self.toast(&done);
    }

    fn sync_failed(&mut self, why: &str) {
        self.syncing = false;
        self.toast(why);
        self.show_sync_page(why);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_and_pictures_stay_on_their_device() {
        let old = [json!({ "id": "1", "name": "Mix", "cover": "file:///c.img", "tracks": [{ "id": "a" }, { "id": "f", "path": "/f.mp3" }, { "id": "b" }] })];
        let sent = shared(&old);
        assert_eq!(sent[0]["tracks"], json!([{ "id": "a" }, { "id": "b" }]));
        assert!(sent[0].get("cover").is_none());
        // it comes back with another id (the first sync) and a new song
        let merged = [json!({ "id": "9", "name": "mix", "tracks": [{ "id": "a" }, { "id": "b" }, { "id": "c" }] })];
        let back = with_own(&merged, &old);
        assert_eq!(back[0]["cover"], "file:///c.img");
        assert_eq!(back[0]["tracks"], json!([{ "id": "a" }, { "id": "f", "path": "/f.mp3" }, { "id": "b" }, { "id": "c" }]));
    }
}
