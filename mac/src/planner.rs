//! The calendars in this app: the thread that speaks with Google, what it has told, and a word before each meeting.
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashSet, VecDeque};
use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use agenda::book::Book;
use agenda::line::{Line, SCOPES};
use agenda::staff::{self, Staff, Why};
use agenda::work::{Ask, Tell, Work};
use agenda::{Answer, Event, Wish};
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
    /// The event and its new time, which the window shows already.
    moves: Option<(Box<Event>, u32, u32)>,
    /// It can be taken back with one press, or it takes back another one.
    is_step: bool,
    is_back: bool,
}

enum Undo {
    /// It stood here before.
    Move(Box<Event>),
    /// It was not there: its title, and when it begins.
    New(String, u32),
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
fn random<const N: usize>() -> Option<[u8; N]> {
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
        Work { line: Line::new(google, zone, keys, net::sender()), book: Book::open(&dir), staff: Staff::open(&dir), dir, tell, own: HashSet::new() }.run(&asks);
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
        Tell::Done(words) => match landed() {
            Flight { is_step: true, .. } => toast::show(&words, Some(("Undo", Box::new(|| _ = undo()))), 10.0),
            Flight { is_back: true, moves, .. } => toast::show(&moves.map_or(words, |(_, start, _)| format!("Moved back to {}", when::in_mail(start, when::now()))), None, 4.0),
            _ => toast::show(&words, None, 5.0),
        },
        Tell::Key(account, key) => if !net::keep_calendar(&account, &key) && !key.is_empty() {
            toast::warn("macOS did not keep the sign-in of your calendar. After the next start it has to be connected again.");
        },
        Tell::Trouble(why, true) => {
            landed();
            COMING.set(None);
            WANTED.set(false);
            crate::say("Google Calendar", &why, None);
        }
        Tell::Trouble(why, false) => crate::measure::log(&format!("calendar: {why}")),
        Tell::Unsaved(wish, why) => {
            if landed().is_step {
                STEPS.with_borrow_mut(|steps| _ = steps.pop());
            }
            if let Some(before) = BEFORE.with_borrow(Clone::clone) {
                BOOK.set(ahead(&before));
                BEFORE.set(FLIGHTS.with_borrow(|all| (!all.is_empty()).then_some(before)));
                crate::week::renew();
            }
            crate::plan::open_again(*wish);
            crate::ask("The event was not saved", &why, &[], |_| {});
        }
    }
}

/// A name for something new that Google knows it by when the same is asked twice.
pub fn name() -> String {
    random::<16>().unwrap_or([7; 16]).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The first of the changes on their way has come to its end.
fn landed() -> Flight {
    let first = FLIGHTS.with_borrow_mut(VecDeque::pop_front).unwrap_or_default();
    if FLIGHTS.with_borrow(VecDeque::is_empty) {
        BEFORE.set(None);
    }
    first
}

/// What Google has said last, with everything that is still on its way there.
fn ahead(book: &Arc<Book>) -> Arc<Book> {
    let mut ahead = (**book).clone();
    FLIGHTS.with_borrow(|all| for (event, start, end) in all.iter().filter_map(|one| one.moves.as_ref()) {
        ahead.events.iter_mut().filter(|one| is_same(one, event)).for_each(|one| (one.start, one.end) = (*start, *end));
    });
    Arc::new(ahead)
}

/// Saves what the person has planned. Whoever is invited hears of it from Google.
pub fn save(wish: Wish) {
    send(wish, Flight::default());
}

fn send(wish: Wish, flight: Flight) {
    FLIGHTS.with_borrow_mut(|all| all.push_back(flight));
    ask(Ask::Save { wish: Box::new(wish), random: name() });
}

/// Takes events without guests out of the calendar at once, and says this when Google has done so too.
pub fn free(events: Vec<Event>, words: Option<String>) {
    let mut ahead = (*book()).clone();
    ahead.events.retain(|one| !events.iter().any(|gone| is_same(one, gone)));
    BOOK.set(Arc::new(ahead));
    crate::week::renew();
    ask(Ask::Free { events, words });
}

/// Puts something without guests into the calendar, which one press takes out again.
pub fn note(wish: Wish) {
    step(Undo::New(wish.title.clone(), wish.start));
    send(wish, Flight { is_step: true, ..Flight::default() });
}

fn step(one: Undo) {
    // The key for Undo means this from now on, and not what a word at the foot of the window still tells about.
    toast::pass();
    STEPS.with_borrow_mut(|steps| {
        steps.push(one);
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
    if guests == 0 {
        return go_ahead(event, wish, false);
    }
    let to = crate::card::time(&Event { start, end, ..event.clone() });
    let who = if guests == 1 { "Its guest gets".to_string() } else { format!("Its {guests} guests get") };
    let about = format!("{who} an email with the new time.{}", if event.series.is_empty() { "" } else { " Only this one moves. The others of its series stay where they are." });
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
    let flight = Flight { moves: Some((Box::new(old.clone()), wish.start, wish.end)), is_step: is_alone && !is_back, is_back };
    if !is_back {
        step(Undo::Move(Box::new(old)));
    }
    send(wish, flight);
}

fn is_same(one: &Event, other: &Event) -> bool {
    (&one.account, &one.calendar, &one.id) == (&other.account, &other.calendar, &other.id)
}

/// Takes back the last thing that the person has changed in the calendar, and with the next press the one before that. False when there is nothing left.
pub fn undo() -> bool {
    let Some(last) = STEPS.with_borrow_mut(Vec::pop) else { return false };
    let book = book();
    let gone = || toast::show("This event is not here any more", None, 4.0);
    match last {
        Undo::Move(old) => {
            let Some(now) = book.events.iter().find(|one| is_same(one, &old)).cloned() else {
                gone();
                return true;
            };
            let (start, wish) = (old.start, Wish { start: old.start, end: old.end, ..Wish::of(&now) });
            let guests = now.others().filter(|guest| !guest.is_room).count();
            if guests == 0 {
                go_ahead(now, wish, true);
                crate::week::look_at(start);
                return true;
            }
            // It stays until the person has said that they want this.
            let about = format!("{} an email with the old time.", if guests == 1 { "Its guest gets".to_string() } else { format!("Its {guests} guests get") });
            let title = format!("Move \u{201c}{}\u{201d} back to {}?", now.title, crate::card::time(&old));
            step(Undo::Move(old));
            crate::ask(&title, &about, &["Move Back and Tell Them".into()], move |_| {
                STEPS.with_borrow_mut(|steps| _ = steps.pop());
                go_ahead(now.clone(), wish.clone(), true);
                crate::week::look_at(start);
            });
        }
        Undo::New(title, start) => match book.events.iter().find(|one| one.is_mine && one.start == start && one.title == title && one.others().next().is_none()) {
            Some(new) => {
                FLIGHTS.with_borrow_mut(|all| all.push_back(Flight { is_back: true, ..Flight::default() }));
                ask(Ask::Remove { event: Box::new(new.clone()), all: false });
            }
            None => gone(),
        },
    }
    true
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
    crate::brief::tick();
    crate::meeting::tick();
    crate::holds::look();
    crate::chase::look();
    crate::later(30_000, tick);
}

/// Goes to the video call of an event, in the browser or in the app that belongs to it.
pub fn join(event: &Event) {
    if let Some(url) = NSURL::URLWithString(&NSString::from_str(&event.call)).filter(|_| event.call.starts_with("https://")) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}

/// When the person is busy by their Google calendars, together with these others, and who of them shows nothing. Asked on another thread than the one of the window.
pub fn busy(from: u32, till: u32, guests: &[String]) -> Option<(Vec<(u32, u32)>, Vec<String>)> {
    let (tell, told) = channel();
    let ids = guests.to_vec();
    DispatchQueue::main().exec_async(move || {
        let book = book();
        let Some(account) = book.accounts().into_iter().next() else { return drop(tell.send(None)) };
        let known = book.busy(from, till);
        let mut all = ids;
        // Further away than this Mac knows, Google is asked about the person as well.
        let mine: Vec<String> = if known.is_some() { vec![] } else { book.calendars.iter().filter(|one| one.may_write && (one.is_main || one.shown) && one.account == account).map(|one| one.id.clone()).collect() };
        all.extend(mine.iter().cloned());
        if all.is_empty() {
            return drop(tell.send(known.map(|busy| (busy, vec![]))));
        }
        others(&account, all, from, till, move |said| {
            let (mut busy, mut unknown) = (known.unwrap_or_default(), vec![]);
            for (id, times) in said {
                match times {
                    Some(times) => busy.extend(times),
                    None if !mine.contains(&id) => unknown.push(id),
                    None => {}
                }
            }
            _ = tell.send(Some((busy, unknown)));
        });
    });
    told.recv_timeout(Duration::from_secs(60)).ok()?
}
