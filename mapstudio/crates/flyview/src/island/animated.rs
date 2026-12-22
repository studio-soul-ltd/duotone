//! The island's moving machines (docs/POCKET_DIMENSION.md "Built: the machines' own models"):
//! the pieces of our own models ([`super::models`]) that a clip moves, **uploaded once per kind**
//! and drawn at every machine of that kind by its own transform each frame.
//!
//! A machine's still part is drawn with the others in the machines' model
//! ([`super::land::Land::machines_model`]); here are only its moving pieces. Machines of one kind
//! share one [`Motion`] (the kit's part: [`super::kit::Kit::machine_look`]), so its pieces are
//! uploaded once, after the island's other models ([`Animated::new`]), and each frame gives each
//! piece the list of places it is drawn at (`GlScene::set_placements`): a machine out of view is
//! left out of the list, so twelve sawmills are one upload per piece and a few matrices a frame.
//!
//! A machine's state can change without building the island again
//! ([`super::Island::set_machine_states`]): its clip changes, its pieces stay.

use super::camera::in_view;
use super::kit::Kit;
use super::land::machine_middle;
use super::layout::{LandLayout, MachineState};
use super::models::Motion;
use super::place::{hash01, quarter_turn, SIDE_DEPTH};
use crate::gl::GlCamera;
use crate::gl::{ModelInstance, ObjectParams};
use crate::model::TILE_UNITS;
use crate::vec3::V3;
use dsmodel::math::Mat4;
use std::ops::Range;
use std::sync::Arc;

/// Every machine whose model moves, grouped by kind.
#[derive(Clone, Debug, Default)]
pub struct Animated {
    /// One per [`Motion`] (one kit part): its pieces' models in the island's models from `first`.
    kinds: Vec<Kind>,
    /// The machines, in the layout's order.
    machines: Vec<Moving>,
}

/// One kind's pieces, uploaded once.
#[derive(Clone, Debug)]
struct Kind {
    motion: Arc<Motion>,
    /// Its first piece's index in the island's models (`Island::models`); the others follow.
    first: usize,
}

/// One machine whose model moves.
#[derive(Clone, Debug)]
pub struct Moving {
    /// Its number (the layout's [`super::layout::MachineLayout::id`]).
    pub id: u16,
    /// Its kind ([`Animated`]'s `kinds`).
    kind: usize,
    /// Where it stands: world ← the part's space (its tiles' middle, turned).
    pub place: Mat4,
    /// What it is doing: the clip played.
    pub state: MachineState,
    /// Seconds its clip runs ahead of the island's clock, so two machines don't move as one.
    pub phase: f32,
    /// A box round it, world units (culling).
    pub bounds: (V3, V3),
}

/// One piece's model this frame and where it is drawn ([`Animated::draws_into`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PieceDraw {
    /// Its model's index in the island's models.
    pub model: usize,
    /// Its places in the frame's list of placements (empty: drawn nowhere).
    pub placements: Range<usize>,
}

/// What [`Animated::draws_into`] fills (kept between frames: nothing allocated once grown).
#[derive(Default)]
pub struct DrawScratch {
    /// Each piece's draw.
    pub pieces: Vec<PieceDraw>,
    /// Every placement (world ← piece, column-major), piece by piece.
    pub placements: Vec<[f32; 16]>,
    /// Working lists: the rig's bones, one machine's poses, the kind's machines in view and
    /// their pieces' transforms (machine by machine).
    bones: Vec<Mat4>,
    poses: Vec<Mat4>,
    seen: Vec<usize>,
    placed: Vec<Mat4>,
}

/// The phase of machine `id` in `state` of `motion`: a share of its clip (at least a second)
/// from its number, the same every time.
fn phase(motion: &Motion, id: u16, state: MachineState) -> f32 {
    hash01(u32::from(id), 53) * motion.length(state).max(1.0)
}

impl Animated {
    /// The machines of `land` whose model (as `kit` gives it for its state) moves, and the
    /// models to upload for their kinds' pieces, which go into the island's models from index
    /// `first` on.
    pub fn new(kit: &Kit, land: &LandLayout, first: usize) -> (Animated, Vec<ModelInstance>) {
        let mut out = Animated::default();
        let mut models = Vec::new();
        for m in &land.machines {
            let Some(part) = kit.machine_look(&m.kind, m.state) else { continue };
            let Some(motion) = &part.motion else { continue };
            // Rust note: `Arc::ptr_eq` asks whether two `Arc`s point at the same value (the same
            // kit part), not whether the values are equal.
            let kind = match out.kinds.iter().position(|k| Arc::ptr_eq(&k.motion, motion)) {
                Some(k) => k,
                None => {
                    out.kinds.push(Kind { motion: motion.clone(), first: first + models.len() });
                    models.extend(motion.pieces.iter().map(|p| ModelInstance {
                        model: p.model.clone(),
                        origin: [0.0; 3],
                        params: ObjectParams::default(),
                    }));
                    out.kinds.len() - 1
                }
            };
            let at = machine_middle(m);
            let t = TILE_UNITS;
            let (w, d) = (f32::from(m.size[0]) * t / 2.0, f32::from(m.size[1]) * t / 2.0);
            // (a turning piece may reach past the footprint a little: half a tile spare)
            let r = w.max(d) + t / 2.0;
            out.machines.push(Moving {
                id: m.id,
                kind,
                place: Mat4::translate(at).mul(&quarter_turn(m.turn)),
                state: m.state,
                phase: phase(motion, m.id, m.state),
                bounds: ([at[0] - r, -SIDE_DEPTH, at[2] - r], [at[0] + r, part.high + t, at[2] + r]),
            });
        }
        (out, models)
    }

    /// The machines, in the layout's order.
    pub fn machines(&self) -> &[Moving] {
        &self.machines
    }

    /// Machine `id`'s pieces' models (their indices in the island's models), if it moves.
    pub fn models_of(&self, id: u16) -> Option<Range<usize>> {
        let m = self.machines.iter().find(|m| m.id == id)?;
        let k = &self.kinds[m.kind];
        Some(k.first..k.first + k.motion.pieces.len())
    }

    /// Machine `id`'s motion, if it moves.
    pub fn motion_of(&self, id: u16) -> Option<&Arc<Motion>> {
        let m = self.machines.iter().find(|m| m.id == id)?;
        Some(&self.kinds[m.kind].motion)
    }

    /// Plays `state`'s clip on machine `id` from now on (its look the same part: the caller
    /// checks, [`super::Island::set_machine_states`]). A machine that doesn't move: nothing.
    pub fn set_state(&mut self, id: u16, state: MachineState) {
        if let Some(m) = self.machines.iter_mut().find(|m| m.id == id) {
            m.state = state;
            m.phase = phase(&self.kinds[m.kind].motion, id, state);
        }
    }

    /// Every piece's draw at `t` seconds (the island's clock) from `cam`, into `out` (emptied
    /// first): each kind's pieces in order, each placed at its kind's machines in view (one out
    /// of view isn't posed).
    pub fn draws_into(&self, t: f32, cam: &GlCamera, out: &mut DrawScratch) {
        out.pieces.clear();
        out.placements.clear();
        for (k, kind) in self.kinds.iter().enumerate() {
            let n = kind.motion.pieces.len();
            // the kind's machines in view, posed: `placed` holds machine by machine, n each
            out.seen.clear();
            out.placed.clear();
            for (i, m) in self.machines.iter().enumerate() {
                if m.kind != k || !in_view(cam, m.bounds.0, m.bounds.1) {
                    continue;
                }
                out.seen.push(i);
                kind.motion.poses_into(m.state, t + m.phase, &mut out.bones, &mut out.poses);
                out.placed.extend(out.poses.iter().map(|p| m.place.mul(p)));
            }
            // then piece by piece: each piece's places together
            for piece in 0..n {
                let from = out.placements.len();
                for j in 0..out.seen.len() {
                    out.placements.push(out.placed[j * n + piece].to_cols());
                }
                out.pieces
                    .push(PieceDraw { model: kind.first + piece, placements: from..out.placements.len() });
            }
        }
    }
}

/// Whether [`super::Island::set_machine_states`] could show the new states on the island as it
/// is.
// Rust note: `#[must_use]` makes the compiler warn when a caller drops the answer unread: one
// that needs a rebuild must not be missed.
#[must_use]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatesApplied {
    /// Shown: each machine plays its new state's clip, or looks the same in it.
    Live,
    /// A machine's look in its new state is another kit part (`<kind>_working`: a look of its
    /// own, not a clip): the island must be built again from a layout with the new states.
    /// Those machines keep their old state until then; the others were set.
    NeedsRebuild,
}
