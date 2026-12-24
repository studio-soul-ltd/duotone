//! Prints a day's Rift: `cargo run -p duo-rift --example day -- DAY BADGES CAP ROLLS`
//! (DAY counts from 1970-01-01; 20810 = 2026-12-23), or as JSON with `--json` at the end.

use anyhow::{Context, Result, bail};
use duo_rift::rules::{Catchable, by_id};
use duo_rift::{BossId, Caught, Player, Rules};

fn main() -> Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let json = args.pop_if(|last| last == "--json").is_some();
    let numbers: Vec<u32> = args
        .iter()
        .map(|a| a.parse().with_context(|| format!("not a number: {a}")))
        .collect::<Result<_>>()?;
    // Rust note: `let … else` takes the list apart when it has exactly four numbers.
    let [day, badges @ 0..=8, cap @ 1..=100, rolls @ 1..=3] = numbers[..] else {
        bail!("wanted: DAY BADGES (0-8) CAP (1-100) ROLLS (1-3)");
    };
    let player = Player {
        badges: ((1_u32 << badges) - 1) as u8,
        cap: cap as u8,
        rolls: rolls as u8,
        flags: &[],
        caught: Caught::default(),
    };
    let rules = Rules::built_in();
    let rift = rules.describe(&rules.open(day, &player)?)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&rift)?);
        return Ok(());
    }
    let named = |list: &[Catchable], id| by_id(list, id).map(|c| c.name.clone());
    let boss = match rift.ticket.boss {
        BossId::Leader(id) => by_id(&rules.boss.leaders, id).map(|l| l.name.clone()),
        BossId::Legendary(id) => named(&rules.boss.legendaries, id),
        BossId::Star(id) => named(&rules.boss.stars, id).map(|name| format!("Star {name}")),
    }
    .context("no such boss")?;
    let spot = by_id(&rules.spots, rift.ticket.spot).context("no such spot")?;
    let look = by_id(&rules.looks, rift.look).context("no such look")?;
    println!("Day {day}, cap {cap}: a {} on {}", look.key, spot.name);
    println!("Trainers' style: {}", by_id(&rules.archetypes, rift.archetype).context("no such style")?.key);
    for (n, room) in rift.rooms.iter().enumerate() {
        let kind = by_id(&rules.rooms, room.id).context("no such room")?;
        println!("{}. {}{}", n + 1, kind.key, if kind.grass { " (grass)" } else { "" });
        for trainer in &room.trainers {
            println!("     trainer at place {}, levels {:?}", trainer.place, trainer.levels);
        }
        for find in &room.finds {
            let name = rules.finds.iter().find(|f| f.item == find.item).map_or("?", |f| f.name.as_str());
            println!("     {} x {name} at place {}", find.count, find.place);
        }
        if rift.rolls_after.contains(&(n as u8 + 1)) {
            println!("   a Roll");
        }
        if usize::from(rift.rest.beside) == n + 1 {
            println!("   beside it: the house");
        }
    }
    println!("Boss: {boss}, levels {:?}", rift.boss_levels);
    // (as `areagen rift` wants them, to look at this very Rift)
    let keys = rift.rooms.iter().filter_map(|r| by_id(&rules.rooms, r.id)).map(|kind| kind.key.as_str());
    let stops = std::iter::once("entrance").chain(keys).chain(["boss"]);
    let way: Vec<String> = stops.zip(&rift.way).map(|(key, at)| format!("{key}@{},{}", at.x, at.y)).collect();
    let rest = by_id(&rules.rooms, rift.rest.id).context("no such rest room")?;
    let beside = format!("{}+{}@{},{}", rift.rest.beside, rest.key, rift.rest.at.x, rift.rest.at.y);
    println!("The way: {} {beside}", way.join(" "));
    let kinds = look.wild.iter().flat_map(|list| &list.species);
    let name = |species| kinds.clone().find(|k| k.species == species).map_or("?", |k| k.name.as_str());
    let wild: Vec<&str> = rift.wild.iter().map(|w| name(w.species)).collect();
    println!("In the grass: {}", wild.join(", "));
    Ok(())
}
