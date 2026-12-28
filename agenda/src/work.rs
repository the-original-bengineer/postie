//! Does what the window wants, one thing after the other, and tells it what is new. Nothing here waits for the window, and the window never waits for this.
use std::collections::HashMap;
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
const AROUND: u32 = 14 * 86_400;
/// What is always here, seen from today: the last three months, so that meetings from then are found, and the next six weeks.
const BACK: u32 = 92 * 86_400;
const AHEAD: u32 = 42 * 86_400;
/// Whoever looks around further than this gets that time alone.
const MOST: u32 = 270 * 86_400;

/// The time to ask for on this day, when there is something from `from` to `till`. What the person has looked at beyond the usual time stays with it.
fn usual(from: u32, till: u32, now: u32) -> (u32, u32) {
    if till < now + AHEAD || from > now.saturating_sub(BACK) || from == 0 { (now.saturating_sub(BACK), now + AHEAD) } else { (from, till) }
}

#[derive(Debug, Default, PartialEq)]
pub struct Availability {
    pub busy: Vec<(u32, u32)>,
    pub unknown_guests: Vec<String>,
}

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
    AllowHolds { account: String, calendar: String, on: bool },
    /// Somebody else's calendar, and away with it.
    Add { account: String, address: String, name: String },
    Drop { account: String, address: String },
    Save { wish: Box<Wish>, random: String },
    DismissCreate(String),
    UndoCreate(Box<Event>),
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
    Availability { guests: Vec<String>, from: u32, till: u32, tell: Sender<Option<Availability>> },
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
    Saved { operation: String, event: Box<Event>, words: String },
    /// For each time of an offer what stands in the calendar now, or nothing where that did not work.
    Held(u32, Vec<Option<Event>>),
    /// The key of an address, to be kept or with nothing in it to be thrown away. Says whether that went well.
    Key(String, String),
    /// Something did not work: in words, and whether the person was waiting for it.
    Trouble(String, bool),
    /// An event was not saved, so the window with it is needed again.
    Unsaved { operation: String, wish: Box<Wish>, why: String },
}

pub struct Work<T: Fn(Tell)> {
    pub line: Line,
    pub book: Book,
    pub staff: Staff,
    pub dir: PathBuf,
    pub tell: T,
    /// Consecutive local versions, ending at the last receipt for this account, calendar and event.
    pub own: HashMap<(String, String, String), Vec<String>>,
}

impl<T: Fn(Tell)> Work<T> {
    /// Goes on until the window ends it.
    pub fn run(mut self, asks: &Receiver<Ask>) {
        self.told();
        (self.tell)(Tell::Staff(Arc::new(self.staff.clone()), None));
        for wish in self.book.pending_creates.values().filter(|wish| self.line.keys.contains_key(&wish.account)) {
            (self.tell)(Tell::Unsaved { operation: String::new(), wish: Box::new(wish.clone()),
                why: "An earlier save was interrupted. Save again to check Google for the original event before retrying.".into() });
        }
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

    fn submit(&mut self, wish: &mut Wish, random: &str) -> Result<Event, Trouble> {
        if wish.meets && wish.meet_id.is_empty() { wish.meet_id = random.into(); }
        if wish.old.is_some() {
            return self.line.save(wish, random);
        }
        if wish.create_id.is_empty() {
            wish.create_id = crate::event_id(random);
            if self.book.pending_creates.contains_key(&wish.create_id) {
                return Err(Trouble::Other("that event ID is already in use.".into()));
            }
        } else {
            let original = self.book.pending_creates.get(&wish.create_id).ok_or_else(|| Trouble::Other("this save has already been resolved. Check your calendar.".into()))?;
            if let Some(event) = self.line.created(original)? {
                if original == wish { return Ok(event); }
                self.book.pending_creates.remove(&wish.create_id);
                self.book.put(event.clone());
                self.kept();
                if (wish.account.as_str(), wish.calendar.as_str()) != (&event.account, &event.calendar) {
                    wish.create_id.clear();
                    wish.meet_id.clear();
                    return Err(Trouble::Other("the original event was already saved to its first calendar. Saving this card will create another event.".into()));
                }
                wish.account.clone_from(&event.account);
                wish.calendar.clone_from(&event.calendar);
                wish.old = Some(Box::new(event));
                wish.create_id.clear();
                return Err(Trouble::Other("the original event was already saved. Review your changes before updating it.".into()));
            }
            if wish.account != original.account || wish.calendar != original.calendar {
                return Err(Trouble::Other("the earlier save is unresolved. Check the original calendar before starting a new event elsewhere.".into()));
            }
        }
        self.book.pending_creates.insert(wish.create_id.clone(), wish.clone());
        self.book.save(&self.dir).map_err(|_| Trouble::Other("could not record this calendar request on this Mac. Nothing was sent.".into()))?;
        self.line.save(wish, random)
    }

    fn save(&mut self, mut wish: Box<Wish>, operation: String) {
        let same = |one: &&Event, old: &Event| (&one.account, &one.calendar, &one.id) == (&old.account, &old.calendar, &old.id);
        // The person was quicker than Google: this is meant for what their last change has made of the event, and not for what it was before.
        let key = |one: &Event| (one.account.clone(), one.calendar.clone(), one.id.clone());
        if let Some(old) = wish.old.as_ref()
            && let Some(versions) = self.own.get(&key(old)).filter(|versions| versions.contains(&old.etag))
            && let Some(new) = self.book.events.iter().find(|one| same(one, old)).cloned()
            && versions.last() == Some(&new.etag)
        {
            *wish = wish.onto(&new);
        }
        match self.submit(&mut wish, &operation) {
            Ok(event) => {
                self.book.pending_creates.remove(&wish.create_id);
                let (old, asked) = (wish.old.as_deref(), event.others().count());
                let said = match (old, asked) {
                    (None, 0) => "Added to your calendar".into(),
                    (None, 1) => format!("Invite sent to {}", event.others().next().map_or("your guest", |guest| guest.shown())),
                    (None, _) => format!("Invites sent to {asked} people"),
                    (_, 0) => "Event changed".into(),
                    (_, _) => "Event changed, and its guests were told".into(),
                };
                if let Some(old) = old.filter(|old| old.etag != event.etag) {
                    let versions = self.own.entry(key(old)).or_default();
                    if versions.last() != Some(&old.etag) {
                        versions.clear();
                        versions.push(old.etag.clone());
                    }
                    versions.push(event.etag.clone());
                }
                let many = !event.series.is_empty() || wish.repeats != crate::Repeat::Never;
                self.book.put(event.clone());
                self.kept();
                (self.tell)(Tell::Saved { operation, event: Box::new(event), words: said });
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
                (self.tell)(Tell::Unsaved { operation, wish, why: trouble.to_string() });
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
                if from < self.book.from || till > self.book.till || self.book.busy(from, till).is_none() {
                    // Around where the person looks, and with what they saw before when that is near.
                    let (from, till) = (from.saturating_sub(AROUND), till.saturating_add(AROUND));
                    let near = from < self.book.till && till > self.book.from && till.max(self.book.till) - from.min(self.book.from) < MOST;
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
            Ask::AllowHolds { account, calendar, on } => {
                let before = self.book.hold_calendars.clone();
                if !on {
                    self.book.hold_calendars.remove(&account);
                } else if self.book.primary(&account).is_some_and(|one| one.account == account && one.id == calendar) {
                    self.book.hold_calendars.insert(account, calendar);
                } else {
                    return (self.tell)(Tell::Trouble("That primary calendar is unavailable. No holds were enabled.".into(), true));
                }
                if let Err(error) = self.book.save(&self.dir) {
                    self.book.hold_calendars = before;
                    (self.tell)(Tell::Trouble(format!("Could not save the calendar permission for holds. {error}"), true));
                }
                self.told();
            }
            Ask::Save { wish, random } => self.save(wish, random),
            Ask::DismissCreate(id) => {
                self.book.pending_creates.remove(&id);
                self.kept();
            }
            Ask::UndoCreate(event) => {
                if event.is_mine && !event.id.is_empty() && !event.etag.is_empty() && event.others().next().is_none()
                    && self.book.events.iter().any(|now| now == event.as_ref()) {
                    self.do_it(Ask::Remove { event, all: false });
                } else {
                    (self.tell)(Tell::Trouble("This event changed. It was left in your calendar.".into(), true));
                }
            }
            Ask::Hold { offer, wishes } => {
                let mut held = vec![];
                for one in wishes {
                    let event = one.and_then(|(mut wish, random)| {
                        let primary = self.book.hold_calendar(&wish.account)?;
                        if primary.id != wish.calendar || primary.account != wish.account || wish.whole_day || !wish.create_id.is_empty() || !wish.guests.is_empty() || wish.old.is_some() || wish.meets
                            || wish.title != crate::HOLD_TITLE || !wish.about.is_empty() || !wish.place.is_empty() || wish.repeats != crate::Repeat::Never
                            || self.line.keys.iter().any(|(account, key)| !key.is_empty() && !self.book.accounts().contains(account))
                            || !self.book.busy(wish.start, wish.end)?.is_empty() { return None; }
                        // The offer already owns this ID. After any uncertain reply only read it back, never POST again.
                        wish.create_id = crate::event_id(&random);
                        self.line.save(&wish, &random).ok().or_else(|| self.line.created(&wish).ok().flatten())
                            .filter(|event| event.matches_hold(wish.start, wish.end))
                    });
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
            Ask::Availability { guests, from, till, tell } => {
                _ = tell.send(self.availability(from, till, &guests));
            }
            Ask::Forget(account) => {
                self.own.retain(|(owner, _, _), _| owner != &account);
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

    /// Every connected account must be known. A guest who declines to share is a separate warning.
    fn availability(&mut self, from: u32, till: u32, guests: &[String]) -> Option<Availability> {
        let accounts = self.book.accounts();
        if from >= till || !self.book.incomplete.is_empty() || !self.book.locked.is_empty()
            || self.line.keys.iter().any(|(account, key)| !key.is_empty() && !accounts.contains(account))
            || accounts.iter().any(|account| self.line.keys.get(account).is_none_or(String::is_empty)) {
            return None;
        }
        let first = accounts.first()?;
        let mut busy = match self.book.busy(from, till) {
            Some(busy) => busy,
            None => {
                let mut busy = vec![];
                for account in &accounts {
                    let ids: Vec<_> = self.book.own_calendars().filter(|one| &one.account == account).map(|one| one.id.clone()).collect();
                    if ids.is_empty() { return None; }
                    let mut answer = self.line.busy(account, &ids, from, till).ok()?;
                    for id in ids {
                        busy.extend(answer.remove(&id)??);
                    }
                }
                busy
            }
        };
        let mut known = self.line.busy(first, guests, from, till).unwrap_or_default();
        let mut unknown_guests = vec![];
        for guest in guests {
            match known.remove(guest).flatten() {
                Some(times) => busy.extend(times),
                None => unknown_guests.push(guest.clone()),
            }
        }
        Some(Availability { busy, unknown_guests })
    }

    /// Asks Google for everything.
    fn look(&mut self, waited: bool) {
        let accounts: Vec<String> = self.line.keys.iter().filter(|(_, key)| !key.is_empty()).map(|(account, _)| account.clone()).collect();
        if accounts.is_empty() {
            return;
        }
        let now = when::midnight(when::now(), 0);
        (self.book.from, self.book.till) = usual(self.book.from, self.book.till, now);
        (self.tell)(Tell::Busy(true));
        for account in accounts {
            match self.line.calendars(&account) {
                Ok(listed) => {
                    self.book.incomplete.remove(&account);
                    self.book.list(&account, listed);
                }
                Err(trouble) => {
                    self.book.incomplete.insert(account.clone());
                    self.trouble(&trouble, waited);
                }
            }
        }
        self.fetch(waited);
        let due: Vec<String> = self.staff.lists.iter().map(|list| list.account.clone()).filter(|account| self.staff.is_due(account, when::now())).collect();
        due.iter().for_each(|account| self.everyone(account, false));
        (self.tell)(Tell::Busy(false));
    }

    fn fetch(&mut self, waited: bool) {
        // A partial response may leave later calendars unqueried. Retain events for display only.
        self.book.coverage.clear();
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
        if let Some(ranges) = self.book.coverage.get_mut(&calendar.account) { ranges.remove(&calendar.id); }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_last_three_months() {
        const DAY: u32 = 86_400;
        let now = 20_000 * DAY;
        let kept = (now - 92 * DAY, now + 42 * DAY);
        // Nothing is here yet, or only what an earlier version kept.
        assert_eq!((usual(0, 0, now), usual(now - 14 * DAY, now + 42 * DAY, now)), (kept, kept));
        assert_eq!(usual(kept.0, kept.1, now + DAY), (kept.0 + DAY, kept.1 + DAY));
        // The person has looked at the summer after.
        assert_eq!(usual(kept.0, now + 100 * DAY, now), (kept.0, now + 100 * DAY));
    }
}
