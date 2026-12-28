//! Microsoft Teams on this Mac: whether there is a call, and who speaks in it. Its windows are web pages, so macOS describes them as it does the page of Google Meet, and `names` makes turns and names of
//! what is found here.
//!
//! In the window of a call everybody has a tile, and the one of whoever speaks gets a frame. When the person works on something else a small window takes its place, with a line that says who speaks. Teams
//! in a browser shows the frame in a way that macOS does not tell, so there are no names from there.
use std::ops::Range;

use super::names::{Part, is_me, whole};
use super::watch::Used;

/// As the app is called in `watch`.
pub const APP: &str = "Teams";
/// The class of the frame around the tile of whoever speaks.
const FRAME: &str = "vdi-frame-occlusion";
/// What the tile of somebody says at its end, as in "Laura Chen (Guest), muted, Context menu is available". The person's own begins with the other one.
const MENU: &str = "context menu";
const MYSELF: &str = "Myself video";
/// The line in the small window: "Laura Chen is speaking", or "Nobody is speaking".
const SPEAKS: &str = " is speaking";
const NOBODY: [&str; 2] = ["Nobody", "You are speaking"];
/// What a tile says about somebody, where that begins with a capital letter. A name can have a comma in it too.
const STATES: [&str; 6] = ["Muted", "Unmuted", "Hand raised", "Presenting", "Pinned", "Spotlighted"];
/// The windows of the app that never hold a call, by the first part of their titles.
const SECTIONS: [&str; 12] = ["Activity", "Chat", "Teams", "Teams and channels", "Calendar", "Calls", "Files", "OneDrive", "Apps", "Copilot", "Settings", "Microsoft Teams"];

/// Whether Teams is in a call, by what an app does to keep the Mac awake: the name that macOS knows the app by, and how the app calls it.
pub fn is_call(id: &str, name: &str) -> bool {
    let name = name.to_lowercase();
    (super::watch::app(id).is_some_and(|app| app.0 == APP) || name.contains("teams")) && ["call", "meeting"].iter().any(|word| name.contains(word))
}

/// Teams can have the microphone open from the moment it starts, so that alone says nothing about a call. Where it is known whether there is one, that counts.
pub fn settle(used: &mut Vec<Used>, in_call: Option<bool>) {
    match in_call {
        Some(true) => used.iter_mut().filter(|one| one.app == APP).for_each(|one| (one.hears, one.plays) = (true, true)),
        Some(false) => used.retain(|one| one.app != APP),
        None => {}
    }
}

/// In which order to look into its windows: the small one that stands in for the call first, and none that shows something else.
pub fn rank(title: &str) -> Option<u32> {
    let first = title.split(" | ").next().unwrap_or_default().trim();
    if SECTIONS.contains(&first) {
        return None;
    }
    Some(u32::from(!title.to_lowercase().contains("compact view")))
}

/// What the tile of somebody says about them.
fn label(part: &Part) -> Option<&str> {
    part.words.iter().map(|words| words.trim()).find(|words| part.role == "AXMenuItem" && words.to_lowercase().contains(MENU))
}

/// Whom the line in the small window names. What somebody has written in the chat is no such line.
fn line(part: &Part) -> Option<&str> {
    part.words.iter().find_map(|words| words.trim().strip_suffix(SPEAKS)).filter(|_| part.role != "AXStaticText")
}

/// Where the tiles of the people are, and the line with who speaks.
pub fn tiles(parts: &[Part]) -> Vec<Range<usize>> {
    let mut all: Vec<Range<usize>> = vec![];
    for (at, part) in parts.iter().enumerate() {
        if (label(part).is_some() || line(part).is_some()) && all.last().is_none_or(|last| last.end <= at) {
            all.push(whole(parts, at));
        }
    }
    all
}

/// Who that is, unless it is the person or nobody, and whether they speak. Nothing where this is no tile of Teams.
pub fn read(tile: &[Part], me: &[String]) -> Option<(Option<String>, bool)> {
    let first = tile.first()?;
    let named = |name: &str| {
        // "Laura Chen (Guest)".
        let name = name.split(" (").next().unwrap_or(name).trim();
        (!name.is_empty() && !NOBODY.contains(&name) && !is_me(name, me)).then(|| name.to_string())
    };
    if let Some(name) = line(first) {
        return Some((named(name), true));
    }
    let label = label(first)?;
    if label.starts_with(MYSELF) {
        return Some((None, false));
    }
    // The name stands on the tile as well, and that says where it ends in "Chen, Laura, muted".
    let written = tile[1..].iter().filter(|part| part.role == "AXStaticText").flat_map(|part| &part.words).map(|words| words.trim()).filter(|words| !words.is_empty() && label.strip_prefix(words).is_some_and(|rest| rest.starts_with(", ")));
    let mut pieces: Vec<&str> = label.split(", ").collect();
    let is_state = |piece: &str| piece.to_lowercase().contains(MENU) || STATES.contains(&piece) || piece.chars().next().is_none_or(char::is_lowercase);
    let mut says = false;
    while pieces.len() > 1 && is_state(pieces[pieces.len() - 1]) {
        says |= matches!(pieces.pop(), Some("speaking" | "is speaking"));
    }
    let name = written.max_by_key(|words| words.len()).map_or_else(|| pieces.join(", "), String::from);
    Some((named(&name), says || tile.iter().flat_map(|part| &part.classes).any(|class| class == FRAME)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calls::names::{STEP, Turn, Who};
    use crate::calls::watch::{Do, Room, Starts, Watch};

    fn part(depth: usize, role: &str, words: &[&str], classes: &[&str]) -> Part {
        Part { depth, role: role.into(), words: words.iter().map(|one| one.to_string()).collect(), classes: classes.iter().map(|one| one.to_string()).collect() }
    }

    /// A tile as Teams makes it: what it says about somebody, the first letters, the name, and the frame that is there all the time and changes its look.
    fn tile(label: &str, name: &str, speaks: bool) -> Vec<Part> {
        vec![
            part(5, "AXMenuItem", &[label], &["fui-Flex"]), part(6, "AXGroup", &[], &[]), part(7, "AXStaticText", &[&name[..1]], &[]), part(7, "AXStaticText", &[name], &[]),
            part(6, "AXGroup", &[], if speaks { &["fui-Flex", FRAME, "___1vvhwjq"] } else { &["fui-Flex", "___dv8x4j0"] }),
        ]
    }

    fn window(tiles: &[Vec<Part>]) -> Vec<Part> {
        let mut all = vec![part(0, "AXWindow", &["Oak | Chen and Moss | Microsoft Teams"], &[]), part(1, "AXWebArea", &["Oak"], &[]), part(2, "AXMenuItem", &["Mute"], &[])];
        tiles.iter().for_each(|tile| all.extend(tile.iter().cloned()));
        all.extend([part(2, "AXButton", &["Leave"], &[]), part(2, "AXStaticText", &["Tomas is speaking"], &[])]);
        all
    }

    #[test]
    fn an_open_app_is_no_call() {
        assert!(is_call("com.microsoft.teams2", "Microsoft Teams Call in progress") && is_call("", "Microsoft Teams Call in progress") && is_call("com.microsoft.teams2", "Meeting"));
        assert!(!is_call("com.microsoft.teams2", "Video Wake Lock") && !is_call("us.zoom.xos", "Call in progress") && !is_call("", ""));
        let (teams, meet) = (Used { app: APP, hears: true, plays: false }, Used { app: "Chrome", hears: true, plays: true });
        let after = |in_call: Option<bool>| { let mut used = vec![teams, meet]; settle(&mut used, in_call); used };
        assert_eq!((after(Some(false)), after(None), after(Some(true))), (vec![meet], vec![teams, meet], vec![Used { plays: true, ..teams }, meet]));
    }

    #[test]
    fn a_call_elsewhere_begins_and_ends_while_teams_is_open() {
        let mut watch = Watch::default();
        // Teams has the microphone all the time, and Google Meet or Teams has a call.
        let run = |watch: &mut Watch, from: u32, till: u32, meets: bool, in_teams: bool| (from..till).filter_map(|now| {
            let mut used = vec![Used { app: APP, hears: true, plays: false }];
            if meets { used.push(Used { app: "Chrome", hears: true, plays: true }) }
            settle(&mut used, Some(in_teams));
            let act = watch.look(now, &used, Starts::Alone, true, Room::Unseen);
            if let Do::Begin(_) = act { watch.began(now) }
            if act == Do::End { watch.ended() }
            (act != Do::Nothing).then_some((now, act))
        }).collect::<Vec<_>>();
        assert_eq!(run(&mut watch, 0, 60, false, false), [], "nobody is asked because an app is open");
        assert_eq!(run(&mut watch, 60, 120, true, false), [(63, Do::Begin("Chrome"))]);
        assert_eq!(run(&mut watch, 120, 200, false, false), [(127, Do::End)]);
        assert_eq!(run(&mut watch, 200, 300, false, true), [(203, Do::Begin(APP))]);
        assert_eq!(run(&mut watch, 300, 400, false, false), [(307, Do::End)]);
    }

    #[test]
    fn looks_only_into_the_windows_of_a_call() {
        let titles = ["Chat | Laura Chen | Microsoft Teams", "Oak | Chen and Moss | Microsoft Teams", "Calendar | Microsoft Teams", "Meeting compact view | Oak | Microsoft Teams", "Chat about oak | Microsoft Teams", "Microsoft Teams"];
        assert_eq!(titles.map(rank), [None, Some(1), None, Some(0), Some(1), None]);
    }

    #[test]
    fn reads_the_name_and_leaves_out_the_rest() {
        let me = ["Ana Reyes".to_string()];
        let read = |label: &str, name: &str, speaks: bool| read(&tile(label, name, speaks), &me).unwrap();
        assert_eq!(read("Laura Chen (Guest), video is on, Context menu is available", "Laura Chen (Guest)", true), (Some("Laura Chen".into()), true));
        assert_eq!(read("Chen, Laura, muted, Context menu is available", "Chen, Laura", false), (Some("Chen, Laura".into()), false));
        // Without the name on the tile what it says has to do.
        assert_eq!(read("Chen, Laura, Hand raised, muted, Context menu is available", "-", false).0, Some("Chen, Laura".into()));
        assert_eq!(read("Laura Chen, speaking, Context menu is available", "-", false), (Some("Laura Chen".into()), true));
        assert_eq!((read("Myself video, Ana Reyes, Unmuted, Has context menu", "Ana Reyes", true).0, read("Ana Reyes, Context menu is available", "Ana Reyes", true).0), (None, None));
        assert!(super::read(&[part(0, "AXGroup", &["Laura Chen"], &["oZRSLe"])], &me).is_none(), "a tile of Google Meet is for somebody else");
    }

    #[test]
    fn knows_whose_turn_it_was_in_both_windows() {
        let mut who = Who::new(vec!["Ana Reyes".into()]);
        let mut at = 0.0;
        let mut look = |parts: &[Part], count: u32| for _ in 0..count {
            at += STEP;
            let found = tiles(parts);
            who.look(at, &found.into_iter().map(|one| parts[one].to_vec()).collect::<Vec<_>>());
        };
        let large = |laura: bool, tomas: bool, me: bool| window(&[tile("Laura Chen, video is on, Context menu is available", "Laura Chen", laura), tile("Tomas Vega (Guest), Context menu is available", "Tomas Vega (Guest)", tomas), tile("Myself video, Ana Reyes, Unmuted, Has context menu", "Ana Reyes", me)]);
        let small = |words: &str| vec![part(0, "AXWindow", &["Meeting compact view"], &[]), part(1, "AXGroup", &[words], &[])];
        assert_eq!(tiles(&large(true, false, false)).len(), 3, "neither a menu nor what stands in the chat is a tile");
        look(&large(true, false, false), 20);
        look(&large(false, false, true), 4);
        look(&large(false, true, false), 20);
        // The person goes on with something else, and the small window takes over.
        look(&small("Nobody is speaking"), 4);
        look(&small("Laura Chen is speaking"), 10);
        look(&small("You are speaking is speaking"), 4);
        let turn = |from: f32, till: f32, name: &str| Turn { from, till, name: name.into() };
        assert_eq!(who.turns(), [turn(0.0, 10.0, "Laura Chen"), turn(12.0, 22.0, "Tomas Vega"), turn(24.0, 29.0, "Laura Chen")]);
        assert_eq!(who.people(), ["Laura Chen", "Tomas Vega"]);
        who.note(at, &large(true, false, false), 3);
        assert!(who.log().contains("Xxxxx Xxxx, video is on, Context menu is available") && !who.log().contains("Laura") && !who.log().contains("Reyes"), "{}", who.log());
    }
}
