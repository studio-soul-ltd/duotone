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

/* The party tier (docs/PARTY_TIER.md): of `count` (0-6) party records, 220 bytes each as in RAM,
   one after another, with the co-op partner's tier (0 none ... 4 Legendary) and the new-game
   setting affixes off (not 0: always none). Returns 0 none ... 4 Legendary, -1 bad arguments. */
int duo_party_tier(const uint8_t* records, int count, int partner, int affixes_off);
/* The same with the count to the next tier, for the screens (JSON: tier, tier_word, tier_index,
   own, partner, next, next_word, own_index, partner_index, next_index (the _index keys: the tiers'
   numbers, 0 none ... 4 Legendary; next / next_word / next_index null at Legendary or with affixes
   off), reach, min_count, affixes_off), NULL for bad arguments. Free with duo_string_free. */
char* duo_party_tier_json(const uint8_t* records, int count, int partner, int affixes_off);
/* The story variable holding the co-op partner's tier (PartnerTier): the screens read it as the
   game does. */
int duo_partner_tier_var(void);
/* The currency items (engine/capi/src/currency.rs, docs/CURRENCY_ITEMS.md): the engine keeps the
 * rules, the app shows ABLE / NOT ABLE and hands the game the new bytes.
 * duo_currency_job: an item's job (one of the numbers below), 0 = not a currency item.
 * duo_currency_verdicts: for `count` (0-6) party records, 220 bytes each as in RAM: out[0-5] =
 *   DUO_CURRENCY_ABLE or why not (past `count`: NO_POKEMON). 0 = answered, -1 = bad arguments.
 * duo_currency_use: the job on one record: out = its nine new bytes (record 0x43; 0x44-0x47;
 *   0x64-0x67), the record itself unchanged. ABLE = done, another = not able, -1 = bad arguments or
 *   the engine isn't loaded yet; out is written only when done. The luck is the save's:
 *   trainer = its trainer ID | secret ID << 16, uses = how often it has used this job (IRONSAVE
 *   CurrencyRecord); the same three, the same result. */
enum {
    DUO_CURRENCY_REROLL_ONE = 1, DUO_CURRENCY_REROLL_ALL = 2, DUO_CURRENCY_ADD_ONE = 3,
    DUO_CURRENCY_REMOVE_ONE = 4, DUO_CURRENCY_CHANCE = 5, DUO_CURRENCY_STEP_TRAINED = 6,
    DUO_CURRENCY_STEP_GIFTED = 7, DUO_CURRENCY_STEP_CHAMPION = 8, DUO_CURRENCY_STEP_LEGENDARY = 9
};
enum {
    DUO_CURRENCY_ABLE = 0,
    DUO_CURRENCY_NO_POKEMON = 1,    /* an empty slot, or a record that doesn't decode */
    DUO_CURRENCY_EGG = 2,
    DUO_CURRENCY_AFFIXES_OFF = 3,   /* the new-game setting */
    DUO_CURRENCY_PLAIN = 4,         /* no rarity: no affixes to change */
    DUO_CURRENCY_WRONG_RARITY = 5,  /* a step or the chance item: not the rarity it works on */
    DUO_CURRENCY_NO_AFFIX = 6,      /* reroll one: it has none */
    DUO_CURRENCY_FULL = 7,          /* add one: as many as its rarity may have */
    DUO_CURRENCY_AT_FEWEST = 8,     /* remove one: as few as its rarity must have */
    DUO_CURRENCY_BROKEN = 9         /* our own data doesn't allow it (the build's checks rule it out) */
};
int duo_currency_job(uint16_t item);
int duo_currency_verdicts(int job, const uint8_t* records, int count, int affixes_off, uint8_t* out /* 6 */);
int duo_currency_use(const DuoEngine* engine, int job, const uint8_t* record /* 220 */, int affixes_off,
                     uint32_t trainer, uint16_t uses, uint8_t* out /* 9 */);
/* The wild Pokemon at a zone for a party tier (JSON: tier, tier_word, dungeon, odds {plain, ...},
   row, find_share, tier_finds, tier_only [{species, form, name, from, from_word, from_index,
   percent, levels (at the tier; null = the party's level), reached}]; a dungeon adds strong_odds,
   strong_chance, strong_step, own, name, habitat, doubles). `file` = the place's encounter file (a
   route's tier lists; -1 not known). Every zone answers. Free with duo_string_free. */
char* duo_wild_info(int zone, int file, int tier);
/* The level a wild Pokemon written at `level` comes at in `zone` for a party tier (a dungeon's
   level rule; elsewhere as written); -1 out of range. */
int duo_wild_level(int zone, int tier, int level);
/* The levels a dungeon's wild Pokemon come at for a party of that tier and strongest
   (duo_party_strongest, below): {lowest, highest} of its ordinary ones (the tier-only species reached
   counted in) and of its strong ones ({0, 0}: no party to measure), from the {lowest, highest} its
   encounter file writes for its grass / cave floor (`ground`), its shaking grass / dust clouds
   (`patches`, NULL none) and its other kinds, never strong (`others`: surf, fishing; NULL none). 1 = out written, 0 = not a dungeon or bad arguments. */
typedef struct DuoWildLevels { uint8_t ordinary[2], strong[2]; } DuoWildLevels;
int duo_wild_levels(int zone, int tier, int strongest, const uint8_t ground[2], const uint8_t patches[2], const uint8_t others[2], DuoWildLevels* out);

/* A dungeon run's effects (docs/DUNGEON_REVAMP.md, engine/capi/src/runs.rs). A roll is record 4's
   numbers: up to four uint16_t, each list << 12 | id (list 1 buff, 2 debuff, 3 neutral; 0 = empty).
   duo_run_draw: dungeon (src/dungeons.json id)'s roll from seed into out[0..4]; returns how many
     effects (unused slots 0), -1 for a dungeon without run effects or a null out. Same seed, same roll.
   duo_run_card: the card's words for a roll (JSON array of {list, id, code, key, name, text,
     built_by}; empty and unknown slots left out). duo_run_effects: every effect, the same way.
     Free both with duo_string_free. */
int duo_run_draw(uint16_t dungeon, uint64_t seed, uint16_t* out /* 4 */);
char* duo_run_card(const uint16_t* codes, size_t count);
/* duo_run_view: what the app's run card and badge show for dungeon `dungeon` (its id; 0 none) and
   its roll: {"dungeon": name, "fixed": no draw (Dialga's, Palkia's: D16), "effects": [as
   duo_run_card], "words": {the run's words: src/dungeons.json "lines"}, "materials": {id: name}
   (the Pocket's catalog: a run loot line of kind Material)}. */
char* duo_run_view(uint16_t dungeon, const uint16_t* codes, size_t count);
char* duo_run_effects(void);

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
/* a Pokemon's stats (HP, Atk, Def, Spe, SpA, SpD) with its affixes' lasting changes in (the Swift's
 * Speed), as the battle uses them; by = the affix that changes each (0 none). How many it changes,
 * -1 a null pointer */
int duo_affix_stats(const uint8_t* ids, size_t count, const uint16_t stats[6], uint16_t out[6], uint8_t by[6]);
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
/* the party of the game whose field's player state is at player_state, as co-op sends it to the partner's game:
 * its 220-byte records into out (6 * 220 bytes), which version of the party that is into *print (never 0; what a
 * battle uses or writes back changes it, walking doesn't), how many; -1 = can't be read whole right now (no
 * party, or not the one the game's own stamp is of, the co-op mailbox's partyStamp: a Pokemon of it is half
 * open; ask again next frame). duo_party_print: the same number for records
 * in hand, 0 = not a party's */
int duo_party_read(const DuoGameMemory* mem, uint32_t player_state, uint32_t stamp, uint8_t* out,
                   uint32_t* print);
uint32_t duo_party_print(const uint8_t* records, int count);
/* the party's strongest as a dungeon's strong wild Pokemon measure it: the highest level of those
 * (Eggs don't count), at most the level cap (1-100, 100 none); 0 = nobody, or no cap known */
int duo_party_strongest(const DuoMon* party, int count, int cap);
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
uint32_t duo_data_species_count(void);                             /* the last species (H line), 0 = not known */
uint32_t duo_data_last_move(void);                                 /* the last move with data (H line), 0 = not known */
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
/* Changing a Pokemon's EVs by hand (docs/ITEMS.md "Changing EVs"): the six stats of the Pokemon in a
 * record (220 or 136 bytes, as in RAM) under the player's duo_ev_ceiling. The least is always 0; the
 * game writes the change (IRONMENU CmdPartyEvs). 1 = out filled, 0 = no Pokemon or an Egg. */
enum {
    DUO_EV_STOP_REACHED = 0,    /* it never had more EVs than `most` */
    DUO_EV_STOP_CEILING = 1,    /* the player's EV ceiling */
    DUO_EV_STOP_TOTAL = 2       /* 510 in all */
};
typedef struct DuoEvRow {
    uint8_t now, reached;       /* its EVs; the most it ever had */
    uint8_t most;               /* the most it may be set to now */
    uint8_t less, more;         /* one press less / more (now itself at the end) */
    uint8_t stop;               /* what holds `most`: DUO_EV_STOP_* */
} DuoEvRow;
int duo_ev_rows(const uint8_t* record, size_t len, uint16_t ceiling, DuoEvRow* out /* 6 */);
/* The candies (engine/capi/src/candies.rs, docs/ITEMS.md "The candies"): items that give EVs in one
 * stat; which one and how many is the item's entry in src/items.json, how many fit is the engine's.
 * duo_candy: 1 = a candy (*stat = DUO_EV_*, *amount = its EVs), 0 = any other item.
 * duo_candy_gains: for `count` (0-6) party records, 220 bytes each as in RAM, under the player's
 *   duo_ev_ceiling: gains[i] = the EVs it gives (why[i] DUO_CANDY_ABLE), or 0 and why not. Fills all
 *   six places. 0 = answered, -1 = not a candy or bad arguments. */
enum {
    DUO_CANDY_ABLE = 0,
    DUO_CANDY_NO_POKEMON = 1,   /* an empty slot, or a record that doesn't decode */
    DUO_CANDY_EGG = 2,
    DUO_CANDY_STAT_FULL = 3,    /* 252 in the stat */
    DUO_CANDY_AT_CEILING = 4,   /* the stat is at the player's EV ceiling */
    DUO_CANDY_TOTAL_FULL = 5    /* 510 in all */
};
int duo_candy(uint16_t item, uint8_t* stat, uint8_t* amount);
int duo_candy_gains(uint16_t item, const uint8_t* records, int count, uint16_t ceiling, uint8_t* gains /* 6 */, uint8_t* why /* 6 */);
/* The EXP candies (engine/capi/src/exp_candies.rs, docs/ITEMS.md "The EXP candies"): items that give a
 * flat amount of EXP (the item's entry in src/items.json), never past the level cap.
 * duo_exp_candy: the EXP it gives, 0 = any other item.
 * duo_exp_candy_gains: for `count` (0-6) party records as above, under the level cap (1-100, 100 =
 *   none), with each species' growth from the open tables. Fills all six places. 0 = answered,
 *   -1 = not an EXP candy or bad arguments. */
enum {
    DUO_EXP_CANDY_ABLE = 0,
    DUO_EXP_CANDY_NO_POKEMON = 1,   /* an empty slot, or a record that doesn't decode */
    DUO_EXP_CANDY_EGG = 2,
    DUO_EXP_CANDY_AT_CAP = 3        /* at the level cap, or Lv. 100 */
};
typedef struct DuoExpGain {
    uint32_t exp;               /* the EXP it gets; 0 = none, see why */
    uint8_t level, level_then;  /* its level now, and with that EXP */
    uint8_t why;                /* DUO_EXP_CANDY_* */
} DuoExpGain;
uint32_t duo_exp_candy(uint16_t item);
int duo_exp_candy_gains(uint16_t item, const uint8_t* records, int count, uint8_t cap, DuoExpGain* gains /* 6 */);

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
    /* the other player's level cap as their app said it (coop protocol 22 `engine`: 1-100, 100 =
     * none; 0 = not said) and their "level cap off" setting: a battle together we host syncs
     * their Pokemon above it (level sync, docs/PARTY_TIER.md "Built: branch 4") */
    uint32_t partner_level_cap;
    int partner_level_cap_off;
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
    /* the shared battle running or pending here: number (0 none), role (1 host, 2 guest), kind (0 together,
     * 1 VS) */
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
    /* this battle is a dungeon run's whose roll refuses every Bag item but a Poke Ball (No
     * Medicine, Q8): the battle panel greys them (hosted here only), and the whole Bag button
     * when the game says no ball can be thrown now (its own canBall) */
    uint8_t run_refuses_items;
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
/* One co-op message of battle `battle` from the other game: 1 = dealt with (a partner who
 * asks for a battle that isn't on here is answered; rooms of two only), 0 = that battle isn't known
 * here (it may not have started yet): keep it and offer it again. */
int duo_link_receive(DuoLink* link, uint32_t battle, const char* body);
/* Shared battle `battle`, which our game was to host, won't start here (the co-op session gave its
 * start up): the partner's battle ends as ran away, and ours can't start any more. 0 = nothing happens.
 * (One that already runs: duo_link_partner_event with DUO_ABANDON.) */
void duo_link_refuse_shared(DuoLink* link, uint32_t battle);
/* The next co-op message for the other game (0-ended) and its battle's number: its length,
 * 0 = none. Negative = it doesn't fit cap: minus the room it needs (length + 1); it stays queued,
 * so grow out to that and call again. */
int duo_link_next_outgoing(DuoLink* link, uint32_t* battle, char* out, size_t cap);
/* 1 the Guest's connection dropped, 2 its connection or our own is a new one (gone unless it asks to
 * resume within 10 s), 3 the Guest left for good, 4 our own game left
 * the room (ran away on both), 5 (a Guest's game) our connection is back, 6 the Host left. */
enum {
    DUO_GUEST_AWAY = 1, DUO_GUEST_BACK = 2, DUO_GUEST_GONE = 3, DUO_ABANDON = 4, DUO_RESUME = 5,
    DUO_HOST_GONE = 6
};
void duo_link_partner_event(DuoLink* link, int event);
/* The battle panel's Mega button for our place 0 / 1. panel_only 0: it Mega Evolves with its next
 * move. 1: the button as it is now while the player picks (the panel's numbers follow). */
void duo_link_set_mega(DuoLink* link, uint32_t place, int on, int panel_only);
/* The dungeon run that is on, for the battles from the next one on: dungeon = record 4's dungeon id
 * (0 = no run), codes / count its roll (record 4's numbers). A battle in the dungeon's rooms plays
 * with it (never a VS battle). Hand it in whenever it changes. */
void duo_link_set_run(DuoLink* link, uint16_t dungeon, const uint16_t* codes, size_t count);
/* A run's loot drops (Duotone's docs/DUNGEON_REVAMP.md "Built: run-loot"): a battle in the run's
 * rooms holds its drops for the run instead of the Bag. Up to `max` of them since the last call
 * into `out`, oldest first; returns how many (the rest wait). The app carries each to the game's
 * run loot (the IRONRUNS mailbox's finds). */
typedef struct DuoRunFind {
    uint16_t item;
    uint16_t count;
} DuoRunFind;
size_t duo_link_take_run_finds(DuoLink* link, DuoRunFind* out, size_t max);
/* The battle panel's numbers / the Pokemon's rarity and affixes as the player may see them
 * (JSON), or NULL. Free with duo_string_free. Cheap every frame. */
char* duo_link_panel(DuoLink* link);
char* duo_link_affixes(DuoLink* link);
/* Level sync: the battle's Pokemon IDs whose HP box shows the "Synced" mark (above their
 * player's level cap, battling at the cap), as a JSON array, or NULL. Free with duo_string_free. */
char* duo_link_synced(DuoLink* link);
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
 *     back) [{"cue":"play", t, seq "SEQ_BGM_...", fade_in}, {"cue":"fade_out", t, secs} or {"cue":"cry", t, species}]}.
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

/* ---- The cart's ROM lent to loaders (engine/capi/src/rom_lease.rs) ----
 * duo_rom_lease_new: a lease on the len ROM bytes at rom (the cart's owner makes it, on the thread
 *   that owns the cart, while the cart is there); NULL for a NULL rom or len 0. The bytes stay
 *   valid and unchanged until duo_rom_lease_end has returned.
 * duo_rom_lease_share: another share of the same lease (for a loader's owner); _drop lets one go.
 * duo_rom_lease_end: before the cart goes: waits for any loader still reading (only the engine's
 *   own loading threads: never the app's), then every later read fails ("the cart has gone").
 *   Ends and drops this share. */
typedef struct DuoRomLease DuoRomLease;
DuoRomLease* duo_rom_lease_new(const uint8_t* rom, size_t len);
DuoRomLease* duo_rom_lease_share(const DuoRomLease* lease);
void duo_rom_lease_drop(DuoRomLease* lease);
void duo_rom_lease_end(DuoRomLease* lease);

/* ---- The Pocket Dimension's island (engine/capi/src/island.rs, docs/POCKET_DIMENSION.md) ----
 * The island (its places as floating plates on a tile grid, the stations, the decorations and the
 * Pokemon as billboards of their battle pictures) built from the game's own models and pictures
 * read from the cart's ROM bytes through a lease (not copied; nothing written), drawn by Map Studio's
 * renderer, seen isometrically (fixed at 45 degrees, looking down 35). Shaped like duo_opening_*.
 *
 * duo_island_load: checks layout (JSON: {places [{kind "meadow", capacity, members [{id, species,
 *   form}], decorations [{kind, tile [x, z], turn 0-3}]}], stations [{kind "farm"/"bench"/
 *   "machine", crop, stat "hp"/"attack"/"defense"/"speed"/"sp_atk"/"sp_def"}]}; capacity at most
 *   64; duo_pocket_island_layout makes it from the store the app holds) and kit (NULL = the
 *   built-in src/pocket/island_kit.json) at once (NULL on a bad one: duo_last_error), then builds the island on a thread of its own.
 *   rom: a share of the cart's lease (the island keeps its own: drop yours when you like); NULL:
 *   our stand-in shapes and grey stand-in Pokemon (no ROM read). A lease ended while the island is
 *   built fails the load ("the cart has gone"). shader_dir: as duo_opening_load.
 * duo_island_progress / _status / _error / _gl_init / _gl_free / _gl_lost / _free: as the
 *   opening's. A decoration whose kind the kit lacks or that doesn't fit fails the load (_error).
 * duo_island_draw: the island t seconds in (the idle motion's clock) at w x h; only the places in
 *   view are drawn. 0 = drawn, -1 = error.
 * The camera is the handle's: it starts with the whole island on screen and stays inside it.
 *   duo_island_pan: a drag of (dx, dy) pixels (the ground under the finger follows it);
 *   duo_island_zoom: a pinch about pixel (x, y), factor > 1 nearer; duo_island_whole: all of it
 *   again; duo_island_look: the camera's middle on ground point (x, z) at zoom (as _state's camera;
 *   kept inside: an island loaded again keeps the player's camera). 0 = done, -1 = not ready / a
 *   bad size / a factor not above 0.
 * duo_island_fade: the n members at ids drawn faded (see-through) from the next frame on, the
 *   others as they are (the party strip's Pokemon on their way); any time, loaded or not. 0 =
 *   done, -1 = a null island, or null ids with n above 0.
 * duo_island_select: the n members at ids drawn with a flashing white outline round their own
 *   shape (pulsing every 0.7 s, a soft glow) from the next frame on, the others without (the
 *   card's Pokemon, the controller's focus); n = 0 clears. Any time, loaded or not; a set, not a
 *   toggle: give the whole set whenever it changes (or every tick, like _fade). 0 = done, -1 = a
 *   null island, or null ids with n above 0.
 * duo_island_swap: the same in Duotone's blue (the island Pokemon a carried one would swap with:
 *   "blue means these two swap"), over a white selection. As _select otherwise.
 * duo_island_marker: the ground marker (a blue ring breathing with the outline's pulse, where a
 *   carried Pokemon would be put down) at point (x, z) of place `place`'s ground, as the store says
 *   a spot (1/16 tiles from the place's north-west corner); place < 0 hides it. Any time, loaded or
 *   not. 0 = done, -1 = a null island or a point past 65535.
 * duo_island_free_spot: the nearest free ground to point (x, z) of place `place` where a Pokemon
 *   may stand (off the plate's edge, off whatever stands there, 1.25 tiles from the Pokemon there;
 *   member `moving` left out, -1: none), written to out[0], out[1] (as _marker's point). 0 = done,
 *   -1 = not ready, no such place, a point past 65535 or a null out.
 * duo_island_poof: a poof on member id (a Pokemon landing: puffs in white and Duotone's blue and
 *   pink spread and fade over 0.5 s, a quick white ring, the Pokemon pops in from 0.6 of its size
 *   past 1.06 to 1). It starts at the next duo_island_draw if the member is on this island and
 *   not faded, and is dropped otherwise: call it once the island you draw has the Pokemon where
 *   it landed (an island built again for the new layout is a new handle; one on its way still
 *   stands where it was). Waiting for that is the app's. Any time, loaded or not. 0 = asked, -1 =
 *   a null island.
 * The JSON (exact keys: island.rs's IslandInfo / IslandState / IslandPick, pinned by
 *   tests/island.rs). Free each string with duo_string_free.
 *   duo_island_info, once ready: {places, members, stations, decorations, without_picture,
 *     triangles, kit "rom"/"stand_ins", stand_in_parts [names drawn with our own shapes],
 *     kit_problems [what of the kit couldn't be read: those parts are stand-ins; for the log],
 *     set_aside [decorations that couldn't be laid (on something, off the place): left out; for
 *     the log]}.
 *   duo_island_state at w x h: {t, camera {target [x, z], zoom, zoom_min, zoom_max}, members on
 *     screen [{id, place, spot [x, z] (where it stands, as _marker's point), rect [left, top, width,
 *     height] in pixels from the top-left, foot [x, z] where its feet are on the land now, in
 *     tiles: a carrier walking, a worker beside its job}], stations
 *     on screen [{station, kind, label (the sign's words), rect (the station and its sign), sign
 *     (the sign as drawn: a fixed size on screen; null when left out, overlapping one in front)}],
 *     places on screen [{place, rect (round its grass top), house (round its house, or null)}], selected [ids as given to _select,
 *     smallest first], swap [ids as given to _swap, as selected], marker (null, or {place, at [x,
 *     z]}), auto [{id, place, spot [x, z]}: every member on an automatic spot, on screen or not, for
 *     the app to remember with duo_pocket_pc's spots], poofs [{id, age (seconds since it started,
 *     at t)}] (playing as of the last _draw)} (every rect clamped to the picture).
 *   duo_island_pick, pixel (x, y) of w x h at t (moving: a carried member's id, looked past, else
 *     -1): {member (the id under it, or null), tile (null off
 *     the places) {place, tile [x, z] from the place's north-west corner, taken (null, or
 *     {"what":"building", part} / {"what":"station", station, kind} /
 *     {"what":"decoration", index (in its place's decorations), kind}: what covers the land is
 *     said by obstacle, below)}, ground (null off the places) {place, at [x, z]: the point under it, as _marker's,
 *     whatever stands there}, own (true: moving's own picture is the nearest under it: let go on
 *     itself), obstacle (null, or {tile [x, z] on the land, kind "tree"/"rock"/"boulder"/"stump"/"ore_rock"}:
 *     what covers the land under it, met before any building; Pocket piece 4c-1), machine (null,
 *     or the id of the machine met first: piece 4c-2), node (null, or [x, z]: the tile of a node
 *     seen from afar, not found yet, whose pillar is met first: an ore stone, the ore piece), land_tile (null off the land, or [x, z]:
 *     the land's tile under the ground point, whatever stands there: a placed machine's
 *     corner)}. */
typedef struct DuoIsland DuoIsland;
DuoIsland* duo_island_load(const DuoRomLease* rom, const char* layout, const char* kit,
                           const char* shader_dir);
int duo_island_progress(const DuoIsland* island);
int duo_island_status(DuoIsland* island);
char* duo_island_error(DuoIsland* island);
char* duo_island_info(DuoIsland* island);
int duo_island_gl_init(DuoIsland* island, DuoGlLoader loader, void* user);
int duo_island_draw(DuoIsland* island, float t, int w, int h);
char* duo_island_state(DuoIsland* island, float t, int w, int h);
char* duo_island_pick(DuoIsland* island, float t, int w, int h, float x, float y, int64_t moving);
int duo_island_pan(DuoIsland* island, int w, int h, float dx, float dy);
/* duo_island_can_place: a machine w x d tiles big at tile (x, z) of the land (its north-west
 * corner; except: the machine being moved, left out, -1: none): 0 = it may stand there, 1 = not
 * (duo_last_error says why: "off_land", "covered", "machine", "building"), -1 = not ready or a
 * bad argument (Pocket piece 4c-2's placing; the store checks the land again). */
int duo_island_can_place(DuoIsland* island, int x, int z, int w, int d, int except);
/* duo_island_walks: where the carriers are now (walks: duo_pocket_island_walks's JSON): each walks
 * on from there, no new layout (review B1; a walk whose numbers don't make sense is left out).
 * Returns how many were set; -1 for a null island, one not loaded yet, or walks that isn't that
 * JSON. The view's thread (as _draw). */
int duo_island_walks(DuoIsland* island, const char* walks);
int duo_island_zoom(DuoIsland* island, int w, int h, float factor, float x, float y);
int duo_island_whole(DuoIsland* island, int w, int h);
int duo_island_fade(DuoIsland* island, const uint32_t* ids, size_t n);
int duo_island_select(DuoIsland* island, const uint32_t* ids, size_t n);
int duo_island_swap(DuoIsland* island, const uint32_t* ids, size_t n);
int duo_island_marker(DuoIsland* island, int place, int x, int z);
int duo_island_free_spot(DuoIsland* island, int place, int x, int z, int64_t moving, uint16_t* out);
int duo_island_poof(DuoIsland* island, uint32_t id);
int duo_island_look(DuoIsland* island, int w, int h, float x, float z, float zoom);
void duo_island_gl_free(DuoIsland* island);
void duo_island_gl_lost(DuoIsland* island);
void duo_island_free(DuoIsland* island);

/* ---- The Pocket Dimension's store file (engine/capi/src/pocket.rs, engine/pocket-keep,
 * docs/POCKET_DIMENSION.md "Built: the store's own file") ----
 * One file per save beside it (Duotone.slot2.sav -> Duotone.slot2.pocket, its backup
 * Duotone.slot2.pocket.bak; the naming rule is the Rust side's: never spell it in the app).
 * The app keeps one DuoPocket per running game, called from the emulator's thread only.
 * duo_pocket_open: the store of the save at sav (the path the emulator writes the save to);
 *   sav_bytes / len = the save as the emulator holds it (NULL: the file is read). Never NULL for
 *   a good path: the file that matches the save's record 3 is loaded (the .pocket, else the
 *   .pocket.bak), else the newer of this game's, else a new store; any file not loaded that
 *   might be needed is copied aside as <file>.kept-<event>-<UTC date>-<time> (a second copy of one
 *   file in one event: <file>.kept-<event>.2-...; not again
 *   when an identical copy is there; a slot keeps the copies of its newest 3 set-asides by event
 *   number, older deleted). A newer Duotone's file is left alone and every write refused.
 * duo_pocket_open_copy: the same for a save at sav that starts as a copy of the save at origin
 *   (a second window starting from the first window's save): origin's store comes along first.
 *   sav_bytes is required here (NULL = a bad argument, returns NULL).
 * duo_pocket_info: JSON {from "pocket"/"backup"/"new", save "matched"/"mismatch"/"no_record"/
 *   "no_game", files {sav, pocket, backup}, kept [{copy, of}], problems [text], refused (null or
 *   why nothing is written), notices [for piece 4: "loaded_backup", "set_aside", "store_missing",
 *   "newer_file", "not_writable", "store_not_brought"], generation, trainer, pokemon, places,
 *   decorations, island (bool), land (null before the Pocket Key, or {cleared, clearing (tiles),
 *   machines, routes (how many), pouch {material name: count}}: pieces 4c-1, 4c-2), limits
 *   (what the island's rules count now, piece 5: {level_cap, badges, ev_ceiling, from "game" /
 *   "test" / "none": not said yet, so the island waits}), written_out
 *   (the last commit's write-out of the save memory: "written", "not written: why", null before
 *   the first commit or after a refused one)} (keys pinned by
 *   tests/pocket.rs). Free with duo_string_free.
 * duo_pocket_commit: the game is saving: write_sav(user) first (may be NULL: write the save memory
 *   to the slot's .sav now, 1 = done; a failure doesn't stop the commit: the save-safety review's
 *   L2, as DuoPocketFrame's), then the store is written as its next generation for the game
 *   `trainer` (trainer + secret ID, save +0x19414): to <pocket>.tmp, flushed, the old .pocket
 *   renamed to .pocket.bak, the new one into place. out (may be NULL) = the tie the game writes
 *   into record 3 of our save block AFTER this returns (docs/SAVE_BLOCK.md). 0 / -1 (also when
 *   the store is another game's than `trainer`).
 * duo_pocket_import: a save was imported into this slot from the file `from` (bytes / len = the
 *   save memory as the emulator now holds it; NULL: the file's): the imported save is written to
 *   the slot's .sav first (crash-safe), then the slot's store files are kept aside, the imported
 *   save's copied in crash-safe,
 *   then the store is opened as the imported save says. 0 / -1 (its store didn't come: the store
 *   is still opened as the imported save says, never the slot's old one).
 * duo_pocket_retarget: the emulator now writes the save to sav (the store goes along). 0 / -1.
 * duo_pocket_rename_save: a save and its store to another save's names (a delete keeps it as
 *   <save>.deleted-<date>; a store file the source lacks is moved aside at the destination, and
 *   a failed rename is undone). 0 / -1.
 * -1: duo_last_error says why. */
typedef struct DuoPocket DuoPocket;
typedef struct DuoPocketTie {
    uint32_t generation;
    uint32_t pokemon;
    uint8_t hash[16];   /* SHA-256's first 16 bytes over the whole file */
} DuoPocketTie;          /* = record 3's 24 bytes */
DuoPocket* duo_pocket_open(const char* sav, const uint8_t* sav_bytes, size_t len);
DuoPocket* duo_pocket_open_copy(const char* sav, const char* origin, const uint8_t* sav_bytes, size_t len);
char* duo_pocket_info(const DuoPocket* pocket);
int duo_pocket_commit(DuoPocket* pocket, uint32_t trainer, DuoPocketTie* out, int (*write_sav)(void* user), void* user);
int duo_pocket_import(DuoPocket* pocket, const char* from, const uint8_t* bytes, size_t len);
int duo_pocket_retarget(DuoPocket* pocket, const char* sav);
void duo_pocket_free(DuoPocket* pocket);
int duo_pocket_rename_save(const char* from, const char* to);

/* ---- The Pocket link (engine/capi/src/pocket_link.rs; the game's side src/code/pocket, built in
 * while the build switch pocket_store is on; mailbox src/mailboxes/IRONPOCK.json;
 * docs/POCKET_DIMENSION.md "Built: the game side") ----
 * duo_pocket_frame: once a frame, on the emulator thread: finds the game's IRONPOCK mailbox
 *   (looked for only while none is held), serves it (the store follows the save at each new
 *   session, and the live game; room in the store), takes the Pokemon the game queued instead of
 *   putting them in a PC box, and answers the game's save ask (the store written, the tie handed
 *   to the game for record 3; a failed write makes the game say it couldn't save). It also keeps
 *   the player's level cap, badges and new-game settings the game publishes there (piece 5): the
 *   island's rules use them from then on (a frame's own work, the numbers of the frame before). in.sav /
 *   sav_len = the save memory (the store opens from it again at each new session); in.engine =
 *   the loaded engine or NULL. Returns bits (append-only): 1 a new session served, 2 took
 *   Pokemon, 4 saved, 8 a save failed, 16 a Pokemon went to the game's box because the store was
 *   full (piece 4's notice), 32 the store was opened again from the save memory, 64 a new game's
 *   store, 128 a mailbox version this app doesn't know (not served), 256 the game gave up
 *   waiting at a save (what the store took stays), 512 a Pokemon went to the box because the
 *   store's file is refused, 1024 ... because both queue slots were taken, 2048 the store file
 *   still fails to write at the fifth ask (about 2 s) of a save that can't show "couldn't save"
 *   and asks again (piece 4's notice "Trying again...", reason: duo_pocket_save_problem), 4096 a
 *   Pokemon the store can't keep (past its absolute limit) was given back to the game's box,
 *   8192 (each frame) a save waits because a Pokemon the store didn't take fits in no box
 *   (every box full: piece 4's notice).
 * duo_pocket_forget_game: a save state was loaded: the next frame takes the game as a new
 *   session.
 * duo_pocket_link_test: test switches (the control port; dev apps): serve 0 = the link answers
 *   nothing (as an app that hangs), 1 = it answers; room_cap >= 0 caps the store's room, < 0 =
 *   no cap.
 * duo_pocket_take_log: the link's log lines since the last call (NULL: none); duo_string_free.
 * duo_pocket_save_problem: why the store file couldn't be written while saves keep failing (NULL
 *   once one works again); duo_string_free. Only on the thread that calls duo_pocket_frame (the
 *   emulator's): the handle is not shared between threads. */
typedef struct DuoPocketFrame {
    const uint8_t* sav;
    size_t sav_len;
    const DuoEngine* engine;
    /* write_sav(write_sav_user): write the save memory to the slot's .sav now (1 = the disk's .sav
     * holds it, 0 = it couldn't). A save ask's commit calls it on this thread just before it
     * decides which store file stays as the backup, as duo_pocket_commit does (the save-safety
     * review's L2). NULL = the app can't (the commit decides from the disk as it is). */
    int (*write_sav)(void* user);
    void* write_sav_user;
} DuoPocketFrame;
uint32_t duo_pocket_frame(DuoPocket* pocket, const DuoGameMemory* mem, const DuoPocketFrame* in);
void duo_pocket_forget_game(DuoPocket* pocket);
void duo_pocket_link_test(DuoPocket* pocket, int serve, int64_t room_cap);
/* duo_pocket_where_now: where a Pokemon the game puts away now goes (append-only numbers): 0 the
 *   game's box with no store answering (or a null argument), 1 the store, 2 the box because the
 *   store is full, 3 ... because the store takes nothing (a newer Duotone's file, a file that
 *   couldn't be kept aside, a queue the game can't make), 4 ... because both queue slots are
 *   taken (5 is the app's own "given back", never returned here). The caught screen's words
 *   (piece 4a-2, docs/POCKET_DIMENSION.md "Built: the Store's warnings"). */
int duo_pocket_where_now(const DuoPocket* pocket, const DuoGameMemory* mem);
char* duo_pocket_take_log(DuoPocket* pocket);
char* duo_pocket_save_problem(const DuoPocket* pocket);

/* ---- The PC page's store (engine/capi/src/pocket_pc.rs; docs/POCKET_DIMENSION.md "Built: the
 * Store's page"). Emulator thread only, as duo_pocket_frame.
 * duo_pocket_pc_head: JSON {serving (the link serves the live game), writable (the store may
 *   change: else the page shows the game's boxes), revision (moves on whenever what the store's
 *   page and island show may have changed: the store's contents, or only the player's limits,
 *   which is no store change to save), island (the island is open: the Pocket Key; the PC shows it
 *   first)}: cheap, asked often; NULL for a null argument. duo_string_free.
 * duo_pocket_view: JSON {the head's fields, members_max (the store's absolute limit), order
 *   ("arrival"/"dex"/"level"/"type"/"name"), places [{kind, capacity, count}], members [{id,
 *   place, mon (the 136-byte boxed record as hex)}] in the order they came}; NULL for a null
 *   argument. duo_string_free.
 * duo_pocket_pc: one change, JSON tagged by "do": admit {place, mon} -> {ok, id} (refused
 *   without room); receive {place, mon} -> {ok, id} (a record the game already let go: over the
 *   Place's capacity if need be); take {id} -> {ok, mon} (not_ready for one with a job on the island till the engine has loaded); swap {id, mon} -> {ok, id (the
 *   newcomer's, on the spot the outgoing one left), mon (the outgoing record)}; move {id, place};
 *   set {id, mon} (a record the game changed: the same Pokemon only); order {order};
 *   fit_tip_seen {never} (the "isn't a good fit" heads-up shown, or never = true: "Don't tell me
 *   again"; duo_pocket_fit_tip says whether it is due). admit,
 *   receive and move take an optional spot [x, z] (where it stands on the island, as
 *   duo_island_marker's point; a move within its own Place only changes that); spots {spots:
 *   [{id, place, spot}]} remembers the island's automatic spots (all or nothing: not_there for one
 *   that moved meanwhile; one placed meanwhile keeps its spot); trade {a, b, at_a?, at_b?}: two of
 *   one Place trade spots (all or nothing: not_there across Places; at_a / at_b [X,Z]: where
 *   each was shown, for one with no spot stored yet); open_island {wall, timer}: the
 *   Pocket Key's first use at a PC, the island opened for good (wall and timer as
 *   duo_pocket_clock's; refused: island_open); clear {id, tile [x, z]} -> {ok, id (the
 *   tile's last worker, if any)}: a stored Pokemon clears that tile of the land (it leaves any
 *   other job; refused: nothing_to_clear, not_reached, locked, too_many, island_closed, not_ready);
 *   stop_clearing {tile} (its worker idle, the progress kept); the factory (piece 4c-2):
 *   place_machine {kind, tile [x, z], turn?} -> {ok, id} (refused: no_such_machine, bad_turn, locked,
 *   not_cleared, tile_taken, not_enough, too_many), move_machine {id, tile, turn?},
 *   remove_machine {id} (half its cost and its boxes back), work_machine {id, member} -> {ok, id
 *   (its last worker)}, stop_machine {id}, add_route {from, to ("house" or a machine's id),
 *   material, carrier} -> {ok, id} (refused: bad_route, no_such_machine), remove_route {id}; the ore piece's
 *   building over a node: build_on {id (the node), kind (the Mine)} (refused: no_building,
 *   already_built, locked, not_cleared, tile_taken, not_enough), upgrade_machine {id} (its next
 *   step; refused: no_more_steps, locked, not_enough), remove_building {id} (half of it and its
 *   upgrades back; the node stays); the Crate Terminal's moves (4c-3b branch 2; want = one
 *   packed thing, as a route's): take_from_crates {want, count} -> {ok, count} (a material into
 *   the Bag's Materials, up to 999; an item out for the game's Bag; refused: not_enough, no_room,
 *   nothing_given, no_such_thing), return_to_crates {want, count} (items the Bag didn't take:
 *   never refused for room), put_in {want, count} -> {ok, left} (a material from the Materials,
 *   what doesn't fit stays there; an item the game already took out of the Bag: all goes in);
 *   a won dungeon run's loot the game couldn't place (Duotone's docs/DUNGEON_REVAMP.md Q7):
 *   run_loot {want, count} -> {ok, materials, crates} (a material into the Materials, then the
 *   Crates; an item into the Crates as far as they have room; ok false with both 0: none taken);
 *   the stations (pocket_stations.rs; duo_pocket_stations shows them): assign {member, station,
 *   seat?} -> {ok, was (the seat's last worker)}, unassign {station, seat?} -> {ok, was (who was
 *   in it)}, plant
 *   {station, crop}, order_crafts {station, recipe, count} (paid now), cancel_orders {station}
 *   (paid back), craft_by_hand {recipe} -> {ok, count} (one made at once, into the Crates),
 *   collect {station} -> {ok, count} (a farm's bin, a bench's tray into the Crates),
 *   build_upgrade {upgrade, stat? (0-5, the game's EV order: a machine, a machine's second
 *   seat)} (refused: no_such_station, no_such_seat, wrong_station, no_such_crop,
 *   no_such_recipe, not_by_hand, not_enough, nothing_ordered, no_such_upgrade, locked,
 *   already_built, needs_stat, stat_taken, no_room); speed_up {at: {"station": N} | {"machine":
 *   ID} | null} (what the keeper that speeds things up, Celebi, looks after; refused:
 *   cant_speed_up, locked).
 *   A refusal is {ok: false, error}
 *   (PocketError::key: store_full, no_such_member, no_such_place, no_room, different_pokemon, ...;
 *   not_writable while the store can't be written; or what was wrong with the request) and
 *   changes nothing; a change counts as unsaved for the game's save gate (IRONPOCK
 *   unsavedChanges). engine = the loaded engine or NULL. NULL for a null argument or a request
 *   that isn't JSON. duo_string_free. */
char* duo_pocket_pc_head(const DuoPocket* pocket, const DuoGameMemory* mem);
char* duo_pocket_view(const DuoPocket* pocket, const DuoGameMemory* mem);
/* duo_pocket_island_layout: duo_island_load's layout (JSON, as there) of what the store holds now:
 * its places, members (species and form read from each record's bytes: 0 = drawn as the grey
 * stand-in), decorations, the island's stations and its land {cleared [[x, z]], clearing [{tile,
 * member}], machines [{id, kind (the kit part: a building's over its node), tile, size, turn,
 * worker, state "idle"/"working"/"full", spread (a sized node's ground part, or null), node (its
 * node's tile, or null)}], routes [{id, from, to, carrier}], seen [{tile, kind, spread}]: the
 * nodes seen from afar not found yet (the ore piece), forest: what stands on every tile as the
 * island keeps it (F19: the store file's forest section in hex; absent before the island first
 * runs: the built-in land's own):
 * where a carrier is goes by duo_pocket_island_walks, so carriers walking never change it} (no
 * land before the Pocket Key). NULL for a NULL pocket. duo_string_free. Emulator thread only, as
 * duo_pocket_frame. */
char* duo_pocket_island_layout(const DuoPocket* pocket);
/* duo_pocket_island_walks: where every route's carrier is now, JSON [{id, leg ("at_start",
 * "going", "returning", "at_end": arrived, waiting for room), along (0-1), leg_seconds}], for
 * duo_island_walks as the island's clock steps ([] before the Pocket Key; NULL for a null
 * pocket). engine = the loaded engine or NULL (a carrier's pace; without it every carrier
 * waits). duo_string_free. Emulator thread only. */
char* duo_pocket_island_walks(const DuoPocket* pocket, const DuoEngine* engine);
char* duo_pocket_pc(DuoPocket* pocket, const char* request, const DuoEngine* engine);

/* ---- The island's land and clock (engine/capi/src/pocket_land.rs; docs/POCKET_DIMENSION.md
 * "Plan: piece 4c-1") ----
 * duo_pocket_clock: runs the island's clock and the island up to it. woke = 1 at the app's
 *   start, a return to the foreground and a wake from sleep (time away counts, capped), else 0
 *   (a tick, about once a second). wall = the device's clock (Unix seconds); timer = seconds of
 *   a timer that keeps counting while the device sleeps (CLOCK_BOOTTIME on Linux / Android,
 *   clock_gettime_nsec_np(CLOCK_MONOTONIC) on macOS, GetTickCount64 on Windows: not a steady
 *   clock that stops in sleep). engine = the loaded engine or NULL (until it has loaded the
 *   island isn't run: the time waits, and runs once it has).
 *   1 = what the island and the PC page show changed (a tile cleared, a clearing started or
 *   ended, the pouch, a machine or a route added or gone: the store changed, read it again;
 *   where carriers are goes by duo_pocket_island_walks), 0 = not (or before the Pocket Key),
 *   -1 = a NULL pocket. Emulator thread only.
 * duo_pocket_obstacle: what is on tile (x, z) of the land, JSON, one of two cards named by
 *   "what": "obstacle" {tile, kind, name, stars_max, badges, locked, seconds (a one-star
 *   Pokemon's), types [the game's type numbers that clear it well], moves [the game's numbers of
 *   the moves that help], reached (a neighbour is reached ground, or it is being cleared: else a
 *   way must be cleared first and who is empty), takes_workers (a worker can be set to it now:
 *   the rules' ClearTask::takes_workers; the cards offer Pokemon by this alone, locked and
 *   reached are for their words), drops [{material, name, count, most} (count to most: rolled
 *   by the tile)], worker (null or a member's id), progress (0-1), who [{id, place, stars
 *   (0-stars_max: 0 = not a good fit, twice a one-star's time), seconds, busy (it has another
 *   job)}] the best eight (those that fit first; those that don't only when fewer than eight
 *   fit), its worker left out, empty while it takes no workers}; or "node" (a node seen from
 *   afar not reached yet: no takes_workers, nobody offered) {tile, kind (its machine's key),
 *   name, size ("small"/"medium"/"large" or null), badges, locked, drops (what a batch gives)}.
 *   NULL with the error "nothing" (open ground, cleared, off the land, a node found) or
 *   "closed" (before the Pocket Key), or for a NULL pocket.
 *   engine as duo_pocket_clock's (NULL: who is empty). duo_string_free. Emulator thread only. */
int duo_pocket_clock(DuoPocket* pocket, const DuoEngine* engine, int64_t wall, uint64_t timer, int woke);
/* duo_pocket_play: moves the island's clock on for what the player did (what: 0 a battle won, 2
 * minutes; 1 a dungeon room, 15; 2 a Gym won, 30) and runs the island up to it. Answers as
 * duo_pocket_clock (-1 also for an unknown what). Emulator thread only. */
int duo_pocket_play(DuoPocket* pocket, const DuoEngine* engine, int what);
/* duo_pocket_test_badges: TEST WINDOWS ONLY. This store's island rules count badges won (0-8;
 * -1 the game's again) while the handle lives, over the game's own count (its level cap stays);
 * the page reads the store again. 0 done, -1 for a NULL
 * pocket, a number out of range, or in the player build. Emulator thread only. */
int duo_pocket_test_badges(DuoPocket* pocket, int badges);
/* duo_pocket_test_materials: TEST WINDOWS ONLY. `count` (1-999) of material `material` (a
 * catalog id: 0 Stone, 1 Iron Ore, 3 Wood, 4 Planks, 5 Bricks, ...) put in the player's Materials
 * (the Bag's Materials tab) as a dungeon's drops are. Writes to the player's data: test saves only. 0 done, -1 for a NULL pocket,
 * an unknown material, a count out of range, or in the player build. Emulator
 * thread only. */
int duo_pocket_test_materials(DuoPocket* pocket, int material, int count);
char* duo_pocket_obstacle(const DuoPocket* pocket, const DuoEngine* engine, uint16_t x, uint16_t z);
/* duo_pocket_factory (engine/capi/src/pocket_factory.rs; Pocket piece 4c-2, 4c-3b): what the
 *   island's Build menu, machine cards and Crate Terminal show, JSON {materials [amounts] (the
 *   Bag's Materials), materials_most (999: the most of each they hold), crates {used, kinds, holders ["house" or a crate's id], all [amounts], rooms
 *   [{want, room}] (how many more of each thing they hold would fit), room_new (of a thing they
 *   hold none of)},
 *   offer [{kind, name, size [w, d], cost [{amount's fields, from_crates, from_bag, short}: the
 *   rules' split, the Crates first], badges, locked, can_pay, over (null, or the name of the node
 *   a building goes over: built from that node's card), crate_kinds (null: not a crate)}: nodes
 *   left out], upgrades [{id, key, effect ({"space": N}; {"farm_bin": N}, "machine",
 *   "machine_seat" only in the rules' own catalogs), cost (as offer's), badges, locked, can_pay}]
 *   (the island's upgrades not built yet: Build's rows after the machines; built with
 *   duo_pocket_pc's build_upgrade), machines [{id, kind, name (a building's over its
 *   node), tile, size, turn, card
 *   ("machine": Move and Pick up; "node": the land's, Build over it; "node_with_building":
 *   Upgrade and Take down; "crate": a Crate Terminal, Move and Pick up; "plant": its fruit and
 *   who picks it), locked (a node before its badges), badges, takes_workers (a worker can be set
 *   to it now: Working::takes_workers; the card offers Pokemon by this alone), node_size
 *   ("small"/"medium"/"large" or null), node_name, inputs, outputs (one batch: a node's times its
 *   size; none for a crate or a plant), takes [packed wants its inputs accept], seconds (a batch
 *   at speed 1), rate_alone (0: only while worked), rate_worked, holds, building (null, or {kind,
 *   name, step, steps, next (null, or {cost, badges, locked, can_pay})}), can_build [as offer:
 *   the buildings that can go over this node], input, output (its boxes; a plant's ripe fruit),
 *   progress (0-1: its batch, a plant's next fruit), worker, who [{id, stars, busy}] (the best
 *   eight to work it, as duo_pocket_obstacle's, its worker left out, empty while it takes no
 *   workers), types [the game's type numbers that work it well], moves [the moves that help],
 *   crate_kinds and crate_holds (a crate's), plant (null, or {picker, place, helpers, seconds,
 *   seconds_now, holds (the most fruit on it), pickers [types that pick it faster]}),
 *   crate_ends [{end ("house" or {"crate": id}), tiles}] (the house, then each crate nearest
 *   first)}], routes [{id, from, to ("house", a machine's id or {"crate": id}), want, held,
 *   carrier, hand, leg ("waiting"/"going"/"returning")}], carriers [{id, load, flies, busy}]
 *   (the best eight), stars_max}; NULL with the error "closed" before the Pocket Key, or for a
 *   NULL pocket. engine as duo_pocket_obstacle's. duo_string_free. Emulator thread only. */
char* duo_pocket_factory(const DuoPocket* pocket, const DuoEngine* engine);
/* duo_pocket_stations (engine/capi/src/pocket_stations.rs; 7.2 rows 4, 8, 9): the island's
 *   stations, JSON {stations [{id, kind ("farm"/"bench"/"machine"), seats [{worker, progress}],
 *   crop (a farm's, or null), bin ({size, loads [amounts]}, or null), orders [{recipe, left}],
 *   tray [amounts] (a bench's made, to collect), stat ("hp" ... "sp_def", or null), sped_up (the
 *   speeding-up keeper looks after it)}], crops [{id, makes (an amount: the berry), seconds}],
 *   recipes [{id, inputs, makes, seconds, by_hand, can_pay}] (the upgrades: duo_pocket_factory's),
 *   speeder ({key, name, badges, times, locked, at ({"station": N}, {"machine": ID} or null)} or
 *   null: no keeper speeds things up)};
 *   amounts as duo_pocket_factory's. NULL with the error "closed" before the Pocket Key, or for
 *   a NULL pocket. duo_string_free. Emulator thread only. */
char* duo_pocket_stations(const DuoPocket* pocket, const DuoEngine* engine);
/* duo_pocket_materials (4c-3b branch 2): the player's Materials as our Bag's Materials tab shows
 *   them, JSON {materials [amounts], most (999)}, with or without the island. NULL for a NULL
 *   pocket. duo_string_free. Emulator thread only. */
char* duo_pocket_materials(const DuoPocket* pocket);
/* The "While you were away" card (engine/capi/src/pocket_away.rs; 4c-3b branch 3):
 * duo_pocket_away: what happened since the player last looked at the island, JSON {due (opening
 *   the island shows the card: 10 minutes or more, something to say), seconds (island seconds run
 *   since), show_after (600), cleared [{obstacle, name, count}], picked [amounts], batches [{kind,
 *   name, count}], crates_full (a load waited at the Crates for room), in_crates [amounts: the
 *   Crates' items now, what Collect all takes]}; NULL with the error "closed" before the Pocket
 *   Key, or for a NULL pocket. duo_string_free. Emulator thread only.
 * duo_pocket_away_seen: the player is looking at the island (each tick while it is on screen and
 *   no card is up): the counts start again. 1 when they did (written with the next save; no new
 *   revision, the save gate not held), 0 when nothing changed or no island, -1 for NULL. Emulator
 *   thread only. */
char* duo_pocket_away(const DuoPocket* pocket);
int duo_pocket_away_seen(DuoPocket* pocket);
/* Who fits a task (engine/capi/src/pocket_fit.rs; the fit piece, D1, D1c):
 * duo_pocket_recommend: Recommend's panel for request {"machine": N} (a placed machine or node) or
 *   {"tile": [X, Z]} (a covered tile), JSON {kind ("machine"/"node"/"clearing"), name, types [the
 *   game's type numbers], moves [the game's move numbers], rare_from (the rarity that earns a
 *   star: 2 Gifted), stars_max, who [{id, place, stars, busy, evolved, knows (a move's number or
 *   null), rare}] (up to eight that fit, best first, its worker left out; empty when none fits,
 *   or while its badges aren't won or the tile isn't reached)}; NULL with the error "closed",
 *   "no such machine", "nothing", a request that isn't one of those, or a NULL argument. engine as
 *   duo_pocket_obstacle's. duo_string_free. Emulator thread only.
 * duo_pocket_fit_tip: 1 = show the "isn't a good fit" heads-up when a Pokemon that doesn't fit is
 *   chosen (three times at most, never after "Don't tell me again": each showing and the "never"
 *   are duo_pocket_pc's {"do":"fit_tip_seen","never":B}), 0 = don't, -1 = NULL pocket. Emulator
 *   thread only. */
char* duo_pocket_recommend(const DuoPocket* pocket, const DuoEngine* engine, const char* request);
int duo_pocket_fit_tip(const DuoPocket* pocket);

/* ---- Our save block's records in a .sav (engine/capi/src/save_block.rs; the reader is
 * engine/pocket-keep/src/save.rs, the app's only one; docs/SAVE_BLOCK.md "Which copy") ----
 * duo_save_record: record `id` (1 the Pokedex, 2 the new-game settings, 3 the store's tie) in
 *   the block copy the game would load from the save bytes sav / len (the main save = the newer
 *   of the copies that hold a game). Returns the record's data length, its first min(length,
 *   cap) bytes copied to out, its version in *version (may be NULL); -1 = no game, no usable
 *   block copy, or no such record. The seal isn't checked. */
int duo_save_record(const uint8_t* sav, size_t len, uint16_t id, uint8_t* out, size_t cap, uint16_t* version);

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
DUO_LAYOUT(offsetof(DuoShared, partner_level_cap) == (sizeof(void*) == 8 ? 32 : 28));
DUO_LAYOUT(sizeof(DuoShared) == (sizeof(void*) == 8 ? 40 : 36));
DUO_LAYOUT(sizeof(DuoOurMon) == 8);
DUO_LAYOUT(offsetof(DuoLinkState, winner) == 12);
DUO_LAYOUT(offsetof(DuoLinkState, shared_battle) == 16);
DUO_LAYOUT(offsetof(DuoLinkState, inbox) == 40);
DUO_LAYOUT(offsetof(DuoLinkState, poke_con) == 60);
DUO_LAYOUT(offsetof(DuoLinkState, ours) == 80);
DUO_LAYOUT(offsetof(DuoLinkState, run_refuses_items) == 128);
DUO_LAYOUT(sizeof(DuoLinkState) == 132);
DUO_LAYOUT(sizeof(DuoRunFind) == 4);
DUO_LAYOUT(sizeof(DuoLinkPreviewMon) == 52);
DUO_LAYOUT(offsetof(DuoLinkPreview, ours) == 24);
DUO_LAYOUT(offsetof(DuoLinkPreview, last_send) == 648);
DUO_LAYOUT(offsetof(DuoLinkPreview, error) == 652);
DUO_LAYOUT(sizeof(DuoLinkPreview) == 940);
DUO_LAYOUT(offsetof(DuoOpeningWho, partner_model) == 6);
DUO_LAYOUT(sizeof(DuoOpeningWho) == 8);
DUO_LAYOUT(sizeof(DuoPocketTie) == 24);
DUO_LAYOUT(offsetof(DuoPocketTie, hash) == 8);
#undef DUO_LAYOUT

#ifdef __cplusplus
}
#endif

#endif
