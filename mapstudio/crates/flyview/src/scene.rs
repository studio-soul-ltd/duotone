//! A town ready to draw: every map block of some zones with its 3D model (the buildings drawn
//! in), its tiles and ground heights, and the zones' people. [`Scene::read`] reads one straight
//! from the ROM (the app); Map Studio opens the zones through its editor (with the project's
//! edits on top), reading them with the same pieces ([`zone_blocks`], [`grid`], [`heights`],
//! [`block_model`], [`Spot::draw_into`]), and its flythroughs turn the open maps into a
//! [`Scene`] too, so both play through [`crate::flyover`].
//!
//! Where things come from (docs/MAP_STUDIO.md "Formats", "Buildings"): the zone header names the
//! matrix (`a/0/0/9`), the events file (`a/1/2/6`), the texture set (`a/0/1/4`) and, through the
//! area table (`a/0/1/3`), the building pack (`a/2/2/5` / `a/2/2/6` with textures `a/1/7/4` /
//! `a/1/7/5`). Each matrix slot names a map file (`a/0/0/8`): tiles, the block's model and its
//! buildings.
//!
//! Everything is read **in place** from the ROM's bytes ([`ndsfs::NarcView`]): only the pieces
//! a scene keeps (models, pictures, tiles) are new memory.

use crate::door::{DoorKit, SceneDoor};
use crate::gl::{ModelInstance, ObjectParams};
use crate::ground::Ground;
use crate::ground::Surface;
use crate::model::{building_model, from_mapmodel, Model, Tile, TileGrid, TileKind, BLOCK_TILES, TILE_UNITS};
use crate::people::Person;
use crate::season::{map_in, season_swaps, zone_area, zone_pack, Season, SeasonSwap, MAP_REPLACE};
use mapfmt::buildings::{areas, PackKey, INDOOR_PACKS, INDOOR_TEXTURES, OUTDOOR_PACKS, OUTDOOR_TEXTURES};
use mapfmt::matrix::NO_MAP;
use mapfmt::{paths, BuildingPack, MapFile};
use ndsfs::{NarcView, Rom};
use std::collections::HashMap;
use std::sync::Arc;

/// The blocks of a matrix (`width` blocks across, `maps` row by row) that belong to `zone`, row
/// by row: (column, row, map file). Slots without a map file are left out, and so are, in a
/// matrix shared by several zones (`zones`: the overworld's), the other zones' slots. Both
/// [`Scene::read`] and Map Studio's documents walk a matrix with it.
pub fn zone_blocks<'m>(
    width: usize,
    maps: &'m [u32],
    zones: Option<&'m [u32]>,
    zone: u32,
) -> impl Iterator<Item = (usize, usize, u32)> + 'm {
    // Rust note: `move` closures take `zones` and `zone` in (copies: both are small), so the
    // iterator can be returned; `+ 'm` says it still borrows the matrix's lists.
    maps.iter()
        .enumerate()
        .filter(move |&(i, &m)| m != NO_MAP && zones.is_none_or(|z| z.get(i) == Some(&zone)))
        .map(move |(i, &m)| (i % width.max(1), i / width.max(1), m))
}

/// Where block (`bx`, `bz`)'s model corner goes in the world.
pub fn block_origin(bx: usize, bz: usize) -> [f32; 3] {
    [(bx * BLOCK_TILES) as f32 * TILE_UNITS, 0.0, (bz * BLOCK_TILES) as f32 * TILE_UNITS]
}

/// One map block of a scene.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    /// The zone it belongs to.
    pub zone: u32,
    /// Block column in the matrix.
    pub bx: usize,
    /// Block row in the matrix.
    pub bz: usize,
    /// Its map file number.
    pub map_file: u32,
    /// Its tiles.
    pub tiles: TileGrid,
    /// Ground height per tile (world units; zeros when the map has none).
    pub heights: Vec<f32>,
    /// The ground's real slopes, when known (people's feet: [`Ground::ground_at`]); `None`
    /// falls back to blending `heights`.
    pub surface: Option<Surface>,
    /// Its 3D model with its buildings drawn in (block corner = 0), when it has one.
    pub model: Option<Model>,
}

impl Block {
    /// (x, z) in this block's own tiles, if the matrix tile (x, z) is in it.
    fn local(&self, x: i32, z: i32) -> Option<(usize, usize)> {
        let (x0, z0) = ((self.bx * BLOCK_TILES) as i32, (self.bz * BLOCK_TILES) as i32);
        let (lx, lz) = (x - x0, z - z0);
        (lx >= 0 && lz >= 0 && (lx as usize) < self.tiles.width && (lz as usize) < self.tiles.height)
            .then_some((lx as usize, lz as usize))
    }

    /// Where its model's corner goes in the world.
    pub fn origin(&self) -> [f32; 3] {
        block_origin(self.bx, self.bz)
    }
}

/// Some zones of the ROM, read for drawing.
#[derive(Clone, Debug, Default)]
pub struct Scene {
    /// Every block of every zone, zone by zone, row by row.
    pub blocks: Vec<Block>,
    /// The zones' people, zone by zone (the events files' order): everyone the files place, also
    /// who is hidden by a story flag ([`crate::flyover::Flyover::new`] leaves those out).
    pub people: Vec<Person>,
    /// Models drawn only in a flight, placed in the world (origin 0): the plan's scenery
    /// ([`crate::scenery`]), and the zones' landmarks ([`crate::landmarks`]); no tiles, nobody
    /// stands on them. Empty unless the reader adds them.
    pub scenery: Vec<Arc<Model>>,
    /// The buildings' doors, drawn shut by [`Scene::models`] (not part of the blocks' models;
    /// an opening takes out the ones it opens and draws them itself: [`crate::door`]).
    pub doors: Vec<SceneDoor>,
    /// The zones' swarm rings and Unown letters (from the ROM's `duo/effects.bin`:
    /// [`Scene::add_swarm`]); empty unless the reader adds them.
    pub swarm: crate::swarm::Swarm,
    /// The plan's battlers (their animations and glow pictures), in its order (`None`: not
    /// readable; [`Scene::add_battlers`]).
    pub battlers: Vec<Option<std::sync::Arc<crate::battle_cards::Battler>>>,
}

impl Scene {
    /// Reads `zones` from the ROM (owned or borrowed bytes: nothing is copied whole).
    pub fn read<B: AsRef<[u8]>>(rom: &Rom<B>, zones: &[u32]) -> Result<Scene, String> {
        Archives::open(rom)?.scene(zones)
    }

    /// Reads a flight's zones and its scenery ([`crate::scenery`]) from the ROM: what the app
    /// draws for a plan or an opening (its [`crate::timeline::Timeline::plan`]). The app's rule:
    /// a plan that draws Unown needs the ROM's effects file ([`app_needs_effects`]).
    pub fn read_plan<B: AsRef<[u8]>>(rom: &Rom<B>, plan: &crate::plan::Plan) -> Result<Scene, String> {
        let effects = rom.file_by_path(crate::effects_file::EFFECTS_FILE).ok();
        app_needs_effects(plan, effects)?;
        let mut archives = Archives::open(rom)?;
        archives.season = plan.season;
        let mut scene = archives.scene(&plan.zones)?;
        scene.add_scenery(plan, |map, zone| archives.model(map, zone))?;
        scene.scenery.extend(crate::landmarks::read(rom, &plan.zones)?);
        scene.add_swarm(plan, effects)?;
        scene.add_battlers(plan, rom)?;
        Ok(scene)
    }

    /// Reads the plan's battlers' battle animations from `rom` (none when the plan has no
    /// battlers: the archive isn't opened). Every reader goes through here.
    pub fn add_battlers<B: AsRef<[u8]>>(
        &mut self,
        plan: &crate::plan::Plan,
        rom: &Rom<B>,
    ) -> Result<(), String> {
        self.battlers = Vec::new();
        if plan.effects.battlers.is_empty() {
            return Ok(());
        }
        let narc = crate::puppet::archive(rom)?;
        self.battlers = plan
            .effects
            .battlers
            .iter()
            .map(|b| {
                let puppet = crate::puppet::Puppet::read(&narc, b.species)?;
                Some(std::sync::Arc::new(crate::battle_cards::Battler::new(puppet, b)))
            })
            .collect();
        Ok(())
    }

    /// Adds the swarm of the plan's zones when it draws Unown (`file` = the ROM's
    /// [`crate::effects_file::EFFECTS_FILE`], read only then; none: no Unown, as Map Studio draws
    /// a flight on the base ROM). A file this can't read (another version, damaged) is an error.
    /// Every reader goes through here; whether a missing file is allowed is the reader's call
    /// (the app's: [`app_needs_effects`]).
    pub fn add_swarm(&mut self, plan: &crate::plan::Plan, file: Option<&[u8]>) -> Result<(), String> {
        self.swarm = match (&plan.effects.unown, file) {
            (Some(_), Some(f)) => {
                crate::swarm::Swarm::from_file(&crate::effects_file::EffectsFile::decode(f)?, &plan.zones)?
            }
            _ => Default::default(),
        };
        Ok(())
    }

    /// Adds a flight's scenery ([`crate::plan::Plan::scenery_models`]; `model_of` reads a map
    /// file as a zone draws it) and, when there is any, the bed under the water it names
    /// ([`crate::water::floor`]), so the ponds read as water and not as a hole onto the scenery
    /// past them. Every reader goes through here.
    pub fn add_scenery(
        &mut self,
        plan: &crate::plan::Plan,
        model_of: impl FnMut(u32, u32) -> Result<Option<Model>, String>,
    ) -> Result<(), String> {
        self.scenery = plan.scenery_models(&self.blocks, model_of)?;
        if let Some(s) = plan.scenery.as_ref().filter(|_| !self.scenery.is_empty()) {
            self.scenery.extend(crate::water::floor(&self.blocks, &s.water)?.map(Arc::new));
        }
        Ok(())
    }

    /// The blocks' models placed in the world (`hide` = material names left out), the
    /// buildings' doors shut (`hide` too), then the scenery's, for
    /// [`crate::gl::GlScene::upload`].
    pub fn models(&self, params: ObjectParams, hide: &[String]) -> Vec<ModelInstance> {
        let blocks = self.blocks.iter().filter_map(|b| {
            let m = b.model.as_ref()?;
            let m = if hide.is_empty() { m.clone() } else { crate::model::without_materials(m, hide) };
            Some(ModelInstance { model: Arc::new(m), origin: b.origin(), params })
        });
        // the scenery keeps every material: it picks its own (`hide` is for the zones' blocks)
        let scenery =
            self.scenery.iter().map(|m| ModelInstance { model: Arc::clone(m), origin: [0.0; 3], params });
        // each door shut, as a model of its own (an opening takes the ones it opens out first)
        let doors = self.doors.iter().filter_map(|d| {
            let m = d.shut()?;
            let m = if hide.is_empty() { m } else { crate::model::without_materials(&m, hide) };
            Some(ModelInstance { model: Arc::new(m), origin: self.blocks[d.block].origin(), params })
        });
        blocks.chain(doors).chain(scenery).collect()
    }

    /// The colour people standing at (x, z) are tinted by (tiles with fractions): the ground's
    /// own colour there as the renderer draws it (the triangle of the block's model under the
    /// spot, nearest the ground's height: its vertex colours, and for a lit material the same
    /// fixed light the shaders give it, `duo_ds_colour`). So a person is as bright as the street
    /// they stand on (the town is drawn at about 0.75 of its pictures' brightness). White where
    /// no triangle is found.
    pub fn shade_at(&self, x: f32, z: f32) -> [f32; 3] {
        let Some((b, _, _)) = self.locate(x.floor() as i32, z.floor() as i32) else { return [1.0; 3] };
        let (Some(m), Some(y)) = (b.model.as_ref(), self.ground_at(x, z)) else { return [1.0; 3] };
        let o = b.origin();
        let (px, pz) = (x * TILE_UNITS - o[0], z * TILE_UNITS - o[2]);
        let mut best: Option<(f32, [f32; 3])> = None;
        for mesh in &m.meshes {
            let lit = m.materials.get(mesh.material).is_some_and(|mat| mat.lit);
            // Rust note: `as_chunks::<3>()` views the list as fixed-size triples (plus the rest).
            for tri in mesh.indices.as_chunks::<3>().0 {
                let [a, bb, c] = tri.map(|i| i as usize);
                let (Some(&pa), Some(&pb), Some(&pc)) =
                    (mesh.positions.get(a), mesh.positions.get(bb), mesh.positions.get(c))
                else {
                    continue;
                };
                let Some((wa, wb, wc)) = barycentric_xz(pa, pb, pc, px, pz) else { continue };
                let ty = wa * pa[1] + wb * pb[1] + wc * pc[1];
                let gap = (ty - y).abs();
                if gap > 4.0 || best.is_some_and(|(g, _)| g <= gap) {
                    continue;
                }
                let col = |i: usize| mesh.colors.get(i).copied().unwrap_or([1.0; 4]);
                let (ca, cb, cc) = (col(a), col(bb), col(c));
                let mut rgb: [f32; 3] = std::array::from_fn(|k| wa * ca[k] + wb * cb[k] + wc * cc[k]);
                if lit {
                    // the shaders' fixed light on the triangle's upward face
                    let n = crate::vec3::norm(crate::vec3::cross(
                        crate::vec3::sub(pb, pa),
                        crate::vec3::sub(pc, pa),
                    ));
                    let n = if n[1] < 0.0 { crate::vec3::mul(n, -1.0) } else { n };
                    let light = crate::gl::shaders::host::fixed_light(n);
                    rgb = rgb.map(|v| v * light);
                }
                best = Some((gap, rgb));
            }
        }
        best.map_or([1.0; 3], |(_, rgb)| rgb.map(|v| v.clamp(0.0, 1.0)))
    }

    /// The first block (in zone order) that has the matrix tile (x, z), with the tile's place in
    /// it.
    fn locate(&self, x: i32, z: i32) -> Option<(&Block, usize, usize)> {
        self.blocks.iter().find_map(|b| b.local(x, z).map(|(lx, lz)| (b, lx, lz)))
    }
}

/// The ROM's archives a scene reads, each opened once (in place).
pub(crate) struct Archives<'a> {
    headers: Vec<mapfmt::ZoneHeader>,
    matrices: NarcView<'a>,
    maps: NarcView<'a>,
    events: NarcView<'a>,
    sets: NarcView<'a>,
    terrain: Option<mapfmt::TerrainTables>,
    packs: Option<Packs<'a>>,
    /// The map replace table's season entries ([`crate::season`]).
    swaps: Vec<SeasonSwap>,
    /// The season drawn (spring unless a plan says otherwise: [`Scene::read_plan`]).
    pub(crate) season: Season,
}

impl<'a> Archives<'a> {
    pub(crate) fn open<B: AsRef<[u8]>>(rom: &'a Rom<B>) -> Result<Archives<'a>, String> {
        let narc = |p: &str| rom.narc_view(p).map_err(|e| format!("{p}: {e}"));
        let table = narc(paths::ZONE_HEADERS)?;
        let headers = mapfmt::zone_headers(table.file(0).ok_or("the zone header archive is empty")?)
            .map_err(|e| e.to_string())?;
        Ok(Archives {
            headers,
            matrices: narc(paths::MATRICES)?,
            maps: narc(paths::MAPS)?,
            events: narc(paths::EVENTS)?,
            sets: narc(paths::MAP_TEXTURES)?,
            terrain: rom
                .overlay(mapfmt::terrain::OVERLAY)
                .ok()
                .and_then(|ov| mapfmt::TerrainTables::from_overlay(&ov).ok()),
            packs: Packs::read(rom),
            swaps: rom
                .narc_view(MAP_REPLACE)
                .ok()
                .and_then(|n| n.file(0).map(season_swaps))
                .unwrap_or_default(),
            season: Season::Spring,
        })
    }

    /// The area table (the packs' copy; empty without packs: every season draws as spring).
    fn areas(&self) -> &[mapfmt::AreaData] {
        self.packs.as_ref().map_or(&[], |p| &p.areas)
    }

    /// `h`'s texture set in the season drawn ([`crate::season::zone_area`]).
    fn texture_set(&self, h: &mapfmt::ZoneHeader) -> Option<&[u8]> {
        self.sets.file(zone_area(self.areas(), h, self.season))
    }

    /// `h`'s building pack in the season drawn.
    fn pack_key(&self, h: &mapfmt::ZoneHeader) -> Option<PackKey> {
        zone_pack(self.areas(), h, self.season)
    }

    /// Is `zone` under the open sky (its area says so)?
    pub(crate) fn outdoors(&self, zone: u32) -> bool {
        self.header(zone).ok().and_then(|h| self.pack_key(h)).is_some_and(|k| k.outdoors)
    }

    fn header(&self, zone: u32) -> Result<&mapfmt::ZoneHeader, String> {
        self.headers.get(zone as usize).ok_or(format!("no zone {zone}"))
    }

    fn map(&self, map_file: u32) -> Result<MapFile, String> {
        let b = self.maps.file(map_file as usize).ok_or(format!("no map file {map_file}"))?;
        MapFile::parse(b).map_err(|e| format!("map file {map_file}: {e}"))
    }

    /// A map file's model as `zone` draws it: the zone's texture set, its buildings from the
    /// zone's pack (none without a model, as in the editor).
    fn model_of(&self, map: &MapFile, h: &mapfmt::ZoneHeader) -> Option<Model> {
        let mut model = block_model(map, self.texture_set(h)).ok().flatten();
        let pack = self.pack_key(h);
        // Rust note: `a.zip(b)` is `Some((a, b))` when both Options are `Some`.
        if let (Some(base), Some((packs, key))) = (model.as_mut(), self.packs.as_ref().zip(pack)) {
            for e in &map.buildings {
                if let Some(obj) = packs.model(key, e.id()) {
                    Spot::of(e).draw_into(base, &obj);
                }
            }
        }
        model
    }

    /// [`Archives::model_of`] by numbers (the scenery's pieces).
    fn model(&self, map_file: u32, zone: u32) -> Result<Option<Model>, String> {
        Ok(self.model_of(&self.map(map_file)?, self.header(zone)?))
    }

    /// Adds one block of `zone` (map file `map_file` in its matrix) to a scene, with its buildings
    /// and their doors.
    fn add_block(
        &self,
        scene: &mut Scene,
        zone: u32,
        (bx, bz): (usize, usize),
        map_file: u32,
    ) -> Result<(), String> {
        let h = self.header(zone)?;
        let map_file = map_in(&self.swaps, h.matrix(), map_file, self.season);
        let map = self.map(map_file)?;
        let tiles = grid(&map);
        let heights = heights(&map, self.terrain.as_ref()).unwrap_or_else(|| vec![0.0; tiles.tiles.len()]);
        let surface = Surface::of(&map, self.terrain.as_ref());
        let model = self.model_of(&map, h);
        if let (Some(packs), Some(key)) = (self.packs.as_ref(), self.pack_key(h)) {
            for e in &map.buildings {
                if let Some(kit) = packs.door(key, e.id()) {
                    scene.doors.push(SceneDoor { block: scene.blocks.len(), spot: Spot::of(e), kit });
                }
            }
        }
        scene.blocks.push(Block { zone, bx, bz, map_file, tiles, heights, surface, model });
        Ok(())
    }

    /// The blocks of `zone`'s matrix that touch the square from `lo` to `hi` (world units, x and z), each
    /// drawn as its own zone draws it: a place seen from a point, whichever zones it is made of.
    /// Nobody stands in it.
    pub(crate) fn around(&self, zone: u32, lo: [f32; 2], hi: [f32; 2]) -> Result<Scene, String> {
        let m = self.matrix(zone)?;
        let mut scene = Scene::default();
        let side = BLOCK_TILES as f32 * TILE_UNITS;
        for (i, &map_file) in m.maps.iter().enumerate().filter(|(_, map)| **map != NO_MAP) {
            let at = (i % usize::from(m.width.max(1)), i / usize::from(m.width.max(1)));
            let (x, z) = (at.0 as f32 * side, at.1 as f32 * side);
            if x >= hi[0] || z >= hi[1] || x + side <= lo[0] || z + side <= lo[1] {
                continue;
            }
            let of = m.zones.as_ref().and_then(|z| z.get(i)).copied().unwrap_or(zone);
            // (a block of a zone the headers don't have: drawn as the asked one's)
            let of = if (of as usize) < self.headers.len() { of } else { zone };
            self.add_block(&mut scene, of, at, map_file)?;
        }
        Ok(scene)
    }

    /// `zone`'s events (its doors among them).
    pub(crate) fn events_of(&self, zone: u32) -> Result<mapfmt::ZoneEvents, String> {
        let file = self.header(zone)?.events() as usize;
        let e = self.events.file(file).ok_or(format!("no events file {file}"))?;
        mapfmt::ZoneEvents::parse(e).map_err(|e| format!("events file {file}: {e}"))
    }

    fn matrix(&self, zone: u32) -> Result<mapfmt::Matrix, String> {
        let n = self.header(zone)?.matrix();
        let m = self.matrices.file(n as usize).ok_or(format!("no matrix {n}"))?;
        mapfmt::Matrix::parse(m).map_err(|e| format!("matrix {n}: {e}"))
    }

    /// The zones' blocks and people.
    fn scene(&self, zones: &[u32]) -> Result<Scene, String> {
        let mut scene = Scene::default();
        for &zone in zones {
            let m = self.matrix(zone)?;
            let before = scene.blocks.len();
            for (bx, bz, map_file) in zone_blocks(m.width as usize, &m.maps, m.zones.as_deref(), zone) {
                self.add_block(&mut scene, zone, (bx, bz), map_file)?;
            }
            if scene.blocks.len() == before {
                return Err(format!("zone {zone} has no map blocks"));
            }
            let e = self.events_of(zone)?;
            scene.people.extend(e.npcs.iter().map(|n| Person::of(zone, n)));
        }
        Ok(scene)
    }
}

impl Ground for Scene {
    fn tile(&self, x: i32, z: i32) -> Option<Tile> {
        let (b, lx, lz) = self.locate(x, z)?;
        b.tiles.get(lx, lz)
    }

    fn height(&self, x: i32, z: i32) -> Option<f32> {
        let (b, lx, lz) = self.locate(x, z)?;
        Some(b.heights.get(lz * b.tiles.width + lx).copied().unwrap_or(0.0))
    }

    fn ground_at(&self, x: f32, z: f32) -> Option<f32> {
        let (b, lx, lz) = self.locate(x.floor() as i32, z.floor() as i32)?;
        match &b.surface {
            Some(s) => s.height(lx as f32 + (x - x.floor()), lz as f32 + (z - z.floor())),
            None => crate::ground::centre_blend(self, x, z),
        }
    }
}

/// The weights of (px, pz) between a triangle's corners seen from above, `None` outside it (or
/// for a triangle standing on its edge).
fn barycentric_xz(a: [f32; 3], b: [f32; 3], c: [f32; 3], px: f32, pz: f32) -> Option<(f32, f32, f32)> {
    let det = (b[2] - c[2]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[2] - c[2]);
    if det.abs() < 1e-6 {
        return None;
    }
    let wa = ((b[2] - c[2]) * (px - c[0]) + (c[0] - b[0]) * (pz - c[2])) / det;
    let wb = ((c[2] - a[2]) * (px - c[0]) + (a[0] - c[0]) * (pz - c[2])) / det;
    let wc = 1.0 - wa - wb;
    let e = -1e-4;
    (wa >= e && wb >= e && wc >= e).then_some((wa, wb, wc))
}

/// A map file's first tile layer (an `NG` map, with no tiles, as plain floor).
pub fn grid(m: &MapFile) -> TileGrid {
    let g = &m.permissions;
    if g.width == 0 {
        // an NG map has no tiles: show plain floor
        return TileGrid::filled(BLOCK_TILES, BLOCK_TILES, TileKind::Floor.tile());
    }
    TileGrid {
        width: g.width,
        height: g.height,
        tiles: g.tiles.iter().map(|t| Tile { raw: t.raw }).collect(),
    }
}

/// A map file's ground heights (world units, one per tile of its first layer), worked out as the
/// game does (`mapfmt::terrain`). `None` for a map without tiles (`NG`), or without the game's
/// lists (`RD` maps don't need them).
pub fn heights(m: &MapFile, tables: Option<&mapfmt::TerrainTables>) -> Option<Vec<f32>> {
    let g = &m.permissions;
    if g.tiles.is_empty() || (tables.is_none() && g.wide.is_empty()) {
        return None;
    }
    Some(g.tile_heights(tables))
}

/// A map file's own 3D model (no buildings) with the zone's texture set, block corner at 0.
/// `Ok(None)` when the map file has no model.
pub fn block_model(m: &MapFile, texture_set: Option<&[u8]>) -> Result<Option<Model>, String> {
    if m.model.is_empty() {
        return Ok(None);
    }
    let (model, textures) = mapmodel::load_map_model(&m.model, texture_set).map_err(|e| e.to_string())?;
    Ok(Some(from_mapmodel(model, textures)))
}

/// Where a building stands on its block: the map file's numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Spot {
    /// Across, fx32 (4096 = 1 world unit; a tile = 16 units), block-centred like the ROM.
    pub x: i32,
    /// Height, fx32.
    pub y: i32,
    /// South, fx32, in the block model's frame (+z south, as the tiles). **The map file stores
    /// it negated** (the game draws a building at z = -stored z: ov36 0x21832F8 `negs`), so
    /// [`Spot::of`] turns it round.
    pub z: i32,
    /// Rotation about the up axis, 0x10000 = a full turn (counter-clockwise seen from above, as
    /// the DS's `MTX_RotY` with +z south).
    pub rotation: u16,
}

impl Spot {
    /// A map file's building entry's spot.
    pub fn of(b: &mapfmt::Building) -> Spot {
        Spot { x: b.x, y: b.y, z: -b.z, rotation: b.rotation }
    }

    /// The rotation in radians.
    pub fn angle(&self) -> f32 {
        self.rotation as f32 * std::f32::consts::TAU / 65536.0
    }

    /// A point of a building's model (its own units) where it stands, in block-centred world
    /// units.
    pub fn place(&self, p: [f32; 3]) -> [f32; 3] {
        let (s, c) = self.angle().sin_cos();
        let (x, y, z) = (self.x as f32 / 4096.0, self.y as f32 / 4096.0, self.z as f32 / 4096.0);
        [x + c * p[0] + s * p[2], y + p[1], z - s * p[0] + c * p[2]]
    }

    /// Adds `building` (its own units: [`building_model`]) standing here to a block's model
    /// (block corner = 0): its pictures, materials and turned, moved triangles.
    pub fn draw_into(&self, out: &mut Model, building: &Model) {
        let half = BLOCK_TILES as f32 * TILE_UNITS / 2.0;
        let (moff, toff) = (out.materials.len(), out.textures.len());
        out.textures.extend(building.textures.iter().cloned());
        out.materials.extend(building.materials.iter().map(|x| {
            let mut x = x.clone();
            x.texture = x.texture.map(|t| t + toff);
            x
        }));
        let (s, c) = self.angle().sin_cos();
        for mesh in &building.meshes {
            let mut mesh = mesh.clone();
            for v in &mut mesh.positions {
                let q = self.place(*v);
                *v = [q[0] + half, q[1], q[2] + half];
            }
            for n in &mut mesh.normals {
                *n = [c * n[0] + s * n[2], n[1], -s * n[0] + c * n[2]];
            }
            mesh.material += moff;
            out.meshes.push(mesh);
        }
    }
}

/// The ROM's map models and buildings by number, for things drawn outside a town: the Pocket
/// Dimension's island takes its ground textures, trees, fences and buildings from them
/// ([`crate::island::kit`]). Read in place, as a [`Scene`] is.
pub struct Parts<'a>(Archives<'a>);

impl<'a> Parts<'a> {
    /// Opens the archives (nothing is read yet).
    pub fn open<B: AsRef<[u8]>>(rom: &'a Rom<B>) -> Result<Parts<'a>, String> {
        Ok(Parts(Archives::open(rom)?))
    }

    /// Map file `map`'s own model (no buildings) with `zone`'s texture set; `None` when it has
    /// no model.
    pub fn map_model(&self, map: u32, zone: u32) -> Result<Option<Model>, String> {
        let h = self.0.header(zone)?;
        block_model(&self.0.map(map)?, self.0.texture_set(h))
    }

    /// Building `id` of `zone`'s pack in its own units (origin = where a map file stands it);
    /// `None` when the pack lacks it.
    pub fn building(&self, zone: u32, id: u16) -> Result<Option<Model>, String> {
        let (packs, key) = self.pack(zone)?;
        Ok(packs.model(key, id))
    }

    /// Every building id in `zone`'s pack, in the pack's order.
    pub fn pack_ids(&self, zone: u32) -> Result<Vec<u16>, String> {
        let (packs, key) = self.pack(zone)?;
        let narc = if key.outdoors { &packs.outdoor } else { &packs.indoor };
        let bytes = narc.file(key.pack as usize).ok_or(format!("no pack {}", key.label()))?;
        let pack = BuildingPack::parse(bytes).map_err(|e| e.to_string())?;
        Ok(pack.entries.iter().map(mapfmt::PackEntry::id).collect())
    }

    /// The buildings map file `map` places: (id, where).
    pub fn placed(&self, map: u32) -> Result<Vec<(u16, Spot)>, String> {
        Ok(self.0.map(map)?.buildings.iter().map(|e| (e.id(), Spot::of(e))).collect())
    }

    /// `zone`'s map files, row by row.
    pub fn zone_maps(&self, zone: u32) -> Result<Vec<u32>, String> {
        let h = self.0.header(zone)?;
        let m = self.0.matrices.file(h.matrix() as usize).ok_or(format!("no matrix {}", h.matrix()))?;
        let m = mapfmt::Matrix::parse(m).map_err(|e| format!("matrix {}: {e}", h.matrix()))?;
        Ok(zone_blocks(m.width as usize, &m.maps, m.zones.as_deref(), zone).map(|(_, _, f)| f).collect())
    }

    fn pack(&self, zone: u32) -> Result<(&Packs<'a>, PackKey), String> {
        let packs = self.0.packs.as_ref().ok_or("the ROM's building packs couldn't be read")?;
        let key = self.0.pack_key(self.0.header(zone)?).ok_or(format!("zone {zone} has no pack"))?;
        Ok((packs, key))
    }
}

/// The building packs a scene needs, read in place, each parsed once.
struct Packs<'a> {
    areas: Vec<mapfmt::AreaData>,
    outdoor: NarcView<'a>,
    indoor: NarcView<'a>,
    outdoor_textures: NarcView<'a>,
    indoor_textures: NarcView<'a>,
    /// Each pack, parsed once (`None`: it couldn't be read).
    parsed: std::cell::RefCell<HashMap<PackKey, Option<BuildingPack>>>,
    /// Each building's door, read once (`None`: it has none).
    doors: std::cell::RefCell<HashMap<(PackKey, u16), DoorOf>>,
}

/// A building's door, read once (`None`: it has none).
type DoorOf = Option<Arc<DoorKit>>;

impl<'a> Packs<'a> {
    fn read<B: AsRef<[u8]>>(rom: &'a Rom<B>) -> Option<Packs<'a>> {
        Some(Packs {
            areas: areas(rom.file_by_path(mapfmt::buildings::AREA_FILE).ok()?).ok()?,
            outdoor: rom.narc_view(OUTDOOR_PACKS).ok()?,
            indoor: rom.narc_view(INDOOR_PACKS).ok()?,
            outdoor_textures: rom.narc_view(OUTDOOR_TEXTURES).ok()?,
            indoor_textures: rom.narc_view(INDOOR_TEXTURES).ok()?,
            parsed: Default::default(),
            doors: Default::default(),
        })
    }

    /// Building `id`'s door (`None`: it has none), read once.
    fn door(&self, key: PackKey, id: u16) -> Option<Arc<DoorKit>> {
        if let Some(k) = self.doors.borrow().get(&(key, id)) {
            return k.clone();
        }
        let textures = if key.outdoors { &self.outdoor_textures } else { &self.indoor_textures };
        let kit = self.with_pack(key, |pack| {
            let shared = textures.file(key.pack as usize).map(|t| Arc::new(t.to_vec()));
            DoorKit::read(pack.find(id)?, pack, shared).map(Arc::new)
        });
        self.doors.borrow_mut().insert((key, id), kit.clone());
        kit
    }

    /// `f` of pack `key`, parsed once (`None`: the pack can't be read).
    fn with_pack<T>(&self, key: PackKey, f: impl FnOnce(&BuildingPack) -> Option<T>) -> Option<T> {
        let packs = if key.outdoors { &self.outdoor } else { &self.indoor };
        // Rust note: `RefCell` lets a method that only has `&self` change what's inside, checked
        // while the program runs (here: remembering each pack once it's parsed).
        let mut parsed = self.parsed.borrow_mut();
        let p = parsed
            .entry(key)
            .or_insert_with(|| packs.file(key.pack as usize).and_then(|b| BuildingPack::parse(b).ok()));
        f(p.as_ref()?)
    }

    /// Building `id` of a pack, in its own units (`None`: the pack lacks it; the game draws
    /// nothing there either).
    /// (Its door is a model of its own: [`Scene::doors`].)
    fn model(&self, key: PackKey, id: u16) -> Option<Model> {
        let textures = if key.outdoors { &self.outdoor_textures } else { &self.indoor_textures };
        self.with_pack(key, |pack| {
            let e = pack.find(id)?;
            let (m, t) = mapmodel::load_map_model(&e.model, textures.file(key.pack as usize)).ok()?;
            Some(building_model(m, t))
        })
    }
}

/// The app's rule for a plan that draws Unown (the boss reveals): the ROM must have its effects
/// file (`file`). Without it (the base ROM, or a Duotone patch from before 2026-12-16) the plan is
/// refused, saying so: the app then answers "can't" and the game plays its own reveal
/// (docs/RELEASE.md), never a reveal silently without its Unown. Map Studio, drawing on the base
/// ROM, doesn't ask this: its flights show no Unown there.
pub fn app_needs_effects(plan: &crate::plan::Plan, file: Option<&[u8]>) -> Result<(), String> {
    if plan.effects.unown.is_some() && file.is_none() {
        return Err(format!(
            "the flight draws Unown, but this ROM has no {}: it isn't a Duotone patch made since 2026-12-16 (patch it with the release that came with this app)",
            crate::effects_file::EFFECTS_FILE
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Material, Mesh};

    /// A plan that draws Unown in zone 221 (the effects fixture's swarm).
    fn unown_plan() -> crate::plan::Plan {
        let mut plan = crate::plan::Plan { zones: vec![221], ..Default::default() };
        plan.effects.unown = Some(crate::swarm::Unown { size: 0.6, keys: vec![] });
        plan
    }

    #[test]
    fn the_app_refuses_unown_without_the_effects_file() {
        let plan = unown_plan();
        let e = app_needs_effects(&plan, None).unwrap_err();
        assert!(e.contains("duo/effects.bin"), "{e}");
        assert!(app_needs_effects(&plan, Some(b"")).is_ok());
        assert!(app_needs_effects(&crate::plan::Plan::default(), None).is_ok(), "no Unown: no file needed");
    }

    #[test]
    fn a_flight_without_the_effects_file_draws_no_unown() {
        // (Map Studio on the base ROM)
        let plan = unown_plan();
        let mut scene = Scene::default();
        scene.add_swarm(&plan, None).unwrap();
        assert_eq!(scene.swarm, crate::swarm::Swarm::default());
        // with the file: its swarm; a file it can't read: an error
        let raw = crate::effects_file::tests::fixture().0;
        scene.add_swarm(&plan, Some(&raw)).unwrap();
        assert_eq!(scene.swarm.rings.len(), 1);
        assert!(scene.add_swarm(&plan, Some(b"DFX1")).is_err());
    }

    #[test]
    fn a_turned_building_lands_where_its_spot_says() {
        // a quarter turn: the model's +x becomes the block's -z
        let spot = Spot { x: 0, y: 4096 * 2, z: 4096 * 16, rotation: 0x4000 };
        let p = spot.place([16.0, 0.0, 0.0]);
        assert!((p[0] - 0.0).abs() < 1e-4 && (p[1] - 2.0).abs() < 1e-6 && (p[2] - 0.0).abs() < 1e-4, "{p:?}");
        let building = Model {
            meshes: vec![Mesh {
                positions: vec![[0.0; 3]],
                normals: vec![[1.0, 0.0, 0.0]],
                material: 0,
                ..Default::default()
            }],
            materials: vec![Material { texture: Some(0), ..Default::default() }],
            textures: vec![Default::default()],
        };
        let mut block = Model {
            textures: vec![Default::default()],
            materials: vec![Default::default()],
            ..Default::default()
        };
        spot.draw_into(&mut block, &building);
        assert_eq!(block.materials[1].texture, Some(1), "its pictures come after the block's");
        assert_eq!(block.meshes[0].material, 1);
        // the block's corner is 0: the spot's middle-of-block origin moves by half a block
        assert_eq!(block.meshes[0].positions[0], [256.0, 2.0, 256.0 + 16.0]);
    }

    #[test]
    fn grounds_and_origins() {
        let b = Block {
            zone: 1,
            bx: 1,
            bz: 2,
            map_file: 0,
            tiles: TileGrid::filled(32, 32, TileKind::Grass.tile()),
            heights: vec![5.0; 1024],
            surface: None,
            model: None,
        };
        assert_eq!(b.origin(), [512.0, 0.0, 1024.0]);
        let s = Scene { blocks: vec![b], ..Default::default() };
        assert_eq!(s.tile(40, 70).map(|t| t.kind()), Some(TileKind::Grass));
        assert_eq!(s.height(40, 70), Some(5.0));
        assert_eq!(s.tile(10, 70), None);
    }

    #[test]
    fn people_take_the_grounds_colour() {
        // one block, floor at height 2 drawn by two grey triangles over its first two tiles
        let floor = Mesh {
            positions: vec![[0.0, 2.0, 0.0], [32.0, 2.0, 0.0], [32.0, 2.0, 16.0], [0.0, 2.0, 16.0]],
            colors: vec![[0.5, 0.5, 0.5, 1.0]; 4],
            indices: vec![0, 1, 2, 0, 2, 3],
            ..Default::default()
        };
        let model = Model { meshes: vec![floor], materials: vec![Material::default()], textures: Vec::new() };
        let b = Block {
            zone: 1,
            bx: 0,
            bz: 0,
            map_file: 0,
            tiles: TileGrid::filled(32, 32, TileKind::Floor.tile()),
            heights: vec![2.0; 1024],
            surface: None,
            model: Some(model),
        };
        let s = Scene { blocks: vec![b], ..Default::default() };
        assert_eq!(s.shade_at(1.5, 0.5), [0.5; 3]);
        // nothing drawn there: as the picture is
        assert_eq!(s.shade_at(10.5, 10.5), [1.0; 3]);
    }

    /// Aspertia (427) and Route 19 (437) from the user's ROM, read borrowed: blocks, buildings,
    /// people. Skipped without a ROM.
    #[test]
    fn reads_aspertia_from_borrowed_bytes() {
        let Some(path) = ndsfs::default_rom_path() else {
            eprintln!("no ROM: skipped");
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let rom = Rom::from_bytes(&bytes[..]).unwrap();
        let s = Scene::read(&rom, &[427, 437]).unwrap();
        let aspertia: Vec<_> = s.blocks.iter().filter(|b| b.zone == 427).collect();
        assert_eq!(aspertia.len(), 2, "Aspertia is two blocks");
        assert!(aspertia.iter().all(|b| b.model.is_some() && b.tiles.tiles.len() == 1024));
        // its buildings are drawn in: more materials than the bare block's model has
        assert!(aspertia.iter().any(|b| b.model.as_ref().is_some_and(|m| m.materials.len() > 20)));
        assert!(!s.people.is_empty());
        assert!(s.tile(s.people[0].x, s.people[0].z).is_some(), "people stand on the map");
        // people are tinted like the street under them: darker than the pictures, not black
        let p = s.people[0];
        let shade = s.shade_at(p.x as f32 + 0.5, p.z as f32 + 0.5);
        assert!(shade.iter().all(|&v| (0.4..0.95).contains(&v)), "{shade:?}");
        assert!(Scene::read(&rom, &[99_999]).is_err());
    }
}
