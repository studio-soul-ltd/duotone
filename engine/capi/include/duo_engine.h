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

/* The route Pokedex's facts about the dungeon at a zone (JSON: name, rarity {plain, trained, ...}
   in percent, rustling_rarity, habitat, doubles), or NULL (no dungeon there). No battle needed. */
char* duo_dungeon_info(int zone);

/* Engine 11: battle logs and replays (docs/BATTLE_ENGINE.md "Engine 11"). Every engine battle keeps
 * a record (setup with the seed, every choice, the log, the host's notes, the game's view each
 * turn); the last 3 finished and the running ones are kept. duo_records_json = them all (JSON
 * array; free with duo_string_free); duo_records_save writes battle-1.json ... into a folder
 * (count, -1 = error). */
char* duo_records_json(void);
int duo_records_save(const char* dir);

/* A game battle on the engine is the Battle link's (duo_link_*, at the end of this file). Until
 * Refactor 5 (2026-12) the app drove a DuoHost / DuoGuest itself through 57 functions declared
 * here (duo_host_*, duo_guest_*, duo_affix_patch, duo_record_patch): all gone. */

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

/* ---- The game data reader (engine/capi/src/reader.rs, engine/reader, docs/GAME_DATA_READER.md) ----
 * Every screen reads the game's Pokemon and battle_data.tsv's names through these; none keeps a
 * decoder or a parser of its own.
 *
 * duo_reader_*: given only "read the game's memory" (DuoGameMemory: read(user, addr, out, len)
 * fills out with len bytes at addr, 1 = read, 0 = not readable). Called on the emulator thread;
 * memory is read only during the call. A DuoMon is everything a screen shows; names are the
 * game's text units (0-ended; 0x246D / 0x246E are its own male / female signs); stats, IVs, EVs
 * in the game's order (HP, Atk, Def, Spe, SpA, SpD). A box Pokemon's level and stats are worked
 * out from the tables (duo_data_open first). Record results: 1 a Pokemon, 0 an empty slot
 * (species 0), -1 not a record (unreadable / doesn't decrypt). */
typedef struct DuoGameMemory {
    void* user;
    int (*read)(void* user, uint32_t addr, uint8_t* out, uint32_t len);
    /* write(user, addr, bytes, len) writes len bytes at addr: 1 = written, 0 = not writable
     * (nothing written). Only the Battle link writes (duo_link_frame); NULL for readers. */
    int (*write)(void* user, uint32_t addr, const uint8_t* bytes, uint32_t len);
} DuoGameMemory;

typedef struct DuoMon {
    uint32_t pid, experience, banked_exp, status;
    uint16_t species, item, ability, tid, sid, ball, met_place, egg_place, hp;
    uint16_t stats[6];        /* max HP, Atk, Def, Spe, SpA, SpD */
    uint16_t moves[4];
    uint16_t nickname[12];    /* the species' name when not nicknamed (the game writes it) */
    uint16_t ot_name[9];
    uint8_t form, nature, gender /* 0 male 1 female 2 none */, level, friendship, markings, pokerus;
    uint8_t rarity;           /* 0 plain .. 4 Legendary */
    int8_t veteran_type;      /* -1 none */
    uint8_t hidden_ability, egg, nicknamed, shiny, fateful, ot_female;
    uint8_t party;            /* 1 = the record had its battle stats part */
    uint8_t met_level, ribbons;
    uint8_t met_date[3], egg_date[3];   /* year from 2000, month, day */
    uint8_t pp[4], pp_ups[4], ivs[6], evs[6];
    uint8_t prefix_count, suffix_count; /* affix ids this build knows */
    uint8_t prefixes[4], suffixes[4];
} DuoMon;

int duo_reader_decode(const uint8_t* bytes, size_t len, DuoMon* out);   /* 220 or 136 bytes */
int duo_reader_record(const DuoGameMemory* mem, uint32_t addr, int party_form, DuoMon* out);
/* changes to a 220-byte party record the caller holds (never the game's memory: the caller writes
 * the bytes back), encrypted again with a fresh checksum; stats from the tables (duo_data_open
 * first). 1 = done, 0 = not a party record (set_level: or a species the tables don't know). */
int duo_record_set_evs(uint8_t* bytes, size_t len, const uint8_t evs[6]);   /* the HP keeps its damage */
int duo_record_set_level(uint8_t* bytes, size_t len, uint8_t level);         /* EXP at the level's start, HP full */
/* either form (220 or 136 bytes; only the first 136 change): the summary's move swap (moves,
 * PP and PP Ups of places a and b, 0-3; 1 done, 0 a place empty / not a record) and markings
 * (mark 0-5; 1 on now, 0 off now, -1 not a record) */
int duo_record_swap_moves(uint8_t* bytes, size_t len, int a, int b);
int duo_record_toggle_marking(uint8_t* bytes, size_t len, uint8_t mark);
/* either form: the Moves screen's anytime swap, move mv into place slot (0-3) with pp PP (the
 * move's full PP: the caller reads it from the ROM's move data) and no PP Ups, as the game's
 * PokeParty_SetMove. The move that was there (0 = empty); -1 = not done (no move, the move known
 * in another place, not a record) */
int duo_record_set_move(uint8_t* bytes, size_t len, int slot, uint16_t mv, uint8_t pp);
/* the Moves screen's "Can learn" list: every level-up move a Pokemon of species / form could have
 * learned by level, its earlier evolutions' included, newest first, from the ROM's base data
 * (a/0/1/6), learnsets (a/0/1/8) and evolutions (a/0/1/9) as whole NARC files. Up to cap entries
 * into out; returns how many there are in all. from = 0 its own learnset, else the earlier
 * evolution's species; level 0 = on evolving. */
typedef struct DuoLearnable { uint16_t mv, from; uint8_t level; } DuoLearnable;
int duo_learnable(const uint8_t* personal, size_t personal_len, const uint8_t* learnsets, size_t learnsets_len,
                  const uint8_t* evolutions, size_t evolutions_len, uint16_t species, uint8_t form, uint8_t level,
                  DuoLearnable* out, size_t cap);
/* the party at addr (u32 capacity 6, u32 count, 220-byte records): out[0..6], the count, -1 = not a party */
int duo_reader_party(const DuoGameMemory* mem, uint32_t addr, DuoMon* out);
/* the save's data in RAM: from the party's address in it (save +0x18E00), or from the field's
 * player state (GameData +0x114, whose +0x194 points at the party); 0 = not found */
uint32_t duo_reader_save_from_party(uint32_t party_addr);
uint32_t duo_reader_save_from_player_state(const DuoGameMemory* mem, uint32_t player_state);
uint32_t duo_reader_box_record(uint32_t save_base, uint32_t box, uint32_t slot);
int duo_reader_box(const DuoGameMemory* mem, uint32_t save_base, uint32_t box, DuoMon* out);   /* out[0..30]: 30, -1 */
int duo_reader_badges(const DuoGameMemory* mem, uint32_t save_base);
int duo_reader_dex_caught(const DuoGameMemory* mem, uint32_t save_base, uint16_t species);
/* the game's heap blocks in use by their source file's name ("procsys.c", "btl_setup.c" ...):
 * data addresses into out[0..cap], how many in all (reads all of main RAM once) */
size_t duo_reader_heap_blocks(const DuoGameMemory* mem, const char* name, uint32_t* out, size_t cap);
int duo_reader_heap_block_used(const DuoGameMemory* mem, uint32_t data, const char* name);

/* duo_data_*: battle_data.tsv for every screen, from any thread. duo_data_open(dir) once (the
 * folder with battle_data.tsv, icons/, item_icons/, type_icons/): reads it now, then checks the
 * files every second and swaps in a changed battle_data.tsv once it reads whole (a broken one
 * leaves the old tables). duo_data_generation moves on with every swap, tables or icons, and
 * when another folder is opened (caches start again). duo_data_reload_now: 1 new tables, 0 nothing to read, -1 it
 * doesn't read (duo_data_last_error says why; free with duo_string_free).
 * duo_data_text: UTF-8 into buf[0..cap] (0-ended, cut to fit), returns its whole length (0 none). */
int duo_data_open(const char* dir);
uint32_t duo_data_generation(void);
int duo_data_reload_now(void);
char* duo_data_last_error(void);

enum {
    DUO_TEXT_SPECIES = 1, DUO_TEXT_MOVE = 2, DUO_TEXT_MOVE_DESCRIPTION = 3, DUO_TEXT_MOVE_CATEGORY = 4,
    DUO_TEXT_MOVE_TARGET = 5, DUO_TEXT_ITEM = 6, DUO_TEXT_ITEM_DESCRIPTION = 7, DUO_TEXT_ABILITY = 8,
    DUO_TEXT_TYPE = 9, DUO_TEXT_PLACE = 10 /* Q lines */, DUO_TEXT_ZONE_PLACE = 11 /* Z lines */,
    DUO_TEXT_TRAINER_CLASS = 12, DUO_TEXT_TRAINER_NAME = 13, DUO_TEXT_AFFIX_NAME = 14,
    DUO_TEXT_AFFIX_TEXT = 15, DUO_TEXT_AFFIX_KIND = 16, DUO_TEXT_AFFIX_WEIGHT = 17,
    /* by index into their lists: */
    DUO_TEXT_TEST_FORM = 18, DUO_TEXT_TEST_PICTURE_SIDE = 19, DUO_TEXT_CREDIT_SIDE = 20,
    DUO_TEXT_CREDIT_KIND = 21, DUO_TEXT_CREDIT_ARTISTS = 22, DUO_TEXT_CREDIT_ANIMATORS = 23,
    DUO_TEXT_CREDIT_SHINY = 24, DUO_TEXT_CREDIT_CONFIDENCE = 25, DUO_TEXT_CREDIT_REVIEWERS = 26,
    DUO_TEXT_CREDIT_EARLIER = 27, DUO_TEXT_CREDIT_FORM_NAME = 28
};
size_t duo_data_text(int kind, int32_t id, char* buf, size_t cap);

typedef struct DuoMoveFacts { uint8_t kind /* type */, category /* 0 status 1 physical 2 special */, pp; int8_t priority; uint16_t power, accuracy /* 101 never misses */; } DuoMoveFacts;
typedef struct DuoSpeciesFacts { uint8_t types[2], base[6] /* game order */, growth; } DuoSpeciesFacts;
typedef struct DuoItemFacts { uint32_t price, pockets; } DuoItemFacts;
typedef struct DuoEncounter { uint16_t species; uint8_t method /* 0 grass .. 6 fishing ripples */, season, min_level, max_level, chance; } DuoEncounter;
int duo_data_move(uint16_t id, DuoMoveFacts* out);         /* 1 known, 0 not */
int duo_data_species(uint16_t id, DuoSpeciesFacts* out);
int duo_data_item(uint16_t id, DuoItemFacts* out);
int duo_data_effectiveness(uint8_t attacker, uint8_t defender);   /* 0 / 2 / 4 / 8 */
int duo_data_level_cap(uint8_t badges, uint32_t* leader);          /* 0 = not known */
uint32_t duo_data_level_exp(uint16_t species, uint8_t level);    /* EXP at the level's start (unknown species: medium fast) */
int duo_data_mega(uint16_t item, uint16_t* species, uint8_t* form);
int duo_data_zone_encounters(uint16_t zone);                       /* file, -1 none, -2 unknown zone */
size_t duo_data_encounters(uint16_t file, DuoEncounter* out, size_t cap);

/* The EV ceiling (Pocket piece 7, src/evs.rs): the badge-paced cap on every stat's EVs that
 * battles, the island's machines and trainers' teams obey; the stat training games ask here.
 * Stats in the game's order: 0 HP, 1 Attack, 2 Defense, 3 Speed, 4 Sp. Atk, 5 Sp. Def. */
enum { DUO_EV_HP = 0, DUO_EV_ATK = 1, DUO_EV_DEF = 2, DUO_EV_SPE = 3, DUO_EV_SPA = 4, DUO_EV_SPD = 5 };
uint16_t duo_ev_stat_max(void);                                    /* 252 */
uint16_t duo_ev_total_max(void);                                   /* 510 */
uint16_t duo_ev_ceiling(int badges, int level_cap_off);            /* 0-8 (more = 8); < 0 = not known: 252; level_cap_off != 0 (IRONSAVE settings & 0x0002): 252 */
uint16_t duo_ev_room(const uint8_t* evs /* 6 */, int stat, uint16_t ceiling);   /* more EVs that stat may take */

/* Lists as numbers (each entry's numbers one after another): ZONE_TRAINERS (key = zone; trainer
 * ids), AFFIXES, TRAINERS, ENCOUNTER_FILES, ITEMS: 1; ZONES (zone, file), CREDITS / TEST_FORMS /
 * TEST_PICTURES (species, form): 2; MEGAS (item, species, form): 3; SPRITES (species, form, base,
 * palette, shiny palette): 5.
 * duo_data_count = entries, duo_data_list = numbers in all. */
enum {
    DUO_LIST_ZONE_TRAINERS = 1, DUO_LIST_AFFIXES = 2, DUO_LIST_ZONES = 3, DUO_LIST_CREDITS = 4,
    DUO_LIST_TEST_FORMS = 5, DUO_LIST_TEST_PICTURES = 6, DUO_LIST_SPRITES = 7, DUO_LIST_TRAINERS = 8,
    DUO_LIST_ENCOUNTER_FILES = 9, DUO_LIST_MEGAS = 10, DUO_LIST_ITEMS = 11
};
size_t duo_data_count(int list, int32_t key);
size_t duo_data_list(int list, int32_t key, int32_t* out, size_t cap);

/* ---- A battle on the engine (engine/capi/src/link.rs, engine/host/src/link.rs,
 * docs/BATTLE_ENGINE.md "The Battle link (Refactor 5)") ----
 * One DuoLink per running game, for as long as the game runs. The app does four jobs for it:
 * read Game memory and write it (a DuoGameMemory with both functions), pass co-op messages
 * (duo_link_receive / duo_link_next_outgoing), and call duo_link_frame once a frame with the
 * time. The link does the rest: it finds the relay's mailbox, answers the game's question at each
 * battle's start, reads the Pokemon, writes every request, and runs the battle as its Host or as
 * the Guest of the other player's game (the app never learns which). Settings are given once.
 * One link isn't used from two threads at once: hold one lock round every duo_link_* call. */
typedef struct DuoLink DuoLink;

typedef struct DuoLinkSettings {   /* each 1 = on, 0 = off */
    int fallback;        /* developer switch IRON_ENGINE_FALLBACK=1: a battle the engine can't take
                            goes to the game's own code (off: it ends as "ran away") */
    int test_refuse;     /* test switch IRON_ENGINE_TEST_REFUSE=1 */
    int test_give_up;    /* test switch IRON_ENGINE_TEST_GIVEUP=1 */
    int preview_screen;  /* the app shows Pick four's team preview screen (IRON_NO_TEAM_PREVIEW=1 = 0) */
} DuoLinkSettings;

typedef struct DuoLinkFrame {
    uint64_t now_ms;          /* a clock that only goes forward, in milliseconds */
    uint32_t frame;           /* the emulated frame's number (for the log's lines) */
    int mode;                 /* 0 the game's own battle code, 1 a test script drives the relay,
                                 2 battles on the engine */
    const DuoEngine* engine;  /* the app's engine once it has loaded, else NULL */
    int loading;              /* 1 = still loading (NULL and 0 = it failed to load) */
} DuoLinkFrame;

typedef struct DuoShared {
    uint32_t battle;      /* the co-op session's number for it (not 0) */
    int host;             /* 1 = we run the engine for it, 0 = the other game does */
    uint32_t kind;        /* 0 a Battle together, 1 a VS battle */
    int level50;
    int partner_panel;    /* the other game takes / sends battle panel numbers (coop protocol 16) */
    int partner_affixes;  /* ... the affix view and wild rolls (coop protocol 17) */
    const char* partner;  /* the other player's name (UTF-8; may be NULL) */
} DuoShared;

typedef struct DuoOurMon {
    uint16_t species;
    uint8_t present, valid;   /* the list has a Pokemon here / its party record could be found */
    int32_t item;             /* its held item (-1 = its record doesn't read) */
} DuoOurMon;

typedef struct DuoLinkState {
    uint32_t mailbox;         /* the live mailbox (0 = not found) */
    uint8_t in_battle, asked;
    uint8_t hosting;          /* our own engine plays this game's battle */
    uint8_t on_engine;        /* a battle on the engine (here or the other game's) */
    uint8_t key_stone;        /* the bag holds a Key Stone (read at the battle's start) */
    uint8_t waiting_for_partner;
    uint8_t ending, attached; /* from Game memory (0 without it): the game is in its closing / the
                                 engine plays this battle (poke_con, my_client, style, bag are good) */
    int32_t winner;           /* a VS battle, from our side: 1 won, 0 lost, -1 a draw, -2 not known */
    /* the shared battle running, lingering or pending here: number (0 none), role (1 host,
     * 2 guest), kind (0 together, 1 VS) */
    uint32_t shared_battle, shared_role, shared_kind;
    /* the control port's report of a shared battle */
    uint32_t report_role, report_battle;
    uint8_t report_pending, report_running, report_versus, report_waiting;
    uint32_t inbox, outbox, received, sent;
    int32_t report_winner;
    /* from Game memory: the clients' PokeCon, the player's client, the battle style (0 single,
     * 1 double, 2 triple, 3 rotation), the bag (0 none), our party in battle order */
    uint32_t poke_con, my_client, style, bag, our_count;
    DuoOurMon ours[6];
} DuoLinkState;

typedef struct DuoLinkPreviewMon {
    uint32_t species, form, level;
    uint32_t gender;             /* 0 male, 1 female, 2 none */
    uint32_t item, hp, max_hp;   /* ours only (0 for the foe's) */
    uint16_t nick[11];           /* ours: the nickname in the game's text units (0 = none) */
    uint16_t pad;
} DuoLinkPreviewMon;

typedef struct DuoLinkPreview {
    int32_t status;       /* 1 = show the screen (the battle waits for the picks), 2 = the picks
                             are in, 0 = none */
    uint32_t trainer;     /* the foe's trainer id (0xFFFFFFFF = none) */
    uint32_t style;       /* 0 single (one lead), 1 double (two) */
    uint32_t pick, our_count, their_count;
    DuoLinkPreviewMon ours[6], theirs[6];   /* party order */
    int32_t last_send;    /* the last picks' answer: 1 taken, 0 refused, -1 none yet */
    char error[192];      /* why they were refused (UTF-8, 0-ended, cut to fit) */
    char title[96];       /* a VS battle: the other player's name, in place of the trainer's */
} DuoLinkPreview;

/* settings NULL = every switch off, the team preview screen on */
DuoLink* duo_link_new(const DuoLinkSettings* settings);
void duo_link_free(DuoLink* link);
/* One emulated frame. Returns the mailbox's address when this frame's search found it, else 0. */
uint32_t duo_link_frame(DuoLink* link, const DuoGameMemory* mem, const DuoLinkFrame* input);
/* What the screens ask. mem NULL = without the parts read from Game memory. */
void duo_link_state(const DuoLink* link, const DuoGameMemory* mem, DuoLinkState* out);
/* The lines for the app's log since the last call ("[engine f=...] ...", '\n' between them), or
 * NULL when there are none. Free with duo_string_free. */
char* duo_link_take_log(DuoLink* link);
/* The co-op session: the next battle this game asks about is this shared one (forgotten after
 * about 30 s without a battle). */
void duo_link_set_shared(DuoLink* link, const DuoShared* shared);
void duo_link_receive(DuoLink* link, const char* body);
/* The next co-op message for the other game (0-ended) and its battle's number: its length,
 * 0 = none. Negative = it doesn't fit cap: minus the room it needs (length + 1); it stays queued,
 * so grow out to that and call again. */
int duo_link_next_outgoing(DuoLink* link, uint32_t* battle, char* out, size_t cap);
/* 1 the Guest's connection dropped, 2 it is back, 3 the Guest left for good, 4 our own game left
 * the room (ran away on both), 5 (a Guest's game) our connection is back, 6 the Host left. */
enum {
    DUO_GUEST_AWAY = 1, DUO_GUEST_BACK = 2, DUO_GUEST_GONE = 3, DUO_ABANDON = 4, DUO_RESUME = 5,
    DUO_HOST_GONE = 6
};
void duo_link_partner_event(DuoLink* link, int event);
/* The battle panel's Mega button for our place 0 / 1. panel_only 0: it Mega Evolves with its next
 * move. 1: the button as it is now while the player picks (the panel's numbers follow). */
void duo_link_set_mega(DuoLink* link, uint32_t place, int on, int panel_only);
/* The battle panel's numbers / the Pokemon's rarity and affixes as the player may see them
 * (JSON), or NULL. Free with duo_string_free. Cheap every frame. */
char* duo_link_panel(DuoLink* link);
char* duo_link_affixes(DuoLink* link);
/* Pick four's team preview screen into out: 1 = show it, 0 = don't. */
int duo_link_team_preview(const DuoLink* link, DuoLinkPreview* out);
/* Its picks: party places 0-5 in pick order, leads first (handed in on the next frame). */
void duo_link_send_team_preview(DuoLink* link, const uint8_t* picks, size_t count);
/* The Pokemon IDs of the ability pop-ups handed to the game since the last call, in order: how
 * many were written to out[0..cap] (at most 32 are kept). */
size_t duo_link_take_popups(DuoLink* link, uint8_t* out, size_t cap);

/* ---- The opening scene (engine/capi/src/opening.rs, docs/OPENING_SCENE_PLAN.md) ----
 * An opening timeline (a src/opening/ file) flown over the town read from the ROM bytes the app
 * holds (not copied; nothing written), drawn by Map Studio's renderer (mapstudio/crates/flyview)
 * into the framebuffer bound when duo_opening_draw is called.
 *
 * duo_opening_load_at (the app's call): checks the timeline at once (NULL on a bad file / argument, or a shader_dir
 *   that isn't a real folder: duo_last_error), then reads the town, its people's pictures and
 *   shader_dir's shaders on a thread of its own. shader_dir: the app's shaders/ (Android: the
 *   folder the app extracted them to from its assets; an asset path is not a folder). rom stays
 *   valid and unchanged until duo_opening_status != 0 or the free.
 *   who: which of the boy / girl actors is "you" and the models they wear (NULL = the file's cast).
 *   month: the DS clock's month (1-12, the one the game reads): the town's season when the file
 *   names none (the game's rule: flyview's Season::of_month); 0 or anything outside 1-12 (a
 *   clock never set) = spring.
 *   hour: the DS clock's hour (0-23, else midday): a timeline whose light is "clock" is drawn in
 *   the game's part of the day then (morning, day, evening, night, late night) in that season.
 *   duo_opening_load_in = duo_opening_load_at at midday, duo_opening_load = month 0 too: kept for
 *   apps built before them (the pinned fork; a fork proof's BASE build links this library);
 *   deleted once no pinned app calls them.
 * duo_opening_progress 0-100; duo_opening_status 0 loading, 1 ready, -1 failed (duo_opening_error:
 *   a loading thread that crashed is a failure too).
 * duo_opening_gl_init / _draw / _gl_free: on the thread whose context (3.3 core+ / GLES 3) is
 *   current; loader(name, user) returns its GL functions (Qt's getProcAddress). gl_init refuses
 *   while a GPU side is held. draw: the moment t seconds in at w x h (the viewport is set);
 *   0 = drawn, -1 = error (only this call's: duo_last_error).
 * Context lost (Android drops it with the surface; Qt may make a new one): duo_opening_gl_lost
 *   forgets the GPU side without any GL call (its objects went with the context), then
 *   duo_opening_gl_init on the new one.
 * duo_opening_pick: the player picks the boy (1) or the girl (2) at t (the prologue's choice).
 * The JSON (exact keys: opening.rs's Info / State, pinned by tests/opening.rs). Free each string
 *   with duo_string_free.
 *   duo_opening_info, once ready: {kind "prologue"/"opener", duration, skip, choice, zones [..],
 *     blocks, meshes, materials, triangles, people, extras, people_without_frames,
 *     actors [{id, role, who, model, frames}]}.
 *   duo_opening_state, the moment t at w x h (NULL while loading or on a bad size): {t, phase
 *     ("playing" / "choosing" / "after_boy" / "after_girl" / "after_pokemon" / "after_extra" /
 *     "done"), pick ("boy"/"girl"/null), end (null while it waits for the pick), skip, duration,
 *     cards [{kind "presents"/"based_on"/"logo", opacity, line, small (or null)}] (their words
 *     come only from here), actors on screen [{id, role "boy"/"girl"/"pokemon"/"extra", who
 *     "you"/"partner"/null, rect [left, top, width, height] in pixels from the top-left}],
 *     music: the cues since the last state returned (all from 0 on the first, or when t went
 *     back) [{"cue":"play", t, seq "SEQ_BGM_...", fade_in} or {"cue":"fade_out", t, secs}]}.
 * duo_opening_free: if still loading, stops the thread and waits for it (at most the stage it is
 *   in); call duo_opening_gl_free first (context current). */
typedef struct DuoOpening DuoOpening;
typedef struct DuoOpeningWho {
    int you;                /* 0 nobody (the file's cast), 1 you are the boy actor, 2 the girl;
                               a solo timeline (one character) casts you as it either way */
    uint16_t you_model;     /* your overworld model (Nate 231, Rosa 240); 0 = the file's */
    uint16_t partner_model; /* the other actor's (the co-op partner's look); 0 = the file's
                               (must be 0 for a solo timeline: refused otherwise) */
} DuoOpeningWho;
typedef const void* (*DuoGlLoader)(const char* name, void* user);
DuoOpening* duo_opening_load_at(const uint8_t* rom, size_t len, const char* json, const char* shader_dir,
                                const DuoOpeningWho* who, int month, int hour);
DuoOpening* duo_opening_load_in(const uint8_t* rom, size_t len, const char* json, const char* shader_dir,
                                const DuoOpeningWho* who, int month);
DuoOpening* duo_opening_load(const uint8_t* rom, size_t len, const char* json, const char* shader_dir,
                             const DuoOpeningWho* who);
int duo_opening_progress(const DuoOpening* opening);
int duo_opening_status(DuoOpening* opening);
char* duo_opening_error(DuoOpening* opening);
char* duo_opening_info(DuoOpening* opening);
int duo_opening_gl_init(DuoOpening* opening, DuoGlLoader loader, void* user);
int duo_opening_draw(DuoOpening* opening, float t, int w, int h);
int duo_opening_pick(DuoOpening* opening, int who, float t);
char* duo_opening_state(DuoOpening* opening, float t, int w, int h);
void duo_opening_gl_free(DuoOpening* opening);
void duo_opening_gl_lost(DuoOpening* opening);
void duo_opening_free(DuoOpening* opening);

/* ---- The Pocket Dimension's island (engine/capi/src/island.rs, docs/POCKET_DIMENSION.md) ----
 * The island (its places as floating plates on a tile grid, the stations, the decorations and the
 * Pokemon as billboards of their battle pictures) built from the game's own models and pictures
 * read from the ROM bytes the app holds (not copied; nothing written), drawn by Map Studio's
 * renderer, seen isometrically (fixed at 45 degrees, looking down 35). Shaped like duo_opening_*.
 *
 * duo_island_load: checks layout (JSON: {places [{kind "meadow", capacity, members [{id, species,
 *   form}], decorations [{kind, tile [x, z], turn 0-3}]}], stations [{kind "farm"/"mine"/"bench"/
 *   "machine", crop, stat "hp"/"attack"/"defense"/"speed"/"sp_atk"/"sp_def"}]}; capacity at most
 *   64. No C call makes it from the store yet: piece 4 adds one, over island.rs's layout_of) and kit (NULL = the built-in src/pocket/island_kit.json)
 *   at once (NULL on a bad one: duo_last_error), then builds the island on a thread of its own.
 *   rom NULL and len 0: our stand-in shapes and grey stand-in Pokemon (no ROM read). shader_dir:
 *   as duo_opening_load. rom stays valid and unchanged until duo_island_status != 0 or the free.
 * duo_island_progress / _status / _error / _gl_init / _gl_free / _gl_lost / _free: as the
 *   opening's. A decoration whose kind the kit lacks or that doesn't fit fails the load (_error).
 * duo_island_draw: the island t seconds in (the idle motion's clock) at w x h; only the places in
 *   view are drawn. 0 = drawn, -1 = error.
 * The camera is the handle's: it starts with the whole island on screen and stays inside it.
 *   duo_island_pan: a drag of (dx, dy) pixels (the ground under the finger follows it);
 *   duo_island_zoom: a pinch about pixel (x, y), factor > 1 nearer; duo_island_whole: all of it
 *   again. 0 = done, -1 = not ready / a bad size / a factor not above 0.
 * The JSON (exact keys: island.rs's IslandInfo / IslandState / IslandPick, pinned by
 *   tests/island.rs). Free each string with duo_string_free.
 *   duo_island_info, once ready: {places, members, stations, decorations, without_picture,
 *     triangles, kit "rom"/"stand_ins", stand_in_parts [names drawn with our own shapes],
 *     kit_problems [what of the kit couldn't be read: those parts are stand-ins; for the log]}.
 *   duo_island_state at w x h: {t, camera {target [x, z], zoom, zoom_min, zoom_max}, members on
 *     screen [{id, place, rect [left, top, width, height] in pixels from the top-left}], stations
 *     on screen [{station, kind, label (the sign's words), rect}]}.
 *   duo_island_pick, pixel (x, y) of w x h at t: {member (the id under it, or null), tile (null off
 *     the places) {place, tile [x, z] from the place's north-west corner, taken (null, or
 *     {"what":"building", part} / {"what":"station", station, kind} /
 *     {"what":"decoration", index (in its place's decorations), kind})}}. */
typedef struct DuoIsland DuoIsland;
DuoIsland* duo_island_load(const uint8_t* rom, size_t len, const char* layout, const char* kit,
                           const char* shader_dir);
int duo_island_progress(const DuoIsland* island);
int duo_island_status(DuoIsland* island);
char* duo_island_error(DuoIsland* island);
char* duo_island_info(DuoIsland* island);
int duo_island_gl_init(DuoIsland* island, DuoGlLoader loader, void* user);
int duo_island_draw(DuoIsland* island, float t, int w, int h);
char* duo_island_state(DuoIsland* island, float t, int w, int h);
char* duo_island_pick(DuoIsland* island, float t, int w, int h, float x, float y);
int duo_island_pan(DuoIsland* island, int w, int h, float dx, float dy);
int duo_island_zoom(DuoIsland* island, int w, int h, float factor, float x, float y);
int duo_island_whole(DuoIsland* island, int w, int h);
void duo_island_gl_free(DuoIsland* island);
void duo_island_gl_lost(DuoIsland* island);
void duo_island_free(DuoIsland* island);

/* ---- The layouts, checked on this side too ----
 * The Rust side checks the same sizes and offsets (engine/capi/tests/link.rs, reader.rs): a C
 * compiler that lays a struct out otherwise stops here instead of passing the engine bad bytes.
 * (C before C11 has no static assert: no check there.) */
#if defined(__cplusplus)
#define DUO_LAYOUT(cond) static_assert(cond, #cond)
#elif defined(__STDC_VERSION__) && __STDC_VERSION__ >= 201112L
#define DUO_LAYOUT(cond) _Static_assert(cond, #cond)
#else
#define DUO_LAYOUT(cond)
#endif
DUO_LAYOUT(sizeof(DuoGameMemory) == 3 * sizeof(void*));
DUO_LAYOUT(sizeof(DuoMon) == 152);
DUO_LAYOUT(offsetof(DuoMon, species) == 16);
DUO_LAYOUT(offsetof(DuoMon, nickname) == 54);
DUO_LAYOUT(offsetof(DuoMon, form) == 96);
DUO_LAYOUT(offsetof(DuoMon, veteran_type) == 104);
DUO_LAYOUT(offsetof(DuoMon, met_date) == 114);
DUO_LAYOUT(offsetof(DuoMon, prefixes) == 142);
DUO_LAYOUT(sizeof(DuoLinkSettings) == 16);
DUO_LAYOUT(offsetof(DuoLinkFrame, mode) == 12);
DUO_LAYOUT(offsetof(DuoLinkFrame, engine) == 16);
DUO_LAYOUT(sizeof(DuoLinkFrame) == (sizeof(void*) == 8 ? 32 : 24));
DUO_LAYOUT(offsetof(DuoShared, partner_affixes) == 20);
DUO_LAYOUT(offsetof(DuoShared, partner) == 24);
DUO_LAYOUT(sizeof(DuoShared) == (sizeof(void*) == 8 ? 32 : 28));
DUO_LAYOUT(sizeof(DuoOurMon) == 8);
DUO_LAYOUT(offsetof(DuoLinkState, winner) == 12);
DUO_LAYOUT(offsetof(DuoLinkState, shared_battle) == 16);
DUO_LAYOUT(offsetof(DuoLinkState, inbox) == 40);
DUO_LAYOUT(offsetof(DuoLinkState, poke_con) == 60);
DUO_LAYOUT(offsetof(DuoLinkState, ours) == 80);
DUO_LAYOUT(sizeof(DuoLinkState) == 128);
DUO_LAYOUT(sizeof(DuoLinkPreviewMon) == 52);
DUO_LAYOUT(offsetof(DuoLinkPreview, ours) == 24);
DUO_LAYOUT(offsetof(DuoLinkPreview, last_send) == 648);
DUO_LAYOUT(offsetof(DuoLinkPreview, error) == 652);
DUO_LAYOUT(sizeof(DuoLinkPreview) == 940);
DUO_LAYOUT(offsetof(DuoOpeningWho, partner_model) == 6);
DUO_LAYOUT(sizeof(DuoOpeningWho) == 8);
#undef DUO_LAYOUT

#ifdef __cplusplus
}
#endif

#endif
