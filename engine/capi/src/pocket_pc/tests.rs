//! duo_pocket_pc's tests (moved out of pocket_pc.rs: stations review finding 1). Its helpers
//! (`handle`, `act_ready`, `rec`) serve crate::pocket_stations' tests too.

use super::*;

use crate::pocket_stations::StationChange;
use duo_pocket_keep::Keeper;
use std::path::Path;

pub(crate) fn handle(dir: &Path) -> DuoPocket {
    DuoPocket::with(Keeper::open(&dir.join("t.sav"), None), crate::pocket_link::PocketLink::new(7))
}

fn act(p: &mut DuoPocket, json: &str) -> serde_json::Value {
    // SAFETY: a null engine is allowed (no species data).
    let dex = unsafe { game_dex(ptr::null()) };
    let ctx = Context { catalog: catalog(), dex: &dex, limits: p.limits(), plan: land_plan() };
    let change = Change::read(json).unwrap();
    serde_json::to_value(apply(p, change, &ctx)).unwrap()
}

/// The island opened as the page opens it at the Pocket Key's first use.
pub(crate) fn open_island(p: &mut DuoPocket) {
    assert_eq!(act(p, OPEN), serde_json::json!({"ok": true}));
}

const OPEN: &str = r#"{"do":"open_island","wall":1800000000,"timer":0}"#;

pub(crate) fn rec(b: u8) -> String {
    to_hex(&[b; MON_BYTES])
}

#[test]
fn hex_round_trips_and_refuses_bad_lengths() {
    let mon = [0xAB; MON_BYTES];
    assert_eq!(from_hex(&to_hex(&mon)), Some(mon));
    assert_eq!(from_hex("abc"), None);
    assert_eq!(from_hex(&"zz".repeat(MON_BYTES)), None);
}

#[test]
fn the_pocket_keys_first_use_opens_the_island_for_good() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = handle(dir.path());
    // (no game: the link serves nothing, the head still answers)
    let mem = DuoGameMemory { user: ptr::null_mut(), read: None, write: None };
    let island = |p: &DuoPocket| serde_json::to_value(head(p, &mem)).unwrap()["island"].clone();
    let id = act(&mut p, &format!(r#"{{"do":"admit","place":0,"mon":"{}"}}"#, rec(1)))["id"].clone();
    assert_eq!(island(&p), false);
    let revision = p.link.revision();
    open_island(&mut p);
    assert_eq!(island(&p), true);
    assert_ne!(p.link.revision(), revision, "the page reads the store again, the next save writes it");
    let clock = p.keeper.pocket().island().unwrap().clock().clone();
    assert_eq!((clock.now(), clock.seen_wall()), (0, 1_800_000_000), "it starts at the device's time");
    // once: a second opening would start the island over
    assert_eq!(act(&mut p, OPEN)["error"], "island_open");
    let members = p.keeper.pocket().store().members();
    assert_eq!(members.iter().map(|m| serde_json::json!(m.id.0)).collect::<Vec<_>>(), [id], "nobody moved");
}

/// The island's time goes on after a save and a load, on a device that has been up for days (the
/// app passes the opening the same timer its clock ticks with).
#[test]
fn an_opened_islands_time_goes_on_after_a_load() {
    const WALL: i64 = 1_800_000_000;
    const UP: u64 = 12 * 86_400;
    let dir = tempfile::tempdir().unwrap();
    let clock = |p: &mut DuoPocket, after: u64, woke: i32| {
        // SAFETY: a live handle, no engine.
        let r = unsafe {
            crate::pocket_land::duo_pocket_clock(p, ptr::null(), WALL + after as i64, UP + after, woke)
        };
        assert_eq!(r, 0);
        p.keeper.pocket().island().unwrap().clock().now()
    };
    let mut p = handle(dir.path());
    let open = format!(r#"{{"do":"open_island","wall":{WALL},"timer":{UP}}}"#);
    assert_eq!(act(&mut p, &open)["ok"], true);
    assert_eq!(clock(&mut p, 10, 0), 10, "the uptime isn't island time");
    let mut q = handle(&dir.path().join("loaded"));
    *q.keeper.pocket_mut() = duo_pocket::Pocket::load(&p.keeper.pocket().save()).unwrap();
    assert_eq!(clock(&mut q, 20, 1), 20);
    assert_eq!(clock(&mut q, 35, 0), 35);
}

#[test]
fn the_test_switches_refuse_what_they_cant_do() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = handle(dir.path());
    let give = |p: &mut DuoPocket, material, count| {
        // SAFETY: a live handle.
        unsafe { crate::pocket::duo_pocket_test_materials(p, material, count) }
    };
    assert_eq!(give(&mut p, 0, 0), -1, "nothing to give");
    assert_eq!(give(&mut p, 999, 5), -1, "no such material");
    assert_eq!(give(&mut p, 0, 20), 0, "the Materials are the player's: no island needed");
    assert_eq!(p.keeper.pocket().materials().count(0), 20, "20 Stone in the Materials");
    open_island(&mut p);
    // SAFETY: a live handle.
    assert_eq!(unsafe { crate::pocket::duo_pocket_test_badges(&mut p, 9) }, -1);
    // SAFETY: null is allowed.
    assert_eq!(unsafe { crate::pocket::duo_pocket_test_badges(ptr::null_mut(), 3) }, -1);
    // the badges are this handle's own (piece 5): another store's rules don't see them
    let other = handle(dir.path());
    // SAFETY: a live handle.
    assert_eq!(unsafe { crate::pocket::duo_pocket_test_badges(&mut p, 3) }, 0);
    assert_eq!((p.limits().badges, other.limits().badges), (3, 0));
    assert!(p.limits().known && !other.limits().known, "a switch set counts as said; none: wait");
    // SAFETY: a live handle.
    assert_eq!(unsafe { crate::pocket::duo_pocket_test_badges(&mut p, -1) }, 0);
    assert_eq!(p.limits().badges, 0, "-1: the game's again (none said: 0)");
    assert!(!p.limits().known, "and nothing said: the island waits for the game's field step");
}

#[test]
fn the_land_is_cleared_through_the_page_and_the_clock_runs() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = handle(dir.path());
    let a = act(&mut p, &format!(r#"{{"do":"admit","place":0,"mon":"{}"}}"#, rec(1)));
    let id = a["id"].as_u64().unwrap();
    let tree = (0..80u16)
        .flat_map(|z| (0..104u16).map(move |x| (x, z)))
        .find(|&t| land_plan().fresh_land().obstacle_at(t).is_some())
        .unwrap();
    let clear = format!(r#"{{"do":"clear","id":{id},"tile":[{},{}]}}"#, tree.0, tree.1);
    assert_eq!(act(&mut p, &clear)["error"], "island_closed");
    open_island(&mut p);
    // no engine yet (its data loads in the background): the island waits, nothing is changed
    assert_eq!(act(&mut p, &clear)["error"], "not_ready");
    let stop = format!(r#"{{"do":"stop_clearing","tile":[{},{}]}}"#, tree.0, tree.1);
    assert_eq!(act(&mut p, &stop)["error"], "not_ready");
    // the clock: a wake, then ticks; nothing cleared, so nothing changed for the island
    let clock = |p: &mut DuoPocket, wall: i64, timer: u64, woke: i32| {
        // SAFETY: a live handle (or null), no engine.
        unsafe { crate::pocket_land::duo_pocket_clock(p, ptr::null(), wall, timer, woke) }
    };
    let revision = p.link.revision();
    let now = |p: &DuoPocket| p.keeper.pocket().island().unwrap().clock().now();
    assert_eq!(clock(&mut p, 1_800_000_000, 5, 1), 0);
    let woke = now(&p);
    assert_eq!(clock(&mut p, 1_800_000_060, 65, 0), 0);
    assert_eq!(now(&p), woke + 60, "a minute ticked");
    assert_eq!(p.link.revision(), revision, "time passing alone isn't a change");
    // SAFETY: a null handle is allowed.
    let null = unsafe { crate::pocket_land::duo_pocket_clock(ptr::null_mut(), ptr::null(), 0, 0, 0) };
    assert_eq!(null, -1);
}

#[test]
fn the_heads_up_shows_three_times_then_never_and_dont_tell_me_again_is_saved() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = handle(dir.path());
    // SAFETY: a live handle.
    let tip = |p: &DuoPocket| unsafe { crate::pocket_fit::duo_pocket_fit_tip(p) };
    assert_eq!(tip(&p), 1);
    let revision = p.link.revision();
    for _ in 0..3 {
        assert_eq!(act(&mut p, r#"{"do":"fit_tip_seen","never":false}"#)["ok"], true);
    }
    assert_eq!(tip(&p), 0, "three times at most");
    assert_ne!(p.link.revision(), revision, "a change the save gate counts");
    let mut q = handle(tempfile::tempdir().unwrap().path());
    assert_eq!(act(&mut q, r#"{"do":"fit_tip_seen","never":true}"#)["ok"], true);
    assert_eq!(tip(&q), 0, "Don't tell me again");
    // SAFETY: null handles are allowed.
    assert_eq!(unsafe { crate::pocket_fit::duo_pocket_fit_tip(ptr::null()) }, -1);
}

#[test]
fn the_page_moves_pokemon_in_and_out() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = handle(dir.path());
    let a = act(&mut p, &format!(r#"{{"do":"admit","place":0,"mon":"{}"}}"#, rec(1)));
    assert_eq!(a["ok"], true);
    let id = a["id"].as_u64().unwrap();
    // swapped with a party Pokémon: the newcomer keeps the place, the old record comes back
    let s = act(&mut p, &format!(r#"{{"do":"swap","id":{id},"mon":"{}"}}"#, rec(2)));
    assert_eq!(s["mon"], rec(1));
    let new = s["id"].as_u64().unwrap();
    assert_ne!(new, id);
    // its markings changed by the game: the same Pokémon (PID), other bytes
    let mut marked = rec(2);
    marked.replace_range(8.., &rec(3)[8..]);
    let set = act(&mut p, &format!(r#"{{"do":"set","id":{new},"mon":"{marked}"}}"#));
    assert_eq!(set["ok"], true);
    let t = act(&mut p, &format!(r#"{{"do":"take","id":{new}}}"#));
    assert_eq!(t["mon"], marked);
    assert!(p.keeper.pocket().store().members().is_empty());
    // taken twice: refused, nothing changes
    assert_eq!(act(&mut p, &format!(r#"{{"do":"take","id":{new}}}"#))["error"], "no_such_member");
}

#[test]
fn a_full_place_and_bad_requests_change_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = handle(dir.path());
    for k in 0..16 {
        assert_eq!(act(&mut p, &format!(r#"{{"do":"admit","place":0,"mon":"{}"}}"#, rec(k)))["ok"], true);
    }
    let before = p.keeper.pocket().clone();
    assert_eq!(
        act(&mut p, &format!(r#"{{"do":"admit","place":0,"mon":"{}"}}"#, rec(99)))["error"],
        "no_room"
    );
    assert_eq!(act(&mut p, r#"{"do":"admit","place":0,"mon":"00"}"#)["ok"], false);
    assert_eq!(act(&mut p, r#"{"do":"move","id":1,"place":3}"#)["error"], "no_such_place");
    assert_eq!(act(&mut p, r#"{"do":"order","order":"colour"}"#)["ok"], false);
    assert_eq!(p.keeper.pocket(), &before);
}

/// Each change's `do`, by a match that names them all (a new change doesn't compile until
/// it is named here, and then `every_do_reads_as_its_change` wants it in DOES).
fn tag(c: &StationChange) -> &'static str {
    match c {
        StationChange::Assign { .. } => "assign",
        StationChange::Unassign { .. } => "unassign",
        StationChange::Plant { .. } => "plant",
        StationChange::OrderCrafts { .. } => "order_crafts",
        StationChange::CancelOrders { .. } => "cancel_orders",
        StationChange::CraftByHand { .. } => "craft_by_hand",
        StationChange::Collect { .. } => "collect",
        StationChange::BuildUpgrade { .. } => "build_upgrade",
        StationChange::SpeedUp { .. } => "speed_up",
    }
}

#[test]
fn every_do_reads_as_its_change() {
    let one_of_each = [
        r#"{"do":"assign","member":1,"station":0}"#,
        r#"{"do":"unassign","station":0}"#,
        r#"{"do":"plant","station":0,"crop":0}"#,
        r#"{"do":"order_crafts","station":1,"recipe":0,"count":1}"#,
        r#"{"do":"cancel_orders","station":1}"#,
        r#"{"do":"craft_by_hand","recipe":0}"#,
        r#"{"do":"collect","station":0}"#,
        r#"{"do":"build_upgrade","upgrade":0}"#,
        r#"{"do":"speed_up","at":null}"#,
    ];
    let tags: Vec<&str> = one_of_each
        .iter()
        .map(|json| match Change::read(json) {
            Ok(Change::Station(c)) => tag(&c),
            _ => panic!("{json} isn't read as a station change"),
        })
        .collect();
    assert_eq!(tags, StationChange::DOES);
}

#[test]
fn a_bad_request_says_what_is_wrong() {
    // (re-review N1: an untagged fallback said "data did not match any variant" for all of these)
    let err = |json: &str| Change::read(json).err().unwrap_or_else(|| panic!("{json} read"));
    assert!(err(r#"{"do":"plant","station":0}"#).contains("missing field `crop`"));
    assert!(err(r#"{"do":"take"}"#).contains("missing field `id`"));
    let unknown = err(r#"{"do":"plnt","station":0}"#);
    assert!(unknown.contains("unknown variant `plnt`") && unknown.contains("admit"), "{unknown}");
    assert!(unknown.contains("plant") && unknown.contains("speed_up"), "the stations' too: {unknown}");
    assert!(err("not json").contains("expected"));
}

#[test]
fn the_mines_orders_reach_the_rules() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = handle(dir.path());
    // (each read and handed on: before the Pocket Key, the rules' own answer)
    for order in [
        r#"{"do":"build_on","id":1,"kind":4}"#,
        r#"{"do":"upgrade_machine","id":1}"#,
        r#"{"do":"remove_building","id":1}"#,
    ] {
        assert_eq!(act(&mut p, order)["error"], "island_closed", "{order}");
    }
}

fn pid(mon: &str) -> &str {
    &mon[..8]
}

#[test]
fn a_pokemon_the_game_let_go_is_received_over_the_capacity() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = handle(dir.path());
    for k in 0..16 {
        assert_eq!(act(&mut p, &format!(r#"{{"do":"admit","place":0,"mon":"{}"}}"#, rec(k)))["ok"], true);
    }
    let r = act(&mut p, &format!(r#"{{"do":"receive","place":0,"mon":"{}"}}"#, rec(99)));
    assert_eq!(r["ok"], true, "never refused for room: the game has already let it go");
    assert_eq!(p.keeper.pocket().store().members().len(), 17);
    assert_eq!(
        act(&mut p, &format!(r#"{{"do":"receive","place":4,"mon":"{}"}}"#, rec(98)))["error"],
        "no_such_place"
    );
}

#[test]
fn a_record_for_another_pokemon_is_never_set() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = handle(dir.path());
    let id =
        act(&mut p, &format!(r#"{{"do":"admit","place":0,"mon":"{}"}}"#, rec(1)))["id"].as_u64().unwrap();
    let other = act(&mut p, &format!(r#"{{"do":"set","id":{id},"mon":"{}"}}"#, rec(2)));
    assert_eq!(other["error"], "different_pokemon");
    let empty = act(&mut p, &format!(r#"{{"do":"set","id":{id},"mon":"{}"}}"#, rec(0)));
    assert_eq!(empty["error"], "different_pokemon");
    // the same PID with other bytes after it (an item, markings): written
    let mut changed = rec(1);
    changed.replace_range(8.., &rec(5)[8..]);
    assert_eq!(pid(&changed), pid(&rec(1)));
    assert_eq!(act(&mut p, &format!(r#"{{"do":"set","id":{id},"mon":"{changed}"}}"#))["ok"], true);
    assert_eq!(to_hex(&p.keeper.pocket().store().members()[0].mon), changed);
}

/// Review B2: a store whose file can't be written (a newer Duotone's) is never changed by the
/// page, and nothing is counted unsaved (no save is held for it).
#[test]
fn a_store_that_cant_be_written_takes_no_change() {
    let dir = tempfile::tempdir().unwrap();
    let sav = dir.path().join("t.sav");
    let mut k = Keeper::open(&sav, None);
    k.commit(1, &mut || Ok(())).unwrap();
    let file = dir.path().join("t.pocket");
    let mut newer = std::fs::read(&file).unwrap();
    newer[8] = 2; // the format version: a newer Duotone's
    std::fs::write(&file, &newer).unwrap();
    let mut p = DuoPocket::with(Keeper::open(&sav, None), crate::pocket_link::PocketLink::new(7));
    assert!(!p.link.writable(&p.keeper));
    let before = p.link.revision();
    let a = act(&mut p, &format!(r#"{{"do":"admit","place":0,"mon":"{}"}}"#, rec(1)));
    assert_eq!(a["error"], "not_writable");
    assert_eq!(act(&mut p, r#"{"do":"order","order":"level"}"#)["error"], "not_writable");
    assert!(p.keeper.pocket().store().members().is_empty());
    assert_eq!(p.link.revision(), before, "nothing changed, nothing unsaved");
}

#[test]
fn the_order_is_kept_in_the_store() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = handle(dir.path());
    assert_eq!(act(&mut p, r#"{"do":"order","order":"level"}"#)["ok"], true);
    assert_eq!(p.keeper.pocket().pc_order(), PcOrder::Level);
}

#[test]
fn spots_travel_with_the_changes() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = handle(dir.path());
    let spot_of = |p: &DuoPocket, id: u64| {
        p.keeper.pocket().store().member(MemberId(id as u32)).unwrap().spot.map(|s| [s.x, s.z])
    };
    let r = act(&mut p, &format!(r#"{{"do":"receive","place":0,"mon":"{}","spot":[40,72]}}"#, rec(1)));
    let a = r["id"].as_u64().unwrap();
    assert_eq!(spot_of(&p, a), Some([40, 72]));
    // within its own Place: only where it stands
    assert_eq!(act(&mut p, &format!(r#"{{"do":"move","id":{a},"place":0,"spot":[9,9]}}"#))["ok"], true);
    assert_eq!(spot_of(&p, a), Some([9, 9]));
    // a swap: the newcomer on the spot the other left
    let s = act(&mut p, &format!(r#"{{"do":"swap","id":{a},"mon":"{}"}}"#, rec(2)));
    let b = s["id"].as_u64().unwrap();
    assert_eq!(spot_of(&p, b), Some([9, 9]));
    // the island's automatic spots: all or nothing
    let c = act(&mut p, &format!(r#"{{"do":"admit","place":0,"mon":"{}"}}"#, rec(3)))["id"].as_u64().unwrap();
    assert_eq!(spot_of(&p, c), None);
    let stale = format!(
        r#"{{"do":"spots","spots":[{{"id":{c},"place":0,"spot":[1,2]}},{{"id":{c},"place":1,"spot":[1,2]}}]}}"#
    );
    assert_eq!(act(&mut p, &stale)["error"], "not_there");
    assert_eq!(spot_of(&p, c), None);
    let ok = format!(r#"{{"do":"spots","spots":[{{"id":{c},"place":0,"spot":[1,2]}}]}}"#);
    assert_eq!(act(&mut p, &ok)["ok"], true);
    assert_eq!(spot_of(&p, c), Some([1, 2]));
    // two of one Place trade spots in one change
    assert_eq!(act(&mut p, &format!(r#"{{"do":"trade","a":{b},"b":{c}}}"#))["ok"], true);
    assert_eq!((spot_of(&p, b), spot_of(&p, c)), (Some([1, 2]), Some([9, 9])));
    assert_eq!(act(&mut p, &format!(r#"{{"do":"trade","a":{b},"b":9999}}"#))["error"], "no_such_member");
    // one with no spot stored yet: the spot it was shown on stands in
    let d = act(&mut p, &format!(r#"{{"do":"admit","place":0,"mon":"{}"}}"#, rec(4)))["id"].as_u64().unwrap();
    let shown = format!(r#"{{"do":"trade","a":{b},"b":{d},"at_a":[0,0],"at_b":[5,6]}}"#);
    assert_eq!(act(&mut p, &shown)["ok"], true);
    assert_eq!((spot_of(&p, b), spot_of(&p, d)), (Some([5, 6]), Some([1, 2])));
}

/// A dex that reads every record (the Crate Terminal's moves need the island ready).
struct Ready;
impl duo_pocket::Dex for Ready {
    fn read(&self, _: &MonBytes) -> Option<duo_pocket::MonFacts> {
        None
    }
    fn write(&self, _: &mut MonBytes, _: &duo_pocket::MonFacts) {}
    fn exp_at(&self, _: u16, _: u8, level: u8) -> u32 {
        u32::from(level).pow(3)
    }
    fn bank_unit(&self) -> u32 {
        32
    }
}

/// A change on a ready island (the Pokémon's facts known), the player with no badges.
pub(crate) fn act_ready(p: &mut DuoPocket, json: &str) -> serde_json::Value {
    act_with_badges(p, json, 0)
}

/// A change on a ready island, the player with `badges` badges.
pub(crate) fn act_with_badges(p: &mut DuoPocket, json: &str, badges: u8) -> serde_json::Value {
    let limits = duo_pocket::Limits { level_cap: 100, ev_ceiling: 252, badges, known: true };
    let ctx = Context { catalog: catalog(), dex: &Ready, limits, plan: land_plan() };
    let change = Change::read(json).unwrap();
    serde_json::to_value(apply(p, change, &ctx)).unwrap()
}

#[test]
fn a_won_runs_loot_goes_into_the_materials_and_the_crates() {
    // Duotone's docs/DUNGEON_REVAMP.md Q7, "Built: run-loot": the app hands the store what the
    // game couldn't place, and tells the game how many were taken
    use duo_pocket::catalog::{PLANKS, POTION, Thing};
    let dir = tempfile::tempdir().unwrap();
    let mut p = handle(dir.path());
    let potion = Want::One(Thing::Item(POTION)).pack();
    let planks = Want::material(PLANKS).pack();
    let loot = |want: u16, n: u16| format!(r#"{{"do":"run_loot","want":{want},"count":{n}}}"#);
    // no island yet: a material still goes into the Materials, an item has nowhere to go
    let revision = p.link.revision();
    assert_eq!(
        act_ready(&mut p, &loot(planks, 4)),
        serde_json::json!({"ok": true, "materials": 4, "crates": 0})
    );
    assert_ne!(p.link.revision(), revision, "a change the save gate counts");
    let revision = p.link.revision();
    assert_eq!(
        act_ready(&mut p, &loot(potion, 3)),
        serde_json::json!({"ok": false, "materials": 0, "crates": 0})
    );
    assert_eq!(p.link.revision(), revision, "nothing taken: nothing for the save gate");
    // with the island: the Crates
    open_island(&mut p);
    assert_eq!(
        act_ready(&mut p, &loot(potion, 3)),
        serde_json::json!({"ok": true, "materials": 0, "crates": 3})
    );
    assert_eq!(act_ready(&mut p, &loot(potion, 0))["error"], "nothing_given");
    let crates = p.keeper.pocket().island().unwrap().crates();
    assert_eq!(crates.count(Thing::Item(POTION)), 3);
    assert_eq!(p.keeper.pocket().materials().count(PLANKS), 4);
}

#[test]
fn the_crate_terminal_moves_things_and_says_how_many() {
    use duo_pocket::catalog::{PLANKS, POTION, Thing};
    let dir = tempfile::tempdir().unwrap();
    let mut p = handle(dir.path());
    open_island(&mut p);
    let potion = Want::One(Thing::Item(POTION)).pack();
    let planks = Want::material(PLANKS).pack();
    let put = |n| format!(r#"{{"do":"put_in","want":{potion},"count":{n}}}"#);
    let revision = p.link.revision();
    assert_eq!(act_ready(&mut p, &put(6)), serde_json::json!({"ok": true, "left": 0}));
    assert_ne!(p.link.revision(), revision, "a change the save gate counts");
    let take = format!(r#"{{"do":"take_from_crates","want":{potion},"count":10}}"#);
    assert_eq!(act_ready(&mut p, &take), serde_json::json!({"ok": true, "count": 6}), "all there is");
    assert_eq!(act_ready(&mut p, &take)["error"], "not_enough");
    let back = format!(r#"{{"do":"return_to_crates","want":{potion},"count":2}}"#);
    assert_eq!(act_ready(&mut p, &back)["ok"], true);
    // a material: from the Materials and back
    p.keeper.pocket_mut().add_material(PLANKS, 5);
    let put_planks = format!(r#"{{"do":"put_in","want":{planks},"count":5}}"#);
    assert_eq!(act_ready(&mut p, &put_planks)["left"], 0);
    assert_eq!(p.keeper.pocket().materials().count(PLANKS), 0);
    let take_planks = format!(r#"{{"do":"take_from_crates","want":{planks},"count":3}}"#);
    assert_eq!(act_ready(&mut p, &take_planks)["count"], 3);
    assert_eq!(p.keeper.pocket().materials().count(PLANKS), 3);
    let back_planks = format!(r#"{{"do":"return_to_crates","want":{planks},"count":1}}"#);
    assert_eq!(
        act_ready(&mut p, &back_planks)["error"],
        "no_such_thing",
        "materials never leave for the game"
    );
    // a group is no one thing
    let group = Want::Group(duo_pocket::catalog::APRICORN).pack();
    let any = format!(r#"{{"do":"take_from_crates","want":{group},"count":1}}"#);
    assert_eq!(act_ready(&mut p, &any)["error"], "no_such_thing");
    let crates = p.keeper.pocket().island().unwrap().crates();
    assert_eq!((crates.count(Thing::Item(POTION)), crates.count(Thing::Material(PLANKS))), (2, 2));
}

#[test]
fn the_bags_materials_tab_reads_without_the_island() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = handle(dir.path());
    let read = |p: &DuoPocket| {
        // SAFETY: a live handle; the string is ours to free.
        let s = unsafe { crate::pocket_factory::duo_pocket_materials(p) };
        // SAFETY: a string the call made.
        let json: serde_json::Value =
            serde_json::from_str(unsafe { std::ffi::CStr::from_ptr(s) }.to_str().unwrap()).unwrap();
        // SAFETY: made by the call above, freed once.
        unsafe { crate::duo_string_free(s) };
        json
    };
    assert_eq!(read(&p), serde_json::json!({"materials": [], "most": 999}));
    p.keeper.pocket_mut().add_material(duo_pocket::catalog::PLANKS, 4);
    let m = read(&p);
    assert_eq!(
        (m["materials"][0]["name"].as_str(), m["materials"][0]["count"].as_u64()),
        (Some("Planks"), Some(4))
    );
    // SAFETY: null is allowed.
    assert!(unsafe { crate::pocket_factory::duo_pocket_materials(ptr::null()) }.is_null());
}

#[test]
fn a_pokemon_s_unseen_level_ups_are_shown_until_seen() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = handle(dir.path());
    let id =
        act(&mut p, &format!(r#"{{"do":"admit","place":0,"mon":"{}"}}"#, rec(1)))["id"].as_u64().unwrap();
    let revision = p.link.revision();
    assert_eq!(act(&mut p, &format!(r#"{{"do":"seen","id":{id}}}"#))["ok"], true);
    assert_ne!(p.link.revision(), revision, "a change the save gate counts");
    assert_eq!(act(&mut p, r#"{"do":"seen","id":999}"#)["error"], "no_such_member");
    // the view's member: the field only while there is something to see
    let shown = |unseen_from| {
        serde_json::to_value(MemberView { id: 1, place: 0, mon: String::new(), unseen_from }).unwrap()
    };
    assert_eq!(shown(Some(14))["unseen_from"], 14);
    assert!(shown(None).get("unseen_from").is_none());
}
