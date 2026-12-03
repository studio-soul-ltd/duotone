//! The C API used the way melonDS will use it (from Rust, through the same functions).

use std::ffi::{CStr, CString};

use duo_engine_c::*;

fn data_dir() -> CString {
    CString::new(format!("{}/../../third_party/battler/battle-data/data", env!("CARGO_MANIFEST_DIR")))
        .unwrap()
}

/// Takes a string the API returned, copies it and frees the original.
fn take(s: *mut std::ffi::c_char) -> String {
    assert!(!s.is_null());
    // SAFETY: a non-null string from the API, freed once right after.
    let text = unsafe { CStr::from_ptr(s) }.to_str().unwrap().to_owned();
    unsafe { duo_string_free(s) };
    text
}

#[test]
fn a_mega_battle_through_the_c_api() {
    let setup = CString::new(
        r#"{"format":"singles","seed":3,"mega":true,"sides":[
            [{"id":"me","name":"Nate","kind":"player","team":{"members":[{"name":"Charizard","species":"Charizard",
              "ability":"Blaze","item":"Charizardite X","moves":["Flare Blitz"],"nature":"Adamant","level":50}]}}],
            [{"id":"foe","name":"Hugh","kind":"trainer","team":{"members":[{"name":"Venusaur","species":"Venusaur",
              "ability":"Overgrow","moves":["Tackle"],"nature":"Bold","level":50}]}}]]}"#,
    )
    .unwrap();
    // SAFETY (whole test): pointers come from the API, strings are CStrings kept alive, the
    // battle is freed before the engine.
    unsafe {
        let engine = duo_engine_load(data_dir().as_ptr());
        assert!(!engine.is_null());
        let battle = duo_battle_start(engine, setup.as_ptr());
        assert!(!battle.is_null(), "{:?}", CStr::from_ptr(duo_last_error()));
        assert!(take(duo_battle_waiting(battle)).contains("\"me\""));
        assert!(take(duo_battle_request(battle, c"me".as_ptr())).contains("can_mega_evolve"));
        assert_eq!(duo_battle_choose(battle, c"me".as_ptr(), c"switch 5".as_ptr()), -1);
        assert!(!CStr::from_ptr(duo_last_error()).to_bytes().is_empty());
        assert_eq!(duo_battle_choose(battle, c"me".as_ptr(), c"move 0,mega".as_ptr()), 0);
        assert_eq!(duo_battle_choose(battle, c"foe".as_ptr(), c"move 0".as_ptr()), 0);
        let log = take(duo_battle_new_log(battle));
        assert!(log.contains("Charizard-Mega-X"), "{log}");
        let mut turns = 0;
        while duo_battle_ended(battle) == 0 && turns < 50 {
            turns += 1;
            duo_battle_choose(battle, c"me".as_ptr(), c"move 0".as_ptr());
            duo_battle_choose(battle, c"foe".as_ptr(), c"move 0".as_ptr());
        }
        assert_eq!(duo_battle_ended(battle), 1);
        duo_battle_free(battle);
        duo_engine_free(engine);
    }
}

#[test]
fn bad_input_is_an_error_not_a_crash() {
    // SAFETY: nulls and a bad setup are what's being tested; the API must refuse them.
    unsafe {
        assert!(duo_engine_load(std::ptr::null()).is_null());
        assert!(duo_engine_load(c"/no/such/folder".as_ptr()).is_null());
        assert!(duo_battle_start(std::ptr::null(), c"{}".as_ptr()).is_null());
        let engine = duo_engine_load(data_dir().as_ptr());
        assert!(duo_battle_start(engine, c"not json".as_ptr()).is_null());
        assert!(CStr::from_ptr(duo_last_error()).to_str().unwrap().starts_with("setup:"));
        assert_eq!(duo_battle_ended(std::ptr::null()), -1);
        duo_engine_free(engine);
    }
}

/// A Pokémon as the glue copies it: its `BattleMon` bytes and its party Pokémon (220 bytes).
fn game_mon(id: u8, species: u16, level: u8, max_hp: u16, ability: u16, moves: &[u16]) -> (Vec<u8>, Vec<u8>) {
    use duo_engine::party::{MoveSlot, PartyMon, Stats};
    let mut b = vec![0u8; 0x224];
    b[0xC..0xE].copy_from_slice(&species.to_le_bytes());
    b[0xE..0x10].copy_from_slice(&max_hp.to_le_bytes());
    b[0x10..0x12].copy_from_slice(&max_hp.to_le_bytes());
    b[0x16..0x18].copy_from_slice(&ability.to_le_bytes());
    b[0x18] = level;
    b[0x19] = id;
    for (k, m) in moves.iter().enumerate() {
        b[0x104 + 14 * k..0x106 + 14 * k].copy_from_slice(&m.to_le_bytes());
        b[0x106 + 14 * k] = 20;
    }
    let party = PartyMon {
        species,
        level,
        ability,
        moves: moves.iter().map(|&id| MoveSlot { id, pp: 20, pp_ups: 0 }).collect(),
        ivs: Stats::all(31),
        hp: max_hp,
        ..Default::default()
    };
    let raw =
        duo_engine_host::gamemon::PartyBytes::from_party_mon(0x1234_5600 + u32::from(id), &party, max_hp);
    (b, raw.encode().to_vec())
}

/// The relay's mailbox in state WaitHost, wait `seq`, client 0 having answered `answer`.
fn mailbox(seq: u32, answer: &[u8]) -> Vec<u8> {
    let mut m = vec![0u8; 0x1EC];
    m[..8].copy_from_slice(b"IRONENGN");
    m[8] = 1; // version
    m[0x14] = 1; // WaitHost
    m[0x1C..0x20].copy_from_slice(&seq.to_le_bytes());
    m[0x34..0x38].copy_from_slice(&3000u32.to_le_bytes());
    m[0x38] = 3;
    for client in 0..2 {
        let a = 0x48 + client * 0x30;
        m[a + 6] = 1;
        if client == 0 {
            m[a + 4] = answer.len() as u8;
            m[a + 8..a + 8 + answer.len()].copy_from_slice(answer);
        }
    }
    m
}

#[test]
fn a_wild_battle_through_the_host_api() {
    assert_eq!(std::mem::size_of::<DuoHostMon>(), 16, "EngineEndMon is 16 bytes");
    // SAFETY (whole test): pointers come from the API and stay alive; buffers are Vecs kept
    // alive during each call; the host is freed before the engine.
    unsafe {
        let engine = duo_engine_load(data_dir().as_ptr());
        assert!(!engine.is_null());
        assert!(duo_host_new(engine, 2, 0, 3, 0, 1).is_null(), "a link battle isn't hosted yet");
        let host = duo_host_new(engine, 0, 0, 3, 5, 1);
        assert!(!host.is_null(), "{:?}", CStr::from_ptr(duo_last_error()));
        let mut out = std::mem::zeroed::<DuoHostRequest>();
        let tepig = game_mon(0, 498, 30, 88, 66, &[33, 45, 52, 182]);
        let patrat = game_mon(12, 504, 3, 16, 50, &[33]);
        // Tackle (33) at the foe, as the game's menu answers command 3
        let fight = (1u32 | 1 << 4 | 33 << 7).to_le_bytes();
        let mut cmds = Vec::new();
        let mut seq = 1;
        let mut answer: Vec<u8> = Vec::new();
        let mut panel_checked = false;
        let mut given = 0;
        let end = loop {
            assert!(seq < 40, "the battle never ended: {cmds:?}");
            let m = mailbox(seq, &answer);
            // as the glue: the Pokémon each time a new round is wanted (1 at the first wait for
            // the rarities, Engine 9; 2 at the set-up)
            let round = duo_host_wants_mons(host);
            if round != 0 && round != given {
                given = round;
                for (client, (bm, party)) in [(0, &tepig), (1, &patrat)] {
                    assert_eq!(
                        duo_host_add_mon(host, client, bm.as_ptr(), bm.len(), party.as_ptr(), party.len()),
                        0
                    );
                }
            }
            let kind = duo_host_step(host, m.as_ptr(), m.len(), &mut out);
            assert!(kind == 1 || kind == 2, "kind {kind}: {:?}", CStr::from_ptr(duo_last_error()));
            let (cmd, result) = (out.cmd, out.result);
            assert_eq!(duo_host_step(host, m.as_ptr(), m.len(), &mut out), 0, "one request per wait");
            if kind == 2 {
                assert_eq!(result, 1, "won");
                let m = mailbox(seq + 1, &answer);
                break duo_host_step(host, m.as_ptr(), m.len(), &mut out);
            }
            cmds.push(cmd);
            if cmd == 3 && !panel_checked {
                // Engine 7: the panel's numbers, made on a thread: null until they're ready
                let mut json = std::ptr::null_mut();
                for _ in 0..3000 {
                    json = duo_host_panel(host);
                    if !json.is_null() {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                assert!(!json.is_null(), "the panel's numbers within 3 s");
                let v: serde_json::Value = serde_json::from_str(&take(json)).unwrap();
                let tackle = &v["choosers"][0]["moves"][0];
                assert_eq!(tackle["id"], "tackle");
                let t = &tackle["targets"][0];
                assert_eq!(t["pos"], 1);
                assert_eq!(t["eff"], 1.0);
                assert!(t["min"].as_u64().unwrap() > 0 && t["min"].as_u64() <= t["max"].as_u64(), "{v}");
                assert!(v["mons"][1].get("hp").is_none(), "a foe's exact HP isn't shown");
                panel_checked = true;
            }
            answer = if cmd == 3 { fight.to_vec() } else { vec![0; 4] };
            seq += 1;
        };
        assert_eq!(end, 0, "nothing after the end");
        assert!(panel_checked);
        assert_eq!(cmds[..4], [1, 8, 3, 8], "set up, the opening, the question, the turn");
        assert_eq!(duo_host_finished(host), 1);
        let log = take(duo_host_take_log(host));
        assert!(log.contains("me chooses move 0"), "{log}");
        duo_host_free(host);
        duo_engine_free(engine);
    }
}

#[test]
fn pick_four_through_the_c_api() {
    assert_eq!(std::mem::size_of::<DuoPreviewMon>(), 12);
    // SAFETY (whole test): pointers come from the API and stay alive; the host is freed before
    // the engine; the picks are local arrays.
    unsafe {
        let engine = duo_engine_load(data_dir().as_ptr());
        let host = duo_host_new(engine, 1, 1, 3, 5, 1);
        assert!(!host.is_null());
        duo_host_set_foe(host, 156, 0); // Leader Cheren: Pick four from the table
        assert_eq!(duo_host_wants_mons(host), 1, "the parties are wanted at the first wait");
        duo_host_set_preview_wait(host, 1);
        let mut preview = std::mem::zeroed::<DuoTeamPreview>();
        assert_eq!(duo_host_team_preview(host, &mut preview), 0, "no preview before the first wait");
        assert_eq!(duo_host_set_team_preview(host, [0u8, 0].as_ptr(), 2), 0, "twice the same: refused");
        assert_eq!(duo_host_set_team_preview(host, [3u8, 0, 1, 2].as_ptr(), 4), 1);
        duo_host_set_pick_four(host, 0);
        // Pick four off: still wanted at the first wait (Engine 9: the rarities for command 1's
        // send-out messages)
        assert_eq!(duo_host_wants_mons(host), 1, "the first wait still reads the parties");
        assert_eq!(duo_host_team_preview(std::ptr::null(), &mut preview), -1);
        duo_host_free(host);
        duo_engine_free(engine);
    }
}

#[test]
fn a_battle_together_starts_on_both_games_through_the_c_api() {
    // Engine 5: the host's game makes the guest's requests; the guest's relay carries them out
    // SAFETY (whole test): pointers come from the API and stay alive; buffers are Vecs kept alive
    // during each call; the host is freed before the engine.
    unsafe {
        let engine = duo_engine_load(data_dir().as_ptr());
        assert!(!engine.is_null());
        assert!(
            duo_host_new_remote(engine, 0, 1, 3, 0, 1, 0, 0).is_null(),
            "a battle together has three clients"
        );
        let host = duo_host_new_remote(engine, 0, 1, 0b111, 5, 1, 0, 0);
        assert!(!host.is_null(), "{:?}", CStr::from_ptr(duo_last_error()));
        let guest = duo_guest_new();
        let mut out = std::mem::zeroed::<DuoHostRequest>();
        let mut m = mailbox(1, &[]);
        m[0x38] = 0b111;
        // the first wait: both teams are read (one Pokémon each: nothing to arrange), command 1
        assert_eq!(duo_host_wants_mons(host), 1);
        let tepig = game_mon(0, 498, 30, 88, 66, &[33]);
        let snivy = game_mon(6, 495, 30, 70, 65, &[33]);
        let patrat = game_mon(12, 504, 3, 16, 50, &[33]);
        for (client, (bm, party)) in [(0, &tepig), (1, &patrat), (2, &snivy)] {
            assert_eq!(duo_host_add_mon(host, client, bm.as_ptr(), bm.len(), party.as_ptr(), party.len()), 0);
        }
        assert_eq!(
            duo_host_step(host, m.as_ptr(), m.len(), &mut out),
            1,
            "{:?}",
            CStr::from_ptr(duo_last_error())
        );
        assert_eq!(out.cmd, 1);
        // the guest's copy of command 1 travels as text
        let mut buf = vec![0 as std::ffi::c_char; 16 * 1024];
        let n = duo_host_next_outgoing(host, buf.as_mut_ptr(), buf.len());
        assert!(n > 0);
        assert_eq!(duo_host_next_outgoing(host, buf.as_mut_ptr(), buf.len()), 0, "one piece");
        assert_eq!(duo_guest_receive(guest, buf.as_ptr()), 1);
        assert_eq!(duo_guest_receive(guest, c"not json".as_ptr()), 0);
        // the guest's relay at its first wait gets command 1, and asks for its Pokémon after
        assert_eq!(duo_guest_step(guest, m.as_ptr(), m.len(), &mut out), 1);
        assert_eq!(out.cmd, 1);
        assert!(duo_guest_wants_mons(guest) > 0, "its answer names its Pokémon");
        // the host waits for the guest's answer before it goes on (both games together)
        let m2 = {
            let mut m = mailbox(2, &[0; 4]);
            m[0x38] = 0b111;
            m
        };
        assert_eq!(duo_host_step(host, m2.as_ptr(), m2.len(), &mut out), 0, "waits for the guest");
        // the host's game leaves: both end as ran away
        duo_host_abandon(host);
        assert_eq!(duo_host_step(host, m2.as_ptr(), m2.len(), &mut out), 3);
        duo_guest_host_gone(guest);
        assert_eq!(duo_guest_step(guest, m2.as_ptr(), m2.len(), &mut out), 3);
        assert_eq!(duo_guest_finished(guest), 1);
        assert_eq!(duo_host_winner(host), -2);
        duo_guest_free(guest);
        duo_host_free(host);
        duo_engine_free(engine);
    }
}

/// The on-device files through the C API: a missing ROM fails cleanly with words, and on a
/// developer's Mac (build/Duotone.nds present) a whole run finishes at 100 % into a scratch
/// folder (build/ondevice-capi-test: ROM-made, never committed).
#[test]
fn on_device_files_through_the_c_api() {
    let missing = CString::new("/nonexistent/Duotone.nds").unwrap();
    let out = CString::new(format!("{}/../../build/ondevice-capi-test", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let verdict = take(unsafe { duo_ondevice_check_rom(missing.as_ptr()) });
    assert!(verdict.contains("\"ok\":false"), "{verdict}");
    assert_eq!(unsafe { duo_ondevice_needed(missing.as_ptr(), out.as_ptr()) }, 1);
    let job = unsafe { duo_ondevice_start(missing.as_ptr(), out.as_ptr()) };
    unsafe { duo_ondevice_free(std::ptr::null_mut()) };
    while unsafe { duo_ondevice_state(job) } == 0 {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(unsafe { duo_ondevice_state(job) }, -1);
    assert!(take(unsafe { duo_ondevice_error(job) }).contains("can't open"));
    unsafe { duo_ondevice_free(job) };

    let rom = format!("{}/../../build/Duotone.nds", env!("CARGO_MANIFEST_DIR"));
    if !std::path::Path::new(&rom).exists() {
        return;
    }
    let rom = CString::new(rom).unwrap();
    std::fs::create_dir_all(out.to_str().unwrap()).unwrap();
    let job = unsafe { duo_ondevice_start(rom.as_ptr(), out.as_ptr()) };
    let mut seen = vec![];
    while unsafe { duo_ondevice_state(job) } == 0 {
        seen.push(unsafe { duo_ondevice_progress(job) });
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(unsafe { duo_ondevice_state(job) }, 1, "{}", take(unsafe { duo_ondevice_error(job) }));
    assert_eq!(unsafe { duo_ondevice_progress(job) }, 100);
    assert!(seen.windows(2).all(|w| w[0] <= w[1]), "progress went backwards: {seen:?}");
    assert!(take(unsafe { duo_ondevice_summary(job) }).contains("\"kyurem\":true"));
    unsafe { duo_ondevice_free(job) };
    assert_eq!(unsafe { duo_ondevice_needed(rom.as_ptr(), out.as_ptr()) }, 0);
}
