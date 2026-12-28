//! The clients of the person: all of them in the ways of `client::all`, and one of them on the page of `client::page` with the others beside it. This gathers what those show: whose turn it is, who has
//! gone quiet, the meetings, the calls, what was agreed and the files. `engine::firms` works out who the clients are, and nothing here needs an agent.
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use agenda::{Event, Wish};
use agent::agreed::{self, Entry};
use dispatch2::{DispatchQueue, MainThreadBound};
use engine::firms::{self, Firm, PIECES, Talks};
use engine::index::Row;
use engine::place::Folder;
use engine::when;
use objc2::MainThreadMarker;
use objc2_core_foundation::CGRect;
use objc2_foundation::NSPoint;

use crate::draw::{Pen, Theme};
use crate::forms::{Form, Page};
use crate::look::{Stand, letter, tint};
use crate::mails::{Last, Told};
use crate::papers::page::Item;
use crate::quick::Menu;
use crate::side::{self, Side};
use crate::stead::{self, What};
use crate::{calls, card, claude, composer, faces, grouped, missed, panes, papers, plan, planner, settings, toast, week, with_mails, with_window};

pub mod all;
pub mod page;

use page::{Due, Kind, Moment, Said, Settled, Tab, To, Whole};

/// So many clients are on the pages, so many mails of one client in what happened, and so many meetings that come.
const MOST: usize = 200;
const MAILS: usize = 150;
const COMING: usize = 5;
/// So long after its meeting began a call can still be the one of that meeting.
const SAME: u32 = 45 * 60;

/// A client, and how things are with them.
#[derive(Clone, Debug, PartialEq)]
pub struct One {
    pub firm: Firm,
    pub stand: Stand,
    /// What it is about, and who has waited since when.
    pub line: String,
    pub who: String,
    /// The person keeps it at the top.
    pub is_first: bool,
    /// The meeting that comes next.
    pub next: Option<(u32, String)>,
    pub files: usize,
    /// How much was written and said in each piece of the last weeks.
    pub bars: [u16; PIECES],
    /// For how long nobody has heard from them, if that is unusual.
    pub quiet: Option<String>,
}

impl Default for One {
    fn default() -> Self {
        Self { firm: Firm::default(), stand: Stand::Good, line: String::new(), who: String::new(), is_first: false, next: None, files: 0, bars: all::NONE, quiet: None }
    }
}

impl One {
    /// "Next: Wed 30 Dec", or else when they wrote last.
    fn when(&self, now: u32) -> String {
        match &self.next {
            Some((start, _)) => format!("Next: {}", day(*start, now)),
            None if self.firm.last == 0 => self.firm.place.clone(),
            None => format!("Last mail {}", page::soft(&when::in_list(self.firm.last, now))),
        }
    }
}

/// The ways to see all of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Turns,
    Cards,
    List,
    Weeks,
}

impl View {
    pub const ALL: [Self; 4] = [Self::Turns, Self::Cards, Self::List, Self::Weeks];
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sight {
    pub view: View,
    pub typed: String,
    /// The column that the list is sorted by, and whether it is turned around. It begins with the name.
    pub sort: Option<(usize, bool)>,
}

#[derive(Default)]
struct State {
    all: Arc<Vec<Firm>>,
    talks: Arc<Talks>,
    known: bool,
    asked: bool,
    /// What waits for the person, and what they wait for.
    needs: Vec<Row>,
    waits: Vec<Row>,
    typed: String,
    sort: Option<(usize, bool)>,
    /// The client on the page, all mails with them, and the newest conversations among these.
    place: String,
    mails: HashSet<u32>,
    latest: Vec<Last>,
    tab: Tab,
    /// Only this kind of what happened.
    kind: Option<Kind>,
    /// The person gives this client another name right now.
    renames: String,
    /// The client of whom everything that was agreed is shown.
    unfolds: String,
}

thread_local! {
    /// The client whose mail the person wants to see beside the page or in its place.
    static MAIL_OF: RefCell<Option<String>> = const { RefCell::new(None) };
    static STATE: RefCell<State> = RefCell::default();
}

/// The place that the search in the toolbar asks for.
pub fn chosen() -> Option<String> {
    let mut typed = String::new();
    with_window(|w| typed = w.header.typed());
    typed.trim().strip_prefix("with:").filter(|place| !place.is_empty() && !place.contains(char::is_whitespace)).map(str::to_string)
}

/// Whether there is anything to show.
fn has_words() -> bool {
    STATE.with_borrow(|state| state.known && !state.all.is_empty())
}

/// Opens the page of this client. From one client to the next the person stays on the same side of it.
pub fn open(place: &str) {
    let place = place.to_string();
    later(move || {
        let text = firms::search(&place);
        let mut goes_on = false;
        with_window(|w| {
            goes_on = w.place().folder == Folder::Clients && chosen().is_some();
            if w.place().folder != Folder::Clients {
                w.places.choose(crate::mails::Place { account: None, folder: Folder::Clients });
            }
            w.reader.close(None);
            STATE.with_borrow_mut(|state| {
                state.renames.clear();
                if !goes_on {
                    (state.tab, state.kind) = (Tab::Overview, None);
                }
            });
            w.header.search(&text);
        });
        stead::renew();
    });
}

/// Asks the engine what there is now. The page changes only when that is something else than before.
pub fn want() {
    papers::want();
    if STATE.with_borrow_mut(|state| std::mem::replace(&mut state.asked, true)) {
        return;
    }
    with_mails(|mails| {
        mails.owed(|needs, waits| DispatchQueue::main().exec_async(move || {
            let key = |rows: &[Row]| rows.iter().map(|row| (row.mail, row.count)).collect::<Vec<_>>();
            let is_new = STATE.with_borrow_mut(|state| {
                let is_new = key(&state.needs) != key(&needs) || key(&state.waits) != key(&waits);
                (state.needs, state.waits) = (needs, waits);
                is_new
            });
            if is_new {
                stead::renew();
            }
        }));
        mails.talks(|talks| DispatchQueue::main().exec_async(move || {
            if STATE.with_borrow_mut(|state| std::mem::replace(&mut state.talks, talks.clone()) != talks) {
                stead::renew();
            }
        }));
        mails.clients(|all| DispatchQueue::main().exec_async(move || {
            let is_new = STATE.with_borrow_mut(|state| {
                state.asked = false;
                let is_new = !state.known || state.all != all;
                (state.all, state.known) = (all, true);
                is_new
            });
            if is_new {
                with_window(|w| w.tell());
                stead::renew();
            }
        }));
    });
    missed::want();
    let Some(place) = chosen() else { return };
    with_mails(|mails| mails.look(&firms::search(&place), None, move |found| DispatchQueue::main().exec_async(move || {
        let found_set: HashSet<u32> = found.iter().copied().collect();
        if STATE.with_borrow(|state| state.place == place && state.mails == found_set) {
            return;
        }
        let mut latest = vec![];
        with_mails(|mails| latest = mails.latest(&found, MAILS));
        STATE.with_borrow_mut(|state| (state.place, state.mails, state.latest) = (place, found_set, latest));
        stead::renew();
    })));
}

/// By name, each with the one that the person has for it. The clients whom they keep at the top come first (28 December 2026: lists of clients begin with A).
fn in_order(all: &[Firm]) -> Vec<Firm> {
    let mut all: Vec<Firm> = all.iter().take(MOST).map(named).collect();
    all.sort_by_cached_key(|firm| key(&firm.place, &firm.name));
    all
}

/// Where a client stands in such a list.
pub fn key(place: &str, name: &str) -> (bool, String) {
    (!settings::with(|settings| settings.clients_first.iter().any(|one| one == place)), name.to_lowercase())
}

pub fn named(firm: &Firm) -> Firm {
    let own = settings::with(|settings| settings.client_names.get(&firm.place).cloned()).filter(|name| !name.trim().is_empty());
    Firm { name: own.unwrap_or_else(|| firm.name.clone()), ..firm.clone() }
}

pub fn is_with(event: &Event, place: &str) -> bool {
    event.others().any(|guest| firms::place(&guest.address).as_deref() == Some(place)) || firms::place(&event.host).as_deref() == Some(place)
}

/// The meetings with everybody, by whom they are with, the first one first.
fn meetings() -> HashMap<String, Vec<Event>> {
    let book = planner::book();
    let mut events: Vec<&Event> = book.events.iter().filter(|event| !event.is_veiled && event.said != agenda::Answer::No).collect();
    events.sort_by_key(|event| event.start);
    let mut all: HashMap<String, Vec<Event>> = HashMap::new();
    for event in events {
        let places: HashSet<String> = event.others().map(|guest| &*guest.address).chain([&*event.host]).filter_map(firms::place).collect();
        for place in places {
            let mine = all.entry(place).or_default();
            // One that stands in two calendars is one meeting.
            if !mine.iter().any(|one| one.uid == event.uid && !event.uid.is_empty() && one.start == event.start) {
                mine.push(event.clone());
            }
        }
    }
    all
}

/// What is open with everybody, by whom it is with, the newest first, and what waits for the person before the rest.
fn open_with() -> HashMap<String, Vec<Due>> {
    let (needs, waits) = STATE.with_borrow(|state| (state.needs.clone(), state.waits.clone()));
    let mut all: HashMap<String, Vec<Due>> = HashMap::new();
    with_mails(|mails| for (is_yours, row) in needs.iter().map(|row| (true, *row)).chain(waits.iter().map(|row| (false, *row))) {
        let Some(told) = mails.told(row) else { continue };
        // It is open with everybody on it, as on the page of each of them, and not only with whoever wrote last.
        for place in mails.places(row.mail) {
            all.entry(place).or_default().push(due(is_yours, told.clone()));
        }
    });
    all.values_mut().for_each(|all| all.sort_by_key(|one| (!one.is_yours, std::cmp::Reverse(one.date))));
    all
}

fn due(is_yours: bool, told: Told) -> Due {
    Due { is_yours, mail: told.mail, date: told.date, name: told.name, address: told.address, trusted: told.trusted, words: told.words }
}

/// How it stands with a client, and the two lines that say so.
fn stands(open: &[Due], silence: Option<&engine::rhythm::Silence>, next: Option<&(u32, String)>, last: u32, now: u32) -> (Stand, String, String) {
    if let Some(first) = open.first() {
        let more = open.iter().filter(|one| one.is_yours == first.is_yours).count() - 1;
        let since = page::since(first, now);
        return (if first.is_yours { Stand::Yours } else { Stand::Theirs }, first.words.clone(), if more > 0 { format!("{since}, and {more} more") } else { since });
    }
    if let Some(silence) = silence {
        return (Stand::Quiet, format!("Nothing from them in {}", silence.long()), format!("You normally talk {}", silence.often()));
    }
    let who = match next {
        Some((start, title)) => format!("{title}, {}", day(*start, now)),
        None if last > 0 => format!("Last mail {}", page::soft(&when::in_list(last, now))),
        None => String::new(),
    };
    (Stand::Good, "Nobody waits for an answer".into(), who)
}

/// Everybody with how things are, by name.
fn gather(now: u32) -> Vec<One> {
    let (firms, talks) = STATE.with_borrow(|state| (state.all.clone(), state.talks.clone()));
    let first = settings::with(|settings| settings.clients_first.clone());
    let (open, meetings, files) = (open_with(), meetings(), papers::counts());
    in_order(&firms).into_iter().map(|firm| {
        let next = meetings.get(&firm.place).and_then(|all| all.iter().find(|event| event.end > now)).map(|event| (event.start, event.title.clone()));
        let silence = missed::of(&firm.place);
        let (stand, line, who) = stands(open.get(&firm.place).map_or(&[], |open| open), silence.as_ref(), next.as_ref(), firm.last, now);
        let mut bars = talks.get(&firm.place).copied().unwrap_or(all::NONE);
        calls::of(&firm.place).iter().filter_map(|call| firms::piece(call.1, now)).for_each(|n| bars[n] = bars[n].saturating_add(1));
        One { stand, line, who, is_first: first.contains(&firm.place), files: files.get(&firm.place).copied().unwrap_or_default(), bars, quiet: silence.map(|silence| silence.long()), next, firm }
    }).collect()
}

/// Puts one client or all of them on the page.
pub fn fill(page: &Page) {
    let (now, all) = (when::now(), gather(when::now()));
    match chosen() {
        Some(place) => page::fill(page, &whole(&place, &all, now), now),
        None => {
            let view = settings::with(|settings| View::ALL.get(settings.clients_view).copied().unwrap_or_default());
            let sight = STATE.with_borrow(|state| Sight { view, typed: state.typed.clone(), sort: state.sort });
            all::fill(page, &all, &sight, now);
        }
    }
}

/// Puts all of them in the narrow column beside the page of one.
pub fn list(page: &Page) {
    let now = when::now();
    page::list(page, &gather(now), now);
}

/// Everything that the page of a client shows.
fn whole(place: &str, all: &[One], now: u32) -> Whole {
    let one = all.iter().find(|one| one.firm.place == place).cloned().unwrap_or_else(|| One { firm: named(&Firm { place: place.into(), name: firms::name(place), ..Firm::default() }), ..One::default() });
    let (needs, waits, mails, latest, tab, kind, renames, unfolds) = STATE.with_borrow(|state| {
        let is_it = state.place == place;
        let (mails, latest) = if is_it { (state.mails.clone(), state.latest.clone()) } else { Default::default() };
        (state.needs.clone(), state.waits.clone(), mails, latest, state.tab, state.kind, state.renames == place, state.unfolds == place)
    });
    // Here it is every conversation that somebody of them takes part in, whoever wrote last.
    let mut open: Vec<Due> = vec![];
    with_mails(|all| open.extend(needs.iter().map(|row| (true, *row)).chain(waits.iter().map(|row| (false, *row))).filter(|(_, row)| mails.contains(&row.mail)).filter_map(|(is_yours, row)| Some(due(is_yours, all.told(row)?)))));
    open.sort_by_key(|one| (!one.is_yours, std::cmp::Reverse(one.date)));
    let (files, meetings) = (papers::of(place), meetings().remove(place).unwrap_or_default());
    let noted = agreed::of(&crate::brief::dir(), place);
    let agreed = settled(&noted, &files);
    let said = match claude::agreeing() {
        Some((of, _)) if of == place => Said::Reads,
        _ if !noted.stand.is_empty() => Said::Told(noted.stand.clone(), noted.stood),
        _ if settings::with(|settings| settings.agents) => Said::Nothing,
        _ => Said::Off,
    };
    Whole {
        moments: moments(&latest, &open, &meetings, &agreed, &files, &calls::of(place), now), tab, renames, may_invite: !one.firm.people.is_empty() && planner::book().calendars.iter().any(|one| one.may_write),
        has_calendar: week::is_connected(), is_alone: !is_beside(), open, said, agreed, is_whole: unfolds, looked: noted.looked, next_long: meetings.iter().find(|event| event.end > now).map(card::time).unwrap_or_default(), files, kind, one,
    }
}

/// A file that both sides have signed says so in its name.
fn is_signed(name: &str) -> bool {
    let low = name.to_lowercase();
    ["signed", "unterschrieben", "sign\u{e9}", "firmado", "firmato", "getekend"].iter().any(|word| low.contains(word)) && !["unsigned", "to be signed", "not signed", "for signature"].iter().any(|word| low.contains(word))
}

/// What was settled with a client, the newest first: what was noted, and the files that both have signed.
fn settled(page: &agreed::Page, files: &[Item]) -> Vec<Settled> {
    let color = |kind: agreed::Kind| match kind { agreed::Kind::Price => Stand::Good, agreed::Kind::Date => Stand::Theirs, agreed::Kind::Scope => Stand::Quiet }.dot();
    let mut all: Vec<Settled> = page.entries.iter().filter(|one| !one.is_off).map(|one| Settled { words: one.words.clone(), kind: one.kind.title(), color: color(one.kind), mail: one.mail, date: one.date, entry: Some(one.clone()) }).collect();
    all.extend(files.iter().filter(|file| is_signed(&file.tile.name)).map(|file| Settled { words: file.tile.name.rsplit_once('.').map_or(&*file.tile.name, |one| one.0).into(), kind: "Signed", color: Stand::Yours.dot(), mail: file.mail, date: file.date, entry: None }));
    all.sort_by_key(|one| std::cmp::Reverse(one.date));
    all
}

/// Everything that happened: what comes first, with the next one at its top, and then what was, the newest first.
fn moments(mails: &[Last], open: &[Due], meetings: &[Event], agreed: &[Settled], files: &[Item], calls: &[(u32, u32, String, String)], now: u32) -> Vec<Moment> {
    let from = |name: &str| if name.is_empty() || name == "You" { "From you".to_string() } else { format!("From {name}") };
    let mut all: Vec<Moment> = mails.iter().map(|one| {
        let stand = open.iter().find(|due| due.mail == one.mail).map(|due| if due.is_yours { Stand::Yours } else { Stand::Theirs });
        Moment { kind: Kind::Mail, time: one.date, title: one.subject.clone(), about: from(&one.name), stand, to: To::Mail(one.mail, one.date) }
    }).collect();
    all.extend(calls.iter().map(|(id, started, title, about)| Moment { kind: Kind::Call, time: *started, title: title.clone(), about: format!("Call, {about}"), stand: None, to: To::Call(*id) }));
    // A meeting that was recorded is there as its call.
    let is_call = |event: &Event| calls.iter().any(|call| call.1 + 600 > event.start && call.1 < event.start + SAME);
    let coming = meetings.iter().filter(|event| event.end > now).take(COMING);
    all.extend(coming.chain(meetings.iter().filter(|event| event.end <= now && !is_call(event))).map(|event| Moment { kind: Kind::Meeting, time: event.start, title: event.title.clone(), about: if event.whole_day { "Meeting".into() } else { format!("Meeting, {} \u{2013} {}", when::at(event.start), when::at(event.end)) }, stand: None, to: To::Day(event.start) }));
    all.extend(agreed.iter().filter(|one| one.entry.is_some()).map(|one| Moment { kind: Kind::Agreed, time: one.date, title: one.words.clone(), about: format!("Agreed, {}", one.kind.to_lowercase()), stand: None, to: To::Mail(one.mail, one.date) }));
    all.extend(files.iter().map(|one| Moment { kind: Kind::File, time: one.date, title: one.tile.name.clone(), about: from(&one.from), stand: None, to: To::File(one.mail, one.n) }));
    all.sort_by_key(|one| if one.time > now { (0, one.time) } else { (1, u32::MAX - one.time) });
    all
}

/// "Wed 30 Dec", for what is still to come or was long ago.
fn day(time: u32, now: u32) -> String {
    match when::midnight(time, 0).abs_diff(when::midnight(now, 0)) {
        0 => "Today".into(),
        far if far < 300 * 86_400 => {
            let (month, day) = when::leaf(time);
            format!("{} {day} {month}", &when::DAYS[when::weekday(time)][..3])
        }
        _ => when::in_list(time, now),
    }
}

/// The small line under the name of the place, or nothing while the person looks for mail.
pub fn tell() -> String {
    let mut typed = String::new();
    with_window(|w| typed = w.header.typed());
    let (known, count) = STATE.with_borrow(|state| (state.known, state.all.len()));
    if !known || chosen().is_none() && !typed.trim().is_empty() { String::new() } else if count == 1 { "1 company".into() } else { format!("{} companies", grouped(count as u64)) }
}

pub fn text(form: &Form, area: CGRect, words: &str, paint: impl Fn(&Pen, &Theme, CGRect, &str) + 'static) {
    form.known(words, area);
    let words = words.to_string();
    form.paint(area, move |pen, t, area| paint(pen, t, area, &words));
}

/// The logo of a company, or its first letter on its own colour.
pub fn logo(form: &Form, firm: &Firm, area: CGRect) {
    let (address, name, color) = (firm.people.first().map(|one| one.address.clone()).unwrap_or_default(), firm.name.clone(), tint(&firm.place));
    form.paint(area, move |pen, t, area| match faces::firm(&address) {
        Some(face) => pen.face(&face, area, &t.line),
        None => letter(pen, t, &name, color, area),
    });
}

pub fn face(form: &Form, name: &str, address: &str, trusted: bool, area: CGRect) {
    let (name, address) = (name.to_string(), address.to_string());
    form.paint(area, move |pen, t, area| match faces::guest(&address).filter(|_| trusted) {
        Some(face) => pen.face(&face, area, &t.line),
        None => {
            let (letter, colors) = engine::names::picture(&name, &address);
            pen.gradient(area, colors.0, (colors.1, 1.0), true, false, 1.0);
            pen.text(&t.answer, &t.on_accent, &letter, area.origin.x + (area.size.width - t.answer.width(&letter)) / 2.0, area.origin.y, area.size.height, area.size.width);
        }
    });
}

/// The people there who are closest, a little over each other.
fn faces(form: &Form, firm: &Firm, most: usize, x: f64, y: f64, size: f64) {
    for (n, person) in firm.people.iter().take(most).enumerate() {
        let area = crate::draw::rect(x + n as f64 * (size - 5.0), y, size, size);
        form.paint(crate::draw::rect(area.origin.x - 2.0, y - 2.0, size + 4.0, size + 4.0), |pen, t, area| pen.disc(area, &crate::calls::page::card(t)));
        face(form, &person.name, &person.address, true, area);
    }
}

fn plural(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{} {one}s", grouped(n as u64)) }
}

/// What a click does may take the page away on which it was.
fn later(act: impl FnOnce() + Send + 'static) {
    DispatchQueue::main().exec_async(act);
}

fn choose_view(view: View) {
    settings::change(|settings| settings.clients_view = view as usize);
    stead::arrive();
}

fn typed(text: String) {
    STATE.with_borrow_mut(|state| state.typed = text);
    stead::glide();
}

/// The same column once more turns it around.
fn sort_by(n: usize) {
    STATE.with_borrow_mut(|state| state.sort = Some((n, state.sort.unwrap_or_default() == (n, false))));
    stead::glide();
}

fn turn_to(tab: Tab) {
    STATE.with_borrow_mut(|state| state.tab = tab);
    stead::arrive();
}

fn filter(kind: Option<Kind>) {
    STATE.with_borrow_mut(|state| state.kind = kind);
    stead::glide();
}

fn unfold() {
    let place = chosen().unwrap_or_default();
    STATE.with_borrow_mut(|state| state.unfolds = if state.unfolds == place { String::new() } else { place });
    stead::glide();
}

fn to_all() {
    later(|| with_window(|w| {
        w.reader.close(None);
        w.header.search("");
    }));
}

/// Goes on with an open conversation.
fn go_on(mail: u32) {
    later(move || claude::go_to(mail));
}

fn follow(to: To) {
    match to {
        To::Mail(mail, date) => show(mail, date),
        To::Call(id) => later(move || calls::open(id)),
        To::Day(start) => go_to_day(start),
        To::File(mail, n) => papers::look(mail, n),
    }
}

fn go_to_day(start: u32) {
    later(move || { week::open(); week::go(start); });
}

/// Opens the mail that says so. After all mail was fetched anew its number belongs to another one.
pub fn show(mail: u32, date: u32) {
    let mut is_it = false;
    with_mails(|mails| is_it = mails.is_of(mail, date));
    if is_it { go_on(mail) } else { toast::show("This mail is not here any more", None, 5.0) }
}

fn write(address: &str) {
    let to = address.to_string();
    later(move || composer::write_for("", &to, "", ""));
}

fn on_page() -> Option<Firm> {
    let place = chosen()?;
    STATE.with_borrow(|state| state.all.iter().find(|firm| firm.place == place).map(named))
}

/// Everybody who is around gets the invitation.
fn invite() {
    let guests: Vec<String> = on_page().iter().flat_map(|firm| firm.people.iter().take(2)).map(|one| engine::compose::person(&one.name, &one.address)).collect();
    later(move || plan::begin(Wish { guests, meets: true, ..Wish::default() }));
}

/// Has Claude read the mail with this client, and say where things stand and what was agreed.
fn ask() {
    if !settings::with(|settings| settings.agents) {
        return later(|| side::set(Some(Side::Claude)));
    }
    if let Some(place) = chosen() {
        let name = on_page().map_or_else(|| firms::name(&place), |firm| firm.name);
        later(move || claude::agree(agreed::Client { place, name }));
    }
}

/// Claude reads no further.
fn stop() {
    claude::stop_agreeing();
}

fn star() {
    let Some(place) = chosen() else { return };
    settings::change(|settings| if settings.clients_first.contains(&place) { settings.clients_first.retain(|one| *one != place) } else { settings.clients_first.push(place.clone()) });
    papers::forget();
    stead::renew();
}

/// The line to give the client another name.
fn rename(form: &mut Form, name: &str, till: f64) {
    let own = chosen().unwrap_or_default();
    let field = form.field("", name, "Name of this client", till, move |typed| {
        settings::change(|settings| _ = settings.client_names.insert(own.clone(), typed.trim().to_string()));
        papers::forget();
    });
    // The keys go there once the page stands.
    let field = MainThreadBound::new(field, objc2::MainThreadOnly::mtm(form.page));
    later(move || if let Some(mtm) = MainThreadMarker::new() { field.get(mtm).window().inspect(|window| _ = window.makeFirstResponder(Some(&**field.get(mtm)))); });
}

fn keep_name() {
    STATE.with_borrow_mut(|state| state.renames.clear());
    stead::renew();
}

/// What is done seldom, under the button with the three points.
fn menu(area: CGRect) {
    let (Some(mtm), Some(place)) = (MainThreadMarker::new(), chosen()) else { return };
    let menu = Menu::new(mtm);
    let own = place.clone();
    menu.add("Rename", "pencil", move || {
        STATE.with_borrow_mut(|state| state.renames.clone_from(&own));
        stead::renew();
    });
    let is_there = MAIL_OF.with_borrow(|of| *of == Some(place.clone()));
    let own = place.clone();
    menu.add(if is_there { "Show Clients Instead of Mail" } else { "Show All Mail with Them" }, if is_there { "building.2" } else { "envelope" }, move || {
        MAIL_OF.set((!is_there).then(|| own.clone()));
        stead::renew();
    });
    menu.line();
    let name = on_page().map_or_else(|| firms::name(&place), |firm| firm.name);
    menu.add("This Is Not a Client", "minus.circle", move || { let (place, name) = (place.clone(), name.clone()); later(move || leave_out(place, name)) });
    let mut page = None;
    stead::with_page(|own| page = Some(own));
    page.inspect(|page| _ = menu.menu.popUpMenuPositioningItem_atLocation_inView(None, NSPoint::new(area.origin.x, area.origin.y + area.size.height + 6.0), Some(page)));
}

fn put_off(entry: &Entry) {
    let put = |place: &str, entry: &Entry, is_off: bool| {
        if let Err(trouble) = agreed::put(&crate::brief::dir(), place, entry, is_off) {
            toast::warn(&format!("That could not be saved: {trouble}"));
        }
        stead::glide();
    };
    let (place, entry) = (chosen().unwrap_or_default(), entry.clone());
    put(&place, &entry, true);
    toast::show("Taken off the list", Some(("Undo", Box::new(move || put(&place, &entry, false)))), 6.0);
}

/// This company is no client from now on. Its mail stays as it is.
fn leave_out(place: String, name: String) {
    let change = |change: &dyn Fn(&mut Vec<String>)| {
        settings::change(|settings| change(&mut settings.no_clients));
        papers::forget();
        crate::relist();
        want();
    };
    let own = place.clone();
    change(&move |all| all.push(own.clone()));
    with_window(|w| w.header.search(""));
    toast::show(&format!("{name} is no client any more"), Some(("Undo", Box::new(move || change(&|all| all.retain(|one| *one != place))))), 6.0);
}

/// Something new was noted about a client, or Claude begins to look or ends.
pub fn agreed() {
    faced();
}

/// Whether the person wants to see the mail with the client on the page.
fn wants_mail() -> bool {
    let place = chosen();
    let wants = place.is_some() && MAIL_OF.with_borrow(|of| *of == place);
    if !wants {
        MAIL_OF.take();
    }
    wants
}

/// Whether the page of a client or of all of them is there now.
pub fn is_wanted() -> bool {
    let mut typed = String::new();
    with_window(|w| typed = w.header.typed());
    let wants_mail = wants_mail();
    has_words() && (typed.trim().is_empty() || chosen().is_some()) && !(wants_mail && panes::kind() == panes::Kind::Off)
}

/// Whether the other clients stand beside the page of one, in the place of the list of mail.
pub fn is_beside() -> bool {
    panes::kind() == panes::Kind::Right && has_words() && chosen().is_some() && !wants_mail()
}

/// Pictures of people came, or somebody has gone quiet.
pub fn faced() {
    if stead::is(What::Client) {
        stead::renew();
    }
}

/// Trial only: a few things were agreed with the client on the page, and Claude has said where things stand.
pub fn pretend() {
    let (place, mut mails) = STATE.with_borrow(|state| (state.place.clone(), state.mails.iter().copied().collect::<Vec<_>>()));
    mails.sort_unstable();
    let said = [
        (agreed::Kind::Price, "The print costs 4,800, half of it up front."), (agreed::Kind::Scope, "The studio hangs the panels, and the frames come from the gallery."), (agreed::Kind::Date, "The panels arrive on 12 January, before ten in the morning."),
        (agreed::Kind::Price, "The price goes to 5,200 from 4,800, because the big panel became wider."),
    ];
    let mut new = vec![];
    with_mails(|all| new.extend(said.into_iter().zip(&mails).filter_map(|((kind, words), mail)| Some(Entry { kind, words: words.into(), mail: *mail, date: all.opened(*mail)?.date, is_off: false }))));
    _ = agreed::add(&crate::brief::dir(), &place, new);
    _ = agreed::stands(&crate::brief::dir(), &place, "They wait for the new price in writing. The wider panel is settled, and what comes next is the day on which the studio hangs it.", when::now());
    _ = agreed::looked(&crate::brief::dir(), &place, when::now());
    settings::change(|settings| settings.agents = true);
    stead::renew();
}

/// Trial only: whether the mail and the files of the client on the page are there.
pub fn has_files() -> bool {
    STATE.with_borrow(|state| !state.latest.is_empty()) && chosen().is_some_and(|place| !papers::of(&place).is_empty())
}

/// Trial only: another way to see all clients, or another side of one.
pub fn show_as(n: usize) {
    if chosen().is_some() { turn_to(Tab::ALL[n]) } else { choose_view(View::ALL[n]) }
}

pub fn with_all(f: impl FnOnce(&[Firm])) {
    let all = STATE.with_borrow(|state| state.all.clone());
    f(&all);
}

/// Trial only: how many clients there are.
pub fn told() -> usize {
    STATE.with_borrow(|state| state.all.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u32 = 1_798_416_000;

    fn open(is_yours: bool, words: &str) -> Due {
        Due { is_yours, name: "Laura Chen".into(), words: words.into(), date: NOW, ..Due::default() }
    }

    #[test]
    fn says_whose_turn_it_is() {
        let silence = engine::rhythm::Silence { days: 35, usual: 3.0 };
        let of = |open: &[Due], silence: Option<&engine::rhythm::Silence>| stands(open, silence, None, NOW, NOW);
        assert_eq!(of(&[open(true, "New price"), open(true, "Proof"), open(false, "Menu")], Some(&silence)), (Stand::Yours, "New price".into(), "Laura Chen, since today, and 1 more".into()));
        assert_eq!(of(&[open(false, "Menu")], None).0, Stand::Theirs);
        assert_eq!(of(&[], Some(&silence)), (Stand::Quiet, "Nothing from them in 5 weeks".into(), "You normally talk every few days".into()));
        assert_eq!(of(&[], None).0, Stand::Good);
    }

    #[test]
    fn puts_what_happened_in_order() {
        let event = |start: u32, title: &str| Event { start, end: start + 3_600, title: title.into(), ..Event::default() };
        let meetings = [event(NOW - 90_000, "Recorded"), event(NOW - 50_000, "Lunch"), event(NOW + 9_000, "Next"), event(NOW + 99_000, "Later")];
        let mail = Last { mail: 7, date: NOW - 10, name: "You".into(), subject: "Offer".into(), preview: String::new() };
        let due = Due { mail: 7, ..open(false, "Offer") };
        let all = moments(&[mail], &[due], &meetings, &[], &[], &[(NOW - 89_900, NOW - 89_900, "Kick-off".into(), "32 min".into())], NOW);
        assert_eq!(all.iter().map(|one| &*one.title).collect::<Vec<_>>(), ["Next", "Later", "Offer", "Lunch", "Kick-off"]);
        assert_eq!((all[2].stand, &*all[2].about), (Some(Stand::Theirs), "From you"));
    }

    #[test]
    fn knows_a_signed_file() {
        assert!(is_signed("Print contract signed.pdf") && !is_signed("Contract for signature.pdf") && !is_signed("Design.pdf"));
    }
}
