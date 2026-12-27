//! How much the person has sent in some days, and how soon they answered. The index knows who wrote when, so nothing has to be read for this.
use crate::index::{DRAFT, GONE, Index, LIST, SENT, SPAM, TRASH};

const OUT: u16 = GONE | TRASH | SPAM | DRAFT;
/// Fewer answers than these say nothing about anybody.
const LEAST: usize = 3;
/// What was answered after so long was found again, and not answered late.
const FOUND: u32 = 21 * 86_400;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pace {
    pub sent: usize,
    /// How long an answer took, in seconds: half of them were faster. Nothing where there were too few.
    pub answered: Option<u32>,
}

/// From one moment until before another one.
pub fn of(index: &Index, from: u32, till: u32) -> Pace {
    let (mut sent, mut took) = (0, vec![]);
    for mail in 0..index.len() as u32 {
        let date = index.date(mail);
        if index.flags(mail) & (SENT | OUT) != SENT || !(from..till).contains(&date) {
            continue;
        }
        sent += 1;
        // Only the first word after somebody else's is an answer.
        let before = index.conversation(mail).into_iter().filter(|one| *one != mail && index.flags(*one) & OUT == 0 && index.date(*one) <= date).max_by_key(|one| (index.date(*one), *one));
        if let Some(before) = before.filter(|one| index.flags(*one) & (SENT | LIST) == 0) {
            took.push(date - index.date(before));
        }
    }
    took.retain(|long| *long <= FOUND);
    took.sort_unstable();
    Pace { sent, answered: (took.len() >= LEAST).then(|| took[took.len() / 2]) }
}

/// "20 minutes", "3 hours" or "2 days".
pub fn long(seconds: u32) -> String {
    let count = |n: u32, one: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") };
    match seconds {
        0..3_000 => format!("{} minutes", (seconds / 300 * 5).max(5)),
        3_000..129_600 => count((seconds + 1_800) / 3_600, "hour"),
        _ => count((seconds + 43_200) / 86_400, "day"),
    }
}

/// How soon the person answered, beside the time before. Nothing where nobody can say.
pub fn told(now: Pace, before: Pace) -> Option<String> {
    let (new, old) = (now.answered?, before.answered);
    let words = format!("You usually answered within {}", long(new));
    Some(match old {
        Some(old) if long(old) == long(new) => format!("{words}, as in the week before."),
        Some(old) if new < old => format!("{words}. The week before it was {}.", long(old)),
        Some(old) => format!("{words}, and the week before within {}.", long(old)),
        None => format!("{words}."),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::index::{INBOX, Mail};

    #[test]
    fn counts_what_was_answered() {
        let mut index = Index::default();
        let mut add = |thread: u64, date: u32, flags: u16| { index.put(&Mail { id: index.len() as u32, account: 0, thread, date, flags, labels: vec![] }); };
        for (thread, took) in [(1, 600), (2, 3_600), (3, 7_200)] {
            add(thread, 100_000, INBOX);
            add(thread, 100_000 + took, SENT);
            // One more word of the person is no answer.
            add(thread, 150_000, SENT);
        }
        // Neither is one to a list, a new conversation, a draft, or what was found again after a month.
        add(4, 100_000, INBOX | LIST);
        add(4, 100_010, SENT);
        add(5, 120_000, SENT);
        add(6, 100_000, INBOX);
        add(6, 100_005, SENT | DRAFT);
        let pace = of(&index, 90_000, 200_000);
        assert_eq!(pace, Pace { sent: 8, answered: Some(3_600) });
        assert_eq!(of(&index, 0, 90_000), Pace::default());
        assert_eq!(of(&index, 100_000, 100_700), Pace { sent: 2, answered: None }, "one answer says nothing");
    }

    #[test]
    fn says_how_long_that_is() {
        assert_eq!([10, 1_300, 3_500, 9_000, 100_000, 200_000].map(long), ["5 minutes", "20 minutes", "1 hour", "3 hours", "28 hours", "2 days"]);
        let pace = |answered| Pace { sent: 9, answered };
        assert_eq!(told(pace(Some(7_200)), pace(Some(18_000))).unwrap(), "You usually answered within 2 hours. The week before it was 5 hours.");
        assert_eq!(told(pace(Some(18_000)), pace(Some(7_200))).unwrap(), "You usually answered within 5 hours, and the week before within 2 hours.");
        assert_eq!(told(pace(Some(7_200)), pace(Some(7_300))).unwrap(), "You usually answered within 2 hours, as in the week before.");
        assert_eq!((told(pace(Some(7_200)), pace(None)).unwrap(), told(pace(None), pace(Some(1)))), ("You usually answered within 2 hours.".into(), None));
    }
}
