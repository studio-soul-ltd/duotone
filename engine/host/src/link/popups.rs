//! The ability pop-ups in a server command queue, for the battle panel's ability tabs.
//!
//! The Pokémon IDs of the ability pop-ups (server command 0x57, `AbilityPopupIn`) in the queue of
//! an adapter command 8, in order. This walk was the app glue's (`popupIds` in the fork's
//! `IronEngine.cpp`) until Refactor 5 and is kept as it was: it only needs each command's size,
//! not its arguments (the codec that reads arguments is [`crate::scq`]).
//!
//! The queue: a u16 id (big-endian), then its arguments packed by a format. Messages
//! (0x5A–0x5D): a u16 number (0x5C / 0x5D: plus a u16 sound), then u32 arguments up to the u32
//! 0xFFFF0000. 0x5F n: skip n bytes. A command that can't be sized stops the walk (what was found
//! so far stands).

use crate::scq;

/// The most pop-ups kept for the panel (older ones are dropped).
pub const KEPT: usize = 32;

const ABILITY_POPUP_IN: usize = 0x57;
/// Damage to several Pokémon: its first byte is how many ID bytes follow the fields.
const DAMAGE_SEVERAL: usize = 0x33;
const SKIP: usize = 0x5F;

/// A format's size in bytes (None = not a format this walk knows).
fn size_of(format: u8) -> Option<usize> {
    // Rust note: `|` in a `match` arm means "any of these values".
    Some(match format {
        0x01 | 0x32 | 0x42 => 1,
        0x02 | 0x03 | 0x11 | 0x14 | 0x23 => 2,
        0x12 | 0x13 | 0x16 | 0x25 | 0x33 => 3,
        0x04 | 0x06 | 0x24 | 0x43 | 0x44 => 4,
        0x22 | 0x34 => 5,
        0x05 | 0x15 | 0x53 | 0x54 => 6,
        0x07 | 0x26 => 7,
        0x08 => 8,
        _ => return None,
    })
}

/// Every command in `queue` in order: `each(command, its bytes, where the next one starts)`.
pub(super) fn walk<'q>(queue: &'q [u8], mut each: impl FnMut(usize, &'q [u8], usize)) {
    let n = queue.len();
    let mut pos = 0;
    while pos + 2 <= n {
        let cmd = usize::from(queue[pos]) << 8 | usize::from(queue[pos + 1]);
        pos += 2;
        let start = pos;
        if cmd == SKIP {
            let Some(skipped) = queue.get(pos).and_then(|&k| queue.get(pos + 1..pos + 1 + usize::from(k)))
            else {
                break;
            };
            pos += 1 + skipped.len();
            each(cmd, skipped, pos);
            continue;
        }
        if scq::is_message(cmd as u16) {
            pos += if cmd >= 0x5C { 4 } else { 2 };
            while pos + 4 <= n {
                let word = u32::from_be_bytes([queue[pos], queue[pos + 1], queue[pos + 2], queue[pos + 3]]);
                pos += 4;
                if word == 0xFFFF_0000 {
                    break;
                }
            }
        } else {
            let Some(size) = scq::FORMAT_OF.get(cmd).copied().and_then(size_of) else { break };
            if pos + size > n {
                break;
            }
            pos += size;
            if cmd == DAMAGE_SEVERAL {
                pos += usize::from(queue[start]);
            }
        }
        each(cmd, queue.get(start..pos).unwrap_or_default(), pos);
    }
}

/// The Pokémon IDs (0–31) of every ability pop-up in `queue`, in order.
pub fn ability_popups(queue: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    walk(queue, |cmd, bytes, _| {
        if cmd == ABILITY_POPUP_IN {
            out.push(bytes[0] & 0x1F);
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The glue's own table of formats by command id (`formatOf` in `popupIds`), as it was.
    const GLUE_FORMAT_OF: [u8; 0x60] = [
        0, 0x12, 0x12, 0x01, 0x03, 0x03, 0x42, 0x03, 0x03, 0x03, 0x03, 0x08, 0x01, 0x01, 0x22, 0x53, 0x01,
        0x12, 0x04, 0x33, 0x12, 0x53, 0x12, 0x12, 0x26, 0x02, 0x02, 0x02, 0x02, 0x12, 0x12, 0x15, 0x01, 0x22,
        0x02, 0x01, 0x01, 0x33, 0x02, 0x12, 0x01, 0x32, 0x01, 0x01, 0x02, 0x26, 0x01, 0x01, 0x24, 0x42, 0x43,
        0x43, 0x01, 0x02, 0x01, 0x23, 0x23, 0x01, 0x01, 0x02, 0x12, 0x14, 0x07, 0x02, 0x01, 0x01, 0x01, 0x42,
        0x23, 0x22, 0x16, 0x12, 0x32, 0x12, 0x54, 0x01, 0x11, 0x12, 0x43, 0x02, 0x14, 0x01, 0x01, 0x02, 0x13,
        0x11, 0x01, 0x01, 0x01, 0x12, 0x00, 0x00, 0x10, 0x10, 0, 0,
    ];

    #[test]
    fn the_codecs_table_sizes_every_command_as_the_glues_did() {
        // Rust note: `zip` walks two lists side by side; `enumerate` adds each pair's number.
        for (id, (ours, glue)) in scq::FORMAT_OF.iter().zip(&GLUE_FORMAT_OF).enumerate().take(0x60) {
            if scq::is_message(id as u16) || id == SKIP {
                continue; // (walked by their own rules before the table is asked)
            }
            assert_eq!(
                size_of(*ours),
                size_of(*glue),
                "command {id:#x}: the codec's format {ours:#x}, the glue's {glue:#x}"
            );
        }
    }

    #[test]
    fn pop_ups_are_found_between_other_commands_and_messages() {
        let queue = scq::encode(&[
            (0x57, vec![3]),                    // a pop-up for Pokémon 3
            (0x5A, vec![12, 3, 7]),             // a message with two arguments
            (scq::id::SUBTRACT_HP, vec![3, 5]), // something else
            (0x57, vec![6]),
        ])
        .unwrap();
        assert_eq!(ability_popups(&queue), vec![3, 6]);
        assert_eq!(ability_popups(&[]), Vec::<u8>::new());
    }

    #[test]
    fn a_command_it_cant_size_stops_the_walk() {
        let mut queue = scq::encode(&[(0x57, vec![1])]).unwrap();
        queue.extend([0x00, 0x7F, 9, 9]); // command 0x7F: not in the table
        queue.extend(scq::encode(&[(0x57, vec![2])]).unwrap());
        assert_eq!(ability_popups(&queue), vec![1], "what was found before it stands");
        // a queue cut short in the middle of a command
        let cut = scq::encode(&[(0x57, vec![4]), (0x57, vec![5])]).unwrap();
        assert_eq!(ability_popups(&cut[..cut.len() - 1]), vec![4]);
    }
}
