//! A day's Rift as the save's record keeps it and the game reads it: `RiftDay` of the mailbox
//! `IRONRIFT` (`src/mailboxes/IRONRIFT.json` is the one description of its bytes; the game's side:
//! `src/code/rift`). The same bytes are what a co-op host sends. And the way back: what the game asks for a
//! Rift with (`RiftPlayer`, `RiftRecord` there), answered by [`Rules::offer`].

use crate::{BossId, Caught, NoRift, Player, Rift, Rules, Ticket, way};

// Rust note: `include!` puts another file's text here. This one is made by codebuild from the
// mailbox's description; it lists every field, and we use only some.
#[allow(dead_code)]
mod mailbox {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/mailboxes/IRONRIFT.rs"));
}
use mailbox::{
    rift_day as day, rift_find as find, rift_foe as foe, rift_player as asker, rift_record as record,
    rift_rest as rest, rift_step as step, rift_wild as wild,
};

/// How many bytes a kept day has.
pub const SIZE: usize = day::SIZE;
/// ... and a save's record of the Rifts (`RiftRecord`), and the player the game asks for (`RiftPlayer`).
pub const RECORD_SIZE: usize = record::SIZE;
pub const PLAYER_SIZE: usize = asker::SIZE;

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

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    // Rust note: `try_into` turns the four-byte slice into an array; it can't fail for a slice of four.
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
}

impl Ticket {
    /// The ticket of a kept day; none when its boss is of no kind (an empty record, a damaged one). Whether
    /// this version's lists still know its spot and boss is [`Rules::refresh`]'s to say.
    fn from_kept(kept: &[u8]) -> Option<Ticket> {
        let id = kept[day::OFF_BOSS_ID];
        let boss = match kept[day::OFF_BOSS_KIND] {
            mailbox::BOSS_LEADER => BossId::Leader(id),
            mailbox::BOSS_LEGENDARY => BossId::Legendary(id),
            mailbox::BOSS_STAR => BossId::Star(id),
            _ => return None,
        };
        Some(Ticket {
            day: u32_at(kept, day::OFF_DAY),
            cap: kept[day::OFF_CAP],
            rolls: kept[day::OFF_ROLLS],
            spot: kept[day::OFF_SPOT],
            boss,
        })
    }
}

impl Rules {
    /// The app's answer when the game asks for `today`'s Rift: `player` and `kept` are the bytes the game keeps
    /// (`RiftPlayer`, `RiftRecord`). The day's own Rift still open is brought up to the player ([`Rules::refresh`]);
    /// any other day gets a new one, and so does one drawn from lists this version no longer has. Whether the
    /// player may have it (one try a day) is the game's to decide (`src/code/rift/day.cpp`).
    pub fn offer(
        &self,
        today: u32,
        player: &[u8; PLAYER_SIZE],
        kept: &[u8; RECORD_SIZE],
    ) -> Result<Rift, NoRift> {
        let bits = |at: usize| u64::from(u32_at(player, at)) | u64::from(u32_at(player, at + 4)) << 32;
        let player = Player {
            badges: player[asker::OFF_BADGES],
            cap: player[asker::OFF_CAP],
            rolls: player[asker::OFF_ROLLS],
            flags: &[], // (RiftPlayer has none: tests/lists.rs sees that no spot asks for one)
            caught: Caught { legendaries: bits(asker::OFF_LEGENDARIES), stars: bits(asker::OFF_STARS) },
        };
        let open = kept[record::OFF_STATE] == mailbox::RIFT_OPEN;
        let ticket = Ticket::from_kept(&kept[record::OFF_TODAY..])
            .filter(|ticket| open && ticket.day == today)
            .and_then(|ticket| self.refresh(ticket, &player).ok());
        // Rust note: a `match` and not `map_or_else`, so `?` can hand on why there is none.
        let ticket = match ticket {
            Some(ticket) => ticket,
            None => self.open(today, &player)?,
        };
        self.describe(&ticket).map_err(|_| NoRift::Impossible)
    }
}

const _: () = assert!(way::GRID <= 16, "a block is kept as x | y << 4");

#[cfg(test)]
mod tests {
    use super::*;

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

    /// What the game writes when it asks.
    fn asks(badges: u8, cap: u8, legendaries: u64) -> [u8; PLAYER_SIZE] {
        let mut out = [0; PLAYER_SIZE];
        out[..3].copy_from_slice(&[badges, cap, 1]);
        out[asker::OFF_LEGENDARIES..][..8].copy_from_slice(&legendaries.to_le_bytes());
        out
    }

    fn keeps(rift: &Rift, state: u8) -> [u8; RECORD_SIZE] {
        let mut out = [0; RECORD_SIZE];
        out[record::OFF_STATE] = state;
        out[record::OFF_TODAY..][..SIZE].copy_from_slice(&rift.kept());
        out
    }

    #[test]
    fn a_kept_ticket_reads_back() {
        let rules = Rules::built_in();
        for day in 20_810..21_810 {
            let player = Player { badges: 0xFF, cap: 75, rolls: 3, flags: &[], caught: Caught::default() };
            let ticket = rules.open(day, &player).unwrap();
            assert_eq!(Ticket::from_kept(&rules.describe(&ticket).unwrap().kept()), Some(ticket));
        }
        assert_eq!(Ticket::from_kept(&[0; SIZE]), None);
    }

    #[test]
    fn an_open_day_keeps_its_place_and_boss_and_another_day_does_not() {
        let rules = Rules::built_in();
        let empty = [0; RECORD_SIZE];
        let mut moved = 0;
        for day in 20_810..20_910 {
            let morning = rules.offer(day, &asks(0b11, 30, 0), &empty).unwrap();
            // three badges later: up to the player, at the same place
            let noon =
                rules.offer(day, &asks(0b1_1111, 46, 0), &keeps(&morning, mailbox::RIFT_OPEN)).unwrap();
            assert_eq!((noon.ticket.spot, noon.ticket.boss), (morning.ticket.spot, morning.ticket.boss));
            assert_eq!((noon.ticket.day, noon.ticket.cap), (day, 46));
            moved += u32::from(
                rules.offer(day, &asks(0b1_1111, 46, 0), &empty).unwrap().ticket.spot != morning.ticket.spot,
            );
            // midnight, and the date set back
            for other in [day + 1, day - 1] {
                let next = rules.offer(other, &asks(0b11, 30, 0), &keeps(&morning, mailbox::RIFT_OPEN));
                assert_eq!(next.unwrap(), rules.offer(other, &asks(0b11, 30, 0), &empty).unwrap());
            }
        }
        assert!(moved > 10, "a badge would have moved the Rift on some of these days");
    }

    #[test]
    fn what_the_lists_no_longer_have_is_drawn_anew() {
        let rules = Rules::built_in();
        let fresh = rules.offer(20_810, &asks(0xFF, 75, 0), &[0; RECORD_SIZE]).unwrap();
        let mut kept = keeps(&fresh, mailbox::RIFT_OPEN);
        kept[record::OFF_TODAY + day::OFF_SPOT] = 200;
        assert_eq!(rules.offer(20_810, &asks(0xFF, 75, 0), &kept).unwrap(), fresh);
        assert_eq!(rules.offer(20_810, &asks(0, 17, 0), &[0; RECORD_SIZE]), Err(NoRift::NoSpot));
        assert_eq!(rules.offer(20_810, &asks(0xFF, 0, 0), &[0; RECORD_SIZE]), Err(NoRift::Impossible));
    }

    /// The bits the game sends are the bits the draw reads.
    #[test]
    fn a_caught_legendary_leaves_the_open_day() {
        let rules = Rules::built_in();
        let legendary = |rift: &Rift| match rift.ticket.boss {
            BossId::Legendary(id) => Some(id),
            _ => None,
        };
        let (rift, id) = (20_810..21_810)
            .map(|day| rules.offer(day, &asks(0xFF, 75, 0), &[0; RECORD_SIZE]).unwrap())
            .find_map(|rift| legendary(&rift).map(|id| (rift, id)))
            .expect("a day with a legendary boss");
        let caught = asks(0xFF, 75, 1 << (id - 1));
        let after = rules.offer(rift.ticket.day, &caught, &keeps(&rift, mailbox::RIFT_OPEN)).unwrap();
        assert_ne!(after.ticket.boss, rift.ticket.boss);
        assert_eq!(after.ticket.spot, rift.ticket.spot);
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
