//! Everything the game says about every affix, as Markdown for reading on a phone: its name, its
//! text, what Shift adds at each grade, and the EVs' part.
//! `cargo run -p duo-engine --example affix_texts > build/affix-texts.md`

use duo_engine::affixes::{self, Def};
use duo_engine::party::Stats;

/// 252 EVs in every stat: what an affix's EVs can add at most.
const FULL: Stats = Stats { hp: 252, atk: 252, def: 252, spe: 252, spa: 252, spd: 252 };

/// The affixes 0.2.x had.
const LAST_OLD_ID: u8 = 36;

/// A text with the Veteran's type left open.
fn open_type(text: &str) -> String {
    text.replace("%type%", "[type]")
}

fn print_affix(def: &Def) {
    let new = if def.id > LAST_OLD_ID { " (NEW)" } else { "" };
    println!("### {}. {}{new}\n\n{}\n", def.id, open_type(&def.name), def.text);
    if def.detail.is_none() {
        println!("Shift: the same (it has no numbers).\n");
        return;
    }
    for grade in 1..=def.grades {
        println!(
            "- **{}**: {}",
            "I".repeat(usize::from(grade)),
            open_type(&def.strength(grade, None).detail)
        );
    }
    let most = def.strength(def.grades, Some(&FULL));
    if !most.split.is_empty() {
        let grade = "I".repeat(usize::from(def.grades));
        println!("- **{grade}, 252 EVs**: {} ({})", open_type(&most.detail), most.split);
    }
    println!();
}

fn main() {
    let all = &affixes::table().affixes;
    println!("# The affix texts\n");
    println!("The line under a name is what the screens show. The lines with I, II and III are what holding");
    println!("Shift shows at that grade; the last one is the strongest it can get.\n");
    println!("## New ({})\n", all.iter().filter(|a| a.id > LAST_OLD_ID).count());
    all.iter().filter(|a| a.id > LAST_OLD_ID).for_each(print_affix);
    println!("## From before, with new texts (36)\n");
    all.iter().filter(|a| a.id <= LAST_OLD_ID).for_each(print_affix);
}
