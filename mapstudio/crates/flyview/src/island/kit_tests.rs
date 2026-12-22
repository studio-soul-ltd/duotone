//! The kit's tests (moved out of kit.rs: review S4).

use super::*;
use crate::model::Material;

#[test]
fn the_built_in_file_reads_and_names_every_fixed_thing() {
    let f = KitFile::parse(KIT_JSON).unwrap();
    for k in ["house", "well", "farm", "bench", "machine"] {
        assert!(f.buildings.contains_key(k), "{k}");
    }
    for o in Obstacle::ALL {
        assert!(f.obstacles.contains_key(o.key()), "{}", o.key());
    }
    // an obstacle left out is refused
    let without_stump = KIT_JSON.replace("\"stump\": {", "\"log\": {");
    assert!(KitFile::parse(&without_stump).unwrap_err().contains("stump"));
    // and every machine of the rules' catalog has a part (one left out is refused)
    let catalog = duo_pocket::catalog::Catalog::stand_in();
    let keys = || catalog.machines.iter().map(|d| d.key.as_str()).collect::<Vec<_>>();
    assert_eq!(f.check_machines(keys()), Ok(()));
    let without_sawmill = KitFile::parse(&KIT_JSON.replace("\"sawmill\": {", "\"mill\": {")).unwrap();
    assert!(without_sawmill.check_machines(keys()).unwrap_err().contains("sawmill"));
    for k in ["fence", "lamp", "flowers", "path"] {
        assert!(f.decorations.contains_key(k), "{k}");
    }
    // a missing fixed thing or an unknown field is refused
    let without_house = KIT_JSON.replace("\"house\"", "\"hut\"");
    assert!(KitFile::parse(&without_house).is_err());
    let odd = KIT_JSON.replacen("\"ground\"", "\"colour\": 1, \"ground\"", 1);
    assert!(KitFile::parse(&odd).is_err());
}

/// Every "from": "model" line names a model that is built in and reads, moving (review M1: a
/// broken or misnamed one must fail here, not turn into a grey box), and every game picture it
/// names is one of the model's own pictures.
#[test]
fn every_model_line_reads_and_moves() {
    let f = KitFile::parse(KIT_JSON).unwrap();
    let lines = f.buildings.iter().chain(&f.decorations).chain(&f.obstacles).chain(&f.machines);
    let mut models = 0;
    for (name, p) in lines {
        let PartFile::Model { file, scale, turn, tint, pictures } = p else { continue };
        models += 1;
        let part = model_part(name, file, *scale, *turn, tint, &BTreeMap::new()).unwrap();
        assert!(part.motion.is_some(), "{name}: no animation");
        assert!(!part.stand_in, "{name}");
        for slot in pictures.keys() {
            assert!(part.model.textures.iter().any(|t| &t.name == slot), "{name}: no picture {slot:?}");
        }
    }
    assert_eq!(models, 5, "sawmill, stonecutter, ore_vein, clay_pit, kiln");
    // and the kit without a ROM has them (it panics on one that doesn't read)
    let k = Kit::stand_ins();
    for m in ["sawmill", "stonecutter", "ore_vein", "clay_pit", "kiln"] {
        assert!(k.machine(m).unwrap().motion.is_some(), "{m}");
    }
    // a misnamed file is an error, not a box
    assert!(model_part("x", "sawmil.bbmodel", 1.0, 0.0, &BTreeMap::new(), &BTreeMap::new()).is_err());
}

/// A name twice in one list (two branches each adding a `"kiln"` line merge cleanly) is
/// refused, not settled by whichever comes last; in every keyed list of the kit.
#[test]
fn a_name_twice_is_refused() {
    let twice = |list: &str, line: &str| {
        let at = KIT_JSON.find(&format!("\"{list}\": {{")).unwrap() + list.len() + 5;
        let json = format!("{}{line}, {}", &KIT_JSON[..at], &KIT_JSON[at..]);
        KitFile::parse(&json)
    };
    let kiln =
        r#""kiln": { "from": "tile", "picture": { "zone": 427, "map": 279, "material": "c12_gake01" } }"#;
    let e = twice("machines", kiln).unwrap_err();
    assert!(e.contains("\"kiln\" is named twice"), "{e}");
    let lamp =
        r#""lamp": { "from": "tile", "picture": { "zone": 427, "map": 279, "material": "c12_step" } }"#;
    assert!(twice("decorations", lamp).unwrap_err().contains("\"lamp\" is named twice"));
    // and inside a model line: a picture named twice
    let wood = r#""wood": { "zone": 445, "map": 618, "material": "cart" }"#;
    let e = twice("pictures", wood).unwrap_err();
    assert!(e.contains("\"wood\" is named twice"), "{e}");
    // the built-in kit names each once
    assert!(KitFile::parse(KIT_JSON).is_ok());
}

#[test]
fn stand_ins_settle_on_whole_tiles() {
    let k = Kit::stand_ins();
    assert!(k.is_stand_in());
    assert_eq!(k.building("house").unwrap().footprint, (5, 5));
    assert_eq!(k.decoration("lamp").unwrap().footprint, (1, 1));
    for p in k.buildings.values().chain(k.decorations.values()) {
        let (lo, hi) = extent(&p.model).unwrap();
        assert!((lo[1] - LIFT).abs() < 1e-4, "stands just above the grass");
        assert!(((lo[0] + hi[0]) / 2.0).abs() < 1e-3 && ((lo[2] + hi[2]) / 2.0).abs() < 1e-3, "centred");
    }
    // the grid's lines are drawn on the grass
    let g = &k.grass;
    assert!(g.rgba[1] < g.rgba[(33 * 4) + 1], "the edge is darker than the inside");
}

#[test]
fn a_lone_tree_drops_its_neighbours_pieces() {
    let quad = |x0: f32, x1: f32, z0: f32, z1: f32| Mesh {
        positions: vec![[x0, 20.0, z0], [x0, 20.0, z1], [x1, 20.0, z1], [x1, 20.0, z0]],
        indices: vec![0, 1, 2, 0, 2, 3],
        ..Default::default()
    };
    // its whole-cell crown (cut as the game's are), and a quarter of a neighbour's in the cell's corner
    let m = Model {
        meshes: vec![quad(-16.0, 16.0, -16.0, 16.0), quad(0.0, 16.0, -16.0, 0.0)],
        ..Default::default()
    };
    let t = lone_tree(&m);
    assert_eq!(t.meshes.len(), 1);
    assert_eq!(t.meshes[0].indices.len(), 6);
    // the trunk's plane through the middle stays; a plane along the cell's edge goes
    let plane = |x: f32| Mesh {
        positions: vec![[x, 3.0, -16.0], [x, 3.0, 16.0], [x, 56.0, 16.0], [x, 56.0, -16.0]],
        indices: vec![0, 1, 2, 0, 2, 3],
        ..Default::default()
    };
    let t = lone_tree(&Model { meshes: vec![plane(0.0), plane(-16.0)], ..Default::default() });
    assert_eq!(t.meshes.len(), 1);
    assert_eq!(t.meshes[0].positions[0][0], 0.0);
}

#[test]
fn a_piece_keeps_only_its_box_and_its_pictures() {
    // two quads of two materials, one at tile (1, 1) and one at (10, 10)
    let quad = |x: f32, mat: usize| Mesh {
        positions: vec![[x, 0.0, x], [x + 8.0, 0.0, x], [x + 8.0, 0.0, x + 8.0], [x, 0.0, x + 8.0]],
        uvs: vec![[0.0; 2]; 4],
        indices: vec![0, 1, 2, 0, 2, 3],
        material: mat,
        ..Default::default()
    };
    let m = Model {
        meshes: vec![quad(16.0, 0), quad(160.0, 1)],
        materials: vec![
            Material { name: "a".into(), texture: Some(1), ..Default::default() },
            Material { name: "b".into(), texture: Some(0), ..Default::default() },
        ],
        textures: vec![
            Texture { name: "tb".into(), ..Default::default() },
            Texture { name: "ta".into(), ..Default::default() },
        ],
    };
    let cut = cut_piece(&m, &[], [0.5, 0.5, 2.0, 2.0]);
    assert_eq!(cut.meshes.len(), 1);
    assert_eq!(cut.meshes[0].indices.len(), 6);
    assert_eq!(cut.textures.len(), 1);
    assert_eq!(cut.textures[0].name, "ta");
    assert!(cut_piece(&m, &["b".to_string()], [0.5, 0.5, 2.0, 2.0]).meshes.is_empty());
    // a broken model (a corner past the end, a picture number past the pictures) is cut
    // without a panic: the broken triangle left out, the picture dropped
    let mut broken = m.clone();
    broken.meshes[0].indices.extend([0, 1, 99]);
    broken.materials[0].texture = Some(7);
    let cut = cut_piece(&broken, &[], [0.5, 0.5, 2.0, 2.0]);
    assert_eq!(cut.meshes[0].indices.len(), 6);
    assert!(cut.textures.is_empty() && cut.materials[0].texture.is_none());
    assert!(lone_tree(&broken).meshes.iter().all(|x| x.indices.len() % 3 == 0));
    let p = settle(cut, false);
    assert_eq!(p.footprint, (1, 1));
}

/// The built-in kit from the user's ROM: every part found, the lamp and fence a tile.
/// Skipped without a ROM.
#[test]
fn the_kit_reads_from_the_rom() {
    let Some(path) = ndsfs::default_rom_path() else {
        eprintln!("no ROM: skipped");
        return;
    };
    let bytes = std::fs::read(path).unwrap();
    let rom = ndsfs::Rom::from_bytes(&bytes[..]).unwrap();
    let k = Kit::read_default(&rom).unwrap();
    assert!(!k.is_stand_in());
    for (name, p) in k.buildings.iter().chain(&k.decorations) {
        assert!(!p.model.meshes.is_empty(), "{name}");
        assert!(p.footprint.0 <= 8 && p.footprint.1 <= 8, "{name}: {:?}", p.footprint);
    }
    assert_eq!(k.decoration("lamp").unwrap().footprint, (1, 1));
    // the game has nothing for these: our shapes with the game's pictures
    let parts = [
        "fence",
        "flowers",
        "path",
        "boulder",
        "ore_rock",
        "rock",
        "stump",
        "ball_workshop",
        "berry_bush",
        "brick_crate",
        "iron_crate",
        "mine",
        "ore_vein_spread_large",
        "ore_vein_spread_medium",
        "ore_vein_spread_small",
        "still",
        "wooden_crate",
    ];
    assert_eq!(k.stand_in_parts(), parts);
    assert!(k.problems.is_empty(), "{:?}", k.problems);
    // our own models wear the game's pictures (every one the kit names was found: no problems),
    // each its own size, not our 16-by-16 paint
    let sawmill = k.machine("sawmill").unwrap();
    let wood = sawmill.model.textures.iter().find(|t| t.name == "wood").unwrap();
    assert_ne!((wood.width, wood.height), (16, 16));
    assert!(sawmill.motion.is_some());
    // a wrong number in the kit file: that part is its stand-in, the reason kept
    let mut file = KitFile::parse(KIT_JSON).unwrap();
    file.buildings
        .insert("machine".into(), PartFile::Building { zone: 427, id: 9999, scale: 1.0, turn: 0.0 });
    file.ground.rim.material = "no such picture".into();
    let k = Kit::read(&rom, &file).unwrap();
    assert!(k.building("machine").unwrap().stand_in);
    assert_eq!(k.problems.len(), 2, "{:?}", k.problems);
    assert!(k.problems.iter().any(|p| p.contains("9999")), "{:?}", k.problems);
    assert!(!k.building("house").unwrap().stand_in);
    // a game picture the ROM lacks: the model keeps its own picture there, said once
    let mut file = KitFile::parse(KIT_JSON).unwrap();
    let Some(PartFile::Model { pictures, .. }) = file.machines.get_mut("sawmill") else { panic!("a model") };
    pictures.get_mut("wood").unwrap().material = "no such picture".into();
    let k = Kit::read(&rom, &file).unwrap();
    let sawmill = k.machine("sawmill").unwrap();
    assert!(!sawmill.stand_in && sawmill.motion.is_some());
    let wood = sawmill.model.textures.iter().find(|t| t.name == "wood").unwrap();
    assert_eq!((wood.width, wood.height), (16, 16), "our own");
    let metal = sawmill.model.textures.iter().find(|t| t.name == "metal").unwrap();
    assert_ne!((metal.width, metal.height), (16, 16), "the others still the game's");
    assert_eq!(k.problems.len(), 1, "{:?}", k.problems);
    assert!(k.problems[0].contains("sawmill's wood"), "{:?}", k.problems);
}
