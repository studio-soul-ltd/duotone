//! The island's tests: laid out from a layout, a frame's cards, picking, what's on screen,
//! culling. The ROM's pictures and parts are stood in for by made-up ones (crate::battlers and
//! crate::island::kit have the ROM tests).

use super::layout::{Decoration, PlaceKind, PlaceLayout, Resident, StationLayout};
use super::*;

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
                    .map(|i| Resident { id: p * 100 + i, species: (i % 7) as u16 + 1, form: 0 })
                    .collect(),
                decorations: vec![Decoration { kind: "lamp".into(), tile: [10, 20], turn: 0 }],
            })
            .collect(),
        stations: vec![
            StationLayout { kind: StationKind::Farm, crop: Some(1), stat: None },
            StationLayout { kind: StationKind::Mine, crop: None, stat: None },
            StationLayout { kind: StationKind::Bench, crop: None, stat: None },
            StationLayout { kind: StationKind::Machine, crop: None, stat: Some("speed".into()) },
        ],
    }
}

fn island(places: usize, n: u32) -> Island {
    Island::new(layout(places, n), Kit::stand_ins(), |species, _| (species != 7).then(|| pic(40, 50)))
        .unwrap()
}

#[test]
fn sixteen_pokemon_each_species_read_once() {
    let mut asked = Vec::new();
    let i = Island::new(layout(1, 16), Kit::stand_ins(), |s, _| {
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
    assert_eq!(i.models().len(), 2, "the place and the night sky");
    assert!(i.triangles() > 100, "{}", i.triangles());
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
    // 16 Pokémon + 16 shadows + the crops on the farm's inner tiles + 4 signs
    let farm = i.places[0].fixed.iter().find(|f| f.part == "farm").unwrap();
    let crops = (farm.size.0 as usize - 2) * (farm.size.1 as usize - 2);
    assert_eq!(f.cards.len(), 16 * 2 + crops + 4);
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
fn the_idle_motion_stays_small_and_hops_now_and_then() {
    let i = island(1, 4);
    let r = &i.residents[0];
    let view = near(&i).view_at(r.foot);
    let (still, _) = Island::pokemon_card(r, 0.0, &view);
    let mut lifts = 0;
    for k in 0..240 {
        let t = k as f32 * 0.05;
        let (c, lift) = Island::pokemon_card(r, t, &view);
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
    let (on, _) = i.on_screen(1.0, &o, size);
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
    assert_eq!(i.models().len(), 4, "three places and the night sky");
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
    let (on, stations) = i.on_screen(0.0, &i.over(0, 260.0, &b), size);
    assert!(on.iter().all(|m| m.place != 2));
    assert_eq!(stations.len(), 4);
    assert_eq!(stations[3].label, "SPEED MACHINE");
}

#[test]
fn the_island_is_ground_only_where_its_places_are() {
    let i = island(2, 1);
    let p = &i.places[1];
    let (x, z) = p.middle();
    assert_eq!(i.ground_at(x, z), Some(0.0));
    // the sky between the two places
    let gap = i.places[0].origin.0 + (place::PLACE_W + place::PLACE_GAP / 2) as f32;
    assert_eq!(i.ground_at(gap, z), None);
    assert!(i.tile(gap as i32, z as i32).is_none());
    // the camera can't leave the island's area
    let b = i.bounds((1280, 720));
    let o = IsoCamera { target: [-1e6, 0.0, 1e6], zoom: 200.0 }.clamped(&b);
    assert_eq!(o.target[0], 0.0);
    // a pan or a zoom keeps the Pokémon pickable: after both, the middle of one's box picks it
    let size = (1280, 720);
    let cam = IsoCamera::whole(&b).pan(size, 120.0, 40.0, &b).zoom_at(size, 2.0, 500.0, 300.0, &b);
    let (on, _) = i.on_screen(0.0, &cam, size);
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
fn a_decoration_that_does_not_fit_is_refused() {
    let mut l = layout(1, 2);
    l.places[0].decorations.push(Decoration { kind: "lamp".into(), tile: [10, 20], turn: 0 });
    let e = Island::new(l, Kit::stand_ins(), |_, _| None).err().unwrap();
    assert!(e.contains("is on the lamp"), "{e}");
}

#[test]
fn a_bad_layout_is_refused() {
    let mut l = layout(1, 2);
    l.places[0].members[1].id = l.places[0].members[0].id;
    assert!(Island::new(l, Kit::stand_ins(), |_, _| None).is_err());
    assert!(Island::new(Layout::default(), Kit::stand_ins(), |_, _| None).is_err());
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
