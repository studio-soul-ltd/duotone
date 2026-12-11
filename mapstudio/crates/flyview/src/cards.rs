//! The opening's title cards (docs/OPENING_SCENE.md Q19, Q20): when each shows and how strongly.
//!
//! **The words are not in the timeline file**: they are the constants here, and the app and
//! Map Studio draw them from these. So an edit to a timeline can move a card or drop it, but
//! can't change what it says, and the Game Freak card can never lose its small not-affiliated
//! line (a test holds that). A timeline names a card only by its [`CardKind`].

use serde::Deserialize;

/// The first card: who made it.
pub const PRESENTS: &str = "Studio Soul presents";

/// The second card's line (Q19).
pub const BASED_ON: &str = "Based on the work of Game Freak";

/// The small line always drawn under [`BASED_ON`] (Q19's wording, decided 2026-12-09; question 6
/// of docs/OPENING_SCENE_PLAN.md asks whether to use the Credits page's four names instead).
pub const NOT_AFFILIATED: &str =
    "Not affiliated with or endorsed by Nintendo, The Pokémon Company or Game Freak.";

/// The logo card's name, for whoever can't draw the logo itself (a text-only preview, a screen
/// reader); the app and Map Studio draw the Duotone logo (`art/logo/duotone.png`).
pub const LOGO_NAME: &str = "Duotone";

/// Which card.
///
/// Rust note: `#[serde(rename_all = "snake_case")]` reads `"based_on"` as `CardKind::BasedOn`.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum CardKind {
    /// "Studio Soul presents".
    Presents,
    /// "Based on the work of Game Freak" + the small not-affiliated line.
    BasedOn,
    /// The Duotone logo.
    Logo,
}

/// What a card says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Words {
    /// The main line.
    pub line: &'static str,
    /// The small line under it, if any.
    pub small: Option<&'static str>,
}

impl CardKind {
    /// Its name as the file spells it (`based_on`), for messages.
    pub fn name(self) -> &'static str {
        match self {
            CardKind::Presents => "presents",
            CardKind::BasedOn => "based_on",
            CardKind::Logo => "logo",
        }
    }

    /// The card's words: the only place they are written.
    pub fn words(self) -> Words {
        match self {
            CardKind::Presents => Words { line: PRESENTS, small: None },
            CardKind::BasedOn => Words { line: BASED_ON, small: Some(NOT_AFFILIATED) },
            CardKind::Logo => Words { line: LOGO_NAME, small: None },
        }
    }
}

/// One card in a timeline: `{ "t": 2, "for": 3, "fade": 0.6, "kind": "presents" }`.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Card {
    /// When it starts fading in (seconds).
    pub t: f32,
    /// How long it shows, fades included (seconds).
    #[serde(rename = "for")]
    pub length: f32,
    /// How long each fade takes (seconds).
    #[serde(default = "default_fade")]
    pub fade: f32,
    /// Which card.
    pub kind: CardKind,
}

fn default_fade() -> f32 {
    0.6
}

impl Card {
    /// When it has faded out.
    pub fn end(&self) -> f32 {
        self.t + self.length
    }

    /// How strongly it shows at `t` (0 = not at all, 1 = fully): a smooth fade in, held, a
    /// smooth fade out.
    pub fn opacity(&self, t: f32) -> f32 {
        if t <= self.t || t >= self.end() {
            return 0.0;
        }
        let edge = (t - self.t).min(self.end() - t);
        if self.fade <= 0.0 {
            return 1.0;
        }
        let k = (edge / self.fade).clamp(0.0, 1.0);
        k * k * (3.0 - 2.0 * k)
    }

    /// Its problems, as sentences.
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.t < 0.0 {
            out.push(format!("the {} card starts before 0", self.kind.name()));
        }
        if self.fade < 0.0 || self.length <= 0.0 || 2.0 * self.fade > self.length {
            out.push(format!("the {} card's two fades must fit in its length", self.kind.name()));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_game_freak_card_always_says_it_isnt_affiliated() {
        let w = CardKind::BasedOn.words();
        assert_eq!(w.line, "Based on the work of Game Freak");
        let small = w.small.expect("the not-affiliated line is tied to the card");
        assert!(small.starts_with("Not affiliated with or endorsed by"));
        for name in ["Nintendo", "The Pokémon Company", "Game Freak"] {
            assert!(small.contains(name), "{name}");
        }
        // the others have no small line
        assert_eq!(CardKind::Presents.words().small, None);
        assert_eq!(CardKind::Logo.words().small, None);
    }

    #[test]
    fn a_timeline_cant_change_the_words() {
        let ok: Card = serde_json::from_str(r#"{ "t": 1, "for": 3, "kind": "based_on" }"#).unwrap();
        assert_eq!((ok.kind, ok.fade), (CardKind::BasedOn, 0.6));
        for bad in [
            r#"{ "t": 1, "for": 3, "kind": "based_on", "text": "Made by me" }"#,
            r#"{ "t": 1, "for": 3, "kind": "based_on", "small": "" }"#,
            r#"{ "t": 1, "for": 3, "kind": "custom" }"#,
        ] {
            assert!(serde_json::from_str::<Card>(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn cards_fade_in_hold_and_fade_out() {
        let c = Card { t: 2.0, length: 3.0, fade: 0.5, kind: CardKind::Presents };
        assert_eq!(c.opacity(1.9), 0.0);
        assert_eq!(c.opacity(2.25), 0.5);
        assert_eq!(c.opacity(3.5), 1.0);
        assert_eq!(c.opacity(4.75), 0.5);
        assert_eq!(c.opacity(5.0), 0.0);
        assert!(c.problems().is_empty());
        assert_eq!(Card { fade: 2.0, ..c }.problems().len(), 1);
    }
}
