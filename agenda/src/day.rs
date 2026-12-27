//! What the brief says of the day: the greeting, how much is ahead, which meeting is next, and what the calendar has at any other hour of it.
use engine::when;

use crate::Event;
use crate::weather::hand;

const HOUR: u32 = 3_600;
/// Small numbers are words in a sentence.
const NUMBERS: [&str; 10] = ["No", "One", "Two", "Three", "Four", "Five", "Six", "Seven", "Eight", "Nine"];
/// Somebody who waits is named so far. After that they are counted.
const NAMED: usize = 2;

/// Somebody who waits for an answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Waits {
    pub name: String,
    pub address: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Day {
    pub now: u32,
    /// The hours that stand over the page.
    pub from: u32,
    pub till: u32,
    /// What is in the calendar today, the first one first.
    pub all: Vec<Event>,
    /// The first of tomorrow, for when today is over.
    pub tomorrow: Option<Event>,
    /// Whether any calendar is known here. Without one nobody can say that the day is free.
    pub is_known: bool,
    /// When the person stops working.
    pub ends: u32,
}

/// What the person got done today beside their meetings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Done {
    /// How many mails they sent, and to whom, each once.
    pub sent: usize,
    pub to: Vec<String>,
    /// The promises that they kept, and how many are still open although they were due.
    pub kept: Vec<String>,
    pub open: usize,
}

pub fn number(n: usize) -> String {
    NUMBERS.get(n).map_or_else(|| n.to_string(), |word| (*word).into())
}

/// How somebody is called by those who know them: the first word of their name.
pub fn first(name: &str) -> &str {
    let name = name.trim();
    // "Webb, Laura" is how some companies write it.
    let name = name.split_once(',').map_or(name, |(_, first)| first.trim());
    if name.contains('@') { name } else { name.split_whitespace().next().unwrap_or(name) }
}

/// "Laura", "Laura and Tom" or "Laura, Tom and 3 others".
pub fn list(names: &[&str], most: usize) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).into(),
        all if all.len() <= most.max(2) => format!("{} and {}", all[..all.len() - 1].join(", "), all[all.len() - 1]),
        all => {
            let rest = all.len() - most;
            format!("{} and {rest} other{}", all[..most].join(", "), if rest == 1 { "" } else { "s" })
        }
    }
}

/// "10 to 10:45 am", or both with their halves of the day where these differ.
pub fn span(start: u32, end: u32) -> String {
    let (from, till) = (hand(start), hand(end));
    match (from.split_once(' '), till.split_once(' ')) {
        (Some((clock, one)), Some((_, other))) if one == other => format!("{clock} to {till}"),
        _ => format!("{from} to {till}"),
    }
}

/// Where it is: the kind of call, or else the place.
pub fn place(event: &Event) -> String {
    let host = event.call.split("://").nth(1).unwrap_or(&event.call).split(['/', '?']).next().unwrap_or_default().to_lowercase();
    let is = |name: &str| host == name || host.ends_with(&format!(".{name}"));
    match () {
        () if host.is_empty() => event.place.split(['\n', ',']).next().unwrap_or_default().trim().chars().take(48).collect(),
        () if is("meet.google.com") => "Google Meet".into(),
        () if is("zoom.us") || is("zoom.com") => "Zoom".into(),
        () if is("teams.microsoft.com") || is("teams.live.com") => "Teams".into(),
        () if is("webex.com") => "Webex".into(),
        () => "Video call".into(),
    }
}

/// The people in it beside the person, without rooms.
pub fn people(event: &Event) -> Vec<&crate::Guest> {
    event.others().filter(|guest| !guest.is_room).collect()
}

/// How somebody is called. Of whom only the address is known, it often begins with their name: "laura.webb@" is Laura Webb. Letters and numbers that are no name stay an address.
pub fn called(guest: &crate::Guest) -> String {
    let own = guest.address.split('@').next().unwrap_or_default();
    let words: Vec<&str> = own.split(['.', '_', '-']).filter(|word| !word.is_empty()).collect();
    let is_name = own.chars().all(|c| c.is_alphabetic() || "._-".contains(c)) && !words.is_empty() && words.len() < 4 && words.iter().any(|word| word.chars().count() > 2);
    if !guest.name.is_empty() || !is_name {
        return guest.shown().to_string();
    }
    words.iter().map(|word| capital(&word.to_lowercase())).collect::<Vec<_>>().join(" ")
}

/// Who of these does not come, or has not said so: "Richard has not answered. Tom said maybe."
pub fn missing(people: &[crate::Guest]) -> String {
    let who = |said: crate::Answer| {
        let names: Vec<String> = people.iter().filter(|guest| guest.said == said).map(|guest| if guest.is_me { "You".to_string() } else { first(&called(guest)).to_string() }).collect();
        let many = names.len() > 1 || names.first().is_some_and(|name| name == "You");
        (!names.is_empty()).then(|| (list(&names.iter().map(String::as_str).collect::<Vec<_>>(), 3), many))
    };
    let all = [
        who(crate::Answer::Open).map(|(names, many)| format!("{names} {} not answered.", if many { "have" } else { "has" })),
        who(crate::Answer::Maybe).map(|(names, _)| format!("{names} said maybe.")),
        who(crate::Answer::No).map(|(names, _)| format!("{names} can\u{2019}t come.")),
    ];
    let words: Vec<String> = all.into_iter().flatten().collect();
    if words.is_empty() && people.len() > 1 { "Everyone is coming.".into() } else { words.join(" ") }
}

/// How far away an event is: "Now", "In 28 minutes", "Tomorrow", "In 3 days", "In 2 weeks" or "Over".
pub fn away(now: u32, event: &Event) -> String {
    let days = (when::midnight(event.start, 0).saturating_sub(when::midnight(now, 0)) + 12 * HOUR) / (24 * HOUR);
    match days {
        _ if event.end <= now => "Over".into(),
        0 if event.whole_day => "Today".into(),
        _ if event.start <= now => "Now".into(),
        0 => capital(&until(now, event.start)),
        1 => "Tomorrow".into(),
        2..14 => format!("In {days} days"),
        _ => format!("In {} weeks", days / 7),
    }
}

/// The notes of an event without the empty lines that mail programs leave in them.
pub fn tidy(text: &str) -> String {
    let (mut all, mut empty) = (String::new(), 0);
    for line in text.trim().lines().map(str::trim_end) {
        empty = if line.is_empty() { empty + 1 } else { 0 };
        if empty < 2 {
            all.push_str(line);
            all.push('\n');
        }
    }
    all.trim_end().into()
}

/// How long it is until then.
pub fn until(now: u32, then: u32) -> String {
    match (then.saturating_sub(now) + 30) / 60 {
        0 => "now".into(),
        1 => "in a minute".into(),
        minutes @ 2..60 => format!("in {minutes} minutes"),
        minutes => match (minutes + 30) / 60 {
            1 => "in an hour".into(),
            hours => format!("in {hours} hours"),
        },
    }
}

fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

impl Day {
    /// `hours` are those in which the person works, in minutes after midnight. `events` may be of several days and come several times.
    pub fn new(now: u32, hours: (u16, u16), events: Vec<Event>, is_known: bool) -> Self {
        let (today, tomorrow, after) = (when::midnight(now, 0), when::midnight(now, -1), when::midnight(now, -2));
        let mut all: Vec<Event> = vec![];
        for event in events {
            let is_one = !event.whole_day && event.end > event.start && !(event.is_free && event.others().next().is_none());
            if is_one && !all.iter().any(|had| had.start == event.start && (had.id == event.id || !event.uid.is_empty() && had.uid == event.uid)) {
                all.push(event);
            }
        }
        all.sort_by_key(|event| (event.start, event.end));
        let next = all.iter().find(|event| (tomorrow..after).contains(&event.start)).cloned();
        all.retain(|event| (today..tomorrow).contains(&event.start));
        let starts = when::by_clock(now, u32::from(hours.0));
        let ends = when::by_clock(now, u32::from(hours.1.max(hours.0 + 60)));
        // A meeting right at the beginning would have no room for its name.
        let first = all.first().map_or(starts, |event| event.start.saturating_sub(1_800).max(today).min(starts));
        let last = all.iter().map(|event| event.end.min(tomorrow)).max().map_or(ends, |end| end.max(ends));
        // Whole hours, by the hands of the clock.
        let from = when::by_clock(now, when::minute(first) / 60 * 60);
        let till = if last >= tomorrow { tomorrow } else { when::by_clock(now, when::minute(last).div_ceil(60) * 60) };
        Self { now, from, till: till.max(from + HOUR), all, tomorrow: next, is_known, ends }
    }

    /// The meeting that goes on or comes next as seen from `time`, by its place in `all`.
    pub fn next(&self, time: u32) -> Option<usize> {
        self.all.iter().position(|event| event.end > time + 60)
    }

    /// The one that the page is about when the sun stands at `time`: the next one, or the first of tomorrow.
    pub fn about(&self, time: u32) -> Option<&Event> {
        self.next(time).map(|n| &self.all[n]).or(self.tomorrow.as_ref())
    }

    /// Whether work is over for today: the hour has come, and nothing is left in the calendar.
    pub fn is_over(&self) -> bool {
        self.ends > 0 && self.now >= self.ends && self.next(self.now).is_none()
    }

    /// The greeting at the end.
    pub fn farewell(&self, name: &str) -> String {
        if name.is_empty() { "That was your day".into() } else { format!("That was your day, {name}") }
    }

    /// What was in the calendar today: "Sizes, Roadmap and Site visit".
    pub fn held(&self) -> String {
        let names: Vec<&str> = self.all.iter().filter(|event| event.end <= self.now + 60).map(|event| if event.title.is_empty() { "No title" } else { event.title.as_str() }).collect();
        list(&names, NAMED)
    }

    /// "Three meetings and 14 mails sent. Two mails still wait for your answer. Tomorrow begins at 9:30 am with Maya."
    pub fn wrapped(&self, done: &Done, waits: &[Waits], total: usize) -> String {
        let is_meeting = |event: &Event| !people(event).is_empty() || !event.call.is_empty();
        let held = self.all.len();
        let kind = match (self.all.iter().all(is_meeting), held) { (true, 1) => "meeting", (true, _) => "meetings", (false, 1) => "event", (false, _) => "events" };
        let mail = if done.sent == 1 { "mail" } else { "mails" };
        let did = match (held, done.sent) {
            (0, 0) => String::new(),
            (0, sent) => format!("{} {mail} sent.", number(sent)),
            (_, 0) => format!("{} {kind} today.", number(held)),
            (_, sent) => format!("{} {kind} and {} {mail} sent.", number(held), number(sent).to_lowercase()),
        };
        let owed = match (waits, total, done.open) {
            ([], _, 0) => "Nothing is left open.".into(),
            ([], _, 1) => "One promise is still open.".into(),
            ([], _, open) => format!("{} promises are still open.", number(open)),
            ([one], 0..=1, _) => format!("{} still waits for your answer.", first(&one.name)),
            _ => format!("{} mails still wait for your answer.", number(total)),
        };
        let tomorrow = self.tomorrow.as_ref().map_or(String::new(), |one| {
            let names: Vec<String> = people(one).into_iter().map(called).collect();
            format!("Tomorrow begins at {}{}.", hand(one.start), names.first().map_or(String::new(), |name| format!(" with {}", first(name))))
        });
        [did, owed, tomorrow].into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join(" ")
    }

    pub fn hello(&self, name: &str) -> String {
        let part = match when::minute(self.now) / 60 { 4..12 => "morning", 12..18 => "afternoon", _ => "evening" };
        if name.is_empty() { format!("Good {part}") } else { format!("Good {part}, {name}") }
    }

    /// "Three meetings today, the first in 28 minutes. Laura still needs your answer before it starts."
    pub fn words(&self, waits: &[Waits], total: usize) -> String {
        let is_meeting = |event: &Event| !people(event).is_empty() || !event.call.is_empty();
        let left: Vec<&Event> = self.all.iter().filter(|event| event.end > self.now + 60).collect();
        let kind = |all: &[&Event]| match (all.iter().all(|event| is_meeting(event)), all.len()) { (true, 1) => "meeting", (true, _) => "meetings", (false, 1) => "event", (false, _) => "events" };
        let with = |event: &Event| {
            let names: Vec<String> = people(event).into_iter().map(called).collect();
            let names: Vec<&str> = names.iter().map(|name| first(name)).collect();
            if names.is_empty() { String::new() } else { format!(" with {}", list(&names, 1)) }
        };
        let ahead = match (&*left, self.all.len()) {
            _ if !self.is_known => String::new(),
            ([], 0) => "Nothing in your calendar today.".into(),
            ([], _) => format!("{} was the last for today.", self.all.last().map_or("That", |event| event.title.as_str())),
            ([one, rest @ ..], _) if one.start <= self.now => {
                let then = rest.first().map_or(" Nothing comes after it.".into(), |next| format!(" {} is next, {}.", next.title, until(self.now, next.start)));
                format!("{} goes on until {}.{then}", one.title, hand(one.end))
            }
            ([one], 1) => format!("One {} today,{} {}.", kind(&left), with(one), until(self.now, one.start)),
            ([one], _) => format!("One {} left,{} {}.", kind(&left), with(one), until(self.now, one.start)),
            (all, count) if all.len() == count => format!("{} {} today, the first {}.", number(all.len()), kind(all), until(self.now, all[0].start)),
            (all, _) => format!("{} {} left, the next {}.", number(all.len()), kind(all), until(self.now, all[0].start)),
        };
        // Who is in the next meeting and waits for something comes before everybody else.
        let next = left.first().filter(|event| event.start > self.now);
        let mut here: Vec<&str> = vec![];
        for one in waits.iter().filter(|one| next.is_some_and(|event| people(event).iter().any(|guest| guest.address.eq_ignore_ascii_case(&one.address)))) {
            if !here.contains(&first(&one.name)) {
                here.push(first(&one.name));
            }
        }
        let owed = match (&*here, waits) {
            ([], []) => "Nobody waits for an answer.".into(),
            ([], [one]) if total <= 1 => format!("{} waits for your answer.", first(&one.name)),
            ([], _) => format!("{} mails wait for your answer.", number(total)),
            ([one], _) => format!("{one} still needs your answer before it starts."),
            (all, _) => format!("{} still need your answer before it starts.", list(all, NAMED)),
        };
        let mut all = vec![ahead, owed];
        if left.is_empty() && let Some(one) = &self.tomorrow {
            all.push(format!("Tomorrow begins at {}{}.", hand(one.start), with(one)));
        }
        all.retain(|text| !text.is_empty());
        all.join(" ")
    }

    /// What the calendar says of another hour, for whoever drags the sun there.
    pub fn seen(&self, time: u32) -> String {
        let now = self.all.iter().find(|event| time + 120 >= event.start && time + 180 < event.end);
        let later = self.all.iter().find(|event| event.start > time + 120);
        match (now, later) {
            _ if !self.is_known => String::new(),
            (Some(one), Some(next)) if next.start <= one.end + 60 => format!("{} until {}, and {} right after.", one.title, hand(one.end), next.title),
            (Some(one), Some(next)) => format!("{} until {}. Then nothing until {}.", one.title, hand(one.end), hand(next.start)),
            (Some(one), None) => format!("{} until {}. Nothing comes after it.", one.title, hand(one.end)),
            (None, Some(next)) => format!("Nothing until {}, then {}.", hand(next.start), next.title),
            (None, None) => "The rest of the day is yours.".into(),
        }
    }

    /// The pill over a meeting: "In 28 minutes", "Now", "Over" or "First thing tomorrow".
    pub fn pill(&self, event: &Event) -> String {
        if event.start >= when::midnight(self.now, -1) {
            return if when::minute(event.start) < 12 * 60 { "First thing tomorrow".into() } else { "Tomorrow".into() };
        }
        if event.end <= self.now { "Over".into() } else if event.start <= self.now { "Now".into() } else { capital(&until(self.now, event.start)) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Answer, Guest, clock};

    fn at(text: &str) -> u32 {
        clock::read(&format!("2026-12-29T{text}")).unwrap()
    }

    fn event(title: &str, from: &str, till: &str, with: &[&str]) -> Event {
        let guest = |name: &&str| Guest { name: (*name).into(), address: format!("{}@x.example", first(name).to_lowercase()), ..Guest::default() };
        Event { title: title.into(), id: title.into(), uid: title.into(), start: at(from), end: at(till), said: Answer::Yes, guests: with.iter().map(guest).collect(), ..Event::default() }
    }

    fn day(now: &str) -> Day {
        let tomorrow = Event { start: at("09:30") + 86_400, end: at("10:15") + 86_400, ..event("Breakfast", "09:30", "10:15", &["Maya Lund"]) };
        let all = vec![event("Site visit", "15:00", "15:30", &["Jonas Reid"]), tomorrow, event("Sizes", "10:00", "10:45", &["Laura Webb", "Tom Okafor"]), event("Roadmap", "12:30", "13:15", &["Priya Nair"]), event("Sizes", "10:00", "10:45", &[])];
        Day::new(at(now), (9 * 60, 17 * 60 + 30), all, true)
    }

    fn waits(names: &[&str]) -> Vec<Waits> {
        names.iter().map(|name| Waits { name: (*name).into(), address: format!("{}@X.example", first(name)) }).collect()
    }

    #[test]
    fn says_how_the_day_stands() {
        let morning = day("09:32");
        assert_eq!((morning.all.len(), morning.from, morning.till), (3, at("09:00"), at("18:00")));
        assert_eq!(morning.hello("Ben"), "Good morning, Ben");
        assert_eq!(morning.words(&waits(&["Laura Webb", "Maya Lund"]), 7), "Three meetings today, the first in 28 minutes. Laura still needs your answer before it starts.");
        assert_eq!(morning.words(&waits(&["Tom Okafor", "Laura Webb"]), 7), "Three meetings today, the first in 28 minutes. Tom and Laura still need your answer before it starts.");
        assert_eq!(morning.words(&waits(&["Maya Lund"]), 4), "Three meetings today, the first in 28 minutes. Four mails wait for your answer.");
        assert_eq!(day("10:10").words(&[], 0), format!("Sizes goes on until {}. Roadmap is next, in 2 hours. Nobody waits for an answer.", hand(at("10:45"))));
        assert_eq!(day("14:36").words(&waits(&["Maya Lund"]), 1), "One meeting left, with Jonas in 24 minutes. Maya waits for your answer.");
        let evening = day("18:10");
        assert_eq!(evening.hello(""), "Good evening");
        assert_eq!(evening.words(&waits(&["Maya Lund", "Tom Okafor"]), 2), format!("Site visit was the last for today. Two mails wait for your answer. Tomorrow begins at {} with Maya.", hand(at("09:30"))));
        assert_eq!(evening.about(evening.now).unwrap().title, "Breakfast");
    }

    #[test]
    fn says_nothing_of_a_calendar_that_it_does_not_know() {
        let none = Day::new(at("09:00"), (9 * 60, 17 * 60 + 30), vec![], false);
        assert_eq!(none.words(&waits(&["Maya Lund"]), 1), "Maya waits for your answer.");
        assert_eq!((none.seen(at("12:00")), none.about(none.now)), (String::new(), None));
        let free = Day { is_known: true, ..none };
        assert_eq!(free.words(&[], 0), "Nothing in your calendar today. Nobody waits for an answer.");
        assert_eq!(free.seen(at("12:00")), "The rest of the day is yours.");
    }

    #[test]
    fn says_how_the_day_went() {
        assert!(!day("16:00").is_over() && day("17:30").is_over() && !day("15:10").is_over());
        assert!(!Day::new(at("17:40"), (9 * 60, 17 * 60 + 30), vec![event("Dinner", "19:00", "20:00", &[])], true).is_over(), "something is still to come");
        let day = day("18:00");
        let done = Done { sent: 14, to: vec!["Laura".into()], kept: vec![], open: 0 };
        assert_eq!(day.wrapped(&done, &waits(&["Maya Lund", "Tom Okafor"]), 7), format!("Three meetings and 14 mails sent. Seven mails still wait for your answer. Tomorrow begins at {} with Maya.", hand(at("09:30"))));
        let quiet = Day { all: vec![], tomorrow: None, ..day.clone() };
        assert_eq!((quiet.wrapped(&Done::default(), &[], 0), quiet.wrapped(&Done { sent: 1, open: 1, ..Done::default() }, &[], 0)), ("Nothing is left open.".into(), "One mail sent. One promise is still open.".into()));
        assert_eq!((day.held(), day.farewell("Ben"), day.farewell("")), ("Sizes, Roadmap and 1 other".into(), "That was your day, Ben".into(), "That was your day".into()));
    }

    #[test]
    fn tells_of_any_other_hour() {
        let day = day("09:32");
        assert_eq!(day.seen(at("11:00")), format!("Nothing until {}, then Roadmap.", hand(at("12:30"))));
        assert_eq!(day.seen(at("12:31")), format!("Roadmap until {}. Then nothing until {}.", hand(at("13:15")), hand(at("15:00"))));
        assert_eq!(day.seen(at("15:10")), format!("Site visit until {}. Nothing comes after it.", hand(at("15:30"))));
        assert_eq!(day.seen(at("16:00")), "The rest of the day is yours.");
        assert_eq!(day.all.iter().map(|one| day.pill(one)).collect::<Vec<_>>(), ["In 28 minutes", "In 3 hours", "In 5 hours"]);
        assert_eq!(day.pill(day.tomorrow.as_ref().unwrap()), "First thing tomorrow");
        assert_eq!((day.next(at("10:44")), day.next(at("10:20")), day.next(at("16:00"))), (Some(1), Some(0), None));
    }

    #[test]
    fn a_long_day_gets_more_room() {
        let day = Day::new(at("07:00"), (9 * 60, 17 * 60 + 30), vec![event("Early", "06:20", "06:50", &[]), event("Late", "21:10", "23:30", &[])], true);
        assert_eq!((day.from, day.till), (at("05:00"), when::midnight(at("07:00"), -1)));
        assert_eq!(day.words(&[], 0), "One event left, in 14 hours. Nobody waits for an answer.");
        // Things that take no time of the person and have nobody else in them are no stops.
        let quiet = Day::new(at("07:00"), (0, 0), vec![Event { is_free: true, ..event("Note", "09:00", "10:00", &[]) }, Event { whole_day: true, ..event("Trip", "00:00", "12:00", &[]) }], true);
        assert!(quiet.all.is_empty() && quiet.till > quiet.from);
    }

    #[test]
    fn names_people_and_places() {
        assert_eq!([first("Webb, Laura"), first(" Tom  Okafor"), first("a@x.example"), first("")], ["Laura", "Tom", "a@x.example", ""]);
        assert_eq!(list(&["Laura", "Tom", "Ada"], 2), "Laura, Tom and 1 other");
        assert_eq!(list(&["Laura", "Tom", "Ada"], 3), "Laura, Tom and Ada");
        let call = |call: &str| place(&Event { call: call.into(), place: "Room 2, Dock Street".into(), ..Event::default() });
        assert_eq!([call("https://meet.google.com/a-b"), call("https://us02web.zoom.us/j/1?pwd=x"), call("https://zoom.us.evil.example/"), call("")], ["Google Meet", "Zoom", "Video call", "Room 2"]);
    }

    #[test]
    fn says_who_comes_to_an_event_and_when_it_is() {
        use crate::{Answer, Guest};
        let guest = |name: &str, address: &str, said, is_me| Guest { name: name.into(), address: address.into(), said, is_me, ..Guest::default() };
        let name = |address: &str| called(&guest("", address, Answer::Open, false));
        assert_eq!((name("richard@boats.example"), name("laura.webb@boats.example")), ("Richard".into(), "Laura Webb".into()));
        assert_eq!((name("j7@boats.example"), name("jw@boats.example"), name("a.b.c.d@boats.example")), ("j7@boats.example".into(), "jw@boats.example".into(), "a.b.c.d@boats.example".into()));
        assert_eq!(called(&guest("Webb, Laura", "x@boats.example", Answer::Yes, false)), "Webb, Laura");
        let mut all = vec![guest("Me", "me@home.example", Answer::Yes, true), guest("Pete Gray", "pete@home.example", Answer::Yes, false)];
        assert_eq!((missing(&all), missing(&all[..1])), ("Everyone is coming.".to_string(), String::new()));
        all.extend([guest("", "richard@boats.example", Answer::Open, false), guest("Tom Okafor", "t@boats.example", Answer::Maybe, false), guest("Mia Chen", "m@boats.example", Answer::No, false)]);
        assert_eq!(missing(&all), "Richard has not answered. Tom said maybe. Mia can\u{2019}t come.");
        all[0].said = Answer::Open;
        assert_eq!(missing(&all[..3]), "You and Richard have not answered.");
        assert_eq!(missing(&all[..1]), "You have not answered.");
        // How far away it is, by days and not by hours once it is another day.
        let now = when::by_clock(when::midnight(when::now(), 0) + 3 * HOUR, 9 * 60);
        let of = |from: u32, long: u32| away(now, &Event { start: from, end: from + long, ..Event::default() });
        assert_eq!((of(now + 28 * 60, HOUR), of(now - 60, HOUR), of(now - 2 * HOUR, HOUR)), ("In 28 minutes".into(), "Now".into(), "Over".into()));
        let day = |n: i32| when::midnight(now, -n);
        assert_eq!((of(day(1) + HOUR, HOUR), of(day(3) + 20 * HOUR, HOUR), of(day(15), HOUR)), ("Tomorrow".into(), "In 3 days".into(), "In 2 weeks".into()));
        assert_eq!(away(now, &Event { start: day(0), end: day(1), whole_day: true, ..Event::default() }), "Today");
        assert_eq!(tidy("\nHi all,\n\n\n\nThe rest stays.  \nPete\n\n"), "Hi all,\n\nThe rest stays.\nPete");
    }
}
