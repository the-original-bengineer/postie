//! Every contract, deck, PDF, document and sheet that went back and forth, by the client that it is with, the newest version on top. `engine::papers` puts them together from the names of the
//! files, on this Mac and without an agent, and nothing is fetched before somebody opens it. `papers::page` draws them, for the page with all files and for the page of one client.
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use dispatch2::DispatchQueue;
use engine::firms::{self, Firm};
use engine::papers::{Kind, Shelf, Work, piles};
use engine::people::Person;
use engine::when;

use crate::calls::page::on_day;
use crate::client::{key, named};
use crate::files::{self, Want};
use crate::forms::Page;
use crate::look::{Tile, tint};
use crate::{grouped, settings, stead, with_mails, with_window};

pub mod page;

use page::{Item, Older, Sight, View};

#[derive(Default)]
struct State {
    all: Arc<Vec<Shelf>>,
    firms: Arc<Vec<Firm>>,
    known: bool,
    asked: bool,
    /// All of them as they are shown, and on which day that was worked out.
    items: Option<(u32, Rc<Vec<Item>>)>,
    sight: Sight,
    /// The clients of whom all files are seen, and not only the first ones.
    whole: HashSet<String>,
    /// The file that the person looks at beside the others: its mail, and which one of that.
    look: Option<(u32, usize)>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

/// Asks the engine what there is now. The page changes only when that is something else than before.
pub fn want() {
    if STATE.with_borrow_mut(|state| std::mem::replace(&mut state.asked, true)) {
        return;
    }
    with_mails(|mails| {
        mails.clients(|firms| DispatchQueue::main().exec_async(move || STATE.with_borrow_mut(|state| if state.firms != firms { (state.firms, state.items) = (firms, None) })));
        mails.papers(|all| DispatchQueue::main().exec_async(move || {
            let is_new = STATE.with_borrow_mut(|state| {
                state.asked = false;
                let is_new = !state.known || state.all != all;
                (state.all, state.known) = (all, true);
                if is_new {
                    state.items = None;
                }
                is_new
            });
            if is_new {
                stead::renew();
            }
        }));
    });
}

/// A client has another name, or is none any more.
pub fn forget() {
    STATE.with_borrow_mut(|state| state.items = None);
}

fn is_typed() -> bool {
    let mut typed = false;
    with_window(|w| typed = !w.header.typed().trim().is_empty());
    typed
}

/// Whether the page is there now. What is typed in the toolbar looks inside the mail and the files, and its results are a list of mail.
pub fn is_wanted() -> bool {
    STATE.with_borrow(|state| state.known && !state.all.is_empty()) && !is_typed()
}

/// The small line under the name of the place.
pub fn tell() -> String {
    if is_typed() || !STATE.with_borrow(|state| state.known) {
        return String::new();
    }
    match items().iter().map(Item::count).sum() { 1 => "1 file".into(), n => format!("{} files", grouped(n as u64)) }
}

/// How somebody is called here: a client as the person calls them, a company by its address, and anybody else by their name.
fn called(shelf: &Shelf, firms: &[Firm]) -> Firm {
    if let Some(firm) = firms.iter().find(|firm| firm.place == shelf.place) {
        return named(firm);
    }
    let is_company = !shelf.place.contains('@');
    let name = shelf.works.iter().flat_map(|work| &work.papers).map(|paper| paper.from.trim()).find(|name| !name.is_empty() && !name.contains('@')).map(str::to_string);
    Firm {
        name: if is_company { firms::name(&shelf.place) } else { name.unwrap_or_else(|| shelf.place.clone()) },
        people: vec![Person { address: if is_company { format!("info@{}", shelf.place) } else { shelf.place.clone() }, ..Person::default() }], place: shelf.place.clone(), ..Firm::default()
    }
}

/// What is on this shelf, as it is shown. Orders that come one after the other lie in one pile.
fn shown(shelf: &Shelf, firm: &Firm, now: u32) -> Vec<Item> {
    let works: Vec<&Work> = shelf.works.iter().collect();
    piles(&works).into_iter().map(|pile| {
        let (first, many) = (pile.works[0], pile.works.len());
        let paper = &first.papers[0];
        let older = if many > 1 { pile.works[1..].iter().map(|work| &work.papers[0]).collect() } else { first.papers[1..].iter().collect::<Vec<_>>() };
        let badge = if many > 1 { format!("{many} {}", pile.of) } else if older.is_empty() { String::new() } else { format!("{} versions", first.papers.len()) };
        Item {
            tile: Tile { kind: first.kind, color: tint(&shelf.place), name: paper.name.clone(), about: String::new(), badge, is_pile: many > 1, is_on: false },
            mail: paper.mail, n: paper.n, date: paper.date, day: on_day(paper.date, now), firm: firm.clone(), is_client: shelf.is_client, from: paper.from.clone(), many,
            older: older.into_iter().map(|paper| Older { mail: paper.mail, n: paper.n, name: paper.name.clone(), day: on_day(paper.date, now) }).collect(),
        }
    }).collect()
}

/// All of them by the name of whom they are with, the clients first.
fn items() -> Rc<Vec<Item>> {
    let now = when::now();
    let day = when::midnight(now, 0);
    if let Some(items) = STATE.with_borrow(|state| state.items.as_ref().filter(|items| items.0 == day).map(|items| items.1.clone())) {
        return items;
    }
    let (all, firms) = STATE.with_borrow(|state| (state.all.clone(), state.firms.clone()));
    let mut shelves: Vec<(&Shelf, Firm)> = all.iter().map(|shelf| (shelf, called(shelf, &firms))).collect();
    shelves.sort_by_cached_key(|(shelf, firm)| (!shelf.is_client, key(&firm.place, &firm.name)));
    let items: Rc<Vec<Item>> = Rc::new(shelves.iter().flat_map(|(shelf, firm)| shown(shelf, firm, now)).collect());
    STATE.with_borrow_mut(|state| state.items = Some((day, items.clone())));
    items
}

/// Those with this client, the newest first.
pub fn of(place: &str) -> Vec<Item> {
    items().iter().filter(|one| one.firm.place == place).cloned().collect()
}

/// How many there are with each client.
pub fn counts() -> HashMap<String, usize> {
    let mut all = HashMap::new();
    items().iter().for_each(|one| *all.entry(one.firm.place.clone()).or_default() += one.many);
    all
}

/// Puts it all on the page.
pub fn fill(page: &Page) {
    let sight = STATE.with_borrow(|state| Sight { view: settings::with(|settings| View::ALL.get(settings.files_view).copied().unwrap_or_default()), ..state.sight.clone() });
    page::fill(page, &items(), &sight, when::now());
}

/// The file that the person looks at beside the others.
fn looked() -> Option<(u32, usize)> {
    STATE.with_borrow(|state| state.look)
}

pub fn has_look() -> bool {
    looked().is_some_and(|(mail, n)| items().iter().any(|one| (one.mail, one.n) == (mail, n)))
}

/// Puts more about that file on a page of its own.
pub fn fill_look(page: &Page) {
    if let Some(look) = looked() && let Some(one) = items().iter().find(|one| (one.mail, one.n) == look) {
        page::preview(page, one);
    }
}

/// A press on a file shows more about it, and the next one takes that away.
pub fn look(mail: u32, n: usize) {
    STATE.with_borrow_mut(|state| state.look = Some((mail, n)).filter(|new| state.look != Some(*new)));
    stead::renew();
}

pub fn close_look() {
    if STATE.with_borrow_mut(|state| state.look.take()).is_some() {
        stead::renew();
    }
}

/// The person goes somewhere else, so nothing stands beside what they see there.
pub fn leave() {
    STATE.with_borrow_mut(|state| state.look = None);
}

fn open_file(mail: u32, n: usize) {
    files::get(mail, n, Want::Look);
}

/// Two clicks open a file. The first of them may have taken away what stood beside it, and that comes back.
pub fn open_twice(mail: u32, n: usize) {
    STATE.with_borrow_mut(|state| state.look = Some((mail, n)));
    stead::renew();
    open_file(mail, n);
}

/// A file is on its way now, or not any more, and the button beside the others says so.
pub fn file_changed(mail: u32, n: usize) {
    if looked() == Some((mail, n)) {
        stead::renew();
    }
}

fn change(change: impl FnOnce(&mut State)) {
    STATE.with_borrow_mut(change);
    stead::glide();
}

fn turn_to(view: View) {
    settings::change(|settings| settings.files_view = view as usize);
    stead::arrive();
}

fn typed(text: String) {
    change(|state| state.sight.typed = text);
}

fn show_kind(kind: Option<Kind>) {
    change(|state| state.sight.kind = kind);
}

fn show_who(is_mine: Option<bool>) {
    change(|state| state.sight.is_mine = is_mine);
}

/// The same column once more turns it around.
fn sort_by(n: usize) {
    change(|state| state.sight.sort = Some((n, state.sight.sort.unwrap_or((4, false)) == (n, false))));
}

fn unfold(place: &str) {
    change(|state| _ = state.whole.insert(place.into()));
}

fn whole(place: &str) -> bool {
    STATE.with_borrow(|state| state.whole.contains(place))
}

/// Trial only: how many documents there are, and how many of them have older versions.
pub fn told() -> (usize, usize) {
    STATE.with_borrow(|state| {
        let works = || state.all.iter().flat_map(|shelf| &shelf.works);
        (works().count(), works().filter(|work| work.papers.len() > 1).count())
    })
}

/// Trial only: looks at the first file with these words in its name.
pub fn pretend(words: &str) {
    let found = items().iter().find(|one| one.tile.name.to_lowercase().contains(words)).map(|one| (one.mail, one.n));
    STATE.with_borrow_mut(|state| state.look = found);
    stead::renew();
}

/// Trial only: two clicks on that file.
pub fn open_first(words: &str) {
    let found = items().iter().find(|one| one.tile.name.to_lowercase().contains(words)).map(|one| (one.mail, one.n));
    found.inspect(|(mail, n)| open_twice(*mail, *n));
}

/// Trial only: another way to see them.
pub fn show(n: usize) {
    turn_to(View::ALL[n]);
}
