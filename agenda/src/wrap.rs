//! How a week went: with whom the person spent their time, for how long, and how Monday begins. Like the brief it says only what the calendar has.
use engine::{firms, when};

use crate::day::{self, called, first, number};
use crate::weather::hand;
use crate::{Answer, Event};

/// On a Friday the week can be over from this hour on.
const EARLY: u32 = 15 * 60;

/// Somebody with whom the person met: a company, or a person where no company is known or it is the person's own.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct With {
    pub name: String,
    /// The place of the company, by which a client is known.
    pub place: String,
    pub minutes: u32,
    pub meetings: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Week {
    /// Monday, and now.
    pub from: u32,
    pub now: u32,
    pub meetings: usize,
    /// So long these took in all. Two at the same time count once.
    pub minutes: u32,
    /// The one with the most time first.
    pub with: Vec<With>,
    /// What is in the calendar on the next Monday.
    pub monday: Vec<Event>,
    pub is_known: bool,
}

/// The first moment of the Monday before this one, or of this one.
pub fn begins(now: u32) -> u32 {
    when::midnight(now, (when::weekday(now) as i32 + 6) % 7)
}

pub fn next_monday(now: u32) -> u32 {
    when::midnight(begins(now), -7)
}

/// Whether the week is over: Friday, late enough, and nothing left in the calendar of that day.
pub fn is_over(day: &day::Day) -> bool {
    when::weekday(day.now) == 5 && when::minute(day.now) >= EARLY && day.next(day.now).is_none()
}

/// "45 min", "2 h" or "2 h 30 min".
pub fn long(minutes: u32) -> String {
    match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

impl Week {
    /// `events` may come several times, from several calendars. `own` are the places of the person's own addresses.
    pub fn new(now: u32, events: &[Event], own: &[String], is_known: bool) -> Self {
        let (from, monday) = (begins(now), next_monday(now));
        let mut all: Vec<&Event> = vec![];
        for event in events {
            let counts = !event.whole_day && !event.is_veiled && event.end > event.start && event.said != Answer::No && !(event.is_free && event.others().next().is_none());
            if counts && !all.iter().any(|had| had.start == event.start && (had.id == event.id || !event.uid.is_empty() && had.uid == event.uid)) {
                all.push(event);
            }
        }
        all.sort_by_key(|event| (event.start, event.end));
        let mut week = Self { from, now, is_known, monday: all.iter().filter(|event| (monday..when::midnight(monday, -1)).contains(&event.start)).map(|event| (*event).clone()).collect(), ..Self::default() };
        let mut busy = from;
        for event in all.into_iter().filter(|event| event.start >= from && event.end <= now + 60 && !day::people(event).is_empty()) {
            week.meetings += 1;
            week.minutes += event.end.saturating_sub(event.start.max(busy)) / 60;
            busy = busy.max(event.end);
            // Each company counts once, however many of its people came.
            let mut here: Vec<(String, String)> = vec![];
            for guest in day::people(event) {
                let one = match firms::place(&guest.address).filter(|place| !own.contains(place)) {
                    Some(place) => (place.clone(), firms::name(&place)),
                    None => (String::new(), called(guest)),
                };
                if !here.contains(&one) {
                    here.push(one);
                }
            }
            // In a round with a client the own colleagues are not whom the time was for.
            if here.iter().any(|one| !one.0.is_empty()) {
                here.retain(|one| !one.0.is_empty());
            }
            for (place, name) in here {
                let minutes = (event.end - event.start) / 60;
                match week.with.iter_mut().find(|one| (&one.place, &one.name) == (&place, &name)) {
                    Some(one) => (one.minutes, one.meetings) = (one.minutes + minutes, one.meetings + 1),
                    None => week.with.push(With { name, place, minutes, meetings: 1 }),
                }
            }
        }
        week.with.sort_by(|a, b| b.minutes.cmp(&a.minutes).then_with(|| a.name.cmp(&b.name)));
        week
    }

    pub fn farewell(&self, name: &str) -> String {
        if name.is_empty() { "That was your week".into() } else { format!("That was your week, {name}") }
    }

    /// "Eleven meetings and 64 mails sent. Two promises are still open. Monday begins at 9:30 am with Laura."
    pub fn words(&self, sent: usize, open: usize) -> String {
        let (meetings, mails) = (if self.meetings == 1 { "meeting" } else { "meetings" }, if sent == 1 { "mail" } else { "mails" });
        let did = match (self.meetings, sent) {
            (0, 0) => String::new(),
            (0, sent) => format!("{} {mails} sent.", number(sent)),
            (count, 0) => format!("{} {meetings}.", number(count)),
            (count, sent) => format!("{} {meetings} and {} {mails} sent.", number(count), number(sent).to_lowercase()),
        };
        let owed = match open {
            0 => "No promise is left open.".into(),
            1 => "One promise is still open.".into(),
            open => format!("{} promises are still open.", number(open)),
        };
        let monday = match self.monday.first() {
            Some(one) => format!("Monday begins at {}{}.", hand(one.start), day::people(one).first().map_or(String::new(), |guest| format!(" with {}", first(&called(guest))))),
            None if self.is_known => "Nothing is in your calendar on Monday.".into(),
            None => String::new(),
        };
        [did, owed, monday].into_iter().filter(|text| !text.is_empty()).collect::<Vec<_>>().join(" ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Guest, clock};

    fn at(text: &str) -> u32 {
        clock::read(text).unwrap()
    }

    fn event(title: &str, from: &str, minutes: u32, with: &[(&str, &str)]) -> Event {
        let guest = |(name, address): &(&str, &str)| Guest { name: (*name).into(), address: (*address).into(), ..Guest::default() };
        Event { title: title.into(), id: format!("{title}{from}"), start: at(from), end: at(from) + minutes * 60, said: Answer::Yes, guests: with.iter().map(guest).collect(), ..Event::default() }
    }

    const LAURA: (&str, &str) = ("Laura Chen", "laura@chenandmoss.example");
    const TOMAS: (&str, &str) = ("Tomas Moss", "tomas@chenandmoss.example");
    const JOAO: (&str, &str) = ("Joao Pinto", "joao@studionorte.example");
    const BRAM: (&str, &str) = ("Bram de Wit", "bram@cafedewit.example");

    /// The Friday of a week that began on 28 December 2026.
    fn week(now: &str) -> Week {
        let mut all = vec![
            event("Samples", "2026-12-28T10:00", 60, &[LAURA, TOMAS, JOAO]), event("Proofs", "2026-12-30T15:00", 90, &[LAURA]), event("Tasting", "2026-12-29T14:00", 45, &[BRAM]), event("Catch-up", "2026-12-30T15:30", 60, &[JOAO]),
            event("Focus", "2026-12-31T09:00", 180, &[]), event("Last week", "2026-12-24T09:00", 60, &[BRAM]), event("Later today", "2027-01-01T17:00", 30, &[BRAM]), event("Kick-off", "2027-01-04T09:30", 30, &[LAURA]), event("Tuesday", "2027-01-05T09:30", 30, &[LAURA]),
            Event { said: Answer::No, ..event("Declined", "2026-12-29T10:00", 60, &[BRAM]) }, Event { whole_day: true, ..event("Fair", "2026-12-29T00:00", 1_440, &[BRAM]) },
        ];
        all.push(all[0].clone());
        Week::new(at(now), &all, &["studionorte.example".into()], true)
    }

    #[test]
    fn says_with_whom_the_time_went() {
        let week = week("2027-01-01T16:00");
        assert_eq!((week.from, week.meetings, week.minutes), (at("2026-12-28T00:00"), 4, 60 + 45 + 90));
        // A round with a client is for the client, and a talk among colleagues is for the colleague.
        let with: Vec<_> = week.with.iter().map(|one| (one.name.as_str(), one.minutes, one.meetings)).collect();
        assert_eq!(with, [("Chenandmoss", 150, 2), ("Joao Pinto", 60, 1), ("Cafedewit", 45, 1)]);
        assert_eq!(week.monday.iter().map(|one| one.title.as_str()).collect::<Vec<_>>(), ["Kick-off"]);
        assert_eq!(week.words(64, 2), format!("Four meetings and 64 mails sent. Two promises are still open. Monday begins at {} with Laura.", hand(at("2027-01-04T09:30"))));
        assert_eq!((week.farewell("Ben"), [45, 120, 150].map(long)), ("That was your week, Ben".into(), ["45 min".to_string(), "2 h".into(), "2 h 30 min".into()]));
        let none = Week::new(at("2027-01-01T16:00"), &[], &[], false);
        assert_eq!((none.words(0, 0), none.words(1, 1)), ("No promise is left open.".into(), "One mail sent. One promise is still open.".into()));
    }

    #[test]
    fn is_over_on_friday_afternoon() {
        let day = |now: &str, events: Vec<Event>| day::Day::new(at(now), (9 * 60, 17 * 60 + 30), events, true);
        assert!(is_over(&day("2027-01-01T15:00", vec![])) && !is_over(&day("2027-01-01T14:59", vec![])) && !is_over(&day("2026-12-31T18:00", vec![])));
        assert!(!is_over(&day("2027-01-01T15:30", vec![event("Call", "2027-01-01T16:00", 30, &[BRAM])])));
        assert_eq!((begins(at("2027-01-03T23:00")), begins(at("2026-12-28T00:00")), next_monday(at("2027-01-01T16:00"))), (at("2026-12-28T00:00"), at("2026-12-28T00:00"), at("2027-01-04T00:00")));
    }
}
