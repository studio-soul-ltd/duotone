//! **Wild Pokémon drop the affix items** (docs/CURRENCY_ITEMS.md "Drops"; engine/host/src/loot.rs):
//! what a knock-out gives, what gives nothing, and what happens when the Bag has no room. One
//! wild battle against the Pretend game each; what a table drops is tested in loot.rs itself.
//! Needs `make engine-setup` (the battle data).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use duo_engine::Engine;
use duo_engine::affixes::Affixes;
use duo_engine::currency;
use duo_engine::own_items;
use duo_engine::party_tier::Tier;
use duo_engine::run_effects::{self, Roll};
use duo_engine_host::Guest;
use duo_engine_host::host::*;
use duo_engine_host::loot::RunFind;
use duo_engine_host::runs::RunOn;
use duo_engine_host::scq::{self, Command, id::*};
use duo_engine_host::{candies, exp_candies};

mod pretend;
use pretend::solo::*;
use pretend::{pair, shared};

/// The runs' mailbox's numbers, as the host has them (host/loot.rs): the mailbox's description
/// itself (IRONRUNS.json) isn't in the public tree.
#[allow(dead_code)]
mod runs_mailbox {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/mailboxes/IRONRUNS.rs"));
}

/// Route 19's zone (no dungeon) and Floccesy Woods' (dungeon 1).
const ROUTE: u16 = 128;
const WOODS: u16 = 220;
const LEGENDARY: u8 = 4;
const MASTER_BALL: u16 = 1;

/// The number of one of our set messages (src/text/battle.json).
fn line(key: &str) -> u32 {
    line_in("set", key)
}

/// A message's line in this file of the game's battle text ("set": about a Pokémon, "std": the rest).
fn line_in(file: &str, key: &str) -> u32 {
    let v: serde_json::Value = serde_json::from_str(include_str!("../../../src/text/battle.json")).unwrap();
    v[file][key]["line"].as_u64().unwrap() as u32
}

/// A set of this rarity (0 = plain) that changes no battle here: the Unshaken alone, not a rolled
/// set, which would be another one whenever the affix list grows. A drop asks for the rarity only.
fn rarity(rarity: u8) -> Affixes {
    Affixes { rarity, ids: if rarity == 0 { vec![] } else { vec![26] }, ..Default::default() }
}

/// A weak wild Patrat (ID 12) of this rarity.
fn wild_patrat(rarity_of_it: u8) -> GameMon {
    GameMon { affixes: rarity(rarity_of_it), ..mon(12, 504, 45, 3, 50, &[TACKLE]) }
}

/// Our strong Tepig against `foe` at `zone`: it attacks each turn.
fn game(zone: u16, foe: GameMon) -> Game {
    let tepig = mon(0, 498, 65, 60, 66, &[TACKLE]);
    let mut g = Game::new(vec![tepig], vec![foe], 1, vec![vec![Act::Fight(0, 1)]; 8]);
    g.zone = Some(zone);
    g
}

/// What a battle gave.
struct Outcome {
    result: u32,
    /// Affix items the relay put in the Bag, one entry each.
    given: Vec<u16>,
    /// The candies the relay put in the Bag (the place's loot), by the EVs they give.
    candies: Vec<u16>,
    /// The Mega Stones the relay put in the Bag.
    mega_stones: Vec<u16>,
    /// Affix items handed to the dungeon run, the player's at once and held.
    to_run: Vec<u16>,
    /// The messages `currency_drop` / `drop_no_room` shown for affix items: (Pokémon's ID, item).
    /// (The place's loot says `loot_drop`, but `drop_no_room` too when the Bag is full.)
    said: Vec<(u32, u16)>,
    no_room: Vec<(u32, u16)>,
    /// Every line the relay put in the Bag, (item, count) each.
    all_given: Vec<(u16, u32)>,
    /// Every line handed to the run, the place's loot too.
    all_to_run: Vec<(u16, u32)>,
    /// Those of them held until the boss is beaten.
    all_held: Vec<(u16, u32)>,
    /// What was said of EXP candies, in order: (the message's key, the item, how many it says).
    exp_said: Vec<(&'static str, u16, u32)>,
    /// The drops followed by "It's held until you beat the boss!", in order: (the item, how many it says).
    held_said: Vec<(u16, u32)>,
    log: String,
}

/// Plays `game` (a single battle) with this battle seed, `run` = the dungeon whose run is on.
fn play(game: Game, seed: u64, run: Option<u16>) -> Outcome {
    play_as(
        RULE_SINGLE,
        game,
        seed,
        run.map(|dungeon| RunOn { dungeon, roll: Default::default(), own: true }),
    )
}

/// Floccesy Woods' run with Treasure Sense.
fn treasure_sense() -> RunOn {
    let sense = run_effects::table().by_key("treasure_sense").unwrap().0;
    RunOn { dungeon: 1, roll: Roll { slots: vec![sense] }, own: true }
}

/// [`play`] by this rule (single, double), in this run.
fn play_as(rule: u32, mut game: Game, seed: u64, run: Option<RunOn>) -> Outcome {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut setup = HostSetup::new(SETUP_WILD, rule, CLIENTS_TWO);
    setup.seed = Some(seed);
    let mut h = Host::new(&engine, &data, setup).unwrap();
    h.set_take_items(true);
    h.set_run(run);
    let (result, _) = game.run(&mut h);
    let finds = h.take_run_finds();
    let lines = |f: &RunFind| (f.item, f.count);
    let all_to_run: Vec<(u16, u32)> = finds.iter().map(lines).collect();
    // Rust note: `repeat_n` turns (item, 2) into the item twice; `flat_map` joins the pieces.
    let affix_items = |list: &[(u16, u32)]| -> Vec<u16> {
        list.iter()
            .flat_map(|&(i, n)| std::iter::repeat_n(i, n as usize))
            .filter(|&i| currency::job_of(i).is_some())
            .collect()
    };
    let messages = |key: &str| -> Vec<(u32, u16)> {
        let set = line(key);
        let commands = shown(&h);
        let of_this_set = commands.iter().filter(|c| c.0 == SET_MESSAGE && c.1[0] == set);
        let said = of_this_set.map(|c| (c.1[1], c.1[2] as u16));
        said.filter(|&(_, item)| currency::job_of(item).is_some()).collect()
    };
    // Rust note: `find_map` gives the first answer that isn't `None`: the key whose line this is.
    let exp_said = |c: &Command| {
        let keys = ["loot_drop", "loot_drop_several", "drop_no_room"];
        let key = keys.into_iter().find(|k| c.0 == SET_MESSAGE && c.1[0] == line(k))?;
        let item = c.1[2] as u16;
        exp_candies::exp_of(item).map(|_| (key, item, c.1.get(3).copied().unwrap_or(1)))
    };
    let commands = shown(&h);
    let held_line = (MESSAGE_STANDARD, vec![line_in("std", "drop_held")]);
    let drops = ["currency_drop", "loot_drop", "loot_drop_several"].map(line);
    // Rust note: `windows(2)` gives each command together with the next one.
    let held_said: Vec<(u16, u32)> = commands
        .windows(2)
        .filter(|two| two[0].0 == SET_MESSAGE && drops.contains(&two[0].1[0]) && two[1] == held_line)
        .map(|two| (two[0].1[2] as u16, two[0].1.get(3).copied().unwrap_or(1)))
        .collect();
    assert_eq!(
        commands.iter().filter(|c| **c == held_line).count(),
        held_said.len(),
        "only ever after a drop"
    );
    Outcome {
        result,
        held_said,
        all_given: game.given.clone(),
        all_held: finds.iter().filter(|f| !f.kept).map(lines).collect(),
        exp_said: shown(&h).iter().filter_map(exp_said).collect(),
        given: affix_items(&game.given),
        candies: game.given.iter().filter_map(|&(i, _)| Some(candies::candy_of(i)?.amount)).collect(),
        mega_stones: game.given.iter().map(|&(i, _)| i).filter(|i| mega_stones().contains(i)).collect(),
        said: messages("currency_drop"),
        no_room: messages("drop_no_room"),
        to_run: affix_items(&all_to_run),
        all_to_run,
        log: h.take_log().join("\n"),
    }
}

/// Our Mega Stones' numbers (src/items.json `mega`).
fn mega_stones() -> &'static BTreeSet<u16> {
    static STONES: OnceLock<BTreeSet<u16>> = OnceLock::new();
    STONES.get_or_init(|| {
        let rows = own_items::rows(own_items::DATA).unwrap();
        rows.into_iter().filter(|(_, item)| item.get("mega").is_some()).map(|(id, _)| id).collect()
    })
}

/// What was said to be held is what was, item by item and as many of each (a drop has its own
/// message, a held line sums the turn's).
fn assert_said_as_held(o: &Outcome) {
    let sums = |list: &[(u16, u32)]| {
        let mut of_each = BTreeMap::<u16, u32>::new();
        for &(item, count) in list {
            *of_each.entry(item).or_default() += count;
        }
        of_each
    };
    assert_eq!(sums(&o.held_said), sums(&o.all_held), "{}", o.log);
}

/// Every server command the host sent.
fn shown(h: &Host<'_>) -> Vec<Command> {
    let queues = h.sent.iter().filter_map(|r| match r {
        Request::Send { cmd: ACMD_SERVER_COMMANDS, data, .. } => Some(scq::decode(data).unwrap()),
        _ => None,
    });
    queues.flatten().collect()
}

#[test]
fn a_knocked_out_pokemon_drops_an_affix_item_into_the_bag() {
    // a Legendary one always does, on a route too
    let o = play(game(ROUTE, wild_patrat(LEGENDARY)), 7, None);
    assert_eq!(o.result, RESULT_WON, "{}", o.log);
    assert_eq!(o.given.len(), 1, "{}", o.log);
    assert_eq!(o.said, [(12, o.given[0])], "said once, by name\n{}", o.log);
    assert!(o.no_room.is_empty() && o.to_run.is_empty());
    // the same battle again: the same item (replays)
    assert_eq!(play(game(ROUTE, wild_patrat(LEGENDARY)), 7, None).given, o.given);
}

#[test]
fn a_trained_pokemon_drops_one_now_and_then() {
    let one = |seed| play(game(ROUTE, wild_patrat(1)), seed, None).given.len();
    let drops: usize = (0..60).map(one).sum();
    assert!((1..20).contains(&drops), "about 8 in 100: {drops} of 60");
}

#[test]
fn a_plain_pokemon_or_a_save_without_affixes_gives_none() {
    // (a plain Patrat is rolled by the host: seed 7 leaves it plain)
    let o = play(game(ROUTE, wild_patrat(0)), 7, None);
    assert!(!o.log.contains("affixes: foe 504 rarity"), "it stays plain: {}", o.log);
    assert!(o.given.is_empty() && o.said.is_empty(), "{}", o.log);
    let mut off = game(ROUTE, wild_patrat(LEGENDARY));
    off.affixes_off = true;
    let o = play(off, 7, None);
    assert_eq!(o.result, RESULT_WON);
    assert!(o.given.is_empty() && o.said.is_empty(), "{}", o.log);
    assert!(!o.log.contains("affix items: chance"), "no table of them at all: {}", o.log);
}

#[test]
fn a_plain_pokemon_on_a_route_drops_a_mega_stone_now_and_then_even_without_affixes() {
    let one = |seed| {
        let mut g = game(ROUTE, wild_patrat(0));
        g.affixes_off = true;
        let o = play(g, seed, None);
        assert_eq!(o.log.contains("into the bag"), !o.mega_stones.is_empty(), "{}", o.log);
        o.mega_stones.len()
    };
    let drops: usize = (0..200).map(one).sum();
    assert!((1..14).contains(&drops), "about 2 in 100: {drops} of 200");
}

#[test]
fn a_caught_pokemon_drops_nothing() {
    let mut g = game(ROUTE, wild_patrat(LEGENDARY));
    g.plan = vec![vec![Act::Item(MASTER_BALL, 0, 0)]];
    let o = play(g, 7, None);
    assert_eq!(o.result, RESULT_CAUGHT, "{}", o.log);
    assert!(o.given.is_empty() && o.said.is_empty(), "{}", o.log);
}

#[test]
fn an_older_relay_that_cant_add_items_gets_no_drops() {
    let mut g = game(ROUTE, wild_patrat(LEGENDARY));
    g.zone = None;
    let o = play(g, 7, None);
    assert!(o.given.is_empty() && o.said.is_empty(), "nothing said that isn't given\n{}", o.log);
}

#[test]
fn a_full_bag_is_said_instead_of_the_drop() {
    let mut g = game(ROUTE, wild_patrat(LEGENDARY));
    g.bag_room = Some(0);
    let o = play(g, 7, None);
    assert_eq!(o.result, RESULT_WON, "the battle goes on: {}", o.log);
    assert!(o.given.is_empty() && o.said.is_empty(), "{}", o.log);
    let with_room = play(game(ROUTE, wild_patrat(LEGENDARY)), 7, None);
    assert_eq!(o.no_room, with_room.said, "the same item, with no room for it\n{}", o.log);
}

/// The first battle in the Woods whose Patrat drops `count` EXP candies and nothing else: (its seed,
/// the candy).
fn exp_drop_of(count: u32) -> (u64, u16) {
    (0..2000)
        .find_map(|seed| {
            let o = play(game(WOODS, wild_patrat(0)), seed, None);
            let (_, item, said) = *o.exp_said.first()?;
            (said == count && o.all_given.iter().map(|g| g.1).sum::<u32>() == count).then_some((seed, item))
        })
        .expect("one of 2,000 battles")
}

#[test]
fn a_dungeon_drops_one_to_three_exp_candies_and_says_how_many() {
    for (count, key) in [(1, "loot_drop"), (2, "loot_drop_several"), (3, "loot_drop_several")] {
        let (seed, candy) = exp_drop_of(count);
        let o = play(game(WOODS, wild_patrat(0)), seed, None);
        assert_eq!(o.exp_said, [(key, candy, count)], "{}", o.log);
        assert_eq!(o.all_given, vec![(candy, 1); count as usize], "one by one\n{}", o.log);
        // in a run: one line, the player's or held whole
        let run = play(game(WOODS, wild_patrat(0)), seed, Some(1));
        assert_eq!((run.exp_said, run.all_to_run), (o.exp_said, vec![(candy, count)]), "{}", run.log);
        assert!(run.all_given.is_empty());
        assert_eq!(
            (run.held_said, o.held_said),
            (run.all_held, vec![]),
            "once, however many, and only when it's held\n{}",
            run.log
        );
    }
}

#[test]
fn a_nearly_full_bag_takes_the_exp_candies_it_has_room_for() {
    let (seed, candy) = exp_drop_of(3);
    let no_room = ("drop_no_room", candy, 1);
    for (room, said) in [
        (0, vec![no_room]),
        (1, vec![("loot_drop", candy, 1), no_room]),
        (2, vec![("loot_drop_several", candy, 2), no_room]),
        (3, vec![("loot_drop_several", candy, 3)]),
    ] {
        let mut g = game(WOODS, wild_patrat(0));
        g.bag_room = Some(room);
        let o = play(g, seed, None);
        assert_eq!(o.result, RESULT_WON, "the battle goes on: {}", o.log);
        assert_eq!((o.exp_said, o.all_given.len()), (said, room as usize), "room for {room}\n{}", o.log);
    }
}

#[test]
fn a_no_room_message_never_makes_a_turn_too_long_for_the_relay() {
    // relay buffers around the size of the turn that says the drop, so that some have no space for one
    // more message (the Pretend game stops the test at a command longer than its buffer). A Bag that
    // takes some of the candies needs both messages; a full one only the second.
    let (seed, candy) = exp_drop_of(3);
    let dropped = |taken| match taken {
        0 => vec![],
        1 => vec![("loot_drop", candy, 1)],
        _ => vec![("loot_drop_several", candy, taken)],
    };
    for bag_room in [2u16, 1, 0] {
        let mut too_long = 0;
        for data_max in (100..170).step_by(4) {
            let mut g = game(WOODS, wild_patrat(0));
            (g.bag_room, g.data_max) = (Some(bag_room.into()), data_max);
            let o = play(g, seed, None);
            let at = format!("room for {bag_room}, a buffer of {data_max}\n{}", o.log);
            assert_eq!((o.result, o.all_given.len()), (RESULT_WON, usize::from(bag_room)), "{at}");
            if o.log.contains("no space in the turn") {
                too_long += 1;
                assert_eq!(o.exp_said, dropped(3), "as it was: {at}");
            } else {
                let mut said = dropped(bag_room.into());
                said.push(("drop_no_room", candy, 1));
                assert_eq!(o.exp_said, said, "{at}");
            }
        }
        assert!(too_long > 0, "room for {bag_room}: no buffer was nearly full");
    }
}

#[test]
fn no_exp_candies_outside_a_dungeon() {
    assert!((0..60).all(|seed| play(game(ROUTE, wild_patrat(LEGENDARY)), seed, None).exp_said.is_empty()));
}

#[test]
fn in_a_dungeon_run_the_drop_is_the_runs() {
    let bag = play(game(WOODS, wild_patrat(LEGENDARY)), 7, None);
    let run = play(game(WOODS, wild_patrat(LEGENDARY)), 7, Some(1));
    assert_eq!(run.said, bag.said, "said the same way");
    assert!(run.given.is_empty() && bag.to_run.is_empty());
    assert_eq!(run.to_run, bag.given, "the run's instead of put in the Bag\n{}", run.log);
    assert_eq!(run.to_run.len(), 1);
    // ... and the player is told where each one is; in the Bag there is nothing to tell
    assert_said_as_held(&run);
    assert!(bag.held_said.is_empty());
}

#[test]
fn most_of_a_runs_drops_are_the_players_at_once_and_only_the_others_are_said_to_be_held() {
    let runs: Vec<Outcome> =
        (0..60).map(|seed| play(game(WOODS, wild_patrat(LEGENDARY)), seed, Some(1))).collect();
    runs.iter().for_each(assert_said_as_held);
    let lines: usize = runs.iter().map(|o| o.all_to_run.len()).sum();
    let held: usize = runs.iter().map(|o| o.all_held.len()).sum();
    let share = 100 - 100 * held / lines;
    let percent = runs_mailbox::KEEP_PERCENT as usize;
    assert!((percent - 15..=percent + 15).contains(&share), "{share} % of {lines} lines at once");
    let again = play(game(WOODS, wild_patrat(LEGENDARY)), 7, Some(1));
    assert_eq!(again.all_held, runs[7].all_held, "the battle's seed decides");
}

#[test]
fn a_mega_stone_waits_for_the_boss() {
    let stones = |lines: &[(u16, u32)]| lines.iter().filter(|(item, _)| mega_stones().contains(item)).count();
    let won = (0..1000)
        .map(|seed| play(game(WOODS, wild_patrat(0)), seed, Some(1)))
        .find(|o| stones(&o.all_to_run) > 0)
        .expect("one of 1,000 battles");
    assert_eq!(stones(&won.all_held), stones(&won.all_to_run), "{}", won.log);
}

#[test]
fn only_wild_double_battles_drop_valuables() {
    let file: serde_json::Value =
        serde_json::from_str(include_str!("../../../src/valuable_drops.json")).unwrap();
    let names = duo_engine::names::Names::builtin().unwrap();
    let id = |i: &serde_json::Value| names.items.id(i["item"].as_str().unwrap()).unwrap();
    let sold: Vec<u16> = file["items"].as_array().unwrap().iter().map(id).collect();
    let count = |rule, places: usize| {
        let battle = |seed| {
            let mut g = game(ROUTE, wild_patrat(LEGENDARY));
            if places == 2 {
                g.mons[0].push(mon(1, 498, 65, 60, 66, &[TACKLE]));
                g.mons[1].push(GameMon { id: 13, ..wild_patrat(LEGENDARY) });
                (g.places, g.order) = (2, vec![vec![0, 1], vec![0, 1]]);
                g.plan = vec![vec![Act::Fight(0, 1), Act::Fight(0, 3)]; 8];
            }
            let o = play_as(rule, g, seed, None);
            o.all_given.iter().filter(|(item, _)| sold.contains(item)).count()
        };
        (0..20).map(battle).sum::<usize>()
    };
    assert_eq!(count(RULE_SINGLE, 1), 0);
    assert!(count(RULE_DOUBLE, 2) > 0, "half of the Legendary ones");
}

#[test]
fn beside_the_partners_run_the_drops_are_the_players_own() {
    // a co-op helper, who has cleared this dungeon: the partner's run plays in their battles, but they
    // have none that could hold a find
    let battle = |own, bag_room| {
        let mut g = game(WOODS, wild_patrat(LEGENDARY));
        g.bag_room = bag_room;
        play_as(RULE_SINGLE, g, 7, Some(RunOn { own, ..treasure_sense() }))
    };
    let (own, beside) = (battle(true, None), battle(false, None));
    assert!(beside.log.contains("Treasure Sense"), "the run's effects\n{}", beside.log);
    assert_eq!((&beside.said, &beside.exp_said), (&own.said, &own.exp_said), "the same drops");
    assert!(!own.to_run.is_empty() && !own.held_said.is_empty(), "{}", own.log);
    assert!(beside.all_to_run.is_empty() && beside.held_said.is_empty(), "nothing held\n{}", beside.log);
    assert_eq!(beside.given, own.to_run, "in the Bag");
    // ... and a full Bag is said, as outside a run
    let full = battle(false, Some(0));
    assert!(full.all_given.is_empty() && full.held_said.is_empty(), "{}", full.log);
    assert!(own.said.iter().all(|drop| full.no_room.contains(drop)), "{}", full.log);
}

#[test]
fn the_players_level_cap_chooses_the_candies() {
    // the Woods' loot has small ones for a low cap only and large ones for a high cap only
    // (src/areas/forest.json); the cap comes from the relay's snapshot
    let dropped = |level_cap| -> Vec<u16> {
        let battle = |seed| {
            let mut g = game(WOODS, wild_patrat(LEGENDARY));
            g.level_cap = level_cap;
            play(g, seed, None).candies
        };
        (0..20).flat_map(battle).collect()
    };
    let (early, late) = (dropped(17), dropped(60));
    assert!(!early.is_empty() && early.iter().all(|&evs| evs < 32), "no Bar at cap 17: {early:?}");
    assert!(!late.is_empty() && late.iter().all(|&evs| evs > 4), "no Drop at cap 60: {late:?}");
}

#[test]
fn the_party_tier_a_strong_pokemon_and_treasure_sense_multiply_the_chance() {
    // src/currency.json's own numbers, so that changing one there doesn't break this
    let v: serde_json::Value = serde_json::from_str(currency::DATA).unwrap();
    let (tiers, strong) = (&v["wild_drops"]["tier_boost"], v["wild_drops"]["strong_boost"].as_f64().unwrap());
    let said = |zone, tier: Tier, is_strong, run| {
        let mut g = game(zone, wild_patrat(LEGENDARY));
        (g.party_tier, g.strong_wild) = (Some(tier), is_strong);
        play_as(RULE_SINGLE, g, 7, run).log
    };
    for tier in Tier::ALL {
        let of_tier = tiers[tier.key()].as_f64().unwrap();
        let log = said(ROUTE, tier, false, None);
        let line = format!("affix items: chance x{of_tier:.2} (party tier {})", tier.word());
        assert!(log.contains(&line), "{line}\n{log}");
        let log = said(WOODS, tier, true, None);
        let line =
            format!("affix items: chance x{:.2} (party tier {}, strong)", of_tier * strong, tier.word());
        assert!(log.contains(&line), "{line}\n{log}");
        assert!(log.contains("the place's loot: chance x1.00"), "{log}");
    }
    let gifted = tiers["gifted"].as_f64().unwrap();
    let log = said(WOODS, Tier::Gifted, true, Some(treasure_sense()));
    let line = format!(
        "affix items: chance x{:.2} (party tier Gifted, strong, Treasure Sense)",
        gifted * strong * 1.5
    );
    assert!(log.contains(&line), "{line}\n{log}");
    assert!(log.contains("the place's loot: chance x1.50, Treasure Sense"), "{log}");
}

#[test]
fn a_boost_past_100_percent_drops_more_than_one() {
    // the Legendary tier's boost on a Legendary Pokémon's 100 %: its whole hundreds are sure
    let v: serde_json::Value = serde_json::from_str(currency::DATA).unwrap();
    let sure = v["wild_drops"]["tier_boost"]["legendary"].as_f64().unwrap() as usize;
    assert!(sure >= 2, "the data's boost no longer gives a second one: choose another tier");
    let mut g = game(ROUTE, wild_patrat(LEGENDARY));
    g.party_tier = Some(Tier::Legendary);
    let o = play(g, 7, None);
    assert!((sure..=sure + 1).contains(&o.given.len()), "{:?}\n{}", o.given, o.log);
    assert_eq!(o.said.len(), o.given.len(), "each one said");
}

/// A Legendary Patrat on the route met by a Legendary party (two drops or three), with room for this
/// many items in the Bag.
fn rich_route_battle(seed: u64, bag_room: Option<u32>) -> Outcome {
    let mut g = game(ROUTE, wild_patrat(LEGENDARY));
    (g.party_tier, g.bag_room) = (Some(Tier::Legendary), bag_room);
    play(g, seed, None)
}

#[test]
fn of_two_of_an_item_the_bag_takes_what_it_has_room_for() {
    let same = |o: &Outcome| o.given.len() == 2 && o.given[0] == o.given[1];
    let seed =
        (0..200).find(|&s| same(&rich_route_battle(s, None))).expect("two of one item within 200 battles");
    let item = rich_route_battle(seed, None).given[0];
    let o = rich_route_battle(seed, Some(1));
    assert_eq!(o.result, RESULT_WON, "{}", o.log);
    assert_eq!(o.given, [item], "the first one goes in\n{}", o.log);
    assert_eq!((o.said, o.no_room), (vec![(12, item)], vec![(12, item)]), "and only the second has no room");
}

#[test]
fn a_run_holds_one_batch_of_finds_and_the_rest_goes_into_the_bag() {
    // two Legendary Pokémon, strong, with the best party and Treasure Sense: more kinds than one
    // batch of the runs' mailbox has lines
    let lines = runs_mailbox::FIND_LINES as usize;
    let rich = |seed, bag_room| {
        let tepig = |id| mon(id, 498, 65, 60, 66, &[TACKLE]);
        let foes = vec![wild_patrat(LEGENDARY), GameMon { id: 13, ..wild_patrat(LEGENDARY) }];
        let plan = vec![vec![Act::Fight(0, 1), Act::Fight(0, 3)]; 8];
        let mut g = Game::new(vec![tepig(0), tepig(1)], foes, 2, plan);
        (g.zone, g.party_tier, g.strong_wild) = (Some(WOODS), Some(Tier::Legendary), true);
        g.bag_room = bag_room;
        play_as(RULE_DOUBLE, g, seed, Some(treasure_sense()))
    };
    // which kinds drop is the seed's and the tables' business: the first battle with too many
    let overflows = |&seed: &u64| {
        let o = rich(seed, None);
        assert!(o.all_to_run.len() <= lines, "seed {seed}: more than one batch\n{}", o.log);
        o.all_to_run.len() == lines && !o.given.is_empty()
    };
    let seed = (0..200).find(overflows).expect("more kinds than one batch within 200 battles");
    let o = rich(seed, None);
    assert_eq!(o.result, RESULT_WON, "{}", o.log);
    assert_eq!(o.all_to_run.len(), lines, "one batch, full\n{}", o.log);
    assert!(!o.given.is_empty(), "the rest in the Bag\n{}", o.log);
    assert_eq!(o.said.len(), o.to_run.len() + o.given.len(), "nothing said that isn't given\n{}", o.log);
    assert_said_as_held(&o); // (not what went into the Bag)
    // a full Bag: what was held stays held, the rest is said to have no room
    let full = rich(seed, Some(0));
    assert_eq!((full.to_run, full.given.len()), (o.to_run, 0), "{}", full.log);
    assert_eq!(full.no_room.len(), o.given.len(), "{}", full.log);
    assert_eq!(full.said.len() + full.no_room.len(), o.said.len());
}

#[test]
fn a_lost_battle_keeps_what_was_dropped_before() {
    // a wild double: Tepig knocks the Legendary Patrat out, then the Snorlax beats both of ours
    // (1 HP each); the drop went into the Bag at the knock-out, so the blackout can't take it
    let weak = |m: GameMon| GameMon { hp: 1, ..m };
    let mut g = game(ROUTE, wild_patrat(LEGENDARY));
    g.mons[0] = vec![weak(mon(0, 498, 65, 60, 66, &[TACKLE])), weak(mon(1, 546, 40, 60, 158, &[TACKLE]))];
    g.mons[1].push(mon(13, 143, 160, 60, 17, &[TACKLE]));
    g.order = vec![vec![0, 1], vec![0, 1]];
    g.places = 2;
    g.plan = vec![vec![Act::Fight(0, 1), Act::Fight(0, 3)]; 8];
    let o = play_as(RULE_DOUBLE, g, 7, None);
    assert_eq!(o.result, RESULT_LOST, "{}", o.log);
    assert_eq!(o.given.len(), 1, "{}", o.log);
    assert_eq!(o.said, [(12, o.given[0])]);
}

/// A battle with another player, the wild pair Legendary, at a zone the relay names: nothing
/// drops on either game (Q2 of docs/handover/2026-12-19-affix-items-plan.md, provisional).
#[test]
fn a_battle_together_drops_nothing() {
    let engine = Engine::load_default().unwrap();
    let data = HostData::new(&engine).unwrap();
    let mut host = shared::shared(&engine, &data, SETUP_WILD, RemoteKind::Together);
    let wild = || {
        [pair::patrat(12, 4), pair::lillipup(13, 4)]
            .map(|m| pair::GameMon { affixes: rarity(LEGENDARY), ..m })
            .to_vec()
    };
    let mut hg = pair::Game::together(vec![pair::tepig(0, 60)], wild(), vec![pair::snivy(6, 60)], vec![0; 6]);
    let mut gg = pair::Game::together(vec![pair::snivy(0, 60)], wild(), vec![pair::tepig(6, 60)], vec![0; 6]);
    (hg.zone, gg.zone) = (Some(ROUTE), Some(ROUTE));
    shared::run(&mut host, &mut hg, &mut Guest::new(), &mut gg, |_, _, _, _| {});
    let log = host.take_log().join("\n");
    assert!(matches!(hg.end, Some(Request::End { result: RESULT_WON, .. })), "{log}");
    assert!(hg.given.is_empty() && gg.given.is_empty(), "{log}");
    let said = shown(&host).iter().filter(|c| c.0 == SET_MESSAGE && c.1[0] == line("currency_drop")).count();
    assert_eq!(said, 0, "nothing said either: {log}");
}
