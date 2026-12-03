use std::collections::HashMap;
use crate::nitro::{
    Name, Model, Texture, Palette, Animation, Pattern,
    MaterialAnimation, Container
};
use crate::errors::Result;
use crate::util::cur::Cur;

pub type FileId = usize;
pub type ModelId = usize;
pub type TextureId = usize;
pub type PaletteId = usize;
pub type AnimationId = usize;
pub type PatternId = usize;
pub type MatAnimId = usize;

#[derive(Default)]
pub struct Database {
    pub file_paths: Vec<String>,

    pub models: Vec<Model>,
    pub textures: Vec<Texture>,
    pub palettes: Vec<Palette>,
    pub animations: Vec<Animation>,
    pub patterns: Vec<Pattern>,
    pub mat_anims: Vec<MaterialAnimation>,

    pub models_found_in: Vec<FileId>,
    pub textures_found_in: Vec<FileId>,
    pub palettes_found_in: Vec<FileId>,
    pub animations_found_in: Vec<FileId>,
    pub patterns_found_in: Vec<FileId>,
    pub mat_anims_found_in: Vec<FileId>,

    pub textures_by_name: HashMap<Name, Vec<TextureId>>,
    pub palettes_by_name: HashMap<Name, Vec<PaletteId>>,
}

impl Database {
    /// Duotone: builds the database from files already in memory (name, bytes), in the order
    /// given (the command line's order), instead of reading paths from the command line.
    pub fn from_buffers(files: Vec<(String, Vec<u8>)>) -> Database {
        let mut db: Database = Default::default();
        db.build(files);
        db
    }

    fn build(&mut self, files: Vec<(String, Vec<u8>)>) {
        debug!("Building database...");

        for (file_id, (name, buf)) in files.into_iter().enumerate() {
            debug!("Processing {:?}...", name);
            self.file_paths.push(name);

            use crate::nitro::container::read_container;
            match read_container(Cur::new(&buf)) {
                Ok(cont) => {
                    self.add_container(file_id, cont);
                }
                Err(e) => {
                    error!("couldn't parse as a Nitro file: {}: {}",
                        self.file_paths[file_id], e);
                }
            }
        }

        self.build_by_name_maps();
    }

    fn add_container(&mut self, file_id: FileId, cont: Container) {
        use std::iter::repeat;

        macro_rules! move_from_cont {
            ($kind:ident, $kind_found_in:ident) => {
                let num = cont.$kind.len();
                self.$kind.extend(cont.$kind.into_iter());
                self.$kind_found_in.extend(repeat(file_id).take(num));
            };
        }

        move_from_cont!(models, models_found_in);
        move_from_cont!(textures, textures_found_in);
        move_from_cont!(palettes, palettes_found_in);
        move_from_cont!(animations, animations_found_in);
        move_from_cont!(patterns, patterns_found_in);
        move_from_cont!(mat_anims, mat_anims_found_in);
    }

    /// Fill out `textures_by_name` and `palettes_by_name`.
    fn build_by_name_maps(&mut self) {
        for (id, texture) in self.textures.iter().enumerate() {
            self.textures_by_name.entry(texture.name)
                .or_insert(vec![])
                .push(id);
        }

        for (id, palette) in self.palettes.iter().enumerate() {
            self.palettes_by_name.entry(palette.name)
                .or_insert(vec![])
                .push(id);
        }
    }
}

