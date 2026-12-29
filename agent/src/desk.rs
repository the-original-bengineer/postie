//! Does what an agent asks for, inside the running app. It reads the mail on its own way into the store, which only looks, and leaves everything
//! that changes something to `App`.
use std::collections::HashSet;
use std::hash::Hasher as _;
use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use engine::changes::Action;
use engine::compose::{self, Letter, Origin, is_address, person, prefixed};
use engine::index::{BACK, DRAFT, FILES, FLAGGED, Filter, GONE, INBOX, Index, LIST, PINNED, Row, SENT, SNOOZED, SPAM, TRASH, UNREAD, WAITS};
use engine::people::{addresses, groups};
use engine::place::Folder;
use engine::rich::{self, Line, Look, Piece};
use engine::store::{Account, Head, Store};
use engine::when;
use engine::outbox::DraftRevision;
use engine::worker::{Paper, Receipt};
use serde_json::{Map, Value, json};

use crate::brief::{self, Brief, Fact};
use crate::calls::Call;
use crate::calls::asked;
use crate::calls::letter;
use crate::calls::recap::{self, Recap};
use crate::free::{self, Wish};
use crate::needs::{self, Group, Needs, Note, Wants};
use crate::promises;
use crate::rest::Rest;
use crate::{App, agreed, calls, chase, clock, style};

/// Everything that an agent can do with mail that is here. To throw away, to mark as spam and to move away for good are not among them.
pub const ALLOWED: [&str; 11] =
    ["archive", "move_to_inbox", "mark_read", "mark_unread", "flag", "unflag", "add_label", "remove_label", "snooze", "remind", "cancel_reminder"];
/// So many conversations at once. An agent that wants more asks again, and the person sees each step.
const MANY: usize = 50;
/// So many letters of a conversation at most. The newest mails get theirs first.
const LONG: usize = 40_000;
/// So many drafts of agents are remembered, for those who want one of them changed.
const DRAFTS: usize = 200;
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

/// Whether somebody of this company wrote in the conversation, or was written to.
fn is_with(all: &[(engine::index::Mail, Head)], place: &str) -> bool {
    all.iter().any(|(_, head)| addresses(&head.from).iter().chain(&addresses(&head.to)).any(|(_, address)| engine::firms::place(address).as_deref() == Some(place)))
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

/// Until when something is wanted. A day alone lasts until the evening.
fn until(day: &str) -> Option<u32> {
    let day = day.trim();
    clock::read(&if day.contains(['T', ' ']) { day.to_string() } else { format!("{day}T18:00") })
}

/// Tells one text from another. Spaces and line ends do not count, because a mail service may set them anew.
fn mark(text: &str) -> u64 {
    // It has to give the same in the next version of the app, which the hashes of Rust do not promise.
    struct Fnv(u64);
    impl std::hash::Hasher for Fnv {
        fn finish(&self) -> u64 {
            self.0
        }
        fn write(&mut self, bytes: &[u8]) {
            bytes.iter().for_each(|byte| self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3));
        }
    }
    let mut all = Fnv(0xcbf2_9ce4_8422_2325);
    text.split_whitespace().for_each(|word| all.write(word.as_bytes()));
    all.finish()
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

/// The addresses of whoever is to come.
fn guests(given_: &Map<String, Value>) -> Done<Vec<String>> {
    let all: Vec<String> = given(given_, "guests", Value::as_array)?.into_iter().flatten().filter_map(Value::as_str).map(|one| one.trim().to_string()).collect();
    if all.len() > 50 {
        return Err("That are more than 50 guests.".into());
    }
    match all.iter().find(|one| !is_address(one)) {
        Some(one) => Err(format!("{one} is no email address.")),
        None => Ok(all),
    }
}

impl Desk {
    pub fn open(dir: &Path, app: Arc<dyn App>) -> Done<Self> {
        Ok(Self { dir: dir.into(), store: Store::open(&dir.join("mail.db")).map_err(broken)?, app })
    }

    /// `alone` says that the app has started the agent by itself and nobody watches.
    pub fn call(&self, tool: &str, given: &Value, alone: bool) -> Done<Value> {
        if !self.app.is_open() {
            return Err("The person has not let agents in. They can do that in Mailwoot, under Settings, Claude and ChatGPT.".into());
        }
        let none = Map::new();
        let given = match given {
            Value::Null => &none,
            Value::Object(given) => given,
            _ => return Err("This needs its arguments by name.".into()),
        };
        let _snapshot = self.store.assistant_snapshot().map_err(broken)?;
        match tool {
            "list_accounts" => self.accounts(),
            "list_conversations" => self.list(given),
            "search_mail" => self.search(given),
            "read_conversation" => self.read(given),
            "awaiting_reply" => self.awaiting(given),
            "what_is_open" => self.before(),
            "sort_needs" => self.sort(given),
            "sent_lately" => self.sent_lately(given),
            "note_promises" => self.promises(given),
            "free_times" => self.free(given),
            "propose_invite" => self.propose(given),
            "read_client" => self.client(),
            "note_agreed" => self.agree(given),
            "note_stand" => self.stand(given),
            "search_calls" => self.calls(given),
            "read_past_call" => self.past_call(given),
            "read_call" => self.call_said(given),
            "save_call_summary" => self.call_summary(given),
            "save_call_recap" => self.call_recap(given),
            "save_promised_mail" => self.promised_mail(given),
            "read_meeting" => self.meeting(),
            "save_meeting_brief" => self.brief(given),
            "writing_style" => self.style(given),
            "save_writing_style" => self.note_style(given),
            "organise" => self.organise(given),
            "undo" => self.undo(),
            "write_draft" if alone => self.may_answer(given).and_then(|()| self.write(given, None, true)).map(|(done, _)| done),
            "write_draft" => self.write(given, None, false).map(|(done, _)| done),
            "change_draft" => self.change(given),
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
        let index = self.store.assistant_index().map_err(broken)?;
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
        if !self.store.assistant_can_read(row.mail).map_err(broken)? { return Err(NOBODY.into()); }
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
        if ["needs you", "needs_you"].contains(&&*name.to_lowercase()) {
            return self.needs(account.as_ref(), limit, false);
        }
        if ["follow up", "follow_up"].contains(&&*name.to_lowercase()) {
            return self.needs(account.as_ref(), limit, true);
        }
        if ["set aside", "set_aside"].contains(&&*name.to_lowercase()) {
            return self.set_aside(account.as_ref(), limit);
        }
        let folder = match Folder::named(if name.is_empty() { "inbox" } else { name }) {
            Some(Folder::Trash | Folder::Spam) => return Err("Trash and Spam are not open to agents.".into()),
            Some(folder) => folder,
            None => {
                let own = account.as_ref().ok_or_else(|| format!("There is no folder {name}. For a label also give its account."))?;
                Folder::Label(self.label(own.id, name)?)
            }
        };
        let mut index = self.store.assistant_index().map_err(broken)?;
        let rows = index.place(&folder.filter(account.map(|own| own.id), when::midnight(when::now(), 0)));
        self.lines(&rows, limit)
    }

    fn search(&self, given: &Map<String, Value>) -> Done<Value> {
        let (account, limit, query) = (self.account(given)?, Self::limit(given)?, text(given, "query")?);
        if query.is_empty() {
            return Err("There is nothing to search for. Give a \"query\".".into());
        }
        let mut found = self.app.find(query, account.map(|own| own.id)).ok_or(SLOW)?;
        let index = self.store.assistant_index().map_err(broken)?;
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

    /// The messages that this assistant is allowed to read, oldest first.
    fn conversation(&self, mail: u32) -> Done<Vec<(engine::index::Mail, Head)>> {
        let all = self.store.assistant_conversation(mail).map_err(broken)?;
        if all.is_empty() { Err(NOBODY.into()) } else { Ok(all) }
    }

    fn read(&self, given_: &Map<String, Value>) -> Done<Value> {
        let mail = given(given_, "mail", number)?.ok_or("Which one? Give its \"mail\".")?;
        self.whole(mail, given(given_, "files", Value::as_bool)?.unwrap_or(false))
    }

    /// What the person has before them, with the open conversation as a whole.
    fn before(&self) -> Done<Value> {
        let mut before = self.app.before().ok_or(SLOW)?;
        before.picked.retain(|mail| self.store.assistant_can_read(*mail).unwrap_or(false));
        let mut answer = json!({ "list": before.place, "now": clock::written(when::now()) });
        match before.open {
            // A draft or a thrown away mail can be open too, and then there is nothing to give.
            Some(mail) => answer["open"] = self.whole(mail, false).unwrap_or_else(|_| "This message is not open to agents.".into()),
            None => answer["open"] = Value::Null,
        }
        if before.picked.len() > 1 {
            answer["picked"] = before.picked.into();
        }
        if let Some(call) = before.call.and_then(|id| calls::of(&self.dir, id)) {
            answer["open_call"] = json!({ "call": call.id, "title": call.title, "when": clock::written(call.start()) });
        }
        Ok(answer)
    }

    fn whole(&self, mail: u32, files: bool) -> Done<Value> {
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
        let theirs = match text(given_, "whose")? {
            "" | "mine" => false,
            "theirs" => true,
            _ => return Err("\"whose\" is mine or theirs.".into()),
        };
        let (account, limit) = (self.account(given_)?, Self::limit(given_)?);
        let mut index = self.store.assistant_index().map_err(broken)?;
        let since = when::midnight(when::now(), 0).saturating_sub(days * 86_400);
        let account = account.map(|own| own.id);
        if theirs {
            // The person had the last word. To themselves they write no answers.
            let owners = self.owners()?;
            let mut rows = vec![];
            for row in index.place(&Filter { since, ..Folder::Waits.filter(account, 0) }) {
                let mails = self.store.assistant_conversation(row.mail).map_err(broken)?;
                if let Some((last, head)) = needs::last(&mails)
                    && last.flags & SENT != 0
                    && addresses(&head.to).iter().any(|(_, to)| !owners.iter().any(|own| own.address.eq_ignore_ascii_case(to)))
                {
                    rows.push(Row { mail: last.id, ..row });
                }
            }
            return self.lines(&rows, limit);
        }
        let mut filter = Folder::Inbox.filter(account, 0);
        filter.since = since;
        let mut rows = vec![];
        for row in index.place(&filter) {
            let mails = self.store.assistant_conversation(row.mail).map_err(broken)?;
            if let Some(last) = needs::last(&mails).filter(|last| needs::is_answerable(last)) {
                rows.push(Row { mail: last.0.id, ..row });
            }
        }
        self.lines(&rows, limit)
    }

    /// What the list Needs You shows, or else Follow Up, with what was said about each.
    fn needs(&self, account: Option<&Account>, limit: usize, waits: bool) -> Done<Value> {
        let (notes, now) = (needs::notes(&self.dir), when::now());
        let mut index = self.store.assistant_index().map_err(broken)?;
        let (mut all, account) = (Needs::default(), account.map(|own| own.id));
        let rows = if waits { all.waits(&self.store, &mut index, &notes, &chase::open(&self.dir), account, now) } else { all.rows(&self.store, &mut index, &notes, account, now) }.map_err(broken)?;
        let mut answer = self.lines(&rows, limit)?;
        for (line, row) in answer["conversations"].as_array_mut().into_iter().flatten().zip(&rows) {
            if let Some(note) = notes.of(row.mail, index.date(row.mail)) {
                (line["group"], line["why"]) = (note.group.name().into(), note.why.clone().into());
            }
            if waits {
                line["days_waiting"] = (now.saturating_sub(index.date(row.mail)) / 86_400).into();
            }
        }
        Ok(answer)
    }

    /// What could be answered and is not in Needs You, each with the reason.
    fn set_aside(&self, account: Option<&Account>, limit: usize) -> Done<Value> {
        let (notes, mut index) = (needs::notes(&self.dir), self.store.assistant_index().map_err(broken)?);
        let all = Needs::default().rests(&self.store, &mut index, &notes, account.map(|own| own.id), when::now()).map_err(broken)?;
        // What an agent has read already needs no second look.
        let all: Vec<_> = all.into_iter().filter(|one| one.0 != Rest::Settled).collect();
        let mut answer = self.lines(&all.iter().map(|one| one.1).collect::<Vec<_>>(), limit)?;
        for (line, (rest, _)) in answer["conversations"].as_array_mut().into_iter().flatten().zip(&all) {
            line["set_aside_as"] = rest.title().into();
        }
        Ok(answer)
    }

    /// Notes down what an agent makes of some conversations. Nothing happens to the mail itself.
    fn sort(&self, given_: &Map<String, Value>) -> Done<Value> {
        let all = given(given_, "conversations", Value::as_array)?.filter(|all| (1..=100).contains(&all.len())).ok_or("Give between 1 and 100 \"conversations\".")?;
        let mut sorted = vec![];
        for one in all {
            let one = one.as_object().ok_or("Each of the \"conversations\" has a \"mail\", a \"group\" and a \"why\".")?;
            let mail = given(one, "mail", number)?.ok_or("One of the \"conversations\" has no \"mail\". Nothing was sorted.")?;
            let group = text(one, "group")?;
            let group = Group::read(group).ok_or_else(|| format!("There is no group \"{group}\". Nothing was sorted."))?;
            let mails = self.conversation(mail).map_err(|trouble| format!("{trouble} It was {mail}, and nothing was sorted."))?;
            let last = needs::last(&mails).ok_or_else(|| format!("{mail} is only a draft. Nothing was sorted."))?;
            let by = given(one, "by", Value::as_str)?.map(|day| until(day).ok_or_else(|| format!("\"{day}\" is no day for \"by\". Give it as 2026-12-30 or 2026-12-30T17:00. Nothing was sorted."))).transpose()?.unwrap_or(0);
            let wants = given(one, "wants", Value::as_str)?.map(|name| Wants::read(name).ok_or_else(|| format!("\"wants\" is words, time or file, and not \"{name}\". Nothing was sorted."))).transpose()?.unwrap_or_default();
            let mut ways = vec![];
            for way in given(one, "ways", Value::as_array)?.into_iter().flatten() {
                let way = way.as_object().ok_or("Each of the \"ways\" has a \"name\" and a \"text\". Nothing was sorted.")?;
                ways.push((text(way, "name")?.to_string(), text(way, "text")?.to_string()));
            }
            let minutes = given(one, "minutes", number)?.unwrap_or(0);
            sorted.push((last.0.clone(), Note { group, why: text(one, "why")?.to_string(), by, minutes, wants, ways, ..Note::default() }));
        }
        let count = sorted.len();
        needs::sort(&self.dir, sorted).map_err(|trouble| format!("It could not be saved: {trouble}"))?;
        self.app.sorted();
        Ok(json!({ "done": format!("{count} sorted. The person sees them in the lists Needs You and Follow Up.") }))
    }

    /// What the person has sent in the last days and no agent has read for promises.
    fn sent_lately(&self, given: &Map<String, Value>) -> Done<Value> {
        let index = self.store.assistant_index().map_err(broken)?;
        let all = promises::unread(&self.store, &index, &self.dir, when::now(), Self::limit(given)?).map_err(broken)?;
        Ok(json!({ "mails": all }))
    }

    /// Notes down what the person has promised in mails that they sent.
    fn promises(&self, given_: &Map<String, Value>) -> Done<Value> {
        let all = given(given_, "mails", Value::as_array)?.filter(|all| (1..=100).contains(&all.len())).ok_or("Give between 1 and 100 \"mails\".")?;
        let mut noted = vec![];
        for one in all {
            let one = one.as_object().ok_or("Each of the \"mails\" has a \"mail\" and its \"promises\".")?;
            let mail = given(one, "mail", number)?.ok_or("One of the \"mails\" has no \"mail\". Nothing was noted.")?;
            let own = self.conversation(mail)?.into_iter().find(|(own, _)| own.id == mail && own.flags & SENT != 0).ok_or_else(|| format!("{mail} is no mail that the person has sent. Nothing was noted."))?;
            let mut found = vec![];
            for promise in given(one, "promises", Value::as_array)?.ok_or("One of the \"mails\" has no \"promises\". Give an empty list where there is none.")?.iter().take(10) {
                let promise = promise.as_object().ok_or("Each of the \"promises\" has \"words\", and a \"due\" where the mail names a day.")?;
                let due = match text(promise, "due")? {
                    "" => None,
                    typed => Some(when::midnight(clock::read(typed).ok_or("Give \"due\" as a date, such as 2026-12-28.")?, 0)),
                };
                found.push((text(promise, "words")?.to_string(), due));
            }
            noted.push((mail, own.0.date, found));
        }
        let count: usize = noted.iter().map(|one| one.2.len()).sum();
        promises::found(&self.dir, noted).map_err(|trouble| format!("It could not be saved: {trouble}"))?;
        self.app.sorted();
        Ok(json!({ "done": format!("{count} noted. The person sees each in their brief on the day it is due.") }))
    }

    /// When the person has nothing in their calendar.
    fn free(&self, given_: &Map<String, Value>) -> Done<Value> {
        let now = when::now();
        let from = match text(given_, "from")? {
            "" => now,
            typed => clock::read(typed).ok_or("Give \"from\" as a date, such as 2026-12-28.")?.max(when::midnight(now, 0)),
        };
        let (days, minutes) = (given(given_, "days", number)?.unwrap_or(7).clamp(1, 31), given(given_, "minutes", number)?.unwrap_or(30).clamp(15, 720));
        let guests: Vec<String> = guests(given_)?.iter().flat_map(|one| addresses(one)).map(|one| one.1).collect();
        let mut calendar = self.app.calendar(when::midnight(from, 0), when::midnight(from, 0).saturating_add((days + 1) * 86_400), &guests).ok_or(SLOW)??;
        for (name, time) in [("earliest", &mut calendar.starts), ("latest", &mut calendar.ends)] {
            let typed = text(given_, name)?;
            if !typed.is_empty() {
                *time = free::minutes(typed).ok_or_else(|| format!("Give \"{name}\" as a time, such as 18:00."))?;
            }
        }
        self.note(&format!("free_times: {days} days{}", if guests.is_empty() { String::new() } else { format!(", with {}", guests.join(", ")) }));
        Ok(free::free(&calendar, Wish { from, days, minutes, weekend: given(given_, "weekend", Value::as_bool)?.unwrap_or(false) }, now))
    }

    /// Fills in an invite and shows it to the person. It goes nowhere from here.
    fn propose(&self, given_: &Map<String, Value>) -> Done<Value> {
        let (title, start) = (text(given_, "title")?.trim(), text(given_, "start")?);
        if title.is_empty() {
            return Err("Give the invite a \"title\".".into());
        }
        let start = clock::read(start).filter(|_| start.contains(['T', ' '])).ok_or("Give \"start\" as a local time, such as 2026-12-28T14:00.")?;
        if start < when::now() {
            return Err("That time is over already.".into());
        }
        let minutes = given(given_, "minutes", number)?.unwrap_or(30).clamp(5, 1440);
        let guests = guests(given_)?;
        let wish = agenda::Wish {
            title: cut(title, 300).0.into(), start, end: start + minutes * 60, meets: given(given_, "video_call", Value::as_bool)?.unwrap_or(!guests.is_empty()), guests,
            place: cut(text(given_, "place")?, 500).0.into(), about: cut(text(given_, "notes")?, 5_000).0.into(), ..agenda::Wish::default()
        };
        self.note(&format!("propose_invite: {} guests, nothing sent", wish.guests.len()));
        self.app.propose(wish).ok_or(SLOW)??;
        Ok(json!({ "done": "The invite is open in the app and filled in. It was not sent, and nothing is in the calendar yet. The person looks at it and sends it themselves." }))
    }

    /// The meeting to prepare, for the one who was asked to.
    fn meeting(&self) -> Done<Value> {
        let meeting = self.app.meeting().ok_or(SLOW)??;
        let guests: Vec<Value> = meeting.guests.iter().map(|(name, address)| json!({ "name": name, "address": address })).collect();
        let addresses: Vec<&str> = meeting.guests.iter().map(|guest| guest.1.as_str()).collect();
        self.note(&format!("read_meeting: {} guests", guests.len()));
        Ok(json!({
            "now": clock::written(when::now()), "meeting": meeting.key, "title": meeting.title, "start": clock::written(meeting.start), "end": clock::written(meeting.end),
            "place": meeting.place, "notes": cut(&meeting.about, 2_000).0, "guests": guests, "query": brief::with(&addresses),
        }))
    }

    /// Notes down what was found out about that meeting, and about no other.
    fn brief(&self, given_: &Map<String, Value>) -> Done<Value> {
        let meeting = self.app.meeting().ok_or(SLOW)??;
        if text(given_, "meeting")? != meeting.key {
            return Err("That is not the meeting that read_meeting gives now. Call it again.".into());
        }
        let fact = |one: Option<&Value>| -> Done<Fact> {
            let Some(one) = one.filter(|one| !one.is_null()) else { return Ok(Fact::default()) };
            let one = one.as_object().ok_or("Each part has \"words\" and a \"mail\".")?;
            let mail = given(one, "mail", number)?.map(|mail| {
                let all = self.conversation(mail).map_err(|trouble| format!("{trouble} It was {mail}, and nothing was saved."))?;
                Ok::<_, String>((mail, all.iter().find(|(one, _)| one.id == mail).map_or(0, |(one, _)| one.date)))
            }).transpose()?;
            Ok(Fact { words: brief::tidy(text(one, "words")?), mail })
        };
        let brief = Brief {
            stands: fact(given_.get("stands"))?, waits: fact(given_.get("they_wait_for"))?, promised: fact(given_.get("you_promised"))?, is_kept: given(given_, "promise_kept", Value::as_bool)?.unwrap_or(false),
            settle: given(given_, "settle", Value::as_array)?.into_iter().flatten().take(brief::POINTS).map(|one| fact(Some(one))).collect::<Done<Vec<_>>>()?.into_iter().filter(|fact| !fact.words.is_empty()).collect(),
            made: when::now(),
        };
        brief::save(&self.dir, &meeting.key, &brief).map_err(|trouble| format!("It could not be saved: {trouble}"))?;
        self.note("save_meeting_brief");
        self.app.prepared();
        Ok(json!({ "done": "Saved. The person sees it in their brief." }))
    }

    /// The recorded calls that fit what the person asks about.
    fn calls(&self, given_: &Map<String, Value>) -> Done<Value> {
        let day = |name: &str| -> Done<Option<u32>> {
            match text(given_, name)? {
                "" => Ok(None),
                typed => clock::read(typed).map(Some).ok_or_else(|| format!("Give \"{name}\" as a date, such as 2026-12-28.")),
            }
        };
        let wish = asked::Wish { words: text(given_, "query")?.into(), with: text(given_, "with")?.into(), since: day("since")?, before: day("before")?, limit: given(given_, "limit", number)?.map(|limit| limit as usize) };
        self.note("search_calls");
        let index = self.store.assistant_index().map_err(broken)?;
        Ok(asked::find(&calls::all(&self.dir), &wish, |call| self.mail_of(&index, call)))
    }

    /// One of them, with every word.
    fn past_call(&self, given_: &Map<String, Value>) -> Done<Value> {
        let id = given(given_, "call", number)?.ok_or("Which one? Give its \"call\".")?;
        let call = calls::of(&self.dir, id).filter(|call| call.end > 0).ok_or("There is no recorded call with this number, or it is still going on. Look for it with search_calls.")?;
        self.note(&format!("read_past_call {id}"));
        let index = self.store.assistant_index().map_err(broken)?;
        Ok(asked::whole(&call, self.mail_of(&index, &call), given(given_, "from", number)?.unwrap_or(0) as usize))
    }

    /// The mail that a call belongs to, unless its number stands for another one by now.
    fn mail_of(&self, index: &Index, call: &Call) -> Option<u32> {
        call.mail.filter(|(mail, date)| (*mail as usize) < index.len() && index.date(*mail) == *date && self.store.assistant_can_read(*mail).unwrap_or(false)).map(|one| one.0)
    }

    /// The call that has just ended, for the one who writes its summary.
    fn call_said(&self, given_: &Map<String, Value>) -> Done<Value> {
        let call = calls::of(&self.dir, self.app.call().ok_or(SLOW)??).ok_or("That call is not here any more.")?;
        self.note("read_call");
        Ok(calls::given(&call, given(given_, "from", number)?.unwrap_or(0) as usize))
    }

    /// Keeps the summary of that call, and of no other.
    fn call_summary(&self, given_: &Map<String, Value>) -> Done<Value> {
        let id = self.app.call().ok_or(SLOW)??;
        if given(given_, "call", number)? != Some(id) {
            return Err("That is not the call that read_call gives now. Call it again.".into());
        }
        let call = calls::of(&self.dir, id).ok_or("That call is not here any more.")?;
        let mut summary = calls::read_summary(&Value::Object(given_.clone()), &call, when::now())?;
        let call = calls::change(&self.dir, id, |call| {
            summary.keep_ticks(&call.summary);
            call.summary = summary;
            // The mail of an older summary could say something else than this one.
            if call.wants_recap() {
                call.recap = Recap::default();
            }
        }).map_err(|trouble| format!("It could not be saved: {trouble}"))?;
        self.note("save_call_summary");
        self.app.summed();
        let mut answer = json!({ "done": "Saved. The person sees it with the call." });
        if call.wants_letters() {
            answer["promises"] = call.summary.tasks.iter().enumerate().filter(|(_, task)| task.is_mine && !task.is_done).map(|(n, task)| json!({ "promise": n, "words": task.words })).collect();
        }
        Ok(answer)
    }

    /// Keeps the mail for one promise of that call beside it. It names a file only by what it is: which one goes along is found on this Mac, and the agent never hears of it.
    fn promised_mail(&self, given_: &Map<String, Value>) -> Done<Value> {
        let id = self.app.call().ok_or(SLOW)??;
        if given(given_, "call", number)? != Some(id) {
            return Err("That is not the call that read_call gives now. Call it again.".into());
        }
        let call = calls::of(&self.dir, id).filter(calls::Call::wants_letters).ok_or("There is no mail to write for this call.")?;
        let words = |name: &str| given_.get(name).and_then(Value::as_str).unwrap_or_default();
        let to: Vec<String> = given_.get("to").and_then(Value::as_array).into_iter().flatten().filter_map(|one| Some(one.as_str()?.to_string())).collect();
        let letter = letter::Letter::read(&call, text(given_, "body")?, &to, words("thing"), (words("recap_line"), words("recap_line_attached")))?;
        let n = given(given_, "promise", number)?.ok_or("Say which \"promise\" it is.")? as usize;
        let mut is_kept = false;
        calls::change(&self.dir, id, |call| is_kept = call.write_letter(n, letter)).map_err(|trouble| format!("It could not be saved: {trouble}"))?;
        if !is_kept {
            return Err("That is no promise of the person, or they have its mail open already. Leave it.".into());
        }
        self.note("save_promised_mail");
        self.app.summed();
        Ok(json!({ "done": "Saved. The person checks it, chooses the file and sends it." }))
    }

    /// Keeps the mail that comes after that call beside it. It does not leave, and no mail service gets it.
    fn call_recap(&self, given_: &Map<String, Value>) -> Done<Value> {
        let id = self.app.call().ok_or(SLOW)??;
        if given(given_, "call", number)? != Some(id) {
            return Err("That is not the call that read_call gives now. Call it again.".into());
        }
        let text = recap::read(text(given_, "body")?)?;
        let mut is_kept = false;
        calls::change(&self.dir, id, |call| if call.wants_recap() {
            call.recap = Recap { text, ..Recap::default() };
            is_kept = true;
        }).map_err(|trouble| format!("It could not be saved: {trouble}"))?;
        if !is_kept {
            return Err("There is no mail to write after this call. Leave it at the summary.".into());
        }
        self.note("save_call_recap");
        self.app.summed();
        Ok(json!({ "done": "Saved. The person reads it, changes it and sends it." }))
    }

    /// The client about whom the person asks what was agreed.
    fn client(&self) -> Done<Value> {
        let client = self.app.client().ok_or(SLOW)??;
        let page = agreed::of(&self.dir, &client.place);
        let noted: Vec<Value> = page.entries.iter().filter(|one| !one.is_off).map(|one| json!({ "kind": one.kind.name(), "what": one.words, "mail": one.mail, "date": clock::written(one.date) })).collect();
        self.note("read_client");
        let mut answer = json!({ "now": clock::written(when::now()), "client": client.place, "name": client.name, "query": engine::firms::search(&client.place), "noted": noted });
        if let Some(since) = agreed::since(&page) {
            answer["since"] = clock::written(since).into();
        }
        Ok(answer)
    }

    /// Notes down what was agreed with that client, and with no other.
    fn agree(&self, given_: &Map<String, Value>) -> Done<Value> {
        let client = self.app.client().ok_or(SLOW)??;
        if text(given_, "client")? != client.place {
            return Err("That is not the client that read_client gives now. Call it again.".into());
        }
        let (mut new, mut unbacked) = (vec![], vec![]);
        for one in given(given_, "entries", Value::as_array)?.into_iter().flatten().take(agreed::MOST) {
            let one = one.as_object().ok_or("Each entry has a \"kind\", \"what\" and a \"mail\".")?;
            let kind = agreed::Kind::read(text(one, "kind")?).ok_or("\"kind\" is price, date or scope.")?;
            let mail = given(one, "mail", number)?.ok_or("Which mail settles it? Give its \"mail\".")?;
            let all = self.conversation(mail).map_err(|trouble| format!("{trouble} It was {mail}, and nothing was saved."))?;
            let (found, _) = all.iter().find(|(one, _)| one.id == mail && one.flags & DRAFT == 0).filter(|_| is_with(&all, &client.place)).ok_or_else(|| format!("{mail} is no mail with this client, and nothing was saved."))?;
            let words = brief::tidy(text(one, "what")?);
            // A mail that says yes seldom repeats the price, so what came before it in the conversation counts as well, and what came later does not.
            let texts = self.texts(&all, found.date)?;
            if agreed::is_backed(&words, &texts) {
                new.push(agreed::Entry { kind, words, mail, date: found.date, is_off: false });
            } else {
                unbacked.push(words);
            }
        }
        let count = agreed::add(&self.dir, &client.place, new).map_err(|trouble| format!("It could not be saved: {trouble}"))?;
        self.note(&format!("note_agreed: {count} new"));
        self.app.agreed();
        let mut answer = json!({ "done": format!("Saved, {count} of them new. The person sees them on the page of this client.") });
        if !unbacked.is_empty() {
            answer["left_out"] = unbacked.into();
            answer["why"] = "These have a figure that does not stand in the conversation up to that mail. Read it again, and note them only with the figures and the mail that it has.".into();
        }
        Ok(answer)
    }

    /// Everything that was written in a conversation until then.
    fn texts(&self, all: &[(engine::index::Mail, Head)], until: u32) -> Done<Vec<String>> {
        let mut texts = vec![];
        for (one, head) in all.iter().filter(|(one, _)| one.date <= until && one.flags & DRAFT == 0) {
            texts.push(head.subject.clone());
            texts.push(self.store.body(one.id).map_err(broken)?.map_or_else(|| head.preview.clone(), |html| compose::plain(&html)));
            texts.extend(self.store.words_of_files(one.id).map_err(broken)?.into_iter().map(|(_, inside)| inside));
        }
        Ok(texts)
    }

    /// Notes down where things stand with that client, and with no other. Every figure in it has to stand in the mails that it names.
    fn stand(&self, given_: &Map<String, Value>) -> Done<Value> {
        let client = self.app.client().ok_or(SLOW)??;
        if text(given_, "client")? != client.place {
            return Err("That is not the client that read_client gives now. Call it again.".into());
        }
        let words = brief::tidy(text(given_, "words")?);
        if words.is_empty() || words.chars().count() > agreed::STAND {
            return Err(format!("\"words\" has two or three short sentences, with {} letters at most.", agreed::STAND));
        }
        let mut texts = vec![];
        for mail in given(given_, "mails", Value::as_array)?.into_iter().flatten().take(agreed::MOST) {
            let mail = mail.as_u64().and_then(|mail| u32::try_from(mail).ok()).ok_or("\"mails\" has the numbers of mails.")?;
            let all = self.conversation(mail)?;
            if !is_with(&all, &client.place) {
                return Err(format!("{mail} is no mail with this client, and nothing was saved."));
            }
            texts.extend(self.texts(&all, u32::MAX)?);
        }
        if texts.is_empty() {
            return Err("Which mails does it stand on? Give them in \"mails\".".into());
        }
        if !agreed::is_backed(&words, &texts) {
            return Err("It has a figure that does not stand in the conversations of these mails, so nothing was saved. Write it again with the figures that they have, or give the mail that has it.".into());
        }
        agreed::stands(&self.dir, &client.place, &words, when::now()).map_err(|trouble| format!("It could not be saved: {trouble}"))?;
        self.note("note_stand");
        self.app.agreed();
        Ok(json!({ "done": "Saved. The person sees it at the top of the page of this client." }))
    }

    /// The notes about how the person writes, and what they have sent when an agent is to make some.
    fn style(&self, given_: &Map<String, Value>) -> Done<Value> {
        let mut answer = match style::read(&self.dir) {
            Some(notes) => json!({ "notes": notes.text, "noted": clock::written(notes.date), "written_by_the_person": notes.is_theirs }),
            None => json!({ "notes": null }),
        };
        if given(given_, "samples", Value::as_bool)?.unwrap_or(false) {
            let account = self.account(given_)?.map(|own| own.id);
            answer["sent"] = style::samples(&self.store, &self.store.assistant_index().map_err(broken)?, account)?.into();
        }
        Ok(answer)
    }

    fn note_style(&self, given: &Map<String, Value>) -> Done<Value> {
        let notes = text(given, "notes")?;
        if let Some(why) = style::refused(notes) {
            return Err(why);
        }
        if style::read(&self.dir).is_some_and(|old| old.is_theirs) {
            return Err("The person has written these notes themselves, so they stay. Tell them what you would add. They can change the notes in Settings, Claude and ChatGPT, or press Learn Again there.".into());
        }
        style::write(&self.dir, notes, false).map_err(|trouble| format!("It could not be saved: {trouble}"))?;
        self.note("save_writing_style");
        self.app.styled();
        Ok(json!({ "done": "Saved. The person can read and change the notes in Settings, Claude and ChatGPT." }))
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
            if one.flags & DRAFT != 0 { return Err("Drafts cannot be organised by an agent.".into()); }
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
        match self.app.act(&each, action) {
            Receipt::Applied => {}
            Receipt::Unchanged => return Ok(json!({ "done": "Nothing changed.", "can_be_undone": false })),
            Receipt::Unknown => return Err(SLOW.into()),
            _ => return Err("The app declined the change. Refresh the conversation and check its current state.".into()),
        }
        self.note(&format!("{name}: {each:?}"));
        Ok(json!({ "done": name, "conversations": subjects, "can_be_undone": action != Action::Read }))
    }

    fn undo(&self) -> Done<Value> {
        match self.app.undo() {
            Receipt::Applied => {}
            Receipt::Partial => return Ok(json!({ "done": "Partly undone. Later changes were kept.", "partial": true })),
            Receipt::Unknown => return Err(SLOW.into()),
            _ => return Err("There is nothing of yours to take back. The change may have expired.".into()),
        }
        self.note("undo");
        Ok(json!({ "done": "The last change was taken back." }))
    }

    fn drafts(&self) -> Vec<Value> {
        drafts(&self.dir)
    }

    /// Remembers how a draft came about, so that it can be written anew. Who gets it is in there, and of its text only a mark.
    fn remember(&self, saved: &DraftRevision, given: &Map<String, Value>, mark: u64) {
        let marker = saved.marker.as_str();
        let mut all = self.drafts();
        all.retain(|one| one["marker"] != marker);
        let mut given = given.clone();
        given.remove("body");
        all.push(json!({ "marker": marker, "given": given, "mark": mark, "outbox": saved.id, "revision": saved.revision }));
        let first = all.len().saturating_sub(DRAFTS);
        let all = all.split_off(first);
        learn(&self.dir, &all);
        let mut latest = LATEST.lock().unwrap_or_else(PoisonError::into_inner);
        *latest = (latest.0 + 1, marker.into());
        drop(latest);
        let _ = std::fs::write(self.dir.join("agent-drafts.json"), Value::from(all).to_string());
    }

    /// Writes a draft of an agent anew. One that the person has written or changed is theirs, and stays as it is.
    fn change(&self, given_: &Map<String, Value>) -> Done<Value> {
        let mail = given(given_, "mail", number)?.ok_or("Which draft? Give its \"mail\".")?;
        let one = self.store.mail(mail).ok().filter(|one| one.flags & (GONE | TRASH) == 0).ok_or(NOBODY)?;
        let theirs = "Only drafts that an agent wrote here can be changed. For another text write a new draft.";
        if one.flags & DRAFT == 0 {
            return Err(format!("{mail} is no draft."));
        }
        let marker = self.store.marker_of(mail).map_err(broken)?.ok_or(theirs)?;
        let known = self.drafts().into_iter().find(|one| one["marker"] == *marker).ok_or(theirs)?;
        if self.app.is_writing(&marker).ok_or(SLOW)? {
            return Err("The person has this draft open right now. Tell them what you would change, or ask them to close it first.".into());
        }
        let owned = self.store.assistant_draft(mail).map_err(broken)?
            .filter(|owned| known["outbox"] == owned.id && known["revision"] == owned.revision)
            .ok_or("The person has changed this draft since, so it is theirs now. Leave it as it is.")?;
        let now = self.store.body(mail).map_err(broken)?.ok_or("The text of this draft is not on this Mac yet. Try again in a moment.")?;
        if known["mark"].as_u64() != Some(mark(&compose::plain(&now))) {
            return Err("The person has changed this draft since, so it is theirs now. Tell them what you would change.".into());
        }
        let mut all = known["given"].as_object().cloned().unwrap_or_default();
        for (name, value) in given_.iter().filter(|(name, _)| *name != "mail") {
            all.insert(name.clone(), value.clone());
        }
        self.write(&all, Some(owned), false).map(|(done, _)| done)
    }

    /// What somebody has to look at first is nothing to answer in the morning: where a draft stands already, where the sender may be somebody else, and what a machine or a list has sent.
    fn may_answer(&self, given_: &Map<String, Value>) -> Done<()> {
        let mail = given(given_, "reply_to", number)?.ok_or("Which mail does it answer? Give reply_to.")?;
        let mails = self.conversation(mail)?;
        if self.store.has_draft(mail).map_err(broken)? {
            return Err("There is a draft in this conversation already. Leave it as it is.".into());
        }
        let Some(last) = needs::last(&mails) else { return Err(NOBODY.into()) };
        if last.0.flags & SENT == 0 && (!needs::is_answerable(last) || self.store.is_unproven(last.0.id)) {
            return Err("This one takes no answer, or its sender could not be confirmed. The person has to look at it themselves.".into());
        }
        Ok(())
    }

    /// Writes a nudge into the conversation of this mail, for the person who has asked for one and not for an agent. It is a draft like any other. Gives its marker.
    pub fn nudge(&self, mail: u32, body: &str) -> Done<String> {
        let given: Map<String, Value> = [("reply_to".to_string(), Value::from(mail)), ("body".into(), body.into())].into_iter().collect();
        self.may_answer(&given)?;
        self.write(&given, None, true).map(|(_, saved)| saved.marker)
    }

    /// Where the draft with this marker stands, by its account and its number, as long as nobody but whoever wrote it here has touched it.
    pub fn untouched(&self, marker: &str) -> Option<DraftRevision> {
        let _snapshot = self.store.assistant_snapshot().ok()?;
        let mail = self.store.marked(marker).ok()??;
        let known = self.drafts().into_iter().find(|one| one["marker"] == *marker)?;
        let owned = self.store.assistant_draft(mail).ok()??;
        if known["outbox"] != owned.id || known["revision"] != owned.revision { return None; }
        let now = self.store.body(mail).ok()??;
        let is_same = known["mark"].as_u64() == Some(mark(&compose::plain(&now))) && !self.app.is_writing(marker)?;
        is_same.then_some(owned)
    }

    /// Writes a new draft, or the one with this marker and number once more.
    fn write(&self, given_: &Map<String, Value>, old: Option<DraftRevision>, automatic: bool) -> Done<(Value, DraftRevision)> {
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
        let (marker, from) = old.as_ref().map_or_else(|| (self.app.marker(&own.address), None), |old| (old.marker.clone(), Some(old.mail)));
        let mark = mark(&compose::plain(&letter.html));
        let raw = letter.raw(&marker, when::now());
        // As when the person opens a draft again and changes it.
        let paper = Paper { account: own.id, marker: marker.clone(), raw, thread: answered.as_ref().map(|mail| mail.thread), old: from.is_some(), from, remind: 0 };
        let saved = match self.app.draft(paper, old, automatic) {
            Receipt::Saved(saved) => saved,
            Receipt::Unknown => return Err(SLOW.into()),
            _ => return Err("The draft could not be saved. It may have been opened, changed or scheduled. Check Drafts before trying again.".into()),
        };
        self.note(&format!("{}: to {to}", if from.is_some() { "change_draft" } else { "write_draft" }));
        self.remember(&saved, given_, mark);
        let mut done = json!({ "done": if from.is_some() { "Changed. It is still a draft and was not sent." } else { "Saved as a draft. It was not sent." }, "account": own.address, "to": to, "subject": subject });
        for (name, line) in [("cc", cc), ("bcc", writer.bcc)] {
            if !line.is_empty() {
                done[name] = line.into();
            }
        }
        done["mail"] = saved.mail.into();
        Ok((done, saved))
    }
}

fn drafts(dir: &Path) -> Vec<Value> {
    let text = std::fs::read(dir.join("agent-drafts.json")).unwrap_or_default();
    serde_json::from_slice::<Vec<Value>>(&text).unwrap_or_default()
}

/// How many drafts agents have written or changed since the app is open, and the marker of the last one.
static LATEST: Mutex<(u64, String)> = Mutex::new((0, String::new()));

pub fn latest() -> (u64, String) {
    LATEST.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

type Written = Arc<HashSet<String>>;

/// By the folder with the mail, as with the notes in `needs`.
static WRITTEN: RwLock<Vec<(PathBuf, Written)>> = RwLock::new(vec![]);

/// The markers of the drafts that agents have written, for whoever says so beside one of them.
pub fn written(dir: &Path) -> Written {
    if let Some((_, written)) = WRITTEN.read().unwrap_or_else(PoisonError::into_inner).iter().find(|one| one.0 == dir) {
        return written.clone();
    }
    learn(dir, &drafts(dir))
}

fn learn(dir: &Path, drafts: &[Value]) -> Written {
    let written: Written = Arc::new(drafts.iter().filter_map(|one| Some(one["marker"].as_str()?.to_string())).collect());
    let mut all = WRITTEN.write().unwrap_or_else(PoisonError::into_inner);
    all.retain(|one| one.0 != dir);
    all.push((dir.into(), written.clone()));
    written
}

fn address(owners: &[Account], id: u16) -> &str {
    owners.iter().find(|one| one.id == id).map_or("", |one| &one.address)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_has_the_same_mark_however_its_lines_end() {
        assert_eq!(mark("Hello,\r\n\r\nsee  you. "), mark("Hello, see you."));
        assert_ne!(mark("Hello, see you."), mark("Hello, see you!"));
        assert_eq!(mark(""), 0xcbf2_9ce4_8422_2325, "the same in every version of the app");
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
