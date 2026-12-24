//! The draw itself: [`Rules::open`], [`Rules::refresh`] and [`Rules::describe`].
//!
//! `Rules` was checked as it was read (`rules.rs`), so every range here can be filled.

use std::ops::RangeInclusive;

use anyhow::{Context, Result, ensure};

use crate::dice::{Dice, ranked};
use crate::rules::{Catchable, Entry, Look, MAX_LEVEL, RoomKind, Rules, by_id, in_use};
use crate::way;
use crate::{BossId, Caught, Find, NoRift, Player, RestRoom, Rift, Room, Ticket, Trainer, Wild};

/// How many Rolls a Rift can have, and the levels it can stand at.
const ROLLS: RangeInclusive<u8> = 1..=3;
const CAPS: RangeInclusive<u8> = 1..=MAX_LEVEL;

fn check_player(player: &Player) -> Result<(), NoRift> {
    let possible = ROLLS.contains(&player.rolls) && CAPS.contains(&player.cap);
    if possible { Ok(()) } else { Err(NoRift::Impossible) }
}

impl Rules {
    /// The story flags the spots ask about: the caller reads these and gives [`Player::flags`] the
    /// ones that are set.
    pub fn flags_asked(&self) -> Vec<u16> {
        in_use(&self.spots).filter_map(|spot| spot.flag).collect()
    }

    /// Today's Rift for this player, as far as it depends on them.
    pub fn open(&self, day: u32, player: &Player) -> Result<Ticket, NoRift> {
        check_player(player)?;
        let reached = in_use(&self.spots)
            .filter(|s| player.badges.count_ones() >= u32::from(s.badges))
            .filter(|s| s.flag.is_none_or(|flag| player.flags.contains(&flag)))
            .collect();
        let spot = ranked(day, "spot", reached, |s| s.id).first().ok_or(NoRift::NoSpot)?.id;
        let boss = self.draw_boss(day, player.cap, player)?;
        Ok(Ticket { day, cap: player.cap, rolls: player.rolls, spot, boss })
    }

    /// The ticket as the player goes in, while it is unused: the same place and boss, at the level
    /// and with the Rolls the player has now (a badge may have been won since the morning). Another boss
    /// comes only when this one has been caught since it was drawn (in a partner's Rift).
    /// PROVISIONAL (docs/RIFTS_PLAN.md question 11). Not for a Rift already entered: that one stays.
    pub fn refresh(&self, ticket: Ticket, player: &Player) -> Result<Ticket, NoRift> {
        check_player(player)?;
        self.check_ticket(&ticket).map_err(|_| NoRift::Impossible)?;
        let gone = match ticket.boss {
            BossId::Leader(_) => false,
            BossId::Legendary(id) => Caught::has(player.caught.legendaries, id),
            BossId::Star(id) => Caught::has(player.caught.stars, id),
        };
        let boss = if gone { self.draw_boss(ticket.day, player.cap, player)? } else { ticket.boss };
        Ok(Ticket { cap: player.cap, rolls: player.rolls, boss, ..ticket })
    }

    /// First who would come from each pool, then which pool (an empty one has no weight).
    fn draw_boss(&self, day: u32, cap: u8, player: &Player) -> Result<BossId, NoRift> {
        let first = |ids: Vec<u8>| ranked(day, "boss", ids, |&id| id).first().copied();
        let uncaught = |list: &[Catchable], caught: u64| {
            let left = in_use(list).filter(|c| c.from_cap <= cap && !Caught::has(caught, c.id));
            first(left.map(Entry::id).collect())
        };
        let beaten = in_use(&self.boss.leaders).filter(|l| player.badges >> (l.id - 1) & 1 == 1);
        let weights = &self.boss.weights;
        // Rust note: `BossId::Leader` without its number is a function that makes one from a number,
        // so `map` can use it as it is.
        let pools = [
            (weights.leader, first(beaten.map(Entry::id).collect()).map(BossId::Leader)),
            (
                weights.legendary,
                uncaught(&self.boss.legendaries, player.caught.legendaries).map(BossId::Legendary),
            ),
            (weights.star, uncaught(&self.boss.stars, player.caught.stars).map(BossId::Star)),
        ];
        Dice::new(day, "boss pool")
            .weighted(&pools, |(weight, boss)| if boss.is_some() { *weight } else { 0 })
            .and_then(|pool| pools[pool].1)
            .ok_or(NoRift::NoBoss)
    }

    /// The whole Rift of a ticket. An error only for a ticket this file's rules couldn't have
    /// given (one from a newer version, or damaged).
    pub fn describe(&self, ticket: &Ticket) -> Result<Rift> {
        self.check_ticket(ticket)?;
        let day = ticket.day;
        let look = self.draw_look(day);
        let kinds = self.draw_rooms(day, look);
        let styles = ranked(day, "archetype", in_use(&self.archetypes).collect(), |a| a.id);
        let mut rooms: Vec<Room> =
            kinds.iter().map(|kind| Room { id: kind.id, trainers: Vec::new(), finds: Vec::new() }).collect();
        self.place_trainers(ticket, &kinds, &mut rooms);
        self.place_finds(ticket, &kinds, &mut rooms);
        let fork = midpoint(rooms.len());
        let (way, at) = way::draw(day, rooms.len(), fork);
        let rest = self.rest_of(look).expect("a rest room for every look (rules.rs)");
        Ok(Rift {
            ticket: *ticket,
            look: look.id,
            archetype: styles[0].id,
            way,
            rest: RestRoom { id: rest.id, beside: fork as u8, at },
            rolls_after: rolls_after(rooms.len(), usize::from(ticket.rolls)),
            rooms,
            wild: self.draw_wild(ticket, look),
            boss_levels: self.boss_levels(ticket),
        })
    }

    fn check_ticket(&self, ticket: &Ticket) -> Result<()> {
        ensure!(ROLLS.contains(&ticket.rolls), "a Rift with {} Rolls", ticket.rolls);
        ensure!(CAPS.contains(&ticket.cap), "a Rift at cap {}", ticket.cap);
        by_id(&self.spots, ticket.spot).with_context(|| format!("no spot {}", ticket.spot))?;
        let known = match ticket.boss {
            BossId::Leader(id) => by_id(&self.boss.leaders, id).is_some(),
            BossId::Legendary(id) => by_id(&self.boss.legendaries, id).is_some(),
            BossId::Star(id) => by_id(&self.boss.stars, id).is_some(),
        };
        ensure!(known, "no boss {:?}", ticket.boss);
        Ok(())
    }

    /// What the day's Rift looks like: the same for everyone, with dice of its own, so a look more or less
    /// changes only the days it comes on or leaves.
    fn draw_look(&self, day: u32) -> &Look {
        // (one is always in use: rules.rs)
        ranked(day, "look", in_use(&self.looks).collect(), |look| look.id)[0]
    }

    /// The day's rooms on the way in walking order, all of its look, no room twice.
    fn draw_rooms<'a>(&'a self, day: u32, look: &'a Look) -> Vec<&'a RoomKind> {
        let mut dice = Dice::new(day, "rooms");
        let count = dice.within(self.size.rooms_on_the_way());
        let grass = dice.within(self.size.grass_rooms);
        // Rust note: `partition` splits a list in two by a yes / no question.
        let (with_grass, bare): (Vec<_>, Vec<_>) =
            ranked(day, "room", self.rooms_of(look).collect(), |r| r.id).into_iter().partition(|r| r.grass);
        let mut rooms: Vec<_> = with_grass.into_iter().take(usize::from(grass)).collect();
        rooms.extend(bare.into_iter().take(usize::from(count - grass)));
        dice.shuffle(&mut rooms);
        rooms
    }

    fn place_trainers(&self, ticket: &Ticket, kinds: &[&RoomKind], rooms: &mut [Room]) {
        let mut dice = Dice::new(ticket.day, "trainers");
        let count = dice.within(self.size.trainers);
        let team = usize::from(self.team_size_at(ticket.cap));
        let foe = self.levels.foe;
        for (room, place) in draw_places(&mut dice, kinds, |r| r.trainers, count) {
            let mut levels: Vec<u8> = (0..team).map(|_| level(ticket.cap, dice.within(foe))).collect();
            levels[team - 1] = level(ticket.cap, foe[1]);
            levels.sort_unstable();
            rooms[room].trainers.push(Trainer { place, levels });
        }
    }

    fn place_finds(&self, ticket: &Ticket, kinds: &[&RoomKind], rooms: &mut [Room]) {
        let mut dice = Dice::new(ticket.day, "finds");
        let count = dice.within(self.find_count_at(ticket.cap));
        let pool = self.finds_at(ticket.cap);
        for (room, place) in draw_places(&mut dice, kinds, |r| r.finds, count) {
            let find = pool[dice.weighted(&pool, |f| f.weight).expect("a find at every cap (rules.rs)")];
            rooms[room].finds.push(Find { place, item: find.item, count: find.count_at(ticket.cap) });
        }
    }

    /// Some of the look's list for the cap, the common ones likelier to be among them.
    fn draw_wild(&self, ticket: &Ticket, look: &Look) -> Vec<Wild> {
        let mut dice = Dice::new(ticket.day, "wild");
        let mut left: Vec<_> = look.wild_at(ticket.cap).iter().collect();
        let levels = self.levels.wild.map(|over| level(ticket.cap, over));
        (0..self.size.wild_species)
            .map(|_| {
                let kind =
                    left.remove(dice.weighted(&left, |s| s.weight).expect("enough species (rules.rs)"));
                Wild { species: kind.species, weight: kind.weight, levels }
            })
            .collect()
    }

    fn boss_levels(&self, ticket: &Ticket) -> Vec<u8> {
        let best = level(ticket.cap, self.levels.boss);
        match ticket.boss {
            BossId::Leader(_) => {
                let mut team =
                    vec![level(ticket.cap, self.levels.leader_rest); usize::from(self.size.leader_team)];
                team[usize::from(self.size.leader_team) - 1] = best;
                team
            }
            BossId::Legendary(_) | BossId::Star(_) => vec![best],
        }
    }
}

/// `cap + over`, never past the highest level.
fn level(cap: u8, over: u8) -> u8 {
    cap.saturating_add(over).min(MAX_LEVEL)
}

/// `count` of the rooms' places as (room, place): first one in every room, in the day's order,
/// then the places left. So trainers and finds are spread over the Rift. In walking order.
fn draw_places(
    dice: &mut Dice,
    kinds: &[&RoomKind],
    places: impl Fn(&RoomKind) -> u8,
    count: u8,
) -> Vec<(usize, u8)> {
    let (mut first, mut rest) = (Vec::new(), Vec::new());
    for (room, kind) in kinds.iter().enumerate() {
        let mut here: Vec<_> = (0..places(kind)).map(|place| (room, place)).collect();
        dice.shuffle(&mut here);
        first.extend(here.pop());
        rest.extend(here);
    }
    dice.shuffle(&mut first);
    dice.shuffle(&mut rest);
    let mut drawn: Vec<_> = first.into_iter().chain(rest).take(usize::from(count)).collect();
    drawn.sort_unstable();
    drawn
}

/// The room `part` of `parts` equal parts of the way (1 = the first room), halves rounded up. The one rule for
/// everything with a place on the way, so the house and the Roll before it can't drift apart.
fn along(rooms: usize, part: usize, parts: usize) -> usize {
    // In whole numbers: (2a + b) / 2b is a / b rounded.
    (2 * part * rooms + parts) / (2 * parts)
}

/// The middle room of the way: where a single Roll comes, and what the rest room opens off. So the player knows
/// what they rolled before they reach the bed (Playwright, 2026-12-23).
fn midpoint(rooms: usize) -> usize {
    along(rooms, 1, 2)
}

/// After which rooms the Rolls come: evenly through the way (one: at the [`midpoint`]; two: a third and two thirds
/// of it).
fn rolls_after(rooms: usize, rolls: usize) -> Vec<u8> {
    (1..=rolls).map(|roll| along(rooms, roll, rolls + 1) as u8).collect()
}

#[cfg(test)]
mod tests {
    use super::{midpoint, rolls_after};

    #[test]
    fn rolls_are_spread_through_the_rooms() {
        assert_eq!([4, 5].map(|rooms| rolls_after(rooms, 1)), [vec![2], vec![3]]);
        assert_eq!([4, 5].map(|rooms| rolls_after(rooms, 2)), [vec![1, 3], vec![2, 3]]);
        assert_eq!([4, 5].map(|rooms| rolls_after(rooms, 3)), [vec![1, 2, 3], vec![1, 3, 4]]);
    }

    /// A Roll that comes halfway comes in the room the house's opens off.
    #[test]
    fn the_house_is_beside_the_halfway_roll() {
        for rooms in 3..=6 {
            let middle = midpoint(rooms) as u8;
            assert_eq!(rolls_after(rooms, 1), [middle]);
            assert_eq!(rolls_after(rooms, 3)[1], middle);
        }
    }
}
