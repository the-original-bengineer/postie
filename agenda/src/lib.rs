//! The calendars of the person at Google, beside their mail. `line` speaks with Google, `book` keeps what it said, `work` does both on a thread of its own for
//! the window, and `grid` says where each event stands in it.
//!
//! What goes to other people goes out in one place, `Line::save`, `Line::remove` and `Line::answer`, and only the person's own hands lead there.
use engine::people::addresses;
use serde::{Deserialize, Serialize};

pub mod book;
pub mod clock;
pub mod day;
pub mod grid;
pub mod line;
pub mod offer;
pub mod said;
pub mod series;
pub mod sky;
pub mod staff;
pub mod weather;
pub mod work;
pub mod wrap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answer {
    /// They have not said yet.
    #[default]
    Open,
    Yes,
    Maybe,
    No,
}

impl Answer {
    const ALL: [(Self, &str); 4] = [(Self::Open, "needsAction"), (Self::Yes, "accepted"), (Self::Maybe, "tentative"), (Self::No, "declined")];

    fn read(word: &str) -> Self {
        Self::ALL.iter().find(|one| one.1 == word).map_or(Self::Open, |one| one.0)
    }

    fn word(self) -> &'static str {
        Self::ALL.iter().find(|one| one.0 == self).map_or("needsAction", |one| one.1)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Calendar {
    /// The address that sees it.
    pub account: String,
    /// The name that Google has for it, which for a person is their address.
    pub id: String,
    pub name: String,
    pub color: u32,
    pub may_write: bool,
    /// The one that carries the name of the account.
    pub is_main: bool,
    /// Somebody else's, which the person has asked for here. Google does not list it.
    pub is_guest: bool,
    /// It can be seen when they are busy, and not with what.
    pub only_busy: bool,
    pub shown: bool,
    /// Why nothing of it can be seen.
    pub trouble: String,
}

impl Calendar {
    pub fn is(&self, event: &Event) -> bool {
        self.id == event.calendar && self.account == event.account
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Guest {
    pub name: String,
    pub address: String,
    pub said: Answer,
    pub is_me: bool,
    pub is_host: bool,
    pub is_room: bool,
    /// They need not come.
    pub is_extra: bool,
}

impl Guest {
    pub fn shown(&self) -> &str {
        if self.name.is_empty() { &self.address } else { &self.name }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Event {
    pub account: String,
    pub calendar: String,
    pub id: String,
    /// The same in every calendar and in the mail that invites to it.
    pub uid: String,
    pub etag: String,
    pub title: String,
    pub start: u32,
    pub end: u32,
    pub whole_day: bool,
    pub place: String,
    /// Plain text.
    pub about: String,
    pub guests: Vec<Guest>,
    pub host: String,
    /// The person has made it themselves.
    pub is_mine: bool,
    pub said: Answer,
    /// Where the video call is.
    pub call: String,
    /// The page at Google.
    pub page: String,
    /// One of many: the name of all of them together.
    pub series: String,
    /// When it would begin by the rule of its series, also after it was moved on its own. Nothing for one that does not repeat.
    #[serde(default)]
    pub due: u32,
    /// Nobody is busy with it.
    pub is_free: bool,
    pub may_change: bool,
    /// Only that they are busy.
    pub is_veiled: bool,
}

impl Event {
    /// Whether the person is taken by it.
    pub fn is_busy(&self) -> bool {
        !self.is_free && self.said != Answer::No
    }

    pub fn due(&self) -> u32 {
        if self.due == 0 { self.start } else { self.due }
    }

    /// Whether both are of the same series.
    pub fn is_of(&self, other: &Self) -> bool {
        !self.series.is_empty() && (&self.account, &self.calendar, &self.series) == (&other.account, &other.calendar, &other.series)
    }

    pub fn others(&self) -> impl Iterator<Item = &Guest> {
        self.guests.iter().filter(|guest| !guest.is_me)
    }
}

/// When somebody is busy, or `None` where nobody may see it.
pub type Busy = Option<Vec<(u32, u32)>>;

/// Whether this time suits these people, in a few words, and whether nobody is known to be busy. The person who plans is "You".
pub fn suits(all: &[(String, Busy)], from: u32, till: u32) -> (String, bool) {
    let is_busy = |times: &Busy| times.as_ref().is_some_and(|times| times.iter().any(|(start, end)| *start < till && *end > from));
    let names = |fits: &dyn Fn(&Busy) -> bool| all.iter().filter(|(_, times)| fits(times)).map(|(name, _)| name.as_str()).collect::<Vec<_>>();
    let (busy, hidden) = (names(&|times| is_busy(times)), names(&|times| times.is_none()));
    let words = match (&*busy, &*hidden) {
        ([one], _) => format!("{one} {} busy", if *one == "You" { "are" } else { "is" }),
        ([one, two], _) => format!("{one} and {two} are busy"),
        ([_, _, ..], _) => format!("{} people are busy", busy.len()),
        ([], [one]) => format!("Can\u{2019}t see {one}\u{2019}s calendar"),
        ([], [_, _, ..]) => format!("Can\u{2019}t see {} calendars", hidden.len()),
        ([], []) if all.len() < 2 => "You are free".into(),
        ([], []) => "Everyone is free".into(),
    };
    (words, busy.is_empty())
}

/// How often something comes back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Repeat {
    #[default]
    Never,
    Daily,
    Workdays,
    Weekly,
    Fortnightly,
    Monthly,
    Yearly,
}

impl Repeat {
    pub const ALL: [(Self, &str, &str); 7] = [
        (Self::Never, "Does not repeat", ""), (Self::Daily, "Every day", "RRULE:FREQ=DAILY"), (Self::Workdays, "Every weekday", "RRULE:FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR"),
        (Self::Weekly, "Every week", "RRULE:FREQ=WEEKLY"), (Self::Fortnightly, "Every two weeks", "RRULE:FREQ=WEEKLY;INTERVAL=2"), (Self::Monthly, "Every month", "RRULE:FREQ=MONTHLY"), (Self::Yearly, "Every year", "RRULE:FREQ=YEARLY"),
    ];
}

pub const HOLD_TITLE: &str = "Time held";

/// The same identity is written to the local offer before posting and used for Google reconciliation.
pub fn event_id(random: &str) -> String {
    format!("e{random}")
}

impl Event {
    pub fn matches_hold(&self, start: u32, end: u32) -> bool {
        self.start == start && self.end == end && self.is_mine && self.title == HOLD_TITLE && !self.etag.is_empty()
            && self.others().next().is_none() && !self.whole_day && self.about.is_empty() && self.place.is_empty()
            && self.series.is_empty() && self.call.is_empty() && !self.is_free
    }
}

/// What the person wants to stand in a calendar.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Wish {
    /// Kept across an uncertain create and its reopened editor. A new card starts without an ID.
    pub create_id: String,
    /// Conference creation is idempotent independently of the calendar event.
    #[serde(default)]
    pub meet_id: String,
    pub account: String,
    pub calendar: String,
    pub title: String,
    pub start: u32,
    pub end: u32,
    pub whole_day: bool,
    /// Addresses, with a name or without.
    pub guests: Vec<String>,
    /// With a call at Google Meet.
    pub meets: bool,
    pub place: String,
    pub about: String,
    pub repeats: Repeat,
    /// For one of a series: how many of them this is for, and how often they come back from now on where that is another time.
    #[serde(default)]
    pub reach: series::Reach,
    #[serde(default)]
    pub again: Option<Repeat>,
    /// The event that this changes.
    pub old: Option<Box<Event>>,
}

impl Wish {
    pub fn of(event: &Event) -> Self {
        Self {
            create_id: String::new(),
            meet_id: String::new(),
            account: event.account.clone(), calendar: event.calendar.clone(), title: event.title.clone(), start: event.start, end: event.end, whole_day: event.whole_day,
            guests: event.others().filter(|guest| !guest.is_room).map(|guest| engine::compose::person(&guest.name, &guest.address)).collect(),
            meets: !event.call.is_empty(), place: event.place.clone(), about: event.about.clone(), repeats: Repeat::Never,
            reach: series::Reach::One, again: None, old: Some(Box::new(event.clone())),
        }
    }

    /// The same change of the person, on what somebody else has made of the event in the meantime.
    #[must_use]
    pub fn onto(self, new: &Event) -> Self {
        let (before, mut now) = (self.old.as_deref().map(Self::of).unwrap_or_default(), Self::of(new));
        (now.reach, now.again) = (self.reach, self.again);
        if (self.start, self.end, self.whole_day) != (before.start, before.end, before.whole_day) {
            (now.start, now.end, now.whole_day) = (self.start, self.end, self.whole_day);
        }
        if self.meets != before.meets {
            now.meets = self.meets;
        }
        if self.guests != before.guests {
            now.guests = self.guests;
        }
        for (mine, old, new) in [(self.title, before.title, &mut now.title), (self.place, before.place, &mut now.place), (self.about, before.about, &mut now.about)] {
            if mine != old {
                *new = mine;
            }
        }
        now
    }

    pub fn invited(&self) -> Vec<(String, String)> {
        self.guests.iter().flat_map(|one| addresses(one)).collect()
    }

    /// Why it cannot be saved yet, in words for the person.
    pub fn lacks(&self) -> Option<String> {
        if self.end <= self.start {
            return Some("It ends before it begins.".into());
        }
        if self.account.is_empty() || self.calendar.is_empty() {
            return Some("Choose a calendar for it.".into());
        }
        self.guests.iter().find(|one| !engine::compose::is_address(one)).map(|one| format!("{one} is no email address."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_whom_a_time_suits() {
        let at = |text| clock::read(text).unwrap();
        let (from, till) = (at("2026-12-28T14:00"), at("2026-12-28T15:00"));
        let one = |name: &str, busy: Busy| (name.to_string(), busy);
        let (you, laura) = (one("You", Some(vec![(from - 60, from)])), one("Laura Webb", Some(vec![(till, till + 60)])));
        let (tom, ada, hidden) = (one("Tom", Some(vec![(from - 1800, from + 900)])), one("Ada", Some(vec![(from, till)])), one("Sam", None));
        let says = |all: &[&(String, Busy)]| suits(&all.iter().map(|one| (*one).clone()).collect::<Vec<_>>(), from, till);
        let is = |all: &[&(String, Busy)], words: &str, free: bool| assert_eq!(says(all), (words.to_string(), free));
        is(&[&you], "You are free", true);
        is(&[&one("You", Some(vec![(from, till)]))], "You are busy", false);
        is(&[&you, &laura], "Everyone is free", true);
        is(&[&you, &tom, &laura, &hidden], "Tom is busy", false);
        is(&[&you, &tom, &ada], "Tom and Ada are busy", false);
        is(&[&one("You", Some(vec![(from, till)])), &tom, &ada], "3 people are busy", false);
        is(&[&you, &hidden], "Can\u{2019}t see Sam\u{2019}s calendar", true);
        is(&[&you, &hidden, &hidden], "Can\u{2019}t see 2 calendars", true);
    }
}
