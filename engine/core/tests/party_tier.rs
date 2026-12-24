//! The party tier (docs/PARTY_TIER.md): the rule over the shared case file (the game's C++ copy
//! runs the same cases: tests/test_party_tier_code.py), src/party_tier.json's table, and the
//! odds rows as rolled.

use duo_engine::affixes::Dice;
use duo_engine::party_tier::{self, Member, Odds, Row, Table, Tier};
use serde_json::Value;

/// The case file both implementations of the rule are tested against.
const CASES: &str = include_str!("data/party_tier_cases.json");

/// A case's party (a rarity byte, or `{"rarity", "egg"}`).
fn members(party: &Value) -> Vec<Member> {
    party
        .as_array()
        .expect("party is a list")
        .iter()
        .map(|m| match m.as_u64() {
            Some(r) => Member { rarity: r as u8, egg: false },
            None => Member {
                rarity: m["rarity"].as_u64().expect("a rarity") as u8,
                egg: m["egg"].as_bool().unwrap_or(false),
            },
        })
        .collect()
}

#[test]
fn the_rule_gives_every_cases_answer() {
    let v: Value = serde_json::from_str(CASES).unwrap();
    let min_count = party_tier::table().min_count;
    assert_eq!(
        v["min_count"].as_u64(),
        Some(u64::from(min_count)),
        "the cases assume src/party_tier.json's min_count"
    );
    let cases = v["cases"].as_array().unwrap();
    assert!(cases.len() >= 20, "the case file lost its cases");
    for c in cases {
        let name = c["name"].as_str().unwrap();
        let partner = Tier::from_game(c["partner"].as_u64().unwrap_or(0) as u32);
        let off = c["affixes_off"].as_bool().unwrap_or(false);
        let want = Tier::from_key(c["tier"].as_str().unwrap()).expect("a tier name");
        let party = members(&c["party"]);
        assert_eq!(party_tier::party_tier(&party, partner, off), want, "{name}");
        // the count to the next tier (party_tier::progress), where the case says it
        let got = party_tier::progress(&party, partner, off);
        assert_eq!((got.tier, got.affixes_off, got.min_count), (want, off, min_count), "{name}");
        if let Some(next) = c.get("next") {
            let next = next.as_str().map(|k| Tier::from_key(k).expect("a tier name"));
            assert_eq!(got.next, next, "{name}: next");
            assert_eq!(u64::from(got.reach), c["reach"].as_u64().unwrap(), "{name}: reach");
        }
    }
}

#[test]
fn progress_counts_to_the_tier_above_the_one_that_counts() {
    // (the rule itself, at a count of its own: 3; the file's is in the cases above)
    let m = |r: &[u8]| r.iter().map(|&rarity| Member { rarity, egg: false }).collect::<Vec<_>>();
    // two Gifted: none yet, two of three towards Trained
    let p = party_tier::progress_of(&m(&[2, 2, 0, 0]), 3, Tier::None, false);
    assert_eq!((p.tier, p.own, p.next, p.reach), (Tier::None, Tier::None, Some(Tier::Trained), 2));
    // a Trained third: Trained, and the two Gifted already count towards Gifted
    let p = party_tier::progress_of(&m(&[2, 2, 1]), 3, Tier::None, false);
    assert_eq!((p.tier, p.next, p.reach), (Tier::Trained, Some(Tier::Gifted), 2));
    // a partner's Champion moves the next tier to Legendary; only the own party counts for it
    let p = party_tier::progress_of(&m(&[4, 4, 1]), 3, Tier::Champion, false);
    assert_eq!(
        (p.tier, p.own, p.partner, p.next, p.reach),
        (Tier::Champion, Tier::Trained, Tier::Champion, Some(Tier::Legendary), 2)
    );
    // its JSON (what capi hands the screens)
    let v = party_tier::progress_of(&m(&[2, 2, 2, 3]), 3, Tier::None, false).to_json();
    assert_eq!(
        (v["tier"].as_str(), v["tier_word"].as_str(), v["tier_index"].as_u64()),
        (Some("gifted"), Some("Gifted"), Some(2))
    );
    assert_eq!(
        (v["next"].as_str(), v["next_word"].as_str(), v["reach"].as_u64(), v["min_count"].as_u64()),
        (Some("champion"), Some("Champion"), Some(1), Some(3))
    );
    let top = party_tier::progress_of(&m(&[4, 4, 4]), 3, Tier::None, false).to_json();
    assert!(top["next"].is_null() && top["next_word"].is_null() && top["next_index"].is_null());
    let partnered = party_tier::progress_of(&m(&[4, 4, 1]), 3, Tier::Champion, false).to_json();
    assert_eq!(
        (
            partnered["own_index"].as_u64(),
            partnered["partner_index"].as_u64(),
            partnered["next_index"].as_u64()
        ),
        (Some(1), Some(3), Some(4))
    );
    let off = party_tier::progress_of(&m(&[4, 4, 4]), 3, Tier::None, true).to_json();
    assert_eq!((off["tier"].as_str(), off["affixes_off"].as_bool()), (Some("none"), Some(true)));
    assert!(off["next"].is_null());
}

#[test]
fn tiers_have_names_numbers_and_an_order() {
    for (n, t) in Tier::ALL.into_iter().enumerate() {
        assert_eq!(t.index(), n);
        assert_eq!(Tier::from_index(n as u8), Some(t));
        assert_eq!(Tier::from_key(t.key()), Some(t));
    }
    assert_eq!((Tier::Gifted.key(), Tier::Gifted.word(), Tier::None.word()), ("gifted", "Gifted", "none"));
    assert!(Tier::Legendary > Tier::Champion && Tier::Trained > Tier::None);
    assert_eq!(
        (Tier::from_game(3), Tier::from_game(5), Tier::from_game(0x1_0002)),
        (Tier::Champion, Tier::None, Tier::None)
    );
}

#[test]
fn the_table_reads_and_refuses_broken_rows() {
    let t = party_tier::table();
    assert_eq!(t.min_count, 6, "the whole party (Playwright, 2026-12-17)");
    // no party tier: routes as before the party tier existed (85 / 10 / 4 / 0.9 / 0.1); dungeons
    // and strong ones made rarer for 0.2.0 (Playwright, 2026-12-19: 60 / 25 / 11 / 3.5 / 0.5,
    // strong never plain; were 40 / 30 / 20 / 8 / 2 and 40 / 35 / 20 / 5); strong rarer again on
    // 2026-12-20 (64.9 / 30 / 4.5 / 0.6, was 50 / 38 / 10 / 2); strong + 1
    assert_eq!(t.route_odds[0].0, [85.0, 10.0, 4.0, 0.9, 0.1]);
    assert_eq!(t.dungeon_odds[0].0, [60.0, 25.0, 11.0, 3.5, 0.5]);
    assert_eq!(t.strong_odds[0].0, [0.0, 64.9, 30.0, 4.5, 0.6]);
    assert_eq!((t.dungeon_levels[0].strong, t.dungeon_levels[0].rest), (1, 0));
    assert_eq!(t.find_share[0], 1.0);

    let file: Value = serde_json::from_str(include_str!("../../../src/party_tier.json")).unwrap();
    let broken = |path: &[&str], value: Value| {
        let mut f = file.clone();
        let mut at = &mut f;
        for k in &path[..path.len() - 1] {
            at = &mut at[*k];
        }
        at[path[path.len() - 1]] = value;
        Table::parse(&f.to_string())
    };
    assert!(
        broken(&["route_odds", "gifted"], serde_json::json!([50, 25, 15, 4, 1])).is_err(),
        "adds up to 95"
    );
    assert!(broken(&["route_odds", "gifted"], serde_json::json!([55, 25, 15, 5])).is_err(), "4 numbers");
    assert!(broken(&["strong_odds", "none"], serde_json::json!([5, 35, 35, 20, 5])).is_err(), "strong plain");
    assert!(
        broken(&["dungeon_odds", "mythic"], serde_json::json!([100, 0, 0, 0, 0])).is_err(),
        "no such tier"
    );
    assert!(broken(&["min_count"], serde_json::json!(7)).is_err(), "a party has 6");
    assert!(broken(&["find_share", "gifted"], serde_json::json!(0.5)).is_err(), "rarer finds");
    assert!(broken(&["dungeon_levels", "strong", "legendary"], serde_json::json!(100)).is_err());
    let mut no_row = file.clone();
    no_row["route_odds"].as_object_mut().unwrap().remove("champion");
    assert!(Table::parse(&no_row.to_string()).is_err(), "every tier needs its row");
    assert_eq!(
        broken(&["route_odds", "gifted"], serde_json::json!([55, 25, 15, 4, 1])).unwrap().route_odds[2].0[4],
        1.0
    );
}

#[test]
fn the_table_looks_up_a_row_at_a_tier() {
    let t = party_tier::table();
    for tier in Tier::ALL {
        let k = tier.index();
        assert_eq!(party_tier::odds(Row::Route, tier), &t.route_odds[k]);
        assert_eq!(party_tier::odds(Row::Dungeon, tier), &t.dungeon_odds[k]);
        assert_eq!(party_tier::odds(Row::Strong, tier), &t.strong_odds[k]);
    }
    assert_eq!(t.route_odds[0].shown(), "85 / 10 / 4 / 0.9 / 0.1");
    assert_eq!(Row::Route.words(), "route odds");
}

/// 20,000 rolls of a row come out at its percents (within 4.5 standard deviations).
fn rolls_match(odds: &Odds, what: &str) {
    const N: u32 = 20_000;
    let mut got = [0u32; 5];
    for seed in 0..N {
        got[usize::from(odds.roll(&mut Dice::new(u64::from(seed).wrapping_mul(0x9E37_79B9))))] += 1;
    }
    for (k, &n) in got.iter().enumerate() {
        let p = odds.0[k] / 100.0;
        let share = f64::from(n) / f64::from(N);
        let sd = (p * (1.0 - p) / f64::from(N)).sqrt();
        assert!((share - p).abs() <= 4.5 * sd + 1e-9, "{what} rarity {k}: {share} for {p}");
    }
}

#[test]
fn every_row_rolls_its_percents() {
    let t = party_tier::table();
    for tier in Tier::ALL {
        let k = tier.index();
        rolls_match(&t.route_odds[k], &format!("route {}", tier.key()));
        rolls_match(&t.dungeon_odds[k], &format!("dungeon {}", tier.key()));
        rolls_match(&t.strong_odds[k], &format!("strong {}", tier.key()));
    }
}

#[test]
fn a_higher_tier_never_makes_rarer_things_rarer() {
    // each row from none up: plain never likelier, Champion + Legendary never less likely; the
    // dungeons' levels never lower
    let t = party_tier::table();
    for (what, rows) in [("route", &t.route_odds), ("dungeon", &t.dungeon_odds), ("strong", &t.strong_odds)] {
        for k in 1..5 {
            let (lower, higher) = (rows[k - 1].0, rows[k].0);
            assert!(higher[0] <= lower[0], "{what} {k}: plain {lower:?} -> {higher:?}");
            assert!(higher[3] + higher[4] >= lower[3] + lower[4], "{what} {k}: {lower:?} -> {higher:?}");
        }
    }
    for k in 1..5 {
        let (lower, higher) = (t.dungeon_levels[k - 1], t.dungeon_levels[k]);
        assert!(
            higher.strong >= lower.strong
                && higher.rest >= lower.rest
                && t.find_share[k] >= t.find_share[k - 1]
        );
    }
}
