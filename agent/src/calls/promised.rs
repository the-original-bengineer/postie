//! What the person has said in a call that they will do. The summary of the call has it, with their name on it, and stays the one place where it is noted that it is done or waits. `promises` puts it beside
//! what they have promised in mails. This has what both need for that: which promise is which, on what day it is due, and whether a mail that they sent since has kept it.
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

use serde::Deserialize;

use super::recap::Recap;
use super::{Summary, Task, folder};

/// Words that say nothing about what is promised.
const SMALL: [&str; 69] = [
    "i", "ll", "will", "we", "you", "he", "she", "they", "them", "him", "her", "us", "me", "my", "our", "your", "their", "his", "its", "it", "the", "a", "an", "this", "that", "these", "those", "to", "of", "by", "on", "for", "with", "and",
    "or", "in", "at", "over", "from", "about", "also", "then", "just", "gladly", "new", "latest", "updated", "again", "soon", "once", "as", "up", "out", "before", "after", "until", "end", "next", "today", "tomorrow", "tonight", "morning",
    "afternoon", "evening", "week", "weekend", "day", "be", "is",
];
pub(super) const DAYS: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
/// What somebody does with a thing that can go along with a mail. All of these are the same promise.
const HANDS: [&str; 18] = ["send", "share", "forward", "email", "mail", "give", "get", "upload", "deliver", "submit", "return", "post", "circulate", "pass", "resend", "sending", "sends", "shares"];
pub(super) const HAND: &str = "send";

/// What `promises` needs of a call. The words of an hour are not read for it.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Said {
    pub id: u32,
    pub started: u32,
    pub end: u32,
    pub guests: Vec<(String, String)>,
    pub client: String,
    pub mail: Option<(u32, u32)>,
    pub summary: Summary,
    pub recap: Recap,
}

impl Said {
    pub fn start(&self) -> u32 {
        if self.started == 0 { self.id } else { self.started }
    }

    pub fn has(&self, address: &str) -> bool {
        self.guests.iter().any(|guest| !guest.1.is_empty() && guest.1.eq_ignore_ascii_case(address))
    }

    /// Whether somebody of this call was in the other one too, or both are with the same client.
    pub fn is_with(&self, other: &Self) -> bool {
        self.id == other.id || !self.client.is_empty() && self.client == other.client || self.guests.iter().any(|guest| other.has(&guest.1))
    }
}

/// The calls that were read already, and how their files were then.
#[derive(Default)]
pub struct Known(HashMap<u32, (SystemTime, u64, Arc<Said>)>);

impl Known {
    /// The calls since this moment, the oldest first. Only a file that is another one now is read again.
    pub fn since(&mut self, dir: &Path, since: u32) -> Vec<Arc<Said>> {
        let names = std::fs::read_dir(super::all_of(dir)).into_iter().flatten().flatten().filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok());
        let mut ids: Vec<u32> = names.filter(|id| *id >= since).collect();
        ids.sort_unstable();
        self.0.retain(|id, _| ids.binary_search(id).is_ok());
        let mut calls: Vec<_> = ids.into_iter().filter_map(|id| {
            let file = folder(dir, id).join("call.json");
            let about = std::fs::metadata(&file).ok()?;
            let (time, long) = (about.modified().ok()?, about.len());
            if let Some((_, _, said)) = self.0.get(&id).filter(|known| (known.0, known.1) == (time, long)) {
                return Some(said.clone());
            }
            let said: Arc<Said> = Arc::new(serde_json::from_slice::<Said>(&std::fs::read(&file).ok()?).ok().filter(|said| said.id == id)?);
            self.0.insert(id, (time, long, said.clone()));
            Some(said)
        }).filter(|call| call.start() >= since).collect();
        calls.sort_by_key(|call| (call.start(), call.id));
        calls
    }
}

/// A promise as it stands alone, without the "You" that it goes on after in the summary.
pub fn words(task: &Task) -> String {
    let mut letters = task.words.trim().trim_end_matches('.').chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// The midnight of the day until which somebody has promised something in a call on this day. Whoever wrote the summary may have said which one it is, and otherwise the words do.
pub fn day(task: &Task, date: u32) -> Option<u32> {
    task.due.or_else(|| [&task.by, &task.words].into_iter().filter(|text| !text.is_empty()).find_map(|text| agenda::said::read(text, date, true).day.or_else(|| crate::promises::loosely(&text.to_lowercase(), date))))
}

/// What is left of some words when it only counts what they are about.
pub fn gist(text: &str) -> BTreeSet<String> {
    let text = text.to_lowercase().replace('\u{2019}', "'");
    let words = text.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty() && !SMALL.contains(word) && !DAYS.contains(word));
    words.map(|word| if HANDS.contains(&word) { HAND.into() } else { word.strip_suffix('s').filter(|one| one.chars().count() > 2 && !one.ends_with('s')).unwrap_or(word).to_string() }).collect()
}

/// Whether two promises are the same one, in other words.
pub fn is_same(one: &str, other: &str) -> bool {
    if one.trim().eq_ignore_ascii_case(other.trim()) {
        return true;
    }
    let (one, other) = (gist(one), gist(other));
    let shared = one.intersection(&other).count();
    shared >= 2 && 4 * shared >= 3 * one.len().min(other.len()) && 2 * shared >= one.len().max(other.len())
}

/// Whether a mail with these words in it, its subject and the names of its files, can be what was promised. Only what can go along with a mail is kept by one.
pub fn is_in(promise: &str, mail: &BTreeSet<String>) -> bool {
    let mut about = gist(promise);
    let is_sent = about.remove(HAND);
    is_sent && !about.is_empty() && 4 * about.intersection(mail).count() >= 3 * about.len()
}

impl Task {
    /// The person has done it, or takes that back.
    pub fn tick(&mut self, is_done: bool, now: u32) {
        (self.is_done, self.kept) = (is_done, if is_done { now } else { 0 });
    }
}

impl Summary {
    /// Keeps what the person has ticked off and put off in an older summary of the same call, and the mails for what they promised.
    pub fn keep_ticks(&mut self, old: &Self) {
        for task in &mut self.tasks {
            if let Some(old) = old.tasks.iter().find(|old| old.is_mine == task.is_mine && (task.is_mine || old.who == task.who) && is_same(&old.words, &task.words)) {
                (task.is_done, task.kept, task.waits) = (old.is_done, old.kept, old.waits);
                task.letter.clone_from(&old.letter);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use engine::when;

    use super::*;
    use crate::calls::{self, Call};
    use crate::clock;

    #[test]
    fn knows_a_promise_in_other_words() {
        for (one, other) in [
            ("send the last page", "I'll send you the last page of the catalog by tomorrow"), ("Send the prices.", "I will share the new prices on Friday"), ("call Tomas about the boxes", "I'll call Tomas about the boxes"), ("Do it", "do it"),
            ("send both paper samples", "I\u{2019}ll get you both paper samples this week"),
        ] {
            assert!(is_same(one, other) && is_same(other, one), "{one} / {other}");
        }
        for (one, other) in [
            ("send the last page", "send the price list"), ("send the prices", "I'll send it"), ("call Tomas", "call Laura"), ("send the plan of the kitchen", "I'll send you the plan of the garden and the list of plants"), ("send it", "I'll send them"),
        ] {
            assert!(!is_same(one, other) && !is_same(other, one), "{one} / {other}");
        }
    }

    #[test]
    fn a_mail_keeps_only_what_can_go_with_it() {
        let mail = gist("Re: Winter menu\nHi Laura, here is the last page.\nwinter-catalog-last-page.pdf");
        assert!(is_in("send the last page", &mail) && is_in("Send Laura the last page of the catalog", &mail));
        assert!(!is_in("send the price list", &mail) && !is_in("print the last page", &mail) && !is_in("send it", &mail));
    }

    #[test]
    fn knows_until_when() {
        // A Monday.
        let date = clock::read("2026-12-28T10:00").unwrap();
        let midnight = |text: &str| clock::read(text).map(|time| when::midnight(time, 0));
        let task = |by: &str, words: &str, due: Option<u32>| day(&Task { by: by.into(), words: words.into(), due, ..Task::default() }, date);
        assert_eq!(task("Friday", "send the last page", None), midnight("2027-01-01"));
        assert_eq!(task("by the end of the week", "send the last page", None), midnight("2027-01-01"));
        assert_eq!(task("", "send the last page tomorrow", None), midnight("2026-12-29"));
        assert_eq!(task("Friday", "send the last page", midnight("2027-01-08")), midnight("2027-01-08"), "whoever has read the call knows better");
        assert_eq!((task("", "send the last page", None), task("when Tom is back", "send it", None)), (None, None));
    }

    #[test]
    fn a_new_summary_keeps_what_is_done() {
        let task = |who: &str, words: &str| Task { who: who.into(), words: words.into(), is_mine: who == "You", ..Task::default() };
        let mut old = Summary { tasks: vec![task("You", "send the last page"), task("Laura", "send the logo"), task("You", "ask Tomas about the boxes")], ..Summary::default() };
        old.tasks[0].tick(true, 500);
        old.tasks[1].tick(true, 600);
        old.tasks[2].waits = 900;
        let mut new = Summary { tasks: vec![task("You", "ask Tomas about the boxes"), task("You", "send Laura the last page"), task("Tomas", "send the logo")], ..Summary::default() };
        new.keep_ticks(&old);
        assert_eq!(new.tasks.iter().map(|one| (one.is_done, one.kept, one.waits)).collect::<Vec<_>>(), [(false, 0, 900), (true, 500, 0), (false, 0, 0)]);
        new.tasks[1].tick(false, 700);
        assert!(!new.tasks[1].is_done && new.tasks[1].kept == 0);
    }

    #[test]
    fn reads_a_call_again_only_when_it_has_changed() {
        let dir = std::env::temp_dir().join(format!("agent-promised-{}", std::process::id()));
        let task = Task { words: "send the last page.".into(), is_mine: true, ..Task::default() };
        for id in [100, 200, 300] {
            calls::create(&dir, Call { id, end: id + 50, summary: Summary { tasks: vec![task.clone()], ..Summary::default() }, ..Call::default() }).unwrap();
        }
        let mut known = Known::default();
        let first = known.since(&dir, 200);
        assert_eq!((first.iter().map(|one| one.id).collect::<Vec<_>>(), words(&first[0].summary.tasks[0])), (vec![200, 300], "Send the last page".to_string()));
        calls::change(&dir, 300, |call| call.summary.tasks[0].tick(true, 400)).unwrap();
        calls::remove(&dir, 200).unwrap();
        let second = known.since(&dir, 0);
        assert_eq!(second.iter().map(|one| (one.id, one.summary.tasks[0].is_done)).collect::<Vec<_>>(), [(100, false), (300, true)]);
        assert!(Arc::ptr_eq(&second[1], &known.since(&dir, 0)[1]));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
