# Pulse for computers

A music player for Windows, Mac and Linux (and Android): YouTube, YouTube Music and SoundCloud search, your own music files,
playlists, favorites, synced lyrics, an audio sheet with speed, pitch, EQ presets and a sleep timer,
themes, background pictures and profiles. It is a native rewrite in Rust of
[Pulse 1.3.10](LEGAL.md) (originally a JavaScript/Capacitor app), made to look and behave like the
original's phone version while using far less battery.

[![Made with Slint](https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg)](https://slint.dev)

How to install and release it: [the README of the whole](../README.md).

## Show on Discord

Pulse for PC can show what you play as your Discord status ("Listening to Pulse", with title, artist,
cover and the time bar), both songs played here and songs played on your phone:

1. With Discord open on the PC: Pulse → **Settings → Integrations → Show on Discord**, switch it on.
   The same group shows a 6-digit code for your phone ("New code" makes another).
2. On the phone: **Settings → Integrations → Show on Discord**, switch it on and enter that code.

Keep Pulse open on the PC (minimized is fine), with the phone on the same Wi-Fi. The first time,
Windows may ask whether Pulse may use the network: allow it on private networks. When both play, the
PC's song wins.

## What's in it

[PARITY.md](PARITY.md) lists every setting and screen of the original and where each stands: ported,
partly ported (with what's missing), or not possible as it was (with the closest equivalent).

```
crates/pulse-core    pure logic, ported 1:1 and checked against the original's recorded results
crates/pulse-net     YouTube / YouTube Music / SoundCloud search and audio, HLS, LRCLIB lyrics
crates/pulse-audio   decoding (symphonia), the EQ chain, speed and pitch, output (cpal / AAudio)
crates/pulse-store   the original's storage keys in one JSON file; profiles; backups
crates/pulse-app     the Slint UI and controller; the Android entry point and JNI bridge
android/             the Java layer: media session, notification, audio focus, screen-off player,
                     file picker, update installer; Gradle files
app-cases/           recorded results of the original's JavaScript, for the parity tests
```

The original JavaScript app is in this repository's history (the first commit), as the reference the
Rust code was checked against.

## Build

Needs Rust, the Android SDK (platform 35, build-tools 35), **NDK r30** (Skia needs its libc++), Java 17
and Gradle 8.9+.

```bash
export ANDROID_HOME=~/Android/Sdk
export ANDROID_NDK_HOME=$ANDROID_HOME/ndk/30.0.16248370
./build-android.sh release     # -> dist/pulse-<version>.apk
```

Release builds are signed with the Pulse release key when `PULSE_SIGNING_ENV` points at its
`signing.env` (kept outside the repository, never committed); otherwise with the debug key, which can't
update an installed release.

On a computer (for development): `cargo run -p pulse-app --release` (Linux needs
`libasound2-dev libfontconfig1-dev libxkbcommon-dev`).

## Tests

```bash
cargo test --workspace
```

The parity tests replay thousands of results recorded from the original's JavaScript
(`app-cases/*.jsonl`) against the Rust ports: search text, sorting, backups, playlists, profiles, the
theme engine and more.

## License

MIT, see [LICENSE](LICENSE). Pulse is a player for private listening; see [LEGAL.md](LEGAL.md).
The UI is built with [Slint](https://slint.dev) under its royalty-free license.
