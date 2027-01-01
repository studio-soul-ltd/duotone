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
 * duo_currency_puts: the affix (its id) a Fragment's job puts on, 0 = every other job.
 * duo_currency_verdicts: for `count` (0-6) party records, 220 bytes each as in RAM: out[0-5] =
 *   DUO_CURRENCY_ABLE or why not (past `count`: NO_POKEMON). 0 = answered, -1 = bad arguments.
 * duo_currency_makes_way: a Fragment on this record without room for its affix: which one makes way, a
 *   DUO_CURRENCY_WAY_*, for the screen to say before the use (every other job: NONE).
 * duo_currency_use: the job on one record: out = what changes in it, the record itself unchanged. ABLE = done, another = not able, -1 = bad arguments or
 *   the engine isn't loaded yet; out is written only when done. The luck is the save's:
 *   trainer = its trainer ID | secret ID << 16, uses = how often it has used this job (IRONSAVE
 *   CurrencyRecord); the same three, the same result. */
enum {
    DUO_CURRENCY_REROLL_ONE = 1, DUO_CURRENCY_REROLL_ALL = 2, DUO_CURRENCY_ADD_ONE = 3,
    DUO_CURRENCY_REMOVE_ONE = 4, DUO_CURRENCY_CHANCE = 5, DUO_CURRENCY_STEP_TRAINED = 6,
    DUO_CURRENCY_STEP_GIFTED = 7, DUO_CURRENCY_STEP_CHAMPION = 8, DUO_CURRENCY_STEP_LEGENDARY = 9,
    DUO_CURRENCY_RAISE_GRADE = 10,
    DUO_CURRENCY_PUT_TIME = 11, DUO_CURRENCY_PUT_SPACE = 12  /* the Fragments: their own affix on it */
};
enum {
    DUO_CURRENCY_ABLE = 0,
    DUO_CURRENCY_NO_POKEMON = 1,    /* an empty slot, or a record that doesn't decode */
    DUO_CURRENCY_EGG = 2,
    DUO_CURRENCY_AFFIXES_OFF = 3,   /* the new-game setting */
    DUO_CURRENCY_PLAIN = 4,         /* no rarity: no affixes to change */
    DUO_CURRENCY_WRONG_RARITY = 5,  /* a step or the chance item: not the rarity it works on */
    DUO_CURRENCY_NO_AFFIX = 6,      /* reroll one, raise a grade: it has none */
    DUO_CURRENCY_FULL = 7,          /* add one: as many as its rarity may have */
    DUO_CURRENCY_AT_FEWEST = 8,     /* remove one: as few as its rarity must have */
    DUO_CURRENCY_BROKEN = 9,        /* our own data doesn't allow it (the build's checks rule it out) */
    DUO_CURRENCY_ONLY_MOVE = 10,    /* the job could take Mew's move, and it knows no other */
    /* raise a grade: each affix is at its top, or does nothing on it for good */
    DUO_CURRENCY_AT_TOP = 11,
    DUO_CURRENCY_HAS_IT = 12        /* a Fragment: it has that affix */
};
/* duo_currency_makes_way: which of its affixes makes way */
enum {
    DUO_CURRENCY_WAY_NONE = 0,      /* none: the job takes no affix's place */
    DUO_CURRENCY_WAY_FULL = 1,      /* any of them: as many as its rarity may have */
    DUO_CURRENCY_WAY_SIDE_FULL = 2  /* one of its prefixes: that side is full (its rarity may be too) */
};
/* What a use does to the four moves, when "Taught by Mew" comes or goes */
enum {
    DUO_TAUGHT_KEEP = 0,
    DUO_TAUGHT_PUT = 1,      /* `learned` into `slot`, full PP; `gone` was there (0: it was free) */
    DUO_TAUGHT_FORGET = 2,   /* `gone` out of `slot`, the ones after it up */
    DUO_TAUGHT_WAIT = 3      /* four moves already: `learned` waits on the Moves page */
};
typedef struct DuoCurrencyUse {
    uint8_t affixes[9];      /* record 0x43; 0x44-0x47; 0x64-0x67 */
    uint8_t step, slot;      /* DUO_TAUGHT_* */
    uint16_t taught;         /* the move Mew taught it, kept in the record (0: none) */
    uint16_t learned, gone;  /* 0: none */
} DuoCurrencyUse;
int duo_currency_job(uint16_t item);
int duo_currency_puts(int job);
int duo_currency_verdicts(int job, const uint8_t* records, int count, int affixes_off, uint8_t* out /* 6 */);
int duo_currency_makes_way(int job, const uint8_t* record /* 220 */);
int duo_currency_use(const DuoEngine* engine, int job, const uint8_t* record /* 220 */, int affixes_off,
                     uint32_t trainer, uint16_t uses, DuoCurrencyUse* out);
/* The dressed Pokemon and the props the player owns (engine/capi/src/wardrobe.rs, docs/DRESS_UP.md "The
 * dressing room's rules"). `wardrobe` = the save's, `len` its bytes (IRONSAVE WardrobeRecord), read from the
 * game's memory; after a change that is done the caller writes it back. A place is in the sprite's pixels from
 * the point of its slot, y down, 31 at most each way, and tilted by steps of 15 degrees, clockwise, 3 at
 * most each way.
 * duo_outfit_find: what it wears, as it shows on the sprite it has now (that form's own look, else its everyday
 *   one; places made on another sprite are 0 here). 1 = out is filled, 0 = nothing, -1 = bad arguments.
 * duo_outfit_put: its everyday look becomes this, whatever the player owns (tests; an outfit from
 *   elsewhere); nothing on = undressed. FULL = 64 looks are kept.
 * duo_props_give: `count` more of a prop for the player: how many were taken (99 of one at most; 0 for an id
 *   from 128 on), -1 = bad arguments. The game's own DuoProps_Give does the same. */
enum {
    DUO_OUTFIT_EAR_RIGHT, DUO_OUTFIT_EAR_LEFT, DUO_OUTFIT_HEAD, DUO_OUTFIT_FACE,
    DUO_OUTFIT_BODY, DUO_OUTFIT_WAIST, DUO_OUTFIT_HAND_RIGHT, DUO_OUTFIT_HAND_LEFT, DUO_OUTFIT_SLOTS
};
enum { DUO_OUTFIT_BAD = -1, DUO_OUTFIT_FULL = 0, DUO_OUTFIT_DONE = 1 };
typedef struct { uint32_t pid, trainer /* ID | secret ID << 16 */; uint16_t species; uint8_t form; } DuoOutfitWho;
typedef struct { int8_t x, y; uint8_t hidden; int8_t tilt; } DuoOutfitPlace;
typedef struct { uint8_t on, prop /* src/dressup/props.json */; DuoOutfitPlace front, back; } DuoWorn;
typedef struct { DuoWorn worn[DUO_OUTFIT_SLOTS]; } DuoOutfit;
int duo_outfit_find(const uint8_t* wardrobe, size_t len, const DuoOutfitWho* who, DuoOutfit* out);
int duo_outfit_put(uint8_t* wardrobe, size_t len, const DuoOutfitWho* who, const DuoOutfit* outfit);
int duo_props_give(uint8_t* wardrobe, size_t len, int prop, int count);
/* The props a dungeon run has (engine/host/src/prop_finds.rs; docs/DRESS_UP_PLAN.md "Finding props while playing").
 * run = record 4 (RunRecord), follower = record 8 (FollowerRecord), NULL = the save has none. out[0], out[1]:
 *   the boss's and the loot's, as the record keeps them, when the run's aren't drawn yet: 1. 0 = nothing to
 *   draw (they are left as they were), -1 = a null pointer. The same save always has the same ones.
 * duo_run_props_percent: the chance that the loot's turns up after a battle won. */
#define DUO_WARDROBE 3460
#define DUO_RUN_RECORD 188
int duo_run_props(const uint8_t* wardrobe, const uint8_t* run, const uint8_t* follower, uint8_t* out /* 2 */);
int duo_run_props_percent(void);
/* The dressing room: what the player may do. The app asks through melonDS's DressingRoom.
 * DuoDressBody: the Pokemon (`who`: as it is now), the form dressed (`who.form`, or its Mega's: that one gets
 *   a look of its own with its first change, as does another form than the one it was first dressed as), and
 *   `fits`: `props` bytes, by prop id the slots it has a place in on that form (bit n = slot n).
 * duo_dressing_new / _free: one Pokemon's stay in the room, which is what Undo can take back.
 * duo_dressing_change: one change: DUO_DRESS_DONE, or why not (nothing changed). slot -1 for PUT_ON: the
 *   first free one the prop fits, else the first it fits. MOVE and TILT stop at the furthest. Moves of one prop
 *   are one change for Undo until duo_dressing_let_go.
 * duo_dressing_undo: the newest change is taken back: the form it was made on, for the room to show; -1 = there
 *   was none, or bad arguments.
 * duo_dressing_view: 1 = out is filled: the outfit in that form, the slots the body has (places), those whose prop
 *   has no place on it (unseen), whether the form has its own look, whether the player owns no prop at
 *   all, and `closed`: DUO_DRESS_DONE, or EGG or FULL when nothing can be put on.
 * duo_dressing_props: the first `count` props by id (128 at most): owned, how many more could go on (spare), the
 *   slots it fits and is in, and `no`: DUO_DRESS_DONE, NOT_OWNED, NO_PLACE or ALL_WORN. Returns how many.
 * duo_dressing_evolved: the party as it is now (form = who.form): those that evolved since they were
 *   dressed have their props at their starting spots, and the player has back those without a place there. Returns
 *   how many Pokemon that was. */
enum {
    DUO_DRESS_BAD = -1, DUO_DRESS_DONE = 0, DUO_DRESS_EGG = 1, DUO_DRESS_NO_PLACE = 2, DUO_DRESS_NOT_OWNED = 3,
    DUO_DRESS_ALL_WORN = 4, DUO_DRESS_NOTHING_THERE = 5, DUO_DRESS_FULL = 6
};
enum {
    DUO_DRESS_PUT_ON = 0 /* prop, slot */, DUO_DRESS_TAKE_OFF = 1 /* slot */, DUO_DRESS_MOVE = 2 /* slot, back, x, y */,
    DUO_DRESS_TILT = 3 /* slot, back, steps */, DUO_DRESS_HIDE = 4 /* slot, back, hidden */,
    DUO_DRESS_LIKE_EVERYDAY = 5 /* the form's own look goes */,
    DUO_DRESS_MOVE_OVER = 6 /* slot, to: the props in the two trade places (one without a place there comes off) */
};
typedef struct DuoDressing DuoDressing;
typedef struct { DuoOutfitWho who; uint8_t form, egg; const uint8_t* fits; size_t props; } DuoDressBody;
typedef struct { DuoOutfit outfit; uint8_t places, unseen, own_look, owns_nothing; int closed; } DuoDressView;
typedef struct { uint8_t owned, spare, places, worn; int no; } DuoDressProp;
typedef struct { int what, slot, prop, back, x, y, steps, hidden, to; } DuoDressChange;
/* (duo_dressing_give_back, which asks the Pocket's store too: after DuoPocket below) */
DuoDressing* duo_dressing_new(const DuoOutfitWho* who);
void duo_dressing_free(DuoDressing* visit);
int duo_dressing_change(DuoDressing* visit, uint8_t* wardrobe, size_t len, const DuoDressBody* body, const DuoDressChange* change);
void duo_dressing_let_go(DuoDressing* visit);
int duo_dressing_can_undo(const DuoDressing* visit);
int duo_dressing_undo(DuoDressing* visit, uint8_t* wardrobe, size_t len);
int duo_dressing_view(const uint8_t* wardrobe, size_t len, const DuoDressBody* body, DuoDressView* out);
int duo_dressing_props(const uint8_t* wardrobe, size_t len, const DuoDressBody* body, DuoDressProp* out, size_t count);
int duo_dressing_evolved(uint8_t* wardrobe, size_t len, const DuoDressBody* party, size_t count);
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

/* A dungeon run's effects (docs/DUNGEON_REVAMP.md, engine/capi/src/runs.rs). A Roll is record 4's
   numbers: four uint16_t, each list << 12 | id (list 1 buff, 2 debuff, 3 neutral; 0 = empty); a run's
   Rolls (up to three) stand one after the other: twelve numbers.
   duo_run_draw: Roll `index` (0 to 2) of a run in dungeon (src/dungeons.json id) from the run's seed
     into out[0..4]; returns how many effects (unused slots 0), -1 for a dungeon without run effects,
     another index or a null out. Same seed and index, same Roll.
   duo_run_card: the card's words for a roll (JSON array of {list, id, code, key, name, text,
     built_by}; empty and unknown slots left out). duo_run_effects: every effect, the same way.
     Free both with duo_string_free. */
int duo_run_draw(uint16_t dungeon, uint64_t seed, uint32_t index, uint16_t* out /* 4 */);
char* duo_run_card(const uint16_t* codes, size_t count);
/* duo_run_view: what the app's run card and badge show for dungeon `dungeon` (its id; 0 none) and
   its Rolls: {"dungeon": name, "fixed": the first is no draw (Dialga's, Palkia's: D16), "effects": [as
   duo_run_card, each with "roll": which Roll brought it, from 0], "words": {the run's words: src/dungeons.json "lines"}, "materials": {id: name}
   (the Pocket's catalog: a run loot line of kind Material)}. */
char* duo_run_view(uint16_t dungeon, const uint16_t* codes, size_t count);
char* duo_run_effects(void);
/* duo_run_open_again: the notice that a new badge opened dungeons again ("Floccesy Woods and the Rift
   Grotto are open again!"), bit id - 1 of `reopened` for each (the game's IRONRUNS); null: none. */
char* duo_run_open_again(uint32_t reopened);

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

/* The game's screen parts and fonts for the app's own menus, read from the player's ROM file into
 * memory (engine/capi/src/screen_art.rs, docs/UI_LOOK_BUILD.md). Once open it never changes: any thread
 * may ask it. open never fails: what can't be read is
 * missing (their number; the report says {"parts", "bytes", "missing": {name: why}, "without": {name: why}};
 * without: pictures of the game's 3D models, which a screen can do without: not counted as missing). */
typedef struct DuoScreenArt DuoScreenArt;
typedef struct DuoTone { const char* role; uint32_t colour; } DuoTone;   /* 0xAARRGGBB */
typedef struct DuoGlyph {
    uint8_t left, width, advance;   /* blank columns before it, its width, to the next letter */
    uint8_t wide, high;             /* the cell: wide * high shades, row by row */
    uint8_t shades[256];            /* 0 clear, 1 letter, 2 shadow */
} DuoGlyph;
DuoScreenArt* duo_screen_art_open(const char* rom_path);
void duo_screen_art_free(DuoScreenArt* art);
int duo_screen_art_missing(const DuoScreenArt* art);
char* duo_screen_art_report(const DuoScreenArt* art);
/* a part in the size *wide x *high (0 x 0: its own, written back), 0xAARRGGBB into out (NULL: only the size);
 * 1 = done, 0 = not (duo_last_error: no such part, a role it hasn't got, a size it can't be made in, cap too small) */
int duo_screen_art_part(const DuoScreenArt* art, const char* name, const DuoTone* tones, size_t tone_count,
                        int* wide, int* high, uint32_t* out, size_t cap);
/* face: 0 the dialogue's font, 1 the small one, 2 the outlined capitals; 1 = out is filled, 2 = with its "?" (it hasn't got the letter) */
int duo_screen_art_glyph(const DuoScreenArt* art, int face, uint32_t letter, DuoGlyph* out);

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
    uint8_t prefix_grades[4], suffix_grades[4];   /* each affix's grade, beside its id: 1-3 */
    uint16_t taught;                              /* the move Mew taught it (0: it hasn't got that affix) */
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
 * -1 a null pointer.
 * At the Pokemon's own grades; evs_count not 0 = the player's own Pokemon,
 *   whose EVs (mon->evs) make its affixes stronger. The stats that go in are mon->stats. */
int duo_mon_affix_stats(const DuoMon* mon, int evs_count, uint16_t out[6], uint8_t by[6]);
/* how much of each stat (HP, Atk, Def, Spe, SpA, SpD) the Pokemon's EVs give (duo_data_open first).
 * 1 = done, 0 = a null pointer or a species the tables don't know (out stays as it was). */
int duo_mon_ev_stats(const DuoMon* mon, uint16_t out[6]);
/* what each of a Pokemon's affixes does in numbers (docs/BATTLE_ENGINE.md "Affix grades" -> "For the
 * screens"): a JSON array, prefixes first, one object per affix:
 *   {"id": 27, "name": "the Swift II", "detail": "Its Speed is 17.5% higher.", "split":
 *    "15% + 2.5% from Speed EVs", "now": "17.5%", "most": "20%", "grade": 2, "grades": 3,
 *    "ev_stats": ["spe"], "evs": 126, "numbers": [{"name": "factor", "grade": {"num": 23, "den": 20},
 *    "now": {"num": 47, "den": 40}, "most": {"num": 6, "den": 5}}]}
 * name, detail, split = what a screen shows while Shift is held (split empty when no EVs count; the
 * Veteran's keep "%type%" for the screen to fill); its own now and most = the numbers EVs move, in
 * the same words (empty: EVs move none), for the EVs page; ev_stats = the stats whose EVs make it
 * stronger as it is now (of two, the one with more; both while they have as many); in numbers: grade = what the grade alone
 * makes a number, now = with the EVs counted, most = with full EVs (exact fractions). evs_count as above. NULL for a null mon; free with duo_string_free. */
char* duo_mon_affix_strengths(const DuoMon* mon, int evs_count);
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
 * battle uses or writes back changes it, walking doesn't), how many can fight (HP left, no Egg) into *able
 * (NULL = not wanted), how many there are; -1 = can't be read whole right now (no
 * party, or not the one the game's own stamp is of, the co-op mailbox's partyStamp: a Pokemon of it is half
 * open; ask again next frame). duo_party_print: the same number for records
 * in hand, 0 = not a party's */
int duo_party_read(const DuoGameMemory* mem, uint32_t player_state, uint32_t stamp, uint8_t* out,
                   uint32_t* print, int* able);
uint32_t duo_party_print(const uint8_t* records, int count);
/* how many of the records in hand can fight; -1 = not a party's */
int duo_party_able(const uint8_t* records, int count);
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
    DUO_TEXT_CREDIT_EARLIER = 27, DUO_TEXT_CREDIT_FORM_NAME = 28,
    DUO_TEXT_AFFIX_SUBTITLE = 29 /* the line under its name; 0 long: none */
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
    /* a battle together's one Mega Evolution is the partner's (picked this turn, or used): our Mega
     * button is off */
    uint8_t mega_taken;
    /* the last battle that asked was a shared one that ended before its first turn was played here (the
     * partner declined it or left, or the engine couldn't take it): it ends as ran away */
    uint8_t called_off;
} DuoLinkState;

typedef struct DuoLinkPreviewMon {
    uint32_t species, form, level;
    uint32_t gender;             /* 0 male, 1 female, 2 none */
    uint32_t item, hp, max_hp;   /* ours only (0 for the foe's) */
    uint16_t nick[11];           /* ours: the nickname in the game's text units (0 = none) */
    uint16_t egg;                /* 1 = an Egg: it can't be picked, every other field is 0 */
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
 * (0 = no run), codes / count its Rolls (record 4's numbers, four a Roll). A battle in the dungeon's rooms plays
 * with them all (never a VS battle). own 0: the co-op partner's run, which the player is beside without
 * one of their own; its battles hold no loot (the drops go into the Bag). Hand it in whenever it changes. */
void duo_link_set_run(DuoLink* link, uint16_t dungeon, const uint16_t* codes, size_t count, int own);
/* A run's loot drops (Duotone's docs/DUNGEON_REVAMP.md "Built: run-loot"): a battle in the run's
 * rooms leaves its drops to the run. Up to `max` of them since the last call into `out`, oldest
 * first; returns how many (the rest wait). The app carries each to the game (the IRONRUNS
 * mailbox's finds): kept 1 = the player's at once, 0 = held until the boss is beaten. */
typedef struct DuoRunFind {
    uint16_t item;
    uint16_t count;
    uint32_t kept;
} DuoRunFind;
size_t duo_link_take_run_finds(DuoLink* link, DuoRunFind* out, size_t max);
/* The battle panel's numbers / the Pokemon's rarity and affixes as the player may see them
 * (JSON), or NULL. Free with duo_string_free. Cheap every frame. An affix list's `numbers` (grade and
 * numbers ready to print) is only ever filled for a player's Pokemon on our side; `auras`: the ids of
 * the legendaries among the affixes, the one whose aura shows first. */
char* duo_link_panel(DuoLink* link);
char* duo_link_affixes(DuoLink* link);
/* Level sync: the battle's Pokemon IDs whose HP box shows the "Synced" mark (above their
 * player's level cap, battling at the cap), as a JSON array, or NULL. Free with duo_string_free. */
char* duo_link_synced(DuoLink* link);
/* The move a wild Pokemon (by PID) gave up for the one "Taught by Mew" gave it, in this battle or the
 * last one (0: a free slot took that one, or it was taught none). */
uint16_t duo_link_made_room(const DuoLink* link, uint32_t pid);
/* Pick four's team preview screen into out: 1 = show it, 0 = don't. */
int duo_link_team_preview(const DuoLink* link, DuoLinkPreview* out);
/* Its picks: party places 0-5 in pick order, leads first (handed in on the next frame). */
void duo_link_send_team_preview(DuoLink* link, const uint8_t* picks, size_t count);
/* The Pokemon IDs of the ability pop-ups handed to the game since the last call, in order: how
 * many were written to out[0..cap] (at most 32 are kept). */
size_t duo_link_take_popups(DuoLink* link, uint8_t* out, size_t cap);
/* The legendaries' affixes that acted on the screen since the last call, in order (at most 32 are
 * kept): each in the frame the game starts to show what it did. pokemon = BattleMon +0x19, affix =
 * its id in src/affixes.json, changed = the Pokemon it changed, a bit for each ID (Dialga: the foes whose
 * Speed fell; 0: the battle's log names none), spent = 1: it won't act again in this battle. */
typedef struct DuoAffixAct
{
    uint8_t pokemon;
    uint8_t affix;
    uint32_t changed;
    uint8_t spent;
} DuoAffixAct;
size_t duo_link_take_affix_acts(DuoLink* link, DuoAffixAct* out, size_t cap);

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
 * duo_opening_ring: from the next draw on a ring lies on the floor round the boy (1) or the girl (2), in their
 *   colours, behind whoever stands in front of it; 0 = nobody (so it begins). 0 = done, -1 = not loaded / a bad who.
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
int duo_opening_ring(DuoOpening* opening, int who);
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
 * duo_rom_lease_same: 1 = both are shares of one lease: the same cart, still the one put in then.
 * duo_rom_lease_end: before the cart goes: waits for any loader still reading (only the engine's
 *   own loading threads: never the app's), then every later read fails ("the cart has gone").
 *   Ends and drops this share. */
typedef struct DuoRomLease DuoRomLease;
DuoRomLease* duo_rom_lease_new(const uint8_t* rom, size_t len);
DuoRomLease* duo_rom_lease_share(const DuoRomLease* lease);
int duo_rom_lease_same(const DuoRomLease* a, const DuoRomLease* b);
void duo_rom_lease_drop(DuoRomLease* lease);
void duo_rom_lease_end(DuoRomLease* lease);

/* ---- The view out of a room's way out (engine/capi/src/outlook.rs, docs/WORLD_EFFECTS.md) ----
 * The place a gate's door leads to, read from the cart's ROM and drawn once as a picture with
 * depth, seen from the room's camera, in the light of midday and without a sky.
 *
 * duo_outlook_load: starts reading on a thread of its own, through a share of the cart's lease (it
 *   keeps its own while it reads). NULL: a null argument, no such season (duo_last_error).
 * duo_outlook_status: 0 reading, 1 ready, -1 failed (duo_outlook_error: no door at that way out, the
 *   cart gone ...; free it with duo_string_free).
 * duo_outlook_draw: on the thread whose context (3.3 core+ / GLES 3) is current: uploads, draws, reads back and
 *   frees everything on the card. rgba: w * h * 8 bytes, top row first: the picture, then as large a one of the
 *   distances along the line of sight (red * 256 + green, 0 = range[0] .. 65535 = range[1]; blue 255 = nothing
 *   there). Their alphas: how much of a lamp is seen there; how much light the lamps throw there. 0 = done, -1 = error.
 * duo_outlook_free: waits for the thread if it still reads. */
typedef struct DuoOutlook DuoOutlook;
typedef struct DuoOutlookDoor {
    int zone;           /* the room's */
    int season;         /* outside: 0 spring, 1 summer, 2 autumn, 3 winter */
    float at[3];        /* the middle of the opening, on the floor: the room's world units */
    float out[2];       /* the way out, east and south, one long */
} DuoOutlookDoor;
typedef struct DuoOutlookView {
    float eye[3];       /* the camera, in the room's world units */
    float axes[3][3];   /* its right, up and back, each one long */
    float scale[2];     /* a point d from the eye is at dot(d, right) / -dot(d, back) * scale[0] (-1..1), up alike */
    float range[2];     /* the distances 0 and 65535 mean */
    int zone;           /* the zone it shows */
    float blown[4][4];  /* what the wind can bring in from there this season: leaves, petals, sand, snow, each
                           red, green, blue and how much of it there is (0..1) */
    float tints[4][3];  /* the colours of the season's leaves */
    float plenty;       /* how much there is in the air, times */
} DuoOutlookView;
DuoOutlook* duo_outlook_load(const DuoRomLease* rom, const DuoOutlookDoor* door);
int duo_outlook_status(DuoOutlook* outlook);
char* duo_outlook_error(DuoOutlook* outlook);
int duo_outlook_draw(DuoOutlook* outlook, DuoGlLoader loader, void* user, uint8_t* rgba, int w, int h, DuoOutlookView* view);
void duo_outlook_free(DuoOutlook* outlook);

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

/* ---- The dressing room (engine/capi/src/room.rs, docs/DRESS_UP.md "The room") ----
 * The room a Pokemon is dressed in, built from the game's own models and pictures read from the
 * cart's ROM through a lease (not copied; nothing written), drawn by Map Studio's renderer into the
 * framebuffer bound when duo_room_draw is called. Nothing in it moves but the camera: draw it again
 * only when the camera or the size changed. The Pokemon, its shadow and its other side in the
 * mirror are the app's to draw over it, where duo_room_view says.
 *
 * duo_room_load: starts building it on a thread of its own (NULL: no rom, or a shader_dir that
 *   isn't a folder: duo_last_error). rom: a share of the cart's lease (the room keeps its own);
 *   shader_dir: as duo_opening_load.
 * duo_room_status 0 loading, 1 ready, -1 failed (duo_room_error).
 * duo_room_view: where things are in a w x h picture seen with camera; 0 = done, -1 = not ready.
 * duo_room_gl_init / _draw / _gl_free / _gl_lost: as duo_island_*.
 * duo_room_free: one still loading is stopped first; call duo_room_gl_free before (context current). */
typedef struct DuoRoom DuoRoom;
typedef struct DuoRoomCamera {
    float turned;           /* 0 = seen from the front .. 1 = from the back */
    float feet_x, feet_y;   /* where its feet are, in shares of the picture from its top left */
    float zoom;             /* 1 = as near as the room's file says, 2 = twice as near */
} DuoRoomCamera;
typedef struct DuoRoomView {
    float feet[2];          /* pixels of the picture from its top left */
    float unit;             /* pixels a room unit is where the Pokemon stands */
    float glass[8];         /* the mirror's glass, x and y each: top left, top right, bottom right, bottom left */
    float mirrored_feet[2]; /* its feet in the mirror */
    float mirrored_unit;    /* pixels a room unit is where it stands in the mirror */
} DuoRoomView;
DuoRoom* duo_room_load(const DuoRomLease* rom, const char* shader_dir);
int duo_room_status(DuoRoom* room);
char* duo_room_error(DuoRoom* room);
int duo_room_view(DuoRoom* room, const DuoRoomCamera* camera, int w, int h, DuoRoomView* out);
int duo_room_gl_init(DuoRoom* room, DuoGlLoader loader, void* user);
int duo_room_draw(DuoRoom* room, const DuoRoomCamera* camera, int w, int h);
void duo_room_gl_free(DuoRoom* room);
void duo_room_gl_lost(DuoRoom* room);
void duo_room_free(DuoRoom* room);

/* ---- A place behind a page (engine/capi/src/place.rs, docs/EMULATOR_BATTLE_UI.md "The place behind
 * the team preview") ----
 * A zone of the game with its people, read from the cart's ROM and drawn by Map Studio's renderer,
 * seen by a camera the app moves. The team preview draws a Leader's Gym with it, and for every
 * other trainer the place where the player stands (ask.meeting).
 *
 * duo_place_load: starts reading on a thread of its own, through a share of the cart's lease (it
 *   keeps its own while it reads). shader_dir: as duo_opening_load. NULL: a null argument, no such
 *   season, no such folder (duo_last_error).
 * duo_place_status / _error / _gl_init / _gl_free / _gl_lost: as the dressing room's.
 * duo_place_subject: whom the player faces in a loaded meeting's place, and from where a camera sees
 *   them. 0 = out is filled, -1 = not loaded, or asked for without a meeting.
 * duo_place_draw: the place `seconds` in, as camera sees it, into the bound framebuffer, all of its
 *   w x h pixels. 0 = drawn, -1 = error.
 * duo_place_view: how the last duo_place_draw saw it, for a pass of the app's own over the picture.
 *   0 = out is filled, -1 = nothing drawn yet.
 * duo_place_free: waits for the reading if it isn't done; duo_place_gl_free first (context current). */
typedef struct DuoPlace DuoPlace;
typedef struct DuoPlaceMeeting {
    int x, z;               /* the player's tile: east, south */
    int facing;             /* 0 up, 1 down, 2 left, 3 right */
    int trainer;            /* whom they are about to battle */
    int visitor;            /* another player's overworld model, in the trainer's place; below 0: none */
} DuoPlaceMeeting;
typedef struct DuoPlaceSubject {
    float x, z, floor;      /* their tile, and the floor's height there */
    float away, up;         /* a camera so far south of them, so far over the floor, sees them */
    int somebody;           /* 0: nobody there; the tile is the player's own */
} DuoPlaceSubject;
typedef struct DuoPlaceAsk {
    int zone;
    int season;             /* 0 spring, 1 summer, 2 autumn, 3 winter */
    int hour;               /* the DS clock's, 0-23: the light outside */
    int flag_count;
    const uint16_t* flags;  /* the story flags that are set: whoever one of them hides isn't there */
    const DuoPlaceMeeting* meeting;   /* NULL: the zone alone. Else the map round the player, across zones */
} DuoPlaceAsk;
typedef struct DuoPlaceCamera {
    float eye[3];           /* in tiles: east, up, south */
    float look[3];          /* what it looks at */
    float fov;              /* across the height, degrees */
} DuoPlaceCamera;
typedef struct DuoPlaceView {
    float view[16];         /* world to camera, column-major; world units: 16 a tile, x east, y up, z south */
    float proj[16];         /* camera to clip space, column-major */
    float eye[3];
    uint32_t framebuffer;   /* holds the scene's depth (24 bits; 1 = nothing there). The place's own:
                             * to read from, until the next draw */
    int w, h;               /* its size in pixels */
} DuoPlaceView;
DuoPlace* duo_place_load(const DuoRomLease* rom, const DuoPlaceAsk* ask, const char* shader_dir);
int duo_place_status(DuoPlace* place);
char* duo_place_error(DuoPlace* place);
int duo_place_subject(DuoPlace* place, DuoPlaceSubject* out);
int duo_place_gl_init(DuoPlace* place, DuoGlLoader loader, void* user);
int duo_place_draw(DuoPlace* place, const DuoPlaceCamera* camera, float seconds, int w, int h);
int duo_place_view(DuoPlace* place, DuoPlaceView* out);
void duo_place_gl_free(DuoPlace* place);
void duo_place_gl_lost(DuoPlace* place);
void duo_place_free(DuoPlace* place);

/* ---- A battle place (engine/capi/src/battle_place.rs, docs/BATTLE_PLACES.md) ----
 * A piece of a town read from the cart's ROM and enlarged round the two sides of a battle, drawn
 * with the battle's own camera into the framebuffer that is bound. Lives as DuoPlace does:
 * _load (name: "overlook"; NULL on a bad argument: duo_last_error), _status until it isn't 0
 * (1 ready, -1 failed: _error, free with duo_string_free), _gl_init with the context current,
 * _draw every frame, then _gl_free (the context current) or _gl_lost (it is gone), then _free.
 * One thread at a time; the GL calls on the context's own. */
typedef struct DuoBattlePlace DuoBattlePlace;
typedef struct DuoBattlePlaceMoment {
    int season;             /* 0 spring, 1 summer, 2 autumn, 3 winter */
    int hour;               /* the DS clock's, 0-23 */
    int weather;            /* 0 fair, 1 rain, 2 snow, 3 a sandstorm, 4 mist */
    int trainers[3];        /* the pictures of the trainers who fight (a/0/7/1), who don't watch; -1 nobody */
} DuoBattlePlaceMoment;
typedef struct DuoBattlePlaceCamera {
    float view[16], proj[16]; /* world -> camera -> clip space, column-major, battle units */
    float eye[3];
    float near_plane, far_plane;
} DuoBattlePlaceCamera;
/* The fighters, whom the app draws itself, for the shadows they throw into the place. */
typedef struct DuoBattlePlaceCorner {
    float at[3];            /* battle units */
    float uv[2];            /* its place in the mask, 0..1 */
} DuoBattlePlaceCorner;
typedef struct DuoBattlePlaceFighters {
    const DuoBattlePlaceCorner* cards; /* four corners each, in the order round it */
    int card_count;
    const float (*feet)[4]; /* x and z on the floor, half the soft shadow's width, how much is there (0..1) */
    int feet_count;         /* the first DUO_BATTLE_PLACE_FEET count */
    const uint8_t* mask;    /* where their pictures are solid: 255, else 0; NULL: as it was */
    int mask_width, mask_height;
} DuoBattlePlaceFighters;
#define DUO_BATTLE_PLACE_FEET 8
/* What its light does to a sprite: times tint, and the edges toward the sun catch rim. */
typedef struct DuoBattlePlaceLight {
    float tint[3], rim[3];
    float beams[3];         /* the sunlight over the whole picture (linear) */
    float from[3];          /* where the sun stands (length 1) */
} DuoBattlePlaceLight;
/* The place for a battle fought on this tile of the map, by name; NULL: none. Free with duo_string_free. */
char* duo_battle_place_at(int zone, int x, int z);
DuoBattlePlace* duo_battle_place_load(const DuoRomLease* rom, const char* name,
                                      const DuoBattlePlaceMoment* moment, const char* shader_dir);
int duo_battle_place_status(DuoBattlePlace* place);
char* duo_battle_place_error(DuoBattlePlace* place);
int duo_battle_place_gl_init(DuoBattlePlace* place, DuoGlLoader loader, void* user);
int duo_battle_place_light(DuoBattlePlace* place, DuoBattlePlaceLight* light); /* once it is ready */
int duo_battle_place_fighters(DuoBattlePlace* place, const DuoBattlePlaceFighters* fighters); /* before _draw */
int duo_battle_place_draw(DuoBattlePlace* place, const DuoBattlePlaceCamera* camera, float seconds, int w, int h);
void duo_battle_place_gl_free(DuoBattlePlace* place);
void duo_battle_place_free(DuoBattlePlace* place);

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
 * duo_pocket_store_names: the names of a save's store files (the store, its backup), one a line,
 *   there or not. NULL for a NULL sav; free with duo_string_free.
 * -1: duo_last_error says why. */
typedef struct DuoPocket DuoPocket;
/* The dressing room's (docs/DRESS_UP.md):
 * duo_dressing_give_back: the props of Pokemon that are gone are the player's again: neither in the save data in
 *   memory (`party` = its party's address) nor in the Pocket's store (pocket_on: the game has the Pocket; the
 *   handle is needed without it too). Not in a battle or a trade, when a Pokemon can be out of both. Returns how
 *   many Pokemon; -1 = it can't be told now, nothing changed: a store refused, stuck, missing, another one's or not
 *   serving the game, a record that doesn't read, or bad arguments. */
int duo_dressing_give_back(uint8_t* wardrobe, size_t len, const DuoGameMemory* mem, uint32_t party, const DuoPocket* pocket, int pocket_on);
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
char* duo_pocket_store_names(const char* sav);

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

/* ---- The daily Rifts (engine/capi/src/rift.rs; docs/RIFTS_PLAN.md "Built: the day") ----
 * duo_rift_offer: the Rift of day `day` (days since 1970-01-01 on the device's own calendar) for
 * the player the game asks for: 1 and its bytes in `out`, 0 = none that day (nothing written). The
 * bytes are the game's own (IRONRIFT_reader.h): the mailbox's RiftPlayer, record 5 (RiftRecord), and
 * a RiftDay out. Whether the player may still go in is the game's to decide.
 * duo_rift_spot: where a spot's tear is (RiftDay.spot): {"key", "name", "zone", "x", "z"}, NULL for one
 * these lists don't have. Free with duo_string_free. */
#define DUO_RIFT_PLAYER 20
#define DUO_RIFT_RECORD 144
#define DUO_RIFT_DAY 116
int duo_rift_offer(uint32_t day, const uint8_t* player, const uint8_t* record, uint8_t* out);
char* duo_rift_spot(uint8_t spot);

/* ---- The gates' live lines (engine/capi/src/boards.rs; docs/GATE_BOARDS.md "Live lines") ----
 * duo_boards_takes: 1 = a feed (docs/BOARDS_FEED.md) this app can take, 0 = not one, or one for a newer app.
 * duo_boards_lines: its lines that are on at `now` (Unix seconds), as the game's mailbox keeps them
 * (IRONBORD_reader.h): how many, and all of `lines` in out. -1 = nothing written (not a feed, a NULL art
 * or out). gates: the mailbox's table, gate_count of them. Letters and widths come from art's font. */
#define DUO_BOARDS_GATE 16
#define DUO_BOARDS_LINES 2880
int duo_boards_takes(const uint8_t* feed, size_t len);
int duo_boards_lines(const DuoScreenArt* art, const uint8_t* feed, size_t len, int64_t now, const uint8_t* gates,
                     size_t gate_count, uint8_t* out);

/* ---- Gifts from the account service (engine/capi/src/gifts.rs; docs/GIFTS_PLAN.md) ----
 * What to do now so that a gift is neither lost nor given twice, and what the game is asked to put into the
 * save. No request is made here and no memory of the game is touched.
 *
 * DuoGift: the service's own words, each ended by a 0 (cut if longer: then it isn't one this build knows).
 * item_count: how many the service named, also when they are more than DUO_GIFTS_ITEMS.
 *
 * duo_gifts_next: the step, -1 = a NULL pointer, not a state, or not two ledgers of one save. memory and
 * saved: what IRONGIFT's `ledger` and `saved` point at. in_file: the last save has reached the file. Ask
 * again after every step.
 *   LEAVE         nothing to do, and nothing to show
 *   TAKE          the player may have it: once they say so, ask the service; if it says yes, it is TAKEN
 *   GIVE          put duo_gifts_order's bytes into the mailbox and send CmdGiftTake with "and save"
 *   WAIT          saved, but not in the file yet
 *   CONFIRM       tell the service
 *   NEEDS_UPDATE  something in it is newer than this build: take nothing
 *   LIST_FULL     no place left in the save's list: take nothing
 * duo_gifts_next_thanks: the same for the thank-you: GIVE, WAIT, and LEAVE once it is in the file.
 * duo_gifts_order / duo_gifts_thanks: 1 and DUO_GIFTS_ORDER bytes in out, 0 = nothing written.
 * affixes_on: whether this game has affixes. balls: with the Master Balls. */
#define DUO_GIFTS_LEDGER 2072
#define DUO_GIFTS_ORDER 60
#define DUO_GIFTS_ITEMS 7
#define DUO_GIFT_NEW 0
#define DUO_GIFT_UNFINISHED 1
#define DUO_GIFT_TAKEN 2
#define DUO_GIFT_LEAVE 0
#define DUO_GIFT_TAKE 1
#define DUO_GIFT_GIVE 2
#define DUO_GIFT_WAIT 3
#define DUO_GIFT_CONFIRM 4
#define DUO_GIFT_NEEDS_UPDATE 5
#define DUO_GIFT_LIST_FULL 6
typedef struct
{
    char id[24];
    char period[16];                      /* "2027-01" for a monthly gift, else "" */
    char pokemon[24];                     /* "" = none */
    uint32_t items[DUO_GIFTS_ITEMS][2];   /* number, count */
    uint32_t item_count;
    uint32_t state;                       /* DUO_GIFT_NEW, _UNFINISHED or _TAKEN */
} DuoGift;
int duo_gifts_next(const DuoGift* gift, const uint8_t* memory, const uint8_t* saved, int in_file);
int duo_gifts_next_thanks(const uint8_t* memory, const uint8_t* saved, int in_file);
int duo_gifts_order(const DuoGift* gift, int affixes_on, uint8_t* out);
int duo_gifts_thanks(int balls, uint8_t* out);

/* ---- The follower Pokemon's finds (engine/capi/src/follower.rs; docs/FOLLOWERS_PLAN.md "Built: the
 * finds") ----
 * duo_follower_next: what the follower does now: 1 and the bytes of the mailbox's `answer` in `out`,
 * 0 = a null pointer (nothing written). The bytes are the game's own (IRONFIND_reader.h): the
 * mailbox and record 8 (FollowerRecord) in, a FindAnswer out. today = days since 1970-01-01 on the
 * device's own calendar, 0 = not known. at_once != 0 (a developer's tool): it runs off now, to a
 * find if there is one to collect. wardrobe, run = the save's records 7 (WardrobeRecord) and 4
 * (RunRecord), NULL = it has none: without a wardrobe it finds no outfit props. */
#define DUO_FOLLOWER_BOX 76
#define DUO_FOLLOWER_RECORD 40
#define DUO_FOLLOWER_ANSWER 32
int duo_follower_next(const uint8_t* box, const uint8_t* record, const uint8_t* wardrobe, const uint8_t* run,
                      uint32_t today, int at_once, uint8_t* out);

/* What kind an item is, for the Bag's and the Shop's filters (engine/capi/src/item_kinds.rs; the list:
 * src/ui/item_kinds.json, docs/ITEMS.md "The kinds"): "balls", "hp", "status", ...; "" when no filter shows
 * it, or when its kind isn't the item's own (a TM's is its move's). Never null; stays as long as the program. */
const char* duo_item_kind(uint16_t item);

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
DUO_LAYOUT(sizeof(DuoMon) == 160);
DUO_LAYOUT(sizeof(DuoRoomCamera) == 16);
DUO_LAYOUT(sizeof(DuoRoomView) == 56);
DUO_LAYOUT(sizeof(DuoGift) == 128);
DUO_LAYOUT(offsetof(DuoMon, species) == 16);
DUO_LAYOUT(offsetof(DuoMon, nickname) == 54);
DUO_LAYOUT(offsetof(DuoMon, form) == 96);
DUO_LAYOUT(offsetof(DuoMon, veteran_type) == 104);
DUO_LAYOUT(offsetof(DuoMon, met_date) == 114);
DUO_LAYOUT(offsetof(DuoMon, prefixes) == 142);
DUO_LAYOUT(offsetof(DuoMon, prefix_grades) == 150);
DUO_LAYOUT(sizeof(DuoLinkSettings) == 16);
DUO_LAYOUT(sizeof(DuoOutlookDoor) == 28);
DUO_LAYOUT(sizeof(DuoOutlookView) == 184);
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
DUO_LAYOUT(offsetof(DuoLinkState, mega_taken) == 129);
DUO_LAYOUT(offsetof(DuoLinkState, called_off) == 130);
DUO_LAYOUT(sizeof(DuoLinkState) == 132);
DUO_LAYOUT(sizeof(DuoRunFind) == 8);
DUO_LAYOUT(offsetof(DuoRunFind, kept) == 4);
DUO_LAYOUT(offsetof(DuoLinkPreviewMon, egg) == 50);
DUO_LAYOUT(sizeof(DuoLinkPreviewMon) == 52);
DUO_LAYOUT(offsetof(DuoLinkPreview, ours) == 24);
DUO_LAYOUT(offsetof(DuoLinkPreview, last_send) == 648);
DUO_LAYOUT(offsetof(DuoLinkPreview, error) == 652);
DUO_LAYOUT(sizeof(DuoLinkPreview) == 940);
DUO_LAYOUT(offsetof(DuoOpeningWho, partner_model) == 6);
DUO_LAYOUT(sizeof(DuoOpeningWho) == 8);
DUO_LAYOUT(sizeof(DuoGlyph) == 261);
DUO_LAYOUT(sizeof(DuoTone) == 2 * sizeof(void*));
DUO_LAYOUT(sizeof(DuoPocketTie) == 24);
DUO_LAYOUT(offsetof(DuoPocketTie, hash) == 8);
#undef DUO_LAYOUT

#ifdef __cplusplus
}
#endif

#endif
