//! The reader against the Python codec: `tests/fixtures/effects_bin.json` holds a file
//! `tools/data/effects.py` wrote and its decoding there (`tests/test_effects_file.py` keeps it
//! current); this reads the same file to the same values and refuses what the codec refuses.

use super::*;
use std::path::Path;

/// The fixture: (the file's bytes, the Python codec's decoding as JSON). The swarm's tests read it too.
pub(crate) fn fixture() -> (Vec<u8>, serde_json::Value) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/effects_bin.json");
    let doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).expect("tests/fixtures/effects_bin.json"))
            .unwrap();
    let hex = doc["raw"].as_str().unwrap();
    let raw = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
    (raw, doc["decoded"].clone())
}

/// The file's zone records' offsets (the zone table's entries, in order).
fn records(raw: &[u8]) -> Vec<usize> {
    let le32 = |at: usize| u32::from_le_bytes(raw[at..at + 4].try_into().unwrap()) as usize;
    let count = u16::from_le_bytes([raw[6], raw[7]]) as usize;
    (0..count).map(|i| le32(le32(20) + 8 * i + 4)).collect()
}

fn refused(raw: &[u8]) -> String {
    EffectsFile::decode(raw).expect_err("refused")
}

#[test]
fn it_reads_what_the_python_codec_wrote_to_the_same_values() {
    let (raw, want) = fixture();
    let got = EffectsFile::decode(&raw).unwrap();
    assert_eq!(serde_json::to_value(&got).unwrap(), want);
    // (a few by hand, so the comparison itself is seen to work)
    assert_eq!(got.zones.keys().copied().collect::<Vec<_>>(), [220, 221]);
    let z = &got.zones[&221];
    assert_eq!((z.gone_flag, z.rings[0].radius, z.rings[0].boss), (0x5D8, 170394, true));
    assert_eq!(z.walls.rows, ["#........#", "..##......"]);
    assert!(z.walls.blocked(-2, 3) && !z.walls.blocked(-1, 3) && z.walls.blocked(7, 3));
    assert_eq!(got.zones[&220].walls, Walls::default());
    assert_eq!(got.letters.frames[1][0], [0x10; FRAME_BYTES]);
}

#[test]
fn another_version_is_refused_saying_which_is_older() {
    let (raw, _) = fixture();
    let mut newer = raw.clone();
    newer[4] = 3;
    assert!(refused(&newer).contains("newer than this app"), "{}", refused(&newer));
    let mut older = raw.clone();
    older[4] = 1;
    assert!(refused(&older).contains("build the ROM again"));
    let mut magic = raw;
    magic[3] = b'2';
    assert!(refused(&magic).contains("not an effects file"));
}

#[test]
fn a_file_it_did_not_write_is_refused() {
    let (raw, _) = fixture();
    let mut longer = raw.clone();
    longer.push(0);
    assert!(refused(&longer).contains("after the last zone"));
    assert!(EffectsFile::decode(&raw[..raw.len() - 1]).is_err(), "cut short");
    assert!(refused(&raw[..10]).contains("too short"));
    // the padding after zone 221's ring (its last byte)
    let ring = records(&raw)[1] + 8;
    let mut pad = raw.clone();
    pad[ring + 23] = 1;
    assert!(refused(&pad).contains("ring: padding"), "{}", refused(&pad));
    let mut boss = raw;
    boss[ring + 22] = 2;
    assert!(refused(&boss).contains("a ring's boss is 2"));
}

#[test]
fn a_wall_map_or_an_eye_pair_it_did_not_write_is_refused() {
    let (raw, _) = fixture();
    let recs = records(&raw);
    // zone 221: head 8, a ring 24, a group 24, an emitter 20, then its 10 x 2 wall map
    let walls = recs[1] + 8 + 24 + 24 + 20;
    let mut past = raw.clone();
    past[walls + 9] |= 0x80; // a bit past the row's 10 tiles
    assert!(refused(&past).contains("wall map: padding"), "{}", refused(&past));
    let mut half = raw.clone();
    half[walls - 1] = NO_EYES; // the emitter's eye_y
    assert!(refused(&half).contains("both or neither"));
    // zone 220's none (0 x 0) somewhere other than (0, 0)
    let mut none_at = raw;
    none_at[recs[0] + 8] = 4;
    assert!(refused(&none_at).contains("0 x 0 at (4, 0)"), "{}", refused(&none_at));
}

#[test]
fn tiles_from_the_fixed_point() {
    assert_eq!(tiles(64 * 65536 + 32768), 64.5);
    assert_eq!(tiles(-32768), -0.5);
}
