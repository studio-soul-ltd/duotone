//! A tiny pretend player, to see co-op work without a second game.
//!
//! In one terminal start a relay:          cargo run -p coop-relay
//! In another, a pretend player:           cargo run -p coop-client --example demo -- Rosa
//! Then join from the game (feature menu → Co-op), or start a second demo player (`-- Nate`).
//! (Add a relay address to play across machines: `-- Rosa 192.168.1.20:7777`.)
//!
//! What it does:
//! - as soon as it knows where another player is, it stands one tile to their right on the same
//!   map, and every few seconds steps two tiles further away and back, so you can watch your
//!   partner's character appear and walk next to you in the game;
//! - until then it walks up and down a row of tiles in Aspertia City.
//!
//! It prints where everyone else is twice a second, and any chat it gets (it waves back when
//! you wave at it).

use coop_client::Client;
use coop_protocol::{Facing, Gait, PlayerState};
use std::thread;
use std::time::{Duration, Instant};

fn main() {
    let mut args = std::env::args().skip(1);
    let name = args.next().unwrap_or_else(|| "Player".to_string());
    let address = args.next().unwrap_or_else(|| "127.0.0.1:7777".to_string());
    // a third argument joins that room; without it we create one
    let room = args.next();

    // Rust note: `as_deref()` turns `Option<String>` into `Option<&str>`, which `match` can compare.
    let client = match room.as_deref() {
        Some(code) => Client::join(&address, &name, code),
        None => Client::connect(&address, &name),
    };
    let client = match client {
        Ok(c) => c,
        Err(e) => {
            eprintln!("couldn't join {address}: {e}");
            std::process::exit(1);
        }
    };
    println!(
        "joined {address} as player {} in room {}{}",
        client.player_id(),
        client.room(),
        if client.is_host() { " (host)" } else { "" }
    );

    let start = Instant::now();
    let mut x: u16 = 10;
    let mut step: i32 = 1;
    let mut last_print = Instant::now() - Duration::from_secs(1);
    while client.is_connected() {
        client.play_states(); // let the other players' next steps out of their queue
        let peers = client.peers();
        // Rust note: `find_map` walks the list and returns the first `Some` the closure gives,
        // here the first other player whose position we know.
        let partner = peers.iter().find_map(|p| p.state.clone());

        let me = match partner {
            // next to them: 1 tile right, sometimes 3 (stepping away and back every 4 seconds)
            Some(them) => {
                let away = if start.elapsed().as_secs() % 8 >= 4 { 3 } else { 1 };
                PlayerState { x: them.x + away, facing: Facing::Left, gait: Gait::Standing, ..them }
            }
            // alone: walk between tile 10 and tile 20 in Aspertia City (zone 427)
            None => {
                if x == 20 || (x == 10 && step < 0) {
                    step = -step;
                }
                x = (x as i32 + step) as u16;
                let facing = if step > 0 { Facing::Right } else { Facing::Left };
                PlayerState { zone: 427, x, z: 716, height: 0, facing, gait: Gait::Walking, model: 231 }
            }
        };
        // Rust note: `..them` in a struct literal ("struct update syntax") copies every field we
        // didn't list from `them`: zone, z, height and model here.
        if let Err(e) = client.send_state(&me) {
            eprintln!("send failed: {e}");
            break;
        }

        // chats: print them, and wave back
        for chat in client.take_chats() {
            println!("{} says: {}", chat.name, chat.text);
            if chat.text.contains("waves") {
                let _ = client.send_chat(&format!("{name} waves back!"));
            }
        }

        if last_print.elapsed() >= Duration::from_millis(500) {
            last_print = Instant::now();
            let others: Vec<String> = peers
                .iter()
                .map(|p| match &p.state {
                    Some(s) => {
                        format!("{} on map {} at ({}, {}) facing {:?}", p.name, s.zone, s.x, s.z, s.facing)
                    }
                    None => format!("{} (no position yet)", p.name),
                })
                .collect();
            let alone = "alone".to_string();
            println!(
                "me at ({}, {}) | {}",
                me.x,
                me.z,
                if others.is_empty() { alone } else { others.join(", ") }
            );
        }
        // 10 updates a second, like a game would send
        thread::sleep(Duration::from_millis(100));
    }
    println!("disconnected");
}
