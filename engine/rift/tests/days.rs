//! The draw over many thousands of days and players: whatever the day, a Rift is one that can be
//! played to its end, is at the player's level, and is the same on every machine.

use std::collections::BTreeSet;

use duo_rift::rules::{RoomKind, by_id};
use duo_rift::{BossId, Caught, NoRift, Player, Rift, Rules, Ticket, way};

/// About 27 years of days, from 2026-01-01 on.
const DAYS: std::ops::Range<u32> = 20_454..30_454;

/// The level caps on the way: (badges, cap), today's and the 0.3.0 plan's
/// (docs/ROAD_PLAN.md), the last one after the Champion.
const STEPS: [(u8, u8); 11] =
    [(1, 24), (2, 24), (2, 30), (3, 36), (4, 41), (5, 46), (6, 53), (7, 51), (7, 58), (8, 75), (8, 83)];

fn player(badges: u8, cap: u8, rolls: u8) -> Player<'static> {
    // (`badges` of them, from the first on)
    Player { badges: u8::MAX >> (8 - badges), cap, rolls, flags: &[], caught: Caught::default() }
}

/// Every third day (about 37,000 Rifts) with every step of the way and a changing number of Rolls.
fn every_rift(mut look: impl FnMut(&Player, &Rift)) {
    let rules = Rules::built_in();
    for (n, day) in DAYS.step_by(3).enumerate() {
        for (badges, cap) in STEPS {
            let player = player(badges, cap, (n % 3) as u8 + 1);
            let ticket = rules.open(day, &player).unwrap();
            look(&player, &rules.describe(&ticket).unwrap());
        }
    }
}

fn kind(id: u8) -> &'static RoomKind {
    by_id(&Rules::built_in().rooms, id).unwrap()
}

fn within(n: usize, [from, to]: [u8; 2]) -> bool {
    (usize::from(from)..=usize::from(to)).contains(&n)
}

#[test]
fn every_rift_can_be_played_to_its_boss() {
    let size = &Rules::built_in().size;
    every_rift(|_, rift| {
        let rooms = rift.rooms.len();
        assert!(within(rooms + 1, size.rooms), "with the rest room: {rift:?}");
        let different: BTreeSet<u8> = rift.rooms.iter().map(|r| r.id).collect();
        assert_eq!(different.len(), rooms, "a room twice: {rift:?}");
        assert_eq!(rift.way.len(), rooms + 2, "the entrance, the rooms, the boss's: {rift:?}");
        let grass = rift.rooms.iter().filter(|r| kind(r.id).grass).count();
        assert!(within(grass, size.grass_rooms), "{rift:?}");
        assert!(within(rift.rooms.iter().map(|r| r.trainers.len()).sum(), size.trainers), "{rift:?}");
        assert!((3..=5).contains(&rift.rooms.iter().map(|r| r.finds.len()).sum::<usize>()), "{rift:?}");
        for room in &rift.rooms {
            // only places the room has, each used once
            let trainers: BTreeSet<u8> = room.trainers.iter().map(|t| t.place).collect();
            let finds: BTreeSet<u8> = room.finds.iter().map(|f| f.place).collect();
            assert_eq!((trainers.len(), finds.len()), (room.trainers.len(), room.finds.len()), "{rift:?}");
            assert!(trainers.iter().all(|&place| place < kind(room.id).trainers), "{rift:?}");
            assert!(finds.iter().all(|&place| place < kind(room.id).finds), "{rift:?}");
        }
        // every Roll comes, one room each, before the boss
        assert_eq!(rift.rolls_after.len(), usize::from(rift.ticket.rolls));
        assert!(rift.rolls_after.windows(2).all(|pair| pair[0] < pair[1]), "{rift:?}");
        assert!(rift.rolls_after.iter().all(|&after| (1..=rooms).contains(&usize::from(after))), "{rift:?}");
        let wild: BTreeSet<u16> = rift.wild.iter().map(|w| w.species).collect();
        assert_eq!(wild.len(), usize::from(size.wild_species), "{rift:?}");
    });
}

#[test]
fn trainers_are_spread_over_the_rooms() {
    every_rift(|_, rift| {
        let trainers: usize = rift.rooms.iter().map(|r| r.trainers.len()).sum();
        let empty = rift.rooms.iter().filter(|r| r.trainers.is_empty()).count();
        assert_eq!(empty, rift.rooms.len().saturating_sub(trainers), "{rift:?}");
    });
}

/// The house (docs/RIFTS_PLAN.md "The rest room"): one in every Rift, in a room of its own beside the middle room of
/// the way, where the only Roll and the second of three come. 1,000 days in each look, every step of the road, each
/// number of Rolls: no day is without it.
#[test]
fn every_rift_has_its_house_beside_the_halfway_room() {
    let rules = Rules::built_in();
    let (mut sizes, mut sides) = (BTreeSet::new(), BTreeSet::new());
    for look in 0..rules.looks.len() {
        let mut one_look = rules.clone();
        for (i, other) in one_look.looks.iter_mut().enumerate() {
            other.retired = i != look;
        }
        for day in DAYS.take(1_000) {
            for (n, (badges, cap)) in STEPS.into_iter().enumerate() {
                let rolls = n as u8 % 3 + 1;
                let ticket = one_look.open(day, &player(badges, cap, rolls)).unwrap();
                let rift = one_look.describe(&ticket).unwrap();
                let (rest, rooms) = (rift.rest, rift.rooms.len());
                assert!(kind(rest.id).rest && kind(rest.id).look == rules.looks[look].key, "{rift:?}");
                assert!(rift.rooms.iter().all(|room| !kind(room.id).rest), "a second house: {rift:?}");
                // halfway: with an odd number of rooms the middle one, else the last of the first half
                assert_eq!(usize::from(rest.beside), rooms.div_ceil(2), "{rift:?}");
                assert!(rolls == 2 || rift.rolls_after.contains(&rest.beside), "no Roll halfway: {rift:?}");
                // a free block inside the grid's ring, right beside that room
                let fork = rift.way[usize::from(rest.beside)];
                let side = (rest.at.x as i32 - fork.x as i32, rest.at.y as i32 - fork.y as i32);
                assert_eq!(side.0.abs() + side.1.abs(), 1, "{rift:?}");
                assert!(!rift.way.contains(&rest.at), "{rift:?}");
                assert!([rest.at.x, rest.at.y].iter().all(|at| (1..way::GRID - 1).contains(at)), "{rift:?}");
                sides.insert(side);
                sizes.insert(rooms + 1);
            }
        }
    }
    assert_eq!((sizes, sides.len()), (BTreeSet::from([5, 6]), 4));
}

/// A file with no rest room for a look, two of them, or one with somebody to fight is refused.
#[test]
fn a_look_has_one_safe_rest_room() {
    let mut file: serde_json::Value = serde_json::from_str(include_str!("../../../src/rifts.json")).unwrap();
    let refused =
        |file: &serde_json::Value| format!("{:#}", Rules::from_json(&file.to_string()).unwrap_err());
    let at = file["rooms"].as_array().unwrap().iter().position(|r| r["key"] == "rest_cave").unwrap();
    file["rooms"][at]["trainers"] = 1.into();
    assert!(refused(&file).contains("no trainers"));
    file["rooms"][at]["trainers"] = 0.into();
    file["rooms"][at]["rest"] = false.into();
    assert!(refused(&file).contains("cave has 0 rest rooms"));
    file["rooms"][at]["rest"] = true.into();
    file["rooms"][0]["rest"] = true.into();
    assert!(refused(&file).contains("cave has 2 rest rooms"));
}

/// RIFTS.md item 3: the amount of loot grows with the cap: never fewer finds on a day, and over many
/// days more things in all, step by step.
#[test]
fn a_higher_cap_gives_more() {
    let rules = Rules::built_in();
    let caps = [24, 30, 36, 41, 46, 53, 58, 75];
    let mut things = [0_u32; 8];
    for day in DAYS.step_by(3) {
        let mut before = 0;
        for (cap, things) in caps.into_iter().zip(&mut things) {
            let rift = rules.describe(&rules.open(day, &player(8, cap, 1)).unwrap()).unwrap();
            let finds: Vec<_> = rift.rooms.iter().flat_map(|r| &r.finds).collect();
            assert!(finds.len() >= before, "day {day}, cap {cap}");
            before = finds.len();
            *things += finds.iter().map(|f| u32::from(f.count)).sum::<u32>();
        }
    }
    // (30 only changes what lies there)
    let growing = [0, 2, 3, 4, 5, 6, 7].map(|step| things[step]);
    assert!(growing.windows(2).all(|pair| pair[0] < pair[1]), "{things:?}");
    assert!(growing[6] > growing[0] * 3 / 2, "{things:?}");
}

/// RIFTS.md rule 1: foes at cap + 0 to + 1, the boss at cap + 2.
#[test]
fn everyone_stands_at_the_level_cap() {
    every_rift(|player, rift| {
        let (cap, top) = (player.cap, |over: u8| (player.cap + over).min(100));
        assert_eq!(rift.ticket.cap, cap);
        for trainer in rift.rooms.iter().flat_map(|r| &r.trainers) {
            assert_eq!(trainer.levels.len(), if cap < 41 { 3 } else { 4 });
            assert!(trainer.levels.iter().all(|&level| level == cap || level == top(1)), "{trainer:?}");
            assert_eq!(trainer.levels.last(), Some(&top(1)));
        }
        assert!(rift.wild.iter().all(|w| w.levels == [cap, top(1)]));
        assert_eq!(rift.boss_levels.last(), Some(&top(2)));
        match rift.ticket.boss {
            BossId::Leader(_) => assert_eq!(rift.boss_levels, [[top(1); 5].as_slice(), &[top(2)]].concat()),
            _ => assert_eq!(rift.boss_levels.len(), 1),
        }
    });
}

/// A place is walked on the way to a Gym (docs/ROAD_PLAN.md's stretches, not the file's own numbers), so
/// whoever has that Gym's badge has been there.
#[test]
fn it_opens_only_where_the_player_can_reach() {
    let rules = Rules::built_in();
    let way_to_gym = [
        (1, vec!["route_19", "route_20", "floccesy_ranch"]),
        (2, vec!["virbank_complex"]),
        (4, vec!["route_4", "desert_resort"]),
        (5, vec!["route_5"]),
        (6, vec!["route_6", "chargestone_cave"]),
        (7, vec!["route_7", "route_13"]),
        (8, vec!["route_9", "route_21"]),
    ];
    let gym_past = |key: &str| {
        let stretch = way_to_gym.iter().find(|(_, places)| places.contains(&key));
        stretch.unwrap_or_else(|| panic!("{key}: which Gym does it come before?")).0
    };
    every_rift(|player, rift| {
        let spot = by_id(&rules.spots, rift.ticket.spot).unwrap();
        assert!(player.badges.count_ones() >= gym_past(&spot.key), "{spot:?}");
    });
    assert_eq!(rules.open(20_810, &player(8, 75, 1)).map(|t| t.day), Ok(20_810));
    let nobody = Player { badges: 0, ..player(1, 17, 1) };
    assert_eq!(rules.open(20_810, &nobody), Err(NoRift::NoSpot));
}

#[test]
fn a_spot_behind_a_flag_waits_for_it() {
    let mut rules = Rules::built_in().clone();
    for spot in &mut rules.spots {
        spot.flag = Some(0x100 + u16::from(spot.id));
    }
    assert!(rules.flags_asked().contains(&0x101));
    let mut late = player(8, 75, 1);
    assert_eq!(rules.open(20_810, &late), Err(NoRift::NoSpot));
    late.flags = &[0x103];
    assert!(DAYS.take(200).all(|day| rules.open(day, &late).unwrap().spot == 3));
}

#[test]
fn a_leader_comes_only_once_beaten() {
    // The badges in another order than the usual: only the third and the fifth.
    let odd = Player { badges: 0b1_0100, ..player(1, 41, 1) };
    let mut met = BTreeSet::new();
    for day in DAYS {
        if let BossId::Leader(id) = Rules::built_in().open(day, &odd).unwrap().boss {
            met.insert(id);
        }
    }
    assert_eq!(met, BTreeSet::from([3, 5]));
}

/// Item 14: each of the three pools; a catch is once per species and once per set. A player who
/// catches every one they meet meets each once, then only leaders.
#[test]
fn what_was_caught_never_comes_again() {
    let rules = Rules::built_in();
    let mut player = player(8, 75, 3);
    let (mut met, mut leaders) = (Vec::new(), 0);
    for day in DAYS {
        match rules.open(day, &player).unwrap().boss {
            BossId::Leader(_) => leaders += 1,
            BossId::Legendary(id) => {
                met.push((0, id));
                player.caught.legendaries |= 1 << (id - 1);
            }
            BossId::Star(id) => {
                met.push((1, id));
                player.caught.stars |= 1 << (id - 1);
            }
        }
    }
    let all = rules.boss.legendaries.len() + rules.boss.stars.len();
    assert_eq!(met.len(), all);
    assert_eq!(met.iter().collect::<BTreeSet<_>>().len(), all);
    assert_eq!(leaders, DAYS.len() - all);
    // with no leader beaten there is nobody left
    let mut rules = rules.clone();
    rules.boss.leaders.clear();
    assert_eq!(rules.open(20_810, &player), Err(NoRift::NoBoss));
}

#[test]
fn a_missed_boss_can_come_back() {
    let rules = Rules::built_in();
    let player = player(8, 75, 1);
    let bosses: Vec<_> = DAYS.map(|day| rules.open(day, &player).unwrap().boss).collect();
    for boss in (1..=15).map(BossId::Legendary).chain((1..=8).map(BossId::Star)) {
        assert!(bosses.iter().filter(|b| **b == boss).count() > 1, "{boss:?}");
    }
}

#[test]
fn bosses_wait_for_their_level_cap() {
    let rules = Rules::built_in();
    every_rift(|player, rift| {
        let from_cap = match rift.ticket.boss {
            BossId::Leader(_) => 0,
            BossId::Legendary(id) => by_id(&rules.boss.legendaries, id).unwrap().from_cap,
            BossId::Star(id) => by_id(&rules.boss.stars, id).unwrap().from_cap,
        };
        assert!(from_cap <= player.cap, "{:?} at cap {}", rift.ticket.boss, player.cap);
    });
}

#[test]
fn the_three_kinds_of_boss_are_equally_likely() {
    let mut counts = [0; 3];
    for day in DAYS {
        let kind = match Rules::built_in().open(day, &player(8, 75, 1)).unwrap().boss {
            BossId::Leader(_) => 0,
            BossId::Legendary(_) => 1,
            BossId::Star(_) => 2,
        };
        counts[kind] += 1;
    }
    assert!(counts.iter().all(|n| (3_150..3_520).contains(n)), "{counts:?}");
}

/// At the door the day's ticket gets the player's level and Rolls of now; its place stays, and its boss
/// unless caught since.
#[test]
fn a_ticket_is_brought_up_to_the_player_at_the_door() {
    let rules = Rules::built_in();
    let mut redrawn = 0;
    for day in DAYS {
        let mut player = player(4, 41, 1);
        let ticket = rules.open(day, &player).unwrap();
        assert_eq!(rules.refresh(ticket, &player), Ok(ticket));
        (player.badges, player.cap, player.rolls) = (0b1_1111, 46, 2);
        let raised = Ticket { cap: 46, rolls: 2, ..ticket };
        assert_eq!(rules.refresh(ticket, &player), Ok(raised));
        match ticket.boss {
            BossId::Leader(_) => continue,
            BossId::Legendary(id) => player.caught.legendaries |= 1 << (id - 1),
            BossId::Star(id) => player.caught.stars |= 1 << (id - 1),
        }
        let now = rules.refresh(ticket, &player).unwrap();
        assert_ne!(now.boss, ticket.boss);
        assert_eq!(now, Ticket { boss: now.boss, ..raised });
        redrawn += 1;
    }
    assert!(redrawn > 5_000);
}

/// Everyone gets the same rooms and the same style on a day, however far they are.
#[test]
fn a_day_has_one_layout_for_everyone() {
    let rules = Rules::built_in();
    for day in DAYS.step_by(3) {
        let seen = STEPS.map(|(badges, cap)| {
            let rift = rules.describe(&rules.open(day, &player(badges, cap, 1)).unwrap()).unwrap();
            let rooms: Vec<_> = rift
                .rooms
                .iter()
                .map(|r| (r.id, r.trainers.iter().map(|t| t.place).collect::<Vec<_>>()))
                .collect();
            (rift.archetype, rift.way, rift.rest, rooms)
        });
        // Rust note: a set keeps each different value once, so one left = all the same.
        assert_eq!(BTreeSet::from(seen).len(), 1, "day {day}");
    }
}

/// A Rift is one look from end to end, both looks come as often, and one more look leaves the other's days
/// as they were.
#[test]
fn a_day_has_one_look_and_the_others_do_not_touch_it() {
    let rules = Rules::built_in();
    let mut caves_only = rules.clone();
    caves_only.looks[1].retired = true;
    let mut forests = 0;
    for day in DAYS {
        let ticket = rules.open(day, &player(8, 65, 3)).unwrap();
        let (rift, cave) = (rules.describe(&ticket).unwrap(), caves_only.describe(&ticket).unwrap());
        let look = by_id(&rules.looks, rift.look).unwrap();
        let ids = rift.rooms.iter().map(|room| room.id).chain([rift.rest.id]);
        assert!(ids.map(kind).all(|room| room.look == look.key), "{rift:?}");
        if rift.look == cave.look {
            assert_eq!(rift, cave);
        } else {
            // the way and the bosses are the day's, whatever it looks like
            assert_eq!((&rift.way, rift.ticket), (&cave.way, cave.ticket));
            forests += 1;
        }
    }
    assert!((4_800..5_200).contains(&forests), "{forests} forests in {} days", DAYS.len());
}

#[test]
fn days_differ_and_use_the_whole_pool() {
    let rules = Rules::built_in();
    let (mut layouts, mut rooms, mut styles, mut spots) =
        (BTreeSet::new(), BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    for day in DAYS {
        let rift = rules.describe(&rules.open(day, &player(8, 75, 1)).unwrap()).unwrap();
        let ids: Vec<u8> = rift.rooms.iter().map(|r| r.id).collect();
        rooms.extend(ids.iter().copied().chain([rift.rest.id]));
        layouts.insert(ids);
        styles.insert(rift.archetype);
        spots.insert(rift.ticket.spot);
    }
    assert!(layouts.len() > 7_000, "{} different room orders in {} days", layouts.len(), DAYS.len());
    // every room of the looks in use
    let (of_look, in_use) =
        (|key: &str| rules.looks.iter().find(|look| look.key == key).unwrap(), |retired| !retired);
    let pool = rules.rooms.iter().filter(|room| in_use(room.retired) && in_use(of_look(&room.look).retired));
    assert_eq!(rooms.len(), pool.count());
    assert_eq!(styles.len(), rules.archetypes.len());
    assert_eq!(spots.len(), rules.spots.len());
}

/// The same Rifts on every machine: a fingerprint of 1,000 days, worked out on the Mac. It changes
/// when the lists in src/rifts.json do, or the draw on purpose (then put the new number here). A
/// machine that gives another number is a bug. (FNV-1a, so the test doesn't lean on the standard library's hasher.)
#[test]
fn the_same_day_gives_the_same_rift_on_every_machine() {
    let rules = Rules::built_in();
    let mut hash: u64 = 0xCBF2_9CE4_8422_2325;
    for day in DAYS.take(1_000) {
        for (badges, cap) in STEPS {
            let ticket = rules.open(day, &player(badges, cap, 2)).unwrap();
            for byte in serde_json::to_vec(&rules.describe(&ticket).unwrap()).unwrap() {
                hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3);
            }
        }
    }
    assert_eq!(hash, 0x6EF8_ACF8_AF7B_86AF, "{hash:#018X}");
}

#[test]
fn a_ticket_from_elsewhere_is_refused_not_a_crash() {
    let rules = Rules::built_in();
    let good = rules.open(20_810, &player(8, 75, 2)).unwrap();
    assert!(rules.describe(&good).is_ok());
    for bad in [
        Ticket { spot: 0, ..good },
        Ticket { spot: 200, ..good },
        Ticket { rolls: 0, ..good },
        Ticket { rolls: 4, ..good },
        Ticket { cap: 0, ..good },
        Ticket { cap: 101, ..good },
        Ticket { boss: BossId::Star(66), ..good },
        Ticket { boss: BossId::Legendary(0), ..good },
        Ticket { boss: BossId::Leader(0), ..good },
    ] {
        assert!(rules.describe(&bad).is_err(), "{bad:?}");
        // the door asks this one first
        assert_eq!(rules.refresh(bad, &player(8, 75, 2)), Err(NoRift::Impossible), "{bad:?}");
    }
    for (cap, rolls) in [(0, 1), (101, 1), (65, 0), (65, 4)] {
        let nobody = player(8, cap, rolls);
        assert_eq!(rules.open(20_810, &nobody), Err(NoRift::Impossible), "{nobody:?}");
        assert_eq!(rules.refresh(good, &nobody), Err(NoRift::Impossible), "{nobody:?}");
    }
}
