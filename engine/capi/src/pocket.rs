//! The Pocket Dimension's store file for C: `duo_pocket_*` (engine/pocket-keep's `Keeper`,
//! docs/POCKET_DIMENSION.md "Built: the store's own file").
//!
//! The app keeps one `DuoPocket` per running game, opened with the slot's save, and passes
//! everything about the files through here: no file name or file rule lives in the app.
//!
//! ```c
//! DuoPocket* p = duo_pocket_open(sav_path, sav_bytes, sav_len);   // never NULL for a good path
//! char* info = duo_pocket_info(p);              // JSON: where the store came from, its numbers
//! DuoPocketTie tie;
//! duo_pocket_commit(p, trainer, &tie, write_sav, user);  // the game is saving: the app's
//!                                               // .sav written out (L2), the file, then the
//!                                               // tie goes into record 3 (piece 2b-1)
//! duo_pocket_import(p, from_path, bytes, len);  // a save imported into this slot
//! DuoPocket* q = duo_pocket_open_copy(sav, origin, bytes, len);  // a save started as a copy
//! duo_pocket_free(p);
//! duo_pocket_rename_save(from, to);             // a save renamed with its store (a delete)
//! uint32_t what = duo_pocket_frame(p, &mem, &in); // once a frame: the game's IRONPOCK mailbox
//!                                               // (deposits, the save gate: pocket_link); a
//!                                               // save ask's commit calls in.write_sav
//! duo_pocket_forget_game(p);                    // a save state was loaded
//! duo_pocket_link_test(p, serve, room_cap);     // test switches (the control port, dev apps)
//! ```
//!
//! A `DuoPocket` isn't used from two threads at once: the app calls it from the emulator's
//! thread only.

use std::ffi::{c_char, c_int, c_void};
use std::path::Path;
use std::ptr;
use std::sync::OnceLock;

use duo_engine_host::pocket_dex::GameDex;
use duo_pocket::{Catalog, Context, Thing};
use duo_pocket_keep::{Agreement, Keeper, SaveFiles, Source, TIE_BYTES, Tie};
use serde::Serialize;

use crate::pocket_limits::{self, LimitsInfo};
use crate::pocket_link::PocketLink;
use crate::reader::DuoGameMemory;
use crate::{DuoEngine, arg, set_error, to_c};

/// One save's store as C sees it (an opaque pointer): the keeper, and the Pocket link that
/// answers the game's mailbox for it.
pub struct DuoPocket {
    pub(crate) keeper: Keeper,
    pub(crate) link: PocketLink,
    /// The badges a test window set ([`duo_pocket_test_badges`]; `None`: the game's).
    test_badges: Option<u8>,
}

impl DuoPocket {
    fn new(keeper: Keeper) -> *mut DuoPocket {
        Box::into_raw(Box::new(DuoPocket::with(keeper, PocketLink::new(new_token()))))
    }

    /// A handle on `keeper` and `link`, no test switch set.
    pub(crate) fn with(keeper: Keeper, link: PocketLink) -> DuoPocket {
        DuoPocket { keeper, link, test_badges: None }
    }

    /// The player's limits for the rules (piece 5): the level cap, badges and setting the game
    /// last published (the link keeps them), or a test window's badges over them
    /// ([`pocket_limits::limits`]: nothing said yet = not known, so the island waits).
    pub(crate) fn limits(&self) -> duo_pocket::Limits {
        self.limits_from().rules
    }

    /// [`limits`](Self::limits) and where they came from (`duo_pocket_info`'s `limits`).
    fn limits_from(&self) -> pocket_limits::PlayerLimits {
        pocket_limits::limits(self.link.game_limits(), self.test_badges)
    }
}

/// A token for a new Pocket link (`served`): different for each handle and each run, never 0.
fn new_token() -> u32 {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    (nanos ^ COUNT.fetch_add(0x9E37_79B9, Ordering::Relaxed)).max(1)
}

/// The tie the game writes into record 3 of our save block: the record's 24 bytes as they are
/// (engine/pocket-keep/src/tie.rs).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DuoPocketTie {
    pub generation: u32,
    pub pokemon: u32,
    pub hash: [u8; 16],
}

// The record and the struct are the same bytes (the game copies one into the other).
const _: () = assert!(std::mem::size_of::<DuoPocketTie>() == TIE_BYTES);

impl From<Tie> for DuoPocketTie {
    fn from(t: Tie) -> Self {
        DuoPocketTie { generation: t.generation, pokemon: t.pokemon, hash: t.hash }
    }
}

/// `duo_pocket_info`'s JSON (keys pinned by tests/pocket.rs).
#[derive(Serialize)]
pub struct PocketInfo {
    /// "pocket" / "backup" / "new"
    pub from: &'static str,
    /// What the save said: "matched" / "mismatch" / "no_record" / "no_game"
    pub save: &'static str,
    pub files: Files,
    /// Copies made aside at the open: [{copy, of}]
    pub kept: Vec<Kept>,
    pub problems: Vec<String>,
    /// Why nothing is written (null = writes go ahead)
    pub refused: Option<String>,
    /// What the player should hear about, for piece 4's notices: "loaded_backup", "set_aside",
    /// "store_missing", "newer_file", "not_writable", "store_not_brought" (pocket-keep's `Notice`)
    pub notices: Vec<&'static str>,
    pub generation: u32,
    pub trainer: u32,
    pub pokemon: usize,
    pub places: usize,
    pub decorations: usize,
    pub island: bool,
    /// The player's Materials (4c-3b: the pouch until then; the player's, island or not), by
    /// name.
    pub materials: std::collections::BTreeMap<String, u32>,
    /// The island's land (Pocket piece 4c-1; null before the Pocket Key): tiles cleared, tiles
    /// being cleared, the pouch ({material: count} by the catalog's names), the machines and
    /// routes placed (piece 4c-2: duo_pocket_factory says them in full).
    pub land: Option<LandInfo>,
    /// What the island's rules count now (piece 5): {level_cap, badges, ev_ceiling, from: "game"
    /// / "test" / "none"}.
    pub limits: LimitsInfo,
    /// How the last commit's write-out of the save memory to the `.sav` went: "written", or why
    /// not ("not written: ..."); null before the first commit or after a refused one (pocket-keep `Keeper::written_out`)
    pub written_out: Option<String>,
}

#[derive(Serialize)]
pub struct Files {
    pub sav: String,
    pub pocket: String,
    pub backup: String,
}

impl From<&SaveFiles> for Files {
    fn from(f: &SaveFiles) -> Files {
        let s = |p: &Path| p.to_string_lossy().into_owned();
        Files { sav: s(&f.sav), pocket: s(&f.pocket), backup: s(&f.backup) }
    }
}

#[derive(Serialize)]
pub struct Kept {
    pub copy: String,
    pub of: String,
}

impl PocketInfo {
    pub fn of(k: &Keeper, limits: LimitsInfo) -> PocketInfo {
        let o = k.opened();
        let p = k.pocket();
        PocketInfo {
            from: match o.from {
                Source::Pocket => "pocket",
                Source::Backup => "backup",
                Source::New => "new",
            },
            save: match o.agreement {
                Agreement::Matched => "matched",
                Agreement::Mismatch => "mismatch",
                Agreement::NoRecord => "no_record",
                Agreement::NoGame => "no_game",
            },
            files: k.files().into(),
            kept: o
                .kept
                .iter()
                .map(|k| Kept {
                    copy: k.copy.to_string_lossy().into_owned(),
                    of: k.of.to_string_lossy().into_owned(),
                })
                .collect(),
            problems: o.problems.clone(),
            refused: o.refused.clone(),
            notices: o.notices.iter().map(|n| n.key()).collect(),
            generation: p.generation,
            trainer: p.trainer,
            pokemon: p.store().members().len(),
            places: p.store().places().len(),
            decorations: p.decorations().len(),
            written_out: k.written_out().map(|w| match w {
                Ok(()) => "written".to_string(),
                Err(why) => format!("not written: {why}"),
            }),
            limits,
            island: p.island().is_some(),
            materials: p
                .materials()
                .all()
                .iter()
                .map(|(&m, &n)| (thing_word(Thing::Material(m)), u32::from(n)))
                .collect(),
            land: p.island().map(|island| LandInfo {
                cleared: island.cleared().count(&island_land(island)),
                clearing: island.clearing().len(),
                machines: island.machines().len(),
                routes: island.routes().len(),
                crates: island.crates().all().into_iter().map(|(t, n)| (thing_word(t), n)).collect(),
                picks: island.picks().len(),
            }),
        }
    }
}

/// [`PocketInfo::land`].
#[derive(Serialize)]
pub struct LandInfo {
    pub cleared: u32,
    pub clearing: usize,
    pub machines: usize,
    pub routes: usize,
    /// What the Crates hold, all together (4c-3b): a material by its name, an item as
    /// `item <id>` (the game's text names it).
    pub crates: std::collections::BTreeMap<String, u32>,
    /// Plants being picked now.
    pub picks: usize,
}

/// A thing as the info's tests read it: a material's name, an item's `item <id>`.
fn thing_word(t: Thing) -> String {
    match (t, catalog().thing_name(t)) {
        (_, Some(name)) => name.to_string(),
        (Thing::Material(m), None) => format!("material {m}"),
        (Thing::Item(i), None) => format!("item {i}"),
    }
}

/// `len` bytes at `bytes` as a slice; None for a null pointer (read the file instead).
///
/// # Safety
/// `bytes` is null or points at `len` readable bytes that stay valid during the call.
unsafe fn bytes_arg<'a>(bytes: *const u8, len: usize) -> Option<&'a [u8]> {
    // SAFETY: not null, and the caller promises `len` readable bytes.
    (!bytes.is_null()).then(|| unsafe { std::slice::from_raw_parts(bytes, len) })
}

/// Opens the store of the save at `sav` (the slot's save path, as the emulator writes it).
/// `sav_bytes` / `len` = the save as the emulator holds it; NULL reads the file. Never fails for
/// a good path (`duo_pocket_info` says what was found); NULL only for a bad argument.
///
/// # Safety
/// `sav` is null or a NUL-terminated string; `sav_bytes` is null or `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_open(
    sav: *const c_char,
    sav_bytes: *const u8,
    len: usize,
) -> *mut DuoPocket {
    // SAFETY: passed on from our caller's promise.
    let Some(sav) = (unsafe { arg(sav, "sav") }) else { return ptr::null_mut() };
    // SAFETY: passed on from our caller's promise.
    let bytes = unsafe { bytes_arg(sav_bytes, len) };
    DuoPocket::new(Keeper::open(Path::new(sav), bytes))
}

/// The save at `sav` starts as a copy of the save at `origin` (a second window with no save of
/// its own starting from the first window's): `origin`'s store comes along under `sav`'s names
/// (the files there kept aside first), then it is opened with `sav_bytes` / `len` (the copied
/// save as the emulator holds it). Never fails for good arguments (a store that didn't come is
/// in `duo_pocket_info`'s problems and notices); NULL for a bad argument (`sav_bytes` NULL too:
/// unlike `duo_pocket_open`, the copied save's bytes must be given).
///
/// # Safety
/// `sav` and `origin` are null or NUL-terminated strings; `sav_bytes` is null or `len` readable
/// bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_open_copy(
    sav: *const c_char,
    origin: *const c_char,
    sav_bytes: *const u8,
    len: usize,
) -> *mut DuoPocket {
    // SAFETY: passed on from our caller's promise.
    let (Some(sav), Some(origin)) = (unsafe { arg(sav, "sav") }, unsafe { arg(origin, "origin") }) else {
        return ptr::null_mut();
    };
    // SAFETY: passed on from our caller's promise.
    let Some(bytes) = (unsafe { bytes_arg(sav_bytes, len) }) else {
        // (no bytes would read as "no game" and set the store just brought aside again)
        set_error("sav_bytes is null: the copied save's bytes are needed");
        return ptr::null_mut();
    };
    DuoPocket::new(Keeper::open_copy(Path::new(sav), Path::new(origin), bytes))
}

/// What the store holds and where it came from, as JSON ([`PocketInfo`]); NULL for a null
/// handle. Free with `duo_string_free`.
///
/// # Safety
/// `pocket` is null or from `duo_pocket_open`, not yet freed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_info(pocket: *const DuoPocket) -> *mut c_char {
    // SAFETY: the caller promises a live handle or null.
    let Some(p) = (unsafe { pocket.as_ref() }) else {
        set_error("pocket is null");
        return ptr::null_mut();
    };
    match serde_json::to_string(&PocketInfo::of(&p.keeper, LimitsInfo::of(p.limits_from()))) {
        Ok(json) => to_c(json),
        Err(e) => {
            set_error(e);
            ptr::null_mut()
        }
    }
}

/// The app's "write the save memory to the `.sav` now" (`DuoPocketFrame::write_sav`,
/// `duo_pocket_commit`'s): returns 1 once the disk's `.sav` holds the save memory, 0 when it
/// couldn't.
pub type WriteSav = Option<unsafe extern "C" fn(user: *mut c_void) -> c_int>;

/// `write_sav` as the keeper's write-out (pocket-keep `WriteOut`; null: the app can't).
///
/// # Safety
/// `write_sav` is null or may be called with `user` for as long as the closure lives: build it
/// inside the `duo_pocket_*` call whose caller promised that, and drop it there.
unsafe fn app_write_out(write_sav: WriteSav, user: *mut c_void) -> impl FnMut() -> Result<(), String> {
    move || match write_sav {
        // SAFETY: this function's promise: the closure lives only inside the call.
        Some(f) if unsafe { f(user) } == 1 => Ok(()),
        Some(_) => Err("the app couldn't write it".into()),
        None => Err("the app can't write it".into()),
    }
}

/// The game is saving: has the app write its save memory to the `.sav` (`write_sav(user)`,
/// null: it can't), then writes the store as its next generation for the game `trainer` (its
/// trainer + secret ID, save +0x19414), crash-safe, and fills `out` with the tie for record 3.
/// 0 = written; -1 = not (`duo_last_error`; the old file stays, `out` untouched). A failed
/// write-out doesn't stop it (`duo_pocket_info`'s `written_out` says how it went).
///
/// # Safety
/// `pocket` is null or a live handle; `out` is null or points at a writable `DuoPocketTie`;
/// `write_sav` is null or may be called now with `user`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_commit(
    pocket: *mut DuoPocket,
    trainer: u32,
    out: *mut DuoPocketTie,
    write_sav: WriteSav,
    user: *mut c_void,
) -> c_int {
    // SAFETY: the caller promises a live handle or null, not used elsewhere during the call.
    let Some(p) = (unsafe { pocket.as_mut() }) else {
        set_error("pocket is null");
        return -1;
    };
    // SAFETY: the caller's promise for `write_sav` covers this call, and the closure ends with it.
    let mut write_out = unsafe { app_write_out(write_sav, user) };
    match p.keeper.commit(trainer, &mut write_out) {
        Ok(tie) => {
            if !out.is_null() {
                // SAFETY: not null; the caller promises a writable DuoPocketTie.
                unsafe { out.write(tie.into()) };
            }
            0
        }
        Err(e) => fail(&e),
    }
}

/// A save was imported into this slot from the file `from` (`bytes` / `len` = its bytes, NULL:
/// read the file): its store comes with it (the slot's own kept aside) and is opened as its save
/// says. The imported save is written to the slot's `.sav` first (crash-safe), so pass the save
/// memory's bytes as the emulator holds them. 0 = done; -1 = it didn't all happen
/// (`duo_last_error`): the store is still opened as the imported save says (never the slot's old
/// one), with a "store_not_brought" notice.
///
/// # Safety
/// `pocket` is null or a live handle; `from` is null or a NUL-terminated string; `bytes` is null
/// or `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_import(
    pocket: *mut DuoPocket,
    from: *const c_char,
    bytes: *const u8,
    len: usize,
) -> c_int {
    // SAFETY: the caller promises a live handle or null.
    let Some(p) = (unsafe { pocket.as_mut() }) else {
        set_error("pocket is null");
        return -1;
    };
    // SAFETY: passed on from our caller's promise.
    let Some(from) = (unsafe { arg(from, "from") }) else { return -1 };
    // SAFETY: passed on from our caller's promise.
    let bytes = unsafe { bytes_arg(bytes, len) };
    match p.keeper.import(Path::new(from), bytes) {
        Ok(()) => 0,
        Err(e) => fail(&e),
    }
}

/// The emulator now writes the save to `sav`: the store's next write goes beside it (the store
/// in memory stays). 0 = done; -1 = a bad argument.
///
/// # Safety
/// `pocket` is null or a live handle; `sav` is null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_retarget(pocket: *mut DuoPocket, sav: *const c_char) -> c_int {
    // SAFETY: the caller promises a live handle or null.
    let Some(p) = (unsafe { pocket.as_mut() }) else {
        set_error("pocket is null");
        return -1;
    };
    // SAFETY: passed on from our caller's promise.
    let Some(sav) = (unsafe { arg(sav, "sav") }) else { return -1 };
    p.keeper.retarget(Path::new(sav));
    0
}

/// Frees a handle (null does nothing). Nothing is written: a store not committed since its last
/// change is as the last save left it.
///
/// # Safety
/// `pocket` is null or a live handle, not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_free(pocket: *mut DuoPocket) {
    if !pocket.is_null() {
        // SAFETY: from Box::into_raw in duo_pocket_open, freed once (the caller's promise).
        drop(unsafe { Box::from_raw(pocket) });
    }
}

/// Renames the save at `from` and its store to `to`'s names (a deleted save kept as
/// `<save>.deleted-<date>`). 0 = done; -1 = not (`duo_last_error`).
///
/// # Safety
/// `from` and `to` are null or NUL-terminated strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_rename_save(from: *const c_char, to: *const c_char) -> c_int {
    // SAFETY: passed on from our caller's promise.
    let (Some(from), Some(to)) = (unsafe { arg(from, "from") }, unsafe { arg(to, "to") }) else { return -1 };
    match duo_pocket_keep::rename_save(Path::new(from), Path::new(to)) {
        Ok(()) => 0,
        Err(e) => fail(&format!("renaming {from} to {to}: {e}")),
    }
}

/// The names of the store files that go with the save at `sav` (its store, then the store's
/// backup), one a line, whether they exist or not. NULL for a null `sav`. Free with
/// `duo_string_free`. Any thread.
///
/// # Safety
/// `sav` is null or a NUL-terminated string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_store_names(sav: *const c_char) -> *mut c_char {
    // SAFETY: passed on from our caller's promise.
    let Some(sav) = (unsafe { arg(sav, "sav") }) else { return ptr::null_mut() };
    let files = duo_pocket_keep::SaveFiles::of(Path::new(sav));
    let names = [&files.pocket, &files.backup].map(|f| f.file_name().unwrap_or_default().to_string_lossy());
    to_c(names.join("\n"))
}

/// The rules' Dex from the app's engine (null: species data unknown, so no type picks a place).
///
/// # Safety
/// `engine` is null or a live engine for as long as the Dex is used.
pub(crate) unsafe fn game_dex(engine: *const DuoEngine) -> GameDex {
    // SAFETY: the caller's promise.
    GameDex::new(unsafe { engine.as_ref() }.map(|e| e.host_data.lookup.clone()))
}

/// **Test windows only** (the ore piece's review, finding 4): this store's island rules count
/// `badges` won (0–8; -1 the game's again) while the handle lives, over the game's own count
/// (piece 5: the level cap stays the game's), so a test can build the Mine. The page
/// reads the store again. 0 done; -1 for a null `pocket`, a number out of range, or in the
/// player build (no test switches there). Emulator thread only.
///
/// # Safety
/// `pocket` is null or a live handle for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_test_badges(pocket: *mut DuoPocket, badges: c_int) -> c_int {
    if cfg!(feature = "release") {
        return fail(&"no test switches in the player build");
    }
    // SAFETY: the caller's promise.
    let Some(p) = (unsafe { pocket.as_mut() }) else { return fail(&"pocket is null") };
    if !(-1..=8).contains(&badges) {
        return fail(&"badges: 0-8, or -1 for the game's");
    }
    p.test_badges = u8::try_from(badges).ok();
    p.link.view_changed();
    0
}

/// **Test windows only** (the ore piece's review, finding 4): `count` of material `material` put
/// in the player's Materials the way a dungeon's drops are ([`duo_pocket::Pocket::add_material`]:
/// the pouch until 4c-3b), so a test can pay for the Mine and its upgrades without hours of play.
/// **Writes to the player's data** (the Materials land in the `.sav` with the next save): test
/// saves only. 0 done (what didn't fit under the Materials' cap is dropped); -1 for a null
/// `pocket`, a count out of 1–999, or in the player build. Emulator thread only.
///
/// # Safety
/// `pocket` is null or a live handle for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_test_materials(
    pocket: *mut DuoPocket,
    material: c_int,
    count: c_int,
) -> c_int {
    if cfg!(feature = "release") {
        return fail(&"no test switches in the player build");
    }
    // SAFETY: the caller's promise.
    let Some(p) = (unsafe { pocket.as_mut() }) else { return fail(&"pocket is null") };
    let material = duo_pocket::catalog::MaterialId::try_from(material)
        .ok()
        .filter(|&m| catalog().material_name(m).is_some());
    let count = u16::try_from(count).ok().filter(|n| (1..=999).contains(n));
    let (Some(material), Some(count)) = (material, count) else {
        return fail(&"material: a catalog material's id; count: 1-999");
    };
    p.keeper.pocket_mut().add_material(material, count);
    p.link.store_changed();
    0
}

/// One frame's input to [`duo_pocket_frame`].
#[repr(C)]
pub struct DuoPocketFrame {
    /// The save memory as the emulator holds it (the store opens from it again when the game
    /// starts again); null with `sav_len` 0 = none.
    pub sav: *const u8,
    pub sav_len: usize,
    /// The app's engine once it has loaded, else null (a stored Pokémon's species data: its
    /// types choose its place; null = any place with room).
    pub engine: *const DuoEngine,
    /// "Write the save memory to the slot's `.sav` now" ([`WriteSav`]), with `write_sav_user`:
    /// a save ask's commit calls it just before it decides which store file stays as the backup
    /// (pocket-keep `Keeper::commit`; the save-safety review's L2). Null = the app can't.
    pub write_sav: WriteSav,
    pub write_sav_user: *mut c_void,
}

/// The island's land (F19: the built-in plan with the forest the island keeps): every C API
/// call that shows a tile reads it here (review F5), once a call.
pub(crate) fn island_land(island: &duo_pocket::Island) -> duo_pocket::Land<'static> {
    island.land(land_plan())
}

/// The built-in plan (duo_pocket_data::land, src/pocket/island_land.json): a new island's land,
/// the same for the rules and the island's view. An island that has run keeps its own forest
/// (F19): what shows one reads its tiles on [`island_land`], and the island's layout carries its
/// forest to the view (`LandLayout::forest`).
pub(crate) fn land_plan() -> &'static duo_pocket::LandPlan {
    static LAND: OnceLock<duo_pocket::LandPlan> = OnceLock::new();
    LAND.get_or_init(|| {
        let land = duo_pocket_data::land::built_in(catalog());
        // (a developer's build says when the land file leaves an area short of its nodes: the
        // ore piece's re-review N3; the built-in land's test fails on it too)
        if cfg!(debug_assertions) {
            for s in land.areas_short() {
                eprintln!(
                    "pocket: island_land.json's area {} holds {} of its {} node(s) of kind {} (the tries missed a free tile)",
                    s.area,
                    s.asked - s.missing,
                    s.asked,
                    s.kind
                );
            }
        }
        land
    })
}

/// The island's catalog: the data file built in (duo_pocket_data::catalog, src/pocket/catalog.json:
/// 7.2 piece 6), read and checked once. The same one everywhere, the C API's own tests included
/// (catalog review finding 1): a test that goes through a C entry point reads the numbers it
/// expects from here, never writes Playwright's numbers down, so a change to the file breaks no
/// test; a test that needs fixed numbers builds its own `Context` on `Catalog::stand_in()`.
pub(crate) fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(duo_pocket_data::catalog::built_in)
}

/// One emulated frame of the game's IRONPOCK mailbox (crate::pocket_link): deposits into the
/// store, the save gate. Returns pocket_link's `happened` bits (1 a new session served, 2 took
/// Pokémon, 4 saved, 8 a save failed, 16 a Pokémon went to the box because the store was full,
/// 32 the store reopened, 64 a new game's store, 128 a mailbox version this app doesn't know,
/// 256 the game gave up waiting at a save, 512 a Pokémon went to the box because the store's file
/// is refused, 1024 ... because both queue slots were taken, 2048 the store file still fails to
/// write at a held save's fifth ask (about 2 s), 4096 a Pokémon the store can't keep was given
/// back to the game's box, 8192 a save waits because a Pokémon fits in no box); 0 for a null
/// argument.
///
/// # Safety
/// `pocket` is null or a live handle; `mem` points at a DuoGameMemory whose `read` and `write`
/// may be called now with its `user`; `input` points at a DuoPocketFrame whose `sav` is null or
/// `sav_len` readable bytes, whose `engine` is null or a live engine, and whose `write_sav` is
/// null or may be called now with its `write_sav_user`, all for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_frame(
    pocket: *mut DuoPocket,
    mem: *const DuoGameMemory,
    input: *const DuoPocketFrame,
) -> u32 {
    // SAFETY: the caller's promises.
    let (Some(p), Some(mem), Some(input)) =
        (unsafe { pocket.as_mut() }, unsafe { mem.as_ref() }, unsafe { input.as_ref() })
    else {
        return 0;
    };
    // SAFETY: the caller promises `sav_len` readable bytes (or null).
    let sav = unsafe { bytes_arg(input.sav, input.sav_len) }.unwrap_or(&[]);
    // SAFETY: the caller promises a live engine or null.
    let dex = unsafe { game_dex(input.engine) };
    let ctx = Context { catalog: catalog(), dex: &dex, limits: p.limits(), plan: land_plan() };
    // (our own copy of the two function pointers: the link writes through it)
    let mut mem = DuoGameMemory { user: mem.user, read: mem.read, write: mem.write };
    // SAFETY: the caller's promise for `write_sav` covers this call, and the closure ends with it.
    let mut write_out = unsafe { app_write_out(input.write_sav, input.write_sav_user) };
    p.link.frame(&mut mem, &mut p.keeper, sav, &mut write_out, &ctx)
}

/// Where a Pokémon the game puts away now goes (pocket_link `goes`, `Goes`'s numbers): 0 the
/// game's box with no store answering (also for a null argument), 1 the store, 2 the box because
/// the store is full, 3 ... because the store takes nothing, 4 ... because both queue slots are
/// taken. The caught screen's words (piece 4a-2).
///
/// # Safety
/// `pocket` is null or a live handle from `duo_pocket_open` (not freed, not used by another
/// thread during the call); `mem` is null or points to a DuoGameMemory whose `read` may be called
/// now with its `user` (only read: nothing is written).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_where_now(pocket: *const DuoPocket, mem: *const DuoGameMemory) -> c_int {
    // SAFETY: the caller's promises.
    let (Some(p), Some(mem)) = (unsafe { pocket.as_ref() }, unsafe { mem.as_ref() }) else { return 0 };
    c_int::from(p.link.goes(mem, &p.keeper) as u8)
}

/// The app loaded a save state: the game in memory isn't the one the link served, so the next
/// frame looks for its mailbox again and takes it as a new session: the store always opens again
/// from the save memory (review M1).
///
/// # Safety
/// `pocket` is null or a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_forget_game(pocket: *mut DuoPocket) {
    // SAFETY: the caller promises a live handle or null.
    if let Some(p) = unsafe { pocket.as_mut() } {
        p.link.forget_game(new_token());
    }
}

/// Test switches for the Pocket link (the control port's `pocket` command, `do: "link"`; dev
/// apps only, release apps have no control port): `serve` 0 = the link answers nothing at all (as
/// an app that hangs: the game's next save waits, then gives up), 1 = it answers; `room_cap` ≥ 0
/// = at most that much room in the store, under its own limit and under its absolute one (0:
/// everything to the game's box and nothing moves out of a box, as for a store at its absolute
/// limit), negative = no cap.
///
/// # Safety
/// `pocket` is null or a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_link_test(pocket: *mut DuoPocket, serve: c_int, room_cap: i64) {
    // SAFETY: the caller promises a live handle or null.
    if let Some(p) = unsafe { pocket.as_mut() } {
        p.link.set_test(serve != 0, u32::try_from(room_cap).ok());
    }
}

/// The Pocket link's log lines since the last call ("\n" between them), NULL when there are
/// none. Free with `duo_string_free`.
///
/// # Safety
/// `pocket` is null or a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_take_log(pocket: *mut DuoPocket) -> *mut c_char {
    // SAFETY: the caller promises a live handle or null.
    let Some(p) = (unsafe { pocket.as_mut() }) else { return ptr::null_mut() };
    let lines = p.link.take_log();
    if lines.is_empty() { ptr::null_mut() } else { to_c(lines.join("\n")) }
}

/// Why the store file couldn't be written, while saves keep failing (piece 4's notice with bit
/// 2048, "Trying again…": review M5); NULL once a write works again (or for a null handle). Free
/// with `duo_string_free`. Call it on the thread that calls `duo_pocket_frame` (the emulator's),
/// as for every other call on the handle: the link is not shared between threads (review N5).
///
/// # Safety
/// `pocket` is null or a live handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_save_problem(pocket: *const DuoPocket) -> *mut c_char {
    // SAFETY: the caller promises a live handle or null.
    let Some(p) = (unsafe { pocket.as_ref() }) else { return ptr::null_mut() };
    p.link.save_problem().map_or(ptr::null_mut(), |why| to_c(why.to_string()))
}

/// Keep `e` for `duo_last_error` and return -1.
fn fail(e: &dyn std::fmt::Display) -> c_int {
    set_error(e);
    -1
}
