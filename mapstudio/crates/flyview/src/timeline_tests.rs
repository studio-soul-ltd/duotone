//! Tests of `timeline.rs` (kept beside it so the module stays short).

use super::*;
use crate::crowd::TILE_TIME;
use crate::ground::Ground;
use crate::model::{collision, Tile};
use crate::people::Person;

const PROLOGUE: &str = r#"{
  "format": 1, "kind": "prologue", "duration": 12, "zones": [427],
  "camera": { "keys": [ { "t": 0, "eye": [0, 10, 20], "look": [0, 0, 0] },
                        { "t": 10, "eye": [4, 6, 12], "look": [4, 0, 4] } ] },
  "actors": [
    { "id": "nate", "role": "boy", "model": 231, "at": [2, 2], "facing": "up",
      "moves": [ { "t": 1, "do": "walk", "path": [[2, 0]], "speed": 2 },
                 { "t": 3, "do": "turn", "facing": "right" },
                 { "t": 4, "do": "hop" } ] },
    { "id": "rosa", "role": "girl", "model": 240, "at": [5, 2] },
    { "id": "pika", "role": "pokemon", "model": 4121, "at": [6, 2],
      "moves": [ { "t": 0, "do": "step", "for": 8 } ] }
  ],
  "cards": [ { "t": 1, "for": 3, "kind": "presents" },
             { "t": 4.5, "for": 3, "kind": "based_on" },
             { "t": 8, "for": 2, "fade": 0.4, "kind": "logo" } ],
  "music": [ { "t": 0, "seq": "SEQ_BGM_SW_C_12", "fade_in": 1 } ],
  "fade_out": 1,
  "choice": { "t": 10, "for": 2,
              "after": { "boy": [ { "actor": "nate", "t": 0, "do": "walk", "path": [[2, 1]] } ],
                         "girl": [ { "actor": "rosa", "t": 0.5, "do": "hop" } ] } }
}"#;

fn prologue() -> Timeline {
    Timeline::parse(PROLOGUE).unwrap()
}

#[test]
fn a_good_file_reads() {
    let t = prologue();
    assert_eq!(t.kind, Kind::Prologue);
    assert_eq!(t.actors.len(), 3);
    assert_eq!(t.cards[1].kind, CardKind::BasedOn);
    assert_eq!(t.skip_to(), 10.0);
    assert_eq!(t.actors[1].facing, Facing::Down, "facing defaults to down");
    assert!(matches!(t.actors[0].moves[0].action, Action::Walk { speed: Some(s), .. } if s == 2.0));
}

/// The file with one change made by `f` to its JSON.
fn changed(f: impl FnOnce(&mut serde_json::Value)) -> Result<Timeline, String> {
    let mut v: serde_json::Value = serde_json::from_str(PROLOGUE).unwrap();
    f(&mut v);
    Timeline::parse(&v.to_string())
}

#[test]
fn read_gives_each_problem_on_its_own() {
    let mut v: serde_json::Value = serde_json::from_str(PROLOGUE).unwrap();
    v["format"] = 2.into();
    v["music"][0]["seq"] = "town".into();
    let p = Timeline::read(&v.to_string()).err().unwrap();
    assert_eq!(p.len(), 2, "{p:?}");
    assert!(p[0].contains("format 2") && p[1].contains("SEQ_"), "{p:?}");
    assert_eq!(Timeline::parse(&v.to_string()).err().unwrap(), p.join("; "));
    // a file that isn't the format at all: serde's one message
    assert_eq!(Timeline::read("{}").err().unwrap().len(), 1);
}

#[test]
fn bad_files_are_refused_with_a_reason() {
    // Rust note: `Box<dyn FnOnce(…)>` holds closures of different types in one list.
    type Change = Box<dyn FnOnce(&mut serde_json::Value)>;
    let cases: Vec<(&str, Change)> = vec![
        ("format", Box::new(|v| v["format"] = 2.into())),
        ("go up", Box::new(|v| v["camera"]["keys"][1]["t"] = 0.into())),
        ("needs a choice", Box::new(|v| v["choice"] = serde_json::Value::Null)),
        ("has no choice", Box::new(|v| v["kind"] = "opener".into())),
        ("still shows", Box::new(|v| v["cards"][2]["for"] = 3.into())),
        ("same time", Box::new(|v| v["cards"][1]["t"] = 3.into())),
        ("before the one before", Box::new(|v| v["actors"][0]["moves"][1]["t"] = 1.5.into())),
        (
            "still running at the choice",
            Box::new(|v| v["actors"][1]["moves"] = serde_json::json!([{"t": 9.9, "do": "hop"}])),
        ),
        ("girl actor", Box::new(|v| v["actors"][1]["role"] = "extra".into())),
        ("no actor \"bob\"", Box::new(|v| v["choice"]["after"]["boy"][0]["actor"] = "bob".into())),
        ("SEQ_", Box::new(|v| v["music"][0]["seq"] = "town".into())),
        ("used twice", Box::new(|v| v["actors"][2]["id"] = "nate".into())),
        ("rest", Box::new(|v| v["camera"]["keys"][1]["t"] = 11.into())),
    ];
    for (want, f) in cases {
        let e = changed(f).expect_err(want);
        assert!(e.contains(want), "{want}: {e}");
    }
    // unknown fields (a typo, or words for a card) are refused too: on an actor, in a move, in a
    // move that has no fields of its own, and in a choice's tail
    let unknown: Vec<(&str, Change)> = vec![
        ("modle", Box::new(|v| v["actors"][0]["modle"] = 3.into())),
        ("sped", Box::new(|v| v["actors"][0]["moves"][0]["sped"] = 2.into())),
        ("for", Box::new(|v| v["actors"][0]["moves"][2]["for"] = 2.into())),
        ("words", Box::new(|v| v["choice"]["after"]["girl"][0]["words"] = "hi".into())),
        ("words", Box::new(|v| v["cards"][0]["words"] = "hi".into())),
        ("name", Box::new(|v| v["leave_out"] = serde_json::json!([{"zone": 427, "id": 2, "name": "x"}]))),
        ("sped", Box::new(|v| v["extras"] = serde_json::json!([{"model": 9, "path": [[0, 7]], "sped": 2}]))),
    ];
    for (field, f) in unknown {
        let e = changed(f).expect_err(field);
        assert!(e.contains(&format!("unknown field `{field}`")), "{field}: {e}");
    }
}

#[test]
fn actors_walk_turn_hop_and_step() {
    let t = prologue();
    let nate = |s: f32| t.sample(s, None).actors[0];
    assert_eq!((nate(0.5).figure.x, nate(0.5).figure.z, nate(0.5).facing), (2.0, 2.0, 0));
    // walking north at 2 tiles a second: halfway at 1.5 s, with its feet moving
    let mid = nate(1.5);
    assert!(
        (mid.figure.z - 1.0).abs() < 1e-5 && mid.figure.dir == (0.0, -1.0) && mid.figure.step != 0,
        "{mid:?}"
    );
    // arrived, standing
    let done = nate(2.5);
    assert_eq!((done.figure.z, done.figure.step), (0.0, 0));
    // turned east at 3 s, hopping at 4.15 s, down again after
    assert_eq!(nate(3.5).facing, 3);
    assert!(nate(4.15).figure.lift > HOP_HEIGHT * 0.9);
    assert_eq!(nate(4.5).figure.lift, 0.0);
    // the Pokémon plays its walk cycle in place
    let steps: Vec<usize> = (0..8).map(|i| t.sample(i as f32 * 0.07, None).actors[2].figure.step).collect();
    assert!(steps.iter().any(|&s| s != 0) && t.sample(0.5, None).actors[2].figure.x == 6.0);
}

#[test]
fn cards_and_music_by_time() {
    let t = prologue();
    assert!(t.sample(0.5, None).cards.is_empty());
    assert_eq!(t.sample(2.5, None).cards, vec![(CardKind::Presents, 1.0)]);
    assert_eq!(t.sample(6.0, None).cards[0].0, CardKind::BasedOn);
    assert_eq!(t.sample(9.0, None).cards[0].0, CardKind::Logo);
    let start = t.music_between(-1.0, 0.0, None);
    assert_eq!(start, vec![Cue::Play { t: 0.0, seq: "SEQ_BGM_SW_C_12".into(), fade_in: 1.0 }]);
    assert!(t.music_between(0.0, 100.0, None).is_empty(), "no end before the pick: no fade");
    let pick = Some(Pick { who: Role::Girl, at: 11.0 });
    assert_eq!(t.music_between(0.0, 100.0, pick), vec![Cue::FadeOut { t: 12.0, secs: 1.0 }]);
}

#[test]
fn a_hush_and_a_cry_are_cues_in_time_order() {
    let mut t = prologue();
    t.music_out = vec![crate::timeline::MusicOut { t: 6.0, length: 1.5 }];
    t.cries = vec![crate::timeline::Cry { t: 7.0, species: 483 }];
    let cues = t.music_between(-1.0, 8.0, None);
    assert_eq!(
        cues,
        vec![
            Cue::Play { t: 0.0, seq: "SEQ_BGM_SW_C_12".into(), fade_in: 1.0 },
            Cue::FadeOut { t: 6.0, secs: 1.5 },
            Cue::Cry { t: 7.0, species: 483 },
        ]
    );
    assert_eq!(t.music_between(6.5, 8.0, None), vec![Cue::Cry { t: 7.0, species: 483 }]);
    t.cries[0].species = 0;
    assert!(t.problems().iter().any(|p| p.contains("cry")), "{:?}", t.problems());
}

#[test]
fn the_choice_waits_then_plays_the_picks_tail() {
    let t = prologue();
    assert_eq!(t.phase(5.0, None), Phase::Playing);
    assert_eq!(t.phase(50.0, None), Phase::Choosing, "it waits for the pick");
    let boy = Some(Pick { who: Role::Boy, at: 10.5 });
    assert_eq!(t.phase(11.0, boy), Phase::After(Role::Boy));
    assert_eq!(t.phase(12.5, boy), Phase::Done);
    // Nate walks a tile south after his pick; Rosa doesn't move
    let s = t.sample(12.4, boy);
    assert!((s.actors[0].figure.z - 1.0).abs() < 1e-5, "{:?}", s.actors[0]);
    assert_eq!(t.sample(12.4, boy).actors[1].figure.lift, 0.0);
    // after the girl's pick Rosa hops; Nate stays where the flight left him
    let girl = Some(Pick { who: Role::Girl, at: 10.0 });
    assert!(t.sample(10.65, girl).actors[1].figure.lift > 0.0);
    assert_eq!(t.sample(10.65, girl).actors[0].figure.z, 0.0);
    // the Pokémon stands still during the tail (its step loop ended at 8 s)
    assert_eq!(t.sample(10.7, girl).actors[2].figure.step, 0);
    // the camera rests on its last key during the choice
    assert_eq!(t.sample(10.0, None).camera, t.sample(30.0, None).camera);
}

#[test]
fn a_tail_starts_where_the_flight_left_the_actor() {
    // Nate ends the flight at (2, 0): a walk to (2, 3) at 2 tiles a second takes 1.5 s from
    // there (0.5 s from where he started), so a hop at 1 s comes too early
    let e = changed(|v| {
        v["choice"]["after"]["boy"] = serde_json::json!([
            {"actor": "nate", "t": 0, "do": "walk", "path": [[2, 3]], "speed": 2},
            {"actor": "nate", "t": 1, "do": "hop"}
        ]);
    })
    .expect_err("the hop comes during the walk");
    assert!(e.contains("nate after the boy pick: the move at 1 starts before"), "{e}");
    assert_eq!(prologue().actors[0].at_the_choice(), [2.0, 0.0]);
}

#[test]
fn the_same_moment_is_the_same_whatever_came_before() {
    let t = prologue();
    let pick = Some(Pick { who: Role::Boy, at: 10.2 });
    let forward: Vec<Sample> = (0..130).map(|i| t.sample(i as f32 * 0.1, pick)).collect();
    for i in (0..130).rev() {
        assert_eq!(t.sample(i as f32 * 0.1, pick), forward[i]);
    }
}

#[test]
fn co_op_recasts_the_two() {
    let mut t = prologue();
    t.cast(Role::Girl, 231);
    assert_eq!(t.actors[1].model, 231);
    assert_eq!(t.actors[0].model, 231);
}

/// Floor everywhere in 0..8 × 0..8 except a wall at (2, 1).
struct Yard;
impl Ground for Yard {
    fn tile(&self, x: i32, z: i32) -> Option<Tile> {
        if !(0..8).contains(&x) || !(0..8).contains(&z) {
            return None;
        }
        Some(Tile::new(0, if (x, z) == (2, 1) { collision::BLOCKED } else { collision::FLOOR }))
    }
    fn height(&self, x: i32, z: i32) -> Option<f32> {
        self.tile(x, z).map(|_| 0.0)
    }
}

#[test]
fn actors_stay_on_walkable_tiles() {
    let t = prologue();
    let p = t.ground_problems(&Yard);
    // Nate walks from (2, 2) to (2, 0) through the wall, and back after his pick
    assert_eq!(p.len(), 2, "{p:?}");
    assert!(p[0].contains("nate") && p[0].contains("(2, 1)"));
    let mut moved = t.clone();
    moved.actors[1].at = [9.0, 9.0];
    assert!(moved.ground_problems(&Yard).iter().any(|s| s.contains("rosa: stands on tile (9, 9)")));
}

#[test]
fn a_run_is_quicker_and_shows_running() {
    let t = changed(|v| {
        v["actors"][1]["moves"] = serde_json::json!([{"t": 1, "do": "walk", "path": [[5, 6]], "run": true}]);
    })
    .unwrap();
    let rosa = |s: f32| t.sample(s, None).actors[1].figure;
    // 4 tiles at the running pace (7.5 a second): past halfway after 0.3 s, there after 0.54 s
    assert!(rosa(1.3).z > 4.2 && rosa(1.3).run, "{:?}", rosa(1.3));
    assert_eq!((rosa(1.6).z, rosa(1.6).run), (6.0, false), "arrived: standing, not running");
    assert!(!t.sample(1.5, None).actors[0].figure.run, "a walk is not a run");
}

#[test]
fn nobody_walks_through_anybody() {
    // Rosa (5, 2) walks east through Pikachu's tile (6, 2)
    let e = changed(|v| {
        v["actors"][1]["moves"] = serde_json::json!([{"t": 1, "do": "walk", "path": [[7, 2]]}]);
    })
    .expect_err("Rosa walks through Pikachu");
    assert!(e.contains("rosa and pika are both on tile (6, 2) at 1.03 s"), "{e}");
    // an extra crossing Nate's walk while he walks it
    let e = changed(|v| {
        v["extras"] = serde_json::json!([{"model": 9, "path": [[0, 1], [4, 1]], "speed": 2}]);
    })
    .expect_err("the extra meets Nate");
    assert!(e.contains("nate and extra 0 (model 9) are both on tile"), "{e}");
    // an extra that keeps off Rosa through the flight (she comes to (5, 2) at 9.77 s, while it
    // is walking away), but whose path goes over her tile while the pick waits (and, picked at
    // once, in the tail)
    let e = changed(|v| {
        v["extras"] = serde_json::json!([{"model": 9, "path": [[5, 7], [5, 2]]}]);
        v["actors"][1]["at"] = serde_json::json!([5, 0]);
        v["actors"][1]["moves"] =
            serde_json::json!([{"t": 9.5, "do": "walk", "path": [[5, 2]], "speed": 7.5}]);
    })
    .expect_err("the extra's path crosses Rosa's tile after the choice");
    assert!(!e.contains("at 9.") && !e.contains("at 10.0"), "nothing in the flight: {e}");
    assert!(e.ends_with("extra 0 (model 9) walks onto tile (5, 2), where rosa is after the choice"), "{e}");
    // apart, everyone is fine (the file the other tests read)
    assert!(prologue().problems().is_empty());
}

#[test]
fn the_zones_own_people_can_be_left_out() {
    let t = changed(|v| v["leave_out"] = serde_json::json!([{"zone": 427, "id": 2}])).unwrap();
    let person = |zone, id| Person { zone, id, model: 9, movement: 0, facing: 1, x: 0, z: 0, flag: 0 };
    let mut people = vec![person(427, 1), person(427, 2), person(437, 2)];
    t.leave_out_of(&mut people).unwrap();
    assert_eq!(people, vec![person(427, 1), person(437, 2)], "only zone 427's id 2 goes");
    let e = t.leave_out_of(&mut people).expect_err("it isn't there any more");
    assert!(e.contains("zone 427 has no person with id 2"), "{e}");
    // naming someone twice is a slip
    let twice =
        changed(|v| v["leave_out"] = serde_json::json!([{"zone": 427, "id": 1}, {"zone": 427, "id": 1}]));
    let e = twice.unwrap().leave_out_of(&mut people).expect_err("named twice");
    assert!(e.contains("zone 427 id 1 is named twice"), "{e}");
    // somebody only some builds have
    let some = changed(|v| {
        v["leave_out"] = serde_json::json!([{"zone": 427, "id": 1, "if_there": true}, {"zone": 427, "id": 96, "if_there": true}]);
    });
    some.unwrap().leave_out_of(&mut people).unwrap();
    assert_eq!(people, vec![person(437, 2)], "the one who is there goes");
}

/// The project's own opening files read and pass every check that needs no town: nobody walks
/// through anybody (Playwright's note 5, 2026-12-09), and in the prologue every move is done by
/// the choice with Nate's turn the last of them (note 4).
#[test]
fn the_projects_openings_are_good() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../src/opening");
    // the public export publishes these crates but not the opening files
    if !dir.is_dir() {
        eprintln!("no src/opening: skipped");
        return;
    }
    for name in ["prologue.json", "opener.json"] {
        let t = Timeline::load(&dir.join(name)).unwrap();
        assert!(t.problems().is_empty(), "{name}: {:?}", t.problems());
    }
    let t = Timeline::load(&dir.join("prologue.json")).unwrap();
    let nate = t.actors.iter().find(|a| a.id == "nate").unwrap();
    let turn = nate.moves.last().expect("Nate turns");
    assert!(matches!(turn.action, Action::Turn { facing: Facing::Down }));
    for a in &t.actors {
        let (done, _) = moves_end(a.at, &a.moves);
        assert!(done <= turn.t, "{}'s moves end after Nate turns", a.id);
    }
    assert_eq!(nate.moves.len(), 1, "Nate does nothing before his turn");
}

#[test]
fn an_actor_can_leave_at_a_door() {
    // an opener (no choice): Nate walks two tiles north and goes in at 3 s
    let opener = |f: &dyn Fn(&mut serde_json::Value)| {
        changed(|v| {
            v["kind"] = "opener".into();
            v.as_object_mut().unwrap().remove("choice");
            f(v);
        })
    };
    let t = opener(&|v| {
        v["actors"][0]["moves"] = serde_json::json!([{"t": 1, "do": "walk", "path": [[2, 0]], "speed": 2}]);
        v["actors"][0]["leave"] = 3.into();
    })
    .unwrap();
    let here = |at: f32| t.sample(at, None).actors.iter().map(|a| a.index).collect::<Vec<_>>();
    assert_eq!(here(2.9), vec![0, 1, 2]);
    assert_eq!(here(3.0), vec![1, 2]);
    assert_eq!(here(11.0), vec![1, 2]);
    // leaving before its walk is over, before it appears, after the end: refused
    let busy = opener(&|v| v["actors"][0]["leave"] = 1.5.into());
    assert!(busy.unwrap_err().contains("nate: a move is still running when it leaves"));
    let early = opener(&|v| {
        v["actors"][1]["appear"] = 2.into();
        v["actors"][1]["leave"] = 2.into();
    });
    assert!(early.unwrap_err().contains("rosa: leave must be after it appears and by the end"));
    let late = opener(&|v| v["actors"][1]["leave"] = 12.5.into());
    assert!(late.unwrap_err().contains("rosa: leave must be after it appears"));
    // with a choice (the prologue) nobody leaves: the pick needs both on screen
    let picked = changed(|v| v["actors"][1]["leave"] = 5.into());
    assert!(picked.unwrap_err().contains("rosa: an actor of a timeline with a choice can't leave"));
    // once gone it is on no tile: Rosa may walk onto where Nate went in
    let ok = opener(&|v| {
        v["actors"][0]["moves"] = serde_json::json!([]);
        v["actors"][0]["leave"] = 1.into();
        v["actors"][1]["moves"] = serde_json::json!([{"t": 2, "do": "walk", "path": [[2, 2]]}]);
    });
    assert!(ok.is_ok(), "{ok:?}");
}

#[test]
fn an_actor_can_come_in_later() {
    // Rosa appears at 2 s (out of a door) and walks a tile north at 3 s
    let t = changed(|v| {
        v["actors"][1]["appear"] = 2.into();
        v["actors"][1]["moves"] = serde_json::json!([{"t": 3, "do": "walk", "path": [[5, 1]]}]);
    })
    .unwrap();
    // before then she isn't in the sample at all (the others keep their numbers)
    let here = |at: f32| t.sample(at, None).actors.iter().map(|a| a.index).collect::<Vec<_>>();
    assert_eq!(here(1.9), vec![0, 2]);
    assert_eq!(here(2.0), vec![0, 1, 2]);
    assert_eq!(here(11.0), vec![0, 1, 2]);
    // a move before it appears, or appearing after the choice, is refused
    let early = changed(|v| {
        v["actors"][1]["appear"] = 2.into();
        v["actors"][1]["moves"] = serde_json::json!([{"t": 1, "do": "hop"}]);
    });
    assert!(early.unwrap_err().contains("rosa: a move starts before it appears"));
    let late = changed(|v| v["actors"][1]["appear"] = 10.5.into());
    assert!(late.unwrap_err().contains("rosa: appear must be inside the flight"));
    // before it appears it is on no tile: Pikachu comes in at 4 s on the tile Rosa started on
    // (she has walked off it by 1.6 s)
    let ok = changed(|v| {
        v["actors"][2]["at"] = serde_json::json!([5, 2]);
        v["actors"][2]["appear"] = 4.into();
        v["actors"][2]["moves"] = serde_json::json!([]);
        v["actors"][1]["moves"] = serde_json::json!([{"t": 1, "do": "walk", "path": [[5, 4]]}]);
    });
    assert!(ok.is_ok(), "{ok:?}");
}

#[test]
fn nobody_goes_faster_than_a_run() {
    let fast = changed(|v| v["actors"][0]["moves"][0]["speed"] = 8.into());
    assert!(fast.unwrap_err().contains("nate: the walk at 1 needs tiles and a speed above 0, at most 7.5"));
    let fast =
        changed(|v| v["extras"] = serde_json::json!([{"model": 9, "path": [[0, 7], [3, 7]], "speed": 9}]));
    assert!(fast.unwrap_err().contains("extra 0: needs tiles and a speed above 0, at most 7.5"));
    // a run without a speed goes at the running pace; the walking pace is 1 / TILE_TIME
    let run = Action::Walk { path: vec![[0.0, 0.0]], speed: None, run: true };
    assert_eq!(run.pace(), Some(RUN_SPEED));
    assert_eq!(Action::Hop {}.pace(), None);
    assert!((WALK_SPEED - 1.0 / TILE_TIME).abs() < 1e-5);
}

#[test]
fn extras_paths_never_meet() {
    // two extras whose paths cross at (3, 7): they would meet some time while the pick waits
    let e = changed(|v| {
        v["extras"] = serde_json::json!([{"model": 9, "path": [[0, 7], [5, 7]]},
                                          {"model": 9, "path": [[3, 5], [3, 7]], "offset": 0.5}]);
    })
    .expect_err("crossing paths");
    assert!(e.contains("extra 0 (model 9) and extra 1 (model 9): their paths share tile (3, 7)"), "{e}");
}

#[test]
fn kinds_and_phases_have_the_apps_names() {
    assert_eq!((Kind::Prologue.name(), Kind::Opener.name()), ("prologue", "opener"));
    let names: Vec<&str> =
        [Phase::Playing, Phase::Choosing, Phase::After(Role::Boy), Phase::After(Role::Girl), Phase::Done]
            .into_iter()
            .map(Phase::name)
            .collect();
    assert_eq!(names, ["playing", "choosing", "after_boy", "after_girl", "done"]);
}

#[test]
fn a_bird_that_walks_then_flies_is_measured_from_where_it_took_off() {
    let mut v: serde_json::Value = serde_json::from_str(PROLOGUE).unwrap();
    v["actors"].as_array_mut().unwrap().push(serde_json::json!({
        "id": "pidove", "role": "pokemon", "model": 4668, "at": [5, 5],
        "moves": [ { "t": 1, "do": "walk", "path": [[7, 5]], "speed": 2 },
                   { "t": 3, "do": "fly", "to": [30, 5] } ] }));
    let t = Timeline::parse(&v.to_string()).unwrap();
    let bird = |s: f32| t.sample(s, None).actors.into_iter().find(|a| a.index == 3).unwrap();
    assert_eq!(bird(2.0).figure.aloft, None, "walking: on the ground");
    // flying: from the tile it took off from, where its walk ended, not where it started
    assert_eq!(bird(3.5).figure.aloft, Some(Aloft { from: [7.0, 5.0], perch: 0.0 }));
}

/// The test file with a Pidove on a perch at (9, 9) (off the yard: a railing) that hops, then
/// flies away to `to` at 5 s.
fn with_a_bird(to: [f32; 2]) -> serde_json::Value {
    let mut v: serde_json::Value = serde_json::from_str(PROLOGUE).unwrap();
    v["actors"].as_array_mut().unwrap().push(serde_json::json!({
        "id": "pidove", "role": "pokemon", "model": 4668, "at": [9, 9], "perch": 1,
        "moves": [ { "t": 2, "do": "hop" },
                   { "t": 5, "do": "fly", "to": to, "height": 4, "speed": 6 } ] }));
    v
}

#[test]
fn a_bird_perches_then_flies_away() {
    let t = Timeline::parse(&with_a_bird([20.0, -10.0]).to_string()).unwrap();
    let bird = |s: f32| t.sample(s, None).actors.into_iter().find(|a| a.index == 3);
    // on its perch: a tile above the ground, off it for the checks, and its tile not walked on
    let sat = bird(4.0).unwrap();
    assert_eq!(sat.figure.lift, 0.0);
    assert_eq!(sat.figure.aloft, Some(Aloft { from: [9.0, 9.0], perch: TILE_UNITS }));
    assert_eq!(sat.figure.rise(), TILE_UNITS);
    // perched and flying, it is measured from its own tile, not the ground under it
    assert_eq!(bird(6.0).unwrap().figure.aloft.map(|a| a.from), Some([9.0, 9.0]));
    assert_eq!(t.sample(4.0, None).actors[0].figure.aloft, None, "one on the ground");
    assert!(!t.ground_problems(&Yard).iter().any(|p| p.contains("pidove")));
    // flying: climbing (quickly at first), moving toward (20, -10), flapping
    let (a, b) = (bird(5.3).unwrap().figure, bird(6.5).unwrap().figure);
    assert!(a.lift > 0.0 && b.lift > a.lift && b.lift <= 4.0 * TILE_UNITS, "{a:?} {b:?}");
    assert!(b.x > a.x && a.x > 9.0 && b.z < a.z, "{a:?} {b:?}");
    // no leap at take-off: a frame (1/30 s) in, it has climbed well under a quarter tile
    assert!(bird(5.0 + 1.0 / 30.0).unwrap().figure.lift < 0.25 * TILE_UNITS);
    assert_ne!(
        bird(5.30).unwrap().figure.step,
        bird(5.43).unwrap().figure.step,
        "the wings beat (one picture a 0.12 s)"
    );
    // a bird's bob: late in the flight it sinks while its wings go down (a beat's first
    // picture, from 3.36 s into the fly) and rises while they come up (the second, from 3.48)
    let lift = |s: f32| bird(s).unwrap().figure.lift;
    assert_eq!(bird(8.40).unwrap().figure.step % 2, 0, "wings down");
    assert!(lift(8.37) > lift(8.46), "sinks: {} {}", lift(8.37), lift(8.46));
    assert!(lift(8.49) < lift(8.58), "rises: {} {}", lift(8.49), lift(8.58));
    // 22 tiles at 6 a second: gone after 8.66 s
    assert!(bird(8.6).is_some() && bird(8.7).is_none());
    assert_eq!(t.sample(11.0, None).actors.len(), 3);
}

#[test]
fn a_bird_flies_over_people_but_not_after_it_has_gone() {
    // flying off over Pikachu's tile (6, 2) and ending there is no crossing: it is off the ground
    assert!(Timeline::parse(&with_a_bird([6.0, 2.0]).to_string()).is_ok());
    let refused = |f: &dyn Fn(&mut serde_json::Value)| {
        let mut v = with_a_bird([20.0, -10.0]);
        f(&mut v);
        Timeline::parse(&v.to_string()).expect_err("refused")
    };
    let e = refused(&|v| {
        v["actors"][3]["moves"][0] = serde_json::json!({"t": 2, "do": "walk", "path": [[9, 8]]});
    });
    assert!(e.contains("pidove: an actor on a perch doesn't walk"), "{e}");
    let e = refused(&|v| {
        v["actors"][3]["moves"].as_array_mut().unwrap().push(serde_json::json!({"t": 9.5, "do": "hop"}));
    });
    assert!(e.contains("pidove: the move at 9.5 comes after a fly"), "{e}");
    let e = refused(&|v| {
        v["choice"]["after"]["girl"] = serde_json::json!([{"actor": "pidove", "t": 0, "do": "hop"}]);
    });
    assert!(e.contains("pidove after the girl pick: it has flown away by then"), "{e}");
    let e = refused(&|v| v["actors"][3]["moves"][1]["speed"] = 0.into());
    assert!(e.contains("the fly at 5 needs a height not below 0 and a speed above 0"), "{e}");
    let e = refused(&|v| v["actors"][3]["perch"] = (-1).into());
    assert!(e.contains("perch must not be below 0"), "{e}");
    let e = refused(&|v| v["effects"] = serde_json::json!({"leaves": {"cout": 3}}));
    assert!(e.contains("cout"), "a misspelt leaves field: {e}");
    // an effect outside `effects` (the shape before 2026-12-16) is refused, not dropped
    let e = refused(&|v| v["leaves"] = serde_json::json!({}));
    assert!(e.contains("leaves"), "an effect at the top: {e}");
}

#[test]
fn a_door_opens_stays_open_then_shuts() {
    use crate::door::{Swing, DOOR_FPS};
    let d = DoorMove { at: [0.0, 0.0], open: 1.0, close: Some(3.0) };
    assert_eq!(d.pose(0.9, 8.0, 8.0), None, "shut before");
    assert_eq!(d.pose(1.1, 8.0, 8.0).map(|(s, _)| s), Some(Swing::Open));
    assert_eq!(d.pose(2.5, 8.0, 8.0), Some((Swing::Open, 8.0)), "held open at its last frame");
    let (s, f) = d.pose(3.0 + 2.0 / DOOR_FPS, 8.0, 8.0).unwrap();
    assert!(s == Swing::Close && (f - 2.0).abs() < 1e-3);
    assert_eq!(d.pose(3.0 + 9.0 / DOOR_FPS, 8.0, 8.0), None, "shut again");
    let stays = DoorMove { close: None, ..d };
    assert_eq!(stays.pose(50.0, 8.0, 8.0), Some((Swing::Open, 8.0)));
}

#[test]
fn a_clock_light_follows_the_hour_whichever_is_set_first() {
    let text = PROLOGUE.replacen(r#""zones": [427],"#, r#""zones": [427], "light": "clock","#, 1);
    let light = |t: &Timeline| t.plan().light.clone().unwrap();
    // December (winter): 18:00 is the evening, 19:00 the night; February (summer): 19:00 evening
    let mut a = Timeline::parse(&text).unwrap();
    a.set_month(12);
    a.set_hour(19);
    assert_eq!(light(&a), "night");
    let mut b = Timeline::parse(&text).unwrap();
    b.set_hour(19);
    b.set_month(2);
    assert_eq!(light(&b), "evening", "the hour kept, the light worked out again in the new season");
    b.set_season(crate::season::Season::Winter);
    assert_eq!(light(&b), "night");
    // a named light stays whatever the clock says
    let mut c = prologue();
    c.set_hour(19);
    c.set_month(12);
    assert_eq!(c.plan().light, prologue().plan().light);
}
