//! The moving machines on the island (review M2, M4): each kind's pieces uploaded once and
//! placed at its machines in view, lined up with their still part; a state change plays another
//! clip without building the island again.

use super::*;
use crate::island::animated::StatesApplied;
use dsmodel::math::Mat4;
use layout::{MachineLayout, MachineState};

/// [`factory_land`] with two sawmills, the second turned a quarter, and `kit`.
fn two_sawmills(kit: Kit) -> Island {
    let mut l = layout(1, 4);
    let mill = |id: u16, tile: [u16; 2], turn: u8| MachineLayout {
        id,
        kind: "sawmill".into(),
        tile,
        size: [2, 2],
        turn,
        ..Default::default()
    };
    l.land.machines = vec![mill(1, [22, 22], 0), mill(2, [26, 22], 1)];
    Island::new(l, kit, factory_land(), |_, _| Some(pic(40, 50))).unwrap()
}

/// A camera over both sawmills.
fn over_the_mills() -> IsoCamera {
    IsoCamera { target: [25.0 * TILE_UNITS, 0.0, 23.0 * TILE_UNITS], zoom: 200.0 }
}

fn close(a: [f32; 3], b: [f32; 3]) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() < 1e-3)
}

/// A column-major matrix as the rig's.
fn mat(cols: &[f32; 16]) -> Mat4 {
    Mat4(std::array::from_fn(|r| std::array::from_fn(|c| cols[4 * c + r])))
}

fn triangles(m: &crate::model::Model) -> usize {
    m.meshes.iter().map(|x| x.indices.len() / 3).sum()
}

/// The machines' model (after the places, the sky, the plate and the chunks).
fn machines_model(i: &Island) -> &crate::model::Model {
    &i.models()[i.chunk_model(0) + i.land().chunks().len()].model
}

#[test]
fn one_upload_per_piece_placed_at_each_sawmill_in_view() {
    let i = two_sawmills(Kit::stand_ins());
    let motion = i.kit.machine("sawmill").unwrap().motion.clone().unwrap();
    let a = i.animated();
    assert_eq!(a.machines().len(), 2);
    // both sawmills share one kind: the same models, the kit's own pieces
    let pieces = a.models_of(1).unwrap();
    assert_eq!(a.models_of(2), Some(pieces.clone()));
    assert!(Arc::ptr_eq(a.motion_of(2).unwrap(), &motion));
    assert_eq!(pieces.len(), motion.pieces.len());
    assert_eq!(pieces.end, i.models().len(), "the pieces come last, once");
    for (k, index) in pieces.clone().enumerate() {
        assert!(Arc::ptr_eq(&i.models()[index].model, &motion.pieces[k].model), "piece {k}");
    }
    // in view: every piece drawn twice, at its own model
    let f = i.frame(0.5, &over_the_mills(), (1280, 720));
    assert_eq!(f.pieces.len(), pieces.len());
    for (p, index) in f.pieces.iter().zip(pieces) {
        assert_eq!((p.model, p.placements.len()), (index, 2));
    }
    assert_eq!(f.placements.len(), 2 * motion.pieces.len());
}

#[test]
fn pieces_out_of_view_are_drawn_nowhere() {
    let i = two_sawmills(Kit::stand_ins());
    let away = IsoCamera { target: [-5000.0, 0.0, -5000.0], zoom: 72.0 };
    let f = i.frame(0.5, &away, (1280, 720));
    assert!(!f.pieces.is_empty());
    assert!(f.pieces.iter().all(|p| p.placements.is_empty()));
    assert!(f.placements.is_empty());
}

#[test]
fn the_still_model_leaves_out_the_moving_bones() {
    let i = two_sawmills(Kit::stand_ins());
    let motion = i.kit.machine("sawmill").unwrap().motion.clone().unwrap();
    let whole = &i.kit.machine("sawmill").unwrap().model;
    let moving: usize = motion.pieces.iter().map(|p| triangles(&p.model)).sum();
    assert!(moving > 0);
    assert_eq!(triangles(machines_model(&i)), 2 * triangles(&motion.still));
    assert_eq!(triangles(whole), triangles(&motion.still) + moving);
}

#[test]
fn a_turned_machines_pieces_line_up_with_its_still_part() {
    let i = two_sawmills(Kit::stand_ins());
    let part = i.kit.machine("sawmill").unwrap();
    let motion = part.motion.clone().unwrap();
    // a piece idle doesn't move (at rest at every moment): where it is drawn must be where the
    // whole model, turned as the still part is, has it
    let at_rest = |k: usize| {
        [0.0, 0.37, 0.9, 1.6].iter().all(|&t| {
            let p = motion.poses(MachineState::Idle, t)[k];
            close(p.point([1.0, 2.0, 3.0]), [1.0, 2.0, 3.0]) && close(p.point([0.0; 3]), [0.0; 3])
        })
    };
    let k = (0..motion.pieces.len()).find(|&k| at_rest(k)).expect("a piece idle leaves alone");
    let f = i.frame(0.5, &over_the_mills(), (1280, 720));
    for (machine, m) in i.layout.land.machines.iter().enumerate() {
        let mut b = place::Builder::default();
        b.add_model("whole", &part.model, land::machine_middle(m), m.turn);
        let drawn: Vec<[f32; 3]> = b.model.meshes.iter().flat_map(|x| x.positions.iter().copied()).collect();
        let placement = mat(&f.placements[f.pieces[k].placements.start + machine]);
        for v in motion.pieces[k].model.meshes.iter().flat_map(|x| &x.positions) {
            let w = placement.point(*v);
            assert!(drawn.iter().any(|d| close(*d, w)), "machine {} (turn {}): {w:?}", m.id, m.turn);
        }
    }
}

#[test]
fn a_state_plays_its_clip_without_a_rebuild() {
    let mut i = two_sawmills(Kit::stand_ins());
    let cam = over_the_mills();
    let idle = i.frame(0.5, &cam, (1280, 720)).placements;
    let models = i.models().len();
    assert_eq!(
        i.set_machine_states(&[(1, MachineState::Working), (99, MachineState::Full)]),
        StatesApplied::Live
    );
    assert_eq!(i.layout.land.machines[0].state, MachineState::Working);
    assert_eq!(i.animated().machines()[0].state, MachineState::Working);
    assert_eq!(i.animated().machines()[1].state, MachineState::Idle);
    assert_eq!(i.models().len(), models, "nothing built again");
    let working = i.frame(0.5, &cam, (1280, 720)).placements;
    assert_ne!(idle, working, "the working clip moves something idle doesn't");
    // the same state again: nothing to do
    assert_eq!(i.set_machine_states(&[(1, MachineState::Working)]), StatesApplied::Live);
}

#[test]
fn a_state_with_a_look_of_its_own_needs_a_rebuild() {
    let mut kit = Kit::stand_ins();
    let plain = kit.machine("sawmill").unwrap().clone();
    kit.machines.insert("sawmill_working".into(), plain);
    let mut i = two_sawmills(kit);
    let applied = i.set_machine_states(&[(1, MachineState::Working), (2, MachineState::Full)]);
    assert_eq!(applied, StatesApplied::NeedsRebuild);
    // the one that needs it keeps its state; the other is set
    assert_eq!(i.layout.land.machines[0].state, MachineState::Idle);
    assert_eq!(i.animated().machines()[0].state, MachineState::Idle);
    assert_eq!(i.layout.land.machines[1].state, MachineState::Full);
}
