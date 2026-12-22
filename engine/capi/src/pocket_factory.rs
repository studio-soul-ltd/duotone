//! The island's factory for the app (docs/POCKET_DIMENSION.md "Plan: piece 4c-2"):
//! [`duo_pocket_factory`] says what the island's Build menu and machine cards show: the player's
//! Materials and the Crates (4c-3b: the pouch before), the machines on offer (a cost says how much
//! of it the Crates and the Materials hold), each placed machine (its boxes, its worker and who
//! else could work it; a crate's own things; a plant's fruit and who picks it), the routes, and
//! who could carry; for a node, its size and the building that can go over it (the ore piece: the
//! Mine over an ore stone, its upgrades), and the island's upgrades still to build (More space,
//! a row of the Build menu). The changes themselves go through crate::pocket_pc's
//! `duo_pocket_pc` like every store change.

use std::collections::BTreeMap;
use std::ffi::c_char;
use std::ptr;

use duo_pocket::catalog::{Effect, MaterialId, Role, Want};
use duo_pocket::factory::{self, End, Leg};
use duo_pocket::{Context, Holder, MemberId, Pocket, stars};
use serde::Serialize;

use crate::pocket::{DuoPocket, catalog, game_dex, island_land, land_plan};
use crate::pocket_fit::{OFFER_MAX, best_eight};
use crate::pocket_things::{Amount, amount, amounts, wants};
use crate::{DuoEngine, set_error, to_c};

/// `duo_pocket_factory`'s answer.
#[derive(Serialize)]
struct FactoryView {
    /// The player's Materials (1c).
    materials: Vec<Amount>,
    /// The most of each material the Materials hold (the Crate Terminal's take out caps a
    /// material's count with it).
    materials_most: u16,
    /// The Crates, all together (the Crate Terminal).
    crates: CratesView,
    offer: Vec<Offer>,
    /// The island's upgrades not built yet, in the catalog's order (the Build menu's rows after
    /// the machines; `build_upgrade` builds one).
    upgrades: Vec<UpgradeOffer>,
    machines: Vec<MachineView>,
    routes: Vec<RouteView>,
    /// Who could carry, the strongest first: `{id, load, flies, busy}`.
    carriers: Vec<Carrier>,
    /// The most stars a Pokémon can have.
    stars_max: u8,
}

/// The Crates (4c-3b: the house and every crate, linked): how many kinds they hold of how many
/// they have room for, and what, all together.
#[derive(Serialize)]
struct CratesView {
    used: u32,
    kinds: u32,
    /// Each holder: `"house"` or a crate's id.
    holders: Vec<serde_json::Value>,
    all: Vec<Amount>,
    /// How many more of each thing they hold would fit (4c-3b branch 2: the Crate Terminal's Put
    /// in caps its count), and of a thing they hold none of (`room_new`).
    rooms: Vec<Room>,
    room_new: u16,
}

/// How many more of a thing the Crates hold would fit (`want`: the thing, packed).
#[derive(Serialize)]
struct Room {
    want: u16,
    room: u16,
}

/// One material of a cost, and where it would be paid from: the rules' split
/// (duo_pocket::crates::CostLine, 1d: the Crates first, then the Materials, shown on the Bag's
/// Materials tab), so the card only words it ("8 Planks (3 from the Bag)", "(5 of 8)" short).
#[derive(Serialize)]
struct CostAmount {
    #[serde(flatten)]
    amount: Amount,
    from_crates: u16,
    from_bag: u16,
    short: u16,
}

fn costs(pocket: &Pocket, ctx: &Context, cost: &[(MaterialId, u16)]) -> Vec<CostAmount> {
    pocket
        .cost_from(cost)
        .into_iter()
        .map(|line| CostAmount {
            amount: amount(ctx.catalog, Want::material(line.material), u32::from(line.count)),
            from_crates: line.from_crates,
            from_bag: line.from_bag,
            short: line.short,
        })
        .collect()
}

/// A machine on offer in the Build menu (or a building over a node, on the node's card).
#[derive(Serialize)]
struct Offer {
    kind: u16,
    name: String,
    size: [u16; 2],
    cost: Vec<CostAmount>,
    badges: u8,
    locked: bool,
    can_pay: bool,
    /// A building (the Mine): the name of the node it goes over ("Ore Stone"): it is built from
    /// that node's card, not placed. Null: placed anywhere cleared.
    over: Option<String>,
    /// A crate: how many kinds it holds (null: not a crate).
    crate_kinds: Option<u16>,
}

fn offer(d: &duo_pocket::catalog::MachineDef, pocket: &Pocket, ctx: &Context) -> Option<Offer> {
    let catalog = ctx.catalog;
    let island = pocket.island()?;
    Some(Offer {
        kind: d.kind,
        name: d.name.clone(),
        size: [d.size.0, d.size.1],
        cost: costs(pocket, ctx, &d.cost),
        badges: d.badges,
        locked: !ctx.limits.unlocks(d),
        can_pay: island.can_pay(pocket.materials(), &d.cost),
        over: d.over().and_then(|k| catalog.machine(k)).map(|n| n.name.clone()),
        crate_kinds: d.crate_kinds(),
    })
}

/// An upgrade still to build (docs/POCKET_DIMENSION.md "Built: More space in the Build menu"),
/// locked ones too (their `badges` said, as a locked machine's). The app words it by its
/// `effect`; `key` is the catalog's word for it.
#[derive(Serialize)]
struct UpgradeOffer {
    id: u16,
    key: String,
    effect: EffectView,
    cost: Vec<CostAmount>,
    badges: u8,
    locked: bool,
    can_pay: bool,
}

/// What an upgrade does, for the app to word: `{"farm_bin": N}` (the farm's bin holds N more),
/// `"machine"` (another stat machine: `build_upgrade` needs its `stat`), `"machine_seat"` (a
/// machine's second seat: `stat` names the machine), `{"space": N}` (the first Place holds N
/// more).
///
/// Rust note: serde writes an enum's plain variant as its name (`"machine"`) and a variant with
/// a value as `{"name": value}`, so the type itself says the JSON's shape.
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum EffectView {
    FarmBin(u8),
    Machine,
    MachineSeat,
    Space(u16),
}

impl From<Effect> for EffectView {
    fn from(effect: Effect) -> EffectView {
        match effect {
            Effect::FarmBin(n) => EffectView::FarmBin(n),
            Effect::Machine => EffectView::Machine,
            Effect::MachineSeat => EffectView::MachineSeat,
            Effect::Space(n) => EffectView::Space(n),
        }
    }
}

fn upgrades_left(pocket: &Pocket, island: &duo_pocket::island::Island, ctx: &Context) -> Vec<UpgradeOffer> {
    ctx.catalog
        .upgrades
        .iter()
        .filter(|u| !island.built().contains(&u.id))
        .map(|u| UpgradeOffer {
            id: u.id,
            key: u.key.clone(),
            effect: u.effect.into(),
            cost: costs(pocket, ctx, &u.cost),
            badges: u.badges,
            locked: u.badges > ctx.limits.badges,
            can_pay: island.can_pay(pocket.materials(), &u.cost),
        })
        .collect()
}

/// The building over a node, for the node's card (the ore piece, F10).
#[derive(Serialize)]
struct BuildingView {
    kind: u16,
    name: String,
    /// The upgrades built, and how many there are.
    step: u8,
    steps: u8,
    /// The next upgrade (null: all built): its cost, badges, whether they're still to win, and
    /// whether the Crates and the Materials hold the cost.
    next: Option<StepView>,
}

#[derive(Serialize)]
struct StepView {
    cost: Vec<CostAmount>,
    badges: u8,
    locked: bool,
    can_pay: bool,
}

/// Which card a placed machine has, decided here once (the ore piece's review finding 6; its
/// re-review's N1: one typed field, no separate `node` flag).
///
/// Rust note: `rename_all = "snake_case"` writes `NodeWithBuilding` as `"node_with_building"`.
#[derive(Serialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum CardKind {
    /// Placed by the player: Move, Pick up.
    Machine,
    /// The land placed it (piece 4c-3a): it can't be moved or picked up, runs only while worked;
    /// Build over it when a building fits.
    Node,
    /// A building runs it (the ore piece, F10): Upgrade, Take down.
    NodeWithBuilding,
    /// A crate (4c-3b): the Crate Terminal (what the Crates hold), Move, Pick up.
    Crate,
    /// A plant the land placed (4c-3b): its fruit and who picks it; nobody works it.
    Plant,
}

/// A placed machine, for its card.
#[derive(Serialize)]
struct MachineView {
    id: u16,
    kind: u16,
    name: String,
    tile: [u16; 2],
    size: [u16; 2],
    turn: u8,
    /// Which card it has.
    card: CardKind,
    /// Whether its badges are still to win (nobody can work it yet: a node found early), and
    /// how many.
    locked: bool,
    badges: u8,
    /// A worker can be set to it now (`Working::takes_workers`, the rule `work_machine` refuses
    /// by). The card offers Pokémon and Recommend only by this.
    takes_workers: bool,
    /// A sized node's size (`small`, `medium`, `large`: a batch gives that many times; the ore
    /// piece, F8), else null; the node's own name (`name` is the building's when one stands
    /// over it).
    node_size: Option<&'static str>,
    node_name: String,
    /// One batch: what it takes and gives, and how long at speed 1.
    inputs: Vec<Amount>,
    outputs: Vec<Amount>,
    /// Every single thing its inputs accept, packed as `want` (a group's members spelt out): the
    /// Send page's "the machines that take it".
    takes: Vec<u16>,
    seconds: u32,
    /// Its speeds alone (0: only while worked) and worked (before stars), and what its output
    /// box holds of each.
    rate_alone: u32,
    rate_worked: u32,
    holds: u16,
    /// The building over it (null: none), and those that could go over it (the node's card's
    /// Build: empty when one stands there or none fits the kind).
    building: Option<BuildingView>,
    can_build: Vec<Offer>,
    /// Its boxes now, and how far its batch is (0–1).
    input: Vec<Amount>,
    output: Vec<Amount>,
    progress: f32,
    worker: Option<u32>,
    /// Who could work it (D1b: the best eight, its worker left out; those that don't fit, 0
    /// stars, only when fewer than eight fit): `{id, stars, busy}`. Empty while it is locked.
    who: Vec<Worker>,
    /// The types that work it well (the game's numbers) and the moves that help (the game's
    /// numbers): the heads-up's "Fighting, Normal or Steel types work it best", Recommend. Empty
    /// for a crate or a plant (a plant's pickers are in `plant`).
    types: Vec<u8>,
    moves: Vec<u16>,
    /// A crate's kinds and its own things (null: not a crate).
    crate_kinds: Option<u16>,
    crate_holds: Vec<Amount>,
    /// A plant's (null: not a plant).
    plant: Option<PlantView>,
    /// The Crates' ends a route to or from it may have, the house first, then each crate nearest
    /// it first (Bring's "from where?", Send's "where?").
    crate_ends: Vec<CrateEnd>,
}

/// A plant's card (4c-3b, 6-8b): its ripe fruit in `output`, `progress` to the next; the rules'
/// answer (duo_pocket::Pocket::plant_now), only named here.
#[derive(Serialize)]
struct PlantView {
    /// Who is picking it now (a member's id), and the Grow helpers of its Place now (8b: each
    /// makes it ripen a quarter faster, up to double).
    picker: Option<u32>,
    /// The kind of the Place whose free Pokémon pick it (`"meadow"`; null: no Place yet).
    place: Option<&'static str>,
    helpers: u32,
    /// Seconds a fruit takes alone, and now with its helpers.
    seconds: u32,
    seconds_now: u32,
    /// The most fruit on it, and the types that pick it faster (duo_pocket::catalog::Plant).
    holds: u16,
    pickers: Vec<u8>,
}

/// One of the Crates' ends a route to or from a machine may have (duo_pocket::factory::
/// crate_ends): `"house"` or `{"crate": id}`, and the walk from the machine in tiles.
#[derive(Serialize)]
struct CrateEnd {
    end: serde_json::Value,
    tiles: u32,
}

#[derive(Serialize)]
struct Worker {
    id: u32,
    stars: u8,
    busy: bool,
}

#[derive(Serialize)]
struct RouteView {
    id: u16,
    /// "house", a machine's id, or `{"crate": id}` (the Crates at a crate).
    from: serde_json::Value,
    to: serde_json::Value,
    /// What it carries (a thing, or any of a group), and what it holds now.
    want: Amount,
    held: Option<Amount>,
    carrier: Option<u32>,
    hand: u16,
    /// "waiting", "going", "returning".
    leg: &'static str,
}

#[derive(Serialize)]
struct Carrier {
    id: u32,
    load: u16,
    flies: bool,
    busy: bool,
}

fn end_json(e: End) -> serde_json::Value {
    match e {
        End::Crates(Holder::House) => "house".into(),
        End::Machine(id) => id.into(),
        End::Crates(Holder::Crate(id)) => serde_json::json!({ "crate": id }),
    }
}

/// Every single thing `inputs` accept, packed, each once (groups spelt out).
fn takes(inputs: &[(Want, u16)], catalog: &duo_pocket::catalog::Catalog) -> Vec<u16> {
    let mut out: Vec<u16> =
        inputs.iter().flat_map(|&(w, _)| w.things(&catalog.groups)).map(|t| Want::One(t).pack()).collect();
    out.sort_unstable();
    out.dedup();
    out
}

fn holder_json(h: Holder) -> serde_json::Value {
    match h {
        Holder::House => "house".into(),
        Holder::Crate(id) => id.into(),
    }
}

/// A plant's card from the rules' answer (`None`: not a plant).
fn plant_view(pocket: &Pocket, id: u16, ctx: &Context) -> Option<(PlantView, f32)> {
    let now = pocket.plant_now(id, ctx)?;
    let pickers = now.pickers.iter().map(|t| t.0).collect();
    let place = now.place.and_then(|k| pocket.store().places().get(usize::from(k))).map(|p| p.kind.key());
    let view = PlantView {
        picker: now.picker.map(|m| m.0),
        place,
        helpers: now.helpers,
        seconds: now.seconds,
        seconds_now: now.seconds_now,
        holds: now.holds,
        pickers,
    };
    Some((view, now.along))
}

fn factory_view(pocket: &Pocket, ctx: &Context) -> Result<FactoryView, &'static str> {
    let island = pocket.island().ok_or("closed")?;
    let catalog = ctx.catalog;
    let members = pocket.store().members();
    let facts = |id: MemberId| members.iter().find(|m| m.id == id).and_then(|m| ctx.dex.read(&m.mon));
    let offers: Vec<Offer> =
        catalog.machines.iter().filter(|d| !d.is_node()).filter_map(|d| offer(d, pocket, ctx)).collect();
    let land = island_land(island);
    let machines = island
        .machines()
        .iter()
        .filter_map(|m| {
            let w = factory::Working::of(m, catalog)?;
            let plant = plant_view(pocket, m.id, ctx);
            let r = w.rect()?;
            let takes_workers = w.takes_workers(ctx.limits);
            // (nobody offered for a machine still locked: a node found before its badges, S1)
            let who: Vec<Worker> = if takes_workers {
                best_eight(pocket, ctx, w.fitting(), w.moves(), m.worker)
                    .iter()
                    .map(|x| Worker { id: x.id.0, stars: x.stars(), busy: x.busy })
                    .collect()
            } else {
                Vec::new()
            };
            Some(MachineView {
                id: m.id,
                kind: m.kind,
                name: w.runs().name.clone(),
                tile: [r.at.0, r.at.1],
                size: [r.size.0, r.size.1],
                turn: m.turn,
                // (by its own kind's role; a node with a building over it runs as the building)
                card: match &w.own.role {
                    Role::Crate { .. } => CardKind::Crate,
                    Role::Plant(_) => CardKind::Plant,
                    Role::Node { .. } if w.building.is_some() => CardKind::NodeWithBuilding,
                    Role::Node { .. } => CardKind::Node,
                    Role::Machine { .. } | Role::Building { .. } => CardKind::Machine,
                },
                locked: !ctx.limits.unlocks(w.own),
                badges: w.own.badges,
                takes_workers,
                node_size: w.own.is_sized().then(|| m.node_size.key()),
                node_name: w.own.name.clone(),
                inputs: wants(catalog, w.inputs()),
                outputs: amounts(catalog, &w.outputs().collect::<BTreeMap<_, _>>()),
                takes: takes(w.inputs(), catalog),
                seconds: w.seconds(),
                rate_alone: w.rate_alone(),
                rate_worked: w.rate_worked(),
                holds: w.holds(),
                building: w.building.map(|b| BuildingView {
                    kind: b.kind,
                    name: b.name.clone(),
                    step: m.step,
                    steps: b.steps().len() as u8,
                    next: w.next_step(m.step).map(|s| StepView {
                        cost: costs(pocket, ctx, &s.cost),
                        badges: s.badges,
                        locked: ctx.limits.badges < s.badges,
                        can_pay: island.can_pay(pocket.materials(), &s.cost),
                    }),
                }),
                can_build: if w.building.is_some() {
                    Vec::new()
                } else {
                    catalog.buildings_for(m.kind).filter_map(|b| offer(b, pocket, ctx)).collect()
                },
                input: amounts(catalog, &m.input),
                output: amounts(catalog, &m.output),
                progress: if let Some((_, along)) = plant {
                    along
                } else if m.started {
                    m.progress as f32 / w.seconds().max(1) as f32
                } else {
                    0.0
                },
                worker: m.worker.map(|w| w.0),
                who,
                types: w.fitting().iter().map(|t| t.0).collect(),
                moves: w.moves().to_vec(),
                crate_kinds: w.own.crate_kinds(),
                crate_holds: island
                    .crates()
                    .by_holder()
                    .get(&Holder::Crate(m.id))
                    .map_or_else(Vec::new, |h| amounts(catalog, h)),
                plant: plant.map(|(view, _)| view),
                crate_ends: factory::crate_ends(End::Machine(m.id), island.machines(), catalog, &land)
                    .into_iter()
                    .map(|(h, tiles)| CrateEnd { end: end_json(End::Crates(h)), tiles })
                    .collect(),
            })
        })
        .collect();
    let routes = island
        .routes()
        .iter()
        .map(|r| RouteView {
            id: r.id,
            from: end_json(r.from),
            to: end_json(r.to),
            want: amount(catalog, r.want, 1),
            held: r.held.map(|t| amount(catalog, Want::One(t), u32::from(r.hand))),
            carrier: r.carrier.map(|c| c.0),
            hand: r.hand,
            leg: match r.leg {
                Leg::AtStart => "waiting",
                Leg::Going => "going",
                Leg::Returning => "returning",
            },
        })
        .collect();
    let mut carriers: Vec<Carrier> = members
        .iter()
        .filter_map(|x| {
            let f = facts(x.id)?;
            Some(Carrier {
                id: x.id.0,
                load: factory::load(catalog, &f),
                flies: factory::flies(&f),
                busy: island.has_job(x.id),
            })
        })
        .collect();
    carriers.sort_by_key(|c| (std::cmp::Reverse(c.load), std::cmp::Reverse(c.flies), c.busy, c.id));
    carriers.truncate(OFFER_MAX);
    let space = island.crate_space(catalog);
    let held = island.crates();
    let crates = CratesView {
        used: held.kinds_used(),
        kinds: space.kinds(),
        holders: space.holders.iter().map(|&(h, _)| holder_json(h)).collect(),
        all: amounts(catalog, &held.all()),
        rooms: held
            .rooms(&space)
            .into_iter()
            .map(|(t, room)| Room { want: Want::One(t).pack(), room })
            .collect(),
        room_new: held.room_new(&space),
    };
    Ok(FactoryView {
        materials: pocket
            .materials()
            .all()
            .iter()
            .map(|(&m, &n)| amount(catalog, Want::material(m), u32::from(n)))
            .collect(),
        materials_most: duo_pocket::crates::MATERIALS_MAX,
        crates,
        offer: offers,
        upgrades: upgrades_left(pocket, island, ctx),
        machines,
        routes,
        carriers,
        stars_max: stars::STARS_MAX,
    })
}

/// What the island's factory shows, as JSON ([`FactoryView`]'s fields: materials, materials_most,
/// crates, offer, upgrades [{id, key, effect, cost, badges, locked, can_pay}], machines, routes,
/// carriers, stars_max). NULL with the error "closed" before the Pocket Key, or for a null
/// `pocket`. `engine` = the loaded engine or NULL (without it nobody can be told to fit:
/// `who` and `carriers` are empty). Free with `duo_string_free`. Emulator thread only.
///
/// # Safety
/// `pocket` is null or a live handle; `engine` is null or a live engine, both for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_factory(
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
    match factory_view(p.keeper.pocket(), &ctx) {
        Ok(view) => match serde_json::to_string(&view) {
            Ok(json) => to_c(json),
            Err(e) => {
                set_error(e);
                ptr::null_mut()
            }
        },
        Err(why) => {
            set_error(why);
            ptr::null_mut()
        }
    }
}

/// `duo_pocket_materials`'s answer: the player's Materials (1c), with or without the island.
#[derive(Serialize)]
struct MaterialsView {
    materials: Vec<Amount>,
    /// The most of each the Materials hold.
    most: u16,
}

fn materials_view(pocket: &Pocket) -> MaterialsView {
    let catalog = catalog();
    MaterialsView {
        materials: pocket
            .materials()
            .all()
            .iter()
            .map(|(&m, &n)| amount(catalog, Want::material(m), u32::from(n)))
            .collect(),
        most: duo_pocket::crates::MATERIALS_MAX,
    }
}

/// The player's Materials as our Bag's Materials tab shows them (4c-3b branch 2), as JSON:
/// `{materials: [Amount], most}`. They are the player's, so they stand without the island (an
/// empty list before any find). NULL for a null `pocket`. Free with `duo_string_free`. Emulator
/// thread only.
///
/// # Safety
/// `pocket` is null or a live handle for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_materials(pocket: *const DuoPocket) -> *mut c_char {
    // SAFETY: the caller's promise.
    let Some(p) = (unsafe { pocket.as_ref() }) else {
        set_error("pocket is null");
        return ptr::null_mut();
    };
    match serde_json::to_string(&materials_view(p.keeper.pocket())) {
        Ok(json) => to_c(json),
        Err(e) => {
            set_error(e);
            ptr::null_mut()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use duo_pocket::catalog::{Catalog, SAWMILL, Thing, WOOD};
    use duo_pocket::{Dex, Limits, MonBytes, MonFacts, Stat, Type};

    /// A pretend reader: byte 0 a type (both), byte 1 a second type.
    struct Pretend;
    impl Dex for Pretend {
        fn read(&self, mon: &MonBytes) -> Option<MonFacts> {
            Some(MonFacts {
                species: 1,
                form: 0,
                types: [Type(mon[0]), Type(mon[1])],
                base_exp: 60,
                level: 10,
                exp: 1000,
                banked: 0,
                evs: [0; 6],
                moves: [0; 4],
                fully_evolved: false,
                rarity: 0,
                ability: 0,
            })
        }
        fn write(&self, _: &mut MonBytes, _: &MonFacts) {}
        fn exp_at(&self, _: u16, _: u8, level: u8) -> u32 {
            u32::from(level).pow(3)
        }
        fn bank_unit(&self) -> u32 {
            32
        }
    }

    fn mon(a: Type, b: Type) -> MonBytes {
        let mut m = [0u8; 136];
        (m[0], m[1]) = (a.0, b.0);
        m
    }

    #[test]
    fn the_factory_says_what_is_on_offer_who_could_work_and_who_carries_most() {
        let catalog = Catalog::stand_in();
        let ctx = Context {
            catalog: &catalog,
            dex: &Pretend,
            limits: Limits { level_cap: 100, ev_ceiling: 252, badges: 0, known: true },
            plan: land_plan(),
        };
        let mut p = Pocket::new();
        assert_eq!(factory_view(&p, &ctx).err(), Some("closed"));
        p.open_island(1_800_000_000, 0, Stat::Speed).unwrap();
        let v = factory_view(&p, &ctx).unwrap();
        assert!(v.offer.iter().all(|o| !o.can_pay), "an empty pouch pays for nothing");
        p.add_material(WOOD, 12);
        let fighter = p.admit(mon(Type::FIGHTING, Type::FIGHTING), &ctx).unwrap();
        let bird = p.admit(mon(Type::NORMAL, Type::FLYING), &ctx).unwrap();
        let fish = p.admit(mon(Type::WATER, Type::WATER), &ctx).unwrap();
        let a = land_plan().areas()[0].rect;
        let mill = p.place_machine(SAWMILL, (a.at.0 + 10, a.at.1 + 12), 0, &ctx).unwrap();
        let v = factory_view(&p, &ctx).unwrap();
        assert_eq!(v.materials.iter().find(|x| x.id == WOOD).map(|x| x.count), Some(2));
        let m = v.machines.iter().find(|m| m.id == mill).unwrap();
        assert_eq!((m.name.as_str(), m.size), ("Sawmill", [2, 2]));
        let who: Vec<u32> = m.who.iter().map(|w| w.id).collect();
        assert_eq!(
            who,
            vec![fighter.0, bird.0, fish.0],
            "those that fit first; the fish too, as fewer than eight fit"
        );
        assert_eq!(m.who.iter().map(|w| w.stars).collect::<Vec<_>>(), vec![1, 1, 0]);
        assert_eq!(m.types, vec![Type::FIGHTING.0, Type::NORMAL.0, Type::STEEL.0]);
        // the strongest carriers first: Fighting and Normal carry well; the bird flies
        assert_eq!(v.carriers[0].load, 3);
        assert!(v.carriers.iter().any(|c| c.id == bird.0 && c.flies));
    }

    #[test]
    fn a_crate_a_plant_and_a_cost_paid_from_the_crates_then_the_bag() {
        use duo_pocket::catalog::{
            APRICORN_TREES, APRICORNS, BALL_WORKSHOP, IRON_ORE, PLANKS, POKE_BALL, WOODEN_CRATE,
        };
        let catalog = Catalog::stand_in();
        let ctx = Context {
            catalog: &catalog,
            dex: &Pretend,
            limits: Limits { level_cap: 100, ev_ceiling: 252, badges: 0, known: true },
            plan: land_plan(),
        };
        let mut p = Pocket::new();
        p.open_island(1_800_000_000, 0, Stat::Speed).unwrap();
        // 10 Planks in the Crates (the house), 10 in the Bag's Materials
        p.add_material(PLANKS, 20);
        assert_eq!(p.put_in(Thing::Material(PLANKS), 10, &ctx), Ok(0));
        let a = land_plan().areas()[0].rect;
        let crate_id = p.place_machine(WOODEN_CRATE, (a.at.0 + 13, a.at.1 + 12), 0, &ctx).unwrap();
        let v = factory_view(&p, &ctx).unwrap();
        // (the crate paid its 8 from the Crates: 2 left there, the Bag's 10 untouched)
        let shop = v.offer.iter().find(|o| o.kind == BALL_WORKSHOP).unwrap();
        let cost = &shop.cost[0];
        assert_eq!(
            (cost.amount.count, cost.from_crates, cost.from_bag, cost.short),
            (8, 2, 6, 0),
            "where the cost comes from"
        );
        assert!(shop.can_pay && shop.crate_kinds.is_none());
        let offered = v.offer.iter().find(|o| o.kind == WOODEN_CRATE).unwrap();
        assert_eq!(offered.crate_kinds, Some(10));
        assert_eq!((v.crates.used, v.crates.kinds), (1, 20), "the house's 10 and the crate's 10");
        assert_eq!(v.crates.room_new, 2 * 99, "a new thing: a stack in each holder");
        assert_eq!(v.crates.rooms.len(), 1, "one thing held: its room");
        assert_eq!(v.materials_most, duo_pocket::crates::MATERIALS_MAX, "the take out's cap for a material");
        assert_eq!(v.crates.holders, vec![serde_json::json!("house"), serde_json::json!(crate_id)]);
        let m = v.machines.iter().find(|m| m.id == crate_id).unwrap();
        assert_eq!((m.card, m.crate_kinds, m.takes_workers), (CardKind::Crate, Some(10), false));
        // the Workshop: any Apricorn, and Iron Ore; it makes Poke Balls (an item, named by the app)
        let shop = p.place_machine(BALL_WORKSHOP, (a.at.0 + 10, a.at.1 + 12), 0, &ctx).unwrap();
        let v = factory_view(&p, &ctx).unwrap();
        let m = v.machines.iter().find(|m| m.id == shop).unwrap();
        let mut takes: Vec<u16> = APRICORNS.iter().map(|&k| Want::material(k).pack()).collect();
        takes.push(Want::material(IRON_ORE).pack());
        takes.sort_unstable();
        assert_eq!(m.takes, takes, "every Apricorn spelt out");
        assert_eq!((m.inputs[0].thing, m.inputs[0].name.as_deref()), ("group", Some("Apricorn")));
        assert_eq!(
            (m.outputs[0].thing, m.outputs[0].id, m.outputs[0].name.as_deref()),
            ("item", POKE_BALL, None)
        );
        assert_eq!(v.materials.iter().find(|x| x.id == PLANKS).map(|x| x.count), Some(4), "the Bag paid 6");
        // Bring's "from where?": the house, then the crate, with the rules' walks (from the
        // Workshop's middle (+11, +13) to the house's door and to the crate's tile (+13, +12))
        let ends: Vec<(serde_json::Value, u32)> =
            m.crate_ends.iter().map(|e| (e.end.clone(), e.tiles)).collect();
        let home = land_plan().fresh_land().home();
        let (mx, mz) = (u32::from(a.at.0) + 11, u32::from(a.at.1) + 13);
        let house = mx.abs_diff(u32::from(home.0)) + mz.abs_diff(u32::from(home.1));
        assert_eq!(
            ends,
            vec![(serde_json::json!("house"), house), (serde_json::json!({ "crate": crate_id }), 2 + 1)]
        );
        // the red tree found (the tree in front of it cleared): a plant's card, picked by the
        // Meadow's free Pokemon
        let grass = p.admit(mon(Type::GRASS, Type::GRASS), &ctx).unwrap();
        p.clear(grass, (29, 35), &ctx).unwrap();
        p.tick(1_800_000_000 + 600, 600);
        p.settle(&ctx);
        let v = factory_view(&p, &ctx).unwrap();
        let tree = v.machines.iter().find(|m| m.kind == APRICORN_TREES[0]).expect("the red tree, found");
        let plant = tree.plant.as_ref().unwrap();
        assert_eq!((tree.card, tree.takes_workers, plant.holds), (CardKind::Plant, false, 6));
        assert_eq!(plant.pickers, [Type::GRASS.0, Type::BUG.0, Type::FLYING.0]);
        assert!(tree.outputs.is_empty() && tree.types.is_empty(), "a plant runs no batches");
        assert_eq!((plant.place, plant.seconds, plant.helpers), (Some("meadow"), 15 * 60, 0));
        assert_eq!(plant.seconds_now, plant.seconds, "no Grow helper");
        assert!(tree.progress < 0.7, "ripening since it was found, under 10 minutes: {}", tree.progress);
        // ripe 15 minutes after it was found: the grass type picks it (3 s), then carries it
        p.tick(1_800_000_000 + 15 * 60 + 30, 15 * 60 + 30);
        p.settle(&ctx);
        let island = p.island().unwrap();
        let pick = island.picks()[0];
        let land = crate::pocket::island_land(island);
        let walk = crate::island::machines::pick_walk_of(&pick, island, &land, p.store(), &Pretend).unwrap();
        use flyview::island::walk::Leg as WalkLeg;
        assert_eq!((walk.member, walk.from), (grass.0, [28, 35]), "from the tree");
        assert!(matches!(walk.leg, WalkLeg::Going | WalkLeg::Returning), "on the way: {:?}", walk.leg);
        assert!((0.0..1.0).contains(&walk.along), "{}", walk.along);
    }

    #[test]
    fn a_node_isnt_on_offer_and_its_card_says_node_locked_and_its_badges() {
        use duo_pocket::catalog::ORE_VEIN;
        let catalog = Catalog::stand_in();
        let with = |badges| Context {
            catalog: &catalog,
            dex: &Pretend,
            limits: Limits { level_cap: 100, ev_ceiling: 252, badges, known: true },
            plan: land_plan(),
        };
        let mut p = Pocket::new();
        p.open_island(1_800_000_000, 0, Stat::Speed).unwrap();
        let v = factory_view(&p, &with(0)).unwrap();
        assert!(v.offer.iter().all(|o| !catalog.is_node(o.kind)), "Build offers no node");
        // the land's first ore stone (28,41, behind the tree at 29,41): a grass type clears the
        // tree, the stone is reached and found (the ore piece, F15)
        let grass = p.admit(mon(Type::GRASS, Type::GRASS), &with(0)).unwrap();
        let rocky = p.admit(mon(Type::ROCK, Type::GROUND), &with(0)).unwrap();
        p.clear(grass, (29, 41), &with(0)).unwrap();
        p.tick(1_800_000_000 + 3600, 3600);
        p.settle(&with(0));
        let vein = |v: &FactoryView| {
            let who = |m: &MachineView| m.who.iter().map(|w| w.id).collect::<Vec<_>>();
            v.machines
                .iter()
                .find(|m| m.kind == ORE_VEIN)
                .map(|m| (m.card == CardKind::Node, m.locked, m.takes_workers, m.badges, who(m)))
        };
        let (node, locked, takes, badges, who) =
            vein(&factory_view(&p, &with(0)).unwrap()).expect("the stone, found");
        assert!(
            node && locked && !takes && badges == 1 && who.is_empty(),
            "locked at 0 badges, nobody offered"
        );
        let (_, locked, takes, _, who) = vein(&factory_view(&p, &with(1)).unwrap()).unwrap();
        assert!(
            !locked && takes && who == vec![rocky.0, grass.0],
            "a badge won: the rock type first, then the rest ({who:?})"
        );
    }

    #[test]
    fn a_stones_card_offers_the_mine_and_then_its_upgrades() {
        use duo_pocket::catalog::{BRICKS, IRON_ORE, MINE, ORE_VEIN, PLANKS, STONE};
        let catalog = Catalog::stand_in();
        let with = |badges| Context {
            catalog: &catalog,
            dex: &Pretend,
            limits: Limits { level_cap: 100, ev_ceiling: 252, badges, known: true },
            plan: land_plan(),
        };
        let mut p = Pocket::new();
        p.open_island(1_800_000_000, 0, Stat::Speed).unwrap();
        // the Mine is in Build, built over an ore stone (not placed)
        let v = factory_view(&p, &with(0)).unwrap();
        let mine = v.offer.iter().find(|o| o.kind == MINE).expect("the Mine on offer");
        assert_eq!((mine.over.as_deref(), mine.locked, mine.badges), (Some("Ore Stone"), true, 3));
        // the first stone found (its tree and the eight round it cleared by hand below)
        let grass = p.admit(mon(Type::GRASS, Type::GRASS), &with(3)).unwrap();
        p.clear(grass, (29, 41), &with(3)).unwrap();
        p.tick(1_800_000_000 + 3600, 3600);
        p.settle(&with(3));
        let id = p.island().unwrap().node_on((28, 41), &catalog).expect("the stone, found").id;
        let card = |p: &Pocket, badges| {
            let v = factory_view(p, &with(badges)).unwrap();
            v.machines.into_iter().find(|m| m.id == id).unwrap()
        };
        let stone = card(&p, 3);
        assert_eq!((stone.kind, stone.card, stone.takes_workers), (ORE_VEIN, CardKind::Node, true));
        assert_eq!((stone.node_size.is_some(), stone.rate_alone, stone.building.is_none()), (true, 0, true));
        assert_eq!(stone.can_build.iter().map(|o| o.kind).collect::<Vec<_>>(), [MINE]);
        assert!(!stone.can_build[0].can_pay && !stone.can_build[0].locked);
        // its eight tiles are forest: refused till they are cleared (by the grass type, one by one)
        for (m, n) in [(STONE, 20), (PLANKS, 25), (BRICKS, 45), (IRON_ORE, 40)] {
            p.add_material(m, n);
        }
        assert_eq!(p.build_on(id, MINE, &with(3)), Err(duo_pocket::PocketError::NotCleared));
        let mut now = 3600;
        // (a tile is reached once a neighbour is: a few rounds)
        for (_, z, x) in (0..3).flat_map(|r| (40..=42).flat_map(move |z| (27..=29).map(move |x| (r, z, x)))) {
            if p.clear(grass, (x, z), &with(3)).is_ok() {
                now += 3600;
                p.tick(1_800_000_000 + now, now as u64);
                p.settle(&with(3));
            }
        }
        p.build_on(id, MINE, &with(3)).unwrap();
        let built = card(&p, 3);
        let b = built.building.as_ref().unwrap();
        assert_eq!((built.name.as_str(), built.node_name.as_str()), ("Mine", "Ore Stone"));
        assert_eq!((b.step, b.steps, built.size, built.rate_alone), (0, 3, [3, 3], 1));
        let next = b.next.as_ref().unwrap();
        assert_eq!((next.badges, next.locked, next.can_pay), (4, true, true));
        assert!(built.can_build.is_empty());
        assert_eq!(built.card, CardKind::NodeWithBuilding);
        let json = serde_json::to_value(&built).unwrap();
        assert_eq!(
            (json["card"].as_str(), json.get("node")),
            (Some("node_with_building"), None),
            "one field says the card"
        );
    }

    /// More space, the one upgrade of the game's catalog (Playwright, 2026-12-20: badge upgrades
    /// dropped except More space), offered in Build's view and bought through `duo_pocket_pc`'s
    /// `build_upgrade`: refused before its badges and without its cost, the first Place's room
    /// grown after, then no longer offered and refused again. Its numbers are the catalog's.
    #[test]
    fn more_space_is_the_one_upgrade_on_offer_and_is_bought_once() {
        use crate::pocket_pc::tests::{act_with_badges, handle, open_island};
        use duo_pocket::catalog::Effect;
        let game = catalog();
        let keys: Vec<&str> = game.upgrades.iter().map(|u| u.key.as_str()).collect();
        assert_eq!(keys, ["more_space"], "the game's catalog offers More space alone");
        let up = &game.upgrades[0];
        let Effect::Space(by) = up.effect else { panic!("More space grows the space: {:?}", up.effect) };
        assert!(up.badges >= 1, "the first badge's");
        let dir = tempfile::tempdir().unwrap();
        let mut p = handle(dir.path());
        open_island(&mut p);
        let view = |p: &DuoPocket, badges| {
            let ctx = Context {
                catalog: game,
                dex: &Pretend,
                limits: Limits { level_cap: 100, ev_ceiling: 252, badges, known: true },
                plan: land_plan(),
            };
            serde_json::to_value(factory_view(p.keeper.pocket(), &ctx).unwrap()).unwrap()
        };
        let v = view(&p, 0);
        assert_eq!(v["upgrades"].as_array().map(Vec::len), Some(1));
        let offered = &v["upgrades"][0];
        assert_eq!(offered["key"], "more_space");
        assert_eq!(offered["effect"], serde_json::json!({ "space": by }));
        assert_eq!((offered["locked"].as_bool(), offered["can_pay"].as_bool()), (Some(true), Some(false)));
        let build = format!(r#"{{"do":"build_upgrade","upgrade":{}}}"#, up.id);
        let space = |p: &DuoPocket| p.keeper.pocket().store().space();
        let before = space(&p);
        assert_eq!(act_with_badges(&mut p, &build, up.badges - 1)["error"], "locked");
        assert_eq!(act_with_badges(&mut p, &build, up.badges)["error"], "not_enough");
        // its cost one short, then whole
        for &(m, n) in &up.cost {
            p.keeper.pocket_mut().add_material(m, n - 1);
        }
        assert_eq!(act_with_badges(&mut p, &build, up.badges)["error"], "not_enough");
        for &(m, _) in &up.cost {
            p.keeper.pocket_mut().add_material(m, 1);
        }
        let ready = view(&p, up.badges);
        assert_eq!(
            (ready["upgrades"][0]["locked"].as_bool(), ready["upgrades"][0]["can_pay"].as_bool()),
            (Some(false), Some(true))
        );
        assert_eq!(act_with_badges(&mut p, &build, up.badges), serde_json::json!({"ok": true}));
        assert_eq!(space(&p), before + usize::from(by), "the island holds {by} more");
        assert_eq!(view(&p, up.badges)["upgrades"], serde_json::json!([]), "built: no longer offered");
        assert_eq!(act_with_badges(&mut p, &build, up.badges)["error"], "already_built");
    }
}
