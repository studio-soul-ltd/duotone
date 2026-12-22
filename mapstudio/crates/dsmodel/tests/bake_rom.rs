//! Baking the pillar fixture into a real block (Floccesy Ranch, map file 618, texture set 214)
//! from the user's ROM, written only to a temporary folder (skipped without a ROM): every map
//! single-node map model's render commands take extra shapes, the merged block reads back, every material
//! (the game's and ours) finds its texture in the appended set, and the old set's bytes stay.

use dsmodel::bake::{run, Spec};
use nsbmdw::build::map_sbc_middle;
use std::path::Path;

#[test]
fn map_models_take_extra_shapes() {
    let Some(path) = ndsfs::default_rom_path() else { return eprintln!("no ROM: skipped") };
    let rom = ndsfs::Rom::open(&path).unwrap();
    let maps = rom.narc("a/0/0/8").unwrap();
    let mut odd = 0;
    for (i, f) in maps.files.iter().enumerate() {
        let mf = mapfmt::MapFile::parse(f).unwrap();
        let bmd = nsbmdw::model::Bmd::parse(&mf.model).unwrap();
        let sbc = &bmd.model().unwrap().sbc;
        if map_sbc_middle(sbc).is_none() {
            if odd < 5 {
                eprintln!("{i}: {:02x?}", &sbc[..sbc.len().min(40)]);
            }
            odd += 1;
        }
    }
    eprintln!("{} map models, {odd} with several nodes (props can't be baked into those)", maps.files.len());
    assert!(odd < 20, "{odd}");
}

#[test]
fn pillar_baked_into_the_ranch() {
    let Some(path) = ndsfs::default_rom_path() else { return eprintln!("no ROM: skipped") };
    let rom = ndsfs::Rom::open(&path).unwrap();
    let dir = std::env::temp_dir().join(format!("dsmodel-bake-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let block = rom.narc("a/0/0/8").unwrap().files[618].clone();
    let set = rom.narc("a/0/1/4").unwrap().files[214].clone();
    std::fs::write(dir.join("block.bin"), &block).unwrap();
    std::fs::write(dir.join("set.bin"), &set).unwrap();
    // the texture palette: another set's first texture as "tx_path", 16 × 16
    let other = rom.narc("a/0/1/4").unwrap().files[12].clone();
    let other_name = nsbmdw::tex0w::Btx0::parse(&other).unwrap().tex0.texture_names()[0].clone();
    std::fs::write(dir.join("other.bin"), &other).unwrap();
    let pillar = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/pillar.bbmodel");
    let spec = serde_json::json!({
        "texture_sets": [{"in": "set.bin", "out": "set_out.bin"}],
        "extra_textures": [{"name": "tx_path", "width": 16, "height": 16, "set": "other.bin", "texture": other_name}],
        "models": {"stone_pillar": {"file": pillar, "colors": 16, "footprint": [1, 1]}},
        "blocks": [{"in": "block.bin", "out": "block_out.bin",
                    "props": [{"model": "stone_pillar", "tx": 10, "tz": 20, "turn": 90, "y": 0.0},
                              {"model": "stone_pillar", "tx": 12, "tz": 20}]}],
        "report": "report.json"});
    std::fs::write(dir.join("spec.json"), spec.to_string()).unwrap();
    let report = run(&Spec::read(&dir.join("spec.json")).unwrap()).unwrap();
    let out_block = std::fs::read(dir.join("block_out.bin")).unwrap();
    let out_set = std::fs::read(dir.join("set_out.bin")).unwrap();

    // the old set's bytes are all still there, in the same blocks
    let (a, b) = (nsbmdw::tex0w::Btx0::parse(&set).unwrap(), nsbmdw::tex0w::Btx0::parse(&out_set).unwrap());
    assert_eq!(&b.tex0.texels[..a.tex0.texels.len()], &a.tex0.texels[..]);
    assert_eq!(&b.tex0.palette_block[..a.tex0.palette_block.len()], &a.tex0.palette_block[..]);
    assert!(b.tex0.texture_names().iter().any(|n| n.starts_with("dt0_")));
    let tx = mapmodel::parse_textures(&out_set)
        .unwrap()
        .into_iter()
        .find(|t| t.name == "tx_path")
        .expect("tx_path");
    assert_eq!((tx.width, tx.height), (16, 16));

    // the block: two pillars' shapes more, materials shared, every texture found
    let mf = mapfmt::MapFile::parse(&out_block).unwrap();
    let old = mapfmt::MapFile::parse(&block).unwrap();
    let (m0, _) = mapmodel::load_map_model(&old.model, Some(&set)).unwrap();
    let (m1, _, res) = mapmodel::load_map_model_report(&mf.model, Some(&out_set)).unwrap();
    assert!(res.missing.is_empty(), "{:?}", res.missing);
    assert!(m1.triangle_count() > m0.triangle_count());
    let bmd = nsbmdw::model::Bmd::parse(&mf.model).unwrap();
    assert_eq!(bmd.to_bytes().unwrap(), mf.model);
    let mdl = bmd.model().unwrap();
    let ours = mdl.materials.iter().filter(|m| m.name.text().starts_with("dt0_")).count();
    assert_eq!(ours, 1, "the second pillar reuses the first one's material");
    // footprints blocked, nothing else in the tiles changed
    assert!(mf.permissions.get(10, 20).unwrap().blocked() && mf.permissions.get(12, 20).unwrap().blocked());
    let changed = old.permissions.tiles.iter().zip(&mf.permissions.tiles).filter(|(a, b)| a != b).count();
    assert!(changed <= 2);
    assert_eq!(report["blocks"][0]["props"].as_array().unwrap().len(), 2);
    std::fs::remove_dir_all(&dir).ok();
}
