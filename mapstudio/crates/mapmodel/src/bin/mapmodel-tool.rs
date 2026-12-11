//! `mapmodel-tool`: look at Black 2's map models from your own ROM (debugging aid).
//!
//! ```text
//! mapmodel-tool info   <map file id> [--texset N]
//! mapmodel-tool render <map file id> [--texset N] [--grid] [--no-cull] [--size PX] -o build/x.png
//! mapmodel-tool obj    <map file id> [--texset N] -o build/x.obj
//! mapmodel-tool dump   <map file id> [--texset N] -o build/dir   (raw .nsbmd / .nsbtx, for apicula)
//! mapmodel-tool check
//! mapmodel-tool texset <set id> [--grep TEXT] [-o build/x.png]   the set's textures (a sheet with -o)
//! ```
//!
//! Map file ids are entries of `a/0/0/8`; texture sets are entries of `a/0/1/4` (without
//! `--texset`, the set of a zone using that map file under which the most textures resolve). The ROM is
//! `$DUOTONE_ROM` or the one in `rom/`. **Write outputs only under `build/`** (git-ignored):
//! they're made from the ROM and must never be committed.

use mapmodel::render::{render, save_png, Options, View};
use mapmodel::{load_map_model_report, mapfile, Model, Texture};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// Rust note: `Box<dyn std::error::Error>` holds any kind of error, so `?` works on all of
/// them in `main`'s helpers (ndsfs's, ours, io's).
type AnyResult<T> = Result<T, Box<dyn std::error::Error>>;

/// What `load_map_model_report` gives back.
type Loaded = mapmodel::Result<(Model, Vec<Texture>, mapmodel::Resolution)>;

/// The command line, split into the command, its positional arguments and its `--options`.
struct Args {
    cmd: String,
    pos: Vec<String>,
    texset: Option<u16>,
    out: Option<PathBuf>,
    grid: bool,
    cull: bool,
    size: u32,
}

fn parse_args() -> AnyResult<Args> {
    let mut it = std::env::args().skip(1);
    let cmd = it.next().unwrap_or_default();
    let mut a = Args { cmd, pos: Vec::new(), texset: None, out: None, grid: false, cull: true, size: 512 };
    // Rust note: `while let Some(x) = it.next()` loops until the iterator runs out.
    while let Some(s) = it.next() {
        match s.as_str() {
            "--texset" => a.texset = Some(it.next().ok_or("--texset needs a number")?.parse()?),
            "-o" => a.out = Some(it.next().ok_or("-o needs a path")?.into()),
            "--size" => a.size = it.next().ok_or("--size needs a number")?.parse()?,
            "--grid" => a.grid = true,
            "--no-cull" => a.cull = false,
            _ => a.pos.push(s),
        }
    }
    Ok(a)
}

fn usage() -> ExitCode {
    eprintln!(
        "usage:\n  mapmodel-tool info <map id> [--texset N]\n  mapmodel-tool render <map id> [--texset N] [--grid] [--no-cull] [--size PX] -o build/x.png\n  mapmodel-tool obj <map id> [--texset N] -o build/x.obj\n  mapmodel-tool dump <map id> [--texset N] -o build/dir\n  mapmodel-tool check\n  mapmodel-tool texset <set id> [--grep TEXT] [-o build/sheet.png]"
    );
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            return usage();
        }
    };
    let result = match args.cmd.as_str() {
        "info" | "render" | "obj" | "dump" if !args.pos.is_empty() => one_map(&args),
        "check" => check(),
        "texset" if !args.pos.is_empty() => texset(&args),
        _ => return usage(),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `texset N [--grep TEXT] [-o build/x.png]`: the names and sizes of texture set N's textures
/// (`a/0/1/4`), and with `-o` a sheet of them (each scaled ×2 on a grey cell, in list order).
fn texset(args: &Args) -> AnyResult<()> {
    let rom = open_rom()?;
    let id: usize = args.pos[0].parse()?;
    let sets = rom.narc("a/0/1/4")?;
    let set = sets.files.get(id).ok_or_else(|| format!("no texture set {id}"))?;
    let grep = args.pos.iter().position(|p| p == "--grep").and_then(|i| args.pos.get(i + 1));
    let texs: Vec<Texture> = mapmodel::parse_textures(set)?
        .into_iter()
        .filter(|t| grep.is_none_or(|g| t.name.contains(g.as_str())))
        .collect();
    for (i, t) in texs.iter().enumerate() {
        println!("{i:3} {:16} {}x{} fmt {}", t.name, t.width, t.height, t.format);
    }
    if let Some(out) = &args.out {
        check_out(out)?;
        // cells of 136 px (a 64-texel texture at ×2 plus a margin), 8 across
        let (cell, cols) = (136u32, 8u32);
        let rows = (texs.len() as u32).div_ceil(cols).max(1);
        let mut img = mapmodel::render::Image::new(cell * cols, cell * rows, [60, 60, 60, 255]);
        for (i, t) in texs.iter().enumerate() {
            let (cx, cy) = ((i as u32 % cols) * cell + 4, (i as u32 / cols) * cell + 4);
            let k = (128 / t.width.max(t.height)).clamp(1, 2);
            for y in 0..(t.height * k).min(128) {
                for x in 0..(t.width * k).min(128) {
                    let s = (((y / k) * t.width + x / k) * 4) as usize;
                    if t.rgba[s + 3] == 0 {
                        continue;
                    }
                    let d = (((cy + y) * img.width + cx + x) * 4) as usize;
                    img.rgba[d..d + 4].copy_from_slice(&t.rgba[s..s + 4]);
                }
            }
        }
        img.save_png(out)?;
        println!("wrote {}", out.display());
    }
    Ok(())
}

fn open_rom() -> AnyResult<ndsfs::Rom> {
    let path =
        ndsfs::default_rom_path().ok_or("no ROM found (put your Black 2 in rom/ or set DUOTONE_ROM)")?;
    Ok(ndsfs::Rom::open(&path)?)
}

/// Refuses an output path outside a `build` folder, so ROM-made files never land in git.
fn check_out(p: &Path) -> AnyResult<()> {
    let abs = std::path::absolute(p)?;
    if !abs.components().any(|c| c.as_os_str() == "build") {
        return Err(format!(
            "{} isn't inside a build/ folder (outputs come from the ROM and stay out of git)",
            p.display()
        )
        .into());
    }
    if let Some(dir) = abs.parent() {
        std::fs::create_dir_all(dir)?;
    }
    Ok(())
}

fn one_map(args: &Args) -> AnyResult<()> {
    let rom = open_rom()?;
    let id: u32 = args.pos[0].parse()?;
    let maps = rom.narc("a/0/0/8")?;
    let map = maps
        .files
        .get(id as usize)
        .ok_or_else(|| format!("no map file {id} (there are {})", maps.files.len()))?;
    let nsbmd = mapfile::find_nsbmd(map)?;
    let texset = match args.texset {
        Some(t) => Some(t),
        None => mapfile::best_texture_set(&rom, id, nsbmd)?.map(|(t, _)| t),
    };
    let sets = rom.narc("a/0/1/4")?;
    let set = texset.and_then(|t| sets.files.get(t as usize)).map(std::vec::Vec::as_slice);
    let (model, textures, report) = load_map_model_report(nsbmd, set)?;

    match args.cmd.as_str() {
        "info" => info(id, texset, &model, &textures, &report),
        "render" => {
            let out = args.out.clone().ok_or("render needs -o build/<name>.png")?;
            check_out(&out)?;
            let opts = Options { grid: args.grid, cull: args.cull, ..Default::default() };
            let top = render(&model, &textures, View::TopDown, args.size, args.size, opts);
            let angled = render(
                &model,
                &textures,
                View::Angled { yaw: 30.0, pitch: 40.0 },
                args.size,
                args.size,
                Options { grid: false, ..opts },
            );
            top.beside(&angled).save_png(&out)?;
            println!("wrote {} (left: top-down, right: angled)", out.display());
        }
        "obj" => {
            let out = args.out.clone().ok_or("obj needs -o build/<name>.obj")?;
            check_out(&out)?;
            write_obj(&out, &model, &textures)?;
            println!("wrote {} (+ .mtl and textures)", out.display());
        }
        _ => {
            let out = args.out.clone().ok_or("dump needs -o build/<dir>")?;
            check_out(&out.join("x"))?;
            std::fs::write(out.join(format!("map{id}.nsbmd")), nsbmd)?;
            if let (Some(t), Some(s)) = (texset, set) {
                std::fs::write(out.join(format!("texset{t}.nsbtx")), s)?;
            }
            println!("wrote the raw files into {}", out.display());
        }
    }
    Ok(())
}

fn info(id: u32, texset: Option<u16>, model: &Model, textures: &[Texture], report: &mapmodel::Resolution) {
    let (lo, hi) = model.bounds();
    println!("map file {id}: model {:?}, texture set {:?}", model.name, texset);
    println!(
        "  {} bones, {} materials, {} meshes, {} triangles, up scale {}",
        model.bones.len(),
        model.materials.len(),
        model.meshes.len(),
        model.triangle_count(),
        model.up_scale
    );
    println!(
        "  bounds x {:.1}..{:.1}  y {:.1}..{:.1}  z {:.1}..{:.1} (a tile = 16)",
        lo[0], hi[0], lo[1], hi[1], lo[2], hi[2]
    );
    for (i, m) in model.materials.iter().enumerate() {
        let tex = m.texture.map(|t| &textures[t]);
        println!(
            "  material {i:2} {:16} tex {:16} pal {:16} {} alpha {:.2} cull {:?}{}{}",
            m.name,
            m.texture_name.as_deref().unwrap_or("-"),
            m.palette_name.as_deref().unwrap_or("-"),
            tex.map_or_else(|| "(none)".into(), |t| format!("{}x{} fmt {}", t.width, t.height, t.format)),
            m.alpha,
            m.cull,
            if m.repeat_s || m.repeat_t {
                format!(" repeat {}{}", m.repeat_s as u8, m.repeat_t as u8)
            } else {
                String::new()
            },
            if m.texture_matrix_unsupported { " [texture rotation ignored]" } else { "" },
        );
    }
    println!("  {} materials' textures resolved, {} missing", report.resolved.len(), report.missing.len());
    for (m, t, why) in &report.missing {
        println!("  missing: material {m} texture {t}: {why}");
    }
}

/// Writes a Wavefront OBJ (+ MTL + one PNG per texture) next to `out`. OBJ texture coordinates
/// count v upward, so v is written as 1 − v.
fn write_obj(out: &Path, model: &Model, textures: &[Texture]) -> AnyResult<()> {
    use std::fmt::Write as _;
    let stem = out.file_stem().and_then(|s| s.to_str()).unwrap_or("model").to_string();
    let dir = out.parent().unwrap_or(Path::new("."));
    let mut obj = format!("mtllib {stem}.mtl\n");
    let mut mtl = String::new();
    for (i, t) in textures.iter().enumerate() {
        save_png(&dir.join(format!("{stem}_{i}_{}.png", t.name)), t.width, t.height, &t.rgba)?;
    }
    for (i, m) in model.materials.iter().enumerate() {
        writeln!(mtl, "newmtl m{i}_{}\nKd 1 1 1\nd {}", m.name, m.alpha)?;
        if let Some(t) = m.texture {
            writeln!(mtl, "map_Kd {stem}_{t}_{}.png", textures[t].name)?;
        }
    }
    let mut base = 1;
    for (k, mesh) in model.meshes.iter().enumerate() {
        let mat = &model.materials[mesh.material];
        writeln!(obj, "o mesh{k}\nusemtl m{}_{}", mesh.material, mat.name)?;
        for (p, c) in mesh.positions.iter().zip(&mesh.colors) {
            writeln!(obj, "v {} {} {} {} {} {}", p[0], p[1], p[2], c[0], c[1], c[2])?;
        }
        for uv in &mesh.uvs {
            writeln!(obj, "vt {} {}", uv[0], 1.0 - uv[1])?;
        }
        for n in &mesh.normals {
            writeln!(obj, "vn {} {} {}", n[0], n[1], n[2])?;
        }
        for t in mesh.indices.as_chunks::<3>().0 {
            let [a, b, c] = [t[0] + base, t[1] + base, t[2] + base];
            writeln!(obj, "f {a}/{a}/{a} {b}/{b}/{b} {c}/{c}/{c}")?;
        }
        base += mesh.positions.len() as u32;
    }
    std::fs::write(out, obj)?;
    std::fs::write(dir.join(format!("{stem}.mtl")), mtl)?;
    Ok(())
}

/// Parses every map model in `a/0/0/8` (with its texture set) and every texture set in
/// `a/0/1/4`, printing each failure and a summary.
fn check() -> AnyResult<()> {
    let rom = open_rom()?;
    let maps = rom.narc("a/0/0/8")?;
    let sets = rom.narc("a/0/1/4")?;
    let (mut ok, mut failed, mut no_model, mut missing, mut unused) = (0, 0, 0, 0, 0);
    let mut tris = 0usize;
    // Which texture set each map uses: the matrix scan is slow per map, so do it once.
    let guess = texset_table(&rom, maps.files.len())?;
    for (id, map) in maps.files.iter().enumerate() {
        let Ok(nsbmd) = mapfile::find_nsbmd(map) else {
            no_model += 1;
            continue;
        };
        // Try each candidate set until every texture resolves; keep the best.
        let mut result: Option<(Option<u16>, Loaded)> = None;
        for t in &guess[id] {
            let r = load_map_model_report(nsbmd, sets.files.get(*t as usize).map(std::vec::Vec::as_slice));
            let done = matches!(&r, Ok((_, _, rep)) if rep.missing.is_empty());
            let better = match (&result, &r) {
                (None, _) => true,
                (Some((_, Ok((_, _, a)))), Ok((_, _, b))) => b.missing.len() < a.missing.len(),
                _ => false,
            };
            if better {
                result = Some((Some(*t), r));
            }
            if done {
                break;
            }
        }
        let (used, result) = result.unwrap_or_else(|| (None, load_map_model_report(nsbmd, None)));
        match result {
            Ok((model, _, report)) => {
                ok += 1;
                tris += model.triangle_count();
                if !report.missing.is_empty() && used.is_some() {
                    missing += 1;
                    println!(
                        "map {id}: {} textures missing (best texture set {:?}), e.g. {:?}",
                        report.missing.len(),
                        used,
                        report.missing[0]
                    );
                }
                if used.is_none() {
                    unused += 1;
                }
            }
            Err(e) => {
                failed += 1;
                println!("map {id}: {e}");
            }
        }
    }
    println!(
        "map models: {ok} read ({tris} triangles), {failed} failed, {no_model} without a BMD0, {missing} with unresolved textures, {unused} used by no zone (textures not checked)"
    );
    let (mut sok, mut sfail, mut ntex) = (0, 0, 0);
    for (i, s) in sets.files.iter().enumerate() {
        match mapmodel::parse_textures(s) {
            Ok(t) => {
                sok += 1;
                ntex += t.len();
            }
            Err(e) => {
                sfail += 1;
                println!("texture set {i}: {e}");
            }
        }
    }
    println!("texture sets: {sok} read ({ntex} textures), {sfail} failed");
    Ok(())
}

/// For each map file, the candidate texture sets (as `mapfile::texture_set_candidates`, done for
/// all maps at once: the block's own zone's set first, then every zone using the matrix).
fn texset_table(rom: &ndsfs::Rom, n_maps: usize) -> AnyResult<Vec<Vec<u16>>> {
    let zones = rom.narc("a/0/1/2")?.files.swap_remove(0);
    let matrices = rom.narc("a/0/0/9")?;
    let n_zones = zones.len() / 48;
    let field = |z: usize, f: usize| ndsfs::u16_at(&zones, z * 48 + 2 * f);
    let mut out = vec![Vec::new(); n_maps];
    for zone in 0..n_zones {
        let Some(mx) = matrices.files.get(field(zone, 2)? as usize) else { continue };
        let flag = ndsfs::u32_at(mx, 0)?;
        let (w, h) = (ndsfs::u16_at(mx, 4)? as usize, ndsfs::u16_at(mx, 6)? as usize);
        for b in 0..w * h {
            let m = ndsfs::u32_at(mx, 8 + 4 * b)? as usize;
            if m >= n_maps {
                continue;
            }
            if flag == 1 {
                let z = ndsfs::u32_at(mx, 8 + 4 * (w * h + b))? as usize;
                if z < n_zones {
                    let set = field(z, 1)?;
                    if !out[m].contains(&set) {
                        out[m].insert(0, set);
                    }
                }
            }
            let set = field(zone, 1)?;
            if !out[m].contains(&set) {
                out[m].push(set);
            }
        }
    }
    Ok(out)
}
