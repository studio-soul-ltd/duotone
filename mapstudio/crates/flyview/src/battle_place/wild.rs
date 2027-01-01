//! The Pokémon that live round a battle place (docs/BATTLE_PLACES.md "Far away"): in the trees, on
//! the meadows, on the lake and in the sky. Something to discover, so they are as small as they
//! would be from here: one pixel of theirs is one of the picture's.
//!
//! Their pictures are the ones that walk about in the game, from the player's own ROM. One that
//! this ROM has no picture of (the game alone has few; the fan-made ones come with the followers)
//! isn't there: nobody misses it.

use std::collections::{BTreeMap, HashMap};

use mapmodel::overworld::{self, OverworldSprite, OverworldTable};
use ndsfs::Rom;
use serde::Deserialize;

use super::branch;
use super::cel::{card, Cel, Stand};
use super::crowd::{Act, Actor, Crowd, Flight, Turns, Way};
use super::trees::Colours;
use super::{Light, Moment};
use crate::gl::ModelInstance;
use crate::season::Season;
use crate::vec3::{dot, norm, sub};

/// The game's list of which model walks for a species: rows of species, sex, form, model.
const WALKERS_NARC: &str = "a/2/0/8";
/// Where the battle's camera is at rest and what it looks at, and the size of a picture 1,080 high
/// that is one unit away: its points.
pub(super) const EYE: [f32; 3] = [5.7, 5.2, 17.3];
pub(super) const LOOKS_AT: [f32; 3] = [-1.0, 1.1, 0.0];
const POINTS: f32 = 1947.0;
/// Pixels of a swimming Pokémon that are under the water.
const UNDER_WATER: f32 = 4.0;
/// Seconds: how long one in a tree looks round.
const LOOK: f32 = 1.6;
/// What everyone's dice start from, times their number.
const DICE: u64 = 104_729;

/// Who lives round a place, as its file lists them.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Wild {
    #[serde(rename = "about")]
    _about: String,
    spots: BTreeMap<String, Spot>,
    /// Who is where, by [`Moment::cast`]: spot, species.
    casts: HashMap<String, BTreeMap<String, u16>>,
    flock: Flock,
}

/// Where somebody can be, and what they do there.
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Spot {
    /// On a branch that sticks out of a tree, to the right of it or to the left.
    Branch { at: [f32; 3], left: bool },
    /// To and fro on the ground, `seconds` one way.
    Meadow { from: [f32; 3], to: [f32; 3], seconds: f32 },
    /// The same in the water.
    Lake { from: [f32; 3], to: [f32; 3], seconds: f32 },
    /// Across the sky.
    Sky { from: [f32; 3], to: [f32; 3], seconds: f32 },
}

/// A flock that crosses the picture.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Flock {
    /// The walking model.
    model: u16,
    /// The leader's way.
    from: [f32; 3],
    to: [f32; 3],
    seconds: f32,
    /// How many times as big as the others: it is nearer.
    size: f32,
    /// Each one's place: behind the leader, above it.
    members: Vec<[f32; 2]>,
    /// The casts it isn't there with.
    not_with: Vec<String>,
}

/// Battle units one point of the picture covers at `p`.
fn point_at(p: [f32; 3]) -> f32 {
    dot(sub(p, EYE), norm(sub(LOOKS_AT, EYE))) / POINTS
}

/// The walking pictures of a ROM.
struct Walkers {
    table: OverworldTable,
    rows: Vec<u8>,
    files: Vec<Vec<u8>>,
}

impl Walkers {
    fn read<B: AsRef<[u8]>>(rom: &Rom<B>) -> Result<Walkers, String> {
        let files = |path: &str| Ok::<_, String>(rom.narc(path).map_err(|e| format!("{path}: {e}"))?.files);
        let first = |path: &str| files(path)?.into_iter().next().ok_or_else(|| format!("{path} is empty"));
        let table = OverworldTable::parse(&first(overworld::TABLE_NARC)?).map_err(|e| e.to_string())?;
        Ok(Walkers { table, rows: first(WALKERS_NARC)?, files: files(overworld::SPRITES_NARC)? })
    }

    /// The model that walks for a species in its plain form.
    fn model_of(&self, species: u16) -> Option<u16> {
        let rows = self.rows.as_chunks::<8>().0.iter();
        let mut rows = rows.map(|r| [0, 2, 4, 6].map(|k| u16::from_le_bytes([r[k], r[k + 1]])));
        rows.find(|[n, _, form, _]| *n == species && *form == 0).map(|[.., model]| model)
    }

    /// A model's pictures in the order the acts count on (`None`: the ROM has none).
    fn pictures(&self, model: u16) -> Result<Option<Vec<Cel>>, String> {
        let file = |i: u16| self.files.get(usize::from(i)).map(Vec::as_slice);
        let sprite = overworld::load_sprite(&self.table, model, file).map_err(|e| e.to_string())?;
        Ok(sprite.map(|s| in_order(&s)))
    }
}

/// Standing and stepping: to the front, the left, the right.
fn in_order(sprite: &OverworldSprite) -> Vec<Cel> {
    let [_, front, left, right] = [0, 1, 2, 3].map(|facing| sprite.walk_cycle(facing));
    let steps = [front, left, right].into_iter().flat_map(|cycle| [cycle[0], cycle[1]]);
    let cel = |(frame, mirrored)| {
        let t = sprite.frame_picture(frame, mirrored);
        Cel {
            width: t.width as usize,
            height: t.height as usize,
            rgba: t.rgba.as_chunks::<4>().0.iter().map(|p| if p[3] < 128 { [0; 4] } else { *p }).collect(),
        }
    };
    steps.map(cel).collect()
}

/// Everyone's cards, as they are made.
struct Settlers<'a> {
    light: &'a Light,
    crowd: &'a mut Crowd,
    models: &'a mut Vec<ModelInstance>,
}

impl Settlers<'_> {
    fn add(&mut self, pictures: &[Cel], stand: Stand, turns: Turns, act: Act) {
        let tinted: Vec<Cel> = pictures.iter().map(|c| c.tinted(self.light.mood)).collect();
        let (card, pictures) = card(&tinted, stand);
        let model = self.models.len();
        self.crowd.0.push(Actor { model, params: card.params, origin: stand.at, pictures, turns, act });
        self.models.push(card);
    }
}

/// The middle column of `pictures`, and the row under their feet.
fn footing(pictures: &[Cel]) -> [f32; 2] {
    let feet = pictures.iter().filter_map(Cel::bounds).map(|b| b[3]).max().unwrap_or(0);
    [pictures[0].width as f32 / 2.0, feet as f32]
}

impl Wild {
    /// Reads those who live here at `moment` from the ROM and adds them to the place's `models` and
    /// its `crowd`.
    pub(super) fn settle<B: AsRef<[u8]>>(
        &self,
        rom: &Rom<B>,
        moment: Moment,
        light: &Light,
        colours: &Colours,
        crowd: &mut Crowd,
        models: &mut Vec<ModelInstance>,
    ) -> Result<(), String> {
        let walkers = Walkers::read(rom)?;
        let mut settlers = Settlers { light, crowd, models };
        let cast = self.cast(moment)?;
        for (number, (name, species)) in cast.iter().enumerate() {
            let spot = self.spots.get(name).ok_or_else(|| format!("no spot {name}"))?;
            let Some(model) = walkers.model_of(*species) else { continue };
            let Some(pictures) = walkers.pictures(model)? else { continue };
            settlers.settle_at(*spot, pictures, (number as u64 + 1) * DICE, || {
                branch::paint(colours, moment.season == Season::Winter)
            });
        }
        if !self.flock.not_with.iter().any(|c| *c == moment.cast().name()) {
            if let Some(pictures) = walkers.pictures(self.flock.model)? {
                self.flock.settle(&pictures, &mut settlers);
            }
        }
        Ok(())
    }

    fn cast(&self, moment: Moment) -> Result<&BTreeMap<String, u16>, String> {
        let name = moment.cast().name();
        self.casts.get(name).ok_or_else(|| format!("no wild cast called {name}"))
    }
}

impl Settlers<'_> {
    fn settle_at(&mut self, spot: Spot, pictures: Vec<Cel>, dice: u64, branch: impl FnOnce() -> Cel) {
        let [middle, feet] = footing(&pictures);
        let stand = |at, feet, pixel| Stand { at, middle, feet, pixel, casts: false };
        match spot {
            Spot::Branch { at, left } => {
                let (pictures, [middle, feet]) = branch::seat(&branch(), &pictures, feet as usize, left);
                let turns = Turns::new(dice, LOOK, [1.0, 9.0], [4.0, 16.0]);
                let stand = Stand { at, middle, feet, pixel: point_at(at), casts: false };
                self.add(&pictures, stand, turns, Act::Sits);
            }
            Spot::Meadow { from, to, seconds } => {
                let turns = Turns::new(dice, seconds, [1.0, 10.0], [3.0, 14.0]);
                let act = Act::Walks(Way { from, to });
                self.add(&pictures, stand(from, feet, point_at(from)), turns, act);
            }
            Spot::Lake { from, to, seconds } => {
                let turns = Turns::new(dice, seconds, [0.5, 5.0], [1.0, 9.0]);
                let act = Act::Swims(Way { from, to });
                self.add(&pictures, stand(from, feet - UNDER_WATER, point_at(from)), turns, act);
            }
            Spot::Sky { from, to, seconds } => {
                let way = Way { from, to };
                let pixel = point_at([0, 1, 2].map(|k| (from[k] + to[k]) / 2.0));
                let turns = Turns::new(dice, seconds, [1.0, 20.0], [6.0, 40.0]);
                let phase = (dice % 7) as f32;
                let flight = Flight { way, behind: 0.0, above: 0.0, tail: 0.0, pixel, beat: 2.5, phase };
                self.add(&pictures, stand(from, feet, pixel), turns, Act::Flies(flight));
            }
        }
    }
}

impl Flock {
    fn settle(&self, pictures: &[Cel], settlers: &mut Settlers) {
        let way = Way { from: self.from, to: self.to };
        let pixel = self.size * point_at([0, 1, 2].map(|k| (way.from[k] + way.to[k]) / 2.0));
        let tail = self.members.iter().map(|m| m[0]).fold(0.0, f32::max);
        let [middle, feet] = footing(pictures);
        for (number, [behind, above]) in self.members.iter().enumerate() {
            let own = number as f32;
            // (the same dice for all of them: they fly together)
            let turns = Turns::new(DICE, self.seconds, [2.0, 12.0], [9.0, 40.0]);
            let act = Act::Flies(Flight {
                way,
                behind: *behind,
                above: *above,
                tail,
                pixel,
                beat: 3.6 + own * 0.23,
                phase: own * 1.7,
            });
            settlers.add(pictures, Stand { at: self.from, middle, feet, pixel, casts: false }, turns, act);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{is_bug, moments};
    use super::super::{file_of, PLACES};
    use super::*;

    #[test]
    fn at_every_moment_everyone_has_a_spot_and_belongs_there() {
        for (name, _) in PLACES {
            let wild = file_of(name).unwrap().wild;
            for moment in moments() {
                let cast = wild.cast(moment).unwrap();
                assert!(cast.keys().all(|s| wild.spots.contains_key(s)), "{name}, {moment:?}");
                assert!(!cast.values().any(|n| is_bug(*n)), "{name}, {moment:?}: a bug");
            }
            for cast in &wild.flock.not_with {
                assert!(wild.casts.contains_key(cast), "{name}: the flock isn't there with {cast}");
            }
        }
    }

    /// Those whose pictures the ROM has are there, the others are left out (the built game
    /// has them all, the game alone doesn't).
    #[test]
    #[ignore = "needs DUOTONE_ROM (a ROM's path), and --include-ignored"]
    fn everyone_comes_out_of_the_rom() {
        let path = std::env::var_os("DUOTONE_ROM").expect("DUOTONE_ROM: a ROM's path");
        let rom = Rom::open(std::path::Path::new(&path)).unwrap();
        let walkers = Walkers::read(&rom).unwrap();
        let ours = walkers.model_of(662).is_some(); // (Fletchinder: not in the game alone)
        for (name, _) in PLACES {
            let wild = file_of(name).unwrap().wild;
            for (cast, spots) in &wild.casts {
                for (spot, species) in spots {
                    let model = walkers.model_of(*species);
                    let pictures = model.and_then(|m| walkers.pictures(m).unwrap());
                    let Some(pictures) = pictures else {
                        assert!(!ours, "{name}, {cast}, {spot}: no picture of {species}");
                        continue;
                    };
                    assert_eq!(pictures.len(), 6);
                    assert!(pictures.iter().all(|p| p.bounds().is_some()), "{species}: an empty picture");
                }
            }
        }
    }

    #[test]
    fn a_pixel_is_a_point_of_the_picture() {
        let ahead = norm(sub(LOOKS_AT, EYE));
        let p = [0, 1, 2].map(|k| EYE[k] + ahead[k] * POINTS);
        assert!((point_at(p) - 1.0).abs() < 1e-3);
    }
}
