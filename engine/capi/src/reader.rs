//! The game data reader's C API: the app's screens read Pokémon (`duo_reader_*`) and the names
//! and tables of battle_data.tsv (`duo_data_*`) through it (engine/reader, docs/GAME_DATA_READER.md).
//!
//! ```c
//! // the game's memory, as the app's emulator thread has it
//! static int ReadRam(void* nds, uint32_t addr, uint8_t* out, uint32_t len) { … memcpy from MainRAM … }
//! DuoGameMemory mem = {nds, ReadRam};
//! DuoMon party[6];
//! int n = duo_reader_party(&mem, party_addr, party);      // the party at a mailbox's pointer
//!
//! duo_data_open("…/build");                                // once: loads, then watches the files
//! char name[64];
//! duo_data_text(DUO_TEXT_SPECIES, party[0].species, name, sizeof name);
//! ```
//!
//! Memory is read only while a `duo_reader_*` call runs, on the caller's thread (the app's
//! emulator thread: the menu-screen rule). The `duo_data_*` functions may be called from any
//! thread: the tables are shared and swapped whole when the file changes.

use std::ffi::{c_char, c_int, c_void};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use duo_engine::affixes::{Affixes, Body, Holder};
use duo_engine::party::Stats;
use duo_ondevice::learnable::LearnData;
use duo_reader::edit;
use duo_reader::growth;
use duo_reader::heap;
use duo_reader::memory::GameMemory;
use duo_reader::mon::{Mon, read_mon};
use duo_reader::save::{self, SaveInRam};
use duo_reader::shared_party;
use duo_reader::store::{Reload, Store};
use duo_reader::tables::Tables;

use super::{arg, to_c};

/// "Read the game's memory", as C hands it over: `read(user, addr, out, len)` fills `out` with
/// `len` bytes at `addr` and returns 1, or returns 0 when they can't be read.
///
/// Rust note: `#[repr(C)]` lays the struct out as C does, so both sides agree on its bytes. An
/// `Option<extern "C" fn …>` is a C function pointer that may be null (None).
#[repr(C)]
pub struct DuoGameMemory {
    pub user: *mut c_void,
    pub read: Option<unsafe extern "C" fn(user: *mut c_void, addr: u32, out: *mut u8, len: u32) -> c_int>,
    /// "Write the game's memory": `write(user, addr, bytes, len)` writes `len` bytes at `addr` and
    /// returns 1, or returns 0 (nothing written) when they can't be. Only the Battle link writes
    /// (duo_link_frame); for readers it may be null.
    pub write:
        Option<unsafe extern "C" fn(user: *mut c_void, addr: u32, bytes: *const u8, len: u32) -> c_int>,
}

impl GameMemory for DuoGameMemory {
    fn read(&self, addr: u32, out: &mut [u8]) -> bool {
        let (Some(read), Ok(len)) = (self.read, u32::try_from(out.len())) else { return false };
        // SAFETY: `out` is a live, writable buffer of `len` bytes, and the C caller promised (the
        // `# Safety` of every function taking a DuoGameMemory) that `read` is safe to call with
        // its own `user` and such a buffer.
        unsafe { read(self.user, addr, out.as_mut_ptr(), len) == 1 }
    }
}

/// One Pokémon as a screen shows it (duo_reader::mon::Mon, in C's terms). Names are the game's
/// text units, 0-ended. Stats, IVs and EVs in the game's order: HP, Atk, Def, Spe, SpA, SpD.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct DuoMon {
    pub pid: u32,
    pub experience: u32,
    pub banked_exp: u32,
    pub status: u32,
    pub species: u16,
    pub item: u16,
    pub ability: u16,
    pub tid: u16,
    pub sid: u16,
    pub ball: u16,
    pub met_place: u16,
    pub egg_place: u16,
    pub hp: u16,
    pub stats: [u16; 6],
    pub moves: [u16; 4],
    pub nickname: [u16; 12],
    pub ot_name: [u16; 9],
    pub form: u8,
    pub nature: u8,
    pub gender: u8,
    pub level: u8,
    pub friendship: u8,
    pub markings: u8,
    pub pokerus: u8,
    pub rarity: u8,
    pub veteran_type: i8,
    pub hidden_ability: u8,
    pub egg: u8,
    pub nicknamed: u8,
    pub shiny: u8,
    pub fateful: u8,
    pub ot_female: u8,
    pub party: u8,
    pub met_level: u8,
    pub ribbons: u8,
    pub met_date: [u8; 3],
    pub egg_date: [u8; 3],
    pub pp: [u8; 4],
    pub pp_ups: [u8; 4],
    pub ivs: [u8; 6],
    pub evs: [u8; 6],
    pub prefix_count: u8,
    pub suffix_count: u8,
    pub prefixes: [u8; 4],
    pub suffixes: [u8; 4],
    /// Each affix's grade, beside its id: 1–3 (a record without one: the affix's `was` grade).
    pub prefix_grades: [u8; 4],
    pub suffix_grades: [u8; 4],
    /// The move Mew taught it (0: it hasn't got that affix).
    pub taught: u16,
}

/// Copies up to `N - 1` units and keeps a 0 after them.
fn units<const N: usize>(from: &[u16]) -> [u16; N] {
    let mut out = [0u16; N];
    for (o, u) in out.iter_mut().zip(from.iter().take(N - 1)) {
        *o = *u;
    }
    out
}

fn ids4(from: &[u8]) -> (u8, [u8; 4]) {
    let mut out = [0u8; 4];
    let n = from.len().min(4);
    out[..n].copy_from_slice(&from[..n]);
    (n as u8, out)
}

impl DuoMon {
    /// Its affixes as the engine's rules take them (prefixes, then suffixes, each with its grade).
    /// `prefix_grades` / `suffix_grades` hold the grade each affix **has** (1–3, never 0: the
    /// reader has already read "none written" as the affix's `was`), while `Affixes.grades` is
    /// the grade **as written**. Passing the one for the other is right here because a grade that
    /// is written reads as itself; it would be wrong to write this set into a record (that would
    /// write a grade out for a Pokémon that has none written), and nothing does.
    fn affixes(&self) -> Affixes {
        let side = |ids: &[u8; 4], grades: &[u8; 4], count: u8| {
            let n = usize::from(count).min(ids.len());
            ids[..n].iter().copied().zip(grades[..n].iter().copied()).collect::<Vec<_>>()
        };
        let mut graded = side(&self.prefixes, &self.prefix_grades, self.prefix_count);
        graded.extend(side(&self.suffixes, &self.suffix_grades, self.suffix_count));
        let (ids, grades) = graded.into_iter().unzip();
        let taught = (self.taught != 0).then_some(self.taught);
        Affixes {
            rarity: self.rarity,
            ids,
            grades,
            veteran_type: u8::try_from(self.veteran_type).ok(),
            taught,
        }
    }

    /// The Pokémon as the affix rules see it (no types: only a roll asks for those).
    fn holder(&self) -> Holder<'static> {
        let &DuoMon { species, form, gender, pid, nature, moves, .. } = self;
        Holder { species, form, gender, pid, nature, moves, ..Default::default() }
    }

    /// Its EVs for the affix rules (`None`: they don't count, [`Affixes::to_battler`]).
    fn affix_evs(&self, evs_count: c_int) -> Option<Stats> {
        let [hp, atk, def, spe, spa, spd] = self.evs.map(u16::from);
        (evs_count != 0).then_some(Stats { hp, atk, def, spe, spa, spd })
    }
}

impl From<&Mon> for DuoMon {
    fn from(m: &Mon) -> DuoMon {
        let (prefix_count, prefixes) = ids4(&m.prefixes);
        let (suffix_count, suffixes) = ids4(&m.suffixes);
        let (_, prefix_grades) = ids4(&m.prefix_grades);
        let (_, suffix_grades) = ids4(&m.suffix_grades);
        DuoMon {
            pid: m.pid,
            experience: m.experience,
            banked_exp: m.banked_exp,
            status: m.status,
            species: m.species,
            item: m.item,
            ability: m.ability,
            tid: m.tid,
            sid: m.sid,
            ball: m.ball,
            met_place: m.met_place,
            egg_place: m.egg_place,
            hp: m.hp,
            stats: m.stats,
            moves: m.moves,
            nickname: units(&m.nickname),
            ot_name: units(&m.ot_name),
            form: m.form,
            nature: m.nature,
            gender: m.gender,
            level: m.level,
            friendship: m.friendship,
            markings: m.markings,
            pokerus: m.pokerus,
            rarity: m.rarity,
            veteran_type: m.veteran_type.map_or(-1, |t| t as i8),
            taught: m.taught.unwrap_or(0),
            hidden_ability: u8::from(m.hidden_ability),
            egg: u8::from(m.egg),
            nicknamed: u8::from(m.nicknamed),
            shiny: u8::from(m.shiny),
            fateful: u8::from(m.fateful),
            ot_female: u8::from(m.ot_female),
            party: u8::from(m.party),
            met_level: m.met_level,
            ribbons: m.ribbons,
            met_date: m.met_date,
            egg_date: m.egg_date,
            pp: m.pp,
            pp_ups: m.pp_ups,
            ivs: m.ivs,
            evs: m.evs,
            prefix_count,
            suffix_count,
            prefixes,
            suffixes,
            prefix_grades,
            suffix_grades,
        }
    }
}

/// A box Pokémon's level and stats from the loaded tables (party ones are left alone).
fn finish(mut m: Mon) -> DuoMon {
    if let Some(t) = tables() {
        growth::fill_box_mon(&mut m, &t);
    }
    DuoMon::from(&m)
}

/// 1 = a Pokémon, 0 = an empty slot (species 0), -1 = not one (doesn't decrypt / not readable).
fn put(found: Option<Mon>, out: *mut DuoMon) -> c_int {
    let Some(m) = found else { return -1 };
    let real = m.is_some();
    // SAFETY: every caller checked `out` isn't null, and its own caller promised it points at
    // a writable DuoMon.
    unsafe { out.write(finish(m)) };
    c_int::from(real)
}

/// Reads one Pokémon record already copied out of memory: 220 bytes (the party form) or 136
/// (the box form). 1 = a Pokémon, 0 = an empty slot, -1 = not a record (too short, or it
/// doesn't decrypt: stale memory).
///
/// # Safety
/// `bytes` points at `len` readable bytes; `out` at a writable DuoMon.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_reader_decode(bytes: *const u8, len: usize, out: *mut DuoMon) -> c_int {
    if bytes.is_null() || out.is_null() {
        return -1;
    }
    // SAFETY: the caller promises `len` readable bytes at `bytes`.
    let raw = unsafe { std::slice::from_raw_parts(bytes, len) };
    put(read_mon(raw), out)
}

/// New EVs (HP, Atk, Def, Spe, SpA, SpD) in a 220-byte party record held by the caller (not the
/// game's memory: the caller writes the bytes back), its stats worked out again from the tables
/// when they know the species (the HP keeps its damage). 1 = done, 0 = not a party record
/// (nothing changed).
///
/// # Safety
/// `bytes` points at `len` writable bytes; `evs` at 6 readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_record_set_evs(bytes: *mut u8, len: usize, evs: *const u8) -> c_int {
    if bytes.is_null() || evs.is_null() {
        return 0;
    }
    // SAFETY: the caller promises `len` writable bytes at `bytes` and 6 readable ones at `evs`.
    let (raw, evs) =
        unsafe { (std::slice::from_raw_parts_mut(bytes, len), std::slice::from_raw_parts(evs, 6)) };
    let mut six = [0u8; 6];
    six.copy_from_slice(evs);
    let t = tables().unwrap_or_default();
    c_int::from(edit::set_evs(raw, six, &t).is_ok())
}

/// A new level (1–100) for a 220-byte party record held by the caller: the EXP at that level's
/// start, the stats worked out again, the HP full. 1 = done, 0 = not a party record or a species
/// the tables don't know (nothing changed).
///
/// # Safety
/// `bytes` points at `len` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_record_set_level(bytes: *mut u8, len: usize, level: u8) -> c_int {
    if bytes.is_null() {
        return 0;
    }
    // SAFETY: the caller promises `len` writable bytes at `bytes`.
    let raw = unsafe { std::slice::from_raw_parts_mut(bytes, len) };
    let Some(t) = tables() else { return 0 };
    c_int::from(edit::set_level(raw, level, &t).is_ok())
}

/// A Pokémon's stats with its affixes' lasting changes in (`duo_engine::affixes::lasting_stats`:
/// the Swift's Speed), at its affixes' grades. `out` = the stats as the battle uses them, `by` = the
/// affix that changes each (0 none). Order: max HP, Attack, Defense, Speed, Sp. Atk, Sp. Def.
/// The Prodigy's are worked out anew from its base stats, so `level`, `nature`, `ivs` and `evs` count too.
/// Returns how many it changes, -1 for a null pointer. `evs_count` not 0: it is the player's own
/// Pokémon, whose EVs make its affixes stronger (`mon`'s `evs`; a screen may change them in its copy
/// to show what more EVs would do). The stats that go in are `mon`'s own.
///
/// # Safety
/// `mon` points at a DuoMon, `out` at 6 writable u16, `by` at 6 writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_mon_affix_stats(
    mon: *const DuoMon,
    evs_count: c_int,
    out: *mut u16,
    by: *mut u8,
) -> c_int {
    // SAFETY: null or a DuoMon, as the caller promises.
    let Some(mon) = (unsafe { mon.as_ref() }) else { return -1 };
    if out.is_null() || by.is_null() {
        return -1;
    }
    let &DuoMon { level, nature, ivs, evs, stats, .. } = mon;
    let body = Body { holder: mon.holder(), level, nature, ivs, evs, stats };
    let with = duo_engine::affixes::lasting_stats(&mon.affixes(), &body, evs_count != 0);
    // SAFETY: the caller promises 6 writable u16 at `out` and 6 writable bytes at `by`.
    unsafe {
        *out.cast::<[u16; 6]>() = with.stats;
        *by.cast::<[u8; 6]>() = with.by;
    }
    with.by.iter().filter(|&&b| b != 0).count() as c_int
}

/// How much of each of a Pokémon's stats its EVs give, from the tables' base stats: what the stat is
/// with them less what it would be without. Order: max HP, Attack, Defense, Speed, Sp. Atk, Sp. Def.
/// 1 = done, 0 = a null pointer, or a species the tables don't know (`out` stays as it was).
///
/// # Safety
/// `mon` points at a DuoMon, `out` at 6 writable u16.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_mon_ev_stats(mon: *const DuoMon, out: *mut u16) -> c_int {
    // SAFETY: null or a DuoMon, as the caller promises.
    let Some(mon) = (unsafe { mon.as_ref() }) else { return 0 };
    let Some(t) = tables() else { return 0 };
    let (Some(sp), false) = (t.species.get(&mon.species), out.is_null()) else { return 0 };
    let with = |evs| growth::stats_for(mon.species, sp.base, mon.ivs, evs, mon.nature, mon.level);
    let (trained, untrained) = (with(mon.evs), with([0; 6]));
    // SAFETY: checked non-null above; the caller promises 6 writable u16.
    unsafe { *out.cast::<[u16; 6]>() = std::array::from_fn(|i| trained[i] - untrained[i]) };
    1
}

/// What each of a Pokémon's affixes does in numbers, for a screen that shows them
/// (`duo_engine::affixes::Strength`; docs/BATTLE_ENGINE.md "Affix grades" → "For the screens"): a
/// JSON array, prefixes first, one object per affix:
/// `{"id": 27, "name": "the Swift II", "detail": "Its Speed is 17.5% higher.", "split": "15% + 2.5%
/// from Speed EVs", "now": "17.5%", "most": "20%", "grade": 2, "grades": 3, "ev_stats": ["spe"],
/// "evs": 126, "numbers": [{"name": "factor", "grade": {"num": 23, "den": 20}, "now": {"num": 47,
/// "den": 40}, "most": {"num": 6, "den": 5}}]}`. `name`, `detail` and `split` are what a screen shows while Shift is held (`split`
/// is empty when no EVs count; the Veteran's keep `%type%` for the screen to fill); its own `now` and
/// `most` are the numbers EVs move in the same words (empty when EVs move none), for the EVs page. An
/// affix that does nothing on this Pokémon now (a Prodigy at its last form) has `text` too: the
/// words in place of the A line's. In
/// `numbers`, `grade` is what the grade alone makes a number, `now` what it is with the EVs counted, `most` with full EVs. `evs_count` as for [`duo_mon_affix_stats`]. Null for a null
/// `mon`. Free with duo_string_free.
///
/// # Safety
/// `mon` is null or points at a DuoMon.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_mon_affix_strengths(mon: *const DuoMon, evs_count: c_int) -> *mut c_char {
    // SAFETY: null or a DuoMon, as the caller promises.
    let Some(mon) = (unsafe { mon.as_ref() }) else { return std::ptr::null_mut() };
    let strengths = mon.affixes().strengths(&mon.holder(), mon.affix_evs(evs_count).as_ref());
    serde_json::to_string(&strengths).map_or(std::ptr::null_mut(), to_c)
}

/// The summary's move swap in a record of either form held by the caller (220 or 136 bytes):
/// moves `a` and `b` (0-3) trade places with their PP and PP Ups. 1 = done, 0 = either place
/// empty or not a record (nothing changed).
///
/// # Safety
/// `bytes` points at `len` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_record_swap_moves(bytes: *mut u8, len: usize, a: c_int, b: c_int) -> c_int {
    let (Ok(a), Ok(b)) = (usize::try_from(a), usize::try_from(b)) else { return 0 };
    if bytes.is_null() {
        return 0;
    }
    // SAFETY: the caller promises `len` writable bytes at `bytes`.
    let raw = unsafe { std::slice::from_raw_parts_mut(bytes, len) };
    c_int::from(edit::swap_moves(raw, a, b).is_ok())
}

/// The Moves screen's anytime swap in a record of either form held by the caller: move `mv`
/// into place `slot` (0-3) with `pp` PP (its full PP from the ROM's move data) and no PP Ups, as
/// the game's `PokeParty_SetMove`. Returns the move that was there (0 = the place was empty), -1 =
/// not done (nothing changed): no move, a place past 3, the move known in another place, or not a
/// record.
///
/// # Safety
/// `bytes` points at `len` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_record_set_move(
    bytes: *mut u8,
    len: usize,
    slot: c_int,
    mv: u16,
    pp: u8,
) -> c_int {
    let Ok(slot) = usize::try_from(slot) else { return -1 };
    if bytes.is_null() {
        return -1;
    }
    // SAFETY: the caller promises `len` writable bytes at `bytes`.
    let raw = unsafe { std::slice::from_raw_parts_mut(bytes, len) };
    edit::set_move(raw, slot, mv, pp).map_or(-1, c_int::from)
}

/// One entry of the Moves screen's "Can learn" list ([`duo_learnable`]).
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct DuoLearnable {
    pub mv: u16,
    /// 0 = its own learnset, else the earlier evolution whose learnset has it
    pub from: u16,
    /// the level it is learned at (0 = on evolving)
    pub level: u8,
}

/// The Moves screen's "Can learn" list (duo_ondevice::learnable): every level-up move a Pokémon of
/// `species` / `form` could have learned by `level`, its earlier evolutions' included, newest
/// first, from the ROM's base data (a/0/1/6), learnsets (a/0/1/8) and evolutions (a/0/1/9) the
/// caller hands over. Writes up to `cap` entries to `out`; returns how many there are in all.
///
/// # Safety
/// Each of `personal`, `learnsets`, `evolutions` points at its `_len` readable bytes (or is null
/// with length 0); `out` at `cap` writable entries (or is null with cap 0).
#[unsafe(no_mangle)]
#[allow(clippy::too_many_arguments)] // (a C interface: three byte buffers with their lengths)
pub unsafe extern "C" fn duo_learnable(
    personal: *const u8,
    personal_len: usize,
    learnsets: *const u8,
    learnsets_len: usize,
    evolutions: *const u8,
    evolutions_len: usize,
    species: u16,
    form: u8,
    level: u8,
    out: *mut DuoLearnable,
    cap: usize,
) -> c_int {
    let slice = |p: *const u8, n: usize| -> &[u8] {
        if p.is_null() || n == 0 {
            &[]
        } else {
            // SAFETY: the caller promises `n` readable bytes at `p` for this call.
            unsafe { std::slice::from_raw_parts(p, n) }
        }
    };
    let data = LearnData::new(
        slice(personal, personal_len),
        slice(learnsets, learnsets_len),
        slice(evolutions, evolutions_len),
    );
    let list = data.learnable(species, form, level);
    if !out.is_null() {
        // SAFETY: the caller promises `cap` writable entries at `out`.
        let dst = unsafe { std::slice::from_raw_parts_mut(out, cap) };
        for (d, l) in dst.iter_mut().zip(&list) {
            *d = DuoLearnable { mv: l.mv, from: l.from, level: l.level };
        }
    }
    c_int::try_from(list.len()).unwrap_or(c_int::MAX)
}

/// Flips marking `mark` (0-5: circle, triangle, square, heart, star, diamond) in a record of
/// either form held by the caller. 1 = on now, 0 = off now, -1 = not a record (nothing changed).
///
/// # Safety
/// `bytes` points at `len` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_record_toggle_marking(bytes: *mut u8, len: usize, mark: u8) -> c_int {
    if bytes.is_null() {
        return -1;
    }
    // SAFETY: the caller promises `len` writable bytes at `bytes`.
    let raw = unsafe { std::slice::from_raw_parts_mut(bytes, len) };
    edit::toggle_marking(raw, mark).map_or(-1, c_int::from)
}

/// The record at `addr` in the game's memory (`party_form` 1 = 220 bytes, 0 = a box's 136):
/// as [`duo_reader_decode`].
///
/// # Safety
/// `mem` points at a DuoGameMemory whose `read` may be called now with its `user`; `out` at a
/// writable DuoMon.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_reader_record(
    mem: *const DuoGameMemory,
    addr: u32,
    party_form: c_int,
    out: *mut DuoMon,
) -> c_int {
    // SAFETY: the caller promises `mem` is null or a valid DuoGameMemory.
    let Some(mem) = (unsafe { mem.as_ref() }) else { return -1 };
    if out.is_null() {
        return -1;
    }
    put(save::read_record(mem, addr, party_form != 0), out)
}

/// The party at `addr` (a mailbox's pointer, or [`duo_reader_save_from_party`]'s): its Pokémon
/// into `out[0..6]`, how many there are, or -1 when `addr` doesn't hold a party. A slot that
/// doesn't decrypt reads as empty (species 0).
///
/// # Safety
/// `mem` as for [`duo_reader_record`]; `out` points at 6 writable DuoMons.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_reader_party(mem: *const DuoGameMemory, addr: u32, out: *mut DuoMon) -> c_int {
    // SAFETY: as in duo_reader_record.
    let Some(mem) = (unsafe { mem.as_ref() }) else { return -1 };
    if out.is_null() {
        return -1;
    }
    let Some(party) = save::read_party(mem, addr) else { return -1 };
    for (k, f) in party.iter().enumerate() {
        // SAFETY: the caller promises 6 DuoMons at `out`; a party has at most 6 (read_party).
        unsafe { out.add(k).write(finish(f.mon.clone())) };
    }
    party.len() as c_int
}

/// The bytes of a full party's records: what [`duo_party_read`]'s `out` holds.
pub const PARTY_RECORDS_BYTES: usize = 6 * duo_reader::mon::PARTY_SIZE;

/// The party of the game whose field's player state is at `player_state`, as co-op sends it
/// ([`duo_reader::shared_party`]): its Pokémon's 220-byte records into `out`, which version of the
/// party that is into `*print` (never 0), how many can fight into `*able` (unless it is null), how
/// many they are, or -1 when it can't be read whole
/// right now (no party there, or it isn't the one the game's own `stamp` is of, the co-op mailbox's
/// `partyStamp`: a Pokémon of it is half open. Ask again next frame).
///
/// # Safety
/// `mem` as for [`duo_reader_record`]; `out` points at [`PARTY_RECORDS_BYTES`] writable bytes,
/// `print` at a writable u32, `able` at a writable int or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_party_read(
    mem: *const DuoGameMemory,
    player_state: u32,
    stamp: u32,
    out: *mut u8,
    print: *mut u32,
    able: *mut c_int,
) -> c_int {
    // SAFETY: as in duo_reader_record.
    let Some(mem) = (unsafe { mem.as_ref() }) else { return -1 };
    if out.is_null() || print.is_null() {
        return -1;
    }
    let Some((records, facts)) = shared_party::read(mem, player_state, stamp) else { return -1 };
    // SAFETY: a party has at most 6 records (shared_party::read), the size the caller promises.
    unsafe {
        std::ptr::copy_nonoverlapping(records.as_ptr(), out, records.len());
        print.write(facts.print);
        if let Some(able) = able.as_mut() {
            *able = facts.able as c_int;
        }
    }
    (records.len() / duo_reader::mon::PARTY_SIZE) as c_int
}

/// Which version of a party `count` 220-byte `records` are ([`duo_party_read`]'s `print`), 0 when
/// they aren't a party's.
///
/// # Safety
/// `records` points at `count` * 220 readable bytes (or `count` is 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_party_print(records: *const u8, count: c_int) -> u32 {
    let Ok(count) = usize::try_from(count) else { return 0 };
    if records.is_null() || count > 6 {
        return 0;
    }
    // SAFETY: the caller promises the bytes.
    let records = unsafe { std::slice::from_raw_parts(records, count * duo_reader::mon::PARTY_SIZE) };
    shared_party::print(records).unwrap_or(0)
}

/// How many of a party's `count` 220-byte `records` can fight (HP left, no Egg), -1 when they aren't
/// a party's.
///
/// # Safety
/// `records` points at `count` * 220 readable bytes (or `count` is 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_party_able(records: *const u8, count: c_int) -> c_int {
    let Ok(count) = usize::try_from(count) else { return -1 };
    if records.is_null() || count > 6 {
        return -1;
    }
    // SAFETY: the caller promises the bytes.
    let records = unsafe { std::slice::from_raw_parts(records, count * duo_reader::mon::PARTY_SIZE) };
    shared_party::able(records).map_or(-1, |n| n as c_int)
}

/// The save's data in RAM, from the party's address in it (0 when that can't be: [`SaveInRam`]).
#[unsafe(no_mangle)]
pub extern "C" fn duo_reader_save_from_party(party_addr: u32) -> u32 {
    SaveInRam::from_party(party_addr).map_or(0, |s| s.base)
}

/// The save's data in RAM found from the field's player state (GameData +0x114; its +0x194
/// points at the party). 0 = not found.
///
/// # Safety
/// `mem` as for [`duo_reader_record`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_reader_save_from_player_state(
    mem: *const DuoGameMemory,
    player_state: u32,
) -> u32 {
    // SAFETY: as in duo_reader_record.
    let Some(mem) = (unsafe { mem.as_ref() }) else { return 0 };
    save::GameData::from_player_state(player_state).and_then(|g| g.save(mem)).map_or(0, |s| s.base)
}

/// The address of box `b` (0–23) slot `k` (0–29)'s record in the save at `save_base`.
#[unsafe(no_mangle)]
pub extern "C" fn duo_reader_box_record(save_base: u32, b: u32, k: u32) -> u32 {
    SaveInRam { base: save_base }.box_record(b, k)
}

/// Box `b`'s 30 Pokémon into `out[0..30]` (empty slots as species 0; levels and stats worked out
/// from the tables). 30, or -1 for a box past 23.
///
/// # Safety
/// `mem` as for [`duo_reader_record`]; `out` points at 30 writable DuoMons.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_reader_box(
    mem: *const DuoGameMemory,
    save_base: u32,
    b: u32,
    out: *mut DuoMon,
) -> c_int {
    // SAFETY: as in duo_reader_record.
    let Some(mem) = (unsafe { mem.as_ref() }) else { return -1 };
    if out.is_null() {
        return -1;
    }
    let Some(slots) = (SaveInRam { base: save_base }).read_box(mem, b) else { return -1 };
    for (k, f) in slots.iter().enumerate() {
        // SAFETY: the caller promises 30 DuoMons at `out`; a box has 30 slots.
        unsafe { out.add(k).write(finish(f.mon.clone())) };
    }
    slots.len() as c_int
}

/// How many badges the save at `save_base` holds (-1 = not readable).
///
/// # Safety
/// `mem` as for [`duo_reader_record`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_reader_badges(mem: *const DuoGameMemory, save_base: u32) -> c_int {
    // SAFETY: as in duo_reader_record.
    let Some(mem) = (unsafe { mem.as_ref() }) else { return -1 };
    (SaveInRam { base: save_base }).badge_count(mem).map_or(-1, |n| n as c_int)
}

/// Has the save's Pokédex `species` as caught? 1 / 0, -1 = not readable.
///
/// # Safety
/// `mem` as for [`duo_reader_record`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_reader_dex_caught(
    mem: *const DuoGameMemory,
    save_base: u32,
    species: u16,
) -> c_int {
    // SAFETY: as in duo_reader_record.
    let Some(mem) = (unsafe { mem.as_ref() }) else { return -1 };
    (SaveInRam { base: save_base }).dex_caught(mem, species).map_or(-1, c_int::from)
}

/// The game's heap blocks in use named `name` ("procsys.c", "btl_setup.c" …): their data
/// addresses into `out[0..cap]`, in memory order; how many there are (more than `cap` = some left
/// out). Reads all of main RAM once.
///
/// # Safety
/// `mem` as for [`duo_reader_record`]; `name` a NUL-terminated string; `out` points at `cap`
/// writable u32s (or is null with `cap` 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_reader_heap_blocks(
    mem: *const DuoGameMemory,
    name: *const c_char,
    out: *mut u32,
    cap: usize,
) -> usize {
    // SAFETY: as in duo_reader_record.
    let Some(mem) = (unsafe { mem.as_ref() }) else { return 0 };
    // SAFETY: the caller promises a NUL-terminated string.
    let Some(name) = (unsafe { arg(name, "name") }) else { return 0 };
    let found = heap::find_blocks(mem, &[name]).remove(name).unwrap_or_default();
    if !out.is_null() {
        for (k, a) in found.iter().take(cap).enumerate() {
            // SAFETY: k < cap, and the caller promises `cap` u32s at `out`.
            unsafe { out.add(k).write(*a) };
        }
    }
    found.len()
}

/// Is `data` the data of a heap block in use named `name`? 1 / 0.
///
/// # Safety
/// `mem` as for [`duo_reader_record`]; `name` a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_reader_heap_block_used(
    mem: *const DuoGameMemory,
    data: u32,
    name: *const c_char,
) -> c_int {
    // SAFETY: as in duo_reader_record.
    let Some(mem) = (unsafe { mem.as_ref() }) else { return 0 };
    // SAFETY: the caller promises a NUL-terminated string.
    let Some(name) = (unsafe { arg(name, "name") }) else { return 0 };
    c_int::from(heap::block_used(mem, data, name))
}

// ---- the tables (battle_data.tsv) ------------------------------------------------------------

/// The one store for the app (every screen shares it).
static STORE: Mutex<Option<Arc<Store>>> = Mutex::new(None);
/// The generations of the stores an earlier `duo_data_open` replaced (each + 1), so that
/// [`duo_data_generation`] keeps moving on when the folder changes and caches notice. Changed
/// only with STORE locked.
static EARLIER: AtomicU32 = AtomicU32::new(0);

fn store() -> Option<Arc<Store>> {
    STORE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

fn tables() -> Option<Arc<Tables>> {
    store().map(|s| s.tables())
}

/// Opens the tables of `dir` (the folder of battle_data.tsv and the icon folders: the app's
/// `build/`) for every screen: reads them now, then a thread checks the files every second and
/// swaps in a changed battle_data.tsv once it reads whole. The same folder again does nothing; a
/// new one replaces the store. 1 = tables loaded, 0 = none yet (no file, or it doesn't read).
///
/// # Safety
/// `dir` is null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_data_open(dir: *const c_char) -> c_int {
    // SAFETY: passed on from our caller's promise.
    let Some(dir) = (unsafe { arg(dir, "dir") }) else { return 0 };
    let mut slot = STORE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if slot.as_ref().is_none_or(|s| s.dir() != std::path::Path::new(dir)) {
        if let Some(old) = slot.as_ref() {
            EARLIER.fetch_add(old.generation() + 1, Ordering::AcqRel);
        }
        let s = Store::open(dir);
        s.watch(Duration::from_secs(1));
        *slot = Some(s);
    }
    slot.as_ref().map_or(0, |s| c_int::from(s.generation() > 0))
}

/// Moves on each time new tables or icons are swapped in, or another folder is opened (0 =
/// nothing loaded yet). The app's caches (icons, sprite credits) start again when it changes.
#[unsafe(no_mangle)]
pub extern "C" fn duo_data_generation() -> u32 {
    // both read under STORE's lock, which `duo_data_open` holds while it moves EARLIER on and
    // swaps the store: read apart, an open in between could pair the old EARLIER with the new
    // store and the number would go back
    let slot = STORE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    EARLIER.load(Ordering::Acquire) + slot.as_ref().map_or(0, |s| s.generation())
}

/// Reads battle_data.tsv again now, changed or not (the test windows' `reload_data`): 1 = new
/// tables in, 0 = nothing to read (no store / no file), -1 = it doesn't read (the old tables stay;
/// [`duo_data_last_error`] says why).
#[unsafe(no_mangle)]
pub extern "C" fn duo_data_reload_now() -> c_int {
    match store().map(|s| s.reload(true)) {
        Some(Reload::Swapped(_)) => 1,
        Some(Reload::Refused(_)) => -1,
        _ => 0,
    }
}

/// Why the last changed battle_data.tsv was refused, or null. Free with [`super::duo_string_free`].
#[unsafe(no_mangle)]
pub extern "C" fn duo_data_last_error() -> *mut c_char {
    store().and_then(|s| s.last_error()).map_or(std::ptr::null_mut(), to_c)
}

/// The texts [`duo_data_text`] gives, by kind (`id` is the number named).
pub const TEXT_SPECIES: c_int = 1;
pub const TEXT_MOVE: c_int = 2;
pub const TEXT_MOVE_DESCRIPTION: c_int = 3;
/// "status", "physical", "special".
pub const TEXT_MOVE_CATEGORY: c_int = 4;
pub const TEXT_MOVE_TARGET: c_int = 5;
pub const TEXT_ITEM: c_int = 6;
pub const TEXT_ITEM_DESCRIPTION: c_int = 7;
pub const TEXT_ABILITY: c_int = 8;
pub const TEXT_TYPE: c_int = 9;
/// Q lines: a place name by its number.
pub const TEXT_PLACE: c_int = 10;
/// Z lines: a zone's place name.
pub const TEXT_ZONE_PLACE: c_int = 11;
pub const TEXT_TRAINER_CLASS: c_int = 12;
pub const TEXT_TRAINER_NAME: c_int = 13;
pub const TEXT_AFFIX_NAME: c_int = 14;
pub const TEXT_AFFIX_TEXT: c_int = 15;
/// "prefix" / "suffix".
pub const TEXT_AFFIX_KIND: c_int = 16;
pub const TEXT_AFFIX_WEIGHT: c_int = 17;
/// F lines, by index: a test form's label.
pub const TEXT_TEST_FORM: c_int = 18;
/// P lines, by index: "front", "back", "both".
pub const TEXT_TEST_PICTURE_SIDE: c_int = 19;
/// V lines, by index (`duo_data_count(DUO_LIST_CREDITS)`): each column.
pub const TEXT_CREDIT_SIDE: c_int = 20;
pub const TEXT_CREDIT_KIND: c_int = 21;
pub const TEXT_CREDIT_ARTISTS: c_int = 22;
pub const TEXT_CREDIT_ANIMATORS: c_int = 23;
pub const TEXT_CREDIT_SHINY: c_int = 24;
pub const TEXT_CREDIT_CONFIDENCE: c_int = 25;
pub const TEXT_CREDIT_REVIEWERS: c_int = 26;
pub const TEXT_CREDIT_EARLIER: c_int = 27;
pub const TEXT_CREDIT_FORM_NAME: c_int = 28;
/// The line under an affix's name; most have none.
pub const TEXT_AFFIX_SUBTITLE: c_int = 29;

fn text_of(t: &Tables, kind: c_int, id: i32) -> Option<String> {
    let idx = usize::try_from(id).ok();
    let u16_id = u16::try_from(id).ok();
    let credit = || idx.and_then(|i| t.credits.get(i));
    Some(match kind {
        TEXT_SPECIES => t.species.get(&u16_id?)?.name.clone(),
        TEXT_MOVE => t.moves.get(&u16_id?)?.name.clone(),
        TEXT_MOVE_DESCRIPTION => t.moves.get(&u16_id?)?.description.clone(),
        TEXT_MOVE_CATEGORY => t.moves.get(&u16_id?)?.category.clone(),
        TEXT_MOVE_TARGET => t.moves.get(&u16_id?)?.target.clone(),
        TEXT_ITEM => t.items.get(&u16_id?)?.name.clone(),
        TEXT_ITEM_DESCRIPTION => t.items.get(&u16_id?)?.description.clone(),
        TEXT_ABILITY => t.abilities.get(&u16_id?)?.clone(),
        TEXT_TYPE => t.types.get(&u8::try_from(id).ok()?)?.clone(),
        TEXT_PLACE => t.places.get(&u16_id?)?.clone(),
        TEXT_ZONE_PLACE => t.zones.get(&u16_id?)?.place.clone(),
        TEXT_TRAINER_CLASS => t.trainers.get(&u32::try_from(id).ok()?)?.class.clone(),
        TEXT_TRAINER_NAME => t.trainers.get(&u32::try_from(id).ok()?)?.name.clone(),
        TEXT_AFFIX_NAME => t.affixes.get(&u8::try_from(id).ok()?)?.name.clone(),
        TEXT_AFFIX_TEXT => t.affixes.get(&u8::try_from(id).ok()?)?.text.clone(),
        TEXT_AFFIX_SUBTITLE => t.affixes.get(&u8::try_from(id).ok()?)?.subtitle.clone(),
        TEXT_AFFIX_KIND => t.affixes.get(&u8::try_from(id).ok()?)?.kind.clone(),
        TEXT_AFFIX_WEIGHT => t.affixes.get(&u8::try_from(id).ok()?)?.weight.clone(),
        TEXT_TEST_FORM => t.test_forms.get(idx?)?.label.clone(),
        TEXT_TEST_PICTURE_SIDE => t.test_pictures.get(idx?)?.side.clone(),
        TEXT_CREDIT_SIDE => credit()?.side.clone(),
        TEXT_CREDIT_KIND => credit()?.kind.clone(),
        TEXT_CREDIT_ARTISTS => credit()?.artists.clone(),
        TEXT_CREDIT_ANIMATORS => credit()?.animators.clone(),
        TEXT_CREDIT_SHINY => credit()?.shiny_colours.clone(),
        TEXT_CREDIT_CONFIDENCE => credit()?.confidence.clone(),
        TEXT_CREDIT_REVIEWERS => credit()?.reviewers.clone(),
        TEXT_CREDIT_EARLIER => credit()?.earlier.clone(),
        TEXT_CREDIT_FORM_NAME => credit()?.form_name.clone(),
        _ => return None,
    })
}

/// A text from the tables, UTF-8, into `buf[0..cap]` (always 0-ended when `cap` > 0, cut short
/// when it doesn't fit). Returns its whole length in bytes without the 0 (call again with a
/// bigger buffer when that is ≥ `cap`); 0 = none (or empty). Kinds: `DUO_TEXT_*`.
///
/// # Safety
/// `buf` points at `cap` writable bytes (or is null with `cap` 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_data_text(kind: c_int, id: i32, buf: *mut c_char, cap: usize) -> usize {
    let text = tables().and_then(|t| text_of(&t, kind, id)).unwrap_or_default();
    if !buf.is_null() && cap > 0 {
        // (cut at a character's start, so the C side never gets half a character)
        let mut n = text.len().min(cap - 1);
        while !text.is_char_boundary(n) {
            n -= 1;
        }
        // SAFETY: n < cap, and the caller promises `cap` writable bytes at `buf`.
        unsafe {
            std::ptr::copy_nonoverlapping(text.as_ptr(), buf.cast::<u8>(), n);
            buf.add(n).write(0);
        }
    }
    text.len()
}

/// A move's numbers (M lines). `kind` is its type.
#[repr(C)]
#[derive(Default)]
pub struct DuoMoveFacts {
    pub kind: u8,
    /// 0 status, 1 physical, 2 special (the text: DUO_TEXT_MOVE_CATEGORY).
    pub category: u8,
    pub pp: u8,
    pub priority: i8,
    pub power: u16,
    /// 101 = never misses.
    pub accuracy: u16,
}

/// 1 = the move is in the tables (`out` filled), 0 = not.
///
/// # Safety
/// `out` points at a writable DuoMoveFacts.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_data_move(id: u16, out: *mut DuoMoveFacts) -> c_int {
    let Some(t) = tables() else { return 0 };
    let (Some(m), false) = (t.moves.get(&id), out.is_null()) else { return 0 };
    let category = match m.category.as_str() {
        "physical" => 1,
        "special" => 2,
        _ => 0,
    };
    let facts = DuoMoveFacts {
        kind: m.kind,
        category,
        pp: m.pp,
        priority: m.priority,
        power: m.power,
        accuracy: m.accuracy,
    };
    // SAFETY: checked non-null above; the caller promises it is writable.
    unsafe { out.write(facts) };
    1
}

/// A species' numbers (Y, B, W lines).
#[repr(C)]
#[derive(Default)]
pub struct DuoSpeciesFacts {
    pub types: [u8; 2],
    /// HP, Atk, Def, Spe, SpA, SpD.
    pub base: [u8; 6],
    pub growth: u8,
}

/// 1 = the species is in the tables (`out` filled), 0 = not.
///
/// # Safety
/// `out` points at a writable DuoSpeciesFacts.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_data_species(id: u16, out: *mut DuoSpeciesFacts) -> c_int {
    let Some(t) = tables() else { return 0 };
    let (Some(s), false) = (t.species.get(&id), out.is_null()) else { return 0 };
    // SAFETY: checked non-null above; the caller promises it is writable.
    unsafe { out.write(DuoSpeciesFacts { types: s.types, base: s.base, growth: s.growth }) };
    1
}

/// EXP at the start of `level` by the species' growth rate (W lines; a species the tables don't
/// know counts as medium fast, the game's rate 0). The summary's EXP bar.
#[unsafe(no_mangle)]
pub extern "C" fn duo_data_level_exp(species: u16, level: u8) -> u32 {
    let rate = tables().and_then(|t| t.species.get(&species).map(|s| s.growth)).unwrap_or(0);
    growth::exp_for_level(rate, level)
}

/// An item's numbers (I lines).
#[repr(C)]
#[derive(Default)]
pub struct DuoItemFacts {
    pub price: u32,
    pub pockets: u32,
}

/// 1 = the item is in the tables (`out` filled), 0 = not.
///
/// # Safety
/// `out` points at a writable DuoItemFacts.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_data_item(id: u16, out: *mut DuoItemFacts) -> c_int {
    let Some(t) = tables() else { return 0 };
    let (Some(i), false) = (t.items.get(&id), out.is_null()) else { return 0 };
    // SAFETY: checked non-null above; the caller promises it is writable.
    unsafe { out.write(DuoItemFacts { price: i.price, pockets: i.pockets }) };
    1
}

/// The last species number (H line: src/species.json `count`), 0 = not known. The battle panel's
/// record check and the Test battles list go by it.
#[unsafe(no_mangle)]
pub extern "C" fn duo_data_species_count() -> u32 {
    tables().map_or(0, |t| u32::from(t.species_count))
}

/// The last move with data in the game (H line: a/0/2/1's last entry), 0 = not known.
#[unsafe(no_mangle)]
pub extern "C" fn duo_data_last_move() -> u32 {
    tables().map_or(0, |t| u32::from(t.last_move))
}

/// How a move of type `attacker` hits the single type `defender`: 0 no effect, 2 half, 4 normal,
/// 8 double (4 when unknown; C lines).
#[unsafe(no_mangle)]
pub extern "C" fn duo_data_effectiveness(attacker: u8, defender: u8) -> c_int {
    tables().map_or(4, |t| c_int::from(t.effectiveness(attacker, defender)))
}

/// The level cap with `badges` badges (L lines), 0 = not known. `leader` (may be null) gets the
/// trainer id of the leader who sets it.
///
/// # Safety
/// `leader` is null or points at a writable u32.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_data_level_cap(badges: u8, leader: *mut u32) -> c_int {
    let Some(t) = tables() else { return 0 };
    let Some(l) = t.level_caps.iter().find(|l| l.badges == badges) else { return 0 };
    if !leader.is_null() {
        // SAFETY: checked non-null; the caller promises it is writable.
        unsafe { leader.write(l.leader) };
    }
    c_int::from(l.cap)
}

/// What a Mega Stone turns its species into (G lines): 1 and `species` / `form` filled, or 0.
///
/// # Safety
/// `species` and `form` point at writable numbers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_data_mega(item: u16, species: *mut u16, form: *mut u8) -> c_int {
    let Some((sp, f)) = tables().and_then(|t| t.mega_for(item)) else { return 0 };
    if species.is_null() || form.is_null() {
        return 0;
    }
    // SAFETY: checked non-null; the caller promises both are writable.
    unsafe {
        species.write(sp);
        form.write(f);
    }
    1
}

/// A zone's wild encounter file (Z lines): the file, -1 = none, -2 = the zone isn't known.
#[unsafe(no_mangle)]
pub extern "C" fn duo_data_zone_encounters(zone: u16) -> c_int {
    let Some(t) = tables() else { return -2 };
    t.zones.get(&zone).map_or(-2, |z| z.encounters.map_or(-1, c_int::from))
}

/// The encounter methods in E lines, by [`DuoEncounter::method`] (tools/data/encounters.py GROUPS).
pub const ENCOUNTER_METHODS: [&str; 7] =
    ["grass", "dark_grass", "rustling_grass", "surf", "surf_ripples", "fishing", "fishing_ripples"];

/// One wild encounter (E lines).
#[repr(C)]
#[derive(Default, Clone, Copy)]
pub struct DuoEncounter {
    pub species: u16,
    /// 0 grass, 1 dark grass, 2 rustling grass, 3 surf, 4 surf ripples, 5 fishing, 6 fishing
    /// ripples, 255 another.
    pub method: u8,
    pub season: u8,
    pub min_level: u8,
    pub max_level: u8,
    pub chance: u8,
}

/// Encounter file `file`'s lines into `out[0..cap]`, in the file's order; how many it has.
///
/// # Safety
/// `out` points at `cap` writable DuoEncounters (or is null with `cap` 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_data_encounters(file: u16, out: *mut DuoEncounter, cap: usize) -> usize {
    let Some(t) = tables() else { return 0 };
    let Some(list) = t.encounters.get(&file) else { return 0 };
    if !out.is_null() {
        for (k, e) in list.iter().take(cap).enumerate() {
            let method = ENCOUNTER_METHODS.iter().position(|m| *m == e.method).map_or(255, |k| k as u8);
            let d = DuoEncounter {
                species: e.species,
                method,
                season: e.season,
                min_level: e.min_level,
                max_level: e.max_level,
                chance: e.chance,
            };
            // SAFETY: k < cap, and the caller promises `cap` writable DuoEncounters.
            unsafe { out.add(k).write(d) };
        }
    }
    list.len()
}

/// The lists [`duo_data_count`] / [`duo_data_list`] give.
pub const LIST_ZONE_TRAINERS: c_int = 1;
pub const LIST_AFFIXES: c_int = 2;
pub const LIST_ZONES: c_int = 3;
pub const LIST_CREDITS: c_int = 4;
pub const LIST_TEST_FORMS: c_int = 5;
pub const LIST_TEST_PICTURES: c_int = 6;
pub const LIST_SPRITES: c_int = 7;
pub const LIST_TRAINERS: c_int = 8;
pub const LIST_ENCOUNTER_FILES: c_int = 9;
pub const LIST_MEGAS: c_int = 10;
pub const LIST_ITEMS: c_int = 11;

/// The numbers of a list, flattened (each entry `per` numbers: see [`duo_data_list`]).
fn list_of(t: &Tables, list: c_int, key: i32) -> (usize, Vec<i64>) {
    match list {
        // R lines: zone `key`'s trainer ids
        LIST_ZONE_TRAINERS => {
            let ids = u16::try_from(key).ok().and_then(|z| t.zone_trainers.get(&z));
            (1, ids.into_iter().flatten().map(|&i| i64::from(i)).collect())
        }
        // A lines: every affix id
        LIST_AFFIXES => (1, t.affixes.keys().map(|&i| i64::from(i)).collect()),
        // Z lines: zone, encounter file (-1 none)
        LIST_ZONES => (
            2,
            t.zones.iter().flat_map(|(&z, v)| [i64::from(z), v.encounters.map_or(-1, i64::from)]).collect(),
        ),
        // V lines: species, form
        LIST_CREDITS => {
            (2, t.credits.iter().flat_map(|c| [i64::from(c.species), i64::from(c.form)]).collect())
        }
        // F lines: species, form
        LIST_TEST_FORMS => {
            (2, t.test_forms.iter().flat_map(|f| [i64::from(f.species), i64::from(f.form)]).collect())
        }
        // P lines: species, form
        LIST_TEST_PICTURES => {
            (2, t.test_pictures.iter().flat_map(|p| [i64::from(p.species), i64::from(p.form)]).collect())
        }
        // X lines: species, form, base entry, palette, shiny palette
        LIST_SPRITES => (
            5,
            t.sprites
                .iter()
                .flat_map(|s| {
                    [
                        i64::from(s.species),
                        i64::from(s.form),
                        i64::from(s.base),
                        i64::from(s.palette),
                        i64::from(s.shiny_palette),
                    ]
                })
                .collect(),
        ),
        // N lines: every trainer id
        LIST_TRAINERS => (1, t.trainers.keys().map(|&i| i64::from(i)).collect()),
        // every encounter file with E lines
        LIST_ENCOUNTER_FILES => (1, t.encounters.keys().map(|&i| i64::from(i)).collect()),
        // G lines: Mega Stone (item), species, Mega form
        LIST_MEGAS => (
            3,
            t.megas
                .iter()
                .flat_map(|m| [i64::from(m.item), i64::from(m.species), i64::from(m.form)])
                .collect(),
        ),
        // I lines: every item id
        LIST_ITEMS => (1, t.items.keys().map(|&i| i64::from(i)).collect()),
        _ => (1, Vec::new()),
    }
}

/// How many entries a list has (`DUO_LIST_*`; `key` = the zone for DUO_LIST_ZONE_TRAINERS).
#[unsafe(no_mangle)]
pub extern "C" fn duo_data_count(list: c_int, key: i32) -> usize {
    tables().map_or(0, |t| {
        let (per, v) = list_of(&t, list, key);
        v.len() / per
    })
}

/// A list's numbers into `out[0..cap]` (entries one after another, each `DUO_LIST_*`'s numbers:
/// zone trainers, affixes, trainers, encounter files, items 1; zones (zone, file), credits / test
/// forms / test pictures (species, form) 2; Megas (item, species, form) 3; sprites (species, form,
/// base, palette, shiny palette) 5).
/// Returns how many numbers there are in all.
///
/// # Safety
/// `out` points at `cap` writable i32s (or is null with `cap` 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_data_list(list: c_int, key: i32, out: *mut i32, cap: usize) -> usize {
    let Some(t) = tables() else { return 0 };
    let (_, v) = list_of(&t, list, key);
    if !out.is_null() {
        for (k, n) in v.iter().take(cap).enumerate() {
            // SAFETY: k < cap, and the caller promises `cap` writable i32s.
            unsafe { out.add(k).write(i32::try_from(*n).unwrap_or(-1)) };
        }
    }
    v.len()
}
