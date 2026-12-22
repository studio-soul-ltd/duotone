//! `mapfmt-dump`: look inside Black 2's map data from the command line (debugging tool).
//!
//! ```text
//! cargo run -p mapfmt --bin mapfmt-dump -- zone <id>      a zone's header, matrix, map files, events
//! cargo run -p mapfmt --bin mapfmt-dump -- map <file id>  a map file's sections + its tiles as text
//! cargo run -p mapfmt --bin mapfmt-dump -- check          round-trip every file, print counts
//! cargo run -p mapfmt --bin mapfmt-dump -- fields         every zone header, events file,
//!                                                         matrix, camera setup and camera limit
//!                                                         as decoded, one line each (the
//!                                                         Python codec's test compares them)
//! cargo run -p mapfmt --bin mapfmt-dump -- heights <file id | FILE.bin>
//!                                                         the ground's height on every tile
//! cargo run -p mapfmt --bin mapfmt-dump -- buildings <zone>
//!                                                         the zone's area, building pack and every
//!                                                         building its map files place
//! cargo run -p mapfmt --bin mapfmt-dump -- buildings pack <a/2/2/5|a/2/2/6> <n>
//!                                                         one pack's buildings
//! ```
//! Reads the ROM `ndsfs::default_rom_path()` finds (or `$DUOTONE_ROM`); prints only to stdout.

use mapfmt::{camera_areas, camera_limits, camera_setups, paths, zone_headers, MapFile, Matrix, ZoneEvents};
use std::collections::BTreeMap;
use std::process::ExitCode;

/// Rust note: `Box<dyn std::error::Error>` holds "any kind of error", handy in a small tool
/// where we only print errors.
type AnyResult<T> = Result<T, Box<dyn std::error::Error>>;

fn main() -> ExitCode {
    // Rust note: `std::env::args()` gives the command line; `skip(1)` drops the program's name.
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("zone") => args.get(1).and_then(|s| s.parse().ok()).map_or_else(usage, zone),
        Some("map") => args.get(1).and_then(|s| s.parse().ok()).map_or_else(usage, map),
        Some("check") => check(),
        Some("fields") => fields(),
        Some("heights") => args.get(1).map_or_else(usage, |s| heights(s)),
        Some("buildings") if args.get(1).map(String::as_str) == Some("pack") => {
            match (args.get(2), args.get(3).and_then(|s| s.parse().ok())) {
                (Some(narc), Some(n)) => pack(narc, n),
                _ => usage(),
            }
        }
        Some("buildings") => args.get(1).and_then(|s| s.parse().ok()).map_or_else(usage, buildings),
        _ => usage(),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("mapfmt-dump: {e}");
            ExitCode::FAILURE
        }
    }
}

fn usage() -> AnyResult<()> {
    Err("usage: mapfmt-dump zone <id> | map <file id> | check | fields | heights <file id | FILE.bin> | buildings <zone> | buildings pack <narc> <n>".into())
}

fn open_rom() -> AnyResult<ndsfs::Rom> {
    let path =
        ndsfs::default_rom_path().ok_or("no ROM found (put your Black 2 in rom/ or set DUOTONE_ROM)")?;
    Ok(ndsfs::Rom::open(&path)?)
}

fn zone(id: usize) -> AnyResult<()> {
    let rom = open_rom()?;
    let zones = zone_headers(&rom.narc(paths::ZONE_HEADERS)?.files[0])?;
    let h = zones.get(id).ok_or_else(|| format!("no zone {id} (there are {})", zones.len()))?;
    println!("zone {id}");
    println!(
        "  texture set {}  matrix {}  scripts {}  on-enter {}  text {}",
        h.texture_set(),
        h.matrix(),
        h.scripts(),
        h.on_enter(),
        h.text()
    );
    println!(
        "  music {} {} {} {}  encounters {:?}  events {}",
        h.music(0),
        h.music(1),
        h.music(2),
        h.music(3),
        h.encounters(),
        h.events()
    );
    println!(
        "  parent zone {}  place name {}  weather {}  camera setup {}  camera limits {:?}",
        h.parent_zone(),
        h.place_name(),
        h.weather(),
        h.camera_setup(),
        h.camera_limits()
    );
    let fields: Vec<String> = (0..24).map(|i| h.field(i).to_string()).collect();
    println!("  fields [{}]", fields.join(", "));

    let m = Matrix::parse(&rom.narc(paths::MATRICES)?.files[h.matrix() as usize])?;
    println!(
        "matrix {}: {} x {} blocks, zones per block: {}",
        h.matrix(),
        m.width,
        m.height,
        m.zones.is_some()
    );
    // The blocks that belong to this zone (all of them for a matrix without zones).
    let mut mine = Vec::new();
    for by in 0..m.height as usize {
        for bx in 0..m.width as usize {
            let ours = m.zone_at(bx, by).is_none_or(|z| z as usize == id);
            if let (true, Some(f)) = (ours, m.map_at(bx, by)) {
                mine.push(format!("({bx},{by})={f}"));
            }
        }
    }
    println!("  this zone's blocks (x,y)=map file: {}", mine.join(" "));

    let ev = ZoneEvents::parse(&rom.narc(paths::EVENTS)?.files[h.events() as usize])?;
    println!(
        "events {}: {} furniture, {} characters, {} warps, {} triggers, {} trailing bytes",
        h.events(),
        ev.furniture.len(),
        ev.npcs.len(),
        ev.warps.len(),
        ev.triggers.len(),
        ev.trailing.len()
    );
    for f in &ev.furniture {
        println!(
            "  furniture script {:5} kind {} at ({}, {}) height {}",
            f.script, f.kind, f.x, f.z, f.height
        );
    }
    for n in &ev.npcs {
        println!(
            "  npc {:3} model {:3} move {:2} script {:5} flag {:4} facing {} sight {} at ({}, {}) height {:#x}",
            n.id, n.model, n.movement, n.script, n.flag, n.facing, n.sight, n.x, n.z, n.height
        );
    }
    for w in &ev.warps {
        println!(
            "  warp to zone {:3} door {} at ({}, {}) tile ({}, {}) {}x{}",
            w.zone,
            w.door,
            w.x,
            w.z,
            w.x / 16,
            w.z / 16,
            w.width,
            w.depth
        );
    }
    for t in &ev.triggers {
        println!(
            "  trigger script {:5} when {:#06x} = {} at ({}, {}) {}x{} height {}",
            t.script, t.var, t.value, t.x, t.z, t.width, t.depth, t.height
        );
    }
    Ok(())
}

/// Joins numbers with spaces.
///
/// Rust note: `impl IntoIterator<Item = T>` takes anything that can be looped over (an array, a
/// Vec, an iterator), and `T: ToString` any item that can become text.
fn join<T: ToString>(values: impl IntoIterator<Item = T>) -> String {
    values.into_iter().map(|v| v.to_string()).collect::<Vec<_>>().join(" ")
}

/// Every zone header, camera setup, camera limit, events file and matrix as this codec decodes
/// them, one line each, every field in the struct's order. tests/test_zone_codec.py prints the same
/// from tools/data/zones.py and camera.py and compares the two.
fn fields() -> AnyResult<()> {
    let rom = open_rom()?;
    for (i, h) in zone_headers(&rom.narc(paths::ZONE_HEADERS)?.files[0])?.iter().enumerate() {
        let tail = (15..24).map(|f| h.field(f));
        println!(
            "zone {i} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {} {}",
            h.field(0),
            h.texture_set(),
            h.matrix(),
            h.scripts(),
            h.on_enter(),
            h.text(),
            join((0..4).map(|s| h.music(s))),
            h.encounters().unwrap_or(0x1FFF),
            h.events(),
            h.parent_zone(),
            h.place_name(),
            h.field(13) >> 8,
            h.weather(),
            h.actor_projection(),
            h.camera_setup(),
            join(tail)
        );
    }
    for (i, s) in camera_setups(&rom.narc(paths::CAMERA_SETUPS)?.files[0])?.iter().enumerate() {
        let v = [s.distance, s.pitch as i32, s.yaw as i32, s.unknown_12 as i32, s.unknown_16.into()];
        let w = [s.buffer_mode.into(), s.fov.into(), s.near, s.far, s.bind as i32];
        println!("camera {i} {} {} {}", join(v), join(w), join(s.target));
    }
    for (i, raw) in rom.narc(paths::CAMERA_LIMITS)?.files.iter().enumerate() {
        for l in camera_limits(raw)? {
            println!("limits {i} {} {} {}", l.shape, l.applies_to, join(l.values));
        }
    }
    for (i, raw) in rom.narc(paths::CAMERA_AREAS)?.files.iter().enumerate() {
        for a in camera_areas(raw)? {
            let v = [a.x, a.z, a.width, a.across, a.length, a.unknown_10, a.pitch1, a.yaw1];
            let w = [a.distance1, a.pitch2.into(), a.yaw2.into(), a.distance2, a.forbid_delay as i32];
            let o = a.target_offset1.iter().chain(&a.target_offset2);
            let f = [a.fov1.into(), a.fov2.into(), a.unknown_60 as i32];
            println!("areas {i} {} {} {} {} {}", join(v), join(w), join(o), join(f), join(a.functions));
        }
    }
    for (i, raw) in rom.narc(paths::EVENTS)?.files.iter().enumerate() {
        let e = ZoneEvents::parse(raw)?;
        println!("events {i} bare {} trailing {}", u8::from(e.bare), e.trailing.len());
        for f in &e.furniture {
            let v = [f.script, f.unknown_2, f.kind, f.unknown_6, f.x, f.unknown_10, f.z, f.unknown_14];
            println!("  F {} {}", join(v), f.height);
        }
        for n in &e.npcs {
            let v = [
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
            ];
            println!("  N {} {}", join(v), n.height);
        }
        for w in &e.warps {
            let v = [w.zone, w.door, w.kind, w.unknown_6, w.x, w.y, w.z, w.width, w.depth, w.unknown_18];
            println!("  W {}", join(v));
        }
        for t in &e.triggers {
            let v = [t.script, t.value, t.var, t.unknown_6, t.unknown_8, t.x, t.z, t.width, t.depth];
            println!("  T {} {} {}", join(v), t.height, t.unknown_20);
        }
    }
    for (i, raw) in rom.narc(paths::MATRICES)?.files.iter().enumerate() {
        let m = Matrix::parse(raw)?;
        // Rust note: `as_deref()` turns `&Option<Vec<u32>>` into `Option<&[u32]>`, and
        // `unwrap_or(&[])` gives an empty slice when there are no zones.
        let zones = m.zones.as_deref().unwrap_or(&[]);
        println!(
            "matrix {i} {} {} {} {} | {} | {}",
            m.width,
            m.height,
            u8::from(m.zones.is_some()),
            m.raw_flag_extra,
            join(&m.maps),
            join(zones)
        );
    }
    Ok(())
}

fn map(id: usize) -> AnyResult<()> {
    let rom = open_rom()?;
    let narc = rom.narc(paths::MAPS)?;
    let bytes =
        narc.files.get(id).ok_or_else(|| format!("no map file {id} (there are {})", narc.files.len()))?;
    let m = MapFile::parse(bytes)?;
    println!("map file {id}: kind {}, {} bytes", m.kind_str(), bytes.len());
    println!(
        "  model: {} bytes ({})",
        m.model.len(),
        String::from_utf8_lossy(&m.model[..4.min(m.model.len())])
    );
    // Rust note: a closure (`|g| ...`) is a small unnamed function; this one prints one grid.
    let show = |name: &str, g: &mapfmt::TileGrid| {
        println!(
            "  {name}: {} x {} tiles{}, terrain table {} bytes ({} entries)",
            g.width,
            g.height,
            if g.wide.is_empty() { "" } else { " (24-byte tiles)" },
            g.terrain_extra.len(),
            g.terrain_extra.len() / 8
        );
        let mut counts: BTreeMap<(u8, u8), usize> = BTreeMap::new();
        for t in &g.tiles {
            *counts.entry((t.behaviour(), t.collision())).or_default() += 1;
        }
        let list: Vec<String> = counts.iter().map(|((b, c), n)| format!("{b}/{c:#04x}:{n}")).collect();
        println!("    behaviour/collision counts: {}", list.join(" "));
        print!("{}", g.ascii().lines().map(|l| format!("    {l}\n")).collect::<String>());
    };
    if &m.kind != b"NG" {
        show("tiles", &m.permissions);
    }
    if let Some(l) = &m.second_layer {
        show("second layer", l);
    }
    println!("  buildings: {}", m.buildings.len());
    for b in &m.buildings {
        println!(
            "    model {:3} (byte 14 = {}) at ({:.2}, {:.2}, {:.2}) rotation {:#06x}",
            b.model,
            b.unknown_14,
            b.x as f64 / 4096.0,
            b.y as f64 / 4096.0,
            b.z as f64 / 4096.0,
            b.rotation
        );
    }
    println!("  legend: # blocked  . floor  \" grass  ~ water  v ledge");
    Ok(())
}

/// The ground's height at the middle of every tile, in 1/16 tiles (what a character standing
/// there has, and what events store), worked out as the game does (`mapfmt::terrain`). `what` =
/// a map file's number in the ROM, or a map file on disk (e.g. one of areagen's `block_<n>.bin`).
/// The game's two lists always come from the ROM.
fn heights(what: &str) -> AnyResult<()> {
    let rom = open_rom()?;
    let tables = mapfmt::TerrainTables::from_overlay(&rom.overlay(mapfmt::terrain::OVERLAY)?)?;
    // Rust note: `match` on a parse result: a number means "from the ROM", anything else a path.
    let bytes = match what.parse::<usize>() {
        Ok(id) => rom.narc(paths::MAPS)?.files.get(id).cloned().ok_or(format!("no map file {id}"))?,
        Err(_) => std::fs::read(what)?,
    };
    let m = MapFile::parse(&bytes)?;
    let layers = [Some(&m.permissions), m.second_layer.as_ref()];
    for (n, g) in layers.into_iter().flatten().enumerate() {
        let entries = g.terrain_entries();
        println!(
            "layer {n}: {} x {} tiles, {} table entries (tiles cut into two triangles)",
            g.width,
            g.height,
            entries.len()
        );
        for (i, e) in entries.iter().enumerate() {
            println!(
                "  entry {i}: normals {} / {}, distances {} / {}",
                e.first_normal, e.second_normal, e.first_distance, e.second_distance
            );
        }
        println!("heights at tile middles, 1/16 tiles (16 = one tile up; `?` = can't be worked out):");
        for z in 0..g.height {
            let row: Vec<String> = (0..g.width)
                .map(|x| match g.tile_height(Some(&tables), x, z) {
                    // rounded to the nearest 1/16 tile; the game's own numbers are a hair off whole ones
                    Some(h) => format!("{:3}", (h as f32 / mapfmt::terrain::UNIT_FX as f32).round() as i32),
                    None => "  ?".to_string(),
                })
                .collect();
            println!("{}", row.join(" "));
        }
    }
    Ok(())
}

fn check() -> AnyResult<()> {
    let rom = open_rom()?;
    let mut bad = 0;
    let table = &rom.narc(paths::ZONE_HEADERS)?.files[0];
    let zones = zone_headers(table)?;
    let ok = mapfmt::zone_headers_to_bytes(&zones) == *table;
    bad += !ok as usize;
    println!("zone headers: {} zones, round trip {}", zones.len(), if ok { "ok" } else { "MISMATCH" });

    let mut count = |name: &str, path: &str, f: &dyn Fn(&[u8]) -> AnyResult<Vec<u8>>| -> AnyResult<()> {
        let narc = rom.narc(path)?;
        let mut wrong = Vec::new();
        for (i, b) in narc.files.iter().enumerate() {
            match f(b) {
                Ok(out) if out == *b => {}
                Ok(_) => wrong.push(format!("{i} (bytes differ)")),
                Err(e) => wrong.push(format!("{i} ({e})")),
            }
        }
        println!(
            "{name}: {} files, {} round trip, {} mismatch {}",
            narc.files.len(),
            narc.files.len() - wrong.len(),
            wrong.len(),
            wrong.join(", ")
        );
        bad += wrong.len();
        Ok(())
    };
    count("matrices", paths::MATRICES, &|b| Ok(Matrix::parse(b)?.to_bytes()))?;
    count("map files", paths::MAPS, &|b| Ok(MapFile::parse(b)?.to_bytes()))?;
    count("events", paths::EVENTS, &|b| Ok(ZoneEvents::parse(b)?.to_bytes()?))?;
    count("camera setups", paths::CAMERA_SETUPS, &|b| {
        Ok(mapfmt::camera_setups_to_bytes(&camera_setups(b)?))
    })?;
    count("camera limits", paths::CAMERA_LIMITS, &|b| {
        Ok(mapfmt::camera_limits_to_bytes(&camera_limits(b)?))
    })?;
    count("camera areas", paths::CAMERA_AREAS, &|b| Ok(mapfmt::camera_areas_to_bytes(&camera_areas(b)?)))?;

    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    for b in &rom.narc(paths::MAPS)?.files {
        *kinds.entry(MapFile::parse(b)?.kind_str()).or_default() += 1;
    }
    println!("map kinds: {kinds:?}");
    if bad == 0 {
        Ok(())
    } else {
        Err(format!("{bad} mismatches").into())
    }
}

/// One pack's buildings: id, door, animations, model size.
fn pack(narc: &str, n: usize) -> AnyResult<()> {
    let rom = open_rom()?;
    let files = rom.narc(narc)?;
    let b = files.files.get(n).ok_or(format!("{narc} has no file {n}"))?;
    let p = mapfmt::BuildingPack::parse(b)?;
    println!("{narc} {n}: {} buildings, {} bytes", p.entries.len(), b.len());
    for (k, e) in p.entries.iter().enumerate() {
        let anims: Vec<String> = e.animations().iter().map(|(s, a)| format!("{s} {}", a.len())).collect();
        let door = e.door().map_or_default(|d| format!("door {d:#x}"));
        println!("  {k:3}  id {:3}  model {:6} B  {door:10}  {}", e.id(), e.model.len(), anims.join(", "));
    }
    Ok(())
}

/// A zone's area, pack and the buildings its map files place (with whether the pack has them).
fn buildings(zone: usize) -> AnyResult<()> {
    use mapfmt::buildings::{areas, PackKey, AREA_FILE};
    let rom = open_rom()?;
    let zones = zone_headers(&rom.narc(paths::ZONE_HEADERS)?.files[0])?;
    let h = zones.get(zone).ok_or_else(|| format!("no zone {zone}"))?;
    let areas = areas(rom.file_by_path(AREA_FILE)?)?;
    let area = areas.get(h.field(1) as usize).ok_or("no such area")?;
    let key = PackKey::for_zone(&areas, h).ok_or("no pack")?;
    let (narc, n) = (key.packs_narc(), key.pack);
    println!(
        "zone {zone}: area {} ({}), texture set {}, pack {narc} {n}",
        h.field(1),
        if area.outdoors() { "outdoors" } else { "indoors" },
        area.texture_set()
    );
    let pack = mapfmt::BuildingPack::parse(&rom.narc(narc)?.files[n as usize])?;
    let m = Matrix::parse(&rom.narc(paths::MATRICES)?.files[h.matrix() as usize])?;
    let maps = rom.narc(paths::MAPS)?;
    for (k, &f) in m.maps.iter().enumerate() {
        let mine = m.zones.as_ref().is_none_or(|zs| zs[k] as usize == zone);
        if f == mapfmt::matrix::NO_MAP || !mine {
            continue;
        }
        let mf = MapFile::parse(&maps.files[f as usize])?;
        if mf.buildings.is_empty() {
            continue;
        }
        println!(
            "block ({}, {}) map file {f}: {} buildings",
            k % m.width as usize,
            k / m.width as usize,
            mf.buildings.len()
        );
        for b in &mf.buildings {
            let found = if pack.find(b.id()).is_some() { "" } else { "  (not in the pack)" };
            println!(
                "  id {:3}  at ({:7.2}, {:6.2}, {:7.2}) tiles {:5.1}, {:5.1}  turn {:5.1}°{found}",
                b.id(),
                b.x as f32 / 4096.0,
                b.y as f32 / 4096.0,
                b.z as f32 / 4096.0,
                (b.x as f32 / 4096.0 + 256.0) / 16.0,
                (256.0 - b.z as f32 / 4096.0) / 16.0, // the stored z is negated (map.rs `Building`)
                b.rotation as f32 * 360.0 / 65536.0
            );
        }
    }
    Ok(())
}
