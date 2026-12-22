//! Engine 7: the battle panel's numbers (`panel.rs`) against battler itself.
//!
//! Each test starts a small battle on the engine, feeds the log to a `Seen` as the host does,
//! and checks what `PanelView::compute` says: immunities from abilities, a Mega's new types,
//! Tailwind's turns, and that every damage the real battle deals lies inside the range shown.
//! Needs `make engine-setup` (the battle data).

use duo_engine::ai::seen::Seen;
use duo_engine::run_effects::{self, Roll};
use duo_engine::{Battle, Engine, Format, Kind, Player, Setup};
use duo_engine_host::panel::{PanelAsk, PanelMove, PanelTarget, PanelView};
use serde_json::{Value, json};

/// One Pokémon: (species, ability, item, moves, EVs in every stat). Level 50, Hardy, IVs 31.
type Spec<'a> = (&'a str, &'a str, Option<&'a str>, &'a [&'a str], u16);

fn team(mons: &[Spec]) -> battler::TeamData {
    let members: Vec<Value> = mons
        .iter()
        .map(|(species, ability, item, moves, ev)| {
            let gender = match *species {
                "Bronzor" | "Bronzong" | "Metagross" => "U",
                "Kangaskhan" => "F",
                _ => "M",
            };
            json!({"name": species, "species": species, "ability": ability, "item": item,
                "moves": moves, "nature": "Hardy", "level": 50, "gender": gender,
                "ivs": {"hp": 31, "atk": 31, "def": 31, "spa": 31, "spd": 31, "spe": 31},
                "evs": {"hp": ev, "atk": ev, "def": ev, "spa": ev, "spd": ev, "spe": ev}})
        })
        .collect();
    serde_json::from_value(json!({ "members": members })).unwrap()
}

fn start<'e>(
    engine: &'e Engine,
    format: Format,
    ours: &[Spec],
    theirs: &[Spec],
    seed: u64,
) -> (Battle<'e>, Seen) {
    start_in_run(engine, format, ours, theirs, seed, Roll::default())
}

/// [`start`] in a dungeon run with these effects (docs/DUNGEON_REVAMP.md).
fn start_in_run<'e>(
    engine: &'e Engine,
    format: Format,
    ours: &[Spec],
    theirs: &[Spec],
    seed: u64,
    run_effects: Roll,
) -> (Battle<'e>, Seen) {
    let setup = Setup {
        run_effects,
        format,
        seed: Some(seed),
        mega: true,
        sides: [
            vec![Player { id: "me".into(), name: "Me".into(), kind: Kind::Player, team: team(ours) }],
            vec![Player { id: "foe".into(), name: "Foe".into(), kind: Kind::Trainer, team: team(theirs) }],
        ],
    };
    let mut battle = engine.start(&setup).unwrap();
    let mut seen = Seen::new();
    seen.observe(&battle.new_log());
    (battle, seen)
}

fn panel(battle: &Battle, seen: &Seen) -> PanelView {
    let v = PanelView::compute(battle, "me", &[], &["foe"], seen).unwrap();
    println!("panel in {:.2} ms", v.ms);
    v
}

fn mv<'a>(v: &'a PanelView, place: u8, id: &str) -> &'a PanelMove {
    let c = v.choosers.iter().find(|c| c.place == place).expect("a chooser there");
    c.moves.iter().find(|m| m.id == id).unwrap_or_else(|| panic!("move {id}"))
}

fn at(m: &PanelMove, pos: u8) -> &PanelTarget {
    m.targets.iter().find(|t| t.pos == pos).expect("a target there")
}

/// Plays a turn (both sides' choices) and feeds the log to `seen`.
fn turn(battle: &mut Battle, seen: &mut Seen, me: &str, foe: &str) -> Vec<String> {
    battle.choose("foe", foe).unwrap();
    battle.choose("me", me).unwrap();
    let log = battle.new_log();
    seen.observe(&log);
    log
}

#[test]
fn levitate_and_absorbing_abilities_make_moves_do_nothing() {
    let engine = Engine::load_default().unwrap();
    let (battle, seen) = start(
        &engine,
        Format::Doubles,
        &[
            ("Garchomp", "Rough Skin", None, &["Earthquake", "Dragon Claw", "Swords Dance", "Rock Slide"], 0),
            ("Blastoise", "Torrent", None, &["Water Gun", "Ice Beam", "Protect", "Tackle"], 0),
        ],
        &[
            ("Bronzor", "Levitate", None, &["Confusion", "Protect", "Hypnosis", "Tackle"], 0),
            ("Vaporeon", "Water Absorb", None, &["Surf", "Protect", "Bite", "Tackle"], 0),
        ],
        7,
    );
    let v = panel(&battle, &seen);
    println!("{}", v.to_json());
    // Earthquake hits both foes and the ally: Bronzor (pos 1) ×0 by Levitate
    let eq = mv(&v, 0, "earthquake");
    assert!(eq.spread);
    let bronzor = at(eq, 1);
    assert_eq!(bronzor.eff, Some(0.0), "Levitate: {bronzor:?}");
    assert_eq!(bronzor.max, Some(0));
    let vap = at(eq, 3);
    assert_eq!(vap.eff, Some(1.0));
    assert!(vap.min.unwrap() > 0 && vap.min <= vap.max);
    // Water Gun into Vaporeon: Water Absorb
    let wg = mv(&v, 1, "watergun");
    assert_eq!(at(wg, 3).eff, Some(0.0), "Water Absorb");
    // Ice Beam into Bronzor (Steel/Psychic): ×½
    assert_eq!(at(mv(&v, 1, "icebeam"), 1).eff, Some(0.5));
    // status moves: no numbers
    let sd = mv(&v, 0, "swordsdance");
    assert!(!sd.damaging && sd.targets.iter().all(|t| t.eff.is_none() && t.min.is_none()));
    // the foes' abilities aren't shown before they show themselves
    assert!(v.mons.iter().filter(|m| m.side == 1).all(|m| m.ability.is_none() && m.hp.is_none()));
    // ours exact
    assert!(v.mons.iter().filter(|m| m.side == 0).all(|m| m.ability.is_some() && m.hp.is_some()));
}

#[test]
fn a_megas_new_types_change_the_matchups() {
    let engine = Engine::load_default().unwrap();
    let (mut battle, mut seen) = start(
        &engine,
        Format::Singles,
        &[("Lapras", "Shell Armor", None, &["Water Gun", "Dragon Pulse", "Sing", "Growl"], 0)],
        &[("Charizard", "Blaze", Some("Charizardite X"), &["Splash", "Roost", "Growl", "Tackle"], 0)],
        3,
    );
    let v = panel(&battle, &seen);
    let zard = v.mon_at(1).unwrap();
    assert_eq!(zard.types, vec![9, 2], "Fire / Flying before");
    assert_eq!(at(mv(&v, 0, "watergun"), 1).eff, Some(2.0));
    assert_eq!(at(mv(&v, 0, "dragonpulse"), 1).eff, Some(1.0));
    turn(&mut battle, &mut seen, "move 3", "move 0,mega");
    let v = panel(&battle, &seen);
    let zard = v.mon_at(1).unwrap();
    assert_eq!(zard.species, "charizardmegax");
    assert_eq!(zard.types, vec![9, 15], "Fire / Dragon after: {zard:?}");
    assert_eq!(zard.ability.as_deref(), Some("toughclaws"), "a Mega's ability shows itself");
    assert_eq!(at(mv(&v, 0, "watergun"), 1).eff, Some(1.0));
    assert_eq!(at(mv(&v, 0, "dragonpulse"), 1).eff, Some(2.0));
    println!("{}", v.to_json());
    assert_eq!(zard.boosts, [-1, 0, 0, 0, 0, 0, 0], "our Growl");
    assert_eq!(v.mon_at(0).unwrap().boosts, [0; 7]);
}

#[test]
fn tailwind_and_screens_count_their_turns() {
    let engine = Engine::load_default().unwrap();
    let (mut battle, mut seen) = start(
        &engine,
        Format::Doubles,
        &[
            ("Whimsicott", "Prankster", None, &["Tailwind", "Moonblast", "Protect", "Helping Hand"], 0),
            ("Meowstic", "Prankster", None, &["Reflect", "Light Screen", "Psychic", "Protect"], 0),
        ],
        &[
            ("Hitmontop", "Intimidate", None, &["Fake Out", "Protect", "Close Combat", "Detect"], 0),
            ("Amoonguss", "Regenerator", None, &["Protect", "Spore", "Rage Powder", "Giga Drain"], 0),
        ],
        11,
    );
    turn(&mut battle, &mut seen, "move 0;move 0", "move 1;move 0");
    let v = panel(&battle, &seen);
    println!("{}", serde_json::to_string(&v.field).unwrap());
    let ours = &v.field.sides[0];
    let tw = ours.iter().find(|e| e.id == "tailwind").expect("Tailwind up");
    assert_eq!(tw.turns, Some(3), "Tailwind: 4 turns, one gone");
    let reflect = ours.iter().find(|e| e.id == "reflect").expect("Reflect up");
    assert_eq!(reflect.turns, Some(4));
    assert!(v.field.sides[1].is_empty());
    // Intimidate showed itself: the foe's ability is known now, our stages read −1 Atk
    let top = v.mons.iter().find(|m| m.side == 1 && m.species == "hitmontop").unwrap();
    assert_eq!(top.ability.as_deref(), Some("intimidate"));
    assert!(v.mons.iter().filter(|m| m.side == 0).all(|m| m.boosts[0] == -1));
    turn(&mut battle, &mut seen, "move 1,1;move 3", "move 1;move 0");
    let v = panel(&battle, &seen);
    assert_eq!(v.field.sides[0].iter().find(|e| e.id == "tailwind").unwrap().turns, Some(2));
}

#[test]
fn a_run_s_effects_stay_out_of_the_field_strip() {
    // Keen Eye (a side condition on ours), Still Air (a field-wide one): the app's run badge shows
    // them by name; the strip would show battler's ids ("runkeeneye"). Tailwind still shows.
    let engine = Engine::load_default().unwrap();
    let t = run_effects::table();
    let roll = Roll { slots: ["keen_eye", "still_air"].iter().map(|k| t.by_key(k).unwrap().0).collect() };
    let (mut battle, mut seen) = start_in_run(
        &engine,
        Format::Doubles,
        &[
            ("Whimsicott", "Prankster", None, &["Tailwind", "Moonblast", "Protect", "Helping Hand"], 0),
            ("Meowstic", "Prankster", None, &["Reflect", "Light Screen", "Psychic", "Protect"], 0),
        ],
        &[
            ("Hitmontop", "Intimidate", None, &["Fake Out", "Protect", "Close Combat", "Detect"], 0),
            ("Amoonguss", "Regenerator", None, &["Protect", "Spore", "Rage Powder", "Giga Drain"], 0),
        ],
        11,
        roll,
    );
    turn(&mut battle, &mut seen, "move 0;move 3", "move 1;move 0");
    let v = panel(&battle, &seen);
    let ids: Vec<&str> =
        v.field.field.iter().chain(v.field.sides.iter().flatten()).map(|e| e.id.as_str()).collect();
    assert!(ids.contains(&"tailwind"), "{ids:?}");
    assert!(!ids.iter().any(|id| run_effects::is_condition(id)), "a run effect in the strip: {ids:?}");
    assert!(run_effects::is_condition("runkeeneye") && !run_effects::is_condition("tailwind"));
}

#[test]
fn the_real_damage_falls_inside_the_range_shown() {
    let engine = Engine::load_default().unwrap();
    let ours: &[Spec] =
        &[("Machamp", "Guts", None, &["Close Combat", "Rock Slide", "Bullet Punch", "Seismic Toss"], 0)];
    let theirs: &[Spec] = &[("Bronzong", "Heatproof", None, &["Splash", "Rest", "Yawn", "Curse"], 0)];
    let mut seen_any = [false; 3];
    for seed in 0..40u64 {
        for (k, id) in ["closecombat", "rockslide", "seismictoss"].iter().enumerate() {
            let (mut battle, mut seen) = start(&engine, Format::Singles, ours, theirs, seed * 7 + 1);
            let v = panel(&battle, &seen);
            if seed == 0 && k == 0 {
                println!("{}", v.to_json());
            }
            let t = at(mv(&v, 0, id), 1).clone();
            let slot = [0, 1, 3][k];
            let log = turn(&mut battle, &mut seen, &format!("move {slot}"), "move 0");
            if log.iter().any(|l| l.starts_with("crit|") || l.starts_with("miss|")) {
                continue;
            }
            // the foe's HP before / after from the private line ("health:123/220" after split)
            let dealt = log
                .iter()
                .find(|l| {
                    l.starts_with("damage|")
                        && l.contains("Bronzong,foe")
                        && l.contains("health:")
                        && !l.contains('%')
                })
                .and_then(|l| l.split('|').find_map(|f| f.strip_prefix("health:")))
                .map(|h| match h.split_once('/') {
                    Some((now, max)) => max.parse::<u16>().unwrap() - now.parse::<u16>().unwrap(),
                    None => u16::MAX, // fainted ("health:0")
                });
            let Some(dealt) = dealt else { continue };
            if dealt == u16::MAX {
                assert!(t.can_ko, "{id} seed {seed} knocked it out: the panel must say it can");
                seen_any[k] = true;
                continue;
            }
            seen_any[k] = true;
            assert!(
                t.min.unwrap() <= dealt && dealt <= t.max.unwrap(),
                "{id} seed {seed}: dealt {dealt}, shown {:?}–{:?}",
                t.min,
                t.max
            );
            if *id == "seismictoss" {
                assert_eq!((t.min, t.max), (Some(50), Some(50)), "fixed: the user's level");
                assert!(mv(&v, 0, id).fixed);
            }
            if *id == "closecombat" {
                assert_eq!(t.eff, Some(1.0), "Fighting into Steel / Psychic");
            }
            if *id == "rockslide" {
                assert_eq!(t.eff, Some(0.5));
            }
        }
    }
    assert!(seen_any.iter().all(|s| *s), "every move was checked at least once");
}

#[test]
fn hidden_evs_and_items_change_nothing_the_panel_shows() {
    let engine = Engine::load_default().unwrap();
    let ours: &[Spec] =
        &[("Garchomp", "Rough Skin", None, &["Earthquake", "Dragon Claw", "Fire Fang", "Crunch"], 0)];
    let plain: &[Spec] =
        &[("Metagross", "Clear Body", None, &["Meteor Mash", "Protect", "Zen Headbutt", "Bullet Punch"], 0)];
    let hidden: &[Spec] = &[(
        "Metagross",
        "Light Metal",
        Some("Assault Vest"),
        &["Meteor Mash", "Protect", "Zen Headbutt", "Bullet Punch"],
        85,
    )];
    let (a, sa) = start(&engine, Format::Singles, ours, plain, 5);
    let (b, sb) = start(&engine, Format::Singles, ours, hidden, 5);
    let (mut va, mut vb) = (panel(&a, &sa), panel(&b, &sb));
    va.ms = 0.0;
    vb.ms = 0.0;
    assert_eq!(va.to_json(), vb.to_json(), "the panel must not read the foe's hidden set");
}

#[test]
fn ghosts_are_immune_and_four_times_shows() {
    let engine = Engine::load_default().unwrap();
    let (battle, seen) = start(
        &engine,
        Format::Doubles,
        &[
            (
                "Lucario",
                "Inner Focus",
                None,
                &["Close Combat", "Ice Punch", "Extreme Speed", "Flash Cannon"],
                0,
            ),
            ("Kangaskhan", "Scrappy", None, &["Return", "Fake Out", "Earthquake", "Sucker Punch"], 0),
        ],
        &[
            ("Gengar", "Cursed Body", None, &["Shadow Ball", "Protect", "Hypnosis", "Sludge Bomb"], 0),
            ("Garchomp", "Rough Skin", None, &["Dragon Claw", "Protect", "Earthquake", "Crunch"], 0),
        ],
        9,
    );
    let v = panel(&battle, &seen);
    assert_eq!(at(mv(&v, 0, "closecombat"), 1).eff, Some(0.0), "Fighting into a Ghost");
    assert_eq!(at(mv(&v, 0, "extremespeed"), 1).eff, Some(0.0));
    assert_eq!(at(mv(&v, 0, "icepunch"), 3).eff, Some(4.0), "Ice into Dragon / Ground");
    // Scrappy: Normal hits the Ghost
    assert_eq!(at(mv(&v, 1, "return"), 1).eff, Some(1.0), "Scrappy");
    // Sucker Punch with nothing to punish fails: shown as nothing, not "immune"
    let sp = at(mv(&v, 1, "suckerpunch"), 1);
    assert_ne!(sp.eff, Some(0.0), "{sp:?}");
}

#[test]
fn the_mega_button_makes_the_numbers_the_megas() {
    let engine = Engine::load_default().unwrap();
    let ours: &[Spec] = &[(
        "Charizard",
        "Blaze",
        Some("Charizardite X"),
        &["Dragon Claw", "Flare Blitz", "Roost", "Growl"],
        0,
    )];
    let theirs: &[Spec] = &[("Lapras", "Shell Armor", None, &["Splash", "Sing", "Growl", "Rest"], 0)];
    let mut checked = 0;
    for seed in 0..12u64 {
        let (mut battle, mut seen) = start(&engine, Format::Singles, ours, theirs, seed * 5 + 2);
        let plain = panel(&battle, &seen);
        let ask = PanelAsk { me: "me".into(), foes: vec!["foe".into()], mega: 1, ..Default::default() };
        let mega = PanelView::compute_for(&battle, &ask, &seen).unwrap();
        // the numbers are the Mega's: Fire / Dragon (Dragon Claw gets STAB, Tough Claws on contact)
        let zard = mega.mon_at(0).unwrap();
        assert_eq!(zard.species, "charizardmegax");
        assert_eq!(zard.types, vec![9, 15], "Fire / Dragon with the button on");
        assert_eq!(plain.mon_at(0).unwrap().types, vec![9, 2], "Fire / Flying without");
        assert!(mega.choosers[0].mega && !plain.choosers[0].mega && mega.choosers[0].can_mega);
        let (p, m) = (at(mv(&plain, 0, "dragonclaw"), 1).clone(), at(mv(&mega, 0, "dragonclaw"), 1).clone());
        assert!(m.min.unwrap() > p.max.unwrap(), "STAB + Tough Claws: {p:?} vs {m:?}");
        if seed == 0 {
            println!("{}", mega.to_json());
        }
        // the real Mega turn's Dragon Claw lies in the Mega range
        let log = turn(&mut battle, &mut seen, "move 0,mega", "move 0");
        if log.iter().any(|l| l.starts_with("crit|") || l.starts_with("miss|")) {
            continue;
        }
        let dealt = log
            .iter()
            .find(|l| {
                l.starts_with("damage|")
                    && l.contains("Lapras,foe")
                    && l.contains("health:")
                    && !l.contains('%')
            })
            .and_then(|l| l.split('|').find_map(|f| f.strip_prefix("health:")))
            .and_then(|h| {
                h.split_once('/').map(|(now, max)| max.parse::<u16>().unwrap() - now.parse::<u16>().unwrap())
            });
        if let Some(dealt) = dealt {
            assert!(
                m.min.unwrap() <= dealt && dealt <= m.max.unwrap(),
                "seed {seed}: dealt {dealt}, shown {m:?}"
            );
            checked += 1;
        }
    }
    assert!(checked > 0);
}

/// Plays turn 1 with the foe putting up a substitute, and returns the panel for turn 2.
fn behind_a_substitute(engine: &Engine, ours: &[Spec], ours_turn: &str) -> PanelView {
    let theirs: &[Spec] = &[
        ("Snorlax", "Thick Fat", None, &["Substitute", "Rest", "Body Slam", "Curse"], 0),
        ("Snorlax", "Thick Fat", None, &["Substitute", "Rest", "Body Slam", "Curse"], 0),
    ];
    let (mut battle, mut seen) = start(engine, Format::Doubles, ours, theirs, 21);
    let log = turn(&mut battle, &mut seen, ours_turn, "move 0;move 0");
    assert!(log.iter().filter(|l| l.contains("Substitute")).count() >= 2, "{log:#?}");
    panel(&battle, &seen)
}

#[test]
fn a_substitute_takes_the_hit_and_shows_if_it_breaks() {
    let engine = Engine::load_default().unwrap();
    let ours: &[Spec] = &[
        ("Machamp", "Guts", None, &["Close Combat", "Bullet Punch", "Protect", "Bulk Up"], 0),
        ("Exploud", "Soundproof", None, &["Hyper Voice", "Bite", "Protect", "Thunder Wave"], 0),
    ];
    let v = behind_a_substitute(&engine, ours, "move 2;move 2");
    println!("{}", v.to_json());
    assert!(v.mons.iter().filter(|m| m.side == 1).all(|m| m.volatiles.iter().any(|x| x == "substitute")));
    // Close Combat breaks a Snorlax's substitute (a quarter of its HP) at any roll
    let cc = at(mv(&v, 0, "closecombat"), 1);
    assert!(cc.sub && cc.breaks && cc.can_break, "{cc:?}");
    assert_eq!(cc.max_pct, Some(100.0));
    assert!(!cc.ko && !cc.can_ko, "the substitute, not the Pokémon");
    // Bite into it: a share of the substitute's HP
    let bite = at(mv(&v, 1, "bite"), 3);
    assert!(bite.sub && bite.min_pct.unwrap() > 0.0 && bite.min <= bite.max, "{bite:?}");
    assert!(bite.max_pct.unwrap() <= 100.0);
    // Hyper Voice is a sound move: it goes through, ordinary numbers against Snorlax
    let hv = at(mv(&v, 1, "hypervoice"), 1);
    assert!(!hv.sub && hv.min.unwrap() > 0 && hv.max_pct.unwrap() < 100.0, "{hv:?}");
    assert_eq!(hv.eff, Some(1.0));
    // Thunder Wave: the substitute stops it
    assert!(at(mv(&v, 1, "thunderwave"), 1).blocked);
    // a status move on our own side isn't "blocked"
    assert!(!at(mv(&v, 0, "bulkup"), 1).blocked);
}

#[test]
fn infiltrator_goes_through_a_substitute() {
    let engine = Engine::load_default().unwrap();
    let ours: &[Spec] = &[
        ("Crobat", "Infiltrator", None, &["Cross Poison", "Protect", "Confuse Ray", "Haze"], 0),
        ("Crobat", "Inner Focus", None, &["Cross Poison", "Protect", "Confuse Ray", "Haze"], 0),
    ];
    let v = behind_a_substitute(&engine, ours, "move 1;move 1");
    let through = at(mv(&v, 0, "crosspoison"), 1);
    assert!(!through.sub && through.min.unwrap() > 0, "Infiltrator: {through:?}");
    assert!(!at(mv(&v, 0, "confuseray"), 1).blocked, "Infiltrator's status moves go through too");
    let blocked = at(mv(&v, 1, "crosspoison"), 1);
    assert!(blocked.sub, "{blocked:?}");
    assert!(at(mv(&v, 1, "confuseray"), 1).blocked);
}

#[test]
fn disguise_takes_the_first_hit() {
    let engine = Engine::load_default().unwrap();
    let theirs: &[Spec] =
        &[("Mimikyu", "Disguise", None, &["Splash", "Shadow Sneak", "Play Rough", "Protect"], 0)];
    let (battle, seen) = start(
        &engine,
        Format::Singles,
        &[("Excadrill", "Sand Rush", None, &["Iron Head", "Rock Slide", "Swords Dance", "Protect"], 0)],
        theirs,
        4,
    );
    let v = panel(&battle, &seen);
    let ih = at(mv(&v, 0, "ironhead"), 1);
    assert!(ih.disguise && ih.min.is_none() && ih.eff.is_none(), "{ih:?}");
    assert!(!at(mv(&v, 0, "swordsdance"), 1).disguise);
    // (battler's Disguise isn't broken by Mold Breaker: neither is the panel's, which follows the
    // engine; a busted Mimikyu shows ordinary numbers)
    let mut b = battle.try_clone().unwrap();
    let mut s2 = seen.clone();
    turn(&mut b, &mut s2, "move 0", "move 0");
    let v = panel(&b, &s2);
    let ih = at(mv(&v, 0, "ironhead"), 1);
    assert!(!ih.disguise && ih.min.unwrap() > 0 && ih.eff == Some(2.0), "busted: {ih:?}");
}

#[test]
fn the_guests_view_of_a_battle_together() {
    // a battle together: one engine player ("me") holds both players' Pokémon, the host's at
    // place 0 and the guest's at place 1; the guest's game shows its own at battle position 0
    let engine = Engine::load_default().unwrap();
    let (battle, seen) = start(
        &engine,
        Format::Doubles,
        &[
            ("Garchomp", "Rough Skin", None, &["Earthquake", "Dragon Claw", "Swords Dance", "Rock Slide"], 0),
            ("Blastoise", "Torrent", None, &["Water Gun", "Ice Beam", "Protect", "Tackle"], 0),
        ],
        &[
            ("Bronzor", "Levitate", None, &["Confusion", "Protect", "Hypnosis", "Tackle"], 0),
            ("Vaporeon", "Water Absorb", None, &["Surf", "Protect", "Bite", "Tackle"], 0),
        ],
        7,
    );
    let ask = PanelAsk {
        me: "me".into(),
        foes: vec!["foe".into()],
        places: 0b10,
        swap_ours: true,
        ..Default::default()
    };
    let v = PanelView::compute_for(&battle, &ask, &seen).unwrap();
    assert_eq!(v.choosers.len(), 1, "only the guest's own Pokémon");
    let c = &v.choosers[0];
    assert_eq!((c.place, c.pos, c.name.as_str()), (0, 0, "Blastoise"));
    assert_eq!(v.mon_at(0).unwrap().species, "blastoise");
    assert_eq!(v.mon_at(2).unwrap().species, "garchomp", "the host's Pokémon is the partner");
    // its targets as the guest's game numbers them: the partner at 2, the foes at 1 / 3
    let ib = mv(&v, 0, "icebeam");
    assert_eq!(at(ib, 1).eff, Some(0.5), "Ice into Bronzor");
    assert!(ib.targets.iter().any(|t| t.pos == 2 && t.side == 0));
    let wg = mv(&v, 0, "watergun");
    assert_eq!(at(wg, 3).eff, Some(0.0), "Water Absorb");
}

#[test]
fn the_vs_guest_sees_the_host_as_its_foe() {
    let engine = Engine::load_default().unwrap();
    let setup = Setup {
        run_effects: Default::default(),
        format: Format::Doubles,
        seed: Some(3),
        mega: true,
        sides: [
            vec![Player {
                id: "me".into(),
                name: "Host".into(),
                kind: Kind::Player,
                team: team(&[
                    (
                        "Metagross",
                        "Light Metal",
                        Some("Assault Vest"),
                        &["Meteor Mash", "Protect", "Zen Headbutt", "Bullet Punch"],
                        85,
                    ),
                    (
                        "Garchomp",
                        "Rough Skin",
                        None,
                        &["Earthquake", "Dragon Claw", "Fire Fang", "Crunch"],
                        0,
                    ),
                ]),
            }],
            vec![Player {
                id: "foe".into(),
                name: "Guest".into(),
                kind: Kind::Player,
                team: team(&[
                    (
                        "Lucario",
                        "Inner Focus",
                        None,
                        &["Close Combat", "Ice Punch", "Extreme Speed", "Flash Cannon"],
                        0,
                    ),
                    ("Lapras", "Shell Armor", None, &["Water Gun", "Ice Beam", "Sing", "Growl"], 0),
                ]),
            }],
        ],
    };
    let mut battle = engine.start(&setup).unwrap();
    let mut seen = Seen::new();
    seen.observe(&battle.new_log());
    let ask = PanelAsk { me: "foe".into(), foes: vec!["me".into()], ..Default::default() };
    let v = PanelView::compute_for(&battle, &ask, &seen).unwrap();
    assert_eq!(v.choosers.len(), 2);
    // the guest's own Pokémon at 0 / 2 with their HP; the host's at 1 / 3, no hidden details
    assert_eq!(v.mon_at(0).unwrap().species, "lucario");
    assert!(v.mons.iter().filter(|m| m.side == 0).all(|m| m.hp.is_some() && m.ability.is_some()));
    assert!(v.mons.iter().filter(|m| m.side == 1).all(|m| m.hp.is_none() && m.item.is_none()));
    assert_eq!(at(mv(&v, 1, "icebeam"), 3).eff, Some(4.0), "Ice into Garchomp");
    // the host's hidden Assault Vest and EVs change nothing the guest sees
    let mut plain = setup.clone();
    plain.sides[0][0].team = team(&[
        ("Metagross", "Clear Body", None, &["Meteor Mash", "Protect", "Zen Headbutt", "Bullet Punch"], 0),
        ("Garchomp", "Rough Skin", None, &["Earthquake", "Dragon Claw", "Fire Fang", "Crunch"], 0),
    ]);
    let mut b2 = engine.start(&plain).unwrap();
    let mut s2 = Seen::new();
    s2.observe(&b2.new_log());
    let (mut va, mut vb) = (v, PanelView::compute_for(&b2, &ask, &s2).unwrap());
    va.ms = 0.0;
    vb.ms = 0.0;
    assert_eq!(va.to_json(), vb.to_json(), "the guest's panel must not read the host's hidden set");
}

/// A sleeping chooser still gets numbers (e7_panel.py doubles: Lapras asleep from a wild
/// Bronzor's Hypnosis showed ×0 / 0% on everything). battler's Sleep stops a sleeping user's move
/// at each target's TryHit (only `sleepusable` moves go through), so the panel's play must wake it.
#[test]
fn a_sleeping_chooser_still_gets_numbers() {
    let engine = Engine::load_default().unwrap();
    let (mut battle, mut seen) = start(
        &engine,
        Format::Doubles,
        &[
            (
                "Charizard",
                "Blaze",
                Some("Charizardite X"),
                &["Earthquake", "Dragon Claw", "Tailwind", "Roost"],
                0,
            ),
            ("Lapras", "Shell Armor", None, &["Dragon Pulse", "Ice Beam", "Reflect", "Protect"], 0),
        ],
        &[
            ("Bronzor", "Levitate", None, &["Spore", "Protect", "Hypnosis", "Tackle"], 0),
            ("Bronzor", "Levitate", None, &["Confusion", "Protect", "Hypnosis", "Tackle"], 0),
        ],
        5,
    );
    let v = panel(&battle, &seen);
    assert_eq!(at(mv(&v, 1, "dragonpulse"), 0).eff, Some(1.0), "Charizard Fire / Flying");
    // Charizard Mega Evolves, the first Bronzor puts Lapras to sleep
    let log = turn(&mut battle, &mut seen, "move 2,mega;move 2", "move 0,2;move 1");
    assert!(log.iter().any(|l| l.contains("Lapras") && l.contains("status:Sleep")), "{log:?}");
    let v = panel(&battle, &seen);
    assert_eq!(v.mon_at(0).unwrap().species, "charizardmegax");
    let dp = mv(&v, 1, "dragonpulse");
    let zard = at(dp, 0);
    assert_eq!(zard.eff, Some(2.0), "Dragon into Charizard-Mega-X: {zard:?}");
    assert!(zard.min.unwrap() > 0 && zard.min <= zard.max, "{zard:?}");
    let bronzor = at(dp, 1);
    assert_eq!(bronzor.eff, Some(0.5), "Dragon into Steel: {bronzor:?}");
    assert!(bronzor.min.unwrap() > 0, "{bronzor:?}");
    // the real battle: Lapras is still asleep (the panel's copies woke it, not the battle)
    let lapras = battle.full_log();
    assert!(!lapras.iter().any(|l| l.contains("curestatus") && l.contains("Lapras")));
}

/// Balls in wild doubles (docs/BATTLE_ENGINE.md "Plan: balls in wild doubles"): a foe caught with
/// the other left stays out of the panel's Pokémon (its HP box: the app's, IRONDIRC caughtFoes).
#[test]
fn a_foe_caught_with_one_left_is_not_on_the_field() {
    let engine = Engine::load_default().unwrap();
    let setup = Setup {
        format: Format::Doubles,
        seed: Some(7),
        sides: [
            vec![Player {
                id: "me".into(),
                name: "Me".into(),
                kind: Kind::Player,
                team: team(&[
                    ("Emboar", "Blaze", None, &["Bulk Up"], 0),
                    ("Serperior", "Overgrow", None, &["Coil"], 0),
                ]),
            }],
            vec![Player {
                id: "foe".into(),
                name: "Foe".into(),
                kind: Kind::Wild,
                team: team(&[
                    ("Patrat", "Run Away", None, &["Growl"], 0),
                    ("Patrat", "Run Away", None, &["Growl"], 0),
                ]),
            }],
        ],
        mega: false,
        run_effects: Roll::default(),
    };
    let mut battle = engine.start(&setup).unwrap();
    let mut seen = Seen::new();
    seen.observe(&battle.new_log());
    assert!(panel(&battle, &seen).mons.iter().any(|m| m.pos == 3));
    // a Master Ball at the right-hand foe (battler's position 2; the game's battle position 3)
    let log = turn(&mut battle, &mut seen, "item masterball,2;move 0", "move 0;move 0");
    assert!(log.iter().any(|l| l.starts_with("catch|")), "{log:#?}");
    let v = panel(&battle, &seen);
    assert!(v.mons.iter().all(|m| m.pos != 3), "the caught one isn't on the field");
    assert!(v.mons.iter().any(|m| m.pos == 1), "the other foe still is");
}
