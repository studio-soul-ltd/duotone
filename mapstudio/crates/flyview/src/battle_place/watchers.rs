//! Who watches the battle (docs/BATTLE_PLACES.md "The watchers"): trainers and Pokémon at the
//! railing and on the benches, from the game's own battle pictures. Who comes depends on the
//! season, the hour and the weather.
//!
//! They stand about ([`super::idle`]). Now and then one of them, each at a moment of their own, goes
//! through its battle animation once: never on a loop, never together ([`super::crowd`]).
//!
//! A watcher is a card ([`super::cel`]) with every frame of the animation on it (the first: at
//! rest), painted beforehand in the light of the hour.

use std::collections::{BTreeMap, HashMap};

use ndsfs::Rom;
use serde::Deserialize;

use super::cel::{card, instance, Cel, Stand};
use super::crowd::{Act, Actor, Crowd, Turns, STEP};
use super::idle::{Idle, SWAY};
use super::umbrella::{self, Umbrella};
use super::{Light, Moment, Surface};
use crate::gl::{ModelInstance, ObjectParams};
use crate::model::{Mesh, Texture};
use crate::puppet::{self, Puppet, TICKS_PER_SECOND};

/// Battle units a pixel, of a trainer and of a Pokémon.
const TRAINER_PIXEL: f32 = 0.056;
const POKEMON_PIXEL: f32 = 0.0515;
/// Those right of here are on the right of the battle.
const MIDDLE: f32 = 1.0;
/// The game's pictures of Pokémon look to the left, but for these species'.
const LOOK_RIGHT: [u16; 1] = [509];
/// Seconds: the shortest performance (a shorter animation is done more than once), the rests
/// between two, and the first one's.
const SHORTEST: f32 = 1.2;
const REST: [f32; 2] = [5.0, 15.0];
const FIRST_REST: [f32; 2] = [1.0, 10.0];
/// Seconds one whose animation ends in another pose stays in it, and how much faster than it came
/// it goes back to the one at rest.
const HOLD: f32 = 1.2;
const BACK: usize = 2;
/// Pixels an animation may go below the feet at rest (a step forward). One that goes lower is a
/// flier's: it hovers, so high that its lowest picture touches the ground.
const STEP_DOWN: usize = 2;
/// How bright a watcher is next to the fighters, and how strongly the light catches its edges.
const DIM: f32 = 0.97;
const RIM: f32 = 0.42;

/// The watchers of a place, as its file lists them.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Watchers {
    #[serde(rename = "about")]
    _about: String,
    /// Where one can be: x, y, z.
    seats: HashMap<String, [f32; 3]>,
    /// Who is there every time.
    always: Cast,
    /// Who comes to see one trainer fight, by that trainer's picture.
    against: HashMap<u16, Cast>,
    /// Who else, by [`Moment::cast`].
    casts: HashMap<String, Cast>,
    umbrellas: Vec<Umbrella>,
}

/// Who sits where. (Rust note: a `BTreeMap` keeps its keys in order, a `HashMap` doesn't: with this
/// one a cast comes out the same every time.)
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cast {
    /// Seat: a trainer's picture.
    trainers: BTreeMap<String, u16>,
    /// Seat: a species.
    pokemon: BTreeMap<String, u16>,
}

/// An animation ready to be shown: its different pictures (the first: at rest), and which of them
/// each [`STEP`] shows.
struct Reel {
    cels: Vec<Cel>,
    steps: Vec<usize>,
    /// The columns and the rows the body fills at rest (first, end: an umbrella doesn't count).
    columns: [usize; 2],
    rows: [usize; 2],
}

impl Reel {
    /// The row that is level with the spot it stands on.
    fn ground(&self) -> usize {
        let feet = self.rows[1];
        let lowest = self.cels.iter().filter_map(Cel::bounds).map(|b| b[3]).max();
        lowest.filter(|low| *low > feet + STEP_DOWN).unwrap_or(feet)
    }

    fn of(puppet: &Puppet, umbrella: Option<&Umbrella>, turned: bool) -> Result<Reel, String> {
        let first = puppet.frame(0);
        let held = match umbrella {
            Some(u) => Some(u.held(&first, puppet.origin()).ok_or("no hand for the umbrella")?),
            None => None,
        };
        let (mut cels, mut steps) = (Vec::new(), Vec::new());
        for t in (0..puppet.loop_ticks()).step_by(STEP as usize) {
            let frame = puppet.frame(t);
            let cel = match &held {
                // (it ends where the hand is lost: one who holds an umbrella moves less)
                Some(held) => match held.paint(&frame, &puppet.colours) {
                    Some(cel) => cel,
                    None => break,
                },
                None => Cel::plain(&frame, &puppet.colours),
            };
            let number = cels.iter().position(|c| *c == cel).unwrap_or(cels.len());
            if number == cels.len() {
                cels.push(cel);
            }
            steps.push(number);
        }
        // (all cut alike: the same spot of each picture is the same spot of the place)
        let all = cels.iter().filter_map(Cel::bounds);
        let all = all.reduce(|a, b| [a[0].min(b[0]), a[1].min(b[1]), a[2].max(b[2]), a[3].max(b[3])]);
        let all = all.ok_or("an empty picture")?;
        let body = Cel::plain(&first, &puppet.colours).bounds().ok_or("an empty picture")?;
        let (side, above) = if held.is_some() { umbrella::MARGIN } else { (0, 0) };
        let [left, right] = [body[0], body[2]].map(|x| x + side - all[0] + 1);
        let width = all[2] - all[0] + 2;
        // (room to sway)
        let room = SWAY as usize;
        Ok(Reel {
            cels: cels.iter().map(|cel| cel.cut(all, turned).widened(room)).collect(),
            steps: and_back(steps),
            columns: if turned { [width - right, width - left] } else { [left, right] }.map(|x| x + room),
            rows: [body[1], body[3]].map(|y| y + above - all[1] + 1),
        })
    }
}

/// An animation's `steps`, ending as they began: many of the game's trainers strike a pose and stay
/// in it, here they hold it for a moment and come back the way they went.
fn and_back(mut steps: Vec<usize>) -> Vec<usize> {
    let Some(&last) = steps.last().filter(|last| **last != 0) else { return steps };
    let back: Vec<usize> = steps.iter().rev().step_by(BACK).copied().collect();
    let held = (HOLD * TICKS_PER_SECOND) as usize / STEP as usize;
    steps.extend(std::iter::repeat_n(last, held));
    steps.extend(back);
    steps
}

/// Which of the game's pictures a watcher is.
#[derive(Clone, Copy, Debug)]
enum Who {
    Trainer(u16),
    Pokemon(u16),
}

impl Who {
    /// Its picture has to be turned round at `x`: a Pokémon looks at the battle.
    fn turned(self, x: f32) -> bool {
        let on_the_right = x > MIDDLE;
        match self {
            Who::Trainer(_) => on_the_right,
            Who::Pokemon(n) => on_the_right == LOOK_RIGHT.contains(&n),
        }
    }
}

impl Watchers {
    /// Who is there at `moment` while the trainers with the pictures `fighting` do: none of those.
    fn cast(&self, moment: Moment, fighting: &[u16]) -> Result<Vec<(&str, Who)>, String> {
        let name = moment.cast().name();
        let tonight = self.casts.get(name).ok_or_else(|| format!("no cast called {name}"))?;
        let mut all = Vec::new();
        let theirs = fighting.iter().filter_map(|n| self.against.get(n));
        for cast in [&self.always, tonight].into_iter().chain(theirs) {
            all.extend(cast.trainers.iter().map(|(seat, n)| (seat.as_str(), Who::Trainer(*n))));
            all.extend(cast.pokemon.iter().map(|(seat, n)| (seat.as_str(), Who::Pokemon(*n))));
        }
        all.retain(|(_, who)| !matches!(who, Who::Trainer(n) if fighting.contains(n)));
        Ok(all)
    }

    /// Reads those who are there at `moment` from the ROM and adds them to the place's `models`.
    pub(super) fn seat<B: AsRef<[u8]>>(
        &self,
        rom: &Rom<B>,
        moment: Moment,
        fighting: &[u16],
        light: &Light,
        models: &mut Vec<ModelInstance>,
    ) -> Result<Crowd, String> {
        let (pokemon, trainers) = (puppet::archive(rom)?, puppet::trainer_archive(rom)?);
        let mut crowd = Crowd::default();
        let mut feet = Mesh::default();
        for (number, (seat, who)) in self.cast(moment, fighting)?.into_iter().enumerate() {
            let at = *self.seats.get(seat).ok_or_else(|| format!("no seat {seat}"))?;
            let (puppet, pixel, umbrella) = match who {
                Who::Pokemon(n) => (Puppet::read(&pokemon, n), POKEMON_PIXEL, None),
                Who::Trainer(n) => {
                    let falls = moment.weather.falls();
                    let own = self.umbrellas.iter().find(|u| falls && u.trainer == n);
                    (Puppet::read_trainer(&trainers, n), TRAINER_PIXEL, own)
                }
            };
            let turned = who.turned(at[0]);
            let reel = puppet
                .ok_or_else(|| "its animation doesn't read".to_owned())
                .and_then(|p| Reel::of(&p, umbrella, turned))
                .map_err(|e| format!("{who:?}: {e}"))?;
            let dice = (number as u64 + 1) * 7_919;
            let ground = reel.ground() as f32;
            let idle = Idle::new(dice, reel.rows[1] - reel.rows[0]);
            let mut cels = idle.pictures(&reel.cels[0], reel.rows);
            let steps = reel.steps.iter().map(|step| cels.len() + step).collect();
            cels.extend(reel.cels);
            let cels: Vec<Cel> = cels.iter().map(|c| lit(c, light, turned)).collect();
            let [left, right] = reel.columns.map(|x| x as f32);
            let stand = Stand { at, middle: (left + right) / 2.0, feet: ground, pixel, casts: true };
            let (card, pictures) = card(&cels, stand);
            shade(&mut feet, at, (right - left) * pixel / 2.0);
            let once = reel.steps.len() as f32 * STEP as f32 / TICKS_PER_SECOND;
            let lasts = once * (SHORTEST / once).ceil().max(1.0);
            crowd.0.push(Actor {
                model: models.len(),
                params: card.params,
                origin: at,
                pictures,
                turns: Turns::new(dice, lasts, FIRST_REST, REST),
                act: Act::Performs(steps, idle),
            });
            models.push(card);
        }
        models.push(soft_shadows(feet));
        Ok(crowd)
    }
}

/// In the hour's light: tinted, darker toward the feet, its edges caught by the light (from
/// where the picture itself has it: the left, the right if it is `turned`).
fn lit(cel: &Cel, light: &Light, turned: bool) -> Cel {
    let mut out = cel.clone();
    let toward = if turned { 1 } else { -1 };
    for i in (0..cel.rgba.len()).filter(|i| cel.rgba[*i][3] != 0) {
        let (x, y) = ((i % cel.width) as i32, (i / cel.width) as i32);
        let edge = if !cel.drawn(x + toward, y) {
            1.0
        } else if !cel.drawn(x, y - 1) {
            0.75
        } else if !cel.drawn(x - toward, y) {
            0.18
        } else {
            0.0
        };
        let shade = DIM * (1.04 - 0.16 * y as f32 / cel.height as f32);
        for k in 0..3 {
            let own = f32::from(cel.rgba[i][k]) * light.mood[k] * shade;
            out.rgba[i][k] = (own + 255.0 * light.rim[k] * edge * RIM) as u8;
        }
    }
    out
}

/// Adds the soft dark under one pair of feet.
fn shade(mesh: &mut Mesh, [x, y, z]: [f32; 3], half: f32) {
    let first = mesh.positions.len() as u32;
    for (right, near) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        mesh.positions.push([x + right * half, y + 0.03, z + near * half * 0.38]);
        mesh.uvs.push([(right + 1.0) / 2.0, (near + 1.0) / 2.0]);
        mesh.colors.push([1.0; 4]);
    }
    mesh.indices.extend([0, 1, 2, 0, 2, 3].map(|k| first + k));
}

fn soft_shadows(mesh: Mesh) -> ModelInstance {
    const SIZE: usize = 64;
    let soft = |i: usize| {
        let from_middle = |v: usize| (v as f32 + 0.5) / (SIZE as f32 / 2.0) - 1.0;
        let far = from_middle(i % SIZE).hypot(from_middle(i / SIZE)).min(1.0);
        let strength = if far < 0.6 { 1.0 - 0.4 * far / 0.6 } else { 0.6 * (1.0 - far) / 0.4 };
        [0x1a, 0x14, 0x40, (strength * 0.55 * 255.0) as u8]
    };
    let rgba = (0..SIZE * SIZE).flat_map(soft).collect();
    let texture = Texture { name: "soft shadow".into(), width: SIZE, height: SIZE, rgba };
    instance(mesh, texture, ObjectParams { effect: Surface::Decal as i32, ..ObjectParams::default() })
}

#[cfg(test)]
mod tests {
    use super::super::tests::{is_bug, moments};
    use super::super::Weather;
    use super::super::{file_of, PartOfDay, PLACES};
    use super::*;

    /// Youngster, Lass, School Kids, Preschoolers.
    const CHILDREN: [u16; 6] = [2, 3, 4, 5, 14, 15];
    const HUGH: u16 = 127;
    const BIANCA: u16 = 38;

    #[test]
    fn at_every_moment_everyone_has_a_seat_and_belongs_there() {
        for (name, _) in PLACES {
            let watchers = file_of(name).unwrap().watchers;
            for moment in moments() {
                let cast = watchers.cast(moment, &[HUGH]).unwrap();
                let mut seats: Vec<&str> = cast.iter().map(|c| c.0).collect();
                assert!(seats.iter().all(|s| watchers.seats.contains_key(*s)), "{name}, {moment:?}");
                seats.sort_unstable();
                seats.dedup();
                assert_eq!(seats.len(), cast.len(), "{name}, {moment:?}: two in one seat");
                let by_day = moment.part_of_day() == PartOfDay::Noon && moment.weather == Weather::Fair;
                for (seat, who) in cast {
                    match who {
                        Who::Trainer(n) => assert!(by_day || !CHILDREN.contains(&n), "{moment:?}: {seat}"),
                        Who::Pokemon(n) => assert!(!is_bug(n), "{moment:?}: {seat}"),
                    }
                }
            }
        }
    }

    #[test]
    fn who_fights_doesnt_watch_and_bianca_comes_only_for_hugh() {
        let watchers = file_of("overlook").unwrap().watchers;
        for moment in moments() {
            let trainers = |fighting: &[u16]| -> Vec<u16> {
                let cast = watchers.cast(moment, fighting).unwrap().into_iter();
                cast.filter_map(|(_, who)| if let Who::Trainer(n) = who { Some(n) } else { None }).collect()
            };
            assert!(trainers(&[HUGH]).contains(&BIANCA) && !trainers(&[HUGH]).contains(&HUGH), "{moment:?}");
            let later = trainers(&[]);
            assert!(!later.contains(&BIANCA) && !later.contains(&HUGH), "{moment:?}");
            for one in &later {
                assert!(!trainers(&[*one]).contains(one), "{moment:?}: {one} fights and watches");
            }
        }
    }

    #[test]
    fn a_pokemon_looks_at_the_battle() {
        let (psyduck, purrloin) = (Who::Pokemon(54), Who::Pokemon(509));
        assert!(psyduck.turned(-13.5) && !psyduck.turned(5.9), "its picture looks left");
        assert!(!purrloin.turned(-13.5) && purrloin.turned(5.9), "its picture looks right");
    }

    #[test]
    fn one_who_ends_in_a_pose_holds_it_and_comes_back() {
        assert_eq!(and_back(vec![0, 1, 2, 1, 0]), [0, 1, 2, 1, 0], "ends at rest: as it is");
        let steps = and_back(vec![0, 1, 2, 3, 4]);
        assert!(steps.starts_with(&[0, 1, 2, 3, 4, 4, 4]) && steps.ends_with(&[4, 4, 2, 0]), "{steps:?}");
    }

    #[test]
    fn a_flier_hovers_and_a_step_forward_doesnt_lift() {
        let reel = |lowest: i32| {
            let cel = |feet| {
                let mut cel = Cel::new(4, 40);
                cel.line([1, 1], [1, feet], [200, 0, 0]);
                cel
            };
            Reel { cels: vec![cel(9), cel(lowest)], steps: vec![0, 1], columns: [1, 2], rows: [1, 10] }
        };
        assert_eq!([9, 11, 34].map(|lowest| reel(lowest).ground()), [10, 10, 35]);
    }

    /// Everyone's pictures read, and the umbrellas find their hands (needs `DUOTONE_ROM`).
    #[test]
    fn everyone_comes_out_of_the_rom() {
        let Some(path) = std::env::var_os("DUOTONE_ROM") else { return };
        let rom = Rom::open(std::path::Path::new(&path)).unwrap();
        for (name, _) in PLACES {
            let watchers = file_of(name).unwrap().watchers;
            let casts: BTreeMap<&str, Moment> = moments().map(|m| (m.cast().name(), m)).collect();
            for moment in casts.into_values() {
                let mut models = Vec::new();
                let light = Light::of(moment).unwrap();
                let crowd = watchers.seat(&rom, moment, &[HUGH], &light, &mut models);
                let crowd = crowd.unwrap_or_else(|e| panic!("{name}, {moment:?}: {e}"));
                assert_eq!(models.len(), crowd.0.len() + 1);
                assert!(
                    crowd.0.iter().all(|a| matches!(&a.act, Act::Performs(steps, _) if steps.len() > 1)),
                    "{moment:?}: one never moves"
                );
            }
        }
    }
}
