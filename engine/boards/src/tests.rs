use super::*;
use serde_json::{Value, json};

/// The font of these tests: every letter 6 wide, no `€`.
fn letter(c: char) -> Option<Letter> {
    (c != '€').then_some(Letter { code: u16::try_from(c as u32).ok()?, width: 6 })
}

fn table(ids: &[&str]) -> Vec<u8> {
    let mut out = Vec::new();
    for id in ids {
        let mut gate = [0; GATE_SIZE];
        gate[board_gate::OFF_ID..][..id.len()].copy_from_slice(id.as_bytes());
        out.extend(gate);
    }
    out
}

fn line(gates: &[&str], text: &str) -> Value {
    json!({"id": 1, "gates": gates, "text": text, "from": 100, "until": 200})
}

fn feed(lines: &[Value]) -> Feed {
    Feed::read(json!({"format": 1, "serial": 3, "off": false, "lines": lines}).to_string().as_bytes())
        .unwrap()
}

/// What is on at 150 in a game with the gates aspertia (0) and virbank (1): the words of each, less the `◇ `.
fn on(lines: &[Value]) -> Vec<(u64, String)> {
    let live = feed(lines).live(150, &table(&["aspertia", "virbank"]), letter);
    live.iter().map(|l| (l.gates, String::from_utf16(&l.text[2..]).unwrap())).collect()
}

#[test]
fn a_line_goes_to_the_gates_it_names() {
    let lines = [
        line(&["virbank"], "◇ one"),
        line(&["virbank", "aspertia", "nowhere"], "◇ both"),
        line(&["*"], "◇ all"),
        line(&["nowhere"], "◇ none"),
        line(&["*", "virbank"], "◇ virbank only"),
    ];
    let want = [(2, "one"), (3, "both"), (u64::MAX, "all")].map(|(gates, words)| (gates, words.to_owned()));
    assert_eq!(on(&lines), want, "the last is a fourth for virbank");
    assert_eq!(on(&lines[4..]), [(2, "virbank only".to_owned())], "* counts only alone");
}

#[test]
fn a_line_is_on_from_its_start_until_its_end() {
    let feed =
        feed(&[line(&["*"], "◇ a"), json!({"gates": ["*"], "text": "◇ b", "from": 150, "until": null})]);
    let count = |now| feed.live(now, &[], letter).len();
    assert_eq!([99, 100, 149, 150, 199, 200, 1 << 40].map(count), [0, 1, 1, 2, 2, 1, 1]);
}

#[test]
fn a_line_the_board_cant_show_is_dropped_alone() {
    let good = "◇ good";
    let wrong = [
        line(&["*"], "no diamond"),
        line(&["*"], "◇ a\u{F000}b"),
        line(&["*"], "◇ a\nb"),
        line(&["*"], "◇ 5 €"),
        line(&["*"], "◇ 😀"),
        line(&["*"], &format!("◇ {}", "n".repeat(151))),
        line(&[], good),
        json!({"gates": "*", "text": good, "from": 100, "until": null}),
        json!({"gates": ["*"], "text": good, "from": "today", "until": null}),
        json!(7),
    ];
    for bad in wrong {
        assert_eq!(on(&[bad.clone(), line(&["*"], good)]).len(), 1, "{bad}");
    }
    assert_eq!(on(&[line(&["*"], &format!("◇ {}", "n".repeat(150)))]).len(), 1, "912 pixels fit");
}

/// Narrow letters: the mailbox's room ends before the board does.
#[test]
fn a_line_has_room_for_its_end() {
    let thin = |c: char| letter(c).map(|l| Letter { width: 3, ..l });
    let count = |n: usize| feed(&[line(&["*"], &format!("◇ {}", "i".repeat(n)))]).live(150, &[], thin).len();
    assert_eq!((count(173), count(174)), (1, 0));
}

#[test]
fn no_more_than_three_at_a_gate_and_eight_in_all() {
    let of = |gate: &str, n: usize| vec![line(&[gate], "◇ a"); n];
    assert_eq!(on(&of("aspertia", 4)).len(), 3);
    assert_eq!(on(&[of("*", 2), of("aspertia", 2), of("virbank", 1)].concat()).len(), 4);
    let ids = ["a", "b", "c"];
    let lines: Vec<Value> = ids.iter().flat_map(|id| of(id, 3)).collect();
    assert_eq!(feed(&lines).live(150, &table(&ids), letter).len(), 8);
    let late = [vec![line(&["*"], "bad"); 32], of("*", 1)].concat();
    assert_eq!(on(&late).len(), 0, "the 33rd in the file isn't read");
}

#[test]
fn what_isnt_a_feed_is_refused() {
    for bad in ["", "[]", "<html>", "{}", r#"{"format": 2, "lines": []}"#, r#"{"format": 1, "lines": 5}"#] {
        assert!(Feed::read(bad.as_bytes()).is_none(), "{bad}");
    }
    let long = format!("{}{}", r#"{"format": 1}"#, " ".repeat(MOST_BYTES));
    assert!(Feed::read(long.as_bytes()).is_none());
    assert!(Feed::read(&long.as_bytes()[..MOST_BYTES]).is_some());
    let off = json!({"format": 1, "off": true, "lines": [line(&["*"], "◇ a")]}).to_string();
    assert_eq!(Feed::read(off.as_bytes()).unwrap().live(150, &[], letter), []);
}

#[test]
fn the_mailbox_gets_gates_words_and_an_end() {
    let lines = feed(&[line(&["b"], "◇ A"), line(&["*"], "◇ B")]).live(150, &table(&["a", "b"]), letter);
    let out = written(&lines);
    assert_eq!(out[..16], [2, 0, 0, 0, 0, 0, 0, 0, 0xC7, 0x25, b' ', 0, b'A', 0, 0xFF, 0xFF]);
    assert_eq!(out[board_line::SIZE..][..8], [0xFF; 8]);
    assert!(out[2 * board_line::SIZE..].iter().all(|byte| *byte == 0));
}
