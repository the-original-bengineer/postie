//! Does what an agent asks for, inside the running app. It reads the mail on its own way into the store, which only looks, and leaves everything
//! that changes something to `App`.
use std::collections::HashSet;
use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use engine::changes::Action;
use engine::compose::{self, Letter, Origin, is_address, person, prefixed};
use engine::index::{BACK, DRAFT, FILES, FLAGGED, GONE, INBOX, LIST, PINNED, Row, SENT, SNOOZED, SPAM, TRASH, UNREAD, WAITS};
use engine::people::{addresses, groups};
use engine::place::Folder;
use engine::rich::{self, Line, Look, Piece};
use engine::store::{Account, Head, Store};
use engine::when;
use engine::worker::Paper;
use serde_json::{Map, Value, json};

use crate::{App, clock};

/// Everything that an agent can do with mail that is here. To throw away, to mark as spam and to move away for good are not among them.
pub const ALLOWED: [&str; 11] =
    ["archive", "move_to_inbox", "mark_read", "mark_unread", "flag", "unflag", "add_label", "remove_label", "snooze", "remind", "cancel_reminder"];
/// So many conversations at once. An agent that wants more asks again, and the person sees each step.
const MANY: usize = 50;
/// So many letters of a conversation at most. The newest mails get theirs first.
const LONG: usize = 40_000;
/// Of this size the list of what was done begins anew, and the one before is kept beside it.
const LOG: u64 = 512 << 10;

const NOBODY: &str = "There is no mail with this number here any more. Look for it again.";
const SLOW: &str = "Mailwoot did not answer in time. It may still have been done, so look before you try again.";

type Done<T> = Result<T, String>;

pub struct Desk {
    dir: PathBuf,
    store: Store,
    app: Arc<dyn App>,
}

fn broken(trouble: impl std::fmt::Display) -> String {
    format!("The mail cannot be read right now: {trouble}")
}

/// What was given with this name, or nothing where it was left out. Something of another kind is a mistake, and the agent hears of it.
fn given<'a, T>(all: &'a Map<String, Value>, name: &str, read: impl FnOnce(&'a Value) -> Option<T>) -> Done<Option<T>> {
    match all.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => read(value).map(Some).ok_or_else(|| format!("\"{name}\" is not what this needs.")),
    }
}

fn text<'a>(all: &'a Map<String, Value>, name: &str) -> Done<&'a str> {
    Ok(given(all, name, Value::as_str)?.unwrap_or_default().trim())
}

fn number(value: &Value) -> Option<u32> {
    value.as_u64().and_then(|n| u32::try_from(n).ok())
}

/// Somebody who says themselves that they read no answers.
fn is_robot(from: &str) -> bool {
    addresses(from).first().is_some_and(|(_, address)| {
        let name: String = address.split('@').next().unwrap_or_default().to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect();
        ["noreply", "donotreply", "nepasrepondre", "mailerdaemon", "postmaster", "bounce"].iter().any(|one| name.contains(one))
    })
}

/// Plain text as the window for writing has it, so that a draft opens there as if it had been typed.
fn paragraphs(text: &str) -> String {
    let lines: Vec<Line> = text.trim().lines().map(|line| {
        let line = line.trim_end();
        Line { pieces: if line.is_empty() { vec![] } else { vec![Piece::Text(line.into(), Look::default())] }, ..Line::default() }
    }).collect();
    rich::to_html(&lines)
}

/// The first `most` letters, and whether there are more.
fn cut(text: &str, most: usize) -> (&str, bool) {
    text.char_indices().nth(most).map_or((text, false), |(at, _)| (&text[..at], true))
}

impl Desk {
    pub fn open(dir: &Path, app: Arc<dyn App>) -> Done<Self> {
        Ok(Self { dir: dir.into(), store: Store::open(&dir.join("mail.db")).map_err(broken)?, app })
    }

    pub fn call(&self, tool: &str, given: &Value) -> Done<Value> {
        if !self.app.is_open() {
            return Err("The person has not let agents in. They can do that in Mailwoot, under Settings, General, Agent.".into());
        }
        let none = Map::new();
        let given = match given {
            Value::Null => &none,
            Value::Object(given) => given,
            _ => return Err("This needs its arguments by name.".into()),
        };
        match tool {
            "list_accounts" => self.accounts(),
            "list_conversations" => self.list(given),
            "search_mail" => self.search(given),
            "read_conversation" => self.read(given),
            "awaiting_reply" => self.awaiting(given),
            "organise" => self.organise(given),
            "undo" => self.undo(),
            "write_draft" => self.write(given),
            _ => Err(format!("There is no tool called {tool}.")),
        }
    }

    /// Writes down what an agent changed, for the person: when, what, and with which mails. Nothing of what a mail says is in it.
    fn note(&self, what: &str) {
        let file = self.dir.join("agent.log");
        if file.metadata().is_ok_and(|now| now.len() > LOG) {
            let _ = std::fs::rename(&file, self.dir.join("agent.log.old"));
        }
        let _ = OpenOptions::new().create(true).append(true).open(file).and_then(|mut log| writeln!(log, "{}  {what}", clock::written(when::now())));
    }

    fn owners(&self) -> Done<Vec<Account>> {
        self.store.accounts().map_err(broken)
    }

    fn account(&self, given: &Map<String, Value>) -> Done<Option<Account>> {
        let wanted = text(given, "account")?;
        if wanted.is_empty() {
            return Ok(None);
        }
        let mut all = self.owners()?;
        let known = all.iter().map(|one| one.address.clone()).collect::<Vec<_>>().join(", ");
        let place = all.iter().position(|one| one.address.eq_ignore_ascii_case(wanted)).ok_or_else(|| format!("There is no account {wanted}. These are here: {known}"))?;
        Ok(Some(all.swap_remove(place)))
    }

    fn limit(given_: &Map<String, Value>) -> Done<usize> {
        Ok(given(given_, "limit", number)?.map_or(25, |n| n.clamp(1, 100) as usize))
    }

    fn accounts(&self) -> Done<Value> {
        let index = self.store.load(false).map_err(broken)?;
        let unread = index.unread();
        let all = self.owners()?.into_iter().map(|own| {
            let labels: Vec<String> = self.store.labels(own.id).map_err(broken)?.into_iter().map(|label| label.2).collect();
            let service = own.service().to_string();
            Ok(json!({ "account": own.address, "name": own.name, "service": service, "unread": unread.get(usize::from(own.id)).copied().unwrap_or(0), "labels": labels }))
        });
        Ok(json!({ "now": clock::written(when::now()), "accounts": all.collect::<Done<Vec<_>>>()? }))
    }

    /// One conversation, shown by one of its mails.
    fn line(&self, row: &Row, owners: &[Account]) -> Done<Value> {
        let (mail, head) = (self.store.mail(row.mail).map_err(broken)?, self.store.head(row.mail).map_err(broken)?);
        let has = |flag: u16| row.flags & flag != 0;
        let files: Vec<&str> = head.files.lines().collect();
        let mut line = json!({
            "mail": mail.id, "account": address(owners, mail.account), "from": head.from, "to": groups(&head.to).map_or(&*head.to, |[to, ..]| to), "subject": head.subject,
            "date": clock::written(mail.date), "messages": row.count.max(1), "begins": head.preview,
        });
        let more = [("unread", UNREAD), ("flagged", FLAGGED), ("pinned", PINNED), ("in_inbox", INBOX), ("snoozed", SNOOZED), ("back_from_snooze", BACK), ("reminder_set", WAITS), ("has_draft", DRAFT), ("newsletter", LIST)];
        // Only what is so is said, which keeps a long list short.
        more.iter().filter(|(_, flag)| has(*flag)).for_each(|(name, _)| line[*name] = true.into());
        if !files.is_empty() {
            line["files"] = files.into();
        }
        Ok(line)
    }

    fn lines(&self, rows: &[Row], limit: usize) -> Done<Value> {
        let owners = self.owners()?;
        let shown = rows.iter().take(limit).map(|row| self.line(row, &owners)).collect::<Done<Vec<_>>>()?;
        Ok(json!({ "conversations": shown, "shown": rows.len().min(limit), "of": rows.len() }))
    }

    fn list(&self, given: &Map<String, Value>) -> Done<Value> {
        let (account, limit, name) = (self.account(given)?, Self::limit(given)?, text(given, "folder")?);
        let folder = match Folder::named(if name.is_empty() { "inbox" } else { name }) {
            Some(Folder::Trash | Folder::Spam) => return Err("Trash and Spam are not open to agents.".into()),
            Some(folder) => folder,
            None => {
                let own = account.as_ref().ok_or_else(|| format!("There is no folder {name}. For a label also give its account."))?;
                Folder::Label(self.label(own.id, name)?)
            }
        };
        let mut index = self.store.load(false).map_err(broken)?;
        let rows = index.place(&folder.filter(account.map(|own| own.id), when::midnight(when::now(), 0)));
        self.lines(&rows, limit)
    }

    fn search(&self, given: &Map<String, Value>) -> Done<Value> {
        let (account, limit, query) = (self.account(given)?, Self::limit(given)?, text(given, "query")?);
        if query.is_empty() {
            return Err("There is nothing to search for. Give a \"query\".".into());
        }
        let mut found = self.app.find(query, account.map(|own| own.id)).ok_or(SLOW)?;
        let index = self.store.load(false).map_err(broken)?;
        // The app may know of a mail that came after this index was read.
        found.retain(|mail| (*mail as usize) < index.len() && index.flags(*mail) & (GONE | TRASH | SPAM) == 0);
        found.sort_by_key(|mail| std::cmp::Reverse(index.date(*mail)));
        let mut seen = HashSet::new();
        found.retain(|mail| seen.insert(index.thread(*mail)));
        // The mail that was found stands for its conversation, not the newest one.
        let row = |mail: &u32| {
            let all = index.conversation(*mail);
            let near = all.iter().map(|one| index.flags(*one)).filter(|flags| flags & (GONE | TRASH | SPAM) == 0);
            let (count, flags) = near.fold((0_u16, 0), |(count, all), flags| (count.saturating_add(1), all | flags));
            Row { mail: *mail, count, flags, thread: index.thread(*mail) }
        };
        let rows: Vec<Row> = found.iter().take(limit).map(row).collect();
        let mut answer = self.lines(&rows, limit)?;
        answer["of"] = found.len().into();
        Ok(answer)
    }

    /// The mails of a conversation outside of Trash and Spam, oldest first.
    fn conversation(&self, mail: u32) -> Done<Vec<(engine::index::Mail, Head)>> {
        let mut all = self.store.conversation(mail).map_err(broken)?;
        all.retain(|(one, _)| one.flags & (GONE | TRASH | SPAM) == 0);
        if all.is_empty() { Err(NOBODY.into()) } else { Ok(all) }
    }

    fn read(&self, given_: &Map<String, Value>) -> Done<Value> {
        let mail = given(given_, "mail", number)?.ok_or("Which one? Give its \"mail\".")?;
        let files = given(given_, "files", Value::as_bool)?.unwrap_or(false);
        let (mails, owners) = (self.conversation(mail)?, self.owners()?);
        let (mut left, mut all) = (LONG, vec![]);
        for (one, head) in mails.iter().rev() {
            let body = self.store.body(one.id).map_err(broken)?;
            let whole = body.as_ref().map_or_else(|| head.preview.clone(), |html| compose::plain(html).replace("\r\n", "\n"));
            let (said, is_cut) = cut(whole.trim(), left);
            left -= said.chars().count();
            let [to, cc] = groups(&head.to).map_or([&*head.to, ""], |[to, cc, _]| [to, cc]);
            let mut letter = json!({ "mail": one.id, "from": head.from, "to": to, "date": clock::written(one.date), "subject": head.subject, "text": said });
            if !cc.is_empty() {
                letter["cc"] = cc.into();
            }
            for (name, is_so) in [
                ("sent_by_the_person", one.flags & SENT != 0), ("draft", one.flags & DRAFT != 0), ("unread", one.flags & UNREAD != 0), ("cut", is_cut),
                ("only_first_words_on_this_mac", body.is_none()), ("sender_could_not_be_confirmed", self.store.is_unproven(one.id)),
            ] {
                if is_so {
                    letter[name] = true.into();
                }
            }
            if one.flags & FILES != 0 || !head.files.is_empty() {
                letter["files"] = head.files.lines().collect::<Vec<_>>().into();
            }
            if files {
                let mut words = Map::new();
                for (name, inside) in self.store.words_of_files(one.id).map_err(broken)? {
                    let (inside, _) = cut(&inside, left);
                    left -= inside.chars().count();
                    words.insert(name, inside.into());
                }
                letter["inside_files"] = words.into();
            }
            all.push(letter);
        }
        all.reverse();
        Ok(json!({ "account": address(&owners, mails[0].0.account), "mails": all }))
    }

    fn awaiting(&self, given_: &Map<String, Value>) -> Done<Value> {
        let days = given(given_, "days", number)?.unwrap_or(14).clamp(1, 90);
        let (account, limit) = (self.account(given_)?, Self::limit(given_)?);
        let mut index = self.store.load(false).map_err(broken)?;
        let since = when::midnight(when::now(), 0).saturating_sub(days * 86_400);
        let mut filter = Folder::Inbox.filter(account.map(|own| own.id), 0);
        filter.since = since;
        let mut rows = vec![];
        for row in index.place(&filter) {
            let mails = self.store.conversation(row.mail).map_err(broken)?;
            let last = mails.iter().rev().find(|(one, _)| one.flags & (GONE | TRASH | SPAM | DRAFT) == 0);
            if let Some((last, head)) = last
                && last.flags & (SENT | LIST) == 0
                && !is_robot(&head.from)
            {
                rows.push(Row { mail: last.id, ..row });
            }
        }
        self.lines(&rows, limit)
    }

    fn label(&self, account: u16, name: &str) -> Done<u32> {
        let all = self.store.labels(account).map_err(broken)?;
        let known = all.iter().map(|label| label.2.clone()).collect::<Vec<_>>().join(", ");
        let found = all.iter().find(|label| label.2 == name).or_else(|| all.iter().find(|label| label.2.eq_ignore_ascii_case(name)));
        found.map(|label| label.0).ok_or_else(|| format!("This account has no label {name}. It has: {}", if known.is_empty() { "none" } else { &known }))
    }

    fn until(given: &Map<String, Value>) -> Done<u32> {
        let (typed, now) = (text(given, "until")?, when::now());
        let time = clock::read(typed).ok_or("Until when? Give \"until\" as local time, such as 2026-12-28T09:00.")?;
        if time <= now {
            return Err(format!("{typed} is over. It is {} now.", clock::written(now)));
        }
        Ok(time)
    }

    fn organise(&self, given_: &Map<String, Value>) -> Done<Value> {
        let mails = given(given_, "mails", |all| all.as_array()?.iter().map(number).collect::<Option<Vec<u32>>>())?.unwrap_or_default();
        let name = text(given_, "action")?;
        if mails.is_empty() || mails.len() > MANY {
            return Err(format!("Give between 1 and {MANY} numbers in \"mails\"."));
        }
        if !ALLOWED.contains(&name) {
            return Err(format!("Agents cannot do \"{name}\" here. They can do: {}", ALLOWED.join(", ")));
        }
        let (mut subjects, mut accounts, mut seen, mut each) = (vec![], HashSet::new(), HashSet::new(), vec![]);
        for mail in mails {
            let one = self.store.mail(mail).ok().filter(|one| one.flags & GONE == 0).ok_or_else(|| format!("{NOBODY} It was {mail}, and nothing was done."))?;
            if one.flags & (TRASH | SPAM) != 0 {
                return Err(format!("Mail {mail} lies in Trash or Spam, where only the person can change something. Nothing was done."));
            }
            accounts.insert(one.account);
            // Two mails of one conversation are one thing to do.
            if seen.insert((one.account, one.thread)) {
                subjects.push(self.store.head(mail).map_err(broken)?.subject);
                each.push(mail);
            }
        }
        let label = || {
            let mut all = accounts.iter();
            let (Some(account), None) = (all.next(), all.next()) else { return Err("A label belongs to one account. Do this for the mails of each account by themselves.".to_string()) };
            let wanted = text(given_, "label")?;
            if wanted.is_empty() { Err("Which one? Give a \"label\".".into()) } else { self.label(*account, wanted) }
        };
        let action = match name {
            "archive" => Action::Archive,
            "move_to_inbox" => Action::Inbox,
            "mark_read" => Action::Read,
            "mark_unread" => Action::Unread,
            "flag" => Action::Flag,
            "unflag" => Action::Unflag,
            "add_label" => Action::Label(label()?),
            "remove_label" => Action::Unlabel(label()?),
            "snooze" => Action::Snooze(Self::until(given_)?),
            "remind" => Action::Remind(Self::until(given_)?),
            _ => Action::Unremind,
        };
        if !self.app.act(&each, action) {
            self.note(&format!("{name}, not known whether it was done: {each:?}"));
            return Err(SLOW.into());
        }
        self.note(&format!("{name}: {each:?}"));
        Ok(json!({ "done": name, "conversations": subjects, "can_be_undone": action != Action::Read }))
    }

    fn undo(&self) -> Done<Value> {
        if !self.app.undo() {
            return Err("There is nothing of yours to take back.".into());
        }
        self.note("undo");
        Ok(json!({ "done": "The last change was taken back." }))
    }

    fn write(&self, given_: &Map<String, Value>) -> Done<Value> {
        let body = text(given_, "body")?;
        if body.is_empty() {
            return Err("There is no text. Give a \"body\".".into());
        }
        let people = |name: &str| -> Done<Vec<String>> {
            let all = given(given_, name, |all| all.as_array()?.iter().map(|one| one.as_str().map(String::from)).collect::<Option<Vec<String>>>())?.unwrap_or_default();
            match all.iter().find(|one| !is_address(one)) {
                Some(wrong) => Err(format!("\"{wrong}\" in \"{name}\" is no address that can be written to.")),
                None => Ok(all.iter().flat_map(|one| addresses(one)).map(|(name, address)| person(&name, &address)).collect()),
            }
        };
        let (mut to, mut cc, mut subject) = (people("to")?, people("cc")?, text(given_, "subject")?.to_string());
        let owners = self.owners()?;
        let answered = match given(given_, "reply_to", number)? {
            Some(mail) => {
                // Whoever names the draft or an own mail means the conversation. Its newest mail that is there to be answered is the one.
                let mails = self.conversation(mail)?;
                let one = mails.iter().find(|(one, _)| one.id == mail && one.flags & DRAFT == 0).or_else(|| mails.iter().rev().find(|(one, _)| one.flags & DRAFT == 0));
                Some(one.ok_or("This is a draft itself, and there is no mail in its conversation to answer.")?.0.clone())
            }
            None => None,
        };
        let own = match (&answered, self.account(given_)?) {
            (Some(mail), _) => owners.iter().find(|one| one.id == mail.account).ok_or(NOBODY)?.clone(),
            (None, Some(own)) => own,
            (None, None) if owners.len() == 1 => owners[0].clone(),
            (None, None) => return Err(format!("From which address? Give an \"account\": {}", owners.iter().map(|one| &*one.address).collect::<Vec<_>>().join(", "))),
        };
        let writer = self.app.writer(&own.address).ok_or(SLOW)?;
        let mut html = paragraphs(body) + &writer.signature;
        let mut origin: Option<Origin> = None;
        if let Some(mail) = &answered {
            let from = self.app.origin(mail.id).ok_or("The mail that is answered could not be fetched from its mail service. Try again when this Mac is online.")?;
            let all = given(given_, "reply_all", Value::as_bool)?.unwrap_or(false);
            let mine: Vec<&str> = owners.iter().map(|one| &*one.address).collect();
            let (first, others) = from.answer(&mine, all);
            // Whom the agent names comes on top of whom the mail itself names.
            to.splice(0..0, Some(first).filter(|line| !line.is_empty()));
            cc.splice(0..0, Some(others).filter(|line| !line.is_empty()));
            subject = prefixed(&from.subject, "Re:");
            if writer.quotes {
                let older = self.store.body(mail.id).map_err(broken)?.unwrap_or_default();
                html += &format!("{}{}", rich::GAP, rich::quoted(&from, &when::in_full(mail.date), &older));
            }
            origin = Some(from);
        }
        if to.is_empty() {
            return Err("To whom? Give \"to\" or \"reply_to\".".into());
        }
        if subject.is_empty() {
            return Err("What is it about? Give a \"subject\".".into());
        }
        cc.extend(Some(writer.cc).filter(|line| !line.is_empty()));
        let (to, cc) = (to.join(", "), cc.join(", "));
        let letter = Letter { from: person(&writer.name, &own.address), to: to.clone(), cc: cc.clone(), bcc: writer.bcc.clone(), subject: subject.clone(), html, origin, ..Letter::default() };
        let marker = self.app.marker(&own.address);
        let raw = letter.raw(&marker, when::now());
        let paper = Paper { account: own.id, marker: marker.clone(), raw, thread: answered.as_ref().map(|mail| mail.thread), old: false, from: None, remind: 0 };
        if !self.app.draft(paper) {
            self.note(&format!("write_draft, not known whether it was saved: to {to}"));
            return Err(SLOW.into());
        }
        self.note(&format!("write_draft: to {to}"));
        let mut done = json!({ "done": "Saved as a draft. It was not sent.", "account": own.address, "to": to, "subject": subject });
        for (name, line) in [("cc", cc), ("bcc", writer.bcc)] {
            if !line.is_empty() {
                done[name] = line.into();
            }
        }
        if let Some(mail) = self.draft_with(&marker) {
            done["mail"] = mail.into();
        }
        Ok(done)
    }

    /// The number of the draft with this marker, if it stands in the lists already.
    fn draft_with(&self, marker: &str) -> Option<u32> {
        let mut index = self.store.load(true).ok()?;
        let drafts = index.place(&Folder::Drafts.filter(None, 0));
        drafts.iter().take(50).map(|row| row.mail).find(|mail| self.store.marker_of(*mail).ok().flatten().as_deref() == Some(marker))
    }
}

fn address(owners: &[Account], id: u16) -> &str {
    owners.iter().find(|one| one.id == id).map_or("", |one| &one.address)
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
    fn a_text_goes_in_as_text() {
        let html = paragraphs("Hi <b>Ana</b> & co,\n\nSee you.\n");
        assert!(html.contains("Hi &lt;b&gt;Ana&lt;/b&gt; &amp; co,") && html.contains("See you."), "{html}");
    }

    #[test]
    fn cuts_between_letters() {
        assert_eq!((cut("añb", 2), cut("añb", 3), cut("añb", 0)), (("añ", true), ("añb", false), ("", true)));
    }
}
