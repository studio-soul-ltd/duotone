//! Makes the on-device files from a built ROM on a machine without the Python tools' extras
//! (e.g. a PC with no apicula: the save screen's Kyurem), the same as the app's first start:
//!
//!     cargo run --release -p duo-ondevice --example make_all -- build/Duotone.nds build/ondevice
//!
//! Writes battle_data.tsv, icons/, item_icons/, type_icons/ and kyurem/gltf/ into the out folder
//! (they show the game: never commit them).

use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: make_all <Duotone.nds> <out folder>");
        std::process::exit(2);
    }
    let progress = duo_ondevice::Progress::default();
    match duo_ondevice::make_all(Path::new(&args[1]), Path::new(&args[2]), &progress) {
        Ok(summary) => println!("{summary:?}"),
        Err(e) => {
            eprintln!("make_all: {e}");
            std::process::exit(1);
        }
    }
}
