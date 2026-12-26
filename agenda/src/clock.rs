//! Times as an agent reads and writes them: `2026-12-28T09:00`, by the clock on this Mac.
use engine::query::days;
use engine::when;

/// The local time of a second since 1970.
pub fn written(time: u32) -> String {
    let local = i64::from(time) + i64::from(when::offset(time));
    let (day, second) = (local.div_euclid(86_400), local.rem_euclid(86_400));
    // A guess that is never too late, and at most a year too early.
    let mut year = 1970 + day / 366;
    while days(year + 1, 1, 1) <= day {
        year += 1;
    }
    let month = (1..=12).rev().find(|month| days(year, *month, 1) <= day).unwrap_or(1);
    format!("{year}-{month:02}-{:02}T{:02}:{:02}", day - days(year, month, 1) + 1, second / 3600, second / 60 % 60)
}

/// The second since 1970 of a local time. Without an hour it is nine in the morning.
pub fn read(text: &str) -> Option<u32> {
    let (date, clock) = text.trim().split_once(['T', ' ']).unwrap_or((text.trim(), "09:00"));
    let numbers = |text: &str, sign: char| text.split(sign).map(|part| part.parse::<i64>().ok().filter(|_| part.bytes().all(|c| c.is_ascii_digit()))).collect::<Option<Vec<_>>>();
    let (&[year, month, day], clock) = (&*numbers(date, '-')?, numbers(clock, ':')?) else { return None };
    let (&[hour, minute] | &[hour, minute, _]) = &*clock else { return None };
    if !(1970..2106).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) || !(0..24).contains(&hour) || !(0..60).contains(&minute) {
        return None;
    }
    // The 31st of a month with 30 days is no day.
    if days(year, month, day) >= days(year + month / 12, month % 12 + 1, 1) {
        return None;
    }
    let local = days(year, month, day) * 86_400 + hour * 3600 + minute * 60;
    let at = |offset: i32| u32::try_from(local - i64::from(offset)).ok();
    // Where the clocks change in summer, the first guess is at most an hour away, and its offset is the right one.
    at(when::offset(at(when::offset(at(0)?))?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_comes_back_from_its_text() {
        for text in ["1970-01-02T00:00", "2024-02-29T23:59", "2026-12-28T09:00", "2028-01-01T00:00", "2027-12-31T12:30"] {
            assert_eq!(read(text).map(written).as_deref(), Some(text));
        }
        assert_eq!(read("2026-12-28").map(written).as_deref(), Some("2026-12-28T09:00"));
        assert_eq!(read("2026-12-28 17:05:09").map(written).as_deref(), Some("2026-12-28T17:05"));
        for text in ["", "tomorrow", "2026-13-01", "2026-02-30", "2026-12-28T24:00", "2026-12-28T09", "28-12-2026", "2026-12-+8", "2026-12-28T09:00Z"] {
            assert_eq!(read(text), None, "{text}");
        }
    }
}
