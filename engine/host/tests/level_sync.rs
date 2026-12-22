//! **Level sync** (docs/PARTY_TIER.md "Built: branch 4"; GLOSSARY.md "Level sync"): a Pokémon
//! above its player's level cap battles at the cap, through `Host::step` with a pretend game.
//! The battles together are in tests/together.rs. Needs `make engine-setup` (the battle data).

use duo_engine::Engine;
use duo_engine_host::host::*;
use duo_engine_host::level_sync::{self, AtLevel, SyncedMon};
use duo_engine_host::translate::Mon;

mod pretend;
use pretend::solo::*;

const GROWL: u16 = 45;
const EMBER: u16 = 52;
const PROTECT: u16 = 182;

fn tepig(id: u8, level: u8) -> GameMon {
    mon(id, 498, 65, level, 66, &[TACKLE, GROWL, EMBER, PROTECT])
}

fn patrat(id: u8, level: u8) -> GameMon {
    mon(id, 504, 45, level, 50, &[TACKLE])
}

fn garchomp(id: u8, level: u8) -> GameMon {
    mon(id, 445, 108, level, 24, &[89]) // Earthquake
}

/// The engine and its data for the whole test run.
fn engine() -> (&'static Engine, &'static HostData) {
    // Rust note: `Box::leak` gives a value that lives for the rest of the program ('static), so
    // a host can borrow it past the function that made it (fine in a test).
    let engine: &'static Engine = Box::leak(Box::new(Engine::load_default().unwrap()));
    let data: &'static HostData = Box::leak(Box::new(HostData::new(engine).unwrap()));
    (engine, data)
}

fn wild_host(engine: &'static Engine, data: &'static HostData) -> Host<'static> {
    let mut setup = HostSetup::new(SETUP_WILD, RULE_SINGLE, CLIENTS_TWO);
    setup.seed = Some(7);
    let mut h = Host::new(engine, data, setup).unwrap();
    h.set_take_items(true);
    h
}

/// A wild single: `ours` against a Patrat Lv 2, Tackle until it faints, the relay (version 7:
/// level sync's `MonsCmd`) saying `cap`. The game, the end's Pokémon and the host's log.
fn wild_battle(ours: Vec<GameMon>, cap: u32, tweak: impl FnOnce(&mut Game)) -> (Game, Vec<EndMon>, String) {
    let (engine, data) = engine();
    let mut h = wild_host(engine, data);
    let mut game = Game::new(ours, vec![patrat(12, 2)], 1, vec![vec![Act::Fight(0, 1)]; 10]);
    game.level_cap = cap;
    game.version = LEVEL_SYNC_SINCE;
    tweak(&mut game);
    let (result, mons) = game.run(&mut h);
    let log = h.take_log().join("\n");
    assert_eq!(result, RESULT_WON, "{log}");
    (game, mons, log)
}

/// The EXP Tepig (Medium Slow) has at `level`.
fn tepig_exp(level: u8) -> u32 {
    let (_, data) = engine();
    data.lookup.exp_at(498, 0, level)
}

/// Gen 5's stat formula, written out here (IVs 31, no EVs, a neutral nature).
fn gen5_stat(base: u16, level: u32) -> u32 {
    (2 * u32::from(base) + 31) * level / 100 + 5
}

#[test]
fn stats_at_the_cap_are_the_games_formula() {
    let (_, data) = engine();
    let base = data.lookup.form_of(498, 0).unwrap().base;
    let real =
        Mon { ident: 0, species: 498, level: 30, hp: 70, max_hp: 85, ivs: [31; 6], ..Default::default() };
    let at = level_sync::at_level(&data.lookup, &real, 17);
    assert_eq!(at.level, 17);
    assert_eq!(at.max_hp, hp(u32::from(base.hp), 17), "the game's HP formula");
    let want = [base.atk, base.def, base.spa, base.spd, base.spe].map(|b| gen5_stat(b, 17));
    assert_eq!(at.stats, want, "Attack, Defense, Sp. Atk, Sp. Def, Speed at Lv 17");
    assert_eq!(at.hp, level_sync::synced_hp(70, 85, at.max_hp), "its HP's share kept");
    assert!(at.hp < at.max_hp && at.hp > 0);
}

#[test]
fn the_cap_rule_only_above_a_known_cap() {
    assert_eq!(level_sync::cap_level(30, 17, false), Some(17));
    assert_eq!(level_sync::cap_level(17, 17, false), None, "at the cap: its own level");
    assert_eq!(level_sync::cap_level(12, 17, false), None);
    assert_eq!(level_sync::cap_level(30, 17, true), None, "the cap turned off");
    assert_eq!(level_sync::cap_level(30, 0, false), None, "no cap known (an old relay)");
    assert_eq!(level_sync::cap_level(100, 100, false), None, "after the Champion: no cap");
}

#[test]
fn the_hp_rule_runs_the_shared_cases() {
    let text = include_str!("data/level_sync_hp_cases.json");
    let cases: serde_json::Value = serde_json::from_str(text).unwrap();
    let n = |c: &serde_json::Value, k: &str| c[k].as_u64().unwrap() as u16;
    for c in cases["share"].as_array().unwrap() {
        let got = level_sync::synced_hp(n(c, "hp"), n(c, "from_max"), n(c, "to_max"));
        assert_eq!(got, n(c, "expect"), "{}", c["name"]);
    }
    for c in cases["back"].as_array().unwrap() {
        let (synced_max, real_max, real_start) = (n(c, "synced_max"), n(c, "real_max"), n(c, "real_start"));
        let m = SyncedMon {
            ident: 0,
            client: 0,
            place: 0,
            real_level: 30,
            real_max_hp: real_max,
            real_hp: real_start,
            at: AtLevel {
                level: 17,
                max_hp: synced_max,
                hp: level_sync::synced_hp(real_start, real_max, synced_max),
                stats: [0; 5],
            },
        };
        assert_eq!(level_sync::real_hp(n(c, "hp"), &m), n(c, "expect"), "{}", c["name"]);
    }
}

#[test]
fn above_the_cap_it_battles_at_the_cap_and_comes_back_on_its_real_scale() {
    // a Tepig Lv 30 with no badge (cap 17), a little hurt: 61 of 85
    let real = GameMon { exp: tepig_exp(30), hp: 61, ..tepig(0, 30) };
    let real_max = real.max_hp;
    let (game, mons, log) = wild_battle(vec![real], 17, |_| {});
    // the relay's MonsCmd before command 1: level 17, the share kept
    assert_eq!(game.synced.len(), 1, "one MonsCmd\n{log}");
    let shown = &game.mons[0][0];
    assert_eq!(shown.level, 17, "the battle's screens show the cap");
    let synced_max = hp(65, 17);
    assert_eq!(shown.max_hp, synced_max);
    assert!(log.contains("level sync: Tepig (ID 0) Lv 30 battles at Lv 17 (our level cap)"), "{log}");
    // the end: its real EXP (everything banked, nothing shown, no EVs), HP on the real scale
    assert!(game.exp_shown.is_empty(), "no EXP shown past the cap: {:?}", game.exp_shown);
    assert!(game.evs_shown.is_empty(), "no EVs past the cap");
    assert_eq!(mons[0].exp, tepig_exp(30), "the EXP (so the level) stays its own");
    assert!(game.rewards[0].banked > 0, "the battle's EXP is banked");
    let start = level_sync::synced_hp(61, real_max, synced_max);
    let want = if shown.hp == start { 61 } else { level_sync::synced_hp(shown.hp, synced_max, real_max) };
    assert_eq!(mons[0].hp, want, "HP {}/{synced_max} shown -> {want}/{real_max}\n{log}", shown.hp);
    assert!(mons[0].hp <= real_max && mons[0].hp > 0);
    assert!(log.contains("level sync: ID 0 ends at HP"), "{log}");
}

#[test]
fn an_untouched_pokemon_keeps_its_exact_hp() {
    // the synced lead switches out at once (Protect then a switch is enough: it never takes a
    // hit), the bench Pokémon wins; the lead's 61 HP comes back as 61, not rounded up
    let real = GameMon { exp: tepig_exp(30), hp: 61, ..tepig(0, 30) };
    let partner = GameMon { exp: tepig_exp(12), ..tepig(1, 12) };
    let (_, mons, log) = wild_battle(vec![real, partner], 17, |g| {
        g.plan = vec![vec![Act::Switch(1)]];
        g.plan.extend(vec![vec![Act::Fight(0, 1)]; 10]);
    });
    let lead = mons.iter().find(|m| m.id == 0).expect("the lead's end");
    assert_eq!(lead.hp, 61, "{log}");
}

#[test]
fn at_or_below_the_cap_nothing_changes() {
    for (level, cap, off, why) in [
        (17, 17, false, "at the cap"),
        (12, 17, false, "below"),
        (30, 17, true, "cap off"),
        (30, 100, false, "no cap"),
    ] {
        let real = GameMon { exp: tepig_exp(level), ..tepig(0, level) };
        let (game, mons, log) = wild_battle(vec![real], cap, |g| g.level_cap_off = off);
        assert!(game.synced.is_empty(), "{why}: no MonsCmd\n{log}");
        assert_eq!(game.mons[0][0].level, level, "{why}");
        assert!(!log.contains("level sync:"), "{why}\n{log}");
        assert!(mons[0].hp <= game.mons[0][0].max_hp);
    }
}

#[test]
fn an_older_relay_battles_at_its_own_level() {
    // versions 4-6 know MonsCmd (VS's level 50) but their end would copy the synced numbers back:
    // no level sync before LEVEL_SYNC_SINCE (review F3)
    for version in [3, 4, LEVEL_SYNC_SINCE - 1] {
        let real = GameMon { exp: tepig_exp(30), ..tepig(0, 30) };
        let (game, mons, log) = wild_battle(vec![real], 17, |g| g.version = version);
        assert!(game.synced.is_empty(), "version {version}: no MonsCmd");
        assert_eq!(game.mons[0][0].level, 30);
        assert!(mons[0].hp <= game.mons[0][0].max_hp, "its own scale");
        let note = format!("level sync: the relay (version {version}) can't battle at the cap");
        assert!(log.contains(&note), "{log}");
    }
}

#[test]
fn a_pick_four_battle_syncs_before_the_preview_and_the_arrange() {
    // Leader Cheren: our six, two above the cap (17). The team preview shows them at the cap,
    // the MonsCmd goes before the arrange (its places are the party as the game built it)
    let (engine, data) = engine();
    let mut setup = HostSetup::new(SETUP_TRAINER, RULE_DOUBLE, CLIENTS_TWO);
    setup.seed = Some(7);
    let mut h = Host::new(engine, data, setup).unwrap();
    h.set_take_items(true);
    h.set_foe(Some(156), false);
    let ours = vec![garchomp(0, 40), tepig(1, 12), tepig(2, 30), tepig(3, 10), tepig(4, 10), tepig(5, 10)];
    let foes = vec![patrat(12, 13), patrat(13, 13)];
    let mut game = Game::new(ours, foes, 2, vec![]);
    game.level_cap = 17;
    game.version = LEVEL_SYNC_SINCE;
    h.set_preview_wait(true);
    for _ in 0..3 {
        assert_eq!(h.step(&game.snapshot()), None, "waiting for the player's picks");
    }
    let preview = h.team_preview().expect("a team preview");
    let levels: Vec<u8> = preview.ours.iter().map(|m| m.level).collect();
    assert_eq!(levels, [17, 12, 17, 10, 10, 10], "the preview shows the synced levels");
    assert_eq!(preview.ours[0].max_hp, hp(108, 17), "and their HP at the cap");
    h.set_team_preview(&[0, 2, 1, 3]).unwrap();
    let (_, mons) = game.run(&mut h);
    let log = h.take_log().join("\n");
    let order: Vec<u32> = h
        .sent
        .iter()
        .filter_map(|r| match r {
            Request::Send { cmd, .. } if *cmd == MONS_CMD || *cmd == ARRANGE_CMD || *cmd == ACMD_SETUP => {
                Some(*cmd)
            }
            _ => None,
        })
        .collect();
    assert_eq!(order, [MONS_CMD, ARRANGE_CMD, ACMD_SETUP], "{log}");
    let sent = &game.synced[0];
    assert_eq!(sent[0], 2, "two Pokémon synced");
    assert_eq!((sent[4], sent[5], sent[6]), (0, 0, 17), "client 0 place 0 at Lv 17");
    assert_eq!((sent[24], sent[25], sent[26]), (0, 2, 17), "client 0 place 2 at Lv 17");
    // the engine's team had them at the cap: the end's HP is on the real scale
    let chomp = mons.iter().find(|m| m.id == 0).unwrap();
    assert!(chomp.hp <= hp(108, 40), "{log}");
}

#[test]
fn the_marks_name_the_synced_pokemon() {
    let (engine, data) = engine();
    let mut h = wild_host(engine, data);
    let real = GameMon { exp: tepig_exp(30), ..tepig(0, 30) };
    let mut game =
        Game::new(vec![real, tepig(1, 10)], vec![patrat(12, 2)], 1, vec![vec![Act::Fight(0, 1)]; 10]);
    game.level_cap = 17;
    game.version = LEVEL_SYNC_SINCE;
    assert!(h.level_sync_marked().is_empty(), "nothing before the first wait");
    let _ = game.step_once(&mut h);
    assert_eq!(h.level_sync_marked(), [0], "the lead only (the other is below the cap)");
}
