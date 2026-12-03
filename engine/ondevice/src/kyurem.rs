//! The save screen's 3D Black Kyurem (melonDS KyuremView.cpp), made the way
//! tools/kyurem_model.py makes `build/kyurem/gltf/` on the Mac:
//!
//! - the Black 2 title screen's models + animations: a/1/5/8 files 446–453 (title_b_01 = Black
//!   Kyurem, title_b_02 / 03), converted to glTF by apicula → `title_b_0N.gltf / .bin` + PNGs;
//! - his roar: the story cutscene's Black Kyurem (bk_b03, a/1/5/8 files 34–38) → `roar.gltf /
//!   roar.bin` (only its animation is used);
//! - the room: the Giant Chasm chamber (zone 604)'s first map model with its textures →
//!   `chasm.gltf / chasm.bin` + PNGs;
//! - his cry: wave archive WAVE_ARC_PV653_BLACK in the sound archive → `cry.wav` (16-bit mono).
//!
//! Upstream apicula numbered the animation time buffer in hash order (different every run); our
//! copy sorts it, so the files are the same every run and equivalent to the Mac's (same JSON
//! apart from where each time buffer sits in the .bin, same values: tests/mac_identity.rs).

use std::path::Path;

use crate::Error;
use crate::nds::{Rom, le16, le32};

const CHASM_ZONE: usize = 604;
const CRY_ARCHIVE: &str = "WAVE_ARC_PV653_BLACK";

/// The file name extension apicula's command line would have had (tools/kyurem_model.py EXT).
fn ext(data: &[u8]) -> Option<&'static str> {
    Some(match data.get(..4)? {
        b"BMD0" => "nsbmd",
        b"BCA0" => "nsbca",
        b"BTA0" => "nsbta",
        b"BTX0" => "nsbtx",
        b"BTP0" => "nsbtp",
        b"BMA0" => "nsbma",
        _ => return None,
    })
}

fn put(dir: &Path, name: &str, bytes: &[u8]) -> Result<(), Error> {
    std::fs::write(dir.join(name), bytes).map_err(Error::io)
}

/// The NARC files `range` of a/1/5/8 as apicula inputs ("446.nsbca", bytes), skipping others.
fn inputs(rom: &Rom, range: std::ops::Range<usize>) -> Result<Vec<(String, Vec<u8>)>, Error> {
    let narc = rom.narc("a/1/5/8")?;
    Ok(range.filter_map(|i| ext(narc.get(i)).map(|e| (format!("{i}.{e}"), narc.get(i).to_vec()))).collect())
}

/// The title models into `dir` (the gltf folder). Fails when the main model didn't come out.
pub fn title(rom: &Rom, dir: &Path) -> Result<(), Error> {
    let files = apicula::to_gltf_files(inputs(rom, 446..454)?);
    if !files.iter().any(|(n, _)| n == "title_b_01.gltf") {
        return Err(Error::new("the title's Black Kyurem model didn't convert"));
    }
    std::fs::create_dir_all(dir).map_err(Error::io)?;
    for (name, bytes) in &files {
        put(dir, name, bytes)?;
    }
    Ok(())
}

/// The roar (bk_b03) as roar.gltf / roar.bin; false when it didn't convert (the pick then goes
/// without it, as on the Mac).
pub fn roar(rom: &Rom, dir: &Path) -> Result<bool, Error> {
    let files = apicula::to_gltf_files(inputs(rom, 34..39)?);
    let get = |n: &str| files.iter().find(|(f, _)| f == n).map(|(_, b)| b);
    let (Some(gltf), Some(bin)) = (get("bk_b03.gltf"), get("bk_b03.bin")) else { return Ok(false) };
    let text = String::from_utf8_lossy(gltf).replace("\"bk_b03.bin\"", "\"roar.bin\"");
    put(dir, "roar.gltf", text.as_bytes())?;
    put(dir, "roar.bin", bin)?;
    Ok(true)
}

/// The Giant Chasm chamber as chasm.gltf / chasm.bin + its textures; false when it couldn't.
pub fn chasm(rom: &Rom, dir: &Path) -> Result<bool, Error> {
    let zones = rom.narc("a/0/1/2")?;
    let h = zones
        .get(0)
        .get(CHASM_ZONE * 48..CHASM_ZONE * 48 + 48)
        .ok_or_else(|| Error::new("no Giant Chasm zone"))?;
    let (textures, matrix_id) = (le16(h, 2) as usize, le16(h, 4) as usize);
    let matrix = rom.narc("a/0/0/9")?;
    let maps = rom.narc("a/0/0/8")?;
    let mp = maps.get(le32(matrix.get(matrix_id), 8) as usize);
    // a map file: u16 section count at +2, u32 section offsets from +4; the model is the BMD0 one
    let count = le16(mp, 2) as usize;
    let mut offs: Vec<usize> = (0..count).map(|i| le32(mp, 4 + 4 * i) as usize).collect();
    offs.push(mp.len());
    let model = offs.windows(2).find_map(|w| mp.get(w[0]..w[1]).filter(|s| s.starts_with(b"BMD0")));
    let tex = rom.narc("a/0/1/4")?.get(textures).to_vec();
    let Some(model) = model else { return Ok(false) };
    if !tex.starts_with(b"BTX0") {
        return Ok(false);
    }
    let files = apicula::to_gltf_files(vec![("map.nsbmd".into(), model.to_vec()), ("map.nsbtx".into(), tex)]);
    // the first .gltf by name, like `sorted(glob("*.gltf"))[0]`
    let Some((first, gltf)) = files.iter().filter(|(n, _)| n.ends_with(".gltf")).min_by(|a, b| a.0.cmp(&b.0))
    else {
        return Ok(false);
    };
    let stem = first.trim_end_matches(".gltf");
    let Some((_, bin)) = files.iter().find(|(n, _)| *n == format!("{stem}.bin")) else { return Ok(false) };
    let text = String::from_utf8_lossy(gltf).replace(&format!("\"{stem}.bin\""), "\"chasm.bin\"");
    put(dir, "chasm.gltf", text.as_bytes())?;
    put(dir, "chasm.bin", bin)?;
    for (name, bytes) in files.iter().filter(|(n, _)| n.ends_with(".png")) {
        put(dir, name, bytes)?;
    }
    Ok(true)
}

/// Black Kyurem's cry as cry.wav; false when the ROM's sound archive doesn't have it.
///
/// Sound archive (SDAT, "swan_sound_data.sdat", ~89 MB: only the pieces needed are read):
/// header +0x10 symbol block (SYMB) offset, +0x18 info block (INFO), +0x20 file table (FAT).
/// SYMB +8: 8 record offsets (record 3 = wave archives): u32 count, u32 name offsets (from SYMB).
/// INFO +8: 8 record offsets (from INFO): u32 count, u32 entry offsets; a wave archive's entry
/// starts with u16 file id. FAT +0xC: 16 bytes a file (u32 offset in the SDAT, u32 size).
/// A wave archive (SWAR): +0x8 its size, +0x38 u32 wave count, then u32 wave offsets; a wave:
/// u8 type (0 = 8-bit PCM, 1 = 16-bit), u8 loops, u16 sample rate, …, samples from +0xC.
pub fn cry(rom: &Rom, dir: &Path) -> Result<bool, Error> {
    let Ok(id) = rom.file_id("swan_sound_data.sdat") else { return Ok(false) };
    let (base, len) = rom.file_span(id)?;
    let at = |off: usize, n: usize| -> Result<Vec<u8>, Error> {
        if off + n > len {
            return Err(Error::new("the sound archive is damaged"));
        }
        rom.read_at(base + off as u64, n)
    };
    let header = at(0, 0x40)?;
    let (symb, info, fat) =
        (le32(&header, 0x10) as usize, le32(&header, 0x18) as usize, le32(&header, 0x20) as usize);
    let symb_head = at(symb, 0x28)?;
    let names_at = symb + le32(&symb_head, 8 + 4 * 3) as usize;
    let count = le32(&at(names_at, 4)?, 0) as usize;
    let name_offs = at(names_at + 4, 4 * count)?;
    let mut found = None;
    for i in 0..count {
        let off = le32(&name_offs, 4 * i) as usize;
        if off == 0 {
            continue;
        }
        let name = at(symb + off, CRY_ARCHIVE.len() + 1)?;
        if &name[..CRY_ARCHIVE.len()] == CRY_ARCHIVE.as_bytes() && name[CRY_ARCHIVE.len()] == 0 {
            found = Some(i);
            break;
        }
    }
    let Some(index) = found else { return Ok(false) };
    let info_head = at(info, 0x28)?;
    let record = info + le32(&info_head, 8 + 4 * 3) as usize;
    let entry = le32(&at(record + 4 + 4 * index, 4)?, 0) as usize;
    if entry == 0 {
        return Ok(false);
    }
    let file_id = le16(&at(info + entry, 2)?, 0) as usize;
    let fat_entry = at(fat + 0xC + 16 * file_id, 8)?;
    let swar = at(le32(&fat_entry, 0) as usize, le32(&fat_entry, 4) as usize)?;
    if !swar.starts_with(b"SWAR") || le32(&swar, 0x38) == 0 {
        return Ok(false);
    }
    // the first wave: from its offset to the next one's (or the archive's own size)
    let start = le32(&swar, 0x3C) as usize;
    let end = if le32(&swar, 0x38) > 1 { le32(&swar, 0x40) as usize } else { le32(&swar, 8) as usize };
    let wave = swar.get(start..end.min(swar.len())).ok_or_else(|| Error::new("the cry's wave is damaged"))?;
    if wave.len() < 0xC {
        return Ok(false);
    }
    let rate = le16(wave, 2) as u32;
    let pcm: Vec<u8> = match wave[0] {
        // 8-bit signed samples → 16-bit: sample × 256
        0 => wave[0xC..].iter().flat_map(|&b| ((b as i8 as i16) * 256).to_le_bytes()).collect(),
        1 => wave[0xC..].to_vec(),
        _ => return Ok(false),
    };
    let mut out = b"RIFF".to_vec();
    out.extend_from_slice(&(36 + pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes()); // the format block's size
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes()); // bytes a sample
    out.extend_from_slice(&16u16.to_le_bytes()); // bits a sample
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
    out.extend_from_slice(&pcm);
    put(dir, "cry.wav", &out)?;
    Ok(true)
}
