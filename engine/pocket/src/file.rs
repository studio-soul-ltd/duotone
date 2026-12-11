//! The store's own file (docs/POCKET_DIMENSION.md Q25, section 6.0 "The store's own file").
//!
//! One file per save slot beside the `.sav`. Saves will keep it for ever, so once players have
//! one, version 1 never changes. **Until the 7.2 update ships, version 1 is a draft**: its
//! layout, and the fixture `tests/fixtures/pocket_v1.bin`, may still be remade. The release
//! commit freezes both. This is the file's content; sealing it with the save block's key, and
//! writing it to a temporary name then renaming, is the app's (7.2 piece 2).
//!
//! **Room to grow without a new version:** after the header, the file is a list of *sections*,
//! each `u16 tag, u32 length, body`, in rising tag order, each tag at most once. A later field
//! that an older Duotone may ignore goes in a new section; one it must understand needs a new
//! version. The rule for a tag this code doesn't know:
//! - **0x0000–0x7FFF, required:** the file is refused ([`FileError::UnknownSection`]): it needs a
//!   newer Duotone.
//! - **0x8000–0xFFFF, optional:** the section is kept as it is and written back unchanged, so an
//!   older Duotone never loses a newer one's data.
//!
//! Version 1's sections (all numbers little-endian):
//!
//! ```text
//! "DUOPOCKT"  u16 version = 1   u32 length of all the sections (a cut file never reads as
//!                                  one with fewer sections)
//! 0x0001 header   u32 generation   u64 dice
//! 0x0002 places   u16 places  { u8 kind, u16 capacity }
//! 0x0003 members  u32 next member id
//!                 u16 members { u32 id, u8 place, u8 happiness, u8 unseen-from level (0 = none),
//!                               u8 banked EXP under one record unit,
//!                               136 bytes: the game's boxed record }
//! the island: either all four of these or none (not open yet)
//! 0x0010 clock    u64 island now, i64 device time last seen, u64 settled up to
//! 0x0011 stations u8 stations { u8 kind (0 farm, 1 mine, 2 bench, 3 machine),
//!                               u8 seats { u32 worker (0 = none), u32 progress },
//!                               farm:    u16 crop (0xFFFF = none), bin
//!                               mine:    bin
//!                               bench:   u16 orders { u16 recipe, u16 left,
//!                                                     u8 paid { u16 material, u16 count } },
//!                                        goods (the tray)
//!                               machine: u8 stat (game EV order) }
//! 0x0012 pouch    u16 { u16 material, u16 count }
//! 0x0013 built    u16 { u16 upgrade }
//! bin   = u8 size, goods
//! goods = u16 count { u8 kind (0 item, 1 material), u16 id, u16 count }
//! ```

use std::collections::{BTreeMap, BTreeSet};

use crate::Pocket;
use crate::catalog::{Goods, MaterialId, Thing};
use crate::clock::Clock;
use crate::gains::HAPPINESS_MAX;
use crate::island::{Bin, Island, MACHINE_SEATS_MAX, Order, POUCH_MAX, Seat, Station, Work};
use crate::mon::MON_BYTES;
use crate::rng::Rng;
use crate::store::{Member, MemberId, Place, STORE_MAX, Store};
use crate::types::{PlaceKind, Stat};

/// The file's first bytes.
pub const MAGIC: &[u8; 8] = b"DUOPOCKT";
/// The version this code writes (a draft until the 7.2 update ships: see above).
pub const VERSION: u16 = 1;

/// Version 1's sections.
pub const TAG_HEADER: u16 = 0x0001;
pub const TAG_PLACES: u16 = 0x0002;
pub const TAG_MEMBERS: u16 = 0x0003;
pub const TAG_CLOCK: u16 = 0x0010;
pub const TAG_STATIONS: u16 = 0x0011;
pub const TAG_POUCH: u16 = 0x0012;
pub const TAG_BUILT: u16 = 0x0013;
/// Tags from here up are optional: kept and written back when not known.
pub const FIRST_OPTIONAL_TAG: u16 = 0x8000;

/// Island and device times past this (seconds, about 8.9 million years) can't be real: a file
/// that has one is damaged (and the clock's sums can't overflow).
pub const TIME_LIMIT: u64 = 1 << 48;

/// Why a file didn't load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileError {
    /// Not a store file.
    BadMagic,
    /// Written by a newer Duotone.
    NewerVersion(u16),
    /// A required section this version doesn't know: written by a newer Duotone.
    UnknownSection(u16),
    /// It ends too soon.
    Truncated,
    /// It reads, but what it says can't be (a worker who isn't stored …).
    Invalid(&'static str),
    /// Bytes left over after the end.
    TrailingBytes,
}

impl std::fmt::Display for FileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FileError::BadMagic => write!(f, "not a Pocket Dimension file"),
            FileError::NewerVersion(v) => write!(f, "written by a newer Duotone (version {v})"),
            FileError::UnknownSection(t) => write!(f, "written by a newer Duotone (section {t:#06x})"),
            FileError::Truncated => write!(f, "the file ends too soon"),
            FileError::Invalid(what) => write!(f, "the file is damaged: {what}"),
            FileError::TrailingBytes => write!(f, "the file has bytes past its end"),
        }
    }
}

// Rust note: implementing `std::error::Error` lets this error travel with others (`?` into
// anyhow in the app's code).
impl std::error::Error for FileError {}

const STATION_FARM: u8 = 0;
const STATION_MINE: u8 = 1;
const STATION_BENCH: u8 = 2;
const STATION_MACHINE: u8 = 3;
const NO_CROP: u16 = 0xFFFF;

// ---- writing ----

/// The file's bytes for `pocket`.
pub fn encode(pocket: &Pocket) -> Vec<u8> {
    let mut sections: Vec<(u16, Vec<u8>)> = vec![
        (TAG_HEADER, header(pocket)),
        (TAG_PLACES, places(&pocket.store)),
        (TAG_MEMBERS, members(&pocket.store)),
    ];
    if let Some(island) = &pocket.island {
        sections.push((TAG_CLOCK, clock(island)));
        sections.push((TAG_STATIONS, stations(island)));
        sections.push((TAG_POUCH, pouch(island)));
        sections.push((TAG_BUILT, built(island)));
    }
    // the kept optional sections all have tags above the known ones, already in order
    sections.extend(pocket.kept.iter().cloned());
    let mut all = Vec::new();
    for (tag, body) in sections {
        all.extend_from_slice(&tag.to_le_bytes());
        all.extend_from_slice(&(body.len() as u32).to_le_bytes());
        all.extend_from_slice(&body);
    }
    let mut out = Vec::with_capacity(all.len() + 14);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&VERSION.to_le_bytes());
    out.extend_from_slice(&(all.len() as u32).to_le_bytes());
    out.extend_from_slice(&all);
    out
}

fn header(pocket: &Pocket) -> Vec<u8> {
    let mut w = Writer::default();
    w.u32(pocket.generation);
    w.u64(pocket.rng.0);
    w.0
}

fn places(store: &Store) -> Vec<u8> {
    let mut w = Writer::default();
    w.len16(store.places.len());
    for p in &store.places {
        w.u8(p.kind as u8);
        w.u16(p.capacity);
    }
    w.0
}

fn members(store: &Store) -> Vec<u8> {
    let mut w = Writer::default();
    w.u32(store.next_id);
    w.len16(store.members.len());
    for m in &store.members {
        w.u32(m.id.0);
        w.u8(m.place);
        w.u8(m.happiness);
        w.u8(m.unseen_from.unwrap_or(0));
        w.u8(m.bank_rest);
        w.0.extend_from_slice(&m.mon);
    }
    w.0
}

fn clock(island: &Island) -> Vec<u8> {
    let mut w = Writer::default();
    w.u64(island.clock.now());
    w.i64(island.clock.seen_wall());
    w.u64(island.settled_at);
    w.0
}

fn stations(island: &Island) -> Vec<u8> {
    let mut w = Writer::default();
    w.u8(island.stations.len() as u8);
    for st in &island.stations {
        w.u8(match st.work {
            Work::Farm { .. } => STATION_FARM,
            Work::Mine { .. } => STATION_MINE,
            Work::Bench { .. } => STATION_BENCH,
            Work::Machine { .. } => STATION_MACHINE,
        });
        w.u8(st.seats.len() as u8);
        for seat in &st.seats {
            w.u32(seat.worker.map_or(0, |id| id.0));
            w.u32(seat.progress);
        }
        match &st.work {
            Work::Farm { crop, bin } => {
                w.u16(crop.unwrap_or(NO_CROP));
                w.bin(bin);
            }
            Work::Mine { bin } => w.bin(bin),
            Work::Bench { orders, tray } => {
                w.len16(orders.len());
                for o in orders {
                    w.u16(o.recipe);
                    w.u16(o.left);
                    w.u8(o.paid.len() as u8);
                    w.pairs(&o.paid);
                }
                w.goods(tray);
            }
            Work::Machine { stat } => w.u8(*stat as u8),
        }
    }
    w.0
}

fn pouch(island: &Island) -> Vec<u8> {
    let mut w = Writer::default();
    let pairs: Vec<(MaterialId, u16)> = island.pouch.iter().map(|(&m, &n)| (m, n)).collect();
    w.len16(pairs.len());
    w.pairs(&pairs);
    w.0
}

fn built(island: &Island) -> Vec<u8> {
    let mut w = Writer::default();
    w.len16(island.built.len());
    for &u in &island.built {
        w.u16(u);
    }
    w.0
}

// ---- reading ----

/// Read a file's bytes.
pub fn decode(bytes: &[u8]) -> Result<Pocket, FileError> {
    let mut r = Reader { bytes, at: 0 };
    if r.take(MAGIC.len()).map_err(|_| FileError::BadMagic)? != MAGIC {
        return Err(FileError::BadMagic);
    }
    match r.u16()? {
        1 => {}
        0 => return Err(FileError::Invalid("version 0")),
        v => return Err(FileError::NewerVersion(v)),
    }
    let length = r.u32()? as usize;
    let end = r.at.checked_add(length).ok_or(FileError::Truncated)?;
    if end > bytes.len() {
        return Err(FileError::Truncated);
    }
    if end < bytes.len() {
        return Err(FileError::TrailingBytes);
    }
    // every section's body by tag, checked for order; unknown optional ones kept
    let mut known: BTreeMap<u16, &[u8]> = BTreeMap::new();
    let mut kept = Vec::new();
    let mut last: Option<u16> = None;
    while r.at < bytes.len() {
        let tag = r.u16()?;
        let len = r.u32()? as usize;
        let body = r.take(len)?;
        if last.is_some_and(|l| tag <= l) {
            return Err(FileError::Invalid("sections out of order"));
        }
        last = Some(tag);
        match tag {
            TAG_HEADER | TAG_PLACES | TAG_MEMBERS | TAG_CLOCK | TAG_STATIONS | TAG_POUCH | TAG_BUILT => {
                known.insert(tag, body);
            }
            t if t >= FIRST_OPTIONAL_TAG => kept.push((t, body.to_vec())),
            t => return Err(FileError::UnknownSection(t)),
        }
    }
    let section = |tag: u16| known.get(&tag).copied();
    let need = |tag: u16, what: &'static str| section(tag).ok_or(FileError::Invalid(what));
    let (generation, rng) = read_whole(need(TAG_HEADER, "no header")?, |r| Ok((r.u32()?, Rng(r.u64()?))))?;
    let places = read_whole(need(TAG_PLACES, "no places")?, read_places)?;
    let store = read_whole(need(TAG_MEMBERS, "no members")?, |r| read_members(r, places))?;
    let island = match [TAG_CLOCK, TAG_STATIONS, TAG_POUCH, TAG_BUILT].map(section) {
        [None, None, None, None] => None,
        [Some(c), Some(s), Some(p), Some(b)] => Some(read_island(c, s, p, b, &store)?),
        _ => return Err(FileError::Invalid("part of the island missing")),
    };
    Ok(Pocket::from_parts(store, island, rng, generation, kept))
}

/// Read one section's body with `read`, which must use all of it.
///
/// Rust note: `impl FnOnce(…) -> …` takes any function or closure with that shape, so each
/// section passes its own small reader.
fn read_whole<'a, T>(
    body: &'a [u8],
    read: impl FnOnce(&mut Reader<'a>) -> Result<T, FileError>,
) -> Result<T, FileError> {
    let mut r = Reader { bytes: body, at: 0 };
    let value = read(&mut r)?;
    if r.at != body.len() {
        return Err(FileError::Invalid("a section longer than what it holds"));
    }
    Ok(value)
}

fn read_places(r: &mut Reader) -> Result<Vec<Place>, FileError> {
    let mut places = Vec::new();
    for _ in 0..r.u16()? {
        let kind = PlaceKind::from_id(r.u8()?).ok_or(FileError::Invalid("place kind"))?;
        places.push(Place { kind, capacity: r.u16()? });
    }
    if places.is_empty() || places.len() > usize::from(u8::MAX) + 1 {
        return Err(FileError::Invalid("places"));
    }
    Ok(places)
}

fn read_members(r: &mut Reader, places: Vec<Place>) -> Result<Store, FileError> {
    let next_id = r.u32()?;
    if next_id == 0 || next_id == u32::MAX {
        return Err(FileError::Invalid("next member id"));
    }
    let count = r.u16()?;
    if usize::from(count) > STORE_MAX {
        return Err(FileError::Invalid("more than 720 Pokémon"));
    }
    let mut members: Vec<Member> = Vec::new();
    for _ in 0..count {
        let id = MemberId(r.u32()?);
        let place = r.u8()?;
        let happiness = r.u8()?;
        let unseen = r.u8()?;
        let bank_rest = r.u8()?;
        let mon = r.array::<MON_BYTES>()?;
        if id.0 == 0 || id.0 >= next_id || members.iter().any(|m| m.id == id) {
            return Err(FileError::Invalid("member id"));
        }
        if usize::from(place) >= places.len() {
            return Err(FileError::Invalid("member's place"));
        }
        if happiness > HAPPINESS_MAX {
            return Err(FileError::Invalid("happiness"));
        }
        if unseen > 100 {
            return Err(FileError::Invalid("unseen level"));
        }
        let unseen_from = (unseen != 0).then_some(unseen);
        members.push(Member { id, place, mon, happiness, unseen_from, bank_rest });
    }
    Ok(Store { places, members, next_id })
}

fn read_island(
    clock: &[u8],
    stations: &[u8],
    pouch: &[u8],
    built: &[u8],
    store: &Store,
) -> Result<Island, FileError> {
    let (now, seen_wall, settled_at) = read_whole(clock, |r| Ok((r.u64()?, r.i64()?, r.u64()?)))?;
    if now > TIME_LIMIT || seen_wall.unsigned_abs() > TIME_LIMIT {
        return Err(FileError::Invalid("a time past any real one"));
    }
    if settled_at > now {
        return Err(FileError::Invalid("settled past the clock"));
    }
    let stations = read_whole(stations, |r| read_stations(r, store))?;
    let pouch = read_whole(pouch, |r| {
        let mut pouch = BTreeMap::new();
        for _ in 0..r.u16()? {
            let (m, n) = (r.u16()?, r.u16()?);
            if n == 0 || n > POUCH_MAX || pouch.insert(m, n).is_some() {
                return Err(FileError::Invalid("pouch"));
            }
        }
        Ok(pouch)
    })?;
    let built = read_whole(built, |r| {
        let mut built = BTreeSet::new();
        for _ in 0..r.u16()? {
            if !built.insert(r.u16()?) {
                return Err(FileError::Invalid("an upgrade built twice"));
            }
        }
        Ok(built)
    })?;
    Ok(Island { clock: Clock::from_saved(now, seen_wall), settled_at, stations, pouch, built })
}

fn read_stations(r: &mut Reader, store: &Store) -> Result<Vec<Station>, FileError> {
    let mut stations: Vec<Station> = Vec::new();
    let mut workers = BTreeSet::new();
    for _ in 0..r.u8()? {
        let kind = r.u8()?;
        let mut seats = Vec::new();
        for _ in 0..r.u8()? {
            let worker = match r.u32()? {
                0 => None,
                id => Some(MemberId(id)),
            };
            if let Some(w) = worker
                && (store.member(w).is_none() || !workers.insert(w))
            {
                return Err(FileError::Invalid("a seat's worker"));
            }
            seats.push(Seat { worker, progress: r.u32()? });
        }
        let work = match kind {
            STATION_FARM => {
                let crop = r.u16()?;
                Work::Farm { crop: (crop != NO_CROP).then_some(crop), bin: r.bin()? }
            }
            STATION_MINE => Work::Mine { bin: r.bin()? },
            STATION_BENCH => {
                let mut orders = Vec::new();
                for _ in 0..r.u16()? {
                    let recipe = r.u16()?;
                    let left = r.u16()?;
                    let n = r.u8()?;
                    let paid = r.pairs(usize::from(n))?;
                    if left == 0 {
                        return Err(FileError::Invalid("an empty order"));
                    }
                    orders.push(Order { recipe, left, paid });
                }
                Work::Bench { orders, tray: r.goods()? }
            }
            STATION_MACHINE => {
                Work::Machine { stat: Stat::from_id(r.u8()?).ok_or(FileError::Invalid("stat"))? }
            }
            _ => return Err(FileError::Invalid("station kind")),
        };
        let most = if matches!(work, Work::Machine { .. }) { MACHINE_SEATS_MAX } else { 1 };
        if seats.is_empty() || seats.len() > most {
            return Err(FileError::Invalid("seats"));
        }
        if let Work::Machine { stat } = work
            && stations.iter().any(|s| s.work == Work::Machine { stat })
        {
            return Err(FileError::Invalid("two machines for one stat"));
        }
        stations.push(Station { seats, work });
    }
    Ok(stations)
}

// ---- bytes ----

/// Little-endian numbers onto a byte list.
#[derive(Default)]
struct Writer(Vec<u8>);

impl Writer {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn i64(&mut self, v: i64) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    /// A list's length as a u16 (every list in the file is far shorter).
    fn len16(&mut self, n: usize) {
        self.u16(n as u16);
    }
    /// (material, count) pairs, without their number (the caller writes it first).
    fn pairs(&mut self, pairs: &[(MaterialId, u16)]) {
        for &(m, n) in pairs {
            self.u16(m);
            self.u16(n);
        }
    }
    fn goods(&mut self, goods: &[Goods]) {
        self.len16(goods.len());
        for g in goods {
            let (kind, id) = match g.what {
                Thing::Item(id) => (0, id),
                Thing::Material(id) => (1, id),
            };
            self.u8(kind);
            self.u16(id);
            self.u16(g.count);
        }
    }
    fn bin(&mut self, bin: &Bin) {
        self.u8(bin.size);
        self.goods(&bin.loads);
    }
}

/// Little-endian numbers off a byte slice, refusing to read past its end.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], FileError> {
        let end = self.at.checked_add(n).filter(|&e| e <= self.bytes.len()).ok_or(FileError::Truncated)?;
        let part = &self.bytes[self.at..end];
        self.at = end;
        Ok(part)
    }
    /// The next `N` bytes as an array.
    ///
    /// Rust note: `const N: usize` is a *const generic*: one function for arrays of any fixed
    /// size, the size chosen where it's called (`self.array::<4>()`, or worked out from use).
    fn array<const N: usize>(&mut self) -> Result<[u8; N], FileError> {
        let mut out = [0u8; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }
    fn u8(&mut self) -> Result<u8, FileError> {
        Ok(self.array::<1>()?[0])
    }
    fn u16(&mut self) -> Result<u16, FileError> {
        Ok(u16::from_le_bytes(self.array()?))
    }
    fn u32(&mut self) -> Result<u32, FileError> {
        Ok(u32::from_le_bytes(self.array()?))
    }
    fn u64(&mut self) -> Result<u64, FileError> {
        Ok(u64::from_le_bytes(self.array()?))
    }
    fn i64(&mut self) -> Result<i64, FileError> {
        Ok(i64::from_le_bytes(self.array()?))
    }
    fn pairs(&mut self, n: usize) -> Result<Vec<(MaterialId, u16)>, FileError> {
        (0..n).map(|_| Ok((self.u16()?, self.u16()?))).collect()
    }
    fn goods(&mut self) -> Result<Vec<Goods>, FileError> {
        let mut out = Vec::new();
        for _ in 0..self.u16()? {
            let kind = self.u8()?;
            let id = self.u16()?;
            let what = match kind {
                0 => Thing::Item(id),
                1 => Thing::Material(id),
                _ => return Err(FileError::Invalid("goods kind")),
            };
            out.push(Goods { what, count: self.u16()? });
        }
        Ok(out)
    }
    fn bin(&mut self) -> Result<Bin, FileError> {
        let size = self.u8()?;
        let loads = self.goods()?;
        if loads.len() > usize::from(size) {
            return Err(FileError::Invalid("a bin over its size"));
        }
        Ok(Bin { size, loads })
    }
}
