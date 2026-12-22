//! Nitro dictionaries: the name → data tables every part of an NSBMD is listed in.
//!
//! Models in a file, nodes (bones) in a model, materials, shapes, and the texture / palette names
//! a model asks for are each listed in one. The game finds things **by name** with them (it binds
//! a map model's materials to the textures of the map's texture set by looking the texture names
//! up), so the lookup tree must be right, not only the list.
//!
//! Layout (all offsets from the dictionary's start):
//!
//! | at | size | what |
//! |---|---|---|
//! | 0 | u8 | revision (always 0) |
//! | 1 | u8 | number of entries `n` |
//! | 2 | u16 | size of the whole dictionary in bytes |
//! | 4 | u16 | offset of the tree (always 8) |
//! | 6 | u16 | offset of the entry block (= 8 + 4 (n + 1)) |
//! | 8 | 4 × (n + 1) | tree nodes: u8 bit, u8 left, u8 right, u8 entry |
//! | entry block | u16, u16 | size of one entry's data (`unit`), size of the data part (4 + unit n) |
//! | +4 | unit × n | each entry's data (an offset, or a few small fields) |
//! | then | 16 × n | each entry's name: 16 bytes, padded with zeros |
//!
//! The tree is a **Patricia tree** (a "crit-bit" tree) over the 128 bits of the 16-byte names: a
//! lookup starts at node 0's left child and at each node tests one bit of the name (bit `b` =
//! bit `b % 8` of byte `b / 8`), going right when it's 1, left when it's 0, until a link goes
//! *up* (to a node with a bit number not smaller than the one it came from). That node's entry is
//! the only one that can match; the game then compares the whole name. Node 0 is a header with
//! bit 127; each entry adds one node. Our writer rebuilds the tree from the names (inserting them
//! in entry order, then numbering the nodes depth-first, left before right): a test checks it
//! gives Nintendo's own trees for every dictionary in every map model.

use crate::bytes::{put_u16, slice, u16_at, u8_at};
use crate::{Error, Result};

/// A 16-byte Nitro name ("map01_22", "C12_tile", "polygon0"…), padded with zeros.
///
/// Rust note: `#[derive(...)]` asks the compiler to write common traits for us: `Clone`/`Copy`
/// (copy it like a number), `PartialEq`/`Eq` (compare with `==`), `Debug` (print with `{:?}`).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Name(pub [u8; 16]);

impl Name {
    /// A name from text (cut to 16 bytes).
    ///
    /// Rust note: `&str` is borrowed text; `.as_bytes()` views it as its UTF-8 bytes.
    pub fn new(s: &str) -> Name {
        let mut b = [0u8; 16];
        for (i, c) in s.as_bytes().iter().take(16).enumerate() {
            b[i] = *c;
        }
        Name(b)
    }

    /// The name as text, without the padding zeros.
    pub fn text(&self) -> String {
        let end = self.0.iter().position(|&c| c == 0).unwrap_or(16);
        String::from_utf8_lossy(&self.0[..end]).into_owned()
    }

    /// Bit `b` (0..128) of the name, as the dictionary tree numbers them.
    fn bit(&self, b: u8) -> bool {
        (self.0[(b / 8) as usize] >> (b % 8)) & 1 == 1
    }
}

// Rust note: implementing `Debug` by hand so names print as text ("C12_tile") rather than as 16
// numbers.
impl std::fmt::Debug for Name {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.text())
    }
}

/// One entry: its name and its data (`unit` bytes, usually a u32 offset).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: Name,
    pub data: Vec<u8>,
}

/// A dictionary, read into its entries. The tree isn't kept: `to_bytes` rebuilds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dict {
    /// Size of each entry's data in bytes (4 everywhere in map models).
    pub unit: u16,
    pub entries: Vec<Entry>,
}

/// One tree node as stored: the bit it tests, its left and right links and its entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Node {
    pub bit: u8,
    pub left: u8,
    pub right: u8,
    pub entry: u8,
}

impl Dict {
    /// A new empty dictionary whose entries carry `unit` bytes of data each.
    pub fn new(unit: u16) -> Dict {
        Dict { unit, entries: Vec::new() }
    }

    /// Reads the dictionary at `at` in `b`. Also returns its size in bytes and its stored tree
    /// (for tests that compare it with ours).
    pub fn parse(b: &[u8], at: usize) -> Result<(Dict, usize, Vec<Node>)> {
        let revision = u8_at(b, at)?;
        let n = u8_at(b, at + 1)? as usize;
        let size = u16_at(b, at + 2)? as usize;
        let tree_at = u16_at(b, at + 4)? as usize;
        let entry_at = u16_at(b, at + 6)? as usize;
        if revision != 0 || tree_at != 8 || entry_at != 8 + 4 * (n + 1) {
            return Err(Error::Format(format!("dictionary at {at:#x}: unexpected header")));
        }
        let mut nodes = Vec::with_capacity(n + 1);
        for i in 0..=n {
            let s = slice(b, at + 8 + 4 * i, 4)?;
            nodes.push(Node { bit: s[0], left: s[1], right: s[2], entry: s[3] });
        }
        let e = at + entry_at;
        let unit = u16_at(b, e)?;
        let data_size = u16_at(b, e + 2)? as usize;
        if data_size != 4 + unit as usize * n {
            return Err(Error::Format(format!(
                "dictionary at {at:#x}: data size {data_size} for {n} entries"
            )));
        }
        let names_at = e + data_size;
        let mut entries = Vec::with_capacity(n);
        for i in 0..n {
            let data = slice(b, e + 4 + unit as usize * i, unit as usize)?.to_vec();
            let mut name = [0u8; 16];
            name.copy_from_slice(slice(b, names_at + 16 * i, 16)?);
            entries.push(Entry { name: Name(name), data });
        }
        if size != names_at + 16 * n - at {
            return Err(Error::Format(format!("dictionary at {at:#x}: size field {size} doesn't match")));
        }
        Ok((Dict { unit, entries }, size, nodes))
    }

    /// The size `to_bytes` will write.
    pub fn size(&self) -> usize {
        let n = self.entries.len();
        8 + 4 * (n + 1) + 4 + (self.unit as usize + 16) * n
    }

    /// The tree for these names, as Nintendo's tools make it (see the module notes).
    pub fn tree(&self) -> Result<Vec<Node>> {
        build_tree(&self.entries.iter().map(|e| e.name).collect::<Vec<_>>())
    }

    /// Writes the dictionary (header, rebuilt tree, data, names).
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let n = self.entries.len();
        if n > 255 {
            return Err(Error::Format(format!("a dictionary holds at most 255 entries, not {n}")));
        }
        let mut out = Vec::with_capacity(self.size());
        out.push(0);
        out.push(n as u8);
        put_u16(&mut out, self.size() as u16);
        put_u16(&mut out, 8);
        put_u16(&mut out, (8 + 4 * (n + 1)) as u16);
        for node in self.tree()? {
            out.extend_from_slice(&[node.bit, node.left, node.right, node.entry]);
        }
        put_u16(&mut out, self.unit);
        put_u16(&mut out, (4 + self.unit as usize * n) as u16);
        for e in &self.entries {
            if e.data.len() != self.unit as usize {
                return Err(Error::Format(format!(
                    "entry {:?} has {} bytes, not {}",
                    e.name,
                    e.data.len(),
                    self.unit
                )));
            }
            out.extend_from_slice(&e.data);
        }
        for e in &self.entries {
            out.extend_from_slice(&e.name.0);
        }
        Ok(out)
    }

    /// The index of the entry called `name`, looked up through the tree as the game does it.
    pub fn find(&self, name: &Name) -> Result<Option<usize>> {
        let tree = self.tree()?;
        let mut p = 0usize;
        let mut x = tree[0].left as usize;
        if x == 0 {
            return Ok(None); // empty
        }
        // Rust note: `loop` runs until a `break` (which can hand back a value, like here).
        let found = loop {
            let prev = tree[p].bit;
            if tree[x].bit >= prev {
                break tree[x].entry as usize;
            }
            p = x;
            x = if name.bit(tree[x].bit) { tree[x].right } else { tree[x].left } as usize;
        };
        Ok((self.entries.get(found).map(|e| e.name) == Some(*name)).then_some(found))
    }

    /// The data of each entry read as a little-endian u32 (dictionaries of offsets).
    pub fn u32s(&self) -> Vec<u32> {
        self.entries
            .iter()
            .map(|e| u32::from_le_bytes([e.data[0], e.data[1], e.data[2], e.data[3]]))
            .collect()
    }
}

/// Builds the Patricia tree for `names` (in entry order).
fn build_tree(names: &[Name]) -> Result<Vec<Node>> {
    // Working tree: links as indexes into `nodes`, node 0 = the header (bit 127, all-zero key).
    struct Work {
        bit: u8,
        left: usize,
        right: usize,
        entry: usize,
    }
    let zero = Name([0; 16]);
    let mut nodes = vec![Work { bit: 127, left: 0, right: 0, entry: 0 }];
    let key_of = |nodes: &Vec<Work>, x: usize| if x == 0 { zero } else { names[nodes[x].entry] };
    for (idx, key) in names.iter().enumerate() {
        // 1. Find the one existing name the new one could be confused with.
        let (mut p, mut x) = (0usize, nodes[0].left);
        while nodes[p].bit > nodes[x].bit {
            p = x;
            x = if key.bit(nodes[x].bit) { nodes[x].right } else { nodes[x].left };
        }
        let other = key_of(&nodes, x);
        // 2. The highest bit where they differ is the new node's bit.
        // Rust note: `(0..128).rev()` counts down from 127; `find` gives the first that matches.
        let Some(bit) = (0..128u8).rev().find(|&b| key.bit(b) != other.bit(b)) else {
            return Err(Error::Format(format!("the name {key:?} is in the dictionary twice")));
        };
        // 3. Walk down again, stopping above the first node that tests a lower bit.
        let (mut p, mut x) = (0usize, nodes[0].left);
        while nodes[p].bit > nodes[x].bit && nodes[x].bit > bit {
            p = x;
            x = if key.bit(nodes[x].bit) { nodes[x].right } else { nodes[x].left };
        }
        let n = nodes.len();
        let (left, right) = if key.bit(bit) { (x, n) } else { (n, x) };
        nodes.push(Work { bit, left, right, entry: idx });
        if p == 0 {
            nodes[0].left = n;
        } else if key.bit(nodes[p].bit) {
            nodes[p].right = n;
        } else {
            nodes[p].left = n;
        }
    }
    // Number the nodes depth-first (a node, then what hangs below its left, then its right),
    // following only links that go down the tree.
    let mut order = vec![usize::MAX; nodes.len()];
    let mut next = 0usize;
    let mut stack = vec![0usize];
    while let Some(i) = stack.pop() {
        if order[i] != usize::MAX {
            continue;
        }
        order[i] = next;
        next += 1;
        let down = |c: usize| c != i && nodes[c].bit < nodes[i].bit;
        // Rust note: a stack pops the last thing pushed, so push the right child first.
        if i != 0 && down(nodes[i].right) {
            stack.push(nodes[i].right);
        }
        if down(nodes[i].left) || (i == 0 && nodes[0].left != 0) {
            stack.push(nodes[i].left);
        }
    }
    let mut out = vec![Node { bit: 0, left: 0, right: 0, entry: 0 }; nodes.len()];
    for (i, w) in nodes.iter().enumerate() {
        out[order[i]] =
            Node { bit: w.bit, left: order[w.left] as u8, right: order[w.right] as u8, entry: w.entry as u8 };
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_name_tree() {
        // map01_22's only model: the tree Nintendo's tool wrote (7f 01 00 00 / 3d 00 01 00).
        let mut d = Dict::new(4);
        d.entries.push(Entry { name: Name::new("map01_22"), data: vec![0x30, 0, 0, 0] });
        let t = d.tree().unwrap();
        assert_eq!(t[0], Node { bit: 0x7f, left: 1, right: 0, entry: 0 });
        assert_eq!(t[1], Node { bit: 0x3d, left: 0, right: 1, entry: 0 });
        let back = Dict::parse(&d.to_bytes().unwrap(), 0).unwrap();
        assert_eq!(back.0, d);
        assert_eq!(back.2, t);
    }

    #[test]
    fn lookup_finds_every_name() {
        let mut d = Dict::new(4);
        for s in ["polygon0", "polygon1", "C12_tile", "c12_step", "ki03ax", "ki03bx", "a", "b"] {
            d.entries.push(Entry { name: Name::new(s), data: vec![0; 4] });
        }
        for (i, e) in d.entries.iter().enumerate() {
            assert_eq!(d.find(&e.name).unwrap(), Some(i));
        }
        assert_eq!(d.find(&Name::new("nope")).unwrap(), None);
    }
}
