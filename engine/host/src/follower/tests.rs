//! The rules played through as the game does it: [`Game`] is the save and what
//! src/code/follower/finds.cpp does with it.

use super::*;
use crate::prop_finds;
use duo_engine::names::Names;

const DAY: u32 = 20_813;
const WOODS: u16 = 1;

/// The game's side in miniature: it keeps what the rules say to keep, and counts the time walked.
// Rust note: `Clone` on it makes "saving" a copy, and "loading" putting the copy back.
#[derive(Debug, Clone)]
struct Game {
    now: Now,
    kept: Kept,
    /// What the player has of each prop; `None`: a game without outfits.
    props: Option<Collection>,
}

impl Game {
    fn new(owner: u32) -> Game {
        let now = Now { place: Place::Outside, cap: 30, affixes: true, today: Some(DAY), out: None };
        Game { now, kept: Kept { owner, ..Kept::default() }, props: None }
    }

    fn in_run(owner: u32, number: u32) -> Game {
        let mut game = Game::new(owner);
        game.now.place = Place::Run { dungeon: WOODS, number };
        game.settle();
        game
    }

    fn rules() -> &'static Rules {
        Rules::built_in().expect("src/follower_finds.json reads")
    }

    /// One frame: the finds it was told to keep are kept.
    fn step(&mut self, at_once: bool) -> Option<Outing> {
        let next = Self::rules().next(&self.now, &self.kept, self.props.as_ref(), at_once);
        if let Some((run, finds)) = next.run_finds {
            (self.kept.finds_run, self.kept.run_finds) = (run, finds);
        }
        if let Some((day, find)) = next.day_find {
            (self.kept.day, self.kept.day_find) = (day, find);
        }
        next.outing
    }

    fn settle(&mut self) {
        assert_eq!(self.step(true), None, "the finds are kept first");
    }

    /// Walks until it runs off; the seconds that took. It is out then.
    fn until_it_goes(&mut self) -> (u32, Outing) {
        for seconds in 1..=2 * 3600 {
            match self.now.place {
                Place::Outside => self.kept.walked_outside += 1,
                _ => self.kept.walked_dungeon += 1,
            }
            if let Some(outing) = self.step(false) {
                self.goes(outing);
                return (seconds, outing);
            }
        }
        panic!("it never ran off");
    }

    fn goes(&mut self, outing: Outing) {
        self.now.out = Some(outing);
        self.kept.outings += 1;
        (self.kept.walked_outside, self.kept.walked_dungeon) = (0, 0);
    }

    /// The player gets there; it is back.
    fn collects(&mut self) -> Option<Find> {
        let find = match self.now.out.take()?.find? {
            Slot::Run(place) => &mut self.kept.run_finds[place],
            Slot::Day => &mut self.kept.day_find,
        };
        find.state = State::Collected;
        Some(*find)
    }
}

fn run_finds(game: &Game) -> [u16; RUN_FINDS] {
    game.kept.run_finds.map(|find| find.item)
}

/// The items' numbers, from their names.
fn ids<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<u16> {
    let table = Names::builtin().unwrap();
    names.into_iter().map(|name| table.items.id(name).unwrap()).collect()
}

#[test]
fn a_run_gives_three_finds_and_no_more() {
    let mut game = Game::in_run(5, 1);
    let mut found = 0;
    for _ in 0..60 {
        let (_, outing) = game.until_it_goes();
        assert!(found < 3 || outing.find.is_none(), "only for fun once all three are collected");
        found += u32::from(game.collects().is_some());
    }
    assert_eq!(found, 3);
}

#[test]
fn most_outings_of_a_run_lead_to_a_find_while_one_is_left() {
    let leads = (0..2000).filter(|&owner| Game::in_run(owner, 1).until_it_goes().1.find.is_some()).count();
    assert!((1400..1600).contains(&leads), "about 75 %: {leads} of 2000");
}

#[test]
fn a_find_not_collected_is_offered_again() {
    let mut game = Game::in_run(5, 1);
    let kept = game.kept.run_finds;
    let mut offered = Vec::new();
    while offered.len() < 3 {
        offered.extend(game.until_it_goes().1.find);
        game.now.out = None; // (back, and nobody came along)
    }
    assert_eq!(offered, [Slot::Run(0); 3]);
    assert_eq!(game.kept.run_finds, kept);
}

#[test]
fn a_run_loaded_again_has_the_same_finds() {
    let mut game = Game::new(5);
    game.settle();
    let before_going_in = game.clone();
    let goes_in = |mut game: Game| {
        game.now.place = Place::Run { dungeon: WOODS, number: 4 };
        game.settle();
        game
    };
    let mut first = goes_in(before_going_in.clone());
    assert_eq!(run_finds(&first), run_finds(&goes_in(before_going_in)), "saved at the door");

    let saved_inside = first.clone();
    let went = first.until_it_goes();
    assert_eq!(
        saved_inside.clone().until_it_goes(),
        went,
        "it runs off at the same moment, to the same thing"
    );
    first.collects();
    let mut later = first.clone();
    later.now.cap = 60;
    assert_eq!(later.step(false), None);
    assert_eq!(
        later.kept, first.kept,
        "a new level cap changes nothing any more, and what is collected stays so"
    );
}

#[test]
fn every_run_has_its_own_finds() {
    let mut game = Game::in_run(5, 1);
    game.kept.run_finds[0].state = State::Collected;
    let first = run_finds(&game);
    game.now.place = Place::Run { dungeon: WOODS, number: 2 };
    game.settle();
    assert_eq!(game.kept.finds_run, 2);
    assert!(game.kept.run_finds.iter().all(|find| find.state == State::Waiting));
    // (three draws may fall alike, twenty runs' can't)
    assert!((2..22).any(|run| run_finds(&Game::in_run(5, run)) != first));
    assert!((6..26).any(|owner| run_finds(&Game::in_run(owner, 1)) != first), "another player's are others");
}

#[test]
fn a_run_already_on_gets_its_finds_at_once() {
    // A save from before the followers: nothing kept, and run 7 on.
    let mut old = Game::new(5);
    old.now.place = Place::Run { dungeon: WOODS, number: 7 };
    old.settle();
    assert_eq!((old.kept.finds_run, run_finds(&old)), (7, run_finds(&Game::in_run(5, 7))));
}

#[test]
fn a_run_finds_the_dungeons_loot_affix_items_and_candies() {
    let found: Vec<u16> = (0..1000).flat_map(|owner| run_finds(&Game::in_run(owner, 1))).collect();
    let share = |list: &[&str]| {
        let list = ids(list.iter().copied());
        found.iter().filter(|item| list.contains(item)).count() * 100 / found.len()
    };
    assert!((27..33).contains(&share(&["Small Candy", "Medium Candy"])), "EXP candies, 30 %");
    assert!((9..17).contains(&share(&["Ragged Tooth", "Dim Eye"])), "the two most usual affix items");
    assert!(share(&["Miracle Seed", "Silver Powder"]) > 0, "the woods' own");
    assert_eq!(share(&["Pearl", "Stardust"]), 0, "not another dungeon's");
}

/// The items of `never` are real affix items (a misspelt one would be found), and none is found.
#[test]
fn an_item_it_never_finds_is_never_found() {
    let never = &Game::rules().dungeon_kinds.never;
    assert_eq!(never, &["Startled Heart"]);
    let drops = &WildDrops::builtin().unwrap().loot.items;
    assert!(never.iter().all(|name| drops.iter().any(|i| i.item == *name)));
    let barred = ids(never.iter().map(String::as_str));
    for owner in 0..5_000 {
        assert!(run_finds(&Game::in_run(owner, 1)).iter().all(|item| !barred.contains(item)), "{owner}");
    }
}

#[test]
fn a_game_without_affixes_finds_no_affix_items() {
    let affix_items = ids(WildDrops::builtin().unwrap().loot.items.iter().map(|i| i.item.as_str()));
    for owner in 0..500 {
        let mut game = Game::new(owner);
        game.now.affixes = false;
        game.now.place = Place::Run { dungeon: WOODS, number: 1 };
        game.settle();
        for find in game.kept.run_finds {
            assert_eq!(find.state, State::Waiting);
            assert!(!affix_items.contains(&find.item));
        }
    }
}

#[test]
fn a_cleared_dungeon_has_no_finds() {
    let mut game = Game::in_run(5, 1);
    game.now.place = Place::Cleared;
    for _ in 0..20 {
        let (seconds, outing) = game.until_it_goes();
        assert_eq!(outing.find, None);
        assert!(seconds <= 18 * 60, "as often as in any dungeon");
        game.now.out = None;
    }
    assert_eq!(game.step(true), Some(Outing { find: None }), "not even for a developer");
}

#[test]
fn one_find_a_day_outside() {
    let mut game = Game::new(5);
    game.settle();
    let today = game.kept.day_find;
    assert_eq!(game.until_it_goes().1.find, Some(Slot::Day));
    assert_eq!(game.collects().map(|find| find.item), Some(today.item));
    for _ in 0..5 {
        assert_eq!(game.until_it_goes().1.find, None, "the day has no other");
        game.now.out = None;
    }
    game.now.today = Some(DAY + 1);
    assert_eq!(game.until_it_goes().1.find, Some(Slot::Day));
}

#[test]
fn a_day_loaded_again_has_the_same_find() {
    let mut game = Game::new(5);
    game.settle();
    let mut again = Game::new(5);
    again.settle();
    assert_eq!(game.kept, again.kept, "not saved: drawn the same");
    let mut later = game.clone();
    later.now.cap = 60;
    assert_eq!(later.step(false), None);
    assert_eq!(later.kept, game.kept, "saved: it stays as it was");
}

#[test]
fn a_clock_set_back_or_forward_is_another_day_as_with_the_rifts() {
    let mut game = Game::new(5);
    game.settle();
    for day in [DAY + 1, DAY - 400, DAY] {
        game.kept.day_find.state = State::Collected;
        game.now.today = Some(day);
        game.settle();
        assert_eq!((game.kept.day, game.kept.day_find.state), (day, State::Waiting));
    }
}

#[test]
fn without_a_date_there_is_no_new_find_and_the_old_one_stays() {
    let mut game = Game::new(5);
    game.settle();
    let kept = game.kept;
    game.now.today = None;
    assert_eq!(game.step(true), Some(Outing { find: Some(Slot::Day) }));
    assert_eq!(game.kept, kept);
    let mut never = Game::new(5);
    never.now.today = None;
    assert_eq!(never.step(true), Some(Outing { find: None }));
}

#[test]
fn midnight_on_the_way_to_a_find_doesnt_take_it() {
    let mut game = Game::new(5);
    game.settle();
    let promised = game.kept.day_find.item;
    game.until_it_goes();
    game.now.today = Some(DAY + 1);
    assert_eq!(game.step(false), None);
    assert_eq!(game.collects().map(|find| find.item), Some(promised));
    game.settle();
    assert_eq!((game.kept.day, game.kept.day_find.state), (DAY + 1, State::Waiting), "then the new day's");
}

#[test]
fn a_daily_find_is_simple_nine_times_in_ten() {
    let simple = ids(Game::rules().simple.items.iter().map(|i| i.item.as_str()));
    let treasure = (0..4000)
        .filter(|&owner| {
            let mut game = Game::new(owner);
            game.settle();
            assert_eq!(game.kept.day_find.state, State::Waiting);
            !simple.contains(&game.kept.day_find.item)
        })
        .count();
    assert!((340..460).contains(&treasure), "about 10 %: {treasure} of 4000");
}

#[test]
fn it_runs_off_every_hour_outside_and_every_quarter_of_an_hour_in_a_dungeon() {
    for (mut game, minutes) in [(Game::new(5), 60), (Game::in_run(5, 1), 15)] {
        game.step(false);
        let times: Vec<u32> = (0..200)
            .map(|_| {
                let (seconds, _) = game.until_it_goes();
                game.collects();
                game.now.out = None;
                seconds
            })
            .collect();
        let whole = minutes * 60;
        assert!(times.iter().all(|t| (whole * 80 / 100..=whole * 120 / 100).contains(t)), "within a fifth");
        let mean = times.iter().sum::<u32>() / 200;
        assert!((whole * 97 / 100..whole * 103 / 100).contains(&mean), "{mean} s, want about {whole}");
        assert!(times.iter().any(|t| *t != times[0]), "not like a clock");
    }
}

#[test]
fn a_small_gesture_every_half_hour_or_so_wherever_they_walk() {
    let mut game = Game::new(7);
    let next = |game: &Game| Game::rules().next(&game.now, &game.kept, None, false);
    let varies = u32::from(next(&game).gesture_varies) * 60;
    // The game starts the seconds anywhere in what it varies by (finds.cpp `gestured`).
    for (head_start, wait) in [(0, 36 * 60), (varies / 2, 30 * 60), (varies, 24 * 60)] {
        game.kept.since_gesture = head_start;
        while !next(&game).gesture {
            game.kept.since_gesture += 1;
        }
        assert_eq!(game.kept.since_gesture - head_start, wait, "within a fifth of 30 minutes");
        game.now.place = Place::Cleared;
        assert!(next(&game).gesture);
    }
}

#[test]
fn time_outside_and_in_a_dungeon_adds_up() {
    let mut game = Game::new(5);
    game.settle();
    let hour = game.clone().until_it_goes().0;
    game.kept.walked_outside = hour / 2;
    game.now.place = Place::Cleared;
    let rest = game.until_it_goes().0;
    assert!(
        rest.abs_diff(hour / 8) <= 1,
        "half an hour outside is half of a dungeon's quarter: {rest} s of {hour}"
    );
}

#[test]
fn it_doesnt_run_off_while_it_is_out() {
    let mut game = Game::in_run(5, 1);
    game.until_it_goes();
    game.kept.walked_dungeon = 10_000;
    assert_eq!(game.step(true), None);
}

/// The first find of `games` saves with outfits, and how many of a hundred are props.
fn props_in_a_hundred(games: u32, start: impl Fn(&mut Game)) -> usize {
    let props = (0..games).filter(|&owner| {
        let mut game = Game::new(owner);
        game.props = Some(Collection::empty());
        start(&mut game);
        game.settle();
        let first = if game.kept.finds_run == 0 { game.kept.day_find } else { game.kept.run_finds[0] };
        prop_finds::prop_of(first.item).is_some()
    });
    props.count() * 100 / games as usize
}

#[test]
fn with_outfits_some_finds_are_props() {
    let in_runs = props_in_a_hundred(4000, |game| game.now.place = Place::Run { dungeon: WOODS, number: 1 });
    assert!((9..=12).contains(&in_runs), "12 to the others' 100: {in_runs} %");
    let outside = props_in_a_hundred(4000, |_| ());
    assert!((4..=6).contains(&outside), "5 % of the days: {outside} %");
}

#[test]
fn a_run_and_the_day_never_have_the_same_prop() {
    let mut both = 0;
    for owner in 0..30_000 {
        let mut game = Game::new(owner);
        // (two missing props: a second draw would often fall on the first)
        let mut props = Collection::empty();
        (2..100).for_each(|prop| props.expect(prop_finds::item_of(prop)));
        game.props = Some(props);
        game.settle();
        game.now.place = Place::Run { dungeon: WOODS, number: 1 };
        game.settle();
        let mut found: Vec<u16> = run_finds(&game).into_iter().chain([game.kept.day_find.item]).collect();
        found.retain(|&item| prop_finds::prop_of(item).is_some());
        if found.len() == 2 {
            assert_ne!(found[0], found[1], "owner {owner}");
            both += 1;
        }
    }
    assert!(both > 100, "{both}");
}

#[test]
fn every_item_of_the_list_is_the_games_and_some_come_at_every_cap() {
    let names = Names::builtin().unwrap();
    let simple = &Game::rules().simple;
    for i in &simple.items {
        assert!(names.items.id(&i.item).is_some(), "{}", i.item);
    }
    for cap in 1..=100 {
        assert!(simple.at_cap(cap).items.len() >= 4, "cap {cap}");
    }
}

#[test]
fn numbers_that_cant_work_are_refused() {
    let text = include_str!("../../../../src/follower_finds.json");
    for (from, to) in [
        ("\"outside\": 60", "\"outside\": 0"),
        ("\"gesture\": 30", "\"gesture\": 0"),
        ("\"vary_percent\": 20", "\"vary_percent\": 100"),
        ("\"run_finds\": 3", "\"run_finds\": 4"),
        ("\"champion\"", "\"best\""),
    ] {
        assert!(text.contains(from));
        assert!(Rules::from_json(&text.replace(from, to)).is_err(), "{to}");
    }
}
