//! Every contract, deck, PDF, document and sheet that went back and forth, by the client that it is with, the newest version on top. The older versions unfold under it. `engine::papers` puts them
//! together from the names of the files, on this Mac and without an agent, and nothing is fetched before somebody opens it. The list beside the page has the mail that they came with.
use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Arc;

use dispatch2::DispatchQueue;
use engine::firms::{self, Firm};
use engine::papers::{Kind, Paper, Shelf, Work};
use engine::people::Person;
use engine::place::Folder;
use engine::when;
use objc2_core_foundation::CGRect;

use crate::client::{chosen, grey, logo, named, plural, text};
use crate::draw::{Pen, rect, rgb, rgba, themed};
use crate::files::{self, Want};
use crate::forms::{Form, Page};
use crate::mails::Place;
use crate::{claude, client, icons, panes, stead, with_mails, with_window};

const SIDE: f64 = 28.0;
const WIDEST: f64 = 720.0;
const LINE: f64 = 50.0;
/// An older version stands closer to the next one.
const OLDER: f64 = 40.0;
const CHIP: f64 = 30.0;
/// So many documents of a client are seen at first, and of somebody who is none.
const FIRST: (usize, usize) = (6, 3);
/// So many clients and so many others are on the page. The search finds the rest.
const MOST: (usize, usize) = (60, 40);

#[derive(Default)]
struct State {
    all: Arc<Vec<Shelf>>,
    firms: Arc<Vec<Firm>>,
    known: bool,
    asked: bool,
    /// Only documents of this kind.
    kind: Option<Kind>,
    /// Whose older versions are seen, by the newest one, and of whom all documents are.
    unfolded: HashSet<(u32, usize)>,
    whole: HashSet<String>,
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
        mails.clients(|firms| DispatchQueue::main().exec_async(move || STATE.with_borrow_mut(|state| state.firms = firms)));
        mails.papers(|all| DispatchQueue::main().exec_async(move || {
            let is_new = STATE.with_borrow_mut(|state| {
                state.asked = false;
                let is_new = !state.known || state.all != all;
                (state.all, state.known) = (all, true);
                is_new
            });
            if is_new {
                stead::renew();
            }
        }));
    });
}

/// Opens the page with what went back and forth with this company alone.
pub fn open(place: &str) {
    let text = firms::search(place);
    with_window(|w| {
        w.places.choose(Place { account: None, folder: Folder::Files });
        w.reader.close(None);
        w.header.search(&text);
    });
    stead::renew();
}

/// Whether the page belongs beside the list now. Where it would lie over the list, a search shows the list instead, unless it is for one client.
pub fn is_wanted() -> bool {
    let mut typed = String::new();
    with_window(|w| typed = w.header.typed());
    let searches = !typed.trim().is_empty() && chosen().is_none();
    STATE.with_borrow(|state| state.known && !state.all.is_empty()) && !(searches && panes::kind() == panes::Kind::Off)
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

/// Whether all of these words are in the name of a document, of whoever sent it, or of the company.
fn fits(work: &Work, firm: &Firm, words: &[String]) -> bool {
    words.iter().all(|word| {
        let has = |text: &str| text.to_lowercase().contains(&**word);
        has(&firm.name) || has(&firm.place) || work.papers.iter().any(|paper| has(&paper.name) || has(&paper.from))
    })
}

/// Puts it all on the page.
pub fn fill(page: &Page) {
    let form = Form::new(page);
    let room = (page.frame().size.width - 2.0 * SIDE).clamp(200.0, WIDEST);
    let x = ((page.frame().size.width - room) / 2.0).max(SIDE);
    let (all, firms, kind, unfolded, whole) = STATE.with_borrow(|state| (state.all.clone(), state.firms.clone(), state.kind, state.unfolded.clone(), state.whole.clone()));
    let (place, mut typed) = (chosen(), String::new());
    with_window(|w| typed = w.header.typed());
    let words: Vec<String> = if place.is_some() { vec![] } else { typed.to_lowercase().split_whitespace().map(String::from).collect() };

    let found: Vec<(Firm, bool, Vec<&Work>)> = all.iter().filter(|shelf| place.as_ref().is_none_or(|place| shelf.place == *place)).filter_map(|shelf| {
        let firm = called(shelf, &firms);
        let works: Vec<&Work> = shelf.works.iter().filter(|work| fits(work, &firm, &words)).collect();
        (!works.is_empty()).then_some((firm, shelf.is_client, works))
    }).collect();

    let mut y = 30.0;
    page.part("title");
    let title = match (&place, found.first()) { (Some(_), Some((firm, ..))) => format!("Files with {}", firm.name), _ => "Files".into() };
    text(&form, rect(x, y, room, 28.0), &title, |pen, t, area, words| _ = pen.text(&t.subject, &t.text, words, area.origin.x, area.origin.y, 28.0, area.size.width));
    grey(&form, rect(x, y + 32.0, room, 18.0), "What went back and forth, the newest version on top.");
    y += 64.0;
    page.part("kinds");
    y = kinds(&form, &found, kind, x, y, room) + 26.0;

    let of_kind: Vec<(Firm, bool, Vec<&Work>)> = found.into_iter().filter_map(|(firm, is_client, works)| {
        let works: Vec<&Work> = works.into_iter().filter(|work| kind.is_none_or(|kind| work.kind == kind)).collect();
        (!works.is_empty()).then_some((firm, is_client, works))
    }).collect();
    if of_kind.is_empty() {
        page.part("none");
        grey(&form, rect(x, y, room, 18.0), if words.is_empty() { "Nothing of this kind." } else { "No document has these words in its name. The list beside this looks inside them as well." });
        y += 40.0;
    }
    let (clients, others): (Vec<_>, Vec<_>) = of_kind.into_iter().partition(|one| one.1);
    let is_only = place.is_some();
    for (firm, _, works) in clients.iter().take(MOST.0) {
        y = shelf(&form, firm, true, works, if is_only || whole.contains(&firm.place) { usize::MAX } else { FIRST.0 }, &unfolded, (x, y, room));
    }
    if !others.is_empty() {
        if !clients.is_empty() {
            page.part("others");
            text(&form, rect(x, y + 6.0, room, 24.0), "Everyone else", |pen, t, area, words| _ = pen.text(&t.said, &t.grey, words, area.origin.x, area.origin.y, 24.0, area.size.width));
            y += 46.0;
        }
        for (firm, _, works) in others.iter().take(MOST.1) {
            y = shelf(&form, firm, false, works, if is_only || whole.contains(&firm.place) { usize::MAX } else { FIRST.1 }, &unfolded, (x, y, room));
        }
    }
    let more = clients.len().saturating_sub(MOST.0) + others.len().saturating_sub(MOST.1);
    if more > 0 {
        page.part("rest");
        grey(&form, rect(x, y, room, 18.0), &format!("and {more} more. Type a name in the search to find them."));
        y += 30.0;
    }
    page.end(y + 24.0);
}

/// One button for each kind, with how many there are.
fn kinds(form: &Form, found: &[(Firm, bool, Vec<&Work>)], now: Option<Kind>, x: f64, y: f64, room: f64) -> f64 {
    let count = |kind: Option<Kind>| found.iter().flat_map(|one| &one.2).filter(|work| kind.is_none_or(|kind| work.kind == kind)).count();
    let all = std::iter::once((None, "All")).chain(Kind::ALL.into_iter().map(|(kind, name)| (Some(kind), name)));
    let (mut left, mut y) = (x, y);
    for (kind, name) in all {
        let (count, on) = (count(kind), kind == now);
        if count == 0 && !on {
            continue;
        }
        let count = crate::grouped(count as u64);
        let wide = themed(|t| t.side.width(name) + t.time.width(&count)).ceil() + 33.0;
        if left > x && left + wide > x + room {
            (left, y) = (x, y + CHIP + 7.0);
        }
        let area = rect(left, y, wide, CHIP);
        form.known(&format!("{name}, {count}"), area);
        form.press(area, CHIP / 2.0, move || {
            STATE.with_borrow_mut(|state| state.kind = kind);
            stead::glide();
        });
        form.paint(area, move |pen, t, area| {
            pen.round(area, CHIP / 2.0, if on { &t.accent } else { &t.field });
            let used = pen.text(&t.side, if on { &t.on_accent } else { &t.text }, name, area.origin.x + 13.0, area.origin.y, CHIP, area.size.width);
            pen.text(&t.time, if on { &t.on_accent } else { &t.grey }, &count, area.origin.x + 19.0 + used, area.origin.y, CHIP, area.size.width);
        });
        left += wide + 7.0;
    }
    y + CHIP
}

/// What there is with one company or one person. Gives where the next one begins.
fn shelf(form: &Form, firm: &Firm, is_client: bool, works: &[&Work], most: usize, unfolded: &HashSet<(u32, usize)>, (x, y, room): (f64, f64, f64)) -> f64 {
    let page = form.page;
    page.part(&format!("of {}", firm.place));
    let count = plural(works.len(), "document");
    let wide = themed(|t| t.time.width(&count)).ceil();
    logo(form, firm, rect(x, y, 26.0, 26.0));
    text(form, rect(x + 36.0, y, room - 46.0 - wide, 26.0), &firm.name, |pen, t, area, words| _ = pen.text(&t.strong, &t.text, words, area.origin.x, area.origin.y, 26.0, area.size.width));
    text(form, rect(x + room - wide, y, wide, 26.0), &count, |pen, t, area, words| _ = pen.text(&t.time, &t.grey, words, area.origin.x, area.origin.y, 26.0, area.size.width + 2.0));
    if is_client {
        let place = firm.place.clone();
        form.hit(rect(x - 6.0, y - 4.0, room - wide - 6.0, 34.0), 10.0, move || { let place = place.clone(); later(move || client::open(&place)); });
    }
    let (from, mut y) = (y + 36.0, y + 36.0);
    let shown = &works[..works.len().min(most)];
    // The ground lies under all of them, and is as high as they are then.
    let versions = |work: &Work| if unfolded.contains(&key(work)) { work.papers.len() - 1 } else { 0 };
    let high: f64 = shown.iter().map(|work| LINE + versions(work) as f64 * OLDER + if versions(work) > 0 { 8.0 } else { 0.0 }).sum();
    page.part(&format!("ground {}", firm.place));
    form.paint(rect(x, from, room, high), |pen, t, area| pen.round(area, 14.0, &t.field));
    for (n, work) in shown.iter().enumerate() {
        let key = key(work);
        page.part(&format!("work {} {}", key.0, key.1));
        if n > 0 {
            form.paint(rect(x + 14.0, y, room - 28.0, 1.0), |pen, t, area| pen.fill(area, &t.line));
        }
        let mut end = x + room - 12.0;
        end = envelope(form, &work.papers[0], end, y + LINE / 2.0) - 6.0;
        if work.papers.len() > 1 {
            end = many(form, work, unfolded.contains(&key), end, y + LINE / 2.0) - 8.0;
        }
        document(form, &work.papers[0], rect(x, y, room, LINE), 20.0, end, true);
        y += LINE;
        if versions(work) > 0 {
            for paper in &work.papers[1..] {
                page.part(&format!("older {} {}", paper.mail, paper.n));
                let end = envelope(form, paper, x + room - 12.0, y + OLDER / 2.0) - 8.0;
                document(form, paper, rect(x, y, room, OLDER), 46.0, end, false);
                y += OLDER;
            }
            y += 8.0;
        }
    }
    if works.len() > shown.len() {
        page.part(&format!("whole {}", firm.place));
        let words = format!("Show all {}", works.len());
        let area = rect(x + 6.0, y + 6.0, themed(|t| t.side.width(&words)).ceil() + 16.0, 26.0);
        text(form, area, &words, |pen, t, area, words| _ = pen.text(&t.side, &t.accent, words, area.origin.x + 8.0, area.origin.y, 26.0, area.size.width));
        let place = firm.place.clone();
        form.hit(area, 8.0, move || {
            STATE.with_borrow_mut(|state| _ = state.whole.insert(place.clone()));
            stead::glide();
        });
        y += 32.0;
    }
    y + 30.0
}

/// By what a document is known while its page is open.
fn key(work: &Work) -> (u32, usize) {
    (work.papers[0].mail, work.papers[0].n)
}

/// The picture of a file, its name, and who sent it when. A press shows it.
fn document(form: &Form, paper: &Paper, area: CGRect, left: f64, end: f64, is_first: bool) {
    let (icon, color, _) = icons::of_file(&paper.name.rsplit_once('.').map(|(_, kind)| kind.to_lowercase()).unwrap_or_default());
    let (x, y, high) = (area.origin.x + left, area.origin.y, area.size.height);
    let size = if is_first { 22.0 } else { 16.0 };
    form.paint(rect(x, y + (high - size) / 2.0, size, size), move |pen, t, area| pen.faint(if is_first { 1.0 } else { 0.75 }, || pen.icon(icon(&t.icons), area.origin.x, area.origin.y, area.size.width, &rgb(color))));
    let from = x + size + 14.0;
    let room = (end - from).max(40.0);
    let top = y + (high - 36.0) / 2.0;
    text(form, rect(from, top, room, 19.0), &paper.name, move |pen, t, area, words| pen.middle(if is_first { &t.chosen } else { &t.side }, &t.text, words, area.origin.x, area.origin.y, 19.0, area.size.width));
    grey(form, rect(from, top + 18.0, room, 17.0), &format!("{} \u{b7} {}", if paper.from.is_empty() { "You" } else { &paper.from }, when::in_list(paper.date, when::now())));
    let (mail, n) = (paper.mail, paper.n);
    form.hit(rect(area.origin.x + 4.0, y + 3.0, end - area.origin.x - 2.0, high - 6.0), 11.0, move || files::get(mail, n, Want::Look));
}

/// The way to the mail that a file came with. Gives where it begins.
fn envelope(form: &Form, paper: &Paper, right: f64, middle: f64) -> f64 {
    let area = rect(right - 28.0, middle - 14.0, 28.0, 28.0);
    form.known("Show the mail", area);
    form.paint(area, |pen, t, area| pen.icon(&t.icons.email, area.origin.x + 6.5, area.origin.y + 6.5, 15.0, &t.grey));
    let mail = paper.mail;
    form.hit(area, 14.0, move || later(move || claude::go_to(mail)));
    right - 28.0
}

/// How many versions there are. A press unfolds the older ones, or folds them. Gives where it begins.
fn many(form: &Form, work: &Work, is_open: bool, right: f64, middle: f64) -> f64 {
    let words = format!("{} versions", work.papers.len());
    let wide = themed(|t| t.tag.width(&words)).ceil() + 34.0;
    let (area, key) = (rect(right - wide, middle - 11.0, wide, 22.0), key(work));
    form.press(area, 11.0, move || {
        STATE.with_borrow_mut(|state| if !state.unfolded.remove(&key) { state.unfolded.insert(key); });
        stead::glide();
    });
    text(form, area, &words, move |pen: &Pen, t, area, words| {
        pen.round(area, 11.0, &rgba(if t.dark { 0xffffff } else { t.accent_hex }, 0.13));
        let ink = if t.dark { &t.text } else { &t.accent };
        let used = pen.text(&t.tag, ink, words, area.origin.x + 10.0, area.origin.y, 22.0, area.size.width);
        pen.icon(if is_open { &t.icons.up } else { &t.icons.below }, area.origin.x + used + 14.0, area.origin.y + 6.0, 10.0, ink);
    });
    right - wide
}

/// What a click does may take the page away on which it was.
fn later(act: impl FnOnce() + Send + 'static) {
    DispatchQueue::main().exec_async(act);
}

/// Trial only: how many documents there are, and how many of them have older versions.
pub fn told() -> (usize, usize) {
    STATE.with_borrow(|state| {
        let works = || state.all.iter().flat_map(|shelf| &shelf.works);
        (works().count(), works().filter(|work| work.papers.len() > 1).count())
    })
}
