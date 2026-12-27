//! The calendars in this app: the thread that speaks with Google, what it has told, and a word before each meeting.
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashSet;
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
    /// Meetings that the person has heard of already.
    static REMINDED: RefCell<HashSet<(String, u32)>> = RefCell::default();
}

/// How long before a meeting the person can hear of it, in minutes.
pub const REMINDERS: [(u16, &str); 6] = [(0, "Not at all"), (1, "1 minute before"), (5, "5 minutes before"), (10, "10 minutes before"), (15, "15 minutes before"), (30, "30 minutes before")];

pub fn book() -> Arc<Book> {
    BOOK.with_borrow(Arc::clone)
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
        Work { line: Line::new(google, zone, keys, net::sender()), book: Book::open(&dir), staff: Staff::open(&dir), dir, tell }.run(&asks);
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
            BOOK.set(book);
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
        Tell::Done(words) => toast::show(&words, None, 5.0),
        Tell::Key(account, key) => if !net::keep_calendar(&account, &key) && !key.is_empty() {
            toast::warn("macOS did not keep the sign-in of your calendar. After the next start it has to be connected again.");
        },
        Tell::Trouble(why, true) => {
            COMING.set(None);
            WANTED.set(false);
            crate::say("Google Calendar", &why, None);
        }
        Tell::Trouble(why, false) => crate::measure::log(&format!("calendar: {why}")),
        Tell::Unsaved(wish, why) => {
            crate::plan::open_again(*wish);
            crate::ask("The event was not saved", &why, &[], |_| {});
        }
    }
}

/// Saves what the person has planned. Whoever is invited hears of it from Google.
pub fn save(wish: Wish) {
    let random = random::<16>().unwrap_or([7; 16]).iter().map(|byte| format!("{byte:02x}")).collect();
    ask(Ask::Save { wish: Box::new(wish), random });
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
