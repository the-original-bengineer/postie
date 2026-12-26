//! Where the events of a day stand beside each other, and those that take whole days under each other.
use engine::when;

/// What stands where: which column of how many, and over how many of them it reaches.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spot {
    pub at: usize,
    pub of: usize,
    pub over: usize,
}

/// A place for each of these times, from and till. Those that meet share the width, and one with nothing at its right takes that as well.
pub fn spots(times: &[(u32, u32)]) -> Vec<Spot> {
    let mut order: Vec<usize> = (0..times.len()).collect();
    order.sort_by_key(|n| (times[*n].0, std::cmp::Reverse(times[*n].1)));
    let mut all = vec![Spot::default(); times.len()];
    let mut group: Vec<usize> = vec![];
    let mut till = 0;
    let close = |group: &mut Vec<usize>, all: &mut Vec<Spot>| {
        let mut ends: Vec<u32> = vec![];
        for n in group.iter() {
            let (from, till) = times[*n];
            let at = ends.iter().position(|end| *end <= from).unwrap_or(ends.len());
            if at == ends.len() { ends.push(till) } else { ends[at] = till }
            all[*n].at = at;
        }
        for n in group.iter() {
            let (spot, (from, till)) = (all[*n], times[*n]);
            let next = group.iter().filter(|other| all[**other].at > spot.at && times[**other].0 < till && times[**other].1 > from).map(|other| all[*other].at).min().unwrap_or(ends.len());
            (all[*n].of, all[*n].over) = (ends.len(), next - spot.at);
        }
        group.clear();
    };
    for n in order {
        if times[n].0 >= till {
            close(&mut group, &mut all);
        }
        till = till.max(times[n].1);
        group.push(n);
    }
    close(&mut group, &mut all);
    all
}

/// The least that an event takes, in minutes, so that its name can be read.
const LEAST: u32 = 25;

/// An event on one day: which one, from which minute of the clock till which, and where it stands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Block {
    pub n: usize,
    pub from: u32,
    pub till: u32,
    pub spot: Spot,
}

/// What stands on the day that begins at `midnight`, of all these times.
pub fn day(times: &[(u32, u32)], midnight: u32) -> Vec<Block> {
    let next = when::midnight(midnight, -1);
    let here: Vec<(usize, u32, u32)> = times.iter().enumerate().filter(|(_, (from, till))| *from < next && (*till > midnight || *from >= midnight)).map(|(n, (from, till))| {
        let from = if *from <= midnight { 0 } else { when::minute(*from) }.min(1440 - LEAST);
        (n, from, if *till >= next { 1440 } else { when::minute(*till) }.max(from + LEAST))
    }).collect();
    let spots = spots(&here.iter().map(|(_, from, till)| (*from, *till)).collect::<Vec<_>>());
    here.into_iter().zip(spots).map(|((n, from, till), spot)| Block { n, from, till, spot }).collect()
}

/// An event over whole days: which one, from which day of those that are seen to which, and in which row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    pub n: usize,
    pub first: usize,
    pub last: usize,
    pub row: usize,
}

/// The events over whole days between these midnights, the last of which ends the last day.
pub fn bars(times: &[(u32, u32)], midnights: &[u32]) -> Vec<Bar> {
    let mut order: Vec<usize> = (0..times.len()).collect();
    order.sort_by_key(|n| (times[*n].0, std::cmp::Reverse(times[*n].1)));
    let mut rows: Vec<usize> = vec![];
    order.into_iter().filter_map(|n| {
        let (from, till) = times[n];
        let covered: Vec<usize> = midnights.windows(2).enumerate().filter(|(_, day)| from < day[1] && till > day[0]).map(|(at, _)| at).collect();
        let (first, last) = (*covered.first()?, *covered.last()?);
        let row = rows.iter().position(|free| *free <= first).unwrap_or(rows.len());
        if row == rows.len() { rows.push(last + 1) } else { rows[row] = last + 1 }
        Some(Bar { n, first, last, row })
    }).collect()
}

/// The first day of the week with this moment, where weeks begin on the day with this number and 0 is a Sunday.
pub fn week(time: u32, first: usize) -> u32 {
    when::midnight(time, ((when::weekday(time) + 7 - first % 7) % 7) as i32)
}

/// When something that takes so many minutes could be: on a workday, between these minutes of the clock, and while nothing else is. Never in the hour that has just begun.
pub fn next(now: u32, busy: &[(u32, u32)], minutes: u32, (starts, ends): (u32, u32)) -> u32 {
    let soon = now + 1800;
    for n in 0..14 {
        let day = when::midnight(now, -n);
        if matches!(when::weekday(day), 0 | 6) {
            continue;
        }
        let mut at = starts.next_multiple_of(30);
        while at + minutes <= ends {
            let from = when::by_clock(day, at);
            if from >= soon && !busy.iter().any(|(start, end)| *start < from + minutes * 60 && *end > from) {
                return from;
            }
            at += 30;
        }
    }
    soon.next_multiple_of(1800)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock;

    fn at(text: &str) -> u32 {
        clock::read(text).unwrap()
    }

    #[test]
    fn finds_the_place_in_a_day() {
        let times = [
            (at("2026-12-28T09:00"), at("2026-12-28T10:00")), (at("2026-12-27T23:00"), at("2026-12-28T00:30")), (at("2026-12-28T23:50"), at("2026-12-29T08:00")),
            (at("2026-12-29T09:00"), at("2026-12-29T10:00")), (at("2026-12-28T12:00"), at("2026-12-28T12:00")),
        ];
        let seen: Vec<_> = day(&times, at("2026-12-28T00:00")).iter().map(|block| (block.n, block.from, block.till)).collect();
        assert_eq!(seen, [(0, 540, 600), (1, 0, 30), (2, 1415, 1440), (4, 720, 745)]);
        assert_eq!(day(&times, at("2026-12-29T00:00")).iter().map(|block| (block.n, block.from, block.till)).collect::<Vec<_>>(), [(2, 0, 480), (3, 540, 600)]);
    }

    #[test]
    fn lays_whole_days_under_each_other() {
        let midnights: Vec<u32> = (0..8).map(|n| when::midnight(at("2026-12-28T12:00"), -n)).collect();
        let days = |from: usize, till: usize| (midnights[from], midnights[till]);
        let bar = |n, first, last, row| Bar { n, first, last, row };
        assert_eq!(bars(&[days(1, 2), days(0, 3), days(2, 4), days(6, 7), (midnights[0] - 86_400, midnights[0])], &midnights), [bar(1, 0, 2, 0), bar(0, 1, 1, 1), bar(2, 2, 3, 1), bar(3, 6, 6, 0)]);
    }

    #[test]
    fn begins_the_week_and_finds_a_time() {
        assert_eq!((week(at("2026-12-27T15:00"), 1), week(at("2026-12-28T15:00"), 1), week(at("2026-12-27T15:00"), 0)), (at("2026-12-21T00:00"), at("2026-12-28T00:00"), at("2026-12-27T00:00")));
        let hours = (9 * 60, 17 * 60);
        // The 26th and the 27th are a weekend.
        assert_eq!(next(at("2026-12-26T10:00"), &[], 30, hours), at("2026-12-28T09:00"));
        assert_eq!(next(at("2026-12-28T10:05"), &[(at("2026-12-28T10:30"), at("2026-12-28T11:15"))], 60, hours), at("2026-12-28T11:30"));
        assert_eq!(next(at("2026-12-28T16:45"), &[], 30, hours), at("2026-12-29T09:00"));
        // Nothing is free in two weeks, so it is only soon.
        assert_eq!(next(at("2026-12-28T10:05"), &[(0, u32::MAX)], 60, hours) - at("2026-12-28T10:05"), 55 * 60);
    }

    #[test]
    fn puts_events_beside_each_other() {
        let spot = |at, of, over| Spot { at, of, over };
        assert_eq!(spots(&[(0, 60), (60, 120)]), [spot(0, 1, 1), spot(0, 1, 1)]);
        assert_eq!(spots(&[(30, 90), (0, 60)]), [spot(1, 2, 1), spot(0, 2, 1)]);
        // The third stands under the second, and the last has room to its right.
        assert_eq!(spots(&[(0, 120), (0, 60), (60, 120), (0, 30), (200, 300)]), [spot(0, 3, 1), spot(1, 3, 1), spot(1, 3, 2), spot(2, 3, 1), spot(0, 1, 1)]);
        assert!(spots(&[]).is_empty());
    }
}
