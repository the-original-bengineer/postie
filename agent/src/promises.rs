//! What the person has said that they will do: "I'll send you the last page by Friday." It is found in their own words of the last weeks by a rule, so it needs no agent. An agent that has
//! read a mail knows better, and then only what it says counts for that mail. A promise is kept when the person says so, or when they have sent what they promised in the same conversation.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use engine::index::{DRAFT, FILES, GONE, Index, SENT, SPAM, TRASH};
use engine::people::{addresses, groups};
use engine::store::{Head, Store};
use engine::when;
use serde_json::{Map, Value, json};

use crate::style;

type Result<T> = std::result::Result<T, String>;

/// Older promises are not looked for.
const LATELY: u32 = 30 * 86_400;
/// One without a day is brought up after so many days, and one that is late stays for so long.
const UNDATED: i32 = 2;
pub const LATE: u32 = 14 * 86_400;
const LONG: usize = 160;
/// So many mails are remembered.
const KEPT: usize = 1_000;
const OUT: u16 = GONE | TRASH | SPAM | DRAFT;

/// How somebody begins to promise something.
const BEGINS: [&str; 10] = ["i'll", "i will", "i'm going to", "i am going to", "we'll", "we will", "i can", "let me", "i promise to", "i shall"];
/// What may stand before the verb.
const BETWEEN: [&str; 14] = ["also", "then", "definitely", "just", "try", "to", "now", "go", "and", "make", "sure", "gladly", "happily", "personally"];
/// What somebody does for somebody else.
const DEEDS: [&str; 62] = [
    "send", "share", "forward", "bring", "prepare", "write", "draft", "finish", "fix", "check", "call", "ring", "book", "order", "update", "get", "give", "review", "sign", "pay", "return", "upload", "post", "deliver", "confirm",
    "reply", "respond", "organise", "organize", "arrange", "set", "put", "add", "change", "print", "email", "mail", "follow", "let", "come", "sort", "test", "deploy", "push", "build", "publish", "ask", "talk", "speak", "chase",
    "circulate", "submit", "complete", "have", "find", "make", "pull", "look", "schedule", "clean", "raise", "invite",
];
/// Verbs that say something without a day too. "I'll have a coffee" is no promise, and "I'll have it ready by Friday" is one.
const NEEDS_A_DAY: [&str; 11] = ["have", "come", "get", "let", "give", "put", "make", "look", "ask", "talk", "set"];
/// Words by which something was done.
const DONE: [&str; 12] = ["here is", "here are", "here's", "attached", "as promised", "is done", "all done", "have sent", "just sent", "i've sent", "is ready", "you will find"];

#[derive(Clone, Debug, PartialEq)]
pub struct Promise {
    pub mail: u32,
    pub date: u32,
    /// Which one of this mail it is.
    pub n: usize,
    /// In the words of the person, or of the agent that has read it.
    pub words: String,
    /// Name and address of whom it was made to.
    pub to: (String, String),
    /// The midnight of the day when it is due.
    pub due: u32,
    /// The mail names that day.
    pub is_dated: bool,
}

/// What stands in the file about a mail.
#[derive(Clone, Debug, Default, PartialEq)]
struct Note {
    date: u32,
    /// What an agent has found in it, if one has read it.
    found: Option<Vec<(String, Option<u32>)>>,
    /// These are kept, or the person does not want to hear of them: which one, when they said so, and its words.
    done: Vec<(usize, u32, String)>,
    /// These wait until another day.
    moved: Vec<(usize, u32)>,
}

/// By the mail.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Notes(HashMap<u32, Note>);

static WRITING: Mutex<()> = Mutex::new(());

fn file(dir: &Path) -> PathBuf {
    dir.join("promises.json")
}

pub fn notes(dir: &Path) -> Notes {
    let read = |one: &Value| -> Option<(u32, Note)> {
        let number = |value: &Value| value.as_u64().and_then(|n| u32::try_from(n).ok());
        let found = one["found"].as_array().map(|all| all.iter().filter_map(|one| Some((one["words"].as_str()?.to_string(), number(&one["due"])))).collect());
        let done = one["done"].as_array().into_iter().flatten().filter_map(|one| Some((one[0].as_u64()? as usize, number(&one[1])?, one[2].as_str()?.to_string()))).collect();
        let moved = one["moved"].as_array().into_iter().flatten().filter_map(|one| Some((one[0].as_u64()? as usize, number(&one[1])?))).collect();
        Some((number(&one["mail"])?, Note { date: number(&one["date"])?, found, done, moved }))
    };
    let all: Value = std::fs::read(file(dir)).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
    Notes(all.as_array().into_iter().flatten().filter_map(read).collect())
}

fn keep(dir: &Path, mut notes: Notes) -> std::io::Result<()> {
    if notes.0.len() > KEPT {
        let mut dates: Vec<u32> = notes.0.values().map(|note| note.date).collect();
        dates.sort_unstable();
        let first = dates[dates.len() - KEPT];
        notes.0.retain(|_, note| note.date >= first);
    }
    let all: Value = notes.0.iter().map(|(mail, note)| {
        let mut one = Map::from_iter([("mail".to_string(), json!(mail)), ("date".to_string(), json!(note.date)), ("done".to_string(), json!(note.done)), ("moved".to_string(), json!(note.moved))]);
        if let Some(found) = &note.found {
            one.insert("found".into(), found.iter().map(|(words, due)| json!({ "words": words, "due": due })).collect());
        }
        Value::Object(one)
    }).collect();
    let new = file(dir).with_extension("new");
    std::fs::write(&new, all.to_string())?;
    std::fs::rename(&new, file(dir))
}

fn change(dir: &Path, act: impl FnOnce(&mut Notes)) -> std::io::Result<Notes> {
    let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    let before = notes(dir);
    let mut now = before.clone();
    act(&mut now);
    keep(dir, now)?;
    Ok(before)
}

/// The note about a mail. After the mail was fetched anew its number belongs to another one.
fn about(notes: &mut Notes, mail: u32, date: u32) -> &mut Note {
    let note = notes.0.entry(mail).or_default();
    if note.date != date {
        *note = Note { date, ..Note::default() };
    }
    note
}

/// The person has done it, or wants to hear no more of it. Gives what was known before, for `restore`.
pub fn done(dir: &Path, one: &Promise, now: u32) -> std::io::Result<Notes> {
    change(dir, |notes| {
        let note = about(notes, one.mail, one.date);
        if !note.done.iter().any(|done| done.0 == one.n) {
            note.done.push((one.n, now, one.words.clone()));
        }
    })
}

/// What the person has kept since this moment, by their own word.
pub fn kept(dir: &Path, since: u32) -> Vec<String> {
    let mut all: Vec<(u32, String)> = notes(dir).0.into_values().flat_map(|note| note.done).filter(|done| done.1 >= since).map(|done| (done.1, done.2)).collect();
    all.sort();
    all.into_iter().map(|one| one.1).collect()
}

/// It comes back on this day.
pub fn put_off(dir: &Path, one: &Promise, day: u32) -> std::io::Result<Notes> {
    change(dir, |notes| {
        let note = about(notes, one.mail, one.date);
        note.moved.retain(|moved| moved.0 != one.n);
        note.moved.push((one.n, day));
    })
}

pub fn restore(dir: &Path, notes: &Notes) -> std::io::Result<()> {
    let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    keep(dir, notes.clone())
}

/// An agent has read these mails: the mail, its date, and each promise in it with its day.
pub fn found(dir: &Path, all: Vec<(u32, u32, Vec<(String, Option<u32>)>)>) -> std::io::Result<()> {
    change(dir, |notes| for (mail, date, found) in all {
        let note = about(notes, mail, date);
        // What was done counts the promises that it knew, which may be others now.
        if note.found.as_ref() != Some(&found) {
            (note.done, note.moved) = (vec![], vec![]);
        }
        note.found = Some(found.into_iter().map(|(words, due)| (words.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(LONG).collect(), due)).collect());
    }).map(|_| ())
}

/// The sentences of a text, and the parts of one that promises two things.
fn sentences(text: &str) -> Vec<String> {
    let text = text.replace('\u{2019}', "'");
    let mut all = vec![];
    for line in text.lines() {
        let mut from = 0;
        for (at, letter) in line.char_indices() {
            let next = line[at + letter.len_utf8()..].chars().next();
            // A full stop inside of a number or a name does not end anything.
            if matches!(letter, '.' | '!' | '?' | ';') && next.is_none_or(char::is_whitespace) {
                all.push(line[from..at + letter.len_utf8()].trim().to_string());
                from = at + letter.len_utf8();
            }
        }
        all.push(line[from..].trim().to_string());
    }
    let mut parts = vec![];
    for sentence in all.into_iter().filter(|one| !one.is_empty()) {
        let low = sentence.to_lowercase();
        let mut from = 0;
        for between in [", and i'll ", " and i'll ", ", and i will ", " and i will ", ", but i'll ", ", then i'll "] {
            if let Some(at) = low.find(between).filter(|at| *at > from && low.len() == sentence.len()) {
                parts.push(sentence[from..at].to_string());
                // The second one begins with its "I".
                from = at + between.find(" i").map_or(0, |i| i + 1);
                break;
            }
        }
        parts.push(sentence[from..].to_string());
    }
    parts
}

/// A day that `agenda::said` does not know, since nobody types it for a meeting.
fn loosely(low: &str, date: u32) -> Option<u32> {
    let weekday = when::weekday(date);
    let ahead = |day: usize| -(((day + 7 - weekday) % 7) as i32);
    let has = |all: &[&str]| all.iter().any(|one| low.contains(one));
    if has(&["end of the day", "end of day", "eod", "this afternoon", "this evening", "later today", "this morning", "in an hour", "right away", "shortly"]) {
        return Some(when::midnight(date, 0));
    }
    // The last day of work.
    const FRIDAY: usize = 5;
    if has(&["end of the week", "end of week", "this week", "before the weekend", "by the weekend"]) {
        return Some(when::midnight(date, ahead(FRIDAY)));
    }
    has(&["over the weekend", "on the weekend", "this weekend"]).then(|| when::midnight(date, ahead(0)))
}

/// What is promised in these words that were written on this day, each with the day that it names.
pub fn read(text: &str, date: u32) -> Vec<(String, Option<u32>)> {
    let mut found = vec![];
    for sentence in sentences(text) {
        let low = sentence.to_lowercase();
        // "If you like, I'll send it" waits for an answer, and a question is none.
        if low.ends_with('?') || low.starts_with("if ") || low.contains(" if you ") || low.starts_with("once ") || low.starts_with('>') || low.len() != sentence.len() {
            continue;
        }
        let begin = BEGINS.iter().filter_map(|begin| {
            let at = low.find(begin)?;
            let alone = (at == 0 || !low[..at].ends_with(char::is_alphanumeric)) && low[at + begin.len()..].starts_with(' ');
            alone.then_some((at, *begin))
        }).min();
        let Some((at, begin)) = begin else { continue };
        let mut rest = low[at + begin.len()..].split(|c: char| !(c.is_alphanumeric() || c == '\'')).filter(|word| !word.is_empty()).skip_while(|word| BETWEEN.contains(word));
        let Some(verb) = rest.next().filter(|verb| DEEDS.contains(verb)) else { continue };
        let words = sentence[at..].trim_end_matches(['.', '!', ';', ',']).to_string();
        let day = agenda::said::read(&words, date, true).day.or_else(|| loosely(&low[at..], date));
        let tells = ["let you know", "get back to", "get this", "get it", "look into"].iter().any(|one| low[at..].contains(one));
        // What somebody only can do is a promise where they say when.
        if day.is_none() && (matches!(begin, "i can" | "let me") || NEEDS_A_DAY.contains(&verb) && !tells) {
            continue;
        }
        found.push((words.chars().take(LONG).collect(), day));
    }
    found
}

/// Works out what is still open. What stands in a mail that was sent does not change.
#[derive(Default)]
pub struct Promises {
    known: HashMap<u32, Vec<(String, Option<u32>)>>,
}

impl Promises {
    /// The promises of the last weeks that are not kept, the soonest first.
    pub fn open(&mut self, store: &Store, index: &Index, dir: &Path, now: u32) -> Result<Vec<Promise>> {
        let (notes, own) = (notes(dir), store.accounts().map_err(|trouble| trouble.to_string())?);
        let mut all = vec![];
        for mail in lately(index, now) {
            let date = index.date(mail);
            let note = notes.0.get(&mail).filter(|note| note.date == date);
            let found = match note.and_then(|note| note.found.clone()) {
                Some(found) => found,
                None => self.read(store, mail, date)?,
            };
            if found.is_empty() {
                continue;
            }
            let head = store.head(mail).map_err(|trouble| trouble.to_string())?;
            let Some(to) = whom(&head).filter(|(_, to)| !own.iter().any(|own| own.address.eq_ignore_ascii_case(to))) else { continue };
            if self.is_kept(store, index, mail, date)? {
                continue;
            }
            for (n, (words, day)) in found.into_iter().enumerate() {
                if note.is_some_and(|note| note.done.iter().any(|done| done.0 == n)) {
                    continue;
                }
                let moved = note.and_then(|note| note.moved.iter().find(|moved| moved.0 == n)).map(|moved| moved.1);
                let due = moved.or(day).unwrap_or_else(|| when::midnight(date, -UNDATED));
                all.push(Promise { mail, date, n, words, to: to.clone(), due, is_dated: moved.or(day).is_some() });
            }
        }
        all.retain(|one| one.due.saturating_add(LATE) >= now);
        all.sort_by_key(|one| (one.due, one.date, one.n));
        Ok(all)
    }

    fn read(&mut self, store: &Store, mail: u32, date: u32) -> Result<Vec<(String, Option<u32>)>> {
        if let Some(found) = self.known.get(&mail) {
            return Ok(found.clone());
        }
        // Its text may still be on its way.
        let Some(html) = store.body(mail).map_err(|trouble| trouble.to_string())? else { return Ok(vec![]) };
        let found = read(&style::own_words(&html), date);
        self.known.insert(mail, found.clone());
        Ok(found)
    }

    /// Whether the person has sent something in the same conversation later that keeps it: a file, or words that say so.
    fn is_kept(&self, store: &Store, index: &Index, mail: u32, date: u32) -> Result<bool> {
        for later in index.conversation(mail).into_iter().filter(|one| *one != mail && index.date(*one) > date && index.flags(*one) & SENT != 0 && index.flags(*one) & OUT == 0) {
            if index.flags(later) & FILES != 0 {
                return Ok(true);
            }
            let words = style::own_words(&store.body(later).map_err(|trouble| trouble.to_string())?.unwrap_or_default()).to_lowercase().replace('\u{2019}', "'");
            if DONE.iter().any(|done| words.contains(done)) {
                return Ok(true);
            }
        }
        Ok(false)
    }
}

/// What the person has sent in the last weeks, the newest first.
fn lately(index: &Index, now: u32) -> Vec<u32> {
    let mut mails: Vec<u32> = (0..index.len() as u32).filter(|mail| index.flags(*mail) & SENT != 0 && index.flags(*mail) & OUT == 0 && index.date(*mail).saturating_add(LATELY) > now).collect();
    mails.sort_by_key(|mail| std::cmp::Reverse(index.date(*mail)));
    mails
}

/// Whom a mail went to first.
fn whom(head: &Head) -> Option<(String, String)> {
    let to = groups(&head.to).map_or(&*head.to, |[to, ..]| to);
    addresses(to).into_iter().next()
}

/// Sent mail that no agent has read yet, the newest first: its number, its date, to whom, its subject, its words, and what the rule has found.
pub fn unread(store: &Store, index: &Index, dir: &Path, now: u32, most: usize) -> Result<Vec<Value>> {
    let (notes, mut all, mut own) = (notes(dir), vec![], Promises::default());
    for mail in lately(index, now).into_iter().filter(|mail| index.date(*mail).saturating_add(7 * 86_400) > now) {
        let date = index.date(mail);
        if notes.0.get(&mail).is_some_and(|note| note.date == date && note.found.is_some()) {
            continue;
        }
        let words = style::own_words(&store.body(mail).map_err(|trouble| trouble.to_string())?.unwrap_or_default());
        if words.is_empty() {
            continue;
        }
        let head = store.head(mail).map_err(|trouble| trouble.to_string())?;
        let guess: Vec<String> = own.read(store, mail, date)?.into_iter().map(|one| one.0).collect();
        all.push(json!({ "mail": mail, "sent": crate::clock::written(date), "to": groups(&head.to).map_or(&*head.to, |[to, ..]| to), "subject": head.subject, "text": words.chars().take(1_500).collect::<String>(), "maybe": guess }));
        if all.len() == most {
            break;
        }
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock;

    #[test]
    fn finds_what_somebody_promises() {
        // A Monday.
        let date = clock::read("2026-12-28T10:00").unwrap();
        let day = |text: &str| clock::read(text).map(|time| when::midnight(time, 0));
        for (text, want) in [
            ("Hi Hannah,\nI will bring the label samples on Thursday, and I'll send you the last page of the catalog by tomorrow.", vec![("I will bring the label samples on Thursday", day("2026-12-31")), ("I'll send you the last page of the catalog by tomorrow", day("2026-12-29"))]),
            ("Thanks. I\u{2019}ll get back to you by the end of the week.", vec![("I'll get back to you by the end of the week", day("2027-01-01"))]),
            ("We'll have it ready by Friday!", vec![("We'll have it ready by Friday", day("2027-01-01"))]),
            ("I can call you this afternoon.", vec![("I can call you this afternoon", day("2026-12-28"))]),
            ("I'll check with Tomas and let you know.", vec![("I'll check with Tomas and let you know", None)]),
            ("Let me look into it. I'm going to send the invoice on 3 January.", vec![("I'm going to send the invoice on 3 January", day("2027-01-03"))]),
            // None of these is a promise.
            ("I'll be there on Thursday.", vec![]), ("I will not send it.", vec![]), ("If you like, I'll send it tomorrow.", vec![]), ("Should I send it tomorrow?", vec![]), ("I'll have the soup.", vec![]), ("I can send it.", vec![]),
            ("Tom will send it on Friday.", vec![]), ("I'll see you on Friday.", vec![]),
        ] {
            assert_eq!(read(text, date), want.into_iter().map(|(words, day)| (words.to_string(), day)).collect::<Vec<_>>(), "{text}");
        }
    }

    #[test]
    fn notes_come_back_from_their_file() {
        let dir = std::env::temp_dir().join(format!("agent-promises-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let one = Promise { mail: 7, date: 100, n: 1, words: "I'll send it".into(), to: Default::default(), due: 200, is_dated: true };
        assert_eq!(notes(&dir), Notes::default());
        found(&dir, vec![(7, 100, vec![("Send  the\nplan".into(), Some(300)), ("Call Tom".into(), None)])]).unwrap();
        let before = done(&dir, &one, 500).unwrap();
        assert_eq!((kept(&dir, 500), kept(&dir, 501).len()), (vec!["I'll send it".to_string()], 0));
        put_off(&dir, &Promise { n: 0, ..one.clone() }, 400).unwrap();
        let now = notes(&dir);
        assert_eq!(now.0[&7], Note { date: 100, found: Some(vec![("Send the plan".into(), Some(300)), ("Call Tom".into(), None)]), done: vec![(1, 500, "I'll send it".into())], moved: vec![(0, 400)] });
        restore(&dir, &before).unwrap();
        assert_eq!((notes(&dir).0[&7].done.len(), notes(&dir).0[&7].found.as_ref().unwrap().len()), (0, 2));
        // The number stands for another mail now.
        done(&dir, &Promise { date: 999, ..one }, 600).unwrap();
        assert_eq!(notes(&dir).0[&7], Note { date: 999, found: None, done: vec![(1, 600, "I'll send it".into())], moved: vec![] });
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
