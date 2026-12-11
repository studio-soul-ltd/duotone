//! Grass mock-ups (2026-12-03, branch work/grass; never shipped): one map block drawn by the
//! software renderer from a game-like camera, optionally with its ground texture swapped for a
//! block-sized picture (1 texel = 1 world unit, the block's NW corner at (0, 0)), so a direction
//! for the ground can be seen before it's built for real.
//!
//! ```text
//! grassshot MAP.bin|rom:N TEXSET.bin|rom:N OUT.png --look ex,ey,ez,tx,ty,tz,fov [--size WxH]
//!           [--ground block.rgba] [--ground-mat grass01ax]
//! ```
//! `rom:N` reads a/0/0/8 #N (map) or a/0/1/4 #N (texture set) from `$DUOTONE_ROM` / rom/.
//! Outputs are pictures of the game: keep them in build/.

use mapmodel::render::{render, Options, View};
use mapmodel::{load_map_model, mapfile, Texture};

fn read(spec: &str, narc: &str) -> Vec<u8> {
    if let Some(n) = spec.strip_prefix("rom:") {
        let path = ndsfs::default_rom_path().expect("no ROM");
        let rom = ndsfs::Rom::open(&path).expect("ROM");
        let files = rom.narc(narc).expect("narc");
        files.files[n.parse::<usize>().unwrap()].clone()
    } else {
        std::fs::read(spec).expect(spec)
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let set = read(&a[2], "a/0/1/4");
    let out = &a[3];
    let mut look = [0.0f32; 7];
    let (mut w, mut h) = (960u32, 720u32);
    let mut ground: Option<String> = None;
    let mut ground_mat = "grass01ax".to_string();
    let mut ground_origin = 0.0f32;
    let mut i = 4;
    while i < a.len() {
        match a[i].as_str() {
            "--look" => {
                for (k, v) in a[i + 1].split(',').enumerate() {
                    look[k] = v.parse().unwrap();
                }
                i += 1;
            }
            "--size" => {
                let (x, y) = a[i + 1].split_once('x').unwrap();
                w = x.parse().unwrap();
                h = y.parse().unwrap();
                i += 1;
            }
            "--ground" => {
                ground = Some(a[i + 1].clone());
                i += 1;
            }
            "--ground-origin" => {
                ground_origin = a[i + 1].parse().unwrap();
                i += 1;
            }
            "--ground-mat" => {
                ground_mat = a[i + 1].clone();
                i += 1;
            }
            _ => panic!("unknown {}", a[i]),
        }
        i += 1;
    }
    // MAP may be a list "file@dx,dz;file@dx,dz" (blocks laid side by side, world units)
    let mut model: Option<mapmodel::Model> = None;
    let mut textures: Vec<Texture> = Vec::new();
    for part in a[1].split(';') {
        let (spec, off) = match part.split_once('@') {
            Some((s, o)) => {
                let (x, z) = o.split_once(',').unwrap();
                (s, [x.parse::<f32>().unwrap(), z.parse::<f32>().unwrap()])
            }
            None => (part, [0.0, 0.0]),
        };
        let map = read(spec, "a/0/0/8");
        let nsbmd = mapfile::find_nsbmd(&map).expect("model");
        let (mut m, t) = load_map_model(nsbmd, Some(&set)).expect("load");
        let (mo, to) = match &model {
            Some(b) => (b.materials.len(), textures.len()),
            None => (0, 0),
        };
        for mat in m.materials.iter_mut() {
            if let Some(x) = mat.texture.as_mut() {
                *x += to;
            }
        }
        for mesh in m.meshes.iter_mut() {
            mesh.material += mo;
            for p in mesh.positions.iter_mut() {
                p[0] += off[0];
                p[2] += off[1];
            }
        }
        textures.extend(t);
        match model.as_mut() {
            Some(b) => {
                b.materials.extend(m.materials);
                b.meshes.extend(m.meshes);
            }
            None => model = Some(m),
        }
    }
    let mut model = model.unwrap();
    if let Some(g) = ground {
        let rgba = std::fs::read(&g).expect("ground");
        let side = ((rgba.len() / 4) as f64).sqrt() as u32;
        textures.push(Texture {
            name: "mock_ground".into(),
            palette_name: None,
            width: side,
            height: side,
            format: 7,
            rgba,
        });
        let t = textures.len() - 1;
        let mut hit = 0;
        for m in model.materials.iter_mut() {
            if m.texture_name.as_deref() == Some(ground_mat.as_str()) {
                m.texture = Some(t);
                hit += 1;
            }
        }
        // the picture covers the laid-out blocks: its NW corner at (-256 - origin), see --ground-origin
        let half = 256.0 + ground_origin;
        for mesh in model.meshes.iter_mut() {
            if model.materials[mesh.material].texture != Some(t) {
                continue;
            }
            for (p, uv) in mesh.positions.iter().zip(mesh.uvs.iter_mut()) {
                *uv = [(p[0] + half) / side as f32, (p[2] + half) / side as f32];
            }
        }
        eprintln!("ground swapped on {hit} material(s)");
    }
    let view =
        View::Look { eye: [look[0], look[1], look[2]], target: [look[3], look[4], look[5]], fov: look[6] };
    let img = render(&model, &textures, view, w, h, Options::default());
    img.save_png(std::path::Path::new(out)).expect("png");
}
