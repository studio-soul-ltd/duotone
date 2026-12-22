//! The store file's optional section 0x8006 sped_up (7.2 row 9: what the speeding-up keeper,
//! Celebi, looks after: crate::island::KeeperSpot; its layout in the parent module's notes).
//! Never refuses the file. The check here is only the file's own: a body that doesn't read
//! whole, a kind this version doesn't know, or a station or machine the island doesn't have is
//! dropped (nothing is sped up until the player picks again). Whether a spot can be sped up (not
//! a crate) needs the catalog, which a file read hasn't: that is Island::can_speed_up's, asked
//! again whenever the work runs (stations review finding 5).

use super::{Reader, Writer, read_whole};
use crate::island::{Island, KeeperSpot};

/// The kind byte: what the id names.
const KIND_STATION: u8 = 0;
const KIND_MACHINE: u8 = 1;

/// Section 0x8006's body (`None`: nothing sped up: no section, so every file from before it
/// writes back byte for byte).
pub(super) fn sped_up(island: &Island) -> Option<Vec<u8>> {
    let (kind, id) = match island.sped_up? {
        KeeperSpot::Station(s) => (KIND_STATION, u16::from(s)),
        KeeperSpot::Machine(m) => (KIND_MACHINE, m),
    };
    let mut w = Writer::default();
    w.u8(kind);
    w.u16(id);
    Some(w.0)
}

/// Section 0x8006 into `island` (after its stations and machines are read), as far as it reads.
pub(super) fn read_sped_up(body: &[u8], island: &mut Island) {
    let Ok((kind, id)) = read_whole(body, |r: &mut Reader| Ok((r.u8()?, r.u16()?))) else { return };
    let spot = match kind {
        KIND_STATION => u8::try_from(id).ok().map(KeeperSpot::Station),
        KIND_MACHINE => Some(KeeperSpot::Machine(id)),
        _ => None,
    };
    island.sped_up = spot.filter(|&s| match s {
        KeeperSpot::Station(st) => usize::from(st) < island.stations.len(),
        KeeperSpot::Machine(m) => island.machines.iter().any(|x| x.id == m),
    });
}
