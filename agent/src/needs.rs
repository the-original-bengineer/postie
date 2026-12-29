//! What needs the person: the conversations of the last weeks in the Inbox where somebody else wrote last and asks something of them (`rest` says how that is
//! told). That much is known without any agent. An agent that has read them can say more: whether an answer or a decision is wanted, who is waited for, what
//! can be left alone, and why. What it says holds until the next mail of the conversation, and it counts more than the rule.
//!
//! Beside that, what the person waits for: conversations where they asked something and nobody has answered for a few days.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use engine::index::{DRAFT, GONE, INBOX, Index, LIST, Mail, Row, SENT, SNOOZED, SPAM, TRASH};
use engine::people::addresses;
use engine::place::Folder;
use engine::store::{Head, Store};
use serde_json::{Value, json};

use crate::chase::Chase;
use crate::rest::{self, Rest};
use crate::style;

type Result<T> = std::result::Result<T, String>;

/// Older mail that nobody answered needs no answer any more.
const LATELY: u32 = 30 * 86_400;
/// Somebody who was asked something gets this long before the person hears of it, and after the second time nobody expects an answer any more.
const PATIENT: u32 = 3 * 86_400;
const WAITED: u32 = 45 * 86_400;
/// So many notes are kept. The oldest go first.
const KEPT: usize = 2_000;
/// So many letters of a reason fit into a row of the list.
const LONG: usize = 160;
const OUT: u16 = GONE | TRASH | SPAM;

/// The name on a button for one way to answer, and the answer behind it. So many of them at most.
const NAME: usize = 24;
const TEXT: usize = 900;
pub const WAYS: usize = 3;
/// Nothing that takes longer than this is an answer.
const MINUTES: u32 = 240;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    #[default]
    Reply,
    Decide,
    /// Somebody else has to do something first, so it is in the other list.
    Waiting,
    /// Nothing to do, so it is not in the list.
    Nothing,
}

impl Group {
    pub const ALL: [(Self, &str, &str); 4] =
        [(Self::Reply, "reply", "Reply"), (Self::Decide, "decide", "Decide"), (Self::Waiting, "waiting", "Waiting"), (Self::Nothing, "nothing", "Nothing to do")];

    pub fn read(name: &str) -> Option<Self> {
        Self::ALL.iter().find(|one| one.1 == name).map(|one| one.0)
    }

    pub fn name(self) -> &'static str {
        Self::ALL.iter().find(|one| one.0 == self).map_or("", |one| one.1)
    }

    /// As the person reads it.
    pub fn title(self) -> &'static str {
        Self::ALL.iter().find(|one| one.0 == self).map_or("", |one| one.2)
    }
}

/// What the person needs before they can answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Wants {
    #[default]
    Words,
    /// Somebody asks when they are free.
    Time,
    /// A file that came with the mail has to be read first.
    File,
}

impl Wants {
    pub const ALL: [(Self, &str); 3] = [(Self::Words, "words"), (Self::Time, "time"), (Self::File, "file")];

    pub fn read(name: &str) -> Option<Self> {
        Self::ALL.iter().find(|one| one.1 == name).map(|one| one.0)
    }

    pub fn name(self) -> &'static str {
        Self::ALL.iter().find(|one| one.0 == self).map_or("", |one| one.1)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Note {
    pub group: Group,
    pub why: String,
    /// Until when an answer is wanted, or 0 where nobody has said so.
    pub by: u32,
    /// So long the answer takes, with what has to be read for it, or 0 where nobody has said so.
    pub minutes: u32,
    pub wants: Wants,
    /// Ways to answer that the person can choose from, each with its name and its text. A press puts the text where they write, and sends nothing.
    pub ways: Vec<(String, String)>,
    /// When the mail is from. A store that was built anew gives the same number to another mail.
    pub date: u32,
}

/// What agents said, by the newest mail that they had read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Notes(HashMap<u32, Note>);

/// By the folder with the mail. The app has one, and its tests have several.
static NOW: RwLock<Vec<(PathBuf, Arc<Notes>)>> = RwLock::new(vec![]);
static WRITING: Mutex<()> = Mutex::new(());
/// How many conversations need the person, and how many wait for others, for the numbers in the sidebar.
static COUNT: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];

fn file(dir: &Path) -> PathBuf {
    dir.join("needs.json")
}

/// The notes as they are now. Read once, and after that whoever changes them puts them here.
pub fn notes(dir: &Path) -> Arc<Notes> {
    let here = |all: &[(PathBuf, Arc<Notes>)]| all.iter().find(|one| one.0 == dir).map(|one| one.1.clone());
    if let Some(notes) = here(&NOW.read().unwrap_or_else(PoisonError::into_inner)) {
        return notes;
    }
    let notes = Arc::new(std::fs::read(file(dir)).ok().and_then(|text| Notes::read(&serde_json::from_slice(&text).ok()?)).unwrap_or_default());
    let mut all = NOW.write().unwrap_or_else(PoisonError::into_inner);
    here(&all).unwrap_or_else(|| {
        all.push((dir.into(), notes.clone()));
        notes
    })
}

/// Adds what an agent has said about these mails, each the newest of its conversation.
pub fn sort(dir: &Path, all: Vec<(Mail, Note)>) -> std::io::Result<()> {
    let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    let mut notes = (*notes(dir)).clone();
    for (mail, note) in all {
        notes.0.insert(mail.id, Note { why: short(&note.why, LONG), minutes: note.minutes.min(MINUTES), ways: tidy(&note.ways), date: mail.date, ..note });
    }
    keep(dir, notes)
}

/// In one line, and no longer than this.
fn short(text: &str, most: usize) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(most).collect()
}

/// Without those that say nothing. One that is cut off in the middle would be sent like that, so one that is too long goes.
fn tidy(ways: &[(String, String)]) -> Vec<(String, String)> {
    ways.iter().map(|(name, text)| (short(name, NAME), text.trim().to_string())).filter(|(name, text)| !name.is_empty() && !text.is_empty() && text.chars().count() <= TEXT).take(WAYS).collect()
}

/// Puts everything back as it was.
pub fn restore(dir: &Path, notes: &Notes) -> std::io::Result<()> {
    let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    keep(dir, notes.clone())
}

fn keep(dir: &Path, mut notes: Notes) -> std::io::Result<()> {
    if notes.0.len() > KEPT {
        let mut dates: Vec<u32> = notes.0.values().map(|note| note.date).collect();
        dates.sort_unstable();
        let first = dates[dates.len() - KEPT];
        notes.0.retain(|_, note| note.date >= first);
    }
    let new = file(dir).with_extension("new");
    std::fs::write(&new, notes.written().to_string())?;
    std::fs::rename(&new, file(dir))?;
    let mut all = NOW.write().unwrap_or_else(PoisonError::into_inner);
    all.retain(|one| one.0 != dir);
    all.push((dir.into(), Arc::new(notes)));
    Ok(())
}

pub fn count() -> [u32; 2] {
    COUNT.each_ref().map(|count| count.load(Ordering::Relaxed))
}

/// Says how many there are now, and whether that is news.
pub fn counted(now: [u32; 2]) -> bool {
    let was = count();
    COUNT.iter().zip(now).for_each(|(count, now)| count.store(now, Ordering::Relaxed));
    was != now
}

/// For how long the person has waited, in their words.
pub fn waited(since: u32, now: u32) -> String {
    match now.saturating_sub(since) / 86_400 {
        0 => "since today".into(),
        1 => "1 day".into(),
        days => format!("{days} days"),
    }
}

impl Notes {
    fn read(all: &Value) -> Option<Self> {
        let note = |one: &Value| {
            let number = |name: &str| one[name].as_u64().and_then(|n| u32::try_from(n).ok());
            // Notes from before there was more to say have only the first three.
            let ways = one["ways"].as_array().into_iter().flatten().filter_map(|way| Some((way["name"].as_str()?.to_string(), way["text"].as_str()?.to_string()))).collect::<Vec<_>>();
            Some((number("mail")?, Note {
                group: Group::read(one["group"].as_str()?)?, why: one["why"].as_str()?.into(), date: number("date")?, by: number("by").unwrap_or(0), minutes: number("minutes").unwrap_or(0),
                wants: one["wants"].as_str().and_then(Wants::read).unwrap_or_default(), ways: tidy(&ways),
            }))
        };
        Some(Self(all.as_array()?.iter().filter_map(note).collect()))
    }

    fn written(&self) -> Value {
        self.0.iter().map(|(mail, note)| {
            let ways: Vec<Value> = note.ways.iter().map(|(name, text)| json!({ "name": name, "text": text })).collect();
            json!({ "mail": mail, "group": note.group.name(), "why": note.why, "date": note.date, "by": note.by, "minutes": note.minutes, "wants": note.wants.name(), "ways": ways })
        }).collect()
    }

    /// What was said about this mail.
    pub fn of(&self, mail: u32, date: u32) -> Option<&Note> {
        self.0.get(&mail).filter(|note| note.date == date)
    }
}

/// Somebody who says themselves that they read no answers.
pub fn is_robot(from: &str) -> bool {
    addresses(from).first().is_some_and(|(_, address)| {
        let name: String = address.split('@').next().unwrap_or_default().to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
        ["noreply", "donotreply", "nepasrepondre", "mailerdaemon", "postmaster", "bounce"].iter().any(|one| name.contains(one))
    })
}

/// The last word of a conversation, without drafts and what was thrown away.
pub fn last(mails: &[(Mail, Head)]) -> Option<&(Mail, Head)> {
    mails.iter().rev().find(|(mail, _)| mail.flags & (OUT | DRAFT) == 0)
}

/// Whether somebody else wrote this and could be answered.
pub fn is_answerable((mail, head): &(Mail, Head)) -> bool {
    mail.flags & (SENT | LIST) == 0 && !is_robot(&head.from)
}

/// The last word of a conversation in the Inbox.
#[derive(Clone, Copy)]
struct Known {
    mail: u32,
    /// Whether somebody else wrote it and could be answered.
    may: bool,
    /// Why it needs nothing, if that is so, and until when that holds.
    rest: Option<Rest>,
    until: u32,
}

/// Works out the list. What it found about a conversation is good until something changes in it, so only the first time takes longer.
#[derive(Default)]
pub struct Needs {
    /// By the row in the Inbox.
    known: HashMap<(u32, u16, u16), Option<Known>>,
    /// Whether the person asked somebody something in this mail of theirs. What was sent does not change any more.
    asked: HashMap<u32, bool>,
}

/// Whether somebody asks something in these words. A link may have a question mark of its own.
fn asks(words: &str) -> bool {
    words.split_whitespace().any(|word| word.contains('?') && !word.contains("://") && !word.starts_with("www."))
}

impl Needs {
    /// The conversations that need the person: first where an answer is wanted, then where a decision is, then what no agent has looked at. Inside of each the
    /// newest first.
    pub fn rows(&mut self, store: &Store, index: &mut Index, notes: &Notes, account: Option<u16>, now: u32) -> Result<Vec<Row>> {
        let mut found: Vec<_> = self.all(store, index, notes, account, now)?.into_iter().filter(|one| match one.0 {
            Some(group) => matches!(group, Group::Reply | Group::Decide),
            None => one.1.is_none(),
        }).collect();
        let rank = |group: &Option<Group>| match group { Some(Group::Reply) => 0, Some(Group::Decide) => 1, _ => 2 };
        found.sort_by_key(|(group, _, row)| (rank(group), std::cmp::Reverse(index.date(row.mail))));
        Ok(found.into_iter().map(|(_, _, row)| row).collect())
    }

    /// The others that could be answered and need nothing, each with why that is so, the newest first. They can leave the Inbox when the person says so.
    pub fn rests(&mut self, store: &Store, index: &mut Index, notes: &Notes, account: Option<u16>, now: u32) -> Result<Vec<(Rest, Row)>> {
        let mut found: Vec<_> = self.all(store, index, notes, account, now)?.into_iter().filter_map(|(group, rest, row)| match group {
            Some(Group::Nothing) => Some((Rest::Settled, row)),
            // Who waits for somebody else sees that in Follow Up.
            Some(_) => None,
            None => Some((rest?, row)),
        }).collect();
        found.sort_by_key(|(_, row)| std::cmp::Reverse(index.date(row.mail)));
        Ok(found)
    }

    /// The conversations of the last weeks in the Inbox that could be answered, and those that an agent wants an answer to: what it said, why the rule thinks that
    /// they need nothing, and their last word.
    fn all(&mut self, store: &Store, index: &mut Index, notes: &Notes, account: Option<u16>, now: u32) -> Result<Vec<(Option<Group>, Option<Rest>, Row)>> {
        let own = store.accounts().map_err(|trouble| trouble.to_string())?;
        let mut filter = Folder::Inbox.filter(account, 0);
        filter.since = now.saturating_sub(LATELY);
        let inbox = index.place(&filter);
        let mut found = vec![];
        // Where each mail has a row of its own, a conversation still comes once.
        let mut seen = HashSet::new();
        let mut known = HashMap::with_capacity(inbox.len());
        for row in inbox {
            let key = (row.mail, row.count, row.flags);
            let about = match self.known.remove(&key) {
                Some(about) if about.is_none_or(|known| known.until > now) => about,
                _ => {
                    let mails = store.conversation(row.mail).map_err(|trouble| trouble.to_string())?;
                    match last(&mails) {
                        Some(one) if is_answerable(one) => {
                            let (rest, until) = rest::why(store, &mails, one, &own, now)?;
                            Some(Known { mail: one.0.id, may: true, rest, until })
                        }
                        one => one.map(|one| Known { mail: one.0.id, may: false, rest: None, until: u32::MAX }),
                    }
                }
            };
            known.insert(key, about);
            let Some(Known { mail, may, rest, .. }) = about else { continue };
            let group = notes.of(mail, index.date(mail)).map(|note| note.group);
            if (may || matches!(group, Some(Group::Reply | Group::Decide))) && seen.insert(mail) {
                found.push((group, rest, Row { mail, ..row }));
            }
        }
        // Another account is asked about next, and then these are wanted again.
        self.known.extend(known);
        if self.known.len() > 20_000 {
            self.known.clear();
        }
        Ok(found)
    }

    /// The conversations where the person waits for others, the newest first: those that an agent says so about, and those where the person asked something and
    /// has had no answer for some days. Where they want to be ready with a nudge (`chased`) it does not take days.
    pub fn waits(&mut self, store: &Store, index: &mut Index, notes: &Notes, chased: &[Chase], account: Option<u16>, now: u32) -> Result<Vec<Row>> {
        let mut filter = Folder::Waits.filter(account, 0);
        filter.since = now.saturating_sub(WAITED);
        let sent: Vec<u32> = index.place(&filter).into_iter().map(|row| row.mail).collect();
        let named = notes.0.iter().filter(|(mail, note)| {
            let is_here = (**mail as usize) < index.len() && index.date(**mail) == note.date && index.flags(**mail) & OUT == 0;
            note.group == Group::Waiting && is_here && account.is_none_or(|own| index.account(**mail) == own)
        }).map(|(mail, _)| *mail);
        let chased: Vec<u32> = chased.iter().filter_map(|one| one.mail).filter(|(mail, date)| (*mail as usize) < index.len() && index.date(*mail) == *date && account.is_none_or(|own| index.account(*mail) == own)).map(|one| one.0).collect();
        let (mut found, mut seen) = (vec![], HashSet::new());
        for mail in named.chain(chased.iter().copied()).chain(sent) {
            let all: Vec<u32> = index.conversation(mail).into_iter().filter(|one| index.flags(*one) & OUT == 0).collect();
            let flags = all.iter().fold(0, |all, one| all | index.flags(*one));
            let Some(last) = all.iter().copied().filter(|one| index.flags(*one) & DRAFT == 0).max_by_key(|one| index.date(*one)) else { continue };
            // What was put off comes back by itself.
            if flags & SNOOZED != 0 || !seen.insert(last) {
                continue;
            }
            let (date, is_own) = (index.date(last), index.flags(last) & SENT != 0);
            let waits = match notes.of(last, date).map(|note| note.group) {
                _ if is_own && chased.contains(&last) => true,
                Some(group) => group == Group::Waiting && (is_own || flags & INBOX != 0),
                None => is_own && date.saturating_add(PATIENT) <= now && self.has_asked(store, last)?,
            };
            if waits {
                found.push(Row { mail: last, count: u16::try_from(all.len()).unwrap_or(u16::MAX), flags, thread: index.thread(last) });
            }
        }
        found.sort_by_key(|row| std::cmp::Reverse(index.date(row.mail)));
        Ok(found)
    }

    /// Whether the person asked somebody else something here, who could answer.
    fn has_asked(&mut self, store: &Store, mail: u32) -> Result<bool> {
        if let Some(asked) = self.asked.get(&mail) {
            return Ok(*asked);
        }
        let head = store.head(mail).map_err(|trouble| trouble.to_string())?;
        let own = store.accounts().map_err(|trouble| trouble.to_string())?;
        let to = addresses(&head.to);
        let somebody = to.iter().any(|(_, to)| !own.iter().any(|own| own.address.eq_ignore_ascii_case(to)) && !is_robot(to));
        // Its text may still be on its way.
        let Some(html) = store.body(mail).map_err(|trouble| trouble.to_string())? else { return Ok(somebody && asks(&head.preview)) };
        let asked = somebody && asks(&style::own_words(&html));
        if self.asked.len() > 20_000 {
            self.asked.clear();
        }
        self.asked.insert(mail, asked);
        Ok(asked)
    }

    /// How many need the person, and how many wait for others.
    pub fn many(&mut self, store: &Store, index: &mut Index, notes: &Notes, chased: &[Chase], now: u32) -> Result<[u32; 2]> {
        let (needs, waits) = (self.rows(store, index, notes, None, now)?.len(), self.waits(store, index, notes, chased, None, now)?.len());
        Ok([needs, waits].map(|count| u32::try_from(count).unwrap_or(u32::MAX)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_who_takes_no_answer() {
        assert!(["no-reply@a.example", "Shop <do_not.reply@a.example>", "NoReply-7@a.example", "MAILER-DAEMON@a.example"].iter().all(|from| is_robot(from)));
        assert!(["Ana <ana@a.example>", "replies@a.example", ""].iter().all(|from| !is_robot(from)));
    }

    #[test]
    fn knows_a_question() {
        assert!(asks("Could you send it by Friday?") && asks("Is it (really?) done") && asks("https://a.example/?q=1 Ok?"));
        assert!(!asks("See https://a.example/?q=1 or www.a.example/?q=2. Thanks.") && !asks(""));
        assert_eq!([0, 86_400, 200_000].map(|now| waited(0, now)), ["since today", "1 day", "2 days"]);
    }

    #[test]
    fn a_way_to_answer_is_whole_or_not_there() {
        let way = |name: &str, text: &str| (name.to_string(), text.to_string());
        let all = tidy(&[way(" Yes \n please", " Hi,\n\nyes. "), way("", "x"), way("No", " "), way("Long", &"a".repeat(TEXT + 1)), way("A", "a"), way("B", "b"), way("C", "c")]);
        assert_eq!(all, [way("Yes please", "Hi,\n\nyes."), way("A", "a"), way("B", "b")]);
    }

    #[test]
    fn notes_come_back_from_their_text() {
        let note = Note { group: Group::Decide, why: "Two dates \"to\" choose from".into(), date: 7, by: 9, minutes: 3, wants: Wants::Time, ways: vec![("Yes".into(), "Hi Ana,\n\nyes.".into())] };
        let notes = Notes([(3, note.clone())].into());
        assert_eq!(Notes::read(&serde_json::from_str(&notes.written().to_string()).unwrap()), Some(notes.clone()));
        assert_eq!((notes.of(3, 7), notes.of(3, 8), notes.of(4, 7)), (Some(&note), None, None));
        // From before there was more to say.
        assert_eq!(Notes::read(&json!([{ "mail": 3, "group": "reply", "why": "", "date": 7 }])).unwrap().of(3, 7), Some(&Note { date: 7, ..Note::default() }));
        assert_eq!(Notes::read(&json!([{ "mail": 1, "group": "other", "why": "", "date": 1 }])), Some(Notes::default()));
    }
}
