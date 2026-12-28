//! Follow Up: everybody who owes the person an answer, and a nudge to each of them that is written already. It is read, changed and sent right on the page, put off, or the person stops waiting.
//! `waits::page` draws it. A nudge leaves only when the person presses Send, and then through its window (`composer`), as an answer from Needs You does. What was begun here stays on this Mac until
//! it is sent, together with what was begun there.
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use agent::chase::{self as nudges, Chase};
use agent::style::own_words;
use agenda::day;
use dispatch2::{DispatchQueue, MainThreadBound};
use engine::changes::Action;
use engine::firms::{self, Firm};
use engine::index::Row;
use engine::worker::Event;
use engine::{ready, when};
use objc2::MainThreadMarker;
use objc2::rc::Retained;
use objc2_app_kit::{NSTextInputClient, NSTextView};
use objc2_core_foundation::CGRect;
use objc2_foundation::NSPoint;

use crate::client::named;
use crate::forms::{Form, Page};
use crate::needs::{own_text, set_text, sheet};
use crate::quick::Menu;
use crate::stead::{self, What};
use crate::{chase, claude, composer, deed, mails, moment, settings, toast, with_mails, with_window};

mod page;

use page::{Item, Opened, Whole};

/// So many are on the page. The next ones come up as these are answered.
const SHOWN: usize = 60;

#[derive(Default)]
struct State {
    /// Those who owe an answer, the longest first, and of how many. Nothing before the engine has said it.
    items: Vec<Item>,
    total: usize,
    known: bool,
    /// The engine is asked right now.
    asked: bool,
    /// They are done here, and the engine has yet to hear of it.
    gone: HashSet<u32>,
    open: Option<u32>,
    /// Where the person writes, for which mail, and what stood there before they did.
    writes: Option<(u32, Retained<NSTextView>, String)>,
    /// The keyboard belongs where the person writes.
    typed: bool,
    /// Nudges that were handed on from here, by their marker.
    sending: Vec<(String, u32)>,
    /// Where each of them stands on the page, and which one is to be in sight.
    spots: HashMap<u32, CGRect>,
    reveals: Option<u32>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

/// What a click does may take the page away on which it was.
fn later(act: impl FnOnce() + Send + 'static) {
    DispatchQueue::main().exec_async(act);
}

/// Whether there is anything to say.
pub fn has_words() -> bool {
    STATE.with_borrow(|state| state.known)
}

/// Asks the engine who owes an answer now. The page changes only when that is something else than before.
pub fn want() {
    if STATE.with_borrow_mut(|state| std::mem::replace(&mut state.asked, true)) {
        return;
    }
    with_mails(|mails| mails.owed(|_, waits| later(move || {
        let items = gather(&waits);
        let is_new = STATE.with_borrow_mut(|state| {
            state.gone.retain(|mail| waits.iter().any(|row| row.mail == *mail));
            let is_new = !state.known || state.total != waits.len() || state.items != items;
            (state.items, state.total, state.known, state.asked) = (items, waits.len(), true, false);
            is_new
        });
        if is_new {
            stead::renew();
        }
    })));
}

fn gather(waits: &[Row]) -> Vec<Item> {
    let mut all = vec![];
    with_mails(|mails| {
        let own: Vec<String> = mails.accounts.borrow().iter().filter_map(|own| firms::place(&own.address)).collect();
        // The engine has the newest first, and here the longest wait is the most urgent.
        for told in waits.iter().rev().take(SHOWN).filter_map(|row| mails.told(*row)) {
            let place = firms::place(&told.address);
            let firm = match place {
                Some(place) if own.contains(&place) => "Your team".into(),
                Some(place) => named(&Firm { name: firms::name(&place), place, ..Firm::default() }).name,
                None => String::new(),
            };
            let is_mine = mails.opened(told.mail).is_some_and(|open| open.mine);
            let chase = nudges::with(mails.dir(), &[(told.mail, told.date)]);
            all.push(Item { firm, is_mine, planned: chase.as_ref().and_then(chase::told).unwrap_or_default(), sent: chase.map_or(0, |chase| chase.sent), told });
        }
    });
    all
}

fn item(mail: u32) -> Option<Item> {
    STATE.with_borrow(|state| state.items.iter().find(|one| one.told.mail == mail).cloned())
}

/// What stands in the nudge before the person changes it: the draft that is there, or a few plain words.
fn proposed(item: &Item) -> String {
    let mut text = None;
    item.told.draft.inspect(|draft| with_mails(|mails| if mails.missing(*draft).is_none() { text = Some(mails.written(*draft)) }));
    text.unwrap_or_else(|| if item.told.draft.is_some() { String::new() } else { plain(item) })
}

fn plain(item: &Item) -> String {
    let told = &item.told;
    // A name that is only the address greets nobody.
    let name = if told.name.contains('@') { "" } else { &told.name };
    if item.is_mine {
        return nudges::plain(&Chase { to: (name.into(), told.address.clone()), sent: item.sent, ..Chase::default() });
    }
    let name = if name.is_empty() { String::new() } else { format!(" {}", day::first(name)) };
    format!("Hello{name},\n\nis there any news on this?\n\nThank you!")
}

fn text_of(item: &Item) -> String {
    own_text(item.told.mail, item.told.date).unwrap_or_else(|| proposed(item))
}

fn whole() -> Whole {
    let (items, total, open) = STATE.with_borrow(|state| {
        let left = |mail: u32| !state.gone.contains(&mail);
        (state.items.iter().filter(|one| left(one.told.mail)).cloned().collect::<Vec<_>>(), state.total.saturating_sub(state.gone.len()), state.open)
    });
    let opened = open.and_then(|mail| items.iter().find(|one| one.told.mail == mail)).map(opened);
    Whole { now: when::now(), items, total, opened }
}

fn opened(item: &Item) -> Opened {
    let mail = item.told.mail;
    let mut words = String::new();
    with_mails(|mails| words = match mails.missing(mail) {
        None => own_words(&mails.body(mail)).split_whitespace().collect::<Vec<_>>().join(" "),
        Some(mails::Missing::Coming) => "The text is on its way.".into(),
        Some(_) => "The text of this mail could not be fetched.".into(),
    });
    let says = match (own_text(mail, item.told.date), item.told.draft) {
        (Some(_), _) => "Not sent yet",
        _ if item.told.ready => "Written by Claude",
        (None, Some(_)) => "Your draft",
        (None, None) => "",
    };
    Opened { mail, words, text: text_of(item), says }
}

/// Puts it all on the page.
pub fn fill(page: &Page) {
    STATE.with_borrow_mut(|state| state.spots.clear());
    page::fill(page, &whole());
}

/// The page is about to be laid out anew. The place where the person writes stays the same one.
pub fn before() {
    let has_keys = STATE.with_borrow(|state| state.writes.as_ref().is_some_and(|(_, text, _)| {
        let first = text.window().and_then(|window| window.firstResponder());
        first.is_some_and(|first| std::ptr::addr_eq(Retained::as_ptr(&first), Retained::as_ptr(text)))
    }));
    STATE.with_borrow_mut(|state| state.typed |= has_keys);
    take_down();
}

/// Brings the one into sight that was opened last.
pub fn after(page: &Page) {
    STATE.with_borrow_mut(|state| state.typed = false);
    if let Some(spot) = STATE.with_borrow_mut(|state| state.reveals.take().and_then(|mail| state.spots.get(&mail).copied())) {
        page.scrollRectToVisible(spot);
    }
}

fn placed(mail: u32, area: CGRect) {
    STATE.with_borrow_mut(|state| _ = state.spots.insert(mail, area));
}

/// The sheet on which the person changes the nudge to this mail.
fn write_box(form: &Form, mail: u32, words: &str, area: CGRect) {
    let old = STATE.with_borrow(|state| state.writes.as_ref().filter(|writes| writes.0 == mail).map(|writes| writes.1.clone()));
    let is_new = old.is_none();
    let is_same = old.as_ref().is_some_and(|view| view.string().to_string() == words);
    let view = sheet(form, old, words, area, "Your nudge");
    if !is_same {
        let base = item(mail).map_or_else(String::new, |item| proposed(&item));
        let old = STATE.with_borrow_mut(|state| state.writes.replace((mail, view.clone(), base)));
        drop_later(old.filter(|old| old.0 != mail).map(|old| old.1));
    }
    if is_new {
        watch(mail);
    }
    if STATE.with_borrow(|state| state.typed) {
        form.page.window().inspect(|window| _ = window.makeFirstResponder(Some(&view)));
        view.scrollRangeToVisible(view.selectedRange());
    }
}

/// It may be the one that has the keyboard right now.
fn drop_later(old: Option<Retained<NSTextView>>) {
    if let (Some(text), Some(mtm)) = (old, MainThreadMarker::new()) {
        let old = MainThreadBound::new(text, mtm);
        later(move || drop(old));
    }
}

/// Keeps what the person writes, a moment after they do.
fn watch(mail: u32) {
    crate::later(1_000, move || {
        let Some(is_composing) = STATE.with_borrow(|state| state.writes.as_ref().filter(|writes| writes.0 == mail).map(|writes| writes.1.hasMarkedText())) else { return };
        if !stead::is(What::Waits) {
            return keep();
        }
        if !is_composing && take_down() {
            stead::glide();
        }
        watch(mail);
    });
}

/// The person goes somewhere else, or the app ends.
pub fn keep() {
    take_down();
    drop_later(STATE.with_borrow_mut(|state| state.writes.take()).map(|writes| writes.1));
}

/// Reads what the person has written, and says whether that is new.
fn take_down() -> bool {
    let Some((mail, words, base)) = STATE.with_borrow(|state| state.writes.as_ref().map(|(mail, text, base)| (*mail, text.string().to_string(), base.clone()))) else { return false };
    item(mail).is_some_and(|item| set_text(mail, item.told.date, (words != base).then_some(words)))
}

/// Opens one of them where it stands, or closes it.
fn open(mail: u32) {
    let is_open = STATE.with_borrow(|state| state.open == Some(mail));
    unfold((!is_open).then_some(mail));
}

fn unfold(mail: Option<u32>) {
    take_down();
    STATE.with_borrow_mut(|state| (state.open, state.reveals, state.typed) = (mail, mail, mail.is_some()));
    if let Some(item) = mail.and_then(item) {
        with_mails(|mails| {
            mails.fetch_again();
            for one in [Some(item.told.mail), item.told.draft].into_iter().flatten().filter(|one| mails.missing(*one).is_some()) {
                mails.fetch(one, stead::renew);
            }
        });
    }
    stead::glide();
}

fn read_all(mail: u32) {
    later(move || claude::go_to(mail));
}

fn send(mail: u32) {
    take_down();
    let Some(item) = item(mail) else { return };
    if let Some(marker) = STATE.with_borrow(|state| state.sending.iter().find(|one| one.1 == mail).map(|one| one.0.clone())).filter(|marker| composer::is_writing(marker)) {
        // It is open in its window, with what was written in the meantime.
        composer::go_on(&marker);
        return;
    }
    let needed: Vec<u32> = [Some(mail), item.told.draft].into_iter().flatten().collect();
    if !deed::has_text(&needed, move || send(mail)) {
        return;
    }
    let text = text_of(&item);
    if text.trim().is_empty() {
        return toast::warn("There is nothing in this nudge yet.");
    }
    if let Some(gap) = ready::gaps(&text).first() {
        return toast::warn(&format!("There is still a gap in your nudge: {gap}. Fill it in, then send."));
    }
    // A draft that nobody has changed here keeps its own look.
    let own = own_text(mail, item.told.date).or_else(|| item.told.draft.is_none().then_some(text));
    if let Some(marker) = composer::from_page(mail, item.told.draft, own.as_deref(), false) {
        STATE.with_borrow_mut(|state| {
            state.sending.retain(|one| one.1 != mail);
            state.sending.push((marker.clone(), mail));
        });
        composer::send_now(&marker);
    }
}

fn sent_as(marker: &str) -> Option<u32> {
    STATE.with_borrow(|state| state.sending.iter().find(|one| one.0 == marker).map(|one| one.1))
}

fn forget(mail: u32) {
    if STATE.with_borrow(|state| state.writes.as_ref().is_some_and(|writes| writes.0 == mail)) {
        drop_later(STATE.with_borrow_mut(|state| state.writes.take()).map(|writes| writes.1));
    }
    if let Some(item) = item(mail) {
        set_text(mail, item.told.date, None);
    }
}

/// The nudge with this marker leaves.
pub fn left(marker: &str) {
    if let Some(mail) = sent_as(marker) {
        // Its window is still at work.
        later(move || {
            forget(mail);
            done(mail);
        });
    }
}

/// Its window came into sight with a question, and from here on its words are there.
pub fn taken(marker: &str) {
    if let Some(mail) = sent_as(marker) {
        later(move || {
            forget(mail);
            unfold(None);
        });
    }
}

/// It has not left after all, and its window is there again.
pub fn came_back(marker: &str) {
    if let Some(mail) = sent_as(marker) {
        later(move || bring_back(mail));
    }
}

fn bring_back(mail: u32) {
    STATE.with_borrow_mut(|state| if state.gone.remove(&mail) { (state.open, state.reveals) = (Some(mail), Some(mail)) });
    want();
    stead::renew();
}

/// Nothing more is to be done here about this one.
fn done(mail: u32) {
    take_down();
    STATE.with_borrow_mut(|state| {
        state.gone.insert(mail);
        state.open = state.open.filter(|open| *open != mail);
    });
    stead::glide();
    want();
}

/// The person does not want an answer any more.
fn stop(mail: u32) {
    done(mail);
    deed::put_aside(&[mail], move || bring_back(mail));
}

/// When it comes back, under the button that asks for it.
fn later_menu(mail: u32, (x, y): (f64, f64)) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let menu = Menu::new(mtm);
    let choices = || settings::with(|settings| when::choices(when::now(), settings.snooze, settings.snooze_day));
    for (name, at, until) in choices() {
        menu.add(&format!("{name}, {at}"), "clock", move || put_off(mail, until));
    }
    menu.line();
    menu.add("Another Time\u{2026}", "calendar", move || later(move || with_window(|w| moment::ask(&w.window, "Later", "Later", choices(), move |until| put_off(mail, until)))));
    stead::with_page(|page| _ = menu.menu.popUpMenuPositioningItem_atLocation_inView(None, NSPoint::new(x, y), Some(&page)));
}

fn put_off(mail: u32, until: u32) {
    let name = deed::name();
    with_mails(|mails| mails.act(&[mail], Action::Snooze(until)));
    later(move || {
        done(mail);
        toast::show(&format!("Comes back {}", when::in_mail(until, when::now())), Some(("Undo", Box::new(move || {
            with_mails(|mails| mails.tell(Event::TakeBack(name)));
            bring_back(mail);
        }))), 8.0);
    });
}

/// Trial only: opens the one who was asked this.
pub fn pretend(words: &str) {
    let mail = STATE.with_borrow(|state| state.items.iter().find(|one| one.told.words.contains(words)).map(|one| one.told.mail));
    mail.inspect(|mail| unfold(Some(*mail)));
}
