//! **The battle panel's numbers from the engine** (Engine 7, docs/BATTLE_ENGINE.md "Engine 7: the
//! panel reads the engine").
//!
//! When the player is asked to choose, the panel (melonDS `BattlePanelNumbers.cpp`) wants to show:
//! - each Pokémon on the field as the player sees it: its types *now* (a Mega's, Soak's, Forest's
//!   Curse's), its ability once it has shown itself, HP %, status, stat stages;
//! - for each of our moves and each target: how well it hits (abilities counted: Levitate, Water
//!   Absorb, Flash Fire, Wonder Guard, …) and the damage range as % of the target's HP;
//! - the field: weather, terrain, Trick Room, Gravity, each side's Tailwind, screens, hazards,
//!   with turns left.
//!
//! Before Engine 7 the panel guessed all of this from RAM and from species types. Now the engine
//! answers it: [`PanelView::compute`] reads the battle and plays each move on copies.
//!
//! **Hidden information.** Nothing here may tell the player what the screen wouldn't. So the
//! numbers come from the Foe AI's *fair copy* turned round (`duo_engine::ai::view::fair_copy`,
//! with the foes as "the other side"): the foes' moves, item, ability, EVs and nature are what the
//! player has seen, else a fair estimate (no item; the species' first ability; EVs 0, a neutral
//! nature, IVs 31 — every Duotone Pokémon has max IVs, so that part is public), their HP the same
//! share of the bar. Our own side is exact (the player knows their own Pokémon). So a foe whose
//! Levitate hasn't shown itself is *assumed* to have its species' first ability: for Bronzor that
//! is Levitate (shown immune), for a Pokémon whose first ability is something else a Ground move
//! shows damage until the ability shows. A foe disguised by Illusion gets no effectiveness or
//! damage (they would give the disguise away). A foe's HP is only ever given as a percentage.
//!
//! **How a damage range is found.** For each move and target, a copy of the fair copy plays just
//! that move (battler's own `use_active_move`: every ability, item, weather, screen, spread
//! reduction, STAB, Mega type, burn, critical-hit rules …) twice: once with the damage roll at its
//! lowest (85%) and once at its highest (100%) (battler's `randomize_base_damage` Min / Max), with
//! dice that never land a critical hit, accuracy ignored, and a multi-hit move's fewest / most
//! hits (both 5 with Skill Link). The damage is what the target took (capped at its HP: a range
//! that reaches its HP means "can KO"; the minimum reaching it means "KO"). Effectiveness comes
//! from the same play: battler's type modifier for the hit (×4 … ×¼), or ×0 when the target was
//! immune (an `immune` line, or no hit at all). A move that failed for another reason (Sucker
//! Punch with nothing to punish, Fake Out after the first turn) shows nothing rather than "immune".
//!
//! **Speed.** One copy ~0.05 ms, one move played 0.6–2 ms on the Mac (battler's effect callbacks),
//! so a singles choice takes ~5–15 ms and a doubles one (2 Pokémon × 4 moves × up to 3 targets ×
//! 2 rolls) ~40–80 ms: the glue's hosts work it out on a thread of its own when they ask for the
//! player's choice (host/think.rs `PanelSpawner`) and keep it until the battle changes (host.rs
//! `panel_json`). `DUO_PANEL_DEBUG=1` prints each play's time.
//!
//! **Mega Evolution** (2026-11-30): with the player's Mega button on for a Pokémon, the copy Mega
//! Evolves it first (battler's own `mega_evolve`: types, ability, stats, a weather it brings), as
//! the real turn does before any move, so the numbers are the Mega form's ([`PanelAsk::mega`]).
//!
//! **Substitute and Disguise** (2026-11-30): a target behind a substitute is shown against the
//! substitute (`sub`: the range as % of the substitute's HP, `breaks` / `can_break`), found by
//! playing the move on a copy without the substitute; sound moves and Infiltrator go through it
//! (ordinary numbers), and a status move it stops is `blocked`. A Mimikyu still in disguise is
//! `disguise` (the first hit does nothing; battler's Disguise holds against Mold Breaker too).
//!
//! **Whose view** ([`PanelAsk`]): the host's player ("me") for its own game, or the guest's player
//! in a battle together / VS battle (Engine 5): the guest's numbers are worked out on the host's
//! engine from the guest's side, with the same hidden-information rules, and sent to its game.
//!
//! Rust note: `#[derive(Serialize)]` (from the `serde` crate) writes a struct as JSON with the
//! field names as keys; `#[serde(skip_serializing_if = "Option::is_none")]` leaves a `None` out.

use std::time::Instant;

use anyhow::{Context as _, Result};
use battler::battle::core_battle_actions::{self, UseActiveMoveOptions};
use battler::battle::{
    CoreBattle, CoreBattleEngineRandomizeBaseDamage, EventResult, Mon, MonHandle, mon_states,
};
use battler::effect::fxlang::EffectState;
use battler::{BoostTable, Id, MoveCategory, MoveFlag, MoveTarget, MultihitType, Type};
use duo_engine::Battle;
use duo_engine::ai::seen::Seen;
use duo_engine::ai::view;
use serde::Serialize;

/// One Pokémon on the field, as the player may see it.
#[derive(Debug, Clone, Serialize)]
pub struct PanelMon {
    /// 0 = ours, 1 = the foes'.
    pub side: u8,
    /// Its place on its side (battler's side position: 0 = left / only).
    pub place: u8,
    /// The game's battle position (side + 2 × place: ours 0 / 2 / 4, the foes' 1 / 3 / 5).
    pub pos: u8,
    /// The engine's player id ("me", "foe", "ally", "foe2").
    pub player: String,
    pub name: String,
    /// battler's id of its species now ("charizardmegax").
    pub species: String,
    pub level: u8,
    /// Its types now, as the game numbers them (0 Normal … 16 Dark, 17 Fairy).
    pub types: Vec<u8>,
    /// The same as names ("Fire", "Dragon").
    pub type_names: Vec<String>,
    /// Its ability: always for ours, for a foe only once it has shown itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ability: Option<String>,
    /// Its held item: always for ours, for a foe only once it has shown itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    /// HP as a percentage of its maximum (what the bar shows).
    pub hp_pct: f32,
    /// Exact HP: ours only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hp: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_hp: Option<u16>,
    /// "par", "slp", "frz", "brn", "psn", "tox".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// Stat stages: Atk, Def, SpA, SpD, Spe, Accuracy, Evasion (−6 … +6).
    pub boosts: [i8; 7],
    /// Public conditions on it worth showing (substitute, confusion, taunt, encore, …).
    pub volatiles: Vec<String>,
}

/// How one of our moves does against one Pokémon on the field.
#[derive(Debug, Clone, Serialize)]
pub struct PanelTarget {
    pub side: u8,
    pub place: u8,
    pub pos: u8,
    /// The move can be aimed at it (or, for a move without a target, it is hit).
    pub reach: bool,
    /// The multiplier: 0 (immune), 0.25, 0.5, 1, 2, 4. Left out when unknown (a move that
    /// failed for another reason, Illusion, an ally the move can't hit).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eff: Option<f32>,
    /// Damage at the lowest / highest roll, in HP, and as % of the target's maximum HP.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_pct: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_pct: Option<f32>,
    /// The lowest roll knocks it out.
    pub ko: bool,
    /// The highest roll knocks it out (a chance to KO).
    pub can_ko: bool,
    /// It is behind a substitute the move hits: `min` / `max` are the damage to the substitute
    /// (at most its HP) and `min_pct` / `max_pct` are % of the substitute's HP.
    #[serde(skip_serializing_if = "is_false")]
    pub sub: bool,
    /// The lowest roll breaks the substitute.
    #[serde(skip_serializing_if = "is_false")]
    pub breaks: bool,
    /// The highest roll breaks it.
    #[serde(skip_serializing_if = "is_false")]
    pub can_break: bool,
    /// A status move its substitute stops.
    #[serde(skip_serializing_if = "is_false")]
    pub blocked: bool,
    /// A Mimikyu in disguise: the first hit does nothing.
    #[serde(skip_serializing_if = "is_false")]
    pub disguise: bool,
}

// (serde's `skip_serializing_if` wants a function taking a reference)
fn is_false(b: &bool) -> bool {
    !*b
}

/// One of our moves.
#[derive(Debug, Clone, Serialize)]
pub struct PanelMove {
    /// Its slot (0–3), as the game's move list counts.
    pub slot: u8,
    pub id: String,
    pub name: String,
    /// Its type now (Weather Ball in rain, a -ate ability, Hidden Power), game number + name.
    #[serde(rename = "type")]
    pub typ: u8,
    pub type_name: String,
    /// "physical", "special", "status".
    pub category: String,
    pub power: u32,
    pub pp: u8,
    pub max_pp: u8,
    pub disabled: bool,
    /// Does damage (status moves show no numbers).
    pub damaging: bool,
    /// Fixed damage (Seismic Toss, Dragon Rage, Super Fang …): `min` = `max` is that value.
    pub fixed: bool,
    /// Hits several Pokémon at once (Earthquake, Rock Slide): one play gives every target.
    pub spread: bool,
    /// battler's target kind ("normal", "alladjacentfoes", "self" …).
    pub target: String,
    pub targets: Vec<PanelTarget>,
}

/// One of our Pokémon the engine wants a move for.
#[derive(Debug, Clone, Serialize)]
pub struct PanelChooser {
    pub place: u8,
    pub pos: u8,
    pub name: String,
    pub can_mega: bool,
    /// The numbers are for its Mega form (the Mega button is on).
    #[serde(skip_serializing_if = "is_false")]
    pub mega: bool,
    pub moves: Vec<PanelMove>,
}

/// Whose panel to work out, and with which buttons.
#[derive(Debug, Clone, Default)]
pub struct PanelAsk {
    /// The player whose choice it is ("me"; the guest: "me" in a battle together, "foe" in VS).
    pub me: String,
    /// The other players on that side and on the other side.
    pub allies: Vec<String>,
    pub foes: Vec<String>,
    /// The Mega buttons that are on: bit n = `me`'s Pokémon at place n (its side position).
    pub mega: u8,
    /// Only the choosers at these places (bit n = place n); 0 = every one.
    pub places: u8,
    /// A battle together seen from the guest's game: its own Pokémon (engine place 1) is at
    /// battle position 0 there and the host's (place 0) at 2, so our places 0 and 1 swap.
    pub swap_ours: bool,
}

/// A field or side effect with its turns left (when it counts down).
#[derive(Debug, Clone, Serialize)]
pub struct PanelEffect {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turns: Option<u8>,
    /// Spikes / Toxic Spikes layers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layers: Option<u8>,
}

/// The field: weather, terrain, field-wide effects, and each side's effects (0 ours, 1 theirs).
#[derive(Debug, Clone, Serialize, Default)]
pub struct PanelField {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub weather: Option<PanelEffect>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terrain: Option<PanelEffect>,
    /// Trick Room, Gravity, Magic Room, Wonder Room, …
    pub field: Vec<PanelEffect>,
    /// Tailwind, Reflect, Light Screen, Aurora Veil, Safeguard, Mist, Stealth Rock, Spikes,
    /// Toxic Spikes, Sticky Web, Quick Guard, Wide Guard, … per side.
    pub sides: [Vec<PanelEffect>; 2],
}

/// Everything the panel reads at one choice point.
#[derive(Debug, Clone, Serialize)]
pub struct PanelView {
    pub turn: u64,
    /// Places per side (1 singles, 2 doubles, 3 triples).
    pub places: u8,
    pub mons: Vec<PanelMon>,
    /// Our Pokémon choosing now, in our place order.
    pub choosers: Vec<PanelChooser>,
    pub field: PanelField,
    /// How long it took (ms), for the log and the tests.
    pub ms: f32,
}

/// The game's type number for battler's type (the game's order; Fairy = 17, Duotone's).
pub fn game_type(t: Type) -> u8 {
    match t {
        Type::Normal => 0,
        Type::Fighting => 1,
        Type::Flying => 2,
        Type::Poison => 3,
        Type::Ground => 4,
        Type::Rock => 5,
        Type::Bug => 6,
        Type::Ghost => 7,
        Type::Steel => 8,
        Type::Fire => 9,
        Type::Water => 10,
        Type::Grass => 11,
        Type::Electric => 12,
        Type::Psychic => 13,
        Type::Ice => 14,
        Type::Dragon => 15,
        Type::Dark => 16,
        Type::Fairy => 17,
        _ => 0xFF, // ("???", Stellar: none in the game)
    }
}

/// Volatile conditions the player's screen shows (a message said so): worth a chip.
const SHOWN_VOLATILES: &[&str] = &[
    "substitute",
    "confusion",
    "taunt",
    "encore",
    "torment",
    "disable",
    "leechseed",
    "curse",
    "attract",
    "yawn",
    "perishsong",
    "focusenergy",
    "embargo",
    "healblock",
    "magnetrise",
    "telekinesis",
    "ingrain",
    "aquaring",
    "partiallytrapped",
    "trapped",
    "flashfire",
    "charge",
    "stockpile",
    "smackdown",
    "laserfocus",
    "saltcure",
    "tarshot",
    "nightmare",
];

/// Moves whose damage doesn't depend on the attack (`fixed` on the panel).
const FIXED_DAMAGE: &[&str] = &[
    "seismictoss",
    "nightshade",
    "superfang",
    "naturesmadness",
    "ruination",
    "endeavor",
    "finalgambit",
    "psywave",
    "dragonrage",
    "sonicboom",
    "guardianofalola",
    "counter",
    "mirrorcoat",
    "metalburst",
    "bide",
];

/// Moves whose own condition can stop them against one target (battler's `on_try_hit` /
/// `on_try_immunity` of the move): a target they did nothing to isn't shown as immune.
const CONDITIONAL: &[&str] = &[
    "suckerpunch",
    "thunderclap",
    "upperhand",
    "dreameater",
    "synchronoise",
    "poltergeist",
    "burnup",
    "doubleshock",
    "steelroller",
    "lastresort",
    "spitup",
    "belch",
    "snore",
    "fling",
    "naturalgift",
    "futuresight",
    "doomdesire",
    "skydrop",
    "endeavor",
    "synchronoise",
];

/// Dice for the plays: always 1. battler asks `next() % d < n`: 1 is below any chance of 2 or
/// more, so side effects happen (they don't change the damage), and above a 1-in-d chance with
/// d ≥ 2, so **no critical hit** (unless guaranteed: Frost Breath, ratio 4) and no Quick Claw.
/// Accuracy is switched off on the move itself, the damage roll set by `randomize_base_damage`.
#[derive(Clone)]
struct PanelDice;

impl battler_prng::PseudoRandomNumberGenerator for PanelDice {
    fn initial_seed(&self) -> u64 {
        1
    }
    fn next(&mut self) -> u64 {
        1
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn try_clone_box(&self) -> Option<Box<dyn battler_prng::PseudoRandomNumberGenerator>> {
        Some(Box::new(self.clone()))
    }
}

/// A field / side effect with its turns left and layers (battler's effect state keeps both).
fn effect_of(id: &Id, state: &EffectState) -> PanelEffect {
    let layers = state.get("layers").cloned().and_then(|v| v.integer_u8().ok());
    PanelEffect { id: id.to_string(), turns: state.duration(), layers }
}

impl PanelView {
    /// Works out the panel's numbers for the battle as it is now. `me` = the player's id,
    /// `allies` / `foes` = the other players on each side ("ally"; "foe", "foe2"); `seen` = what
    /// the player has seen (the host's log lines, public ones only).
    pub fn compute(
        battle: &Battle,
        me: &str,
        allies: &[&str],
        foes: &[&str],
        seen: &Seen,
    ) -> Result<PanelView> {
        let ask = PanelAsk {
            me: me.to_owned(),
            allies: allies.iter().map(std::string::ToString::to_string).collect(),
            foes: foes.iter().map(std::string::ToString::to_string).collect(),
            ..Default::default()
        };
        Self::compute_for(battle, &ask, seen)
    }

    /// [`PanelView::compute`] for any player, with its Mega buttons ([`PanelAsk`]).
    pub fn compute_for(battle: &Battle, ask: &PanelAsk, seen: &Seen) -> Result<PanelView> {
        let started = Instant::now();
        let me = ask.me.as_str();
        // the fair copy: the foes (and a partner's hidden details) as the player knows them
        let mut copy = battle.try_clone()?;
        for other in ask.foes.iter().chain(ask.allies.iter()) {
            copy = view::fair_copy(&copy, other, seen, 0x5eed_7a7e1)?;
        }
        // what the engine asks of the player (read before a Mega Evolution changes the copy)
        let wanted = requested(&copy, me);
        // Mega Evolution happens before any move: the numbers are for the Mega form
        let megas = apply_mega(&mut copy, me, ask.mega)?;
        let ours: Vec<&str> = std::iter::once(me).chain(ask.allies.iter().map(String::as_str)).collect();
        let foes: Vec<&str> = ask.foes.iter().map(String::as_str).collect();
        let mons = read_mons(&mut copy, &ours, &foes, seen)?;
        let field = read_field(&mut copy, me)?;
        let places = match view::internal(&mut copy).format.battle_type {
            battler::BattleType::Singles => 1,
            battler::BattleType::Triples => 3,
            _ => 2,
        };
        let turn = battle.turn();
        let choosers = read_choosers(&mut copy, me, wanted, ask.places, &megas)?;
        let mut v = PanelView { turn, places, mons, choosers, field, ms: 0.0 };
        if ask.swap_ours {
            v.swap_our_places();
        }
        v.ms = started.elapsed().as_secs_f32() * 1000.0;
        Ok(v)
    }

    /// Our places 0 and 1 swapped (a battle together on the guest's game: [`PanelAsk::swap_ours`]).
    fn swap_our_places(&mut self) {
        if self.places != 2 {
            return;
        }
        // Rust note: a closure that changes what it's given takes `&mut` parameters.
        let flip = |side: u8, place: &mut u8, pos: &mut u8| {
            if side == 0 && *place < 2 {
                *place = 1 - *place;
                *pos = game_pos(0, *place);
            }
        };
        for m in &mut self.mons {
            flip(m.side, &mut m.place, &mut m.pos);
        }
        for c in &mut self.choosers {
            flip(0, &mut c.place, &mut c.pos);
            for mv in &mut c.moves {
                for t in &mut mv.targets {
                    flip(t.side, &mut t.place, &mut t.pos);
                }
            }
        }
        self.mons.sort_by_key(|m| m.pos);
        self.choosers.sort_by_key(|c| c.place);
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".to_owned())
    }

    /// The Pokémon at a game battle position.
    pub fn mon_at(&self, pos: u8) -> Option<&PanelMon> {
        self.mons.iter().find(|m| m.pos == pos)
    }
}

/// Every Pokémon on the field, as the player sees it (from the fair copy).
fn read_mons(copy: &mut Battle, ours: &[&str], foes: &[&str], seen: &Seen) -> Result<Vec<PanelMon>> {
    let core = view::internal(copy);
    let mut plan = Vec::new();
    for (side, ids) in [(0u8, ours), (1u8, foes)] {
        for id in ids {
            let p = core.player_index_by_id(id)?;
            for h in core.player(p)?.active_mon_handles() {
                plan.push((side, id.to_string(), *h));
            }
        }
    }
    let mut ctx = core.context();
    let mut out = Vec::new();
    for (side, player, handle) in plan {
        let mut mc = ctx.mon_context(handle)?;
        let place = Mon::position_on_side(&mc).unwrap_or(0) as u8;
        let types = mon_states::effective_types(&mut mc);
        let ability = mon_states::effective_ability(&mut mc).map(|a| a.id.to_string());
        let item = mon_states::effective_item(&mut mc).map(|i| i.to_string());
        // a species with only one ability (a Mega: Charizard-Mega-X's Tough Claws) shows it
        let only_ability = {
            let species = mc.mon().volatile_state.species.clone();
            mc.battle().dex.species.get_by_id(&species).ok().and_then(|s| {
                (s.data.abilities.len() == 1 && s.data.hidden_ability.is_none())
                    .then(|| view_id(&s.data.abilities[0]))
            })
        };
        let mon = mc.mon();
        if mon.hp == 0 {
            continue;
        }
        let known = seen.get(&player, &mon.name);
        let (ability, item) = if side == 0 {
            (ability, item)
        } else {
            // a foe: only what has shown itself (the copy holds guesses for the rest)
            (known.ability.clone().or(only_ability), known.item.clone().flatten())
        };
        let b: &BoostTable = &mon.volatile_state.boosts;
        let volatiles = mon
            .volatile_state
            .volatiles
            .keys()
            .map(std::string::ToString::to_string)
            .filter(|k| SHOWN_VOLATILES.contains(&k.as_str()))
            .collect();
        out.push(PanelMon {
            side,
            place,
            pos: game_pos(side, place),
            player,
            name: mon.name.clone(),
            species: mon.volatile_state.species.to_string(),
            level: mon.level,
            types: types.iter().map(|t| game_type(*t)).collect(),
            type_names: types.iter().map(|t| format!("{t:?}")).collect(),
            ability,
            item,
            hp_pct: if mon.max_hp == 0 { 0.0 } else { 100.0 * f32::from(mon.hp) / f32::from(mon.max_hp) },
            hp: (side == 0).then_some(mon.hp),
            max_hp: (side == 0).then_some(mon.max_hp),
            status: mon.status.as_ref().map(std::string::ToString::to_string),
            boosts: [b.atk, b.def, b.spa, b.spd, b.spe, b.acc, b.eva],
            volatiles,
        });
    }
    out.sort_by_key(|m| m.pos);
    Ok(out)
}

/// The game's battle position of a side's (0 ours, 1 the foes') place: ours 0 / 2 / 4, the
/// foes' 1 / 3 / 5.
fn game_pos(side: u8, place: u8) -> u8 {
    side + 2 * place
}

/// Whether the field strip shows this field or side condition: not a dungeon run's effect (the
/// app's run badge and card show those, by their names: docs/DUNGEON_REVAMP.md "Built: run-roll").
fn shown(id: &Id) -> bool {
    !duo_engine::run_effects::is_condition(id.as_ref())
}

/// The weather, terrain, field-wide and side effects (side 0 = the player's).
fn read_field(copy: &mut Battle, me: &str) -> Result<PanelField> {
    let core = view::internal(copy);
    let f = &core.field;
    let mut field = PanelField {
        weather: f.weather.as_ref().map(|w| effect_of(w, &f.weather_state)),
        terrain: f.terrain.as_ref().map(|t| effect_of(t, &f.terrain_state)),
        field: f
            .pseudo_weathers
            .iter()
            .filter(|(id, _)| shown(id))
            .map(|(id, st)| effect_of(id, st))
            .collect(),
        sides: [Vec::new(), Vec::new()],
    };
    field.field.sort_by(|a, b| a.id.cmp(&b.id));
    let p = core.player_index_by_id(me)?;
    let our_side = core.player(p)?.side;
    for side in core.sides() {
        let k = usize::from(side.index != our_side);
        let mut list: Vec<PanelEffect> =
            side.conditions.iter().filter(|(id, _)| shown(id)).map(|(id, st)| effect_of(id, st)).collect();
        list.sort_by(|a, b| a.id.cmp(&b.id));
        field.sides[k] = list;
    }
    Ok(field)
}

/// The engine's move request for the player: (team position, can Mega Evolve, disabled per slot).
fn requested(copy: &Battle, me: &str) -> Vec<(usize, bool, Vec<bool>)> {
    match view::request(copy, me) {
        Ok(Some(battler::Request::Turn(t))) => t
            .active
            .iter()
            .map(|a| (a.team_position, a.can_mega_evolve, a.moves.iter().map(|m| m.disabled).collect()))
            .collect(),
        _ => Vec::new(),
    }
}

/// Mega Evolves `me`'s Pokémon at the places in `mask` on the copy (those that can): their places.
fn apply_mega(copy: &mut Battle, me: &str, mask: u8) -> Result<Vec<u8>> {
    if mask == 0 {
        return Ok(Vec::new());
    }
    let core = view::internal(copy);
    let p = core.player_index_by_id(me)?;
    let handles: Vec<MonHandle> = core.player(p)?.active_mon_handles().copied().collect();
    let mut ctx = core.context();
    let mut done = Vec::new();
    for h in handles {
        let mut mc = ctx.mon_context(h)?;
        let Some(place) = Mon::position_on_side(&mc) else { continue };
        if place >= 8 || mask & (1 << place) == 0 {
            continue;
        }
        if matches!(core_battle_actions::mega_evolve(&mut mc)?, EventResult::Advance) {
            done.push(place as u8);
        }
    }
    Ok(done)
}

/// Our Pokémon choosing now, each move against each Pokémon on the field. `wanted` = the
/// engine's request ([`requested`]), `places` = only these places (0 = all), `megas` = the places
/// whose Pokémon Mega Evolved on the copy.
fn read_choosers(
    copy: &mut Battle,
    me: &str,
    wanted: Vec<(usize, bool, Vec<bool>)>,
    places: u8,
    megas: &[u8],
) -> Result<Vec<PanelChooser>> {
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    let core = view::internal(copy);
    let p = core.player_index_by_id(me)?;
    let our_side = core.player(p)?.side;
    let ours: Vec<MonHandle> = core.player(p)?.mon_handles().cloned().collect();
    let field: Vec<MonHandle> = core.all_active_mon_handles().collect();
    let mut out = Vec::new();
    for (team_position, can_mega, disabled) in wanted {
        let core = view::internal(copy);
        let Some(user) = ours
            .iter()
            .copied()
            .find(|h| core.context().mon(*h).is_ok_and(|m| m.team_position == team_position && m.active))
        else {
            continue;
        };
        let (_, place, _) = where_is(copy, user, our_side)?;
        if places != 0 && (place >= 8 || places & (1 << place) == 0) {
            continue;
        }
        let mut chooser = chooser_moves(copy, user, our_side, &field, &disabled)?;
        chooser.can_mega = can_mega;
        chooser.mega = megas.contains(&chooser.place);
        out.push(chooser);
    }
    out.sort_by_key(|c| c.place);
    Ok(out)
}

/// The side (0 ours), place and game position of a Pokémon on the field.
fn where_is(copy: &mut Battle, h: MonHandle, our_side: usize) -> Result<(u8, u8, u8)> {
    let core = view::internal(copy);
    let mut ctx = core.context();
    let mc = ctx.mon_context(h)?;
    let side = u8::from(mc.mon().side != our_side);
    let place = Mon::position_on_side(&mc).unwrap_or(0) as u8;
    Ok((side, place, game_pos(side, place)))
}

/// One move slot as the panel needs it.
struct Slot {
    id: Id,
    name: String,
    pp: u8,
    max_pp: u8,
    target: MoveTarget,
    typ: Type,
    category: MoveCategory,
    power: u32,
    fixed: bool,
    /// A multi-hit move's fewest and most hits.
    hits: Option<(u8, u8)>,
    /// It goes through a substitute (a sound move: battler's `BypassSubstitute` flag).
    bypass_sub: bool,
}

/// What the user's ability does to a target's guards.
#[derive(Debug, Clone, Copy, Default)]
struct UserTraits {
    skill_link: bool,
    /// Infiltrator: every move goes through a substitute.
    infiltrator: bool,
}

/// The user's name, its move slots, and what its ability does ([`UserTraits`]).
fn slots_of(copy: &mut Battle, user: MonHandle) -> Result<(String, Vec<Slot>, UserTraits)> {
    let core = view::internal(copy);
    let mut ctx = core.context();
    let mut mc = ctx.mon_context(user)?;
    let ability = mon_states::effective_ability(&mut mc).map_or_default(|a| a.id.to_string());
    let traits = UserTraits { skill_link: ability == "skilllink", infiltrator: ability == "infiltrator" };
    let raw = mc.mon().volatile_state.move_slots.clone();
    let mut slots = Vec::new();
    for s in raw {
        // its type now: Weather Ball in rain, Hidden Power, an -ate ability
        let typ = core_battle_actions::move_type_for_display(&mut mc, &s.id).unwrap_or(s.typ);
        let Ok(mv) = mc.battle().dex.moves.get_by_id(&s.id) else { continue };
        let d = &mv.data;
        let hits = match d.multihit {
            Some(MultihitType::Static(n)) => Some((n, n)),
            Some(MultihitType::Range(a, b)) => Some((a, b)),
            None => None,
        };
        slots.push(Slot {
            fixed: d.damage.is_some() || FIXED_DAMAGE.contains(&s.id.as_ref()),
            id: s.id.clone(),
            name: s.name.clone(),
            pp: s.pp,
            max_pp: s.max_pp,
            target: s.target,
            typ,
            category: d.category,
            power: d.base_power,
            hits,
            bypass_sub: d.flags.contains(&MoveFlag::BypassSubstitute),
        });
    }
    Ok((mc.mon().name.clone(), slots, traits))
}

/// A target's guards: (behind a substitute, a Mimikyu still in disguise).
fn guards_of(copy: &mut Battle, h: MonHandle) -> Result<(bool, bool)> {
    let core = view::internal(copy);
    let mut ctx = core.context();
    let mut mc = ctx.mon_context(h)?;
    let disguise = mon_states::effective_ability(&mut mc).is_some_and(|a| a.id.as_ref() == "disguise")
        && matches!(mc.mon().volatile_state.species.as_ref(), "mimikyu" | "mimikyutotemdisguised");
    let sub = mc.mon().volatile_state.volatiles.contains_key(&Id::from_known("substitute"));
    Ok((sub, disguise))
}

fn chooser_moves(
    copy: &mut Battle,
    user: MonHandle,
    our_side: usize,
    field: &[MonHandle],
    disabled: &[bool],
) -> Result<PanelChooser> {
    let (_, place, pos) = where_is(copy, user, our_side)?;
    let (name, slots, traits) = slots_of(copy, user)?;
    // every other Pokémon on the field, where it stands, and its guards
    let mut others = Vec::new();
    for h in field.iter().copied().filter(|h| *h != user) {
        let (side, tplace, tpos) = where_is(copy, h, our_side)?;
        let (sub, disguise) = guards_of(copy, h)?;
        others.push((h, side, tplace, tpos, sub, disguise));
    }
    let mut moves = Vec::new();
    for (k, s) in slots.iter().enumerate() {
        let damaging = s.category != MoveCategory::Status;
        let spread = !s.target.has_single_target() && s.target.affects_mons_directly();
        // the substitute doesn't stop this move (sound moves, Infiltrator)
        let through = s.bypass_sub || traits.infiltrator;
        let mut targets = Vec::new();
        for &(h, side, tplace, tpos, sub, disguise) in &others {
            let reach = reaches(copy, user, h, s.target)?;
            let t = PanelTarget {
                side,
                place: tplace,
                pos: tpos,
                reach,
                eff: None,
                min: None,
                max: None,
                min_pct: None,
                max_pct: None,
                ko: false,
                can_ko: false,
                sub: false,
                breaks: false,
                can_break: false,
                // a status move the substitute stops (it hits the target itself)
                blocked: !damaging && reach && sub && !through && s.target.affects_mons_directly(),
                disguise: damaging && reach && disguise,
            };
            targets.push((h, t));
        }
        if damaging {
            let (min_hits, max_hits) = match (s.hits, traits.skill_link) {
                (Some((_, b)), true) => (Some(b), Some(b)),
                (Some((a, b)), false) => (Some(a), Some(b)),
                (None, _) => (None, None),
            };
            if spread {
                // one play hits every target the move reaches
                let low = play(copy, user, &s.id, None, false, min_hits, !through);
                let high = play(copy, user, &s.id, None, true, max_hits, !through);
                for (h, t) in targets.iter_mut() {
                    if t.reach && !t.disguise {
                        fill(t, *h, &low, &high);
                    }
                }
            } else {
                for (h, t) in targets.iter_mut() {
                    if !t.reach || t.disguise {
                        continue;
                    }
                    let low = play(copy, user, &s.id, Some(*h), false, min_hits, !through);
                    let high = play(copy, user, &s.id, Some(*h), true, max_hits, !through);
                    fill(t, *h, &low, &high);
                }
            }
        }
        moves.push(PanelMove {
            slot: k as u8,
            id: s.id.to_string(),
            name: s.name.clone(),
            typ: game_type(s.typ),
            type_name: format!("{:?}", s.typ),
            category: format!("{:?}", s.category).to_lowercase(),
            power: s.power,
            pp: s.pp,
            max_pp: s.max_pp,
            disabled: disabled.get(k).copied().unwrap_or(false),
            damaging,
            fixed: s.fixed,
            spread,
            target: format!("{:?}", s.target).to_lowercase(),
            targets: targets.into_iter().map(|(_, t)| t).collect(),
        });
    }
    Ok(PanelChooser { place, pos, name, can_mega: false, mega: false, moves })
}

/// Does `user`'s move of this target kind reach `target` (can be aimed at it, or hits it)?
/// battler's own rule: the relative location and the format's adjacency reach.
fn reaches(copy: &mut Battle, user: MonHandle, target: MonHandle, kind: MoveTarget) -> Result<bool> {
    let core = view::internal(copy);
    let reach = core.format.rules.numeric_rules.adjacency_reach;
    let mut ctx = core.context();
    let (tside, tpos) = {
        let tc = ctx.mon_context(target)?;
        (tc.mon().side, Mon::position_on_side(&tc))
    };
    let Some(tpos) = tpos else { return Ok(false) };
    let mc = ctx.mon_context(user)?;
    let rel = Mon::relative_location_of_target(&mc, tside, tpos)?;
    Ok(kind.is_affected(rel, reach))
}

/// Fills a target's numbers from the two plays (lowest roll / fewest hits, highest / most).
fn fill(
    t: &mut PanelTarget,
    h: MonHandle,
    low: &Result<Vec<(MonHandle, Hit)>>,
    high: &Result<Vec<(MonHandle, Hit)>>,
) {
    let get = |r: &Result<Vec<(MonHandle, Hit)>>| -> Option<Hit> {
        r.as_ref().ok().and_then(|v| v.iter().find(|(x, _)| *x == h).map(|(_, hit)| *hit))
    };
    let (Some(lo), Some(hi)) = (get(low), get(high)) else { return };
    if hi.illusion {
        return; // its numbers would give the disguise away
    }
    let pct = |d: u16| {
        if hi.max_hp == 0 { 0.0 } else { (1000.0 * f32::from(d) / f32::from(hi.max_hp)).round() / 10.0 }
    };
    if lo.immune || hi.immune {
        t.eff = Some(0.0);
        t.min = Some(0);
        t.max = Some(0);
        t.min_pct = Some(0.0);
        t.max_pct = Some(0.0);
        return;
    }
    if !hi.touched {
        return; // the move failed for some other reason: nothing to show
    }
    if let Some(m) = hi.modifier.or(lo.modifier) {
        t.eff = Some(2f32.powi(i32::from(m)));
    }
    let (min, max) = (lo.damage.min(hi.damage), hi.damage.max(lo.damage));
    if let Some(sub) = hi.sub_hp.filter(|&s| s > 0) {
        // against its substitute: the share of the substitute's HP, and whether it breaks
        let pct = |d: u16| (1000.0 * f32::from(d.min(sub)) / f32::from(sub)).round() / 10.0;
        t.sub = true;
        t.min = Some(min.min(sub));
        t.max = Some(max.min(sub));
        t.min_pct = Some(pct(min));
        t.max_pct = Some(pct(max));
        t.breaks = min >= sub;
        t.can_break = max >= sub;
        return;
    }
    t.min = Some(min);
    t.max = Some(max);
    t.min_pct = Some(pct(min));
    t.max_pct = Some(pct(max));
    t.ko = min > 0 && min >= hi.hp_before;
    t.can_ko = max > 0 && max >= hi.hp_before;
}

/// What one play of a move did to one Pokémon.
#[derive(Debug, Clone, Copy, Default)]
struct Hit {
    /// HP it lost to the move (all its hits; at most its HP).
    damage: u16,
    /// battler's type modifier for the hit (steps of ×2: −2 … 2).
    modifier: Option<i8>,
    /// An `immune` line named it (a type, Levitate, Water Absorb, Wonder Guard …).
    immune: bool,
    /// The move reached it at all (damage, immune, or a hit worked out).
    touched: bool,
    hp_before: u16,
    max_hp: u16,
    illusion: bool,
    /// Its substitute's HP, when the play took the substitute away to see what the move does to
    /// it (the damage is then what the substitute would take).
    sub_hp: Option<u16>,
}

/// Plays one move on a copy of the fair copy and reads what it did to each Pokémon on the field.
/// `max` = the highest damage roll (else the lowest); `hits` = a multi-hit move's hit count;
/// `unsub` = take every target's substitute away first (a move it would stop): the damage is then
/// what the substitute would take (battler's substitute takes the same damage calculation), and
/// a target's HP is raised to at least the substitute's so the cap at its HP can't hide a break.
#[allow(clippy::too_many_arguments)]
fn play(
    fair: &Battle,
    user: MonHandle,
    move_id: &Id,
    target: Option<MonHandle>,
    max: bool,
    hits: Option<u8>,
    unsub: bool,
) -> Result<Vec<(MonHandle, Hit)>> {
    let t0 = Instant::now();
    let mut copy = fair.try_clone()?;
    let core = view::internal(&mut copy);
    core.prng = Box::new(PanelDice);
    core.engine_options.randomize_base_damage =
        if max { CoreBattleEngineRandomizeBaseDamage::Max } else { CoreBattleEngineRandomizeBaseDamage::Min };
    let field: Vec<MonHandle> = core.all_active_mon_handles().filter(|h| *h != user).collect();
    let turn = core.turn();
    let mut ctx = core.context();
    // before: each one's HP (a KO = the damage reaches it)
    let mut before = Vec::new();
    let substitute = Id::from_known("substitute");
    for h in &field {
        let mut sub_hp = None;
        if unsub {
            let m = ctx.mon_mut(*h)?;
            if let Some(state) = m.volatile_state.volatiles.remove(&substitute) {
                let hp = state.get("hp").cloned().and_then(|v| v.integer_u16().ok()).unwrap_or(m.max_hp / 4);
                m.hp = m.hp.max(hp.min(m.max_hp));
                sub_hp = Some(hp);
            }
        }
        let m = ctx.mon(*h)?;
        before.push((*h, m.hp, m.max_hp, m.volatile_state.illusion.is_some(), sub_hp));
    }
    // A sleeping user: the numbers are for the move as it would hit if it wakes up. (battler's
    // Sleep also stops a sleeping user's move at each target's TryHit unless it's `sleepusable`,
    // which `preventable: false` doesn't skip: every target came out "immune", ×0, 0%.) Only
    // Sleep goes: a burn still halves physical damage, so other statuses stay.
    {
        let m = ctx.mon_mut(user)?;
        if m.status.as_ref().is_some_and(|s| s.as_ref() == "slp") {
            m.status = None;
            m.status_state = Default::default();
        }
    }
    let handle = CoreBattle::register_active_move_by_id(&mut ctx, move_id, user)?;
    {
        let m = ctx.active_move_mut(handle)?;
        m.data.ignore_accuracy = true;
        if let Some(n) = hits {
            m.data.multihit = Some(MultihitType::Static(n));
        }
    }
    {
        let mut mc = ctx.mon_context(user)?;
        // (not preventable: paralysis, sleep, flinching don't stop it here)
        let options = UseActiveMoveOptions { external: false, directly_used: true, preventable: Some(false) };
        core_battle_actions::use_active_move(&mut mc, handle, target, None, options)
            .context("playing the move")?;
    }
    let mv = ctx.active_move(handle)?.clone();
    let mut read = Vec::new();
    for (h, hp_before, max_hp, illusion, sub_hp) in before {
        let mon = ctx.mon(h)?;
        let damage: u16 = mon
            .volatile_state
            .received_attacks
            .iter()
            .filter(|a| a.source == user && a.turn == turn)
            .map(|a| a.damage)
            .sum();
        let substitute = mon.volatile_state.volatiles.contains_key(&Id::from_known("substitute"));
        read.push((h, damage, hp_before, max_hp, illusion, substitute, sub_hp));
    }
    if std::env::var_os("DUO_PANEL_DEBUG").is_some() {
        eprintln!("play {move_id} max={max} took {:.3} ms", t0.elapsed().as_secs_f64() * 1000.0);
    }
    let mut out = Vec::new();
    for (h, damage, hp_before, max_hp, illusion, substitute, sub_hp) in read {
        let hit = mv.hit_data(h);
        let modifier = hit.map(|d| d.type_modifier);
        // The move got as far as hitting (battler notes each target's HP when the hits start,
        // after the user-side checks: Fake Out's first turn, …) but did nothing to this one: a
        // type or ability immunity (Levitate, Water Absorb, Wonder Guard …), unless the move's
        // own condition stopped it (Sucker Punch) or a substitute took it.
        let reached = mv.target_original_hps.contains_key(&h);
        let immune = damage == 0 && reached && !CONDITIONAL.contains(&move_id.as_ref()) && !substitute;
        let touched = immune || damage > 0;
        out.push((
            h,
            Hit {
                damage,
                modifier: if damage > 0 { modifier } else { None },
                immune,
                touched,
                hp_before,
                max_hp,
                illusion,
                sub_hp,
            },
        ));
    }
    Ok(out)
}

/// battler's id for a name ("Tough Claws" → "toughclaws").
fn view_id(name: &str) -> String {
    duo_engine::ai::seen::to_id(name)
}
