//! When the person is free, worked out from when they are not. That is all that an agent ever hears of a calendar: no titles, no places and no people.
use serde_json::{Value, json};

use crate::clock;

const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
/// Nobody wants to be asked for a meeting that begins at once.
const SOON: u32 = 3_600;
const QUARTER: u32 = 900;

/// What the app knows about the days of the person.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Calendar {
    /// From when till when something stands in it, in any order.
    pub busy: Vec<(u32, u32)>,
    /// When their day begins and ends, in minutes since midnight.
    pub starts: u16,
    pub ends: u16,
    /// Those of the guests that were asked for whose calendar the person may not see.
    pub hidden: Vec<String>,
}

/// What the agent wants to know.
#[derive(Clone, Copy, Debug)]
pub struct Wish {
    /// Any moment of the first day.
    pub from: u32,
    pub days: u32,
    pub minutes: u32,
    pub weekend: bool,
}

pub fn minutes(text: &str) -> Option<u16> {
    let (hour, minute) = text.trim().split_once(':')?;
    let number = |text: &str, below: u16| text.parse::<u16>().ok().filter(|n| *n < below && text.bytes().all(|c| c.is_ascii_digit()));
    Some(number(hour, 24)? * 60 + number(minute, 60)?)
}

fn on_the_clock(minutes: u16) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// The gaps between `from` and `till` that are at least so long. They begin at a quarter of an hour.
pub(crate) fn gaps(busy: &[(u32, u32)], from: u32, till: u32, long: u32) -> Vec<(u32, u32)> {
    let mut all: Vec<(u32, u32)> = busy.iter().copied().filter(|(start, end)| start < end && *end > from && *start < till).collect();
    all.sort_unstable();
    let (mut free, mut at) = (vec![], from);
    for (start, end) in all.into_iter().chain([(till, till)]) {
        let begins = at.next_multiple_of(QUARTER);
        if start >= begins && start - begins >= long {
            free.push((begins, start));
        }
        at = at.max(end);
    }
    free
}

/// The free times of some days, as an agent reads them.
pub fn free(calendar: &Calendar, wish: Wish, now: u32) -> Value {
    let hours = |time: u32| clock::written(time)[11..].to_string();
    let mut all = vec![];
    // The middle of a day is on that day, also when the clocks change in the night.
    let noon = clock::read(&format!("{}T12:00", &clock::written(wish.from)[..10])).unwrap_or(wish.from);
    for n in 0..wish.days {
        let date = clock::written(noon + n * 86_400)[..10].to_string();
        let at = |minutes: u16| clock::read(&format!("{date}T{}", on_the_clock(minutes)));
        let (Some(from), Some(till)) = (at(calendar.starts), at(calendar.ends)) else { continue };
        // The first day of 1970 was a Thursday.
        let local = i64::from(from) + i64::from(engine::when::offset(from));
        let day = (local.div_euclid(86_400) + 3).rem_euclid(7) as usize;
        if day > 4 && !wish.weekend {
            continue;
        }
        let times: Vec<String> = gaps(&calendar.busy, from.max(now + SOON), till, wish.minutes * 60).into_iter().map(|(from, till)| format!("{}-{}", hours(from), hours(till))).collect();
        all.push(json!({ "date": date, "weekday": DAYS[day], "free": times }));
    }
    let mut said = json!({
        "now": clock::written(now), "between": format!("{}-{}", on_the_clock(calendar.starts), on_the_clock(calendar.ends)), "days": all,
        "note": "These are gaps of at least the wished length. What the person does then is not known here. Nothing was put into the calendar.",
    });
    if !calendar.hidden.is_empty() {
        said["not_known_for"] = calendar.hidden.clone().into();
    }
    said
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> u32 {
        clock::read(text).unwrap()
    }

    #[test]
    fn finds_the_gaps() {
        let busy = [(4_000, 5_000), (0, 1_000), (4_500, 8_000), (9_000, 9_000), (20_000, 30_000)];
        assert_eq!(gaps(&busy, 0, 25_000, 1_800), [(1_800, 4_000), (8_100, 20_000)]);
        assert_eq!(gaps(&[], 100, 2_700, 1_800), [(900, 2_700)]);
        assert!(gaps(&[(0, 90_000)], 0, 86_400, 900).is_empty() && gaps(&[], 5_000, 4_000, 0).is_empty());
    }

    #[test]
    fn says_when_somebody_is_free() {
        let calendar = Calendar { busy: vec![(at("2026-12-28T10:00"), at("2026-12-28T11:30")), (at("2026-12-29T00:00"), at("2026-12-30T00:00"))], starts: 9 * 60, ends: 17 * 60 + 30, hidden: vec![] };
        let wish = Wish { from: at("2026-12-26T23:30"), days: 5, minutes: 30, weekend: false };
        let said = free(&calendar, wish, at("2026-12-26T20:00"));
        // The 26th and the 27th are a weekend.
        assert_eq!(said["days"], json!([
            { "date": "2026-12-28", "weekday": "Monday", "free": ["09:00-10:00", "11:30-17:30"] }, { "date": "2026-12-29", "weekday": "Tuesday", "free": [] },
            { "date": "2026-12-30", "weekday": "Wednesday", "free": ["09:00-17:30"] },
        ]));
        assert_eq!(free(&calendar, Wish { weekend: true, days: 2, ..wish }, at("2026-12-26T14:20"))["days"], json!([
            { "date": "2026-12-26", "weekday": "Saturday", "free": ["15:30-17:30"] }, { "date": "2026-12-27", "weekday": "Sunday", "free": ["09:00-17:30"] },
        ]));
    }

    #[test]
    fn reads_the_time_of_a_day() {
        assert_eq!((minutes("09:30"), minutes(" 7:05 "), minutes("0:00")), (Some(570), Some(425), Some(0)));
        assert!(["24:00", "9", "9:60", "-1:00", "+9:00", ""].iter().all(|text| minutes(text).is_none()));
    }
}
