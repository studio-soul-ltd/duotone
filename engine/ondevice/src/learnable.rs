//! The Moves screen's "Can learn" list (docs/MOVES_SCREEN.md, GLOSSARY.md "Moves screen"): every
//! level-up move a Pokémon could have learned by its level, its earlier evolutions' included, read
//! from the built ROM's own data so it always matches what the game teaches:
//!
//! ```text
//! a/0/1/6  base data, 76 bytes a species (forms after the species): +28 u16 the first form's
//!          entry, +32 u8 the form count
//! a/0/1/8  level-up learnsets, one per base-data entry: (u16 move, u16 level) pairs, 0xFFFF ends
//! a/0/1/9  evolutions, one per species: slots of (u16 method, u16 param, u16 target), method 0 empty
//! ```
//!
//! An earlier evolution is a species with an evolution slot whose target is this one (no game
//! function names a pre-evolution: docs/MOVES_SCREEN.md), followed back recursively. The list is
//! newest first: highest level first, the Pokémon's own entry before an earlier evolution's at the
//! same level; a move appears once (its own learnset wins, then the nearest earlier evolution).
//!
//! The caller hands over the three files' bytes (the app reads them from the running ROM); nothing
//! here touches the game's memory. (Here rather than in engine/reader, which reads the game's
//! memory: this reads ROM files, as the rest of this crate, with its [`Narc`].)
use crate::nds::{Narc, le16};

/// One move the Pokémon can learn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Learnable {
    pub mv: u16,
    /// the level its learnset teaches it at (0 = on evolving, as the game lists it)
    pub level: u8,
    /// 0 = its own learnset; else the earlier evolution whose learnset has it
    pub from: u16,
}

/// The three files, split into members once, and who evolves into whom.
pub struct LearnData {
    personal: Option<Narc>,
    learnsets: Option<Narc>,
    /// for each species, the species whose evolution slots name it (form entries left out)
    earlier: Vec<Vec<u16>>,
}

/// Base data: +28 the first alternate form's entry, +32 the form count.
const FORM_INDEX: usize = 28;
const FORM_COUNT: usize = 32;
/// Earlier evolutions followed back at most this far (a three-stage line has two).
const MAX_STAGES: usize = 4;

/// A member of an archive that may be missing (not a NARC): empty.
fn member(narc: Option<&Narc>, i: usize) -> &[u8] {
    narc.map_or(&[], |n| n.get(i))
}

impl LearnData {
    /// From the three files' bytes (copied); a file that isn't a NARC reads as empty.
    pub fn new(personal: &[u8], learnsets: &[u8], evolutions: &[u8]) -> Self {
        let personal = Narc::parse(personal.to_vec()).ok();
        let learnsets = Narc::parse(learnsets.to_vec()).ok();
        let evolutions = Narc::parse(evolutions.to_vec()).ok();
        let forms = form_entries(personal.as_ref());
        let mut earlier: Vec<Vec<u16>> = Vec::new();
        if let Some(evo) = &evolutions {
            for i in 1..evo.len() {
                if forms.get(i).copied().unwrap_or(false) {
                    continue;
                }
                let Ok(from) = u16::try_from(i) else { break };
                for slot in evo.get(i).as_chunks::<6>().0 {
                    let target = usize::from(le16(slot, 4));
                    if le16(slot, 0) == 0 || target == i {
                        continue;
                    }
                    if earlier.len() <= target {
                        earlier.resize(target + 1, Vec::new());
                    }
                    if !earlier[target].contains(&from) {
                        earlier[target].push(from);
                    }
                }
            }
        }
        Self { personal, learnsets, earlier }
    }

    /// The base-data entry of a species' form, as the game's `PML_PersonalGetDatID`: form 0 (or a
    /// form the species doesn't have) is the species' own entry.
    pub fn entry(&self, species: u16, form: u8) -> usize {
        let base = usize::from(species);
        let p = member(self.personal.as_ref(), base);
        if p.len() <= FORM_COUNT {
            return base;
        }
        let (first, count) = (le16(p, FORM_INDEX), p[FORM_COUNT]);
        if form == 0 || first == 0 || form >= count {
            return base;
        }
        usize::from(first) + usize::from(form) - 1
    }

    /// A learnset's (move, level) pairs in the ROM's order.
    pub fn learnset(&self, entry: usize) -> Vec<(u16, u8)> {
        member(self.learnsets.as_ref(), entry)
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| (u16::from_le_bytes([c[0], c[1]]), u16::from_le_bytes([c[2], c[3]])))
            .take_while(|&(mv, _)| mv != 0xFFFF)
            .filter(|&(mv, _)| mv != 0)
            .map(|(mv, lv)| (mv, u8::try_from(lv).unwrap_or(u8::MAX)))
            .collect()
    }

    /// The species that evolve into `species` (its evolution slots name it as the target).
    pub fn earlier(&self, species: u16) -> &[u16] {
        self.earlier.get(usize::from(species)).map_or(&[], Vec::as_slice)
    }

    /// The "Can learn" list of a Pokémon of `species` / `form` at `level`: newest first (see the
    /// module's notes).
    pub fn learnable(&self, species: u16, form: u8, level: u8) -> Vec<Learnable> {
        let mut found: Vec<(Learnable, usize)> = Vec::new(); // (the move, its stage: 0 own)
        let add = |entry: usize, from: u16, stage: usize, found: &mut Vec<(Learnable, usize)>| {
            for (mv, lv) in self.learnset(entry) {
                if lv > level || found.iter().any(|(l, _)| l.mv == mv) {
                    continue;
                }
                found.push((Learnable { mv, level: lv, from }, stage));
            }
        };
        add(self.entry(species, form), 0, 0, &mut found);
        // earlier evolutions, nearest first (breadth first; each species once)
        let mut seen = vec![species];
        let mut stage_list = vec![species];
        for stage in 1..=MAX_STAGES {
            let mut next = Vec::new();
            for &s in &stage_list {
                for &e in self.earlier(s) {
                    if !seen.contains(&e) {
                        seen.push(e);
                        next.push(e);
                    }
                }
            }
            for &e in &next {
                add(usize::from(e), e, stage, &mut found);
            }
            if next.is_empty() {
                break;
            }
            stage_list = next;
        }
        // newest first: level down, then its own before an earlier evolution's, then the ROM's order
        let mut order: Vec<(usize, (Learnable, usize))> = found.into_iter().enumerate().collect();
        order.sort_by(|(ia, (a, sa)), (ib, (b, sb))| b.level.cmp(&a.level).then(sa.cmp(sb)).then(ia.cmp(ib)));
        order.into_iter().map(|(_, (l, _))| l).collect()
    }
}

/// Every base-data entry that is an alternate form (not a species of its own).
fn form_entries(personal: Option<&Narc>) -> Vec<bool> {
    let Some(personal) = personal else { return Vec::new() };
    let mut forms = vec![false; personal.len()];
    for i in 0..personal.len() {
        let p = personal.get(i);
        if p.len() <= FORM_COUNT {
            continue;
        }
        let (first, count) = (usize::from(le16(p, FORM_INDEX)), usize::from(p[FORM_COUNT]));
        if first == 0 || count < 2 {
            continue;
        }
        for e in first..first + count - 1 {
            if let Some(f) = forms.get_mut(e) {
                *f = true;
            }
        }
    }
    forms
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A NARC with these members (what [`Narc::parse`] reads: the header, BTAF, an empty BTNF, GMIF).
    fn narc(files: &[Vec<u8>]) -> Vec<u8> {
        let mut out = b"NARC".to_vec();
        out.extend_from_slice(&[0xFE, 0xFF, 0, 1, 0, 0, 0, 0, 0x10, 0, 3, 0]);
        let fatb_len = 12 + 8 * files.len();
        out.extend_from_slice(b"BTAF");
        out.extend_from_slice(&(fatb_len as u32).to_le_bytes());
        out.extend_from_slice(&(files.len() as u32).to_le_bytes());
        let mut at = 0u32;
        for f in files {
            out.extend_from_slice(&at.to_le_bytes());
            at += f.len() as u32;
            out.extend_from_slice(&at.to_le_bytes());
        }
        out.extend_from_slice(b"BTNF");
        out.extend_from_slice(&8u32.to_le_bytes());
        out.extend_from_slice(b"GMIF");
        out.extend_from_slice(&(at + 8).to_le_bytes());
        for f in files {
            out.extend_from_slice(f);
        }
        out
    }

    fn learnset(pairs: &[(u16, u16)]) -> Vec<u8> {
        let mut v = Vec::new();
        for &(m, l) in pairs {
            v.extend_from_slice(&m.to_le_bytes());
            v.extend_from_slice(&l.to_le_bytes());
        }
        v.extend_from_slice(&[0xFF; 4]);
        v
    }

    fn evo(targets: &[u16]) -> Vec<u8> {
        let mut v = vec![0u8; 42];
        for (k, &t) in targets.iter().enumerate() {
            v[6 * k..6 * k + 2].copy_from_slice(&4u16.to_le_bytes()); // by level
            v[6 * k + 2..6 * k + 4].copy_from_slice(&17u16.to_le_bytes());
            v[6 * k + 4..6 * k + 6].copy_from_slice(&t.to_le_bytes());
        }
        v
    }

    fn personal(form_index: u16, form_count: u8) -> Vec<u8> {
        let mut v = vec![0u8; 76];
        v[FORM_INDEX..FORM_INDEX + 2].copy_from_slice(&form_index.to_le_bytes());
        v[FORM_COUNT] = form_count;
        v
    }

    /// Species 1 (Tepig-like) → 2 (Pignite-like) → 3 (Emboar-like); species 4 has a second form
    /// at entry 5 with its own learnset; entry 5 "evolves" into 2 (a form entry: never an earlier
    /// evolution).
    fn data() -> (Vec<u8>, Vec<u8>, Vec<u8>) {
        let p = narc(&[
            personal(0, 0),
            personal(0, 1),
            personal(0, 1),
            personal(0, 1),
            personal(5, 2),
            personal(0, 0),
        ]);
        let l = narc(&[
            learnset(&[]),
            learnset(&[(33, 1), (39, 1), (52, 3), (111, 15), (123, 15), (205, 31)]), // 1: Tackle, Tail Whip, Ember, Defense Curl, Smog, Rollout
            learnset(&[(33, 1), (39, 1), (52, 3), (488, 0), (111, 9), (209, 20)]), // 2: ..., Flame Charge on evolving, Defense Curl 9
            learnset(&[(33, 1), (444, 36)]),
            learnset(&[(10, 1)]),
            learnset(&[(20, 1)]),
        ]);
        let e = narc(&[evo(&[]), evo(&[2]), evo(&[3]), evo(&[]), evo(&[]), evo(&[2])]);
        (p, l, e)
    }

    #[test]
    fn its_own_moves_and_its_earlier_evolutions_newest_first() {
        let (p, l, e) = data();
        let d = LearnData::new(&p, &l, &e);
        assert_eq!(d.earlier(2), [1], "entry 5 is a form, not a species");
        let got: Vec<(u16, u8, u16)> =
            d.learnable(2, 0, 18).iter().map(|x| (x.mv, x.level, x.from)).collect();
        assert_eq!(
            got,
            vec![(123, 15, 1), (111, 9, 0), (52, 3, 0), (33, 1, 0), (39, 1, 0), (488, 0, 0)],
            "Smog from the earlier evolution; Defense Curl once (its own, Lv 9); nothing past Lv 18"
        );
        // two stages back, nearest first; the Pokémon's own move wins at the same level
        let three: Vec<(u16, u16)> = d.learnable(3, 0, 40).iter().map(|x| (x.mv, x.from)).collect();
        assert_eq!(three[0], (444, 0));
        assert!(three.contains(&(209, 2)) && three.contains(&(205, 1)) && three.contains(&(123, 1)));
        assert_eq!(three.iter().filter(|x| x.0 == 33).count(), 1);
        assert_eq!(three.iter().find(|x| x.0 == 33), Some(&(33, 0)));
    }

    #[test]
    fn a_form_uses_its_own_learnset() {
        let (p, l, e) = data();
        let d = LearnData::new(&p, &l, &e);
        assert_eq!(d.entry(4, 0), 4);
        assert_eq!(d.entry(4, 1), 5);
        assert_eq!(d.entry(4, 2), 4, "a form it doesn't have");
        assert_eq!(d.learnable(4, 1, 50).iter().map(|x| x.mv).collect::<Vec<_>>(), vec![20]);
    }

    #[test]
    fn not_a_narc_gives_nothing() {
        let d = LearnData::new(b"junk", b"", &[0u8; 64]);
        assert!(d.learnable(1, 0, 100).is_empty());
        assert_eq!(d.entry(7, 3), 7);
    }
}
