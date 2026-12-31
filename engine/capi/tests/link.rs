//! The Battle link through the C interface (duo_link_*), used the way the app's glue uses it:
//! a Game memory made of two C functions, one call a frame with the time, the log's lines taken
//! and printed by the caller. The Pretend game is the engine host's (engine/host/tests/pretend):
//! the rules themselves are tested there (tests/link.rs, tests/link_together.rs); these tests
//! check that each of the 15 functions carries them across unchanged.
//! Needs `make engine-setup` (the battle data).

use std::ffi::{CStr, CString, c_char, c_int, c_void};

use duo_engine_c::*;
use duo_engine_host::host::*;
use duo_engine_host::mailbox::*;
use duo_reader::memory::{GameMemory, GameMemoryWrite};

// Rust note: `#[path]` takes a module from a file somewhere else: the Pretend game lives with
// the host's tests and is shared, not copied.
#[path = "../../host/tests/pretend/mod.rs"]
mod pretend;
use pretend::ds::{Ds, Phase};
use pretend::solo::{self, TACKLE, mon};

type Solo = Ds<solo::Game>;

fn data_dir() -> CString {
    CString::new(format!("{}/../../third_party/battler/battle-data/data", env!("CARGO_MANIFEST_DIR")))
        .unwrap()
}

/// Takes a string the API returned, copies it and frees the original ("" for null).
fn take(s: *mut c_char) -> String {
    if s.is_null() {
        return String::new();
    }
    // SAFETY: a non-null string from the API, freed once right after.
    let text = unsafe { CStr::from_ptr(s) }.to_str().unwrap().to_owned();
    // SAFETY: the same string, freed once; `text` is our own copy.
    unsafe { duo_string_free(s) };
    text
}

/// The glue's ReadRam: `user` is the Pretend game.
unsafe extern "C" fn read_ram(user: *mut c_void, addr: u32, out: *mut u8, len: u32) -> c_int {
    // SAFETY: `user` is the `Solo` the test passed in `memory`, alive and not otherwise
    // borrowed during the call; `out` has room for `len` bytes (the API's promise).
    let (ds, out) = unsafe { (&*user.cast::<Solo>(), std::slice::from_raw_parts_mut(out, len as usize)) };
    c_int::from(ds.read(addr, out))
}

/// The glue's WriteRam.
unsafe extern "C" fn write_ram(user: *mut c_void, addr: u32, bytes: *const u8, len: u32) -> c_int {
    // SAFETY: as read_ram; `bytes` holds `len` readable bytes (the API's promise).
    let (ds, bytes) = unsafe { (&mut *user.cast::<Solo>(), std::slice::from_raw_parts(bytes, len as usize)) };
    c_int::from(ds.write(addr, bytes))
}

fn memory(ds: &mut Solo) -> DuoGameMemory {
    DuoGameMemory { user: std::ptr::from_mut(ds).cast(), read: Some(read_ram), write: Some(write_ram) }
}

/// One frame of the Pretend game with the link called through C, as the glue does.
fn frame(ds: &mut Solo, link: *mut DuoLink, engine: *const DuoEngine, mode: c_int) -> u32 {
    ds.before_link();
    let input = DuoLinkFrame { now_ms: ds.now_ms, frame: ds.frame_no, mode, engine, loading: 0 };
    let mem = memory(ds);
    // SAFETY: the link and the engine are alive; `mem`'s functions take the Pretend game, which
    // nothing else touches during the call.
    let found = unsafe { duo_link_frame(link, &raw const mem, &raw const input) };
    ds.after_link();
    found
}

fn state(ds: &mut Solo, link: *const DuoLink) -> DuoLinkState {
    let mem = memory(ds);
    // SAFETY: Rust note: `zeroed()` makes a value of all-0 bytes, which is a valid DuoLinkState
    // (numbers only); the link is alive and `mem` as in `frame`.
    unsafe {
        let mut out: DuoLinkState = std::mem::zeroed();
        duo_link_state(link, &raw const mem, &raw mut out);
        out
    }
}

fn preview(link: *const DuoLink) -> (c_int, DuoLinkPreview) {
    // SAFETY: all-0 bytes are a valid DuoLinkPreview (numbers and characters only); the link
    // is alive.
    unsafe {
        let mut out: DuoLinkPreview = std::mem::zeroed();
        let show = duo_link_team_preview(link, &raw mut out);
        (show, out)
    }
}

fn text(chars: &[c_char]) -> String {
    // SAFETY: the API's fixed arrays are 0-ended (their last byte is never written).
    unsafe { CStr::from_ptr(chars.as_ptr()) }.to_str().unwrap().to_owned()
}

fn tepig(id: u8, level: u8) -> solo::GameMon {
    mon(id, 498, 65, level, 66, &[TACKLE])
}

fn wild() -> Solo {
    let patrat = mon(12, 504, 45, 3, 50, &[TACKLE]);
    Ds::new(solo::Game::new(vec![tepig(0, 30)], vec![patrat], 1, vec![]), SETUP_WILD, RULE_SINGLE)
}

fn over(ds: &Solo) -> bool {
    !matches!(ds.phase, Phase::Ask | Phase::Relayed)
}

#[test]
fn the_structs_are_laid_out_as_duo_engine_h_says() {
    let pointer = std::mem::size_of::<usize>();
    assert_eq!(std::mem::size_of::<DuoLinkSettings>(), 16);
    assert_eq!(std::mem::size_of::<DuoLinkFrame>(), 16 + 2 * pointer.max(8));
    assert_eq!(std::mem::offset_of!(DuoLinkFrame, engine), 16);
    assert_eq!(std::mem::offset_of!(DuoShared, partner), 24);
    assert_eq!(std::mem::offset_of!(DuoShared, partner_level_cap), 24 + pointer);
    assert_eq!(std::mem::size_of::<DuoShared>(), 32 + pointer);
    assert_eq!(std::mem::size_of::<DuoOurMon>(), 8);
    assert_eq!(std::mem::offset_of!(DuoLinkState, winner), 12);
    assert_eq!(std::mem::offset_of!(DuoLinkState, shared_battle), 16);
    assert_eq!(std::mem::offset_of!(DuoLinkState, inbox), 40);
    assert_eq!(std::mem::offset_of!(DuoLinkState, poke_con), 60);
    assert_eq!(std::mem::offset_of!(DuoLinkState, ours), 80);
    assert_eq!(std::mem::offset_of!(DuoLinkState, run_refuses_items), 128);
    assert_eq!(std::mem::offset_of!(DuoLinkState, mega_taken), 129);
    assert_eq!(std::mem::offset_of!(DuoLinkState, called_off), 130);
    assert_eq!(std::mem::size_of::<DuoLinkState>(), 132);
    assert_eq!(std::mem::offset_of!(DuoLinkPreviewMon, egg), 50);
    assert_eq!(std::mem::size_of::<DuoLinkPreviewMon>(), 52);
    assert_eq!(std::mem::offset_of!(DuoLinkPreview, ours), 24);
    assert_eq!(std::mem::offset_of!(DuoLinkPreview, last_send), 648);
    assert_eq!(std::mem::size_of::<DuoLinkPreview>(), 652 + 192 + 96);
}

#[test]
fn a_wild_battle_through_the_c_interface() {
    let mut ds = wild();
    // SAFETY: (whole test) pointers come from the API and are freed once, the link before its
    // engine; out-pointers are live locals.
    unsafe {
        let engine = duo_engine_load(data_dir().as_ptr());
        assert!(!engine.is_null(), "{:?}", CStr::from_ptr(duo_last_error()));
        let link = duo_link_new(std::ptr::null());
        assert!(!link.is_null());

        // on the map: nothing found, nothing read
        assert_eq!(frame(&mut ds, link, engine, 2), 0);
        let s = state(&mut ds, link);
        assert_eq!((s.mailbox, s.in_battle, s.hosting, s.winner), (0, 0, 0, -2));
        assert!(duo_link_take_log(link).is_null(), "no lines, no string");

        ds.start_battle();
        assert_eq!(frame(&mut ds, link, engine, 2), ds.mailbox, "found in the battle's first frame");
        assert_eq!(frame(&mut ds, link, engine, 2), 0, "said once");
        let s = state(&mut ds, link);
        assert_eq!((s.mailbox, s.in_battle, s.asked, s.hosting, s.on_engine), (ds.mailbox, 1, 1, 1, 1));
        assert_eq!((s.attached, s.ending), (1, 0));
        // the live view of Game memory, for the battle panel
        assert_eq!((s.my_client, s.style, s.our_count), (0, RULE_SINGLE, 1));
        assert_eq!((s.ours[0].species, s.ours[0].present, s.ours[0].valid), (498, 1, 1));
        assert!(s.poke_con != 0 && s.bag != 0);
        // without a memory: the same, less the parts read from the game
        let mut bare: DuoLinkState = std::mem::zeroed();
        duo_link_state(link, std::ptr::null(), &raw mut bare);
        assert_eq!((bare.hosting, bare.mailbox, bare.poke_con, bare.our_count), (1, ds.mailbox, 0, 0));

        let mut log = take(duo_link_take_log(link));
        for _ in 0..5000 {
            if over(&ds) {
                break;
            }
            frame(&mut ds, link, engine, 2);
            // the panel's numbers and the affix view come as strings, or null
            if ds.requests.len() == 3 {
                let panel = take(duo_link_panel(link));
                assert!(panel.is_empty() || panel.starts_with('{'), "{panel}");
                let affixes = take(duo_link_affixes(link));
                assert!(affixes.is_empty() || affixes.starts_with('['), "{affixes}");
            }
            let more = take(duo_link_take_log(link));
            if !more.is_empty() {
                log = if log.is_empty() { more } else { format!("{log}\n{more}") };
            }
        }
        assert_eq!(ds.phase, Phase::Ending);
        let s = state(&mut ds, link);
        assert_eq!((s.hosting, s.ending), (0, 1), "the mailbox says the game is in its closing");
        // the log's lines keep the glue's shape (tools read them)
        assert!(log.lines().all(|l| l.starts_with("[engine f=") || l.starts_with("[engine] ")), "{log}");
        assert!(log.contains("  win|side:0"), "{log}");

        // pop-ups: none in this battle, and a null / empty buffer is fine
        let mut ids = [0u8; 8];
        assert_eq!(duo_link_take_popups(link, ids.as_mut_ptr(), ids.len()), 0);
        assert_eq!(duo_link_take_popups(link, std::ptr::null_mut(), 8), 0);
        // the Mega button outside a battle does nothing
        duo_link_set_mega(link, 0, 1, 0);
        duo_link_set_mega(link, 0, 1, 1);

        duo_link_free(link);
        duo_engine_free(engine);
    }
}

/// A dungeon run's No Medicine (X2) reaches the battle panel: `run_refuses_items` while a battle in
/// the run's dungeon is hosted (docs/DUNGEON_REVAMP.md "Built: run-roll"), wild or trainer, not
/// elsewhere (whether a ball can be thrown is the game's own answer, read by the panel).
#[test]
fn a_run_s_no_medicine_is_in_the_link_s_state() {
    // the Rift Grotto (dungeon 2, zone 221); No Medicine = debuff 2 (record 4's 2 << 12 | 2)
    let no_medicine = [0x2002u16, 0, 0, 0];
    let patrat = || mon(12, 504, 45, 3, 50, &[TACKLE]);
    for (zone, run, trainer, items) in [
        (Some(221), true, false, 1),
        (Some(221), true, true, 1),
        (Some(220), true, false, 0),
        (Some(221), false, false, 0),
    ] {
        let kind = if trainer { SETUP_TRAINER } else { SETUP_WILD };
        let mut ds =
            Ds::new(solo::Game::new(vec![tepig(0, 30)], vec![patrat()], 1, vec![]), kind, RULE_SINGLE);
        ds.clients.zone = zone;
        // SAFETY: (whole loop body) pointers come from the API and are freed once, the link before
        // its engine; `no_medicine` holds four readable u16s.
        unsafe {
            let engine = duo_engine_load(data_dir().as_ptr());
            let link = duo_link_new(std::ptr::null());
            duo_link_set_run(link, if run { 2 } else { 0 }, no_medicine.as_ptr(), no_medicine.len(), 1);
            ds.start_battle();
            // (until the battle's first request: the host has read the battle's zone by then)
            for _ in 0..2000 {
                frame(&mut ds, link, engine, 2);
                if !ds.requests.is_empty() {
                    break;
                }
            }
            let s = state(&mut ds, link);
            let what = format!("zone {zone:?}, run {run}, trainer {trainer}");
            assert_eq!((s.hosting, s.run_refuses_items), (1, items), "{what}");
            duo_link_free(link);
            duo_engine_free(engine);
        }
    }
}

#[test]
fn the_three_modes_and_an_engine_that_isnt_there() {
    // SAFETY: (whole test) as above.
    unsafe {
        // mode 0, the game's own rules: "no" at once, no engine needed
        let mut ds = wild();
        let link = duo_link_new(std::ptr::null());
        ds.start_battle();
        frame(&mut ds, link, std::ptr::null(), 0);
        assert_eq!(ds.box32(OFF_ATTACH), ATTACH_NO);
        assert_eq!(state(&mut ds, link).hosting, 0);
        duo_link_free(link);

        // mode 1, a script drives the relay: never answered
        let mut ds = wild();
        let link = duo_link_new(std::ptr::null());
        ds.start_battle();
        for _ in 0..3 {
            frame(&mut ds, link, std::ptr::null(), 1);
        }
        assert!(ds.writes.is_empty(), "nothing written to the game");
        duo_link_free(link);

        // mode 2 with an engine that failed to load: refused, it ends as ran away; with the
        // developer's fallback setting it goes to the game's own code
        let mut ds = wild();
        let link = duo_link_new(std::ptr::null());
        ds.start_battle();
        for _ in 0..200 {
            if over(&ds) {
                break;
            }
            frame(&mut ds, link, std::ptr::null(), 2);
        }
        assert_eq!(ds.phase, Phase::Ending);
        assert!(take(duo_link_take_log(link)).contains("ends as ran away"));
        duo_link_free(link);

        let mut ds = wild();
        let settings = DuoLinkSettings { fallback: 1, test_refuse: 0, test_give_up: 0, preview_screen: 1 };
        let link = duo_link_new(&raw const settings);
        ds.start_battle();
        frame(&mut ds, link, std::ptr::null(), 2);
        assert_eq!(ds.box32(OFF_ATTACH), ATTACH_NO);
        duo_link_free(link);
    }
}

#[test]
fn the_team_preview_screen_through_the_c_interface() {
    const CHEREN: u32 = 156;
    let garchomp = |id| mon(id, 445, 108, 100, 24, &[89]);
    let ours = vec![garchomp(0), garchomp(1), tepig(2, 20), tepig(3, 20), tepig(4, 5), tepig(5, 5)];
    let foes = (12..18).map(|id| mon(id, 507, 45, 5, 50, &[TACKLE])).collect();
    let mut ds = Ds::new(solo::Game::new(ours, foes, 2, vec![]), SETUP_TRAINER, RULE_DOUBLE);
    ds.trainer = Some(CHEREN);
    // SAFETY: (whole test) as above.
    unsafe {
        let engine = duo_engine_load(data_dir().as_ptr());
        let link = duo_link_new(std::ptr::null());
        ds.start_battle();
        for _ in 0..6 {
            frame(&mut ds, link, engine, 2);
        }
        let (show, p) = preview(link);
        assert_eq!((show, p.status, p.trainer, p.style), (1, 1, CHEREN, RULE_DOUBLE));
        assert_eq!((p.pick, p.our_count, p.their_count, p.last_send), (4, 6, 6, -1));
        assert_eq!((p.ours[0].species, p.ours[0].level, p.theirs[5].species), (445, 100, 507));
        assert_eq!((text(&p.title), text(&p.error)), (String::new(), String::new()));

        // refused picks: the reason comes back in the fixed array
        let bad = [0u8, 0, 1, 2];
        duo_link_send_team_preview(link, bad.as_ptr(), bad.len());
        frame(&mut ds, link, engine, 2);
        let (show, p) = preview(link);
        assert_eq!((show, p.last_send), (1, 0));
        assert!(text(&p.error).contains("only once"), "{}", text(&p.error));

        let good = [2u8, 0, 1, 3];
        duo_link_send_team_preview(link, good.as_ptr(), good.len());
        frame(&mut ds, link, engine, 2);
        let (show, p) = preview(link);
        assert_eq!((show, p.status, p.last_send), (0, 2, 1));
        assert!(take(duo_link_take_log(link)).contains("team preview screen: picks 2 0 1 3 taken"));

        duo_link_free(link);
        duo_engine_free(engine);
    }
}

#[test]
fn a_shared_battles_co_op_messages_through_the_c_interface() {
    let mut ds = wild();
    // SAFETY: (whole test) as above.
    unsafe {
        let link = duo_link_new(std::ptr::null());
        let partner = c"Rosa";
        let shared = DuoShared {
            battle: 9,
            host: 0,
            kind: 0,
            level50: 1,
            partner_panel: 1,
            partner_affixes: 1,
            partner: partner.as_ptr(),
            partner_level_cap: 0,
            partner_level_cap_off: 0,
        };
        duo_link_set_shared(link, &raw const shared);
        let s = state(&mut ds, link);
        assert_eq!((s.shared_battle, s.shared_role, s.shared_kind), (9, 2, 0));
        assert_eq!((s.report_role, s.report_pending, s.report_running, s.report_versus), (2, 1, 0, 0));
        assert_eq!(take(duo_link_take_log(link)), "[engine] shared battle #9 next: we join it (together)");

        // the Guest's game needs no engine: it attaches and asks the Host for the battle
        ds.start_battle();
        frame(&mut ds, link, std::ptr::null(), 2);
        assert_eq!(ds.box32(OFF_ATTACH), ATTACH_YES);
        let s = state(&mut ds, link);
        assert_eq!((s.hosting, s.on_engine, s.report_running), (0, 1, 1));
        // (a Guest speaks only when spoken to; "our connection is back", DUO_RESUME = 5, makes
        // it ask its Host for what it missed)
        duo_link_partner_event(link, 5);
        let mut waited = 0;
        while state(&mut ds, link).outbox == 0 {
            frame(&mut ds, link, std::ptr::null(), 2);
            waited += 1;
            assert!(waited < 400, "the Guest never wrote to its Host: {}", take(duo_link_take_log(link)));
        }

        // its first message: too small a buffer says minus the room it needs and keeps it
        // queued (so the queue never jams); a buffer grown to exactly that takes it
        let mut battle = 0u32;
        let mut small = [0 as c_char; 4];
        let need = -duo_link_next_outgoing(link, &raw mut battle, small.as_mut_ptr(), small.len());
        assert!(need > 4, "{need}");
        assert_eq!(state(&mut ds, link).outbox, 1);
        assert_eq!(
            duo_link_next_outgoing(link, &raw mut battle, std::ptr::null_mut(), 0),
            -need,
            "(no buffer: the same)"
        );
        let mut buffer = vec![0 as c_char; need as usize];
        let len = duo_link_next_outgoing(link, &raw mut battle, buffer.as_mut_ptr(), buffer.len());
        assert_eq!(len, need - 1);
        assert_eq!(battle, 9);
        assert_eq!(text(&buffer).len(), len as usize);
        assert_eq!(duo_link_next_outgoing(link, &raw mut battle, buffer.as_mut_ptr(), buffer.len()), 0);
        let s = state(&mut ds, link);
        assert_eq!((s.outbox, s.sent), (0, 1));

        // a message in: counted, and handed to the battle on the next frame
        assert_eq!(duo_link_receive(link, 8, c"another battle's".as_ptr()), 0);
        assert_eq!(duo_link_receive(link, 9, c"not a piece the guest knows".as_ptr()), 1);
        assert_eq!(duo_link_receive(link, 9, std::ptr::null()), 0);
        assert_eq!(state(&mut ds, link).received, 1);
        frame(&mut ds, link, std::ptr::null(), 2);
        assert_eq!(state(&mut ds, link).inbox, 0);

        // a battle our game was to host and won't: its Guest is told, under that battle's number
        duo_link_refuse_shared(link, 7);
        let mut end = vec![0 as c_char; 512];
        assert!(duo_link_next_outgoing(link, &raw mut battle, end.as_mut_ptr(), end.len()) > 0);
        assert_eq!(battle, 7);
        assert!(text(&end).contains("\"detach\""), "{}", text(&end));

        // the Host left (DUO_HOST_GONE = 6): the battle ends as ran away here; unknown events do nothing
        duo_link_partner_event(link, 99);
        duo_link_partner_event(link, 6);
        for _ in 0..200 {
            if over(&ds) {
                break;
            }
            frame(&mut ds, link, std::ptr::null(), 2);
        }
        assert!(over(&ds), "{:?}", ds.phase);
        assert_eq!(state(&mut ds, link).on_engine, 0);

        duo_link_free(link);
    }
}

#[test]
fn null_pointers_are_refused_not_followed() {
    let mut ds = wild();
    let mem = memory(&mut ds);
    let input = DuoLinkFrame { now_ms: 0, frame: 0, mode: 2, engine: std::ptr::null(), loading: 1 };
    // SAFETY: nulls are what every function says it takes; the others are live locals.
    unsafe {
        let none: *mut DuoLink = std::ptr::null_mut();
        duo_link_free(none);
        assert_eq!(duo_link_frame(none, &raw const mem, &raw const input), 0);
        let link = duo_link_new(std::ptr::null());
        assert_eq!(duo_link_frame(link, std::ptr::null(), &raw const input), 0);
        assert_eq!(duo_link_frame(link, &raw const mem, std::ptr::null()), 0);
        duo_link_state(none, std::ptr::null(), std::ptr::null_mut());
        assert!(duo_link_take_log(none).is_null());
        duo_link_set_shared(link, std::ptr::null());
        assert_eq!(duo_link_receive(none, 1, c"x".as_ptr()), 0);
        duo_link_refuse_shared(none, 1);
        assert_eq!(duo_link_next_outgoing(none, std::ptr::null_mut(), std::ptr::null_mut(), 0), 0);
        assert_eq!(duo_link_next_outgoing(link, std::ptr::null_mut(), std::ptr::null_mut(), 0), 0);
        duo_link_partner_event(none, 1);
        duo_link_set_mega(none, 0, 1, 0);
        assert!(duo_link_panel(none).is_null() && duo_link_panel(link).is_null());
        assert!(duo_link_affixes(none).is_null() && duo_link_affixes(link).is_null());
        assert_eq!(duo_link_team_preview(none, std::ptr::null_mut()), 0);
        duo_link_send_team_preview(link, std::ptr::null(), 4);
        assert_eq!(duo_link_take_popups(none, std::ptr::null_mut(), 0), 0);
        duo_link_free(link);
    }
}
