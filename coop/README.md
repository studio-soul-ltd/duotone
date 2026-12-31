# Duotone co-op networking (Rust)

Two players, each with their own game and save, in the same world: you see each other walking
around. This folder is the networking half, written in Rust. The game half (reading your
position from the game, drawing the other player) lives in the emulator and the game code; the
plan for the whole feature is in [docs/COOP.md](../docs/COOP.md).

```text
 your game ──(your position)──►  relay  ──(your position)──► friend's game
 your game ◄──(their position)── relay ◄──(their position)── friend's game
```

| Folder | What it is | Start reading at |
|---|---|---|
| `protocol/` | The messages, and how they're written on the network (one JSON object per line): positions, chats, parties, battle starts, whether a game is busy (with, protocol 18, its dungeon claim and, protocol 20, whose Pokemon is choosing a move in a battle together, and, protocol 21, whether the player is in a lesson such as Pick four's tutorial), pings, and (protocol 15) the pieces of a battle on the Host's battle engine and VS challenges | `src/lib.rs` |
| `relay/` | The server both games connect to; it passes each player's messages to the others in their room, keeps a dropped player's place for 2 minutes, and hangs up on players too slow to keep up | `src/lib.rs` (rooms and connections), then `src/passing.rs` (what it does with each message) and `src/main.rs` |
| `client/` | The library the emulator uses: connect, send your position (zone, tile, height, facing, model), read everyone else's; and, for playing on one Wi-Fi with no server, hosting the relay inside the game and finding games nearby | `src/lib.rs`, then `src/lan.rs`, `src/ffi.rs` (the C API) and `include/coop.h` |

Every file explains itself as it goes, with **"Rust note:"** comments wherever a Rust feature
appears for the first time. Reading order for learning: `protocol/src/lib.rs` →
`relay/src/lib.rs` → `client/src/lib.rs` → `client/src/playout.rs` (smooth steps over a jittery
network) → `client/src/lan.rs` (hosting on this device, finding games on the Wi-Fi) →
`client/src/together.rs` (battles together only on the battle engine, Engine 12) →
`client/src/dungeon.rs` (one player per dungeon: claims, "seen" numbers and why a race never lets
both in, protocol 18) → `client/src/run.rs` (one dungeon run for two players: saying what *is*
instead of what happened, so a lost connection catches up by itself) → `protocol/src/follower.rs` and
`client/src/follower.rs` (the same idea for a Pokemon that walks along, and what a relay checks before it passes something on) → `client/src/news.rs` (the keeper it shares with
`protocol/src/outfits.rs` and `client/src/outfits.rs`, what the Pokemon wear: a generic type and a trait of our own) →
`client/src/ffi.rs` → `client/tests/relay.rs` → `client/tests/lan.rs`.

## Trying it

Everything below runs from this `coop/` folder (`cd coop`).

```sh
cargo test                              # all the tests (they start their own relay)
cargo run -p coop-relay                 # a relay on port 7777 (Ctrl+C to stop)
cargo run -p coop-client --example demo -- Nate     # a pretend player: creates a room, prints its code
cargo run -p coop-client --example demo -- Rosa 127.0.0.1:7777 KQ4M   # a second one joins that room
```

With the game: `make coop-play` (from the project folder) opens two players in one melonDS,
both joined to a relay on this machine.

On one Wi-Fi you don't need a relay at all: in the game, one player picks **Co-op → Host a game on
this Wi-Fi** (the game runs the relay itself, `lan::Host`), the other **Co-op → Games nearby** and taps
the game (`lan::Finder` hears it over UDP broadcast on port 7778). See docs/COOP.md "Local co-op".

To play across machines through a relay, run it on one of them and give the others its address:
`cargo run -p coop-client --example demo -- Rosa 192.168.1.20:7777`. Over the internet the
relay's machine needs port 7777 forwarded on its router (or the relay on a small cloud server).

You can watch the raw messages too: with a relay running, `nc 127.0.0.1 7777` and type
`{"type":"hello","version":1,"name":"me"}` + Enter. The relay answers with a welcome line.

## Load test

How many rooms can one relay host? `bash loadtest.sh 10 100 1000` (from this folder) starts a relay on port 17777 (not the game's
7777), then for each number of rooms of 2 pretend players runs `relay/examples/loadtest.rs`: they send `state` 15 times a second
(`-r 60` for the worst case), a `ping` every 2 s, a `chat` and a `party` now and then, and the test prints the latency from
one player's send to the partner's receive (p50 / p99 / max), lost messages, errors, and the relay's CPU, memory and threads.
`-t SECONDS` sets how long each step measures (default 20). To test a relay on another machine run the example by hand:
`cargo run --release -p coop-relay --example loadtest -- ROOMS SECONDS HZ ADDRESS [RELAY_PID]`. Results and what they mean:
docs/COOP.md "Load test". (Each fake player is two threads in the relay and one reader thread in the test, so on macOS
about 1,000 rooms is the most you can try: the system caps threads.)

## The Rust ideas used here (and where)

| Idea | In one sentence | First seen in |
|---|---|---|
| Crates, workspaces, `Cargo.toml` | A crate is a library or program; a workspace builds several together | `Cargo.toml` |
| `struct`, `enum` with data, `match` | Enums whose variants carry data; `match` must handle every variant | `protocol/src/lib.rs` (`Message`) |
| `derive` | The compiler writes common code (printing, comparing, JSON) for you | `protocol/src/lib.rs` |
| `Option` / `Result` / `?` | No null, no exceptions: "maybe a value" and "value or error" are types | `protocol/src/lib.rs` (`read_message`) |
| Traits, `impl Trait` | Interfaces: "any type that can `Write`" | `write_message` |
| Borrowing (`&`, `&mut`) | Use a value without owning it; the compiler checks nobody misuses it | everywhere; the `take` comment in `read_message` |
| Threads, `move` closures | A thread takes ownership of what it uses | `relay/src/lib.rs` (`serve`) |
| `Arc<Mutex<T>>` | Data shared between threads, one at a time | `relay/src/lib.rs` (`Players`) |
| `Drop` | Code that runs when a value is freed (hang up on disconnect) | `client/src/lib.rs` |
| Tests (`#[test]`, `tests/`) | Unit tests next to the code, integration tests from outside | `protocol/src/lib.rs`, `client/tests/relay.rs` |
| `VecDeque`, `drain` | A queue: add at the back, take from the front | `client/src/lib.rs` (chats) |
| Closure traits `Fn` / `FnMut` / `FnOnce` | What a closure may do with what it captured | `client/tests/relay.rs` (`wait_for`) |
| Struct update syntax `..other` | Copy the fields you didn't list from another value | `client/examples/demo.rs` |
| Optional fields that old readers never see | `Option` + `skip_serializing_if`: `None` writes the very bytes an older game wrote | `protocol/src/lib.rs` (`Busy`'s `dungeon`, `learning`) |
| Passing ownership in | A function that takes a value (not `&`) keeps it without a copy | `client/src/lib.rs` (`set_learning`) |
| Iterator pipelines: `map`, `filter_map`, `chunks`, `collect` into `Option` | Transform a list step by step; stop at the first failure | `protocol/src/lib.rs` (`to_hex` / `from_hex`), `client/src/lib.rs` (`Party`) |
| Raw slices from C: `slice::from_raw_parts` | Look at C's bytes as a Rust slice (unsafe: you promise the length) | `client/src/ffi.rs` (`coop_send_party`) |
| `Option::take`, `zip` | Hand a value out once; walk two lists together | `client/src/lib.rs` (`take_battle_start`), `client/src/dungeon.rs` (answers) |
| `#[non_exhaustive]` | An enum other crates must expect to grow (`_ =>` arm required) | `protocol/src/lib.rs` (`BattleKind`) |
| `vec![x; n]` vs `[x; n]` | A Vec clones x; an array needs `Copy` | `client/tests/relay.rs` (battle start test) |
| `VecDeque::front` | Look at the next item without taking it | `client/src/ffi.rs` (`coop_next_engine`) |
| `mpsc::channel`, `recv_timeout` | A sleep another thread can cut short (drop the sender) | `client/src/lib.rs` (heartbeat) |
| `HashMap`, `let ... else` | Look things up by key; handle "not found" and leave in one line | `relay/src/lib.rs` (rooms) |
| `RandomState` as a source of randomness | Random-enough bits without an extra crate | `relay/src/lib.rs` (`new_room_code`) |
| `impl Default for ...`, `#[default]` | Your own defaults instead of all-zero ones | `protocol/src/lib.rs` (`RoomSettings`, `Roller`) |
| `#[serde(default)]` | A JSON field that may be missing: then it's its type's default (empty list, 0) | `protocol/src/lib.rs` (`Message::BattleStart`) |
| `match` on `self` in a method | Each variant answers for itself (`start_ok`) | `protocol/src/lib.rs` (`BattleKind`) |
| `static` + `OnceLock` | A value set once at run time, then shared by every thread | `relay/src/lib.rs` (`LOG`) |
| `Option::as_deref` | `Option<String>` to `Option<&str>`, to `match` on it | `client/examples/demo.rs` |
| `Option::is_some_and` | Ask a question of the value inside an `Option` (false when there's none) | `client/src/ffi.rs` (`coop_peer_busy`) |
| FFI: `extern "C"`, `#[repr(C)]`, `unsafe`, `Box::into_raw` | Calling Rust from C/C++, and who frees what | `client/src/ffi.rs` |
| `#[repr(i32)]` enums, `match` on a tuple with a guard (`_ if …`) | An enum C reads as a number; one decision from several values | `client/src/together.rs` (`TogetherRoute`, `together_route`) |
| `Instant`, `elapsed()` | A clock that never jumps, for timing | `client/src/lib.rs` (`started`), `client/src/playout.rs` |
| `HashMap::entry(k).or_default()` | Get the value for a key, making an empty one first if needed | `client/src/lib.rs` (`playouts`) |
| Split borrows (`&mut *guard`) | Borrow two fields of one struct mutably at once | `client/src/lib.rs` (`play_states`) |
| `sort_unstable`, `clamp`, `Iterator::min` | Sort numbers, keep a value within limits, the smallest item | `client/src/playout.rs` (`delay_ms`) |
| `mpsc::sync_channel`, `try_send` | A queue with a size limit; put an item in without waiting (or learn it's full) | `relay/src/lib.rs` (outboxes, `Player::send`) |
| Lock order | Two locks always taken in the same order, so threads can't wait on each other forever | `relay/src/lib.rs` (top, `join_room`) |
| `AtomicU64::fetch_add`, `AtomicBool` | Numbers / flags threads share without a lock | `relay/src/lib.rs` (`serve_with_options`), `client/src/lib.rs` (`stop`) |
| `std::mem::take`, `partition`, `HashMap::retain` | Move a list out, split it by a test, drop map entries by a test | `relay/src/lib.rs` (`sweep_away`) |
| `AtomicBool::swap`, `JoinHandle::join`, `Drop` that stops a thread | Stop a background thread from outside and wait for it, exactly once | `relay/src/lib.rs` (`Server`), `client/src/lan.rs` (`Worker`) |
| `UdpSocket`: broadcast, multicast, `recv_from` with a timeout | Datagrams to everyone on the network, no connection needed | `client/src/lan.rs` |
| Generic bounds `F: FnOnce(..) + Send + 'static` | What a closure must be to run on another thread | `client/src/lan.rs` (`Worker::spawn`) |
| `bool::then_some`, `Option::is_none_or` | Turn a test into an `Option`; "no value yet, or it passes" | `protocol/src/lib.rs` (`LanPacket::from_bytes`), `client/src/lan.rs` |
| `#[serde(tag = "type")]` on a datagram | The same JSON enum trick, one object per UDP packet (no newline framing) | `protocol/src/lib.rs` (`LanPacket`) |

Good next reading: *The Rust Programming Language* ("the book", free at doc.rust-lang.org/book),
chapters 4 (ownership), 6 (enums), 9 (errors), 16 (threads) and 20 (unsafe) match the table.

## How the emulator uses it

(Working since phase 1: `emulator/build_melonds.sh` builds this library and links it into
melonDS; the C++ side is `IronCoop.cpp` in the melonDS patch. See docs/COOP.md "Phase 1".)

`cargo build --release -p coop-client` makes `target/release/libcoop_client.a`, a static
library melonDS links in. The C++ side includes `client/include/coop.h` and calls:

```c
CoopClient* c = coop_connect("192.168.1.20:7777", "Nate", "", err, sizeof err);  // background thread; "" = create a room
coop_send_state(c, &me);                       // every few frames
coop_play_states(c);                           // once per game frame: the others' next steps (protocol 13)
int n = coop_peer_count(c);                    // then coop_peer(c, i, &peer) for each
coop_disconnect(c);                            // when leaving
```

Local co-op: `coop_host_start(7777, 2, err, cap)` starts the relay inside the game (connect to it at
`127.0.0.1:<coop_host_port>`), `coop_host_stop` ends it; `coop_finder_start` / `coop_finder_count` /
`coop_finder_game` list the games nearby (`CoopLanGame`: address, host name, room code),
`coop_finder_probe` asks one address directly, `coop_lan_address` gives this device's address.

Rooms (protocol 10): `coop_connect(address, name, room, ...)` creates a room when `room` is NULL or
empty (we're its host), else joins that code; `coop_room_code`, `coop_is_host`, `coop_settings` /
`coop_send_settings` (host only) and `coop_closed_reason` go with it.

Battles on the Host's battle engine (protocol 15, docs/BATTLE_ENGINE.md "Engine 5"): the relay
only carries them. `coop_send_engine_on` / `coop_peer_engine` say whether each game has engine
battles on; `coop_send_engine_start` / `coop_take_engine_start` start one (kind 2 = a VS battle,
no foes); `coop_send_engine` / `coop_next_engine` carry its pieces, in order, as text the engine's
library made (`engine/host/src/wire.rs`: the host's requests for the guest's game, the guest's
answers) without the relay looking inside; `coop_send_vs_ask` / `coop_take_vs_ask` and
`coop_send_vs_answer` / `coop_take_vs_answer` are the "battle me?" question. Protocol 16 (Engine 7)
added `panel` to the `engine` message (`coop_peer_engine_panel`: that game takes battle panel
numbers from the host's engine). It is the first bump that keeps older games in: the field has
`#[serde(default)]`, so a protocol 15 message without it still reads, and the relay takes any
version `protocol_compatible` allows (`OLDEST_PROTOCOL_VERSION` to `PROTOCOL_VERSION`; since 0.3.0 only 24: below). Test:
`engine_battle_pieces_arrive_in_order_and_whole` (client/tests/relay.rs). Protocol 17 (Engine 9)
added `affixes` to `engine` the same way (`coop_peer_engine_affixes`: that game takes the host's
tier words, the affixes shown and the wild rolls). Protocol 22 added `level_cap` and
`level_cap_off` to `engine` the same way: our level cap now, as the game publishes it (IRONCOOP v12),
sent again when it changes (`coop_send_engine_on(client, on, cap, off)`, `coop_peer_level_cap`), so a
battle together's host can sync the guest's Pokémon above it before the first command (docs/COOP.md
"The partner's level cap"); a ROM that says none is 0, "not said". Protocol 18
added an optional `dungeon` claim to `busy` (`coop_dungeon_frame`, `client/src/dungeon.rs`; docs/COOP.md
"Dungeons: one player at a time"): only one player of a room may be inside a dungeon; a game
that never sent one is judged by the zone it's on; test `only_one_game_gets_into_a_dungeon`.
Two games that both have dungeon runs may share one: `engine` says `runs`, and `run_sync` says which run
is on (`coop_run_frame`, `client/src/run.rs`; docs/COOP.md "Dungeon runs for
two"). A game sends it only to a partner who said `runs`. Protocol 23 reshaped it (three Rolls, was one).
No new version for `guest_party` in `battle_start`: which version of the
partner's party the host's game built the battle with (docs/COOP.md "The party a battle together uses"), 0 =
not said; test `a_battle_start_without_the_partys_version_reads_as_not_said`. Protocol 23 also has `follower`, the friend's
follower Pokemon (`coop_follower_frame`, `coop_peer_follower`; docs/COOP.md "The follower Pokémon of two players"), again only for games that said `followers`; and `outfits`, what the friend's
Pokemon wear (`coop_outfits_frame`, `coop_peer_outfits`; docs/COOP.md "The outfits of two players"), for games that said `outfits`. Protocol 19
removed the link battle's messages and made `battle_start` a start on the engine only (one `trainer`):
a bump that removes or reshapes a message players' games send lets no older game in, so `OLDEST_PROTOCOL_VERSION` = 19
at the time. **Protocol 24 changes no message but lets no older game in either:** 0.2.x would leave affix grades out
of a battle, so both players need 0.3.0. `refusal` (protocol/src/lib.rs) has the words a turned-away player reads, `why_refused` what
our game puts before an older relay's (docs/COOP.md "0.3.0: both players need it"; test `a_game_from_before_0_3_0_is_told_to_update`). A whole battle together
over this relay runs in `engine/host/tests/together.rs`.

**A message for the room without a new version:** a "room word" (`protocol/src/room_word.rs`) travels in `engine_battle` as
battle 0, which the relay passes on unread and an older game drops. The room's fast forward is the first
(`coop_speed_frame`, `client/src/speed.rs`: the host tells its speed, a guest follows it; docs/COOP.md "One fast forward for
the room"; tests in `speed.rs` and `client/tests/relay.rs`).

The struct layouts in `coop.h` and `client/src/ffi.rs` must match; a test
(`the_c_structs_have_the_layout_the_header_says`) checks the sizes and offsets.
