//! `make pocket-catalog-lock`: brings `src/pocket/catalog.lock.json` up to the catalog (new ids
//! added at the end, removed ones kept as tombstones; duo_pocket_data::catalog::lock). Refuses
//! a catalog that renumbers or reuses an id, and says which.
//!
//! Usage: `catalog-lock CATALOG.json LOCK.json` (the Makefile gives both paths).

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // (Rust note: a slice pattern takes the list apart only when it has exactly two items)
    let [catalog, lock] = &args[..] else {
        eprintln!("usage: catalog-lock CATALOG.json LOCK.json");
        return ExitCode::FAILURE;
    };
    let read = |path: &str| std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"));
    let result = (|| -> Result<bool, String> {
        let (catalog_json, lock_json) = (read(catalog)?, read(lock)?);
        let new = duo_pocket_data::catalog::lock::update(&catalog_json, &lock_json)?;
        let changed = new != lock_json;
        if changed {
            std::fs::write(lock, new).map_err(|e| format!("{lock}: {e}"))?;
        }
        Ok(changed)
    })();
    match result {
        Ok(true) => println!("{lock}: brought up to the catalog"),
        Ok(false) => println!("{lock}: already up to date"),
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}
