//! The game's formula for a Pokémon's stats, in its own numbers and order (battler's is the same:
//! core/tests/prodigy.rs holds the two together).

/// Stats in the game's order (HP, Atk, Def, Spe, SpA, SpD) from base stats in the same order,
/// IVs, EVs, nature and level. Shedinja (292) always has 1 HP.
pub fn stats_for(species: u16, base: [u8; 6], ivs: [u8; 6], evs: [u8; 6], nature: u8, level: u8) -> [u16; 6] {
    let mut out = [0u16; 6];
    let level = u32::from(level);
    // a nature raises one of Atk, Def, Spe, SpA, SpD by 10 % and lowers one (nature / 5 up,
    // nature % 5 down; the same one = no change)
    let (up, down) = (usize::from(nature % 25 / 5), usize::from(nature % 25 % 5));
    for k in 0..6 {
        let core = (2 * u32::from(base[k]) + u32::from(ivs[k]) + u32::from(evs[k]) / 4) * level / 100;
        if k == 0 {
            out[0] = if species == 292 { 1 } else { (core + level + 10) as u16 };
            continue;
        }
        let mut s = core + 5;
        // the game's stat order puts Speed third; a nature counts Atk, Def, Spe, SpA, SpD
        let n = k - 1;
        if up != down {
            if n == up {
                s = s * 11 / 10;
            } else if n == down {
                s = s * 9 / 10;
            }
        }
        out[k] = s as u16;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stats_follow_the_games_formula() {
        // Garchomp, level 78, Adamant (+Atk -SpA): Bulbapedia's worked example
        let base = [108, 130, 95, 102, 80, 85]; // HP Atk Def Spe SpA SpD
        let ivs = [24, 12, 30, 5, 16, 23];
        let evs = [74, 190, 91, 23, 48, 84];
        let s = stats_for(445, base, ivs, evs, 3, 78);
        assert_eq!(s, [289, 278, 193, 171, 135, 171]);
        assert_eq!(stats_for(292, base, ivs, evs, 3, 78)[0], 1, "Shedinja");
    }
}
