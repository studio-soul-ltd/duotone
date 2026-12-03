//! Converting models to glTF (Duotone's trimmed copy: glTF only, in memory).
//!
//! Upstream's `convert::main` read files named on the command line and wrote into an output
//! folder (also COLLADA / GLB). Here [`to_gltf_files`] takes the files' bytes and returns the
//! files it would have written, with the same names and contents.

mod image_namer;
mod gltf;

use crate::util::namers::UniqueNamer;
use crate::db::Database;
use crate::convert::image_namer::ImageNamer;
use crate::connection::{Connection, ConnectionOptions};

/// Converts every model in `inputs` (file name, bytes; in the order upstream's command line
/// would list them) to glTF: returns `(file name, bytes)` for each `<model>.gltf`, its
/// `<model>.bin` and every texture `<name>.png`, as `apicula convert <files> -f gltf` writes them.
pub fn to_gltf_files(inputs: Vec<(String, Vec<u8>)>) -> Vec<(String, Vec<u8>)> {
    let db = Database::from_buffers(inputs);
    let conn = Connection::build(&db, ConnectionOptions::default());
    let mut image_namer = ImageNamer::build(&db, &conn);
    let mut out = vec![];

    // Gives unique names to each model file to avoid name clashes.
    let mut model_file_namer = UniqueNamer::new();

    for (model_id, model) in db.models.iter().enumerate() {
        debug!("Converting model {} ({})...", model.name, model_id);

        let name = model_file_namer.get_fresh_name(format!("{}", model.name.print_safe()));
        let gltf = gltf::to_gltf(&db, &conn, &image_namer, model_id);
        let bin_file_name = format!("{}.bin", name);
        let (mut f, mut bin_f) = (vec![], vec![]);
        match gltf.write_gltf_bin(&mut f, &mut bin_f, &bin_file_name) {
            Ok(()) => {
                out.push((format!("{}.gltf", name), f));
                out.push((bin_file_name, bin_f));
            }
            Err(e) => error!("failed to write {}: {}", name, e),
        }
    }

    // Save PNGs for all the images (sorted by name: the same files whatever the hash order)
    let mut images: Vec<_> = image_namer.names.drain().collect();
    images.sort_by(|a, b| a.1.cmp(&b.1));
    for ((texture_id, palette_id), image_name) in images {
        let texture = &db.textures[texture_id];
        let palette = palette_id.map(|id| &db.palettes[id]);

        use crate::nds::decode_texture;
        let rgba = match decode_texture(texture, palette) {
            Ok(rgba) => rgba,
            Err(e) => {
                error!("error generating image {}, error: {}", image_name, e);
                continue;
            }
        };

        let dim = (texture.params.width(), texture.params.height());
        let mut png = vec![];
        match write_rgba(&mut png, &rgba.0[..], dim) {
            Ok(()) => out.push((format!("{}.png", image_name), png)),
            Err(e) => error!("failed writing PNG: {}", e),
        }
    }
    out
}

pub fn write_rgba(f: &mut Vec<u8>, rgba: &[u8], dim: (u32, u32)) -> crate::errors::Result<()> {
    use png::{Encoder, ColorType, BitDepth};

    let mut encoder = Encoder::new(f, dim.0, dim.1);
    encoder.set_color(ColorType::Rgba);
    encoder.set_depth(BitDepth::Eight);

    let mut writer = encoder.write_header()?;
    writer.write_image_data(rgba)?;

    Ok(())
}
