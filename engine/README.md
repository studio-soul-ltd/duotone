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
| `core/src/affixes.rs` + `core/src/affixes/` | Affixes (Engine 9) and their **grades** (docs/BATTLE_ENGINE.md "Affix grades"): the tunable table `src/affixes.json` and a Pokémon's set (`affixes.rs`); the bytes in its record, the one place that packs a grade (`bytes.rs`); what an affix's numbers are at a grade and with a player's EVs (`strength.rs`) and how a screen says them (`words.rs`); each affix's rule (`core/data/affix_effects.json`, fxlang) as battler conditions, one per strength (`rules.rs`); wild rolls and what the currency items do to a set (`roll.rs`); what an affix may ask about its Pokémon and the base stats one gives (`holder.rs`: the Prodigy, 2026-12-27); the move one gives and what happens to the four moves (`taught.rs`: Taught by Mew) | `affixes.rs`'s first comment (it says which file answers what), `bytes.rs`, `strength.rs`; then `tests/affix_record.rs` and `tests/affix_grades.rs`. `tests/affixes_before.rs` is the proof that old Pokémon didn't change: its fixtures were written by the code before grades, never write them again |
| `core/src/currency.rs` + `capi/src/currency.rs` | **The currency items' rules** (docs/CURRENCY_ITEMS.md "Built: the rules"): what each affix item does to a Pokémon (`Job`), when it may be used (`verdict`: able, or why not) and using it (`apply`). What happens to the affixes stays in `affixes.rs` (`reroll_one`, `add_one`, `remove_one`, `raise`, `raise_grade`, `roll_set`). An item gets its job from its entry in `src/items.json`, the chance item its odds from `src/currency.json`; the app calls `duo_currency_*` | `src/currency.rs`, then `tests/currency.rs` |
| `host/src/candies.rs` + `capi/src/candies.rs` | **The candies' rule** (docs/ITEMS.md "The candies"): which stat an item gives EVs in and how many (`candy_of`, from its entry in `src/items.json`), and how many of them fit a Pokémon, or why none (`gain`); the app calls `duo_candy*`. `core/src/own_items.rs` reads that file for every kind of item |
| `host/src/exp_candies.rs` + `capi/src/exp_candies.rs` | **The EXP candies' rule** (docs/ITEMS.md "The EXP candies"): how much EXP an item gives (`exp_of`), and what a Pokémon gets of it under the level cap, or why nothing (`gain`); the app calls `duo_exp_candy*`, the game does the levels |
| `core/src/run_effects.rs` + `host/src/runs.rs` (+ `core/src/dungeons.rs`: the dungeons by id and key, the engine's one reader of `src/dungeons.json`; `host/src/dungeons.rs` `registry` adds their rooms) | **A dungeon run's effects** (docs/DUNGEON_REVAMP.md "Built: run-effects"): the lists `src/dungeon_effects.json` (buffs, debuffs, neutral and type effects; each dungeon's draw rules), each engine effect's rule (`core/data/run_effects.json`, fxlang) as a battler condition put on by a format rule at the battle's start, the seeded draw (`draw`), a roll's slot codes (record 4's); the host's side (`runs.rs`: Second Wind's heal, Treasure Sense's loot, No Medicine's refusal of every Bag item but a Poké Ball (`Host::refuse_run_items`), which zones a run covers) and its battle messages (`host/src/translate/runs.rs`); capi `duo_run_*`, `duo_link_set_run` | `core/src/run_effects.rs`, then `core/tests/run_effects.rs`, `host/src/runs.rs`, `host/tests/translate_runs.rs` |
| `host/src/loot.rs` | **What wild Pokémon drop** (docs/CURRENCY_ITEMS.md "Drops"): a battle's list of loot tables (a dungeon's own, the affix items' from `src/currency.json`, the Mega Stones' from `src/mega_stone_drops.json`, in a dungeon the EXP candies' from `src/exp_candy_drops.json`, one to three at a time, in wild double battles the valuables' from `src/valuable_drops.json`), rolled when a wild Pokémon is knocked out. `Host::loot_tables` chooses them, the translator says each drop, the relay puts it in the Bag | `src/loot.rs`, then `tests/currency_drops.rs` |
| `core/src/party.rs` | One game Pokémon as plain numbers (`PartyMon`), into battler (`to_battler`) and back out after the battle (`Battle::party_after` → `MonAfter`, `apply_to`) | `src/party.rs`, then `tests/parties.rs` |
| `core/src/record.rs` + `host/src/recorder.rs` | **Battle logs and replays** (Engine 11): every battle's record (setup with its seed, every choice, the log), the recorder that keeps the last few for debug reports, `Engine::replay` (and `examples/replay.rs`, `make replay R=<report>`) | `core/src/record.rs`, then `tests/replay.rs`, `host/src/recorder.rs`, `host/src/host/record.rs` |
| `core/src/ai/` | **The Foe AI** (Engine 6): each foe's AI level (Wild random, Route rules of thumb, Gym one turn ahead on fair copies of the battle, Leader Gym + switching); `view.rs` makes the fair copy (the other side's unseen moves / item / ability / EVs guessed, new dice), `seen.rs` reads what the log showed | `src/ai/mod.rs`, then `src/ai/view.rs`, `tests/ai.rs` |
| `host/` | The host: one game battle run on the engine through the game's relay module (mailbox `IRONENGN`). The server command codec (`scq.rs`), **the translator** (`translate.rs`: the engine's log lines → the game's server commands; the authoritative one, ported from tools/engine/translate.py), the mailbox (`mailbox.rs`: its constants made from the Mailbox description `src/mailboxes/IRONENGN.json`, taken in with `include!`), the rewards (`rewards.rs`: EXP with the level cap and its bank, EVs, the Amulet Coin: Engine 3), the EV ceiling (`ev_ceiling.rs`: the badge-paced cap on every stat's EVs, trainers' spreads: Pocket piece 7) and the state machine (`host.rs`: `Host::step`, a snapshot in, a request out) | `src/lib.rs`, then `src/scq.rs`, `src/translate.rs`, `src/rewards.rs`, `src/host.rs`; tests `tests/translate.rs`, `tests/translate_round3.rs`, `tests/host.rs` |
| `host/src/level_sync.rs` + `host/src/host/sync.rs` | **Level sync** (party tier branch 4, docs/PARTY_TIER.md "Built: branch 4"): a Pokémon above its player's level cap battles at the cap in every battle but VS (VS level 50 is the same plan with `Rule::Versus`): the stats at that level by the game's formula, the HP share both ways, the relay's `MonsCmd` before command 1, the "Synced" marks for the HP box; in a battle together the guest's own cap comes before the battle in its co-op `engine` message (`RemoteSetup::guest_cap`, protocol 22) | `src/level_sync.rs` (the rule), then `src/host/sync.rs` (when the host decides and sends it); tests `tests/level_sync.rs`, `tests/together_level_sync.rs` (on the two-games harness `tests/pretend/shared.rs`, which `tests/together.rs` uses too) |
| `host/src/link.rs`, `host/src/link/` | **The Battle link** (Refactor 5, docs/BATTLE_ENGINE.md "The Battle link"): everything the app does for a battle, as one type, `Link`, one per running game. The app reads and writes Game memory, passes co-op messages and calls `Link::frame` once a frame with the time; the link finds the mailbox, answers the game's question, runs the battle as Host or Guest (the app never knows which), writes each request back and keeps the rules that were the app glue's (refusals, give-ups, the late Guest, the team preview screen) | `src/link.rs` (`Link::frame` first), `link/battle.rs`, `link/late.rs`, `link/state.rs`, `link/game.rs`; tests `tests/link.rs`, `tests/link_together.rs`, and the Pretend game they play against, `tests/pretend/ds.rs` |
| `reader/` | **The game data reader** (Refactor 3, docs/GAME_DATA_READER.md): finds the game's Pokémon in its memory and decodes them for the engine's host and every screen of the app. Given only "read the game's memory" (`memory.rs`: the `GameMemory` trait; adapters `Ram`, a slice of main RAM, and `RamDump`, a saved dump), the record (`mon.rs`: `PartyBytes`, moved here from the host's gamemon.rs, and `Mon`, everything a screen shows), the battle's `BattleMon` (`battle.rs`), where Pokémon are (`save.rs`: a party, the save in RAM, boxes, badges; `heap.rs`: the game's heap blocks by name), the party as co-op sends it with its version (`shared_party.rs`), box levels and stats (`growth.rs`), changes to a record's bytes the caller holds and writes back (`edit.rs`: EVs, level, the summary's move swap and markings, the Moves screen's `set_move`; the memory side stays read-only), what the player's Pokémon wear (`wardrobe.rs`: the save's wardrobe and the props the player owns, found and changed the same way; `dressing.rs`: the dressing room's rules on it), battle_data.tsv (`tables.rs`) and the store every screen shares, hot-reloaded when the file or the icon folders change (`store.rs`) | `src/lib.rs`, then `src/memory.rs`, `src/mon.rs`, `src/save.rs`, `src/tables.rs`, `src/store.rs`; tests `tests/reading.rs` (also real memory dumps, when `build/reader-dumps/` has them) |
| `capi/` | The C API melonDS calls (`libduo_engine_c.a`, declared in `include/duo_engine.h`): battles as JSON text across the border, the Battle link (`duo_link_*`, `src/link.rs`: Game memory through two functions, one call a frame), the game data reader (`duo_reader_*`: Pokémon through a read function; `duo_record_*`: record edits; `duo_data_*`: battle_data.tsv's names and numbers; `src/reader.rs`), and the opening scene (`duo_opening_*`, `src/opening.rs`: a timeline drawn over the town read from the ROM's bytes by Map Studio's renderer, `mapstudio/crates/flyview`, a path dependency: docs/MAP_STUDIO.md "The app's side"), the EV ceiling for the app's stat training (`duo_ev_*`, `src/evs.rs`), and the Pocket Dimension's island (`duo_island_*`, `src/island.rs` and its JSON in `src/island/json.rs`: the island built from the game's models and the Pokémon's battle pictures read from the ROM's bytes, its isometric camera, taps, the app's marks (faded, selected, a landing's poof); the layout made from `pocket/` with `layout_of`), and the store's file beside each save (`duo_pocket_*`, `src/pocket.rs`: a thin border over `pocket-keep/`'s `Keeper`), the island's stations for the panels (`duo_pocket_stations`, `src/pocket_stations.rs`: the farm, the bench, the stat machines, crops, recipes, upgrades and the keeper that speeds things up, Celebi; their changes, `StationChange`, beside it, reached through `duo_pocket_pc`), and our save block's records in a `.sav` (`duo_save_record`, `src/save_block.rs`: the app's one reader of the block, `pocket-keep/`'s `SaveBlock`; the save screen's new-game settings). The two scenes share `src/worker.rs` (loading on a thread, the ROM's bytes, the GL loader) | `src/lib.rs` (after coop/client/src/ffi.rs), then `src/reader.rs`, `src/worker.rs`, `src/opening.rs`, `src/island.rs`, `tests/capi.rs`, `tests/reader.rs`, `tests/link.rs`, `tests/opening.rs`, `tests/island.rs`, `tests/pocket.rs` (also `duo_save_record`) |
| `capi/src/outlook.rs` | **The view out of a room's way out** (`duo_outlook_*`): the place behind a gate's door, read from the cart on a thread and drawn once into a picture with depth, by flyview's `outlook` (docs/WORLD_EFFECTS.md "Gates: the place outside and the wind"). Null arguments, a season there isn't and drawing before it is read are refused (`tests/outlook.rs`) |
| `pocket/` | **The Pocket Dimension's rules** (7.2 piece 1, docs/POCKET_DIMENSION.md "Built: the rules crate"): the store (places, space, who lives where, an old PC moved across over the limit), the island clock (time away capped, the 5-minute jump rule, a clock set back waits, play bonuses), stations with seats and bins (farm, mine, bench, stat machines), what workers gain (happiness, work EXP with the bank's one level, EVs to the badge ceiling), the growth rules the battles share (`growth.rs`: the level cap, the EXP bank, the EV limits; the host's rewards call it), upgrades, the keepers (`catalog::KeeperDef`, each with one job; Celebi speeds one station or machine up: `Island::sped_up`, `Pocket::speed_up`; `tests/speed_up.rs`), decorations (`decor.rs`: kind, tile, turn), the land and clearing (`land.rs`; `reach.rs`: only a tile next to ground joined to the house can be cleared), machines, routes and nodes (`factory.rs`), how good a Pokémon is at a task (`stars.rs`: 0–4 stars from their reasons), pay by time worked (`work.rs`, `gains::PAY_SECONDS`: a job's pay every 3 minutes, whatever a job takes) and the store's own file's bytes (version 1 in tagged sections; a draft until the 7.2 update ships; how a version 2 is added: `file.rs`'s notes). Plain Rust with no dependencies: no files, no clock, no battler; times come in as arguments, and what the rules ask the outside world (a Pokémon's facts from its record, EXP curves, level cap, EV ceiling) comes through `Context` (`Dex` is a trait the app implements with the reader). capi's `island::layout_of` reads it for the island view (`duo_island_*`); the store's file on disk is `pocket-keep/`'s; the rest of the C API comes with piece 4 | `src/lib.rs` (`Pocket`), then `clock.rs`, `store.rs`, `island.rs`, `work.rs` (`settle`: one finished job at a time), `gains.rs`, `growth.rs`, `decor.rs`, `file.rs`; tests `tests/island.rs`, `tests/land.rs`, `tests/factory.rs`, `tests/nodes.rs`, `tests/file.rs` (the fixture `tests/fixtures/pocket_v1.bin`, `pocket_v1_before_fit.bin`: a file from before the fit piece, and `pocket_v1_before_items.bin`: from before 4c-3b's Crates and picks), `tests/items.rs` (the Crates, plants, picks), `tests/crate_moves.rs` (`crate_moves.rs`: the Crate Terminal's moves between the Crates and the player's Bag and Materials, 4c-3b branch 2), `tests/away.rs` (`since.rs`: what happened since the player last looked at the island, for the "While you were away" card; the file's optional `0x8005 since`, 4c-3b branch 3), the pretend dex `tests/common/mod.rs` |
| `pocket-keep/` | **The store's file on disk** (7.2 piece 2a, docs/POCKET_DIMENSION.md "Built: the store's own file"): one type, `Keeper`, owns everything about the file beside each save. The naming rule (`files.rs`: `Duotone.slot2.sav` → `Duotone.slot2.pocket` + `.pocket.bak`; `rename_save` carries a save's store with it; an import's store comes under the slot's names), the tie (`tie.rs`: record 3 of our save block, generation + Pokémon count + SHA-256 of the file, 24 bytes), the app's one reader of our save block (`save.rs`: `SaveBlock::of` gives the main copy in use, its trainer and every record of the block copy the game would load; `SaveSays` is what the keeper needs from it; capi's `duo_save_record` hands records to the app; `examples/save_block.rs` prints what it reads, so `tests/test_save_block.py` checks the Python reader against it), which file loads (`choose.rs`: pure; the matching `.pocket`, else the `.pocket.bak`, else the newer of this game's; files not loaded copied aside, an identical copy never made twice; a newer Duotone's never written over), what the player should hear (`Notice`: loaded the backup, a file set aside, the store the save names missing …, for piece 4), and the crash-safe writes (`lib.rs` / `files.rs`: a temporary name, flushed, renamed into place; an import or a copied save brings its store the same way, keeping the slot's aside; nothing deleted). Its promise: the store in memory belongs to the save it was opened with, and `commit` refuses any other game. capi's `duo_pocket_*` (`capi/src/pocket.rs`) calls only this | `src/lib.rs` (`Keeper`), then `choose.rs`, `tie.rs`, `save.rs`, `files.rs`; tests `src/tests.rs` (real files in a folder of their own: every mismatch rule, a cut write, an import, a failed import, a copied save), each module's own (`choose.rs` checks every combination of save and files), `capi/tests/pocket.rs` |
| `pocket-data/` | **The Pocket Dimension's data files**, read into the rules' types once for every caller (capi, islandview): `catalog.rs` reads `src/pocket/catalog.json` (7.2 piece 6: every material, machine, node, plant, crop, recipe, upgrade and clearing rule, named by words; serde with `deny_unknown_fields`, each word resolved with where it was used, then `Catalog::check`; `catalog/lock.rs` keeps every id with its key in `src/pocket/catalog.lock.json`, `make pocket-catalog-lock` runs `src/bin/catalog-lock.rs`), `land.rs` reads `src/pocket/island_land.json` (the island's land). The rules' own `Catalog::stand_in()` is the tests' numbers; `catalog/write_back.rs` (tests only) writes it as a file to prove the reader reads every field | `src/catalog.rs` (`catalog_of`, `built_in`), `src/catalog/lock.rs`, `src/land.rs`; tests in `src/catalog/tests.rs` and each file |
| `host/src/follower.rs` | **What the follower Pokémon finds, and when it runs off** (docs/FOLLOWERS_PLAN.md "Built: the finds"). One question, asked every frame: `Rules::next(now, kept, at_once)`: from where the player is and what the game has kept, the finds to keep and whether it runs off. Pure: no clock, no dice of its own (the luck comes from the trainer, the run's number and the day), so asking twice gives the same. The numbers: `src/follower_finds.json`; the lists it picks from: `loot.rs`. `follower/kept.rs` turns the game's bytes into those types; the app calls it through `duo_follower_next` (`capi/src/follower.rs`) | `src/follower.rs`, then `src/follower/tests.rs` |
| `boards/` | **The gates' live lines** (docs/BOARDS_FEED.md, docs/GATE_BOARDS.md "Live lines"): `Feed::read` takes the file or refuses it, `Feed::live` gives the lines that are on at a time (dates, gates, letters, width, limits: a bad line is dropped alone), `written` puts them as the mailbox `IRONBORD` keeps them. The font comes in as a function. No game, app, network, files or clock | `src/lib.rs`, tests `src/tests.rs` |
| `gifts/` | **Gifts from the account service** (docs/GIFTS_PLAN.md): `next` says what to do now (take, give, wait for the file, confirm) so that none is lost or given twice, whatever stopped halfway; `Gift::order` is what the game is asked to put in, and what `welcome-eevee` is. No game, app, network, files or clock | `src/lib.rs`, tests `src/tests.rs` (one plays whole saves while everything goes wrong) |
| `rift/` | **The daily Rifts' draw** (docs/RIFTS_PLAN.md): what a day's Rift is, from the day, the level cap and the player's progress. Two steps: `Rules::open` gives the `Ticket` (spot, cap, Rolls, boss: what depends on the player, drawn once a day), `Rules::describe` turns a ticket into the whole `Rift` (its look, cave or forest; 4 or 5 rooms in order and where each stands, and the rest room beside them, trainers and their levels, finds, wild Pokémon). `src/rifts.json` holds the lists; `rules.rs` refuses a file that could give a broken Rift on any day. `Rules::offer` does both from the bytes the game keeps (`src/kept.rs`); the app calls it through `duo_rift_offer` (`capi/src/rift.rs`). No game, app, files or clock | `src/lib.rs`, then `src/draw.rs`, `src/way.rs`, `src/dice.rs`, `src/rules.rs`; tests `tests/days.rs` (thousands of days), `tests/lists.rs` (the ids, the names shared with other files, broken files); `cargo run -p duo-rift --example day -- 20810 2 24 1` prints one |
| `capi/src/item_kinds.rs` | **What kind each item is, for the Bag's and the Shop's filters** (docs/ITEMS.md "The kinds"). One question, `duo_item_kind(item)`, answered from `src/ui/item_kinds.json`, which is built in; `make build` checks that list against the game's items (`tools/item_kinds.py`) | `src/item_kinds.rs` |
| `ondevice/` | The app's ROM-made files (battle_data.tsv, icons, the save screen's Kyurem + cry) made on the player's device from their own ROM, the same as the Mac's tools make them; C API `duo_ondevice_*` in `capi/src/ondevice.rs` (docs/ON_DEVICE_FILES.md); also the Moves screen's "Can learn" list from the ROM's learnsets (`learnable.rs`, `duo_learnable`) and the game's screen parts and fonts for the app's own menus (`screen_art/`, `duo_screen_art_*`, docs/UI_LOOK_BUILD.md) | `src/lib.rs`, then `nds.rs`, `text.rs`, `battle_data.rs`, `icons.rs`, `kyurem.rs`, `check.rs`, `nitro.rs` (the DS's graphics files), `tests/mac_identity.rs` |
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
cargo run --release --example play   # a battle from another program, JSON lines in and out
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
// (TrainedBy::Player: a player's Pokémon, whose EVs make its affixes stronger; Game: everyone else's)
let team = party::team(&[tepig], &names, TrainedBy::Player)?; // battler's team: "Tepig", "Blaze", "Ember"
// … a battle …
for mon in battle.party_after("me", &names)? {   // HP, PP, status, level, EXP, item, back in numbers
    println!("slot {}: {} HP", mon.slot, mon.hp);
}
```

A currency item used on a Pokémon (no battle, no engine: only its affixes go in and out):

```rust
let on = Target { affixes: &mon.affixes, egg: false, affixes_off: false };
if let Err(why) = currency::verdict(Job::AddOne, on) { println!("NOT ABLE: {why:?}"); }   // e.g. Full
let new = currency::apply(Job::AddOne, on, &own_types, &mut Dice::new(seed));   // same seed, same result
```

The Pocket Dimension's rules (`pocket/`, no battler: `cargo test -p duo-pocket` builds in seconds):

```rust
let ctx = Context { catalog: &catalog, dex: &my_dex, limits: Limits { level_cap: 17, ev_ceiling: 30, badges: 0 } };
let mut pocket = Pocket::new();                  // the store: one meadow for 16
let id = pocket.admit(record, &ctx)?;            // a catch with a full party (136-byte boxed record)
pocket.open_island(wall_secs, timer_secs, Stat::Speed)?;  // the Pocket Key; the first machine's stat
pocket.plant(0, crop, &ctx)?;                    // station 0 is the farm
pocket.assign(id, 0, 0, &ctx)?;                  // any Pokémon, any job
pocket.tick(wall_secs, timer_secs);              // every frame: the device clock + the app's own timer
pocket.play(Play::BattleWon);                    // +2 minutes of island time
pocket.settle(&ctx);                             // run the island up to its clock
let report = pocket.take_report();               // jobs done, who levelled, whose bank is full
let file = pocket.save();                        // the store's own file (version 1)
```

The name table is made by a Python tool from our data files; rerun it after adding a species,
form, move, ability or item (`src/items.json`):

```sh
.venv/bin/python tools/engine/names.py           # writes engine/core/data/names.json
.venv/bin/python tools/engine/level_moves.py     # writes engine/core/data/level_moves.json (after a level_up change)
.venv/bin/python tools/engine/names.py --check   # is it up to date?
```

## In the emulator

`make emulator` builds `libduo_engine_c.a` (with rustup's cargo) and links it into melonDS
(`IronEngine.cpp`: one engine for the program, loaded on a background thread). A test window's
control port has `engine_selftest`: it runs a Mega Charizard X battle on the engine and reports
the load time, battle time, turns and whether the Mega Evolution happened.

A game battle on the engine through the Battle link (Refactor 5: what the emulator's C++ does
every frame; docs/BATTLE_ENGINE.md "The Battle link"):

```c
DuoLink* link = duo_link_new(&settings);                  // once per game; the switches, given once
DuoGameMemory mem = {nds, ReadRam, WriteRam};             // the app's two jobs with Game memory
DuoLinkFrame in = {now_ms, frame_number, mode, engine /* NULL while it loads */, loading};
duo_link_frame(link, &mem, &in);                          // everything happens in here
char* log = duo_link_take_log(link);                      // "[engine f=…] …" lines, or NULL
if (log) { fprintf(stderr, "%s\n", log); duo_string_free(log); }
// co-op messages: duo_link_receive(link, battle, body); duo_link_next_outgoing(link, &battle, buf, cap); duo_link_refuse_shared(link, battle)
// screens: duo_link_state(link, &mem, &state); duo_link_panel(link); duo_link_team_preview(link, &p)
```

The opening scene (docs/OPENING_SCENE_PLAN.md; the app's screen for it is branch 4):

```c
DuoOpeningWho who = {2, 240, 231};                        // you are the girl actor; your partner wears Nate
DuoOpening* o = duo_opening_load_at(rom, len, json, shader_dir, &who, month, hour);
                                                          // the ROM's bytes, not copied; the DS clock's
                                                          // month (season) and hour ("clock" light)
while (duo_opening_status(o) == 0) { … }                  // read on its own thread (0-100: _progress)
duo_opening_gl_init(o, get_proc_address, user);           // the context current; uploads the town
duo_opening_draw(o, t, w, h);                             // into the bound framebuffer
char* s = duo_opening_state(o, t, w, h);                  // cards + their words, actors' boxes, music cues
duo_opening_ring(o, 1);                                   // a ring on the floor round the boy (2 the girl, 0 nobody)
duo_opening_pick(o, 1, t);                                // the prologue's choice: 1 boy, 2 girl
// context lost (Android surface, Qt): duo_opening_gl_lost(o), then _gl_init on the new one
duo_opening_gl_free(o); duo_opening_free(o);              // free while loading: stops the thread
```

The ROM tests (`tests/opening.rs`) need `DUOTONE_ROM` (else they print "no ROM: skipped").

The Pocket Dimension's island (docs/POCKET_DIMENSION.md "Built: the island renderer"):

```c
DuoIsland* i = duo_island_load(lease, layout_json, NULL, shader_dir);   // NULL lease: stand-ins
while (duo_island_status(i) == 0) { … }                   // built on its own thread
duo_island_gl_init(i, get_proc_address, user);
duo_island_draw(i, t, w, h);                              // only the places in view
char* s = duo_island_state(i, t, w, h);                   // camera, Pokémon and stations on screen
duo_island_pan(i, w, h, dx, dy); duo_island_zoom(i, w, h, factor, x, y); duo_island_whole(i, w, h);
char* p = duo_island_pick(i, t, w, h, x, y);              // the member and the tile under a tap
duo_island_fade(i, ids, n); duo_island_select(i, ids, n); // see-through / the flashing outline (sets)
duo_island_poof(i, id);                                   // a landing: plays once the member is here
duo_island_gl_free(i); duo_island_free(i);
```

The dressing room (docs/DRESS_UP.md "The room"; `capi/src/room.rs`): the same life, one picture for a camera:

```c
DuoRoom* r = duo_room_load(lease, shader_dir);           // built on its own thread
while (duo_room_status(r) == 0) { … }                    // 1 ready, -1 failed: duo_room_error
duo_room_view(r, &camera, w, h, &view);                  // where the feet and the mirror's glass are: the app draws the Pokémon there
duo_room_gl_init(r, get_proc_address, user);
duo_room_draw(r, &camera, w, h);                         // only when the camera or the size changed
duo_room_gl_free(r); duo_room_free(r);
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
