//! What is known of the calendars, on this Mac too, so that the week is there at once and without a network.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{Answer, Calendar, Event};

/// Colleagues get these one after the other.
const COLORS: [u32; 6] = [0x8e_24_aa, 0x0b_80_43, 0xe6_7c_73, 0x03_9b_e5, 0xf6_bf_26, 0x61_61_61];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Book {
    pub calendars: Vec<Calendar>,
    pub events: Vec<Event>,
    /// Requested display range. Only completed reads establish coverage, separately for each source.
    pub coverage: BTreeMap<String, BTreeMap<String, (u32, u32)>>,
    /// Accounts whose list of calendars could not be refreshed.
    pub incomplete: BTreeSet<String>,
    /// Only a primary calendar the person explicitly chose may receive automatic holds.
    pub hold_calendars: BTreeMap<String, String>,
    /// Saved before posting an event so a lost reply or restart cannot turn a retry into a new invite.
    pub pending_creates: BTreeMap<String, crate::Wish>,
    /// How often each series comes back, by account and by its name at Google.
    pub rules: BTreeMap<String, BTreeMap<String, crate::series::Rule>>,
    /// Series that were cut in two, until the second part is known to be there. By its name.
    pub splits: BTreeMap<String, Split>,
    pub from: u32,
    pub till: u32,
    /// Those that the person has switched on or off here: the account and the name, and whether it shows.
    pub wishes: BTreeSet<(String, String, bool)>,
    /// Colleagues whose calendars the person wants to see: by which account, and whose.
    pub colleagues: Vec<(String, String)>,
    /// How they are called, by address.
    pub names: BTreeMap<String, String>,
    /// These accounts have to be connected again.
    pub locked: BTreeSet<String>,
}

/// The old series ends already, and its later part may be missing. Enough to put it back.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Split {
    pub account: String,
    pub calendar: String,
    pub series: String,
    /// The end that it was given, and what it has to get back.
    pub until: String,
    pub was: serde_json::Value,
}

fn file(dir: &Path) -> PathBuf {
    dir.join("agenda.json")
}

impl Book {
    pub fn open(dir: &Path) -> Self {
        std::fs::read(file(dir)).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        let new = file(dir).with_extension("new");
        std::fs::write(&new, serde_json::to_vec(self)?)?;
        std::fs::rename(&new, file(dir))
    }

    pub fn accounts(&self) -> Vec<String> {
        let mut all: Vec<String> = vec![];
        self.calendars.iter().filter(|one| !all.contains(&one.account)).map(|one| one.account.clone()).collect::<Vec<_>>().into_iter().for_each(|one| if !all.contains(&one) { all.push(one) });
        all
    }

    /// Whether the person sees this one. What Google shows is only where it begins.
    fn shows(&self, calendar: &Calendar) -> bool {
        let named = |on: bool| self.wishes.contains(&(calendar.account.clone(), calendar.id.clone(), on));
        named(true) || !named(false) && calendar.shown
    }

    pub fn show(&mut self, account: &str, id: &str, on: bool) {
        self.wishes.remove(&(account.into(), id.into(), !on));
        self.wishes.insert((account.into(), id.into(), on));
        self.calendars.iter_mut().filter(|one| one.account == account && one.id == id).for_each(|one| one.shown = on);
    }

    /// The calendars of one account as Google lists them now, with the colleagues that this account sees.
    pub fn list(&mut self, account: &str, listed: Vec<Calendar>) {
        let at = self.calendars.iter().position(|one| one.account == account).unwrap_or(self.calendars.len());
        let before: Vec<Calendar> = self.calendars.extract_if(.., |one| one.account == account).collect();
        let mut all = listed;
        let asked: Vec<&str> = self.colleagues.iter().filter(|one| one.0 == account).map(|one| &*one.1).collect();
        for one in asked {
            if !all.iter().any(|other| other.id.eq_ignore_ascii_case(one)) {
                // Everybody keeps their colour when others come and go. A new one gets the colour that the fewest have.
                let old = before.iter().find(|old| old.is_guest && old.id.eq_ignore_ascii_case(one));
                let worn = |color: &u32| before.iter().chain(&all).filter(|other| other.is_guest && other.color == *color).count();
                let color = old.map(|old| old.color).or_else(|| COLORS.into_iter().min_by_key(worn)).unwrap_or_default();
                let name = self.names.get(one).filter(|name| !name.is_empty()).cloned().unwrap_or(one.into());
                all.push(Calendar { name, trouble: old.map(|old| old.trouble.clone()).unwrap_or_default(), ..crate::line::guest(account, one, color) });
            }
        }
        all.iter_mut().for_each(|one| one.shown = self.shows(one));
        let at = at.min(self.calendars.len());
        self.calendars.splice(at..at, all);
        self.locked.remove(account);
        let known: BTreeSet<(String, String)> = self.calendars.iter().map(|one| (one.account.clone(), one.id.clone())).collect();
        self.events.retain(|one| known.contains(&(one.account.clone(), one.calendar.clone())));
        self.coverage.retain(|account, ranges| {
            ranges.retain(|id, _| known.contains(&(account.clone(), id.clone())));
            !ranges.is_empty()
        });
    }

    /// Everything of one calendar anew.
    pub fn fill(&mut self, calendar: &Calendar, events: Vec<Event>) {
        self.events.retain(|one| !calendar.is(one));
        self.events.extend(events);
        self.coverage.entry(calendar.account.clone()).or_default().insert(calendar.id.clone(), (self.from, self.till));
    }

    /// One event is another one now, or a new one.
    pub fn put(&mut self, event: Event) {
        self.events.retain(|one| (&one.account, &one.calendar, &one.id) != (&event.account, &event.calendar, &event.id));
        self.events.push(event);
    }

    /// The rule of the series that this one is of, if it is known.
    pub fn rule(&self, event: &Event) -> Option<&crate::series::Rule> {
        self.rules.get(&event.account)?.get(&event.series)
    }

    pub fn forget(&mut self, account: &str) {
        self.rules.remove(account);
        self.splits.retain(|_, one| one.account != account);
        self.pending_creates.retain(|_, wish| wish.account != account);
        self.hold_calendars.remove(account);
        self.coverage.remove(account);
        self.incomplete.remove(account);
        self.calendars.retain(|one| one.account != account);
        self.events.retain(|one| one.account != account);
        self.colleagues.retain(|one| one.0 != account);
        self.names.retain(|address, _| self.colleagues.iter().any(|one| one.1 == *address));
        self.wishes.retain(|one| one.0 != account);
        self.locked.remove(account);
    }

    /// What the person sees between these moments, each with its colour. One that stands in several of their calendars comes once.
    pub fn seen(&self, from: u32, till: u32) -> Vec<(&Event, &Calendar)> {
        let mut seen = BTreeSet::new();
        let shown = self.calendars.iter().filter(|one| one.shown);
        let mut all: Vec<(&Event, &Calendar)> = shown.flat_map(|calendar| self.events.iter().filter(|one| calendar.is(one)).map(move |one| (one, calendar))).filter(|(one, _)| one.start < till && one.end > from).collect();
        // The own copy of an event says more than the one of a colleague.
        all.sort_by_key(|(_, calendar)| (!calendar.is_main, !calendar.may_write));
        all.retain(|(one, _)| one.uid.is_empty() || seen.insert((one.uid.clone(), one.start)));
        all.sort_by_key(|(one, _)| (one.start, std::cmp::Reverse(one.end)));
        all
    }

    pub fn own_calendars(&self) -> impl Iterator<Item = &Calendar> {
        self.calendars.iter().filter(|one| !one.is_guest && one.may_write && (one.is_main || one.shown))
    }

    /// Automatic holds never inherit the editor's cross-account fallback.
    pub fn primary(&self, address: &str) -> Option<&Calendar> {
        if address.is_empty() { return None; }
        let mut matching = self.own_calendars().filter(|one| one.is_main && one.account.eq_ignore_ascii_case(address)
            && !one.id.is_empty() && !self.locked.contains(&one.account) && !self.incomplete.contains(&one.account));
        let one = matching.next()?;
        matching.next().is_none().then_some(one)
    }

    pub fn hold_calendar(&self, address: &str) -> Option<&Calendar> {
        let one = self.primary(address)?;
        (self.hold_calendars.get(&one.account) == Some(&one.id)).then_some(one)
    }

    /// When the person is taken, by the calendars that are their own. `None` where not all of that time is known.
    pub fn busy(&self, from: u32, till: u32) -> Option<Vec<(u32, u32)>> {
        let accounts = self.accounts();
        if from >= till || accounts.is_empty() || !self.incomplete.is_empty() || !self.locked.is_empty()
            || accounts.iter().any(|account| !self.own_calendars().any(|one| &one.account == account))
            || self.own_calendars().any(|one| {
                self.coverage.get(&one.account).and_then(|ranges| ranges.get(&one.id))
                    .is_none_or(|&(start, end)| from < start || till > end)
            }) {
            return None;
        }
        Some(self.taken(from, till).map(|one| (one.start, one.end)).collect())
    }

    /// What the person is busy with in this time, as far as it is known here.
    pub fn taken(&self, from: u32, till: u32) -> impl Iterator<Item = &Event> {
        let own = self.own_calendars();
        own.flat_map(move |calendar| self.events.iter().filter(move |one| calendar.is(one) && one.is_busy() && one.start < till && one.end > from))
    }

    /// Meetings that begin in this time, for a word before each.
    pub fn next(&self, from: u32, till: u32) -> Vec<&Event> {
        let own = self.own_calendars();
        own.flat_map(|calendar| self.events.iter().filter(|one| calendar.is(one))).filter(|one| !one.whole_day && one.said != Answer::No && !one.is_veiled && (from..till).contains(&one.start)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calendar(id: &str, may_write: bool, shown: bool) -> Calendar {
        Calendar { account: "ben@x.example".into(), id: id.into(), may_write, is_main: id.contains('@'), shown, ..Calendar::default() }
    }

    fn event(calendar: &str, id: &str, start: u32, uid: &str) -> Event {
        Event { account: "ben@x.example".into(), calendar: calendar.into(), id: id.into(), uid: uid.into(), start, end: start + 10, said: Answer::Yes, ..Event::default() }
    }

    #[test]
    fn keeps_what_the_person_wants_to_see() {
        let mut book = Book { colleagues: vec![("ben@x.example".into(), "laura@x.example".into())], till: 1_000, ..Book::default() };
        book.list("ben@x.example", vec![calendar("ben@x.example", true, true), calendar("holidays", false, true)]);
        assert_eq!(book.calendars.iter().map(|one| (&*one.id, one.shown, one.is_guest)).collect::<Vec<_>>(), [("ben@x.example", true, false), ("holidays", true, false), ("laura@x.example", true, true)]);
        book.show("ben@x.example", "holidays", false);
        book.fill(&calendar("ben@x.example", true, true), vec![event("ben@x.example", "a", 100, "u1"), event("ben@x.example", "b", 50, "u2")]);
        book.fill(&calendar("holidays", false, true), vec![event("holidays", "c", 60, "u3")]);
        book.fill(&calendar("laura@x.example", false, true), vec![event("laura@x.example", "a", 100, "u1"), event("laura@x.example", "d", 70, "")]);
        // Google lists them again, and the wish of the person stays. What both have shows once, as their own.
        book.list("ben@x.example", vec![calendar("ben@x.example", true, true), calendar("holidays", false, true)]);
        assert_eq!(book.seen(0, 1_000).iter().map(|(one, calendar)| (&*one.id, &*calendar.id)).collect::<Vec<_>>(), [("b", "ben@x.example"), ("d", "laura@x.example"), ("a", "ben@x.example")]);
        assert_eq!(book.busy(0, 1_000), Some(vec![(100, 110), (50, 60)]));
        assert_eq!((book.busy(0, 1_001), book.next(40, 90).len()), (None, 1));
        let changed = Event { start: 500, end: 510, said: Answer::No, ..event("ben@x.example", "a", 0, "u1") };
        book.put(changed);
        assert_eq!(book.busy(0, 1_000), Some(vec![(50, 60)]));

        let dir = std::env::temp_dir().join(format!("agenda-book-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        book.save(&dir).unwrap();
        assert_eq!(Book::open(&dir), book);
        std::fs::remove_dir_all(&dir).unwrap();
        book.forget("ben@x.example");
        assert!(book.calendars.is_empty() && book.events.is_empty() && book.wishes.is_empty() && Book::open(&dir) == Book::default());
    }
}
