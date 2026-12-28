//! The companies that the person works with, worked out from whom they write to: everybody at one place who writes and is written to. Addresses that anybody can have say nothing
//! about a company, so nobody is found by them.
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, PoisonError, RwLock};

use crate::doubt::is_public;
use crate::guard::owned;
use crate::index::{DRAFT, GONE, INBOX, Index, LIST, Row, SPAM, TRASH};
use crate::people::{Person, addresses, closeness, is_machine};
use crate::place::Folder;
use crate::rhythm::{self, Silence};
use crate::store::{Head, Store};
use crate::when;

type Result<T> = rusqlite::Result<T>;

/// Fewer mails to them than this, or none from them, and it was no work together.
const LEAST: u32 = 2;
/// Whom the person has not heard of for so long is no client any more, until they write again.
const LONG: u32 = 2 * 365 * 86_400;
/// The list of all clients goes back so far.
const LATELY: u32 = 90 * 86_400;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Firm {
    /// "chenandmoss.example".
    pub place: String,
    /// "Chenandmoss".
    pub name: String,
    /// The closest first.
    pub people: Vec<Person>,
    pub sent: u32,
    pub received: u32,
    pub last: u32,
}

/// These are no clients, because the person has said so.
static HIDDEN: RwLock<Vec<String>> = RwLock::new(vec![]);

pub fn hide(places: &[String]) {
    *HIDDEN.write().unwrap_or_else(PoisonError::into_inner) = places.to_vec();
}

/// The place of an address that says for whom somebody works.
pub fn place(address: &str) -> Option<String> {
    let place = owned(address.rsplit_once('@')?.1.trim_end_matches('.')).to_lowercase();
    (place.contains('.') && !is_public(&place)).then_some(place)
}

/// The places of everybody on a mail, whoever wrote it, each once. The search `with:` finds the same ones.
pub fn places(head: &Head) -> Vec<String> {
    let mut all: Vec<String> = addresses(&head.from).into_iter().chain(addresses(&head.to)).filter_map(|(_, address)| place(&address)).collect();
    all.sort_unstable();
    all.dedup();
    all
}

/// "weber-messebau.example" is "Weber Messebau".
pub fn name(place: &str) -> String {
    let words = place.split('.').next().unwrap_or_default().split(['-', '_']).filter(|word| !word.is_empty());
    words.map(|word| {
        let mut letters = word.chars();
        // Three letters are nearly always letters of longer words.
        if word.chars().count() < 4 { word.to_uppercase() } else { letters.next().into_iter().flat_map(char::to_uppercase).chain(letters).collect() }
    }).collect::<Vec<_>>().join(" ")
}

/// By the alphabet, for whoever looks for one of them in a list. Two that are called the same stay in their order.
pub fn by_name(all: &mut [Firm]) {
    all.sort_by_cached_key(|firm| firm.name.trim().to_lowercase());
}

/// The search that finds everything with them.
pub fn search(place: &str) -> String {
    format!("with:{place}")
}

/// Those whom the person writes to, the closest first. `own` are the addresses of the person.
pub fn firms(people: &[Person], own: &[String], hidden: &[String], now: u32) -> Vec<Firm> {
    let own: Vec<String> = own.iter().filter_map(|own| place(own)).collect();
    let mut all: BTreeMap<String, Firm> = BTreeMap::new();
    for person in people.iter().filter(|person| !is_machine(&person.address)) {
        let Some(place) = place(&person.address).filter(|place| !own.contains(place) && !hidden.contains(place)) else { continue };
        let firm = all.entry(place.clone()).or_insert_with(|| Firm { name: name(&place), place, ..Firm::default() });
        (firm.sent, firm.received, firm.last) = (firm.sent + person.sent, firm.received + person.received, firm.last.max(person.last));
        firm.people.push(person.clone());
    }
    let mut all: Vec<(f64, Firm)> = all.into_values().filter(|firm| firm.sent >= LEAST && firm.received > 0 && firm.last.saturating_add(LONG) > now).map(|mut firm| {
        firm.people.sort_by(|a, b| closeness(b, now).total_cmp(&closeness(a, now)));
        (firm.people.iter().map(|person| closeness(person, now)).sum(), firm)
    }).collect();
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    all.into_iter().map(|one| one.1).collect()
}

/// Works out who is a client and which conversations are with one. What was found about a mail does not change.
#[derive(Default)]
pub struct Clients {
    all: Arc<Vec<Firm>>,
    /// For which `when` that was: new mail makes it again, and so does another word of the person.
    of: Option<(usize, Vec<String>)>,
    places: HashMap<u32, Vec<String>>,
    /// On which days somebody wrote from each place, and up to which mail that is known.
    days: HashMap<String, BTreeSet<u32>>,
    read: u32,
    /// For which mails, clients and day the last weeks were counted, and how it went.
    talked: Option<((usize, usize, u32), Arc<Talks>)>,
}

/// How many mails went either way with each place, in as many pieces of the last weeks, the oldest first.
pub type Talks = HashMap<String, [u16; PIECES]>;
pub const PIECES: usize = 36;
/// So many days are in all of them.
pub const TALKED: u32 = 84;

/// So far back it matters on which days somebody wrote.
const HEARD: u32 = 400 * 86_400;

/// Days since 1970, by the clock of the person.
fn day(time: u32) -> u32 {
    (i64::from(time) + i64::from(when::offset(time))).div_euclid(86_400) as u32
}

/// In which of the pieces this moment lies.
pub fn piece(time: u32, now: u32) -> Option<usize> {
    let ago = day(now).checked_sub(day(time)).filter(|ago| *ago < TALKED)?;
    Some(((TALKED - 1 - ago) as usize * PIECES) / TALKED as usize)
}

impl Clients {
    /// How much was written with each client in the last weeks, by both sides.
    pub fn talks(&mut self, store: &Store, index: &Index, now: u32) -> Result<Arc<Talks>> {
        let all = self.all(store, index, now)?;
        let of = (index.len(), all.len(), day(now));
        if let Some((_, talks)) = self.talked.as_ref().filter(|(then, _)| *then == of) {
            return Ok(talks.clone());
        }
        let mut talks: Talks = all.iter().map(|firm| (firm.place.clone(), [0; PIECES])).collect();
        for mail in (0..index.len() as u32).filter(|mail| index.flags(*mail) & (DRAFT | GONE | TRASH | SPAM | LIST) == 0) {
            let Some(piece) = piece(index.date(mail), now) else { continue };
            for place in self.with(store, mail)? {
                if let Some(talks) = talks.get_mut(place) {
                    talks[piece] = talks[piece].saturating_add(1);
                }
            }
        }
        let talks = Arc::new(talks);
        self.talked = Some((of, talks.clone()));
        Ok(talks)
    }

    /// The clients who have not written for much longer than they usually do, the closest first.
    pub fn quiet(&mut self, store: &Store, index: &Index, now: u32) -> Result<Vec<(Firm, Silence)>> {
        let all = self.all(store, index, now)?;
        let (writers, last) = store.writers(self.read, now.saturating_sub(HEARD))?;
        for (date, from) in writers {
            for (_, address) in addresses(&from).into_iter().take(1).filter(|(_, address)| !is_machine(address)) {
                if let Some(place) = place(&address) {
                    self.days.entry(place).or_default().insert(day(date));
                }
            }
        }
        self.read = last + 1;
        Ok(all.iter().filter_map(|firm| Some((firm.clone(), rhythm::silence(self.days.get(&firm.place)?, day(now))?))).collect())
    }

    pub fn all(&mut self, store: &Store, index: &Index, now: u32) -> Result<Arc<Vec<Firm>>> {
        let hidden = HIDDEN.read().unwrap_or_else(PoisonError::into_inner).clone();
        if self.of.as_ref() != Some(&(index.len(), hidden.clone())) {
            let own: Vec<String> = store.accounts()?.into_iter().map(|own| own.address).collect();
            self.all = Arc::new(firms(store.people()?.list(), &own, &hidden, now));
            self.of = Some((index.len(), hidden));
        }
        Ok(self.all.clone())
    }

    /// The conversations of the last months in the Inbox with any of them, the newest first.
    pub fn rows(&mut self, store: &Store, index: &mut Index, account: Option<u16>, now: u32) -> Result<Vec<Row>> {
        let all = self.all(store, index, now)?;
        let mut filter = Folder::Inbox.filter(account, 0);
        filter.since = now.saturating_sub(LATELY);
        let mut rows = index.place(&filter);
        let mut trouble = None;
        rows.retain(|row| row.flags & INBOX != 0 && match self.with(store, row.mail) {
            Ok(places) => places.iter().any(|place| all.iter().any(|firm| firm.place == *place)),
            Err(e) => { trouble = Some(e); false }
        });
        trouble.map_or(Ok(rows), Err)
    }

    /// The places of everybody on a mail, remembered.
    fn with(&mut self, store: &Store, mail: u32) -> Result<&[String]> {
        if !self.places.contains_key(&mail) {
            self.places.insert(mail, places(&store.head(mail)?));
        }
        Ok(&self.places[&mail])
    }
}

/// A picture that stands in a signature and no file that somebody has sent.
pub fn is_decoration(name: &str) -> bool {
    let low = name.to_lowercase();
    let stem = low.rsplit_once('.').map_or(&*low, |(stem, _)| stem);
    let numbered = |begin: &str| stem.strip_prefix(begin).is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()));
    low.ends_with(".ics") || low.ends_with(".vcf") || low.ends_with(".p7s") || low == "smime.p7m" || low.ends_with(".gif")
        || numbered("image") || numbered("outlook-") || ["logo", "signature", "facebook", "linkedin", "instagram", "twitter", "icon"].iter().any(|word| stem.starts_with(word)) && !low.ends_with(".pdf")
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u32 = 86_400;

    fn person(address: &str, sent: u32, received: u32, ago: u32) -> Person {
        Person { address: address.into(), name: String::new(), sent, received, last: 1_000 * DAY - ago * DAY }
    }

    #[test]
    fn finds_the_companies() {
        let people = [
            person("laura@chenandmoss.example", 9, 12, 1), person("tomas@mail.chenandmoss.example", 1, 4, 3), person("noreply@chenandmoss.example", 0, 90, 0), person("priya@casaoliva.example", 30, 20, 2),
            person("sam@gmail.com", 50, 50, 0), person("mei@studionorte.example", 80, 80, 0), person("shop@books.example", 0, 40, 1), person("once@hotel.example", 1, 1, 5), person("old@past.example", 20, 20, 900), person("x@hidden.example", 9, 9, 1),
        ];
        let all = firms(&people, &["ana@studionorte.example".into(), "ana@gmail.com".into()], &["hidden.example".into()], 1_000 * DAY);
        assert_eq!(all.iter().map(|firm| &*firm.place).collect::<Vec<_>>(), ["casaoliva.example", "chenandmoss.example"]);
        assert_eq!((all[1].sent, all[1].received, all[1].last, all[1].people.len(), &*all[1].people[0].address), (10, 16, 999 * DAY, 2, "laura@chenandmoss.example"));
    }

    #[test]
    fn puts_a_day_in_its_piece() {
        let now = 20_000 * DAY + DAY / 2;
        let of = |ago: u32| piece(now - ago * DAY, now);
        assert_eq!([of(0), of(1), of(82), of(83), of(84)], [Some(35), Some(35), Some(0), Some(0), None]);
        assert!((0..83).all(|ago| of(ago) >= of(ago + 1)));
        // The clock of the sender can be ahead of ours.
        assert_eq!(piece(now + 3 * DAY, now), None);
    }

    #[test]
    fn puts_them_in_the_order_of_the_alphabet() {
        let mut all = ["weber", "ABC", "Casa Oliva", " brio", "4 Seasons", "Weber"].map(|name| Firm { name: name.into(), ..Firm::default() });
        by_name(&mut all);
        assert_eq!(all.each_ref().map(|firm| &*firm.name), ["4 Seasons", "ABC", " brio", "Casa Oliva", "weber", "Weber"]);
    }

    #[test]
    fn names_a_company() {
        assert_eq!(["weber-messebau.example", "abc.example", "casaoliva.example"].map(name), ["Weber Messebau", "ABC", "Casaoliva"]);
        assert_eq!((place("Laura@Mail.Chen.example"), place("sam@gmail.com"), place("nobody")), (Some("chen.example".into()), None, None));
        assert_eq!(search("chen.example"), "with:chen.example");
    }

    #[test]
    fn finds_everybody_on_a_mail() {
        // One of theirs wrote last, and the other company is only copied in. The mail is with both.
        let head = Head { from: "Laura <laura@chen.example>".into(), to: "ana@gmail.com, Tom <tom@mail.weber.example>, li@chen.example".into(), ..Head::default() };
        assert_eq!(places(&head), ["chen.example", "weber.example"]);
    }

    #[test]
    fn knows_what_is_only_decoration() {
        assert!(["image001.png", "Outlook-1a2b.png", "logo.png", "invite.ics", "smime.p7s", "LinkedIn.png"].iter().filter(|name| is_decoration(name)).count() >= 5);
        assert!(["Menu.pdf", "image of the shop.jpg", "logo-final.pdf", "Plan 001.png", "Offer.docx"].iter().all(|name| !is_decoration(name)));
    }
}
