//! What needs the person: the conversations of the last weeks in the Inbox where somebody else wrote last and could be answered. That much is known
//! without any agent. An agent that has read them can say more: whether an answer or a decision is wanted, who is waited for, what can be left alone,
//! and why. What it says holds until the next mail of the conversation.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use engine::index::{DRAFT, GONE, INBOX, Index, LIST, Mail, Row, SENT, SNOOZED, SPAM, TRASH};
use engine::people::addresses;
use engine::place::Folder;
use engine::store::{Head, Store};
use serde_json::{Value, json};

type Result<T> = std::result::Result<T, String>;

/// Older mail that nobody answered needs no answer any more.
const LATELY: u32 = 30 * 86_400;
/// So many notes are kept. The oldest go first.
const KEPT: usize = 2_000;
/// So many letters of a reason fit into a row of the list.
const LONG: usize = 160;
const OUT: u16 = GONE | TRASH | SPAM;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Reply,
    Decide,
    /// Somebody else has to do something first.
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

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub group: Group,
    pub why: String,
    /// When the mail is from. A store that was built anew gives the same number to another mail.
    date: u32,
}

/// What agents said, by the newest mail that they had read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Notes(HashMap<u32, Note>);

/// By the folder with the mail. The app has one, and its tests have several.
static NOW: RwLock<Vec<(PathBuf, Arc<Notes>)>> = RwLock::new(vec![]);
static WRITING: Mutex<()> = Mutex::new(());
/// How many conversations need the person, for the number in the sidebar.
static COUNT: AtomicU32 = AtomicU32::new(0);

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
pub fn sort(dir: &Path, all: Vec<(Mail, Group, String)>) -> std::io::Result<()> {
    let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    let mut notes = (*notes(dir)).clone();
    for (mail, group, why) in all {
        let why = why.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(LONG).collect();
        notes.0.insert(mail.id, Note { group, why, date: mail.date });
    }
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

pub fn count() -> u32 {
    COUNT.load(Ordering::Relaxed)
}

/// Says how many there are now, and whether that is news.
pub fn counted(now: u32) -> bool {
    COUNT.swap(now, Ordering::Relaxed) != now
}

impl Notes {
    fn read(all: &Value) -> Option<Self> {
        let note = |one: &Value| {
            let number = |name: &str| one[name].as_u64().and_then(|n| u32::try_from(n).ok());
            Some((number("mail")?, Note { group: Group::read(one["group"].as_str()?)?, why: one["why"].as_str()?.into(), date: number("date")? }))
        };
        Some(Self(all.as_array()?.iter().filter_map(note).collect()))
    }

    fn written(&self) -> Value {
        self.0.iter().map(|(mail, note)| json!({ "mail": mail, "group": note.group.name(), "why": note.why, "date": note.date })).collect()
    }

    /// What was said about this mail.
    pub fn of(&self, mail: u32, date: u32) -> Option<&Note> {
        self.0.get(&mail).filter(|note| note.date == date)
    }
}

/// Somebody who says themselves that they read no answers.
fn is_robot(from: &str) -> bool {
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

/// Works out the list. What it found about a conversation is good until something changes in it, so only the first time takes longer.
#[derive(Default)]
pub struct Needs {
    /// By the row in the Inbox: the last word, and whether it could be answered.
    known: HashMap<(u32, u16, u16), Option<(u32, bool)>>,
}

impl Needs {
    /// The conversations that need the person: first where an answer is wanted, then where a decision is, then what no agent has looked at, and at the end what waits
    /// for others. Inside of each the newest first.
    pub fn rows(&mut self, store: &Store, index: &mut Index, notes: &Notes, account: Option<u16>, now: u32) -> Result<Vec<Row>> {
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
                Some(about) => about,
                None => {
                    let mails = store.conversation(row.mail).map_err(|trouble| trouble.to_string())?;
                    last(&mails).map(|one| (one.0.id, is_answerable(one)))
                }
            };
            known.insert(key, about);
            let Some((mail, may)) = about else { continue };
            let group = notes.of(mail, index.date(mail)).map(|note| note.group);
            if group.map_or(may, |group| group != Group::Nothing) && seen.insert(mail) {
                found.push((group, Row { mail, ..row }));
            }
        }
        // Another account is asked about next, and then these are wanted again.
        self.known.extend(known);
        if self.known.len() > 20_000 {
            self.known.clear();
        }
        // An agent can also name what has left the Inbox, such as an own mail that nobody has answered.
        for (mail, note) in &notes.0 {
            let is_here = (*mail as usize) < index.len() && index.date(*mail) == note.date && index.flags(*mail) & OUT == 0 && account.is_none_or(|own| index.account(*mail) == own);
            if note.group != Group::Waiting || !is_here || found.iter().any(|(_, row)| (row.thread, index.account(row.mail)) == (index.thread(*mail), index.account(*mail))) {
                continue;
            }
            let all: Vec<u32> = index.conversation(*mail).into_iter().filter(|one| index.flags(*one) & OUT == 0).collect();
            let flags = all.iter().fold(0, |all, one| all | index.flags(*one));
            let newest = all.iter().filter(|one| index.flags(**one) & DRAFT == 0).max_by_key(|one| index.date(**one));
            // What was put off comes back by itself, and an answer has ended the wait.
            if newest == Some(mail) && flags & SNOOZED == 0 && (flags & INBOX != 0 || index.flags(*mail) & SENT != 0) {
                found.push((Some(note.group), Row { mail: *mail, count: u16::try_from(all.len()).unwrap_or(u16::MAX), flags, thread: index.thread(*mail) }));
            }
        }
        let rank = |group: &Option<Group>| match group { Some(Group::Reply) => 0, Some(Group::Decide) => 1, Some(Group::Waiting | Group::Nothing) => 3, None => 2 };
        found.sort_by_key(|(group, row)| (rank(group), std::cmp::Reverse(index.date(row.mail))));
        Ok(found.into_iter().map(|(_, row)| row).collect())
    }

    /// How many of them wait for the person, and not for others.
    pub fn many(&mut self, store: &Store, index: &mut Index, notes: &Notes, now: u32) -> Result<u32> {
        let rows = self.rows(store, index, notes, None, now)?;
        Ok(u32::try_from(rows.iter().filter(|row| notes.of(row.mail, index.date(row.mail)).is_none_or(|note| note.group != Group::Waiting)).count()).unwrap_or(u32::MAX))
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
    fn notes_come_back_from_their_text() {
        let note = Note { group: Group::Decide, why: "Two dates \"to\" choose from".into(), date: 7 };
        let notes = Notes([(3, note.clone())].into());
        assert_eq!(Notes::read(&serde_json::from_str(&notes.written().to_string()).unwrap()), Some(notes.clone()));
        assert_eq!((notes.of(3, 7), notes.of(3, 8), notes.of(4, 7)), (Some(&note), None, None));
        assert_eq!(Notes::read(&json!([{ "mail": 1, "group": "other", "why": "", "date": 1 }])), Some(Notes::default()));
    }
}
