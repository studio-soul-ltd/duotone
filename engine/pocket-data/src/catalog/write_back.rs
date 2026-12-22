//! A catalog written back as a data file (tests only: catalog review finding 3).
//!
//! The reader's coverage test writes the rules' stand-in ([`Catalog::stand_in`], the source of
//! truth for every test's numbers) in the file's format and reads it back: what comes out must
//! be the stand-in again, field for field. So no second copy of the stand-in is kept by hand,
//! and a field the reader skips shows up at once. Every rules type is taken apart whole (no
//! `..`), so a new field fails to compile here until it is written too.
//!
//! The words are made up from the numbers (`item_17`, `move_15`, `material_3`): the stand-in has
//! names, not keys, for most things; only machines, groups and upgrades keep their own.

use std::collections::BTreeSet;

use duo_pocket::catalog::{
    CarryRule, Catalog, Clearing, Crop, Effect, Group, KeeperDef, KeeperJob, MachineDef, MachineStep,
    PickRule, Plant, Recipe, Role, Thing, Upgrade, Want, Works,
};
use duo_pocket::types::Type;
use serde_json::{Value, json};

/// The file's word for a thing.
fn thing(t: Thing) -> String {
    match t {
        Thing::Material(m) => format!("material_{m}"),
        Thing::Item(i) => format!("item_{i}"),
    }
}

/// The items a catalog names (the file lists them first, with their numbers).
fn items_of(c: &Catalog) -> BTreeSet<u16> {
    let mut things: Vec<Thing> = Vec::new();
    for g in &c.groups {
        things.extend(&g.members);
    }
    for m in &c.machines {
        things.extend(m.outputs().iter().map(|&(t, _)| t));
        things.extend(m.inputs().iter().filter_map(|&(w, _)| w.thing()));
        things.extend(m.plant().map(|p| p.fruit));
    }
    let mut items: BTreeSet<u16> = things
        .into_iter()
        .filter_map(|t| match t {
            Thing::Item(i) => Some(i),
            Thing::Material(_) => None,
        })
        .collect();
    items.extend(c.crops.iter().map(|r| r.item));
    items.extend(c.recipes.iter().map(|r| r.item));
    items
}

fn types(list: &[Type]) -> Vec<&'static str> {
    list.iter().map(|t| Type::NAMES[usize::from(t.0)]).collect()
}

fn moves(list: &[u16]) -> Vec<String> {
    list.iter().map(|m| format!("move_{m}")).collect()
}

fn pairs<T: Copy>(list: &[(T, u16)], word: impl Fn(T) -> String) -> Value {
    Value::Array(list.iter().map(|&(t, n)| json!([word(t), n])).collect())
}

fn materials(list: &[(u16, u16)]) -> Value {
    pairs(list, |m| thing(Thing::Material(m)))
}

fn works(w: &Works) -> Value {
    let Works { seconds, fitting, moves: m, holds, rate_alone, rate_worked } = w;
    json!({
        "seconds": seconds, "fitting": types(fitting), "moves": moves(m), "holds": holds,
        "rate_alone": rate_alone, "rate_worked": rate_worked,
    })
}

fn machine(c: &Catalog, m: &MachineDef) -> Value {
    let MachineDef { kind, key, name, size, cost, badges, role } = m;
    let want = |w: Want| match w {
        Want::One(t) => thing(t),
        Want::Group(g) => c.group(g).map_or(format!("group_{g}"), |g| g.key.clone()),
    };
    let (word, role) = match role {
        Role::Machine { inputs, outputs, works: w } => (
            "machine",
            json!({ "inputs": pairs(inputs, want), "outputs": pairs(outputs, thing), "works": works(w) }),
        ),
        Role::Node { outputs, works: w, seen, sized } => (
            "node",
            json!({ "outputs": pairs(outputs, thing), "works": works(w), "seen": seen, "sized": sized }),
        ),
        Role::Building { over, works: w, steps } => {
            let over = c.machine(*over).map_or(String::new(), |o| o.key.clone());
            let steps: Vec<Value> = steps
                .iter()
                .map(|s| {
                    let MachineStep { badges, cost, rate_alone, rate_worked, holds } = s;
                    json!({
                        "badges": badges, "cost": materials(cost), "rate_alone": rate_alone,
                        "rate_worked": rate_worked, "holds": holds,
                    })
                })
                .collect();
            ("building", json!({ "over": over, "works": works(w), "steps": steps }))
        }
        Role::Crate { kinds } => ("crate", json!({ "kinds": kinds })),
        Role::Plant(p) => {
            let Plant { fruit, seconds, most, pickers, seen } = p;
            (
                "plant",
                json!({ "fruit": thing(*fruit), "seconds": seconds, "most": most, "pickers": types(pickers), "seen": seen }),
            )
        }
    };
    let mut out = json!({
        "id": kind, "key": key, "name": name, "size": [size.0, size.1], "cost": materials(cost), "badges": badges,
    });
    out[word] = role;
    out
}

/// `c` written as `src/pocket/catalog.json` is.
pub(super) fn file_of(c: &Catalog) -> String {
    let Catalog {
        crops,
        recipes,
        upgrades,
        clearing,
        materials: names,
        machines,
        carry,
        groups,
        house_kinds,
        crate_stack,
        picking,
        keepers,
    } = c;
    let PickRule { seconds: pick_seconds, moves: pick_moves, abilities, grow_quarters, grow_most } = picking;
    let CarryRule { load, fitting, moves: carry_moves, walk_seconds, fly_seconds } = carry;
    let mut all_moves: BTreeSet<u16> = pick_moves.iter().chain(carry_moves).copied().collect();
    for m in machines {
        all_moves.extend(m.works().map_or(&[][..], |w| &w.moves[..]));
    }
    for k in clearing {
        all_moves.extend(&k.moves);
    }
    let file = json!({
        "items": items_of(c).into_iter().map(|i| (format!("item_{i}"), json!(i))).collect::<serde_json::Map<_, _>>(),
        "moves": all_moves.into_iter().map(|m| (format!("move_{m}"), json!(m))).collect::<serde_json::Map<_, _>>(),
        "abilities": abilities.iter().map(|a| (format!("ability_{a}"), json!(a))).collect::<serde_json::Map<_, _>>(),
        "materials": names.iter().map(|(id, name)| json!({ "id": id, "key": thing(Thing::Material(*id)), "name": name })).collect::<Vec<_>>(),
        "groups": groups.iter().map(|g| {
            let Group { id, key, name, members } = g;
            json!({ "id": id, "key": key, "name": name, "members": members.iter().map(|&t| thing(t)).collect::<Vec<_>>() })
        }).collect::<Vec<_>>(),
        "crops": crops.iter().map(|r| {
            let Crop { id, item, per_harvest, seconds } = r;
            json!({ "id": id, "key": format!("crop_{id}"), "item": format!("item_{item}"), "per_harvest": per_harvest, "seconds": seconds })
        }).collect::<Vec<_>>(),
        "recipes": recipes.iter().map(|r| {
            let Recipe { id, inputs, item, count, seconds, by_hand } = r;
            json!({
                "id": id, "key": format!("recipe_{id}"), "inputs": materials(inputs), "item": format!("item_{item}"),
                "count": count, "seconds": seconds, "by_hand": by_hand,
            })
        }).collect::<Vec<_>>(),
        "upgrades": upgrades.iter().map(|u| {
            let Upgrade { id, key, badges, cost, effect } = u;
            let effect = match effect {
                Effect::FarmBin(n) => json!({ "farm_bin": n }),
                Effect::Machine => json!("machine"),
                Effect::MachineSeat => json!("machine_seat"),
                Effect::Space(n) => json!({ "space": n }),
            };
            json!({ "id": id, "key": key, "badges": badges, "cost": materials(cost), "effect": effect })
        }).collect::<Vec<_>>(),
        "clearing": clearing.iter().map(|k| {
            let Clearing { obstacle, name, fitting, badges, seconds, drops, extra, moves: m } = k;
            json!({
                "obstacle": obstacle.key(), "name": name, "badges": badges, "seconds": seconds,
                "fitting": types(fitting), "moves": moves(m), "drops": materials(drops), "extra": materials(extra),
            })
        }).collect::<Vec<_>>(),
        "machines": machines.iter().map(|m| machine(c, m)).collect::<Vec<_>>(),
        "crates": { "house_kinds": house_kinds, "stack": crate_stack },
        "picking": {
            "seconds": pick_seconds, "moves": moves(pick_moves),
            "abilities": abilities.iter().map(|a| format!("ability_{a}")).collect::<Vec<_>>(),
            "grow_quarters": grow_quarters, "grow_most": grow_most,
        },
        "carry": {
            "load": load, "fitting": types(fitting), "moves": moves(carry_moves),
            "walk_seconds": walk_seconds, "fly_seconds": fly_seconds,
        },
    });
    let mut file = file;
    file["keepers"] = keepers
        .iter()
        .map(|k| {
            let KeeperDef { key, name, badges, job } = k;
            let job = match job {
                KeeperJob::SpeedsUp { times } => json!({ "speeds_up": times }),
            };
            json!({ "key": key, "name": name, "badges": badges, "job": job })
        })
        .collect();
    file.to_string()
}
