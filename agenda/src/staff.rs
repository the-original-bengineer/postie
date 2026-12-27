//! The people whose calendars the person may want beside their own. At once these are the ones of their own company that they write to, hear from and meet. Everybody else
//! there comes from the directory of the company at Google, and only after the person has allowed that. It stays on this Mac, and no assistant gets it.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use engine::compose::is_address;
use engine::face::place;
use engine::people::{People, Person, closeness, is_machine, spaced};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::book::Book;
use crate::line::Trouble;

/// To read who works at the company, and nothing about it to change.
pub const SCOPE: &str = "https://www.googleapis.com/auth/directory.readonly";
/// So old it may get before it is asked for again.
const OLD: u32 = 24 * 3600;
/// With more people than this, the ones that the person deals with most stand first.
const MANY: usize = 10;
const NEAR: usize = 4;
/// So many are shown for what was typed, and so many of them who work elsewhere.
const FOUND: usize = 40;
const OTHERS: usize = 6;
/// Nobody at a company is called like this, and these have no calendar.
const DESKS: [&str; 22] = [
    "info", "hello", "hi", "support", "help", "admin", "accounts", "billing", "invoices", "sales", "contact", "office", "jobs", "careers", "team", "news", "marketing", "service", "enquiries", "notifications", "postmaster", "calendar",
];

/// Somebody as the directory of a company lists them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mate {
    pub name: String,
    pub address: String,
    /// What they do there, or in which part of the company.
    pub role: String,
    /// Where their photo is. Nothing for those who have only a letter.
    pub photo: String,
}

/// Why a directory is not here.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Why {
    #[default]
    Nothing,
    /// The person has not allowed it on Google's page.
    Closed,
    /// The project of the key does not have the People API yet.
    Off,
    /// The company does not show it to apps.
    Kept,
    Other(String),
}

/// What one account knows of its company.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct List {
    pub account: String,
    pub mates: Vec<Mate>,
    pub at: u32,
    pub why: Why,
}

/// The directories that the person has asked for.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Staff {
    pub lists: Vec<List>,
}

/// Whether nobody in particular reads this address.
fn is_desk(address: &str) -> bool {
    DESKS.contains(&address.split('@').next().unwrap_or_default()) || is_machine(address)
}

/// Whether one of these words begins like this. They come from `spaced`.
fn begins(words: &str, like: &str) -> bool {
    words.match_indices(like).any(|(at, _)| words[..at].ends_with(' '))
}

fn file(dir: &Path) -> PathBuf {
    dir.join("staff.json")
}

impl Staff {
    pub fn open(dir: &Path) -> Self {
        std::fs::read(file(dir)).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        let new = file(dir).with_extension("new");
        std::fs::write(&new, serde_json::to_vec(self)?)?;
        std::fs::rename(&new, file(dir))
    }

    pub fn of(&self, account: &str) -> Option<&List> {
        self.lists.iter().find(|list| list.account.eq_ignore_ascii_case(account))
    }

    /// Whether everybody is here.
    pub fn is_whole(&self, account: &str) -> bool {
        self.of(account).is_some_and(|list| !list.mates.is_empty())
    }

    /// Whether it should be asked for once more by itself. What the person has not allowed is left alone.
    pub fn is_due(&self, account: &str, now: u32) -> bool {
        self.of(account).is_some_and(|list| list.why != Why::Closed && now.saturating_sub(list.at) > OLD)
    }

    fn at(&mut self, account: &str) -> &mut List {
        let n = self.lists.iter().position(|list| list.account.eq_ignore_ascii_case(account)).unwrap_or_else(|| {
            self.lists.push(List { account: account.into(), ..List::default() });
            self.lists.len() - 1
        });
        &mut self.lists[n]
    }

    pub fn fill(&mut self, account: &str, mates: Vec<Mate>, now: u32) {
        // A company of one is what Google says of a directory that is as good as empty.
        *self.at(account) = List { account: account.into(), mates, at: now, why: Why::Nothing };
    }

    /// It did not come. Who was here stays, unless the person has taken it back.
    pub fn miss(&mut self, account: &str, trouble: &Trouble, now: u32) {
        let why = match trouble {
            // Nothing is known, so nothing is another one now.
            Trouble::Away | Trouble::SignIn(_) => return,
            Trouble::Closed => Why::Closed,
            Trouble::Off => Why::Off,
            Trouble::Other(why) if why.contains("directory sharing") || why.contains("domain user") => Why::Kept,
            other => Why::Other(other.to_string()),
        };
        let list = self.at(account);
        if why == Why::Closed {
            list.mates.clear();
        }
        (list.at, list.why) = (now, why);
    }

    pub fn forget(&mut self, account: &str) {
        self.lists.retain(|list| !list.account.eq_ignore_ascii_case(account));
    }

    pub fn find(&self, address: &str) -> Option<&Mate> {
        self.lists.iter().flat_map(|list| &list.mates).find(|mate| mate.address.eq_ignore_ascii_case(address))
    }

    /// How this address is called there.
    pub fn name(&self, address: &str) -> Option<&str> {
        self.find(address).map(|mate| &*mate.name).filter(|name| !name.is_empty())
    }

    /// Everybody whom the person knows from their mail, and after them the ones that only the directory knows. For the names that a field offers.
    pub fn with(&self, mail: &People) -> People {
        let known: HashSet<&str> = mail.list().iter().map(|one| &*one.address).collect();
        let more = self.lists.iter().flat_map(|list| &list.mates).filter(|mate| !known.contains(&*mate.address));
        let more: BTreeMap<&str, &Mate> = more.map(|mate| (&*mate.address, mate)).collect();
        if more.is_empty() {
            return mail.clone();
        }
        let more = more.into_values().map(|mate| Person { address: mate.address.clone(), name: mate.name.clone(), ..Person::default() });
        People::new(mail.list().iter().cloned().chain(more).collect())
    }
}

/// Somebody as the People API gives them. `None` for one without an address.
pub fn mate(given: &Value) -> Option<Mate> {
    let first = |what: &str| {
        let all = given[what].as_array()?;
        all.iter().find(|one| one["metadata"]["primary"] == true).or(all.first())
    };
    let words = |value: &Value| value.as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    let address = words(&first("emailAddresses")?["value"]).to_lowercase();
    let role = first("organizations").map(|one| [words(&one["title"]), words(&one["department"])].into_iter().find(|word| !word.is_empty()).unwrap_or_default());
    let photo = first("photos").filter(|one| one["default"] != true).map(|one| words(&one["url"])).filter(|at| at.starts_with("https://"));
    is_address(&address).then(|| Mate { name: first("names").map(|one| words(&one["displayName"])).unwrap_or_default(), address, role: role.unwrap_or_default(), photo: photo.unwrap_or_default() })
}

/// Somebody who can be picked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct One {
    pub name: String,
    pub address: String,
    pub role: String,
    pub photo: String,
    /// The account of the person that asks for their calendar: the one at the same company.
    pub account: String,
    /// The company of the person where they work too. Nothing for everybody else.
    firm: String,
    /// How much the person has to do with them.
    weight: f64,
    /// Their calendar was here when the list opened. They stay at the top until it closes, so that no line jumps away under the pointer.
    was_added: bool,
}

impl One {
    pub fn shown(&self) -> &str {
        if self.name.is_empty() { &self.address } else { &self.name }
    }
}

/// One company of the person.
#[derive(Clone, Debug, PartialEq)]
pub struct Firm {
    pub name: String,
    pub account: String,
    pub is_whole: bool,
    pub why: Why,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Heading(String),
    One(Rc<One>),
    /// An address that nobody here has.
    New(String),
}

/// Everybody who can be picked.
pub struct Crowd {
    all: Vec<Rc<One>>,
    /// The words of their names, and those of what they do, in the same order. The company in their address is no help: everybody has it.
    words: Vec<(String, String)>,
    mail: People,
    own: Vec<String>,
    first: String,
    pub firms: Vec<Firm>,
}

impl Crowd {
    /// `own` are the addresses of the person, who needs no calendar of their own beside their own.
    pub fn new(book: &Book, staff: &Staff, mail: People, own: &[String], now: u32) -> Self {
        let accounts = book.accounts();
        let own: Vec<String> = own.iter().chain(&accounts).map(|one| one.to_lowercase()).collect();
        let mut firms: Vec<Firm> = vec![];
        for account in &accounts {
            let Some(name) = place(account) else { continue };
            let list = staff.of(account);
            let new = Firm { name, account: account.clone(), is_whole: staff.is_whole(account), why: list.map(|list| list.why.clone()).unwrap_or_default() };
            match firms.iter_mut().find(|firm| firm.name == new.name) {
                // Two accounts at one company see the same people, so the one that sees them all speaks for both.
                Some(firm) if !firm.is_whole && new.is_whole => *firm = new,
                Some(_) => {}
                None => firms.push(new),
            }
        }
        let at = |address: &str| place(address).and_then(|name| firms.iter().find(|firm| firm.name == name));
        let mut found: HashMap<String, One> = HashMap::new();
        for firm in firms.iter().filter(|firm| firm.is_whole) {
            for mate in staff.of(&firm.account).into_iter().flat_map(|list| &list.mates) {
                found.entry(mate.address.clone()).or_insert_with(|| One {
                    name: mate.name.clone(), address: mate.address.clone(), role: mate.role.clone(), photo: mate.photo.clone(), account: firm.account.clone(), firm: firm.name.clone(), ..One::default()
                });
            }
        }
        let mut meet = |name: &str, address: &str, weight: f64| {
            let address = address.to_lowercase();
            if let Some(one) = found.get_mut(&address) {
                one.weight += weight;
                if one.name.is_empty() {
                    one.name = name.into();
                }
            } else if let Some(firm) = at(&address).filter(|firm| !firm.is_whole)
                // The directory knows who still works there. Without it a desk is recognised by its name.
                && !is_desk(&address)
            {
                found.insert(address.clone(), One { name: name.into(), address, account: firm.account.clone(), firm: firm.name.clone(), weight, ..One::default() });
            }
        };
        mail.list().iter().for_each(|one| meet(&one.name, &one.address, closeness(one, now)));
        // Whoever sits in the same meetings is close too, also without a mail.
        for event in &book.events {
            event.guests.iter().filter(|guest| !guest.is_room && !guest.is_me).for_each(|guest| meet(&guest.name, &guest.address, 1.0));
        }
        for (account, address) in &book.colleagues {
            let one = found.entry(address.clone()).or_insert_with(|| {
                let name = mail.list().iter().find(|one| one.address == *address).map(|one| one.name.clone()).filter(|name| !name.is_empty()).or_else(|| book.names.get(address).cloned());
                One { name: name.unwrap_or_default(), address: address.clone(), ..One::default() }
            });
            (one.was_added, one.account) = (true, account.clone());
        }
        own.iter().for_each(|address| _ = found.remove(address));
        let mut all: Vec<Rc<One>> = found.into_values().map(Rc::new).collect();
        all.sort_by_cached_key(|one| (one.shown().to_lowercase(), one.address.clone()));
        let words = all.iter().map(|one| (spaced(&format!("{} {}", one.name, one.address.split('@').next().unwrap_or_default())), spaced(&one.role))).collect();
        Self { all, words, mail, own, first: accounts.into_iter().next().unwrap_or_default(), firms }
    }

    /// The companies whose directory is not here yet.
    pub fn open(&self) -> impl Iterator<Item = &Firm> {
        self.firms.iter().filter(|firm| !firm.is_whole)
    }

    /// What the list shows for what was typed so far.
    pub fn rows(&self, typed: &str, now: u32) -> Vec<Row> {
        if typed.trim().is_empty() { self.everybody(now) } else { self.fitting(typed.trim(), now) }
    }

    fn everybody(&self, now: u32) -> Vec<Row> {
        let mut rows = vec![];
        let mut add = |heading: String, all: Vec<Rc<One>>| if !all.is_empty() {
            rows.push(Row::Heading(heading));
            rows.extend(all.into_iter().map(Row::One));
        };
        add("Beside Your Calendar".into(), self.all.iter().filter(|one| one.was_added).cloned().collect());
        for firm in &self.firms {
            let mut rest: Vec<Rc<One>> = self.all.iter().filter(|one| one.firm == firm.name && !one.was_added).cloned().collect();
            let mut near = vec![];
            if rest.len() > MANY {
                near = rest.clone();
                near.retain(|one| one.weight > 0.0);
                near.sort_by(|a, b| b.weight.total_cmp(&a.weight));
                near.truncate(NEAR);
                rest.retain(|one| !near.contains(one));
            }
            let who = match (firm.is_whole, near.is_empty()) { (true, true) => "Everyone at", (true, false) => "Everyone Else at", (false, true) => "People at", (false, false) => "More People at" };
            // With two companies the short list says of which one it is.
            add(if self.firms.len() > 1 { format!("You Work With Most at {}", firm.name) } else { "You Work With Most".into() }, near);
            add(format!("{who} {}", firm.name), rest);
        }
        if self.firms.is_empty() {
            let written = self.mail.suggest("", now, &[], FOUND).into_iter().filter(|one| one.sent > 0);
            add("People You Write To".into(), self.others(written).take(2 * OTHERS).collect());
        }
        rows
    }

    /// Those that are not in the list by themselves.
    fn others<'a>(&'a self, people: impl Iterator<Item = &'a Person>) -> impl Iterator<Item = Rc<One>> {
        let known: HashSet<&str> = self.all.iter().map(|one| &*one.address).chain(self.own.iter().map(String::as_str)).collect();
        people.filter(move |one| !known.contains(&*one.address)).map(|one| Rc::new(One { name: one.name.clone(), address: one.address.clone(), account: self.first.clone(), ..One::default() }))
    }

    fn fitting(&self, typed: &str, now: u32) -> Vec<Row> {
        let (low, asked) = (typed.to_lowercase(), spaced(typed));
        let asked: Vec<&str> = asked.split(' ').filter(|word| !word.is_empty()).collect();
        // The start of a name counts most, then what somebody does, as whoever looks for the designer may not know the name, and last the middle of a name.
        let fits = |one: &One, (name, role): &(String, String)| if low.contains('@') { one.address.starts_with(&low).then_some(3) } else {
            asked.iter().map(|word| {
                if begins(name, word) { Some(3) } else if begins(role, word) { Some(2) } else if word.len() > 2 && name.contains(word) { Some(1) } else { None }
            }).min().flatten()
        };
        let mut near: Vec<(u32, &Rc<One>)> = self.all.iter().zip(&self.words).filter_map(|(one, words)| Some((fits(one, words)?, one))).collect();
        near.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.weight.total_cmp(&a.1.weight)));
        near.truncate(FOUND);
        let near: Vec<Rc<One>> = near.into_iter().map(|one| one.1.clone()).collect();
        let is_meant = |one: &&Person| low.contains('@') || !is_desk(&one.address) && { let words = spaced(&format!("{} {}", one.name, one.address)); asked.iter().all(|word| begins(&words, word)) };
        let others: Vec<Rc<One>> = self.others(self.mail.suggest(typed, now, &[], FOUND).into_iter().filter(is_meant)).take(OTHERS).collect();
        let is_known = near.iter().chain(&others).any(|one| one.address == low) || self.own.contains(&low);
        let is_apart = !near.is_empty() && !others.is_empty();
        let mut rows: Vec<Row> = near.into_iter().map(Row::One).collect();
        if is_apart {
            rows.push(Row::Heading("Elsewhere".into()));
        }
        rows.extend(others.into_iter().map(Row::One));
        if !is_known && is_address(&low) {
            rows.push(Row::New(low));
        }
        rows
    }

    /// The account that asks for the calendar of somebody whose address was typed.
    pub fn through(&self, address: &str) -> &str {
        place(address).and_then(|name| self.firms.iter().find(|firm| firm.name == name)).map_or(&*self.first, |firm| &*firm.account)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::{Calendar, Event, Guest};

    const NOW: u32 = 1_800_000_000;

    fn person(name: &str, address: &str, sent: u32, received: u32) -> Person {
        Person { name: name.into(), address: address.into(), sent, received, last: NOW - 86_400 }
    }

    fn book(accounts: &[&str]) -> Book {
        Book { calendars: accounts.iter().map(|one| Calendar { account: (*one).into(), id: (*one).into(), is_main: true, ..Calendar::default() }).collect(), ..Book::default() }
    }

    fn mail() -> People {
        People::new(vec![
            person("Ben", "ben@northlane.example", 3, 3), person("Laura Stone", "laura@northlane.example", 40, 60), person("", "omar@northlane.example", 2, 1), person("Northlane", "info@northlane.example", 9, 9),
            person("Robot", "no-reply@northlane.example", 0, 90), person("Priya Nair", "priya@harbor.example", 12, 8), person("Old Friend", "friend@gmail.com", 5, 5),
        ])
    }

    fn said(rows: &[Row]) -> Vec<String> {
        rows.iter().map(|row| match row { Row::Heading(words) => format!("# {words}"), Row::One(one) => one.shown().into(), Row::New(address) => format!("+ {address}") }).collect()
    }

    fn mates(count: usize) -> Vec<Mate> {
        let mut all: Vec<Mate> = (0..count).map(|n| Mate { name: format!("Person {n:02}"), address: format!("p{n}@northlane.example"), ..Mate::default() }).collect();
        all.push(Mate { name: "Laura Stone".into(), address: "laura@northlane.example".into(), role: "Lead Designer".into(), photo: "https://photos.example/l".into() });
        all
    }

    #[test]
    fn reads_the_directory() {
        let given = json!({
            "names": [{ "displayName": "Other" }, { "metadata": { "primary": true }, "displayName": " Laura  Stone " }],
            "emailAddresses": [{ "metadata": { "primary": true }, "value": "Laura@Northlane.example" }, { "value": "l@northlane.example" }],
            "organizations": [{ "department": "Design" }], "photos": [{ "url": "https://photos.example/l", "default": true }],
        });
        assert_eq!(mate(&given), Some(Mate { name: "Laura Stone".into(), address: "laura@northlane.example".into(), role: "Design".into(), photo: String::new() }));
        assert_eq!(mate(&json!({ "names": [{ "displayName": "Meeting room" }] })), None);
        assert_eq!(mate(&json!({ "emailAddresses": [{ "value": "nothing" }] })), None);
    }

    #[test]
    fn begins_with_the_colleagues_that_the_mail_knows() {
        let mut book = book(&["ben@northlane.example"]);
        let guest = |name: &str, address: &str, is_room| Guest { name: name.into(), address: address.into(), is_room, ..Guest::default() };
        book.events = vec![Event { guests: vec![guest("Mia Chen", "Mia@Northlane.example", false), guest("Big Room", "room@northlane.example", true), guest("Zed", "zed@else.example", false)], ..Event::default() }];
        let crowd = Crowd::new(&book, &Staff::default(), mail(), &["me@other.example".into()], NOW);
        // No robot, no desk, no room, nobody from elsewhere, and not the person.
        assert_eq!(said(&crowd.rows("", NOW)), ["# People at northlane.example", "Laura Stone", "Mia Chen", "omar@northlane.example"]);
        assert_eq!(crowd.open().map(|firm| (&*firm.name, &firm.why)).collect::<Vec<_>>(), [("northlane.example", &Why::Nothing)]);
        // Whoever is looked for by name can work anywhere, and an address that nobody has can still be taken.
        // The company stands in each address, so it says nothing about anybody. A letter in the middle of it does not either.
        assert_eq!(said(&crowd.rows("la", NOW)), ["Laura Stone"]);
        assert_eq!(said(&crowd.rows("STO lau", NOW)), ["Laura Stone"]);
        assert_eq!(said(&crowd.rows("hen", NOW)), ["Mia Chen"]);
        assert_eq!(said(&crowd.rows("omar@north", NOW)), ["omar@northlane.example"]);
        assert_eq!((said(&crowd.rows("priya", NOW)), said(&crowd.rows("harbor", NOW))), (vec!["Priya Nair".to_string()], vec!["Priya Nair".to_string()]));
        assert_eq!(said(&crowd.rows("New@Harbor.example", NOW)), ["+ new@harbor.example"]);
        assert_eq!(said(&crowd.rows("laura@northlane.example", NOW)), ["Laura Stone"]);
        assert!(crowd.rows("ben@northlane.example", NOW).is_empty() && crowd.rows("nobody", NOW).is_empty());
    }

    #[test]
    fn shows_everybody_of_the_company() {
        let mut book = book(&["ben@northlane.example"]);
        let mut staff = Staff::default();
        staff.fill("ben@northlane.example", mates(3), NOW);
        let crowd = Crowd::new(&book, &staff, mail(), &[], NOW);
        // Omar has left, which only the directory knows.
        assert_eq!(said(&crowd.rows("", NOW)), ["# Everyone at northlane.example", "Laura Stone", "Person 00", "Person 01", "Person 02"]);
        assert_eq!(crowd.open().count(), 0);
        assert_eq!(said(&crowd.rows("omar", NOW)), ["omar@northlane.example"]);
        assert_eq!((said(&crowd.rows("design", NOW)), said(&crowd.rows("lead des", NOW))), (vec!["Laura Stone".to_string()], vec!["Laura Stone".to_string()]));
        // In a long list the ones the person knows come first, and those who are here already before them.
        staff.fill("ben@northlane.example", mates(30), NOW);
        book.colleagues = vec![("ben@northlane.example".into(), "p7@northlane.example".into()), ("ben@northlane.example".into(), "zed@else.example".into())];
        book.names.insert("zed@else.example".into(), "Zed".into());
        let rows = Crowd::new(&book, &staff, mail(), &[], NOW).rows("", NOW);
        assert_eq!(said(&rows)[..7], ["# Beside Your Calendar", "Person 07", "Zed", "# You Work With Most", "Laura Stone", "# Everyone Else at northlane.example", "Person 00"]);
        assert_eq!(rows.len(), 35);
    }

    #[test]
    fn asks_through_the_account_of_the_same_company() {
        let book = book(&["ben@gmail.com", "ben@northlane.example", "ben@harbor.example"]);
        let crowd = Crowd::new(&book, &Staff::default(), mail(), &[], NOW);
        let of = |typed: &str| crowd.rows(typed, NOW).into_iter().find_map(|row| if let Row::One(one) = row { Some(one.account.clone()) } else { None }).unwrap();
        assert_eq!((&*of("laura"), &*of("priya"), &*of("friend")), ("ben@northlane.example", "ben@harbor.example", "ben@gmail.com"));
        assert_eq!((crowd.through("new@harbor.example"), crowd.through("new@else.example")), ("ben@harbor.example", "ben@gmail.com"));
        assert_eq!(said(&crowd.rows("", NOW)), ["# People at northlane.example", "Laura Stone", "omar@northlane.example", "# People at harbor.example", "Priya Nair"]);
        // Somebody without a company sees whom they write to.
        let alone = Crowd::new(&self::book(&["ben@gmail.com"]), &Staff::default(), mail(), &["ben@northlane.example".into()], NOW);
        assert_eq!(said(&alone.rows("", NOW))[..3], ["# People You Write To", "Laura Stone", "Priya Nair"]);
        assert!(alone.firms.is_empty());
    }

    #[test]
    fn keeps_what_it_has_when_google_does_not_answer() {
        let dir = std::env::temp_dir().join(format!("staff-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut staff, me) = (Staff::default(), "ben@northlane.example");
        assert!(!staff.is_due(me, NOW), "nobody asks for what the person did not want");
        staff.fill(me, mates(2), NOW);
        staff.miss(me, &Trouble::Away, NOW + 9);
        assert!(staff.is_whole(me) && !staff.is_due(me, NOW + 60) && staff.is_due(me, NOW + 2 * OLD));
        staff.miss(me, &Trouble::Off, NOW + 9);
        assert!(staff.is_whole(me) && staff.of(me).unwrap().why == Why::Off);
        staff.miss(me, &Trouble::Other("The G Suite domain admin has disabled external directory sharing.".into()), NOW);
        assert_eq!(staff.of(me).unwrap().why, Why::Kept);
        staff.save(&dir).unwrap();
        assert_eq!(Staff::open(&dir), staff);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!((staff.name("P1@northlane.example"), staff.name("x@northlane.example")), (Some("Person 01"), None));
        assert_eq!(staff.with(&mail()).suggest("pers", NOW, &[], 8).iter().map(|one| &*one.name).collect::<Vec<_>>(), ["Person 00", "Person 01"]);
        assert_eq!(staff.with(&mail()).suggest("laura", NOW, &[], 8).len(), 1);
        // Taken back is taken away.
        staff.miss(me, &Trouble::Closed, NOW);
        assert!(!staff.is_whole(me) && !staff.is_due(me, NOW + 2 * OLD));
        staff.forget(me);
        assert!(staff.lists.is_empty());
    }
}
