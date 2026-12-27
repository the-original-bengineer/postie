//! How often somebody usually writes, and when they have gone quiet. A week without a word is nothing from somebody who writes once a month, and a lot from somebody who writes every day.
use std::collections::BTreeSet;

/// Somebody has written on so many days at least, over so long, before anything can be said about how often they do.
const LEAST: usize = 6;
const SPAN: u32 = 28;
/// What was longer ago says nothing about now.
const LATELY: u32 = 270;
/// Whoever writes less often than this has no rhythm that anybody would miss.
const SELDOM: f64 = 32.0;
/// Shorter than this is no silence, whoever it is. After so long it is no news any more.
const SHORT: u32 = 10;
const LONG: u32 = 120;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Silence {
    /// Since when, in days.
    pub days: u32,
    /// So many days lie between two of theirs as a rule.
    pub usual: f64,
}

impl Silence {
    /// "3 weeks" or "12 days".
    pub fn long(&self) -> String {
        match self.days {
            days if days >= 56 => format!("{} months", (f64::from(days) / 30.4).round()),
            days if days >= 14 => format!("{} weeks", days / 7),
            days => format!("{days} days"),
        }
    }

    /// How the two usually talk, behind "You normally talk".
    pub fn often(&self) -> &'static str {
        match self.usual {
            days if days < 1.8 => "almost every day",
            days if days < 4.5 => "every few days",
            days if days < 10.5 => "weekly",
            days if days < 18.0 => "every two weeks",
            _ => "monthly",
        }
    }
}

/// Month and day of a number of days since 1970.
fn date(day: u32) -> (u32, u32) {
    // By Howard Hinnant's way to count, with a year that begins in March.
    let z = day + 719_468;
    let of_era = z % 146_097;
    let year = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    (if month < 10 { month + 3 } else { month - 9 }, of_year - (153 * month + 2) / 5 + 1)
}

/// Nearly nobody writes around New Year, so these days are not counted.
fn is_quiet_time(day: u32) -> bool {
    matches!(date(day), (12, 20..) | (1, ..=6))
}

/// So many days from one to the other, without the quiet ones.
fn between(from: u32, till: u32) -> u32 {
    (from..till).filter(|day| !is_quiet_time(*day)).count() as u32
}

/// Whether they have been silent for much longer than they usually are. `days` are the days on which they wrote, counted from 1970, and `now` is today.
pub fn silence(days: &BTreeSet<u32>, now: u32) -> Option<Silence> {
    let last = *days.last()?;
    let first = last.saturating_sub(LATELY);
    let lately: Vec<u32> = days.range(first..).copied().collect();
    let mut gaps: Vec<u32> = lately.windows(2).map(|two| between(two[0], two[1])).collect();
    let span: u32 = gaps.iter().sum();
    if lately.len() < LEAST || span < SPAN {
        return None;
    }
    let usual = f64::from(span) / gaps.len() as f64;
    // They have been away before, and that was nothing. The longest pause of all may have been a holiday, so the one after it counts.
    gaps.sort_unstable();
    let pause = gaps[gaps.len() - 2];
    let (counted, real) = (between(last, now), now.saturating_sub(last));
    let is_long = counted >= SHORT && f64::from(counted) >= 2.5 * usual && f64::from(counted) >= 1.3 * f64::from(pause);
    (is_long && usual <= SELDOM && real <= LONG).then_some(Silence { days: real, usual })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 1 July 2026.
    const JULY: u32 = 20_635;

    fn each(step: usize, count: usize) -> BTreeSet<u32> {
        (0..count).map(|n| JULY - (n * step) as u32).collect()
    }

    #[test]
    fn counts_days_as_a_calendar_does() {
        assert_eq!([date(0), date(JULY), date(JULY - 181), date(11_016)], [(1, 1), (7, 1), (1, 1), (2, 29)]);
    }

    #[test]
    fn hears_a_silence() {
        let weekly = each(7, 12);
        assert_eq!(silence(&weekly, JULY + 14), None);
        let quiet = silence(&weekly, JULY + 21).unwrap();
        assert_eq!((quiet.days, quiet.long().as_str(), quiet.often()), (21, "3 weeks", "weekly"));
        // Whoever writes every day is missed sooner, but not after a long weekend.
        assert_eq!((silence(&each(1, 40), JULY + 6), silence(&each(1, 40), JULY + 12).map(|one| (one.long(), one.often()))), (None, Some(("12 days".into(), "almost every day"))));
        // Once a month is no reason to worry after five weeks, and years ago is no news.
        assert_eq!((silence(&each(30, 8), JULY + 35), silence(&weekly, JULY + 200)), (None, None));
        assert!(silence(&each(30, 8), JULY + 80).is_some_and(|one| one.often() == "monthly" && one.long() == "3 months"));
    }

    #[test]
    fn says_nothing_where_little_is_known() {
        assert_eq!((silence(&BTreeSet::new(), JULY), silence(&each(7, 4), JULY + 60), silence(&each(1, 8), JULY + 30)), (None, None, None), "a week of many mails is no rhythm");
        // Three weeks on, one week off: that week is nothing new.
        let shifts: BTreeSet<u32> = (0..100).filter(|n| n % 28 < 14).map(|n| JULY - n).collect();
        assert_eq!(silence(&shifts, JULY + 15), None);
    }

    #[test]
    fn nobody_is_missed_around_new_year() {
        // 18 December 2026, after which nobody writes.
        let last = JULY + 170;
        assert_eq!(date(last), (12, 18));
        let weekly: BTreeSet<u32> = (0..12).map(|n| last - n * 7).collect();
        assert_eq!((silence(&weekly, last + 10), silence(&weekly, last + 22)), (None, None));
        assert!(silence(&weekly, last + 40).is_some());
    }
}
