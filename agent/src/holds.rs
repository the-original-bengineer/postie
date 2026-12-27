//! The times that the person has offered somebody and that wait in their calendar until one is taken. Whoever shows them puts them there and takes them out again; here is only which mail
//! offers what, which answer takes which, and what stands in the calendar for it. Mail from before the person had this counts for nothing.
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use agenda::offer;
use engine::index::{DRAFT, GONE, Index, SENT, SPAM, TRASH};
use engine::people::{addresses, groups};
use engine::store::Store;
use serde_json::{Value, json};

use crate::style;

type Result<T> = std::result::Result<T, String>;

const OUT: u16 = GONE | TRASH | SPAM | DRAFT;
/// Mail is looked at for so long after it was sent, because this Mac may have slept.
const LATELY: u32 = 2 * 86_400;
const KEPT: usize = 200;

/// One offer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hold {
    /// The mail with the offer, and its date. After the mail was fetched anew its number belongs to another one.
    pub mail: u32,
    pub date: u32,
    /// Name and address of whoever may choose, and the address that the offer went out from.
    pub to: (String, String),
    pub account: String,
    pub title: String,
    pub times: Vec<(u32, u32)>,
    /// Account, calendar, event and version for each time. An empty entry cannot be released automatically.
    pub events: Vec<(String, String, String, String)>,
    /// Nothing is held for this any more.
    pub is_over: bool,
}

/// What has happened since the last look.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// The person has offered these times.
    Offered(Hold),
    /// The answer takes this one of them.
    Picked(Hold, usize),
}

#[derive(Clone, Debug, Default, PartialEq)]
struct All {
    /// When the person first had this.
    since: u32,
    seen: Vec<(u32, u32)>,
    holds: Vec<Hold>,
}

static WRITING: Mutex<()> = Mutex::new(());

fn file(dir: &Path) -> PathBuf {
    dir.join("holds.json")
}

fn number(value: &Value) -> Option<u32> {
    value.as_u64().and_then(|n| u32::try_from(n).ok())
}

fn read(dir: &Path) -> All {
    let two = |one: &Value| Some((number(&one[0])?, number(&one[1])?));
    let words = |one: &Value| one.as_str().unwrap_or_default().to_string();
    let hold = |one: &Value| Some(Hold {
        mail: number(&one["mail"])?, date: number(&one["date"])?, to: (words(&one["to"][0]), words(&one["to"][1])), account: words(&one["account"]), title: words(&one["title"]),
        times: one["times"].as_array()?.iter().filter_map(two).collect(),
        // Older records lack the actual destination account. Never guess it from the sending address.
        events: one["events"].as_array()?.iter().map(|one| serde_json::from_value(one.clone()).unwrap_or_default()).collect(), is_over: one["over"] == true,
    });
    let all: Value = std::fs::read(file(dir)).ok().and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default();
    All { since: number(&all["since"]).unwrap_or(0), seen: all["seen"].as_array().into_iter().flatten().filter_map(two).collect(), holds: all["holds"].as_array().into_iter().flatten().filter_map(hold).collect() }
}

fn write(dir: &Path, mut all: All) -> std::io::Result<()> {
    let (seen, holds) = (all.seen.len().saturating_sub(KEPT), all.holds.len().saturating_sub(KEPT));
    all.seen.drain(..seen);
    all.holds.drain(..holds);
    let holds: Value = all.holds.iter().map(|one| json!({ "mail": one.mail, "date": one.date, "to": one.to, "account": one.account, "title": one.title, "times": one.times, "events": one.events, "over": one.is_over })).collect();
    let new = file(dir).with_extension("new");
    std::fs::write(&new, json!({ "since": all.since, "seen": all.seen, "holds": holds }).to_string())?;
    std::fs::rename(&new, file(dir))
}

fn change<R>(dir: &Path, act: impl FnOnce(&mut All) -> R) -> std::io::Result<R> {
    let _one = WRITING.lock().unwrap_or_else(PoisonError::into_inner);
    let mut all = read(dir);
    let before = all.clone();
    let done = act(&mut all);
    if all != before {
        write(dir, all)?;
    }
    Ok(done)
}

/// From now on offers count, and not those from before.
pub fn begin(dir: &Path, now: u32) -> std::io::Result<()> {
    change(dir, |all| all.since = now)
}

/// Those that wait for an answer.
pub fn open(dir: &Path) -> Vec<Hold> {
    read(dir).holds.into_iter().filter(|one| !one.is_over).collect()
}

/// These stand in the calendar now for an offer.
pub fn put(dir: &Path, mail: u32, events: Vec<(String, String, String, String)>) -> std::io::Result<()> {
    change(dir, |all| if let Some(one) = all.holds.iter_mut().find(|one| one.mail == mail) { one.events = events })
}

/// Nothing is held for this offer any more.
pub fn end(dir: &Path, mail: u32) -> std::io::Result<()> {
    change(dir, |all| if let Some(one) = all.holds.iter_mut().find(|one| one.mail == mail) { one.is_over = true })
}

/// The offer that this event is held for, and which of its times it is.
pub fn of_event(dir: &Path, account: &str, calendar: &str, id: &str) -> Option<(Hold, usize)> {
    open(dir).into_iter().find_map(|one| {
        let n = one.events.iter().position(|(own, place, event, _)| !id.is_empty() && own == account && place == calendar && event == id)?;
        Some((one, n))
    })
}

/// Looks through what was sent and what has been answered since the last time. Each offer and each answer is told once.
pub fn look(store: &Store, index: &Index, dir: &Path, now: u32) -> Result<Vec<News>> {
    let own = store.accounts().map_err(|trouble| trouble.to_string())?;
    let mut all = read(dir);
    let before = all.clone();
    if all.since == 0 {
        all.since = now;
    }
    let mut news = vec![];
    // What came last stands at the end, but old mail may come in later.
    for mail in 0..index.len() as u32 {
        let (flags, date) = (index.flags(mail), index.date(mail));
        if flags & SENT == 0 || flags & OUT != 0 || date < all.since || date.saturating_add(LATELY) < now || all.seen.contains(&(mail, date)) {
            continue;
        }
        let Some(html) = store.body(mail).map_err(|trouble| trouble.to_string())? else { continue };
        all.seen.push((mail, date));
        let times = offer::offered(&style::own_words(&html), date);
        if times.is_empty() {
            continue;
        }
        let head = store.head(mail).map_err(|trouble| trouble.to_string())?;
        let to = addresses(groups(&head.to).map_or(&*head.to, |[to, ..]| to)).into_iter().find(|(_, to)| !own.iter().any(|own| own.address.eq_ignore_ascii_case(to)));
        let account = own.iter().find(|own| own.id == index.account(mail)).map(|own| own.address.clone()).unwrap_or_default();
        let Some(to) = to else { continue };
        // A new offer in the same conversation takes the place of the one before.
        let talk = index.conversation(mail);
        let hold = Hold { mail, date, to, account, title: engine::compose::bare(&head.subject).to_string(), events: vec![Default::default(); times.len()], times, is_over: false };
        if all.holds.iter().any(|one| !one.is_over && talk.contains(&one.mail)) {
            continue;
        }
        news.push(News::Offered(hold.clone()));
        all.holds.push(hold);
    }
    let last = all.holds.iter().map(|one| one.times.last().map_or(0, |time| time.1)).collect::<Vec<_>>();
    for (one, last) in all.holds.iter_mut().zip(last).filter(|(one, _)| !one.is_over) {
        let is_there = (one.mail as usize) < index.len() && index.date(one.mail) == one.date;
        if last <= now || !is_there {
            // The hours are gone, and what stands in the calendar for them is the past.
            one.is_over = true;
            continue;
        }
        let mut answers: Vec<u32> = index.conversation(one.mail).into_iter().filter(|mail| index.flags(*mail) & (SENT | OUT) == 0 && index.date(*mail) > one.date).collect();
        answers.sort_by_key(|mail| index.date(*mail));
        for mail in answers {
            if all.seen.contains(&(mail, index.date(mail))) {
                continue;
            }
            let Some(html) = store.body(mail).map_err(|trouble| trouble.to_string())? else { continue };
            all.seen.push((mail, index.date(mail)));
            if let Some(n) = offer::picked(&style::own_words(&html), &one.times, index.date(mail)) {
                news.push(News::Picked(one.clone(), n));
                break;
            }
        }
    }
    if all != before {
        change(dir, |now| *now = all).map_err(|trouble| format!("It could not be saved: {trouble}"))?;
    }
    Ok(news)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comes_back_from_its_file() {
        let dir = std::env::temp_dir().join(format!("agent-holds-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let one = Hold { mail: 7, date: 100, to: ("Bram".into(), "bram@cafedewit.example".into()), account: "ana@studionorte.example".into(), title: "Tasting".into(), times: vec![(200, 300), (400, 500)], events: vec![Default::default(); 2], is_over: false };
        change(&dir, |all| *all = All { since: 50, seen: vec![(7, 100)], holds: vec![one.clone()] }).unwrap();
        assert_eq!((read(&dir).since, open(&dir)), (50, vec![one.clone()]));
        put(&dir, 7, vec![(one.account.clone(), "main".into(), "a".into(), "v1".into()), Default::default()]).unwrap();
        let find = |calendar, id| of_event(&dir, &one.account, calendar, id);
        assert_eq!(find("main", "a").map(|(hold, n)| (hold.mail, n)), Some((7, 0)));
        assert!(find("main", "").is_none() && find("other", "a").is_none());
        assert!(of_event(&dir, "other@example.org", "main", "a").is_none());
        end(&dir, 7).unwrap();
        assert!(open(&dir).is_empty() && find("main", "a").is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
