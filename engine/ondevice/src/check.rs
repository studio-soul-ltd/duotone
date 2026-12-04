//! Is this the player's own, clean Pokémon Black 2? (before the app applies the Duotone patch)
//!
//! A ROM is recognised by its SHA-1 (a fingerprint of every byte). Only versions listed in
//! [`KNOWN`] are taken. Each says how to get from it to the ROM the Duotone patch was made from
//! (US Black 2, IREO): today only IREO itself (`Conversion::None`). A later version (European
//! IREP, …) is added by listing it with a conversion step, e.g. `Conversion::Patch("irep.bps")`
//! = a small BPS patch shipped with the app that turns that ROM into IREO first (made from the
//! two ROMs on the developer's machine; it holds only their differences) — or by shipping a
//! Duotone patch made from that version itself. Then IronPatch applies the Duotone patch as now.

use std::io::Read;
use std::path::Path;

use crate::Error;

/// How a recognised ROM becomes the base the Duotone patch expects.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Conversion {
    /// It is that base already.
    None,
    /// Apply this BPS patch (a file bundled with the app) first. Not used yet.
    Patch(&'static str),
}

/// A ROM version the app accepts.
#[derive(Clone, Copy, Debug)]
pub struct Known {
    /// game code in the header (+0x0C)
    pub code: &'static str,
    /// SHA-1 of the whole file, lower-case hex
    pub sha1: &'static str,
    pub size: u64,
    pub title: &'static str,
    pub conversion: Conversion,
}

/// Every ROM the app accepts (a fingerprint is a hash, not ROM data).
pub const KNOWN: &[Known] = &[Known {
    code: "IREO",
    sha1: "e51e6dfb8678a3d19dcd2a10691b96a569ca0abb",
    size: 536_870_912,
    title: "Pokémon Black Version 2 (USA, Europe)",
    conversion: Conversion::None,
}];

/// What the check found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// A known version (index into [`KNOWN`]).
    Ok(usize),
    /// Not a ROM we take; the text says why, in words for the player.
    Refused(String),
}

/// The game code of known games we don't take, for a helpful message.
fn other_game(code: &str) -> Option<&'static str> {
    Some(match code {
        "IRDO" | "IRDJ" | "IRDK" | "IRDD" | "IRDF" | "IRDI" | "IRDS" => "Pokémon White 2",
        "IREJ" | "IREK" => "a Japanese / Korean Pokémon Black 2",
        "IRED" | "IREF" | "IREI" | "IRES" => "a European-language Pokémon Black 2",
        "IRBO" | "IRAO" => "Pokémon Black or White (the first games)",
        _ => return None,
    })
}

/// What the first bytes and the size alone say (before 512 MB are read, or copied off a phone's
/// file picker): `Some(Refused(…))` when it can't be a ROM we take, `None` when only the full
/// check ([`check`]) can tell. `header` = the file's first bytes (16 or more; fewer = too short),
/// `size` = its length in bytes. The words are for a player who picked a file: one plain line.
pub fn check_header(header: &[u8], size: u64) -> Option<Verdict> {
    let refuse = |t: &str| Some(Verdict::Refused(t.to_string()));
    // archives first (their first bytes are never a DS header)
    if header.starts_with(b"PK\x03\x04") || header.starts_with(b"PK\x05\x06") {
        return refuse("That file is zipped: unzip it first, then pick the .nds file inside.");
    }
    if header.starts_with(b"7z\xBC\xAF\x27\x1C") {
        return refuse("That file is a 7-Zip archive: unpack it first, then pick the .nds file inside.");
    }
    if header.starts_with(b"Rar!\x1A\x07") {
        return refuse("That file is a RAR archive: unpack it first, then pick the .nds file inside.");
    }
    if header.starts_with(&[0x1F, 0x8B]) {
        return refuse("That file is compressed (.gz): unpack it first, then pick the .nds file inside.");
    }
    if header.len() < 0x10 || size < 0x200 {
        return refuse("That file is too small to be a DS game.");
    }
    // a DS save (.sav) is 8 KB to 1 MB; a game is many MB
    if size <= 1 << 20 {
        return refuse("That looks like a save file (.sav), not the game: pick the .nds file.");
    }
    let code = String::from_utf8_lossy(&header[0xC..0x10]).into_owned();
    let candidates: Vec<usize> = (0..KNOWN.len()).filter(|&i| KNOWN[i].code == code).collect();
    if candidates.is_empty() {
        return Some(Verdict::Refused(match other_game(&code) {
            Some(game) => format!("That's {game}: Duotone needs Pokémon Black 2 (US / Europe)."),
            None => "That isn't Pokémon Black 2: Duotone needs Pokémon Black 2 (US / Europe).".to_string(),
        }));
    }
    if !candidates.iter().any(|&i| KNOWN[i].size == size) {
        return Some(Verdict::Refused(format!(
            "That's Pokémon Black 2, but {} MB: a whole dump is {} MB (a trimmed or changed copy won't work).",
            size / 1_048_576,
            KNOWN[candidates[0]].size / 1_048_576
        )));
    }
    None
}

/// Checks the file at `path`; `progress(0..=100)` is called as it reads (the hash reads all
/// 512 MB: ~1–3 s on a phone).
pub fn check(path: &Path, mut progress: impl FnMut(u32)) -> Result<Verdict, Error> {
    let mut f =
        std::fs::File::open(path).map_err(|e| Error::new(format!("can't open {}: {e}", path.display())))?;
    let size = f.metadata().map_err(Error::io)?.len();
    let mut header = [0u8; 0x10];
    let n = f.read(&mut header).map_err(Error::io)?;
    if let Some(v) = check_header(&header[..n], size) {
        return Ok(v);
    }
    let code = String::from_utf8_lossy(&header[0xC..0x10]).into_owned();
    let candidates: Vec<usize> = (0..KNOWN.len()).filter(|&i| KNOWN[i].code == code).collect();
    // Rust note: `sha1_smol::Sha1` takes the bytes piece by piece (`update`), so the file is
    // read in 4 MB pieces and never held whole in memory.
    let mut sha = sha1_smol::Sha1::new();
    let mut f = std::fs::File::open(path).map_err(Error::io)?;
    let mut buf = vec![0u8; 4 << 20];
    let mut done = 0u64;
    loop {
        let n = f.read(&mut buf).map_err(Error::io)?;
        if n == 0 {
            break;
        }
        sha.update(&buf[..n]);
        done += n as u64;
        progress((done * 100 / size.max(1)) as u32);
    }
    let digest = sha.digest().to_string();
    Ok(match candidates.iter().find(|&&i| KNOWN[i].sha1 == digest) {
        Some(&i) => Verdict::Ok(i),
        None => Verdict::Refused(
            "That's Pokémon Black 2, but not an untouched copy (a ROM hack, a patched or a damaged dump). \
             Duotone needs a clean dump of your cartridge."
                .into(),
        ),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuses_other_games() {
        let dir = std::env::temp_dir().join(format!("duo-check-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("w2.nds");
        let mut rom = vec![0u8; 2 << 20]; // (1 MB or less is taken for a save file)
        rom[0xC..0x10].copy_from_slice(b"IRDO");
        std::fs::write(&p, &rom).unwrap();
        match check(&p, |_| {}).unwrap() {
            Verdict::Refused(t) => assert!(t.contains("White 2"), "{t}"),
            v => panic!("{v:?}"),
        }
        rom[0xC..0x10].copy_from_slice(b"IREO");
        std::fs::write(&p, &rom).unwrap();
        match check(&p, |_| {}).unwrap() {
            Verdict::Refused(t) => assert!(t.contains("trimmed"), "{t}"),
            v => panic!("{v:?}"),
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn header_words() {
        let words = |h: &[u8], size: u64| match check_header(h, size) {
            Some(Verdict::Refused(t)) => t,
            v => panic!("{v:?}"),
        };
        assert!(words(b"PK\x03\x04 rest of a zip", 300 << 20).contains("zipped"));
        assert!(words(b"7z\xBC\xAF\x27\x1C......", 300 << 20).contains("7-Zip"));
        assert!(words(b"Rar!\x1A\x07\x00.........", 300 << 20).contains("RAR"));
        assert!(words(&[0x1F, 0x8B, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], 300 << 20).contains(".gz"));
        assert!(words(b"short", 5).contains("too small"));
        assert!(words(&[0xFFu8; 16], 512 << 10).contains("save file"));
        let mut h = [0u8; 16];
        h[0xC..].copy_from_slice(b"IRDO");
        assert!(words(&h, 512 << 20).contains("White 2"));
        h[0xC..].copy_from_slice(b"ABCD");
        assert!(words(&h, 512 << 20).contains("isn't Pokémon Black 2"));
        h[0xC..].copy_from_slice(b"IREO");
        assert!(words(&h, 300 << 20).contains("trimmed"));
        assert_eq!(check_header(&h, 536_870_912), None); // only the full check can tell
    }
}
