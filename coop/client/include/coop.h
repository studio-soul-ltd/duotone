/*
    Duotone co-op client: the C API of the Rust library in coop/client (src/ffi.rs).

    Link with libcoop_client.a (cargo build --release -p coop-client; the file is in
    coop/target/release/). The structs below must match the #[repr(C)] structs in src/ffi.rs
    field for field: change both together.

    Ownership: coop_connect returns a client the caller owns; free it with coop_disconnect,
    exactly once. Every other function takes the client without taking ownership.
    Threads: coop_connect blocks (up to 5 s); everything else returns at once and may be called
    from any thread.
*/
#ifndef DUOTONE_COOP_H
#define DUOTONE_COOP_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct CoopClient CoopClient;   /* opaque: only Rust looks inside */

/* Where a player is: the map (zone ID), tile column / row, the overworld model to draw (the
   player character's FieldActor ModelID: 231 the boy walking...), world height (fixed point,
   4096 = 1), facing (0 up, 1 down, 2 left, 3 right) and gait (0 standing, 1 walking,
   2 running). */
typedef struct CoopState
{
    uint16_t zone;
    uint16_t x;
    uint16_t z;
    uint16_t model;
    int32_t height;
    uint8_t facing;
    uint8_t gait;
} CoopState;

/* Another player. has_state is 0 until their first state arrives. name is UTF-8,
   NUL-terminated. */
typedef struct CoopPeer
{
    uint8_t id;
    uint8_t has_state;
    CoopState state;
    char name[32];
} CoopPeer;

/* Connects to the relay at "host:port" as `name`: `room` NULL or "" creates a room (we're its
   host), else joins the room with that code (protocol 10). NULL on failure, with the reason copied
   into `error` (may be NULL; `error_cap` bytes). */
CoopClient* coop_connect(const char* address, const char* name, const char* room, char* error, size_t error_cap);

/* The system's own error behind the last coop_connect that failed on this thread ("Network is
   unreachable (os error 51)"), for the log: `error` above is the player's text and may leave it
   out. Empty when that text was all there is. Call it on the thread that called coop_connect. */
void coop_connect_system_error(char* out, size_t cap);

/* The room: its code (NUL-terminated into `out`, `cap` bytes), whether we're its host, and its
   settings (the host's; each 0/1, wild_roller 0 host / 1 partner / 2 either). Only the host can
   change them (1 if sent). If the room closed (its host left), coop_closed_reason gives why (1). */
typedef struct CoopSettings
{
    uint8_t wild_together;
    uint8_t wild_roller;
    uint8_t trainers_together;
    uint8_t fast_forward;
} CoopSettings;
int coop_room_code(const CoopClient* client, char* out, size_t cap);
int coop_is_host(const CoopClient* client);
int coop_settings(const CoopClient* client, CoopSettings* out);
int coop_send_settings(const CoopClient* client, const CoopSettings* settings);
int coop_closed_reason(const CoopClient* client, char* out, size_t cap);

/* The room's fast forward (src/speed.rs): both games run fast together, at the host's speed. Once a frame, also
   in battles and menus: `own` = what this window has or wants. A guest: 1, and `hosts` = what it must run at
   (fps 0: the host's older game doesn't say how fast, only on or off). The host, or no client: 0, `hosts`
   untouched, and the others are told when its own changed. fps = frames a second, 60-1000 (1000 = as fast as
   it can). */
typedef struct CoopSpeed
{
    uint16_t fps;
    uint8_t on;
} CoopSpeed;
int coop_speed_frame(const CoopClient* client, const CoopSpeed* own, CoopSpeed* hosts);

/* Coming back (protocol 14): when the connection drops, the client rejoins its room by itself
   with the relay's token and gets its number (and host role) back; meanwhile
   coop_is_reconnecting is 1 and nobody else is listed. coop_is_connected turns 0 only when
   that fails (the room closed, or ~2 minutes passed). Another player whose connection dropped is
   "away" until they come back: coop_away returns how many and copies the first one's name.
   coop_arrivals counts up each time another player is here (joined or back, or we're back and they
   were here): what a quick drop lost is asked for again on it (peers and away may look the same). */
int coop_is_reconnecting(const CoopClient* client);
int coop_away(const CoopClient* client, char* out, size_t cap);
uint32_t coop_arrivals(const CoopClient* client);

/* A battle together we can't join (protocol 11): tell the other game, so it calls it off at once.
   Take: 1 and the number of OUR battle the other game declined, or 0. */
int coop_send_battle_decline(const CoopClient* client, uint32_t battle);
int coop_take_battle_decline(const CoopClient* client, uint32_t* battle);

/* Sends our state to the other players. 1 if sent, 0 if not. */
int coop_send_state(const CoopClient* client, const CoopState* state);

/* 1 while connected, 0 once the connection has dropped. */
int coop_is_connected(const CoopClient* client);

/* Our player number. */
int coop_player_id(const CoopClient* client);

/* How many other players there are, and player `index` (0 .. count-1) into `out`
   (1 if there was one). */
int coop_peer_count(const CoopClient* client);
int coop_peer(const CoopClient* client, int index, CoopPeer* out);

/* Sends a short text (UTF-8) to the other players (the relay cuts it to 80 characters).
   1 if sent. */
int coop_send_chat(const CoopClient* client, const char* text);

/* Takes the oldest unread chat: sender number into *from, their name and the text into the
   buffers (NUL-terminated, cut to fit; any of them may be NULL). 1 if there was one, else 0. */
int coop_next_chat(const CoopClient* client, uint8_t* from, char* name, size_t name_cap, char* text, size_t text_cap);

/* Sends our party: `count` Pokemon (at most 6), each the game's 220-byte party record, one after
   another in `data`. 1 if sent. */
int coop_send_party(const CoopClient* client, const uint8_t* data, int count);

/* Copies other player `index`'s party (220 bytes per Pokemon) into `out` (`cap` bytes); returns
   how many Pokemon it copied (0 if none yet). */
int coop_peer_party(const CoopClient* client, int index, uint8_t* out, size_t cap);

/* Whether a game can join a battle together now (protocol 8): send ours (busy 1 = in a battle,
   a menu, talking...: it can't), read another player's (1 busy, or in another
   dungeon run than ours; 0 free or unknown). */
int coop_send_busy(const CoopClient* client, int busy);
int coop_peer_busy(const CoopClient* client, int index);

/* A move offer in a battle together (protocol 20; docs/MOVES_SCREEN.md "Co-op"): every frame,
   ours (species = its national dex number, name = as our game shows it; species 0 = not choosing,
   name may be NULL), sent to the others when it changes. coop_peer_learning: the other player's
   (as coop_peer's index): its species (0 = not choosing) and its name into out (cap bytes). */
int coop_set_learning(const CoopClient* client, uint16_t species, const char* name);
int coop_peer_learning(const CoopClient* client, int index, char* out, size_t cap);

/* A tutorial the player is in (protocol 21): every frame, ours (COOP_LESSON_*), sent to the others
   when it changes. coop_peer_lesson: the other player's (as coop_peer's index; COOP_LESSON_NONE for
   none or no such player). */
#define COOP_LESSON_NONE 0
#define COOP_LESSON_PICK_FOUR 1   /* Pick four's "Played VGC-style battles before?" and its tutorial */
#define COOP_LESSON_OTHER 255     /* a newer game's tutorial this build doesn't know */
int coop_set_lesson(const CoopClient* client, int lesson);
int coop_peer_lesson(const CoopClient* client, int index);

/* One player per dungeon (protocol 18; docs/COOP.md "Dungeons: one player at a time"), once a
   frame: held = the dungeon (zone) our game holds (0 none), inside 1 = we're in it, ask_zone /
   ask_id = what the game asks to go into now (0 = nothing). Returns 0 wait, 1 go in, 2 refused
   (the other player is inside or got there first), 3 no answer (try again), 4 ask the player whether
   to join the partner's run (a yes asks again with 0x8000 added to ask_zone). The claim goes out on
   our busy messages. A null client answers 1 to an ask. */
int coop_dungeon_frame(const CoopClient* client, unsigned short held, int inside, unsigned short ask_zone, unsigned int ask_id);

/* One dungeon run for two players (docs/DUNGEON_REVAMP.md "Built: run-coop"), once a frame, also in
   battles and menus. here: our run as the game's IRONRUNS mailbox and record 4 say it; NULL = our
   game has no dungeon runs, so nobody can join ours. out: what our game and engine should do about
   the partner's run (all 0 = nothing). Returns 1, or 0 with no client (out is then all 0). */
typedef struct CoopRunHere {
    uint32_t owner, number;          /* the run that is on: its first player's (ours unless joined) */
    uint16_t rolls[3][4];            /* its Rolls, those `rolled` says */
    uint16_t dungeon;                /* its dungeon's id, 0 = no run is on */
    uint8_t joined;                  /* 1 = yes */
    uint8_t roll_count;              /* the Rolls it has in all, drawn or still ahead */
    uint8_t rolled;                  /* bit i: Roll i is drawn */
    uint8_t pad[3];
} CoopRunHere;
typedef struct CoopRunOrders {
    uint32_t join_owner, join_number;  /* the next run started in join_dungeon joins this one */
    uint16_t join_dungeon;             /* 0 = none */
    uint16_t help_dungeon;             /* no run of ours, but beside a partner who has one here */
    uint16_t help_rolls[3][4];         /* ... and its Rolls, for the battles our engine hosts (0: none) */
    uint16_t rolls[3][4];              /* the shared run's for the game to take, those `rolled` says */
    uint8_t rolled;                    /* bit i: Roll i */
    uint8_t join_rolls;                /* the Rolls the run to join was started with (0: not said) */
    uint8_t pad[2];
} CoopRunOrders;
int coop_run_frame(const CoopClient* client, const CoopRunHere* here, CoopRunOrders* out);

/* The players' follower Pokemon (docs/FOLLOWERS_PLAN.md "Built: co-op"): coop_follower_frame once a
   frame, also in battles and menus, with ours (NULL = our game has no followers, so nobody tells us
   theirs); it goes to the others when it changes. coop_peer_follower: the other player's (as coop_peer's
   index) into out; 1 if it is out, else 0 and out all 0. CoopFollower is the game's own struct, the
   mailbox IRONFOLW's FollowerNow (src/mailboxes/IRONFOLW.json has the meaning of each field). */
typedef struct CoopFollower {
    uint16_t species;
    uint8_t form, sex;
    uint8_t personality;
    uint8_t out;                     /* 1 = on the map */
    uint8_t away;                    /* 1 = not behind its player */
    uint8_t list;                    /* the number of its latest list of acts */
    uint16_t moments;                /* what is true for it, a bit each */
    uint16_t zone, x, z;             /* where it began `acts`, or stands */
    int32_t height;
    uint8_t count;                   /* how many acts */
    uint8_t pad[3];
    uint8_t acts[32];
    uint16_t name[12];               /* the game's text, 0xFFFF after the last letter */
} CoopFollower;
void coop_follower_frame(const CoopClient* client, const CoopFollower* mine);
int coop_peer_follower(const CoopClient* client, int index, CoopFollower* out);

/* What the Pokemon in the players' parties wear (docs/DRESS_UP.md "In co-op"). coop_outfits_frame a few times a
   second or more, also in battles and menus, with ours: count entries of the save's wardrobe one after another
   (count < 0 = our game has no outfits, so nobody tells us theirs); it goes to the others when it changes.
   coop_peer_outfits: the other player's (index as coop_peer's) into entries, which has room for COOP_OUTFITS of
   them; how many. An entry is the save's own OutfitEntry (src/mailboxes/IRONSAVE.json). */
#define COOP_OUTFIT_BYTES 52
#define COOP_OUTFITS 64
void coop_outfits_frame(const CoopClient* client, const uint8_t* entries, int count);
int coop_peer_outfits(const CoopClient* client, int index, uint8_t* entries);

/* Smooth steps (protocol 13): other players' positions wait in a queue and come out at the pace
   they were taken, a little later (how much later adapts to the network's jitter). Call
   coop_play_states once per game frame before reading them with coop_peer; at most one new step
   per player comes out per call. coop_peer_smoothing_ms = that hold-back in ms (-1 unknown);
   coop_rtt_ms = the latest round trip to the relay and back in ms (-1 until the first ping is
   answered, ~2 s after connecting). */
void coop_play_states(const CoopClient* client);
int coop_rtt_ms(const CoopClient* client);
int coop_peer_smoothing_ms(const CoopClient* client, int index);

/* Battles together and VS battles on the Host's battle engine (protocol 15, docs/BATTLE_ENGINE.md
   "Engine 5"). engine_on: whether battles on the engine are on in our game; coop_peer_engine reads
   another player's (by index, as coop_peer). engine_start: a start here (kind 0 wild: the 1-2
   wild ones in `foes`; 1 a lone trainer, its whole team, `trainer` its ID; 2 VS: no foes,
   `level50`); take_engine_start returns -1 when there's none, else the foes copied (0 for VS),
   the rest into *out. engine / next_engine: one piece of a battle's traffic (the text
   duo_link_next_outgoing hands out and duo_link_receive takes in, <= 12 KB), in order; next returns its length, 0
   none, -1 if it doesn't fit in `cap` with its NUL (it stays waiting). vs_ask / vs_answer: a VS
   challenge and its answer (take: 1 and the values, or 0). */
typedef struct CoopBattleStart {
    uint32_t battle;
    uint8_t kind;      /* 0 wild, 1 a lone trainer, 2 VS */
    uint8_t level50;   /* 1 = a VS battle at level 50 */
    uint16_t trainer;  /* a trainer battle's trainer ID (0 otherwise) */
    uint32_t guest_party;  /* which version of the guest's party the host's game built it with (duo_party_print; 0 = not said, VS) */
} CoopBattleStart;
/* Protocol 15: battles on the engine on in our game; 22: with our level cap now (1-100, 0 = not
   known) and the "level cap off" setting (1 = on). Send again when any changes. */
int coop_send_engine_on(const CoopClient* client, int on, int level_cap, int level_cap_off);
int coop_peer_engine(const CoopClient* client, int index);
/* Engine 12: how a battle together / VS with the player at `index` can run now. Returns 0 no
   partner, 1 on the engine, 2 waiting (the partner hasn't said yet), 3 refused (our game has no
   engine battles), 4 refused (the partner's game hasn't). `ours` = 1 when our game has engine
   battles on and ready. When refused, `msg` (cap bytes, may be NULL) gets the player's message
   ("... update your game"), else an empty string. */
int coop_together_route(const CoopClient* client, int index, int ours, char* msg, size_t cap);
/* Protocol 16: 1 = that player's game takes battle panel numbers from the host's engine (Engine 7). */
int coop_peer_engine_panel(const CoopClient* client, int index);
/* Protocol 17: 1 = that player's game takes the host's affix view and wild rolls (Engine 9). */
int coop_peer_engine_affixes(const CoopClient* client, int index);
/* Protocol 22: that player's level cap as last said (1-100, 100 = none; 0 = not said: an older
   ROM, or not known yet), and in *off (may be NULL) 1 when their "level cap off" setting is on. A battle together's
   host syncs the guest's Pokemon above it (level sync). */
int coop_peer_level_cap(const CoopClient* client, int index, int* off);
int coop_send_engine_start(const CoopClient* client, const CoopBattleStart* start, const uint8_t* foes, int count);
int coop_take_engine_start(const CoopClient* client, CoopBattleStart* out, uint8_t* foes, size_t cap);
int coop_send_engine(const CoopClient* client, uint32_t battle, const char* body);
int coop_next_engine(const CoopClient* client, uint32_t* battle, char* out, size_t cap);
int coop_send_vs_ask(const CoopClient* client, uint32_t battle, int level50);
int coop_send_vs_answer(const CoopClient* client, uint32_t battle, int accept);
int coop_take_vs_ask(const CoopClient* client, uint32_t* battle, int* level50);
int coop_take_vs_answer(const CoopClient* client, uint32_t* battle, int* accept);

/* Local co-op, no server (docs/COOP.md "Local co-op"): one game hosts the relay itself and the
   others find it on the same Wi-Fi. Discovery is UDP on port 7778 (broadcast + multicast group
   239.255.77.78; the environment variable COOP_LAN_PORT changes the port, for tests).

   coop_host_start: the relay on this device on TCP `port` (any free port if it's taken:
   coop_host_port says which), rooms of `max_players`, announced on the network once the hosting
   game has connected to it with coop_connect("127.0.0.1:<port>", name, "") (that creates the
   room). NULL on failure, the reason in `error`. coop_host_stop closes the room for everyone and
   frees it (exactly once). coop_lan_address: this device's address on the network (1 if any). */
typedef struct CoopHost CoopHost;       /* opaque */
CoopHost* coop_host_start(uint16_t port, int max_players, char* error, size_t error_cap);
int coop_host_port(const CoopHost* host);
void coop_host_stop(CoopHost* host);
int coop_lan_address(char* out, size_t cap);
/* this device's Tailscale address (100.x.y.z; 1 if Tailscale is up, else 0) */
int coop_tailscale_address(char* out, size_t cap);

/* Games nearby: coop_finder_start asks the network once a second on a background thread;
   coop_finder_count / coop_finder_game list the games heard from in the last 4 s (by host name;
   1 if `index` exists). coop_finder_probe also asks one address directly ("192.168.1.20"), for
   networks that drop broadcasts. coop_finder_stop frees it (exactly once). A game with
   compatible = 0 speaks another protocol version and can't be joined. */
typedef struct CoopFinder CoopFinder;   /* opaque */
typedef struct CoopLanGame
{
    char address[64];       /* "192.168.1.20:7777": pass to coop_connect */
    char name[32];          /* the host player's name, UTF-8 */
    char room[8];           /* the room code to join */
    uint32_t version;       /* the host's protocol version */
    uint32_t age_ms;        /* since we last heard from it */
    uint8_t players;
    uint8_t max_players;
    uint8_t compatible;
    uint8_t pad;
} CoopLanGame;
CoopFinder* coop_finder_start(char* error, size_t error_cap);
int coop_finder_probe(const CoopFinder* finder, const char* ip);
int coop_finder_count(const CoopFinder* finder);
int coop_finder_game(const CoopFinder* finder, int index, CoopLanGame* out);
void coop_finder_stop(CoopFinder* finder);

/* Hangs up and frees the client (NULL does nothing). */
void coop_disconnect(CoopClient* client);

#ifdef __cplusplus
}
#endif

#endif
