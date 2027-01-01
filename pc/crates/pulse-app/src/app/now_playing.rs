//! Mac: what plays, in Control Center's Now Playing, and the media keys.

use super::{App, MediaInfo, journal, later};
use souvlaki::{MediaControlEvent as Ev, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig, SeekDirection};
use std::cell::RefCell;
use std::time::Duration;

fn asked(ev: Ev) {
    later(move |a| {
        match ev {
            Ev::Play if !a.p_is_playing() => a.toggle_play(),
            Ev::Pause | Ev::Stop if a.p_is_playing() => a.p_pause(),
            Ev::Toggle => a.toggle_play(),
            Ev::Next => a.next(true),
            Ev::Previous => a.prev(),
            Ev::SetPosition(p) => a.p_seek(p.0.as_secs_f64()),
            Ev::Seek(d) => skip(a, d, 10.0),
            Ev::SeekBy(d, by) => skip(a, d, by.as_secs_f64()),
            _ => {}
        }
        // at once: the bar there jumps back otherwise
        let (playing, pos) = (a.p_is_playing(), a.p_position());
        a.publish_media(playing, pos);
    });
}

fn skip(a: &mut App, d: SeekDirection, secs: f64) {
    let by = if d == SeekDirection::Forward { secs } else { -secs };
    a.p_seek((a.p_position() + by).max(0.0));
}

fn start() -> Result<MediaControls, souvlaki::Error> {
    let mut c = MediaControls::new(PlatformConfig { display_name: "Pulse", dbus_name: "pulse", hwnd: None })?;
    c.attach(asked)?;
    Ok(c)
}

/// Hands what plays to macOS, from the first song on. Called on the main thread, as macOS wants.
pub(super) fn media() -> Box<dyn Fn(&MediaInfo)> {
    let state: RefCell<Option<(Option<MediaControls>, MediaInfo)>> = RefCell::new(None);
    Box::new(move |i| {
        let mut s = state.borrow_mut();
        let (controls, last) = s.get_or_insert_with(|| {
            let c = start().map_err(|e| journal(&format!("now playing: {e:?}"))).ok();
            (c, MediaInfo::default())
        });
        let Some(c) = controls else { return };
        // the cover is fetched again every time, so only for another song (or once its length is known)
        if (&i.title, &i.artist, &i.artwork_url) != (&last.title, &last.artist, &last.artwork_url) || i.duration != last.duration {
            let _ = c.set_metadata(MediaMetadata {
                title: Some(&i.title),
                artist: Some(&i.artist),
                album: None,
                cover_url: Some(i.artwork_url.as_str()).filter(|u| u.starts_with("http") || u.starts_with("file:")),
                duration: (i.duration > 0.0).then(|| Duration::from_secs_f64(i.duration)),
            });
        }
        let progress = Some(MediaPosition(Duration::from_secs_f64(i.position.max(0.0))));
        let _ = c.set_playback(if i.playing { MediaPlayback::Playing { progress } } else { MediaPlayback::Paused { progress } });
        *last = i.clone();
    })
}
