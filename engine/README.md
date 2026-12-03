# Duotone battle engine (Rust)

Every battle's rules, run by our emulator instead of by the game. The game keeps its battle
screens (what you see, the menus you pick from); the engine decides what happens: damage,
abilities, items, Mega Evolution, who wins, what you get for it. Why: [the decision
(ADR 0001)](../docs/adr/0001-battles-on-the-battle-engine.md). How the game's side works and
where the engine plugs in: [docs/BATTLE_ENGINE.md](../docs/BATTLE_ENGINE.md).

We build on **battler** (github.com/jackson-nestelroad/battler, MIT): a Rust Pokémon battle
engine that knows every move, ability and item through Gen 9, with singles, doubles, triples,
multi battles, Mega Evolution, wild battles, catching and EXP. We use it as a library at a
fixed commit; our own rules go round it. The commit is on **our fork**,
github.com/studio-soul-ltd/battler branch `foresight-clone` (`3940c8ea`, made by our side project
Foresight): upstream `2126bc4a8` plus exact copies of a battle (`Battle::try_clone`, for the
Foe AI to look ahead), a fixed hasher (a battle is a pure function of its seed and choices) and
three speed fixes (a turn ~14.4 → ~8.9 ms in our bench). Rules are unchanged.

```text
 the game's battle setup ──► translator (Engine 2) ──► Setup ──► Engine::start ──► Battle
 the player's taps        ──► translator            ──► "move 0,mega" ──► Battle::choose
 the game's battle screens ◄── translator           ◄── log lines ("mega|mon:…") ◄── Battle::new_log
```

| Folder | What it is | Start reading at |
|---|---|---|
| `core/` | Our wrapper round battler: load the data (`src/data.rs`, our own copy of battler's data store without its networking parts), describe a battle in our words, start it, send choices, read the log | `src/lib.rs`, then `src/data.rs`, `tests/battles.rs` |
| `core/src/names.rs` | The name table: the game's numbers (species + form, moves, abilities, items, natures, types, genders) ↔ battler's names. The table itself is `core/data/names.json`, written by `tools/engine/names.py` | `src/names.rs`, then `tests/names.rs` |
| `core/src/affixes.rs` | Affixes (Engine 9): the tunable table `src/affixes.json`, each affix's rule (`core/data/affix_effects.json`, fxlang) as a battler condition, wild rolls, hand-set sets, the bytes in a Pokémon's record | `src/affixes.rs`, then `tests/affixes.rs` |
| `core/src/party.rs` | One game Pokémon as plain numbers (`PartyMon`), into battler (`to_battler`) and back out after the battle (`Battle::party_after` → `MonAfter`, `apply_to`) | `src/party.rs`, then `tests/parties.rs` |
| `core/src/record.rs` + `host/src/recorder.rs` | **Battle logs and replays** (Engine 11): every battle's record (setup with its seed, every choice, the log), the recorder that keeps the last few for debug reports, `Engine::replay` (and `examples/replay.rs`, `make replay R=<report>`) | `core/src/record.rs`, then `tests/replay.rs`, `host/src/recorder.rs`, `host/src/host/record.rs` |
| `core/src/ai/` | **The Foe AI** (Engine 6): each foe's AI level (Wild random, Route rules of thumb, Gym one turn ahead on fair copies of the battle, Leader Gym + switching); `view.rs` makes the fair copy (the other side's unseen moves / item / ability / EVs guessed, new dice), `seen.rs` reads what the log showed | `src/ai/mod.rs`, then `src/ai/view.rs`, `tests/ai.rs` |
| `host/` | The host: one game battle run on the engine through the game's relay module (mailbox `IRONENGN`). The server command codec (`scq.rs`), **the translator** (`translate.rs`: the engine's log lines → the game's server commands; the authoritative one, ported from tools/engine/translate.py), the game's party Pokémon bytes (`gamemon.rs`), the mailbox (`mailbox.rs`), the rewards (`rewards.rs`: EXP with the level cap and its bank, EVs, the Amulet Coin: Engine 3) and the state machine (`host.rs`: `Host::step`, a snapshot in, a request out) | `src/lib.rs`, then `src/scq.rs`, `src/gamemon.rs`, `src/translate.rs`, `src/rewards.rs`, `src/host.rs`; tests `tests/translate.rs`, `tests/translate_round3.rs`, `tests/host.rs` |
| `capi/` | The C API melonDS calls (`libduo_engine_c.a`, declared in `include/duo_engine.h`): battles as JSON text across the border, and the host (`duo_host_*`: mailbox bytes in, a request struct out) | `src/lib.rs` (after coop/client/src/ffi.rs), then `tests/capi.rs` |
| `ondevice/` | The app's ROM-made files (battle_data.tsv, icons, the save screen's Kyurem + cry) made on the player's device from their own ROM, the same as the Mac's tools make them; C API `duo_ondevice_*` in `capi/src/ondevice.rs` (docs/ON_DEVICE_FILES.md) | `src/lib.rs`, then `nds.rs`, `text.rs`, `battle_data.rs`, `icons.rs`, `kyurem.rs`, `check.rs`, `tests/mac_identity.rs` |
| `vendor/apicula/` | apicula (0BSD), trimmed to a library: Nitro models to glTF in memory (for `ondevice`); not held to our style | `src/lib.rs` (what changed from upstream) |

Every file explains itself as it goes, with **"Rust note:"** comments wherever a Rust feature
appears for the first time (the co-op code's [README](../coop/README.md) has the basics:
read that first if you're new to Rust).

## Setting up

```sh
make engine-setup     # fetches battler (our fork) at our commit into third_party/battler, and the Rust it needs;
                      # an older checkout of upstream is moved over to the fork
make engine-test      # the quick loop (~4 s rebuild after a one-line edit, ~10 s of tests) + clippy
make engine-test-full # everything as the game builds it (--release), incl. the slow Gym AI check
                      # (~80 s): run it before committing engine / AI changes (~2.5 min in all)
make engine-bench     # times 200 random double battles
make engine-play      # builds examples/play.rs: a battle from another program, JSON lines in and out
```

battler needs a **nightly** Rust compiler (one of its own small crates, zone-alloc, uses
features stable Rust doesn't have yet). `rust-toolchain.toml` pins one dated nightly, which
rustup picks up by itself. Homebrew's `cargo` ignores that file, so the Makefile puts rustup's
first on the PATH (`/opt/homebrew/opt/rustup/bin`; `brew install rustup` if it's missing).

**Quick vs full tests.** `make engine-test` builds with the `quick` profile (`Cargo.toml`: release
optimisation, but incremental, so only what changed is recompiled; the shipped library still
comes from `--release`), skips building the examples (clippy still checks them) and leaves out
the one test marked `#[ignore = "full run only…"]` (`gym_beats_route`: 80 timed Gym AI battles).
`make engine-test-full` runs every check in `--release`, then that test alone (its decisions
are timed, so nothing runs beside it). Both use **cargo-nextest** when it's installed
(`cargo install cargo-nextest --locked`, or the prebuilt binary in `~/.cargo/bin`): each test in
its own process on every core, with each test's time in `target/nextest/default/junit.xml`
(handy for finding slow ones); without it, plain `cargo test`. A test that loops over
independent seeds can run them on threads (`std::thread::scope`, as `copies.rs` / `battles.rs`
do): same checks, a fraction of the time.

## Trying it

```sh
cd engine
cargo test --profile quick                    # whole battles: Mega Charizard X / Y, a wild battle, 30 random doubles
cargo run --release --example bench -- 300    # speed
```

A battle in code:

```rust
let engine = Engine::load_default()?;            // the data, once (about 0.25 s)
let mut battle = engine.start(&setup)?;          // setup: format, seed, Mega on/off, two sides
battle.choose("me", "move 0,mega")?;             // Mega Evolve, then the first move
battle.choose("foe", "move 1,1")?;               // the second move, at target 1
let copy = battle.try_clone()?;                  // an exact copy (random rolls too), ~0.05 ms
for line in battle.new_log() { println!("{line}"); }
```

The game's own Pokémon, by number (what the translator reads from the game's RAM):

```rust
let names = Names::builtin()?;                   // the name table, compiled in
let tepig = PartyMon { species: 498, level: 5, ability: 66, hp: 18,
    moves: vec![MoveSlot { id: 52, pp: 25, pp_ups: 0 }], ..Default::default() };
let team = party::team(&[tepig], &names)?;       // battler's team: "Tepig", "Blaze", "Ember"
// … a battle …
for mon in battle.party_after("me", &names)? {   // HP, PP, status, level, EXP, item, back in numbers
    println!("slot {}: {} HP", mon.slot, mon.hp);
}
```

The name table is made by a Python tool from our data files; rerun it after adding a species,
form, move, ability or item (`src/items.json`):

```sh
.venv/bin/python tools/engine/names.py           # writes engine/core/data/names.json
.venv/bin/python tools/engine/names.py --check   # is it up to date?
```

## In the emulator

`make emulator` builds `libduo_engine_c.a` (with rustup's cargo) and links it into melonDS
(`IronEngine.cpp`: one engine for the program, loaded on a background thread). A test window's
control port has `engine_selftest`: it runs a Mega Charizard X battle on the engine and reports
the load time, battle time, turns and whether the Mega Evolution happened.

A game battle on the engine (what the emulator's C++ does every frame; docs/BATTLE_ENGINE.md
"Engine 2: the host (Rust)"):

```c
DuoHost* h = duo_host_new(engine, type, rule, client_mask, 0, 1);   // at the mailbox's Ask; NULL = not hosted
duo_host_set_take_items(h, 1);                                     // this glue writes kind 4
if (duo_host_wants_mons(h)) duo_host_add_mon(h, client, battle_mon, 0x224, party, 220);   // each Pokémon
DuoHostRequest r;
switch (duo_host_step(h, mailbox, 0x1EC, &r)) {   // the mailbox copied from RAM
case 1: /* r.data[r.size] → dataAddr; request 1, cmd, size, sendMask; hostSeq = waitSeq last */ break;
case 2: /* result, endFlags, caughtPos, monCount, mons; request 2; hostSeq = waitSeq */ break;
case 3: case -1: /* attach = 2 */ break;
case 4: /* take an item: request 3, cmd = r.cmd (item), size = r.size (count), sendMask 0; hostSeq = waitSeq last */ break;
}
```

## What we measured (Engine 1, 2026-11-29)

- battler's own tests: 1,565 pass (Mega Charizard, Mega Rayquaza and Mega Stones among them).
- 300 random double battles with random Pokémon of all 9 generations: no errors, none stuck.
- On the Mac: about 12–13 ms a turn, 50 MB of memory, 2.5 s to load the data. The phone is
  untested (it builds for Android arm64).
- With our fork (2026-11-29, `make engine-bench`, 200 battles, same 21,361 turns): 14.39 →
  8.91 ms a turn (1,537 → 951 ms a battle). `tests/copies.rs`: copies made at the start, after
  some turns and from a copy play out to the same log as the original.
- Our data agrees with battler's: every one of our 621 moves and 191 abilities is there, and the
  base stats and types of all 721 Pokémon and every Mega form are the same.
