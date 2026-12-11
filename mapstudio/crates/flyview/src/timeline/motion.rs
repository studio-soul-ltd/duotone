//! How an actor moves ([`super::Timeline`]'s `moves`): where it is and what it shows while a
//! move plays (walk, turn, hop, step, fly), and when each move is done.

use super::{walk_pace, Action, Move, FLY_HEIGHT, FLY_SPEED, HOP_HEIGHT, HOP_TIME};
use crate::crowd::TILE_TIME;
use crate::model::TILE_UNITS;

/// How long each picture of a flying figure's wing beat shows (seconds): the walk pictures
/// played quicker than a walk read as flapping (0.12 = about four beats a second).
const FLAP_TIME: f32 = 0.12;
/// How far a flying figure sinks while its wings go down, then rises again while they come up
/// (tiles): a bird's bob on each beat. It sinks faster than it climbs
/// at the start, so every beat shows a dip.
const FLAP_BOB: f32 = 0.45;

/// When an actor that starts at tile `at` is done with `moves`, and the tile it ends on.
pub(crate) fn moves_end(at: [f32; 2], moves: &[Move]) -> (f32, [f32; 2]) {
    moves.iter().fold((0.0, at), after_move)
}

/// `(when it is free, where it stands)` after move `m`, from `done` (the same before it): the
/// move starts at its `t` or when the one before is done, whichever is later.
pub(crate) fn after_move(done: (f32, [f32; 2]), m: &Move) -> (f32, [f32; 2]) {
    let (free_at, pos) = done;
    let end = match &m.action {
        Action::Walk { path, .. } => path.last().copied().unwrap_or(pos),
        Action::Fly { to, .. } => *to,
        _ => pos,
    };
    (m.t.max(free_at) + length_of(&m.action, pos), end)
}

/// The tile paths of the walks among `moves`.
pub(super) fn walk_paths<'a>(moves: impl Iterator<Item = &'a Move>) -> impl Iterator<Item = &'a [[f32; 2]]> {
    moves.filter_map(|m| match &m.action {
        Action::Walk { path, .. } => Some(path.as_slice()),
        _ => None,
    })
}

/// Calls `visit` at every tile (a whole step apart) along `paths`, one after the other,
/// starting from tile `from` (not visited itself).
pub(crate) fn walk_lines<'a>(
    mut from: [f32; 2],
    paths: impl Iterator<Item = &'a [[f32; 2]]>,
    visit: &mut impl FnMut(f32, f32),
) {
    for p in paths.flatten() {
        let n = ((p[0] - from[0]).abs().max((p[1] - from[1]).abs()).ceil() as i32).max(1);
        for k in 1..=n {
            let f = k as f32 / n as f32;
            visit(from[0] + (p[0] - from[0]) * f, from[1] + (p[1] - from[1]) * f);
        }
        from = *p;
    }
}

/// How long a move takes (a walk measured from tile `from`).
fn length_of(action: &Action, from: [f32; 2]) -> f32 {
    match action {
        Action::Walk { path, speed, run } => {
            let speed = walk_pace(*speed, *run);
            let mut at = from;
            let mut len = 0.0;
            for p in path {
                len += ((p[0] - at[0]).powi(2) + (p[1] - at[1]).powi(2)).sqrt();
                at = *p;
            }
            len / speed.max(1e-3)
        }
        Action::Turn { .. } => 0.0,
        Action::Hop {} => HOP_TIME,
        Action::StepInPlace { length } => *length,
        Action::Fly { to, speed, .. } => {
            ((to[0] - from[0]).powi(2) + (to[1] - from[1]).powi(2)).sqrt() / fly_pace(*speed)
        }
    }
}

/// A fly's pace in tiles a second (its `speed`, else [`FLY_SPEED`]; never 0).
fn fly_pace(speed: Option<f32>) -> f32 {
    speed.unwrap_or(FLY_SPEED).max(1e-3)
}

/// An actor's state while its moves play.
#[derive(Clone, Copy, Debug)]
pub(super) struct State {
    pub(super) x: f32,
    pub(super) z: f32,
    pub(super) dir: (f32, f32),
    pub(super) step: usize,
    pub(super) lift: f32,
    pub(super) run: bool,
}

/// `s` after `dt` seconds of `action`, and whether the move is still running then.
pub(super) fn play(s: &State, action: &Action, dt: f32) -> (State, bool) {
    let mut n = *s;
    let dt = dt.max(0.0);
    match action {
        Action::Turn { facing } => {
            n.dir = facing.dir();
            (n, false)
        }
        Action::Hop {} => {
            let u = dt / HOP_TIME;
            n.lift = if u < 1.0 { 4.0 * HOP_HEIGHT * u * (1.0 - u) } else { 0.0 };
            (n, u < 1.0)
        }
        Action::StepInPlace { length } => {
            n.step = ((dt / (TILE_TIME * 0.5)) as usize) % 4;
            (n, dt < *length)
        }
        Action::Fly { to, height, speed } => {
            let (dx, dz) = (to[0] - s.x, to[1] - s.z);
            let len = (dx * dx + dz * dz).sqrt();
            let u = (dt * fly_pace(*speed) / len.max(1e-3)).min(1.0);
            if len > 1e-6 {
                n.dir = (dx / len, dz / len);
            }
            n.x = s.x + dx * u;
            n.z = s.z + dz * u;
            // a take-off: climbing fastest at first, then levelling out (an ease-out; a square
            // root here leapt half a tile in the first frame)
            let climb = u * (2.0 - u) * height.unwrap_or(FLY_HEIGHT) * TILE_UNITS;
            // one beat = two pictures: wings down (the standing picture: it sinks), then wings
            // up (the step's: it rises back); 0 at the start, so the take-off has no jump
            let beat = (dt / (2.0 * FLAP_TIME)).fract();
            let bob = -0.5 * (1.0 - (beat * std::f32::consts::TAU).cos()) * FLAP_BOB * TILE_UNITS;
            n.lift = climb + bob;
            n.step = (dt / FLAP_TIME) as usize % 4;
            (n, u < 1.0)
        }
        Action::Walk { path, run, speed } => {
            let walked = walk_pace(*speed, *run) * dt;
            let mut left = walked;
            let mut at = (s.x, s.z);
            for p in path {
                let (dx, dz) = (p[0] - at.0, p[1] - at.1);
                let len = (dx * dx + dz * dz).sqrt();
                if len < 1e-6 {
                    continue;
                }
                n.dir = (dx / len, dz / len);
                if left < len {
                    let k = left / len;
                    n.x = at.0 + dx * k;
                    n.z = at.1 + dz * k;
                    n.step = (walked * 2.0) as usize % 4;
                    n.run = *run;
                    return (n, true);
                }
                left -= len;
                at = (p[0], p[1]);
            }
            n.x = at.0;
            n.z = at.1;
            (n, false)
        }
    }
}
