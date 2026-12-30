//! The Foe AI's view of a battle: a copy of it in which the other side is only what was seen.
//!
//! The AI never looks at the real battle. It takes an exact copy (`Battle::try_clone`) and,
//! before reading anything from it, makes the copy fair ([`fair_copy`]):
//!
//! - **new random numbers**: the copy's random number generator is replaced by one from the
//!   AI's own seed, so playing ahead can't see the real battle's coming rolls (damage rolls,
//!   critical hits, misses, who goes first on a speed tie);
//! - **the other side's hidden details become guesses**: a move it hasn't used is replaced by a
//!   likely one for its types ([`guess_moves`]); an item that hasn't shown itself is taken
//!   away; an ability that hasn't shown itself becomes the species' first ability; EVs become 0,
//!   the nature neutral, IVs 31 (every Duotone Pokémon has max IVs, so that's public), and the
//!   stats are worked out again from those (HP kept as the same share of the bar, which the
//!   player's screen shows anyway); its affixes (Engine 9) only the ones that showed themselves.
//!
//! What the AI may read is then simply "anything in the fair copy": its own side exactly (it
//! knows its own team), the other side as seen + guessed. Its Pokémon that never came out are
//! still in the copy but the AI never counts them (`State::mons` marks them `seen: false`).
//! The other side's choice for this turn is never in the copy: the host asks the AI before it
//! sends the player's choice to the engine (`host.rs` `turn`).

use anyhow::{Context as _, Result};
use battler::Identifiable;
use battler::battle::{
    CoreBattle, MonHandle, MoveSlot, RecalculateStatsHpPolicy, core_battle_actions, mon_states,
};
use battler::{BoostTable, Id, MoveCategory, MoveTarget, Nature, StatTable, Type};
use battler_prng::RealPseudoRandomNumberGenerator;

use super::seen::Seen;
use crate::Battle;
use crate::affixes::BattlerId;

/// One move as the AI sees it (from battler's move data).
#[derive(Debug, Clone)]
pub struct MoveInfo {
    pub id: String,
    pub pp: u8,
    pub disabled: bool,
    pub category: MoveCategory,
    pub typ: Type,
    pub power: u32,
    /// 0.0–1.0 (1.0 for moves that never miss).
    pub accuracy: f32,
    pub priority: i8,
    pub target: MoveTarget,
    /// The major status it gives its target ("par", "slp", "brn", "psn", "tox", "frz").
    pub status: Option<String>,
    /// A volatile condition it gives (confusion, followme, helpinghand, protect, …).
    pub volatile: Option<String>,
    /// Stat stages it raises on its user (Swords Dance +2 atk = 2), summed.
    pub self_boost: i32,
    /// Stat stages it changes on its target (Growl −1 = −1), summed.
    pub target_boost: i32,
    /// Heals its user (Recover, Roost) by this share of max HP.
    pub heal: f32,
    /// A field effect it sets: weather, Trick Room, Tailwind, screens (battler ids).
    pub field: Option<String>,
    /// Fixed damage (Seismic Toss, Dragon Rage), when it has one.
    pub fixed_damage: Option<u16>,
    pub drain: f32,
}

impl MoveInfo {
    pub fn damaging(&self) -> bool {
        self.category != MoveCategory::Status
    }
}

/// One Pokémon as the AI sees it.
#[derive(Debug, Clone)]
pub struct MonView {
    pub handle: MonHandle,
    /// 0 = the AI's own side, 1 = the other side.
    pub side: usize,
    pub name: String,
    pub species: String,
    pub team_position: usize,
    /// Its place on the field (0 = left / only), if it's out.
    pub active: Option<usize>,
    pub hp: u16,
    pub max_hp: u16,
    pub status: Option<String>,
    pub types: Vec<Type>,
    pub stats: StatTable,
    pub boosts: BoostTable,
    pub level: u8,
    pub ability: String,
    pub item: Option<String>,
    pub moves: Vec<MoveInfo>,
    /// The AI knows this one exists (its own, or the other side's once it came out).
    pub seen: bool,
    /// Turns it has been out (Fake Out works on the first).
    pub active_turns: u32,
    /// Volatile conditions on it (substitute, protect, confusion, …).
    pub volatiles: Vec<String>,
}

impl MonView {
    pub fn fainted(&self) -> bool {
        self.hp == 0
    }
    pub fn hp_frac(&self) -> f32 {
        if self.max_hp == 0 { 0.0 } else { self.hp as f32 / self.max_hp as f32 }
    }
}

/// The battle as the AI sees it (read from its fair copy).
#[derive(Debug, Clone)]
pub struct State {
    pub mons: Vec<MonView>,
    pub weather: Option<String>,
    pub terrain: Option<String>,
    /// Trick Room and other field-wide effects.
    pub pseudo_weather: Vec<String>,
    /// Each side's conditions (Tailwind, Reflect, …): [ours, theirs].
    pub side_conditions: [Vec<String>; 2],
    pub turn: u64,
    /// Places per side (1 singles, 2 doubles, 3 triples): targets are needed from 2.
    pub places: usize,
}

impl State {
    pub fn side(&self, side: usize) -> impl Iterator<Item = &MonView> {
        self.mons.iter().filter(move |m| m.side == side)
    }
    pub fn active(&self, side: usize) -> impl Iterator<Item = &MonView> {
        self.side(side).filter(|m| m.active.is_some() && !m.fainted())
    }
    pub fn at(&self, side: usize, place: usize) -> Option<&MonView> {
        self.side(side).find(|m| m.active == Some(place))
    }
}

/// The battle inside a [`Battle`], for code that reads or plays a copy of it (the Foe AI here,
/// the battle panel's matchups in `duo-engine-host` `panel.rs`). Use it on copies only.
pub fn internal<'a, 'd>(battle: &'a mut Battle<'d>) -> &'a mut CoreBattle<'d> {
    &mut battle.inner.internal
}

/// battler's names for the affixes of each of a player's Pokémon, in team order: the grade and the
/// EVs each one fights with ([`crate::affixes::BattlerId`]). **Not part of the AI's view and not
/// for the game: a look inside for tests and a debugging dump** (the screens ask
/// [`crate::affixes::Affixes::strengths`]); it is here because [`internal`], the one door into
/// battler's own battle, is. Use it on copies only.
pub fn affix_ids(battle: &mut Battle, player: &str) -> Result<Vec<Vec<String>>> {
    let core = internal(battle);
    let index = core.player_index_by_id(player)?;
    let handles: Vec<MonHandle> = core.player(index)?.mon_handles().cloned().collect();
    let mut ctx = core.context();
    let mut out = Vec::new();
    for handle in handles {
        let mc = ctx.mon_context(handle)?;
        out.push(mc.mon().affixes.iter().map(ToString::to_string).collect());
    }
    Ok(out)
}

/// Replaces the battle's random numbers with the AI's own (a new generator from `seed`).
pub fn reseed(battle: &mut Battle, seed: u64) {
    internal(battle).prng = Box::new(RealPseudoRandomNumberGenerator::new(Some(seed)));
}

/// "The likely outcome" dice for playing ahead: a generator that always gives the same number,
/// 250. battler asks for a chance as `next() % d < n`, so with 250 every move with better than
/// 50% accuracy hits, nothing rarer than half the time happens (no critical hits, no 30% side
/// effects, no Quick Claw), and a damage roll (`% 16`) is 10 of 16, about 90% of the top roll.
/// One play-ahead then shows what *usually* happens, the same every time: the AI compares its
/// choices without luck in the way (one lucky critical hit made a bad choice look best).
#[derive(Clone)]
struct LikelyDice;

impl battler_prng::PseudoRandomNumberGenerator for LikelyDice {
    fn initial_seed(&self) -> u64 {
        250
    }
    fn next(&mut self) -> u64 {
        250
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn try_clone_box(&self) -> Option<Box<dyn battler_prng::PseudoRandomNumberGenerator>> {
        Some(Box::new(self.clone()))
    }
}

/// Gives the battle "the likely outcome" dice ([`LikelyDice`]): for copies the AI plays ahead on.
pub fn likely_dice(battle: &mut Battle) {
    internal(battle).prng = Box::new(LikelyDice);
}

/// A strong-ish, common move of each type, in two strengths (below level 25 / from 25): what
/// the AI guesses a Pokémon knows when it hasn't seen its moves. (Names are battler's.)
fn type_moves(typ: Type) -> [&'static str; 2] {
    match typ {
        Type::Normal => ["Headbutt", "Body Slam"],
        Type::Fire => ["Ember", "Flamethrower"],
        Type::Water => ["Water Gun", "Surf"],
        Type::Grass => ["Razor Leaf", "Energy Ball"],
        Type::Electric => ["Thunder Shock", "Thunderbolt"],
        Type::Ice => ["Ice Shard", "Ice Beam"],
        Type::Fighting => ["Karate Chop", "Brick Break"],
        Type::Poison => ["Poison Sting", "Sludge Bomb"],
        Type::Ground => ["Mud-Slap", "Earth Power"],
        Type::Flying => ["Wing Attack", "Air Slash"],
        Type::Psychic => ["Confusion", "Psychic"],
        Type::Bug => ["Bug Bite", "X-Scissor"],
        Type::Rock => ["Rock Throw", "Rock Slide"],
        Type::Ghost => ["Shadow Sneak", "Shadow Ball"],
        Type::Dragon => ["Dragon Breath", "Dragon Pulse"],
        Type::Dark => ["Bite", "Crunch"],
        Type::Steel => ["Metal Claw", "Iron Head"],
        Type::Fairy => ["Fairy Wind", "Moonblast"],
        _ => ["Tackle", "Body Slam"],
    }
}

/// The moves the AI guesses for a Pokémon whose moves it hasn't all seen, never one it has
/// already seen: one common move of each of its types and a Normal one at its level's strength,
/// then the other strength ([`type_moves`]). (Guessing the strongest moves its species learns by
/// its level, from battler's learnsets, played worse: 59% against the Route level over 120
/// battles, these 69%. The newest games' learnsets overstate what a Duotone trainer's Pokémon
/// know, so the AI played scared.)
pub fn guess_moves(types: &[Type], level: u8, known: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let strong = usize::from(level >= 25);
    for pass in [strong, 1 - strong] {
        for t in types.iter().chain([Type::Normal].iter()) {
            let id = super::seen::to_id(type_moves(*t)[pass]);
            if !known.contains(&id) && !out.contains(&id) {
                out.push(id);
            }
        }
    }
    out
}

/// The fair copy: an exact copy with new random numbers and the other side's hidden details
/// replaced by guesses (module docs). `other` = the other side's player id.
pub fn fair_copy<'d>(battle: &Battle<'d>, other: &str, seen: &Seen, seed: u64) -> Result<Battle<'d>> {
    let mut copy = battle.try_clone()?;
    reseed(&mut copy, seed);
    mask(&mut copy, other, seen)?;
    Ok(copy)
}

/// The other side's hidden details → guesses (in place; [`fair_copy`]).
fn mask(copy: &mut Battle, other: &str, seen: &Seen) -> Result<()> {
    let core = internal(copy);
    let player = core.player_index_by_id(other)?;
    let handles: Vec<MonHandle> = core.player(player)?.mon_handles().cloned().collect();
    let mut ctx = core.context();
    for handle in handles {
        let mut mc = ctx.mon_context(handle)?;
        let name = mc.mon().name.clone();
        let known = seen.get(other, &name);
        // --- moves: the seen ones stay, the others become guesses ---
        let types = mon_states::effective_types(&mut mc);
        let level = mc.mon().level;
        let seen_moves: Vec<String> = known.moves.iter().cloned().collect();
        let mut guesses = guess_moves(&types, level, &seen_moves).into_iter();
        let slots = mc.mon().volatile_state.move_slots.clone();
        let mut new_slots = Vec::new();
        for slot in slots {
            if known.moves.contains(slot.id.as_ref()) {
                new_slots.push(slot);
                continue;
            }
            let Some(guess) = guesses.next() else { continue };
            new_slots.push(guessed_slot(&mc, &guess)?);
        }
        // How many moves it knows doesn't show either (a young Pokémon may know only two):
        // always four, the missing ones guessed too (Engine 14: found by the Pick four test).
        while new_slots.len() < 4 {
            let Some(guess) = guesses.next() else { break };
            new_slots.push(guessed_slot(&mc, &guess)?);
        }
        mc.mon_mut().volatile_state.move_slots = new_slots.clone();
        mc.mon_mut().base_move_slots = new_slots;
        // --- item: only one that showed itself ---
        match &known.item {
            Some(_) => {} // seen (or seen gone): the copy already has the truth the player saw
            None => mc.mon_mut().item = None,
        }
        // --- ability: the species' first one unless it showed itself ---
        if known.ability.is_none() {
            let species = mc.mon().volatile_state.species.clone();
            let first = mc.battle().dex.species.get_by_id(&species)?.data.abilities.first().cloned();
            if let Some(first) = first {
                let id = Id::from(first.as_str());
                mc.mon_mut().base_ability = id.clone();
                mc.mon_mut().volatile_state.ability_slot.ability.id = id;
                mc.mon_mut().volatile_state.ability_slot.ability.sub_abilities.clear();
            }
        }
        // --- affixes (Engine 9): only the ones that showed themselves (its rarity is public:
        // the tier word shows when it comes out, but not which affixes it has). One that showed
        // itself is known with its grade, as the player sees it, but not with what the Pokémon's
        // EVs add to it: those are a guess like its stats' (none) ---
        let had = std::mem::take(&mut mc.mon_mut().affixes);
        for id in had {
            let Some(shown) = fair_affix(id.as_ref(), &known.affixes) else { continue };
            let shown = Id::from(shown.to_string());
            if shown != id
                && let Some(state) = mc.mon_mut().affix_states.remove(&id)
            {
                mc.mon_mut().affix_states.insert(shown.clone(), state);
            }
            mc.mon_mut().affixes.push(shown);
        }
        // (base stats an affix gives, the Prodigy's, are as hidden as the affix: they come with the
        // Pokémon's own ID, which nobody on the other side sees)
        mc.mon_mut().base_stats = None;
        // --- stats: max IVs (public), no EVs, a neutral nature (guesses) ---
        let fainted = mc.mon().hp == 0;
        mc.mon_mut().evs = StatTable::default();
        mc.mon_mut().ivs = StatTable { hp: 31, atk: 31, def: 31, spa: 31, spd: 31, spe: 31 };
        mc.mon_mut().nature = Nature::Hardy;
        let _ = battler::battle::Mon::recalculate_stats(
            &mut mc,
            RecalculateStatsHpPolicy::KeepHealthRatio { silent: true },
        );
        if fainted {
            mc.mon_mut().hp = 0;
        } else if mc.mon().hp == 0 {
            mc.mon_mut().hp = 1;
        }
    }
    CoreBattle::invalidate_effect_caches(&mut ctx)?;
    // The player's request was made with the real moves (battler keeps it): make it again from
    // the guessed ones, or the AI would read the real moves off it.
    let mut pc = ctx.player_context(player)?;
    if let Some(battler::Request::Turn(_)) = pc.player().active_request() {
        let active: Vec<MonHandle> = pc.player().active_mon_handles().cloned().collect();
        let mut requests = Vec::new();
        for mon in active {
            requests.push(battler::battle::Mon::move_request(&mut pc.mon_context(mon)?)?);
        }
        pc.player_mut().make_request(battler::Request::Turn(battler::TurnRequest { active: requests }));
    }
    Ok(())
}

/// A move slot for a guessed move (full PP).
fn guessed_slot(mc: &battler::battle::MonContext, guess: &str) -> Result<MoveSlot> {
    let mv = mc.battle().dex.moves.get_by_id(&Id::from(guess))?;
    let data = &mv.data;
    Ok(MoveSlot::new(mv.id().clone(), data.name.clone(), data.pp, data.pp, data.target, data.primary_type))
}

/// A fraction as a decimal (battler keeps 1/2 as numbers).
fn frac(f: battler::Fraction<u16>) -> f32 {
    f32::from(f.numerator()) / f32::from(f.denominator().max(1))
}

fn move_info(core: &CoreBattle, id: &Id, pp: u8, disabled: bool) -> Option<MoveInfo> {
    let mv = core.dex.moves.get_by_id(id).ok()?;
    let d = &mv.data;
    let hit = d.hit_effect.as_ref();
    let user = d.user_effect.as_ref();
    let boost_sum = |b: Option<&BoostTable>| {
        b.map_or(0, |b| (b.atk + b.def + b.spa + b.spd + b.spe + b.acc + b.eva) as i32)
    };
    let on_user = matches!(d.target, MoveTarget::User | MoveTarget::AllySide | MoveTarget::AllyTeam);
    let (self_boost, target_boost) = if on_user {
        (boost_sum(hit.and_then(|h| h.boosts.as_ref())) + boost_sum(user.and_then(|h| h.boosts.as_ref())), 0)
    } else {
        (boost_sum(user.and_then(|h| h.boosts.as_ref())), boost_sum(hit.and_then(|h| h.boosts.as_ref())))
    };
    let heal = if on_user { hit.and_then(|h| h.heal_percent).map_or(0.0, frac) } else { 0.0 };
    let field = hit.and_then(|h| {
        h.weather.clone().or(h.pseudo_weather.clone()).or(h.side_condition.clone()).or(h.terrain.clone())
    });
    Some(MoveInfo {
        id: mv.id().to_string(),
        pp,
        disabled,
        category: d.category,
        typ: d.primary_type,
        power: d.base_power,
        accuracy: match d.accuracy {
            battler::Accuracy::Chance(n) => f32::from(n) / 100.0,
            battler::Accuracy::Exempt => 1.0,
        },
        priority: d.priority,
        target: d.target,
        status: hit.and_then(|h| h.status.clone()),
        volatile: hit
            .and_then(|h| h.volatile_status.clone())
            .or(user.and_then(|h| h.volatile_status.clone())),
        self_boost,
        target_boost,
        heal,
        field: field.map(|f| super::seen::to_id(&f)),
        fixed_damage: d.damage,
        drain: d.drain_percent.map_or(0.0, frac),
    })
}

/// Reads the AI's view out of its fair copy. `me` = the AI's player id, `other` = the other
/// side's; `seen` says which of the other side's Pokémon the AI knows exist.
pub fn read_state(copy: &mut Battle, me: &str, other: &str, seen: &Seen) -> Result<State> {
    let core = internal(copy);
    let ids = [me, other];
    let mut mons = Vec::new();
    let mut plan = Vec::new();
    for (side, id) in ids.iter().enumerate() {
        let p = core.player_index_by_id(id)?;
        for h in core.player(p)?.mon_handles() {
            plan.push((side, *h));
        }
    }
    let mut ctx = core.context();
    for (side, handle) in plan {
        let mut mc = ctx.mon_context(handle)?;
        let types = mon_states::effective_types(&mut mc);
        let ability = mon_states::effective_ability(&mut mc).map_or_default(|a| a.id.to_string());
        let item = mon_states::effective_item(&mut mc).map(|i| i.to_string());
        let mon = mc.mon();
        let name = mon.name.clone();
        let mut moves = Vec::new();
        for slot in &mon.volatile_state.move_slots {
            if let Some(info) = move_info(mc.battle(), &slot.id, slot.pp, slot.disabled) {
                moves.push(info);
            }
        }
        let seen_it = side == 0 || seen.get(ids[side], &name).appeared;
        let mon = mc.mon();
        mons.push(MonView {
            handle,
            side,
            name,
            species: mon.volatile_state.species.to_string(),
            team_position: mon.team_position,
            active: if mon.active { mon.active_position } else { None },
            hp: mon.hp,
            max_hp: mon.max_hp,
            status: mon.status.as_ref().map(std::string::ToString::to_string),
            types,
            stats: mon.volatile_state.stats.clone(),
            boosts: mon.volatile_state.boosts.clone(),
            level: mon.level,
            ability,
            item,
            moves,
            seen: seen_it,
            active_turns: mon.active_turns,
            volatiles: mon.volatile_state.volatiles.keys().map(std::string::ToString::to_string).collect(),
        });
    }
    let core = ctx.battle();
    let mut side_conditions: [Vec<String>; 2] = [Vec::new(), Vec::new()];
    for (s, id) in ids.iter().enumerate() {
        let p = core.player_index_by_id(id)?;
        let side = core.player(p)?.side;
        side_conditions[s] =
            core.side(side)?.conditions.keys().map(std::string::ToString::to_string).collect();
    }
    Ok(State {
        mons,
        weather: core.field.weather.as_ref().map(std::string::ToString::to_string),
        terrain: core.field.terrain.as_ref().map(std::string::ToString::to_string),
        pseudo_weather: core.field.pseudo_weathers.keys().map(std::string::ToString::to_string).collect(),
        side_conditions,
        turn: core.turn(),
        places: match core.format.battle_type {
            battler::BattleType::Singles => 1,
            battler::BattleType::Triples => 3,
            _ => 2,
        },
    })
}

/// Whether this Pokémon could Mega Evolve once it is out: its own stone in hand (for Rayquaza its
/// move known), Mega Evolution on in this battle and not used yet. battler answers only for a
/// Pokémon on the field, so it stands there for the question: for the AI's copies only, like
/// everything here.
pub fn could_mega_evolve(copy: &mut Battle, mon: MonHandle) -> Result<bool> {
    let mut ctx = internal(copy).context();
    let mut mc = ctx.mon_context(mon)?;
    let out = std::mem::replace(&mut mc.mon_mut().active, true);
    let mega = core_battle_actions::can_mega_evolve(&mut mc);
    mc.mon_mut().active = out;
    Ok(mega?.is_some())
}

/// The type chart: how well `attack` hits a Pokémon of `defence` types (0, 0.25 … 4).
pub fn effectiveness(battle: &mut Battle, attack: Type, defence: &[Type]) -> f32 {
    let core = internal(battle);
    // (battler's check is true when the move does nothing: Ground into a Flying type)
    if core.check_type_immunity(attack, defence) {
        return 0.0;
    }
    let steps: i32 = defence.iter().map(|d| i32::from(core.check_type_effectiveness(attack, *d))).sum();
    2f32.powi(steps)
}

/// Each player's request for this moment (what they may choose), typed.
pub fn request(battle: &Battle, player: &str) -> Result<Option<battler::Request>> {
    battle.inner.request_for_player(player).context("request")
}

/// An affix of the other side as the fair copy keeps it: `None` when it hasn't shown itself (its
/// key isn't in `shown`), else battler's name for it at its grade without EVs
/// ([`crate::affixes::BattlerId`]).
fn fair_affix<'a>(id: &'a str, shown: &std::collections::HashSet<String>) -> Option<BattlerId<'a>> {
    let name = BattlerId::parse(id)?;
    if !shown.contains(name.key) {
        return None;
    }
    Some(match (crate::affixes::table().by_key(name.key), name.grade) {
        // (`of` gives the grade it always had its old name)
        (Some(def), Some(grade)) => BattlerId::of(def, grade, 0),
        _ => BattlerId { evs: 0, ..name },
    })
}
