//! The calendars in this app: the thread that speaks with Google, what it has told, and a word before each meeting.
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use agenda::book::Book;
use agenda::line::{Line, SCOPES};
use agenda::series::{self, Back, Deed, Reach};
use agenda::staff::{self, Staff, Why};
use agenda::work::{Ask, Tell, Work};
use agenda::{Answer, Event, Repeat, Wish};
use dispatch2::DispatchQueue;
use engine::invite::Said;
use engine::people::People;
use engine::when;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSString, NSURL};

use crate::{net, settings, toast, with_mails};

thread_local! {
    static BOOK: RefCell<Arc<Book>> = RefCell::default();
    static STAFF: RefCell<Arc<Staff>> = RefCell::default();
    static ASK: OnceCell<Sender<Ask>> = const { OnceCell::new() };
    static BUSY: Cell<bool> = const { Cell::new(false) };
    /// The person has just connected this account, and wants to see its calendar.
    static COMING: RefCell<Option<String>> = const { RefCell::new(None) };
    /// The person has just allowed the directory of their company, and wants to see who is in it.
    static WANTED: Cell<bool> = const { Cell::new(false) };
    /// What Google has said last, while the window is ahead of it with something that the person has just moved.
    static BEFORE: RefCell<Option<Arc<Book>>> = const { RefCell::new(None) };
    /// What the person has changed, the last one at the end, and how each is taken back.
    static STEPS: RefCell<Vec<Undo>> = const { RefCell::new(vec![]) };
    static ORDER: Cell<u64> = const { Cell::new(0) };
    /// What Google has not answered yet.
    static FLIGHTS: RefCell<VecDeque<Flight>> = const { RefCell::new(VecDeque::new()) };
    /// Meetings that the person has heard of already.
    static REMINDED: RefCell<HashSet<(String, u32)>> = RefCell::default();
}

/// So many changes can be taken back, one after the other.
const STEPS_KEPT: usize = 50;

/// A change on its way to Google.
#[derive(Default)]
struct Flight {
    operation: String,
    order: u64,
    pending_undo: bool,
    /// The event and its new time, which the window shows already.
    moves: Option<(Box<Event>, u32, u32)>,
    /// The same for more than one of a series.
    wave: Option<Box<Wish>>,
    /// It can be taken back with one press, or it takes back another one.
    is_step: bool,
    is_back: bool,
}

struct Undo {
    order: u64,
    how: How,
}

enum How {
    /// One event has moved, or it is a new one where there was none before.
    One { before: Option<Box<Event>>, saved: Box<Event> },
    /// Google can put this back.
    Back(Box<Back>),
}

/// How long before a meeting the person can hear of it, in minutes.
pub const REMINDERS: [(u16, &str); 6] = [(0, "Not at all"), (1, "1 minute before"), (5, "5 minutes before"), (10, "10 minutes before"), (15, "15 minutes before"), (30, "30 minutes before")];

pub fn book() -> Arc<Book> {
    BOOK.with_borrow(Arc::clone)
}

/// Trial only: these are the calendars and the colleagues, and nothing asks Google.
pub fn pretend(book: Book, staff: Staff) {
    BOOK.set(Arc::new(book));
    STAFF.set(Arc::new(staff));
    crate::week::renew();
    crate::brief::renew();
}

/// Who works at the companies of the person, as far as they have asked for it.
pub fn staff() -> Arc<Staff> {
    STAFF.with_borrow(Arc::clone)
}

/// Everybody whom a name can mean: those from the mail of the person, and their colleagues from the directory.
pub fn people() -> People {
    let mut mail = People::default();
    with_mails(|mails| mail = mails.people());
    staff().with(&mail)
}

/// The same event with the names of those whom Google gives by their address only, as the directory of the company or the mail of the person has them. It is only for the eye.
pub fn named(event: &Event) -> Event {
    let (mut event, staff) = (event.clone(), staff());
    with_mails(|mails| for guest in event.guests.iter_mut().filter(|guest| guest.name.is_empty()) {
        guest.name = staff.name(&guest.address).map(String::from).or_else(|| mails.called(&guest.address)).unwrap_or_default();
    });
    if let Some(host) = event.guests.iter().find(|guest| guest.address == event.host && !guest.name.is_empty()) {
        event.host.clone_from(&host.name);
    }
    event
}

pub fn is_busy() -> bool {
    BUSY.get()
}

pub fn is_connected(account: &str) -> bool {
    book().calendars.iter().any(|one| one.account.eq_ignore_ascii_case(account))
}

/// The accounts of the person at Google, whose calendars could be here.
pub fn accounts() -> Vec<String> {
    let mut all = vec![];
    with_mails(|mails| all.extend(mails.accounts.borrow().iter().map(|own| own.address.clone())));
    all.retain(|address| {
        let mut service = String::new();
        with_mails(|mails| service = mails.service(address));
        service == "Gmail"
    });
    all
}

/// Random letters, which nobody can guess.
pub fn random<const N: usize>() -> Option<[u8; N]> {
    let mut random = [0; N];
    // SAFETY: the system fills as many bytes as it is told.
    (unsafe { libc::getentropy(random.as_mut_ptr().cast(), N) } == 0).then_some(random)
}

/// The name of the time zone of this Mac, such as Australia/Melbourne.
pub fn zone() -> String {
    // SAFETY: the methods and their types are those of Apple's headers.
    unsafe {
        let zone: Retained<AnyObject> = msg_send![objc2::class!(NSTimeZone), localTimeZone];
        let name: Retained<NSString> = msg_send![&zone, name];
        name.to_string()
    }
}

/// The thread for all of this. It begins with what this Mac knows already, and only when the person has a calendar here or wants one.
fn begin(wants: bool) -> Option<Sender<Ask>> {
    if let Some(ask) = ASK.with(|ask| ask.get().cloned()) {
        return Some(ask);
    }
    let keys = net::calendars()?;
    if keys.is_empty() && !wants {
        return None;
    }
    let mut found = None;
    with_mails(|mails| found = mails.google().map(|google| (google, mails.dir().to_path_buf())));
    let (google, dir) = found?;
    let (ask, asks) = channel();
    let zone = zone();
    std::thread::Builder::new().name("calendar".into()).spawn(move || {
        engine::haste(engine::Haste::Later);
        let tell = |tell: Tell| DispatchQueue::main().exec_async(move || heard(tell));
        Work { line: Line::new(google, zone, keys, net::sender()), book: Book::open(&dir), staff: Staff::open(&dir), dir, tell, own: Default::default() }.run(&asks);
    }).ok()?;
    ASK.with(|own| own.set(ask.clone()).ok());
    Some(ask)
}

/// From now on the calendars are here, and the person hears of what is next. The Keychain may still be locked at first.
pub fn start() {
    if begin(false).is_none() && net::calendars().is_none() {
        crate::later(20_000, start);
    }
    thread_local! { static TICKS: Cell<bool> = const { Cell::new(false) } }
    if !TICKS.replace(true) {
        tick();
    }
}

pub fn ask(ask: Ask) {
    if let Some(line) = ASK.with(|own| own.get().cloned()) {
        _ = line.send(ask);
    }
}

pub fn end() {
    ask(Ask::End);
}

/// Opens Google's page in the browser, once for each account, and waits for what it brings back. Without a word from there nothing happens.
pub fn connect(address: &str) {
    // Who has allowed the directory before keeps it.
    let everyone = staff().of(address).is_some_and(|list| list.why != Why::Closed);
    go(address, everyone, None);
}

/// The same with the directory of this company, after which the person sees everybody who works there.
pub fn everyone(address: &str, firm: &str) {
    go(address, true, Some(firm));
}

fn go(address: &str, everyone: bool, firm: Option<&str>) {
    let trouble = |why: &str| crate::say("Your calendar is not connected yet", why, None);
    let mut google = None;
    let mut missing = String::new();
    with_mails(|mails| match mails.google() {
        Some(found) => google = Some(found),
        None => missing = mails.no_google(),
    });
    let Some(google) = google else { return trouble(&missing) };
    let Some(ask) = begin(true) else { return trouble("macOS has not unlocked the Keychain of this Mac yet. Unlock it and try again.") };
    let scopes: Vec<&str> = SCOPES.into_iter().chain(everyone.then_some(staff::SCOPE)).collect();
    let door = random::<48>().ok_or("macOS could not make a safe key for this. Try again.".to_string()).and_then(|random| google.door_to(address, &scopes, &random, net::sha256).map_err(|trouble| trouble.to_string()));
    let door = match door {
        Ok(door) => door,
        Err(why) => return trouble(&why),
    };
    let opened = NSURL::URLWithString(&NSString::from_str(&format!("{}&hl=en", door.page))).is_some_and(|page| NSWorkspace::sharedWorkspace().openURL(&page));
    if !opened {
        return trouble("Your browser did not open. Choose a default browser in System Settings and try again.");
    }
    let what = firm.map_or("your calendars".into(), |firm| format!("who works at {firm}"));
    toast::show(&format!("Google asks you in your browser whether Mailwoot may see {what}"), None, 8.0);
    let (address, wants) = (address.to_string(), firm.is_some());
    std::thread::spawn(move || {
        match door.wait() {
            Ok(Ok(code)) => {
                DispatchQueue::main().exec_async(move || {
                    COMING.set(Some(address));
                    WANTED.set(wants);
                });
                _ = ask.send(Ask::Enter { code, everyone: wants });
            }
            Ok(Err(_)) => DispatchQueue::main().exec_async(move || toast::warn(if wants { "Everything stays as it was, because Google's page was closed or answered with no." } else {
                "Your calendar was not connected, because Google's page was closed or answered with no."
            })),
            Err(_) => return,
        }
        crate::forward();
    });
}

pub fn disconnect(address: &str) {
    // The photos of the colleagues came with their directory, so they go with it.
    staff().of(address).into_iter().flat_map(|list| &list.mates).filter(|mate| !mate.photo.is_empty()).for_each(|mate| crate::faces::forget(&mate.address));
    ask(Ask::Forget(address.into()));
}

fn heard(tell: Tell) {
    match tell {
        Tell::Book(book) => {
            BOOK.set(ahead(&book));
            BEFORE.set(FLIGHTS.with_borrow(|all| (!all.is_empty()).then_some(book)));
            crate::week::renew();
            crate::mates::renew();
            crate::plan::refreshed();
            crate::with_window(|w| w.places.setNeedsDisplay(true));
            crate::prefs::updated();
            if COMING.with_borrow(|coming| coming.as_ref().is_some_and(|address| is_connected(address))) {
                COMING.set(None);
                crate::bring();
                crate::week::open();
            }
        }
        Tell::Staff(staff, who) => {
            STAFF.set(staff);
            crate::mates::arrived();
            if who.is_some() && WANTED.take() {
                // The window comes back from behind the browser first.
                crate::later(300, crate::mates::open);
            }
        }
        Tell::Busy(on) => {
            BUSY.set(on);
            crate::week::renew();
        }
        Tell::Held(offer, events) => crate::holds::held(offer, &events),
        Tell::Done(words) => toast::show(&words, None, 5.0),
        Tell::Saved { operation, event, words } => {
            let Some(flight) = landed(&operation) else { return };
            if flight.is_back {
                return toast::show(&format!("Moved back to {}", when::in_mail(event.start, when::now())), None, 4.0);
            }
            let (order, button, waiting) = (flight.order, flight.is_step, flight.pending_undo);
            let reversible = record(flight, event);
            if waiting && reversible {
                undo_step(order);
            } else if button && reversible {
                toast::show(&words, Some(("Undo", Box::new(move || undo_step(order)))), 10.0);
            } else {
                toast::show(&words, None, 5.0);
            }
        }
        Tell::Turned { operation, back, words } => {
            let flight = landed(&operation);
            let Some(back) = back else { return toast::show(&words, None, 5.0) };
            let (order, waiting, is_quiet) = (flight.as_ref().map_or_else(next, |flight| flight.order), flight.is_some_and(|flight| flight.pending_undo), back.guests == 0);
            step(Undo { order, how: How::Back(back) });
            if waiting {
                undo_step(order);
            } else if is_quiet {
                toast::show(&words, Some(("Undo", Box::new(move || undo_step(order)))), 10.0);
            } else {
                // To take it back is another email to the guests, so that is no single press. Cmd+Z asks first.
                toast::show(&words, None, 5.0);
            }
        }
        Tell::Key(account, key) => if !net::keep_calendar(&account, &key) && !key.is_empty() {
            toast::warn("macOS did not keep the sign-in of your calendar. After the next start it has to be connected again.");
        },
        Tell::Trouble(why, true) => {
            COMING.set(None);
            WANTED.set(false);
            crate::say("Google Calendar", &why, None);
        }
        Tell::Trouble(why, false) => crate::measure::log(&format!("calendar: {why}")),
        Tell::Unsaved { operation, wish, why } => {
            landed(&operation);
            crate::plan::open_again(*wish);
            crate::ask("Check this calendar event", &why, &[], |_| {});
        }
    }
}

/// A name for something new that Google knows it by when the same is asked twice.
pub fn name() -> Option<String> {
    Some(random::<16>()?.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Only the receipt for this save can settle its optimistic move or create an Undo step.
fn landed(operation: &str) -> Option<Flight> {
    let flight = FLIGHTS.with_borrow_mut(|all| {
        let at = all.iter().position(|one| one.operation == operation)?;
        all.remove(at)
    })?;
    if let Some(before) = BEFORE.take() {
        BOOK.set(ahead(&before));
        BEFORE.set(FLIGHTS.with_borrow(|all| (!all.is_empty()).then_some(before)));
        crate::week::renew();
    }
    Some(flight)
}

/// What Google has said last, with everything that is still on its way there.
fn ahead(book: &Arc<Book>) -> Arc<Book> {
    let mut ahead = (**book).clone();
    FLIGHTS.with_borrow(|all| for one in all {
        if let Some((event, start, end)) = &one.moves {
            ahead.events.iter_mut().filter(|one| is_same(one, event)).for_each(|one| (one.start, one.end) = (*start, *end));
        }
        if let Some(wish) = &one.wave {
            series::carried(&mut ahead.events, wish);
        }
    });
    Arc::new(ahead)
}

fn next() -> u64 {
    ORDER.set(ORDER.get() + 1);
    ORDER.get()
}

/// Saves what the person has planned. Whoever is invited hears of it from Google.
pub fn save(wish: Wish) {
    if wish.reach == Reach::One { send(wish, Flight::default()) } else { save_many(wish) }
}

/// Shows all of a series that are meant at their new time at once, while Google hears of it.
fn save_many(wish: Wish) {
    let now = book();
    BEFORE.with_borrow_mut(|before| _ = before.get_or_insert_with(|| now.clone()));
    let mut ahead = (*now).clone();
    series::carried(&mut ahead.events, &wish);
    BOOK.set(Arc::new(ahead));
    crate::week::renew();
    send(wish.clone(), Flight { wave: Some(Box::new(wish)), ..Flight::default() });
}

/// "Repeats every week on Tuesday", or only that it does.
pub fn often(event: &Event) -> String {
    let words = book().rule(event).map(|rule| series::words(&rule.lines, event.due())).unwrap_or_default();
    if words.is_empty() { "Repeats".into() } else { format!("Repeats {words}") }
}

/// How often the series of this event comes back: what the card calls it, or nothing where that is none of its choices.
pub fn repeats(event: &Event) -> Option<Repeat> {
    book().rule(event).and_then(|rule| Repeat::of(&rule.lines))
}

/// Asks which of a series the person means, and says who hears of it. Nothing has gone out before.
pub fn which(event: &Event, deed: &Deed, then: impl Fn(Reach) + 'static) {
    let book = book();
    let others: Vec<&Event> = book.events.iter().filter(|one| one.is_of(event)).collect();
    let asked = series::question(event, book.rule(event), &others, deed, when::now());
    let (buttons, reaches): (Vec<String>, Vec<Reach>) = asked.answers.iter().map(|(words, reach)| ((*words).to_string(), *reach)).unzip();
    crate::ask(&asked.title, &asked.about, &buttons, move |n| if let Some(reach) = reaches.get(n) { then(*reach) });
}

/// Takes it out of the calendar, or more of its series. Its guests hear that it does not take place.
pub fn remove(event: &Event, reach: Reach) {
    match name() {
        Some(operation) => ask(Ask::Remove { event: Box::new(event.clone()), reach, operation }),
        None => toast::warn("macOS could not generate a name for this. Nothing was sent."),
    }
}

fn send(mut wish: Wish, mut flight: Flight) {
    let operation = name();
    if wish.meets && wish.meet_id.is_empty() { wish.meet_id = name().unwrap_or_default(); }
    let Some(operation) = operation.filter(|_| !wish.meets || !wish.meet_id.is_empty()) else {
        if let Some(before) = BEFORE.with_borrow(Clone::clone) {
            BOOK.set(ahead(&before));
            crate::week::renew();
        }
        crate::plan::open_again(wish);
        return toast::warn("macOS could not generate an event ID. Nothing was sent.");
    };
    flight.operation.clone_from(&operation);
    flight.order = next();
    if flight.is_step || flight.moves.is_some() || flight.wave.is_some() { toast::pass(); }
    FLIGHTS.with_borrow_mut(|all| all.push_back(flight));
    let request = Ask::Save { wish: Box::new(wish), random: operation.clone() };
    let failed = match ASK.with(|own| own.get().cloned()) {
        Some(line) => line.send(request).err().map(|error| error.0),
        None => Some(request),
    };
    if let Some(Ask::Save { wish, .. }) = failed {
        heard(Tell::Unsaved { operation, wish, why: "Calendar is unavailable. Nothing was sent.".into() });
    }
}

/// Takes events without guests out of the calendar at once, and says this when Google has done so too.
pub fn free(events: Vec<Event>, words: Option<String>) {
    // Occupied until the calendar worker confirms deletion.
    ask(Ask::Free { events, words });
}

/// Puts something without guests into the calendar, which one press takes out again.
pub fn note(wish: Wish) {
    send(wish, Flight { is_step: true, ..Flight::default() });
}

fn record(flight: Flight, saved: Box<Event>) -> bool {
    if flight.is_back || saved.id.is_empty() || saved.etag.is_empty() { return false; }
    let before = flight.moves.map(|(old, _, _)| old);
    if let Some(old) = &before {
        if !is_same(old, &saved) { return false; }
    } else if !flight.is_step || !saved.is_mine || saved.others().next().is_some() {
        return false;
    }
    step(Undo { order: flight.order, how: How::One { before, saved } });
    true
}

fn step(one: Undo) {
    STEPS.with_borrow_mut(|steps| {
        let at = steps.partition_point(|step| step.order < one.order);
        steps.insert(at, one);
        let more = steps.len().saturating_sub(STEPS_KEPT);
        steps.drain(..more);
    });
}

/// Why the person cannot move this event, in words for them.
pub fn is_fixed(event: &Event) -> Option<String> {
    let book = book();
    match book.calendars.iter().find(|one| one.is(event)) {
        Some(one) if !one.may_write => Some(format!("You can look at the calendar {}, and not change it.", one.name)),
        _ if event.may_change => None,
        _ if event.is_mine || event.host.is_empty() => Some("Google does not let this event be moved.".into()),
        _ => Some(format!("Only {} can move this event. Right click it to write to the guests.", named(event).host)),
    }
}

/// Gives an event another time. Its guests hear of that from Google, so with some the person is asked before.
pub fn shift(event: &Event, start: u32, end: u32) {
    if (start, end) == (event.start, event.end) || end <= start {
        return;
    }
    let guests = event.others().filter(|guest| !guest.is_room).count();
    let (event, wish) = (event.clone(), Wish { start, end, ..Wish::of(event) });
    let to = crate::card::time(&Event { start, end, ..event.clone() });
    if !event.series.is_empty() {
        let (own, moved) = (event.clone(), wish.clone());
        return which(&event, &Deed::Move(&wish, to), move |reach| match reach {
            Reach::One => go_ahead(own.clone(), moved.clone(), false),
            reach => save_many(Wish { reach, ..moved.clone() }),
        });
    }
    if guests == 0 {
        return go_ahead(event, wish, false);
    }
    let who = if guests == 1 { "Its guest gets".to_string() } else { format!("Its {guests} guests get") };
    let about = format!("{who} an email with the new time.");
    let word = if guests == 1 { "Move and Tell Them" } else { "Move and Tell Everyone" };
    crate::ask(&format!("Move \u{201c}{}\u{201d} to {to}?", event.title), &about, &[word.into()], move |_| go_ahead(event.clone(), wish.clone(), false));
}

/// Shows the event at its new time at once, while Google hears of it. `is_back` says that this takes back a change, which is none of its own then.
fn go_ahead(old: Event, wish: Wish, is_back: bool) {
    let now = book();
    BEFORE.with_borrow_mut(|before| _ = before.get_or_insert_with(|| now.clone()));
    let mut ahead = (*now).clone();
    ahead.events.iter_mut().filter(|one| is_same(one, &old)).for_each(|one| (one.start, one.end) = (wish.start, wish.end));
    BOOK.set(Arc::new(ahead));
    crate::week::renew();
    // To take back what others have been told is another mail to them, so there is no button that does it with one press.
    let is_alone = old.others().all(|guest| guest.is_room);
    let flight = Flight { moves: Some((Box::new(old), wish.start, wish.end)), is_step: is_alone && !is_back, is_back, ..Flight::default() };
    send(wish, flight);
}

fn is_same(one: &Event, other: &Event) -> bool {
    (&one.account, &one.calendar, &one.id) == (&other.account, &other.calendar, &other.id)
}

/// Takes back the last thing that the person has changed in the calendar, and with the next press the one before that. False when there is nothing left.
pub fn undo() -> bool {
    let last = STEPS.with_borrow(|steps| steps.last().map_or(0, |one| one.order));
    let waits = FLIGHTS.with_borrow_mut(|all| {
        let Some(flight) = all.iter_mut().rev().find(|one| one.order > last && !one.is_back && (one.is_step || one.moves.is_some() || one.wave.is_some())) else { return false };
        flight.pending_undo = true;
        true
    });
    if waits { return true; }
    if last == 0 { return false; }
    undo_step(last);
    true
}

fn undo_step(order: u64) {
    let Some(last) = STEPS.with_borrow_mut(|steps| {
        let at = steps.iter().position(|one| one.order == order)?;
        Some(steps.remove(at))
    }) else { return };
    let (before, saved) = match &last.how {
        How::One { before, saved } => (before, saved),
        How::Back(back) => return put_back(back.clone(), last),
    };
    if !book().events.iter().any(|one| one == saved.as_ref()) {
        return toast::warn("This event changed or was removed. Undo left your calendar alone.");
    }
    let Some(old) = before.as_ref() else {
        return ask(Ask::UndoCreate(saved.clone()));
    };
    let now = *saved.clone();
    let (start, wish) = (old.start, Wish { start: old.start, end: old.end, ..Wish::of(&now) });
    let guests = now.others().filter(|guest| !guest.is_room).count();
    if guests == 0 {
        go_ahead(now, wish, true);
        crate::week::look_at(start);
        return;
    }
    let about = format!("{} an email with the old time.", if guests == 1 { "Its guest gets".to_string() } else { format!("Its {guests} guests get") });
    let title = format!("Move \u{201c}{}\u{201d} back to {}?", now.title, crate::card::time(old));
    step(last);
    crate::ask(&title, &about, &["Move Back and Tell Them".into()], move |_| {
        if STEPS.with_borrow_mut(|steps| steps.iter().position(|one| one.order == order).map(|at| steps.remove(at))).is_none() { return; }
        if !book().events.contains(&now) { return toast::warn("This event changed. It was left alone."); }
        go_ahead(now.clone(), wish.clone(), true);
        crate::week::look_at(start);
    });
}

/// A series gets back what it was, or what was deleted is here again. With guests the person is asked before, because they get another email.
fn put_back(back: Box<Back>, last: Undo) {
    let go = |back: Box<Back>| if let Some(operation) = name() { ask(Ask::Back { back, operation }) };
    if back.guests == 0 {
        return go(back);
    }
    let (order, who) = (last.order, if back.guests == 1 { "Its guest gets".to_string() } else { format!("Its {} guests get", back.guests) });
    step(last);
    crate::ask(&format!("Put \u{201c}{}\u{201d} back as it was?", back.title), &format!("{who} another email."), &["Put Back and Tell Them".into()], move |_| {
        if STEPS.with_borrow_mut(|steps| steps.iter().position(|one| one.order == order).map(|at| steps.remove(at))).is_some() { go(back.clone()); }
    });
}

/// Finds out when these are busy, and says so on this thread.
pub fn others(account: &str, ids: Vec<String>, from: u32, till: u32, then: impl FnOnce(Vec<(String, Option<Vec<(u32, u32)>>)>) + Send + 'static) {
    let Some(line) = ASK.with(|own| own.get().cloned()) else { return };
    let (tell, told) = channel();
    if line.send(Ask::Busy { account: account.into(), ids, from, till, tell }).is_ok() {
        std::thread::spawn(move || if let Ok(busy) = told.recv_timeout(Duration::from_secs(60)) {
            DispatchQueue::main().exec_async(move || then(busy));
        });
    }
}

/// The person has answered the mail that invites to this, so their calendar should know.
pub fn mailed(account: &str, uid: &str, said: Said) {
    if is_connected(account) {
        let said = match said { Said::Yes => Answer::Yes, Said::Maybe => Answer::Maybe, Said::No => Answer::No, Said::Nothing => Answer::Open };
        ask(Ask::Mailed { account: account.into(), uid: uid.into(), said });
    }
}

/// How many meetings of the next weeks wait for an answer of the person.
pub fn unanswered() -> u32 {
    let (book, now) = (book(), when::now());
    let mut seen = HashSet::new();
    let open = |one: &&(&Event, &agenda::Calendar)| one.0.said == Answer::Open && one.1.may_write && one.0.end > now;
    book.seen(now, now + 42 * 86_400).iter().filter(open).filter(|(one, _)| seen.insert(if one.series.is_empty() { one.id.clone() } else { one.series.clone() })).count() as u32
}

/// Looks each half minute whether something begins soon.
fn tick() {
    let minutes = settings::with(|settings| settings.event_reminder);
    if minutes > 0 {
        let (book, now) = (book(), when::now());
        for one in book.next(now, now + u32::from(minutes) * 60 + 30) {
            if REMINDED.with_borrow_mut(|told| told.insert((one.id.clone(), one.start))) {
                let left = (one.start - now).div_ceil(60);
                let time = if left <= 1 { "Now".into() } else { format!("In {left} minutes, at {}", when::at(one.start)) };
                crate::notify::meeting(&one.title, &time, if one.place.is_empty() && !one.call.is_empty() { "With a video call" } else { &one.place });
            }
        }
    }
    crate::week::tick();
    crate::needs::tick();
    crate::brief::tick();
    crate::meeting::tick();
    crate::tray::tick();
    crate::holds::look();
    crate::chase::look();
    crate::later(30_000, tick);
}

/// Goes to the video call of an event, in the browser or in the app that belongs to it.
pub fn join(event: &Event) {
    crate::recorder::goes(event);
    if let Some(url) = NSURL::URLWithString(&NSString::from_str(&event.call)).filter(|_| event.call.starts_with("https://")) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}

/// When the person is busy by their Google calendars, together with these others, and who of them shows nothing. Asked on another thread than the one of the window.
pub fn busy(from: u32, till: u32, guests: &[String]) -> Option<agenda::work::Availability> {
    let (tell, told) = channel();
    let guests = guests.to_vec();
    DispatchQueue::main().exec_async(move || ask(Ask::Availability { guests, from, till, tell }));
    told.recv_timeout(Duration::from_secs(60)).ok().flatten()
}

#[cfg(test)]
pub fn review_queue(book: Book) -> std::sync::mpsc::Receiver<Ask> {
    let (tx, rx) = channel();
    ASK.with(|slot| assert!(slot.set(tx).is_ok()));
    BOOK.set(Arc::new(book));
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    fn created() -> Event {
        Event { id: "just-created".into(), account: "first@example.org".into(), calendar: "main".into(),
            title: "Focus".into(), start: 1_800_000_000, end: 1_800_001_800, etag: "v1".into(), is_mine: true, ..Event::default() }
    }

    fn submit(event: &Event, queue: &std::sync::mpsc::Receiver<Ask>) -> String {
        note(Wish { old: None, ..Wish::of(event) });
        let Ask::Save { random, .. } = queue.try_recv().unwrap() else { panic!() };
        random
    }

    fn receipt(operation: String, event: Event) {
        let mut book = (*book()).clone();
        book.put(event.clone());
        BOOK.set(Arc::new(book));
        heard(Tell::Saved { operation, event: Box::new(event), words: "Added".into() });
    }

    fn take_undo(other: bool, pending: bool) {
        let event = created();
        let mut before = Book::default();
        before.put(Event { id: "already-there".into(), account: if other { "second@example.org".into() } else { event.account.clone() }, ..event.clone() });
        let queue = review_queue(before);
        let id = submit(&event, &queue);
        if pending {
            assert!(undo());
            assert!(queue.try_recv().is_err());
        }
        receipt(id, event.clone());
        if !pending { assert!(undo()); }
        assert!(matches!(queue.try_recv(), Ok(Ask::UndoCreate(saved)) if *saved == event));
        assert!(!undo());
    }

    #[test] fn review_undo_same_calendar() { take_undo(false, false); }
    #[test] fn review_undo_other_account() { take_undo(true, false); }
    #[test] fn review_undo_pending_create() { take_undo(false, true); }

    #[test]
    fn review_undo_does_not_remove_an_event_with_new_guests() {
        let queue = review_queue(Book::default());
        let event = created();
        receipt(submit(&event, &queue), event.clone());
        let mut edited = (*book()).clone();
        edited.events[0].guests.push(agenda::Guest { address: "new@example.org".into(), ..Default::default() });
        BOOK.set(Arc::new(edited));
        assert!(undo());
        assert!(queue.try_recv().is_err());
    }

    #[test]
    fn unrelated_completion_and_failed_saves_do_not_take_another_receipt() {
        let queue = review_queue(Book::default());
        let event = created();
        let first = submit(&event, &queue);
        let second = submit(&event, &queue);
        heard(Tell::Done("Unrelated".into()));
        assert!(landed("unrelated").is_none());
        assert!(landed(&second).is_some());
        receipt(first, event.clone());
        assert!(undo());
        assert!(matches!(queue.try_recv(), Ok(Ask::UndoCreate(saved)) if *saved == event));
        assert!(!undo());
    }
}
