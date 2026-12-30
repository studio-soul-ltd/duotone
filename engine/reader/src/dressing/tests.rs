//! The dressing room's rules, on made-up bodies: a hat (prop 0) goes on the head, a flower (1) on an
//! ear or the body, a sword (2) in a hand, a belt (3) round the waist.

use super::*;
use crate::bytes::{put16, put32};
use crate::wardrobe::{BYTES, OUTFITS, find, give, looks, owned, put, shown};
use duo_engine::party::PartyMon;

const HAT: u8 = 0;
const FLOWER: u8 = 1;
const SWORD: u8 = 2;
const BELT: u8 = 3;
const EAR_RIGHT: usize = 0;
const EAR_LEFT: usize = 1;
const HEAD: usize = 2;
const BODY: usize = 4;
const HAND_RIGHT: usize = 6;

/// Everything but the waist.
const FITS: [Slots; 4] = [1 << HEAD, 1 << EAR_RIGHT | 1 << EAR_LEFT | 1 << BODY, 3 << HAND_RIGHT, 0];
/// The Mega has no hands.
const MEGA_FITS: [Slots; 4] = [FITS[0], FITS[1], 0, 0];
/// What it evolves into has neither ears, body nor hands, but a waist.
const EVOLVED_FITS: [Slots; 4] = [FITS[0], 0, 0, 1 << 5];

const RIOLU: Sprite = Sprite { species: 447, form: 0 };
const LUCARIO: Sprite = Sprite { species: 448, form: 0 };
const MEGA: Sprite = Sprite { species: 448, form: 1 };

fn owner(pid: u32) -> Owner {
    Owner::new(pid, 0xBEEF_1234, 448)
}

/// How many of a prop are worn.
fn worn(w: &Wardrobe, prop: u8) -> u16 {
    wardrobe::worn(w, None)[usize::from(prop)]
}

fn prop_line(w: &Wardrobe, body: &Body, prop: u8) -> PropLine {
    Shelf::new(w, body).line(prop)
}

/// One change in a visit of its own.
fn change(w: &mut Wardrobe, body: &Body, change: Change) -> Result<(), No> {
    Visit::new(body.owner).change(w, body, change)
}

fn body(pid: u32, sprite: Sprite) -> Body<'static> {
    Body { owner: owner(pid), now: sprite, sprite, egg: false, fits: &FITS }
}

fn as_mega(pid: u32) -> Body<'static> {
    Body { sprite: MEGA, fits: &MEGA_FITS, ..body(pid, LUCARIO) }
}

/// A wardrobe with two of each prop.
fn stocked() -> Wardrobe {
    let mut w = [0; BYTES];
    for prop in [HAT, FLOWER, SWORD, BELT] {
        give(&mut w, prop, 2);
    }
    w
}

fn on(prop: u8) -> Change {
    Change::PutOn { prop, slot: None }
}

fn hat_to(x: i32, y: i32) -> Change {
    Change::Move { slot: HEAD, view: View::Front, x, y }
}

/// The props it wears in that form, by slot.
fn wears(w: &Wardrobe, body: &Body) -> Vec<(usize, u8)> {
    let outfit = view(w, body).outfit;
    outfit.worn.iter().enumerate().filter_map(|(slot, w)| Some((slot, w.as_ref()?.prop))).collect()
}

#[test]
fn a_prop_goes_on_at_its_starting_spot_moves_tilts_hides_and_comes_off() {
    let (mut w, mut visit, me) = (stocked(), Visit::new(owner(1)), body(1, LUCARIO));
    visit.change(&mut w, &me, on(HAT)).unwrap();
    let hat = |w: &Wardrobe| view(w, &me).outfit.worn[HEAD].unwrap();
    assert_eq!(hat(&w), Worn { prop: HAT, front: Place::default(), back: Place::default() });
    visit.change(&mut w, &me, hat_to(4, -7)).unwrap();
    visit.change(&mut w, &me, Change::Tilt { slot: HEAD, view: View::Back, steps: -2 }).unwrap();
    visit.change(&mut w, &me, Change::Hide { slot: HEAD, view: View::Back, hidden: true }).unwrap();
    let (front, back) = (hat(&w).front, hat(&w).back);
    assert_eq!(front, Place { x: 4, y: -7, ..Place::default() }, "each side has its own place");
    assert_eq!(back, Place { tilt: -2, hidden: true, ..Place::default() });
    visit.change(&mut w, &me, hat_to(1000, -1000)).unwrap();
    visit.change(&mut w, &me, Change::Tilt { slot: HEAD, view: View::Front, steps: 9 }).unwrap();
    let edge = Place { x: FURTHEST, y: -FURTHEST, tilt: MOST_TILT, hidden: false };
    assert_eq!(hat(&w).front, edge, "it stops at the furthest");
    visit.change(&mut w, &me, Change::TakeOff { slot: HEAD }).unwrap();
    assert_eq!(looks(&w).count(), 0);
    for change in [Change::TakeOff { slot: HEAD }, hat_to(1, 1), Change::TakeOff { slot: SLOTS }] {
        assert_eq!(visit.change(&mut w, &me, change), Err(No::NothingThere));
    }
}

#[test]
fn a_prop_only_goes_where_it_fits() {
    let (mut w, mut visit, me) = (stocked(), Visit::new(owner(1)), body(1, LUCARIO));
    let into = |prop, slot| Change::PutOn { prop, slot: Some(slot) };
    for (change, why) in [
        (into(HAT, BODY), No::NoPlace),
        (into(HAT, SLOTS), No::NoPlace),
        (on(BELT), No::NoPlace),
        (on(9), No::NotOwned),
    ] {
        assert_eq!(visit.change(&mut w, &me, change), Err(why));
    }
    assert_eq!((looks(&w).count(), visit.can_undo()), (0, false), "nothing was changed");
    assert_eq!(prop_line(&w, &me, BELT).no, Some(No::NoPlace));
    visit.change(&mut w, &me, into(FLOWER, BODY)).unwrap();
    assert_eq!(wears(&w, &me), [(BODY, FLOWER)]);
}

#[test]
fn one_prop_a_place_and_the_next_one_finds_the_next_place() {
    let (mut w, mut visit, me) = (stocked(), Visit::new(owner(1)), body(1, LUCARIO));
    give(&mut w, 4, 1);
    let fits = [FITS[0], FITS[1], FITS[2], 0, FITS[0]]; // (prop 4: another hat)
    let me = Body { fits: &fits, ..me };
    visit.change(&mut w, &me, on(FLOWER)).unwrap();
    visit.change(&mut w, &me, on(FLOWER)).unwrap();
    assert_eq!(wears(&w, &me), [(EAR_RIGHT, FLOWER), (EAR_LEFT, FLOWER)]);
    visit.change(&mut w, &me, on(HAT)).unwrap();
    visit.change(&mut w, &me, on(4)).unwrap();
    assert_eq!(wears(&w, &me)[2], (HEAD, 4), "the hat that was there went back");
    assert_eq!(prop_line(&w, &me, HAT).spare, 2);
}

#[test]
fn worn_props_are_not_free_for_another() {
    let mut w = stocked();
    for pid in [1, 2] {
        change(&mut w, &body(pid, LUCARIO), on(HAT)).unwrap();
    }
    let third = body(3, LUCARIO);
    let line = prop_line(&w, &third, HAT);
    assert_eq!((line.owned, line.spare, line.worn, line.no), (2, 0, 0, Some(No::AllWorn)));
    assert_eq!(change(&mut w, &third, on(HAT)), Err(No::AllWorn));
    let first = body(1, LUCARIO);
    assert_eq!(prop_line(&w, &first, HAT).worn, 1 << HEAD);
    assert_eq!(change(&mut w, &first, on(HAT)), Ok(()), "there already");
    change(&mut w, &first, Change::TakeOff { slot: HEAD }).unwrap();
    change(&mut w, &third, on(HAT)).unwrap();
}

#[test]
fn what_the_room_says_when_it_cannot_be_used() {
    let me = body(99, LUCARIO);
    assert!(view(&[0; BYTES], &me).owns_nothing);
    let mut w = stocked();
    let egg = Body { egg: true, ..me };
    assert_eq!(view(&w, &egg).closed, Some(No::Egg));
    assert_eq!(change(&mut w, &egg, on(HAT)), Err(No::Egg));

    give(&mut w, HAT, 99);
    for pid in 0..OUTFITS as u32 {
        assert_eq!(view(&w, &me).closed, None);
        change(&mut w, &body(pid, LUCARIO), on(HAT)).unwrap();
    }
    assert_eq!(view(&w, &me).closed, Some(No::Full));
    assert_eq!(change(&mut w, &me, on(HAT)), Err(No::Full));
    let first = body(0, LUCARIO);
    assert_eq!(view(&w, &first).closed, None, "a dressed one can still be changed");
    change(&mut w, &first, on(FLOWER)).unwrap();
    assert_eq!(view(&w, &as_mega(0)).closed, Some(No::Full), "but gets no second look");
    assert_eq!(view(&w, &me).places, FITS[0] | FITS[1] | FITS[2]);
}

#[test]
fn undo_takes_back_one_change_after_the_other_and_says_on_which_form() {
    let (mut w, mut visit, me) = (stocked(), Visit::new(owner(1)), body(1, LUCARIO));
    let mut states = vec![];
    for (who, change) in [
        (&me, on(HAT)),
        (&me, Change::Tilt { slot: HEAD, view: View::Front, steps: 1 }),
        (&me, on(SWORD)),
        (&as_mega(1), on(FLOWER)),
        (&me, Change::TakeOff { slot: HEAD }),
        (&as_mega(1), Change::LikeEveryday),
    ] {
        states.push((w, who.sprite.form));
        visit.change(&mut w, who, change).unwrap();
    }
    for (before, form) in states.iter().rev() {
        assert_eq!(visit.undo(&mut w), Some(*form));
        // (an entry may lie in another of the 64 places)
        let all = |w: &Wardrobe| {
            let mut all: Vec<_> = looks(w).map(|look| format!("{look:?}")).collect();
            all.sort();
            all
        };
        assert_eq!(all(&w), all(before));
    }
    assert_eq!((visit.can_undo(), visit.undo(&mut w)), (false, None));
    assert_eq!(visit.change(&mut w, &body(2, LUCARIO), on(HAT)), Err(No::OutOfRange), "not its visit");
}

#[test]
fn a_drag_is_one_change_until_it_is_let_go() {
    let (mut w, mut visit, me) = (stocked(), Visit::new(owner(1)), body(1, LUCARIO));
    let x = |w: &Wardrobe| view(w, &me).outfit.worn[HEAD].map(|hat| hat.front.x);
    visit.change(&mut w, &me, on(HAT)).unwrap();
    for x in 1..=5 {
        visit.change(&mut w, &me, hat_to(x, 0)).unwrap();
    }
    visit.let_go();
    for x in 6..=9 {
        visit.change(&mut w, &me, hat_to(x, 0)).unwrap();
    }
    assert_eq!(x(&w), Some(9));
    visit.undo(&mut w);
    assert_eq!(x(&w), Some(5));
    visit.undo(&mut w);
    assert_eq!(x(&w), Some(0));
    visit.undo(&mut w);
    assert_eq!(x(&w), None);
}

#[test]
fn a_prop_moves_over_in_one_change_and_trades_places() {
    let (mut w, mut visit, me) = (stocked(), Visit::new(owner(1)), body(1, LUCARIO));
    visit.change(&mut w, &me, Change::PutOn { prop: FLOWER, slot: Some(EAR_LEFT) }).unwrap();
    visit.change(&mut w, &me, Change::Tilt { slot: EAR_LEFT, view: View::Back, steps: 2 }).unwrap();
    let before = view(&w, &me).outfit;
    let over = Change::MoveOver { from: EAR_LEFT, to: EAR_RIGHT };
    visit.change(&mut w, &me, over).unwrap();
    assert_eq!(wears(&w, &me), [(EAR_RIGHT, FLOWER)]);
    assert_eq!(view(&w, &me).outfit.worn[EAR_RIGHT].unwrap().back, Place::default());
    visit.undo(&mut w);
    assert_eq!(view(&w, &me).outfit, before, "one Undo: on the first ear again, as it lay");

    // another prop there: it comes to this one, or off where it has no place
    visit.change(&mut w, &me, Change::PutOn { prop: SWORD, slot: Some(HAND_RIGHT) }).unwrap();
    visit.change(&mut w, &me, Change::MoveOver { from: EAR_LEFT, to: BODY }).unwrap();
    visit.change(&mut w, &me, Change::PutOn { prop: FLOWER, slot: Some(EAR_LEFT) }).unwrap();
    assert_eq!(visit.change(&mut w, &me, Change::MoveOver { from: HAND_RIGHT, to: HEAD }), Err(No::NoPlace));
    assert_eq!(visit.change(&mut w, &me, over), Ok(()));
    assert_eq!(wears(&w, &me), [(EAR_RIGHT, FLOWER), (BODY, FLOWER), (HAND_RIGHT, SWORD)]);

    // nothing there, no such place, and one on each: nothing changes, and there is nothing to undo
    let (as_it_was, mut fresh) = (w, Visit::new(owner(1)));
    assert_eq!(fresh.change(&mut w, &me, over), Err(No::NothingThere));
    assert_eq!(fresh.change(&mut w, &me, Change::MoveOver { from: BODY, to: SLOTS }), Err(No::NoPlace));
    assert_eq!(fresh.change(&mut w, &me, Change::MoveOver { from: BODY, to: EAR_RIGHT }), Ok(()));
    assert_eq!((w, fresh.can_undo()), (as_it_was, false));
}

#[test]
fn undo_never_puts_on_more_than_the_player_owns() {
    let (mut w, mut visit) = (stocked(), Visit::new(owner(1)));
    visit.change(&mut w, &body(1, LUCARIO), on(HAT)).unwrap();
    visit.change(&mut w, &body(1, LUCARIO), Change::TakeOff { slot: HEAD }).unwrap();
    // from elsewhere: two others get both hats
    for pid in [2, 3] {
        change(&mut w, &body(pid, LUCARIO), on(HAT)).unwrap();
    }
    let before = w;
    assert_eq!((visit.undo(&mut w), visit.can_undo()), (None, false));
    assert_eq!(w, before);
}

#[test]
fn a_mega_shows_what_fits_until_it_gets_a_look_of_its_own() {
    let (mut w, mut visit) = (stocked(), Visit::new(owner(1)));
    let (me, mega) = (body(1, LUCARIO), as_mega(1));
    for change in [on(HAT), hat_to(5, 5), on(SWORD)] {
        visit.change(&mut w, &me, change).unwrap();
    }
    let shows = view(&w, &mega);
    assert_eq!((shows.own_look, shows.unseen), (false, 1 << HAND_RIGHT), "the sword is only hidden");
    assert_eq!(shows.outfit.worn[HEAD].unwrap().front, Place::default(), "at its starting spot");

    visit.change(&mut w, &mega, on(FLOWER)).unwrap();
    assert!(view(&w, &mega).own_look);
    assert_eq!(wears(&w, &mega), [(EAR_RIGHT, FLOWER), (HEAD, HAT)], "without the sword it can't hold");
    assert_eq!(wears(&w, &me), [(HEAD, HAT), (HAND_RIGHT, SWORD)]);
    assert_eq!(view(&w, &me).outfit.worn[HEAD].unwrap().front.x, 5, "the everyday look is as it was");
    assert_eq!((worn(&w, HAT), worn(&w, FLOWER)), (1, 1), "one hat, though both looks have it");

    visit.change(&mut w, &mega, Change::LikeEveryday).unwrap();
    assert_eq!(wears(&w, &mega), wears(&w, &me));
    assert_eq!(visit.change(&mut w, &mega, Change::LikeEveryday), Err(No::NothingThere));
    assert_eq!(worn(&w, FLOWER), 0);
}

#[test]
fn a_mega_can_take_everything_off() {
    let (mut w, mut visit) = (stocked(), Visit::new(owner(1)));
    let (me, mega) = (body(1, LUCARIO), as_mega(1));
    visit.change(&mut w, &me, on(HAT)).unwrap();
    visit.change(&mut w, &mega, Change::TakeOff { slot: HEAD }).unwrap();
    assert_eq!((wears(&w, &mega), wears(&w, &me)), (vec![], vec![(HEAD, HAT)]));
    visit.change(&mut w, &me, Change::TakeOff { slot: HEAD }).unwrap();
    assert_eq!(looks(&w).count(), 0, "a bare look beside a bare Pokémon keeps no entry");
}

#[test]
fn only_a_form_of_its_own_species_can_be_dressed() {
    let mut w = stocked();
    let other = Body { sprite: Sprite { species: 3, form: 1 }, ..body(1, LUCARIO) };
    assert_eq!(change(&mut w, &other, on(HAT)), Err(No::OutOfRange));
}

#[test]
fn evolving_puts_props_on_their_starting_spots_and_gives_back_what_has_no_place() {
    let (mut w, mut visit, riolu) = (stocked(), Visit::new(owner(1)), body(1, RIOLU));
    let hidden = Change::Hide { slot: HEAD, view: View::Back, hidden: true };
    for change in [on(HAT), hat_to(5, 5), hidden, on(FLOWER), on(SWORD)] {
        visit.change(&mut w, &riolu, change).unwrap();
    }
    assert_eq!(evolved(&mut w, &[riolu]), 0, "not yet");
    let lucario = Body { fits: &EVOLVED_FITS, ..body(1, LUCARIO) };
    assert_eq!(evolved(&mut w, &[body(2, RIOLU), lucario]), 1);
    let now = find(&w, owner(1), Look::Everyday).unwrap();
    assert_eq!(now.sprite, LUCARIO);
    assert_eq!(wears(&w, &lucario), [(HEAD, HAT)]);
    let hat = now.worn[HEAD].unwrap();
    assert_eq!((hat.front, hat.back), (Place::default(), Place { hidden: true, ..Place::default() }));
    assert_eq!((worn(&w, FLOWER), worn(&w, SWORD)), (0, 0));
    assert_eq!((owned(&w, FLOWER), owned(&w, SWORD)), (2, 2));
    assert_eq!(evolved(&mut w, &[lucario]), 0, "once");
}

#[test]
fn another_form_is_not_an_evolution() {
    let (mut w, mut visit) = (stocked(), Visit::new(owner(1)));
    visit.change(&mut w, &body(1, LUCARIO), on(SWORD)).unwrap();
    let before = w;
    let changed = Body { now: MEGA, ..as_mega(1) };
    assert_eq!(evolved(&mut w, &[changed]), 0);
    assert_eq!(w, before);
}

#[test]
fn an_evolution_ends_the_old_megas_look_and_a_copy_keeps_the_outfit() {
    let (mut w, mut visit) = (stocked(), Visit::new(owner(1)));
    visit.change(&mut w, &body(1, LUCARIO), on(HAT)).unwrap();
    visit.change(&mut w, &as_mega(1), on(FLOWER)).unwrap();
    let next = Sprite { species: 500, form: 0 };
    // (two copies of it, one evolved: the other is still what was dressed)
    assert_eq!(evolved(&mut w, &[body(1, next), body(1, LUCARIO)]), 0);
    assert_eq!(evolved(&mut w, &[body(1, next)]), 1);
    assert_eq!(shown(&w, owner(1), next).unwrap().sprite, next);
    assert_eq!((looks(&w).count(), worn(&w, FLOWER)), (1, 0));
}

const NINJASK: Sprite = Sprite { species: 291, form: 0 };
const SHEDINJA: Sprite = Sprite { species: 292, form: 0 };

fn of_nincadas(sprite: Sprite) -> Body<'static> {
    Body { owner: Owner::new(1, 0xBEEF_1234, sprite.species), ..body(1, sprite) }
}

#[test]
fn shedinja_never_takes_the_outfit_that_ninjask_wears() {
    let (mut w, nincada) = (stocked(), of_nincadas(Sprite { species: 290, form: 0 }));
    for what in [on(HAT), on(SWORD)] {
        change(&mut w, &nincada, what).unwrap();
    }
    let (ninjask, shell) = (of_nincadas(NINJASK), Body { fits: &EVOLVED_FITS, ..of_nincadas(SHEDINJA) });
    assert_eq!(evolved(&mut w, &[shell, ninjask]), 1, "whichever comes first in the party");
    change(&mut w, &ninjask, hat_to(5, 5)).unwrap();
    let before = w;
    assert_eq!(evolved(&mut w, &[shell]), 0, "Ninjask is in a box");
    assert_eq!((w, wears(&w, &shell)), (before, vec![]));
    change(&mut w, &shell, on(HAT)).unwrap();
    assert_eq!((worn(&w, HAT), view(&w, &ninjask).outfit.worn[HEAD].unwrap().front.x), (2, 5));

    // only the shell is left of the two
    let mon = PartyMon { species: SHEDINJA.species, ..PartyMon::default() };
    let mut save = save_with(&[1], &[]);
    let at = SaveInRam::PARTY as usize + PARTY_HEADER as usize;
    save[at..at + PARTY_SIZE].copy_from_slice(&record_of(1, &mon));
    assert_eq!(give_back(&mut w, &save, &[]), Some(1));
    assert_eq!((wears(&w, &ninjask), wears(&w, &shell)), (vec![], vec![(HEAD, HAT)]));
}

const HEAT: Sprite = Sprite { species: 479, form: 1 };
const WASH: Sprite = Sprite { species: 479, form: 2 };

#[test]
fn every_form_keeps_the_places_the_player_gave_it() {
    let mut w = stocked();
    let (heat, wash) = (body(1, HEAT), body(1, WASH));
    let hat_back = Change::Move { slot: HEAD, view: View::Back, x: -3, y: 2 };
    for what in [on(HAT), hat_to(5, 5), hat_back] {
        change(&mut w, &heat, what).unwrap();
    }
    let as_heat = view(&w, &heat).outfit;
    assert_eq!(wears(&w, &wash), [(HEAD, HAT)], "the same clothes, on their starting spots");
    assert_eq!(evolved(&mut w, &[wash]), 0);
    change(&mut w, &wash, hat_to(1, 1)).unwrap();
    let as_wash = view(&w, &wash);
    assert_eq!((as_wash.own_look, as_wash.outfit.worn[HEAD].unwrap().front.x), (true, 1));
    assert_eq!(view(&w, &heat).outfit, as_heat, "and back: both sides as they were");
    change(&mut w, &heat, hat_to(6, 6)).unwrap();
    assert_eq!(view(&w, &wash).outfit, as_wash.outfit, "and back again");
    assert_eq!(worn(&w, HAT), 1);
}

#[test]
fn a_prop_that_shows_nowhere_on_the_mega_can_be_put_on_and_is_not_in_the_way() {
    let mut w = [0; BYTES];
    give(&mut w, SWORD, 1);
    let me = body(1, LUCARIO);
    change(&mut w, &me, on(SWORD)).unwrap();
    let left_only: [Slots; 3] = [0, 0, 1 << (HAND_RIGHT + 1)];
    let mega = Body { fits: &left_only, ..as_mega(1) };
    assert_eq!(view(&w, &mega).unseen, 1 << HAND_RIGHT);
    let line = prop_line(&w, &mega, SWORD);
    assert_eq!((line.no, line.spare, line.worn), (None, 1, 0));
    change(&mut w, &mega, on(SWORD)).unwrap();
    assert_eq!(wears(&w, &mega), [(HAND_RIGHT + 1, SWORD)]);
    assert_eq!((wears(&w, &me), worn(&w, SWORD)), (vec![(HAND_RIGHT, SWORD)], 1));
}

/// Not a check of the rules: how long a full wardrobe takes (`cargo test --release -- --ignored
/// --nocapture how_long`). A frame has 16.7 ms.
#[test]
#[ignore]
fn how_long_a_full_wardrobe_takes() {
    for dressed in [10, 30, 64] {
        let mut w = stocked();
        give(&mut w, HAT, 99);
        for pid in 1..=dressed {
            change(&mut w, &body(pid, LUCARIO), on(HAT)).unwrap();
        }
        let me = body(1, LUCARIO);
        let best = |what: &mut dyn FnMut()| {
            let once = |_| {
                let from = std::time::Instant::now();
                what();
                from.elapsed()
            };
            (0..20).map(once).min().unwrap()
        };
        let shelf = best(&mut || {
            let shelf = Shelf::new(&w, &me);
            assert!((0..128).map(|prop| shelf.line(prop)).filter(|line| line.owned > 0).count() > 0);
        });
        let mut visit = Visit::new(me.owner);
        for x in 1..=20 {
            visit.change(&mut w, &me, hat_to(x, 0)).unwrap();
            visit.let_go();
        }
        let undo = best(&mut || assert!(visit.undo(&mut w).is_some()));
        println!("{dressed} dressed: the shelf {shelf:?}, one Undo {undo:?}");
    }
}

const PLANT: Sprite = Sprite { species: 412, form: 0 };
const SANDY: Sprite = Sprite { species: 412, form: 1 };
const WORMADAM_SANDY: Sprite = Sprite { species: 413, form: 1 };
const MOTHIM: Sprite = Sprite { species: 414, form: 0 };

#[test]
fn a_pokemon_evolves_in_the_look_it_shows() {
    let (plant, sandy, wormadam) = (body(1, PLANT), body(1, SANDY), body(1, WORMADAM_SANDY));
    let mut both = stocked();
    change(&mut both, &plant, on(HAT)).unwrap();
    change(&mut both, &sandy, on(FLOWER)).unwrap();

    let mut w = both;
    assert_eq!(evolved(&mut w, &[wormadam]), 1);
    assert_eq!(wears(&w, &wormadam), wears(&both, &sandy));
    assert_eq!((worn(&w, HAT), worn(&w, FLOWER), looks(&w).count()), (1, 1, 1));
    assert_eq!(evolved(&mut w, &[wormadam]), 0, "once");

    let mut w = both;
    assert_eq!(evolved(&mut w, &[body(1, Sprite { form: 0, ..WORMADAM_SANDY })]), 1);
    assert_eq!((worn(&w, HAT), worn(&w, FLOWER)), (1, 0), "as Plant: the hat alone");

    // dressed in its second form only; Mothim has one form, so no number says which it was
    change(&mut both, &plant, Change::TakeOff { slot: HEAD }).unwrap();
    let dressed = wears(&both, &sandy);
    assert!(!dressed.is_empty() && wears(&both, &plant).is_empty());
    for into in [wormadam, body(1, MOTHIM)] {
        let mut w = both;
        assert_eq!(evolved(&mut w, &[into]), 1);
        assert_eq!(wears(&w, &into), dressed);
        assert_eq!((worn(&w, HAT), worn(&w, FLOWER), looks(&w).count()), (1, 1, 1));
    }
}

/// A made-up main save in memory: `party` in the party, `boxed` in the first box.
fn save_with(party: &[u32], boxed: &[u32]) -> Vec<u8> {
    let mut save = vec![0u8; SaveInRam::BYTES];
    let at = SaveInRam::PARTY as usize;
    put32(&mut save, at, PARTY_CAPACITY);
    put32(&mut save, at + 4, party.len() as u32);
    for (k, &pid) in party.iter().enumerate() {
        let from = at + PARTY_HEADER as usize + PARTY_SIZE * k;
        save[from..from + PARTY_SIZE].copy_from_slice(&record(pid));
    }
    for (k, &pid) in boxed.iter().enumerate() {
        let from = SaveInRam::BOXES as usize + BOX_SIZE * k;
        save[from..from + BOX_SIZE].copy_from_slice(&record(pid)[..BOX_SIZE]);
    }
    save
}

fn record(pid: u32) -> [u8; PARTY_SIZE] {
    record_of(pid, &PartyMon { species: 448, ..PartyMon::default() })
}

fn record_of(pid: u32, mon: &PartyMon) -> [u8; PARTY_SIZE] {
    let mut bytes = PartyBytes::from_party_mon(pid, mon, 20);
    put16(&mut bytes.blocks[0], 4, 0x1234);
    put16(&mut bytes.blocks[0], 6, 0xBEEF);
    bytes.encode()
}

#[test]
fn the_props_of_pokemon_that_are_gone_come_back() {
    let mut w = stocked();
    give(&mut w, HAT, 9);
    for pid in 1..=6 {
        change(&mut w, &body(pid, LUCARIO), on(HAT)).unwrap();
    }
    change(&mut w, &as_mega(5), on(FLOWER)).unwrap();
    // 1 in the party, 2 in a box, 3 in the store, 4 somewhere else in the save; 5 and 6 are gone, though
    // the party still has 6's bytes past its count
    let mut save = save_with(&[1, 6], &[2]);
    put32(&mut save, SaveInRam::PARTY as usize + 4, 1);
    save[0x20D04..][..BOX_SIZE].copy_from_slice(&record(4)[..BOX_SIZE]);
    let store = record(3)[..BOX_SIZE].to_vec();
    assert_eq!(give_back(&mut w, &save, &store), Some(2));
    let left: Vec<u32> = looks(&w).map(|(o, _, _)| o.pid()).collect();
    assert_eq!(left, [1, 2, 3, 4]);
    assert_eq!((worn(&w, HAT), owned(&w, HAT), worn(&w, FLOWER)), (4, 11, 0));
}

#[test]
fn another_trainers_or_a_number_that_only_looks_like_it_is_not_the_pokemon() {
    let mut w = stocked();
    let stranger = Owner::new(1, 5, 448);
    let mut outfit = Outfit::bare(LUCARIO);
    outfit.worn[HEAD] = Some(Worn { prop: HAT, front: Place::default(), back: Place::default() });
    put(&mut w, stranger, Look::Everyday, &outfit).unwrap();
    let mut save = save_with(&[1], &[]);
    put32(&mut save, 0x24000, 1);
    assert_eq!(give_back(&mut w, &save, &[]), Some(1));
}

#[test]
fn bytes_that_are_no_save_change_nothing() {
    let mut w = stocked();
    change(&mut w, &body(1, LUCARIO), on(HAT)).unwrap();
    let before = w;
    let mut too_many = save_with(&[], &[]);
    put32(&mut too_many, SaveInRam::PARTY as usize + 4, 7);
    let mut half_open = save_with(&[2], &[]);
    half_open[SaveInRam::PARTY as usize + 8 + 0x20] ^= 1;
    for save in [vec![], vec![0; 0x26000], too_many, half_open, save_with(&[], &[])[..0x18F00].to_vec()] {
        assert_eq!(give_back(&mut w, &save, &[]), None);
    }
    assert_eq!(w, before);
}
