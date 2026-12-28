//! When the person can answer what needs them: the answers are laid into the gaps between the meetings of today, the most urgent first, each into the first gap that is long enough for it. And the
//! times that they could offer somebody who asks for one. Both are worked out on this Mac, and nothing here is a promise: whoever looks at it decides themselves.
use engine::when;

use crate::free::{self, Calendar};

/// Somebody who has waited so long comes first, whatever they said.
const LONG: u32 = 7 * 86_400;
/// What nobody has read yet is for this week as long as it is so young.
const FRESH: u32 = 3 * 86_400;
/// A shorter gap between two meetings is a pause.
const LEAST: u32 = 5 * 60;
/// Times to offer: so many of them, on so many days, each so many minutes long, and never two on one half of a day.
const TIMES: usize = 6;
const DAYS: i32 = 14;
const NOON: u32 = 13 * 60;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pace {
    Today,
    Week,
    #[default]
    Later,
}

impl Pace {
    pub const ALL: [(Self, &str); 3] = [(Self::Today, "Today"), (Self::Week, "This week"), (Self::Later, "Can wait")];
}

/// One answer that is owed.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Job {
    /// When it is wanted, or 0, and when it was asked for.
    pub by: u32,
    pub since: u32,
    pub minutes: u32,
    /// An agent has read it and says that it is live.
    pub is_known: bool,
}

impl Job {
    pub fn pace(&self, now: u32) -> Pace {
        let waited = now.saturating_sub(self.since);
        match self.by {
            0 if self.is_known && waited >= LONG => Pace::Today,
            0 if self.is_known || waited < FRESH => Pace::Week,
            0 => Pace::Later,
            by if by < when::midnight(now, -1) => Pace::Today,
            by if by < when::midnight(now, -7) => Pace::Week,
            _ => Pace::Later,
        }
    }
}

/// The most urgent first: by pace, then by the day it is wanted, then by who has waited longest.
pub fn order(jobs: &[Job], now: u32) -> Vec<usize> {
    let mut all: Vec<usize> = (0..jobs.len()).collect();
    all.sort_by_key(|n| (jobs[*n].pace(now), if jobs[*n].by == 0 { u32::MAX } else { jobs[*n].by }, jobs[*n].since));
    all
}

/// A part of what is left of today.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Time for these answers. `till` is the same as `from` where the day is over and nobody can say how much time there is.
    Free { from: u32, till: u32, jobs: Vec<usize>, is_last: bool },
    /// The how many-th of the meetings.
    Busy(usize),
}

/// Lays the answers into what is left of today, until `ends`. Gives the parts of the day, without the gaps that nobody needs, and what is for another day.
pub fn day(jobs: &[Job], meetings: &[(u32, u32)], now: u32, ends: u32) -> (Vec<Step>, Vec<usize>) {
    let mut order_of: Vec<usize> = (0..meetings.len()).filter(|n| meetings[*n].1 > now && meetings[*n].1 > meetings[*n].0).collect();
    order_of.sort_by_key(|n| meetings[*n]);
    let (mut steps, mut at) = (vec![], now);
    for n in order_of {
        let (start, end) = meetings[n];
        let till = start.min(ends);
        if till >= at + LEAST {
            steps.push(Step::Free { from: at, till, jobs: vec![], is_last: false });
        }
        steps.push(Step::Busy(n));
        at = at.max(end);
    }
    if ends >= at + LEAST {
        steps.push(Step::Free { from: at, till: ends, jobs: vec![], is_last: true });
    }
    if !steps.iter().any(|step| matches!(step, Step::Free { .. })) {
        // The day is over or full. Whoever looks here now has a moment all the same.
        let first = steps.iter().position(|step| matches!(step, Step::Busy(n) if meetings[*n].0 > now)).unwrap_or(steps.len());
        let from = if first == 0 { now } else { at.min(match steps[first - 1] { Step::Busy(n) => meetings[n].1, Step::Free { till, .. } => till }) };
        steps.insert(first, Step::Free { from: from.max(now), till: from.max(now), jobs: vec![], is_last: false });
    }
    let mut left: Vec<u32> = steps.iter().map(|step| if let Step::Free { from, till, .. } = step { till - from } else { 0 }).collect();
    let mut rest = vec![];
    for n in order(jobs, now) {
        let (long, pace) = (jobs[n].minutes * 60, jobs[n].pace(now));
        let is_free = |at: &usize| matches!(steps[*at], Step::Free { .. });
        let fits = (0..steps.len()).filter(is_free).find(|at| pace != Pace::Later && left[*at] >= long);
        // What is for today stays there, and the page says that it is more than there is time for.
        let place = fits.or_else(|| if pace == Pace::Today { (0..steps.len()).filter(is_free).max_by_key(|at| (left[*at], std::cmp::Reverse(*at))) } else { None });
        match place {
            Some(at) => {
                left[at] = left[at].saturating_sub(long);
                if let Step::Free { jobs, .. } = &mut steps[at] {
                    jobs.push(n);
                }
            }
            None => rest.push(n),
        }
    }
    steps.retain(|step| !matches!(step, Step::Free { jobs, .. } if jobs.is_empty()));
    (steps, rest)
}

/// Times from tomorrow on at which the person is free for so many minutes, on working days, one in each half of a day.
pub fn times(calendar: &Calendar, minutes: u32, now: u32) -> Vec<(u32, u32)> {
    let mut all = vec![];
    for n in 1..=DAYS {
        let day = when::midnight(now, -n);
        if matches!(when::weekday(day), 0 | 6) {
            continue;
        }
        let at = |minutes: u32| when::by_clock(day, minutes);
        let (starts, ends) = (u32::from(calendar.starts), u32::from(calendar.ends));
        for (from, till) in [(starts, ends.min(NOON)), (starts.max(NOON), ends)] {
            // Half past is easier to say than a quarter to.
            let start = free::gaps(&calendar.busy, at(from), at(till), minutes * 60).into_iter().find_map(|(from, till)| {
                let start = if when::minute(from).is_multiple_of(30) { from } else { from + 900 };
                (start + minutes * 60 <= till).then_some(start)
            });
            all.extend(start.map(|start| (start, start + minutes * 60)));
            if all.len() == TIMES {
                return all;
            }
        }
    }
    all
}

/// An answer that offers these times. What it says is found again as an offer once it is sent (`holds`).
pub fn offer(name: &str, times: &[(u32, u32)], now: u32) -> String {
    let said = |time: u32| format!("{} at {}", when::on_which_day(time, now), when::at(time));
    let hello = if name.trim().is_empty() { "Hello".into() } else { format!("Hi {}", name.trim()) };
    match times {
        [] => String::new(),
        [(one, _)] => format!("{hello},\n\nwould {} suit you?", said(*one)),
        all => format!("{hello},\n\nI could do any of these times:\n{}\n\nWhich one suits you best?", all.iter().map(|(from, _)| format!("- {}", said(*from))).collect::<Vec<_>>().join("\n")),
    }
}

#[cfg(test)]
mod tests {
    use agenda::clock;

    use super::*;

    fn at(text: &str) -> u32 {
        clock::read(text).unwrap()
    }

    fn job(by: &str, since: &str, minutes: u32) -> Job {
        Job { by: if by.is_empty() { 0 } else { at(by) }, since: at(since), minutes, is_known: true }
    }

    const NOW: &str = "2026-12-28T13:42";

    #[test]
    fn says_how_soon_an_answer_is_wanted() {
        let now = at(NOW);
        let pace = |by: &str, since: &str, is_known: bool| Job { is_known, ..job(by, since, 5) }.pace(now);
        assert_eq!([pace("2026-12-28T18:00", NOW, true), pace("2026-12-20", NOW, true), pace("", "2026-12-19", true)], [Pace::Today; 3], "due, overdue, and somebody who has waited long");
        assert_eq!([pace("2026-12-30", NOW, true), pace("", "2026-12-24", true), pace("", "2026-12-27", false)], [Pace::Week; 3]);
        assert_eq!([pace("2027-01-08", NOW, true), pace("", "2026-12-19", false)], [Pace::Later; 2], "what nobody has read and is old may be over");
    }

    #[test]
    fn lays_the_answers_between_the_meetings() {
        let (now, ends) = (at(NOW), at("2026-12-28T17:30"));
        let meetings = [(at("2026-12-28T15:30"), at("2026-12-28T16:00")), (at("2026-12-28T14:00"), at("2026-12-28T14:45")), (at("2026-12-28T09:00"), at("2026-12-28T10:00"))];
        let jobs = [job("", "2026-12-24", 20), job("2026-12-28T18:00", NOW, 15), job("2026-12-28T17:00", NOW, 2), job("2027-02-01", NOW, 1), job("", "2026-12-23", 60)];
        let (steps, rest) = day(&jobs, &meetings, now, ends);
        assert_eq!(steps, [
            Step::Free { from: now, till: at("2026-12-28T14:00"), jobs: vec![2, 1], is_last: false },
            Step::Busy(1),
            Step::Free { from: at("2026-12-28T14:45"), till: at("2026-12-28T15:30"), jobs: vec![0], is_last: false },
            Step::Busy(0),
            Step::Free { from: at("2026-12-28T16:00"), till: ends, jobs: vec![4], is_last: true },
        ]);
        assert_eq!(rest, [3]);
    }

    #[test]
    fn a_full_day_still_has_what_is_due() {
        let (now, ends) = (at(NOW), at("2026-12-28T17:30"));
        let (due, other) = (job("2026-12-28T18:00", NOW, 200), job("", "2026-12-26", 5));
        let all = [(at("2026-12-28T13:00"), at("2026-12-28T17:30"))];
        assert_eq!(day(&[due, other], &all, now, ends), (vec![Step::Busy(0), Step::Free { from: ends, till: ends, jobs: vec![0], is_last: false }], vec![1]));
        // In the evening there is no end that anybody knows.
        let late = at("2026-12-28T21:00");
        assert_eq!(day(&[due, other], &[], late, ends), (vec![Step::Free { from: late, till: late, jobs: vec![0], is_last: false }], vec![1]));
        assert_eq!(day(&[], &[], now, ends), (vec![], vec![]));
        // Two hours are not enough for what is due, and it stands there all the same.
        let (steps, rest) = day(&[Job { minutes: 240, ..due }], &[], now, ends);
        assert!(matches!(&steps[..], [Step::Free { jobs, is_last: true, .. }] if *jobs == [0]) && rest.is_empty());
    }

    #[test]
    fn every_answer_has_one_place() {
        let (now, ends) = (at(NOW), at("2026-12-28T17:30"));
        let jobs: Vec<Job> = (0..60).map(|n| Job { minutes: 1 + n % 17 * 5, is_known: n % 3 > 0, ..job(if n % 4 == 0 { "2026-12-28T18:00" } else { "" }, "2026-12-26", 1) }).collect();
        let (steps, rest) = day(&jobs, &[(at("2026-12-28T14:00"), at("2026-12-28T15:00"))], now, ends);
        let mut all: Vec<usize> = steps.iter().flat_map(|step| if let Step::Free { jobs, .. } = step { jobs.clone() } else { vec![] }).chain(rest).collect();
        all.sort_unstable();
        assert_eq!(all, (0..60).collect::<Vec<_>>());
    }

    #[test]
    fn offers_times_that_are_free() {
        let busy = vec![(at("2026-12-29T09:00"), at("2026-12-29T10:15")), (at("2026-12-29T13:00"), at("2026-12-29T18:00"))];
        let calendar = Calendar { busy, starts: 9 * 60, ends: 17 * 60 + 30, hidden: vec![] };
        let now = at(NOW);
        let all = times(&calendar, 30, now);
        assert_eq!(all.iter().map(|one| clock::written(one.0)).collect::<Vec<_>>(), ["2026-12-29T10:30", "2026-12-30T09:00", "2026-12-30T13:00", "2026-12-31T09:00", "2026-12-31T13:00", "2027-01-01T09:00"]);
        assert!(all.iter().all(|(from, till)| till - from == 1_800 && !calendar.busy.iter().any(|(start, end)| start < till && end > from)));
        // Once it is sent, the same times are held in the calendar.
        let found = agenda::offer::offered(&offer("Sam", &all[..3], now), now);
        assert_eq!(found.iter().map(|one| one.0).collect::<Vec<_>>(), all[..3].iter().map(|one| one.0).collect::<Vec<_>>());
        assert!(offer("", &all[..1], now).starts_with("Hello,") && offer("Sam", &[], now).is_empty());
    }
}
