//! battle_data.tsv: the names, text and numbers every screen of the app shows, read once.
//!
//! The file is made from the ROM (tools/gen_battle_data.py on the Mac, engine/ondevice on a phone;
//! docs/ON_DEVICE_FILES.md), one record per line, a letter then tab-separated columns. The line
//! kinds (gen_battle_data.py's docstring has the full list):
//!
//! | Kind | Columns after the kind |
//! |---|---|
//! | T | type, name |
//! | C | attacking type, its chart row (space-separated: 0 no effect, 2 half, 4 normal, 8 double) |
//! | S / Y / B / W | species, then its name / two types / base stats (game order) / growth rate |
//! | M | move, name, type, category, power, target, accuracy, PP, priority, description |
//! | I | item, name, description, price, battle pockets |
//! | K | ability, name |
//! | G | Mega Stone (item), species, form |
//! | Z / Q / R | zone, encounter file, place name / place, name / zone, trainer ids (commas) |
//! | E | encounter file, season, method, species, lowest level, highest, chance % |
//! | N | trainer, class, name |
//! | A | affix, kind, weight, name, text, subtitle (only when it has one) |
//! | L | badges, level cap, leader's trainer id |
//! | X | species (−1 the Egg), form, base entry, palette, shiny palette (a/0/0/4) |
//! | V | species, form, side, kind, artists, animators, shiny colours, confidence, reviewers, earlier versions, form name |
//! | F / P | species, form, label / species, form, side (the developer's test battles list) |
//!
//! [`Tables::parse`] refuses a file that is cut short (no newline at the end: still being written)
//! or has a line of a known kind it can't read, so a half-written file never replaces a good
//! one ([`crate::store`]). Kinds it doesn't know are skipped (a newer file in an older app).

use std::collections::BTreeMap;
use std::fmt;

/// A type's number (0 Normal … 16 Dark, 17 Fairy).
pub type TypeId = u8;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MoveFacts {
    pub name: String,
    pub kind: TypeId,
    /// "status", "physical" or "special".
    pub category: String,
    pub power: u16,
    /// tools/data/moves.py TARGETS ("adjacent", "all_adjacent_foes" …).
    pub target: String,
    /// 101 = never misses.
    pub accuracy: u16,
    pub pp: u8,
    pub priority: i8,
    pub description: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpeciesFacts {
    pub name: String,
    /// The same twice for a single type.
    pub types: [TypeId; 2],
    /// HP, Atk, Def, Spe, SpA, SpD (the game's order).
    pub base: [u8; 6],
    /// 0 medium fast, 1 erratic, 2 fluctuating, 3 medium slow, 4 fast, 5 slow ([`crate::growth`]).
    pub growth: u8,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ItemFacts {
    pub name: String,
    pub description: String,
    pub price: u32,
    /// The battle bag's pockets (bits).
    pub pockets: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Zone {
    /// The wild encounter file, or None.
    pub encounters: Option<u16>,
    pub place: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Encounter {
    pub season: u8,
    /// grass, dark_grass, rustling_grass, surf, surf_ripples, fishing, fishing_ripples.
    pub method: String,
    pub species: u16,
    pub min_level: u8,
    pub max_level: u8,
    /// Summed over the method's slots.
    pub chance: u8,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Trainer {
    pub class: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Affix {
    /// "prefix" or "suffix".
    pub kind: String,
    /// "common", "rare" …
    pub weight: String,
    /// May hold `%type%` (the Veteran's type).
    pub name: String,
    pub text: String,
    /// The line under its name; often empty.
    pub subtitle: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LevelCap {
    pub badges: u8,
    pub cap: u8,
    pub leader: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mega {
    pub item: u16,
    pub species: u16,
    pub form: u8,
}

/// Where a form's battle sprite lives in a/0/0/4.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SpriteEntry {
    /// −1 = the Egg (form 0) and the Manaphy Egg (form 1).
    pub species: i32,
    pub form: u8,
    pub base: u32,
    pub palette: u32,
    pub shiny_palette: u32,
}

/// Who made a fan-made battle sprite (src/sprite_credits.tsv).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Credit {
    pub species: u16,
    pub form: u8,
    pub side: String,
    pub kind: String,
    pub artists: String,
    pub animators: String,
    pub shiny_colours: String,
    pub confidence: String,
    pub reviewers: String,
    pub earlier: String,
    pub form_name: String,
}

/// A form in the developer's test battles list (F lines) and whether it has still pictures (P).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TestForm {
    pub species: u16,
    pub form: u8,
    pub label: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TestPicture {
    pub species: u16,
    pub form: u8,
    /// "front", "back" or "both".
    pub side: String,
}

/// Everything in one battle_data.tsv.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tables {
    pub types: BTreeMap<TypeId, String>,
    /// `chart[attacker][defender]` (0 / 2 / 4 / 8).
    pub chart: BTreeMap<TypeId, Vec<u8>>,
    pub species: BTreeMap<u16, SpeciesFacts>,
    pub moves: BTreeMap<u16, MoveFacts>,
    pub items: BTreeMap<u16, ItemFacts>,
    pub abilities: BTreeMap<u16, String>,
    pub megas: Vec<Mega>,
    pub zones: BTreeMap<u16, Zone>,
    pub places: BTreeMap<u16, String>,
    pub zone_trainers: BTreeMap<u16, Vec<u32>>,
    /// By encounter file, in the file's order.
    pub encounters: BTreeMap<u16, Vec<Encounter>>,
    pub trainers: BTreeMap<u32, Trainer>,
    pub affixes: BTreeMap<u8, Affix>,
    pub level_caps: Vec<LevelCap>,
    pub sprites: Vec<SpriteEntry>,
    pub credits: Vec<Credit>,
    pub test_forms: Vec<TestForm>,
    pub test_pictures: Vec<TestPicture>,
    /// The game's limits (H line): the last species (src/species.json `count`) and the last move
    /// with data (a/0/2/1). 0 = not said (a file from before the H line).
    pub species_count: u16,
    pub last_move: u16,
}

/// Why a file was refused (its line number counts from 1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.line == 0 {
            write!(f, "battle_data.tsv: {}", self.message)
        } else {
            write!(f, "battle_data.tsv line {}: {}", self.line, self.message)
        }
    }
}

impl std::error::Error for ParseError {}

/// One line's columns, read in order.
struct Cols<'a> {
    cols: Vec<&'a str>,
    next: usize,
}

impl<'a> Cols<'a> {
    /// The next column as text ("" past the end: optional trailing columns).
    fn text(&mut self) -> &'a str {
        let c = self.cols.get(self.next).copied().unwrap_or("");
        self.next += 1;
        c
    }

    /// The next column as a number of type `T`.
    ///
    /// Rust note: `T: std::str::FromStr` lets one function read any number type (`u8`, `i32` …):
    /// the caller's type picks it, e.g. `let power: u16 = c.num("power")?`.
    fn num<T: std::str::FromStr>(&mut self, what: &str) -> Result<T, String> {
        let c = self.text();
        c.trim().parse().map_err(|_| format!("{what} {c:?} isn't a number"))
    }

    /// The next column as space-separated numbers.
    fn nums<T: std::str::FromStr>(&mut self, what: &str) -> Result<Vec<T>, String> {
        let c = self.text();
        c.split_whitespace().map(|n| n.parse().map_err(|_| format!("{what} {c:?} isn't numbers"))).collect()
    }

    fn string(&mut self) -> String {
        self.text().to_owned()
    }
}

impl Tables {
    /// Reads a whole battle_data.tsv.
    pub fn parse(text: &str) -> Result<Tables, ParseError> {
        if text.is_empty() {
            return Err(ParseError { line: 0, message: "the file is empty".into() });
        }
        if !text.ends_with('\n') {
            return Err(ParseError {
                line: 0,
                message: "the file is cut short (still being written?)".into(),
            });
        }
        let mut t = Tables::default();
        for (n, line) in text.lines().enumerate() {
            let line = line.strip_suffix('\r').unwrap_or(line);
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() < 2 || cols[0].len() != 1 {
                continue;
            }
            let kind = cols[0];
            let mut c = Cols { cols, next: 1 };
            t.line(kind, &mut c)
                .map_err(|message| ParseError { line: n + 1, message: format!("{kind} line: {message}") })?;
        }
        if t.species.is_empty() || t.moves.is_empty() || t.items.is_empty() || t.types.is_empty() {
            return Err(ParseError { line: 0, message: "no species, moves, items or types".into() });
        }
        Ok(t)
    }

    fn line(&mut self, kind: &str, c: &mut Cols) -> Result<(), String> {
        match kind {
            "T" => {
                let id = c.num("type")?;
                self.types.insert(id, c.string());
            }
            "C" => {
                let id = c.num("type")?;
                self.chart.insert(id, c.nums("chart row")?);
            }
            "S" => {
                let id = c.num("species")?;
                self.species.entry(id).or_default().name = c.string();
            }
            "Y" => {
                let id = c.num("species")?;
                let t: Vec<TypeId> = c.nums("types")?;
                let [a, b] = t[..] else { return Err(format!("{} types, not 2", t.len())) };
                self.species.entry(id).or_default().types = [a, b];
            }
            "B" => {
                let id = c.num("species")?;
                let s: Vec<u8> = c.nums("base stats")?;
                let base: [u8; 6] =
                    s.try_into().map_err(|s: Vec<u8>| format!("{} base stats, not 6", s.len()))?;
                self.species.entry(id).or_default().base = base;
            }
            "W" => {
                let id = c.num("species")?;
                self.species.entry(id).or_default().growth = c.num("growth rate")?;
            }
            "M" => {
                let id = c.num("move")?;
                let m = MoveFacts {
                    name: c.string(),
                    kind: c.num("type")?,
                    category: c.string(),
                    power: c.num("power")?,
                    target: c.string(),
                    accuracy: c.num("accuracy")?,
                    pp: c.num("PP")?,
                    // (older files stop after the PP)
                    priority: c.text().trim().parse().unwrap_or(0),
                    description: c.string(),
                };
                self.moves.insert(id, m);
            }
            "I" => {
                let id = c.num("item")?;
                let name = c.string();
                let description = c.string();
                let price = c.text().trim().parse().unwrap_or(0);
                let pockets = c.text().trim().parse().unwrap_or(0);
                self.items.insert(id, ItemFacts { name, description, price, pockets });
            }
            "K" => {
                let id = c.num("ability")?;
                self.abilities.insert(id, c.string());
            }
            "G" => self.megas.push(Mega {
                item: c.num("item")?,
                species: c.num("species")?,
                form: c.num("form")?,
            }),
            "Z" => {
                let id = c.num("zone")?;
                let e: i32 = c.num("encounter file")?;
                self.zones.insert(id, Zone { encounters: u16::try_from(e).ok(), place: c.string() });
            }
            "Q" => {
                let id = c.num("place")?;
                self.places.insert(id, c.string());
            }
            "R" => {
                let id = c.num("zone")?;
                let ids = c.text();
                let ids: Result<Vec<u32>, _> =
                    ids.split(',').filter(|s| !s.is_empty()).map(str::parse).collect();
                self.zone_trainers.insert(id, ids.map_err(|_| "trainer ids aren't numbers".to_owned())?);
            }
            "E" => {
                let file = c.num("encounter file")?;
                let e = Encounter {
                    season: c.num("season")?,
                    method: c.string(),
                    species: c.num("species")?,
                    min_level: c.num("lowest level")?,
                    max_level: c.num("highest level")?,
                    chance: c.num("chance")?,
                };
                self.encounters.entry(file).or_default().push(e);
            }
            "N" => {
                let id = c.num("trainer")?;
                self.trainers.insert(id, Trainer { class: c.string(), name: c.string() });
            }
            "A" => {
                let id = c.num("affix")?;
                let (kind, weight, name) = (c.string(), c.string(), c.string());
                // (a line break in the text is written as the two characters \n)
                let a =
                    Affix { kind, weight, name, text: c.string().replace("\\n", "\n"), subtitle: c.string() };
                self.affixes.insert(id, a);
            }
            "L" => self.level_caps.push(LevelCap {
                badges: c.num("badges")?,
                cap: c.num("cap")?,
                leader: c.num("leader")?,
            }),
            "X" => self.sprites.push(SpriteEntry {
                species: c.num("species")?,
                form: c.num("form")?,
                base: c.num("base entry")?,
                palette: c.num("palette")?,
                shiny_palette: c.num("shiny palette")?,
            }),
            "V" => self.credits.push(Credit {
                species: c.num("species")?,
                form: c.num("form")?,
                side: c.string(),
                kind: c.string(),
                artists: c.string(),
                animators: c.string(),
                shiny_colours: c.string(),
                confidence: c.string(),
                reviewers: c.string(),
                earlier: c.string(),
                form_name: c.string(),
            }),
            "F" => self.test_forms.push(TestForm {
                species: c.num("species")?,
                form: c.num("form")?,
                label: c.string(),
            }),
            "P" => self.test_pictures.push(TestPicture {
                species: c.num("species")?,
                form: c.num("form")?,
                side: c.string(),
            }),
            "H" => {
                self.species_count = c.num("species count")?;
                self.last_move = c.num("last move")?;
            }
            _ => {}
        }
        Ok(())
    }

    /// The level cap with `badges` badges (None when the file has no L lines for it).
    pub fn level_cap(&self, badges: u8) -> Option<u8> {
        self.level_caps.iter().find(|l| l.badges == badges).map(|l| l.cap)
    }

    /// What a Mega Stone turns its species into: (species, form).
    pub fn mega_for(&self, item: u16) -> Option<(u16, u8)> {
        self.megas.iter().find(|m| m.item == item).map(|m| (m.species, m.form))
    }

    /// How well a move of type `attacker` hits a single type `defender` (4 = normal; 4 when unknown).
    pub fn effectiveness(&self, attacker: TypeId, defender: TypeId) -> u8 {
        self.chart.get(&attacker).and_then(|row| row.get(usize::from(defender))).copied().unwrap_or(4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small file with one line of every kind (made up, in the real file's shape).
    pub const SAMPLE: &str = "T\t0\tNormal\nT\t9\tFire\n\
        C\t9\t4 4 4 4 4 2 8 4 8 2 2 8 4 4 8 2 4 4\n\
        M\t52\tEmber\t9\tspecial\t40\tadjacent\t100\t25\t0\tAn attack that may burn.\n\
        M\t1\tPound\t0\tphysical\t40\tadjacent\t100\t35\n\
        S\t498\tTepig\nY\t498\t9 9\nB\t498\t65 63 45 45 45 45\nW\t498\t3\n\
        I\t155\tOran Berry\tRestores 10 HP.\t20\t1\nI\t660\tCharizardite X\t\t0\t0\n\
        K\t66\tBlaze\nG\t660\t6\t1\n\
        Z\t29\t12\tRoute 19\nZ\t30\t-1\tFloccesy Town\nQ\t1\tMystery Zone\nR\t29\t734,736,737\n\
        E\t12\t0\tgrass\t506\t2\t4\t40\n\
        N\t1\tSmasher\tElena\n\
        A\t1\tprefix\trare\tTouched by Dialga\tWhen it comes out, both\\nfoes' Speed falls.\n\
        A\t2\tsuffix\tcommon\tthe Swift\tMore Speed.\tThe fast one\n\
        L\t0\t17\t156\n\
        X\t-1\t0\t14440\t14458\t14459\n\
        V\t3\t1\tback\tstill\tG.E.Z.\t\t\tconfirmed\t\tearlier version by Noscium\tMega\n\
        F\t3\t1\tVenusaur Mega\nP\t650\t0\tboth\n\
        H\t1025\t621\n\
        J\t1\ta kind this app doesn't know\n";

    #[test]
    fn every_kind_is_read() {
        let t = Tables::parse(SAMPLE).unwrap();
        assert_eq!(t.types[&9], "Fire");
        assert_eq!(t.effectiveness(9, 11), 8, "Fire on Grass");
        assert_eq!(t.effectiveness(9, 99), 4, "unknown: normal");
        let ember = &t.moves[&52];
        assert_eq!(
            (ember.name.as_str(), ember.kind, ember.power, ember.pp, ember.accuracy),
            ("Ember", 9, 40, 25, 100)
        );
        assert_eq!(ember.description, "An attack that may burn.");
        assert_eq!(
            (t.moves[&1].priority, t.moves[&1].description.as_str()),
            (0, ""),
            "an older line without them"
        );
        let tepig = &t.species[&498];
        assert_eq!(
            (tepig.name.as_str(), tepig.types, tepig.base, tepig.growth),
            ("Tepig", [9, 9], [65, 63, 45, 45, 45, 45], 3)
        );
        assert_eq!((t.items[&155].price, t.items[&155].pockets), (20, 1));
        assert_eq!(t.abilities[&66], "Blaze");
        assert_eq!(t.mega_for(660), Some((6, 1)));
        assert_eq!(t.zones[&29], Zone { encounters: Some(12), place: "Route 19".into() });
        assert_eq!(t.zones[&30].encounters, None);
        assert_eq!(t.places[&1], "Mystery Zone");
        assert_eq!(t.zone_trainers[&29], vec![734, 736, 737]);
        assert_eq!(t.encounters[&12][0].species, 506);
        assert_eq!(t.trainers[&1], Trainer { class: "Smasher".into(), name: "Elena".into() });
        assert_eq!(t.affixes[&1].name, "Touched by Dialga");
        assert_eq!(t.affixes[&1].text, "When it comes out, both\nfoes' Speed falls.", "its line break");
        assert_eq!((t.affixes[&1].subtitle.as_str(), t.affixes[&2].subtitle.as_str()), ("", "The fast one"));
        assert_eq!(t.level_cap(0), Some(17));
        assert_eq!(t.sprites[0].species, -1);
        assert_eq!((t.credits[0].artists.as_str(), t.credits[0].form_name.as_str()), ("G.E.Z.", "Mega"));
        assert_eq!(t.test_forms[0].label, "Venusaur Mega");
        assert_eq!(t.test_pictures[0].side, "both");
        assert_eq!((t.species_count, t.last_move), (1025, 621));
    }

    #[test]
    fn a_cut_or_broken_file_is_refused() {
        let cut = &SAMPLE[..SAMPLE.len() - 10];
        assert!(Tables::parse(cut).unwrap_err().message.contains("cut short"));
        let broken = SAMPLE.replace("M\t52\tEmber\t9", "M\t52\tEmber\tfire");
        let e = Tables::parse(&broken).unwrap_err();
        assert_eq!(e.line, 4, "{e}");
        assert!(Tables::parse("T\t0\tNormal\n").is_err(), "no species / moves / items");
        assert!(Tables::parse("").is_err());
    }
}
