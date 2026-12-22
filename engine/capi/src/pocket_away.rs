//! The "While you were away" card for the app (docs/POCKET_DIMENSION.md "Plan: 4c-3b branch 3",
//! Answer 12): [`duo_pocket_away`] says what happened since the player last looked at the island
//! and whether the card is due; [`duo_pocket_away_seen`] tells the store the player is looking
//! (the counts start again: duo_pocket::since).
//!
//! `away_seen` is the island's own state, like the clock's runs: it doesn't go through
//! `duo_pocket_pc` (no Pokémon moves, so the save gate isn't held: the store is only marked to be
//! written with the next save, crate::pocket_link `looked`).

use std::ffi::{c_char, c_int};
use std::ptr;

use duo_pocket::catalog::{Catalog, Thing, Want};
use duo_pocket::since::SHOW_AFTER;
use duo_pocket::{Line, Pocket};
use serde::Serialize;

use crate::pocket::{DuoPocket, catalog};
use crate::pocket_things::{Amount, amount, amounts};
use crate::{set_error, to_c};

/// Tiles cleared of one obstacle.
#[derive(Serialize, Debug, PartialEq, Eq)]
struct Cleared {
    /// The obstacle's key ("tree", "rock", …: duo_pocket::Obstacle::key).
    obstacle: &'static str,
    name: String,
    count: u32,
}

/// Batches made by machines of one kind.
#[derive(Serialize, Debug, PartialEq, Eq)]
struct Batches {
    kind: u16,
    name: String,
    count: u32,
}

/// `duo_pocket_away`'s answer.
#[derive(Serialize, Debug, PartialEq, Eq)]
struct AwayView {
    /// Opening the island shows the card (duo_pocket::Away::due).
    due: bool,
    /// Island seconds run since the player last looked.
    seconds: u64,
    /// The card shows only after this many (10 minutes).
    show_after: u64,
    cleared: Vec<Cleared>,
    picked: Vec<Amount>,
    batches: Vec<Batches>,
    /// A load waited at the Crates for room ("Your Crates are full").
    crates_full: bool,
    /// The Crates' items now (what Collect all takes; materials stay), read live.
    in_crates: Vec<Amount>,
}

fn away_view(pocket: &Pocket, catalog: &Catalog) -> Option<AwayView> {
    let island = pocket.island()?;
    let away = island.away();
    let (mut cleared, mut picked, mut batches) = (Vec::new(), Vec::new(), Vec::new());
    for (&line, &count) in away.since.lines() {
        match line {
            Line::Cleared(o) => cleared.push(Cleared {
                obstacle: o.key(),
                name: catalog.clearing(o).map_or_else(|| o.key().to_string(), |c| c.name.clone()),
                count,
            }),
            Line::Picked(thing) => picked.push(amount(catalog, Want::One(thing), count)),
            Line::Batches(kind) => batches.push(Batches {
                kind,
                // (a kind the catalog no longer has: named by its number, never dropped)
                name: catalog.machine(kind).map_or_else(|| format!("Machine {kind}"), |m| m.name.clone()),
                count,
            }),
        }
    }
    let items =
        island.crates().all().into_iter().filter(|(t, _)| matches!(t, Thing::Item(_))).collect::<Vec<_>>();
    Some(AwayView {
        due: away.due(),
        seconds: away.seconds,
        show_after: SHOW_AFTER,
        cleared,
        picked,
        batches,
        crates_full: away.since.crates_full(),
        in_crates: amounts(catalog, items.iter().map(|(t, n)| (t, n))),
    })
}

/// What happened on the island since the player last looked, as JSON: `{due, seconds,
/// show_after, cleared [{obstacle, name, count}], picked [Amount], batches [{kind, name, count}],
/// crates_full, in_crates [Amount] (the Crates' items now)}`. NULL with the error "closed" before
/// the Pocket Key, or for a null `pocket`. Free with `duo_string_free`. Emulator thread only.
///
/// # Safety
/// `pocket` is null or a live handle for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_away(pocket: *const DuoPocket) -> *mut c_char {
    // SAFETY: the caller's promise.
    let Some(p) = (unsafe { pocket.as_ref() }) else {
        set_error("pocket is null");
        return ptr::null_mut();
    };
    let Some(view) = away_view(p.keeper.pocket(), catalog()) else {
        set_error("closed");
        return ptr::null_mut();
    };
    match serde_json::to_string(&view) {
        Ok(json) => to_c(json),
        Err(e) => {
            set_error(e);
            ptr::null_mut()
        }
    }
}

/// The player is looking at the island (the app calls it each tick while the island is on screen
/// and no "While you were away" card is up): the counts start again. 1 when they did (the store
/// is then written with the next save), 0 when there was nothing to start again or no island, -1
/// for a null `pocket`. Emulator thread only.
///
/// # Safety
/// `pocket` is null or a live handle for the call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn duo_pocket_away_seen(pocket: *mut DuoPocket) -> c_int {
    // SAFETY: the caller's promise.
    let Some(p) = (unsafe { pocket.as_mut() }) else {
        set_error("pocket is null");
        return -1;
    };
    if !p.keeper.pocket_mut().away_seen() {
        return 0;
    }
    p.link.looked();
    1
}

#[cfg(test)]
mod tests {
    use super::*;
    use duo_pocket::catalog::{POTION, SAWMILL};
    use duo_pocket::file::TAG_SINCE;
    use duo_pocket::{Context, Dex, Limits, MonBytes, MonFacts};
    use duo_pocket_keep::Keeper;

    use crate::pocket::land_plan;
    use crate::pocket_pc::tests::open_island;

    /// A dex that is ready (the Crates' Put in needs the island ready) and reads nobody.
    struct Ready;
    impl Dex for Ready {
        fn read(&self, _: &MonBytes) -> Option<MonFacts> {
            None
        }
        fn write(&self, _: &mut MonBytes, _: &MonFacts) {}
        fn exp_at(&self, _: u16, _: u8, level: u8) -> u32 {
            u32::from(level).pow(3)
        }
        fn bank_unit(&self) -> u32 {
            32
        }
    }

    fn handle(dir: &std::path::Path) -> DuoPocket {
        DuoPocket::with(Keeper::open(&dir.join("t.sav"), None), crate::pocket_link::PocketLink::new(7))
    }

    fn away(p: &DuoPocket) -> serde_json::Value {
        // SAFETY: a live handle; the string is ours to free.
        let s = unsafe { duo_pocket_away(p) };
        assert!(!s.is_null());
        // SAFETY: a string the call made.
        let json = serde_json::from_str(unsafe { std::ffi::CStr::from_ptr(s) }.to_str().unwrap()).unwrap();
        // SAFETY: made by the call above, freed once.
        unsafe { crate::duo_string_free(s) };
        json
    }

    /// `pocket`'s file with a since section of `lines` ({kind, what, count}) from island time 0,
    /// the Crates full, read back (the counts can only come from the island's runs otherwise).
    fn with_counts(pocket: &Pocket, lines: &[(u8, u16, u32)]) -> Pocket {
        let mut bytes = pocket.save();
        let mut body = 0u64.to_le_bytes().to_vec();
        body.push(1);
        body.extend_from_slice(&(lines.len() as u16).to_le_bytes());
        for &(kind, what, count) in lines {
            body.push(kind);
            body.extend_from_slice(&what.to_le_bytes());
            body.extend_from_slice(&count.to_le_bytes());
        }
        // (the highest known tag: it goes last; the head's length then grows by it)
        bytes.extend_from_slice(&TAG_SINCE.to_le_bytes());
        bytes.extend_from_slice(&(body.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&body);
        let length = (bytes.len() - 14) as u32;
        bytes[10..14].copy_from_slice(&length.to_le_bytes());
        Pocket::load(&bytes).unwrap()
    }

    #[test]
    fn the_card_names_its_lines_and_the_items_in_the_crates() {
        let dir = tempfile::tempdir().unwrap();
        let mut p = handle(dir.path());
        // SAFETY: a live handle.
        assert!(unsafe { duo_pocket_away(&p) }.is_null(), "closed before the Pocket Key");
        open_island(&mut p);
        assert_eq!(away(&p)["due"], false);
        let red = Thing::Material(duo_pocket::catalog::APRICORNS[0]).pack();
        let counted = with_counts(p.keeper.pocket(), &[(0, 0, 3), (1, red, 2), (2, SAWMILL, 5)]);
        *p.keeper.pocket_mut() = counted;
        let island = p.keeper.pocket_mut();
        island.add_material(duo_pocket::catalog::PLANKS, 4);
        let limits = Limits { level_cap: 100, ev_ceiling: 252, badges: 0, known: true };
        let ctx = Context { catalog: catalog(), dex: &Ready, limits, plan: land_plan() };
        island.put_in(Thing::Item(POTION), 2, &ctx).unwrap();
        island.put_in(Thing::Material(duo_pocket::catalog::PLANKS), 4, &ctx).unwrap();
        let a = away(&p);
        assert_eq!(a["cleared"], serde_json::json!([{"obstacle": "tree", "name": "Tree", "count": 3}]));
        assert_eq!(
            (a["picked"][0]["name"].as_str(), a["picked"][0]["count"].as_u64()),
            (Some("Red Apricorn"), Some(2))
        );
        assert_eq!(a["batches"], serde_json::json!([{"kind": SAWMILL, "name": "Sawmill", "count": 5}]));
        assert_eq!(a["crates_full"], true);
        let items = a["in_crates"].as_array().unwrap();
        assert_eq!(items.len(), 1, "items only: the Planks stay ({items:?})");
        assert_eq!(
            (items[0]["thing"].as_str(), items[0]["id"].as_u64(), items[0]["count"].as_u64()),
            (Some("item"), Some(u64::from(POTION)), Some(2))
        );
        assert_eq!(a["show_after"], 600);
        // looked at: the counts start again; the store is to be written, the page needn't read it
        let revision = p.link.revision();
        // SAFETY: a live handle.
        assert_eq!(unsafe { duo_pocket_away_seen(&mut p) }, 1);
        assert_eq!(p.link.revision(), revision);
        let a = away(&p);
        assert_eq!((a["cleared"].as_array().unwrap().len(), a["crates_full"].as_bool()), (0, Some(false)));
        // SAFETY: a live handle; null is allowed.
        unsafe {
            assert_eq!(duo_pocket_away_seen(&mut p), 0, "nothing more to start again");
            assert_eq!(duo_pocket_away_seen(ptr::null_mut()), -1);
            assert!(duo_pocket_away(ptr::null()).is_null());
        }
    }
}
