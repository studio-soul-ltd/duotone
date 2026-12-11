//! The island's rules end to end: the clock, jobs, bins, what workers gain, the store and the
//! upgrades (docs/POCKET_DIMENSION.md 7.2 piece 1).

mod common;

use common::*;
use duo_pocket::catalog::{self, Catalog, Goods, IRON_ORE, RIFT_CRYSTAL, STONE, Thing};
use duo_pocket::gains::{EV_SESSION_SECONDS, HAPPINESS_PLACE_SECONDS};
use duo_pocket::island::{BIN_START, Work};
use duo_pocket::store::START_SPACE;
use duo_pocket::{Context, Limits, Play, Pocket, PocketError, Stat, Type};

/// The farm's bin.
fn farm_loads(p: &Pocket) -> usize {
    match &p.island().unwrap().stations()[usize::from(FARM)].work {
        Work::Farm { bin, .. } => bin.loads.len(),
        _ => unreachable!(),
    }
}

/// A farm worker (fitting: Grass) on Oran Berries (6 min off-type, 3 min fitting).
fn farmer(p: &mut Pocket, c: &Context) -> duo_pocket::MemberId {
    let id = p.admit(grass(10), c).unwrap();
    p.plant(FARM, 0, c).unwrap();
    p.assign(id, FARM, 0, c).unwrap();
    id
}

// ---- jobs and bins ----

#[test]
fn a_farm_fills_its_bin_of_three_and_waits() {
    let c = open();
    let mut p = island();
    farmer(&mut p, &c);
    live(&mut p, 0, 30 * MIN, &c);
    let r = p.take_report();
    assert_eq!(r.jobs.iter().map(|j| j.at).collect::<Vec<_>>(), [3 * MIN, 6 * MIN, 9 * MIN]);
    assert_eq!(farm_loads(&p), usize::from(BIN_START));
    let items = p.collect(FARM, &c).unwrap();
    assert_eq!(items, vec![Goods { what: Thing::Item(155), count: 3 }; 3]);
    // it starts again from when the player emptied it
    live(&mut p, 30 * MIN, 3 * MIN, &c);
    assert_eq!(p.take_report().jobs.iter().map(|j| j.at).collect::<Vec<_>>(), [33 * MIN]);
}

#[test]
fn any_pokemon_does_any_job_a_fitting_one_faster() {
    let c = open();
    let mut p = island();
    let id = p.admit(fire(10), &c).unwrap();
    p.plant(FARM, 0, &c).unwrap();
    p.assign(id, FARM, 0, &c).unwrap();
    live(&mut p, 0, 12 * MIN, &c);
    assert_eq!(p.take_report().jobs.iter().map(|j| j.at).collect::<Vec<_>>(), [6 * MIN, 12 * MIN]);
}

#[test]
fn a_mine_fills_its_cart_and_collecting_fills_the_pouch() {
    let c = open();
    let mut p = island();
    let id = p.admit(mon(74, [Type::ROCK, Type::GROUND], 10), &c).unwrap();
    p.assign(id, MINE, 0, &c).unwrap();
    live(&mut p, 0, 2 * HOUR, &c);
    assert_eq!(p.take_report().jobs.len(), 3, "10 min a load for a fitting worker, then the cart is full");
    assert!(p.collect(MINE, &c).unwrap().is_empty(), "materials go to the pouch, not the bag");
    let found: u16 = p.island().unwrap().pouch().values().sum();
    assert!(found >= 3, "three loads of at least one each");
}

#[test]
fn a_bench_crafts_its_orders_and_gives_back_what_was_not_made() {
    let c = open();
    let mut p = island();
    p.add_material(STONE, 10).unwrap();
    p.add_material(IRON_ORE, 5).unwrap();
    assert_eq!(p.order(BENCH, 0, 9, &c), Err(PocketError::NotEnough));
    p.order(BENCH, 0, 3, &c).unwrap(); // 2 Stone + 1 Iron Ore each: paid now
    assert_eq!(p.island().unwrap().pouch().get(&STONE), Some(&4));
    let id = p.admit(fire(10), &c).unwrap(); // Fire fits the bench: 30 s a Poké Ball
    p.assign(id, BENCH, 0, &c).unwrap();
    live(&mut p, 0, MIN, &c);
    assert_eq!(p.take_report().jobs.len(), 2);
    p.cancel_orders(BENCH, &c).unwrap();
    assert_eq!(p.island().unwrap().pouch().get(&STONE), Some(&6));
    assert_eq!(p.island().unwrap().pouch().get(&IRON_ORE), Some(&3));
    let made: u16 = p.collect(BENCH, &c).unwrap().iter().map(|g| g.count).sum();
    assert!(made >= 2);
}

#[test]
fn basics_can_be_made_by_hand() {
    let c = open();
    let mut p = island();
    p.add_material(STONE, 2).unwrap();
    assert_eq!(p.craft_by_hand(3, &c), Err(PocketError::NotByHand));
    assert_eq!(p.craft_by_hand(2, &c), Ok(Goods { what: Thing::Item(18), count: 1 }));
    assert_eq!(p.craft_by_hand(2, &c), Err(PocketError::NotEnough));
}

#[test]
fn a_record_that_does_not_read_does_not_work() {
    let c = open();
    let mut p = island();
    let mut broken = grass(10);
    broken[135] = 0;
    let id = p.admit(broken, &c).unwrap();
    p.plant(FARM, 0, &c).unwrap();
    p.assign(id, FARM, 0, &c).unwrap();
    live(&mut p, 0, HOUR, &c);
    assert!(p.take_report().jobs.is_empty());
    assert_eq!(p.store().member(id).unwrap().mon, broken, "nothing written to it");
}

// ---- the clock ----

/// A busy island: every station working, two machines, a bench with orders, a worker at the
/// level cap, a farmer whose mood climbs past happy and happiest.
fn busy(c: &Context) -> Pocket {
    let mut p = island();
    rich(&mut p);
    p.add_material(STONE, 400).unwrap();
    p.build(catalog::UP_SECOND_MACHINE, Some(Stat::Attack), c).unwrap();
    farmer(&mut p, c);
    let m = p.admit(mon(74, [Type::ROCK, Type::ROCK], 10), c).unwrap();
    p.assign(m, MINE, 0, c).unwrap();
    let capped = p.admit(fire(30), c).unwrap(); // at the cap (30): its work banks
    p.assign(capped, MACHINE, 0, c).unwrap();
    let fighter = p.admit(mon(66, [Type::FIGHTING, Type::FIGHTING], 10), c).unwrap();
    p.assign(fighter, 4, 0, c).unwrap();
    p.order(BENCH, 2, 200, c).unwrap();
    let crafter = p.admit(fire(15), c).unwrap();
    p.assign(crafter, BENCH, 0, c).unwrap();
    p
}

#[test]
fn live_ticks_one_long_step_and_time_away_give_the_same_island() {
    let c = ctx(30, 252, 1);
    let day = 24 * HOUR;
    let mut a = busy(&c);
    let saved = a.save();
    live(&mut a, 0, day, &c);
    let mut b = busy(&c);
    b.tick(T0 + day as i64, day);
    b.settle(&c);
    let mut away = Pocket::load(&saved).unwrap();
    away.resume(T0 + day as i64, 0);
    away.settle(&c);
    assert_eq!(a.save(), b.save());
    assert_eq!(a.save(), away.save());
    // it covered what it should: moods past 80, the bank full at the cap, crafts made
    let r = b.take_report();
    assert!(a.store().members().iter().any(|m| m.happiness >= 80));
    assert!(!r.at_cap.is_empty());
    assert!(r.jobs.iter().any(|j| j.station == BENCH));
}

#[test]
fn an_order_of_nothing_is_refused() {
    let c = open();
    let mut p = island();
    assert_eq!(p.order(BENCH, 0, 0, &c), Err(PocketError::NothingOrdered));
}

#[test]
fn a_cancel_gives_back_what_was_paid_even_if_the_recipe_changed() {
    let c = open();
    let mut p = island();
    p.add_material(STONE, 4).unwrap();
    p.order(BENCH, 2, 2, &c).unwrap(); // 2 Stone each
    let mut later = Catalog::stand_in();
    later.recipes[2].inputs = vec![(IRON_ORE, 5)];
    let c2 = Context { catalog: &later, ..c };
    p.cancel_orders(BENCH, &c2).unwrap();
    assert_eq!(p.island().unwrap().pouch().get(&STONE), Some(&4));
    assert_eq!(p.island().unwrap().pouch().get(&IRON_ORE), None);
}

#[test]
fn a_mine_with_nothing_to_find_does_not_run() {
    let mut data = Catalog::stand_in();
    data.ores.iter_mut().for_each(|o| o.weight = 0);
    let c =
        Context { catalog: &data, dex: &DEX, limits: Limits { level_cap: 100, ev_ceiling: 252, badges: 0 } };
    let mut p = island();
    let id = p.admit(mon(74, [Type::ROCK, Type::GROUND], 10), &c).unwrap();
    p.assign(id, MINE, 0, &c).unwrap();
    live(&mut p, 0, HOUR, &c);
    assert!(p.take_report().jobs.is_empty(), "no EXP from a mine that can't fill");
}

#[test]
fn cap_0_means_no_cap_on_the_island() {
    let c = ctx(0, 252, 0);
    let mut p = island();
    let id = p.admit(electric(5), &c).unwrap();
    p.assign(id, MACHINE, 0, &c).unwrap();
    live(&mut p, 0, HOUR, &c);
    let f = facts(&p.store().member(id).unwrap().mon);
    assert!(f.level > 5);
    assert_eq!(f.banked, 0);
}

#[test]
fn changing_a_record_runs_the_island_up_to_now_first() {
    let c = open();
    let mut p = island();
    let id = farmer(&mut p, &c);
    p.tick(T0 + 10 * MIN as i64, 10 * MIN);
    let mon = p.mon_mut(id, &c).unwrap();
    mon[3] = Type::FIRE.0; // "evolves" into a Fire type: off-type from now on
    mon[4] = Type::FIRE.0;
    assert_eq!(p.take_report().jobs.len(), 3, "the past was worked as a Grass type");
}

#[test]
fn a_long_absence_gives_full_bins_and_no_more() {
    let c = open();
    let mut p = island();
    let id = farmer(&mut p, &c);
    let before = facts(&p.store().member(id).unwrap().mon).exp;
    let mut p = Pocket::load(&p.save()).unwrap();
    p.resume(T0 + 90 * 86_400, 0); // three months away
    p.settle(&c);
    assert_eq!(p.island().unwrap().clock().now(), duo_pocket::clock::AWAY_CAP);
    let r = p.take_report();
    assert_eq!(r.jobs.len(), 3, "the bin of 3 caps it");
    let exp = facts(&p.store().member(id).unwrap().mon).exp;
    assert_eq!(exp - before, r.jobs.iter().map(|j| j.exp).sum::<u32>());
}

#[test]
fn the_clock_set_back_gives_nothing_and_takes_nothing() {
    let c = open();
    let mut p = island();
    farmer(&mut p, &c);
    live(&mut p, 0, 4 * MIN, &c);
    assert_eq!(p.take_report().jobs.len(), 1);
    let mut p = Pocket::load(&p.save()).unwrap();
    p.resume(T0 - 86_400, 0);
    p.settle(&c);
    assert!(p.take_report().jobs.is_empty());
    assert_eq!(farm_loads(&p), 1, "the harvest is still there");
}

#[test]
fn a_clock_jump_while_running_is_ignored() {
    let c = open();
    let mut p = island();
    farmer(&mut p, &c);
    p.tick(T0 + 60, 60);
    p.tick(T0 + 120 + 6 * HOUR as i64, 120);
    p.settle(&c);
    assert!(p.take_report().jobs.is_empty(), "two minutes passed, not six hours");
    p.tick(T0 + 180 + 6 * HOUR as i64, 180);
    p.settle(&c);
    assert_eq!(p.take_report().jobs.len(), 1, "and it counts on from there");
}

#[test]
fn play_moves_the_island_on() {
    let c = open();
    let mut p = island();
    farmer(&mut p, &c);
    p.play(Play::BattleWon);
    p.play(Play::BattleWon);
    p.settle(&c);
    assert_eq!(p.take_report().jobs.len(), 1, "4 minutes: one 3-minute harvest");
    p.play(Play::GymWon);
    p.settle(&c);
    assert_eq!(farm_loads(&p), 3, "a Gym's 30 minutes fill the bin");
    p.play(Play::DungeonRoom);
    assert_eq!(p.island().unwrap().clock().now(), (4 + 30 + 15) * MIN);
}

#[test]
fn nothing_runs_before_the_island_opens() {
    let c = open();
    let mut p = Pocket::new();
    p.play(Play::GymWon);
    p.settle(&c);
    assert!(p.island().is_none());
    assert_eq!(p.plant(FARM, 0, &c), Err(PocketError::IslandClosed));
    assert!(p.admit(grass(5), &c).is_ok(), "the store works from the start (Q3)");
}

// ---- what workers gain ----

#[test]
fn work_exp_at_the_cap_banks_one_level_then_stops() {
    let c = ctx(30, 252, 0);
    let mut p = island();
    let id = p.admit(fire(30), &c).unwrap(); // off-type at the Speed machine: 8 EVs a session
    p.assign(id, MACHINE, 0, &c).unwrap();
    live(&mut p, 0, 4 * HOUR, &c);
    let r = p.take_report();
    let f = facts(&p.store().member(id).unwrap().mon);
    assert_eq!(f.level, 30);
    let one_level = 31u32.pow(3) - 30u32.pow(3);
    assert_eq!(f.banked, one_level / BANK_UNIT * BANK_UNIT, "the record: whole units");
    let rest = u32::from(p.store().member(id).unwrap().bank_rest);
    assert_eq!(f.banked + rest, one_level, "with the store's rest: one level exactly");
    assert!(r.at_cap.contains(&id));
    assert!(p.at_level_cap(id, &c));
    assert_eq!(r.jobs.iter().map(|j| j.exp).sum::<u32>(), 0, "nothing past the cap's level");
}

#[test]
fn a_level_up_from_work_waits_for_the_player() {
    let c = open();
    let mut p = island();
    let id = p.admit(electric(2), &c).unwrap();
    p.assign(id, MACHINE, 0, &c).unwrap();
    live(&mut p, 0, 30 * MIN, &c);
    let r = p.take_report();
    let level = facts(&p.store().member(id).unwrap().mon).level;
    assert!(level > 2);
    assert_eq!(r.levelled.get(&id), Some(&(2, level)));
    assert_eq!(p.store().member(id).unwrap().unseen_from, Some(2), "its card shows \"!\"");
    p.seen(id);
    assert_eq!(p.store().member(id).unwrap().unseen_from, None);
}

#[test]
fn a_machine_gives_8_evs_a_session_twice_for_a_fitting_type() {
    let c = open();
    let mut p = island();
    let fits = p.admit(electric(10), &c).unwrap();
    p.assign(fits, MACHINE, 0, &c).unwrap();
    live(&mut p, 0, u64::from(EV_SESSION_SECONDS), &c);
    assert_eq!(facts(&p.store().member(fits).unwrap().mon).evs[Stat::Speed.index()], 16);
    let off = p.admit(fire(10), &c).unwrap();
    p.assign(off, MACHINE, 0, &c).unwrap();
    live(&mut p, u64::from(EV_SESSION_SECONDS), u64::from(EV_SESSION_SECONDS), &c);
    assert_eq!(facts(&p.store().member(off).unwrap().mon).evs[Stat::Speed.index()], 8);
}

#[test]
fn a_machine_stops_at_the_badge_ceiling_and_goes_on_when_it_rises() {
    let mut c = ctx(100, 30, 0);
    let mut p = island();
    let id = p.admit(electric(10), &c).unwrap();
    p.assign(id, MACHINE, 0, &c).unwrap();
    live(&mut p, 0, 2 * HOUR, &c);
    assert_eq!(p.take_report().jobs.len(), 2, "16 + 14 = 30, then it stands still (no EXP either)");
    assert_eq!(facts(&p.store().member(id).unwrap().mon).evs[Stat::Speed.index()], 30);
    c.limits.ev_ceiling = 60; // a badge
    live(&mut p, 2 * HOUR, 2 * HOUR, &c);
    assert_eq!(facts(&p.store().member(id).unwrap().mon).evs[Stat::Speed.index()], 60);
}

#[test]
fn a_pokemon_in_a_place_that_suits_it_grows_happier() {
    let c = open();
    let mut p = island();
    let g = p.admit(grass(5), &c).unwrap(); // Grass: at home in the meadow
    let f = p.admit(fire(5), &c).unwrap();
    live(&mut p, 0, 2 * HOUR, &c);
    assert_eq!(p.store().member(g).unwrap().happiness, (2 * HOUR / HAPPINESS_PLACE_SECONDS) as u8);
    assert_eq!(p.store().member(f).unwrap().happiness, 0);
}

// ---- the store ----

#[test]
fn space_starts_at_one_place_for_16() {
    let c = open();
    let mut p = Pocket::new();
    assert_eq!(p.store().space(), usize::from(START_SPACE));
    for _ in 0..16 {
        p.admit(grass(5), &c).unwrap();
    }
    assert_eq!(p.admit(grass(5), &c), Err(PocketError::StoreFull));
}

#[test]
fn an_old_pc_moves_across_over_the_limit() {
    let c = open();
    let mut p = Pocket::new();
    for _ in 0..30 {
        p.admit_from_old_pc(fire(5), &c).unwrap();
    }
    assert_eq!(p.store().members().len(), 30);
    assert_eq!(p.admit(fire(5), &c), Err(PocketError::StoreFull));
}

#[test]
fn a_worker_taken_out_while_it_works_keeps_what_it_earned() {
    let c = open();
    let mut p = island();
    let id = farmer(&mut p, &c);
    live(&mut p, 0, 4 * MIN, &c); // one harvest at 3 min, a third of the next done by 4 min
    let out = p.take_out(id, &c).unwrap();
    assert!(facts(&out).exp > 10u32.pow(3), "its work EXP came with it");
    assert!(p.store().member(id).is_none());
    assert_eq!(p.island().unwrap().seat_of(id), None);
    assert_eq!(farm_loads(&p), 1, "the bin keeps its harvest");
    // the next worker finishes the harvest the first one started
    let next = p.admit(grass(10), &c).unwrap();
    p.assign(next, FARM, 0, &c).unwrap();
    live(&mut p, 4 * MIN, 2 * MIN, &c);
    assert_eq!(p.take_report().jobs.last().map(|j| (j.worker, j.at)), Some((next, 6 * MIN)));
}

#[test]
fn swapping_with_the_party_frees_the_job_and_keeps_the_place() {
    let c = open();
    let mut p = island();
    let id = farmer(&mut p, &c);
    let (newcomer, out) = p.swap(id, fire(20), &c).unwrap();
    assert_eq!(facts(&out).species, 540);
    assert_eq!(p.store().member(newcomer).unwrap().place, 0);
    assert_eq!(p.island().unwrap().seat_of(newcomer), None);
    assert_eq!(p.island().unwrap().stations()[usize::from(FARM)].seats[0].worker, None);
}

#[test]
fn one_job_at_a_time() {
    let c = open();
    let mut p = island();
    let id = farmer(&mut p, &c);
    assert_eq!(p.assign(id, MINE, 0, &c), Ok(None));
    assert_eq!(p.island().unwrap().seat_of(id), Some((MINE, 0)));
    assert_eq!(p.island().unwrap().stations()[usize::from(FARM)].seats[0].worker, None);
    let other = p.admit(grass(5), &c).unwrap();
    assert_eq!(p.assign(other, MINE, 0, &c), Ok(Some(id)), "the last worker is handed back idle");
    assert_eq!(p.assign(other, MINE, 1, &c), Err(PocketError::NoSuchSeat));
}

// ---- upgrades ----

/// Enough of every stand-in material for the first badge's upgrades.
fn rich(p: &mut Pocket) {
    for m in [STONE, IRON_ORE, RIFT_CRYSTAL] {
        p.add_material(m, 50).unwrap();
    }
}

#[test]
fn the_first_badge_offers_its_upgrades_in_any_order() {
    let mut p = island();
    assert!(p.offered(&ctx(100, 252, 0)).is_empty());
    let c = ctx(100, 252, 1);
    assert_eq!(p.offered(&c).len(), 4, "the badge-2 one isn't offered yet");
    assert_eq!(p.build(catalog::UP_MORE_SPACE, None, &c), Err(PocketError::NotEnough));
    rich(&mut p);
    p.build(catalog::UP_MORE_SPACE, None, &c).unwrap();
    assert_eq!(p.store().space(), 24);
    p.build(catalog::UP_FARM_BIN, None, &c).unwrap();
    match &p.island().unwrap().stations()[usize::from(FARM)].work {
        Work::Farm { bin, .. } => assert_eq!(bin.size, BIN_START + 2),
        _ => unreachable!(),
    }
    assert_eq!(p.build(catalog::UP_FARM_BIN, None, &c), Err(PocketError::AlreadyBuilt));
    assert_eq!(p.offered(&c).len(), 2);
    assert_eq!(p.island().unwrap().pouch().get(&STONE), Some(&(50 - 12 - 10)));
}

#[test]
fn one_machine_at_the_start_and_another_as_an_upgrade() {
    let c = ctx(100, 252, 1);
    let mut p = island();
    let machines = |p: &Pocket| {
        p.island().unwrap().stations().iter().filter(|s| matches!(s.work, Work::Machine { .. })).count()
    };
    assert_eq!(machines(&p), 1);
    rich(&mut p);
    assert_eq!(p.build(catalog::UP_SECOND_MACHINE, None, &c), Err(PocketError::NeedsStat));
    assert_eq!(p.build(catalog::UP_SECOND_MACHINE, Some(Stat::Speed), &c), Err(PocketError::StatTaken));
    let stone = p.island().unwrap().pouch().get(&STONE).copied();
    p.build(catalog::UP_SECOND_MACHINE, Some(Stat::Attack), &c).unwrap();
    assert_eq!(machines(&p), 2);
    assert_eq!(p.island().unwrap().machine(Stat::Attack), Some(4));
    assert_eq!(p.island().unwrap().pouch().get(&STONE).copied(), stone, "a refused build paid nothing");
    let mut q = island();
    assert_eq!(q.open_island(T0, 0, Stat::Hp), Err(PocketError::IslandOpen));
    rich(&mut q);
    assert_eq!(q.build(99, None, &c), Err(PocketError::NoSuchUpgrade));
}

#[test]
fn a_machine_with_two_seats_trains_two_at_once() {
    let c = ctx(100, 252, 2);
    let mut p = island();
    rich(&mut p);
    assert_eq!(p.build(catalog::UP_MACHINE_SEAT, Some(Stat::Hp), &c), Err(PocketError::NoSuchStation));
    p.build(catalog::UP_MACHINE_SEAT, Some(Stat::Speed), &c).unwrap();
    let a = p.admit(electric(10), &c).unwrap();
    let b = p.admit(fire(10), &c).unwrap();
    p.assign(a, MACHINE, 0, &c).unwrap();
    p.assign(b, MACHINE, 1, &c).unwrap();
    live(&mut p, 0, u64::from(EV_SESSION_SECONDS), &c);
    let speed = |id| facts(&p.store().member(id).unwrap().mon).evs[Stat::Speed.index()];
    assert_eq!((speed(a), speed(b)), (16, 8));
}
