//! What travels between the **Host**'s engine and the **Guest**'s game in a **Battle together**
//! or a **VS battle** (GLOSSARY.md; docs/BATTLE_ENGINE.md "Engine 5").
//!
//! The co-op relay carries each piece as the text `body` of an `engine_battle` message (coop
//! protocol 15) without looking inside: this file decides what that text is. One [`Body`] is one
//! JSON object with a `type`:
//!
//! ```text
//!  host → guest   {"type":"request","seq":7,"request":{"kind":"send","cmd":8,"data":"2a00…","mask":0},"mons":false}
//!                 {"type":"preview", …}        (VS: the team preview screen's contents)
//!                 {"type":"result","won":true} (just before the guest's end: who won)
//!                 {"type":"panel","seq":7,"panel":{…}}  (the battle panel's numbers: Engine 7)
//!                 {"type":"affixes","view":[…],"writes":[…],"synced":[…]} (tier words, affixes shown,
//!                                              wild rolls: Engine 9; "Synced" marks: level sync)
//!  guest → host   {"type":"answer","seq":7,"data":"61150000","mega":0, …}
//!                 {"type":"picks","picks":[1,3,0,4]}   (VS: the guest's Pick four)
//!                 {"type":"resume","next":12,"answered":11}  (after a rejoin: "send me 12 onwards")
//!                 {"type":"mega","mask":1}             (the panel's Mega button: Engine 7)
//! ```
//!
//! Rust note: serde's `#[serde(tag = "type")]` writes an enum variant's name into a `type` field,
//! as the coop protocol does; `#[serde(with = "hex")]` swaps how one field is written (bytes as
//! hex text: half the size of a JSON list of numbers).

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::host::{AffixShown, Request, TeamPreview};

/// The longest body the coop relay passes on (coop protocol `MAX_ENGINE_BODY`).
pub const MAX_BODY: usize = 12 * 1024;

/// In a `panel` piece's JSON: `true` = the battle's one Mega Evolution is the partner's. Left out
/// otherwise; a game from before it (coop protocol 24's last addition) doesn't look for it.
pub const MEGA_TAKEN: &str = "mega_taken";

/// One request for the guest's relay: what it writes into its mailbox at its next wait, as the
/// host's own glue does with [`crate::host::Host::step`]'s.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuestRequest {
    /// 1, 2, 3 … in the order the guest's relay must carry them out.
    pub seq: u32,
    pub request: Request,
    /// Answer it with the clients' Pokémon: their IDs (the set-up) and the guest's moves (a
    /// level-up's move screens).
    #[serde(default)]
    pub mons: bool,
    /// Already decided without the guest (sent again after a rejoin): acknowledge it at once,
    /// don't carry it out (a choice the host made for the guest's idle Pokémon while it was away).
    #[serde(default)]
    pub skip: bool,
}

/// The guest's answer to one request, once its relay has carried it out and its clients answered.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuestAnswer {
    pub seq: u32,
    /// Its client 0's answer (the guest's own screens: BattleActionParam words after command 3,
    /// 5 or 6; zeros otherwise).
    #[serde(with = "hex")]
    pub data: Vec<u8>,
    /// The battle panel's Mega button, bit n = place n.
    #[serde(default)]
    pub mega: u8,
    /// With `mons`: per client 0-3, its Pokémon's IDs in party order (the guest's game's own).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ids: Option<Vec<Vec<u8>>>,
    /// With `mons`: the guest's own Pokémon's moves (ID, moves) as its game has them now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moves: Option<Vec<(u8, Vec<u16>)>>,
    /// The guest's level cap (relay v2's `levelCap`; 0 = not known).
    #[serde(default)]
    pub level_cap: u32,
    /// The guest's badges, for its own EV ceiling (Pocket piece 7); `None` = an older guest
    /// (no ceiling but the game's 252). Left out of the text when `None`, so an older host
    /// reads a newer guest's answer as before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badges: Option<u8>,
    /// The guest's new-game setting "level cap off" (its relay's `levelCap` bit 10), which turns
    /// its own EV ceiling off. Left out of the text when `false`, as `badges`.
    // Rust note: `std::ops::Not::not` is the `!` operator as a function: skip when `!value`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub level_cap_off: bool,
}

/// Engine 9: a wild Pokémon's rolled affixes, for the guest's game to write into its own copies of
/// it (found by PID, as the host's glue does: so the guest keeps them if it catches it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AffixWrite {
    pub pid: u32,
    pub affixes: duo_engine::affixes::Affixes,
    /// Its four moves (each with its full PP) when Mew taught it one; left out otherwise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moves: Vec<(u16, u8)>,
    /// The move that made room for that one (left out: a free slot took it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made_room: Option<u16>,
}

/// One piece of a battle on the engine, either way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Body {
    Request(GuestRequest),
    /// VS: the guest's team preview screen (its own team as `ours`).
    Preview(TeamPreview),
    /// Who won, from the guest's side (`None` = a draw / nobody): sent before its end request,
    /// for the battle panel (a VS battle ends as "ran" on both games).
    Result {
        won: Option<bool>,
    },
    Answer(GuestAnswer),
    /// VS: the guest's picks at the team preview (party places, leads first).
    Picks {
        picks: Vec<usize>,
    },
    /// The guest is back after a dropped connection: send every request from `next` on
    /// (`answered` = the last one it answered: answers since then may have been lost).
    Resume {
        next: u32,
        answered: u32,
    },
    /// Host → guest (Engine 7; only to a guest whose `engine` message said `panel`): the battle
    /// panel's numbers for the guest's choice asked by request `seq` (`panel.rs` JSON, from the
    /// guest's side), with [`MEGA_TAKEN`] while the host's player has a battle together's one Mega
    /// Evolution. Sent again when any of it changes.
    Panel {
        seq: u32,
        panel: serde_json::Value,
    },
    /// Guest → host (Engine 7; only to a host that sends panels): the panel's Mega buttons as
    /// they are now, bit n = the guest's place n (its numbers are worked out again).
    Mega {
        mask: u8,
    },
    /// Host → guest (Engine 9; only to a guest whose `engine` message said `affixes`: coop
    /// protocol 17): the affix view from the guest's side (its battle's Pokémon IDs; ours with
    /// every affix, a foe's once shown) and every wild roll so far. Sent whenever it changes; the
    /// guest keeps the latest view and writes each PID's roll once. `synced` (level sync,
    /// docs/PARTY_TIER.md "Built: branch 4"): the guest's battle IDs whose HP box shows the
    /// "Synced" mark (left out when none, so an older guest reads the piece as before).
    Affixes {
        #[serde(default)]
        view: Vec<AffixShown>,
        #[serde(default)]
        writes: Vec<AffixWrite>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        synced: Vec<u32>,
    },
}

impl Body {
    /// As the text the coop relay carries.
    pub fn to_text(&self) -> String {
        // our types have no maps with non-string keys: serde_json can't fail on them
        serde_json::to_string(self).unwrap_or_default()
    }

    /// The host's word that a battle is over there, or never began: a detach as request `next`, the
    /// one the guest's relay takes next. It ends the battle as ran away, before its set-up too.
    pub fn battle_over(next: u32) -> Body {
        let request = Request::Detach { reason: "the battle is over on the host's game".to_owned() };
        Body::Request(GuestRequest { seq: next, request, mons: false, skip: false })
    }

    /// A piece the guest sends (the others are the host's).
    pub fn from_guest(&self) -> bool {
        matches!(self, Body::Answer(_) | Body::Picks { .. } | Body::Resume { .. } | Body::Mega { .. })
    }

    /// The request a guest's `resume` asks for; `None` = `piece` is no `resume`.
    pub fn resume_next(piece: &str) -> Option<u32> {
        match Body::from_text(piece) {
            Ok(Body::Resume { next, .. }) => Some(next),
            _ => None,
        }
    }

    /// From that text.
    pub fn from_text(text: &str) -> Result<Body> {
        serde_json::from_str(text).with_context(|| format!("not an engine piece: {:.80}", text))
    }
}

/// Bytes as hex text in JSON (`"0aff"` for [10, 255]).
///
/// Rust note: serde's `with = "hex"` calls `hex::serialize` / `hex::deserialize` for the field;
/// they must have exactly these shapes.
pub mod hex {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8], s: S) -> Result<S::Ok, S::Error> {
        let text: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        s.serialize_str(&text)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(d)?;
        if !text.len().is_multiple_of(2) {
            return Err(serde::de::Error::custom("hex of odd length"));
        }
        (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).map_err(serde::de::Error::custom))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{AffixNumbers, EndMon, EndReward};

    #[test]
    fn every_body_survives_a_round_trip() {
        let bodies = vec![
            Body::Request(GuestRequest {
                seq: 3,
                request: Request::Send { cmd: 8, data: vec![0x2A, 0, 0xFF], mask: 0 },
                mons: false,
                skip: false,
            }),
            Body::Request(GuestRequest {
                seq: 9,
                request: Request::End {
                    result: 1,
                    flags: 5,
                    caught_pos: 6,
                    mons: vec![EndMon {
                        id: 0,
                        flags: 1,
                        hp: 20,
                        exp: 300,
                        item: 0,
                        pp: [5, 5, 5, 5],
                        form: 0,
                    }],
                    rewards: vec![EndReward { id: 0, flags: 1, evs: [1, 0, 0, 0, 0, 0], banked: 0 }],
                },
                mons: false,
                skip: false,
            }),
            Body::Request(GuestRequest {
                seq: 10,
                request: Request::TakeItem { item: 4, count: 1 },
                mons: false,
                skip: true,
            }),
            Body::Request(GuestRequest {
                seq: 11,
                request: Request::Detach { reason: "the host left".into() },
                mons: false,
                skip: false,
            }),
            Body::Answer(GuestAnswer {
                seq: 3,
                data: vec![0x61, 0x15, 0, 0],
                mega: 1,
                ids: Some(vec![vec![0, 1], vec![12]]),
                moves: None,
                level_cap: 13,
                badges: Some(1),
                level_cap_off: true,
            }),
            Body::Result { won: Some(true) },
            Body::Picks { picks: vec![1, 3, 0, 4] },
            Body::Resume { next: 12, answered: 10 },
            Body::Panel { seq: 7, panel: serde_json::json!({"turn": 2, "choosers": []}) },
            Body::Mega { mask: 1 },
            Body::Affixes {
                view: vec![AffixShown {
                    id: 6,
                    rarity: 3,
                    species: 506,
                    nickname: String::new(),
                    affixes: vec!["Touched by Dialga".into()],
                    numbers: vec![AffixNumbers {
                        name: "Touched by Dialga III".into(),
                        detail: "Each time it comes out,\nthe Speed of every foe next to it falls.".into(),
                        split: String::new(),
                        text: None,
                    }],
                    auras: vec![1],
                }],
                writes: vec![AffixWrite {
                    pid: 0x1234_5678,
                    affixes: duo_engine::affixes::Affixes {
                        rarity: 3,
                        ids: vec![1, 24],
                        grades: vec![3, 1],
                        veteran_type: None,
                        taught: Some(57),
                    },
                    moves: vec![(33, 35), (57, 15)],
                    made_room: Some(52),
                }],
                synced: vec![0, 1],
            },
        ];
        for b in bodies {
            let text = b.to_text();
            assert!(text.len() < MAX_BODY);
            assert_eq!(Body::from_text(&text).unwrap(), b, "{text}");
        }
        assert!(Body::from_text("{\"type\":\"nonsense\"}").is_err());
    }

    #[test]
    fn a_whole_command_fits_the_relays_limit() {
        // the biggest request: one adapter command of 3000 bytes
        let b = Body::Request(GuestRequest {
            seq: 4_000_000,
            request: Request::Send { cmd: 8, data: vec![0xAB; 3000], mask: 0b111 },
            mons: true,
            skip: false,
        });
        assert!(b.to_text().len() < MAX_BODY);
        assert!(b.to_text().contains("\"data\":\"abab"), "bytes travel as hex");
    }
}
