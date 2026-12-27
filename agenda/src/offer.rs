//! Times that somebody offers in a mail, such as "Would Tuesday at 10:00, Wednesday at 14:00 or Thursday at 9:30 suit you?", and which of them the answer takes. In doubt there is none: a
//! calendar full of times that nobody has offered would be worse than one time that is not held.
use engine::when;

use crate::book::Book;
use crate::{Event, day, said};

/// One time alone is a plan and no offer, and more than these are the opening hours of a shop.
const LEAST: usize = 2;
const MOST: usize = 8;
/// So long a meeting takes when nobody says so, in minutes.
const USUAL: u32 = 60;
/// Nobody holds a time that is further away.
const AHEAD: u32 = 90 * 86_400;
/// Words with which somebody lets others choose.
const OFFERS: [&str; 28] = [
    "suit", "work for you", "works for you", "work on your side", "either", "any of these", "any of the following", "how about", "what about", "could do", "can do", "available", "i'm free", "i am free", "we're free", "options", "times",
    "slots", "prefer", "which one", "pick", "choose", "let me know", "would you", "passt", "possible", "convenient", "best for you",
];
/// And with which they turn one down.
const NOT: [&str; 12] = ["n't", "not ", "cannot", "unfortunately", "can not", "no longer", "except", "already booked", "busy", "too early", "too late", "conflict"];

/// What a part of a sentence says about a time.
#[derive(Clone, Debug, PartialEq)]
struct Part {
    day: Option<u32>,
    from: Option<u32>,
    long: Option<u32>,
    /// The day is the one of a part before.
    is_carried: bool,
    is_not: bool,
}

/// "between 2 and 4" is "2-4", so that no word in it parts it.
fn joined(line: &str) -> String {
    let words: Vec<&str> = line.split_whitespace().collect();
    let (mut out, mut at) = (vec![], 0);
    while at < words.len() {
        match words[at..] {
            [between, a, and, b, ..] if between.eq_ignore_ascii_case("between") && matches!(and, "and" | "&") && b.starts_with(|c: char| c.is_ascii_digit()) => {
                out.push(format!("{a}-{b}"));
                at += 4;
            }
            [word, ..] => {
                out.push(word.to_string());
                at += 1;
            }
            [] => break,
        }
    }
    out.join(" ")
}

/// Every part that names a day or a time, in its order.
fn parts(text: &str, now: u32) -> Vec<Part> {
    let mut all = vec![];
    let mut last = None;
    for line in text.lines().map(|line| line.trim().trim_start_matches(['-', '*', '\u{2022}', '\u{2013}', '>']).trim()).filter(|line| !line.is_empty()) {
        let line = joined(&line.replace('\u{2019}', "'"));
        let low = line.to_lowercase();
        if low.len() != line.len() {
            continue;
        }
        // Cuts at the end of a sentence, at a comma and at the words between two offers.
        let mut cuts = vec![0];
        for (at, letter) in low.char_indices() {
            let next = low[at + letter.len_utf8()..].starts_with(char::is_whitespace);
            let half = matches!(letter, '.') && (low[..at].ends_with("a.m") || low[..at].ends_with("p.m"));
            if (matches!(letter, '.' | '!' | '?' | ';' | ',' | ':') && next && !half) || letter == '/' && low[..at].ends_with(' ') {
                cuts.push(at + letter.len_utf8());
            }
        }
        for between in [" or ", " and ", " but ", " then "] {
            cuts.extend(low.match_indices(between).map(|(at, _)| at + 1));
        }
        cuts.push(line.len());
        cuts.sort_unstable();
        cuts.dedup();
        let mut is_not = false;
        for two in cuts.windows(2) {
            let (piece, small) = (&line[two[0]..two[1]], &low[two[0]..two[1]]);
            let words = piece.trim().trim_start_matches(|c: char| !c.is_alphanumeric());
            let words = ["or ", "and ", "but ", "then "].iter().fold(words, |words, one| if words.to_lowercase().starts_with(one) { &words[one.len()..] } else { words });
            let read = said::read(words.trim_end_matches(['.', '!', '?', ';', ',', ':']), now, true);
            is_not = NOT.iter().any(|not| small.contains(not)) || is_not && !small.starts_with("but");
            if read.day.is_some() || read.from.is_some() {
                let is_carried = read.day.is_none();
                last = read.day.or(last);
                all.push(Part { day: last.filter(|_| read.day.is_some() || read.from.is_some()), from: read.from, long: read.long, is_carried, is_not });
            }
            if small.trim_end().ends_with(['.', '!', '?', ';']) {
                is_not = false;
            }
        }
    }
    all
}

/// How long the meeting takes by these words, in minutes.
fn lasts(low: &str) -> Option<u32> {
    if low.contains("half an hour") || low.contains("half hour") {
        return Some(30);
    }
    let words: Vec<&str> = low.split(|c: char| c.is_whitespace() || matches!(c, '-' | ',' | '.')).filter(|word| !word.is_empty()).collect();
    for two in words.windows(2) {
        let count = match two[0] { "an" | "one" | "a" => Some(1), "two" => Some(2), "three" => Some(3), other => other.parse::<u32>().ok() };
        match (count, two[1]) {
            (Some(count), "minutes" | "minute" | "mins" | "min") if (10..=480).contains(&count) => return Some(count),
            (Some(count), "hours" | "hour") if (1..=8).contains(&count) => return Some(count * 60),
            _ => {}
        }
    }
    // "45min" and "2h" are one word.
    words.iter().find_map(|word| word.strip_suffix("min").or(word.strip_suffix("mins")).and_then(|n| n.parse().ok()).filter(|n| (10..=480).contains(n)))
}

/// Every time that a text written at `now` names and does not turn down, with its end, the first one first.
fn named(text: &str, now: u32) -> Vec<(u32, u32)> {
    let low = text.to_lowercase().replace('\u{2019}', "'");
    let usual = lasts(&low).unwrap_or(USUAL);
    let mut all: Vec<(u32, u32)> = parts(text, now).into_iter().filter(|part| !part.is_not).filter_map(|part| {
        let start = when::by_clock(part.day?, part.from?);
        Some((start, start + part.long.unwrap_or(usual) * 60))
    }).filter(|(start, _)| *start > now && *start < now + AHEAD).collect();
    all.sort_unstable();
    all.dedup_by_key(|one| one.0);
    // One ends at the latest when the next one begins.
    for n in 1..all.len() {
        all[n - 1].1 = all[n - 1].1.min(all[n].0);
    }
    all
}

fn offers(low: &str) -> bool {
    low.contains('?') || OFFERS.iter().any(|offer| low.contains(offer))
}

/// The times that are offered in a text written at `now`, each with its end, the first one first. Empty where it is no offer.
pub fn offered(text: &str, now: u32) -> Vec<(u32, u32)> {
    if !offers(&text.to_lowercase().replace('\u{2019}', "'")) {
        return vec![];
    }
    let all = named(text, now);
    if (LEAST..=MOST).contains(&all.len()) { all } else { vec![] }
}

/// The times in a text to these people at which the person is taken already, each with what stands there. A meeting with one of them is what they write about, and so is a time that is held for them. `to` has
/// the name and the address of each.
pub fn clashes<'a>(text: &str, now: u32, book: &'a Book, to: &[(String, String)]) -> Vec<(u32, &'a Event)> {
    let (low, mut times) = (text.to_lowercase().replace('\u{2019}', "'"), offered(text, now));
    let is_single = times.is_empty();
    if is_single {
        // One time alone counts where the very sentence with it asks about it.
        times = sentences(text).into_iter().filter(|one| offers(&one.to_lowercase().replace('\u{2019}', "'"))).flat_map(|one| named(one, now)).take(MOST).collect();
    }
    let firsts: Vec<String> = to.iter().map(|(name, address)| day::first(if name.is_empty() { address.split('@').next().unwrap_or_default() } else { name }).to_lowercase()).filter(|name| !name.is_empty()).collect();
    let is_theirs = |event: &Event| {
        let title = event.title.to_lowercase();
        event.others().any(|guest| to.iter().any(|(_, address)| guest.address.eq_ignore_ascii_case(address))) || title.split(|c: char| !c.is_alphanumeric()).any(|word| firsts.iter().any(|name| name == word))
            // What the sentence is about stands in the calendar already, as it should.
            || is_single && title.split(|c: char| !c.is_alphanumeric()).any(|word| word.chars().count() > 3 && low.contains(word))
    };
    times.into_iter().filter_map(|(from, till)| Some((from, book.taken(from, till).find(|event| !is_theirs(event))?))).collect()
}

fn sentences(text: &str) -> Vec<&str> {
    let mut all = vec![];
    for line in text.lines() {
        let mut from = 0;
        for (at, letter) in line.char_indices().filter(|(_, letter)| matches!(letter, '.' | '!' | '?')) {
            let end = at + letter.len_utf8();
            let half = line[..at].ends_with("a.m") || line[..at].ends_with("p.m");
            if (end == line.len() || line[end..].starts_with(char::is_whitespace)) && !half {
                all.push(&line[from..end]);
                from = end;
            }
        }
        all.push(&line[from..]);
    }
    all
}

/// Which of the offered times an answer written at `now` takes, if it surely takes one.
pub fn picked(text: &str, offered: &[(u32, u32)], now: u32) -> Option<usize> {
    let low = text.to_lowercase().replace('\u{2019}', "'");
    let mut found: Vec<usize> = vec![];
    let mut out: Vec<usize> = vec![];
    for part in parts(text, now) {
        let fits: Vec<usize> = offered.iter().enumerate().filter(|(_, (start, _))| {
            let day = part.day.filter(|_| !part.is_carried).is_none_or(|day| when::midnight(*start, 0) == day);
            day && part.from.is_none_or(|from| when::minute(*start) == from)
        }).map(|one| one.0).collect();
        match (&*fits, part.is_not) {
            (all, true) => out.extend(all),
            ([one], false) => found.push(*one),
            _ => {}
        }
    }
    if found.is_empty() {
        for (n, words) in [(0, ["the first one", "the first option", "first slot", "option 1"]), (1, ["the second one", "the second option", "second slot", "option 2"]), (2, ["the third one", "the third option", "third slot", "option 3"]), (offered.len().wrapping_sub(1), ["the last one", "the last option", "last slot", "the latest one"])] {
            if n < offered.len() && words.iter().any(|word| low.contains(word)) {
                found.push(n);
            }
        }
    }
    found.retain(|one| !out.contains(one));
    found.sort_unstable();
    found.dedup();
    match (&*found, out.is_empty()) {
        ([one], _) => Some(*one),
        // Everything but one was turned down.
        ([], false) => {
            let left: Vec<usize> = (0..offered.len()).filter(|n| !out.contains(n)).collect();
            let agrees = ["works", "is fine", "is good", "suits", "is great", "perfect"].iter().any(|word| low.contains(word));
            if let ([one], true) = (&*left, agrees) { Some(*one) } else { None }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Answer, Calendar, Guest, clock};

    fn at(text: &str) -> u32 {
        clock::read(text).unwrap()
    }

    /// A Monday.
    fn now() -> u32 {
        at("2026-12-28T10:00")
    }

    fn times(text: &str) -> Vec<(u32, u32)> {
        offered(text, now())
    }

    #[test]
    fn finds_the_times_of_an_offer() {
        let three = [(at("2026-12-29T10:00"), at("2026-12-29T11:00")), (at("2026-12-30T14:00"), at("2026-12-30T15:00")), (at("2026-12-31T09:30"), at("2026-12-31T10:30"))];
        for text in [
            "Hello Bram,\nwould Tuesday at 10:00, Wednesday at 14:00 or Thursday at 9:30 suit you for the tasting? An hour is enough.",
            "Here are some times:\n- Tuesday 10am\n- Wednesday 2pm\n- Thursday 9:30am\nLet me know what works.",
            "How about Tuesday 29 December at 10:00 / Wednesday, 30 December at 14:00 / Thursday, 31 December at 9:30?",
        ] {
            assert_eq!(times(text), three, "{text}");
        }
        assert_eq!(times("I'm free on Tuesday at 10:00 or 14:00 for 30 minutes."), [(at("2026-12-29T10:00"), at("2026-12-29T10:30")), (at("2026-12-29T14:00"), at("2026-12-29T14:30"))]);
        assert_eq!(times("Could do tomorrow between 2 and 4pm, or Friday 9-10am. Which one do you prefer?"), [(at("2026-12-29T14:00"), at("2026-12-29T16:00")), (at("2027-01-01T09:00"), at("2027-01-01T10:00"))]);
        assert_eq!(times("Would Tuesday at 10:00 or 10:30 suit you?"), [(at("2026-12-29T10:00"), at("2026-12-29T10:30")), (at("2026-12-29T10:30"), at("2026-12-29T11:30"))]);
    }

    #[test]
    fn leaves_everything_else_alone() {
        for text in [
            "See you on Tuesday at 10:00.", "Would Tuesday at 10:00 suit you?", "The shop is open on Tuesday from 10:00 and closes at 18:00.", "Which size do you want, 10 or 14?", "Could you send 10 or 14 of them on Tuesday?",
            "I can't do Tuesday at 10:00 or Wednesday at 14:00. Can you?", "", "Is Tuesday or Wednesday better?",
        ] {
            assert_eq!(times(text), [], "{text}");
        }
    }

    #[test]
    fn says_when_an_offered_time_is_taken() {
        let calendar = Calendar { account: "ben@x.example".into(), id: "ben@x.example".into(), may_write: true, is_main: true, ..Calendar::default() };
        let event = |title: &str, start: &str, guest: &str| Event {
            account: "ben@x.example".into(), calendar: "ben@x.example".into(), id: title.into(), title: title.into(), start: at(start), end: at(start) + 3_600, said: Answer::Yes,
            guests: (!guest.is_empty()).then(|| Guest { address: guest.into(), ..Guest::default() }).into_iter().collect(), ..Event::default()
        };
        let mut book = Book { calendars: vec![calendar.clone()], from: 0, till: u32::MAX, ..Book::default() };
        book.fill(&calendar, vec![
            event("Weekly numbers", "2026-12-29T10:30", "cleo@x.example"), event("Tasting", "2026-12-30T14:00", "bram@y.example"), event("Hold for Bram: Times", "2026-12-31T09:30", ""), event("Workshop with the team", "2027-01-01T10:00", "cleo@x.example"),
        ]);
        let clash = |text: &str, to: &str, address: &str| clashes(text, now(), &book, &[(to.into(), address.into())]).into_iter().map(|(from, event)| (from, event.title.clone())).collect::<Vec<_>>();
        let three = "Would Tuesday at 10:00, Wednesday at 14:00 or Thursday at 9:30 suit you?";
        // What stands there with him, or is held for him, is what this is about.
        assert_eq!(clash(three, "Bram de Wit", "bram@y.example"), [(at("2026-12-29T10:00"), "Weekly numbers".to_string())]);
        assert_eq!(clash(three, "Ana", "ana@z.example").len(), 3);
        // One time alone counts where somebody is asked about it.
        assert_eq!(clash("Thanks for the plan. Could you do Tuesday at 10:00?", "Bram", "bram@y.example").len(), 1);
        for text in ["See you on Tuesday at 10:00.", "Could you bring the boxes to the workshop on Friday at 10:00?", "I can't do Tuesday at 10:00. Can you?", "Could you do Tuesday at 15:00?", ""] {
            assert_eq!(clash(text, "Bram", "bram@y.example"), [], "{text}");
        }
    }

    #[test]
    fn hears_which_one_is_taken() {
        let three = times("Would Tuesday at 10:00, Wednesday at 14:00 or Thursday at 9:30 suit you?");
        let answered = at("2026-12-28T16:00");
        for (text, want) in [
            ("Wednesday works for me!", Some(1)), ("Let's do Thursday at 9:30.", Some(2)), ("10:00 is perfect.", Some(0)), ("Tuesday doesn't work, but Wednesday is fine.", Some(1)), ("The last one, please.", Some(2)), ("I'll take the second option.", Some(1)),
            ("I can't do Tuesday or Wednesday. The other one works.", Some(2)),
            ("All of them work.", None), ("Tuesday or Wednesday, as you like.", None), ("None of these, sorry. Friday at 11:00?", None), ("Thanks, I'll come back to you.", None), ("Can we make it Wednesday at 16:00?", None), ("", None),
        ] {
            assert_eq!(picked(text, &three, answered), want, "{text}");
        }
    }
}
