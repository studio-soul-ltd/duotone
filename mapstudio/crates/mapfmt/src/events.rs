//! Zone events: NARC `a/1/2/6` (616 files in Black 2; zone header field 11 picks one). What is
//! placed on a zone's map: furniture (things you check), characters, doors and trigger tiles.
//!
//! ```text
//! +0  u32  size of what follows up to the end of the triggers (4 count bytes + the entries)
//! +4  u8   furniture count      +5 u8 character count
//! +6  u8   warp (door) count    +7 u8 trigger count
//! +8  ...  furniture 20 B each, characters 36 B each, warps 20 B each, triggers 22 B each
//! ..  ...  trailing bytes past the size (4–52 bytes: 381 files end "00 00 00 00"; the others
//!          look like u16 lists, e.g. "02 00 01 00 00 00 04 00 ..."), kept raw
//! ```
//! Checked over every file: the size always equals 4 + the entries exactly. File 615 is only the
//! u32 0 (no counts at all), kept as [`ZoneEvents::bare`].
//!
//! Field meanings come from tools/events/story.py, geo.py, src/events/daily_dealer.py,
//! docs/EVENT_EDITOR.md and value counts over all files (`mapfmt-dump zone`). Positions: furniture,
//! characters and triggers in tiles; warps in sixteenths of a tile. Every u16 is kept, named
//! `unknown_*` (by byte offset) where its meaning isn't known.

use crate::{bytes, Error, Result};

/// Something on the map you can check (a sign, a bin, a PC): 20 bytes.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Furniture {
    /// +0: script run when checked (zone script n = entry n - 1; 2000+ shared scripts).
    pub script: u16,
    /// +2: when A checks it (0, 1, 2, 4 seen): 0 / 1 always, 2 not once its script's flag is set,
    /// 3 and up never (docs/GAME_FACTS.md "Checking furniture").
    pub unknown_2: u16,
    /// +4: the facing that reads it (0 up, 1 right, 2 left, 3 down, 4 any, 5 left or right,
    /// 6 up or down; 4 most common).
    pub kind: u16,
    /// +6: 0 a grid map's tile check, 1 a rail map's.
    pub unknown_6: u16,
    /// +8: x in tiles.
    pub x: u16,
    /// +10: unknown (almost always 0).
    pub unknown_10: u16,
    /// +12: z in tiles.
    pub z: u16,
    /// +14: unknown (always 0 in Black 2).
    pub unknown_14: u16,
    /// +16: height, i32 in sixteenths of a tile (16, 32, 48, ...; negative ones end in 0xFFFF).
    pub height: i32,
}

/// A character standing on the map: 36 bytes (18 u16).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Npc {
    /// +0: id within the zone (scripts move characters by it).
    pub id: u16,
    /// +2: overworld model (`a/0/4/7`).
    pub model: u16,
    /// +4: movement (0 stands, 2 looks around, 3 walks within the range, 14–17 ...).
    pub movement: u16,
    /// +6: type (0 most; 1, 4, 5, 6 ...).
    pub kind: u16,
    /// +8: hide flag: while this flag is set the character isn't there (0 = always there).
    pub flag: u16,
    /// +10: script run when talked to (3000 + id = a trainer).
    pub script: u16,
    /// +12: facing (0 up, 1 down, 2 left, 3 right).
    pub facing: u16,
    /// +14: sight range in tiles (trainers).
    pub sight: u16,
    /// +16: unknown.
    pub unknown_16: u16,
    /// +18: unknown (always 0 in Black 2).
    pub unknown_18: u16,
    /// +20: walking range across, in tiles.
    pub range_x: u16,
    /// +22: walking range down, in tiles.
    pub range_z: u16,
    /// +24: unknown (0 or 1).
    pub unknown_24: u16,
    /// +26: unknown (always 0 in Black 2).
    pub unknown_26: u16,
    /// +28: x in tiles.
    pub x: u16,
    /// +30: z in tiles.
    pub z: u16,
    /// +32: height, fx32 in world units (4096 = 1.0; a tile is 16.0), so `height >> 12` = the
    /// ground height in sixteenths of a tile (as the event editor's triggers use it).
    pub height: i32,
}

/// A door: 20 bytes. Stepping on it takes the player to door `door` of zone `zone`.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Warp {
    /// +0: target zone.
    pub zone: u16,
    /// +2: target door: index among the target zone's warps, where the player arrives.
    pub door: u16,
    /// +4: door type << 8 | direction (type 4 = walk into, 1 = exit mat; direction 1 down,
    /// 2 up, 3 right, 4 left: src/events/zz_maps.py).
    pub kind: u16,
    /// +6: unknown (0 or 1).
    pub unknown_6: u16,
    /// +8: x in sixteenths of a tile (a door's middle is x * 16 + 8).
    pub x: u16,
    /// +10: height in sixteenths of a tile (probably: 0, 16, 32, ...).
    pub y: u16,
    /// +12: z in sixteenths of a tile.
    pub z: u16,
    /// +14: width in tiles.
    pub width: u16,
    /// +16: depth in tiles.
    pub depth: u16,
    /// +18: unknown (0–3).
    pub unknown_18: u16,
}

/// A trigger area: 22 bytes. Runs `script` when the player steps on it while `var == value`.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Trigger {
    /// +0: script to run.
    pub script: u16,
    /// +2: the value `var` must have.
    pub value: u16,
    /// +4: the story variable checked (0x4000+).
    pub var: u16,
    /// +6: unknown (0, 6, 2, 3, 1).
    pub unknown_6: u16,
    /// +8: unknown (0 or 1).
    pub unknown_8: u16,
    /// +10: x in tiles.
    pub x: u16,
    /// +12: z in tiles.
    pub z: u16,
    /// +14: width in tiles.
    pub width: u16,
    /// +16: depth in tiles.
    pub depth: u16,
    /// +18: ground height in sixteenths of a tile (0 = never runs, per the event editor).
    pub height: i16,
    /// +20: unknown (always 0 in Black 2).
    pub unknown_20: u16,
}

/// A whole events file.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ZoneEvents {
    /// Things to check.
    pub furniture: Vec<Furniture>,
    /// Characters.
    pub npcs: Vec<Npc>,
    /// Doors.
    pub warps: Vec<Warp>,
    /// Trigger areas.
    pub triggers: Vec<Trigger>,
    /// The bytes after the triggers (past the size field's reach), unchanged.
    pub trailing: Vec<u8>,
    /// The file is only a u32 0, without even the count bytes (file 615). Writing gives that
    /// again while every list is empty.
    pub bare: bool,
}

/// Reads u16 number `i` of an entry starting at `at`.
fn h(b: &[u8], at: usize, i: usize) -> u16 {
    bytes::u16_at(b, at + 2 * i)
}

impl ZoneEvents {
    /// Parses an events file.
    pub fn parse(b: &[u8]) -> Result<ZoneEvents> {
        bytes::slice(b, 0, 4, "events size")?;
        let size = bytes::u32_at(b, 0) as usize;
        if b.len() == 4 && size == 0 {
            return Ok(ZoneEvents { bare: true, ..Default::default() });
        }
        bytes::slice(b, 4, 4, "events counts")?;
        let (nf, nn, nw, nt) = (b[4] as usize, b[5] as usize, b[6] as usize, b[7] as usize);
        let body = 4 + 20 * nf + 36 * nn + 20 * nw + 22 * nt;
        if size != body {
            return Err(Error::Format(format!("events: size field {size}, but the counts make {body}")));
        }
        bytes::slice(b, 4, body, "events entries")?;
        let mut at = 8;
        let mut ev = ZoneEvents::default();
        for _ in 0..nf {
            ev.furniture.push(Furniture {
                script: h(b, at, 0),
                unknown_2: h(b, at, 1),
                kind: h(b, at, 2),
                unknown_6: h(b, at, 3),
                x: h(b, at, 4),
                unknown_10: h(b, at, 5),
                z: h(b, at, 6),
                unknown_14: h(b, at, 7),
                height: bytes::u32_at(b, at + 16) as i32,
            });
            at += 20;
        }
        for _ in 0..nn {
            ev.npcs.push(Npc {
                id: h(b, at, 0),
                model: h(b, at, 1),
                movement: h(b, at, 2),
                kind: h(b, at, 3),
                flag: h(b, at, 4),
                script: h(b, at, 5),
                facing: h(b, at, 6),
                sight: h(b, at, 7),
                unknown_16: h(b, at, 8),
                unknown_18: h(b, at, 9),
                range_x: h(b, at, 10),
                range_z: h(b, at, 11),
                unknown_24: h(b, at, 12),
                unknown_26: h(b, at, 13),
                x: h(b, at, 14),
                z: h(b, at, 15),
                height: bytes::u32_at(b, at + 32) as i32,
            });
            at += 36;
        }
        for _ in 0..nw {
            ev.warps.push(Warp {
                zone: h(b, at, 0),
                door: h(b, at, 1),
                kind: h(b, at, 2),
                unknown_6: h(b, at, 3),
                x: h(b, at, 4),
                y: h(b, at, 5),
                z: h(b, at, 6),
                width: h(b, at, 7),
                depth: h(b, at, 8),
                unknown_18: h(b, at, 9),
            });
            at += 20;
        }
        for _ in 0..nt {
            ev.triggers.push(Trigger {
                script: h(b, at, 0),
                value: h(b, at, 1),
                var: h(b, at, 2),
                unknown_6: h(b, at, 3),
                unknown_8: h(b, at, 4),
                x: h(b, at, 5),
                z: h(b, at, 6),
                width: h(b, at, 7),
                depth: h(b, at, 8),
                height: h(b, at, 9) as i16,
                unknown_20: h(b, at, 10),
            });
            at += 22;
        }
        ev.trailing = b[at..].to_vec();
        Ok(ev)
    }

    /// Writes the events file back out. Fails when a list has more than 255 entries (the counts
    /// are single bytes).
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let lists = [self.furniture.len(), self.npcs.len(), self.warps.len(), self.triggers.len()];
        if self.bare && lists.iter().all(|&n| n == 0) && self.trailing.is_empty() {
            return Ok(vec![0; 4]);
        }
        if let Some(n) = lists.iter().find(|&&n| n > 255) {
            return Err(Error::Format(format!("events: {n} entries in one list (at most 255)")));
        }
        let size = 4 + 20 * lists[0] + 36 * lists[1] + 20 * lists[2] + 22 * lists[3];
        let mut o = Vec::with_capacity(4 + size + self.trailing.len());
        bytes::put_u32(&mut o, size as u32);
        // Rust note: `as u8` cuts a number down to a byte (safe here: checked ≤ 255 above).
        o.extend(lists.iter().map(|&n| n as u8));
        for f in &self.furniture {
            for v in [f.script, f.unknown_2, f.kind, f.unknown_6, f.x, f.unknown_10, f.z, f.unknown_14] {
                bytes::put_u16(&mut o, v);
            }
            bytes::put_u32(&mut o, f.height as u32);
        }
        for n in &self.npcs {
            for v in [
                n.id,
                n.model,
                n.movement,
                n.kind,
                n.flag,
                n.script,
                n.facing,
                n.sight,
                n.unknown_16,
                n.unknown_18,
                n.range_x,
                n.range_z,
                n.unknown_24,
                n.unknown_26,
                n.x,
                n.z,
            ] {
                bytes::put_u16(&mut o, v);
            }
            bytes::put_u32(&mut o, n.height as u32);
        }
        for w in &self.warps {
            for v in [w.zone, w.door, w.kind, w.unknown_6, w.x, w.y, w.z, w.width, w.depth, w.unknown_18] {
                bytes::put_u16(&mut o, v);
            }
        }
        for t in &self.triggers {
            for v in [
                t.script,
                t.value,
                t.var,
                t.unknown_6,
                t.unknown_8,
                t.x,
                t.z,
                t.width,
                t.depth,
                t.height as u16,
                t.unknown_20,
            ] {
                bytes::put_u16(&mut o, v);
            }
        }
        o.extend_from_slice(&self.trailing);
        Ok(o)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let ev = ZoneEvents {
            furniture: vec![Furniture {
                script: 14,
                kind: 6,
                x: 56,
                z: 739,
                height: -16,
                ..Default::default()
            }],
            npcs: vec![Npc {
                id: 3,
                model: 9,
                script: 10,
                facing: 3,
                x: 45,
                z: 740,
                height: 1 << 16,
                ..Default::default()
            }],
            warps: vec![Warp {
                zone: 438,
                x: 840,
                y: 16,
                z: 11368,
                width: 3,
                depth: 1,
                ..Default::default()
            }],
            triggers: vec![Trigger {
                script: 18,
                var: 0x40A1,
                x: 41,
                z: 761,
                width: 4,
                depth: 1,
                height: -48,
                ..Default::default()
            }],
            trailing: vec![0; 4],
            bare: false,
        };
        let b = ev.to_bytes().unwrap();
        assert_eq!(b.len(), 4 + 4 + 20 + 36 + 20 + 22 + 4);
        assert_eq!(bytes::u32_at(&b, 0), 4 + 20 + 36 + 20 + 22);
        assert_eq!(ZoneEvents::parse(&b).unwrap(), ev);
        let bare = ZoneEvents::parse(&[0; 4]).unwrap();
        assert!(bare.bare);
        assert_eq!(bare.to_bytes().unwrap(), vec![0; 4]);
    }
}
