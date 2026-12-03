//! The translator: Quick Guard and Wide Guard (docs/BATTLE_ENGINE.md "Quick Guard and Wide Guard").
//!
//! The log lines are battler's own (its gen5 quick_guard_test / wide_guard_test, and the Floccesy
//! Woods boss's guards in game); the expected commands are what the game's own server sent,
//! captured with tools/engine/capture.py on 2026-11-30: our Bronzong (ID 0, position 0) and
//! Hitmontop (ID 1, position 2) in a double against two wild Snorlax (IDs 12 / 13, positions 1 /
//! 3). The game's server shows the guard going up but, on our ROM, never stops a move with it
//! (Quick Attack and Rock Slide went through), so the stop ("Quick Guard protected X!", set 800;
//! "Wide Guard protected X!", set 797) is built from the texts, as Protect's stop (set 523).

use std::sync::Arc;

use duo_engine_host::lookup::Lookup;
use duo_engine_host::scq::{Command, id::*};
use duo_engine_host::translate::*;

const BRONZONG: u32 = 0;
const HITMONTOP: u32 = 1;
const QUICK_GUARD: u32 = 501;
const WIDE_GUARD: u32 = 469;

fn c(id: u16, args: &[u32]) -> Command {
    (id, args.to_vec())
}

fn lines(raw: &[&str]) -> Vec<String> {
    raw.iter().map(|s| (*s).to_owned()).collect()
}

/// The capture's double: Bronzong (Quick Guard, Wide Guard, Confusion, Gyro Ball) and Hitmontop
/// against two Snorlax, all out.
fn doubles() -> Translator {
    let mut l = Lookup::default();
    for (name, id, typ) in [
        ("Quick Guard", 501, Some(1)),
        ("Wide Guard", 469, Some(5)),
        ("Confusion", 93, Some(13)),
        ("Gyro Ball", 360, Some(8)),
        ("Rapid Spin", 229, None),
        ("Quick Attack", 98, None),
        ("Rock Slide", 157, Some(5)),
    ] {
        l.add_move(name, id, typ);
    }
    let me = Player::new(
        "me",
        0,
        0,
        vec![
            Mon::new("Bronzong", BRONZONG, &[501, 469, 93, 360]),
            Mon::new("Hitmontop", HITMONTOP, &[501, 469, 182, 229]),
        ],
        vec![0, 2],
        false,
    );
    let foe = Player::new(
        "foe",
        1,
        1,
        vec![Mon::new("Snorlax", 12, &[98, 157]), Mon::new("Snorlax", 13, &[98, 157])],
        vec![1, 3],
        true,
    );
    let mut t = Translator::new(Arc::new(l), vec![me, foe]);
    t.translate(
        &lines(&[
            "switch|player:me|position:1|name:Bronzong|health:142/142|species:Bronzong|level:50",
            "switch|player:me|position:2|name:Hitmontop|health:125/125|species:Hitmontop|level:50|gender:M",
            "appear|player:foe|position:1|name:Snorlax|health:280/280|species:Snorlax|level:60|gender:M",
            "appear|player:foe|position:2|name:Snorlax|health:280/280|species:Snorlax|level:60|gender:M",
            "turn|turn:1",
        ]),
        false,
    );
    t
}

/// The commands of one move's block, up to its `18 UpdateUsedMove`.
fn up_to_used(out: &Output) -> Vec<Command> {
    let end = out.commands.iter().position(|c| c.0 == UPDATE_USED_MOVE).unwrap_or(out.commands.len());
    out.commands[..end].to_vec()
}

#[test]
fn quick_guard_goes_up_with_its_side_message() {
    // captured: 25 (ID, 3, 0) · 04 · 06 · 59 · 30 (user, 6, move) · 5A 162 (side 0) "Quick Guard
    // protected your team!" · 25 (ID, 3, 1) · 18 · 19
    let mut t = doubles();
    let out = t.translate(
        &lines(&["move|mon:Bronzong,me,1|name:Quick Guard", "singleturn|mon:Bronzong,me,1|move:Quick Guard"]),
        true,
    );
    assert_eq!(
        up_to_used(&out),
        vec![
            c(SET_POKE_COUNTER, &[BRONZONG, 3, 0]),
            c(SUBTRACT_PP, &[BRONZONG, 0, 1]),
            c(MOVE_USED, &[BRONZONG, 0]),
            c(MOVE_MESSAGE, &[BRONZONG, QUICK_GUARD]),
            c(MOVE_ANIM, &[0, 6, QUICK_GUARD, 0]),
            c(MESSAGE_STANDARD, &[162, 0]),
            c(SET_POKE_COUNTER, &[BRONZONG, 3, 1]),
        ]
    );
    assert!(
        out.commands.contains(&c(UPDATE_USED_MOVE, &[BRONZONG, 6, 1, 1, QUICK_GUARD, QUICK_GUARD])),
        "{:?}",
        out.commands
    );
    assert!(out.unmapped.is_empty(), "{:?}", out.unmapped);
}

#[test]
fn wide_guard_goes_up_with_its_side_message() {
    // captured: the same with Wide Guard (slot 1) and 5A 160 "Wide Guard protected your team!"
    let mut t = doubles();
    let out = t.translate(
        &lines(&["move|mon:Bronzong,me,1|name:Wide Guard", "singleturn|mon:Bronzong,me,1|move:Wide Guard"]),
        true,
    );
    assert_eq!(
        up_to_used(&out),
        vec![
            c(SET_POKE_COUNTER, &[BRONZONG, 3, 0]),
            c(SUBTRACT_PP, &[BRONZONG, 1, 1]),
            c(MOVE_USED, &[BRONZONG, 1]),
            c(MOVE_MESSAGE, &[BRONZONG, WIDE_GUARD]),
            c(MOVE_ANIM, &[0, 6, WIDE_GUARD, 0]),
            c(MESSAGE_STANDARD, &[160, 0]),
            c(SET_POKE_COUNTER, &[BRONZONG, 3, 1]),
        ]
    );
    assert!(
        out.commands.contains(&c(UPDATE_USED_MOVE, &[BRONZONG, 6, 1, 5, WIDE_GUARD, WIDE_GUARD])),
        "{:?}",
        out.commands
    );
    assert!(out.unmapped.is_empty(), "{:?}", out.unmapped);
}

#[test]
fn a_foes_guard_says_the_foes_team_and_counts_its_run() {
    // the foe's side: the side argument 1 ("…protected the foe's team!": the client picks it)
    let mut t = doubles();
    let guard =
        lines(&["move|mon:Snorlax,foe,1|name:Quick Guard", "singleturn|mon:Snorlax,foe,1|move:Quick Guard"]);
    let out = t.translate(&guard, true);
    assert!(out.commands.contains(&c(MESSAGE_STANDARD, &[162, 1])));
    // used again next turn (battler's rule: it doesn't fail): the run goes on, 25 (ID, 3, 2)
    let out = t.translate(&guard, true);
    assert!(out.commands.contains(&c(SET_POKE_COUNTER, &[12, 3, 2])));
    assert!(!out.commands.contains(&c(SET_POKE_COUNTER, &[12, 3, 0])));
    // another move ends the run: the next guard starts a new one
    t.translate(
        &lines(&[
            "move|mon:Snorlax,foe,1|name:Quick Attack|target:Bronzong,me,1",
            "split|side:0",
            "damage|mon:Bronzong,me,1|health:140/142",
            "damage|mon:Bronzong,me,1|health:99/100",
        ]),
        true,
    );
    let out = t.translate(&guard, true);
    assert_eq!(out.commands[0], c(SET_POKE_COUNTER, &[12, 3, 0]));
}

#[test]
fn quick_guard_stops_a_priority_move() {
    // battler: the attacker's move with `noanim`, then `activate` on the one protected; the game:
    // the move's 04 · 06 · 59, no animation, "Quick Guard protected Bronzong!" (set 800)
    let mut t = doubles();
    t.translate(
        &lines(&["move|mon:Bronzong,me,1|name:Quick Guard", "singleturn|mon:Bronzong,me,1|move:Quick Guard"]),
        true,
    );
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,foe,1|name:Quick Attack|target:Bronzong,me,1|noanim",
            "activate|mon:Bronzong,me,1|move:Quick Guard",
        ]),
        true,
    );
    assert!(!out.commands.iter().any(|c| c.0 == MOVE_ANIM), "{:?}", out.commands);
    assert!(out.commands.contains(&c(SET_MESSAGE, &[800, BRONZONG])), "{:?}", out.commands);
    assert!(!out.commands.iter().any(|c| c.0 == SUBTRACT_HP));
    assert!(out.unmapped.is_empty(), "{:?}", out.unmapped);
}

#[test]
fn wide_guard_stops_a_spread_move_for_each_pokemon() {
    // battler's Surf / Rock Slide on our side: one `activate` per Pokémon covered
    let mut t = doubles();
    t.translate(
        &lines(&["move|mon:Bronzong,me,1|name:Wide Guard", "singleturn|mon:Bronzong,me,1|move:Wide Guard"]),
        true,
    );
    let out = t.translate(
        &lines(&[
            "move|mon:Snorlax,foe,1|name:Rock Slide|spread:Bronzong,me,1;Hitmontop,me,2",
            "activate|mon:Bronzong,me,1|move:Wide Guard",
            "activate|mon:Hitmontop,me,2|move:Wide Guard",
        ]),
        true,
    );
    let said: Vec<&Command> = out.commands.iter().filter(|c| c.0 == SET_MESSAGE).collect();
    assert_eq!(said, vec![&c(SET_MESSAGE, &[797, BRONZONG]), &c(SET_MESSAGE, &[797, HITMONTOP])]);
    assert!(!out.commands.iter().any(|c| c.0 == SUBTRACT_HP));
    assert!(out.unmapped.is_empty(), "{:?}", out.unmapped);
}
