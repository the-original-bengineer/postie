//! Mails on their way out. No mail is ever sent twice.
//!
//! A mail first becomes a draft at Gmail, and then that draft is sent. Gmail uses the draft up when it sends it, so after a lost answer the
//! draft itself tells what happened: when it is still there after a minute, nothing went out and the same draft may be sent again. When it is
//! gone, only a sent copy with the same Message-ID is proof. Without that proof the person is told, and nothing is sent again.
//!
//! A mail that is still being written goes the same way as far as its draft, which is then replaced each time the person has changed it. All
//! of this hangs on the Message-ID: it stays the same from the first word until the mail is sent or thrown away.
use rusqlite::{OptionalExtension, Result, Transaction, params};
use serde::Deserialize;

use crate::changes;
use crate::index::{DRAFT, GONE, Mail, SPAM, TRASH};
use crate::message::Message;
use crate::mime;
use crate::store::{self, Store};
use crate::sync::{self, Method, News, Reply};

/// So long after a lost call, in milliseconds, Gmail may still carry it out.
const LATE: i64 = 60_000;
/// How long to look for the sent copy.
const SEARCH: i64 = 300_000;
/// So long the draft of a mail is remembered. After that it is looked for again, which takes one more call.
const REMEMBERED: i64 = 86_400_000;

/// A mail that leaves later than this is a draft at Gmail until then, so the person sees it everywhere and it survives this Mac.
const SOON: i64 = 60_000;

/// So long a draft that was thrown away stays at Gmail, so that the person can take it back. Here it is out of sight at once.
pub const TAKE_BACK: i64 = 20_000;

/// A mail that should have left so long ago is one that the person has to be able to see.
const HANGS: i64 = 15_000;

/// A draft is among the mails here before Gmail has given it a number, and has one of ours until then: this, and its number in the outbox. Neither Gmail
/// nor our own office ever gives such a high one. In the store it is below 0.
const OURS: u64 = 1 << 63;

/// Whether only this Mac knows the mail with this number.
pub(crate) fn is_ours(gmail: u64) -> bool {
    gmail & OURS != 0
}

/// What the person wants with a mail.
const SEND: u8 = 0;
const KEEP: u8 = 1;
const AWAY: u8 = 2;

/// The mails that have something to do before the time in the first parameter.
pub(crate) const WAITING: &str = "(step != 4 OR wish = 2) AND NOT (step = 2 AND wish = 1 AND known = version AND untidy = 0) AND NOT (step IN (0, 2) AND wish = 0 AND after > ?1 AND (after <= ?1 + 60000 OR step = 2 AND known = version))";

/// The exact assistant save which is still eligible for editing or unattended removal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftRevision {
    pub id: i64,
    pub account: u16,
    pub marker: String,
    pub mail: u32,
    pub revision: i64,
}

fn owned(db: &rusqlite::Connection, mail: u32) -> Result<Option<DraftRevision>> {
    db.prepare_cached(&format!("SELECT id, account, marker, revision FROM {} WHERE shown = ?", Store::owned_drafts()))?
        .query_row([mail], |row| Ok(DraftRevision { id: row.get(0)?, account: row.get(1)?, marker: row.get(2)?, mail, revision: row.get(3)? })).optional()
}

/// A mail as the person has written it so far.
pub struct Written<'a> {
    pub account: u16,
    pub raw: &'a [u8],
    /// Its Message-ID without the brackets.
    pub marker: &'a str,
    /// The conversation it answers.
    pub thread: Option<u64>,
    /// Gmail may have a draft of it already.
    pub old: bool,
    /// The person wants to be told at this second since 1970 if nobody has answered. 0 for not.
    pub remind: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    New = 0,
    /// The draft was asked for, and the answer is not known.
    Making = 1,
    Ready = 2,
    /// It was to be sent, and the answer is not known.
    Sending = 3,
    /// The person has to decide. `trouble` says why.
    Stuck = 4,
    /// The draft is gone. Is there a sent copy?
    Gone = 5,
    /// It is sent, but a second draft may be left over from a lost answer.
    Tidy = 6,
}

const STEPS: [Step; 7] = [Step::New, Step::Making, Step::Ready, Step::Sending, Step::Stuck, Step::Gone, Step::Tidy];

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Ask {
    Make,
    Change,
    Find,
    Send,
    Look,
    Proof,
    Confirm(String),
    Leftovers,
    /// Which draft is this mail? Gmail deletes a draft by a number of its own.
    Which,
    Remove,
}

/// What became of a mail, by its marker.
#[derive(Debug, PartialEq)]
pub enum Post {
    Sent(String),
    /// The mail did not go out, or nobody knows. Gmail's answer, or empty when there is none to be had.
    Stuck(String, String),
    /// A draft could not be saved. The same with Gmail's answer.
    Unkept(String, String),
}

/// A mail that should have left, or a draft that could not be saved. Until it is done with, this Mac may have the only copy.
#[derive(Clone, Debug, PartialEq)]
pub struct Unsent {
    pub id: i64,
    pub account: u16,
    pub marker: String,
    /// Everybody whom it is for, by their names.
    pub to: String,
    pub subject: String,
    /// It does not go any further without the person. Otherwise it leaves by itself as soon as the way is free.
    pub stuck: bool,
    /// Sent status is unresolved. Do not present this as a confirmed rejection or queue another send.
    pub uncertain: bool,
    /// The person only wanted to keep it.
    pub draft: bool,
    /// What Gmail said about it, or nothing.
    pub why: String,
}

/// What a draft was before it was thrown away: its number in the outbox, and what the person wanted with it and when, if it was there already.
#[derive(Clone, Debug)]
pub(crate) struct Thrown(i64, Option<(u8, i64)>);

/// A call: how, where to, its JSON, and the mail that goes with it.
pub(crate) type Going = (Method, String, Option<String>, Option<Vec<u8>>);

#[derive(Clone, Debug)]
pub(crate) struct Out {
    pub id: i64,
    marker: String,
    thread: String,
    draft: String,
    step: Step,
    at: i64,
    first: i64,
    untidy: bool,
    /// Goes up with every change by the person. `known` is the one that Gmail's draft has.
    version: i64,
    known: i64,
    /// Gmail's number of the mail that the draft is now. It is another one after every change, and 0 when it is not known.
    pub mail: u64,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Draft<'a> {
    id: String,
    #[serde(borrow)]
    message: Message<'a>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Drafts<'a> {
    #[serde(borrow)]
    drafts: Vec<Draft<'a>>,
    #[serde(rename = "nextPageToken")]
    next: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Thread<'a> {
    #[serde(borrow)]
    messages: Vec<Message<'a>>,
    #[serde(rename = "nextPageToken")]
    next: Option<String>,
}

impl Message<'_> {
    fn is_sent_copy(&self) -> bool {
        self.label_ids.iter().any(|label| label == "SENT") && !self.label_ids.iter().any(|label| label == "DRAFT")
    }
}

impl Store {
    /// Puts a mail in the outbox. It leaves at `after`, in milliseconds since 1970, or stays a draft without that. Gives its number, or nothing
    /// when a mail with this marker is already on its way or thrown away: then it needs another marker.
    pub fn write(&mut self, mail: &Written, after: Option<i64>) -> Result<Option<i64>> {
        self.step(|step| Self::write_in(step, mail, after))
    }

    fn write_in(step: &Transaction, mail: &Written, after: Option<i64>) -> Result<Option<i64>> {
        if mail.marker.is_empty() || mail.marker.contains(|c: char| c.is_whitespace() || c.is_control()) {
            return Ok(None);
        }
        let (wish, after) = (if after.is_some() { SEND } else { KEEP }, after.unwrap_or_default());
        let known: Option<(i64, u8, u8)> = step.prepare_cached("SELECT id, step, wish FROM outbox WHERE account = ? AND marker = ?")?
            .query_row(params![mail.account, mail.marker], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?))).optional()?;
        match known {
            Some((id, 0 | 1 | 2 | 4, SEND | KEEP)) => {
                // Nothing is under way for one that was stuck, so it may begin again.
                step.prepare_cached("UPDATE outbox SET raw = ?, after = ?, wish = ?, remind = ?, version = version + 1, trouble = '',
                    step = CASE WHEN step != 4 THEN step WHEN draft = '' THEN 0 ELSE 2 END WHERE id = ?")?.execute(params![mail.raw, after, wish, mail.remind, id])?;
                Ok(Some(id))
            }
            // It was thrown away in a list while the person goes on writing. What Gmail has of it is looked for if nobody knows.
            Some((id, 0 | 1 | 2 | 4 | 6, AWAY)) => {
                step.prepare_cached("UPDATE outbox SET raw = ?, after = ?, wish = ?, remind = ?, version = version + 1, trouble = '',
                    step = CASE WHEN step IN (0, 1) THEN step WHEN draft != '' THEN 2 WHEN length(raw) = 0 THEN 1 ELSE 0 END WHERE id = ?")?.execute(params![mail.raw, after, wish, mail.remind, id])?;
                Ok(Some(id))
            }
            Some(_) => Ok(None),
            None => {
                let thread = mail.thread.filter(|thread| !is_ours(*thread)).map_or(String::new(), |thread| format!("{thread:x}"));
                step.prepare_cached("INSERT INTO outbox (account, after, marker, raw, thread, wish, step, remind) VALUES (?, ?, ?, ?, ?, ?, ?, ?)")?
                    .execute(params![mail.account, after, mail.marker, mail.raw, thread, wish, if mail.old { Step::Making } else { Step::New } as u8, mail.remind])?;
                Ok(Some(step.last_insert_rowid()))
            }
        }
    }

    pub fn assistant_draft(&self, mail: u32) -> Result<Option<DraftRevision>> {
        owned(&self.0, mail)
    }

    /// Recheck ownership, save the new version and publish it to the lists in a single write transaction.
    pub fn save_assistant_draft(&mut self, mail: &Written, expected: Option<&DraftRevision>, automatic: bool, now: i64) -> Result<Option<(DraftRevision, Vec<Mail>)>> {
        self.step(|step| {
            if let Some(old) = expected {
                if old.account != mail.account || old.marker != mail.marker || owned(step, old.mail)?.as_ref() != Some(old) {
                    return Ok(None);
                }
            } else if mail.old || step.query_row("SELECT EXISTS (SELECT 1 FROM outbox WHERE marker = ?)", [mail.marker], |row| row.get::<_, bool>(0))? {
                return Ok(None);
            }
            if automatic && let Some(thread) = mail.thread && step.query_row(
                "SELECT EXISTS (SELECT 1 FROM mails WHERE account = ? AND thread = ? AND flags & ? = ?)",
                params![mail.account, thread.cast_signed(), DRAFT | GONE | crate::index::TRASH | crate::index::SPAM, DRAFT], |row| row.get::<_, bool>(0)
            )? {
                return Ok(None);
            }
            let Some(id) = Self::write_in(step, mail, None)? else { return Ok(None) };
            let changed = Self::show_in(step, id, expected.map(|old| old.mail), now)?;
            let shown = changed.iter().find(|one| one.flags & (DRAFT | GONE) == DRAFT).ok_or(rusqlite::Error::QueryReturnedNoRows)?.id;
            step.execute("INSERT OR REPLACE INTO postie_drafts (id, revision, shown) SELECT id, version, ? FROM outbox WHERE id = ?", params![shown, id])?;
            let current = owned(step, shown)?.ok_or(rusqlite::Error::QueryReturnedNoRows)?;
            Ok(Some((current, changed)))
        })
    }

    pub fn remove_assistant_draft(&mut self, expected: &DraftRevision, now: i64) -> Result<Option<Vec<Mail>>> {
        self.step(|step| {
            if owned(step, expected.mail)?.as_ref() != Some(expected) {
                return Ok(None);
            }
            let changed = Self::throw_in(step, expected.account, &expected.marker, Some(expected.mail), now)?;
            Ok((!changed.is_empty()).then_some(changed))
        })
    }

    /// Puts a draft among the mails here as the person has written it by now, so that nobody waits for Gmail to see it. `from` is the mail in the lists that
    /// it was opened from. Gives the mails that changed.
    pub fn show(&mut self, id: i64, from: Option<u32>, now: i64) -> Result<Vec<Mail>> {
        self.step(|step| Self::show_in(step, id, from, now))
    }

    fn show_in(step: &Transaction, id: i64, from: Option<u32>, now: i64) -> Result<Vec<Mail>> {
        let (account, raw, thread, wish, after, mail) = step.prepare_cached("SELECT account, raw, thread, wish, after, mail FROM outbox WHERE id = ?")?
            .query_row([id], |row| Ok((row.get::<_, u16>(0)?, row.get::<_, Vec<u8>>(1)?, row.get::<_, String>(2)?, row.get::<_, u8>(3)?, row.get::<_, i64>(4)?, row.get::<_, i64>(5)?.cast_unsigned())))?;
        let before = if mail != 0 { changes::by_gmail(step, account, mail)? } else { from.map(|mail| changes::by_id(step, mail)).transpose()?.flatten() };
        let before = before.filter(|one| one.mail.account == account && one.mail.flags & DRAFT != 0);
        // One that leaves in a moment is no draft, unless it is among them already.
        if wish == AWAY || wish == SEND && after <= now + SOON && before.is_none() {
            return Ok(vec![]);
        }
        let gmail = before.as_ref().map(|one| one.gmail).or((mail != 0).then_some(mail)).unwrap_or(OURS | id.cast_unsigned());
        let thread = crate::message::number(&thread).or(before.as_ref().map(|one| one.mail.thread)).unwrap_or(gmail);
        let mut changed = vec![];
        // The lists and the word index know a mail by its number here, so another text and another time make another mail.
        if let Some(mut one) = before {
            step.prepare_cached("DELETE FROM mails WHERE id = ?")?.execute([one.mail.id])?;
            one.mail.flags |= GONE;
            changed.push(one.mail);
        }
        changed.extend(place(step, account, &raw, (gmail, thread), "DRAFT", now)?);
        step.prepare_cached("UPDATE outbox SET mail = ? WHERE id = ?")?.execute([gmail.cast_signed(), id])?;
        Ok(changed)
    }

    /// The number of a mail in the outbox.
    pub fn outgoing(&self, account: u16, marker: &str) -> Result<Option<i64>> {
        self.0.prepare_cached("SELECT id FROM outbox WHERE account = ? AND marker = ?")?.query_row(params![account, marker], |row| row.get(0)).optional()
    }

    /// The mails that leave later: account, marker and when, in milliseconds.
    pub fn scheduled(&self, now: i64) -> Result<Vec<(u16, String, i64)>> {
        self.0.prepare_cached("SELECT account, marker, after FROM outbox WHERE wish = 0 AND step IN (0, 1, 2) AND after > ? ORDER BY after")?
            .query_map([now], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?.collect()
    }

    /// When the next mail of this conversation leaves that the person scheduled, in seconds since 1970.
    pub fn leaves(&self, account: u16, thread: u64, now: i64) -> Result<Option<u32>> {
        self.0.prepare_cached("SELECT min(after) / 1000 FROM outbox WHERE account = ?1 AND wish = 0 AND step IN (0, 1, 2) AND after > ?2
            AND (thread = ?3 OR mail IN (SELECT gmail FROM mails WHERE account = ?1 AND thread = ?4))")?.query_row(params![account, now + SOON, format!("{thread:x}"), thread.cast_signed()], |row| row.get(0))
    }

    /// When the person wants to be told about a mail that nobody answered, by its marker. 0 for not.
    pub fn reminds(&self, marker: &str) -> u32 {
        self.0.prepare_cached("SELECT remind FROM outbox WHERE marker = ?").and_then(|mut one| one.query_row([marker], |row| row.get(0))).unwrap_or(0)
    }

    /// Stops a mail that was not sent yet, and keeps it as a draft. False when it is too late.
    pub fn take_back(&mut self, id: i64) -> Result<bool> {
        self.step(|step| Ok(step.execute("UPDATE outbox SET wish = 1 WHERE id = ? AND step IN (0, 1, 2) AND wish = 0", [id])? > 0))
    }

    /// Throws a mail away that was not sent, and its draft at Gmail a little later. `draft` is the mail that shows it here. Gives the mails that changed.
    pub fn throw_away(&mut self, account: u16, marker: &str, draft: Option<u32>, now: i64) -> Result<Vec<Mail>> {
        self.step(|step| Self::throw_in(step, account, marker, draft, now))
    }

    fn throw_in(step: &Transaction, account: u16, marker: &str, draft: Option<u32>, now: i64) -> Result<Vec<Mail>> {
        let mut shown = draft.map(|mail| changes::by_id(step, mail)).transpose()?.flatten().filter(|one| one.mail.account == account && one.mail.flags & DRAFT != 0);
        let Some(Thrown(id, _)) = throw(step, account, marker, shown.as_ref().map_or(0, |one| one.gmail), now, true)? else { return Ok(vec![]) };
        let mail: i64 = step.prepare_cached("SELECT mail FROM outbox WHERE id = ?")?.query_row([id], |row| row.get(0))?;
        if mail != 0 && let Some(now) = changes::by_gmail(step, account, mail.cast_unsigned())? {
            shown = Some(now);
        }
        shown.map(|mut one| { one.hide(step, true)?; Ok(one.mail) }).into_iter().collect()
    }

    /// The person takes that back. Too late, and it gives nothing.
    pub fn keep(&mut self, account: u16, marker: &str, now: i64) -> Result<Vec<Mail>> {
        self.step(|step| {
            let row = step.prepare_cached("SELECT id, mail, length(raw) FROM outbox WHERE account = ? AND marker = ? AND wish = 2")?
                .query_row(params![account, marker], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?, row.get::<_, i64>(2)?))).optional()?;
            let Some((id, mail, long)) = row else { return Ok(vec![]) };
            if !bring_back(step, &Thrown(id, (long > 0).then_some((KEEP, 0))), now)? {
                return Ok(vec![]);
            }
            changes::by_gmail(step, account, mail.cast_unsigned())?.map(|mut one| { one.hide(step, false)?; Ok(one.mail) }).into_iter().collect()
        })
    }

    /// The mails that should have left by now, and the drafts that could not be saved, the oldest first.
    pub fn unsent(&self, now: i64) -> Result<Vec<Unsent>> {
        let mut all = self.0.prepare_cached("SELECT id, account, marker, substr(raw, 1, 65536), step = 4, wish = 1, trouble,
            wish = 0 AND (step IN (3, 5) OR (step = 4 AND trouble = '')) FROM outbox
            WHERE length(raw) > 0 AND (step = 4 AND wish IN (0, 1) OR wish = 0 AND step IN (0, 1, 2, 3, 5) AND after <= ?) ORDER BY id")?;
        all.query_map([now - HANGS], |row| {
            let headers = mime::headers(&row.get::<_, Vec<u8>>(3)?).0;
            let line = |name: &str| crate::message::words(mime::header(&headers, name));
            let to: Vec<String> = ["To", "Cc", "Bcc"].iter().flat_map(|name| crate::people::addresses(&line(name))).map(|(name, address)| if name.is_empty() { address } else { name }).collect();
            Ok(Unsent { id: row.get(0)?, account: row.get(1)?, marker: row.get(2)?, to: to.join(", "), subject: line("Subject"), stuck: row.get(4)?, draft: row.get(5)?, why: crate::worker::why(row.get::<_, String>(6)?.as_bytes()), uncertain: row.get(7)? })
        })?.collect()
    }

    /// The mail with this number in the outbox, as it would go over the net.
    pub fn outgoing_text(&self, id: i64) -> Result<Option<Vec<u8>>> {
        self.0.prepare_cached("SELECT raw FROM outbox WHERE id = ? AND length(raw) > 0")?.query_row([id], |row| row.get(0)).optional()
    }

    /// The mail of a draft as it would go over the net, if it was written here lately. Gmail may have an older text of it, or none.
    pub(crate) fn written(&self, mail: u32) -> Result<Option<Vec<u8>>> {
        self.0.prepare_cached("SELECT raw FROM outbox JOIN mails USING (account) WHERE mails.id = ? AND mail = gmail AND length(raw) > 0")?.query_row([mail], |row| row.get(0)).optional()
    }

    /// The marker of the mail in the outbox whose draft is this mail.
    pub fn marker_of(&self, mail: u32) -> Result<Option<String>> {
        self.0.prepare_cached("SELECT marker FROM outbox JOIN mails USING (account) WHERE mails.id = ? AND mail = gmail AND marker != ''")?.query_row([mail], |row| row.get(0)).optional()
    }

    /// The draft of the mail in the outbox with this marker.
    pub fn marked(&self, marker: &str) -> Result<Option<u32>> {
        self.0.prepare_cached("SELECT mails.id FROM outbox JOIN mails USING (account) WHERE marker = ? AND mail = gmail AND marker != ''")?.query_row([marker], |row| row.get(0)).optional()
    }

    /// The mail that stands where this one stood, which is not here any more. A draft gets another number with every new text, so its marker comes first. A mail
    /// that was sent or thrown away leaves its place to the newest one of its conversation on the same side of Trash and Spam. Where each mail is
    /// `apart`, only a draft has another one after it.
    pub fn heir(&self, was: &Mail, marker: &str, apart: bool) -> Result<Option<u32>> {
        if let Some(draft) = self.marked(marker)? && self.mail(draft)?.flags & GONE == 0 {
            return Ok(Some(draft));
        }
        let draft = if apart { DRAFT } else { 0 };
        if was.flags & draft != draft {
            return Ok(None);
        }
        self.0.prepare_cached("SELECT id FROM mails WHERE account = ?1 AND thread = ?2 AND flags & ?3 = 0 AND (flags & ?4 != 0) = ?5 AND flags & ?6 = ?6 ORDER BY date DESC, id DESC LIMIT 1")?
            .query_row(params![was.account, was.thread.cast_signed(), GONE, TRASH | SPAM, was.flags & (TRASH | SPAM) != 0, draft], |row| row.get(0)).optional()
    }

    /// When the mail of this draft leaves, in seconds since 1970, and whether it should have left and does not get any further.
    pub fn fate(&self, mail: u32) -> (Option<u32>, bool) {
        self.0.prepare_cached("SELECT CASE WHEN step IN (0, 1, 2) THEN after / 1000 END, step = 4 FROM outbox JOIN mails USING (account) WHERE mails.id = ? AND mail = gmail AND wish = 0")
            .and_then(|mut one| one.query_row([mail], |row| Ok((row.get(0)?, row.get(1)?)))).unwrap_or_default()
    }

    /// Whether a mail of this conversation should have left and does not get any further.
    pub fn hangs(&self, account: u16, thread: u64) -> Result<bool> {
        self.0.prepare_cached("SELECT EXISTS (SELECT 1 FROM outbox WHERE account = ?1 AND wish = 0 AND step = 4
            AND (thread = ?2 OR mail IN (SELECT gmail FROM mails WHERE account = ?1 AND thread = ?3)))")?.query_row(params![account, format!("{thread:x}"), thread.cast_signed()], |row| row.get(0))
    }
}

/// Adds a mail that was written here to the others, with this number and conversation at Gmail.
fn place(step: &Transaction, account: u16, raw: &[u8], (gmail, thread): (u64, u64), label: &str, now: i64) -> Result<Option<Mail>> {
    let text = crate::message::as_gmail(raw, gmail, thread, now);
    let (flags, labels) = changes::split(step, account, &[label.into()])?;
    let Some(mut new) = serde_json::from_str::<Message>(&text).ok().and_then(|mail| mail.read(account, flags, labels)) else { return Ok(None) };
    Ok(store::add(step, &mut new)?.then_some(new.mail))
}

/// Whether the text of this draft is newer here than at Gmail. Each change gives the draft another mail there, and the old one going is no news then.
pub(crate) fn is_changing(step: &Transaction, account: u16, gmail: u64) -> Result<bool> {
    step.prepare_cached("SELECT EXISTS (SELECT 1 FROM outbox WHERE account = ? AND mail = ? AND wish != 2 AND step IN (0, 1, 2, 4) AND known != version)")?.query_row(params![account, gmail.cast_signed()], |row| row.get(0))
}

/// Notes that a draft is no longer wanted, by its marker or by Gmail's number of its mail. Nothing when it is on its way already, or when nobody knows it and
/// `make` is not set.
pub(crate) fn throw(step: &Transaction, account: u16, marker: &str, gmail: u64, now: i64, make: bool) -> Result<Option<Thrown>> {
    let known: Option<(i64, u8, u8, i64)> = step.prepare_cached("SELECT id, step, wish, after FROM outbox WHERE account = ?1 AND (marker != '' AND marker = ?2 OR mail != 0 AND mail = ?3) ORDER BY id DESC LIMIT 1")?
        .query_row(params![account, marker, gmail.cast_signed()], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))).optional()?;
    match known {
        Some((id, 0 | 1 | 2 | 4, wish @ (SEND | KEEP), after)) => {
            step.execute("DELETE FROM postie_drafts WHERE id = ?", [id])?;
            step.prepare_cached("UPDATE outbox SET wish = 2, after = ? WHERE id = ?")?.execute([now + TAKE_BACK, id])?;
            Ok(Some(Thrown(id, Some((wish, after)))))
        }
        None if make && (gmail != 0 || !marker.is_empty()) => {
            step.prepare_cached("INSERT INTO outbox (account, after, marker, raw, thread, step, wish, untidy, mail) VALUES (?, ?, ?, x'', '', 6, 2, 1, ?)")?.execute(params![account, now + TAKE_BACK, marker, gmail.cast_signed()])?;
            Ok(Some(Thrown(step.last_insert_rowid(), None)))
        }
        _ => Ok(None),
    }
}

/// False when it is too late.
pub(crate) fn bring_back(step: &Transaction, thrown: &Thrown, now: i64) -> Result<bool> {
    let changed = match thrown {
        Thrown(id, Some((wish, after))) => step.prepare_cached("UPDATE outbox SET wish = ?, after = ? WHERE id = ? AND wish = 2 AND after > ?")?.execute(params![wish, after, id, now])?,
        Thrown(id, None) => step.prepare_cached("DELETE FROM outbox WHERE id = ? AND wish = 2 AND after > ?")?.execute([*id, now])?,
    };
    Ok(changed > 0)
}

/// Whether the person has thrown this draft away. Its mail can reach this Mac later than that.
pub(crate) fn is_away(step: &Transaction, account: u16, gmail: u64) -> Result<bool> {
    step.prepare_cached("SELECT EXISTS (SELECT 1 FROM outbox WHERE account = ? AND mail = ? AND wish = 2)")?.query_row(params![account, gmail.cast_signed()], |row| row.get(0))
}

/// The next mail that has something to do now.
pub(crate) fn next(step: &Transaction, account: u16, busy: &[i64], now: i64, all: &mut News) -> Result<Option<(Out, Ask)>> {
    let mut rows = step.prepare_cached("SELECT id, marker, thread, draft, step, at, first, untidy, version, known, after, wish, mail FROM outbox WHERE account = ? AND (step != 4 OR wish = 2) ORDER BY id")?;
    let rows = rows.query_map([account], |row| {
        let out = Out {
            id: row.get(0)?, marker: row.get(1)?, thread: row.get(2)?, draft: row.get(3)?, step: STEPS[usize::from(row.get::<_, u8>(4)?).min(6)],
            at: row.get(5)?, first: row.get(6)?, untidy: row.get(7)?, version: row.get(8)?, known: row.get(9)?, mail: row.get::<_, i64>(12)?.cast_unsigned(),
        };
        Ok((out, row.get::<_, i64>(10)?, row.get::<_, u8>(11)?))
    })?.collect::<Result<Vec<_>>>()?;
    for (mut out, after, wish) in rows {
        // One that was thrown away can be taken back until then.
        if busy.contains(&out.id) || wish == AWAY && now < after {
            continue;
        }
        if wish == AWAY && matches!(out.step, Step::New | Step::Making | Step::Ready | Step::Stuck) {
            // Nobody has looked yet whether Gmail has a draft of it.
            out.untidy |= out.step == Step::Making;
            out.step = Step::Tidy;
            out.leave(step, "", account, all)?;
        }
        let rested = |ms: i64| now >= out.at + ms;
        let ask = match out.step {
            Step::New if wish == KEEP || now >= after || after > now + SOON => Ask::Make,
            Step::Making if rested(3_000) => Ask::Find,
            Step::Ready if wish == SEND && now >= after => Ask::Send,
            Step::Ready if (wish == KEEP || after > now + SOON) && out.known != out.version && rested(3_000) => Ask::Change,
            // A lost answer may have left a second draft of it, or an older text in this one.
            Step::Ready if wish == KEEP && out.untidy && now >= out.first + changes::LATE && rested(1_000) => Ask::Leftovers,
            Step::Ready if wish == KEEP && !out.untidy && out.known == out.version && rested(REMEMBERED)
                && !step.query_row(&format!("SELECT EXISTS (SELECT 1 FROM {} WHERE id = ?)", Store::owned_drafts()), [out.id], |row| row.get::<_, bool>(0))? => {
                step.prepare_cached("DELETE FROM outbox WHERE id = ?")?.execute([out.id])?;
                continue;
            }
            Step::Sending if rested(2_000) => Ask::Look,
            Step::Gone if rested(1_000) => {
                let candidate = step.query_row("SELECT candidate FROM postie_confirmation WHERE id = ?", [out.id], |row| row.get(0)).optional()?;
                candidate.map_or(Ask::Proof, Ask::Confirm)
            }
            Step::Tidy if !out.draft.is_empty() && rested(1_000) => Ask::Remove,
            Step::Tidy if out.untidy && out.mail != 0 && !is_ours(out.mail) && rested(1_000) && !changes::has_folders(step, account)? => Ask::Which,
            Step::Tidy if out.untidy && now >= out.first + changes::LATE && rested(1_000) => Ask::Leftovers,
            _ => continue,
        };
        return Ok(Some((out, ask)));
    }
    Ok(None)
}

impl Out {
    fn save(&self, step: &Transaction, trouble: &str) -> Result<()> {
        step.prepare_cached("UPDATE outbox SET thread = ?, draft = ?, step = ?, at = ?, first = ?, untidy = ?, known = ?, trouble = ?, mail = ? WHERE id = ?")?
            .execute(params![self.thread, self.draft, self.step as u8, self.at, self.first, self.untidy, self.known, trouble, self.mail.cast_signed(), self.id]).map(|_| ())
    }

    /// Writes it down, or forgets it when nothing is left to do.
    fn leave(&self, step: &Transaction, trouble: &str, account: u16, all: &mut News) -> Result<()> {
        if self.step == Step::Tidy && !self.untidy && self.draft.is_empty() {
            // Gmail never had it, so Gmail will not say that it is gone.
            if is_ours(self.mail) {
                sync::gone(step, account, self.mail, all)?;
            }
            return step.prepare_cached("DELETE FROM outbox WHERE id = ?")?.execute([self.id]).map(|_| ());
        }
        self.save(step, trouble)
    }

    /// Gmail has sent it and knows it by this number, so the wait for an answer begins if the person asked for that.
    fn wait(&self, step: &Transaction, id: &str) -> Result<()> {
        let Some(gmail) = crate::message::number(id) else { return Ok(()) };
        step.prepare_cached("INSERT OR REPLACE INTO wait SELECT account, ?, remind FROM outbox WHERE id = ? AND remind > 0")?.execute(params![gmail.cast_signed(), self.id]).map(|_| ())
    }

    /// Writes down that the call is about to go out, and gives the call.
    pub fn begin(&self, step: &Transaction, ask: &Ask, now: i64) -> Result<Going> {
        let found = format!("drafts?q=rfc822msgid:{}", in_address(&self.marker));
        let raw = || step.prepare_cached("SELECT raw FROM outbox WHERE id = ?")?.query_row([self.id], |row| row.get::<_, Vec<u8>>(0)).map(Some);
        let thread = if self.thread.is_empty() { String::new() } else { format!(r#""threadId":"{}""#, self.thread) };
        Ok(match ask {
            Ask::Make => {
                Self { step: Step::Making, at: now, first: now, untidy: true, ..self.clone() }.save(step, "")?;
                (Method::Post, "drafts".into(), Some(format!(r#"{{"message":{{{thread}}}}}"#)), raw()?)
            }
            Ask::Change => {
                Self { at: now, first: now, untidy: true, ..self.clone() }.save(step, "")?;
                (Method::Put, format!("drafts/{}", self.draft), Some(format!(r#"{{"message":{{{thread}}}}}"#)), raw()?)
            }
            Ask::Send => {
                Self { step: Step::Sending, at: now, first: now, ..self.clone() }.save(step, "")?;
                // A changed mail goes along once more: a change whose answer was lost may still reach the draft, and bring an older text back.
                let raw = if self.version > 1 || self.known != self.version { raw()? } else { None };
                (Method::Post, "drafts/send".into(), Some(format!(r#"{{"id":"{}","message":{{{thread}}}}}"#, self.draft)), raw)
            }
            Ask::Find | Ask::Leftovers => (Method::Get, found, None, None),
            Ask::Look => (Method::Get, format!("drafts/{}?format=minimal", self.draft), None, None),
            // Such a one answers nothing, so its place for the conversation keeps where the next page begins.
            Ask::Which => (Method::Get, format!("drafts?maxResults=500&includeSpamTrash=true{}", if self.thread.is_empty() { String::new() } else { format!("&pageToken={}", self.thread) }), None, None),
            // The IMAP/Graph adapter looks up the exact sending journal entry. Gmail lists only IDs, so verify the header separately.
            Ask::Proof if changes::has_folders(step, step.query_row("SELECT account FROM outbox WHERE id = ?", [self.id], |row| row.get(0))?)? => (Method::Get, format!("threads/{}?format=minimal&of={}", self.thread, in_address(&self.marker)), None, None),
            Ask::Proof => (Method::Get, format!("messages?maxResults=2&labelIds=SENT&q=rfc822msgid:{}", in_address(&self.marker)), None, None),
            Ask::Confirm(id) => (Method::Get, format!("messages/{id}?format=metadata&metadataHeaders=Message-ID"), None, None),
            Ask::Remove => (Method::Delete, format!("drafts/{}", self.draft), None, None),
        })
    }

    /// Gmail has no draft of it any more, and the person still wants it.
    fn become_ours(&mut self, step: &Transaction, account: u16, before: u64) -> Result<()> {
        self.mail = OURS | self.id.cast_unsigned();
        step.prepare_cached("UPDATE mails SET gmail = ? WHERE account = ? AND gmail = ?")?.execute(params![self.mail.cast_signed(), account, before.cast_signed()])?;
        step.prepare_cached("UPDATE outbox SET mail = ? WHERE id = ?")?.execute([self.mail.cast_signed(), self.id]).map(|_| ())
    }

    /// The draft is this mail at Gmail now, and so it is here. It stays in the conversation that it began with, because the lists in memory do not move
    /// a mail from one to another. Each new text of it, and the mail when it is sent, comes into the one that Gmail names.
    fn renumber(&self, step: &Transaction, account: u16, before: u64, all: &mut News) -> Result<()> {
        if [0, before].contains(&self.mail) || changes::by_gmail(step, account, before)?.is_none() {
            return Ok(());
        }
        // The changes at Gmail can have brought the same draft before this answer came.
        sync::gone(step, account, self.mail, all)?;
        step.prepare_cached("UPDATE mails SET gmail = ? WHERE account = ? AND gmail = ?")?.execute(params![self.mail.cast_signed(), account, before.cast_signed()]).map(|_| ())
    }

    /// Gmail has sent it. It takes the place of its draft at once, and Gmail is asked for it all the same: mail to oneself is also new mail.
    fn arrive(&mut self, step: &Transaction, account: u16, mail: &Message, now: i64, all: &mut News) -> Result<()> {
        let Some(gmail) = crate::message::number(&mail.id) else { return Ok(()) };
        if let Some(draft) = changes::by_gmail(step, account, self.mail)?.filter(|one| one.mail.flags & DRAFT != 0) {
            sync::gone(step, account, draft.gmail, all)?;
        }
        self.mail = 0;
        let raw: Vec<u8> = step.prepare_cached("SELECT raw FROM outbox WHERE id = ?")?.query_row([self.id], |row| row.get(0))?;
        let thread = crate::message::number(&mail.thread_id).or(crate::message::number(&self.thread)).unwrap_or(gmail);
        if !raw.is_empty() && let Some(sent) = place(step, account, &raw, (gmail, thread), "SENT", now)? {
            all.new.push(sent.id);
            all.changed.push(sent);
            sync::fetch(step, account, gmail, -now, 0)?;
        }
        Ok(())
    }

    pub fn answer(mut self, step: &Transaction, ask: &Ask, reply: &Reply, now: i64, all: &mut News) -> Result<Option<Post>> {
        let still = step.prepare_cached("SELECT step, wish, account, mail FROM outbox WHERE id = ?")?
            .query_row([self.id], |row| Ok((row.get::<_, u8>(0)?, row.get::<_, u8>(1)?, row.get::<_, u16>(2)?, row.get::<_, i64>(3)?.cast_unsigned()))).optional()?;
        let Some((there, wish, account, shown)) = still else { return Ok(None) };
        // The person can have written on during the call.
        self.mail = shown;
        if self.step == Step::Tidy && there != Step::Tidy as u8 {
            // The person went on writing while the draft was on its way out. If it is gone, it is made again.
            if *ask == Ask::Remove && matches!(reply, Reply::Answer(200 | 204 | 404, _)) {
                step.prepare_cached("UPDATE outbox SET step = 0, draft = '' WHERE id = ?")?.execute([self.id])?;
                self.become_ours(step, account, shown)?;
            }
            return Ok(None);
        }
        let mut news = None;
        let mut trouble = String::new();
        let (before, at_before) = (self.step, self.at);
        self.at = now;
        match (ask, reply) {
            // Gmail never saw it, so everything is as before the call.
            (_, reply) if reply.is_refused_for_now() => (self.step, self.at) = (before, if *ask == Ask::Make || *ask == Ask::Send { at_before } else { now }),
            (Ask::Make, Reply::Answer(200, body)) => {
                let draft: Draft = serde_json::from_slice(body).unwrap_or_default();
                // Without a readable number the draft is looked for, as after a lost answer.
                (self.step, self.untidy) = if draft.id.is_empty() { (Step::Making, true) } else { (Step::Ready, self.untidy) };
                self.mail = crate::message::number(&draft.message.id).unwrap_or(shown);
                (self.draft, self.thread, self.known) = (draft.id, draft.message.thread_id, self.version);
            }
            // The conversation is gone, so the mail begins one of its own.
            (Ask::Make, Reply::Answer(404, _)) if !self.thread.is_empty() => (self.step, self.thread) = (Step::New, String::new()),
            (Ask::Change, Reply::Answer(200, body)) => {
                self.mail = crate::message::number(&serde_json::from_slice::<Draft>(body).unwrap_or_default().message.id).unwrap_or(shown);
                self.known = self.version;
            }
            (Ask::Change, _) if reply.is_lost() => (self.first, self.untidy) = (now, true),
            // Somebody threw the draft away elsewhere, but the person here goes on writing.
            (Ask::Change, Reply::Answer(404, _)) => {
                (self.step, self.draft) = (Step::New, String::new());
                self.become_ours(step, account, shown)?;
            }
            (Ask::Make, _) if reply.is_lost() => (self.step, self.first, self.untidy) = (Step::Making, now, true),
            (Ask::Send, _) if reply.is_lost() => (self.step, self.first) = (Step::Sending, now),
            (Ask::Send, Reply::Answer(200, body)) => {
                let mail: Message = serde_json::from_slice(body).unwrap_or_default();
                if crate::message::number(&mail.id).is_none_or(|id| id == 0) && !changes::has_folders(step, account)? {
                    (self.step, self.first) = (Step::Gone, now);
                } else {
                    self.wait(step, &mail.id)?;
                    self.arrive(step, account, &mail, now, all)?;
                    news = Some(Post::Sent(self.marker.clone()));
                    (self.step, self.draft) = (Step::Tidy, String::new());
                }
            }
            (Ask::Send, Reply::Answer(404, _)) => (self.step, self.first) = (Step::Gone, now),
            (Ask::Make | Ask::Change | Ask::Send, Reply::Answer(..500, body)) => {
                self.step = Step::Stuck;
                trouble = String::from_utf8_lossy(body).into_owned();
                news = match wish {
                    AWAY => None,
                    KEEP => Some(Post::Unkept(self.marker.clone(), trouble.clone())),
                    _ => Some(Post::Stuck(self.marker.clone(), trouble.clone())),
                };
            }
            // An answer that cannot be read says nothing about whether there is one.
            (Ask::Find, Reply::Answer(200, body)) => if let Ok(found) = serde_json::from_slice::<Drafts>(body) {
                self.step = Step::New;
                if let Some(draft) = found.drafts.into_iter().next() {
                    self.mail = crate::message::number(&draft.message.id).unwrap_or(shown);
                    (self.step, self.draft, self.thread) = (Step::Ready, draft.id, draft.message.thread_id);
                }
            },
            (Ask::Look, Reply::Answer(200, body)) if now >= self.first + LATE => {
                let draft = serde_json::from_slice::<Draft>(body).unwrap_or_default();
                self.step = if !self.draft.is_empty() && draft.id == self.draft { Step::Ready } else { Step::Gone };
            }
            (Ask::Look, Reply::Answer(404, _)) => self.step = Step::Gone,
            (Ask::Proof | Ask::Confirm(_), _) => {
                let mut confirmed = None;
                if let Reply::Answer(200, body) = reply {
                    match ask {
                        Ask::Proof => {
                            let page = serde_json::from_slice::<Thread>(body).unwrap_or_default();
                            let folders = changes::has_folders(step, account)?;
                            let mut matches = page.messages.into_iter().filter(|mail| !folders || mail.is_sent_copy());
                            if let Some(mail) = matches.next() && matches.next().is_none() && page.next.is_none()
                                && crate::message::number(&mail.id).is_some_and(|id| id != 0) {
                                if folders {
                                    confirmed = Some(mail);
                                } else {
                                    step.execute("INSERT OR REPLACE INTO postie_confirmation VALUES (?, ?)", params![self.id, mail.id])?;
                                }
                            }
                        }
                        Ask::Confirm(id) => {
                            let mail: Message = serde_json::from_slice(body).unwrap_or_default();
                            if mail.id == *id && mail.is_sent_copy() && mail.has_marker(&self.marker) {
                                confirmed = Some(mail);
                            }
                        }
                        _ => unreachable!(),
                    }
                }
                if let Some(mail) = confirmed {
                    self.wait(step, &mail.id)?;
                    self.arrive(step, account, &mail, now, all)?;
                    news = Some(Post::Sent(self.marker.clone()));
                    (self.step, self.draft) = (Step::Tidy, String::new());
                }
            }
            (Ask::Leftovers, Reply::Answer(200, body)) => {
                let found: Drafts = serde_json::from_slice(body).unwrap_or_default();
                match found.drafts.into_iter().find(|draft| draft.id != self.draft) {
                    // The mail is still being written, so the other draft goes a way of its own.
                    Some(draft) if self.step == Step::Ready => {
                        step.prepare_cached("INSERT INTO outbox (account, after, marker, raw, thread, draft, step, wish) SELECT account, 0, '', x'', '', ?, 6, 2 FROM outbox WHERE id = ?")?
                            .execute(params![draft.id, self.id])?;
                    }
                    Some(draft) => self.draft = draft.id,
                    // Changes whose answers were lost have come by now, maybe with an older text and after newer ones. So the last one goes once more.
                    None => (self.untidy, self.known) = (false, 0),
                }
            }
            (Ask::Which, Reply::Answer(200, body)) => {
                let found: Drafts = serde_json::from_slice(body).unwrap_or_default();
                let next = found.next.clone().unwrap_or_default();
                match found.drafts.into_iter().find(|draft| crate::message::number(&draft.message.id) == Some(self.mail)) {
                    Some(draft) => self.draft = draft.id,
                    None if !next.is_empty() => self.thread = next,
                    // Gmail has it no more, or somebody has changed it elsewhere, and then it is another one.
                    None => (self.mail, self.untidy) = (0, !self.marker.is_empty()),
                }
            }
            // Another page than the one that was asked for can be meant by now.
            (Ask::Which, Reply::Answer(400..500, _)) => self.thread = String::new(),
            // Without a marker nothing else can be left of it.
            (Ask::Remove, Reply::Answer(200 | 204 | 404, _)) => (self.draft, self.mail, self.untidy) = (String::new(), 0, self.untidy && !self.marker.is_empty()),
            _ => {}
        }
        if *ask == Ask::Look && self.step == Step::Sending && now >= self.first + LATE {
            self.step = Step::Gone;
        }
        if matches!(ask, Ask::Proof | Ask::Confirm(_)) {
            if self.step == Step::Gone && now >= self.first + SEARCH {
                (self.step, self.draft) = (Step::Stuck, String::new());
                news = Some(Post::Stuck(self.marker.clone(), String::new()));
            }
            if matches!(ask, Ask::Confirm(_)) || self.step != Step::Gone {
                step.execute("DELETE FROM postie_confirmation WHERE id = ?", [self.id])?;
            }
        }
        self.renumber(step, account, shown, all)?;
        self.leave(step, &trouble, account, all)?;
        Ok(news)
    }
}

/// Text as a part of an address.
pub(crate) fn in_address(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~@".contains(&b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scheduled_mail_says_when_it_leaves() {
        let path = std::env::temp_dir().join(format!("email-leaves-{}.db", std::process::id()));
        let mut store = Store::open(&path).unwrap();
        store.0.execute_batch("INSERT INTO accounts (id, name, address, color) VALUES (1, 'a', 'a@mail.example', 0)").unwrap();
        let written = |marker, thread| Written { account: 1, raw: b"B", marker, thread: Some(thread), old: false, remind: 0 };
        store.write(&written("a@mail.example", 0xab), Some(9_000_000)).unwrap();
        store.write(&written("b@mail.example", 0xab), Some(5_000_000)).unwrap();
        store.write(&written("c@mail.example", 0xcd), None).unwrap();
        let leaves = |thread, now| store.leaves(1, thread, now).unwrap();
        assert_eq!((leaves(0xab, 0), leaves(0xab, 6_000_000), leaves(0xab, 9_000_000)), (Some(5000), Some(9000), None));
        // A draft, and another conversation.
        assert_eq!((leaves(0xcd, 0), leaves(0xef, 0)), (None, None));
        drop(store);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_scheduled_mail_waits_while_it_is_changed() {
        let path = std::env::temp_dir().join(format!("email-held-{}.db", std::process::id()));
        let mut store = Store::open(&path).unwrap();
        store.0.execute_batch("INSERT INTO accounts (id, name, address, color) VALUES (1, 'a', 'a@mail.example', 0)").unwrap();
        let written = |raw: &'static [u8]| Written { account: 1, raw, marker: "a@mail.example", thread: None, old: false, remind: 0 };
        let id = store.write(&written(b"Whole"), Some(9_000_000)).unwrap().unwrap();
        // The person begins to change it, and half of the new text is saved.
        assert!(store.take_back(id).unwrap());
        assert_eq!(store.write(&written(b"Hal"), None).unwrap(), Some(id));
        let wish = |store: &Store| store.0.query_row("SELECT wish FROM outbox", [], |row| row.get::<_, u8>(0)).unwrap();
        assert_eq!((wish(&store), store.scheduled(0).unwrap().len(), store.unsent(99_000_000).unwrap().len()), (KEEP, 0, 0), "its time comes and nothing leaves");
        // A second word to hold it says that there is nothing to hold, which the app takes for too late. So it is said once.
        assert!(!store.take_back(id).unwrap());
        // The window closes before the time.
        let again = store.write(&written(b"Whole again"), Some(9_000_000)).unwrap();
        assert_eq!((again, wish(&store), store.scheduled(0).unwrap()), (Some(id), SEND, vec![(1, "a@mail.example".into(), 9_000_000)]));
        drop(store);
        ["", "-wal", "-shm"].iter().for_each(|end| drop(std::fs::remove_file(format!("{}{end}", path.display()))));
    }

    #[test]
    fn a_draft_is_found_again_after_every_new_text() {
        let path = std::env::temp_dir().join(format!("email-heir-{}.db", std::process::id()));
        let mut store = Store::open(&path).unwrap();
        store.0.execute_batch("INSERT INTO accounts (id, name, address, color) VALUES (1, 'a', 'a@mail.example', 0)").unwrap();
        let raw = |marker: &str, text: &str| format!("From: a@mail.example\r\nTo: b@mail.example\r\nSubject: Plan\r\nMessage-ID: <{marker}>\r\nContent-Type: text/html\r\n\r\n{text}").into_bytes();
        let mail = store.step(|db| place(db, 1, &raw("first@mail.example", "Hello"), (0xaa, 0xaa), "SENT", 1_000)).unwrap().unwrap();
        let mut save = |text: &str, now| {
            let id = store.write(&Written { account: 1, raw: &raw("mine@mail.example", text), marker: "mine@mail.example", thread: Some(0xaa), old: false, remind: 0 }, None).unwrap().unwrap();
            store.show(id, None, now).unwrap().last().unwrap().clone()
        };
        let (old, new) = (save("One", 10_000), save("One two", 20_000));
        assert_ne!(old.id, new.id);
        // The window still has the first one open, and nothing leads from that to its conversation.
        assert!(store.conversation(old.id).unwrap().is_empty());
        for apart in [false, true] {
            assert_eq!(store.heir(&old, "mine@mail.example", apart).unwrap(), Some(new.id));
            // One that came from Gmail had no marker before it was first saved here.
            assert_eq!(store.heir(&old, "", apart).unwrap(), Some(new.id));
        }
        assert!(store.body(new.id).unwrap().unwrap().contains("One two"));
        // Thrown away, it leaves its place to the rest of the conversation, unless each mail is on its own.
        store.throw_away(1, "mine@mail.example", None, 30_000).unwrap();
        assert_eq!(store.heir(&new, "mine@mail.example", false).unwrap(), Some(mail.id));
        assert_eq!(store.heir(&new, "mine@mail.example", true).unwrap(), None);
        // Taken back, it is there again.
        store.keep(1, "mine@mail.example", 31_000).unwrap();
        assert_eq!(store.heir(&old, "mine@mail.example", false).unwrap(), Some(new.id));
        // What was open in Trash is not followed by a mail outside of it.
        assert_eq!(store.heir(&Mail { flags: TRASH, ..old }, "", false).unwrap(), None);
        drop(store);
        ["", "-wal", "-shm"].iter().for_each(|end| drop(std::fs::remove_file(format!("{}{end}", path.display()))));
    }

    fn reply(store: &mut Store, wanted: Ask, answer: Reply, now: i64) -> Option<Post> {
        let mut news = News::default();
        let (out, ask) = store.step(|db| next(db, 1, &[], now, &mut news)).unwrap().unwrap();
        assert_eq!(ask, wanted);
        let (_, path, ..) = store.step(|db| out.begin(db, &ask, now)).unwrap();
        match &ask {
            Ask::Proof => assert!(path.contains("labelIds=SENT&q=rfc822msgid:mine@example.org")),
            Ask::Confirm(id) => assert_eq!(path, format!("messages/{id}?format=metadata&metadataHeaders=Message-ID")),
            _ => {}
        }
        store.step(|db| out.answer(db, &ask, &answer, now, &mut news)).unwrap()
    }

    fn pending() -> Store {
        let mut store = Store::open(std::path::Path::new(":memory:")).unwrap();
        store.0.execute_batch("INSERT INTO accounts (id, name, address, color) VALUES (1, 'Mailbox', 'person@example.org', 0)").unwrap();
        let raw = b"Message-ID: <mine@example.org>\r\nFrom: person@example.org\r\nTo: colleague@example.org\r\nSubject: Actual send\r\n\r\nPending mail";
        store.write(&Written { account: 1, raw, marker: "mine@example.org", thread: Some(0xab), old: false, remind: 0 }, Some(999_999)).unwrap().unwrap();
        let made = br#"{"id":"draft-1","message":{"id":"a1","threadId":"ab"}}"#;
        assert!(reply(&mut store, Ask::Make, Reply::Answer(200, made.to_vec()), 1_000_000).is_none());
        store
    }

    fn uncertain() -> Store {
        let mut store = pending();
        assert!(reply(&mut store, Ask::Send, Reply::Lost, 1_000_001).is_none());
        assert!(reply(&mut store, Ask::Look, Reply::Answer(404, vec![]), 1_003_001).is_none());
        store
    }

    #[test]
    fn recovery_needs_the_exact_sent_copy() {
        let mut store = uncertain();
        let candidate = || Reply::Answer(200, br#"{"messages":[{"id":"dd","threadId":"ab"}]}"#.to_vec());
        let exact = br#"{"id":"dd","threadId":"ab","labelIds":["SENT"],"payload":{"headers":[{"name":"Message-ID","value":"<mine@example.org>"}]}}"#;
        for (i, bad) in [
            String::from_utf8_lossy(exact).replace("mine@", "other@"),
            String::from_utf8_lossy(exact).replace("SENT", "DRAFT"),
            String::from_utf8_lossy(exact).replace("dd", "ee"),
            r#"{"id":"dd","threadId":"ab","labelIds":["SENT"]}"#.to_string(),
        ].iter().enumerate() {
            let now = 1_006_000 + 5_000 * i as i64;
            assert!(reply(&mut store, Ask::Proof, candidate(), now).is_none());
            assert!(reply(&mut store, Ask::Confirm("dd".into()), Reply::Answer(200, bad.as_bytes().to_vec()), now + 2_000).is_none());
            assert!(store.outgoing(1, "mine@example.org").unwrap().is_some());
        }
        assert!(reply(&mut store, Ask::Proof, candidate(), 1_030_000).is_none());
        assert_eq!(reply(&mut store, Ask::Confirm("dd".into()), Reply::Answer(200, exact.to_vec()), 1_032_000), Some(Post::Sent("mine@example.org".into())));
        assert!(store.outgoing(1, "mine@example.org").unwrap().is_none());
    }

    #[test]
    fn ambiguous_or_unavailable_proof_does_not_resend() {
        for answer in [
            Reply::Answer(200, br#"{"messages":[{"id":"aa"},{"id":"bb"}]}"#.to_vec()),
            Reply::Answer(200, br#"{"messages":[{"id":"aa","labelIds":["SENT"],"internalDate":"760000"}],"nextPageToken":"next"}"#.to_vec()),
            Reply::Answer(403, vec![]),
        ] {
            let mut store = uncertain();
            assert!(matches!(reply(&mut store, Ask::Proof, answer, 1_301_001), Some(Post::Stuck(_, _))));
            assert!(store.unsent(2_000_000).unwrap()[0].stuck);
            assert!(store.step(|db| next(db, 1, &[], 2_000_000, &mut News::default())).unwrap().is_none());
        }
    }

    #[test]
    fn a_normal_send_acknowledgement_finishes_delivery() {
        let mut store = pending();
        let sent = br#"{"id":"ee","threadId":"ab"}"#;
        assert_eq!(reply(&mut store, Ask::Send, Reply::Answer(200, sent.to_vec()), 1_000_003), Some(Post::Sent("mine@example.org".into())));
        assert!(store.outgoing(1, "mine@example.org").unwrap().is_none());
    }

    #[test]
    fn review_thread_activity_is_not_proof_of_this_send() {
        for candidate in [
            br#"{"messages":[{"id":"dd","labelIds":["SENT"],"internalDate":"760000"}]}"#.as_slice(),
            br#"{"messages":[{"id":"dd","threadId":"ab","labelIds":["SENT"]}]}"#.as_slice(),
        ] {
            let mut store = uncertain();
            assert!(reply(&mut store, Ask::Proof, Reply::Answer(200, candidate.to_vec()), 1_020_000).is_none());
            let other = br#"{"id":"dd","labelIds":["SENT"],"payload":{"headers":[{"name":"Message-ID","value":"<nearby@example.org>"}]}}"#;
            assert!(reply(&mut store, Ask::Confirm("dd".into()), Reply::Answer(200, other.to_vec()), 1_023_000).is_none());
            assert!(store.unsent(1_024_000).unwrap()[0].uncertain);
            let exact = br#"{"id":"ee","labelIds":["SENT"],"payload":{"headers":[{"name":"Message-ID","value":"<mine@example.org>"}]}}"#;
            assert!(reply(&mut store, Ask::Proof, Reply::Answer(200, br#"{"messages":[{"id":"ee"}]}"#.to_vec()), 1_120_000).is_none());
            assert_eq!(reply(&mut store, Ask::Confirm("ee".into()), Reply::Answer(200, exact.to_vec()), 1_123_000), Some(Post::Sent("mine@example.org".into())));
        }
    }

    #[test]
    fn review_minimal_thread_cannot_resolve_delivery() {
        let mut store = uncertain();
        let minimal = br#"{"messages":[{"id":"aa","labelIds":["SENT"]}]}"#;
        assert!(matches!(reply(&mut store, Ask::Proof, Reply::Answer(200, minimal.to_vec()), 1_303_000), Some(Post::Stuck(_, _))));
        let out = store.unsent(1_304_000).unwrap();
        assert!(out[0].uncertain && out[0].stuck);
    }

    #[test]
    fn unusable_acknowledgements_require_reconciliation() {
        let mut store = pending();
        assert!(reply(&mut store, Ask::Send, Reply::Answer(200, b"{}".to_vec()), 1_000_001).is_none());
        assert!(store.unsent(1_030_000).unwrap()[0].uncertain);
        assert!(reply(&mut store, Ask::Proof, Reply::Answer(200, b"{}".to_vec()), 1_040_000).is_none());
    }
}
