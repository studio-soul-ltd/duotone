use super::*;
use std::collections::{BTreeMap, BTreeSet};

const ID: [u8; 16] = [7; 16];
/// 2027-01-20, 00:00 UTC
const START: u32 = 1_800_403_200;
const DAY: u32 = 86_400;

fn ledger(id: [u8; 16], marks: u32, entries: &[(u32, u32)]) -> Vec<u8> {
    let mut out = [id.as_slice(), &marks.to_le_bytes(), &(entries.len() as u32).to_le_bytes()].concat();
    for (gift, months) in entries {
        out.extend([gift.to_le_bytes(), months.to_le_bytes()].concat());
    }
    out.resize(LEDGER_SIZE, 0);
    out
}

fn gift(id: &str, period: &str) -> Gift {
    Gift::read(&Offer { id, period, items: &[(718, 2)], pokemon: "" }).unwrap()
}

/// The step for a gift with these entries in memory and in the last save.
fn step(gift: &Gift, state: State, memory: &[(u32, u32)], saved: &[(u32, u32)], in_file: bool) -> Step {
    let (memory, saved) = (ledger(ID, 0, memory), ledger(ID, 0, saved));
    next(gift, state, &Save::read(&memory, &saved, in_file).unwrap())
}

#[test]
fn each_state_has_its_step() {
    use State::{New, Taken, Unfinished};
    let (hers, had) = (gift("5", ""), [(5, 0)]);
    for (state, memory, saved, in_file, want) in [
        (New, &[][..], &[][..], true, Step::Take),
        (Unfinished, &[], &[], true, Step::Take),
        (Taken, &[], &[], true, Step::Give),
        (New, &had, &[], true, Step::Give),
        (Unfinished, &had, &[], true, Step::Give),
        (Taken, &had, &[], true, Step::Give),
        (New, &had, &had, false, Step::Wait),
        (Unfinished, &had, &had, false, Step::Wait),
        (Taken, &had, &had, false, Step::Wait),
        (New, &had, &had, true, Step::Leave),
        (Unfinished, &had, &had, true, Step::Confirm),
        (Taken, &had, &had, true, Step::Confirm),
    ] {
        assert_eq!(
            step(&hers, state, memory, saved, in_file),
            want,
            "{state:?} {memory:?} {saved:?} {in_file}"
        );
    }
}

#[test]
fn a_gift_newer_than_this_build_is_left_with_the_service() {
    let read = |items: &[(u32, u32)], pokemon| {
        let gift = Gift::read(&Offer { id: "5", period: "", items, pokemon }).unwrap();
        assert_eq!(gift.contents.is_none(), gift.order(true).is_none());
        step(&gift, State::New, &[], &[], true)
    };
    assert_eq!(read(&[(718, 99); 7], ""), Step::Take);
    for currency_item in [690, 691, 692, 693, 694, 695, 696, 697, 698, 722] {
        assert_eq!(read(&[(currency_item, 1)], ""), Step::Take, "{currency_item}");
    }
    assert_eq!(read(&[], "welcome-eevee"), Step::Take);
    // 114 and 427: numbers no item has
    for item in [0, 114, 427, 60_000, 65_536 + 718] {
        assert_eq!(read(&[(718, 1), (item, 1)], ""), Step::NeedsUpdate, "{item}");
    }
    assert_eq!(read(&[(718, 0)], ""), Step::NeedsUpdate);
    assert_eq!(read(&[(718, 100)], ""), Step::NeedsUpdate);
    assert_eq!(read(&[(718, 1); 8], ""), Step::NeedsUpdate);
    assert_eq!(read(&[], ""), Step::NeedsUpdate);
    assert_eq!(read(&[(718, 1)], "summer-pikachu"), Step::NeedsUpdate);

    // one that is in the file is confirmed all the same: an older build may have to finish it
    let newer = Gift::read(&Offer { id: "5", period: "", items: &[(60_000, 1)], pokemon: "" }).unwrap();
    assert_eq!(step(&newer, State::Unfinished, &[(5, 0)], &[(5, 0)], true), Step::Confirm);
}

#[test]
fn only_the_services_own_numbers_and_months_are_read() {
    let made = START.to_string();
    let entry = |id: &str, period: &str| Entry::of(id, period).map(|e| (e.gift, e.months));
    assert_eq!(entry("welcome", ""), Some((0, 0)));
    assert_eq!(entry("4294967295", ""), Some((u32::MAX, 0)));
    for id in ["", "0", "+5", "05", "-1", "5 ", "4294967296", "Welcome"] {
        assert_eq!(entry(id, ""), None, "{id}");
    }
    assert_eq!(entry(&made, "2027-01"), Some((START, 1 << 8)));
    assert_eq!(entry(&made, "2028-12"), Some((START, 1 << 31)));
    assert_eq!(entry(&made, "2029-01"), Some((START, 1 << 8 | 1)));
    assert_eq!(entry(&made, "2538-12"), Some((START, 1 << 31 | 255)));
    for period in
        ["2026-12", "2539-01", "2027-00", "2027-13", "2027-1", "2027-011", "27-01", "2027/01", "+027-01"]
    {
        assert_eq!(entry(&made, period), None, "{period}");
    }
    assert_eq!(entry("welcome", "2027-01"), None);
}

#[test]
fn a_gifts_month_is_the_calendars() {
    // every day from 1970 to 2106, counted by hand beside it
    let (mut year, mut month, mut left) = (1970, 0, 31);
    for day in 0..u32::MAX / DAY {
        assert_eq!(month_of(day * DAY + DAY - 1), (year - 1970) * 12 + month, "day {day}");
        left -= 1;
        if left == 0 {
            month += 1;
            if month == 12 {
                (year, month) = (year + 1, 0);
            }
            let leap = year % 4 == 0 && year != 2100;
            left = [31, 28 + u32::from(leap), 31, 30, 31, 30, 31, 31, 30, 31, 30, 31][month as usize];
        }
    }
    assert_eq!(month_named("2027-01"), Some(month_of(START)));
}

#[test]
fn a_months_gift_doesnt_stand_for_anothers() {
    let id = START.to_string();
    let january = [(START, 1 << 8)];
    assert_eq!(step(&gift(&id, "2027-01"), State::New, &january, &january, true), Step::Leave);
    assert_eq!(step(&gift(&id, "2027-02"), State::New, &january, &january, true), Step::Take);
    assert_eq!(step(&gift(&id, "2029-01"), State::New, &january, &january, true), Step::Take);
}

#[test]
fn a_full_list_takes_only_what_needs_no_new_entry() {
    let mut full: Vec<_> = (1..256).map(|n| (n, 0)).collect();
    full.push((START, 1 << 8));
    let id = START.to_string();
    assert_eq!(step(&gift("1000", ""), State::New, &full, &full, true), Step::ListFull);
    assert_eq!(step(&gift(&id, "2027-02"), State::New, &full, &full, true), Step::Take);
    assert_eq!(step(&gift(&id, "2029-01"), State::New, &full, &full, true), Step::ListFull);
}

#[test]
fn only_two_ledgers_of_one_save_are_read() {
    let good = ledger(ID, 0, &[(5, 0)]);
    let mut long = good.clone();
    long[gift_ledger::OFF_COUNT..][..4].copy_from_slice(&257u32.to_le_bytes());
    assert!(Save::read(&good, &good, true).is_some());
    for wrong in [&ledger([8; 16], 0, &[]), &ledger([0; 16], 0, &[]), &long, &good[1..].to_vec(), &vec![]] {
        assert!(Save::read(&good, wrong, true).is_none());
        assert!(Save::read(wrong, wrong, true).is_none() || wrong[0] == 8);
    }
}

#[test]
fn the_welcome_gifts_order() {
    let items = [(718, 10), (700, 5), (703, 5), (706, 5), (709, 5), (712, 5), (715, 5)];
    let gift =
        Gift::read(&Offer { id: "welcome", period: "", items: &items, pokemon: "welcome-eevee" }).unwrap();
    let mut want = vec![1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]; // an entry, all 0; no mark
    for (item, count) in items {
        want.extend([item as u16, count as u16].map(u16::to_le_bytes).concat());
    }
    want.extend([133, 0, 0, 5, 1]);
    let plain = [want.clone(), vec![0; 11]].concat();
    // Gifted; Wished by Jirachi (14) grade 1, the Swift (27) grade 2
    let affixed = [want, vec![2, 0, 0, 14 | 1 << 6, 0, 0, 0, 27 | 2 << 6, 0, 0, 0]].concat();
    assert_eq!(gift.order(true).unwrap().to_vec(), affixed);
    assert_eq!(gift.order(false).unwrap().to_vec(), plain);
}

#[test]
fn the_thank_you() {
    let order = thanks_order(true);
    assert_eq!(order[..12], [0; 12], "no entry");
    assert_eq!(order[12..24], [1, 0, 0, 0, 0xCE, 2, 5, 0, 1, 0, 3, 0]);
    assert_eq!(order[24..], [0; 36]);
    assert_eq!(thanks_order(false)[20..], [0; 40]);

    let (not, had) = (ledger(ID, 0, &[]), ledger(ID, 1, &[]));
    let step = |memory, saved, in_file| next_thanks(&Save::read(memory, saved, in_file).unwrap());
    assert_eq!(step(&not, &not, true), Step::Give);
    assert_eq!(step(&had, &not, true), Step::Give);
    assert_eq!(step(&had, &had, false), Step::Wait);
    assert_eq!(step(&had, &had, true), Step::Leave);
}

// ---- the whole order, with everything around it going wrong ----
// The same game as tools/sync/worker/test/order.test.js plays against the real service; here the steps are the real
// ones and the service is the model.

/// The same numbers for the same seed (mulberry32), so that a failure can be repeated.
struct Dice(u32);

impl Dice {
    fn roll(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x6D2B_79F5);
        let mut t = (self.0 ^ self.0 >> 15).wrapping_mul(1 | self.0);
        t = t.wrapping_add((t ^ t >> 7).wrapping_mul(61 | t)) ^ t;
        f64::from(t ^ t >> 14) / 2f64.powi(32)
    }

    fn below(&mut self, n: u32) -> u32 {
        (self.roll() * f64::from(n)) as u32
    }
}

/// A gift's id and its month.
type Key = (String, String);
const MONTHLY: u32 = START;

/// What each account took: for this save and not confirmed (`true`), or confirmed.
#[derive(Default)]
struct Service {
    taken: [BTreeMap<Key, bool>; 2],
    now: u32,
}

impl Service {
    fn list(&self, account: usize) -> Vec<(Key, State)> {
        let taken = &self.taken[account];
        let unfinished =
            taken.iter().filter(|(_, open)| **open).map(|(key, _)| (key.clone(), State::Unfinished));
        let months = month_of(self.now);
        let month = format!("{}-{:02}", 1970 + months / 12, months % 12 + 1);
        let offered =
            [("welcome", ""), ("5", ""), (&MONTHLY.to_string(), &month)].map(|(id, p)| (id.into(), p.into()));
        let new = offered.into_iter().filter(|key| !taken.contains_key(key)).map(|key| (key, State::New));
        unfinished.chain(new).collect()
    }

    fn take(&mut self, account: usize, key: &Key) -> bool {
        *self.taken[account].entry(key.clone()).or_insert(true)
    }

    fn confirm(&mut self, account: usize, key: &Key) {
        if let Some(open) = self.taken[account].get_mut(key) {
            *open = false;
        }
    }
}

/// What a save holds: its ledger, and how often each entry's gift was put in (entry and month).
#[derive(Default, Clone)]
struct Kept {
    entries: Vec<(u32, u32)>,
    given: BTreeMap<(u32, u32), u32>,
}

impl Kept {
    fn times(&self, key: &Key) -> u32 {
        let entry = gift(&key.0, &key.1).entry;
        self.given.get(&(entry.gift, entry.months)).copied().unwrap_or(0)
    }
}

struct Crash;

struct Game {
    dice: Dice,
    trouble: f64,
    memory: Kept,
    saved: Kept,
    file: Kept,
}

impl Game {
    fn goes_wrong(&mut self) -> bool {
        self.dice.roll() < self.trouble
    }

    fn may_crash(&mut self) -> Result<(), Crash> {
        if self.goes_wrong() { Err(Crash) } else { Ok(()) }
    }

    /// `None` = no answer: the service may have got it or not.
    fn ask<T>(&mut self, request: impl FnOnce() -> T) -> Option<T> {
        if self.goes_wrong() {
            return None;
        }
        let answer = request();
        (!self.goes_wrong()).then_some(answer)
    }

    /// What the game does with an order (gift_order.cpp): never what it has, all of it in one piece.
    fn carry_out(&mut self, order: &[u8]) {
        let (id, months) = (u32_at(order, 4), u32_at(order, 8));
        let at = self.memory.entries.iter().position(|e| e.0 == id && e.1 as u8 == months as u8);
        if at.is_some_and(|at| self.memory.entries[at].1 & months == months) {
            return;
        }
        match at {
            Some(at) => self.memory.entries[at].1 |= months,
            None => self.memory.entries.push((id, months)),
        }
        *self.memory.given.entry((id, months)).or_default() += 1;
    }

    fn step(&self, gift: &Gift, state: State) -> Step {
        let in_file = self.saved.given == self.file.given;
        step(gift, state, &self.memory.entries, &self.saved.entries, in_file)
    }

    /// One gift as far as it goes now, as the app does: ask for the step, do it, ask again.
    fn one(
        &mut self,
        service: &mut Service,
        account: usize,
        key: &Key,
        mut state: State,
    ) -> Result<(), Crash> {
        let gift = gift(&key.0, &key.1);
        for _ in 0..20 {
            self.may_crash()?;
            match self.step(&gift, state) {
                Step::Take => match self.ask(|| service.take(account, key)) {
                    Some(true) => state = State::Taken,
                    _ => return Ok(()),
                },
                Step::Give => {
                    self.carry_out(&gift.order(true).unwrap());
                    self.may_crash()?;
                    if self.goes_wrong() {
                        return Ok(()); // the game couldn't save
                    }
                    self.saved = self.memory.clone();
                }
                Step::Wait => {
                    if self.goes_wrong() {
                        return Ok(()); // the disk refuses
                    }
                    self.file = self.saved.clone();
                }
                Step::Confirm => {
                    self.ask(|| service.confirm(account, key));
                    return Ok(());
                }
                Step::Leave => return Ok(()),
                other => panic!("{other:?} for {key:?}"),
            }
        }
        panic!("{key:?} never ends");
    }

    fn take_all(&mut self, service: &mut Service, account: usize) -> Vec<Key> {
        let listed = self.ask(|| service.list(account)).unwrap_or_default();
        for (key, state) in &listed {
            if self.one(service, account, key, *state).is_err() {
                self.saved = self.file.clone();
                self.memory = self.file.clone();
                break;
            }
        }
        listed.into_iter().map(|(key, _)| key).collect()
    }
}

/// One save over some months, by `players` in turn; `leaving`: they also disconnect now and then.
fn play(seed: u32, players: usize, leaving: bool) {
    let empty = Kept::default();
    let mut game =
        Game { dice: Dice(seed), trouble: 0.2, memory: empty.clone(), saved: empty.clone(), file: empty };
    let mut service = Service { now: START, ..Service::default() };
    let mut taken = BTreeSet::new(); // whatever the service gave out
    let mut check = |service: &Service, game: &Game| {
        for (key, open) in service.taken.iter().flatten() {
            taken.insert(key.clone());
            assert!(
                *open || game.file.times(key) == 1,
                "seed {seed}: {key:?} is confirmed but not in the file"
            );
        }
        assert!(game.memory.given.values().all(|&times| times == 1), "seed {seed}: a gift is there twice");
        taken.clone()
    };
    for _ in 0..12 {
        let account = game.dice.below(players as u32) as usize;
        game.take_all(&mut service, account);
        check(&service, &game);
        if leaving && game.dice.roll() < 0.2 {
            service.taken[account].clear();
        }
        service.now += game.dice.below(25) * DAY;
    }
    // at last nothing goes wrong any more
    game.trouble = 0.0;
    for account in 0..players {
        for key in game.take_all(&mut service, account) {
            assert_eq!(game.file.times(&key), 1, "seed {seed}: {key:?} was offered and isn't in the file");
        }
    }
    let taken = check(&service, &game);
    assert!(
        service.taken.iter().flatten().all(|(_, open)| !open),
        "seed {seed}: a saved gift was never confirmed"
    );
    if !leaving {
        // (taken but not saved at a disconnect is lost: the page says so)
        assert!(taken.iter().all(|key| game.file.times(key) == 1), "seed {seed}: a gift is lost");
    }
}

#[test]
fn no_gift_is_lost_or_given_twice() {
    for (players, leaving) in [(1, false), (1, true), (2, false), (2, true)] {
        for seed in 1..=100 {
            play(seed, players, leaving);
        }
    }
}
