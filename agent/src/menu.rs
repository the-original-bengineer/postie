//! What stands in the menu under the icon in the menu bar at each moment: first what can be done about a call, then what is left of today, then who needs the person today. It is worked out on this Mac from
//! what the app knows already. While a call is recorded no names and no mail stand there, because the person may be showing their screen.
use agenda::{Answer, Event, day};
use engine::when;

use crate::calls;

/// So many meetings and so many people are in the menu. The rest is one press away.
const MEETINGS: usize = 3;
const PEOPLE: usize = 3;
/// A longer line would make the whole menu wide.
const WIDE: usize = 44;
/// So many minutes before a meeting the icon begins to count, and the menu within the hour.
const COUNTS: u32 = 10;
const HOUR: u32 = 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    Record,
    /// Records the call that the person is in as the meeting that is on.
    Here,
    /// Goes to the meeting that is near, and records it or not.
    Join(bool),
    Stop,
    Rest,
    Bar,
    /// The page of a call.
    Call(u32),
    /// A meeting in the calendar, by its start and its title.
    Meeting(u32, String),
    Mail(u32),
    Needs,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub title: String,
    pub about: String,
    /// What stands at its right, such as how long it is until then.
    pub badge: String,
    pub act: Act,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Part {
    pub head: String,
    pub lines: Vec<Line>,
}

/// The call that is being recorded.
#[derive(Clone, Debug, Default)]
pub struct Taping {
    pub title: String,
    pub rests: bool,
    /// The bar that floats over the call is put away.
    pub is_away: bool,
}

/// What can be done about the meeting that is on or begins soon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Near {
    /// The person can go to its call.
    Join,
    /// They are in it already.
    Here,
    /// It has no call. What is recorded now belongs to it all the same.
    Room,
}

/// Somebody who waits for the person.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Waits {
    pub mail: u32,
    pub name: String,
    pub wants: String,
}

#[derive(Clone, Debug, Default)]
pub struct Moment<'a> {
    pub now: u32,
    pub taping: Option<Taping>,
    /// The last call, as long as the person has not opened it: which one, its title, and how far it is.
    pub last: Option<(u32, String, String)>,
    pub near: Option<(&'a Event, Near)>,
    /// The app in which the person has a call now.
    pub app: Option<&'static str>,
    pub events: &'a [Event],
    /// Those who need the person today, the most urgent first, and how many wait for them in all.
    pub today: Vec<Waits>,
    pub total: usize,
}

fn line(title: &str, about: &str, badge: String, act: Act) -> Line {
    Line { title: cut(title), about: cut(about), badge, act }
}

fn cut(words: &str) -> String {
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.chars().count() <= WIDE {
        return words;
    }
    format!("{}\u{2026}", words.chars().take(WIDE - 1).collect::<String>().trim_end())
}

fn named(event: &Event) -> &str {
    if event.title.trim().is_empty() { "Busy" } else { &event.title }
}

/// "Laura Chen and 2 others"
fn with(event: &Event) -> String {
    let people: Vec<String> = day::people(event).into_iter().map(day::called).collect();
    match &people[..] {
        [] => String::new(),
        [one] => one.clone(),
        [one, other] => format!("{one} and {other}"),
        [one, rest @ ..] => format!("{one} and {} others", rest.len()),
    }
}

fn minutes(event: &Event, now: u32) -> u32 {
    event.start.saturating_sub(now).div_ceil(60)
}

/// "in 8 min"
fn left(event: &Event, now: u32) -> String {
    match minutes(event, now) { 0 => "now".into(), n => format!("in {n} min") }
}

fn comes(event: &Event, now: u32) -> bool {
    event.start > now && !event.whole_day && !event.is_veiled && event.said != Answer::No
}

/// All of it but the commands that are always the same.
pub fn parts(of: &Moment) -> Vec<Part> {
    if let Some(call) = &of.taping {
        return vec![Part { head: cut(&format!("{}: {}", if call.rests { "Paused" } else { "Recording" }, call.title)), lines: vec![
            line("Stop Recording", "", String::new(), Act::Stop),
            line(if call.rests { "Go On Recording" } else { "Pause Recording" }, "", String::new(), Act::Rest),
            line(if call.is_away { "Show the Recording Bar" } else { "Hide the Recording Bar" }, "", String::new(), Act::Bar),
        ] }];
    }
    let mut all = vec![];
    if let Some((id, title, says)) = &of.last {
        all.push(Part { head: "Your last call".into(), lines: vec![line(title, says, String::new(), Act::Call(*id))] });
    }
    let joins = of.near.filter(|near| near.1 == Near::Join).map(|near| near.0);
    if let Some(event) = joins {
        let begins = if event.start > of.now { left(event, of.now) } else { "now".into() };
        all.push(Part { head: cut(&format!("{}, {begins}", named(event))), lines: vec![line("Join and Record", &with(event), String::new(), Act::Join(true)), line("Join Without Recording", "", String::new(), Act::Join(false))] });
    }
    // Whatever is recorded now is put to the meeting that is near, so the menu says so before.
    let records = match (of.near, of.app) {
        (Some((event, Near::Here)), _) => line("Record This Call", named(event), String::new(), Act::Here),
        (None, Some(app)) => line("Record This Call", &format!("In {app}, not in your calendar"), String::new(), Act::Record),
        (Some((event, _)), app) => line(if app.is_some() { "Record This Call" } else { "Record Now" }, &format!("Goes with {}", named(event)), String::new(), Act::Record),
        (None, None) => line("Record Now", "Any call, or a talk in the room", String::new(), Act::Record),
    };
    all.push(Part { head: String::new(), lines: vec![records] });
    let is_shown = |event: &Event| joins.is_some_and(|one| one.id == event.id && one.start == event.start);
    let mut meetings: Vec<&Event> = of.events.iter().filter(|event| comes(event, of.now) && !is_shown(event)).collect();
    meetings.sort_by_key(|event| event.start);
    if !meetings.is_empty() {
        let lines = meetings.iter().take(MEETINGS).map(|event| {
            let badge = if minutes(event, of.now) <= HOUR { left(event, of.now) } else { String::new() };
            line(&format!("{} {}", when::at(event.start), named(event)), &with(event), badge, Act::Meeting(event.start, event.title.clone()))
        }).collect();
        all.push(Part { head: "Later today".into(), lines });
    }
    if of.total > 0 {
        let mut lines: Vec<Line> = of.today.iter().take(PEOPLE).map(|one| line(&one.name, &one.wants, String::new(), Act::Mail(one.mail))).collect();
        if of.total > lines.len() {
            lines.push(line(&format!("Show All {}", of.total), "", String::new(), Act::Needs));
        }
        all.push(Part { head: if of.today.is_empty() { "Nobody needs you today" } else { "Needs you today" }.into(), lines });
    }
    all
}

/// What stands beside the icon.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Beside {
    #[default]
    Minutes,
    People,
    Nothing,
}

impl Beside {
    pub const ALL: [(Self, &str, &str); 3] = [(Self::Minutes, "minutes", "Minutes to a meeting"), (Self::People, "people", "How many need you today"), (Self::Nothing, "nothing", "Nothing")];

    pub fn read(name: &str) -> Self {
        Self::ALL.iter().find(|one| one.1 == name).map_or(Self::Minutes, |one| one.0)
    }

    /// While a call is recorded it is always how long that is, because nobody should forget it.
    pub fn words(self, taped: Option<f32>, events: &[Event], today: usize, now: u32) -> String {
        if let Some(seconds) = taped {
            return calls::clock(seconds);
        }
        match self {
            Self::Minutes => events.iter().filter(|event| comes(event, now)).map(|event| minutes(event, now)).min().filter(|left| *left <= COUNTS).map(|left| format!("{left} min")).unwrap_or_default(),
            Self::People if today > 0 => today.to_string(),
            _ => String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use agenda::Guest;

    use super::*;

    const NOW: u32 = 1_798_452_000;

    fn event(title: &str, minutes: u32, guests: &[&str]) -> Event {
        let guests = guests.iter().map(|name| Guest { name: (*name).into(), address: format!("{}@chenandmoss.example", name.to_lowercase().replace(' ', ".")), ..Guest::default() }).collect();
        Event { id: title.into(), title: title.into(), start: NOW + minutes * 60, end: NOW + minutes * 60 + 1_800, guests, call: "https://meet.google.com/abc".into(), ..Event::default() }
    }

    fn told(of: &Moment) -> Vec<(String, Vec<String>)> {
        parts(of).into_iter().map(|part| (part.head, part.lines.into_iter().map(|line| line.title).collect())).collect()
    }

    fn acts(of: &Moment) -> Vec<Act> {
        parts(of).into_iter().flat_map(|part| part.lines).map(|line| line.act).collect()
    }

    fn people(n: u32) -> Vec<Waits> {
        (0..n).map(|n| Waits { mail: n, name: format!("Laura {n}"), wants: "Laura needs the price in writing".into() }).collect()
    }

    #[test]
    fn records_with_nothing_in_the_calendar() {
        let of = Moment { now: NOW, ..Moment::default() };
        assert_eq!(told(&of), [(String::new(), vec!["Record Now".to_string()])]);
        let in_call = parts(&Moment { app: Some("Slack"), ..of });
        assert_eq!((&*in_call[0].lines[0].title, &*in_call[0].lines[0].about, &in_call[0].lines[0].act), ("Record This Call", "In Slack, not in your calendar", &Act::Record));
    }

    #[test]
    fn joins_the_meeting_that_is_near() {
        let all = [event("Spring menu", 8, &["Laura Chen", "Tomas Lind", "Hannah Whit"]), event("Stand drawings", 90, &["Anna Weber"])];
        let of = Moment { now: NOW, near: Some((&all[0], Near::Join)), events: &all, ..Moment::default() };
        let parts = parts(&of);
        assert_eq!((&*parts[0].head, &*parts[0].lines[0].about), ("Spring menu, in 8 min", "Laura Chen and 2 others"));
        assert_eq!(acts(&of)[..3], [Act::Join(true), Act::Join(false), Act::Record]);
        // It stands at the top, so it is not in the list a second time. What is recorded by hand goes with it, and the menu says so.
        assert!(parts[1].lines[0].about == "Goes with Spring menu" && parts[2].lines.len() == 1 && parts[2].lines[0].title.ends_with("Stand drawings"));
        // In the call already there is nothing to join.
        let of = Moment { near: Some((&all[0], Near::Here)), app: Some("Chrome"), ..of };
        assert_eq!(acts(&of)[0], Act::Here);
        // Without a call it stays in the list.
        let of = Moment { near: Some((&all[0], Near::Room)), app: None, ..of };
        let parts = super::parts(&of);
        assert_eq!((acts(&of)[0].clone(), parts[1].lines.len(), &*parts[1].lines[0].badge, &*parts[1].lines[1].badge), (Act::Record, 2, "in 8 min", ""));
        let in_call = super::parts(&Moment { app: Some("Slack"), ..of });
        assert_eq!((&*in_call[0].lines[0].title, &*in_call[0].lines[0].about), ("Record This Call", "Goes with Spring menu"));
    }

    #[test]
    fn a_shared_screen_shows_no_names_and_no_mail() {
        let all = [event("Payroll", 30, &["Anna Weber"])];
        let taping = Taping { title: "Spring menu".into(), ..Taping::default() };
        let of = Moment { now: NOW, taping: Some(taping.clone()), last: Some((1, "Pay talk".into(), String::new())), near: Some((&all[0], Near::Join)), app: Some("Chrome"), events: &all, today: people(2), total: 5 };
        assert_eq!(told(&of), [("Recording: Spring menu".to_string(), vec!["Stop Recording".to_string(), "Pause Recording".into(), "Hide the Recording Bar".into()])]);
        let of = Moment { taping: Some(Taping { rests: true, is_away: true, ..taping }), ..of };
        assert_eq!(told(&of), [("Paused: Spring menu".to_string(), vec!["Stop Recording".to_string(), "Go On Recording".into(), "Show the Recording Bar".into()])]);
    }

    #[test]
    fn shows_a_few_and_the_way_to_the_rest() {
        let no = Event { said: Answer::No, ..event("Declined", 20, &[]) };
        let all = [event("Late", 200, &[]), no, event("Over", 0, &[]), Event { whole_day: true, ..event("Fair", 5, &[]) }, event("One", 30, &[]), event("Two", 60, &[]), event("Three", 120, &[])];
        let of = Moment { now: NOW, events: &all, today: people(5), total: 7, ..Moment::default() };
        let parts = parts(&of);
        assert_eq!(parts[1].lines.iter().map(|line| line.title.rsplit(' ').next().unwrap_or_default()).collect::<Vec<_>>(), ["One", "Two", "Three"]);
        assert_eq!(told(&of)[2], ("Needs you today".to_string(), vec!["Laura 0".to_string(), "Laura 1".into(), "Laura 2".into(), "Show All 7".into()]));
        assert_eq!(told(&Moment { today: people(2), total: 2, ..of.clone() })[2].1.len(), 2, "all of them stand there");
        assert_eq!(told(&Moment { today: vec![], total: 4, ..of })[2], ("Nobody needs you today".to_string(), vec!["Show All 4".to_string()]));
    }

    #[test]
    fn the_last_call_comes_first() {
        let of = Moment { now: NOW, last: Some((7, "A very long name of a meeting that nobody could read in a menu".into(), "The summary is ready".into())), ..Moment::default() };
        let parts = parts(&of);
        assert_eq!((&*parts[0].head, &parts[0].lines[0].act), ("Your last call", &Act::Call(7)));
        assert!(parts[0].lines[0].title.chars().count() <= WIDE && parts[0].lines[0].title.ends_with('\u{2026}'));
    }

    #[test]
    fn the_icon_counts_down() {
        let all = [event("Spring menu", 11, &[]), event("Later", 90, &[])];
        let says = |beside: Beside, taped: Option<f32>, now: u32| beside.words(taped, &all, 3, now);
        assert_eq!((says(Beside::Minutes, None, NOW), says(Beside::Minutes, None, NOW + 60), says(Beside::Minutes, None, NOW + 11 * 60 - 5)), (String::new(), "10 min".into(), "1 min".into()));
        assert_eq!((says(Beside::Minutes, None, NOW + 11 * 60), says(Beside::People, None, NOW), says(Beside::Nothing, None, NOW + 120)), (String::new(), "3".into(), String::new()));
        assert!(Beside::ALL.iter().all(|one| says(one.0, Some(754.0), NOW) == "12:34" && Beside::read(one.1) == one.0));
    }
}
