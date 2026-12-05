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

/* Coming back (protocol 14): when the connection drops, the client rejoins its room by itself
   with the relay's token and gets its number (and host role) back; meanwhile
   coop_is_reconnecting is 1 and nobody else is listed. coop_is_connected turns 0 only when
   that fails (the room closed, or ~2 minutes passed). Another player whose connection dropped is
   "away" until they come back: coop_away returns how many and copies the first one's name. */
int coop_is_reconnecting(const CoopClient* client);
int coop_away(const CoopClient* client, char* out, size_t cap);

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
   a menu, talking...: it can't), read another player's (1 busy, 0 free or unknown). */
int coop_send_busy(const CoopClient* client, int busy);
int coop_peer_busy(const CoopClient* client, int index);

/* One player per dungeon (protocol 18; docs/COOP.md "Dungeons: one player at a time"), once a
   frame: held = the dungeon (zone) our game holds (0 none), inside 1 = we're in it, ask_zone /
   ask_id = what the game asks to go into now (0 = nothing). Returns 0 wait, 1 go in, 2 refused
   (the other player is inside or got there first), 3 no answer (try again). The claim goes out on
   our busy messages. A null client answers 1 to an ask. */
int coop_dungeon_frame(const CoopClient* client, unsigned short held, int inside, unsigned short ask_zone, unsigned int ask_id);

/* Smooth steps (protocol 13): other players' positions wait in a queue and come out at the pace
   they were taken, a little later (how much later adapts to the network's jitter). Call
   coop_play_states once per game frame before reading them with coop_peer; at most one new step
   per player comes out per call. coop_peer_smoothing_ms = that hold-back in ms (-1 unknown);
   coop_rtt_ms = the latest round trip to the relay and back in ms (-1 until the first ping is
   answered, ~2 s after connecting). */
void coop_play_states(const CoopClient* client);
int coop_rtt_ms(const CoopClient* client);
int coop_peer_smoothing_ms(const CoopClient* client, int index);

/* Battles together (protocol 5): the game running the battle asks the partner what their Pokemon
   does; the partner answers. A Pokemon on the field: battle position (0-3; a choice's target is
   one of these), status 0 none, 1 PAR, 2 SLP, 3 FRZ, 4 BRN, 5 PSN; foe = 1 on the other side. */
typedef struct CoopBattleMon
{
    uint16_t species;
    uint16_t hp;
    uint16_t max_hp;
    uint8_t pos;
    uint8_t level;
    uint8_t status;
    uint8_t foe;
} CoopBattleMon;

/* A move: its number, PP, and usable = 0 when it can't be picked this turn. */
typedef struct CoopBattleMove
{
    uint16_t id;
    uint8_t pp;
    uint8_t max_pp;
    uint8_t usable;
} CoopBattleMove;

/* The question: `ask` numbers it; the first move_count moves and field_count field Pokemon
   (the asking side's first) are used. */
typedef struct CoopBattleAsk
{
    uint32_t ask;
    CoopBattleMon user;
    uint8_t move_count;
    uint8_t field_count;
    CoopBattleMove moves[4];
    CoopBattleMon field[4];
} CoopBattleAsk;

/* The answer to question `ask`: move slot 0-3, target battle position. */
typedef struct CoopBattleChoice
{
    uint32_t ask;
    uint8_t slot;
    uint8_t target;
} CoopBattleChoice;

/* Send a question / an answer (1 if sent), or take the one waiting for us (1 if there was one;
   a newer one replaces an untaken one). */
int coop_send_battle_ask(const CoopClient* client, const CoopBattleAsk* ask);
int coop_take_battle_ask(const CoopClient* client, CoopBattleAsk* out);
int coop_send_battle_choice(const CoopClient* client, const CoopBattleChoice* choice);
int coop_take_battle_choice(const CoopClient* client, CoopBattleChoice* out);

/* A battle together started here: tell the other players its number, its kind (0 = both
   players vs wild Pokemon, 1 = vs a trainer) and its `count` foe Pokemon (220 bytes each, one
   after another: 1-2 wild ones, or the trainers' teams with the first `split` the first
   trainer's); trainer1 / trainer2 = the trainer IDs (the same one twice for a lone trainer; a
   wild battle ignores them and split). 1 if sent. Take the one waiting for us: its details into
   *out, the foe Pokemon into `foes` (`cap` bytes); returns how many, 0 if none is waiting. */
typedef struct CoopBattleStart {
    uint32_t battle;
    uint8_t kind;
    uint8_t split;
    uint16_t trainer1;
    uint16_t trainer2;
    uint8_t engine;   /* protocol 15: 1 = on the Host's battle engine (a local battle, not a link one) */
    uint8_t level50;  /* protocol 15: a VS battle at level 50 */
} CoopBattleStart;
int coop_send_battle_start(const CoopClient* client, uint32_t battle, uint8_t kind, const uint8_t* foes, int count,
                           uint16_t trainer1, uint16_t trainer2, uint8_t split);
int coop_take_battle_start(const CoopClient* client, CoopBattleStart* out, uint8_t* foes, size_t cap);

/* Battles on the Host's battle engine (protocol 15, docs/BATTLE_ENGINE.md "Engine 5").
   engine_on: whether battles on the engine are on in our game; coop_peer_engine reads another
   player's (by index, as coop_peer). engine_start: a start on the engine (kind 0 wild: the wild
   ones in `foes`; 1 a lone trainer, its whole team, `trainer` its ID; 2 VS: no foes, `level50`);
   take_engine_start returns -1 when there's none, else the foes copied (0 for VS); the
   CoopBattleStart says `engine`. engine / next_engine: one piece of a battle's traffic (the text
   duo_host_* / duo_guest_* hand out and take in, <= 12 KB), in order; next returns its length, 0
   none, -1 if it doesn't fit in `cap` with its NUL (it stays waiting). vs_ask / vs_answer: a VS
   challenge and its answer (take: 1 and the values, or 0). */
int coop_send_engine_on(const CoopClient* client, int on);
int coop_peer_engine(const CoopClient* client, int index);
/* Engine 12: how a battle together / VS with the player at `index` can run now. Returns 0 no
   partner, 1 on the engine, 2 waiting (the partner hasn't said yet), 3 refused (our game has no
   engine battles), 4 refused (the partner's game hasn't), 5 the developer's link battle
   (allow_link = IRON_COOP_LINK_BATTLES=1). `ours` = 1 when our game has engine battles on and
   ready. When refused, `msg` (cap bytes, may be NULL) gets the player's message ("... update
   your game"), else an empty string. */
int coop_together_route(const CoopClient* client, int index, int ours, int allow_link, char* msg, size_t cap);
/* Protocol 16: 1 = that player's game takes battle panel numbers from the host's engine (Engine 7). */
int coop_peer_engine_panel(const CoopClient* client, int index);
/* Protocol 17: 1 = that player's game takes the host's affix view and wild rolls (Engine 9). */
int coop_peer_engine_affixes(const CoopClient* client, int index);
int coop_send_engine_start(const CoopClient* client, uint32_t battle, uint8_t kind, const uint8_t* foes, int count,
                           uint16_t trainer, int level50);
int coop_take_engine_start(const CoopClient* client, CoopBattleStart* out, uint8_t* foes, size_t cap);
int coop_send_engine(const CoopClient* client, uint32_t battle, const char* body);
int coop_next_engine(const CoopClient* client, uint32_t* battle, char* out, size_t cap);
int coop_send_vs_ask(const CoopClient* client, uint32_t battle, int level50);
int coop_send_vs_answer(const CoopClient* client, uint32_t battle, int accept);
int coop_take_vs_ask(const CoopClient* client, uint32_t* battle, int* level50);
int coop_take_vs_answer(const CoopClient* client, uint32_t* battle, int* accept);

/* A battle on both games (protocol 7): the battle's own link traffic, carried as is and in order.
   Send `len` bytes (at most 6 KB; 1 if sent). Take the oldest piece: copied into `out`, returns
   its length, 0 if none, -1 if it doesn't fit in `cap` (it stays waiting). Clear forgets them. */
int coop_send_link(const CoopClient* client, const uint8_t* data, size_t len);
int coop_next_link(const CoopClient* client, uint8_t* out, size_t cap);
void coop_clear_link(const CoopClient* client);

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
