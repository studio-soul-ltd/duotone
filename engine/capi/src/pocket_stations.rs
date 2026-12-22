//! The island's stations for the app (docs/POCKET_DIMENSION.md 7.2 rows 4, 8 and 9, "Built: the
//! stations reach the app"): [`duo_pocket_stations`] says what the farm, the bench and the stat
//! machines hold and who works them, what can be planted and crafted (the crops, the recipes:
//! the catalog file's, src/pocket/catalog.json; the upgrades on offer are duo_pocket_factory's,
//! Build's rows), and the keeper
//! that speeds things up (Celebi) and what it looks after. Their changes ([`StationChange`]:
//! assign, plant, order_crafts, craft_by_hand, collect, build_upgrade, speed_up ...) are here too,
//! beside the view; they reach the store through crate::pocket_pc's `duo_pocket_pc`, like every
//! store change (its `Change::Station`).
//!
//! The rules had all of this since piece 1 (duo_pocket::Island's stations); only the panels'
//! way to them was missing.

use std::ffi::c_char;
use std::ptr;

use duo_pocket::catalog::{Thing, Want};
use duo_pocket::island::{Station, Work};
use duo_pocket::{Context, KeeperSpot, MemberId, Pocket, Stat};
use serde::{Deserialize, Serialize};

use crate::island::stat_name;
use crate::pocket::{DuoPocket, catalog, game_dex, land_plan};
use crate::pocket_pc::{Answer, done, refused};
use crate::pocket_things::{Amount, amount};
use crate::{DuoEngine, set_error, to_c};

/// `duo_pocket_stations`' answer.
#[derive(Serialize)]
struct StationsView {
    stations: Vec<StationView>,
    crops: Vec<CropView>,
    recipes: Vec<RecipeView>,
    /// The keeper that speeds things up (Celebi); null: the catalog has none.
    speeder: Option<SpeederView>,
}

/// One station, by its number (its place in the list: what `duo_pocket_pc`'s changes name).
#[derive(Serialize)]
struct StationView {
    id: u8,
    /// `"farm"`, `"bench"` or `"machine"`.
    kind: &'static str,
    /// Its seats: who works each (null: empty) and how far the job is (work units: an off-type
    /// worker does 1 a second, a fitting one more).
    seats: Vec<SeatView>,
    /// A farm: the crop planted (null: none) and its bin (`size` harvests; what each holds).
    crop: Option<u16>,
    bin: Option<BinView>,
    /// A bench: its orders, the first being made, and what is made, waiting to be collected.
    orders: Vec<OrderView>,
    tray: Vec<Amount>,
    /// A stat machine: its stat (`"hp"` ... `"sp_def"`).
    stat: Option<&'static str>,
    /// The speeding-up keeper looks after it (it runs `speeder.times` as fast).
    sped_up: bool,
}

#[derive(Serialize)]
struct SeatView {
    worker: Option<u32>,
    progress: u32,
}

#[derive(Serialize)]
struct BinView {
    size: u8,
    loads: Vec<Amount>,
}

#[derive(Serialize)]
struct OrderView {
    recipe: u16,
    left: u16,
}

/// A crop the farm can grow: its berry (an item: the app names it) and how long a harvest takes
/// an off-type worker (a fitting one: half).
#[derive(Serialize)]
struct CropView {
    id: u16,
    makes: Amount,
    seconds: u32,
}

#[derive(Serialize)]
struct RecipeView {
    id: u16,
    inputs: Vec<Amount>,
    makes: Amount,
    seconds: u32,
    /// The player can make one at once with nobody at the bench (`craft_by_hand`).
    by_hand: bool,
    /// The Crates and the Materials hold enough for one now.
    can_pay: bool,
}

/// The keeper that speeds things up (Celebi, 7.2 row 9).
#[derive(Serialize)]
struct SpeederView {
    key: String,
    name: String,
    badges: u8,
    times: u32,
    /// Fewer badges than it comes with: it isn't on the island yet.
    locked: bool,
    /// What it looks after (null: nothing).
    at: Option<SpotJson>,
}

/// A spot a keeper looks after, as the JSON says it both ways (the `speed_up` change's `at`, the
/// view's `speeder.at`): `{"station": N}` or `{"machine": ID}`.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SpotJson {
    Station(u8),
    Machine(u16),
}

impl From<SpotJson> for KeeperSpot {
    fn from(at: SpotJson) -> KeeperSpot {
        match at {
            SpotJson::Station(s) => KeeperSpot::Station(s),
            SpotJson::Machine(m) => KeeperSpot::Machine(m),
        }
    }
}

impl From<KeeperSpot> for SpotJson {
    fn from(spot: KeeperSpot) -> SpotJson {
        match spot {
            KeeperSpot::Station(s) => SpotJson::Station(s),
            KeeperSpot::Machine(m) => SpotJson::Machine(m),
        }
    }
}

fn station_view(id: u8, st: &Station, ctx: &Context, sped_up: Option<KeeperSpot>) -> StationView {
    let things = |list: &[duo_pocket::Goods]| -> Vec<Amount> {
        list.iter().map(|g| amount(ctx.catalog, Want::One(g.what), u32::from(g.count))).collect()
    };
    let mut v = StationView {
        id,
        kind: "farm",
        seats: st
            .seats
            .iter()
            .map(|s| SeatView { worker: s.worker.map(|m| m.0), progress: s.progress })
            .collect(),
        crop: None,
        bin: None,
        orders: Vec::new(),
        tray: Vec::new(),
        stat: None,
        sped_up: sped_up == Some(KeeperSpot::Station(id)),
    };
    match &st.work {
        Work::Farm { crop, bin } => {
            v.crop = *crop;
            v.bin = Some(BinView { size: bin.size, loads: things(&bin.loads) });
        }
        Work::Bench { orders, tray } => {
            v.kind = "bench";
            v.orders = orders.iter().map(|o| OrderView { recipe: o.recipe, left: o.left }).collect();
            v.tray = things(tray);
        }
        Work::Machine { stat } => {
            v.kind = "machine";
            v.stat = Some(stat_name(*stat));
        }
    }
    v
}

fn stations_view(pocket: &Pocket, ctx: &Context) -> Result<StationsView, &'static str> {
    let island = pocket.island().ok_or("closed")?;
    let c = ctx.catalog;
    let item = |id: u16, n: u16| amount(c, Want::One(Thing::Item(id)), u32::from(n));
    let costs = |cost: &[(u16, u16)]| -> Vec<Amount> {
        cost.iter().map(|&(m, n)| amount(c, Want::material(m), u32::from(n))).collect()
    };
    let can_pay = |cost: &[(u16, u16)]| island.can_pay(pocket.materials(), cost);
    let spot = island.sped_up(c);
    Ok(StationsView {
        stations: island
            .stations()
            .iter()
            .enumerate()
            // (stations are numbered by a byte: the file keeps them so; `as` never cuts here)
            .map(|(i, st)| station_view(i as u8, st, ctx, spot))
            .collect(),
        crops: c
            .crops
            .iter()
            .map(|cr| CropView { id: cr.id, makes: item(cr.item, cr.per_harvest), seconds: cr.seconds })
            .collect(),
        recipes: c
            .recipes
            .iter()
            .map(|r| RecipeView {
                id: r.id,
                inputs: costs(&r.inputs),
                makes: item(r.item, r.count),
                seconds: r.seconds,
                by_hand: r.by_hand,
                can_pay: can_pay(&r.inputs),
            })
            .collect(),
        speeder: c.speeder().map(|(k, times)| SpeederView {
            key: k.key.clone(),
            name: k.name.clone(),
            badges: k.badges,
            times,
            locked: k.badges > ctx.limits.badges,
            at: spot.map(SpotJson::from),
        }),
    })
}

/// One of the stations' changes (`duo_pocket_pc`'s request, tagged by `do`: crate::pocket_pc's
/// `Change::Station`). The rules are duo_pocket::Pocket's assign, unassign, plant, order,
/// cancel_orders, craft_by_hand, collect, build and speed_up. Refusals: no_such_station,
/// no_such_seat, wrong_station, no_such_crop, no_such_recipe, not_by_hand, not_enough,
/// nothing_ordered, no_such_upgrade, locked, already_built, needs_stat, stat_taken, no_room,
/// cant_speed_up, island_closed, not_ready.
#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub(crate) enum StationChange {
    /// A stored Pokémon to a station's seat (the seat's last worker in `was`).
    Assign {
        member: u32,
        station: u8,
        #[serde(default)]
        seat: usize,
    },
    /// A seat freed (who was in it, in `was`).
    Unassign {
        station: u8,
        #[serde(default)]
        seat: usize,
    },
    /// A crop planted at a farm.
    Plant { station: u8, crop: u16 },
    /// `count` crafts of `recipe` ordered at a bench (paid now).
    OrderCrafts { station: u8, recipe: u16, count: u16 },
    /// A bench's orders cancelled (paid back).
    CancelOrders { station: u8 },
    /// One made by hand at once (its count in `count`).
    CraftByHand { recipe: u16 },
    /// A farm's bin or a bench's tray into the Crates (how many went, in `count`).
    Collect { station: u8 },
    /// An upgrade built (`stat`: 0-5, the game's EV order, for a new machine or the machine
    /// that gets a second seat).
    BuildUpgrade {
        upgrade: u16,
        #[serde(default)]
        stat: Option<u8>,
    },
    /// What the speeding-up keeper (Celebi, 7.2 row 9) looks after: a [`SpotJson`], or null
    /// (nothing). Refused: cant_speed_up (no keeper speeds things up, or a spot that can't be
    /// sped up), locked (fewer badges than it comes with).
    SpeedUp { at: Option<SpotJson> },
}

impl StationChange {
    /// Every `do` above, as the request names it (crate::pocket_pc's `Change::read` picks the
    /// reader by it; `pocket_pc::tests::every_do_reads_as_its_change` keeps the list whole).
    pub(crate) const DOES: &[&str] = &[
        "assign",
        "unassign",
        "plant",
        "order_crafts",
        "cancel_orders",
        "craft_by_hand",
        "collect",
        "build_upgrade",
        "speed_up",
    ];
}

/// Carries out one of the stations' changes on `pocket` (crate::pocket_pc's `apply` checked the
/// store can be written, and marks it unsaved after a yes).
pub(crate) fn apply(pocket: &mut Pocket, change: StationChange, ctx: &Context) -> Result<Answer, Answer> {
    let was = |m: Option<MemberId>| Answer { was: m.map(|m| m.0), ..Answer::yes() };
    let count = |n: u16| Answer { count: Some(n), ..Answer::yes() };
    match change {
        StationChange::Assign { member, station, seat } => {
            pocket.assign(MemberId(member), station, seat, ctx).map(was).map_err(refused)
        }
        StationChange::Unassign { station, seat } => {
            pocket.unassign(station, seat, ctx).map(was).map_err(refused)
        }
        StationChange::Plant { station, crop } => done(pocket.plant(station, crop, ctx)),
        StationChange::OrderCrafts { station, recipe, count } => {
            done(pocket.order(station, recipe, count, ctx))
        }
        StationChange::CancelOrders { station } => done(pocket.cancel_orders(station, ctx)),
        StationChange::CraftByHand { recipe } => {
            pocket.craft_by_hand(recipe, ctx).map(|made| count(made.count)).map_err(refused)
        }
        StationChange::Collect { station } => pocket
            .collect(station, ctx)
            .map(|went| count(went.iter().fold(0u16, |n, g| n.saturating_add(g.count))))
            .map_err(refused),
        StationChange::BuildUpgrade { upgrade, stat } => {
            match stat.map(|s| Stat::from_id(s).ok_or(s)).transpose() {
                Ok(stat) => done(pocket.build(upgrade, stat, ctx)),
                Err(s) => Err(Answer::refused(format!("no stat {s} (0-5)"))),
            }
        }
        StationChange::SpeedUp { at } => done(pocket.speed_up(at.map(KeeperSpot::from), ctx)),
    }
}

/// What the island's stations show, as JSON ([`StationsView`]'s fields: stations [{id, kind,
/// seats [{worker, progress}], crop, bin {size, loads}, orders [{recipe, left}], tray, stat,
/// sped_up}], crops [{id, makes, seconds}], recipes [{id, inputs, makes, seconds, by_hand,
/// can_pay}], speeder {key,
/// name, badges, times, locked, at} or null; amounts as duo_pocket_factory's). NULL with the error
/// "closed" before the Pocket Key, or for a null `pocket`. `engine` = the loaded engine or NULL
/// (not needed for what is shown today; taken as duo_pocket_factory takes it, for the cards'
/// workers later). Free with `duo_string_free`. Emulator thread only.
///
/// # Safety
/// `pocket` is null or a live handle; `engine` is null or a live engine, both for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_stations(
    pocket: *const DuoPocket,
    engine: *const DuoEngine,
) -> *mut c_char {
    // SAFETY: the caller's promise.
    let Some(p) = (unsafe { pocket.as_ref() }) else {
        set_error("pocket is null");
        return ptr::null_mut();
    };
    // SAFETY: the caller promises a live engine or null for the call.
    let dex = unsafe { game_dex(engine) };
    let ctx = Context { catalog: catalog(), dex: &dex, limits: p.limits(), plan: land_plan() };
    match stations_view(p.keeper.pocket(), &ctx).map(|v| serde_json::to_string(&v)) {
        Ok(Ok(json)) => to_c(json),
        Ok(Err(e)) => {
            set_error(e);
            ptr::null_mut()
        }
        Err(why) => {
            set_error(why);
            ptr::null_mut()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pocket_pc::tests::{act_ready, act_with_badges, handle, open_island, rec};
    use duo_pocket::catalog::{Catalog, KeeperDef, KeeperJob, ORAN_BERRY, STONE};
    use duo_pocket::{LandPlan, Limits};

    #[test]
    fn the_stations_say_what_they_hold_and_what_is_on_offer() {
        let catalog = Catalog {
            keepers: vec![KeeperDef {
                key: "celebi".into(),
                name: "Celebi".into(),
                badges: 1,
                job: KeeperJob::SpeedsUp { times: 2 },
            }],
            ..Catalog::stand_in()
        };
        let plan = LandPlan::stand_in();
        // SAFETY: a null engine is allowed (no species data).
        let dex = unsafe { game_dex(ptr::null()) };
        let ctx = Context {
            catalog: &catalog,
            dex: &dex,
            limits: Limits { level_cap: 100, ev_ceiling: 252, badges: 0, known: true },
            plan: &plan,
        };
        let mut p = Pocket::new();
        assert_eq!(stations_view(&p, &ctx).err(), Some("closed"));
        p.open_island(1_800_000_000, 0, Stat::Attack).unwrap();
        p.add_material(STONE, 10);
        let v = serde_json::to_value(stations_view(&p, &ctx).unwrap()).unwrap();
        let kinds: Vec<_> = v["stations"].as_array().unwrap().iter().map(|s| s["kind"].clone()).collect();
        assert_eq!(kinds, ["farm", "bench", "machine"]);
        assert_eq!(v["stations"][0]["bin"]["size"], 3);
        assert_eq!(v["stations"][2]["stat"], "attack");
        assert_eq!(v["crops"][0]["makes"]["id"], ORAN_BERRY);
        assert_eq!(v["recipes"][2]["can_pay"], true, "an Antidote: 2 Stone");
        assert!(v.get("upgrades").is_none(), "the upgrades are duo_pocket_factory's");
        assert_eq!(v["speeder"]["locked"], true);
        assert_eq!(v["speeder"]["at"], serde_json::Value::Null);
    }

    /// The stations' changes through the C entry point's path, on the game's catalog: what each
    /// costs is read from it, never written down (Playwright's numbers break no test).
    #[test]
    fn the_stations_changes_reach_the_rules() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = handle(dir.path());
        assert_eq!(act_ready(&mut p, r#"{"do":"plant","station":0,"crop":0}"#)["error"], "island_closed");
        open_island(&mut p);
        let id =
            act_ready(&mut p, &format!(r#"{{"do":"admit","place":0,"mon":"{}"}}"#, rec(1)))["id"].clone();
        let assign = format!(r#"{{"do":"assign","member":{id},"station":0}}"#);
        assert_eq!(act_ready(&mut p, &assign), serde_json::json!({"ok": true}), "the seat was empty");
        let crop = catalog().crops[0].id;
        assert_eq!(act_ready(&mut p, &format!(r#"{{"do":"plant","station":0,"crop":{crop}}}"#))["ok"], true);
        assert_eq!(
            act_ready(&mut p, &format!(r#"{{"do":"plant","station":1,"crop":{crop}}}"#))["error"],
            "wrong_station"
        );
        assert_eq!(act_ready(&mut p, r#"{"do":"unassign","station":0}"#)["was"], id, "who was in the seat");
        // a recipe made by hand: its inputs given twice over
        let r = catalog().recipes.iter().find(|r| r.by_hand).unwrap();
        for &(m, n) in &r.inputs {
            p.keeper.pocket_mut().add_material(m, n * 2);
        }
        let order = format!(r#"{{"do":"order_crafts","station":1,"recipe":{},"count":2}}"#, r.id);
        assert_eq!(act_ready(&mut p, &order)["ok"], true, "two, paid now");
        assert_eq!(act_ready(&mut p, r#"{"do":"cancel_orders","station":1}"#)["ok"], true);
        assert_eq!(
            act_ready(&mut p, &format!(r#"{{"do":"craft_by_hand","recipe":{}}}"#, r.id)),
            serde_json::json!({"ok": true, "count": r.count})
        );
        assert_eq!(
            act_ready(&mut p, r#"{"do":"collect","station":0}"#),
            serde_json::json!({"ok": true, "count": 0})
        );
        let first = catalog().upgrades.iter().find(|u| u.badges > 0).unwrap().id;
        let build = format!(r#"{{"do":"build_upgrade","upgrade":{first}}}"#);
        assert_eq!(act_ready(&mut p, &build)["error"], "locked");
        assert_eq!(
            act_ready(&mut p, &format!(r#"{{"do":"build_upgrade","upgrade":{first},"stat":9}}"#))["error"],
            "no stat 9 (0-5)"
        );
        // (a retired id, the second machine's: dropped from the game's catalog, Playwright
        // 2026-12-20; the rules' constant still names it)
        let retired =
            format!(r#"{{"do":"build_upgrade","upgrade":{}}}"#, duo_pocket::catalog::UP_SECOND_MACHINE);
        assert!(catalog().upgrade(duo_pocket::catalog::UP_SECOND_MACHINE).is_none());
        assert_eq!(act_with_badges(&mut p, &retired, 8)["error"], "no_such_upgrade");
    }

    /// The speeding-up keeper's spot set through `duo_pocket_pc` and read back through
    /// `duo_pocket_stations` (stations review finding 3), on the game's catalog's keeper. With
    /// no such keeper in the game's catalog (Celebi taken out for now, Playwright 2026-12-19),
    /// every pick is refused and the view has no speeder; the keeper's own rules stay tested on
    /// a catalog of their own (duo-pocket's tests/speed_up.rs, the view test above).
    #[test]
    fn a_spot_sped_up_is_shown_where_it_was_sent() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = handle(dir.path());
        open_island(&mut p);
        let Some((keeper, times)) = catalog().speeder() else {
            let picked = act_with_badges(&mut p, r#"{"do":"speed_up","at":{"station":0}}"#, 8);
            assert_eq!(picked["error"], "cant_speed_up", "no keeper speeds things up");
            return;
        };
        let badges = keeper.badges;
        // SAFETY: a live handle.
        assert_eq!(unsafe { crate::pocket::duo_pocket_test_badges(&mut p, i32::from(badges)) }, 0);
        let view = |p: &DuoPocket| -> serde_json::Value {
            // SAFETY: a live handle and a null engine (allowed).
            let s = unsafe { duo_pocket_stations(p, ptr::null()) };
            assert!(!s.is_null());
            // SAFETY: a NUL-terminated string made by the call above.
            let json =
                serde_json::from_str(unsafe { std::ffi::CStr::from_ptr(s) }.to_str().unwrap()).unwrap();
            // SAFETY: made by the call above, freed once.
            unsafe { crate::duo_string_free(s) };
            json
        };
        if badges > 0 {
            let early = act_with_badges(&mut p, r#"{"do":"speed_up","at":{"station":0}}"#, badges - 1);
            assert_eq!(early["error"], "locked");
        }
        let set = act_with_badges(&mut p, r#"{"do":"speed_up","at":{"station":0}}"#, badges);
        assert_eq!(set, serde_json::json!({"ok": true}));
        let v = view(&p);
        assert_eq!(v["speeder"]["at"], serde_json::json!({"station": 0}));
        assert_eq!(v["speeder"]["times"], times);
        assert_eq!(v["stations"][0]["sped_up"], true);
        assert_eq!(v["stations"][1]["sped_up"], false);
        // a placed machine (the first one the catalog lets the player place from the start)
        let def = catalog()
            .machines
            .iter()
            .find(|d| d.placeable() && d.crate_kinds().is_none() && d.badges == 0)
            .unwrap();
        for &(m, n) in &def.cost {
            p.keeper.pocket_mut().add_material(m, n);
        }
        // (the first Place's ground, where the factory's tests place their machines)
        let a = land_plan().areas()[0].rect;
        let (x, z) = (a.at.0 + 10, a.at.1 + 12);
        let place = format!(r#"{{"do":"place_machine","kind":{},"tile":[{x},{z}],"turn":0}}"#, def.kind);
        let placed = act_with_badges(&mut p, &place, badges);
        let machine = placed["id"].as_u64().unwrap_or_else(|| panic!("{placed}"));
        let at = format!(r#"{{"do":"speed_up","at":{{"machine":{machine}}}}}"#);
        assert_eq!(act_with_badges(&mut p, &at, badges)["ok"], true);
        assert_eq!(view(&p)["speeder"]["at"], serde_json::json!({"machine": machine}));
        assert_eq!(
            act_with_badges(&mut p, r#"{"do":"speed_up","at":{"station":9}}"#, badges)["error"],
            "cant_speed_up"
        );
        assert_eq!(act_with_badges(&mut p, r#"{"do":"speed_up","at":null}"#, badges)["ok"], true);
        assert_eq!(view(&p)["speeder"]["at"], serde_json::Value::Null);
    }
}
