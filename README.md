# Duotone

Duotone is a free, unofficial fan remix of Pokémon Black 2 (English, game code IREO): every
battle a VGC-style double, Gyms that teach you how to beat them, its own battle engine, and co-op
with a friend. It runs in our own build of the melonDS emulator, on Android and Mac (Windows soon).

**You need your own Pokémon Black 2.** This repository contains none of the original game's files,
and the app contains none either: it builds Duotone from your own dump of your own cartridge, on
your device. Get the app and the step-by-step guide here: <the players' download page: link coming soon>

## What this repository is

The Duotone app is a modified melonDS, which is licensed under the GPL-3.0. This repository is the
**complete corresponding source of the app** we ship, as the GPL requires: the melonDS patch and
the scripts that build each app, and the Rust library linked into it (our battle engine and the
co-op networking, with the data files it compiles in). It is published for that reason, and for
the player pages in `docs/`. The rest of the project (the game patch's tools, data and DS code)
stays private.

- `emulator/`, `shaders/`: the emulator: our patch to melonDS 1.1 and its build scripts (Mac, Windows, Android), and the shaders the app loads
- `engine/`: the battle engine (Rust): the library the app links (`engine/capi`), with its core, host and on-device file maker
- `src/`: the data files the battle engine compiles in (affixes, items, types, level cap, species settings, AI levels, our battle messages, the dungeons' wild settings, the sprite credits)
- `coop/`: co-op networking (Rust): the client in the app, its protocol, and the relay it can host
- `art/`, `tools/`: packaging the apps: bundle, checks, third-party notices, Mac / Windows release scripts, the app icon
- `docs/`: pages for players: getting started, what's different, affixes and rarity, dungeons

## Building the app

1. melonDS: `emulator/build_melonds.sh` (Mac, or Windows from Git Bash) fetches melonDS 1.1 from
   github.com/melonDS-emu/melonDS, applies `emulator/melonds-overlay.patch` and builds it with our
   Rust library; `emulator/android/build.sh` builds the Android app, `emulator/windows/` the Windows one.
2. The Rust library: `engine/setup.sh` fetches the battler battle engine (MIT, our fork, pinned to a
   commit), then `cargo build --release` in `engine/capi` makes `libduo_engine_c.a` (it carries the
   co-op client from `coop/` too). Needs the Rust nightly named in `engine/rust-toolchain.toml`.
3. Packaging: `tools/release/` (bundle, checks, notices).

The game patch itself (`Duotone.bps`) is data the app applies to your own Black 2; it isn't built
from this repository.

## Licences

Our code is GPL-3.0-or-later; melonDS is GPL-3.0 (`LICENSE`). Third-party parts and their licences
are listed in `NOTICE` (and `notices/<platform>/THIRD_PARTY_NOTICES.txt` for each app, when present).

Pokémon and all related names are trademarks of Nintendo, Game Freak, Creatures and The Pokémon
Company. Duotone is not affiliated with or endorsed by them.
