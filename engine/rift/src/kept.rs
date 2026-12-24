//! A day's Rift as the save's record keeps it and the game reads it: `RiftDay` of the mailbox
//! `IRONRIFT` (`src/mailboxes/IRONRIFT.json` is the one description of its bytes; the game's side:
//! `src/code/rift`). The same bytes are what a co-op host sends.

use crate::{BossId, Rift, way};

// Rust note: `include!` puts another file's text here. This one is made by codebuild from the
// mailbox's description; it lists every field, and we use only some.
#[allow(dead_code)]
mod mailbox {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/mailboxes/IRONRIFT.rs"));
}
use mailbox::{
    rift_day as day, rift_find as find, rift_foe as foe, rift_rest as rest, rift_step as step,
    rift_wild as wild,
};

/// How many bytes a kept day has.
pub const SIZE: usize = day::SIZE;

// `Rules::from_json` refuses lists whose Rifts have more than this (rules.rs RECORD_...).
const _: () = {
    use crate::rules::{RECORD_FINDS, RECORD_ROOMS, RECORD_TRAINERS, RECORD_WILD};
    assert!(day::STEPS_COUNT == RECORD_ROOMS as usize + 2);
    assert!(day::FOES_COUNT == RECORD_TRAINERS as usize);
    assert!(day::FINDS_COUNT == RECORD_FINDS as usize);
    assert!(day::WILD_COUNT == RECORD_WILD as usize);
};

impl Rift {
    /// This Rift as the game keeps it.
    pub fn kept(&self) -> [u8; SIZE] {
        let mut out = [0; SIZE];
        // Rust note: the closure borrows `out` to write into it, so it must be `mut` itself.
        let mut put = |at: usize, bytes: &[u8]| out[at..at + bytes.len()].copy_from_slice(bytes);
        let ticket = &self.ticket;
        let (kind, id) = match ticket.boss {
            BossId::Leader(id) => (mailbox::BOSS_LEADER, id),
            BossId::Legendary(id) => (mailbox::BOSS_LEGENDARY, id),
            BossId::Star(id) => (mailbox::BOSS_STAR, id),
        };
        put(day::OFF_DAY, &ticket.day.to_le_bytes());
        put(day::OFF_CAP, &[ticket.cap]);
        put(day::OFF_ROLLS, &[ticket.rolls]);
        put(day::OFF_SPOT, &[ticket.spot]);
        put(day::OFF_BOSS_KIND, &[kind]);
        put(day::OFF_BOSS_ID, &[id]);
        put(day::OFF_LOOK, &[self.look - 1]);

        let rooms = self.rooms.iter().map(|room| room.id);
        let stops = std::iter::once(mailbox::ROOM_ENTRANCE).chain(rooms).chain([mailbox::ROOM_BOSS]);
        for (i, (room, at)) in stops.zip(&self.way).enumerate() {
            let to = day::OFF_STEPS + i * step::SIZE;
            put(to + step::OFF_ROOM, &[room]);
            put(to + step::OFF_BLOCK, &[at.x | at.y << 4]);
        }
        let fork = self.way[usize::from(self.rest.beside)];
        let side = way::side_of(fork, self.rest.at).expect("the rest room is beside its room (way.rs)");
        put(day::OFF_REST + rest::OFF_ROOM, &[self.rest.id]);
        put(day::OFF_REST + rest::OFF_DOOR, &[self.rest.beside | side << 4]);
        // step 1 is the first room (step 0 is the entrance)
        let in_rooms = |i: usize, place: u8| (i as u8 + 1) << 4 | place;
        let foes =
            self.rooms.iter().enumerate().flat_map(|(i, room)| room.trainers.iter().map(move |t| (i, t)));
        for (n, (i, trainer)) in foes.enumerate() {
            let to = day::OFF_FOES + n * foe::SIZE;
            let above =
                trainer.levels.iter().enumerate().map(|(p, &level)| u8::from(level > ticket.cap) << p);
            put(to + foe::OFF_PLACE, &[in_rooms(i, trainer.place)]);
            put(to + foe::OFF_LEVELS, &[above.sum()]);
        }
        let finds =
            self.rooms.iter().enumerate().flat_map(|(i, room)| room.finds.iter().map(move |f| (i, f)));
        for (n, (i, thing)) in finds.enumerate() {
            let to = day::OFF_FINDS + n * find::SIZE;
            put(to + find::OFF_ITEM, &thing.item.to_le_bytes());
            put(to + find::OFF_COUNT, &[thing.count]);
            put(to + find::OFF_PLACE, &[in_rooms(i, thing.place)]);
        }
        for (n, kind) in self.wild.iter().enumerate() {
            let to = day::OFF_WILD + n * wild::SIZE;
            put(to + wild::OFF_SPECIES, &kind.species.to_le_bytes());
            put(to + wild::OFF_WEIGHT, &[kind.weight.min(u8::MAX.into()) as u8]);
        }
        out
    }
}

const _: () = assert!(way::GRID <= 16, "a block is kept as x | y << 4");

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Caught, Player, Rules};

    fn u16_at(bytes: &[u8], at: usize) -> u16 {
        u16::from_le_bytes([bytes[at], bytes[at + 1]])
    }

    #[test]
    fn a_kept_rift_says_everything_the_game_needs() {
        let rules = Rules::built_in();
        for day in 20_810..22_810 {
            let badges = [0b1, 0b1111, 0xFF][day as usize % 3];
            let player = Player { badges, cap: 41, rolls: 2, flags: &[], caught: Caught::default() };
            let rift = rules.describe(&rules.open(day, &player).unwrap()).unwrap();
            let kept = rift.kept();
            assert_eq!(kept[..4], day.to_le_bytes());
            assert_eq!(kept[day::OFF_CAP..=day::OFF_SPOT], [41, 2, rift.ticket.spot]);
            assert_eq!(kept[day::OFF_LOOK] + 1, rift.look);
            for (i, at) in rift.way.iter().enumerate() {
                let to = day::OFF_STEPS + i * step::SIZE;
                let room = match i {
                    0 => mailbox::ROOM_ENTRANCE,
                    i if i == rift.rooms.len() + 1 => mailbox::ROOM_BOSS,
                    i => rift.rooms[i - 1].id,
                };
                assert_eq!(kept[to..to + 2], [room, at.x + 16 * at.y]);
            }
            let [room, door] = [rest::OFF_ROOM, rest::OFF_DOOR].map(|at| kept[day::OFF_REST + at]);
            assert_eq!((room, door & 0xF), (rift.rest.id, rift.rest.beside));
            // north, south, west, east of the room it opens off
            let (dx, dy) = [(0, -1), (0, 1), (-1, 0), (1, 0)][usize::from(door >> 4)];
            let fork = rift.way[usize::from(door & 0xF)];
            assert_eq!(
                (rift.rest.at.x as i32, rift.rest.at.y as i32),
                (fork.x as i32 + dx, fork.y as i32 + dy)
            );
            // whose place names a room holds them there, one entry each, and nothing after the last
            let places = |from: usize, size: usize, count: usize, at: usize| -> Vec<u8> {
                (0..count).map(|n| kept[from + n * size + at]).filter(|&place| place != 0).collect()
            };
            let all = |of: fn(&crate::Room) -> Vec<u8>| -> Vec<u8> {
                let rooms = rift.rooms.iter().enumerate();
                rooms
                    .flat_map(|(i, room)| of(room).into_iter().map(move |p| 16 * (i as u8 + 1) + p))
                    .collect()
            };
            let foes = places(day::OFF_FOES, foe::SIZE, day::FOES_COUNT, foe::OFF_PLACE);
            assert_eq!(foes, all(|room| room.trainers.iter().map(|t| t.place).collect()));
            let finds = places(day::OFF_FINDS, find::SIZE, day::FINDS_COUNT, find::OFF_PLACE);
            assert_eq!(finds, all(|room| room.finds.iter().map(|f| f.place).collect()));
            let levels = &rift.rooms.iter().flat_map(|room| &room.trainers).next().unwrap().levels;
            for (p, &level) in levels.iter().enumerate() {
                assert_eq!(kept[day::OFF_FOES + foe::OFF_LEVELS] >> p & 1, level - 41);
            }
            for (n, wild) in rift.wild.iter().enumerate() {
                assert_eq!(u16_at(&kept, day::OFF_WILD + n * wild::SIZE), wild.species);
            }
        }
    }

    #[test]
    fn the_map_in_the_rom_is_the_grid_the_way_is_drawn_on() {
        for look in &Rules::built_in().looks {
            // (read, not `include_str!`: only this test needs the files, not the library)
            let path = format!("{}/../../src/{}", env!("CARGO_MANIFEST_DIR"), look.drawings);
            let doc: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
            let number = |key: &str| doc["map"][key].as_u64();
            assert_eq!(number("grid"), Some(way::GRID.into()), "{}", look.key);
            assert_eq!(number("entrance_x"), Some(way::ENTRANCE.x.into()), "{}", look.key);
            assert_eq!(number("entrance_y"), Some(way::ENTRANCE.y.into()), "{}", look.key);
        }
    }
}
