# Nebula for webOS (native beta)

This folder of [nebula-player](https://github.com/retrocodes12/nebula-player) is the native app's home since
2026-12-08 (its history came along from the nebula-webos-native repository). Commands below run from here,
`webos-native/`; the TV package is built by the repository's *Build the native webOS package* workflow
(`.github/workflows/build-webos-native.yml`) and released as `native-v<version>`.

Nebula's TV app drawn natively on LG webOS TVs: Rust, SDL2 and OpenGL ES 2,
no browser. It reads the same Nebula Profile as every other Nebula app (add-ons,
Continue Watching, My List, settings), and plays through the TV's own decoders.

This is a beta. The regular webOS app (the web player) stays as it is; this
one installs beside it as **Nebula Beta** (`com.nebula.player.native`).

## Install

In Homebrew Channel on the TV, open the Nebula repository
(`https://retrocodes12.github.io/nebula-player/apps.json`) and install
**Nebula Beta**. Sign in with the code it shows, from your phone.

## What it does

- Home with your add-ons' rows, title pages, stream lists, search, My List, a guide
- Its own buffering engine, DASH (ClearKey included) and HLS (AES-128 included)
- A dropped stream picked up again at the same second
- Subtitles from add-ons and from the file, in any script
- Next episode, skip intro, sleep timer, quality, speed, picture size, watch party
- The Magic Remote's pointer on every screen

## Build

- Laptop: `cargo build --release`, then `target/release/nebula-native --script "wait:6,shot:/tmp/a.png" --exit` under `xvfb-run`.
- TV package: `scripts/build-webos.sh` (needs the webOS toolchain and Docker; see the script).
