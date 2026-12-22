//! What the app's save-block reader (`SaveBlock`, src/save.rs) reads in each `.sav` given, one
//! JSON line a file, so tests/test_save_block.py can check that tools/debug/save_block.py reads
//! the same:
//!
//! ```text
//! cargo run -q -p duo-pocket-keep --example save_block -- a.sav b.sav
//! {"game":true,"main_copy":0,"trainer":4660,"counter":5,"area":0,"records":[[2,1,"0a80000000000000"]]}
//! {"game":false}
//! ```

use duo_pocket_keep::SaveBlock;

fn main() {
    for path in std::env::args().skip(1) {
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
        let Some(s) = SaveBlock::of(&bytes) else {
            println!("{{\"game\":false}}");
            continue;
        };
        let records: Vec<String> = s
            .records()
            .map(|r| {
                let hex: String = r.data.iter().map(|b| format!("{b:02x}")).collect();
                format!("[{},{},\"{hex}\"]", r.id, r.version)
            })
            .collect();
        let area = s.area().map_or_else(|| "null".to_string(), |a| a.to_string());
        println!(
            "{{\"game\":true,\"main_copy\":{},\"trainer\":{},\"counter\":{},\"area\":{area},\"records\":[{}]}}",
            s.main_copy,
            s.trainer,
            s.counter,
            records.join(",")
        );
    }
}
