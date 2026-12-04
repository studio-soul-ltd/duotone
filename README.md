<div align="center">

<img src=".github/readme/duotone.png" alt="Duotone" width="640">

### Black 2, played like VGC. With a friend.

A free, fan-made remix of Pokémon Black 2. Every battle is a double, every Gym teaches you how to
beat it, and you can play the whole thing with a friend.

<a href="https://github.com/studio-soul-ltd/duotone/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/studio-soul-ltd/duotone?style=for-the-badge&labelColor=181b25&color=6ea8ff&label=release"></a> <img alt="Android, Windows, Mac" src="https://img.shields.io/badge/Android%20%C2%B7%20Windows%20%C2%B7%20Mac-ff7aa8?style=for-the-badge&labelColor=181b25"> <a href="LICENSE"><img alt="GPL-3.0" src="https://img.shields.io/badge/licence-GPL--3.0-7fd99a?style=for-the-badge&labelColor=181b25"></a>

**[Download](https://github.com/studio-soul-ltd/duotone/releases/latest)** · **[What's different](docs/whats-different.md)** · **[Get started](docs/download.md)** · **[Report a bug](https://github.com/studio-soul-ltd/duotone/issues)**

<img src=".github/readme/divider.svg" alt="" width="100%">

</div>

<p align="center"><img src=".github/readme/media/kyurem_save.gif" alt="The save screen, with Black Kyurem moving behind the slots" width="100%"></p>

## What it is

Duotone is Black 2 with the same region and the same story. Everything around the battles is new.

Every trainer battle is a double, the way competitive players (VGC) play it. Every Gym has a style,
and the trainers on the way there drop clues on how to beat it. Wild Pokémon can roll extras of
their own. You can play with a friend, each on your own game and save.

Battles run on our own engine, written in Rust. It's in this repository.

<p align="center"><img src=".github/readme/media/battle_targets.gif" alt="Choosing a target in a double battle, each foe showing how hard the move hits" width="100%"></p>

<table>
  <tr><td width="50%"><img src=".github/readme/card-doubles.svg" alt="Every battle a double" width="100%"></td><td width="50%"><img src=".github/readme/card-damage.svg" alt="See the damage" width="100%"></td></tr>
  <tr><td width="50%"><img src=".github/readme/card-rarity.svg" alt="Rare Pokémon" width="100%"></td><td width="50%"><img src=".github/readme/card-clues.svg" alt="Gyms that teach you" width="100%"></td></tr>
  <tr><td width="50%"><img src=".github/readme/card-coop.svg" alt="Play it together" width="100%"></td><td width="50%"><img src=".github/readme/card-devices.svg" alt="Phone and computer" width="100%"></td></tr>
</table>

### Rarer than shiny

Wild Pokémon, and some trainers' teams, can roll a **rarity tier** with **affixes**. These are
extra effects in battle, from a small edge to something that changes the fight. The rarer the tier,
the more it carries. The whole list is in [Affixes and rarity](docs/affixes.md).

<p align="center"><img src=".github/readme/rarity.svg" alt="The four rarity tiers: Trained, Gifted, Champion, Legendary" width="100%"></p>

<p align="center"><img src=".github/readme/media/rare_glow.gif" alt="A Legendary-tier Riolu appearing with an amber shower of light" width="100%"></p>


### Play it together

Two players, two games, one world. You each keep your own save, and you can fight wild Pokémon and
trainers side by side. It runs on the same Wi-Fi, with no server. Playing over the internet comes
later.

<p align="center"><img src=".github/readme/media/coop_follow.gif" alt="Two players walking along Route 20 together" width="100%"></p>

### Menus, redrawn

The Bag, the shops, the summary cards and the X menu are all redrawn. The Route Pokédex is a map
of Unova. Touch, a controller and a keyboard all work, on a phone or a computer.

<p align="center"><img src=".github/readme/media/xmenu_map.gif" alt="Opening the X menu, then the route Pokédex as a map of Unova" width="100%"></p>

### New places

Two new areas sit before the first Gym. Each has its own rules, rare Pokémon and a boss at the end.
No spoilers here. Read [Dungeons](docs/dungeons.md) when you're ready.

### Seasons

It stops at the first Gym for now. After that, new content comes in seasons, about every two to
three weeks. Each one adds something: places, Gyms, ways to play. Think Path of Exile 2, not
World of Warcraft or Final Fantasy 14. It's a single-player game with co-op for a friend. It
isn't an MMO and I'm not trying to make one. It's free and always will be.

<img src=".github/readme/divider.svg" alt="" width="100%">

## Get it

<p align="center"><img src=".github/readme/how-it-works.svg" alt="How it works: your Black 2, the Duotone app, play" width="100%"></p>

**You need your own Pokémon Black 2**, the English version (game code IREO). We never hand out the
game, and neither this repository nor the app contains any of it. The app builds Duotone from a dump
of your own cartridge, on your device. Nothing is sent anywhere.

| | Download | Needs |
|---|---|---|
| **Android** | [Duotone for Android (`.apk`)](https://github.com/studio-soul-ltd/duotone/releases/latest) | Android 9 or newer |
| **Windows** | [Installer (`.exe`) or `.zip`](https://github.com/studio-soul-ltd/duotone/releases/latest) | Windows 10 or 11, 64-bit |
| **Mac** | [Duotone for Mac (`.zip`)](https://github.com/studio-soul-ltd/duotone/releases/latest) | Apple Silicon, macOS 26 or newer |

The game runs up to the first Gym for now. I'd rather have the start polished than the whole game
half done, so later Gyms come as updates.
Step by step: [Download and get started](docs/download.md).

### Found a problem?

**[Open an issue](https://github.com/studio-soul-ltd/duotone/issues/new/choose)**. That's the best way to tell us. Say what you were
doing, what you expected and what happened, and which device you're on. A screenshot or a short
video helps a lot. In the game, **More → Debug report** (or F11 on a computer) saves a report you
can attach. It holds the game's state and no personal details.

Ideas and questions are welcome there too.

<img src=".github/readme/divider.svg" alt="" width="100%">

## What this repository is

The Duotone app is a modified melonDS, which is licensed under the GPL-3.0. This repository is the
**complete corresponding source of the app** we ship, as the GPL requires. It holds the melonDS
patch, the scripts that build each app, and the Rust library linked into it: our battle engine and
the co-op networking, with the data files they compile in. It also holds the player pages in
`docs/`. The rest of the project (the game patch's tools, data and DS code) stays private.

- `emulator/`, `shaders/`: the emulator: our patch to melonDS 1.1 and its build scripts (Mac, Windows, Android), and the shaders the app loads
- `engine/`: the battle engine (Rust): the library the app links (`engine/capi`), with its core, host and on-device file maker
- `src/`: the data files the battle engine compiles in (affixes, items, types, level cap, species settings, AI levels, our battle messages, the dungeons' wild settings, the sprite credits)
- `coop/`: co-op networking (Rust): the client in the app, its protocol, and the relay it can host
- `art/`, `tools/`: packaging the apps: bundle, checks, third-party notices, Mac / Windows release scripts, the app icon
- `.github/`: the README's pictures: the Duotone logo and its cards
- `docs/`: pages for players: getting started, what's different, affixes and rarity, dungeons

<details>
<summary><b>Building the app</b></summary>

1. **melonDS.** `emulator/build_melonds.sh` (Mac, or Windows from Git Bash) fetches melonDS 1.1 from
   github.com/melonDS-emu/melonDS, applies `emulator/melonds-overlay.patch` and builds it with our
   Rust library. `emulator/android/build.sh` builds the Android app. `emulator/windows/` builds
   the Windows one.
2. **The Rust library.** `engine/setup.sh` fetches the battler battle engine (MIT, our fork, pinned
   to a commit). Then `cargo build --release` in `engine/capi` makes `libduo_engine_c.a`, which
   carries the co-op client from `coop/` too. It needs the Rust nightly named in
   `engine/rust-toolchain.toml`.
3. **Packaging.** `tools/release/` has the bundle, the checks and the notices.

The game patch itself (`Duotone.bps`) is data the app applies to your own Black 2. It isn't built
from this repository.

</details>

## Thanks

- **[melonDS](https://melonds.kuribo64.net/)**, the emulator Duotone is built on (GPL-3.0).
- **[battler](https://github.com/jackson-nestelroad/battler)** by Jackson Nestelroad, the battle
  engine our battles run on (MIT). We use [our fork](https://github.com/studio-soul-ltd/battler).
- **The Smogon Sprite Project contributors**, for the Gen 6+ battle sprites.
- Everyone else in `NOTICE` and the app's Credits screen.

## Licences

Our code is GPL-3.0-or-later, and melonDS is GPL-3.0 (`LICENSE`). Third-party parts and their
licences are in `NOTICE`, and in `notices/<platform>/THIRD_PARTY_NOTICES.txt` for each app when
present.

<sub>Duotone is a free, unofficial fan project. Pokémon and all related names are trademarks of
Nintendo, Game Freak, Creatures and The Pokémon Company. Duotone is not affiliated with or endorsed
by them, and it contains none of their game.</sub>
