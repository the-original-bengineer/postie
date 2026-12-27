//! Does what the window wants, one thing after the other, and tells it what is new. Nothing here waits for the window, and the window never waits for this.
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use engine::google::Code;
use engine::when;

use crate::book::Book;
use crate::line::{Line, Trouble};
use crate::staff::Staff;
use crate::{Answer, Calendar, Event, Wish};

/// So often everything is looked at anew, and so far around the week that the person looks at.
const EVERY: Duration = Duration::from_secs(300);
const BACK: u32 = 14 * 86_400;
const AHEAD: u32 = 42 * 86_400;

pub enum Ask {
    /// The browser brought this for an account. The person may have wanted to see everybody at their company, and not only their calendar.
    Enter { code: Code, everyone: bool },
    /// Look who works at the company of this account. `waited` when the person should hear that it did not work.
    Everyone { account: String, waited: bool },
    /// The person looks at this time.
    See(u32, u32),
    /// Look at everything now.
    Look,
    Show { account: String, id: String, on: bool },
    /// Somebody else's calendar, and away with it.
    Add { account: String, address: String, name: String },
    Drop { account: String, address: String },
    Save { wish: Box<Wish>, random: String },
    Remove { event: Box<Event>, all: bool },
    /// Puts these times into the calendar without a word for each, for an offer with this number, and says at the end what came of it.
    Hold { offer: u32, wishes: Vec<Option<(Wish, String)>> },
    /// Takes these out again without a word for each, and then says this, if there is anything to say.
    Free { events: Vec<Event>, words: Option<String> },
    Answer { event: Box<Event>, said: Answer, all: bool },
    /// The person has answered the mail that invites to this. The host hears it from there.
    Mailed { account: String, uid: String, said: Answer },
    /// When these are busy, for whoever plans something with them.
    Busy { account: String, ids: Vec<String>, from: u32, till: u32, tell: Sender<Vec<(String, Option<Vec<(u32, u32)>>)>> },
    Forget(String),
    End,
}

pub enum Tell {
    Book(Arc<Book>),
    /// Who works at the companies of the person, and for which account they have just asked.
    Staff(Arc<Staff>, Option<String>),
    /// It is looked after something, or that is over.
    Busy(bool),
    /// This was done, in words for the person.
    Done(String),
    /// For each time of an offer what stands in the calendar now, or nothing where that did not work.
    Held(u32, Vec<Option<Event>>),
    /// The key of an address, to be kept or with nothing in it to be thrown away. Says whether that went well.
    Key(String, String),
    /// Something did not work: in words, and whether the person was waiting for it.
    Trouble(String, bool),
    /// An event was not saved, so the window with it is needed again.
    Unsaved(Box<Wish>, String),
}

pub struct Work<T: Fn(Tell)> {
    pub line: Line,
    pub book: Book,
    pub staff: Staff,
    pub dir: PathBuf,
    pub tell: T,
    /// The versions of events that a change from here has replaced, each by the name of the event and of the version.
    pub own: HashSet<(String, String)>,
}

impl<T: Fn(Tell)> Work<T> {
    /// Goes on until the window ends it.
    pub fn run(mut self, asks: &Receiver<Ask>) {
        self.told();
        (self.tell)(Tell::Staff(Arc::new(self.staff.clone()), None));
        let mut next = Instant::now();
        loop {
            match asks.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(Ask::End) | Err(RecvTimeoutError::Disconnected) => return,
                Ok(ask) => self.do_it(ask),
                Err(RecvTimeoutError::Timeout) => {
                    self.look(false);
                    next = Instant::now() + EVERY;
                }
            }
        }
    }

    fn told(&self) {
        (self.tell)(Tell::Book(Arc::new(self.book.clone())));
    }

    /// The book has changed.
    fn kept(&self) {
        // What cannot be written is fetched again the next time.
        let _ = self.book.save(&self.dir);
        self.told();
    }

    fn trouble(&mut self, trouble: &Trouble, waited: bool) {
        if let Trouble::SignIn(address) = trouble {
            // It is said once, and the window shows it from then on.
            if !self.book.locked.insert(address.clone()) && !waited {
                return;
            }
            self.kept();
        }
        (self.tell)(Tell::Trouble(trouble.to_string(), waited));
    }

    fn save(&mut self, mut wish: Box<Wish>, random: &str) {
        let same = |one: &&Event, old: &Event| (&one.account, &one.calendar, &one.id) == (&old.account, &old.calendar, &old.id);
        // The person was quicker than Google: this is meant for what their last change has made of the event, and not for what it was before.
        if let Some(old) = wish.old.as_ref().filter(|old| self.own.contains(&(old.id.clone(), old.etag.clone())))
            && let Some(new) = self.book.events.iter().find(|one| same(one, old)).cloned()
        {
            *wish = wish.onto(&new);
        }
        match self.line.save(&wish, random) {
            Ok(event) => {
                let (old, asked) = (wish.old.as_deref(), event.others().count());
                let said = match (old, asked) {
                    (None, 0) => "Added to your calendar".into(),
                    (None, 1) => format!("Invite sent to {}", event.others().next().map_or("your guest", |guest| guest.shown())),
                    (None, _) => format!("Invites sent to {asked} people"),
                    (_, 0) => "Event changed".into(),
                    (_, _) => "Event changed, and its guests were told".into(),
                };
                if let Some(old) = old.filter(|old| old.etag != event.etag) {
                    self.own.insert((old.id.clone(), old.etag.clone()));
                }
                let many = !event.series.is_empty() || wish.repeats != crate::Repeat::Never;
                self.book.put(event);
                self.kept();
                (self.tell)(Tell::Done(said));
                if many {
                    // Google has made one of them for each time.
                    self.look(false);
                }
            }
            Err(trouble) => {
                if trouble == Trouble::Changed {
                    self.look(false);
                    let new = wish.old.as_ref().and_then(|old| self.book.events.iter().find(|one| same(one, old))).cloned();
                    if let Some(new) = new {
                        *wish = wish.onto(&new);
                    }
                }
                (self.tell)(Tell::Unsaved(wish, trouble.to_string()));
            }
        }
    }

    pub fn do_it(&mut self, ask: Ask) {
        match ask {
            Ask::Enter { code, everyone } => match self.line.enter(&code) {
                Ok(account) => {
                    let key = self.line.keys.get(&account).cloned().unwrap_or_default();
                    (self.tell)(Tell::Key(account.clone(), key));
                    self.book.locked.remove(&account);
                    self.look(true);
                    if everyone {
                        self.everyone(&account, true);
                    } else if self.book.calendars.iter().any(|one| one.account == account) {
                        (self.tell)(Tell::Done(format!("The calendar of {account} is connected")));
                    }
                }
                Err(trouble) => self.trouble(&trouble, true),
            },
            Ask::Everyone { account, waited } => self.everyone(&account, waited),
            Ask::See(from, till) => {
                if from < self.book.from || till > self.book.till {
                    // Around where the person looks, and with what they saw before when that is near.
                    let (from, till) = (from.saturating_sub(BACK), till.saturating_add(BACK));
                    let near = from < self.book.till && till > self.book.from && till.max(self.book.till) - from.min(self.book.from) < 190 * 86_400;
                    (self.book.from, self.book.till) = if near { (from.min(self.book.from), till.max(self.book.till)) } else { (from, till) };
                    self.fetch(false);
                }
            }
            Ask::Look => self.look(true),
            Ask::Show { account, id, on } => {
                self.book.show(&account, &id, on);
                self.kept();
                if on && let Some(calendar) = self.book.calendars.iter().find(|one| one.account == account && one.id == id).cloned() {
                    self.fetch_one(&calendar, false);
                    self.kept();
                }
            }
            Ask::Add { account, address, name } => {
                let address = address.trim().to_lowercase();
                if !name.is_empty() {
                    self.book.names.insert(address.clone(), name);
                }
                if !self.book.colleagues.iter().any(|one| one.0 == account && one.1 == address) {
                    self.book.colleagues.push((account.clone(), address.clone()));
                }
                let listed = self.book.calendars.iter().filter(|one| one.account == account && !one.is_guest).cloned().collect();
                self.book.list(&account, listed);
                self.book.show(&account, &address, true);
                self.kept();
                if let Some(calendar) = self.book.calendars.iter().find(|one| one.account == account && one.id == address).cloned() {
                    // Whoever shares nothing is said so in the list where they were picked.
                    self.fetch_one(&calendar, false);
                    self.kept();
                }
            }
            Ask::Drop { account, address } => {
                self.book.colleagues.retain(|one| (&one.0, &one.1) != (&account, &address));
                self.book.names.remove(&address);
                let listed = self.book.calendars.iter().filter(|one| one.account == account && !one.is_guest).cloned().collect();
                self.book.list(&account, listed);
                self.kept();
            }
            Ask::Save { wish, random } => self.save(wish, &random),
            Ask::Hold { offer, wishes } => {
                let mut held = vec![];
                for one in wishes {
                    let event = one.and_then(|(wish, random)| self.line.save(&wish, &random).ok());
                    event.iter().for_each(|event| self.book.put(event.clone()));
                    held.push(event);
                }
                self.kept();
                (self.tell)(Tell::Held(offer, held));
            }
            Ask::Free { events, words } => {
                let mut trouble = None;
                for event in events {
                    match self.line.remove(&event, false) {
                        Ok(()) => self.book.events.retain(|one| (&one.account, &one.calendar, &one.id) != (&event.account, &event.calendar, &event.id)),
                        Err(why) => trouble = Some(why),
                    }
                }
                self.kept();
                match trouble {
                    Some(trouble) => self.trouble(&trouble, true),
                    None => words.into_iter().for_each(|words| (self.tell)(Tell::Done(words))),
                }
            }
            Ask::Remove { event, all } => match self.line.remove(&event, all) {
                Ok(()) => {
                    let gone = |one: &Event| (&one.account, &one.calendar) == (&event.account, &event.calendar) && (one.id == event.id || all && !event.series.is_empty() && one.series == event.series);
                    self.book.events.retain(|one| !gone(one));
                    self.kept();
                    (self.tell)(Tell::Done(if event.others().count() > 0 && event.is_mine { "Event canceled, and its guests were told".into() } else { "Event removed".into() }));
                }
                Err(trouble) => self.trouble(&trouble, true),
            },
            Ask::Answer { event, said, all } => match self.line.answer(&event, said, all, false) {
                Ok(new) => {
                    if all && !event.series.is_empty() {
                        self.look(false);
                    } else {
                        self.book.put(Event { may_change: event.may_change, ..new });
                        self.kept();
                    }
                    (self.tell)(Tell::Done(match said { Answer::Yes => "Accepted", Answer::Maybe => "Answered with maybe", _ => "Declined" }.into()));
                }
                Err(trouble) => self.trouble(&trouble, true),
            },
            Ask::Mailed { account, uid, said } => {
                // The mail has gone out already, so nobody hears of it when this does not work.
                if self.line.keys.contains_key(&account) && let Ok(event) = self.line.find(&account, &uid) && self.line.answer(&event, said, true, true).is_ok() {
                    self.look(false);
                }
            }
            Ask::Busy { account, ids, from, till, tell } => {
                let mut busy = self.line.busy(&account, &ids, from, till).unwrap_or_default();
                let _ = tell.send(ids.into_iter().map(|id| { let times = busy.remove(&id).flatten(); (id, times) }).collect());
            }
            Ask::Forget(account) => {
                self.line.keys.remove(&account);
                self.book.forget(&account);
                self.staff.forget(&account);
                _ = self.staff.save(&self.dir);
                (self.tell)(Tell::Staff(Arc::new(self.staff.clone()), None));
                (self.tell)(Tell::Key(account, String::new()));
                self.kept();
            }
            Ask::End => {}
        }
    }

    /// Asks who works at the company of this account. `waited` when the person did so.
    fn everyone(&mut self, account: &str, waited: bool) {
        match self.line.directory(account) {
            Ok(mates) => {
                self.staff.fill(account, mates, when::now());
                // Whoever stands beside the calendar with an address only has a name now.
                let bare: Vec<(String, String)> = self.book.colleagues.iter().filter(|one| one.0 == account && !self.book.names.contains_key(&one.1)).filter_map(|one| Some((one.1.clone(), self.staff.name(&one.1)?.to_string()))).collect();
                if !bare.is_empty() {
                    self.book.names.extend(bare);
                    let listed = self.book.calendars.iter().filter(|one| one.account == account && !one.is_guest).cloned().collect();
                    self.book.list(account, listed);
                    self.kept();
                }
            }
            Err(trouble @ (Trouble::Away | Trouble::SignIn(_))) if waited => {
                self.trouble(&trouble, true);
                return;
            }
            Err(trouble) => self.staff.miss(account, &trouble, when::now()),
        }
        _ = self.staff.save(&self.dir);
        (self.tell)(Tell::Staff(Arc::new(self.staff.clone()), waited.then(|| account.into())));
    }

    /// Asks Google for everything.
    fn look(&mut self, waited: bool) {
        let accounts: Vec<String> = self.line.keys.iter().filter(|(_, key)| !key.is_empty()).map(|(account, _)| account.clone()).collect();
        if accounts.is_empty() {
            return;
        }
        let now = when::midnight(when::now(), 0);
        if self.book.till < now + AHEAD || self.book.from > now.saturating_sub(BACK) || self.book.from == 0 {
            (self.book.from, self.book.till) = (now.saturating_sub(BACK), now + AHEAD);
        }
        (self.tell)(Tell::Busy(true));
        for account in accounts {
            match self.line.calendars(&account) {
                Ok(listed) => self.book.list(&account, listed),
                Err(trouble) => self.trouble(&trouble, waited),
            }
        }
        self.fetch(waited);
        let due: Vec<String> = self.staff.lists.iter().map(|list| list.account.clone()).filter(|account| self.staff.is_due(account, when::now())).collect();
        due.iter().for_each(|account| self.everyone(account, false));
        (self.tell)(Tell::Busy(false));
    }

    fn fetch(&mut self, waited: bool) {
        for calendar in self.book.calendars.clone() {
            // Those that nobody looks at wait until somebody does, but what makes the person busy is always known.
            if (calendar.shown || calendar.is_main) && !self.fetch_one(&calendar, waited) {
                break;
            }
        }
        self.kept();
    }

    /// Says no when it makes no sense to go on with the others.
    fn fetch_one(&mut self, calendar: &Calendar, waited: bool) -> bool {
        let said = self.line.events(calendar, self.book.from, self.book.till);
        let trouble = match said {
            Ok(events) => {
                self.book.fill(calendar, events);
                String::new()
            }
            // What was here stays until there is a way to Google again.
            Err(Trouble::Away) => return false,
            Err(trouble @ (Trouble::SignIn(_) | Trouble::Off)) => {
                self.trouble(&trouble, waited);
                return !matches!(trouble, Trouble::Off);
            }
            Err(Trouble::Gone) => "This calendar is not shared with you.".into(),
            Err(trouble) => trouble.to_string(),
        };
        self.book.calendars.iter_mut().filter(|one| one.account == calendar.account && one.id == calendar.id).for_each(|one| one.trouble.clone_from(&trouble));
        true
    }
}
