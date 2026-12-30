//! **The Prodigy** (docs/BATTLE_ENGINE.md "The Prodigy"): its base stats, except HP, are part of the
//! way to its last form's. What it grows towards, who can have it, its words, and the one thing that
//! matters most: **the stats the screens show are the stats it battles with**, at every grade, level
//! and nature, with an Eviolite, after a level-up, and after Transform and Baton Pass.

mod affix_support;

use affix_support::{damage_to, engine, has, mon, play, start, with};
use battler::battle::{MonContext, core_battle_actions};
use battler::{MonData, StatTable};
use duo_engine::affixes::holder::towards;
use duo_engine::affixes::{self, Affixes, Body, Dice, Holder, Kind, Ratio};
use duo_engine::ai::seen::Seen;
use duo_engine::ai::view::{fair_copy, internal};
use duo_engine::currency::{self, Job, NotAble, Target};
use duo_engine::names::Names;
use duo_engine::party::{MoveSlot, PartyMon, Stats, TrainedBy};
use duo_engine::record::Record;
use duo_engine::stats::stats_for;
use duo_engine::{Battle, Format};
use serde_json::{Value, json};

const RALTS: u16 = 280;
const KIRLIA: u16 = 281;
const GARDEVOIR: u16 = 282;
const GALLADE: u16 = 475;
const EEVEE: u16 = 133;
const TYROGUE: u16 = 236;
const SCYTHER: u16 = 123;
const TEPIG: u16 = 498;
const PIGNITE: u16 = 499;
const EMBOAR: u16 = 500;

fn prodigy(grade: u8) -> Affixes {
    let id = affix_support::def("prodigy").id;
    Affixes { rarity: 3, ids: vec![id], grades: vec![grade], veteran_type: None, ..Default::default() }
}

fn holder(species: u16, gender: u8, pid: u32) -> Holder<'static> {
    Holder { species, gender, pid, ..Default::default() }
}

fn last(species: u16, gender: u8, pid: u32) -> Option<u16> {
    holder(species, gender, pid).last_form().map(|l| l.species)
}

/// Many Pokémon IDs, the same every run.
fn pids() -> impl Iterator<Item = u32> {
    let mut dice = Dice::new(41);
    (0..2_000).map(move |_| dice.roll() as u32)
}

/// Every (species, form) the name table has.
fn every_form(names: &Names) -> Vec<(u16, u8)> {
    names.species_forms()
}

// --- what it grows towards ---------------------------------------------------------------------

#[test]
fn one_last_form_is_that_one_at_every_stage() {
    for pid in pids().take(50) {
        assert_eq!(last(TEPIG, 0, pid), Some(EMBOAR));
        assert_eq!(last(PIGNITE, 1, pid), Some(EMBOAR));
        assert_eq!(last(EMBOAR, 0, pid), None, "it can't evolve any more");
        assert_eq!(last(0, 0, pid), None, "a species the list doesn't know");
        assert_eq!(last(128, 0, pid), None, "a Tauros never evolved");
        // Shedinja only appears beside the Ninjask: a Nincada becomes that
        assert_eq!(last(290, 0, pid), Some(291));
    }
}

#[test]
fn several_last_forms_are_one_per_pokemon_and_all_come() {
    for (species, count) in [(EEVEE, 8), (TYROGUE, 3), (RALTS, 2)] {
        let mut came = std::collections::BTreeMap::new();
        for pid in pids() {
            let one = last(species, 0, pid).unwrap();
            assert_eq!(last(species, 0, pid), Some(one), "asked again: the same");
            *came.entry(one).or_insert(0u32) += 1;
        }
        assert_eq!(came.len(), count, "{came:?}");
        let even = 2_000 / count as u32;
        assert!(came.values().all(|n| (even / 2..even * 2).contains(n)), "none is rare: {came:?}");
    }
    // a middle form still grows towards what it did
    for pid in pids() {
        assert_eq!(last(RALTS, 0, pid), last(KIRLIA, 0, pid));
    }
    // the pick for one Pokémon, written down: another one here would change every Eevee caught
    let picks: Vec<u16> = (1..=8).map(|pid| last(EEVEE, 0, pid).unwrap()).collect();
    assert_eq!(picks, EEVEE_PICKS);
}
const EEVEE_PICKS: [u16; 8] = [135, 471, 470, 136, 136, 134, 700, 471];

/// **What every caught Pokémon grows towards, for good** (from 0.3.0 on): nothing in its record says
/// it, so another list of last forms, another order or other dice would change its stats. Every
/// species to 721, one last form or eight, each gender, many Pokémon IDs, in one number.
/// **Never write a new number here.** A species that could not evolve before and now can goes into
/// `FIRST_LATER`; anything else that breaks this breaks saves (tools/engine/species_lines.py keeps
/// the lists as they are).
#[test]
fn the_last_form_of_every_caught_pokemon_is_fixed() {
    const FIRST_LATER: &[u16] = &[];
    const FIXED: u64 = 0x6A9A_CC4A_4DE3_9DD7;
    let mut hash = 0xCBF2_9CE4_8422_2325_u64; // FNV-1a
    for species in (1..=721).filter(|s| !FIRST_LATER.contains(s)) {
        for gender in 0..=2 {
            for pid in pids().take(32) {
                for byte in last(species, gender, pid).unwrap_or(0).to_le_bytes() {
                    hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3);
                }
            }
        }
    }
    assert_eq!(hash, FIXED, "caught Pokémon would grow towards something else");
}

#[test]
fn a_pokemon_never_grows_towards_what_it_cant_become() {
    for pid in pids() {
        // a female Ralts can't be a Gallade; only a female Combee evolves; a Burmy by its gender
        assert_eq!(last(RALTS, 1, pid), Some(GARDEVOIR));
        assert!(matches!(last(RALTS, 0, pid), Some(GARDEVOIR | GALLADE)));
        assert_eq!((last(415, 0, pid), last(415, 1, pid)), (None, Some(416)));
        assert_eq!((last(412, 0, pid), last(412, 1, pid)), (Some(414), Some(413)));
        // Wurmple: the game's own rule ((PID >> 16) % 10 < 5 = Silcoon)
        let silcoon = (pid >> 16) % 10 < 5;
        assert_eq!(last(265, 0, pid), Some(if silcoon { 267 } else { 269 }));
        assert_eq!((last(266, 0, pid), last(268, 0, pid)), (Some(267), Some(269)));
    }
}

#[test]
fn a_form_goes_on_in_the_last_form_that_has_it() {
    let base = |species, form, gender| {
        let h = Holder { species, form, gender, ..Default::default() };
        h.last_form().unwrap().base
    };
    // a Burmy's cloak: Wormadam's three have their own base stats
    let cloaks = [0, 1, 2].map(|form| base(412, form, 1));
    assert_eq!(cloaks[1], [60, 79, 105, 36, 59, 85], "Sandy");
    assert!(cloaks[0] != cloaks[1] && cloaks[1] != cloaks[2] && cloaks[0] != cloaks[2]);
    // a Pumpkaboo's size
    assert_ne!(base(710, 0, 0), base(710, 3, 0));
    // a Shellos's colour changes nothing, and Raichu has no form of a dressed-up Pikachu
    assert_eq!(base(422, 1, 0), base(422, 0, 0));
    assert_eq!(base(25, 3, 1), base(25, 0, 1));
}

// --- the base stats ----------------------------------------------------------------------------

#[test]
fn half_three_quarters_all_of_the_way_and_hp_stays() {
    let base = |grade| prodigy(grade).base_stats(&holder(TEPIG, 0, 7)).unwrap().1;
    // Tepig 65 63 45 45 45 45 -> Emboar 110 123 65 65 100 65
    assert_eq!(base(1), [65, 93, 55, 55, 72, 55]); // 72.5 rounded down
    assert_eq!(base(2), [65, 108, 60, 60, 86, 60]); // 86.25
    assert_eq!(base(3), [65, 123, 65, 65, 100, 65]);
    assert!(prodigy(3).base_stats(&holder(EMBOAR, 0, 7)).is_none(), "at its last form: its own");
    assert!(Affixes::default().base_stats(&holder(TEPIG, 0, 7)).is_none());
}

/// Decided by Playwright, 2026-12-27: **it only ever raises a stat.** Every species that can have it, at
/// every grade, stat by stat: never under its own, all of the way at grade 3 where the last form's is
/// higher, exactly its own where that is lower. Each of the five stats has species that show it.
#[test]
fn it_never_lowers_a_stat() {
    let (half, all) = (Ratio { num: 1, den: 2 }, Ratio { num: 1, den: 1 });
    // a Scyther's Speed, 105, against a Scizor's 65; its Attack, 110, against 130
    assert_eq!([half, all].map(|part| towards(105, 65, part)), [105, 105]);
    assert_eq!([half, all].map(|part| towards(110, 130, part)), [120, 130]);
    assert_eq!(prodigy(3).base_stats(&holder(SCYTHER, 0, 1)).unwrap().1, [70, 130, 100, 105, 55, 80]);
    let mut kept = [0u32; 6];
    for (species, form) in every_form(&Names::builtin().unwrap()) {
        for (gender, pid) in [(0, 1), (1, 1), (0, 2)] {
            let h = Holder { species, form, gender, pid, ..Default::default() };
            let (Some(own), Some(last)) = (h.own_base(), h.last_form()) else { continue };
            for grade in 1..=3 {
                let got = prodigy(grade).base_stats(&h).unwrap().1;
                assert_eq!(got[0], own[0], "species {species}: HP");
                for stat in 1..6 {
                    let what = format!("species {species} form {form}, grade {grade}, stat {stat}");
                    assert!(got[stat] >= own[stat], "{what}: lowered");
                    if last.base[stat] <= own[stat] {
                        assert_eq!(got[stat], own[stat], "{what}");
                        kept[stat] += u32::from(last.base[stat] < own[stat]);
                    } else if grade == 3 {
                        assert_eq!(got[stat], last.base[stat], "{what}");
                    }
                }
            }
        }
    }
    assert!(kept[1..].iter().all(|&n| n > 0), "each stat has a species whose last form's is lower: {kept:?}");
}

/// The file's base stats are the ones the battle has, for every species in it.
#[test]
fn the_files_base_stats_are_the_battles() {
    let names = Names::builtin().unwrap();
    let (dex, mut seen) = (engine().dex().unwrap(), 0);
    for (species, form) in every_form(&names) {
        let h = Holder { species, form, ..Default::default() };
        let Some(own) = h.own_base() else { continue };
        let name = names.species(species, form).unwrap();
        let data = dex.species.get(name).unwrap();
        let b = &data.data.base_stats;
        let battle = [b.hp, b.atk, b.def, b.spe, b.spa, b.spd];
        assert_eq!(own.map(u16::from), battle, "{name}");
        seen += 1;
    }
    assert!(seen > 600, "{seen}");
}

// --- who has it --------------------------------------------------------------------------------

#[test]
fn only_a_pokemon_that_can_evolve_rolls_it() {
    let def = affix_support::def("prodigy");
    let came = |h: &Holder, tier| {
        (0..4_000).filter(|&s| affixes::roll_set(tier, h, &mut Dice::new(s)).ids.contains(&def.id)).count()
    };
    assert_eq!(def.kind, Kind::Suffix);
    let tepig = holder(TEPIG, 0, 7);
    assert!(came(&tepig, 3) > 20);
    assert_eq!(came(&tepig, 1), 0, "rare: a Trained Pokémon never has it");
    for h in [holder(EMBOAR, 0, 7), holder(415, 0, 7), holder(128, 0, 7), Holder::default()] {
        assert_eq!(came(&h, 3) + came(&h, 4), 0, "{h:?}");
    }
    // a currency item asks the same: one more, one for another, all again
    let two = affixes::from_keys("legendary", &["swift".into(), "dialga".into()], &Names::builtin().unwrap());
    let (two, emboar) = (two.unwrap(), holder(EMBOAR, 0, 7));
    let t = affixes::table();
    let mut got = 0;
    for seed in 0..3_000 {
        for (h, may) in [(&tepig, true), (&emboar, false)] {
            let sets =
                [t.add_one(&two, h, &mut Dice::new(seed)), t.reroll_one(&two, h, &mut Dice::new(seed))];
            let has = sets.iter().flatten().any(|a| a.ids.contains(&def.id));
            assert!(may || !has);
            got += u32::from(has);
        }
    }
    assert!(got > 5, "{got}");
}

#[test]
fn it_stays_when_its_pokemon_evolves() {
    // the affixes are bytes of the record: an evolution changes the species, not them
    let set = prodigy(2);
    let raised = affixes::table().raise(&set, 4, &holder(EMBOAR, 0, 7), &mut Dice::new(3));
    assert!(raised.ids.contains(&set.ids[0]) && raised.grade(set.ids[0]) == Some(2));
}

// --- its words ---------------------------------------------------------------------------------

#[test]
fn it_names_its_last_form_and_says_when_it_does_nothing() {
    let words = |grade, h: &Holder| prodigy(grade).strengths(h, Some(&Stats::all(252))).remove(0);
    let tepig = holder(TEPIG, 0, 7);
    let at = |grade| words(grade, &tepig).detail;
    assert_eq!(at(1), "Its stats, except HP, are half of the way to Emboar's.");
    assert_eq!(at(2), "Its stats, except HP, are 75% of the way to Emboar's.");
    assert_eq!(at(3), "Its stats, except HP, are at least as good as Emboar's.");
    let s = words(2, &tepig);
    assert_eq!((s.name.as_str(), s.text, s.split.as_str(), s.now.as_str()), ("the Prodigy II", None, "", ""));
    // an Eevee's is the one its ID picks
    let eevee = holder(EEVEE, 0, 12);
    assert!(words(1, &eevee).detail.contains(eevee.last_form().unwrap().name));
    // at its last form: the same words with and without Shift
    let done = words(3, &holder(EMBOAR, 0, 7));
    assert_eq!(done.detail, "It is at its last form, so this does nothing now.");
    assert_eq!(done.text.as_deref(), Some(done.detail.as_str()));
    // no word is left to fill in for any species
    for (species, form) in every_form(&Names::builtin().unwrap()) {
        for gender in 0..3 {
            let h = Holder { species, form, gender, pid: 99, ..Default::default() };
            assert!(!words(1, &h).detail.contains('%'));
        }
    }
}

// --- the Startled Heart ------------------------------------------------------------------------

const COMBEE: u16 = 415;

/// The Startled Heart used on this set, on this Pokémon.
fn heart(set: &Affixes, h: &Holder, seed: u64) -> Result<Affixes, NotAble> {
    let on = Target { affixes: set, egg: false, affixes_off: false, holder: *h };
    let used = currency::apply(Job::RaiseGrade, on, &mut Dice::new(seed));
    assert_eq!(currency::verdict(Job::RaiseGrade, on), used.as_ref().map(|_| ()).map_err(|&why| why));
    used
}

/// For every species, form and gender: the heart raises a Prodigy exactly when its words don't say that
/// it does nothing, and then the grade more changes its stats.
#[test]
fn the_heart_raises_it_only_where_it_does_something() {
    let (mut raised, mut idle) = (0, 0);
    for (species, form) in every_form(&Names::builtin().unwrap()) {
        for gender in 0..3 {
            let h = Holder { species, form, gender, pid: 99, ..Default::default() };
            for grade in 1..=2 {
                let set = prodigy(grade);
                if set.strengths(&h, None)[0].detail == "It is at its last form, so this does nothing now." {
                    assert_eq!(heart(&set, &h, 1), Err(NotAble::AtTop), "{species} form {form}");
                    idle += 1;
                } else {
                    let after = heart(&set, &h, 1).unwrap();
                    assert_eq!(after.grade(set.ids[0]), Some(grade + 1));
                    let base = |a: &Affixes| a.base_stats(&h).unwrap().1;
                    assert_ne!(base(&after), base(&set), "{species} form {form}: nothing gained");
                    raised += 1;
                }
            }
        }
    }
    assert!(raised > 1_000 && idle > 1_000, "{raised} {idle}");
}

/// It isn't the last form that counts but whether this one can still evolve: only a female Combee can,
/// and a Tauros never could.
#[test]
fn the_heart_asks_whether_this_pokemon_can_still_evolve() {
    assert!(heart(&prodigy(1), &holder(COMBEE, 1, 7), 1).is_ok());
    for h in [holder(COMBEE, 0, 7), holder(128, 0, 7), holder(EMBOAR, 0, 7)] {
        assert_eq!(heart(&prodigy(1), &h, 1), Err(NotAble::AtTop), "{}", h.species);
    }
    assert_eq!(heart(&prodigy(3), &holder(TEPIG, 0, 7), 1), Err(NotAble::AtTop), "at its top grade");
}

/// Beside others it is passed over, and the luck is shared by those that can rise.
#[test]
fn the_heart_never_picks_an_idle_prodigy() {
    let mut set = prodigy(1);
    set.ids.extend([4, 27]);
    set.grades.extend([1, 1]);
    let risen = |h: &Holder| {
        let mut came = std::collections::BTreeMap::new();
        for seed in 0..600 {
            let after = heart(&set, h, seed).unwrap();
            let id = *set.ids.iter().find(|&&id| after.grade(id) == Some(2)).unwrap();
            *came.entry(id).or_insert(0) += 1;
        }
        came
    };
    let (tepig, emboar) = (risen(&holder(TEPIG, 0, 7)), risen(&holder(EMBOAR, 0, 7)));
    assert_eq!(tepig.keys().copied().collect::<Vec<_>>(), [4, 27, set.ids[0]]);
    assert_eq!(emboar.keys().copied().collect::<Vec<_>>(), [4, 27]);
    assert!(emboar.values().all(|&n| n > 240), "{emboar:?}");
}

// --- the screens' numbers are the battle's -----------------------------------------------------

/// A Pokémon as the game keeps it, with the stats the game itself works out for it.
fn party_mon(species: u16, form: u8, seed: u64, affixes: Affixes) -> PartyMon {
    let mut dice = Dice::new(seed);
    let mut six = |most| {
        let mut one = || dice.below(most) as u16;
        Stats { hp: one(), atk: one(), def: one(), spa: one(), spd: one(), spe: one() }
    };
    let (ivs, evs) = (six(32), six(86)); // (at most 510 EVs in all)
    let level = 1 + dice.below(100) as u8;
    PartyMon {
        species,
        form,
        level,
        gender: dice.below(2) as u8,
        nature: dice.below(25) as u8,
        ability: 1,
        moves: vec![MoveSlot { id: 150, pp: 40, pp_ups: 0 }], // Splash
        ivs,
        evs,
        hp: 9_999,
        affixes,
        pid: dice.roll() as u32,
        ..Default::default()
    }
}

fn game_order(s: &Stats) -> [u8; 6] {
    [s.hp, s.atk, s.def, s.spe, s.spa, s.spd].map(|v| v as u8)
}

/// What every screen shows for it (`duo_mon_affix_stats` hands over the same).
fn shown(pm: &PartyMon) -> [u16; 6] {
    let (ivs, evs) = (game_order(&pm.ivs), game_order(&pm.evs));
    let own = pm.holder(&[]).own_base().unwrap();
    let stats = stats_for(pm.species, own, ivs, evs, pm.nature, pm.level);
    let body = Body { holder: pm.holder(&[]), level: pm.level, nature: pm.nature, ivs, evs, stats };
    affixes::lasting_stats(&pm.affixes, &body, true).stats
}

/// One of a side's Pokémon inside the battle, as it is now.
fn inside<T>(battle: &mut Battle, who: &str, slot: usize, read: impl Fn(&mut MonContext) -> T) -> T {
    let core = internal(battle);
    let player = core.player_index_by_id(who).unwrap();
    let handle = *core.player(player).unwrap().mon_handles().nth(slot).unwrap();
    let mut context = core.context();
    read(&mut context.mon_context(handle).unwrap())
}

/// The stats a side's Pokémon has in the battle now (before stages), in the game's order.
fn in_battle(battle: &mut Battle, who: &str, slot: usize) -> [u16; 6] {
    inside(battle, who, slot, |context| {
        let (mon, s) = (context.mon(), &context.mon().volatile_state.stats);
        [mon.max_hp, s.atk, s.def, s.spe, s.spa, s.spd]
    })
}

fn battle_of(mine: &MonData, seed: u64) -> Battle<'static> {
    let mine = serde_json::to_value(mine).unwrap();
    start(Format::Singles, vec![mine], vec![mon("X", "Snorlax", &["Splash"], &[])], seed)
}

#[test]
fn every_screens_stats_are_the_battles() {
    let (names, dex) = (Names::builtin().unwrap(), engine().dex().unwrap());
    let mut checked = 0;
    // (not the forms only a held item keeps: without it battler starts them in the plain one)
    for (n, (species, form)) in every_form(&names).into_iter().enumerate() {
        let h = Holder { species, form, ..Default::default() };
        if h.own_base().is_none()
            || names.species(species, form).is_none_or(|n| n.contains("Mega") || n.ends_with("-Origin"))
        {
            continue;
        }
        let mut pm = party_mon(species, form, n as u64, prodigy(1 + (n % 3) as u8));
        // (a gender its species has: battler checks)
        pm.gender = match dex.species.get(names.species(species, form).unwrap()).unwrap().data.gender_ratio {
            0 => 0,
            254 => 1,
            255 => 2,
            _ => pm.gender,
        };
        let team = pm.to_battler(&names, TrainedBy::Player).unwrap();
        let mut battle = battle_of(&team, 1);
        assert_eq!(in_battle(&mut battle, "me", 0), shown(&pm), "{} form {form}: {pm:?}", team.species);
        checked += 1;
    }
    assert!(checked > 500, "{checked}");
}

#[test]
fn a_factor_of_another_affix_goes_on_the_raised_stat() {
    let names = Names::builtin().unwrap();
    let swift = affix_support::def("swift");
    let mut pm = party_mon(TEPIG, 0, 3, prodigy(3));
    let raised = shown(&pm);
    pm.affixes.ids.insert(0, swift.id);
    pm.affixes.grades.insert(0, 1);
    pm.evs = Stats::default();
    let mut plain = pm.clone();
    plain.affixes = prodigy(3);
    let (both, only) = (shown(&pm), shown(&plain));
    assert_ne!(raised, only, "(its EVs were taken away)");
    let factor = swift.number("factor", 1, 0).unwrap();
    assert_eq!(u64::from(both[3]), u64::from(only[3]) * factor.num / factor.den);
    let mut battle = battle_of(&pm.to_battler(&names, TrainedBy::Player).unwrap(), 1);
    assert_eq!(
        in_battle(&mut battle, "me", 0)[3],
        only[3],
        "(the Swift is a rule: the battle's stat has it on top)"
    );
}

/// A record from before 0.3.0 (no such affix, no ID in the recorded party) battles as it did.
#[test]
fn a_pokemon_without_it_battles_as_before() {
    let names = Names::builtin().unwrap();
    let mut old = serde_json::to_value(party_mon(TEPIG, 0, 3, Affixes::default())).unwrap();
    old.as_object_mut().unwrap().remove("pid");
    let pm: PartyMon = serde_json::from_value(old).unwrap();
    assert_eq!(pm.pid, 0);
    let team = pm.to_battler(&names, TrainedBy::Player).unwrap();
    assert!(team.base_stats.is_none());
    assert!(serde_json::to_value(&team).unwrap().get("base_stats").is_none_or(Value::is_null));
}

// --- in the battle -----------------------------------------------------------------------------

/// The Prodigy's team member at level 50 with a move, all neutral.
fn fighter(species: u16, grade: u8, moves: &[u16]) -> MonData {
    let pm = PartyMon {
        species,
        level: 50,
        experience: 125_000,
        ability: 1,
        ivs: Stats::all(31),
        hp: 9_999,
        moves: moves.iter().map(|&id| MoveSlot { id, pp: 20, pp_ups: 0 }).collect(),
        affixes: if grade == 0 { Affixes::default() } else { prodigy(grade) },
        pid: 7,
        ..Default::default()
    };
    pm.to_battler(&Names::builtin().unwrap(), TrainedBy::Player).unwrap()
}

fn value(m: &MonData) -> Value {
    serde_json::to_value(m).unwrap()
}

/// Damage a Machamp's Karate Chop does to this Pokémon, summed over seeds.
fn hurt(m: &Value) -> u32 {
    let foe = || vec![with(mon("X", "Machamp", &["Karate Chop"], &[]), "level", json!(100))];
    (0..20)
        .map(|seed| {
            let log = play(Format::Singles, vec![m.clone()], foe(), &[("move 0", "move 0")], seed);
            let who = m["name"].as_str().unwrap();
            damage_to(&log, who).iter().sum::<u32>()
        })
        .sum()
}

#[test]
fn an_eviolite_counts_on_the_raised_defenses() {
    // Tepig's Defense 45 -> 65 at grade 3: an Eviolite is another half more, on both
    let hold = |grade, item: Option<&str>| {
        // (level 100: hits big enough that rounding hides nothing)
        let mut m = with(value(&fighter(TEPIG, grade, &[150])), "level", json!(100));
        m["item"] = json!(item);
        f64::from(hurt(&m))
    };
    let (plain, raised) = (hold(0, None), hold(3, None));
    let (plain_e, raised_e) = (hold(0, Some("Eviolite")), hold(3, Some("Eviolite")));
    assert!(raised < plain * 0.85, "{raised} {plain}");
    for (with, without) in [(plain_e, plain), (raised_e, raised)] {
        assert!((with / without - 2.0 / 3.0).abs() < 0.05, "{with} / {without}");
    }
}

#[test]
fn a_level_up_in_the_battle_keeps_it() {
    let names = Names::builtin().unwrap();
    for seed in 0..20 {
        let mut pm = party_mon(TEPIG, 0, seed, prodigy(1 + (seed % 3) as u8));
        pm.level = pm.level.min(97);
        let mut battle = battle_of(&pm.to_battler(&names, TrainedBy::Player).unwrap(), 1);
        for level in [pm.level + 1, pm.level + 3] {
            inside(&mut battle, "me", 0, |context| core_battle_actions::level_up(context, level).unwrap());
            assert_eq!(in_battle(&mut battle, "me", 0), shown(&PartyMon { level, ..pm.clone() }), "{level}");
        }
    }
}

#[test]
fn transform_copies_what_it_sees_and_a_transformed_one_has_the_others() {
    // a Ditto copies a Prodigy: the raised stats
    let tepig = fighter(TEPIG, 3, &[150]);
    let ditto = with(mon("D", "Ditto", &["Transform"], &[]), "ability", json!("Limber"));
    let mut battle = start(Format::Singles, vec![value(&tepig)], vec![ditto], 1);
    battle.choose("me", "move 0").unwrap();
    battle.choose("foe", "move 0").unwrap();
    let (mine, theirs) = (in_battle(&mut battle, "me", 0), in_battle(&mut battle, "foe", 0));
    assert_eq!(mine[1..], theirs[1..], "all but HP");
    let pm = PartyMon { species: TEPIG, level: 50, ivs: Stats::all(31), pid: 7, ..Default::default() };
    assert_eq!(mine, shown(&PartyMon { affixes: prodigy(3), ..pm.clone() }));
    assert_ne!(mine, shown(&pm));

    // a Prodigy that turns into a Snorlax has a Snorlax's stats: not its last form's, not raised
    let copier = fighter(TEPIG, 3, &[144]); // Transform
    let snorlax = mon("X", "Snorlax", &["Splash"], &[]);
    let mut battle = start(Format::Singles, vec![value(&copier)], vec![snorlax], 1);
    battle.choose("me", "move 0").unwrap();
    battle.choose("foe", "move 0").unwrap();
    assert_eq!(in_battle(&mut battle, "me", 0)[1..], in_battle(&mut battle, "foe", 0)[1..]);
}

#[test]
fn a_baton_pass_gives_stages_not_stats_and_switching_back_keeps_them() {
    let tepig = fighter(TEPIG, 3, &[226, 14]); // Baton Pass, Swords Dance
    let other = fighter(TEPIG, 0, &[150]);
    let mut other = value(&other);
    other["name"] = json!("Other");
    let foe = vec![mon("X", "Snorlax", &["Splash"], &[])];
    let mut battle = start(Format::Singles, vec![value(&tepig), other], foe, 1);
    let before = in_battle(&mut battle, "me", 0);
    let plain = in_battle(&mut battle, "me", 1);
    assert!(before[1] > plain[1]);
    for (mine, theirs) in [("move 1", "move 0"), ("move 0", "move 0"), ("switch 1", "")] {
        battle.choose("me", mine).unwrap();
        if !theirs.is_empty() {
            battle.choose("foe", theirs).unwrap();
        }
    }
    let passed = inside(&mut battle, "me", 1, |c| (c.mon().active, c.mon().volatile_state.boosts.atk));
    assert_eq!(passed, (true, 2));
    assert_eq!(in_battle(&mut battle, "me", 1), plain, "the one that came in has its own stats");
    battle.choose("me", "switch 0").unwrap();
    battle.choose("foe", "move 0").unwrap();
    assert_eq!(in_battle(&mut battle, "me", 0), before, "back in: still the Prodigy's");
}

/// A recorded battle (a debug report's `battle-N.json`) of two Pokémon that attack each other.
fn recorded(mine: &MonData) -> Record {
    let mut battle = battle_of(mine, 11);
    for _ in 0..6 {
        for p in battle.waiting_for() {
            battle.choose(&p, "randomall").unwrap();
        }
    }
    battle.record().unwrap()
}

/// Takes `base_stats` out of every team member of a record, as one from before 0.3.0 has none.
fn without_the_field(record: &Record) -> Value {
    fn strip(v: &mut Value) {
        match v {
            Value::Object(o) => {
                o.remove("base_stats");
                o.values_mut().for_each(strip);
            }
            Value::Array(a) => a.iter_mut().for_each(strip),
            _ => {}
        }
    }
    let mut value = serde_json::to_value(record).unwrap();
    strip(&mut value);
    value
}

/// battler's new field (`MonData::base_stats`): a Pokémon without it, or a record that has never heard of
/// it, battles line for line as before; a Prodigy's record carries it and replays the same.
#[test]
fn records_with_and_without_own_base_stats_replay() {
    let plain = fighter(TEPIG, 0, &[53, 33]); // Flamethrower, Tackle
    let record = recorded(&plain);
    let old: Record = serde_json::from_value(without_the_field(&record)).unwrap();
    let replay = engine().replay(&old).unwrap();
    assert!(replay.same && replay.log == record.log, "{:?}", replay.divergence);
    // the species' own base stats, written out, are no change either
    let own = holder(TEPIG, 0, 7).own_base().unwrap().map(u16::from);
    let table = StatTable { hp: own[0], atk: own[1], def: own[2], spe: own[3], spa: own[4], spd: own[5] };
    let written = MonData { base_stats: Some(table), ..plain };
    assert_eq!(recorded(&written).log, record.log);
    // a Prodigy's: through JSON and back, the same battle; without the field another one
    let record = recorded(&fighter(TEPIG, 3, &[53, 33]));
    let back: Record = serde_json::from_str(&serde_json::to_string(&record).unwrap()).unwrap();
    assert!(engine().replay(&back).unwrap().same);
    let lost: Record = serde_json::from_value(without_the_field(&record)).unwrap();
    assert!(!engine().replay(&lost).unwrap().same, "(so the field does matter)");
}

#[test]
fn the_battle_says_nothing_about_it() {
    let m = value(&fighter(TEPIG, 3, &[150]));
    let foe = vec![mon("X", "Snorlax", &["Splash"], &[])];
    let log = play(Format::Singles, vec![m], foe, &[("move 0", "move 0")], 1);
    assert!(!has(&log, "Affix prodigy"));
}

/// Our formula and battler's are the same one, at the edges too.
#[test]
fn the_formula_is_battlers() {
    let names = Names::builtin().unwrap();
    let mut dice = Dice::new(9);
    for _ in 0..5_000 {
        let mut six = |most: u64| -> [u8; 6] { std::array::from_fn(|_| dice.below(most) as u8) };
        let (base, ivs, evs) = (six(256), six(32), six(256));
        let (nature, level) = (dice.below(25) as u8, 1 + dice.below(100) as u8);
        let table = |[hp, atk, def, spe, spa, spd]: [u8; 6]| StatTable {
            hp: hp.into(),
            atk: atk.into(),
            def: def.into(),
            spa: spa.into(),
            spd: spd.into(),
            spe: spe.into(),
        };
        let nature_of = names.nature(nature).unwrap();
        let b =
            battler::battle::calculate_mon_stats(&table(base), &table(ivs), &table(evs), level, nature_of);
        let ours = stats_for(1, base, ivs, evs, nature, level);
        assert_eq!(
            ours,
            [b.hp, b.atk, b.def, b.spe, b.spa, b.spd],
            "{base:?} {ivs:?} {evs:?} {nature} {level}"
        );
    }
}

/// The other side can't know: in the AI's fair copy the player's Prodigy has the stats of a plain one
/// of its species, and the AI's own keeps what it has.
#[test]
fn the_foes_ai_never_knows() {
    let team = |grade: Option<u8>| {
        let affixes = grade.map_or_default(prodigy);
        let pm = PartyMon { affixes, ..tepig_for_the_ai() };
        serde_json::to_value(pm.to_battler(&Names::builtin().unwrap(), TrainedBy::Player).unwrap()).unwrap()
    };
    let copy_of = |grade| {
        let mut battle = start(Format::Singles, vec![team(grade)], vec![team(grade)], 5);
        let real = in_battle(&mut battle, "me", 0);
        let mut copy = fair_copy(&battle, "me", &Seen::new(), 1).unwrap();
        (real, in_battle(&mut copy, "me", 0), in_battle(&mut copy, "foe", 0))
    };
    let (plain, guessed_plain, _) = copy_of(None);
    let (raised, guessed, own) = copy_of(Some(3));
    assert_ne!(raised, plain, "it does something in this battle");
    assert_eq!(guessed, guessed_plain, "the AI sees any Tepig");
    assert_eq!(own, raised, "and knows its own");
}

fn tepig_for_the_ai() -> PartyMon {
    PartyMon {
        species: TEPIG,
        level: 50,
        ability: 66,
        hp: 9_999,
        ivs: Stats::all(31),
        moves: vec![MoveSlot { id: 33, pp: 35, pp_ups: 0 }],
        pid: 77,
        ..Default::default()
    }
}
