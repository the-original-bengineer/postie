//! Needs You: everybody who waits for the person, and the answer to each of them written, sent, put off or let go right on the page. `needs::page` draws it, `agent::slots` lays the answers between the
//! meetings of today, and `agent::rest` finds what else can leave the Inbox. A mail leaves only when the person presses Send, and then through its window (`composer`), which looks at it once more and can take it
//! back. What was begun here stays on this Mac until it is sent (`agent::begun`).
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use agent::begun::{self, Begun};
use agent::free::Calendar;
use agent::menu::Waits;
use agent::needs::{self, Wants};
use agent::rest::Rest;
use agent::slots::{self, Pace};
use agent::style::own_words;
use dispatch2::{DispatchQueue, MainThreadBound};
use engine::changes::Action;
use engine::firms::{self, Firm};
use engine::index::Row;
use engine::place::Folder;
use engine::worker::Event;
use engine::{ready, when};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSAccessibility, NSColor, NSScrollView, NSScrollerStyle, NSTextInputClient, NSTextView};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSPoint, NSRange, NSString};

use crate::button::Pick;
use crate::calls::page::write_in;
use crate::client::named;
use crate::draw::rect;
use crate::files::Want;
use crate::forms::{Form, Page};
use crate::look::{Tile, tint};
use crate::quick::Menu;
use crate::side::{self, Side};
use crate::stead::{self, What};
use crate::{brief, claude, composer, deed, files, mails, moment, planner, settings, toast, with_mails, with_window};

pub mod page;

pub use page::{FOOT, HEAD, LIST};
use page::{Batch, Do, Item, Opened, View, Whole, count};

/// So many of those who wait are looked at, and so many are on the page. The next ones come up as these are answered.
const LOOKED: usize = 160;
const SHOWN: usize = 60;
/// So many lines of a batch are read.
const LINES: usize = 60;
/// A meeting that is offered takes half an hour, and lies in the next weeks.
const LONG: u32 = 30;
const AHEAD: i32 = 15;
const DAY: u32 = 86_400;

/// Where the person writes, for which mail, and what stood there before they did.
type Writes = (u32, Retained<NSTextView>, String);

#[derive(Default)]
struct State {
    /// What needs the person, what does not, and of how many of the first nobody has said anything yet.
    live: Vec<Row>,
    rests: Vec<(Rest, Row)>,
    unread: usize,
    known: bool,
    /// The engine is asked right now.
    asked: bool,
    /// So many were to be read when Claude began.
    begun: usize,
    /// Those of them that can be on the page, the most urgent first.
    items: Vec<Item>,
    /// They are done here, and the engine has yet to hear of it.
    gone: HashSet<u32>,
    open: Option<u32>,
    /// What the person has written, where that is something else than the draft.
    texts: Option<Begun>,
    writes: Option<Writes>,
    /// The keyboard belongs where the person writes.
    typed: bool,
    /// Times to offer, and which of them were chosen, by mail.
    times: HashMap<u32, Vec<(u32, bool)>>,
    /// What the page itself has put into an answer last. Only that is replaced by the next press.
    put: Option<(u32, String)>,
    /// The gap that the person has heard of.
    warned: Option<(u32, String)>,
    /// Mail that was handed on from here, by its marker.
    sending: Vec<(String, u32)>,
    /// Where each of them stands on the page, and which one is to be in sight.
    spots: HashMap<u32, CGRect>,
    reveals: Option<u32>,
    /// The person looks through what can leave the Inbox, has opened these batches, and wants to keep these mails.
    looks: bool,
    unfolded: HashSet<Rest>,
    kept: HashSet<u32>,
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

/// Trial only: what everybody wants who waits for the person.
pub fn told() -> String {
    STATE.with_borrow(|state| state.items.iter().map(|one| format!("{}\n", one.told.words)).collect())
}

/// Trial only: unfolds the one who wants this.
pub fn pretend(words: &str) {
    let mail = STATE.with_borrow(|state| state.items.iter().find(|one| one.told.words.contains(words)).map(|one| one.told.mail));
    mail.inspect(|mail| unfold_mail(Some(*mail)));
}

/// Asks the engine what there is now. The page changes only when that is something else than before.
pub fn want() {
    if STATE.with_borrow_mut(|state| std::mem::replace(&mut state.asked, true)) {
        return;
    }
    with_mails(|mails| mails.rests(|live, rests, unread| later(move || {
        let items = gather(&live);
        carry(&live, &items);
        let is_new = STATE.with_borrow_mut(|state| {
            state.asked = false;
            let same = |a: &Row, b: &Row| (a.mail, a.count) == (b.mail, b.count);
            let is_same = state.known && state.unread == unread && state.live.len() == live.len() && state.items == items && state.rests.len() == rests.len()
                && state.rests.iter().zip(&rests).all(|(a, b)| a.0 == b.0 && same(&a.1, &b.1));
            state.gone.retain(|mail| live.iter().any(|row| row.mail == *mail));
            (state.live, state.rests, state.unread, state.items, state.known) = (live, rests, unread, items, true);
            !is_same
        });
        if is_new {
            stead::renew();
            crate::tray::renew();
        }
    })));
}

/// Who needs an answer today, the most urgent first, and how many wait in all.
pub fn waits(now: u32) -> (Vec<Waits>, usize) {
    STATE.with_borrow(|state| {
        let is_here = |mail: u32| !state.gone.contains(&mail);
        let today = state.items.iter().filter(|one| is_here(one.told.mail) && one.job().pace(now) == Pace::Today).map(|one| Waits { mail: one.told.mail, name: one.told.name.clone(), wants: one.told.words.clone() });
        (today.collect(), state.live.iter().filter(|row| is_here(row.mail)).count())
    })
}

/// Opens the page, and one who waits on it.
pub fn come_to(mail: Option<u32>) {
    crate::bring();
    brief::close();
    with_window(|w| {
        if w.place().folder != Folder::Needs || !w.header.typed().trim().is_empty() {
            w.places.choose(mails::Place { account: None, folder: Folder::Needs });
        }
        w.reader.close(None);
    });
    STATE.with_borrow_mut(|state| state.looks = false);
    stead::renew();
    if mail.is_some_and(|mail| item(mail).is_some()) {
        unfold_mail(mail);
    }
}

/// Somebody has written again while the person answers. What they have begun is for the new mail now.
fn carry(live: &[Row], items: &[Item]) {
    take_down();
    let moved: Vec<(u32, u32, String, u32)> = STATE.with_borrow(|state| {
        let begun = |mail: u32| state.items.iter().find(|one| one.told.mail == mail).and_then(|one| state.texts.as_ref()?.get(&mail).filter(|text| text.0 == one.told.date)).map(|text| text.1.clone());
        state.live.iter().filter(|was| !live.iter().any(|row| row.mail == was.mail)).filter_map(|was| {
            let now = live.iter().find(|row| row.thread == was.thread)?.mail;
            Some((was.mail, now, begun(was.mail)?, items.iter().find(|one| one.told.mail == now)?.told.date))
        }).collect()
    });
    for (was, now, words, date) in moved {
        if own_text(now, date).is_none() {
            set_text(now, date, Some(words));
        }
        STATE.with_borrow_mut(|state| if state.open == Some(was) { state.open = Some(now) });
    }
}

/// What the page shows of these.
fn gather(live: &[Row]) -> Vec<Item> {
    let mut all: Vec<Item> = vec![];
    with_mails(|mails| {
        let own: Vec<String> = mails.accounts.borrow().iter().filter_map(|own| firms::place(&own.address)).collect();
        for told in live.iter().take(LOOKED).filter_map(|row| mails.told(*row)) {
            let Some((note, is_known, subject, papers)) = mails.owes(told.mail) else { continue };
            let place = firms::place(&told.address);
            let firm = match &place {
                Some(place) if own.contains(place) => "Your team".into(),
                Some(place) => named(&Firm { name: firms::name(place), place: place.clone(), ..Firm::default() }).name,
                None => String::new(),
            };
            let color = tint(place.as_ref().unwrap_or(&told.address));
            let files = papers.into_iter().map(|(n, kind, name)| (n, Tile { kind, color, name, about: String::new(), badge: String::new(), is_pile: false, is_on: false })).collect();
            all.push(Item { told, firm, subject, note, is_known, files });
        }
    });
    let jobs: Vec<slots::Job> = all.iter().map(Item::job).collect();
    let mut all: Vec<Option<Item>> = all.into_iter().map(Some).collect();
    slots::order(&jobs, when::now()).into_iter().filter_map(|n| all[n].take()).collect()
}

fn view() -> View {
    View::ALL[settings::with(|settings| settings.needs_view).min(View::ALL.len() - 1)]
}

/// The list stands at the left and the answer beside it.
pub fn is_beside() -> bool {
    view() == View::Side && !is_looking() && STATE.with_borrow(|state| state.items.iter().any(|one| !state.gone.contains(&one.told.mail)))
}

pub fn is_looking() -> bool {
    STATE.with_borrow(|state| state.looks && !state.rests.is_empty())
}

/// Something stands at the foot of the page.
pub fn has_foot() -> bool {
    STATE.with_borrow(|state| !state.rests.is_empty())
}

fn show_as(new: View) {
    settings::change(|settings| settings.needs_view = new as usize);
    stead::arrive();
}

fn item(mail: u32) -> Option<Item> {
    STATE.with_borrow(|state| state.items.iter().find(|one| one.told.mail == mail).cloned())
}

/// What the text of a draft is, once it is here.
fn draft_text(draft: Option<u32>) -> String {
    let mut text = String::new();
    draft.inspect(|draft| with_mails(|mails| if mails.missing(*draft).is_none() { text = mails.written(*draft) }));
    text
}

/// What stands in the answer to this mail now: what the person has made of it, or the draft.
fn text_of(item: &Item) -> String {
    let mail = item.told.mail;
    own_text(mail, item.told.date).unwrap_or_else(|| draft_text(item.told.draft))
}

/// What the person has begun to write to this mail, on this page or in Follow Up, and has not sent.
pub fn own_text(mail: u32, date: u32) -> Option<String> {
    STATE.with_borrow_mut(|state| state.texts.get_or_insert_with(|| begun::read(&brief::dir())).get(&mail).filter(|one| one.0 == date).map(|one| one.1.clone()))
}

fn whole() -> Whole {
    let day = brief::today();
    let (view, is_reading) = (view(), claude::is_clearing());
    let mut of = STATE.with_borrow(|state| Whole {
        now: day.now, items: state.items.iter().filter(|one| !state.gone.contains(&one.told.mail)).take(SHOWN).cloned().collect(), total: state.live.iter().filter(|row| !state.gone.contains(&row.mail)).count(),
        view, opened: None, unread: state.unread, reading: is_reading.then(|| (state.begun.saturating_sub(state.unread), state.begun)), is_let_in: settings::with(|settings| settings.agents),
        meetings: day.all.iter().filter(|event| event.is_busy()).map(|event| (event.start, event.end, if event.title.trim().is_empty() { "Busy".into() } else { event.title.clone() }, !event.call.is_empty())).collect(),
        ends: day.ends,
    });
    let mut open = STATE.with_borrow(|state| state.open).filter(|mail| of.items.iter().any(|one| one.told.mail == *mail));
    if open.is_none() && view == View::Side && let Some(first) = of.items.first().map(|one| one.told.mail) {
        // Beside the list there is always one of them.
        STATE.with_borrow_mut(|state| state.open = Some(first));
        prepare(first);
        open = Some(first);
    }
    of.opened = open.and_then(|mail| of.items.iter().find(|one| one.told.mail == mail)).map(opened);
    of
}

fn opened(item: &Item) -> Opened {
    let mail = item.told.mail;
    let mut words = None;
    with_mails(|mails| words = match mails.missing(mail) {
        None => Some(own_words(&mails.body(mail)).trim().to_string()).map(|words| if words.is_empty() { "There is no text in this mail.".into() } else { words }),
        Some(mails::Missing::Coming) => None,
        Some(_) => Some("The text of this mail could not be fetched.".into()),
    });
    let own = own_text(mail, item.told.date);
    let (draft, is_own) = (item.told.draft, own.is_some());
    let text = own.unwrap_or_else(|| draft_text(draft));
    let gaps = ready::gaps(&text).len();
    let is_writing = claude::answering() == Some(mail);
    let says = match gaps {
        _ if is_writing || text.trim().is_empty() => String::new(),
        1 => "1 gap to fill".into(),
        n if n > 1 => format!("{n} gaps to fill"),
        _ if is_own || draft.is_none() => "Not sent yet".into(),
        _ if item.told.ready => "Written by Claude".into(),
        _ => "Your draft".into(),
    };
    let times = if draft.is_none() { STATE.with_borrow(|state| state.times.get(&mail).cloned()).unwrap_or_default() } else { vec![] };
    Opened { mail, words, is_open: gaps > 0, says, times, is_writing, can_write: draft.is_none() && text.trim().is_empty(), text }
}

/// Puts it all on the page.
pub fn fill(page: &Page) {
    STATE.with_borrow_mut(|state| state.spots.clear());
    if is_looking() {
        return page::rests(page, &batches(), when::now());
    }
    page::fill(page, &whole(), IS_BESIDE.get());
}

/// What stands at the right of the list.
pub fn fill_right(page: &Page) {
    page::right(page, &whole());
}

pub fn fill_top(page: &Page) {
    page::top(page, &whole());
}

pub fn fill_foot(page: &Page) {
    page::foot(page, &batches(), is_looking());
}

thread_local! {
    /// There is room for the list and the answer beside each other.
    static IS_BESIDE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The page is about to be laid out anew, with the answer beside the list or not. The place where the person writes stays the same one.
pub fn before(is_beside: bool) {
    IS_BESIDE.set(is_beside);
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

/// The sheet on which the person writes the answer to this mail.
fn write_box(form: &Form, mail: u32, words: &str, area: CGRect) {
    let old = STATE.with_borrow(|state| state.writes.as_ref().filter(|writes| writes.0 == mail).map(|writes| writes.1.clone()));
    let is_same = old.as_ref().is_some_and(|view| view.string().to_string() == words);
    let is_new = old.is_none();
    let view = sheet(form, old, words, area, "Your answer");
    if is_new || !is_same {
        // What is there from the draft is no work of the person.
        let base = item(mail).map_or_else(String::new, |item| draft_text(item.told.draft));
        let old = STATE.with_borrow_mut(|state| state.writes.replace((mail, view.clone(), base)));
        drop_later(old.filter(|old| old.0 != mail));
    }
    if is_new {
        watch(mail);
    }
    if STATE.with_borrow(|state| state.typed) {
        form.page.window().inspect(|window| _ = window.makeFirstResponder(Some(&view)));
        view.scrollRangeToVisible(view.selectedRange());
    }
}

/// Puts a sheet to write on into this area, with these words on it. The `old` one goes on, with the cursor where it was.
pub fn sheet(form: &Form, old: Option<Retained<NSTextView>>, words: &str, area: CGRect, name: &str) -> Retained<NSTextView> {
    let mtm = form.page.mtm();
    let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), area);
    scroll.setHasVerticalScroller(true);
    scroll.setScrollerStyle(NSScrollerStyle::Overlay);
    scroll.setAutohidesScrollers(true);
    scroll.setDrawsBackground(false);
    let is_same = old.as_ref().is_some_and(|view| view.string().to_string() == words);
    let view = old.unwrap_or_else(|| {
        let view = NSTextView::initWithFrame(NSTextView::alloc(mtm), rect(0.0, 0.0, area.size.width, area.size.height));
        view.setAccessibilityLabel(Some(&NSString::from_str(name)));
        view
    });
    if !is_same {
        write_in(&view, words, 15.0, 4.5, &NSColor::textColor());
    }
    let mut frame = view.frame();
    frame.size.width = area.size.width;
    view.setFrame(frame);
    scroll.setDocumentView(Some(&view));
    form.add(&scroll);
    view
}

/// It may be the one that has the keyboard right now.
fn drop_later(old: Option<Writes>) {
    if let (Some((_, text, _)), Some(mtm)) = (old, MainThreadMarker::new()) {
        let old = MainThreadBound::new(text, mtm);
        later(move || drop(old));
    }
}

/// Keeps what the person writes, a moment after they do, and says how many gaps are left in it.
fn watch(mail: u32) {
    crate::later(1_000, move || {
        if STATE.with_borrow(|state| state.writes.as_ref().is_none_or(|writes| writes.0 != mail)) {
            return;
        }
        if !stead::is(What::Needs) {
            return keep();
        }
        let is_composing = STATE.with_borrow(|state| state.writes.as_ref().is_some_and(|writes| writes.1.hasMarkedText()));
        let shape = || item(mail).map(|item| shape(&text_of(&item)));
        let before = shape();
        if !is_composing && take_down() && shape() != before {
            stead::glide();
        }
        watch(mail);
    });
}

/// What the page shows of a text beside the text itself: how many gaps it has, whether there is any, and about how long it is. While that stays the same nothing has to be laid out anew.
fn shape(words: &str) -> (usize, bool, usize) {
    let lines: usize = words.split('\n').map(|line| line.chars().count() / 50 + 1).sum();
    (ready::gaps(words).len(), words.trim().is_empty(), lines.min(16))
}

/// The person goes somewhere else.
pub fn leave() {
    keep();
    STATE.with_borrow_mut(|state| state.looks = false);
}

/// The page is gone, or the app ends.
pub fn keep() {
    take_down();
    drop_later(STATE.with_borrow_mut(|state| state.writes.take()));
}

/// Reads what the person has written, and says whether that is new.
fn take_down() -> bool {
    let Some((mail, words, base)) = STATE.with_borrow(|state| state.writes.as_ref().map(|(mail, text, base)| (*mail, text.string().to_string(), base.clone()))) else { return false };
    let Some(date) = item(mail).map(|item| item.told.date) else { return false };
    set_text(mail, date, (words != base).then_some(words))
}

pub fn set_text(mail: u32, date: u32, words: Option<String>) -> bool {
    if own_text(mail, date) == words {
        return false;
    }
    let trouble = STATE.with_borrow_mut(|state| {
        let all = state.texts.get_or_insert_default();
        match words { Some(words) => _ = all.insert(mail, (date, words)), None => _ = all.remove(&mail) }
        begun::keep(&brief::dir(), all).err()
    });
    if let Some(trouble) = trouble {
        toast::warn(&format!("Your answer could not be saved. {trouble}"));
    }
    true
}

/// Puts words where the person writes. Cmd+Z brings back what was there.
fn put(mail: u32, words: &str) {
    let view = STATE.with_borrow(|state| state.writes.as_ref().filter(|writes| writes.0 == mail).map(|writes| writes.1.clone()));
    if let Some(view) = view {
        let all = NSRange::new(0, view.string().length());
        // SAFETY: the text is a string, and the range is all of what is there.
        unsafe { view.insertText_replacementRange(&NSString::from_str(words), all) };
        take_down();
    } else if let Some(item) = item(mail) {
        set_text(mail, item.told.date, Some(words.into()));
    }
}

/// The same for what a press on the page says. What the person has written themselves stays, and this comes after it.
fn propose(mail: u32, words: &str) {
    let Some(item) = item(mail) else { return };
    take_down();
    let now = text_of(&item);
    let is_ours = now.trim().is_empty() || STATE.with_borrow(|state| state.put.as_ref().is_some_and(|put| put.0 == mail && put.1 == now));
    if is_ours {
        put(mail, words);
        STATE.with_borrow_mut(|state| state.put = Some((mail, words.into())));
    } else if !now.contains(words) {
        put(mail, &format!("{}\n\n{words}", now.trim_end()));
    }
}

/// Opens one of them where it stands, or closes it.
fn open(mail: u32) {
    let is_open = STATE.with_borrow(|state| state.open == Some(mail));
    if is_open && IS_BESIDE.get() {
        return;
    }
    unfold_mail((!is_open).then_some(mail));
}

fn unfold_mail(mail: Option<u32>) {
    take_down();
    STATE.with_borrow_mut(|state| (state.open, state.reveals, state.typed, state.warned) = (mail, mail, mail.is_some(), None));
    mail.inspect(|mail| prepare(*mail));
    stead::glide();
}

/// Fetches what belongs to an open mail and is not here yet, and works out when the person could meet.
fn prepare(mail: u32) {
    let Some(item) = item(mail) else { return };
    with_mails(|mails| {
        mails.fetch_again();
        for one in [Some(mail), item.told.draft].into_iter().flatten().filter(|one| mails.missing(*one).is_some()) {
            mails.fetch(one, stead::renew);
        }
    });
    item.files.iter().take(3).for_each(|(n, _)| files::ahead(mail, *n));
    if item.note.wants == Wants::Time && !STATE.with_borrow(|state| state.times.contains_key(&mail)) {
        let (book, now) = (planner::book(), when::now());
        if book.calendars.is_empty() {
            return;
        }
        let (starts, ends) = settings::with(|settings| (settings.day_starts, settings.day_ends));
        // What began before midnight can still go on.
        let busy = book.next(now.saturating_sub(DAY), when::midnight(now, -AHEAD)).into_iter().filter(|event| event.is_busy()).map(|event| (event.start, event.end)).collect();
        let times = slots::times(&Calendar { busy, starts, ends, hidden: vec![] }, LONG, now).into_iter().map(|one| (one.0, false)).collect();
        STATE.with_borrow_mut(|state| _ = state.times.insert(mail, times));
    }
}

/// The person goes to the next or the one before with the keyboard. Says whether there is a list for that.
pub fn step(by: isize) -> bool {
    if !IS_BESIDE.get() || is_looking() {
        return false;
    }
    let of = whole();
    let all = page::order(&of);
    let now = of.opened.and_then(|opened| all.iter().position(|mail| *mail == opened.mail)).unwrap_or(0);
    if let Some(mail) = now.checked_add_signed(by).and_then(|n| all.get(n)) {
        unfold_mail(Some(*mail));
        STATE.with_borrow_mut(|state| state.typed = false);
    }
    true
}

/// A button of a line.
fn act(mail: u32, what: Do) {
    if STATE.with_borrow(|state| state.open != Some(mail)) {
        unfold_mail(Some(mail));
    }
    match what {
        Do::Open => {}
        Do::Way(n) => use_way(mail, n),
        Do::File(n) => see_file(mail, n),
    }
}

/// Puts one of the ways to answer where the person writes. It is theirs to change, and theirs to send.
fn use_way(mail: u32, n: usize) {
    if let Some((_, words)) = item(mail).and_then(|item| item.note.ways.get(n).cloned()) {
        propose(mail, &words);
        stead::glide();
    }
}

fn pick_time(mail: u32, time: u32) {
    let Some(item) = item(mail) else { return };
    let chosen: Vec<(u32, u32)> = STATE.with_borrow_mut(|state| {
        let Some(all) = state.times.get_mut(&mail) else { return vec![] };
        all.iter_mut().filter(|one| one.0 == time).for_each(|one| one.1 = !one.1);
        all.iter().filter(|one| one.1).map(|one| (one.0, one.0 + LONG * 60)).collect()
    });
    take_down();
    let (now, text) = (when::now(), text_of(&item));
    let is_ours = text.trim().is_empty() || STATE.with_borrow(|state| state.put.as_ref().is_some_and(|put| put.0 == mail && put.1 == text));
    if is_ours {
        propose(mail, &slots::offer(agenda::day::first(&item.told.name), &chosen, now));
    } else {
        // Among the person's own words each time has a line.
        let line = format!("- {} at {}", when::on_which_day(time, now), when::at(time));
        if chosen.iter().any(|one| one.0 == time) {
            put(mail, &format!("{}\n{line}", text.trim_end()));
        } else {
            put(mail, &text.replace(&format!("\n{line}"), ""));
        }
    }
    stead::glide();
}

fn see_file(mail: u32, n: usize) {
    files::get(mail, n, Want::Look);
}

fn read_all(mail: u32) {
    later(move || claude::go_to(mail));
}

/// Has Claude write one answer, because the person has asked for it. They read it here before it leaves.
fn writes(mail: u32) {
    if !settings::with(|settings| settings.agents) {
        return later(|| side::set(Some(Side::Claude)));
    }
    if claude::answering().is_some() {
        return toast::show("Claude is still writing another answer", None, 4.0);
    }
    claude::answer(mail, |how| {
        if let Err(why) = how {
            toast::warn(&format!("Claude could not write it. {why}"));
        }
        crate::relist();
        want();
        stead::renew();
    });
    stead::glide();
}

/// Hands the answer to its window. Gives the marker by which it is known there.
fn hand_on(item: &Item, is_seen: bool) -> Option<String> {
    let (mail, draft) = (item.told.mail, item.told.draft);
    let own = own_text(mail, item.told.date);
    let marker = composer::from_page(mail, draft, own.as_deref(), is_seen)?;
    STATE.with_borrow_mut(|state| {
        state.sending.retain(|one| one.1 != mail);
        state.sending.push((marker.clone(), mail));
    });
    Some(marker)
}

/// The window of this answer, if it is open.
fn window_of(mail: u32) -> Option<String> {
    STATE.with_borrow(|state| state.sending.iter().find(|one| one.1 == mail).map(|one| one.0.clone())).filter(|marker| composer::is_writing(marker))
}

fn send(mail: u32) {
    take_down();
    let Some(item) = item(mail) else { return };
    if claude::answering() == Some(mail) {
        return toast::warn("Claude is still writing this. Read it before you send it.");
    }
    if let Some(marker) = window_of(mail) {
        // It is open there, with what was written in the meantime.
        composer::go_on(&marker);
        return;
    }
    if !has_text(&item, send) {
        return;
    }
    let text = text_of(&item);
    if text.trim().is_empty() {
        return toast::warn("There is no answer yet. Write one, or choose Nothing to do.");
    }
    if let Some(gap) = ready::gaps(&text).first().map(|gap| (*gap).to_string())
        && STATE.with_borrow_mut(|state| state.warned.replace((mail, gap.clone()))) != Some((mail, gap.clone()))
    {
        show_gap(mail, &gap);
        return toast::warn(&format!("There is still a gap in your answer: {gap}. Fill it in, then send."));
    }
    if let Some(marker) = hand_on(&item, false) {
        composer::send_now(&marker);
    }
}

/// Whether the mail and the draft to it are on this Mac. If not they are fetched, and `then` goes on.
fn has_text(item: &Item, then: fn(u32)) -> bool {
    let mail = item.told.mail;
    let all: Vec<u32> = [Some(mail), item.told.draft].into_iter().flatten().collect();
    deed::has_text(&all, move || then(mail))
}

/// Chooses the gap in the text, so that the next key fills it.
fn show_gap(mail: u32, gap: &str) {
    let Some(view) = STATE.with_borrow(|state| state.writes.as_ref().filter(|writes| writes.0 == mail).map(|writes| writes.1.clone())) else { return };
    let words = view.string().to_string();
    if let Some(at) = words.find(gap) {
        // macOS counts in units of UTF-16.
        let units = |words: &str| words.encode_utf16().count();
        let range = NSRange::new(units(&words[..at]), units(gap));
        view.window().inspect(|window| _ = window.makeFirstResponder(Some(&view)));
        view.setSelectedRange(range);
        view.scrollRangeToVisible(range);
    }
}

/// Everything else about this answer is done in its window: who else gets it, files, and when it leaves.
fn window(mail: u32) {
    take_down();
    let Some(item) = item(mail) else { return };
    if let Some(marker) = window_of(mail) {
        composer::go_on(&marker);
        return;
    }
    if has_text(&item, window) && hand_on(&item, true).is_some() {
        // From here on its words are there.
        forget(mail, item.told.date);
        stead::glide();
    }
}

fn forget(mail: u32, date: u32) {
    if STATE.with_borrow(|state| state.writes.as_ref().is_some_and(|writes| writes.0 == mail)) {
        drop_later(STATE.with_borrow_mut(|state| state.writes.take()));
    }
    set_text(mail, date, None);
}

/// The answer with this marker leaves. If it was written here, the next one comes up.
pub fn left(marker: &str) {
    let Some(mail) = STATE.with_borrow(|state| state.sending.iter().find(|one| one.0 == marker).map(|one| one.1)) else { return };
    // Its window is still at work.
    later(move || {
        let date = item(mail).map_or(0, |item| item.told.date);
        advance(mail);
        forget(mail, date);
    });
}

/// Its window came into sight with a question, and from here on its words are there.
pub fn taken(marker: &str) {
    let Some(mail) = STATE.with_borrow(|state| state.sending.iter().find(|one| one.0 == marker).map(|one| one.1)) else { return };
    later(move || if let Some(item) = item(mail) {
        forget(mail, item.told.date);
        stead::glide();
    });
}

/// It has not left after all, and its window is there again.
pub fn came_back(marker: &str) {
    if let Some(mail) = STATE.with_borrow(|state| state.sending.iter().find(|one| one.0 == marker).map(|one| one.1)) {
        later(move || bring_back(mail));
    }
}

fn bring_back(mail: u32) {
    STATE.with_borrow_mut(|state| if state.gone.remove(&mail) { (state.open, state.reveals) = (Some(mail), Some(mail)) });
    want();
    stead::renew();
}

/// This one is done, and the next one opens in its place.
fn advance(mail: u32) {
    take_down();
    let of = whole();
    let all = page::order(&of);
    let next = all.iter().position(|one| *one == mail).and_then(|n| all.get(n + 1).or_else(|| all.get(n.checked_sub(1)?))).copied();
    let was_open = of.opened.is_some_and(|opened| opened.mail == mail);
    STATE.with_borrow_mut(|state| _ = state.gone.insert(mail));
    crate::tray::renew();
    if was_open { unfold_mail(next) } else { stead::glide() }
    want();
}

/// Nobody is owed an answer here. The conversation stays in the Inbox, and is with those that can leave it.
fn done(mail: u32) {
    let mut before = None;
    with_mails(|mails| {
        before = Some((mails.dir().to_path_buf(), needs::notes(mails.dir())));
        mails.settled(&[mail]);
    });
    let Some((dir, notes)) = before else { return };
    advance(mail);
    crate::relist();
    toast::show("Off your list. It can leave your Inbox now", Some(("Undo", Box::new(move || {
        _ = needs::restore(&dir, &notes);
        crate::relist();
        bring_back(mail);
    }))), 8.0);
}

/// When it comes back, under the button that asks for it.
fn later_menu(mail: u32, (x, y): (f64, f64), is_right: bool) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let menu = Menu::new(mtm);
    let choices = || settings::with(|settings| when::choices(when::now(), settings.snooze, settings.snooze_day));
    for (name, at, until) in choices() {
        menu.add(&format!("{name}, {at}"), "clock", move || put_off(mail, until));
    }
    menu.line();
    menu.add("Another Time\u{2026}", "calendar", move || later(move || with_window(|w| moment::ask(&w.window, "Later", "Later", choices(), move |until| put_off(mail, until)))));
    let show = |page: Retained<Page>| _ = menu.menu.popUpMenuPositioningItem_atLocation_inView(None, NSPoint::new(x, y), Some(&page));
    if is_right { stead::with_right(show) } else { stead::with_page(show) }
}

fn put_off(mail: u32, until: u32) {
    let name = deed::name();
    with_mails(|mails| mails.act(&[mail], Action::Snooze(until)));
    later(move || {
        advance(mail);
        toast::show(&format!("Comes back {}", when::in_mail(until, when::now())), Some(("Undo", Box::new(move || {
            with_mails(|mails| mails.tell(Event::TakeBack(name)));
            bring_back(mail);
        }))), 8.0);
    });
}

/// Has Claude read those of whom nobody knows what they want.
fn sort() {
    if !settings::with(|settings| settings.agents) {
        return later(|| if !claude::is_open() { claude::toggle() });
    }
    STATE.with_borrow_mut(|state| state.begun = state.unread);
    claude::clear_out(|how| {
        match how {
            Ok(true) => toast::show("Claude has read everything in Needs You", None, 6.0),
            Ok(false) => {}
            Err(why) => toast::warn(&format!("Claude could not go on. {why}")),
        }
        crate::relist();
        want();
        stead::renew();
    });
    stead::glide();
}

fn stop_sort() {
    claude::stop_clearing();
}

/// Another minute has begun, and there is less time before the next meeting.
pub fn tick() {
    thread_local! { static LAST: std::cell::Cell<u32> = const { std::cell::Cell::new(0) } }
    let now = when::now() / 60;
    let is_composing = STATE.with_borrow(|state| state.writes.as_ref().is_some_and(|writes| writes.1.hasMarkedText()));
    if stead::is(What::Needs) && !is_composing && LAST.replace(now) != now {
        stead::renew();
    }
}

/// Shows what can leave the Inbox, or the way back.
pub fn look_through(on: bool) {
    take_down();
    STATE.with_borrow_mut(|state| state.looks = on);
    stead::arrive();
}

fn unfold(rest: Rest) {
    STATE.with_borrow_mut(|state| if !state.unfolded.remove(&rest) { state.unfolded.insert(rest); });
    stead::glide();
}

/// This one stays in the Inbox, or goes after all.
fn tick_one(mail: u32) {
    STATE.with_borrow_mut(|state| if !state.kept.remove(&mail) { state.kept.insert(mail); });
    stead::glide();
}

/// All of this batch go. If all of them do already, all of them stay.
fn tick_all(rest: Rest) {
    STATE.with_borrow_mut(|state| {
        let mails: Vec<u32> = state.rests.iter().filter(|one| one.0 == rest).map(|one| one.1.mail).collect();
        let goes = !mails.iter().all(|mail| !state.kept.contains(mail));
        for mail in mails {
            if goes { state.kept.remove(&mail); } else { state.kept.insert(mail); }
        }
    });
    stead::glide();
}

/// What is ticked leaves the Inbox.
fn archive() {
    let mails: Vec<u32> = STATE.with_borrow(|state| state.rests.iter().filter(|one| !state.kept.contains(&one.1.mail)).map(|one| one.1.mail).collect());
    if mails.is_empty() {
        return;
    }
    let back = deed::back();
    with_mails(|all| all.act(&mails, Action::Archive));
    toast::show(&format!("Archived {}", page::plural(mails.len(), "conversation", "conversations")), Some(back), 12.0);
    STATE.with_borrow_mut(|state| {
        let gone: HashSet<u32> = mails.into_iter().collect();
        state.rests.retain(|one| !gone.contains(&one.1.mail));
        // What is left the person wants to keep, so there is nothing more to look through.
        state.looks = false;
    });
    stead::arrive();
}

/// The picture of a batch.
fn look(rest: Rest) -> (Pick, u32) {
    match rest {
        Rest::Settled => (|i| &i.spark, 0x7b_61_f5),
        Rest::Calendar => (|i| &i.today, 0xe0_57_4f),
        Rest::Notice => (|i| &i.notifications, 0x3f_7f_e8),
        Rest::Copy => (|i| &i.people, 0x1f_9a_a8),
        Rest::Thanks => (|i| &i.check, 0x2e_a0_66),
        Rest::News => (|i| &i.email, 0xe8_8a_1c),
        Rest::Stranger => (|i| &i.person, 0x7a_80_8c),
    }
}

/// "Laura, Tom and 82 more".
fn whose(rows: &[Row]) -> String {
    let mut names: Vec<String> = vec![];
    with_mails(|mails| for name in rows.iter().take(12).filter_map(|row| mails.told(*row)).map(|one| one.name) {
        if names.len() < 3 && !names.contains(&name) {
            names.push(name);
        }
    });
    let rest = rows.len().saturating_sub(names.len());
    if rest == 0 { names.join(", ") } else { format!("{} and {} more", names.join(", "), count(rest)) }
}

fn batches() -> Vec<Batch> {
    let looks = is_looking();
    STATE.with_borrow(|state| Rest::ALL.into_iter().filter_map(|(rest, title, why)| {
        let rows: Vec<Row> = state.rests.iter().filter(|one| one.0 == rest).map(|one| one.1).collect();
        if rows.is_empty() {
            return None;
        }
        let (is_open, mut told) = (state.unfolded.contains(&rest), vec![]);
        if is_open && looks {
            with_mails(|mails| told.extend(rows.iter().take(LINES).filter_map(|row| mails.told(*row)).map(|one| { let goes = !state.kept.contains(&one.mail); (one, goes) })));
        }
        let goes = rows.iter().filter(|row| !state.kept.contains(&row.mail)).count();
        // At the foot of the page nobody reads whose they are.
        Some(Batch { rest, title, who: if looks { format!("{why} {}", whose(&rows)) } else { String::new() }, look: look(rest), rows: told, count: rows.len(), goes, is_open })
    }).collect())
}
