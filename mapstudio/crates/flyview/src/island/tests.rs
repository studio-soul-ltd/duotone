//! The island's tests: laid out from a layout, a frame's cards, picking, what's on screen,
//! culling. The ROM's pictures and parts are stood in for by made-up ones (crate::battlers and
//! crate::island::kit have the ROM tests).

use super::layout::{Decoration, PlaceKind, PlaceLayout, Resident, StationKind, StationLayout};
use super::*;
use crate::vec3::dot;
use duo_pocket::land::{Area, Rect};
use duo_pocket::{LandPlan, LandShape};
use place::Taken;
use ray::opaque_at;

/// An open land (nothing to clear) with `places` areas of 22 × 22 tiles in a row, 8 tiles apart
/// (as the plates once stood).
fn open_land(places: usize) -> LandPlan {
    let area = |k: u16| Area {
        kind: duo_pocket::types::PlaceKind::Meadow,
        rect: Rect { at: (k * 30, 0), size: (22, 22) },
    };
    let w = (places.max(1) as u16) * 30 - 8;
    LandPlan::new(LandShape { areas: (0..places as u16).map(area).collect(), ..LandShape::open((w, 22)) })
        .unwrap()
}

/// The camera over the first place, a medium zoom (a 1280 × 720 picture).
fn near(i: &Island) -> IsoCamera {
    i.over(0, 180.0, &i.bounds((1280, 720)))
}

/// A made-up picture `w` × `h`, drawn all over except a see-through column at its left edge.
fn pic(w: usize, h: usize) -> Texture {
    picture("p", w, h, |x, _| if x == 0 { [0; 4] } else { [200, 100, 50, 255] })
}

/// A layout of `places` meadows with `n` Pokémon each (ids from 1 up) and the four stations.
fn layout(places: usize, n: u32) -> Layout {
    Layout {
        places: (0..places as u32)
            .map(|p| PlaceLayout {
                kind: PlaceKind::Meadow,
                capacity: 16,
                members: (1..=n)
                    .map(|i| Resident { id: p * 100 + i, species: (i % 7) as u16 + 1, form: 0, spot: None })
                    .collect(),
                decorations: vec![Decoration { kind: "lamp".into(), tile: [10, 20], turn: 0 }],
            })
            .collect(),
        stations: vec![
            StationLayout { kind: StationKind::Farm, crop: Some(1), stat: None },
            StationLayout { kind: StationKind::Bench, crop: None, stat: None },
            StationLayout { kind: StationKind::Machine, crop: None, stat: Some("speed".into()) },
        ],
        stations_to_come: Vec::new(),
        land: Default::default(),
    }
}

fn island(places: usize, n: u32) -> Island {
    Island::new(layout(places, n), Kit::stand_ins(), open_land(places), |species, _| {
        (species != 7).then(|| pic(40, 50))
    })
    .unwrap()
}

#[test]
fn sixteen_pokemon_each_species_read_once() {
    let mut asked = Vec::new();
    let i = Island::new(layout(1, 16), Kit::stand_ins(), open_land(1), |s, _| {
        asked.push(s);
        Some(pic(40, 50))
    })
    .unwrap();
    assert_eq!(i.residents.len(), 16);
    asked.sort_unstable();
    asked.dedup();
    assert_eq!(asked.len(), 7, "seven species, each asked for once");
    // the same species shares one picture (the card layer uploads it once)
    let pikachus: Vec<_> = i.residents.iter().filter(|r| r.species == 1).collect();
    assert!(pikachus.len() > 1 && Arc::ptr_eq(&pikachus[0].pic, &pikachus[1].pic));
    // feet on the ground
    for r in &i.residents {
        let g = i.ground_at(r.foot[0] / TILE_UNITS, r.foot[2] / TILE_UNITS).unwrap();
        assert!((g - r.foot[1]).abs() < 1e-4);
    }
    assert_eq!(i.without_picture(), 0);
    // the place, the night sky, the land's plate and its chunk of obstacles (52 × 22 tiles: 4 × 2)
    // (and the machines' model: none placed, still one, drawn empty)
    assert_eq!(i.models().len(), 2 + 1 + i.land().chunks().len() + 1);
    assert_eq!(i.chunk_model(0), 3);
    assert!(i.triangles() > 50, "the fixed things: {}", i.triangles());
}

#[test]
fn a_species_without_a_picture_gets_the_stand_in() {
    let i = island(1, 16);
    // species 7 (ids 6 and 13) has no picture here
    assert_eq!(i.without_picture(), 2);
    assert!(i.residents.iter().filter(|r| r.stand_in).all(|r| r.species == 7));
}

#[test]
fn a_frame_has_every_pokemon_with_a_shadow_the_crops_and_the_signs() {
    let i = island(1, 16);
    let o = near(&i);
    let f = i.frame(0.0, &o, (1280, 720));
    assert_eq!(f.shown, vec![true]);
    // 16 Pokémon + 16 shadows + the crops on the farm's inner tiles + 3 signs
    let farm = i.places[0].fixed.iter().find(|f| f.part == "farm").unwrap();
    let crops = (farm.size.0 as usize - 2) * (farm.size.1 as usize - 2);
    assert_eq!(f.cards.len(), 16 * 2 + crops + 3);
    // later frames: the same pictures (Arcs), other corners
    let g = i.frame(0.7, &o, (1280, 720));
    for (a, b) in f.cards.iter().zip(&g.cards) {
        assert!(Arc::ptr_eq(&a.pic, &b.pic));
    }
    assert!(f.cards.iter().zip(&g.cards).any(|(a, b)| a.shape != b.shape), "they move");
    // the same moment twice is the same frame
    let h = i.frame(0.7, &o, (1280, 720));
    assert!(g.cards.iter().zip(&h.cards).all(|(a, b)| a.shape == b.shape));
}

#[test]
fn a_faded_pokemon_is_drawn_see_through_and_the_others_as_before() {
    let mut i = island(1, 3);
    let o = near(&i);
    // the Pokémon's cards (upright, from a resident's picture), by colour
    let colours = |i: &Island| -> Vec<[f32; 4]> {
        let f = i.frame(0.0, &o, (1280, 720));
        f.cards
            .iter()
            .filter(|c| i.residents.iter().any(|r| Arc::ptr_eq(&r.pic, &c.pic)))
            .filter_map(|c| match c.shape {
                CardShape::Upright { color, .. } => Some(color),
                CardShape::Shadow { .. } => None,
            })
            .collect()
    };
    let shade = [SHADE[0], SHADE[1], SHADE[2], 1.0];
    assert_eq!(colours(&i), vec![shade; 3]);
    // member 2 on its way; 99 isn't on the island (kept, does nothing)
    i.set_faded(HashSet::from([2, 99]));
    assert_eq!(colours(&i), vec![shade, FADED, shade]);
    assert!(i.faded().contains(&99));
    i.set_faded(HashSet::new());
    assert_eq!(colours(&i), vec![shade; 3]);
}

#[test]
fn the_idle_motion_stays_small_and_hops_now_and_then() {
    let i = island(1, 4);
    let r = &i.residents[0];
    let view = near(&i).view_at(r.foot);
    let (still, _) = Island::pokemon_card(r, 0.0, &view, 1.0);
    let mut lifts = 0;
    for k in 0..240 {
        let t = k as f32 * 0.05;
        let (c, lift) = Island::pokemon_card(r, t, &view, 1.0);
        assert!(lift <= HOP + 1e-4);
        if lift > 0.0 {
            lifts += 1;
        }
        // the bottom stays where the feet are (plus the hop); the top moves a little
        assert!((c[0][1] - r.foot[1] - lift).abs() < 1e-3);
        let top_move = sub(c[3], still[3]);
        assert!(
            dot(top_move, top_move).sqrt()
                < SWAY * 2.0 + HOP + r.pic.height as f32 * POKEMON_SCALE * BREATH * 2.0
        );
    }
    assert!(lifts > 0, "a hop in 12 s");
}

#[test]
fn a_tap_on_a_pokemon_picks_it_and_a_tap_on_the_sky_picks_none() {
    let i = island(1, 16);
    let size = (1280, 720);
    let o = IsoCamera::whole(&i.bounds(size));
    let on = i.on_screen(1.0, &o, size).members;
    assert_eq!(on.len(), 16);
    let mut picked = 0;
    let mut pokemon = 0;
    for m in &on {
        // the middle of its box, a little to the right of its see-through left column
        let [x, y, w, h] = m.rect;
        let pick = i.pick(1.0, &o, size, x + w * 0.5, y + h * 0.5);
        if pick.member.is_none() {
            // hidden there by a tree, station or decoration in front: the tap gives that
            assert!(pick.tile.is_some_and(|t| t.taken.is_some()), "{pick:?}");
            picked += 1;
        }
        if let Some(id) = pick.member {
            // a Pokémon in front may cover the middle of one behind: the front one is picked
            picked += 1;
            pokemon += 1;
            assert!(on.iter().any(|n| n.id == id));
            if id == m.id {
                continue;
            }
            let front = on.iter().find(|n| n.id == id).unwrap();
            assert!(front.rect[1] + front.rect[3] >= m.rect[1] + m.rect[3] - 1.0, "picked one behind");
        }
    }
    assert_eq!(picked, 16);
    // most taps land on a Pokémon (only a few stand behind something)
    assert!(pokemon >= 12, "only {pokemon} of 16 taps picked a Pokémon");
    // the sky (the top-left corner): no Pokémon, no tile
    assert_eq!(i.pick(1.0, &o, size, 2.0, 2.0), Pick::default());
}

#[test]
fn the_nearer_of_two_in_line_is_picked() {
    let eye = [0.0, 10.0, 100.0];
    let near = [[-5.0, 0.0, 50.0], [5.0, 0.0, 50.0], [5.0, 20.0, 50.0], [-5.0, 20.0, 50.0]];
    let dir = norm(sub([0.0, 10.0, 0.0], eye));
    let (d, u, v) = hit_card(eye, dir, &near).unwrap();
    assert!((d - 50.0).abs() < 1e-3 && (u - 0.5).abs() < 1e-4 && (v - 0.5).abs() < 1e-4);
    // a ray past its side misses; one going away misses
    assert!(hit_card(eye, norm(sub([20.0, 10.0, 0.0], eye)), &near).is_none());
    assert!(hit_card(eye, [0.0, 0.0, 1.0], &near).is_none());
}

#[test]
fn only_the_places_in_view_are_drawn() {
    let i = island(3, 16);
    assert_eq!(
        i.models().len(),
        3 + 2 + i.land().chunks().len() + 1,
        "three places, the sky, the plate, the chunks, the machines"
    );
    // close in on the first place: the third is out of view
    let size = (1280, 720);
    let b = i.bounds(size);
    let o = i.over(0, camera::ZOOM_MIN, &b);
    let f = i.frame(0.0, &o, size);
    assert!(f.shown[0] && !f.shown[2], "{:?}", f.shown);
    let cards_one = f.cards.len();
    // zoomed fully out, all three
    let g = i.frame(0.0, &IsoCamera::whole(&b), size);
    assert_eq!(g.shown, vec![true; 3]);
    assert!(g.cards.len() > cards_one);
    // Pokémon of a place out of view are neither drawn nor picked nor on screen
    let seen = i.on_screen(0.0, &i.over(0, 260.0, &b), size);
    let (on, stations) = (seen.members, seen.stations);
    assert!(on.iter().all(|m| m.place != 2));
    assert_eq!(stations.len(), 3);
    assert_eq!(stations[2].label, "SPEED MACHINE");
    // the places on screen are the ones drawn (close in: not the third), each round its own
    // Pokémon; a tap in the middle of a place's box is on its ground
    assert_eq!(i.on_screen(0.0, &o, size).places.iter().map(|p| p.place).collect::<Vec<_>>(), vec![0, 1]);
    let near = i.over(0, 260.0, &b);
    let places = i.on_screen(0.0, &near, size).places;
    let first = &places[0];
    let [x, y, w, h] = first.rect;
    for m in on.iter().filter(|m| m.place == first.place) {
        let [mx, my, mw, mh] = m.rect;
        let foot = (mx + mw / 2.0, my + mh);
        assert!(
            foot.0 >= x && foot.0 <= x + w && foot.1 >= y && foot.1 <= y + h + 1.0,
            "{:?} in {:?}",
            m.rect,
            first.rect
        );
    }
    let tap = i.pick(0.0, &near, size, x + w / 2.0, y + h / 2.0);
    assert_eq!(tap.tile.map(|t| t.place), Some(first.place));
    // its house's box (4c-3b: tests tap the house for the Crate Terminal): a tap in its middle
    // is on the house
    let [hx, hy, hw, hh] = first.house.expect("the house, on screen");
    let tap = i.pick(0.0, &near, size, hx + hw / 2.0, hy + hh / 2.0);
    let taken = tap.tile.and_then(|t| t.taken);
    let house = i.places[first.place].fixed.iter().position(|f| f.part == "house");
    assert_eq!(taken, house.map(Taken::Fixed), "{:?}", tap.tile);
    let all = i.on_screen(0.0, &IsoCamera::whole(&b), size).places;
    assert_eq!(all.iter().map(|p| p.place).collect::<Vec<_>>(), vec![0, 1, 2]);
}

#[test]
fn the_island_is_ground_over_its_land_and_sky_past_it() {
    let i = island(2, 1);
    let p = &i.places[1];
    let (x, z) = p.middle();
    assert_eq!(i.ground_at(x, z), Some(0.0));
    // between the two places: still the land (cleared or covered, it is ground)
    let between = i.places[0].origin.0 + 26.0;
    assert_eq!(i.ground_at(between, z), Some(0.0));
    // past the land's edge: sky
    assert_eq!(i.ground_at(-0.5, z), None);
    assert!(i.tile(60, z as i32).is_none());
    // the camera can't leave the island's area
    let b = i.bounds((1280, 720));
    let o = IsoCamera { target: [-1e6, 0.0, 1e6], zoom: 200.0 }.clamped(&b);
    assert_eq!(o.target[0], 0.0);
    // a pan or a zoom keeps the Pokémon pickable: after both, the middle of one's box picks it
    let size = (1280, 720);
    let cam = IsoCamera::whole(&b).pan(size, 120.0, 40.0, &b).zoom_at(size, 2.0, 500.0, 300.0, &b);
    let on = i.on_screen(0.0, &cam, size).members;
    let m = on.first().expect("someone on screen");
    let [x, y, w, h] = m.rect;
    assert!(i.pick(0.0, &cam, size, x + w * 0.6, y + h * 0.6).member.is_some());
}

#[test]
fn a_tap_gives_the_tile_under_it_and_what_stands_there() {
    let i = island(2, 4);
    let size = (1280, 720);
    let b = i.bounds(size);
    let cam = IsoCamera::whole(&b).zoom_at(size, 1.7, 400.0, 300.0, &b).pan(size, -80.0, 30.0, &b);
    let gl = cam.camera(size);
    // the middle of every tile of both places projects to a pixel whose tap gives that tile back
    for p in &i.places {
        for (tx, tz) in [(0u16, 0u16), (3, 7), (p.size.0 - 1, p.size.1 - 1), (10, 20)] {
            let at = p.at((tx, tz), (1, 1));
            let Some([x, y]) = camera::project(&gl, size, at) else { continue };
            if !(0.0..size.0 as f32).contains(&x) || !(0.0..size.1 as f32).contains(&y) {
                continue;
            }
            let hit = i.pick(0.0, &cam, size, x, y).tile.expect("a tile");
            // whatever the tap met, the tile it reports and what stands there agree
            assert_eq!(i.places[hit.place].taken(hit.tile[0], hit.tile[1]), hit.taken);
            if hit.taken.is_some() {
                // a standing thing is met first: the thing on that tile (the tap may land on
                // another of its own tiles: its roof), or one standing in front of a bare tile
                if p.taken(tx, tz).is_some() {
                    assert_eq!(hit.taken, p.taken(tx, tz));
                }
                continue;
            }
            assert_eq!((hit.place, hit.tile), (p.index, [tx, tz]));
            assert_eq!(hit.taken, p.taken(tx, tz));
        }
    }
    // the lamp's tile says so
    let p = &i.places[1];
    let whole = IsoCamera::whole(&b);
    let [x, y] = camera::project(&whole.camera(size), size, p.at((10, 20), (1, 1))).unwrap();
    let hit = i.pick(0.0, &whole, size, x, y).tile.unwrap();
    assert_eq!(hit.taken, Some(Taken::Decoration(0)));
}

#[test]
fn stations_to_come_that_wouldnt_fit_keep_only_whats_laid() {
    let mut l = layout(1, 2);
    l.stations_to_come = vec![layout::StationKind::Farm; 40];
    let i = Island::new(l, Kit::stand_ins(), open_land(3), |_, _| None).expect("never the island refused");
    assert_eq!(i.places[0].kept, i.places[0].strip);
    assert!(i.places[0].set_aside.iter().any(|w| w.contains("stations to come")), "and said");
}

#[test]
fn a_decoration_that_does_not_fit_is_set_aside_not_the_island() {
    let mut l = layout(1, 2);
    l.places[0].decorations.push(Decoration { kind: "lamp".into(), tile: [10, 20], turn: 0 });
    let i = Island::new(l, Kit::stand_ins(), open_land(3), |_, _| None).unwrap();
    let p = &i.places[0];
    assert_eq!(p.set_aside.len(), 1, "the second lamp, left out");
    assert!(p.set_aside[0].contains("is on the lamp"), "{:?}", p.set_aside);
}

#[test]
fn a_decoration_over_a_machine_is_set_aside_and_no_machine_goes_where_a_station_will() {
    let mut i = factory();
    let l = {
        let mut l = i.layout.clone();
        // the sawmill stands on land tiles 22-23 x 22-23: place 0 starts at (10, 10)
        l.places[0].decorations.push(Decoration { kind: "lamp".into(), tile: [12, 12], turn: 0 });
        // every station there could be: the three kinds and a second machine
        l.stations_to_come =
            layout::StationKind::ALL.into_iter().chain([layout::StationKind::Machine]).collect();
        l
    };
    let plan = i.land().plan().clone();
    i = Island::new(l, Kit::stand_ins(), plan, |_, _| Some(pic(40, 50))).unwrap();
    assert!(i.places[0].set_aside[0].contains("is on machine 1"), "{:?}", i.places[0].set_aside);
    // the rows kept for every station there could be: a machine is refused there
    let kept = i.places[0].kept;
    assert!(kept >= i.places[0].strip && kept > 0, "at least the stations laid now ({kept})");
    assert_eq!(
        i.can_place([10 + 18, 10 + kept - 1], [1, 1], None),
        Err("building"),
        "kept for a station to come"
    );
}

#[test]
fn a_bad_layout_is_refused() {
    let mut l = layout(1, 2);
    l.places[0].members[1].id = l.places[0].members[0].id;
    assert!(Island::new(l, Kit::stand_ins(), open_land(3), |_, _| None).is_err());
    assert!(Island::new(Layout::default(), Kit::stand_ins(), open_land(1), |_, _| None).is_err());
}

#[test]
fn a_pokemon_behind_the_house_cant_be_picked_and_the_roof_gives_the_houses_tile() {
    let mut i = island(1, 2);
    let size = (1280, 720);
    let b = i.bounds(size);
    let p = &i.places[0];
    let house = p.fixed.iter().position(|f| f.part == "house").unwrap();
    let f = p.fixed[house].clone();
    let middle = p.at(f.tile, f.size);
    let cam = IsoCamera { target: middle, zoom: 160.0 }.clamped(&b);
    let gl = cam.camera(size);
    // the roof: its tap names the house and a tile of the house's own
    let roof = [middle[0], f.high, middle[2]];
    let [x, y] = camera::project(&gl, size, roof).unwrap();
    let hit = i.pick(0.0, &cam, size, x, y).tile.unwrap();
    assert_eq!(hit.taken, Some(Taken::Fixed(house)));
    let inside = |a: u16, lo: u16, n: u16| (lo..lo + n).contains(&a);
    assert!(inside(hit.tile[0], f.tile.0, f.size.0) && inside(hit.tile[1], f.tile.1, f.size.1), "{hit:?}");
    // a Pokémon stood straight behind the house (seen from the camera): a tap on its picture's
    // middle gives the house, not the Pokémon
    let (fwd, _, _) = cam.axes();
    let away = norm([fwd[0], 0.0, fwd[2]]);
    let r = &mut i.residents[0];
    r.foot = add(middle, mul(away, 48.0));
    let id = r.id;
    let [x, y] = camera::project(&gl, size, add(r.foot, [0.0, 12.0, 0.0])).unwrap();
    let pick = i.pick(0.0, &cam, size, x, y);
    assert_ne!(pick.member, Some(id));
    assert_eq!(pick.tile.unwrap().taken, Some(Taken::Fixed(house)));
    // moved in front of the house, the same Pokémon is picked
    let r = &mut i.residents[0];
    r.foot = sub(middle, mul(away, 3.0 * 16.0 + f.size.1 as f32 * 8.0));
    let [x, y] = camera::project(&gl, size, add(r.foot, [0.0, 12.0, 0.0])).unwrap();
    assert_eq!(i.pick(0.0, &cam, size, x, y).member, Some(id));
    // a carried one's own picture is looked past (piece 4b-4: never dropped on itself)
    let past = i.pick_past(0.0, &cam, size, x, y, Some(id));
    assert_ne!(past.member, Some(id));
    assert!(past.own, "its own picture is the nearest under the point");
    assert!(!i.pick(0.0, &cam, size, x, y).own);
    // its card's clear part (pic's see-through edge column): still its own, as a plain pick says
    let r = i.residents.iter().find(|r| r.id == id).unwrap();
    let (c, _) = i.member_card(r, 0.0, &cam);
    let clear = [0.005, 0.995]
        .into_iter()
        .flat_map(|a| (1..10).map(move |b| (a, b as f32 / 10.0)))
        .find_map(|(a, b)| {
            // (a point of the card: between its corners)
            let top = add(mul(c[0], 1.0 - a), mul(c[1], a));
            let bottom = add(mul(c[3], 1.0 - a), mul(c[2], a));
            let [px, py] = camera::project(&gl, size, add(mul(top, 1.0 - b), mul(bottom, b)))?;
            let (from, dir) = cam.ray(size, px, py);
            let (_, u, v) = hit_card(from, dir, &c)?;
            (!opaque_at(&r.pic, u, v)).then_some((px, py))
        })
        .expect("a clear part of its card");
    assert_eq!(i.pick(0.0, &cam, size, clear.0, clear.1).member, Some(id), "the clear part is its card");
    assert!(i.pick_past(0.0, &cam, size, clear.0, clear.1, Some(id)).own, "and its own when carried");
}

#[test]
fn a_ray_meets_a_box_and_a_triangle_where_it_should() {
    let from = [0.0, 10.0, 100.0];
    let dir = [0.0, 0.0, -1.0];
    assert_eq!(hit_box(from, dir, [-5.0, 0.0, -5.0], [5.0, 20.0, 5.0]), Some(95.0));
    assert_eq!(hit_box(from, dir, [6.0, 0.0, -5.0], [9.0, 20.0, 5.0]), None);
    assert_eq!(hit_box(from, [0.0, 0.0, 1.0], [-5.0, 0.0, -5.0], [5.0, 20.0, 5.0]), None, "behind");
    let t = hit_triangle(from, dir, [-5.0, 0.0, 0.0], [5.0, 0.0, 0.0], [0.0, 20.0, 0.0]).unwrap();
    assert!((t - 100.0).abs() < 1e-4);
    assert!(hit_triangle(from, dir, [-5.0, 0.0, 0.0], [5.0, 0.0, 0.0], [0.0, 5.0, 0.0]).is_none());
}

/// The cards of frame `t` whose picture is `pic`.
fn cards_of(f: &IslandFrame, pic: &Arc<Texture>) -> Vec<PictureMesh> {
    f.cards.iter().filter(|c| Arc::ptr_eq(&c.pic, pic)).cloned().collect()
}

#[test]
fn a_selected_pokemon_gets_a_flashing_outline_round_its_card() {
    let mut i = island(1, 3);
    let o = near(&i);
    let size = (1280, 720);
    let before = i.frame(0.0, &o, size).cards.len();
    i.set_selected(HashSet::from([2, 99]));
    assert!(i.selected().contains(&99), "kept, does nothing");
    let f = i.frame(0.0, &o, size);
    assert_eq!(f.cards.len(), before + 1, "one outline");
    // the outline comes just before its Pokémon's card, round it: wider and taller
    let k = f.cards.iter().position(|c| c.pic.name == "outline").unwrap();
    let (outline, pokemon) = (&f.cards[k], &f.cards[k + 1]);
    assert!(Arc::ptr_eq(&pokemon.pic, &i.residents[1].pic));
    let span = |c: &PictureMesh| {
        let p = c.shape.positions();
        (dot(sub(p[1], p[0]), sub(p[1], p[0])).sqrt(), dot(sub(p[3], p[0]), sub(p[3], p[0])).sqrt())
    };
    let ((ow, oh), (pw, ph)) = (span(outline), span(pokemon));
    assert!(ow > pw && oh > ph, "{ow} × {oh} round {pw} × {ph}");
    // it flashes: dimmer half a cycle on, translucent throughout
    let colour = |f: &IslandFrame| f.cards.iter().find(|c| c.pic.name == "outline").unwrap().shape.color();
    let half = i.frame(effects::PULSE_SECS / 2.0, &o, size);
    assert!(colour(&half)[3] < outline.shape.color()[3]);
    assert!(outline.shape.color()[3] < 1.0);
    // one outline picture per species picture, made once
    i.set_selected(HashSet::from([2]));
    assert!(Arc::ptr_eq(&cards_of(&i.frame(0.0, &o, size), &outline.pic)[0].pic, &outline.pic));
    i.set_selected(HashSet::new());
    assert_eq!(i.frame(0.0, &o, size).cards.len(), before);
}

#[test]
fn a_poof_starts_at_once_or_not_at_all_then_puffs_rings_and_pops_it_in() {
    let mut i = island(1, 3);
    let o = near(&i);
    let size = (1280, 720);
    let plain = i.frame(0.0, &o, size).cards.len();
    // asked for one not on the island: dropped at the next advance (the app waits, not the island)
    i.poof(99);
    i.advance(1.0);
    assert!(i.effects().playing().is_empty());
    // one still on its way (faded): dropped too; asked again once it has landed, it starts
    i.set_faded(HashSet::from([3]));
    i.poof(3);
    i.advance(5.0);
    assert!(i.effects().playing().is_empty());
    i.set_faded(HashSet::new());
    i.advance(5.2);
    assert!(i.effects().playing().is_empty(), "a dropped poof doesn't come back");
    i.poof(3);
    i.advance(5.5);
    assert_eq!(i.effects().playing().len(), 1);
    assert_eq!(i.effects().playing()[0].start, 5.5);
    // at its start: 11 puffs and the ring, after the Pokémon; the Pokémon small
    let f = i.frame(5.5, &o, size);
    assert_eq!(f.cards.len(), plain + effects::PUFFS + 1);
    let colours: Vec<[f32; 4]> =
        f.cards.iter().filter(|c| c.pic.name == "puff").map(|c| c.shape.color()).collect();
    assert_eq!(colours.len(), effects::PUFFS);
    for want in [[1.0; 3], effects::DUO_BLUE, effects::DUO_PINK] {
        assert!(colours.iter().any(|c| c[..3] == want), "{want:?}");
    }
    let height = |t: f32| {
        let m = i.on_screen(t, &o, size).members.into_iter().find(|m| m.id == 3).unwrap();
        m.rect[3]
    };
    let full = height(5.5 + effects::POP_SECS);
    assert!(height(5.5) < full * 0.7, "{} of {full}", height(5.5));
    let peak = 5.5 + effects::POP_SECS * effects::POP_PEAK_AT;
    assert!(height(peak) > full, "the overshoot");
    // the ring is quicker than the puffs; then all of it ends
    let f = i.frame(5.5 + effects::RING_SECS + 0.01, &o, size);
    assert_eq!(f.cards.iter().filter(|c| c.pic.name == "ring").count(), 0);
    assert_eq!(f.cards.iter().filter(|c| c.pic.name == "puff").count(), effects::PUFFS);
    i.advance(5.5 + effects::POOF_SECS.max(effects::POP_SECS) + 0.01);
    assert!(i.effects().playing().is_empty());
    assert_eq!(i.frame(7.0, &o, size).cards.len(), plain);
}

#[test]
fn the_signs_are_the_same_size_on_screen_at_every_zoom_and_drawn_last() {
    let i = island(1, 16);
    let size = (1280, 720);
    let b = i.bounds(size);
    let mut seen = Vec::new();
    for zoom in [camera::ZOOM_MIN, 160.0, b.zoom_max] {
        let o = i.over(0, zoom, &b);
        let stations = i.on_screen(0.0, &o, size).stations;
        // (zoomed in, it may be off the picture)
        let Some(machine) = stations.iter().find(|s| s.label == "SPEED MACHINE") else { continue };
        if let Some(sign) = machine.sign {
            seen.push((sign[2], sign[3]));
            let [x, y, w, h] = machine.rect;
            assert!(x <= sign[0] && y <= sign[1] && x + w >= sign[0] + sign[2] && y + h >= sign[1] + sign[3]);
        }
        // the signs are the frame's last cards
        let f = i.frame(0.0, &o, size);
        let drawn = stations.iter().filter(|s| s.sign.is_some()).count();
        assert!(f.cards[f.cards.len() - drawn..].iter().all(|c| c.pic.name.starts_with("sign ")));
        assert!(drawn >= 1);
    }
    assert!(seen.len() >= 2 && seen.windows(2).all(|w| w[0] == w[1]), "{seen:?}");
    let k = labels::pixel_scale(720);
    assert_eq!(seen[0], ((6.0 * 13.0 - 1.0 + 6.0) * k, 13.0 * k));
}

#[test]
fn a_swap_pair_is_outlined_in_blue_over_white_and_the_marker_is_a_blue_ring() {
    let mut i = island(1, 3);
    let o = near(&i);
    let size = (1280, 720);
    let before = i.frame(0.0, &o, size).cards.len();
    i.set_selected(HashSet::from([2]));
    i.set_swap(HashSet::from([2, 3]));
    let f = i.frame(0.0, &o, size);
    let outlines: Vec<[f32; 4]> =
        f.cards.iter().filter(|c| c.pic.name == "outline").map(|c| c.shape.color()).collect();
    assert_eq!(outlines.len(), 2, "one each, the selected one not twice");
    for c in &outlines {
        assert!(c[2] > c[0] && (c[0] - effects::DUO_BLUE[0] * c[2]).abs() < 1e-4, "blue: {c:?}");
    }
    i.set_swap(HashSet::new());
    i.set_marker(Some((0, [11 * 16, 20 * 16])));
    let f = i.frame(0.0, &o, size);
    assert_eq!(f.cards.len(), before + 2, "the white outline and the marker");
    let ring = f.cards.iter().find(|c| c.pic.name == "marker").expect("the marker");
    let p = ring.shape.positions();
    let mid = mul(add(p[0], p[2]), 0.5);
    assert!((mid[0] - 11.0 * TILE_UNITS).abs() < 1e-3 && (mid[2] - 20.0 * TILE_UNITS).abs() < 1e-3);
    i.set_marker(Some((5, [0, 0])));
    assert!(i.effects().marker().is_none(), "no such place: hidden");
}

#[test]
fn a_tap_gives_the_ground_point_and_a_drop_there_finds_free_ground() {
    let i = island(2, 4);
    let size = (1280, 720);
    let cam = near(&i);
    let gl = cam.camera(size);
    let p = &i.places[0];
    // a bare point (free ground, nobody near) projects to a pixel whose tap gives that point back
    // (within a sixteenth)
    let mut feet = place::Crowd::new(p);
    for r in i.residents.iter().filter(|r| r.place == 0) {
        feet.add((r.foot[0] / TILE_UNITS, r.foot[2] / TILE_UNITS));
    }
    let want = [(11.25, 15.75), (6.5, 17.25), (16.75, 18.5), (8.25, 14.5)]
        .into_iter()
        .find(|&(x, z)| p.standable((p.origin.0 + x, p.origin.1 + z), &feet))
        .expect("free ground");
    let at = [(p.origin.0 + want.0) * TILE_UNITS, 0.0, (p.origin.1 + want.1) * TILE_UNITS];
    let [x, y] = camera::project(&gl, size, at).unwrap();
    let g = i.pick(0.0, &cam, size, x, y).ground.expect("on the place");
    assert_eq!(g.place, 0);
    let back = (f32::from(g.at[0]) / 16.0, f32::from(g.at[1]) / 16.0);
    assert!(place::dist(back, want) <= 1.5 / 16.0, "{back:?}");
    // free there: the same point; on a Pokémon: beside it, unless it is the one moving
    assert_eq!(i.free_spot(0, g.at, None), Some(g.at));
    let r = &i.residents[0];
    let on = r.spot;
    let moved = i.free_spot(0, on, None).unwrap();
    assert!(place::dist(p.world_of(moved), p.world_of(on)) >= place::SPOT_APART);
    assert_eq!(i.free_spot(0, on, Some(r.id)), Some(on));
    assert_eq!(i.free_spot(9, on, None), None);
    // the sky: no ground
    assert_eq!(i.pick(0.0, &cam, size, 2.0, 2.0).ground, None);
}

/// A land of trees all round its one place's area (the start), and `island`'s layout for it.
fn forest(cleared: Vec<[u16; 2]>, clearing: Vec<layout::ClearingLayout>) -> Island {
    let area =
        Area { kind: duo_pocket::types::PlaceKind::Meadow, rect: Rect { at: (10, 10), size: (22, 22) } };
    let start = vec![area.rect];
    let plan = LandPlan::new(LandShape {
        areas: vec![area],
        start,
        density: vec![(duo_pocket::Obstacle::Tree, 1000)],
        ..LandShape::open((52, 42))
    })
    .unwrap();
    let mut l = layout(1, 4);
    l.land = layout::LandLayout { cleared, clearing, ..Default::default() };
    Island::new(l, Kit::stand_ins(), plan, |_, _| Some(pic(40, 50))).unwrap()
}

/// The pixel over the middle of land tile `tile`, a little above the ground.
fn over_tile(cam: &IsoCamera, size: (u32, u32), tile: [u16; 2]) -> [f32; 2] {
    let at = [(f32::from(tile[0]) + 0.5) * TILE_UNITS, 4.0, (f32::from(tile[1]) + 0.5) * TILE_UNITS];
    camera::project(&cam.camera(size), size, at).unwrap()
}

#[test]
fn a_tree_is_picked_and_a_cleared_one_is_ground() {
    let size = (1280, 720);
    let tree = [40, 20];
    // in a forest the first tree along the ray is picked: one standing in front (toward the
    // camera, south and east of it) hides the one behind, as on screen
    let dense = forest(vec![], vec![]);
    let cam = IsoCamera { target: [40.5 * TILE_UNITS, 0.0, 20.5 * TILE_UNITS], zoom: 160.0 }
        .clamped(&dense.bounds(size));
    let [x, y] = over_tile(&cam, size, tree);
    let first = dense.pick(0.0, &cam, size, x, y).obstacle.expect("a tree");
    assert!(first.tile[0] >= tree[0] && first.tile[1] >= tree[1], "{first:?}: in front of it or it");
    // the ones in front cleared: the tree itself
    let front: Vec<[u16; 2]> =
        (20..=26).flat_map(|z| (40..=46).map(move |x| [x, z])).filter(|&t| t != tree).collect();
    let i = forest(front.clone(), vec![]);
    let hit = i.pick(0.0, &cam, size, x, y).obstacle.expect("the tree");
    assert_eq!((hit.tile, hit.kind), (tree, duo_pocket::Obstacle::Tree));
    // cleared too: never picked again (what stands behind it may be)
    let mut gone = front;
    gone.push(tree);
    let j = forest(gone, vec![]);
    assert_ne!(j.pick(0.0, &cam, size, x, y).obstacle.map(|h| h.tile), Some(tree));
    // the place's own ground is open: nothing to clear there
    let home = i.over(0, 160.0, &i.bounds(size));
    let [x, y] = over_tile(&home, size, [20, 20]);
    assert_eq!(i.pick(0.0, &home, size, x, y).obstacle, None);
}

#[test]
fn the_layouts_forest_is_drawn_not_the_plans() {
    // F19: an island keeps the forest it first ran with; its layout carries it to the view,
    // which draws that one over the plan's own
    let dense = forest(vec![], vec![]);
    let plan = dense.land().plan().clone();
    let bare = LandPlan::new(LandShape { density: Vec::new(), ..plan.shape() }).unwrap();
    let mut l = layout(1, 4);
    l.land.forest = Some(Arc::clone(bare.fresh_land().forest()));
    // (carried as text: through the JSON and back, read once)
    let l = Layout::parse(&serde_json::to_string(&l).unwrap()).unwrap();
    assert_eq!(l.land.forest.as_deref(), Some(&**bare.fresh_land().forest()));
    let kept = Island::new(l, Kit::stand_ins(), plan.clone(), |_, _| Some(pic(40, 50))).unwrap();
    assert_eq!(dense.land().obstacle_at((40, 20)), Some(duo_pocket::Obstacle::Tree));
    assert_eq!(kept.land().obstacle_at((40, 20)), None, "the island's own forest: open ground");
    // a forest that doesn't read refuses the layout
    let mut json: serde_json::Value = serde_json::to_value(layout(1, 4)).unwrap();
    json["land"]["forest"] = "zz".into();
    let why = Layout::parse(&json.to_string()).unwrap_err();
    assert!(why.contains("land.forest"), "{why}");
}

#[test]
fn a_tile_the_forest_hasnt_rolled_is_off_the_land_to_the_view_too() {
    // re-review 2, R1: a grown plan's tiles the island's forest hasn't rolled yet (the layout
    // sent before its next run) are off the land in the rules, so the ghost and a worker keep
    // off them too, not read them as open ground
    let plan = forest(vec![], vec![]).land().plan().clone();
    let fresh = plan.fresh_land();
    let (w, d) = fresh.forest().size();
    let tiles = fresh.forest().tiles().iter().enumerate();
    let holed = tiles.map(|(i, &t)| if i % usize::from(w) >= 33 { None } else { t }).collect();
    let mut l = layout(1, 4);
    l.land.forest = Some(Arc::new(duo_pocket::Forest::new((w, d), 7, holed).unwrap()));
    let i = Island::new(l, Kit::stand_ins(), plan, |_, _| Some(pic(40, 50))).unwrap();
    assert!(i.land().plan().has_tile((40, 20)) && !i.land().on_land((40, 20)));
    assert_eq!(i.can_place([40, 20], [1, 1], None), Err("off_land"), "not rolled");
    assert_eq!(i.can_place([32, 20], [1, 1], None), Err("covered"), "rolled: the plan's tree");
    // a tree on the strip's edge: east is not rolled, so its worker stands west, in the place
    assert_eq!(i.land().worker_at([32, 20], land::WorkSide::Front), (32.5 - land::WORKER_OFF, 20.5));
}

#[test]
fn a_pokemon_clearing_stands_beside_its_tile_and_is_drawn_there() {
    let size = (1280, 720);
    let id = 3;
    // the tiles south-east of it cleared (as they would be: clearing works out from open ground)
    let open: Vec<[u16; 2]> = (37..=40).flat_map(|z| (46..=50).map(move |x| [x, z])).collect();
    let i = forest(open, vec![layout::ClearingLayout { tile: [47, 36], member: Some(id) }]);
    let r = i.residents.iter().find(|r| r.id == id).unwrap();
    assert_eq!(r.away, Away::Clearing([47, 36]));
    let at = (r.foot[0] / TILE_UNITS, r.foot[2] / TILE_UNITS);
    assert_eq!(at, (47.5, 36.5 + land::WORKER_OFF), "in the open tile south of it");
    // the camera over the tile, its place out of view: still drawn and tapped
    let cam = IsoCamera { target: r.foot, zoom: camera::ZOOM_MIN }.clamped(&i.bounds(size));
    let f = i.frame(0.0, &cam, size);
    assert!(!f.shown[0], "its place is out of view");
    let on = i.on_screen(0.0, &cam, size).members;
    let m = on.iter().find(|m| m.id == id).expect("on screen");
    let [x, y, w, h] = m.rect;
    assert_eq!(i.pick(0.0, &cam, size, x + w * 0.6, y + h * 0.6).member, Some(id));
}

#[test]
fn a_worker_stands_in_the_first_open_neighbour() {
    use land::WorkSide::{Beside, Front};
    let land = |cleared: &[[u16; 2]]| {
        let i = forest(cleared.to_vec(), vec![]);
        i.land().clone()
    };
    let (mx, mz) = (40.5, 20.5);
    assert_eq!(land(&[[40, 21]]).worker_at([40, 20], Front), (mx, mz + land::WORKER_OFF), "south");
    assert_eq!(
        land(&[[41, 20], [39, 20]]).worker_at([40, 20], Front),
        (mx + land::WORKER_OFF, mz),
        "east before west"
    );
    assert_eq!(land(&[[40, 19]]).worker_at([40, 20], Front), (mx, mz - land::WORKER_OFF), "north last");
    assert_eq!(
        land(&[]).worker_at([40, 20], Front),
        (mx, mz + land::OWN_EDGE),
        "none open: its own south edge"
    );
    // the place's open ground counts: a tree on its edge is worked from inside
    assert_eq!(land(&[]).worker_at([9, 20], Front), (9.5 + land::WORKER_OFF, 20.5), "east, into the place");
    // beside (what it clears is lower than the worker): the screen's left and right first,
    // then behind, in front last
    let all = land(&[[39, 21], [41, 19], [40, 19], [39, 20], [41, 20], [40, 21]]);
    assert_eq!(all.worker_at([40, 20], Beside), (mx - land::WORKER_OFF, mz + land::WORKER_OFF), "south-west");
    assert_eq!(
        land(&[[41, 19], [40, 19], [40, 21]]).worker_at([40, 20], Beside),
        (mx + land::WORKER_OFF, mz - land::WORKER_OFF),
        "north-east next"
    );
    assert_eq!(land(&[[40, 19], [40, 21]]).worker_at([40, 20], Beside), (mx, mz - land::WORKER_OFF), "north");
    assert_eq!(land(&[[40, 21]]).worker_at([40, 20], Beside), (mx, mz + land::WORKER_OFF), "south last");
    assert_eq!(
        land(&[]).worker_at([40, 20], Beside),
        (mx - land::OWN_EDGE, mz + land::OWN_EDGE),
        "none open: its own south-west corner"
    );
}

#[test]
fn work_sides_are_laid_out_for_the_camera_s_yaw() {
    // WorkSide::order says which neighbours are in front, beside and behind for a camera standing
    // south-east (yaw 45°): south-west and north-east are beside. A camera turned another way
    // needs those tables laid out again (or derived from the yaw).
    assert_eq!(super::camera::YAW_DEG, 45.0, "WorkSide::order is laid out for this yaw");
}

#[test]
fn a_worker_stands_beside_only_what_is_lower_than_it() {
    use land::WorkSide;
    assert_eq!(WorkSide::for_heights(14.0, 30.0), WorkSide::Beside, "a boulder, a small Pokémon");
    assert_eq!(WorkSide::for_heights(52.0, 35.0), WorkSide::Front, "a tree");
    assert_eq!(WorkSide::for_heights(30.0, 30.0), WorkSide::Front, "as tall: in front");
}

#[test]
fn only_the_chunks_in_view_are_drawn_and_the_camera_keeps_to_the_land() {
    let size = (1280, 720);
    let i = forest(vec![], vec![]);
    assert_eq!(i.area(), ([0.0, 0.0], [52.0 * TILE_UNITS, 42.0 * TILE_UNITS]));
    let b = i.bounds(size);
    let near = i.over(0, camera::ZOOM_MIN, &b);
    let f = i.frame(0.0, &near, size);
    assert!(f.chunks.iter().any(|&c| c) && f.chunks.iter().any(|&c| !c), "{:?}", f.chunks);
    let all = i.frame(0.0, &IsoCamera::whole(&b), size);
    assert!(all.chunks.iter().all(|&c| c));
    assert!(i.land_triangles() > 0);
    // the camera can't leave the land
    let far = IsoCamera { target: [1e6, 0.0, 1e6], zoom: 200.0 }.clamped(&b);
    assert!(far.target[0] <= 52.0 * TILE_UNITS && far.target[2] <= 42.0 * TILE_UNITS);
}

#[test]
fn the_island_opens_over_the_first_place_not_the_whole_land() {
    let size = (1280, 720);
    let i = forest(vec![], vec![]);
    let o = i.opening(size);
    let b = i.bounds(size);
    assert!(o.zoom < b.zoom_max, "closer in than the whole land ({} < {})", o.zoom, b.zoom_max);
    let (mx, mz) = i.places[0].middle();
    assert!((o.target[0] / TILE_UNITS - mx).abs() < 1.0 && (o.target[2] / TILE_UNITS - mz).abs() < 1.0);
    // every Pokémon of the first place is on screen and big enough to tap
    let on = i.on_screen(0.0, &o, size).members;
    assert_eq!(on.len(), i.residents.len());
    assert!(on.iter().all(|m| m.rect[3] > 20.0), "{:?}", on.iter().map(|m| m.rect).collect::<Vec<_>>());
}

/// [`factory`]'s land: one meadow at (10, 10), 22 tiles each way, in a forest 52 × 42.
fn factory_land() -> LandPlan {
    let area =
        Area { kind: duo_pocket::types::PlaceKind::Meadow, rect: Rect { at: (10, 10), size: (22, 22) } };
    LandPlan::new(LandShape {
        areas: vec![area],
        start: vec![area.rect],
        density: vec![(duo_pocket::Obstacle::Tree, 1000)],
        home: (20, 26),
        ..LandShape::open((52, 42))
    })
    .unwrap()
}

/// One meadow (the forest round it) with a 2 × 2 machine at its tiles (12, 12)–(13, 13), worked
/// by member 2, and a route from it to the house's door (12, 16 on the stand-in: here (20, 26))
/// carried by member 3.
fn factory() -> Island {
    let plan = factory_land();
    let mut l = layout(1, 4);
    l.land.machines = vec![layout::MachineLayout {
        id: 1,
        kind: "sawmill".into(),
        tile: [22, 22],
        size: [2, 2],
        turn: 0,
        worker: Some(2),
        ..Default::default()
    }];
    l.land.routes = vec![layout::RouteLayout { id: 1, from: [23, 23], to: [20, 26], carrier: Some(3) }];
    let mut i = Island::new(l, Kit::stand_ins(), plan, |_, _| Some(pic(40, 50))).unwrap();
    // (the carrier just set off: the walks say so, not the layout)
    i.set_walks(&walks(&[going(0.0)]));
    i
}

/// The walks with `routes` and nobody picking.
fn walks(routes: &[layout::RouteWalk]) -> layout::Walks {
    layout::Walks { routes: routes.to_vec(), picks: Vec::new() }
}

#[test]
fn a_picker_walks_its_fruit_to_the_crate_and_goes_home() {
    let mut i = factory();
    let home = i.residents.iter().find(|r| r.id == 4).unwrap().foot;
    assert_eq!(i.residents.iter().find(|r| r.id == 4).unwrap().away, Away::Home);
    // member 4 picks the plant at (14, 14) and carries the fruit to the house (20, 26)
    let pick = layout::PickWalk {
        member: 4,
        from: [14, 14],
        to: [20, 26],
        leg: walk::Leg::Going,
        along: 0.5,
        leg_seconds: 10.0,
    };
    let w = layout::Walks { routes: vec![going(0.0)], picks: vec![pick] };
    assert_eq!(i.set_walks(&w), 2, "the carrier and the picker");
    let r = i.residents.iter().find(|r| r.id == 4).unwrap();
    assert!(matches!(r.away, Away::Picking(_)));
    let half = ((14.5 + 20.5) / 2.0 * TILE_UNITS, (14.5 + 26.5) / 2.0 * TILE_UNITS);
    assert!((r.foot[0] - half.0).abs() < 1.0 && (r.foot[2] - half.1).abs() < 1.0, "half way: {:?}", r.foot);
    // a bad pick is left out; then no pick: home again
    let bad = layout::PickWalk { leg_seconds: 0.0, ..pick };
    assert_eq!(i.set_walks(&layout::Walks { routes: vec![], picks: vec![bad] }), 0);
    let r = i.residents.iter().find(|r| r.id == 4).unwrap();
    assert_eq!((r.away, r.foot), (Away::Home, home), "home again, where it stood");
}

/// Route 1's carrier on its way, `along` its leg of 10 seconds.
fn going(along: f32) -> layout::RouteWalk {
    layout::RouteWalk { id: 1, leg: walk::Leg::Going, along, leg_seconds: 10.0 }
}

#[test]
fn a_machine_takes_its_tiles_and_nobody_stands_there() {
    let i = factory();
    let p = &i.places[0];
    assert_eq!(p.taken(12, 12), Some(Taken::Machine(1)));
    assert_eq!(p.taken(13, 13), Some(Taken::Machine(1)));
    for r in i.residents.iter().filter(|r| r.away == Away::Home) {
        let (x, z) = (r.foot[0] / TILE_UNITS, r.foot[2] / TILE_UNITS);
        assert!(!(22.0..24.0).contains(&x) || !(22.0..24.0).contains(&z), "member {} on the machine", r.id);
    }
    // its worker stands just behind it (north, away from the camera: the machine stays in front)
    let w = i.residents.iter().find(|r| r.id == 2).unwrap();
    assert_eq!(w.away, Away::Machine(1));
    assert_eq!((w.foot[0] / TILE_UNITS, w.foot[2] / TILE_UNITS), (23.0, 22.0 - land::WORKER_OFF / 2.0));
}

#[test]
fn the_ghost_says_where_a_machine_can_go() {
    let i = factory();
    assert_eq!(i.can_place([16, 25], [2, 2], None), Ok(()), "open meadow");
    assert_eq!(i.can_place([23, 22], [2, 2], None), Err("machine"), "over the sawmill");
    assert_eq!(i.can_place([23, 22], [2, 2], Some(1)), Ok(()), "the sawmill itself, moved a tile");
    assert_eq!(i.can_place([5, 5], [2, 2], None), Err("covered"), "the forest");
    assert_eq!(i.can_place([52, 41], [2, 2], None), Err("off_land"));
    let house = i.places[0].fixed.iter().find(|f| f.part == "house").unwrap();
    let on = [10 + house.tile.0, 10 + house.tile.1];
    assert_eq!(i.can_place(on, [1, 1], None), Err("building"), "the house");
}

#[test]
fn a_tap_on_a_machine_picks_it_and_a_carrier_walks_its_route() {
    let size = (1280, 720);
    let mut i = factory();
    let cam = IsoCamera { target: [23.0 * TILE_UNITS, 0.0, 23.0 * TILE_UNITS], zoom: 140.0 }
        .clamped(&i.bounds(size));
    let top = [23.0 * TILE_UNITS, 10.0, 23.0 * TILE_UNITS];
    let [x, y] = camera::project(&cam.camera(size), size, top).unwrap();
    assert_eq!(i.pick(0.0, &cam, size, x, y).machine, Some(1));
    // the carrier: at the start of its leg, then half way 5 s later, then there, where it stays
    // till the rules say more
    let foot = |i: &Island| {
        let r = i.residents.iter().find(|r| r.id == 3).unwrap();
        (r.foot[0] / TILE_UNITS, r.foot[2] / TILE_UNITS)
    };
    // (it stops at the mill's edge toward the house, not inside it)
    let edge = i.land().end_at([23, 23], (20.5, 26.5), &|_| false);
    let house = (20.5, 26.5);
    let half = ((edge.0 + house.0) / 2.0, (edge.1 + house.1) / 2.0);
    let near = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3;
    assert!(edge.1 > 24.0 && edge.0 < 23.0, "the mill's south-west edge: {edge:?}");
    i.advance(100.0);
    assert!(near(foot(&i), edge));
    i.advance(105.0);
    assert!(near(foot(&i), half));
    i.advance(110.0);
    assert!(near(foot(&i), house));
    i.advance(120.0);
    assert!(near(foot(&i), house), "at the house it waits for the rules");
    // the rules say: coming back, half way: it walks on from there (no new layout: review B1)
    let back = layout::RouteWalk { leg: walk::Leg::Returning, ..going(0.5) };
    assert_eq!(i.set_walks(&walks(&[back])), 1);
    i.advance(130.0);
    assert!(near(foot(&i), half), "where the rules have it");
    i.advance(135.0);
    assert!(near(foot(&i), edge), "back at the mill");
    // a carrier the rules have waiting stands still
    let waiting = layout::RouteWalk { leg: walk::Leg::AtStart, ..going(0.0) };
    i.set_walks(&walks(&[waiting]));
    i.advance(200.0);
    assert!(near(foot(&i), edge));
    i.advance(260.0);
    assert!(near(foot(&i), edge), "still waiting");
    assert_eq!(i.set_walks(&walks(&[layout::RouteWalk { id: 9, ..waiting }])), 0, "no such route: nothing");
    assert_eq!(
        i.set_walks(&walks(&[layout::RouteWalk { leg_seconds: f32::NAN, ..waiting }])),
        0,
        "nonsense: nothing"
    );
    assert_eq!(i.set_walks(&walks(&[going(1.5)])), 0, "past its end: nothing");
}

#[test]
fn a_worker_stands_off_what_the_places_hold_and_a_carrier_off_the_worker() {
    let i = factory();
    let (_, mill) = i.land().machines()[0];
    // (the sawmill takes tiles 22-23 x 22-23)
    assert_eq!(i.land().beside(mill, &|_| false), (23.0, 22.0 - land::WORKER_OFF / 2.0), "behind it");
    let north_held = |t: duo_pocket::land::Tile| t.1 == 21;
    assert_eq!(i.land().beside(mill, &north_held), (24.0 + land::WORKER_OFF / 2.0, 23.0), "else east");
    // a carrier coming from anywhere north would stop by the worker's spot: it stands aside, on
    // open land (review R2-2: every direction)
    let worker = i.land().beside(mill, &|_| false);
    for from in [(23.0, 10.0), (15.0, 10.0), (30.0, 10.0), (21.0, 15.0), (25.5, 15.0), (22.4, 0.0)] {
        let stop = i.land().end_at([23, 23], from, &|_| false);
        assert!(
            (stop.0 - worker.0).hypot(stop.1 - worker.1) >= land::APART,
            "{from:?}: {stop:?} by {worker:?}"
        );
        assert!(
            i.land().tile_at(stop).is_some_and(|t| i.land().obstacle_at(t).is_none()),
            "{from:?}: on open land"
        );
    }
}

#[test]
fn a_node_in_the_forest_has_its_worker_and_carriers_on_its_own_tile() {
    // (the factory land is forest all round its meadow: a 1 x 1 node at (5, 5), its own tile
    // cleared, every side covered: review S2)
    let plan = factory().land().plan().clone();
    let node = layout::MachineLayout {
        id: 7,
        kind: "ore_vein".into(),
        tile: [5, 5],
        size: [1, 1],
        turn: 0,
        worker: None,
        ..Default::default()
    };
    let l = land::Land::new(plan, None, &[[5, 5]]).with_machines(std::slice::from_ref(&node));
    let (_, r) = l.machines()[0];
    let on_its_tile = |at: (f32, f32)| l.tile_at(at) == Some((5, 5));
    assert!(on_its_tile(l.beside(r, &|_| false)), "the worker: {:?}", l.beside(r, &|_| false));
    for from in [(20.0, 20.0), (5.5, 30.0), (0.0, 5.5), (5.5, 0.0)] {
        let stop = l.end_at([5, 5], from, &|_| false);
        assert!(
            on_its_tile(stop),
            "a carrier from {from:?} stops on the node's tile, not in a tree: {stop:?}"
        );
        // and never on its worker (review R1)
        let worker = l.beside(r, &|_| false);
        let apart = (stop.0 - worker.0).hypot(stop.1 - worker.1);
        assert!(apart >= land::APART, "from {from:?}: {stop:?} only {apart} from the worker at {worker:?}");
    }
}

#[test]
fn an_ore_stone_seen_from_afar_stands_over_the_forest_and_a_tap_picks_it() {
    // (the ore piece, F15: an ore stone not found yet in the forest at (5, 5), its spread round it)
    let size = (1280, 720);
    let i = factory();
    let mut l = i.layout.clone();
    l.land.seen = vec![layout::SeenLayout {
        tile: [5, 5],
        kind: "ore_vein".into(),
        spread: Some("ore_vein_spread_medium".into()),
    }];
    let i = Island::new(l, Kit::stand_ins(), i.land().plan().clone(), |_, _| Some(pic(40, 50))).unwrap();
    assert!(i.land().seen_at((5, 5)));
    assert_eq!(i.can_place([16, 25], [2, 2], None), Ok(()), "open meadow");
    // (a stone not found yet takes its tile as a machine does)
    let mut on_land = i.layout.clone();
    on_land.land.seen[0].tile = [16, 25];
    let open =
        Island::new(on_land, Kit::stand_ins(), i.land().plan().clone(), |_, _| Some(pic(40, 50))).unwrap();
    assert_eq!(open.can_place([16, 25], [2, 2], None), Err("machine"));
    // it stands taller than the trees: its pillar's top, seen over the forest, picks it
    let kit = Kit::stand_ins();
    let pillar = kit.machine("ore_vein").unwrap().high;
    assert!(pillar > kit.obstacle(duo_pocket::Obstacle::Tree).unwrap().high);
    let cam =
        IsoCamera { target: [5.5 * TILE_UNITS, 0.0, 5.5 * TILE_UNITS], zoom: 140.0 }.clamped(&i.bounds(size));
    let top = [5.5 * TILE_UNITS, pillar, 5.5 * TILE_UNITS];
    let [x, y] = camera::project(&cam.camera(size), size, top).unwrap();
    let p = i.pick(0.0, &cam, size, x, y);
    assert_eq!((p.node, p.obstacle, p.machine), (Some([5, 5]), None, None));
    // the spread: centred on the stone's tile, its size's tiles out
    let spread = kit.machine("ore_vein_spread_medium").unwrap();
    assert_eq!(spread.footprint, (5, 5));
}

#[test]
fn a_found_apricorn_tree_in_the_forest_is_picked_by_its_crown() {
    // (4c-3b: the red tree found at (5, 5), its own tile cleared, the forest round it: a tap on
    // its crown, over the forest, picks the plant, not a tree in front)
    let size = (1280, 720);
    let i = factory();
    let mut l = i.layout.clone();
    l.land.machines = vec![layout::MachineLayout {
        id: 7,
        kind: "apricorn_red".into(),
        tile: [5, 5],
        size: [1, 1],
        ..Default::default()
    }];
    l.land.cleared.push([5, 5]);
    let i = Island::new(l, Kit::stand_ins(), i.land().plan().clone(), |_, _| Some(pic(40, 50))).unwrap();
    let kit = Kit::stand_ins();
    let crown = kit.machine("apricorn_red").unwrap().high;
    assert!(crown > kit.obstacle(duo_pocket::Obstacle::Tree).unwrap().high, "taller than the forest");
    let cam =
        IsoCamera { target: [5.5 * TILE_UNITS, 0.0, 5.5 * TILE_UNITS], zoom: 140.0 }.clamped(&i.bounds(size));
    for k in [0.85, 0.95] {
        let at = [5.5 * TILE_UNITS, crown * k, 5.5 * TILE_UNITS];
        let [x, y] = camera::project(&cam.camera(size), size, at).unwrap();
        let p = i.pick(0.0, &cam, size, x, y);
        assert_eq!((p.machine, p.obstacle.map(|o| o.tile)), (Some(7), None), "{k} of the way up");
    }
}

#[test]
fn a_machines_look_follows_what_it_does_when_the_kit_has_one() {
    use layout::MachineState;
    let mut kit = Kit::stand_ins();
    let plain = kit.machine("mine").unwrap().clone();
    assert_eq!(kit.machine_look("mine", MachineState::Working), Some(&plain), "none yet: the plain one");
    let mut working = plain.clone();
    working.high += 1.0;
    kit.machines.insert("mine_working".into(), working.clone());
    assert_eq!(kit.machine_look("mine", MachineState::Working), Some(&working));
    assert_eq!(kit.machine_look("mine", MachineState::Full), Some(&plain));
    assert_eq!(MachineState::default(), MachineState::Idle);
}

#[test]
fn a_pokemon_clearing_a_boulder_stands_beside_it_and_the_boulder_is_tapped() {
    // card tozecm3z: a boulder on the meadow's north edge, the forest behind it and on both
    // sides; in front (south, the meadow) the worker covered all but a sliver of it
    let size = (1280, 720);
    let (id, boulder) = (3, [20, 9]);
    let area =
        Area { kind: duo_pocket::types::PlaceKind::Meadow, rect: Rect { at: (10, 10), size: (22, 22) } };
    let mut shape = LandShape {
        areas: vec![area],
        start: vec![area.rect],
        density: vec![(duo_pocket::Obstacle::Tree, 1000)],
        ..LandShape::open((52, 42))
    };
    shape.edits.insert((boulder[0], boulder[1]), Some(duo_pocket::Obstacle::Boulder));
    let plan = LandPlan::new(shape).unwrap();
    let mut l = layout(1, 4);
    l.land = layout::LandLayout {
        clearing: vec![layout::ClearingLayout { tile: boulder, member: Some(id) }],
        ..Default::default()
    };
    let i = Island::new(l, Kit::stand_ins(), plan, |_, _| Some(pic(40, 50))).unwrap();
    let r = i.residents.iter().find(|r| r.id == id).unwrap();
    let at = (r.foot[0] / TILE_UNITS, r.foot[2] / TILE_UNITS);
    let (mx, mz) = (20.5, 9.5);
    assert_eq!(at, (mx - land::WORKER_OFF, mz + land::WORKER_OFF), "south-west of it: on the screen's left");
    // the boulder's middle, a little above the ground, is the boulder's, not the worker's
    let cam =
        IsoCamera { target: [mx * TILE_UNITS, 0.0, mz * TILE_UNITS], zoom: 160.0 }.clamped(&i.bounds(size));
    let [x, y] = over_tile(&cam, size, boulder);
    let p = i.pick(0.0, &cam, size, x, y);
    assert_eq!(p.member, None);
    assert_eq!(p.obstacle.map(|h| (h.tile, h.kind)), Some((boulder, duo_pocket::Obstacle::Boulder)));
    // and the worker is still tapped on its own middle, beside the boulder
    let foot = [r.foot[0], 20.0, r.foot[2]];
    let [wx, wy] = camera::project(&cam.camera(size), size, foot).unwrap();
    assert_eq!(i.pick(0.0, &cam, size, wx, wy).member, Some(id));
}

#[path = "animated_tests.rs"]
mod animated_machines;

#[test]
fn a_found_clay_pit_in_the_forest_is_picked_through_the_trees_in_front() {
    // card 1pkhupwm: the pit found at (5, 5), its own tile cleared, the forest round it. It is
    // 14 units high, the trees 52: at the camera's 35° the trees three tiles in front stood over
    // it, so a tap anywhere on it picked a tree. What covers the land never hides a machine.
    let size = (1280, 720);
    let i = factory();
    let mut l = i.layout.clone();
    l.land.machines = vec![layout::MachineLayout {
        id: 7,
        kind: "clay_pit".into(),
        tile: [5, 5],
        size: [1, 1],
        ..Default::default()
    }];
    l.land.cleared.push([5, 5]);
    let i = Island::new(l, Kit::stand_ins(), i.land().plan().clone(), |_, _| Some(pic(40, 50))).unwrap();
    let kit = Kit::stand_ins();
    let high = kit.machine("clay_pit").unwrap().high;
    assert!(high < kit.obstacle(duo_pocket::Obstacle::Tree).unwrap().high, "lower than the forest");
    let cam =
        IsoCamera { target: [5.5 * TILE_UNITS, 0.0, 5.5 * TILE_UNITS], zoom: 140.0 }.clamped(&i.bounds(size));
    let gl = cam.camera(size);
    for k in [0.1, 0.5, 0.9] {
        let [x, y] = camera::project(&gl, size, [5.5 * TILE_UNITS, high * k, 5.5 * TILE_UNITS]).unwrap();
        let p = i.pick(0.0, &cam, size, x, y);
        assert_eq!((p.machine, p.obstacle.map(|o| o.tile)), (Some(7), None), "{k} of the way up");
    }
    // where the island says it is on screen (tests tap there): its middle picks it
    let seen = i.on_screen(0.0, &cam, size);
    let [x, y, w, h] = seen.machines.iter().find(|m| m.id == 7).expect("the pit on screen").rect;
    assert_eq!(i.pick(0.0, &cam, size, x + w / 2.0, y + h / 2.0).machine, Some(7), "its box's middle");
    // a tree in front is still picked over the rest of its crown (here: the one south-east of
    // the pit, its crown's top, well above the pit on the screen)
    let [x, y] = camera::project(&gl, size, [6.5 * TILE_UNITS, 50.0, 6.5 * TILE_UNITS]).unwrap();
    let p = i.pick(0.0, &cam, size, x, y);
    assert_eq!(
        (p.machine, p.obstacle.map(|o| o.tile)),
        (None, Some([6, 6])),
        "the tree in front, over the pit"
    );
}

#[test]
fn a_pokemon_behind_a_tree_stays_hidden_when_a_machine_stands_behind_it() {
    // review L5 of work/pocket-blockers: the forest leaves the race only against a machine. The
    // pit at (5, 5), the tile in front (5, 6) cleared, member 1 clearing the tree at (5, 7) and
    // so standing on (5, 6), between the trees in front and the pit
    let size = (1280, 720);
    let i = factory();
    let mut l = i.layout.clone();
    l.land.machines = vec![layout::MachineLayout {
        id: 7,
        kind: "clay_pit".into(),
        tile: [5, 5],
        size: [1, 1],
        ..Default::default()
    }];
    l.land.cleared.extend([[5, 5], [5, 6]]);
    l.land.clearing = vec![layout::ClearingLayout { tile: [5, 7], member: Some(1) }];
    let i = Island::new(l, Kit::stand_ins(), i.land().plan().clone(), |_, _| Some(pic(40, 50))).unwrap();
    let r = i.residents.iter().find(|r| r.id == 1).unwrap();
    let cam =
        IsoCamera { target: [5.5 * TILE_UNITS, 0.0, 5.5 * TILE_UNITS], zoom: 140.0 }.clamped(&i.bounds(size));
    let gl = cam.camera(size);
    // every point of its card where the ray meets a tree, then the Pokémon, then the pit
    let (card, _) = i.member_card(r, 0.0, &cam);
    let [x0, y0, w, h] =
        i.on_screen(0.0, &cam, size).members.iter().find(|m| m.id == 1).expect("on screen").rect;
    let mut seen = 0;
    for k in 0..400 {
        let (x, y) = (x0 + w * (k % 20) as f32 / 20.0, y0 + h * (k / 20) as f32 / 20.0);
        let (from, dir) = cam.ray(size, x, y);
        let (Some((dt, _)), Some((dm, _, _)), Some((dp, _))) =
            (i.obstacle_hit(&gl, from, dir), hit_card(from, dir, &card), i.machine_hit(from, dir))
        else {
            continue;
        };
        if dt < dm && dm < dp {
            seen += 1;
            let p = i.pick(0.0, &cam, size, x, y);
            assert_eq!(
                (p.member, p.machine),
                (None, Some(7)),
                "at {x}, {y}: the tree hides the Pokémon, not the pit"
            );
        }
    }
    assert!(seen > 0, "some point has the tree, the Pokémon and the pit in a row");
}
