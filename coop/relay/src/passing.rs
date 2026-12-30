//! # Passing a player's messages on
//!
//! What the relay does with everything a player says once they are in a room: stamp their number on it,
//! leave out what no game would send (too big, too many, not theirs to say), and give the rest to the
//! others in the room ([`relay_messages`]).

use crate::{line, log, Out, SharedRoom};
use coop_protocol::{
    outfits_from_text, read_message, Follower, Learning, Message, MAX_CHAT, MAX_ENGINE_BODY,
    MAX_LEARNING_NAME, MAX_PARTY, PARTY_POKEMON_BYTES,
};
use std::io::{self, BufReader};
use std::net::TcpStream;
use std::sync::mpsc::SyncSender;
use std::time::Instant;

/// A message's type as it's written on the wire ("state", "party"...), and its payload size.
fn describe(message: &Message) -> (&'static str, usize) {
    match message {
        Message::Hello { .. } => ("hello", 0),
        Message::State { .. } => ("state", 0),
        Message::Chat { text, .. } => ("chat", text.len()),
        Message::Party { pokemon, .. } => ("party", pokemon.len()),
        Message::BattleStart { foes, .. } => ("battle_start", foes.len()),
        Message::Busy { busy, .. } => (if *busy { "busy(on)" } else { "busy(off)" }, 0),
        Message::Ping => ("ping", 0),
        Message::Settings { .. } => ("settings", 0),
        Message::BattleDecline { .. } => ("battle_decline", 0),
        Message::Bye => ("bye", 0),
        Message::Engine { on, .. } => (if *on { "engine(on)" } else { "engine(off)" }, 0),
        Message::RunSync { .. } => ("run_sync", 0),
        Message::Follower { follower, .. } => ("follower", follower.as_ref().map_or(0, |f| f.acts.len())),
        Message::Outfits { outfits, .. } => ("outfits", outfits.len()),
        Message::EngineBattle { body, .. } => ("engine_battle", body.len()),
        Message::VsAsk { .. } => ("vs_ask", 0),
        Message::VsAnswer { .. } => ("vs_answer", 0),
        // Rust note: `_` catches the variants a game never sends (welcome, peer_joined...)
        _ => ("other", 0),
    }
}

/// How many messages of one kind one player may send: `a_second` over time, and as many as `at_once`
/// together. (A "token bucket": it fills up at a steady pace, and each message takes one out.)
struct Allowance {
    a_second: f32,
    at_once: f32,
    left: f32,
    since: Instant,
}

impl Allowance {
    /// For `follower`: a game sends at most ten a second (coop/client/src/follower.rs).
    fn of_followers(now: Instant) -> Self {
        Allowance { a_second: 12.0, at_once: 20.0, left: 20.0, since: now }
    }

    /// For `outfits`: at most two a second (coop/client/src/outfits.rs).
    fn of_outfits(now: Instant) -> Self {
        Allowance { a_second: 3.0, at_once: 6.0, left: 6.0, since: now }
    }

    /// Whether one more may pass at this moment.
    fn take(&mut self, now: Instant) -> bool {
        let earned = now.duration_since(self.since).as_secs_f32() * self.a_second;
        self.left = (self.left + earned).min(self.at_once);
        self.since = now;
        let may = self.left >= 1.0;
        if may {
            self.left -= 1.0;
        }
        may
    }
}

/// Reads a player's messages and passes their states, chats, parties and battle messages on to
/// everyone else. `Ok(true)` = they said bye, `Ok(false)` = they hung up without one.
pub(crate) fn relay_messages(
    reader: &mut BufReader<TcpStream>,
    shared: &SharedRoom,
    code: &str,
    id: u8,
    me: &SyncSender<Out>,
) -> io::Result<bool> {
    let mut follower_news = Allowance::of_followers(Instant::now());
    let mut outfit_news = Allowance::of_outfits(Instant::now());
    // Rust note: `while let Some(x) = ...` loops as long as the pattern matches, here until
    // `read_message` returns `None` (the player hung up). `?` ends the loop on an error.
    while let Some(message) = read_message(reader)? {
        let (what, size) = describe(&message);
        if what != "ping" {
            log(code, id, what, size);
        }
        // Stamp the sender's real number on it, whatever the game wrote there. Anything else a
        // game sends (a second hello...) is ignored: `continue` skips to the next message.
        let out = match message {
            Message::Bye => return Ok(true),
            Message::Ping => {
                // answer this player only, through their own outbox (if it's full, the next
                // message to them hangs up anyway)
                let _ = me.try_send(Out::Line(line(&Message::Ping)));
                continue;
            }
            Message::Settings { settings, .. } => {
                // only the host decides; the relay keeps the latest for anyone joining later
                if id != 0 {
                    continue;
                }
                shared.lock().unwrap().settings = Some(settings);
                Message::Settings { player_id: id, settings }
            }
            Message::State { state, time, .. } => Message::State { player_id: id, state, time },
            Message::Chat { text, .. } => {
                // Rust note: `chars().take(n).collect()` cuts by characters, not bytes, so a
                // multi-byte letter like "é" is never split in half.
                let text: String = text.chars().take(MAX_CHAT).collect();
                Message::Chat { player_id: id, text }
            }
            Message::Party { pokemon, .. } => {
                // pass on only a sane party: at most 6, each exactly 220 bytes of hex
                if pokemon.len() > MAX_PARTY || pokemon.iter().any(|p| p.len() != PARTY_POKEMON_BYTES * 2) {
                    continue;
                }
                Message::Party { player_id: id, pokemon }
            }
            Message::BattleStart { battle, kind, foes, trainer, level50, guest_party, .. } => {
                // what this kind may carry (1-2 wild Pokemon, a lone trainer's team and its ID, or
                // nothing for a VS battle), each Pokemon exactly 220 bytes of hex
                if !kind.start_ok(foes.len(), trainer)
                    || foes.iter().any(|p| p.len() != PARTY_POKEMON_BYTES * 2)
                {
                    continue;
                }
                Message::BattleStart { player_id: id, battle, kind, foes, trainer, level50, guest_party }
            }
            // v18: the dungeon claim goes on as it is (docs/COOP.md "Dungeons: one player at a time");
            // v20: a move offer's Pokemon name, cut to MAX_LEARNING_NAME characters (as chats are);
            // v21: the lesson goes on as it is (a name, nothing to cut)
            Message::Busy { busy, dungeon, learning, lesson, .. } => {
                let learning = learning.map(|l| Learning {
                    species: l.species,
                    name: l.name.chars().take(MAX_LEARNING_NAME).collect(),
                });
                Message::Busy { player_id: id, busy, dungeon, learning, lesson }
            }
            Message::BattleDecline { battle, .. } => Message::BattleDecline { player_id: id, battle },
            Message::Engine {
                on,
                panel,
                affixes,
                level_cap,
                level_cap_off,
                runs,
                followers,
                outfits,
                ..
            } => Message::Engine {
                player_id: id,
                on,
                panel,
                affixes,
                level_cap,
                level_cap_off,
                runs,
                followers,
                outfits,
            },
            Message::RunSync { run, .. } => Message::RunSync { player_id: id, run },
            // only what a game can show, and no more often than one needs to say it: what is left out
            // is made up for by the next one, which says everything again
            Message::Follower { follower, .. } => {
                // (one that can't be is passed on as "in its ball", as the client takes it: without a
                // word the friend would go on seeing the one before it)
                let follower = follower.and_then(Follower::checked);
                if !follower_news.take(Instant::now()) {
                    continue;
                }
                Message::Follower { player_id: id, follower }
            }
            Message::Outfits { outfits, .. } => {
                // (what is no wardrobe is passed on as "nobody is dressed", for the same reason)
                let outfits = if outfits_from_text(&outfits).is_some() { outfits } else { vec![] };
                if !outfit_news.take(Instant::now()) {
                    continue;
                }
                Message::Outfits { player_id: id, outfits }
            }
            Message::EngineBattle { battle, body, .. } => {
                // the engine's own text, passed on as it is; only its size is checked
                if body.len() > MAX_ENGINE_BODY {
                    continue;
                }
                Message::EngineBattle { player_id: id, battle, body }
            }
            Message::VsAsk { battle, level50, .. } => Message::VsAsk { player_id: id, battle, level50 },
            Message::VsAnswer { battle, accept, .. } => Message::VsAnswer { player_id: id, battle, accept },
            _ => continue,
        };
        // Only this room's lock: other rooms carry on meanwhile, and putting lines in outboxes
        // never waits.
        let room = shared.lock().unwrap();
        if room.closed {
            break;
        }
        room.broadcast(&out, Some(id));
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn followers_and_outfits_have_an_allowance() {
        let start = Instant::now();
        // Rust note: `fn(Instant) -> Allowance` is the type of a function as a value: each case has the one that
        // makes its allowance.
        type New = fn(Instant) -> Allowance;
        for (new, at_once, a_second, every) in
            [(Allowance::of_followers as New, 20, 12, 100), (Allowance::of_outfits, 6, 3, 500)]
        {
            let mut news = new(start);
            assert_eq!((0..100).filter(|_| news.take(start)).count(), at_once, "at once");
            let later = start + Duration::from_secs(1);
            assert_eq!((0..100).filter(|_| news.take(later)).count(), a_second, "a second later");
            // what a game sends always passes
            let mut news = new(start);
            assert!((0..600).all(|i| news.take(start + Duration::from_millis(every * i))));
        }
    }
}
