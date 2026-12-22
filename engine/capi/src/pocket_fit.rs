//! Who fits a task, for the app (docs/POCKET_DIMENSION.md "Plan: the fit piece": D1, D1b, D1c,
//! F1): the best eight a card offers ([`best_eight`]: the machine, node and obstacle cards), the
//! Recommend panel ([`duo_pocket_recommend`]: what is good for the task and the Pokémon that fit,
//! each with its reasons), and whether the "isn't a good fit" heads-up is due
//! ([`duo_pocket_fit_tip`]; each showing is the store change `{"do":"fit_tip_seen"}`,
//! crate::pocket_pc).
//!
//! A task is what the rules give stars for: its fitting types and its helping moves
//! (duo_pocket::stars). The order the cards and Recommend show is this module's alone, so every
//! card ranks alike.

use std::ffi::c_char;
use std::ptr;

use duo_pocket::{ClearTask, Context, MemberId, Pocket, PocketError, Reasons, Type, stars};
use serde::{Deserialize, Serialize};

use crate::pocket::{DuoPocket, catalog, game_dex, land_plan};
use crate::{DuoEngine, arg, set_error, to_c};

/// The most Pokémon a card or Recommend offers (D1b: the best eight).
pub const OFFER_MAX: usize = 8;

/// One stored Pokémon offered for a task: its reasons (its stars: [`Reasons::stars`]) and
/// whether it has another job now, which it would leave.
pub(crate) struct Pick {
    pub id: MemberId,
    pub place: u8,
    pub reasons: Reasons,
    pub busy: bool,
}

impl Pick {
    pub fn stars(&self) -> u8 {
        self.reasons.stars()
    }
}

/// Every stored Pokémon whose record reads, with its reasons for the task (`except` left out:
/// the task's own worker), the ones that fit first (most stars first), then those that don't;
/// the idle before the busy among equals, then as they came.
fn ranked(
    pocket: &Pocket,
    ctx: &Context,
    fitting: &[Type],
    moves: &[u16],
    except: Option<MemberId>,
) -> Vec<Pick> {
    let island = pocket.island();
    let mut all: Vec<Pick> = pocket
        .store()
        .members()
        .iter()
        .filter(|m| Some(m.id) != except)
        .filter_map(|m| {
            let facts = ctx.dex.read(&m.mon)?;
            Some(Pick {
                id: m.id,
                place: m.place,
                reasons: stars::reasons(&facts, fitting, moves),
                busy: island.is_some_and(|i| i.has_job(m.id)),
            })
        })
        .collect();
    all.sort_by_key(|p| (std::cmp::Reverse(p.stars()), p.busy, p.id));
    all
}

/// D1b: the best eight for a task: those that fit, most stars first; then, only when fewer than
/// eight fit, those that don't (0 stars: "not a good fit"); the idle before the busy among
/// equals.
pub(crate) fn best_eight(
    pocket: &Pocket,
    ctx: &Context,
    fitting: &[Type],
    moves: &[u16],
    except: Option<MemberId>,
) -> Vec<Pick> {
    let mut all = ranked(pocket, ctx, fitting, moves, except);
    all.truncate(OFFER_MAX);
    all
}

/// The land's covered `tile` as a clearing task (the rules' one answer to "can it be given to a
/// worker now": duo_pocket::clearing), with the cards' errors: "closed" before the Pocket Key,
/// "nothing" where nothing covers it.
pub(crate) fn clearing_task<'c>(
    pocket: &Pocket,
    tile: (u16, u16),
    ctx: &Context<'c>,
) -> Result<ClearTask<'c>, &'static str> {
    pocket.clearing_task(tile, ctx).map_err(|e| match e {
        PocketError::IslandClosed => "closed",
        _ => "nothing",
    })
}

/// What Recommend is asked about: a placed machine or node (`{"machine": N}`) or a covered tile of
/// the land (`{"tile": [X, Z]}`).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    #[serde(default)]
    machine: Option<u16>,
    #[serde(default)]
    tile: Option<[u16; 2]>,
}

/// `duo_pocket_recommend`'s answer.
#[derive(Serialize)]
struct Recommend {
    /// "machine", "node" or "clearing"; the task's name ("Sawmill", "Tree").
    kind: &'static str,
    name: String,
    /// What is good for it: its types (the game's numbers), the moves that help (the game's
    /// numbers), and from which rarity a Pokémon earns its rarity star (2: Gifted); being fully
    /// evolved always helps. Each is a star (a fitting type the first).
    types: Vec<u8>,
    moves: Vec<u16>,
    rare_from: u8,
    stars_max: u8,
    /// Up to eight that fit, best first (its own worker left out), each with its reasons; empty
    /// when nobody fits (the panel then says which types to bring), and while nobody can be set
    /// to it (its badges not won, a tile not reached: the cards don't offer Recommend then).
    who: Vec<Recommended>,
}

#[derive(Serialize)]
struct Recommended {
    id: u32,
    place: u8,
    stars: u8,
    busy: bool,
    evolved: bool,
    /// The task's move it knows (the game's number), if any.
    knows: Option<u16>,
    rare: bool,
}

/// The task asked about: its kind, name, types and moves, whether a worker can be set to it now,
/// and its own worker (left out of `who`).
struct Task<'c> {
    kind: &'static str,
    name: String,
    fitting: &'c [Type],
    moves: &'c [u16],
    takes_workers: bool,
    worker: Option<MemberId>,
}

fn task<'c>(pocket: &Pocket, asked: &Asked, ctx: &Context<'c>) -> Result<Task<'c>, &'static str> {
    match (asked.machine, asked.tile) {
        (Some(id), None) => {
            let island = pocket.island().ok_or("closed")?;
            let m = island.placed_machine(id).ok_or("no such machine")?;
            // (a building over a node runs it: its name, types and moves; a node worked by hand
            // is a "node", a building over one runs alone, as a machine does)
            let w = duo_pocket::factory::Working::of(m, ctx.catalog).ok_or("no such machine")?;
            Ok(Task {
                kind: if w.is_worked_by_hand() { "node" } else { "machine" },
                name: w.runs().name.clone(),
                fitting: w.fitting(),
                moves: w.moves(),
                takes_workers: w.takes_workers(ctx.limits),
                worker: m.worker,
            })
        }
        (None, Some([x, z])) => {
            let t = clearing_task(pocket, (x, z), ctx)?;
            Ok(Task {
                kind: "clearing",
                name: t.rule.name.clone(),
                fitting: &t.rule.fitting,
                moves: &t.rule.moves,
                takes_workers: t.takes_workers(),
                worker: t.job.and_then(|j| j.worker),
            })
        }
        _ => Err("ask about one machine or one tile"),
    }
}

fn recommend(pocket: &Pocket, asked: &Asked, ctx: &Context) -> Result<Recommend, &'static str> {
    let Task { kind, name, fitting, moves, takes_workers, worker } = task(pocket, asked, ctx)?;
    let who = if !takes_workers {
        Vec::new()
    } else {
        ranked(pocket, ctx, fitting, moves, worker)
            .into_iter()
            .filter(|p| p.reasons.fits)
            .take(OFFER_MAX)
            .map(|p| Recommended {
                id: p.id.0,
                place: p.place,
                stars: p.stars(),
                busy: p.busy,
                evolved: p.reasons.evolved,
                knows: p.reasons.knows,
                rare: p.reasons.rare,
            })
            .collect()
    };
    Ok(Recommend {
        kind,
        name,
        types: fitting.iter().map(|t| t.0).collect(),
        moves: moves.to_vec(),
        rare_from: stars::RARITY_STAR_FROM,
        stars_max: stars::STARS_MAX,
        who,
    })
}

/// Recommend (D1c): what is good for a task and the Pokémon that fit it, as JSON ([`Recommend`]'s
/// fields: kind, name, types, moves, rare_from, stars_max, who [{id, place, stars, busy, evolved,
/// knows, rare}]). `request` = `{"machine": N}` (a placed machine or node)
/// or `{"tile": [X, Z]}` (a covered tile of the land). NULL with the error "closed" before the
/// Pocket Key, "no such machine", "nothing" (nothing covers the tile), a request that isn't one of
/// those, or a null argument. `engine` = the loaded engine or NULL (without it nobody can be told
/// to fit: `who` is empty). Free with `duo_string_free`. Emulator thread only.
///
/// # Safety
/// `pocket` is null or a live handle; `engine` is null or a live engine; `request` is null or a
/// NUL-terminated string; all for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_recommend(
    pocket: *const DuoPocket,
    engine: *const DuoEngine,
    request: *const c_char,
) -> *mut c_char {
    // SAFETY: the caller's promise.
    let Some(p) = (unsafe { pocket.as_ref() }) else {
        set_error("pocket is null");
        return ptr::null_mut();
    };
    // SAFETY: the caller's promise.
    let Some(request) = (unsafe { arg(request, "request") }) else { return ptr::null_mut() };
    // SAFETY: the caller promises a live engine or null for the call.
    let dex = unsafe { game_dex(engine) };
    let ctx = Context { catalog: catalog(), dex: &dex, limits: p.limits(), plan: land_plan() };
    // Rust note: `and_then` runs the next step only on `Ok`, so the three ways to fail (the
    // request, the task, the JSON) end in one `Err` arm.
    let answer = serde_json::from_str::<Asked>(request)
        .map_err(|e| format!("request: {e}"))
        .and_then(|asked| recommend(p.keeper.pocket(), &asked, &ctx).map_err(String::from))
        .and_then(|r| serde_json::to_string(&r).map_err(|e| e.to_string()));
    match answer {
        Ok(json) => to_c(json),
        Err(why) => {
            set_error(why);
            ptr::null_mut()
        }
    }
}

/// Whether the "isn't a good fit" heads-up should show when a Pokémon that doesn't fit is chosen
/// (D1: three times at most, never after "Don't tell me again"; each showing and the "never" are
/// the store change `{"do":"fit_tip_seen","never":B}`): 1 yes, 0 no, -1 a null `pocket`.
/// Emulator thread only.
///
/// # Safety
/// `pocket` is null or a live handle for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_fit_tip(pocket: *const DuoPocket) -> i32 {
    // SAFETY: the caller's promise.
    let Some(p) = (unsafe { pocket.as_ref() }) else {
        set_error("pocket is null");
        return -1;
    };
    i32::from(p.keeper.pocket().store().fit_tip())
}

#[cfg(test)]
mod tests {
    use super::*;
    use duo_pocket::catalog::{Catalog, SAWMILL, WOOD};
    use duo_pocket::{Dex, Limits, MonBytes, MonFacts, Stat};

    /// A pretend reader: byte 0 its type (both), byte 1 a move (the game's number), byte 2 its
    /// rarity, byte 3 fully evolved.
    struct Pretend;
    impl Dex for Pretend {
        fn read(&self, mon: &MonBytes) -> Option<MonFacts> {
            Some(MonFacts {
                species: 1,
                form: 0,
                types: [Type(mon[0]), Type(mon[0])],
                base_exp: 60,
                level: 10,
                exp: 1000,
                banked: 0,
                evs: [0; 6],
                moves: [u16::from(mon[1]), 0, 0, 0],
                fully_evolved: mon[3] != 0,
                rarity: mon[2],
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

    fn mon(typ: Type, mv: u8, rarity: u8, evolved: bool) -> MonBytes {
        let mut m = [0u8; 136];
        (m[0], m[1], m[2], m[3]) = (typ.0, mv, rarity, u8::from(evolved));
        m
    }

    fn ctx(catalog: &Catalog) -> Context<'_> {
        Context {
            catalog,
            dex: &Pretend,
            limits: Limits { level_cap: 100, ev_ceiling: 252, badges: 0, known: true },
            plan: land_plan(),
        }
    }

    #[test]
    fn the_best_eight_are_those_that_fit_then_the_rest_only_to_make_eight() {
        let catalog = Catalog::stand_in();
        let c = ctx(&catalog);
        let mut p = Pocket::new();
        p.open_island(1_800_000_000, 0, Stat::Speed).unwrap();
        let fish: Vec<MemberId> =
            (0..4).map(|_| p.admit(mon(Type::WATER, 0, 0, false), &c).unwrap()).collect();
        let fighter = p.admit(mon(Type::FIGHTING, 0, 0, false), &c).unwrap();
        let strong = p.admit(mon(Type::FIGHTING, 70, 2, true), &c).unwrap(); // Strength, Gifted, evolved
        let d = catalog.machine(SAWMILL).and_then(|d| d.works()).unwrap();
        let ids = |v: &[Pick]| v.iter().map(|x| x.id).collect::<Vec<_>>();
        let best = best_eight(&p, &c, &d.fitting, &d.moves, None);
        assert_eq!(ids(&best), [vec![strong, fighter], fish.clone()].concat(), "fits first, the best first");
        assert_eq!(best.iter().map(Pick::stars).collect::<Vec<_>>(), [4, 1, 0, 0, 0, 0]);
        // eight that fit: nobody who doesn't
        for _ in 0..7 {
            p.admit(mon(Type::NORMAL, 0, 0, false), &c).unwrap();
        }
        let best = best_eight(&p, &c, &d.fitting, &d.moves, None);
        assert_eq!(best.len(), OFFER_MAX);
        assert!(best.iter().all(|x| x.reasons.fits));
    }

    #[test]
    fn recommend_says_whats_good_and_who_fits_with_their_reasons() {
        let catalog = Catalog::stand_in();
        let c = ctx(&catalog);
        let mut p = Pocket::new();
        p.open_island(1_800_000_000, 0, Stat::Speed).unwrap();
        p.add_material(WOOD, 12);
        let a = land_plan().areas()[0].rect;
        let mill = p.place_machine(SAWMILL, (a.at.0 + 10, a.at.1 + 12), 0, &c).unwrap();
        let ask = |p: &Pocket, json: &str| recommend(p, &serde_json::from_str(json).unwrap(), &c);
        // nobody fits: the types to bring, nobody offered
        p.admit(mon(Type::WATER, 0, 0, false), &c).unwrap();
        let r = ask(&p, &format!(r#"{{"machine": {mill}}}"#)).unwrap();
        assert_eq!((r.kind, r.name.as_str(), r.who.len()), ("machine", "Sawmill", 0));
        assert_eq!(r.types, vec![Type::FIGHTING.0, Type::NORMAL.0, Type::STEEL.0]);
        assert!(r.moves.contains(&70));
        let strong = p.admit(mon(Type::FIGHTING, 70, 0, true), &c).unwrap();
        let r = ask(&p, &format!(r#"{{"machine": {mill}}}"#)).unwrap();
        assert_eq!(r.who.len(), 1);
        let w = &r.who[0];
        assert_eq!((w.id, w.stars, w.evolved, w.knows, w.rare), (strong.0, 3, true, Some(70), false));
        // a tile: reached or not
        let reach = duo_pocket::Reach::of(&land_plan().fresh_land(), &duo_pocket::Cleared::default());
        let (w, h) = land_plan().size();
        let tiles = (0..h).flat_map(|z| (0..w).map(move |x| (x, z)));
        let covered: Vec<(u16, u16)> =
            tiles.filter(|&t| land_plan().fresh_land().obstacle_at(t).is_some()).collect();
        let near = covered.iter().find(|&&t| reach.touches(t)).unwrap();
        let far = covered.iter().find(|&&t| !reach.touches(t)).unwrap();
        let r = ask(&p, &format!(r#"{{"tile": [{}, {}]}}"#, near.0, near.1)).unwrap();
        assert_eq!((r.kind, r.who.len()), ("clearing", 1), "the fighter fits trees too");
        let r = ask(&p, &format!(r#"{{"tile": [{}, {}]}}"#, far.0, far.1)).unwrap();
        assert!(r.who.is_empty(), "nobody until a way is cleared");
        assert_eq!(ask(&p, r#"{"machine": 999}"#).err(), Some("no such machine"));
        assert_eq!(ask(&p, r#"{}"#).err(), Some("ask about one machine or one tile"));
    }
}
