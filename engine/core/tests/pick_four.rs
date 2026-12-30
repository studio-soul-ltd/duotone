//! Pick four at Team preview (Engine 14, GLOSSARY.md): battler's preview through our wrapper,
//! and the Foe AI's pick. Needs `make engine-setup` for the battle data.

use duo_engine::ai::{AiConfig, Archetype, FoeAi, Level, PickRules};
use duo_engine::names::Names;
use duo_engine::{Engine, Format, Kind, Player, Setup};
use serde_json::{Value, json};

/// A team of level 13 Pokémon: (species, ability, item, moves).
fn team(mons: &[(&str, &str, Option<&str>, &[&str])]) -> battler::TeamData {
    let members: Vec<Value> = mons
        .iter()
        .enumerate()
        .map(|(k, (species, ability, item, moves))| {
            json!({"name": format!("{species} {k}"), "species": species, "ability": ability, "item": item,
                "moves": moves, "nature": "Hardy", "level": 13, "gender": "M"})
        })
        .collect();
    serde_json::from_value(json!({ "members": members })).unwrap()
}

/// Cheren's six (src/vgc/teams.json, Engine 14).
fn cheren() -> battler::TeamData {
    team(&[
        ("Herdier", "Intimidate", None, &["Take Down", "Crunch", "Work Up", "Protect"]),
        ("Minccino", "Technician", None, &["Double Slap", "Swift", "Helping Hand", "Encore"]),
        ("Purrloin", "Limber", None, &["Fake Out", "Feint Attack", "U-turn", "Fake Tears"]),
        ("Audino", "Healer", None, &["Heal Pulse", "Take Down", "Thunder Wave", "Protect"]),
        ("Pidove", "Super Luck", None, &["Air Cutter", "Quick Attack", "Detect", "Tailwind"]),
        ("Dunsparce", "Serene Grace", None, &["Glare", "Headbutt", "Mud-Slap", "Protect"]),
    ])
}

/// A player's six: the starter, the gift and four from the routes.
fn player(moves_of_the_first: &[&str], item: Option<&str>) -> battler::TeamData {
    team(&[
        ("Tepig", "Blaze", item, moves_of_the_first),
        ("Timburr", "Guts", None, &["Low Kick", "Rock Throw", "Bide", "Leer"]),
        ("Riolu", "Inner Focus", None, &["Force Palm", "Quick Attack", "Endure", "Counter"]),
        ("Litwick", "Flash Fire", None, &["Ember", "Astonish", "Minimize", "Smog"]),
        ("Mareep", "Static", None, &["Thunder Shock", "Thunder Wave", "Growl", "Tackle"]),
        ("Patrat", "Keen Eye", None, &["Bite", "Detect", "Leer", "Tackle"]),
    ])
}

fn setup(a: battler::TeamData, b: battler::TeamData) -> Setup {
    Setup {
        run_effects: Default::default(),
        format: Format::Doubles,
        seed: Some(5),
        mega: false,
        sides: [
            vec![Player { id: "me".into(), name: "Me".into(), kind: Kind::Player, team: a }],
            vec![Player { id: "foe".into(), name: "Cheren".into(), kind: Kind::Trainer, team: b }],
        ],
    }
}

#[test]
fn both_sides_pick_four_and_only_those_battle() {
    let engine = Engine::load_default().unwrap();
    let mut battle = engine.start_picking(&setup(player(&["Tackle", "Ember"], None), cheren()), 4).unwrap();
    let log = battle.new_log().join("\n");
    assert!(log.contains("teampreviewstart") && log.contains("teampreview|pick:4"), "{log}");
    assert_eq!(log.matches("\nmon|player:foe|").count(), 6, "the preview shows all six: {log}");
    // both are asked for a team
    let request = battle.request("me").unwrap().unwrap();
    assert_eq!(request["type"], "team", "{request}");
    battle.choose("me", "team 5 2 0 3").unwrap();
    battle.choose("foe", "team 1 0 4 3").unwrap();
    let log = battle.new_log().join("\n");
    assert!(log.contains("teamsize|player:me|size:4"), "{log}");
    // the leads are the first two picked, in that order
    assert!(log.contains("switch|player:me|position:1|name:Patrat 5"), "{log}");
    assert!(log.contains("switch|player:me|position:2|name:Riolu 2"), "{log}");
    assert!(log.contains("switch|player:foe|position:1|name:Minccino 1"), "{log}");
    // the end: only the four picked, in pick order (slot = place in the picked team)
    let names = Names::builtin().unwrap();
    let after = battle.party_after("me", &names).unwrap();
    let species: Vec<u16> = after.iter().map(|m| m.species).collect();
    assert_eq!(species, vec![504, 447, 498, 607], "Patrat, Riolu, Tepig, Litwick: {after:?}");
}

#[test]
fn the_foe_ai_picks_four_fairly() {
    let engine = Engine::load_default().unwrap();
    let pick = |me: battler::TeamData| -> String {
        let mut battle = engine.start_picking(&setup(me, cheren()), 4).unwrap();
        let mut ai = FoeAi::new(AiConfig::new(Level::Leader, Archetype::Balance, 3));
        ai.observe(&battle.new_log());
        ai.choose(&battle, "foe", "me").unwrap().unwrap()
    };
    // the same six species; the moves and item the preview doesn't show differ
    let a = pick(player(&["Tackle", "Ember"], None));
    let b = pick(player(&["Flame Charge", "Heat Crash", "Smog", "Defense Curl"], Some("Charcoal")));
    assert_eq!(a, b, "the AI's pick depends on what the preview hides");
    let picked: Vec<usize> = a.trim_start_matches("team ").split(' ').map(|n| n.parse().unwrap()).collect();
    assert_eq!(picked.len(), 4, "{a}");
    let mut sorted = picked.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), 4, "four different Pokémon: {a}");
    assert!(picked.iter().all(|&p| p < 6));
}

#[test]
fn with_four_or_fewer_you_bring_them_all() {
    let engine = Engine::load_default().unwrap();
    let three = team(&[
        ("Tepig", "Blaze", None, &["Tackle"]),
        ("Timburr", "Guts", None, &["Low Kick"]),
        ("Riolu", "Inner Focus", None, &["Force Palm"]),
    ]);
    let mut battle = engine.start_picking(&setup(three, cheren()), 4).unwrap();
    battle.new_log();
    battle.choose("me", "team").unwrap();
    battle.choose("foe", "team 0 1 2 3").unwrap();
    let log = battle.new_log().join("\n");
    assert!(log.contains("teamsize|player:me|size:3"), "{log}");
    assert!(log.contains("teamsize|player:foe|size:4"), "{log}");
}

/// Elesa's six (src/vgc/teams.json): Pachirisu, the first, pulls the attacks onto itself.
fn elesa() -> battler::TeamData {
    team(&[
        ("Pachirisu", "Volt Absorb", None, &["Follow Me", "Thunderbolt", "Nuzzle", "Protect"]),
        ("Ampharos", "Static", None, &["Electro Ball", "Cotton Spore", "Confuse Ray", "Protect"]),
        ("Zebstrika", "Lightning Rod", None, &["Shock Wave", "Flame Charge", "Stomp", "Protect"]),
        ("Emolga", "Static", None, &["Helping Hand", "Aerial Ace", "Nuzzle", "Protect"]),
        ("Milotic", "Cute Charm", None, &["Water Pulse", "Disarming Voice", "Attract", "Protect"]),
        ("Roserade", "Poison Point", None, &["Mega Drain", "Leech Seed", "Stun Spore", "Protect"]),
    ])
}

/// Players' teams that ask for different fours, one of them all Ground (nothing Electric does well
/// there, so Pachirisu would stay home).
fn players_teams() -> Vec<battler::TeamData> {
    vec![
        player(&["Tackle", "Ember"], None),
        cheren(),
        team(&[
            ("Sandile", "Moxie", None, &["Bulldoze", "Bite"]),
            ("Drilbur", "Sand Rush", None, &["Dig", "Metal Claw"]),
            ("Palpitoad", "Swift Swim", None, &["Mud Shot", "Bubble Beam"]),
            ("Rhyhorn", "Rock Head", None, &["Bulldoze", "Stomp"]),
            ("Cubone", "Rock Head", None, &["Bulldoze", "Headbutt"]),
            ("Gligar", "Sand Veil", None, &["Quick Attack", "Knock Off"]),
        ]),
    ]
}

/// The foe's side of a Pick four: its team, what it has to do, and whether Mega Evolution is on.
struct Foe {
    team: battler::TeamData,
    rules: PickRules,
    mega: bool,
}

/// Elesa, told to lead with `leads_with`.
fn elesa_told(leads_with: Option<usize>) -> Foe {
    Foe { team: elesa(), rules: PickRules { leads_with, ..PickRules::default() }, mega: false }
}

/// What the foe picks against `me`.
fn picks(engine: &Engine, format: Format, me: &battler::TeamData, foe: &Foe, seed: u64) -> Vec<usize> {
    let setup = Setup { format, mega: foe.mega, ..setup(me.clone(), foe.team.clone()) };
    let mut battle = engine.start_picking(&setup, 4).unwrap();
    let mut config = AiConfig::new(Level::Leader, Archetype::Redirect, seed);
    config.pick = foe.rules;
    let mut ai = FoeAi::new(config);
    ai.observe(&battle.new_log());
    let choice = ai.choose(&battle, "foe", "me").unwrap().unwrap();
    battle.choose("foe", &choice).unwrap(); // the battle takes it
    choice.trim_start_matches("team ").split(' ').map(|n| n.parse().unwrap()).collect()
}

#[test]
fn a_trainer_told_so_always_brings_and_leads_with_that_pokemon() {
    let engine = Engine::load_default().unwrap();
    let mut free_left_it_out = false;
    for me in players_teams() {
        for seed in 1..=5 {
            let told = picks(&engine, Format::Doubles, &me, &elesa_told(Some(0)), seed);
            assert_eq!(told[0], 0, "Pachirisu leads: {told:?}");
            // the rule only makes room: the other three are the best three of a free pick
            let free = picks(&engine, Format::Doubles, &me, &elesa_told(None), seed);
            let mut others: Vec<usize> = free.iter().copied().filter(|&k| k != 0).collect();
            if others.len() == 4 {
                free_left_it_out = true;
                assert!(told[1..].iter().all(|k| others.contains(k)), "{told:?} from {free:?}");
            } else {
                let mut kept = told[1..].to_vec();
                kept.sort_unstable();
                others.sort_unstable();
                assert_eq!(kept, others, "the same four either way");
            }
        }
    }
    assert!(free_left_it_out, "no team here makes her leave Pachirisu home: the test proves nothing");
}

#[test]
fn a_single_battle_has_no_partner_to_lead_beside_so_the_choice_stays_free() {
    let engine = Engine::load_default().unwrap();
    for me in players_teams() {
        let told = picks(&engine, Format::Singles, &me, &elesa_told(Some(0)), 3);
        assert_eq!(told, picks(&engine, Format::Singles, &me, &elesa_told(None), 3));
    }
}

const AMBIPOM: usize = 0;
const PIDGEOT: usize = 1;

/// Skyla's planned six (docs/handover/2026-12-25-last-gyms-plan.md), her first `size`, `items` in
/// party order. Only Pidgeot's moves aren't hers: with no attack the scores always leave it home.
fn skyla(size: usize, items: [Option<&str>; 6]) -> battler::TeamData {
    let [a, b, c, d, e, f] = items;
    let six: [(&str, &str, Option<&str>, &[&str]); 6] = [
        ("Ambipom", "Technician", a, &["Fake Out", "Double Hit", "Knock Off", "Protect"]),
        ("Pidgeot", "Keen Eye", b, &["Feather Dance", "Roost", "Protect"]),
        ("Swanna", "Keen Eye", c, &["Scald", "Air Slash", "Tailwind", "Protect"]),
        ("Togekiss", "Serene Grace", d, &["Follow Me", "Air Slash", "Helping Hand", "Protect"]),
        ("Unfezant", "Super Luck", e, &["Return", "Aerial Ace", "Taunt", "Detect"]),
        ("Sigilyph", "Magic Guard", f, &["Psybeam", "Air Cutter", "Reflect", "Protect"]),
    ];
    team(&six[..size])
}

const STONE: Option<&str> = Some("Pidgeotite");
/// Only the first Pidgeot holds its stone.
const ONE_STONE: [Option<&str>; 6] = [None, STONE, None, None, None, None];
const BRINGS_MEGA: PickRules = PickRules { leads_with: None, brings_mega: true };

#[test]
fn a_leader_always_brings_the_pokemon_that_can_mega_evolve() {
    let engine = Engine::load_default().unwrap();
    let foe = |items, rules, mega| Foe { team: skyla(6, items), rules, mega };
    let told = foe(ONE_STONE, BRINGS_MEGA, true);
    // the free choice: no stone, another one's stone, Mega Evolution off, or not told to
    let no_stone = foe([None; 6], BRINGS_MEGA, true);
    let free_too = [
        foe([None, Some("Ampharosite"), None, None, None, None], BRINGS_MEGA, true),
        foe(ONE_STONE, BRINGS_MEGA, false),
        foe(ONE_STONE, PickRules::default(), true),
    ];
    let both = foe(ONE_STONE, PickRules { leads_with: Some(AMBIPOM), ..BRINGS_MEGA }, true);
    for me in players_teams() {
        for seed in 1..=3 {
            for format in [Format::Doubles, Format::Singles] {
                let picked = picks(&engine, format, &me, &told, seed);
                assert!(picked.contains(&PIDGEOT), "{picked:?}");
                let free = picks(&engine, format, &me, &no_stone, seed);
                for other in &free_too {
                    assert_eq!(free, picks(&engine, format, &me, other, seed));
                }
                assert!(!free.contains(&PIDGEOT), "the test proves nothing: {free:?}");
                let kept = picked.iter().filter(|k| free.contains(k)).count();
                assert_eq!(kept, 3, "only one makes room: {picked:?} from {free:?}");
            }
            let picked = picks(&engine, Format::Doubles, &me, &both, seed);
            assert!(picked[0] == AMBIPOM && picked.contains(&PIDGEOT), "{picked:?}");
        }
    }
}

/// Four that hit hard and two Pidgeot with their stones: the second has no attack, the fifth
/// knows `better`.
fn two_stones(better: &[&str]) -> battler::TeamData {
    team(&[
        ("Ambipom", "Technician", None, &["Fake Out", "Double Hit", "Knock Off", "Protect"]),
        ("Pidgeot", "Keen Eye", STONE, &["Feather Dance", "Roost", "Protect"]),
        ("Swanna", "Keen Eye", None, &["Scald", "Air Slash", "Tailwind", "Protect"]),
        ("Togekiss", "Serene Grace", None, &["Follow Me", "Air Slash", "Helping Hand", "Protect"]),
        ("Pidgeot", "Keen Eye", STONE, better),
        ("Sigilyph", "Magic Guard", None, &["Psybeam", "Air Cutter", "Reflect", "Protect"]),
    ])
}

#[test]
fn of_two_that_can_mega_evolve_the_better_one_is_enough() {
    const WEAK: usize = 1;
    const BETTER: usize = 4;
    let engine = Engine::load_default().unwrap();
    let pick = |me: &battler::TeamData, better: &[&str], rules, seed| {
        let foe = Foe { team: two_stones(better), rules, mega: true };
        picks(&engine, Format::Doubles, me, &foe, seed)
    };
    for me in players_teams() {
        for seed in 1..=3 {
            // left to the scores, neither comes: the better one makes it
            let free = pick(&me, &["Rage"], PickRules::default(), seed);
            assert!(!free.contains(&WEAK) && !free.contains(&BETTER), "{free:?}");
            let told = pick(&me, &["Rage"], BRINGS_MEGA, seed);
            assert!(told.contains(&BETTER) && !told.contains(&WEAK), "{told:?}");
            // the better one comes by itself: nothing changes
            let strong = ["Hurricane", "Heat Wave"];
            let free = pick(&me, &strong, PickRules::default(), seed);
            assert!(free.contains(&BETTER) && !free.contains(&WEAK), "{free:?}");
            assert_eq!(pick(&me, &strong, BRINGS_MEGA, seed), free);
        }
    }
}

#[test]
fn a_team_of_four_stays_as_it_is_with_a_stone() {
    let engine = Engine::load_default().unwrap();
    for me in players_teams() {
        let pick = |rules| {
            picks(&engine, Format::Doubles, &me, &Foe { team: skyla(4, ONE_STONE), rules, mega: true }, 3)
        };
        assert_eq!(pick(BRINGS_MEGA), pick(PickRules::default()));
    }
}
