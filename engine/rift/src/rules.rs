//! `src/rifts.json`: what a Rift can be made of. [`Rules::from_json`] refuses a file that could
//! give a broken Rift on some day, so the draw (`crate::draw`) never has to ask "and if there
//! aren't enough rooms?".

use std::collections::BTreeSet;
use std::sync::OnceLock;

use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::Value;

/// The file, compiled in (a phone can't read the repository).
const DATA: &str = include_str!("../../../src/rifts.json");

/// What the save's record has room for (docs/RIFTS_PLAN.md seam 3). A trainer's level is kept as one
/// bit: the lower or the higher of two.
pub(crate) const RECORD_ROOMS: u8 = 6;
pub(crate) const RECORD_TRAINERS: u8 = 10;
pub(crate) const RECORD_FINDS: u8 = 6;
pub(crate) const RECORD_WILD: u8 = 6;

/// The highest level a Pokémon can have.
pub(crate) const MAX_LEVEL: u8 = 100;

/// The most legendary bosses, and the most Star Pokémon: the save keeps one bit for each
/// ([`crate::Caught`]).
const MAX_CATCHABLE: usize = 64;

// Rust note: `#[derive(Deserialize)]` writes the code that fills a struct from JSON, field by
// field. `deny_unknown_fields` refuses one the struct doesn't have, so a misspelt "retired" or "flag"
// is an error and not a boss or a spot that quietly comes anyway.
/// The whole file, checked.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    pub levels: Levels,
    pub size: Size,
    pub team_size: Vec<TeamSize>,
    pub find_count: Vec<FindCount>,
    pub looks: Vec<Look>,
    pub rooms: Vec<RoomKind>,
    pub archetypes: Vec<Archetype>,
    pub spots: Vec<Spot>,
    pub finds: Vec<FindKind>,
    pub boss: Bosses,
}

/// What is added to the level cap (`[from, to]` where it is drawn).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Levels {
    pub foe: [u8; 2],
    pub wild: [u8; 2],
    pub boss: u8,
    /// A leader's Pokémon but their best.
    pub leader_rest: u8,
}

/// How big a Rift is (`[from, to]`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Size {
    /// With the rest room; the boss's isn't counted.
    pub rooms: [u8; 2],
    pub grass_rooms: [u8; 2],
    pub trainers: [u8; 2],
    pub wild_species: u8,
    pub leader_team: u8,
}

/// How many Pokémon a trainer has from a level cap on.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TeamSize {
    pub from_cap: u8,
    pub count: u8,
}

/// How many finds a Rift has (`[from, to]`) from a level cap on.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FindCount {
    pub from_cap: u8,
    pub count: [u8; 2],
}

/// What a whole Rift looks like (a cave, a forest): its rooms' drawings and the wild Pokémon that live there.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Look {
    pub id: u8,
    pub key: String,
    /// The file in `src/` with its rooms' drawings and its map (codebuild and areagen read it).
    pub drawings: String,
    pub wild: Vec<WildList>,
    #[serde(default)]
    pub retired: bool,
}

/// A room of the pool.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoomKind {
    pub id: u8,
    pub key: String,
    /// The [`Look`] it belongs to, by key.
    pub look: String,
    /// Places for trainers.
    pub trainers: u8,
    /// Places for finds.
    pub finds: u8,
    /// Wild Pokémon live here.
    pub grass: bool,
    /// The look's rest room: a house with a bed, nobody else. One a look, beside the way of every Rift ([`Rules::rest_of`]).
    #[serde(default)]
    pub rest: bool,
    #[serde(default)]
    pub retired: bool,
}

/// A team style all of a Rift's trainers share (`src/vgc/teams.json` `archetypes`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Archetype {
    pub id: u8,
    pub key: String,
    #[serde(default)]
    pub retired: bool,
}

/// A place in the world where a Rift may open.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spot {
    pub id: u8,
    pub key: String,
    pub name: String,
    /// The tear's tile: the zone, x and z as its events file counts them, and the ground's height there in
    /// sixteenths of a tile (tools/data/rift_tear.py puts it there). One spot a zone.
    pub zone: u16,
    pub x: u16,
    pub z: u16,
    #[serde(default)]
    pub height: i16,
    /// Open to a player with this many badges …
    pub badges: u8,
    /// … and, where one is named, with this story flag set.
    pub flag: Option<u16>,
    #[serde(default)]
    pub retired: bool,
}

/// The wild Pokémon from a level cap on.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WildList {
    pub from_cap: u8,
    pub species: Vec<WildKind>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WildKind {
    pub species: u16,
    pub name: String,
    pub weight: u32,
}

/// Something that may lie in a Rift, for caps from `from_cap` to `to_cap`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FindKind {
    pub item: u16,
    pub name: String,
    pub from_cap: u8,
    #[serde(default = "no_end")]
    pub to_cap: u8,
    pub weight: u32,
    pub count: u8,
    /// One more of it from each of these caps on.
    #[serde(default)]
    pub more_from: Vec<u8>,
}

impl Size {
    /// The rooms on the way: all but the rest room, which is beside it.
    pub(crate) fn rooms_on_the_way(&self) -> [u8; 2] {
        self.rooms.map(|rooms| rooms - 1)
    }
}

impl FindKind {
    /// How many lie there at a level cap.
    pub(crate) fn count_at(&self, cap: u8) -> u8 {
        self.count + self.more_from.iter().filter(|&&from| from <= cap).count() as u8
    }
}

fn no_end() -> u8 {
    MAX_LEVEL
}

/// The three pools a boss is drawn from.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bosses {
    pub weights: BossWeights,
    pub leaders: Vec<Leader>,
    pub legendaries: Vec<Catchable>,
    pub stars: Vec<Catchable>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BossWeights {
    pub leader: u32,
    pub legendary: u32,
    pub star: u32,
}

/// A Gym leader, in badge order (id 1 = the first badge).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Leader {
    pub id: u8,
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub retired: bool,
}

/// A boss that can be caught once: a legendary species, or a Star Pokémon's set.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catchable {
    pub id: u8,
    pub key: String,
    pub species: u16,
    pub name: String,
    /// Not before this level cap.
    pub from_cap: u8,
    /// A Star's affixes (`src/affixes.json` keys); none for a legendary (rolled as any wild one's).
    #[serde(default)]
    pub affixes: Vec<String>,
    #[serde(default)]
    pub retired: bool,
}

/// What every append-only list's entry has. The lists are checked and searched ([`by_id`]) through it.
// Rust note: a trait names what several types can do; `impl_entry!` below is a macro that writes the
// same three lines for each of them.
pub trait Entry {
    fn id(&self) -> u8;
    fn key(&self) -> &str;
    /// Never drawn again; still known, because a save may name it.
    fn retired(&self) -> bool;
}

macro_rules! impl_entry {
    ($($kind:ty),*) => {$(
        impl Entry for $kind {
            fn id(&self) -> u8 { self.id }
            fn key(&self) -> &str { &self.key }
            fn retired(&self) -> bool { self.retired }
        }
    )*};
}
impl_entry!(Look, RoomKind, Archetype, Spot, Leader, Catchable);

/// The entries still drawn.
pub(crate) fn in_use<T: Entry>(list: &[T]) -> impl Iterator<Item = &T> {
    list.iter().filter(|entry| !entry.retired())
}

/// The entry with this id, retired ones too (ids are 1, 2, 3 …: [`check_ids`]).
pub fn by_id<T: Entry>(list: &[T], id: u8) -> Option<&T> {
    list.get(usize::from(id).checked_sub(1)?)
}

/// The last band whose `from_cap` this cap reaches (bands start at 0: [`check_bands`]).
fn band<T>(bands: &[T], cap: u8, from_cap: impl Fn(&T) -> u8) -> &T {
    bands.iter().rev().find(|b| from_cap(b) <= cap).unwrap_or(&bands[0])
}

impl Rules {
    /// The rules the game ships with.
    pub fn built_in() -> &'static Rules {
        // Rust note: `OnceLock` is filled the first time someone asks, then shared for good.
        static RULES: OnceLock<Rules> = OnceLock::new();
        RULES.get_or_init(|| Rules::from_json(DATA).expect("src/rifts.json (the tests read it too)"))
    }

    /// Reads and checks a file.
    pub fn from_json(text: &str) -> Result<Rules> {
        let mut file = serde_json::from_str(text).context("rifts.json")?;
        drop_notes(&mut file);
        let rules: Rules = serde_json::from_value(file).context("rifts.json")?;
        rules.check()?;
        Ok(rules)
    }

    /// The rooms in use of a look, but its rest room: those a day draws from.
    pub(crate) fn rooms_of<'a>(&'a self, look: &'a Look) -> impl Iterator<Item = &'a RoomKind> {
        in_use(&self.rooms).filter(|room| room.look == look.key && !room.rest)
    }

    /// The rest room of a look: every Rift of that look has it.
    pub(crate) fn rest_of(&self, look: &Look) -> Option<&RoomKind> {
        in_use(&self.rooms).find(|room| room.look == look.key && room.rest)
    }

    /// How many Pokémon a trainer has at a level cap.
    pub(crate) fn team_size_at(&self, cap: u8) -> u8 {
        band(&self.team_size, cap, |b| b.from_cap).count
    }

    /// How many finds a Rift has at a level cap.
    pub(crate) fn find_count_at(&self, cap: u8) -> [u8; 2] {
        band(&self.find_count, cap, |b| b.from_cap).count
    }

    /// What may lie in a Rift at a level cap.
    pub(crate) fn finds_at(&self, cap: u8) -> Vec<&FindKind> {
        self.finds.iter().filter(|f| (f.from_cap..=f.to_cap).contains(&cap)).collect()
    }

    fn check(&self) -> Result<()> {
        check_ids("looks", &self.looks)?;
        check_ids("rooms", &self.rooms)?;
        check_ids("archetypes", &self.archetypes)?;
        check_ids("spots", &self.spots)?;
        check_ids("boss.leaders", &self.boss.leaders)?;
        check_ids("boss.legendaries", &self.boss.legendaries)?;
        check_ids("boss.stars", &self.boss.stars)?;
        ensure!(in_use(&self.looks).next().is_some(), "looks: none in use");
        for room in &self.rooms {
            let known = self.looks.iter().any(|look| look.key == room.look);
            ensure!(known, "rooms: {} has the look {:?}, which isn't one", room.key, room.look);
        }
        ensure!(in_use(&self.archetypes).next().is_some(), "archetypes: none in use");
        ensure!(self.boss.leaders.len() <= 8, "boss.leaders: more than the 8 badges");
        for (name, list) in [("legendaries", &self.boss.legendaries), ("stars", &self.boss.stars)] {
            ensure!(list.len() <= MAX_CATCHABLE, "boss.{name}: more than {MAX_CATCHABLE}");
        }
        let weights = &self.boss.weights;
        ensure!(
            [weights.leader, weights.legendary, weights.star].iter().any(|&w| w > 0),
            "boss.weights: all 0, so nobody would ever have a Rift"
        );
        self.check_size()?;
        self.check_bands()?;
        let levels = &self.levels;
        ensure!(levels.foe[0] <= levels.foe[1], "levels.foe: from above to");
        ensure!(levels.wild[0] <= levels.wild[1], "levels.wild: from above to");
        ensure!(levels.leader_rest <= levels.boss, "levels.leader_rest: above the leader's best");
        Ok(())
    }

    /// Every size a Rift can have must be possible with the rooms in use of each look, whichever are drawn.
    fn check_size(&self) -> Result<()> {
        let size = &self.size;
        for (name, [from, to]) in
            [("rooms", size.rooms), ("grass_rooms", size.grass_rooms), ("trainers", size.trainers)]
        {
            ensure!(from <= to, "size.{name}: from above to");
        }
        for FindCount { from_cap, count: [from, to] } in &self.find_count {
            ensure!(from <= to, "find_count from cap {from_cap}: from above to");
        }
        ensure!(
            size.rooms[0] >= 4,
            "size.rooms: 3 Rolls need 3 rooms to come in, and the rest room is one more"
        );
        let [fewest_rooms, most_rooms] = size.rooms_on_the_way();
        ensure!(size.leader_team >= 1, "size.leader_team: a leader without a Pokémon");
        ensure!(
            size.grass_rooms[1] <= fewest_rooms,
            "size.grass_rooms: more than the smallest Rift's rooms, one of which is the rest room"
        );
        let most_finds = self.find_count.iter().map(|b| b.count[1]).max().unwrap_or(0);
        for (name, most, room) in [
            ("size.rooms, on the way", most_rooms, RECORD_ROOMS),
            ("size.trainers", size.trainers[1], RECORD_TRAINERS),
            ("find_count", most_finds, RECORD_FINDS),
            ("size.wild_species", size.wild_species, RECORD_WILD),
            ("levels.foe: apart", self.levels.foe[1].saturating_sub(self.levels.foe[0]), 1),
        ] {
            ensure!(most <= room, "{name}: {most}, and the save keeps at most {room}");
        }
        for look in in_use(&self.looks) {
            let key = &look.key;
            self.check_rest(look)?;
            let grass = self.rooms_of(look).filter(|r| r.grass).count();
            let bare = self.rooms_of(look).count() - grass;
            ensure!(grass >= usize::from(size.grass_rooms[1]), "rooms: {key} has too few with grass");
            ensure!(
                bare >= usize::from(most_rooms - size.grass_rooms[0]),
                "rooms: {key} has too few without grass"
            );
            self.check_places(look, "size.trainers", size.trainers[1], |r| r.trainers)?;
            self.check_places(look, "find_count", most_finds, |r| r.finds)?;
        }
        Ok(())
    }

    /// A look has one rest room in use, and it is safe: nobody to fight, nothing wild. (No finds either: a find
    /// may lie in any room but this one.)
    fn check_rest(&self, look: &Look) -> Result<()> {
        let key = &look.key;
        let resting = in_use(&self.rooms).filter(|room| room.look == *key && room.rest).count();
        ensure!(resting == 1, "rooms: {key} has {resting} rest rooms, every look has one");
        let room = self.rest_of(look).with_context(|| format!("rooms: {key} has no rest room"))?;
        ensure!(
            room.trainers == 0 && room.finds == 0 && !room.grass,
            "rooms: {} is a rest room: no trainers, finds or grass",
            room.key
        );
        Ok(())
    }

    /// A look's smallest Rift, made of its rooms with the fewest places, still has `most` of them.
    fn check_places(
        &self,
        look: &Look,
        name: &str,
        most: u8,
        places: impl Fn(&RoomKind) -> u8,
    ) -> Result<()> {
        let mut each: Vec<u8> = self.rooms_of(look).map(places).collect();
        each.sort_unstable();
        let [rooms, _] = self.size.rooms_on_the_way();
        let fewest: u8 = each.iter().take(usize::from(rooms)).sum();
        ensure!(fewest >= most, "{name}: up to {most}, but {rooms} {} rooms may have {fewest}", look.key);
        Ok(())
    }

    fn check_bands(&self) -> Result<()> {
        check_bands("team_size", self.team_size.iter().map(|b| b.from_cap))?;
        check_bands("find_count", self.find_count.iter().map(|b| b.from_cap))?;
        ensure!(self.team_size.iter().all(|b| (1..=6).contains(&b.count)), "team_size: 1 to 6 Pokémon");
        for look in &self.looks {
            look.check_wild(self.size.wild_species)?;
        }
        ensure!(self.finds.iter().all(|f| f.count > 0 && f.weight > 0), "finds: a count or weight of 0");
        for cap in 1..=MAX_LEVEL {
            ensure!(!self.finds_at(cap).is_empty(), "finds: nothing at cap {cap}");
        }
        Ok(())
    }
}

impl Look {
    /// Its wild Pokémon at a level cap.
    pub(crate) fn wild_at(&self, cap: u8) -> &[WildKind] {
        &band(&self.wild, cap, |b| b.from_cap).species
    }

    /// `drawn`: how many species a Rift has.
    fn check_wild(&self, drawn: u8) -> Result<()> {
        let key = &self.key;
        check_bands(&format!("{key}'s wild"), self.wild.iter().map(|b| b.from_cap))?;
        for list in &self.wild {
            let cap = list.from_cap;
            let kinds: BTreeSet<u16> = list.species.iter().map(|s| s.species).collect();
            ensure!(kinds.len() == list.species.len(), "{key}'s wild from cap {cap}: a species twice");
            ensure!(kinds.len() >= usize::from(drawn), "{key}'s wild from cap {cap}: too few species");
            ensure!(
                list.species.iter().all(|s| (1..=255).contains(&s.weight)),
                "{key}'s wild from cap {cap}: weights are 1 to 255 (the save keeps them in a byte)"
            );
        }
        Ok(())
    }
}

/// Takes the file's notes out: every field whose name starts with "_".
fn drop_notes(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            fields.retain(|name, _| !name.starts_with('_'));
            fields.values_mut().for_each(drop_notes);
        }
        Value::Array(list) => list.iter_mut().for_each(drop_notes),
        _ => {}
    }
}

/// Ids are 1, 2, 3 … in the file's order, so an entry can only be added at the end.
fn check_ids<T: Entry>(name: &str, list: &[T]) -> Result<()> {
    for (i, entry) in list.iter().enumerate() {
        ensure!(usize::from(entry.id()) == i + 1, "{name}: {} should have id {}", entry.key(), i + 1);
    }
    let keys: BTreeSet<&str> = list.iter().map(Entry::key).collect();
    ensure!(keys.len() == list.len(), "{name}: a key twice");
    Ok(())
}

/// Bands start at cap 0 and rise, so every cap has one.
fn check_bands(name: &str, from_caps: impl Iterator<Item = u8>) -> Result<()> {
    let caps: Vec<u8> = from_caps.collect();
    ensure!(caps.first() == Some(&0), "{name}: must start at cap 0");
    // Rust note: `windows(2)` walks a list two neighbours at a time.
    ensure!(caps.windows(2).all(|pair| pair[0] < pair[1]), "{name}: the caps must rise");
    Ok(())
}
