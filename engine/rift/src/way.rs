//! Where a day's rooms stand on the map: a way over a grid of blocks that never crosses itself
//! (docs/RIFTS_PLAN.md "How C lays a Rift out").
//!
//! The entrance is always at the same block, so the way in lands on the same tile every day. It has
//! its passage north and the boss's room its passage south, so the first and the last step go north;
//! the steps between may turn anywhere. One room of the way, the fork, has a free block beside it for the rest room, a
//! dead end off the way (docs/RIFTS_PLAN.md "The rest room"). A way that leaves none there is no way for a Rift.

use crate::Block;
use crate::dice::Dice;

/// The grid's blocks a side. The outermost ring stays rock: the camera sees past a room's edge.
pub const GRID: u8 = 9;
/// The entrance's block: the middle of the lowest row with rock below it.
pub const ENTRANCE: Block = Block { x: 4, y: 7 };

/// North, south, west, east, as (x, y): y grows to the south.
const STEPS: [(i8, i8); 4] = [(0, -1), (0, 1), (-1, 0), (1, 0)];

/// The day's way: the entrance's block, one for each of `rooms` rooms, the boss's; and the block beside it that room
/// `fork` (1 = the first) opens to as well. Every way there is comes up equally often, and so does every free block
/// beside its fork.
pub(crate) fn draw(day: u32, rooms: usize, fork: usize) -> (Vec<Block>, Block) {
    let mut all = ways_with_a_fork(rooms, fork);
    let (way, mut beside) = all.swap_remove(Dice::new(day, "way").below(all.len()));
    let picked = Dice::new(day, "fork").below(beside.len());
    (way, beside.swap_remove(picked))
}

/// The ways with a free block beside room `fork`, each with those blocks.
fn ways_with_a_fork(rooms: usize, fork: usize) -> Vec<(Vec<Block>, Vec<Block>)> {
    let with_free = |way: Vec<Block>| {
        let free: Vec<Block> = STEPS.iter().filter_map(|&step| free(&way, way[fork], step)).collect();
        (way, free)
    };
    ways(rooms).into_iter().map(with_free).filter(|(_, free)| !free.is_empty()).collect()
}

/// Every way with that many rooms, always in the same order. (Six rooms have 106, so
/// listing them all is quicker to trust than drawing step by step into dead ends.)
fn ways(rooms: usize) -> Vec<Vec<Block>> {
    let mut ways = vec![vec![ENTRANCE]];
    for step in 0..=rooms {
        // Rust note: a slice of an array, `&STEPS[..1]`, is a view of its first entry: north only.
        let steps = if step == 0 || step == rooms { &STEPS[..1] } else { &STEPS[..] };
        ways = ways.iter().flat_map(|way| steps.iter().filter_map(|&step| longer(way, step))).collect();
    }
    ways
}

/// The way with one more block, if that one is free.
fn longer(way: &[Block], step: (i8, i8)) -> Option<Vec<Block>> {
    let next = free(way, *way.last()?, step)?;
    Some([way, &[next]].concat())
}

/// The block one step from `from`, if it is inside the ring of rock and not on the way.
fn free(way: &[Block], from: Block, (dx, dy): (i8, i8)) -> Option<Block> {
    let next = Block { x: from.x.checked_add_signed(dx)?, y: from.y.checked_add_signed(dy)? };
    let inside = 1..GRID - 1;
    (inside.contains(&next.x) && inside.contains(&next.y) && !way.contains(&next)).then_some(next)
}

/// Which side of block `from` its neighbour `to` is on: 0 north, 1 south, 2 west, 3 east. None: not a neighbour.
pub(crate) fn side_of(from: Block, to: Block) -> Option<u8> {
    let step = (to.x as i8 - from.x as i8, to.y as i8 - from.y as i8);
    STEPS.iter().position(|&s| s == step).map(|side| side as u8)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn every_way_can_be_walked() {
        for rooms in 3..=6 {
            let ways = ways(rooms);
            for way in &ways {
                assert_eq!(way.len(), rooms + 2);
                assert_eq!(way[0], ENTRANCE);
                assert_eq!(way.iter().collect::<BTreeSet<_>>().len(), way.len(), "crosses itself: {way:?}");
                let inside = 1..GRID - 1;
                assert!(way.iter().all(|b| inside.contains(&b.x) && inside.contains(&b.y)), "{way:?}");
                let steps: Vec<(i8, i8)> = way
                    .windows(2)
                    .map(|w| (w[1].x as i8 - w[0].x as i8, w[1].y as i8 - w[0].y as i8))
                    .collect();
                assert!(steps.iter().all(|step| STEPS.contains(step)), "{way:?}");
                assert_eq!((steps[0], steps[rooms]), (STEPS[0], STEPS[0]), "{way:?}");
            }
            assert_eq!(ways.iter().collect::<BTreeSet<_>>().len(), ways.len());
        }
    }

    /// Only the few ways that curl round their own fork are left out, and the days use all the others with every
    /// free block beside them.
    #[test]
    fn the_days_use_every_way_and_every_fork() {
        for (rooms, fork) in [(4, 2), (5, 3), (6, 3)] {
            let all = ways_with_a_fork(rooms, fork);
            assert!(all.len() * 10 >= ways(rooms).len() * 9, "{rooms} rooms: {} ways", all.len());
            for (way, beside) in &all {
                assert!(
                    beside.iter().all(|&block| side_of(way[fork], block).is_some() && !way.contains(&block))
                );
            }
            let met: BTreeSet<_> = (0..10_000).map(|day| draw(day, rooms, fork)).collect();
            assert_eq!(met.len(), all.iter().map(|(_, beside)| beside.len()).sum::<usize>(), "{rooms} rooms");
        }
    }
}
