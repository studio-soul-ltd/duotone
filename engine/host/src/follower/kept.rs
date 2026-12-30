//! The follower's finds as the game keeps them and hands them over: the mailbox `IRONFIND` and the
//! save's `FollowerRecord` (`src/mailboxes/IRONFIND.json` is the one description of the bytes).

use super::{Find, Kept, Next, Now, Outing, Place, Rules, Slot, State};
use crate::prop_finds::{Collection, RunRecord};
use duo_reader::wardrobe::Wardrobe;

// Rust note: `include!` puts another file's text here. This one is made by codebuild from the
// mailbox's description; it lists every field, and we use only some.
#[allow(dead_code)]
mod mailbox {
    include!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/mailboxes/IRONFIND.rs"));
}
use mailbox::{find_answer as answer, follower_find as find, follower_record as record};

/// How many bytes the mailbox, the record and the answer have.
pub const BOX_SIZE: usize = mailbox::SIZE;
pub const RECORD_SIZE: usize = record::SIZE;
pub const ANSWER_SIZE: usize = answer::SIZE;
/// How many finds a run has room for in the save.
pub const RUN_FINDS: usize = record::RUN_FINDS_COUNT;

const _: () = assert!(
    RUN_FINDS == answer::RUN_FINDS_COUNT
        && mailbox::SLOT_RUN as usize + RUN_FINDS == mailbox::SLOT_DAY as usize
);

// Rust note: `N` is worked out from the array handed in, so one function reads from all three.
fn number<const N: usize>(from: &[u8; N], at: usize) -> u32 {
    u32::from_le_bytes([from[at], from[at + 1], from[at + 2], from[at + 3]])
}

fn half<const N: usize>(from: &[u8; N], at: usize) -> u16 {
    u16::from_le_bytes([from[at], from[at + 1]])
}

impl Find {
    fn read(from: &[u8]) -> Find {
        let state = match from[find::OFF_STATE] {
            mailbox::FIND_WAITING => State::Waiting,
            mailbox::FIND_COLLECTED => State::Collected,
            _ => State::Nothing,
        };
        let item = u16::from_le_bytes([from[find::OFF_ITEM], from[find::OFF_ITEM + 1]]);
        Find { item, count: from[find::OFF_COUNT], state }
    }

    fn bytes(self) -> [u8; find::SIZE] {
        let mut out = [0; find::SIZE];
        out[find::OFF_ITEM..find::OFF_ITEM + 2].copy_from_slice(&self.item.to_le_bytes());
        out[find::OFF_COUNT] = self.count;
        out[find::OFF_STATE] = match self.state {
            State::Nothing => mailbox::FIND_NOTHING,
            State::Waiting => mailbox::FIND_WAITING,
            State::Collected => mailbox::FIND_COLLECTED,
        };
        out
    }
}

/// The item of the day's find in the save's record while it isn't collected (0: none).
pub fn waiting_day_find(record: &[u8; RECORD_SIZE]) -> u16 {
    let find = Kept::read(record).day_find;
    if find.state == State::Waiting { find.item } else { 0 }
}

impl Outing {
    /// From a `FindSlot`; `None`: it is with the player.
    fn read(slot: u8) -> Option<Outing> {
        let find = match slot {
            mailbox::NOT_OUT => return None,
            mailbox::SLOT_DAY => Some(Slot::Day),
            mailbox::SLOT_FUN => None,
            run => Some(Slot::Run(usize::from(run - mailbox::SLOT_RUN))),
        };
        Some(Outing { find })
    }

    fn slot(self) -> u8 {
        match self.find {
            None => mailbox::SLOT_FUN,
            Some(Slot::Run(place)) => mailbox::SLOT_RUN + place as u8,
            Some(Slot::Day) => mailbox::SLOT_DAY,
        }
    }
}

impl Now {
    fn read(from: &[u8; BOX_SIZE], today: u32) -> Now {
        let dungeon = u16::from_le_bytes([from[mailbox::OFF_DUNGEON], from[mailbox::OFF_DUNGEON + 1]]);
        let place = match (dungeon, number(from, mailbox::OFF_RUN_NUMBER)) {
            (0, _) => Place::Outside,
            (_, 0) => Place::Cleared,
            (dungeon, number) => Place::Run { dungeon, number },
        };
        Now {
            place,
            cap: from[mailbox::OFF_CAP],
            affixes: from[mailbox::OFF_AFFIXES_OFF] == 0,
            today: Some(today).filter(|&day| day != 0),
            out: Outing::read(from[mailbox::OFF_OUT]),
        }
    }
}

impl Kept {
    fn read(from: &[u8; RECORD_SIZE]) -> Kept {
        let find_at = |at: usize| Find::read(&from[at..at + find::SIZE]);
        Kept {
            owner: number(from, record::OFF_OWNER),
            walked_outside: number(from, record::OFF_WALKED_OUTSIDE) / mailbox::TICKS_A_SECOND,
            walked_dungeon: number(from, record::OFF_WALKED_DUNGEON) / mailbox::TICKS_A_SECOND,
            outings: u32::from(half(from, record::OFF_OUTINGS)),
            since_gesture: u32::from(half(from, record::OFF_SINCE_GESTURE)),
            day: number(from, record::OFF_DAY),
            day_find: find_at(record::OFF_DAY_FIND),
            finds_run: number(from, record::OFF_FINDS_RUN),
            run_finds: std::array::from_fn(|i| find_at(record::OFF_RUN_FINDS + i * find::SIZE)),
        }
    }
}

impl Next {
    fn bytes(&self, today: u32) -> [u8; ANSWER_SIZE] {
        let mut out = [0; ANSWER_SIZE];
        let mut put = |at: usize, bytes: &[u8]| out[at..at + bytes.len()].copy_from_slice(bytes);
        put(answer::OFF_TODAY, &today.to_le_bytes());
        if let Some((run, finds)) = self.run_finds {
            put(answer::OFF_RUN_FOR, &run.to_le_bytes());
            for (i, find) in finds.iter().enumerate() {
                put(answer::OFF_RUN_FINDS + i * find::SIZE, &find.bytes());
            }
        }
        if let Some((day, find)) = self.day_find {
            put(answer::OFF_DAY_FOR, &day.to_le_bytes());
            put(answer::OFF_DAY_FIND, &find.bytes());
        }
        put(answer::OFF_GESTURE, &[u8::from(self.gesture)]);
        put(answer::OFF_GESTURE_VARIES, &[self.gesture_varies]);
        if let Some(outing) = self.outing {
            put(answer::OFF_RUN_OFF, &[1]);
            put(answer::OFF_SLOT, &[outing.slot()]);
        }
        out
    }
}

impl Rules {
    /// [`Rules::next`] over the game's bytes: the mailbox and the save's record in, the mailbox's
    /// `answer` out. `today` 0: not known. `wardrobe` and `run`: the save's records 7 and 4, `None`: it
    /// has none. While a run's own props aren't drawn yet the answer is to wait: the follower's finds
    /// must be others.
    pub fn answer(
        &self,
        mailbox: &[u8; BOX_SIZE],
        record: &[u8; RECORD_SIZE],
        wardrobe: Option<&Wardrobe>,
        run: Option<&RunRecord>,
        today: u32,
        at_once: bool,
    ) -> [u8; ANSWER_SIZE] {
        if wardrobe.is_some() && run.is_some_and(|run| run.props_wanted().is_some()) {
            return Next::default().bytes(today);
        }
        let props = wardrobe.map(|wardrobe| Collection::of(wardrobe, run));
        self.next(&Now::read(mailbox, today), &Kept::read(record), props.as_ref(), at_once).bytes(today)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kept_record_and_the_answer_are_the_games_bytes() {
        let mut game = [0; BOX_SIZE];
        game[mailbox::OFF_DUNGEON] = 1;
        game[mailbox::OFF_RUN_NUMBER] = 9;
        game[mailbox::OFF_CAP] = 30;
        game[mailbox::OFF_OUT] = mailbox::NOT_OUT;
        let mut save = [0; RECORD_SIZE];
        save[record::OFF_OWNER] = 77;
        let rules = Rules::built_in().unwrap();

        let drawn = rules.answer(&game, &save, None, None, 20_000, true);
        assert_eq!(number(&drawn, answer::OFF_RUN_FOR), 9);
        assert_eq!(number(&drawn, answer::OFF_DAY_FOR), 20_000);
        assert_eq!(drawn[answer::OFF_RUN_OFF], 0, "the finds first");

        // As the game keeps them: the finds and what they are for, copied.
        save[record::OFF_FINDS_RUN..][..4].copy_from_slice(&drawn[answer::OFF_RUN_FOR..][..4]);
        save[record::OFF_RUN_FINDS..][..12].copy_from_slice(&drawn[answer::OFF_RUN_FINDS..][..12]);
        save[record::OFF_DAY..][..4].copy_from_slice(&drawn[answer::OFF_DAY_FOR..][..4]);
        save[record::OFF_DAY_FIND..][..4].copy_from_slice(&drawn[answer::OFF_DAY_FIND..][..4]);
        let first = Kept::read(&save).run_finds[0];
        assert!(first.item != 0 && first.state == State::Waiting);
        save[record::OFF_RUN_FINDS + find::OFF_STATE] = mailbox::FIND_COLLECTED;

        let goes = rules.answer(&game, &save, None, None, 20_000, true);
        assert_eq!([goes[answer::OFF_RUN_OFF], goes[answer::OFF_SLOT]], [1, mailbox::SLOT_RUN + 1]);
        assert_eq!([number(&goes, answer::OFF_RUN_FOR), number(&goes, answer::OFF_DAY_FOR)], [0, 0]);
    }

    #[test]
    fn every_slot_comes_back_as_it_went() {
        for slot in mailbox::SLOT_FUN..=mailbox::SLOT_DAY {
            assert_eq!(Outing::read(slot).unwrap().slot(), slot);
        }
        assert_eq!(Outing::read(mailbox::NOT_OUT), None);
    }

    #[test]
    fn the_walked_time_is_kept_in_ticks() {
        let mut save = [0; RECORD_SIZE];
        save[record::OFF_SINCE_GESTURE..][..2].copy_from_slice(&1800u16.to_le_bytes());
        assert_eq!((Kept::read(&save).since_gesture, Kept::read(&save).outings), (1800, 0));
        save[record::OFF_WALKED_DUNGEON..][..4]
            .copy_from_slice(&(90 * mailbox::TICKS_A_SECOND).to_le_bytes());
        assert_eq!(Kept::read(&save).walked_dungeon, 90);
    }

    #[test]
    fn a_save_from_before_the_gestures_keeps_its_luck() {
        // There `outings` was four bytes, and the time since a gesture is its upper half now.
        let rules = Rules::built_in().unwrap();
        for outings in [1u32, 40, 65_535] {
            let mut save = [0; RECORD_SIZE];
            save[record::OFF_OWNER] = 77;
            save[record::OFF_OUTINGS..][..4].copy_from_slice(&outings.to_le_bytes());
            let kept = Kept::read(&save);
            assert_eq!(kept, Kept { owner: 77, outings, ..Kept::default() });

            let place = Place::Run { dungeon: 1, number: 9 };
            let now = Now { place, cap: 30, affixes: true, today: Some(20_000), out: None };
            let drawn = rules.next(&now, &kept, None, false);
            let later = rules.next(&now, &Kept { since_gesture: 60_000, ..kept }, None, false);
            assert!(later.gesture && !drawn.gesture);
            assert_eq!(later, Next { gesture: true, ..drawn }, "a gesture's time changes no draw");
        }
    }
}
