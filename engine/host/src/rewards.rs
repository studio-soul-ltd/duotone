//! Engine 3: what a battle on the engine gives the player, decided the game's way.
//!
//! battler decides *how much* EXP each Pokémon earns (Gen 5's formula and Exp. Share split in our
//! fork, `ExperienceOptions::gen5`: a benched holder gets an `exp` line too; docs/BATTLE_ENGINE.md
//! "Engine 3: rewards" says why battler decides). This module decides what the game then gets, with
//! Duotone's rules exactly as the game-rule version does them (PW2Code's `AddExpAndEVs` with the
//! level-cap fixup in tools/pw2/port.py, and the game's own `AddEVs`, ov167 0x21AF16C):
//!
//! - **The level cap** (`IronLevelCap()`, src/level_cap.json: badges → the next leader's top
//!   level; the relay publishes it in the mailbox): a gain is `earned + banked`; the *room* is
//!   the EXP left to the cap's level (0 at or past the cap); what doesn't fit is banked on the
//!   Pokémon and paid out with its next gain after the cap rises. The bank is exact here; the
//!   record keeps it in 16 bits of 32-EXP units (gamemon.rs `bank_units`, the relay), so each
//!   battle that stores it loses under 32 EXP (docs/SAVE_BLOCK.md "Banked EXP").
//! - **EVs** come only with a gain that isn't 0 (at the cap: none), per foe beaten: its EV yield,
//!   ×2 with a Macho Brace, +4 in one stat with a Power item, ×2 with Pokérus; each stat stops at
//!   255 (the client's `3E` adds them the same way).
//! - **Money**: a Pokémon holding an Amulet Coin or Luck Incense that took the field doubles
//!   the prize (the game's server sets that flag when the holder comes in; with the engine the
//!   relay sets it at the end). The prize itself and the money lost are the game's own closing.
//!
//! What battler is told (so its levels in the battle agree with the game's): a Pokémon at the
//! cap goes in with 1 EXP (it then never reaches another level in one battle; 0 would be read as
//! "the level's least"), one below it with its EXP plus the banked EXP the cap now has room for
//! (so the first gain levels it the way the game's does).

use std::sync::Arc;

use crate::lookup::Lookup;

/// No cap (the Champion is beaten, or the relay didn't say).
pub const NO_CAP: u8 = 100;
/// Items (the game's numbers).
pub const MACHO_BRACE: u16 = 215;
pub const AMULET_COIN: u16 = 223;
pub const LUCK_INCENSE: u16 = 319;
/// The Power items and the stat each adds to, in the game's EV order (HP, Attack, Defense,
/// Speed, Sp. Atk, Sp. Def): the table at ov167 0x21D6CFC.
pub const POWER_ITEMS: [(u16, usize); 6] = [(294, 0), (289, 1), (290, 2), (293, 3), (291, 4), (292, 5)];
/// What a Power item adds (its item data's parameter 2; 4 in Gen 5).
pub const POWER_ITEM_BONUS: u16 = 4;
/// A stat's EVs stop here (the game's `AddEVs` and the client's `3E`).
pub const EV_MAX: u16 = 255;

/// One of the player's Pokémon as the rewards follow it through the battle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Earner {
    /// Its Pokémon ID in the battle (ours 0–5).
    pub ident: u32,
    pub species: u16,
    pub form: u8,
    pub level: u8,
    /// EXP as the game has it (what goes back to the party).
    pub exp: u32,
    /// EXP banked past the cap (as read: a multiple of 32; exact while the battle runs).
    pub banked: u32,
    /// EVs in the game's order (HP, Attack, Defense, Speed, Sp. Atk, Sp. Def).
    pub evs: [u16; 6],
    /// The item it came in with.
    pub item: u16,
    /// Its Pokérus byte (non-zero doubles its EVs).
    pub pokerus: u8,
    /// It took the field in this battle (for the Amulet Coin).
    pub appeared: bool,
}

/// One EXP gain as the game gets it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Gain {
    /// EXP shown and added (`5A 42` · `45`); 0 = nothing is shown (at the cap).
    pub exp: u32,
    /// The EVs added (`3E`), in the game's order.
    pub evs: [u8; 6],
}

/// The rewards of one battle.
#[derive(Debug, Clone)]
pub struct Rewards {
    lookup: Arc<Lookup>,
    /// The level cap for this battle (1–100).
    pub cap: u8,
    pub mons: Vec<Earner>,
    /// EV yields of the foes that fainted since the last EXP lines (one EXP line may stand for
    /// several foes: battler adds up the EXP of foes fainting in the same turn).
    yields: Vec<[u16; 6]>,
    /// EXP was given since the last foe fainted (the next faint starts a new list).
    awarded: bool,
}

impl Rewards {
    pub fn new(lookup: Arc<Lookup>, cap: u8) -> Self {
        let cap = if cap == 0 { NO_CAP } else { cap.min(NO_CAP) };
        Rewards { lookup, cap, mons: Vec::new(), yields: Vec::new(), awarded: false }
    }

    pub fn add(&mut self, mon: Earner) {
        self.mons.push(mon);
    }

    /// The EXP the cap still has room for (0 at or past it): the game's `room`.
    pub fn room(&self, mon: &Earner) -> u32 {
        if mon.level >= self.cap {
            return 0;
        }
        self.lookup.exp_at(mon.species, mon.form, self.cap).saturating_sub(mon.exp)
    }

    /// What battler is told the Pokémon's EXP is (see the module's notes).
    pub fn engine_exp(&self, mon: &Earner) -> u32 {
        if mon.level >= self.cap { 1 } else { mon.exp + mon.banked.min(self.room(mon)) }
    }

    /// A foe fainted: its EV yield (game order) counts for the next EXP lines.
    pub fn foe_fainted(&mut self, species: u16, form: u8) {
        if self.awarded {
            self.yields.clear();
            self.awarded = false;
        }
        let data =
            self.lookup.form_data.get(&(species, form)).or_else(|| self.lookup.form_data.get(&(species, 0)));
        let y = data.map(|d| d.ev_yield).unwrap_or_default();
        self.yields.push([y.hp, y.atk, y.def, y.spe, y.spa, y.spd]);
    }

    /// The Pokémon with this ID took the field.
    pub fn appeared(&mut self, ident: u32) {
        if let Some(m) = self.mons.iter_mut().find(|m| m.ident == ident) {
            m.appeared = true;
        }
    }

    /// battler gave `earned` EXP to the Pokémon `ident`: what the game gets (`None` = not one of
    /// ours: show battler's amount as it is). Follows the Pokémon's EXP, level, bank and EVs.
    pub fn award(&mut self, ident: u32, earned: u32) -> Option<Gain> {
        self.awarded = true;
        let k = self.mons.iter().position(|m| m.ident == ident)?;
        let room = self.room(&self.mons[k]);
        let yields = self.yields.clone();
        let lookup = Arc::clone(&self.lookup);
        let mon = &mut self.mons[k];
        // the game-rule version's rule (PW2Code's AddExpAndEVs with our level-cap fixup, removed)
        let gain = earned.saturating_add(mon.banked);
        mon.banked = gain.saturating_sub(room);
        let gain = gain.min(room);
        if gain == 0 {
            return Some(Gain::default()); // nothing shown, no EVs (the game clears the whole work)
        }
        mon.exp += gain;
        mon.level = mon.level.max(lookup.level_from_exp(mon.species, mon.form, mon.exp));
        // the EVs, per foe beaten (the game's AddEVs: yield, Macho Brace ×2, Power item +4,
        // Pokérus ×2), each stat up to 255
        let mut added = [0u16; 6];
        for y in &yields {
            let mut d = *y;
            if mon.item == MACHO_BRACE {
                d.iter_mut().for_each(|v| *v *= 2);
            }
            if let Some(&(_, stat)) = POWER_ITEMS.iter().find(|(item, _)| *item == mon.item) {
                d[stat] += POWER_ITEM_BONUS;
            }
            if mon.pokerus != 0 {
                d.iter_mut().for_each(|v| *v *= 2);
            }
            for s in 0..6 {
                added[s] += d[s];
            }
        }
        let mut evs = [0u8; 6];
        for s in 0..6 {
            let before = mon.evs[s];
            mon.evs[s] = (before + added[s]).min(EV_MAX);
            evs[s] = (mon.evs[s] - before.min(mon.evs[s])) as u8;
        }
        Some(Gain { exp: gain, evs })
    }

    /// The prize money doubles (an Amulet Coin or Luck Incense holder took the field).
    pub fn money_doubled(&self) -> bool {
        self.mons.iter().any(|m| m.appeared && (m.item == AMULET_COIN || m.item == LUCK_INCENSE))
    }

    pub fn mon(&self, ident: u32) -> Option<&Earner> {
        self.mons.iter().find(|m| m.ident == ident)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lookup::FormData;
    use duo_engine::party::Stats;

    /// A look-up with Patrat (504: 1 Attack EV) and a Medium Fast Pokémon 1 (the fallback curve).
    fn lookup() -> Arc<Lookup> {
        let mut l = Lookup::default();
        let ev_yield = Stats { atk: 1, ..Default::default() };
        l.form_data.insert((504, 0), FormData { ev_yield, ..Default::default() });
        Arc::new(l)
    }

    fn mon(level: u8, exp: u32, banked: u32) -> Earner {
        Earner {
            ident: 0,
            species: 1,
            form: 0,
            level,
            exp,
            banked,
            evs: [0; 6],
            item: 0,
            pokerus: 0,
            appeared: true,
        }
    }

    #[test]
    fn below_the_cap_the_whole_gain_counts() {
        // cap 13: 2197 EXP (13³); a Lv. 10 Pokémon at 1000 gains 300
        let mut r = Rewards::new(lookup(), 13);
        r.add(mon(10, 1000, 0));
        r.foe_fainted(504, 0);
        assert_eq!(r.award(0, 300), Some(Gain { exp: 300, evs: [0, 1, 0, 0, 0, 0] }));
        assert_eq!((r.mons[0].exp, r.mons[0].level, r.mons[0].banked), (1300, 10, 0));
    }

    #[test]
    fn the_cap_stops_the_gain_and_banks_the_rest() {
        let mut r = Rewards::new(lookup(), 13);
        r.add(mon(12, 2000, 0));
        r.foe_fainted(504, 0);
        // room 197: 197 shown, 303 banked, level 13
        assert_eq!(r.award(0, 500).unwrap().exp, 197);
        assert_eq!((r.mons[0].exp, r.mons[0].level, r.mons[0].banked), (2197, 13, 303));
        // at the cap: nothing shown, no EVs, all banked
        r.foe_fainted(504, 0);
        assert_eq!(r.award(0, 40), Some(Gain::default()));
        assert_eq!((r.mons[0].banked, r.mons[0].evs), (343, [0, 1, 0, 0, 0, 0]));
    }

    #[test]
    fn a_raised_cap_pays_the_bank_with_the_next_gain() {
        // cap 18 now (5832): Lv. 13 at 2197 with 3000 banked earns 50 → 3050 shown
        let mut r = Rewards::new(lookup(), 18);
        r.add(mon(13, 2197, 3000));
        assert_eq!(r.engine_exp(&r.mons[0]), 5197, "battler starts with the bank the cap has room for");
        assert_eq!(r.award(0, 50).unwrap().exp, 3050);
        assert_eq!((r.mons[0].exp, r.mons[0].level, r.mons[0].banked), (5247, 17, 0));
        // a bank bigger than the room: the rest stays banked
        let mut r = Rewards::new(lookup(), 18);
        r.add(mon(13, 2197, 9000));
        assert_eq!(r.engine_exp(&r.mons[0]), 5832);
        assert_eq!(r.award(0, 10).unwrap().exp, 3635);
        assert_eq!((r.mons[0].level, r.mons[0].banked), (18, 5375));
    }

    #[test]
    fn at_the_cap_battler_never_levels() {
        let r = Rewards::new(lookup(), 13);
        assert_eq!(r.engine_exp(&mon(13, 2197, 0)), 1);
        assert_eq!(r.engine_exp(&mon(20, 8000, 0)), 1);
        assert_eq!(Rewards::new(lookup(), 0).cap, NO_CAP, "0 = the relay didn't say");
    }

    #[test]
    fn evs_by_the_games_rule() {
        let mut r = Rewards::new(lookup(), 100);
        let power_bracer = Earner { item: 289, ..mon(10, 1000, 0) };
        let macho = Earner { ident: 1, item: MACHO_BRACE, pokerus: 1, ..mon(10, 1000, 0) };
        let full = Earner { ident: 2, evs: [0, 254, 0, 0, 0, 0], ..mon(10, 1000, 0) };
        r.add(power_bracer);
        r.add(macho);
        r.add(full);
        r.foe_fainted(504, 0);
        r.foe_fainted(504, 0); // two foes in one turn: one EXP line each
        assert_eq!(r.award(0, 10).unwrap().evs, [0, 10, 0, 0, 0, 0], "(1 + 4) per foe");
        assert_eq!(r.award(1, 10).unwrap().evs, [0, 8, 0, 0, 0, 0], "1 × 2 × 2 per foe");
        assert_eq!(r.award(2, 10).unwrap().evs, [0, 1, 0, 0, 0, 0], "stops at 255");
        // the next faint starts a new list
        r.foe_fainted(504, 0);
        assert_eq!(r.award(0, 10).unwrap().evs, [0, 5, 0, 0, 0, 0]);
    }

    #[test]
    fn an_amulet_coin_doubles_the_money_once_it_took_the_field() {
        let mut r = Rewards::new(lookup(), 100);
        r.add(Earner { ident: 1, item: AMULET_COIN, appeared: false, ..mon(10, 1000, 0) });
        assert!(!r.money_doubled());
        r.appeared(1);
        assert!(r.money_doubled());
    }
}
