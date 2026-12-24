//! Prints days' Rifts as the game keeps them, a line of hex a day, for tools and tests:
//! `cargo run -p duo-rift --example kept -- FIRST_DAY DAYS BADGES CAP ROLLS`.

use anyhow::{Context, Result, bail};
use duo_rift::{Caught, Player, Rules};

fn main() -> Result<()> {
    let numbers: Vec<u32> = std::env::args()
        .skip(1)
        .map(|a| a.parse().with_context(|| format!("not a number: {a}")))
        .collect::<Result<_>>()?;
    let [first, days, badges @ 0..=8, cap @ 1..=100, rolls @ 1..=3] = numbers[..] else {
        bail!("wanted: FIRST_DAY DAYS BADGES (0-8) CAP (1-100) ROLLS (1-3)");
    };
    let badges = ((1_u32 << badges) - 1) as u8;
    let player = Player { badges, cap: cap as u8, rolls: rolls as u8, flags: &[], caught: Caught::default() };
    let rules = Rules::built_in();
    for day in first..first + days {
        let rift = rules.describe(&rules.open(day, &player)?)?;
        println!("{}", rift.kept().iter().map(|byte| format!("{byte:02x}")).collect::<String>());
    }
    Ok(())
}
