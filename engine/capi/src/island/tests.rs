//! The island module's own tests (the C API's: `tests/island.rs`).

use super::*;
use duo_pocket::catalog::Catalog;
use duo_pocket::mon::{Dex, MON_BYTES, MonFacts};
use duo_pocket::{Context, Limits, Pocket, Stat, Type};

/// A pretend reader: a record's first two bytes are its species, its third the form.
struct Pretend;

impl Dex for Pretend {
    fn read(&self, mon: &MonBytes) -> Option<MonFacts> {
        let species = u16::from_le_bytes([mon[0], mon[1]]);
        (species != 0).then_some(MonFacts {
            species,
            form: mon[2],
            types: [Type::NORMAL, Type::NORMAL],
            base_exp: 60,
            level: 5,
            exp: 125,
            banked: 0,
            evs: [0; 6],
            moves: [0; 4],
            fully_evolved: false,
            rarity: 0,
            ability: 0,
        })
    }
    fn write(&self, _: &mut MonBytes, _: &MonFacts) {}
    fn exp_at(&self, _: u16, _: u8, level: u8) -> u32 {
        u32::from(level).pow(3)
    }
    fn bank_unit(&self) -> u32 {
        32
    }
}

fn record(species: u16, form: u8) -> MonBytes {
    let mut m = [0u8; MON_BYTES];
    m[..2].copy_from_slice(&species.to_le_bytes());
    m[2] = form;
    m
}

#[test]
fn a_pocket_becomes_the_layout_it_shows() {
    let catalog = Catalog::stand_in();
    let ctx = Context {
        catalog: &catalog,
        dex: &Pretend,
        limits: Limits { level_cap: 20, ev_ceiling: 252, badges: 1, known: true },
        plan: crate::pocket::land_plan(),
    };
    let mut pocket = Pocket::new();
    let pika = pocket.admit(record(25, 0), &ctx).unwrap();
    let rotom = pocket.admit(record(479, 2), &ctx).unwrap();
    // before the Pocket Key: the store's one meadow, no stations
    let read = |m: &MonBytes| Pretend.read(m).map(|f| (f.species, f.form));
    let before = layout_of(&pocket, crate::pocket_limits::no_badges(), read);
    assert_eq!(before.places.len(), 1);
    assert_eq!(before.places[0].capacity, 16);
    assert!(before.stations.is_empty());
    let ids: Vec<(u32, u16, u8)> =
        before.places[0].members.iter().map(|m| (m.id, m.species, m.form)).collect();
    assert_eq!(ids, [(pika.0, 25, 0), (rotom.0, 479, 2)]);
    // the island open: its three stations, the machine's stat by its layout name
    pocket.open_island(0, 0, Stat::SpAtk).unwrap();
    let after = layout_of(&pocket, crate::pocket_limits::no_badges(), read);
    let kinds: Vec<StationKind> = after.stations.iter().map(|s| s.kind).collect();
    assert_eq!(kinds, StationKind::ALL);
    assert_eq!(after.stations[2].stat.as_deref(), Some("sp_atk"));
    assert!(after.problems().is_empty(), "{:?}", after.problems());
    assert_eq!(after.stations[2].label(), "SP. ATK MACHINE");
    // the ore stones seen from afar, none reached yet: the first one behind the meadow's west
    // tree (the ore piece, F15), its spread by its size
    let first = after.land.seen.iter().find(|s| s.tile == [28, 41]).expect("the first stone, seen");
    assert_eq!(first.kind, "ore_vein");
    assert!(first.spread.as_deref().is_some_and(|k| k.starts_with("ore_vein_spread_")), "{first:?}");
    // (4c-3b: and the Apricorn trees, seen as the ore stones are; never a berry bush)
    assert!(
        after.land.seen.iter().all(|s| s.kind == "ore_vein" || s.kind.starts_with("apricorn_")),
        "only the ore stones and the Apricorn trees are seen from afar: {:?}",
        after.land.seen
    );
    assert!(after.land.seen.iter().any(|s| s.kind == "apricorn_red"), "the red tree by the meadow");
    // the player's decorations, in their place
    let fence = duo_pocket::Decoration { place: 0, kind: "fence".into(), tile: [4, 9], turn: 1 };
    pocket.place_decoration(fence).unwrap();
    let decorated = layout_of(&pocket, crate::pocket_limits::no_badges(), read);
    assert_eq!(decorated.places[0].decorations, [Decoration { kind: "fence".into(), tile: [4, 9], turn: 1 }]);
}

#[test]
fn a_base_rom_shows_no_picture_past_649_and_a_duotone_build_up_to_its_count() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let built = std::env::var_os("DUOTONE_BUILT_ROM").map_or(root.join("build/Duotone.nds"), PathBuf::from);
    let base = std::env::var_os("DUOTONE_BASE_ROM").map(PathBuf::from);
    let settings: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(root.join("src/species.json")).unwrap()).unwrap();
    let count = u16::try_from(settings["count"].as_u64().unwrap()).unwrap();
    let mut checked = 0;
    for (path, want) in [(Some(built), count), (base, BASE_SPECIES_MAX)] {
        let Some(bytes) = path.and_then(|p| std::fs::read(p).ok()) else { continue };
        let rom = ndsfs::Rom::from_bytes(&bytes[..]).unwrap();
        assert_eq!(species_max(&rom), want);
        checked += 1;
    }
    if checked == 0 {
        eprintln!("no ROM (DUOTONE_BASE_ROM, DUOTONE_BUILT_ROM or build/Duotone.nds): skipped");
    }
}

#[test]
fn every_stat_has_a_name_the_layout_takes() {
    for stat in Stat::ALL {
        let s = StationLayout { kind: StationKind::Machine, crop: None, stat: Some(stat_name(stat).into()) };
        assert_ne!(s.label(), "MACHINE", "{stat:?}");
    }
}

#[test]
fn a_record_that_does_not_read_is_the_stand_in() {
    let catalog = Catalog::stand_in();
    let ctx = Context {
        catalog: &catalog,
        dex: &Pretend,
        limits: Limits { level_cap: 20, ev_ceiling: 252, badges: 1, known: true },
        plan: crate::pocket::land_plan(),
    };
    let mut pocket = Pocket::new();
    pocket.admit(record(25, 0), &ctx).unwrap();
    let layout = layout_of(&pocket, crate::pocket_limits::no_badges(), |_| None);
    assert_eq!(layout.places[0].members[0].species, 0);
    let island =
        Island::new(layout, Kit::stand_ins(), crate::pocket::land_plan().clone(), |_, _| None).unwrap();
    assert_eq!(island.without_picture(), 1);
}

#[test]
fn the_layout_carries_the_forest_the_island_keeps() {
    // F19: the view draws the island's own forest (written at its first run), not the plan's
    let catalog = Catalog::stand_in();
    let ctx = Context {
        catalog: &catalog,
        dex: &Pretend,
        limits: Limits { level_cap: 20, ev_ceiling: 252, badges: 1, known: true },
        plan: crate::pocket::land_plan(),
    };
    let mut pocket = Pocket::new();
    pocket.open_island(1_800_000_000, 0, Stat::Speed).unwrap();
    let before = layout_of(&pocket, crate::pocket_limits::no_badges(), |_| None);
    assert_eq!(before.land.forest, None, "not run yet: the plan's");
    pocket.settle(&ctx);
    let after = layout_of(&pocket, crate::pocket_limits::no_badges(), |_| None);
    let kept = pocket.island().unwrap().forest().unwrap();
    assert_eq!(after.land.forest.as_deref(), Some(&**kept));
    // (the JSON the app sends carries it as the store file's text)
    let json = serde_json::to_string(&after).unwrap();
    assert!(json.contains(&duo_pocket::file::forest_hex(kept)));
    assert!(Island::new(after, Kit::stand_ins(), crate::pocket::land_plan().clone(), |_, _| None).is_ok());
}

/// A stored record as the game writes it (encrypted, a box's 136 bytes in the store's 220).
fn real_record(species: u16, form: u8) -> MonBytes {
    let mon = duo_engine::party::PartyMon { species, form, level: 10, ..Default::default() };
    let full = PartyBytes::from_party_mon(0x0BAD_CAFE ^ u32::from(species), &mon, 30).encode();
    let mut out = [0u8; MON_BYTES];
    out.copy_from_slice(&full[..MON_BYTES]);
    out
}

#[test]
fn a_record_reads_its_species_and_form_from_its_bytes() {
    assert_eq!(record_species(&real_record(479, 2)), Some((479, 2)));
    assert_eq!(record_species(&real_record(0, 0)), None);
    assert_eq!(record_species(&[0xFF; MON_BYTES]), None);
}

#[test]
fn the_app_gets_the_layout_of_the_store_it_holds() {
    let dir = tempfile::tempdir().unwrap();
    let mut p = DuoPocket::with(
        duo_pocket_keep::Keeper::open(&dir.path().join("t.sav"), None),
        crate::pocket_link::PocketLink::new(7),
    );
    let catalog = Catalog::stand_in();
    let ctx = Context {
        catalog: &catalog,
        dex: &Pretend,
        limits: Limits { level_cap: 20, ev_ceiling: 252, badges: 1, known: true },
        plan: crate::pocket::land_plan(),
    };
    let pika = p.keeper.pocket_mut().admit(real_record(25, 0), &ctx).unwrap();
    let rotom = p.keeper.pocket_mut().admit(real_record(479, 2), &ctx).unwrap();
    // SAFETY: a live handle; the string is ours to free.
    let json = unsafe {
        let c = duo_pocket_island_layout(&raw const p);
        let s = std::ffi::CStr::from_ptr(c).to_str().unwrap().to_owned();
        crate::duo_string_free(c);
        s
    };
    // the island takes it as it is (duo_island_load's own parse)
    let layout = Layout::parse(&json).unwrap();
    let ids: Vec<(u32, u16, u8)> =
        layout.places[0].members.iter().map(|m| (m.id, m.species, m.form)).collect();
    assert_eq!(ids, [(pika.0, 25, 0), (rotom.0, 479, 2)]);
    // SAFETY: null is refused, not read.
    assert!(unsafe { duo_pocket_island_layout(ptr::null()) }.is_null());
}

#[test]
fn every_upgrade_still_lays_out_on_the_land() {
    // the store's Places never outrun the land's areas: every upgrade of the game's catalog
    // built, the island is laid out (a Place without an area is refused by Island::new; catalog
    // review finding 1: the data files are checked together)
    let catalog = crate::pocket::catalog();
    let ctx = Context {
        catalog,
        dex: &Pretend,
        limits: Limits { level_cap: 20, ev_ceiling: 252, badges: 8, known: true },
        plan: crate::pocket::land_plan(),
    };
    let mut p = Pocket::new();
    p.open_island(1_800_000_000, 0, Stat::Speed).unwrap();
    for u in &catalog.upgrades {
        for (m, n) in &u.cost {
            p.add_material(*m, *n);
        }
        // (a new machine needs its stat; a second seat, the machine it goes on: the Speed one)
        let stat = match u.effect {
            duo_pocket::catalog::Effect::Machine => Some(Stat::Attack),
            duo_pocket::catalog::Effect::MachineSeat => Some(Stat::Speed),
            _ => None,
        };
        p.build(u.id, stat, &ctx).unwrap();
    }
    assert!(p.store().places().len() <= crate::pocket::land_plan().areas().len());
    let layout = layout_of(&p, crate::pocket_limits::no_badges(), |_| Some((25, 0)));
    assert!(Island::new(layout, Kit::stand_ins(), crate::pocket::land_plan().clone(), |_, _| None).is_ok());
}

/// The kit (src/pocket/island_kit.json) draws every machine of the game's catalog
/// (src/pocket/catalog.json): a machine added to the catalog without its kit line fails here,
/// not when the island opens (catalog review finding 1).
#[test]
fn the_built_in_kit_has_every_machine_the_catalog_offers() {
    let kit = flyview::island::kit::KitFile::parse(flyview::island::kit::KIT_JSON).unwrap();
    assert_eq!(kit.check_machines(crate::pocket::catalog().machines.iter().map(|d| d.key.as_str())), Ok(()));
}

#[test]
fn every_station_to_come_fits_the_first_place_from_the_start() {
    // (a new island: its stations, and the ground kept for every station the catalog can add;
    // the game's catalog adds none since the second machine was dropped, Playwright 2026-12-20,
    // so its stations to come are the ones it has; a catalog with a machine upgrade, the rules'
    // stand-in, keeps ground for one more machine)
    let mut p = duo_pocket::Pocket::new();
    p.open_island(1_800_000_000, 0, duo_pocket::Stat::Speed).unwrap();
    let layout = layout_of(&p, crate::pocket_limits::no_badges(), |_| None);
    assert_eq!(layout.stations_to_come.len(), layout.stations.len(), "{:?}", layout.stations_to_come);
    let more = super::stations_to_come(&duo_pocket::catalog::Catalog::stand_in());
    assert_eq!(more.len(), layout.stations.len() + 1, "{more:?}");
    assert_eq!(more.last(), Some(&StationKind::Machine));
    let island =
        Island::new(layout, Kit::stand_ins(), crate::pocket::land_plan().clone(), |_, _| None).unwrap();
    let first = &island.places[0];
    assert!(first.set_aside.is_empty(), "{:?}", first.set_aside);
    assert!(first.kept >= first.strip && first.kept > 0);
}
