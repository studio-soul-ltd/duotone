/* The Duotone battle engine's C API (engine/capi/src/lib.rs has the details and the rules).
 *
 * Everything richer than a number is JSON text. Strings this API returns are freed with
 * duo_string_free; on failure a function returns NULL (or -1) and duo_last_error() says why.
 * Free every battle before its engine. One battle isn't used from two threads at once. */
#ifndef DUO_ENGINE_H
#define DUO_ENGINE_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct DuoEngine DuoEngine;
typedef struct DuoBattle DuoBattle;

/* The last error on this thread ("" if none); don't free it. */
const char* duo_last_error(void);

/* Loads the battle data (battler's battle-data/data folder); ~2.5 s, call it on a thread. */
DuoEngine* duo_engine_load(const char* data_dir);
void duo_engine_free(DuoEngine* engine);

/* Starts a battle from a Setup as JSON:
 * {"format":"doubles","seed":1,"mega":true,"sides":[[{"id":"me","name":"Nate","kind":"player","team":{"members":[…]}}],[…]]} */
DuoBattle* duo_battle_start(const DuoEngine* engine, const char* setup_json);
void duo_battle_free(DuoBattle* battle);

/* A player's choice: "move 0", "move 0,2", "move 0,mega", "switch 3", "pass"; ';' between Pokémon.
 * 0 = taken, -1 = refused (nothing changed). */
int duo_battle_choose(DuoBattle* battle, const char* player, const char* choice);
/* What the player may choose now (JSON), or "null". */
char* duo_battle_request(const DuoBattle* battle, const char* player);
/* The players the battle waits on (JSON array of ids). */
char* duo_battle_waiting(const DuoBattle* battle);
/* The log lines since the last call (JSON array of strings). */
char* duo_battle_new_log(DuoBattle* battle);
/* 1 over, 0 going on, -1 null battle. */
int duo_battle_ended(const DuoBattle* battle);

void duo_string_free(char* s);

/* ---- The host: one game battle run on the engine through the relay's mailbox IRONENGN ----
 * (docs/BATTLE_ENGINE.md "Engine 2: the host (Rust)"). Per frame, while the battle runs:
 *   copy the mailbox from RAM (0x284 bytes: relay v2; 0x1EC = v1, which has no level cap); if duo_host_wants_mons(): duo_host_add_mon() for
 *   every Pokémon of clients 0 and 1 (the clients' PokeCon, main +0xC8); then duo_host_step():
 *   kind 1 send: data[size] → dataAddr, request = 1, cmd, size, sendMask, then hostSeq = waitSeq;
 *   kind 2 end:  result, endFlags, caughtPos, monCount, mons[] (16 B each) → +0x11C…, and when the
 *                mailbox's version is 2: rewardCount → +0x1F0, rewards[] (12 B each) → +0x1F4;
 *                then request = 2, then hostSeq = waitSeq;
 *   kind 3 detach (or -1): attach = 2. Free the host once the battle is over. */
typedef struct DuoHost DuoHost;

/* The relay's EngineEndMon, byte for byte (16 bytes): copy mons[0..mon_count] to mailbox +0x12C. */
typedef struct DuoHostMon {
    uint8_t id;      /* BattleMon ID */
    uint8_t flags;   /* 1 HP, 2 EXP, 4 held item, 8 PP, 16 form (in pad[0]; relay v1 ignores it) */
    uint16_t hp;
    uint32_t exp;
    uint16_t item;
    uint8_t pp[4];
    uint8_t form;    /* EngineEndMon pad[0] */
    uint8_t pad;
} DuoHostMon;

/* The relay's EngineEndReward (v2), byte for byte (12 bytes): copy rewards[0..reward_count] to
 * mailbox +0x1F4 (and reward_count to +0x1F0). Written into the party data (end flag 4). */
typedef struct DuoHostReward {
    uint8_t id;      /* BattleMon ID */
    uint8_t flags;   /* 1 EVs, 2 banked EXP */
    uint8_t evs[6];  /* after the battle: HP, Atk, Def, Spe, SpA, SpD */
    uint32_t banked; /* EXP banked past the level cap, exact (the relay stores it in units of 32) */
} DuoHostReward;

typedef struct DuoHostRequest {
    uint32_t kind;        /* 0 nothing, 1 send, 2 end, 3 detach, 4 take an item out of the bag (relay
                             request 3: write request 3, cmd, size, sendMask 0, then hostSeq) */
    uint32_t cmd;         /* send: adapter command; take item: the item number */
    uint32_t size;        /* send: bytes at data (<= dataMax); take item: how many */
    uint32_t send_mask;   /* send: clients, 0 = all */
    const uint8_t* data;  /* send: valid until the next duo_host_step / duo_host_free; NULL if size 0 */
    uint32_t result;      /* end: 0 lost, 1 won, 2 draw, 3 ran, 5 caught */
    uint32_t end_flags;   /* end: 1 = copy the clients' Pokémon over the server's first, 2 = caught_pos,
                             4 = rewards (v2), 8 = the prize money doubles (v2) */
    uint32_t caught_pos;  /* end: 6 = nothing caught, else its place in the foe's party */
    uint32_t mon_count;
    DuoHostMon mons[12];
    uint32_t reward_count; /* end (relay v2) */
    DuoHostReward rewards[12];
} DuoHostRequest;

/* A host for a starting battle (state Ask): battle_type = BtlSetup +0 (0 wild, 1 trainer),
 * rule = BtlSetup +4 (0 single, 1 double, 2 triple), client_mask = the mailbox's (0b11, or
 * 0b1111 for a multi double with an ally: hand in clients 0-3's Pokémon then), seed 0 = random,
 * mega 1 = allowed. NULL = not hostable (answer Ask with 2). Free it before its engine. */
DuoHost* duo_host_new(const DuoEngine* engine, uint32_t battle_type, uint32_t rule,
                      uint32_t client_mask, uint64_t seed, int mega);
void duo_host_free(DuoHost* host);
/* Non-zero = copy the clients' Pokémon in (duo_host_add_mon) before the next step. The value is
 * a round number: 1 at the set-up, 2, 3 ... after a level-up's move screens (the player's pick in
 * the game's "forget a move?" screen is read from them). Copy them once per new number. */
int duo_host_wants_mons(const DuoHost* host);
/* One Pokémon of `client` in battle order: its BattleMon (0x224 bytes) and the 220-byte party
 * Pokémon its +0 points at (party may be NULL). 0 = kept. */
int duo_host_add_mon(DuoHost* host, uint32_t client, const uint8_t* battle_mon, size_t battle_mon_len,
                     const uint8_t* party, size_t party_len);
/* One frame: returns out->kind, or -1 (bad mailbox: treat as detach; duo_last_error says why). */
int duo_host_step(DuoHost* host, const uint8_t* mailbox, size_t len, DuoHostRequest* out);
/* The battle panel's Mega button: our place 0 / 1, with the next move. */
void duo_host_set_mega(DuoHost* host, uint32_t place, int on);
/* Frames the clients may take on commands 1 / 8 before the host detaches (0 = never; 7200). */
void duo_host_set_timeout(DuoHost* host, uint32_t frames);
/* The Foe AI (Engine 6): the trainer battled (BtlSetup +0x4C trainerSetups[1] -> +0 trainerID;
 * 0xFFFFFFFF = none) and the game's Challenge Mode (every trainer one AI level up). Call right
 * after duo_host_new. */
void duo_host_set_foe(DuoHost* host, uint32_t trainer, int challenge);
/* Force the Foe AI level: 0 Wild (random), 1 Route, 2 Gym, 3 Leader, -1 = the table's. */
void duo_host_set_ai_level(DuoHost* host, int level);
/* The glue writes kind 4 (take an item out of the bag: relay request 3). Off by default: a glue
 * that doesn't write it would leave the relay waiting. Off, a used item stays in the bag. */
void duo_host_set_take_items(DuoHost* host, int on);
/* Engine 12: a give-up before command 1. 0 (default, players): command 1 (kind 1), then
 * the end as ran away (kind 2) at the next wait. 1 (developer switch IRON_ENGINE_FALLBACK=1): kind 3 (detach) and the
 * game's own battle code takes it. After command 1 a give-up is always kind 3. */
void duo_host_set_fallback(DuoHost* host, int on);
/* Engine 12 test switch: the host gives up at the relay's next wait (as if it refused the teams). */
void duo_host_test_give_up(DuoHost* host);
/* ---- Engine 14: Pick four at the team preview (docs/BATTLE_ENGINE.md "Engine 14: Pick four") ----
 * Gym Leaders, the Elite Four and the Champion: both sides see each other's team and pick 4.
 * All of it happens at the battle's first wait, before command 1: duo_host_wants_mons() is 1
 * right after duo_host_new (hand the Pokémon in at once), the host then sends kind 1 with
 * cmd 0x80 (RELAY_ARRANGE, relay v3: written like any send; the relay itself puts the parties in
 * pick order) and only then command 1. Without a screen nothing else is needed: the player
 * brings the first four. With one: */
typedef struct DuoPreviewMon {
    uint16_t species;
    uint8_t form, level;
    uint8_t gender;      /* 0 male, 1 female, 2 none */
    uint8_t pad;
    uint16_t item;       /* ours only (0 for the foe's) */
    uint16_t hp, max_hp; /* ours only */
} DuoPreviewMon;
typedef struct DuoTeamPreview {
    uint32_t pick;        /* how many to pick: 4 (all when the player has fewer) */
    uint32_t our_count, their_count;
    DuoPreviewMon ours[6], theirs[6];   /* party order */
} DuoTeamPreview;
/* Pick four 1 on, 0 off, -1 from the AI table (default). Right after duo_host_new. */
void duo_host_set_pick_four(DuoHost* host, int on);
/* 1 = this glue shows the team preview screen: the host waits for duo_host_set_team_preview. */
void duo_host_set_preview_wait(DuoHost* host, int on);
/* 1 = show the screen now (waiting), 2 = a preview but the picks are in, 0 = none, -1 null. */
int duo_host_team_preview(const DuoHost* host, DuoTeamPreview* out);
/* The picks: party places 0-5 (as listed), leads first, `pick` of them. 1 taken, 0 refused. */
int duo_host_set_team_preview(DuoHost* host, const uint8_t* picks, size_t count);
/* 1 once the end or a detach was handed out. */
int duo_host_finished(const DuoHost* host);
/* The host's notes since the last call (JSON array of strings), for the flight recorder. */
char* duo_host_take_log(DuoHost* host);
/* Engine 7: the battle panel's numbers (JSON: mons, choosers with each move's effectiveness and
   damage range per target, field), or NULL; free with duo_string_free. Cheap to call every frame
   (worked out once per choice point). */
char* duo_host_panel(DuoHost* host);
/* The route Pokedex's facts about the dungeon at a zone (JSON: name, rarity {plain, trained, ...}
   in percent, rustling_rarity, habitat, doubles), or NULL (no dungeon there). No battle needed. */
char* duo_dungeon_info(int zone);
/* Engine 9: the battle's Pokemon rarity and affixes as the player may see them (JSON array of
   {id, rarity 0-4, affixes: [names]}; plain ones left out; a foe's affixes once shown), or NULL. */
char* duo_host_affixes(DuoHost* host);
/* Engine 9: wild Pokemon whose rolled affixes must be written into the game's records of them
   (JSON array of {pid, affixes?, set?}: `set` = a dungeon patch Pokemon's hand set, 2026-12-02),
   each handed out once. Free with duo_string_free. */
char* duo_host_take_affix_writes(DuoHost* host);
/* Engine 9: writes affixes (one entry's "affixes" object as JSON) into a Pokemon record in place
   (len >= 136: box form or a party record's first 136 bytes). 1 written, 0 not that Pokemon, -1 bad args. */
int duo_affix_patch(uint8_t* record, size_t len, uint32_t pid, const char* affixes);
/* 2026-12-02: writes one whole entry of duo_host_take_affix_writes ({pid, affixes?, set?} as JSON):
   its affixes and its hand set (moves, item, ability, nature, IVs, EVs) into a record in place, as
   duo_affix_patch. 1 written, 0 not that Pokemon, -1 bad args. */
int duo_record_patch(uint8_t* record, size_t len, uint32_t pid, const char* entry);
/* The panel's Mega button for our place as it is now (while the player picks): the numbers are
   worked out again for the Mega form. Cheap every frame. (The choice still uses duo_host_set_mega.) */
void duo_host_set_panel_mega(DuoHost* host, uint32_t place, int on);
/* The game's server command format table (0x60 bytes at overlay 167 0x21D6E50) against the
 * host's: 1 same, 0 different (don't attach), -1 null. Once per battle, before attaching. */
int duo_host_check_formats(const uint8_t* table, size_t len);

/* --- Battles together and VS battles (docs/BATTLE_ENGINE.md "Engine 5") ----------------------
 * The host's game: duo_host_new_remote instead of duo_host_new (kind 0 together: client_mask
 * 0b111, a double, wild or trainer; kind 1 VS: a trainer double, 0b11, Pick four, `level50`),
 * then everything as for duo_host_*; each frame also pump the pieces: duo_host_next_outgoing ->
 * coop_send_engine, coop_next_engine -> duo_host_receive. The co-op session tells the host when
 * the guest's connection drops (set_guest_away 1 / 0), is gone for good (set_guest_gone) and
 * when our own game leaves (abandon: ran away). winner: 0 the host's side, 1 the other, -1 tie,
 * -2 not yet.
 * The guest's game: answer its relay's Ask with attach = 1, then duo_guest_* exactly as the
 * host's glue uses duo_host_* (wants_mons / add_mon / step / the same DuoHostRequest kinds),
 * pumping coop_next_engine -> duo_guest_receive and duo_guest_next_outgoing -> coop_send_engine;
 * resume after the co-op client rejoined; host_gone when the host left / the room closed. VS:
 * team_preview / set_team_preview for its own Pick four screen; winner 1 we won, 0 lost,
 * -1 tie, -2 not known. next_outgoing: length, 0 none, -1 doesn't fit `cap` (12 KB always do). */
typedef struct DuoGuest DuoGuest;
DuoHost* duo_host_new_remote(const DuoEngine* engine, uint32_t battle_type, uint32_t rule, uint32_t client_mask,
                             uint64_t seed, int mega, uint32_t kind, int level50);
int duo_host_receive(DuoHost* host, const char* body);
int duo_host_next_outgoing(DuoHost* host, char* out, size_t cap);
void duo_host_set_guest_away(DuoHost* host, int away);
void duo_host_set_guest_gone(DuoHost* host);
void duo_host_abandon(DuoHost* host);
int duo_host_winner(const DuoHost* host);
/* 1 = the guest hasn't caught up (away, or requests before its end unanswered): the glue keeps the
 * finished host so the guest's late resume still gets its end (IronEngine "linger"). */
int duo_host_guest_behind(const DuoHost* host);

DuoGuest* duo_guest_new(void);
void duo_guest_free(DuoGuest* guest);
int duo_guest_receive(DuoGuest* guest, const char* body);
int duo_guest_wants_mons(const DuoGuest* guest);
int duo_guest_add_mon(DuoGuest* guest, uint32_t client, const uint8_t* battle_mon, size_t battle_mon_len,
                      const uint8_t* party, size_t party_len);
int duo_guest_step(DuoGuest* guest, const uint8_t* mailbox, size_t len, DuoHostRequest* out);
int duo_guest_next_outgoing(DuoGuest* guest, char* out, size_t cap);
void duo_guest_resume(DuoGuest* guest);
void duo_guest_host_gone(DuoGuest* guest);
void duo_guest_set_mega(DuoGuest* guest, uint32_t place, int on);
int duo_guest_team_preview(const DuoGuest* guest, DuoTeamPreview* out);
int duo_guest_set_team_preview(DuoGuest* guest, const uint8_t* picks, size_t count);
int duo_guest_winner(const DuoGuest* guest);
int duo_guest_finished(const DuoGuest* guest);
char* duo_guest_take_log(DuoGuest* guest);
/* Engine 7 for a shared battle (coop protocol 16's `engine` `panel`): the host works the guest's
 * panel numbers out and sends them. Host: duo_host_set_guest_panel(1) when the guest's game said
 * panel. Guest: duo_guest_set_host_panel(1) when the host's did; duo_guest_set_panel_mega as the
 * button changes; duo_guest_panel = the numbers for the choice asked now (NULL = none: read RAM). */
void duo_host_set_guest_panel(DuoHost* host, int on);
void duo_guest_set_host_panel(DuoGuest* guest, int on);
void duo_guest_set_panel_mega(DuoGuest* guest, uint32_t place, int on);
char* duo_guest_panel(DuoGuest* guest);
/* Engine 9 for a shared battle (coop protocol 17's `engine` `affixes`): the host sends the guest
 * its affix view and the wild rolls. Host: duo_host_set_guest_affixes(1) when the guest's game said
 * affixes. Guest: duo_guest_affixes = the JSON of duo_host_affixes from its side (NULL = none);
 * duo_guest_take_affix_writes = rolls to write into its own copies (duo_affix_patch), each once. */
void duo_host_set_guest_affixes(DuoHost* host, int on);
char* duo_guest_affixes(DuoGuest* guest);
char* duo_guest_take_affix_writes(DuoGuest* guest);
/* Engine 11: battle logs and replays (docs/BATTLE_ENGINE.md "Engine 11"). Every engine battle keeps
 * a record (setup with the seed, every choice, the log, the host's notes); the last 3 finished and
 * the running ones are kept. duo_host_wants_view = 1 when the host wants the game's view of the
 * field (once per turn, at the choice); duo_host_note_view hands it in: count × (client, place,
 * species, HP, max HP). duo_records_json = them all (JSON array; free with duo_string_free);
 * duo_records_save writes battle-1.json … into a folder (count, -1 = error). */
int duo_host_wants_view(const DuoHost* host);
void duo_host_note_view(DuoHost* host, const uint32_t* entries, size_t count);
char* duo_records_json(void);
int duo_records_save(const char* dir);

/* ---- The on-device files (engine/capi/src/ondevice.rs, docs/ON_DEVICE_FILES.md) ----
 * The app makes its ROM-made files (battle_data.tsv, icons/, item_icons/, type_icons/,
 * kyurem/gltf/) from the player's Duotone.nds on first start, never ships them.
 * duo_ondevice_check_rom: is it a clean US Black 2? Reads the whole file (1-3 s: on a thread);
 *   JSON {"ok":true,"code":"IREO","title":"...","convert":null} or {"ok":false,"message":"..."}.
 * duo_ondevice_needed: 1 when out_dir's files are missing / stale (ondevice.stamp), 0 up to date.
 * duo_ondevice_start: makes them on its own thread (~1 s on a Mac); poll progress (0-100), state
 *   (0 working, 1 done, -1 failed), step (words), error (NULL unless failed), summary (JSON once
 *   done); free waits for the thread. Strings are freed with duo_string_free. */
typedef struct DuoOnDevice DuoOnDevice;
char* duo_ondevice_check_rom(const char* path);
/* duo_ondevice_check_header: the first bytes (16) + the file's size alone: {"ok":false,"message":...}
 * for a zip, a save file, another game, a trimmed copy; else {"ok":true} (then check_rom decides). */
char* duo_ondevice_check_header(const uint8_t* header, size_t len, uint64_t size);
int duo_ondevice_needed(const char* rom_path, const char* out_dir);
DuoOnDevice* duo_ondevice_start(const char* rom_path, const char* out_dir);
int duo_ondevice_progress(const DuoOnDevice* job);
int duo_ondevice_state(const DuoOnDevice* job);
char* duo_ondevice_step(const DuoOnDevice* job);
char* duo_ondevice_error(const DuoOnDevice* job);
char* duo_ondevice_summary(const DuoOnDevice* job);
void duo_ondevice_free(DuoOnDevice* job);

#ifdef __cplusplus
}
#endif

#endif
