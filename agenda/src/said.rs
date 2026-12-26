//! A line as a person types it, such as "Final sizes with Laura, Tue 2pm for 45 min": what it is called, when it is, and with whom. What is not surely a time stays part of the name.
use engine::when;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Said {
    /// The line without what says the time.
    pub title: String,
    /// The midnight of the day.
    pub day: Option<u32>,
    /// Minutes after midnight.
    pub from: Option<u32>,
    /// How long it takes, in minutes.
    pub long: Option<u32>,
    pub whole_day: bool,
    /// The names after "with", as they were typed.
    pub people: Vec<String>,
}

/// From when till when, and whether it takes whole days.
pub type Time = (u32, u32, bool);

impl Said {
    /// When it is. What the line does not say stays as it was `before`. `starts` is when a day of work begins, in minutes.
    pub fn when(&self, before: Time, now: u32, starts: u32) -> Time {
        let (start, end, was_whole) = before;
        let day = self.day.unwrap_or_else(|| when::midnight(start, 0));
        if self.whole_day || was_whole && self.from.is_none() && self.long.is_none() {
            // Half a day more, because a day with another clock is an hour shorter or longer.
            let days = if was_whole { (end.saturating_sub(start) + 43_200) / 86_400 } else { 1 };
            return (day, when::midnight(day, -(days.max(1) as i32)), true);
        }
        let minutes = self.from.unwrap_or(if was_whole { starts } else { when::minute(start) });
        let long = self.long.map_or(if was_whole { 1800 } else { end.saturating_sub(start) }, |long| long * 60);
        let mut from = when::by_clock(day, minutes);
        // "At 3" in the evening is the one of tomorrow.
        if self.day.is_none() && self.from.is_some() && from < now && day == when::midnight(now, 0) {
            from = when::by_clock(when::midnight(now, -1), minutes);
        }
        (from, from + long, false)
    }
}

/// How long something takes, in words.
pub fn lasts(minutes: u32) -> String {
    let count = |n: u32, one: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") };
    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) if hours % 24 == 0 => count(hours / 24, "day"),
        (hours, 0) => count(hours, "hour"),
        (hours, 30) if hours < 24 => format!("{hours}.5 hours"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

/// Whom a name means, by their place among `known`, each with a name and an address.
#[derive(Debug, PartialEq)]
pub enum Meant {
    /// Surely this one: it is their address, or their whole name and nobody else's.
    One(usize),
    /// One of these. Only the person knows which.
    Maybe(Vec<usize>),
}

pub fn meant(name: &str, known: &[(String, String)]) -> Meant {
    let name = name.trim().to_lowercase();
    let which = |fits: &dyn Fn(&str, &str) -> bool| known.iter().enumerate().filter(|(_, (one, address))| fits(&one.to_lowercase(), &address.to_lowercase())).map(|(n, _)| n).collect::<Vec<_>>();
    if name.is_empty() {
        return Meant::Maybe(vec![]);
    }
    let whole = which(&|one, address| address == name || one == name);
    match &*whole {
        // A single word is a first name, and there may be another Laura whom the person has never written to.
        [one] if name.contains([' ', '@']) => Meant::One(*one),
        [] => Meant::Maybe(which(&|one, _| one.split_whitespace().next() == Some(&name))),
        _ if name.contains([' ', '@']) => Meant::Maybe(whole),
        _ => Meant::Maybe(which(&|one, _| one.split_whitespace().next() == Some(&name))),
    }
}

const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

/// A word with where it stands in the line. What closes a part of a sentence is not in it.
struct Word {
    low: String,
    from: usize,
    till: usize,
    /// A comma or something like it stands behind the word.
    ends: bool,
}

fn words(line: &str) -> Vec<Word> {
    let mut all = vec![];
    let mut at = 0;
    for part in line.split_inclusive(char::is_whitespace) {
        let word = part.trim_end();
        let bare = word.trim_end_matches([',', ';', '.']).trim_start_matches('(').trim_end_matches(')');
        let from = at + word.find(bare).unwrap_or(0);
        if !bare.is_empty() {
            all.push(Word { low: bare.to_lowercase(), from, till: at + word.len(), ends: word.ends_with([',', ';']) });
        }
        at += part.len();
    }
    all
}

/// "2pm", "2:30pm", "14:00", "noon". With `bare` also "2", which only means a time where a word says so. Gives the minutes, and whether it said which half of the day.
fn clock(word: &str, bare: bool) -> Option<(u32, bool)> {
    match word {
        "noon" | "midday" => return Some((720, true)),
        "midnight" => return Some((0, true)),
        _ => {}
    }
    let (digits, half) = match word.strip_suffix("am").map(|rest| (rest, Some(0))).or_else(|| word.strip_suffix("pm").map(|rest| (rest, Some(12)))) {
        Some(found) => found,
        None => (word, None),
    };
    let (hour, minute) = digits.split_once([':', '.']).unwrap_or((digits, ""));
    let number = |text: &str| text.parse::<u32>().ok().filter(|_| text.len() <= 2 && text.bytes().all(|c| c.is_ascii_digit()));
    let (hour, minutes) = (number(hour)?, if minute.is_empty() { 0 } else { number(minute).filter(|n| minute.len() == 2 && *n < 60)? });
    match half {
        Some(half) => (1..=12).contains(&hour).then_some((hour % 12 * 60 + half * 60 + minutes, true)),
        // A dot is also in a version and in a price.
        None if minute.is_empty() || digits.contains('.') => (bare && hour < 24).then_some((hour * 60 + minutes, hour > 12 || hour == 0)),
        None => (hour < 24).then_some((hour * 60 + minutes, hour > 12 || hour == 0 || digits.len() == 5)),
    }
}

/// Nobody means the night when they say "at 2".
fn by_day((minutes, sure): (u32, bool)) -> u32 {
    if !sure && minutes < 7 * 60 { minutes + 720 } else { minutes }
}

/// "2-3pm" and "14:00-15:30": from when till when.
fn both(word: &str, bare: bool) -> Option<(u32, u32)> {
    let (from, till) = word.split_once(['-', '\u{2013}'])?;
    let end = clock(till, true)?;
    // "3-4" alone may be anything.
    if !end.1 && !(bare || from.contains(':') || till.contains(':')) {
        return None;
    }
    join(clock(from, true)?, end)
}

/// The end says for both which half of the day it is, unless that turns them around.
fn join(from: (u32, bool), end: (u32, bool)) -> Option<(u32, u32)> {
    let till = by_day(end);
    let start = if from.1 { from.0 } else if from.0 < 720 && till > 720 && from.0 + 720 < till { from.0 + 720 } else { from.0 };
    (start < till).then_some((start, till))
}

/// "45 min", "1.5 hours", "1h". How long, and how many words that took.
fn long(words: &[Word]) -> Option<(u32, usize)> {
    let first = &words.first()?.low;
    let split = first.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(first.len());
    let (number, unit, used) = if split < first.len() { (&first[..split], &first[split..], 1) } else { (&first[..], words.get(1)?.low.as_str(), 2) };
    let number: f64 = if matches!(first.as_str(), "an" | "a") { 1.0 } else if first == "half" { 0.5 } else { number.parse().ok()? };
    let (unit, used) = match first.as_str() {
        "an" | "a" => (words.get(1)?.low.as_str(), 2),
        "half" => (words.get(2).filter(|_| words.get(1).is_some_and(|word| word.low == "an")).or(words.get(1))?.low.as_str(), if words.get(1).is_some_and(|word| word.low == "an") { 3 } else { 2 }),
        _ => (unit, used),
    };
    let each = match unit {
        "m" | "min" | "mins" | "minute" | "minutes" => 1.0,
        "h" | "hr" | "hrs" | "hour" | "hours" => 60.0,
        _ => return None,
    };
    Some(((number * each).round() as u32, used)).filter(|(long, _)| (5..=1440).contains(long))
}

/// The number of a day of the week, 0 for a Sunday, and whether its whole name stands there.
fn weekday(word: &str) -> Option<(usize, bool)> {
    let n = when::DAYS.iter().position(|day| day.to_lowercase() == word || word.len() >= 3 && day.to_lowercase().starts_with(word))?;
    Some((n, when::DAYS[n].len() == word.len()))
}

fn month(word: &str) -> Option<u32> {
    MONTHS.iter().position(|month| *month == word || word.len() >= 3 && month.starts_with(word)).map(|n| n as u32 + 1)
}

fn date(word: &str) -> Option<u32> {
    let digits = word.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let end = &word[digits.len()..];
    digits.parse().ok().filter(|n| (1..=31).contains(n) && digits.len() <= 2 && matches!(end, "" | "st" | "nd" | "rd" | "th"))
}

/// The next time that this day of the year comes.
fn coming(day: u32, month: u32, now: u32) -> Option<u32> {
    let year: i64 = crate::clock::written(now)[..4].parse().ok()?;
    (year..year + 5).filter_map(|year| crate::clock::read(&format!("{year}-{month:02}-{day:02}T12:00"))).map(|noon| when::midnight(noon, 0)).find(|midnight| *midnight >= when::midnight(now, 0))
}

/// `day_first` says how the person writes "3/4".
pub fn read(line: &str, now: u32, day_first: bool) -> Said {
    let words = words(line);
    let mut said = Said::default();
    let mut gone = vec![false; words.len()];
    let today = when::midnight(now, 0);
    let mut at = 0;
    while at < words.len() {
        let word = words[at].low.as_str();
        let next = |n: usize| words.get(at + n).map(|word| word.low.as_str());
        let before = at.checked_sub(1).map(|n| &words[n]);
        // Whether what follows is about a time for sure.
        let is_date = |n: usize| next(n).is_some_and(|word| date(word).is_some()) && next(n + 1).is_some_and(|word| month(word).is_some());
        let is_time = |n: usize| next(n).is_some_and(|word| clock(word, false).is_some() || both(word, false).is_some() || word == "at");
        let mut used = 0;
        if said.from.is_none() {
            let (first, bare) = match word { "at" | "from" | "@" => (1, true), _ => (0, false) };
            if let Some(one) = next(first) {
                // "2 pm" is one time in two words.
                let half = |n: usize| next(n).filter(|half| matches!(*half, "am" | "pm"));
                let whole = |n: usize, bare: bool| next(n).and_then(|one| match half(n + 1) { Some(half) => clock(&format!("{one}{half}"), false).map(|time| (time, 2)), None => clock(one, bare).map(|time| (time, 1)) });
                if let Some((from, till)) = both(one, bare) {
                    (said.from, said.long, used) = (Some(from), Some(till - from), first + 1);
                } else if let Some((from, took)) = whole(first, bare) {
                    let to = first + took;
                    let end = next(to).filter(|word| matches!(*word, "to" | "till" | "until" | "-" | "\u{2013}")).and_then(|_| whole(to + 1, true));
                    match end.and_then(|(end, took)| Some((join(from, end)?, took))) {
                        Some(((from, till), took)) => (said.from, said.long, used) = (Some(from), Some(till - from), to + 1 + took),
                        None => (said.from, used) = (Some(by_day(from)), to),
                    }
                }
            }
        }
        if used == 0 && said.long.is_none() && matches!(word, "for") && let Some((minutes, took)) = long(&words[at + 1..]) {
            (said.long, used) = (Some(minutes), 1 + took);
        }
        if used == 0 && word == "all" && next(1) == Some("day") || used == 0 && word == "all-day" {
            (said.whole_day, used) = (true, if word == "all" { 2 } else { 1 });
        }
        if used == 0 && said.day.is_none() {
            let first = usize::from(matches!(word, "on" | "this" | "next"));
            let one = next(first).unwrap_or_default();
            let alone = first == 1 || before.is_none_or(|word| word.ends) && at > 0 || at + first + 1 == words.len() || words[at + first].ends || is_time(first + 1) || is_date(first + 1);
            let found = match one {
                "today" | "tonight" => Some((today, 1)),
                "tomorrow" | "tmrw" | "tmr" => Some((when::midnight(now, -1), 1)),
                "week" if word == "next" => Some((when::midnight(now, -7), 1)),
                "in" if next(first + 2).is_some_and(|word| matches!(word, "day" | "days")) => next(first + 1).and_then(|n| n.parse::<i32>().ok()).filter(|n| (1..=365).contains(n)).map(|n| (when::midnight(now, -n), 3)),
                _ => None,
            };
            let found = found.or_else(|| {
                let (day, whole) = weekday(one)?;
                let ahead = (day + 7 - when::weekday(now)) % 7;
                // "Tuesday" on a Tuesday is the one in a week, and "next Tuesday" is not the one that comes tomorrow.
                let ahead = if ahead == 0 || word == "next" && ahead <= 1 { ahead + 7 } else { ahead };
                (whole || alone).then(|| (when::midnight(now, -(ahead as i32)), 1))
            }).or_else(|| {
                let two = next(first + 1).unwrap_or_default();
                match (date(one), month(two), month(one), date(two)) {
                    (Some(day), Some(month), _, _) | (_, _, Some(month), Some(day)) => coming(day, month, now).map(|day| (day, 2)),
                    _ => None,
                }
            }).or_else(|| {
                let (a, b) = one.split_once('/')?;
                let (a, b) = (date(a)?, date(b.split('/').next()?)?);
                let (day, month) = if day_first { (a, b) } else { (b, a) };
                (month <= 12 && (alone || at == 0)).then(|| coming(day, month, now)).flatten().map(|day| (day, 1))
            });
            if let Some((day, took)) = found {
                (said.day, used) = (Some(day), first + took);
                // "Tue 29 Dec" says the same twice, and the date counts.
                if weekday(one).is_some() && let (Some(day), Some(month)) = (next(used).and_then(date), next(used + 1).and_then(month)) && let Some(exact) = coming(day, month, now) {
                    (said.day, used) = (Some(exact), used + 2);
                }
            }
        }
        if used == 0 {
            at += 1;
        } else {
            gone[at..at + used].fill(true);
            at += used;
        }
    }
    // What stays, in the letters that the person typed.
    let mut title = String::new();
    for (word, _) in words.iter().zip(&gone).filter(|(_, gone)| !**gone) {
        if !title.is_empty() {
            title.push(' ');
        }
        title += line[word.from..word.till].trim();
    }
    said.title = title.trim_matches(|c: char| c.is_whitespace() || matches!(c, ',' | ';' | '-' | '\u{2013}')).to_string();
    said.people = people(&said.title);
    said
}

/// The names after "with": "with Laura, Tom and Ada Webb".
fn people(title: &str) -> Vec<String> {
    let low = title.to_lowercase();
    let Some(at) = (if low.starts_with("with ") { Some(5) } else { low.find(" with ").map(|at| at + 6) }) else { return vec![] };
    let Some(rest) = title.get(at..) else { return vec![] };
    let mut all = vec![];
    for part in rest.split([',', '&', '+']).flat_map(|part| part.split(" and ")) {
        // A name begins with a capital, or it is an address.
        let name: Vec<&str> = part.split_whitespace().take_while(|word| word.starts_with(char::is_uppercase) || word.contains('@')).take(3).collect();
        if !name.is_empty() {
            all.push(name.join(" "));
        }
        if name.len() < part.split_whitespace().count() {
            break;
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock;

    fn at(text: &str) -> u32 {
        clock::read(text).unwrap()
    }

    /// The title, the day, the time and how long, as somebody would check them.
    fn told(line: &str) -> (String, String, String, u32) {
        // A Sunday.
        let said = read(line, at("2026-12-27T10:00"), true);
        let time = said.from.map(|from| format!("{:02}:{:02}", from / 60, from % 60)).unwrap_or_default();
        (said.title, said.day.map(|day| clock::written(day)[5..10].to_string()).unwrap_or_default(), if said.whole_day { "all day".into() } else { time }, said.long.unwrap_or(0))
    }

    fn is(line: &str, title: &str, day: &str, time: &str, long: u32) {
        assert_eq!(told(line), (title.to_string(), day.to_string(), time.to_string(), long), "{line}");
    }

    #[test]
    fn reads_what_people_type() {
        is("Final sizes with Laura and Tom, Tue 2pm", "Final sizes with Laura and Tom", "12-29", "14:00", 0);
        is("Lunch with Sam Friday at noon", "Lunch with Sam", "01-01", "12:00", 0);
        is("Standup tomorrow 9:30 for 15 min", "Standup", "12-28", "09:30", 15);
        is("Call Priya at 3", "Call Priya", "", "15:00", 0);
        is("Budget 2-3pm on Wednesday", "Budget", "12-30", "14:00", 60);
        is("Workshop 11am to 1:30pm 14 jan", "Workshop", "01-14", "11:00", 150);
        is("Review from 14:00 to 15:30 next Monday", "Review", "01-04", "14:00", 90);
        is("Demo 3 pm Tue 29 Dec for 1.5 hours", "Demo", "12-29", "15:00", 90);
        is("Dentist 3/2 at 8.15am", "Dentist", "02-03", "08:15", 0);
        is("Holiday all day in 3 days", "Holiday", "12-30", "all day", 0);
        is("Jan 5th planning for half an hour", "planning", "01-05", "", 30);
        is("Breakfast at 8", "Breakfast", "", "08:00", 0);
        is("Dinner next week 7pm", "Dinner", "01-03", "19:00", 0);
        is("Sunday walk", "walk", "01-03", "", 0);
    }

    #[test]
    fn leaves_alone_what_is_no_time() {
        for line in ["1:1 with Sam", "Sprint 3 review", "Sun cream order", "Plan for 2027", "Version 2.10 release", "Room 14", "May I join?", "Meet at the office", "Talk about the 3-4 options", "Sat nav for the van", "Q1 goals"] {
            is(line, line, "", "", 0);
        }
        assert_eq!(told(""), (String::new(), String::new(), String::new(), 0));
        // Letters of more than one byte, and words that stand alone.
        is("Café mit Jörg – tomorrow", "Café mit Jörg", "12-28", "", 0);
    }

    #[test]
    fn finds_the_names() {
        let names = |line: &str| read(line, at("2026-12-27T10:00"), true).people;
        assert_eq!(names("Sizes with Laura, Tom and Ada Webb tomorrow 2pm"), ["Laura", "Tom", "Ada Webb"]);
        assert_eq!(names("Call with ben@northlane.example Tue 9am"), ["ben@northlane.example"]);
        assert!(names("Work with the new team").is_empty() && names("Lunch").is_empty() && names("Bring paper with you").is_empty());
        assert_eq!(names("Lunch with Sam about the van"), ["Sam"]);
    }

    #[test]
    fn says_when_it_is() {
        let now = at("2026-12-27T15:00");
        let before = (at("2026-12-28T09:00"), at("2026-12-28T09:30"), false);
        let time = |line: &str, before: Time| {
            let (start, end, whole) = read(line, now, true).when(before, now, 540);
            (clock::written(start)[5..16].to_string(), clock::written(end)[5..16].to_string(), whole)
        };
        let is = |line: &str, before: Time, start: &str, end: &str, whole: bool| assert_eq!(time(line, before), (start.to_string(), end.to_string(), whole), "{line}");
        is("Lunch", before, "12-28T09:00", "12-28T09:30", false);
        is("Lunch Tue 12:30", before, "12-29T12:30", "12-29T13:00", false);
        is("Lunch for 1 hour", before, "12-28T09:00", "12-28T10:00", false);
        is("Holiday all day Friday", before, "01-01T00:00", "01-02T00:00", true);
        // It is three o'clock already, and the calendar shows today.
        let today = (at("2026-12-27T16:00"), at("2026-12-27T17:00"), false);
        is("Call at 2", today, "12-28T14:00", "12-28T15:00", false);
        is("Call at 5", today, "12-27T17:00", "12-27T18:00", false);
        is("Call today at 2", today, "12-27T14:00", "12-27T15:00", false);
        let days = (at("2026-12-28T00:00"), at("2026-12-31T00:00"), true);
        is("Trip", days, "12-28T00:00", "12-31T00:00", true);
        is("Trip Friday", days, "01-01T00:00", "01-04T00:00", true);
        is("Trip 2pm", days, "12-28T14:00", "12-28T14:30", false);
        is("Trip for 2 hours", days, "12-28T09:00", "12-28T11:00", false);
    }

    #[test]
    fn says_how_long() {
        assert_eq!([15, 60, 90, 120, 150, 1440, 2880, 75, 1500].map(lasts), ["15 min", "1 hour", "1.5 hours", "2 hours", "2.5 hours", "1 day", "2 days", "1 h 15 min", "25 hours"]);
    }

    #[test]
    fn knows_whom_a_name_means() {
        let known: Vec<(String, String)> = [("Laura Webb", "laura@northlane.example"), ("Laura Stone", "ls@mail.example"), ("Tom Okafor", "tom@northlane.example"), ("Ada", "ada@mail.example"), ("Sam Reid", "sam@work.example"), ("Sam Reid", "sam@home.example")]
            .map(|(name, address)| (name.into(), address.into())).into();
        let who = |name: &str| meant(name, &known);
        assert_eq!([who("laura webb"), who("TOM@northlane.example")], [Meant::One(0), Meant::One(2)]);
        // One Tom is known, and it may still be another one who is meant.
        assert_eq!([who("Laura"), who("Tom"), who("Ada"), who("Sam Reid")], [Meant::Maybe(vec![0, 1]), Meant::Maybe(vec![2]), Meant::Maybe(vec![3]), Meant::Maybe(vec![4, 5])]);
        assert_eq!([who("Lau"), who(""), who("nobody@mail.example")], [Meant::Maybe(vec![]), Meant::Maybe(vec![]), Meant::Maybe(vec![])]);
    }

    #[test]
    fn a_date_is_the_next_one() {
        assert_eq!(coming(27, 12, at("2026-12-27T23:00")), Some(at("2026-12-27T00:00")));
        assert_eq!(coming(26, 12, at("2026-12-27T01:00")), Some(at("2027-12-26T00:00")));
        // The next leap year.
        assert_eq!(coming(29, 2, at("2026-12-27T01:00")), Some(at("2028-02-29T00:00")));
        assert_eq!(coming(31, 4, at("2026-12-27T01:00")), None);
        assert_eq!(read("Call 3/4", at("2026-12-27T01:00"), false).day, Some(at("2027-03-04T00:00")));
    }
}
