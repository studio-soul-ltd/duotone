//! The relay as a program: `coop-relay [ADDRESS] [MAX_PLAYERS]`
//!
//!   cargo run -p coop-relay                      listens on 0.0.0.0:7777, up to 2 players
//!   cargo run -p coop-relay -- 0.0.0.0:9000 4    another port, up to 4 players
//!
//!   COOP_RELAY_LOG=relay.log cargo run -p coop-relay   also logs every message (docs/DEBUGGING.md)
//!
//! 0.0.0.0 means "every network interface of this machine", so games on the same Wi-Fi (or the
//! internet, if the port is forwarded on the router) can reach it.

use std::net::TcpListener;
use std::process::ExitCode;

// Rust note: `main` may return `ExitCode` to tell the shell whether the program succeeded.
fn main() -> ExitCode {
    // `std::env::args()` gives the program name first, then the arguments; `skip(1)` drops it.
    let mut args = std::env::args().skip(1);
    let address = args.next().unwrap_or_else(|| "0.0.0.0:7777".to_string());
    let max_players: usize = match args.next().map(|s| s.parse()) {
        None => 2,
        Some(Ok(n)) if n >= 1 => n,
        _ => {
            eprintln!("MAX_PLAYERS must be a number of at least 1");
            return ExitCode::FAILURE;
        }
    };

    let listener = match TcpListener::bind(&address) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("can't listen on {address}: {e}");
            return ExitCode::FAILURE;
        }
    };
    println!("Duotone co-op relay on {address}, rooms of up to {max_players} players");
    match coop_relay::serve(listener, max_players) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("relay stopped: {e}");
            ExitCode::FAILURE
        }
    }
}
