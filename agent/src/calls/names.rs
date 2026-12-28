//! Who speaks, from the page of Google Meet as macOS describes it to people who cannot see it. The windows of Microsoft Teams are read in `teams`, and the turns that come of both are kept here. Everybody has a tile there with their name, and Meet marks the tile of whoever speaks. Nothing here knows
//! about macOS: the app gives the parts of the page, and this finds the tiles, remembers whose turn it was and says at the end which voice belongs to whom.
//!
//! Google can change that page on any day. So a mark only counts once it has come and gone, a name needs seconds of proof, and where there is none the person is asked as before.
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;

use serde::{Deserialize, Serialize};

use super::watch::Room;
use super::{teams, Call, Line, Voice};

/// The class of a tile, and the one that it has while its person speaks.
const TILE: &str = "oZRSLe";
const SPEAKS: &str = "kssMZb";
/// The button on a tile, for a page on which the tiles are called something else.
const OPTIONS: &str = "More options for ";
/// The button that is there for as long as somebody is in a call, by its name or by its icon.
const LEAVE: [&str; 2] = ["Leave call", "call_end"];
/// It has to be gone in so many looks at the whole page, and a page with fewer parts than this is still on its way.
const GONE: u32 = 2;
const PAGE: usize = 10;
/// What the page has shown holds for so many seconds.
const HOLDS: f32 = 30.0;
/// What is larger than this is no tile.
const LARGE: usize = 200;
/// Between two looks at the tiles is about this much, and what is further apart are two turns.
pub const STEP: f32 = 0.5;
const GAP: f32 = 1.6;
/// Without the mark somebody speaks whose tile has changed so many times within so many seconds, because the bars beside the name move.
const MOVES: usize = 3;
const WITHIN: f32 = 2.2;
/// A name belongs to a voice when it was marked for so many seconds of it, for this share of all marks, and for this share of the voice.
const PROOF: f32 = 3.0;
const SHARE: f32 = 0.65;
const COVER: f32 = 0.2;
/// Somebody is there once they were seen so many times.
const SEEN: u32 = 3;
/// The notes about the page do not grow for ever.
const LOG: usize = 300_000;

/// One part of the page. What is inside of it follows it and lies deeper.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    pub depth: usize,
    pub role: String,
    /// What it says or is called.
    pub words: Vec<String>,
    pub classes: Vec<String>,
}

/// Somebody spoke from here to there, in seconds of the recording.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Turn {
    pub from: f32,
    pub till: f32,
    pub name: String,
}

/// A part with everything in it.
pub fn whole(parts: &[Part], at: usize) -> Range<usize> {
    at..parts[at + 1..].iter().position(|part| part.depth <= parts[at].depth).map_or(parts.len(), |more| at + 1 + more)
}

/// Where the tiles of the people are.
pub fn tiles(parts: &[Part]) -> Vec<Range<usize>> {
    let mut all: Vec<Range<usize>> = vec![];
    for (at, part) in parts.iter().enumerate() {
        if part.classes.iter().any(|class| class == TILE) && all.last().is_none_or(|last| last.end <= at) {
            all.push(whole(parts, at));
        }
    }
    if !all.is_empty() {
        return all;
    }
    // The largest part around the button of one person that has no button of another one.
    let people: Vec<(usize, &str)> = parts.iter().enumerate().filter_map(|(at, part)| part.words.iter().find_map(|words| words.strip_prefix(OPTIONS)).map(|name| (at, name))).collect();
    if people.iter().map(|one| one.1).collect::<BTreeSet<_>>().len() < 2 {
        return all;
    }
    for (at, name) in &people {
        let (mut best, mut depth) = (whole(parts, *at), parts[*at].depth);
        for around in (0..*at).rev().filter(|n| parts[*n].depth < parts[*at].depth) {
            if parts[around].depth >= depth {
                continue;
            }
            depth = parts[around].depth;
            let more = whole(parts, around);
            if more.len() > LARGE || people.iter().any(|other| other.1 != *name && more.contains(&other.0)) {
                break;
            }
            best = more;
        }
        if all.last().is_none_or(|last| last.end <= best.start) {
            all.push(best);
        }
    }
    all
}

/// The name on a tile, or nothing where it is the person's own or none can be read.
fn name(tile: &[Part], me: &[String]) -> Option<String> {
    let mut texts: Vec<(&str, bool)> = vec![];
    let mut button = None;
    for part in tile {
        // What a button says is about the button.
        if button.is_some_and(|depth| part.depth > depth) {
            continue;
        }
        button = matches!(&*part.role, "AXButton" | "AXMenuButton" | "AXPopUpButton" | "AXMenu").then_some(part.depth);
        let is_icon = part.classes.iter().any(|class| class.contains("symbols") || class.contains("icon"));
        if button.is_none() && !is_icon {
            texts.extend(part.words.iter().map(|words| (words.trim(), part.classes.iter().any(|class| class == "notranslate"))));
        }
    }
    if texts.iter().any(|(words, _)| words.ends_with("(You)") || *words == "You") {
        return None;
    }
    let on_button = tile.iter().flat_map(|part| &part.words).find_map(|words| words.strip_prefix(OPTIONS));
    // An icon is written as its name, such as mic_off.
    let is_name = |words: &str| words.chars().any(char::is_alphabetic) && !words.contains('_') && words.chars().count() <= 80 && words.chars().any(char::is_uppercase) | words.chars().any(|c| c.is_alphabetic() && !c.is_ascii());
    let written = || texts.iter().find(|(words, own)| *own && is_name(words)).or_else(|| texts.iter().find(|(words, _)| is_name(words))).map(|one| one.0);
    let name = on_button.or_else(written)?;
    // "Laura Chen (Presenting)".
    let name = name.split(" (").next().unwrap_or(name).trim();
    (!name.is_empty() && !is_me(name, me)).then(|| name.to_string())
}

/// Whether this is the person, who can be called several things.
pub fn is_me(name: &str, me: &[String]) -> bool {
    let name = plain(name);
    name == "you" || me.iter().any(|own| !own.is_empty() && plain(own) == name)
}

fn plain(name: &str) -> String {
    name.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(str::to_lowercase).collect::<Vec<_>>().join(" ")
}

/// A way to know who speaks: the turns that it has found, and how many times it has come and gone.
#[derive(Clone, Debug, Default)]
struct Sign {
    turns: Vec<Turn>,
    on: BTreeSet<String>,
    flips: u32,
}

impl Sign {
    fn look(&mut self, at: f32, on: BTreeSet<String>) {
        self.flips += on.symmetric_difference(&self.on).count() as u32;
        // Where two are marked nobody can say whose words they are.
        if on.len() == 1 && let Some(name) = on.first() {
            match self.turns.last_mut().filter(|last| last.name == *name && at - last.till <= GAP) {
                Some(last) => last.till = at,
                None => self.turns.push(Turn { from: (at - STEP).max(0.0), till: at, name: name.clone() }),
            }
        }
        self.on = on;
    }

    /// What never changes marks something else.
    fn works(&self) -> bool {
        self.flips >= 3 && !self.turns.is_empty()
    }
}

/// Looks at the page for as long as a call goes on.
#[derive(Clone, Debug, Default)]
pub struct Who {
    /// What the person is called.
    me: Vec<String>,
    marked: Sign,
    moved: Sign,
    /// The classes of each tile the last time, and when they were others.
    tiles: HashMap<String, (BTreeMap<String, usize>, Vec<f32>)>,
    people: Vec<(String, u32)>,
    /// When the button to leave was there last, and in how many looks since then it was not.
    leave: Option<(f32, u32)>,
    log: String,
}

impl Who {
    pub fn new(me: Vec<String>) -> Self {
        Self { me, ..Self::default() }
    }

    /// The whole page, for whether the person is still in the call. Only where the button to leave was seen before does it say something that it is gone.
    pub fn stay(&mut self, at: f32, parts: &[Part]) {
        if parts.iter().flat_map(|part| &part.words).any(|words| LEAVE.contains(&words.trim())) {
            self.leave = Some((at, 0));
        } else if let Some(leave) = &mut self.leave && parts.len() >= PAGE && tiles(parts).is_empty() {
            leave.1 += 1;
        }
    }

    /// Whether the person is still in the call, as far as the page has shown it until now.
    pub fn room(&self, now: f32) -> Room {
        match self.leave {
            Some((_, gone)) if gone >= GONE => Room::Left,
            Some((at, _)) if now - at <= HOLDS => Room::In,
            Some(_) => Room::Meet,
            None => Room::Unseen,
        }
    }

    /// The tiles as they are now, each with all of its parts.
    pub fn look(&mut self, at: f32, tiles: &[Vec<Part>]) {
        let (mut marked, mut moved) = (BTreeSet::new(), BTreeSet::new());
        for tile in tiles {
            let has_mark = || tile.iter().flat_map(|part| &part.classes).any(|class| class == SPEAKS);
            let (name, speaks) = teams::read(tile, &self.me).unwrap_or_else(|| (name(tile, &self.me), has_mark()));
            let Some(name) = name else { continue };
            let who = self.people.iter().position(|one| one.0 == name).unwrap_or_else(|| { self.people.push((name.clone(), 0)); self.people.len() - 1 });
            self.people[who].1 += 1;
            let mut classes: BTreeMap<String, usize> = BTreeMap::new();
            tile.iter().flat_map(|part| &part.classes).for_each(|class| *classes.entry(class.clone()).or_default() += 1);
            if speaks {
                marked.insert(name.clone());
            }
            let is_new = !self.tiles.contains_key(&name);
            let (old, times) = self.tiles.entry(name.clone()).or_default();
            if !is_new && *old != classes {
                times.push(at);
                let changed = |one: &BTreeMap<String, usize>, other: &BTreeMap<String, usize>, sign: char| one.iter().filter(|(class, count)| other.get(*class).is_none_or(|had| had < *count)).map(|(class, _)| format!(" {sign}{class}")).collect::<String>();
                let line = format!("{at:.1} person {}{}{}\n", who + 1, changed(&classes, old, '+'), changed(old, &classes, '-'));
                if self.log.len() < LOG { self.log.push_str(&line) }
            }
            *old = classes;
            times.retain(|time| at - time <= WITHIN);
            if times.len() >= MOVES {
                moved.insert(name);
            }
        }
        self.marked.look(at, marked);
        self.moved.look(at, moved);
    }

    /// Notes how the page is made, for the day on which the names are not found any more. What it says is not in there, only how long it is.
    pub fn note(&mut self, at: f32, parts: &[Part], found: usize) {
        if self.log.len() >= LOG / 2 {
            return;
        }
        self.log.push_str(&format!("\n{at:.1} the page has {} parts and {found} tiles\n", parts.len()));
        for part in parts {
            let words: Vec<String> = part.words.iter().map(|words| hidden(words)).collect();
            self.log.push_str(&format!("{}{} [{}] {}\n", " ".repeat(part.depth.min(60)), part.role, part.classes.join(" "), words.join(" | ")));
            if self.log.len() >= LOG / 2 {
                return;
            }
        }
    }

    pub fn log(&self) -> &str {
        &self.log
    }

    /// Whose turn it was, as far as Meet has shown it.
    pub fn turns(&self) -> Vec<Turn> {
        [&self.marked, &self.moved].into_iter().find(|sign| sign.works()).map(|sign| sign.turns.clone()).unwrap_or_default()
    }

    /// The others who were there.
    pub fn people(&self) -> Vec<String> {
        self.people.iter().filter(|one| one.1 >= SEEN).map(|one| one.0.clone()).collect()
    }
}

/// The same words without what they say. The names of icons and what stands on buttons stay.
fn hidden(words: &str) -> String {
    const STAY: [&str; 45] = ["More", "options", "for", "Pin", "Unpin", "Mute", "microphone", "camera", "Turn", "on", "off", "to", "your", "main", "screen", "You", "People", "Leave", "call", "Call", "controls", "Presenting", "others", "Captions", "captions", "Reframe", "Chat", "Meet", "is", "speaking", "muted", "remove", "Context", "context", "menu", "available", "Has", "Myself", "video", "Nobody", "Unmuted", "Muted", "Microsoft", "Teams", "compact"];
    let words: String = words.chars().take(120).collect();
    words.split(' ').map(|word| if STAY.contains(&word.trim_end_matches(',')) || word.contains('_') && word.chars().all(|c| c.is_ascii_lowercase() || c == '_') { word.to_string() } else {
        word.chars().map(|c| if c.is_uppercase() { 'X' } else if c.is_alphabetic() { 'x' } else if c.is_numeric() { '0' } else { c }).collect()
    }).collect::<Vec<_>>().join(" ")
}

/// Which voice belongs to whom.
pub fn voices(lines: &[Line], turns: &[Turn]) -> BTreeMap<u16, String> {
    let mut all: BTreeMap<u16, (f32, BTreeMap<&str, f32>)> = BTreeMap::new();
    for line in lines {
        let Voice::Other(voice) = line.voice else { continue };
        let (long, names) = all.entry(voice).or_default();
        *long += line.till - line.from;
        for turn in turns {
            let shared = turn.till.min(line.till) - turn.from.max(line.from);
            if shared > 0.0 {
                *names.entry(&turn.name).or_default() += shared;
            }
        }
    }
    all.into_iter().filter_map(|(voice, (long, names))| {
        let sum: f32 = names.values().sum();
        let (name, most) = names.into_iter().max_by(|one, two| one.1.total_cmp(&two.1))?;
        (most >= PROOF && most >= SHARE * sum && most >= COVER * long).then(|| (voice, name.to_string()))
    }).collect()
}

/// The guest whom Meet calls so, by the name in the calendar. Somebody who was not invited keeps the name that Meet has.
fn guest(name: &str, guests: &[(String, String)]) -> String {
    let (own, words) = (plain(name), |text: &str| plain(text).split(' ').map(String::from).collect::<BTreeSet<_>>());
    if let Some(same) = guests.iter().find(|one| plain(&one.0) == own) {
        return same.0.trim().to_string();
    }
    // "Laura" is Laura Chen if there is only one Laura.
    let short = words(name);
    let mut fit = guests.iter().filter(|one| !one.0.trim().is_empty() && short.is_subset(&words(&one.0)));
    match (fit.next(), fit.next()) { (Some(one), None) => one.0.trim().to_string(), _ => name.to_string() }
}

/// Gives the voices of a call the names that Meet has shown. What the person has said stays.
pub fn settle(call: &mut Call) {
    for (voice, name) in voices(&call.lines, &call.turns) {
        call.names.entry(voice).or_insert_with(|| guest(&name, &call.guests));
    }
    // One other person, so there is nobody else that it could be. The calendar knows less than Meet about who came.
    if let [one] = &*call.people && call.guests.len() <= 1 && call.lines.iter().any(|line| line.voice == Voice::Other(0)) {
        call.names.entry(0).or_insert_with(|| guest(one, &call.guests));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(depth: usize, role: &str, words: &[&str], classes: &[&str]) -> Part {
        Part { depth, role: role.into(), words: words.iter().map(|one| one.to_string()).collect(), classes: classes.iter().map(|one| one.to_string()).collect() }
    }

    /// A tile as Meet makes it: around the picture, with a button, the name and an icon.
    fn tile(class: &str, name: &str, more: &[&str]) -> Vec<Part> {
        let options = format!("{OPTIONS}{name}");
        vec![
            part(3, "AXGroup", &[], &[&[class][..], more].concat()), part(4, "AXButton", &[&options], &["VfPpkd"]), part(5, "AXStaticText", &["more_vert"], &["google-symbols"]),
            part(4, "AXGroup", &[], &["notranslate"]), part(5, "AXStaticText", &[name], &["notranslate"]), part(4, "AXStaticText", &["mic_off"], &["google-symbols"]),
        ]
    }

    fn page(class: &str, names: &[&str]) -> Vec<Part> {
        let mut all = vec![part(0, "AXWebArea", &["Meet"], &[]), part(1, "AXGroup", &[], &["main"]), part(2, "AXGroup", &[], &["grid"])];
        names.iter().for_each(|name| all.extend(tile(class, name, &[])));
        all.extend([part(1, "AXToolbar", &["Call controls"], &[]), part(2, "AXButton", &["Leave call"], &[])]);
        all
    }

    #[test]
    fn finds_the_tiles_by_their_class_or_by_their_buttons() {
        for class in [TILE, "somethingNew"] {
            let page = page(class, &["Laura Chen", "Tomas Vega", "Ana Reyes"]);
            let found = tiles(&page);
            assert_eq!(found, [3..9, 9..15, 15..21], "{class}");
            let me = ["Ana Reyes".to_string()];
            assert_eq!(found.into_iter().map(|one| name(&page[one], &me)).collect::<Vec<_>>(), [Some("Laura Chen".into()), Some("Tomas Vega".into()), None]);
        }
        assert!(tiles(&page("somethingNew", &["Laura Chen"])).is_empty(), "one button alone says nothing about where its tile ends");
        assert!(tiles(&[]).is_empty());
    }

    #[test]
    fn reads_a_name_and_no_icon_and_no_button() {
        let read = |words: &[&str], role: &str| name(&[part(0, "AXGroup", &[], &[TILE]), part(1, role, words, &[])], &[]);
        assert_eq!(read(&["Laura Chen (Presenting)"], "AXStaticText"), Some("Laura Chen".into()));
        assert_eq!(read(&["Zoë"], "AXStaticText"), Some("Zoë".into()));
        assert_eq!(read(&["李雷"], "AXStaticText"), Some("李雷".into()));
        for nobody in [&["mic_off"][..], &["You"], &["Ana Reyes (You)"], &["12:30"], &[]] {
            assert_eq!(read(nobody, "AXStaticText"), None, "{nobody:?}");
        }
        assert_eq!(read(&["Reframe"], "AXButton"), None);
    }

    #[test]
    fn knows_whose_turn_it_was() {
        let mut who = Who::new(vec!["Ana Reyes".into()]);
        let mut at = 0.0;
        // Laura for ten seconds, both for two, Tomas for ten, and Ana, whom nobody has to name.
        for (count, on) in [(20, &["Laura Chen"][..]), (4, &["Laura Chen", "Tomas Vega"]), (4, &[]), (20, &["Tomas Vega"]), (10, &["Ana Reyes"])] {
            for _ in 0..count {
                at += STEP;
                who.look(at, &["Laura Chen", "Tomas Vega", "Ana Reyes"].map(|name| tile(TILE, name, if on.contains(&name) { &[SPEAKS] } else { &[] })));
            }
        }
        assert_eq!(who.turns(), [Turn { from: 0.0, till: 10.0, name: "Laura Chen".into() }, Turn { from: 14.0, till: 24.0, name: "Tomas Vega".into() }]);
        assert_eq!(who.people(), ["Laura Chen", "Tomas Vega"]);
        assert!(who.log().contains("person 2 +kssMZb") && !who.log().contains("Laura"));
    }

    #[test]
    fn sees_that_the_person_has_left() {
        let there = page(TILE, &["Laura Chen", "Ana Reyes"]);
        let after: Vec<Part> = [part(0, "AXWebArea", &["Meet"], &[])].into_iter().chain(["You left the meeting", "Rejoin", "Return to home screen", "Submit feedback"].iter().flat_map(|words| [part(1, "AXGroup", &[], &[]), part(2, "AXGroup", &[], &[]), part(3, "AXStaticText", &[words], &[])])).collect();
        let mut who = Who::default();
        // The page before the call has no such button either, and says nothing.
        who.stay(1.0, &after);
        who.stay(2.0, &after);
        assert_eq!(who.room(2.0), Room::Unseen);
        who.stay(9.0, &there);
        assert_eq!((who.room(10.0), who.room(60.0)), (Room::In, Room::Meet), "nobody could look for a while");
        // While the page is made anew there is nearly nothing on it, and one look alone is not enough.
        (0..5).for_each(|_| who.stay(61.0, &after[..3]));
        who.stay(62.0, &after);
        assert_ne!(who.room(62.0), Room::Left);
        who.stay(65.0, &there);
        who.stay(68.0, &after);
        assert_eq!(who.room(68.0), Room::In);
        who.stay(71.0, &after);
        assert_eq!(who.room(71.0), Room::Left);
        // The bar with the buttons is gone, but the people are still there.
        let mut who = Who::default();
        who.stay(1.0, &there);
        (0..5).for_each(|_| who.stay(4.0, &there[..there.len() - 1]));
        assert_eq!(who.room(4.0), Room::In);
    }

    #[test]
    fn a_mark_that_never_changes_is_none() {
        let mut who = Who::default();
        for n in 1..60 {
            who.look(n as f32 * STEP, &[tile(TILE, "Laura Chen", &[SPEAKS]), tile(TILE, "Tomas Vega", &[])]);
        }
        assert!(who.turns().is_empty() && who.people().len() == 2);
    }

    #[test]
    fn goes_by_what_moves_when_the_mark_has_another_name() {
        let mut who = Who::default();
        for n in 1..=80 {
            let bars = |on: bool| if on && n % 2 == 0 { &["high"][..] } else { &["low"] };
            who.look(n as f32 * STEP, &[tile(TILE, "Laura Chen", bars(n <= 40)), tile(TILE, "Tomas Vega", bars(n > 40))]);
        }
        let turns = who.turns();
        assert_eq!(turns.iter().map(|turn| &*turn.name).collect::<Vec<_>>(), ["Laura Chen", "Tomas Vega"]);
        assert!(turns.iter().all(|turn| turn.till - turn.from > 15.0), "{turns:?}");
    }

    #[test]
    fn gives_the_voices_their_names() {
        let line = |from: f32, till: f32, voice: Voice| Line { from, till, voice, ..Line::default() };
        let turn = |from: f32, till: f32, name: &str| Turn { from, till, name: name.into() };
        let guests = vec![("Laura Chen".to_string(), "laura@chenandmoss.example".to_string()), (String::new(), "tomas@chenandmoss.example".to_string())];
        let mut call = Call {
            guests, lines: vec![line(0.0, 10.0, Voice::Other(1)), line(10.0, 14.0, Voice::Me), line(14.0, 24.0, Voice::Other(2)), line(30.0, 32.0, Voice::Other(3)), line(40.0, 50.0, Voice::Other(4))],
            turns: vec![turn(0.5, 10.5, "Laura"), turn(14.5, 24.0, "Tomas Vega"), turn(30.0, 32.0, "Laura"), turn(40.0, 45.0, "Laura"), turn(45.0, 50.0, "Tomas Vega")], ..Call::default()
        };
        call.names.insert(2, "Somebody else".into());
        settle(&mut call);
        assert_eq!(call.names.into_iter().collect::<Vec<_>>(), [(1, "Laura Chen".into()), (2, "Somebody else".into())], "two seconds are no proof, and neither is half of a voice");
        // Nobody was invited, and one person was there.
        let mut call = Call { lines: vec![line(0.0, 4.0, Voice::Other(0))], people: vec!["Tomas Vega".into()], ..Call::default() };
        settle(&mut call);
        assert_eq!(call.name(Voice::Other(0)), "Tomas Vega");
        assert_eq!(guest("Laura", &[("Laura Chen".into(), String::new()), ("Laura Moss".into(), String::new())]), "Laura", "there are two of them");
    }

    #[test]
    fn notes_the_page_without_what_it_says() {
        let mut who = Who::default();
        who.note(2.0, &page(TILE, &["Laura Chen"]), 1);
        assert!(who.log().contains("AXButton [VfPpkd] More options for Xxxxx Xxxx") && who.log().contains("mic_off") && !who.log().contains("Laura"), "{}", who.log());
        let many: Vec<Part> = (0..20_000).map(|n| part(n % 9, "AXGroup", &["Secret words"], &["a", "b"])).collect();
        who.note(3.0, &many, 0);
        assert!(who.log().len() < LOG && !who.log().contains("Secret"));
    }
}
