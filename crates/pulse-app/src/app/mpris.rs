//! Linux: MPRIS, what desktops and bars show as "now playing" and send the media keys to.
//! https://specifications.freedesktop.org/mpris-spec/latest/

use super::{App, MediaInfo, bring_back, close_now, journal, later};
use slint::ComponentHandle;
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{ObjectPath, Value};

const PATH: &str = "/org/mpris/MediaPlayer2";
const TRACK: ObjectPath<'static> = ObjectPath::from_static_str_unchecked("/app/pulse/track");

struct Root;

#[zbus::interface(name = "org.mpris.MediaPlayer2")]
impl Root {
    fn raise(&self) {
        later(|a| {
            let _ = a.ui.as_weak().upgrade_in_event_loop(|ui| bring_back(&ui));
        });
    }
    fn quit(&self) {
        let _ = slint::invoke_from_event_loop(close_now);
    }
    #[zbus(property)]
    fn can_quit(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_raise(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn has_track_list(&self) -> bool {
        false
    }
    #[zbus(property)]
    fn identity(&self) -> &str {
        "Pulse"
    }
    /// The name of pulse.desktop.
    #[zbus(property)]
    fn desktop_entry(&self) -> &str {
        "pulse"
    }
    #[zbus(property)]
    fn supported_uri_schemes(&self) -> Vec<String> {
        Vec::new()
    }
    #[zbus(property)]
    fn supported_mime_types(&self) -> Vec<String> {
        Vec::new()
    }
}

struct Player {
    info: MediaInfo,
    at: Instant,
}

impl Player {
    fn secs(&self) -> f64 {
        let gone = if self.info.playing { self.at.elapsed().as_secs_f64() } else { 0.0 };
        let p = self.info.position + gone;
        if self.info.duration > 0.0 { p.min(self.info.duration) } else { p }
    }
}

/// Runs it in the app and tells the desktop at once what came of it.
fn ask(f: impl FnOnce(&mut App) + Send + 'static) {
    later(move |a| {
        f(a);
        let (playing, pos) = (a.p_is_playing(), a.p_position());
        a.publish_media(playing, pos);
    });
}

fn micros(secs: f64) -> i64 {
    (secs * 1e6) as i64
}

#[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
impl Player {
    fn next(&self) {
        ask(|a| a.next(true));
    }
    fn previous(&self) {
        ask(App::prev);
    }
    fn pause(&self) {
        ask(|a| a.p_pause());
    }
    fn stop(&self) {
        ask(|a| a.p_pause());
    }
    fn play_pause(&self) {
        ask(App::toggle_play);
    }
    fn play(&self) {
        ask(|a| {
            if !a.p_is_playing() {
                a.toggle_play();
            }
        });
    }
    /// Past the end is the next song, as the specification has it.
    fn seek(&self, offset: i64) {
        let to = self.secs() + offset as f64 / 1e6;
        if self.info.duration > 0.0 && to > self.info.duration {
            self.next();
        } else {
            ask(move |a| a.p_seek(to.max(0.0)));
        }
    }
    fn set_position(&self, _track: ObjectPath<'_>, position: i64) {
        let to = position as f64 / 1e6;
        if to >= 0.0 && to <= self.info.duration {
            ask(move |a| a.p_seek(to));
        }
    }
    fn open_uri(&self, _uri: &str) {}
    #[zbus(signal)]
    async fn seeked(emitter: &SignalEmitter<'_>, position: i64) -> zbus::Result<()>;

    #[zbus(property)]
    fn playback_status(&self) -> &str {
        if self.info.playing { "Playing" } else { "Paused" }
    }
    #[zbus(property)]
    fn metadata(&self) -> HashMap<&str, Value<'_>> {
        let i = &self.info;
        let mut m = HashMap::from([
            ("mpris:trackid", Value::from(TRACK)),
            ("xesam:title", Value::from(i.title.as_str())),
            ("xesam:artist", Value::from(vec![i.artist.as_str()])),
        ]);
        if i.duration > 0.0 {
            m.insert("mpris:length", Value::from(micros(i.duration)));
        }
        if i.artwork_url.starts_with("http") || i.artwork_url.starts_with("file:") {
            m.insert("mpris:artUrl", Value::from(i.artwork_url.as_str()));
        }
        m
    }
    #[zbus(property(emits_changed_signal = "false"))]
    fn position(&self) -> i64 {
        micros(self.secs())
    }
    #[zbus(property)]
    fn volume(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn minimum_rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn maximum_rate(&self) -> f64 {
        1.0
    }
    #[zbus(property)]
    fn can_go_next(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_go_previous(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_play(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_pause(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_seek(&self) -> bool {
        true
    }
    #[zbus(property)]
    fn can_control(&self) -> bool {
        true
    }
}

fn serve(first: MediaInfo, rx: &Receiver<MediaInfo>) -> zbus::Result<()> {
    let bus = zbus::blocking::connection::Builder::session()?
        .serve_at(PATH, Root)?
        .serve_at(PATH, Player { info: first, at: Instant::now() })?
        .name("org.mpris.MediaPlayer2.pulse")?
        .build()?;
    let player = bus.object_server().interface::<_, Player>(PATH)?;
    let emitter = player.signal_emitter();
    for info in rx {
        let mut p = player.get_mut();
        let jumped = (info.position - p.secs()).abs() > 1.5;
        let status = info.playing != p.info.playing;
        let song = (&info.title, &info.artist, &info.artwork_url) != (&p.info.title, &p.info.artist, &p.info.artwork_url)
            || info.duration != p.info.duration;
        let at = micros(info.position);
        *p = Player { info, at: Instant::now() };
        zbus::block_on(async {
            if song {
                p.metadata_changed(emitter).await?;
            }
            if status {
                p.playback_status_changed(emitter).await?;
            }
            if jumped {
                Player::seeked(emitter, at).await?;
            }
            zbus::Result::Ok(())
        })?;
    }
    Ok(())
}

/// Hands what plays to the desktop, on a thread of its own: it's there from the first song on.
pub(super) fn media() -> Box<dyn Fn(&MediaInfo)> {
    let tx: std::cell::OnceCell<Sender<MediaInfo>> = std::cell::OnceCell::new();
    Box::new(move |i| {
        let tx = tx.get_or_init(|| {
            let (tx, rx) = channel::<MediaInfo>();
            std::thread::spawn(move || {
                let Ok(first) = rx.recv() else { return };
                if let Err(e) = serve(first, &rx) {
                    journal(&format!("mpris: {e}"));
                }
            });
            tx
        });
        let _ = tx.send(i.clone());
    })
}
