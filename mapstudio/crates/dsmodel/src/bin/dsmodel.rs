//! `dsmodel`: check, convert and preview models for the DS (our own art only).
//!
//! ```text
//! dsmodel check   <model> [options]                 the report: size, polygons, textures, warnings
//! dsmodel convert <model> <out.nsbmd> [options]     write the NSBMD (MDL0 + TEX0)
//!                 [--nsbtx <out.nsbtx>]              …and the textures alone (MDL0-only NSBMD then)
//! dsmodel preview <model> <out.png> [options]       source | converted, side by side
//! dsmodel bake    <spec.json>                       models into block models + texture sets (build step)
//!                 [--size N] [--yaw D] [--pitch D] [--top]
//!
//! options: --scale S        world units per source unit (Blockbench 1, glTF / OBJ 16)
//!          --light baked|normals
//!          --colors 4|16|256  most palette colours the automatic format picks
//!          --format auto|4|16|256|a3i5|a5i3|direct
//!          --no-strips
//! ```
//!
//! `<model>` = `.gltf`, `.glb`, `.obj` or `.bbmodel`. Exit code 1 when the report has errors
//! (check) or the conversion failed; 2 for bad arguments.

use dsmodel::convert::{self, Light, Options};
use dsmodel::texture::Format;
use mapmodel::render::View;
use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("dsmodel: {e}");
            std::process::exit(1);
        }
    }
}

const USAGE: &str = "usage: dsmodel check|convert|preview <model> [out] [options] | dsmodel bake <spec.json> (see the source's header)";

/// Command-line flags after the positional arguments.
struct Flags {
    opts: Options,
    nsbtx: Option<String>,
    size: u32,
    view: View,
}

fn parse_flags(rest: &[String], name: &str) -> Result<Flags, String> {
    let mut f = Flags {
        opts: Options { name: name.into(), ..Default::default() },
        nsbtx: None,
        size: 320,
        view: dsmodel::preview::DEFAULT_VIEW,
    };
    let (mut yaw, mut pitch, mut top) = (35.0f32, 25.0f32, false);
    let mut it = rest.iter();
    // Rust note: `while let` loops as long as the pattern matches (here: there's another arg).
    while let Some(a) = it.next() {
        let mut val = || it.next().cloned().ok_or(format!("{a} needs a value"));
        match a.as_str() {
            "--scale" => f.opts.scale = Some(val()?.parse().map_err(|_| "--scale wants a number")?),
            "--light" => {
                f.opts.light = match val()?.as_str() {
                    "baked" => Light::Baked,
                    "normals" => Light::Normals,
                    v => return Err(format!("--light {v}: baked or normals")),
                }
            }
            "--colors" => {
                f.opts.tex.max_colors = val()?.parse().map_err(|_| "--colors wants 4, 16 or 256")?;
            }
            "--format" => {
                let v = val()?;
                f.opts.tex.format = Format::parse(&v)
                    .ok_or(format!("--format {v}: auto, 4, 16, 256, a3i5, a5i3 or direct"))?;
            }
            "--no-strips" => f.opts.strips = false,
            "--nsbtx" => f.nsbtx = Some(val()?),
            "--size" => f.size = val()?.parse().map_err(|_| "--size wants a number")?,
            "--yaw" => yaw = val()?.parse().map_err(|_| "--yaw wants degrees")?,
            "--pitch" => pitch = val()?.parse().map_err(|_| "--pitch wants degrees")?,
            "--top" => top = true,
            other => return Err(format!("unknown option {other}")),
        }
    }
    f.view = if top { View::TopDown } else { View::Angled { yaw, pitch } };
    Ok(f)
}

fn run(args: &[String]) -> Result<i32, Box<dyn std::error::Error>> {
    let (Some(cmd), Some(input)) = (args.first(), args.get(1)) else {
        eprintln!("{USAGE}");
        return Ok(2);
    };
    if cmd == "bake" {
        let spec = dsmodel::bake::Spec::read(Path::new(input))?;
        let report = dsmodel::bake::run(&spec)?;
        for w in report["warnings"].as_array().into_iter().flatten() {
            println!("warning: {}", w.as_str().unwrap_or(""));
        }
        return Ok(0);
    }
    let needs_out = matches!(cmd.as_str(), "convert" | "preview");
    let out = if needs_out { args.get(2) } else { None };
    if needs_out && out.is_none() {
        eprintln!("{USAGE}");
        return Ok(2);
    }
    let rest = &args[if needs_out { 3 } else { 2 }..];
    let stem = Path::new(input).file_stem().and_then(|s| s.to_str()).unwrap_or("model");
    let flags = match parse_flags(rest, stem) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("dsmodel: {e}\n{USAGE}");
            return Ok(2);
        }
    };
    let scene = dsmodel::load(Path::new(input))?;
    let ds = convert::convert(&scene, &flags.opts);
    print!("{input}\n{}", ds.report);
    match cmd.as_str() {
        "check" => Ok(if ds.report.errors() > 0 { 1 } else { 0 }),
        "convert" => {
            let out = out.expect("checked above");
            let with_tex = flags.nsbtx.is_none();
            let bytes = dsmodel::nsbmd::write(&ds, with_tex)?;
            // Check it reads back before writing anything.
            let back = nsbmdw::model::Bmd::parse(&bytes)?;
            if back.to_bytes()? != bytes {
                return Err("the written NSBMD doesn't read back the same".into());
            }
            std::fs::write(out, &bytes)?;
            println!("wrote {out} ({} bytes)", bytes.len());
            if let Some(path) = &flags.nsbtx {
                if let Some(t) = dsmodel::nsbmd::write_nsbtx(&ds)? {
                    std::fs::write(path, &t)?;
                    println!("wrote {path} ({} bytes)", t.len());
                }
            }
            Ok(if ds.report.errors() > 0 { 1 } else { 0 })
        }
        "preview" => {
            let out = out.expect("checked above");
            let img = dsmodel::preview::side_by_side(&scene, ds.report.scale, &ds, flags.size, flags.view)?;
            img.save_png(Path::new(out))?;
            println!("wrote {out} (source left, converted right)");
            Ok(0)
        }
        _ => {
            eprintln!("{USAGE}");
            Ok(2)
        }
    }
}
