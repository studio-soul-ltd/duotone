//! `nsbmdw`: the model-writing spike's command-line tool (reads the ROM, writes only to the
//! paths you give it, which should be under build/).
//!
//! ```text
//! nsbmdw dump <map file number>                  what a map model holds
//! nsbmdw raise <map> <tiles> <out.bin>           the map file with every vertex moved up
//! nsbmdw grid <map> <material> <out.bin> [badtex|zerobox]   the model replaced by a flat grid
//! nsbmdw terrain <map> <out.bin>                a generated terrain demo (hill, path)
//! ```

use nsbmdw::gpu::DisplayList;
use nsbmdw::mapfile::MapFile;
use nsbmdw::model::Bmd;

fn main() {
    // Rust note: `std::env::args()` gives the program's arguments; `collect` puts them in a Vec.
    let args: Vec<String> = std::env::args().collect();
    if let Err(e) = run(&args) {
        eprintln!("nsbmdw: {e}");
        std::process::exit(1);
    }
}

fn map_file(n: &str) -> Result<(usize, Vec<u8>), Box<dyn std::error::Error>> {
    let path = ndsfs::default_rom_path().ok_or("no ROM found (rom/ or $DUOTONE_ROM)")?;
    let rom = ndsfs::Rom::open(&path)?;
    let maps = rom.narc("a/0/0/8")?;
    let i: usize = n.parse()?;
    Ok((i, maps.files.get(i).ok_or("no such map file")?.clone()))
}

/// Writes `bytes` to `path` (check it re-reads as a model first).
fn write_out(path: &str, bytes: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
    let mf = MapFile::parse(bytes)?;
    let back = Bmd::parse(&mf.sections[0])?;
    if back.to_bytes()? != mf.sections[0] {
        return Err("written model doesn't read back the same".into());
    }
    std::fs::write(path, bytes)?;
    println!("wrote {path} ({} bytes)", bytes.len());
    Ok(())
}

// Rust note: `Box<dyn std::error::Error>` holds any kind of error, handy in a small tool.
fn run(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    match args.get(1).map(String::as_str) {
        Some("dump") if args.len() == 3 => {
            let (_, f) = map_file(&args[2])?;
            let bmd = Bmd::parse(&MapFile::parse(&f)?.sections[0])?;
            let m = bmd.model().ok_or("no model")?;
            println!("{:?}", m.info);
            println!("nodes {:?}", m.nodes.iter().map(|(n, d)| (n, d.len(), d)).collect::<Vec<_>>());
            println!("sbc {:02x?}", m.sbc);
            let mut lo = [i32::MAX; 3];
            let mut hi = [i32::MIN; 3];
            for (k, s) in m.shapes.iter().enumerate() {
                let dl = DisplayList::parse(&s.dl)?;
                for v in dl.vertices() {
                    for a in 0..3 {
                        lo[a] = lo[a].min(v[a]);
                        hi[a] = hi[a].max(v[a]);
                    }
                }
                if k == 0 {
                    for c in dl.cmds().take(24) {
                        println!("  {:#04x} {:08x?}", c.op, c.params);
                    }
                }
                println!(
                    "shape {:?} flags {} {} bytes counts {:?}",
                    s.name,
                    s.flags,
                    s.dl.len(),
                    dl.counts()
                );
            }
            println!("vertex bounds (fx16) lo {lo:?} hi {hi:?}");
            for (i, mt) in m.materials.iter().enumerate() {
                let tex = m.textures.iter().find(|t| t.materials.contains(&(i as u8))).map(|t| t.name);
                println!("material {i} {:?} tex {:?} {:02x?}", mt.name, tex, mt.data);
            }
        }
        Some("raise") if args.len() == 5 => {
            let (_, f) = map_file(&args[2])?;
            let tiles: i32 = args[3].parse()?;
            let mut mf = MapFile::parse(&f)?;
            let mut bmd = Bmd::parse(&mf.sections[0])?;
            let m = bmd.model_mut().ok_or("no model")?;
            nsbmdw::build::translate_model(m, [0, tiles * nsbmdw::build::TILE, 0])?;
            mf.sections[0] = bmd.to_bytes()?;
            write_out(&args[4], &mf.to_bytes())?;
        }
        Some("grid") if args.len() == 5 || args.len() == 6 => {
            let (_, f) = map_file(&args[2])?;
            let material: usize = args[3].parse()?;
            let mut mf = MapFile::parse(&f)?;
            let mut bmd = Bmd::parse(&mf.sections[0])?;
            let like = bmd.model().ok_or("no model")?.clone();
            let (w, h) = nsbmdw::build::material_size(&like.materials[material]);
            // 16 × 16 quads of 2 × 2 tiles: the whole 32-tile block, flat at height 0.
            let grid = nsbmdw::build::flat_grid(16, 2, 0, w, h)?;
            let mut model = nsbmdw::build::minimal_model(&like, material, grid)?;
            // experiments: what the game does with a broken model
            match args.get(5).map(String::as_str) {
                None => {}
                // a texture name the map's texture set doesn't have
                Some("badtex") => model.textures[0].name = nsbmdw::dict::Name::new("no_such_tex"),
                // a bounding box of nothing
                Some("zerobox") => model.info.bbox = [0; 6],
                Some(x) => return Err(format!("unknown experiment {x}").into()),
            }
            *bmd.model_mut().ok_or("no model")? = model;
            mf.sections[0] = bmd.to_bytes()?;
            println!(
                "material {:?} ({w} x {h} texels), model {} bytes (was {})",
                like.materials[material].name,
                mf.sections[0].len(),
                f.len()
            );
            write_out(&args[4], &mf.to_bytes())?;
        }
        Some("terrain") if args.len() == 4 => {
            // A demo of generated terrain: the block as a flat plaza with a grass hill (2 tiles
            // high) north-east of the player's start (tile 15, 26) and a path left of it.
            let (_, f) = map_file(&args[2])?;
            let mut mf = MapFile::parse(&f)?;
            let mut bmd = Bmd::parse(&mf.sections[0])?;
            let like = bmd.model().ok_or("no model")?.clone();
            let pick = |name: &str| {
                like.materials.iter().position(|m| m.name.text() == name).ok_or(format!("no material {name}"))
            };
            let mats = [pick("C12_tile")?, pick("grass01ax")?, pick("out65_zimen1")?];
            let sizes: Vec<(i32, i32)> =
                mats.iter().map(|&i| nsbmdw::build::material_size(&like.materials[i])).collect();
            let mut heights = vec![0i32; 33 * 33];
            for z in 0..33 {
                for x in 0..33 {
                    let (dx, dz) = (x as f32 - 21.0, z as f32 - 21.0);
                    let r2 = (dx * dx + dz * dz) / 30.0;
                    // whole sixteenths of a tile, so neighbouring quads share exact corners
                    heights[z * 33 + x] =
                        ((2.0 * (-r2).exp() * 16.0).round() as i32) * (nsbmdw::build::TILE / 16);
                }
            }
            let mut kinds = vec![0u8; 32 * 32];
            for z in 0..32 {
                for x in 0..32 {
                    let (dx, dz) = (x as f32 + 0.5 - 21.0, z as f32 + 0.5 - 21.0);
                    kinds[z * 32 + x] = if x == 12 || x == 13 {
                        2
                    } else if dx * dx + dz * dz < 40.0 {
                        1
                    } else {
                        0
                    };
                }
            }
            let parts: Vec<(usize, DisplayList)> = nsbmdw::build::terrain(&heights, &kinds, &sizes)?
                .into_iter()
                .map(|(k, dl)| (mats[k as usize], dl))
                .collect();
            *bmd.model_mut().ok_or("no model")? = nsbmdw::build::model_from_parts(&like, &parts)?;
            mf.sections[0] = bmd.to_bytes()?;
            let i = &bmd.model().ok_or("no model")?.info;
            println!("terrain: {} shapes, {} quads, box {:?}", i.shapes, i.quads, i.bbox);
            write_out(&args[3], &mf.to_bytes())?;
        }
        _ => {
            return Err(
                "usage: nsbmdw dump <map> | raise <map> <tiles> <out> | grid <map> <material> <out>".into()
            )
        }
    }
    Ok(())
}
