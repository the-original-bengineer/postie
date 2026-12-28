//! The page of Google Meet or the window of Microsoft Teams while a call is recorded, read the way a screen reader does it. `agent::calls::names` finds out from it who speaks. Nothing there is pressed or changed.
//!
//! macOS lets an app do that once the person allows it under Accessibility. Chrome describes its pages only when it is asked to, so it is asked for the time of the call. A page that nobody has in front of
//! them, because another tab is, cannot be read, and the call has no names for that time. Teams has to be asked as well. It opens a small window with the call while the person works on something else, so that
//! one is read then.
use std::collections::HashSet;
use std::ops::Range;
use std::ptr::null_mut;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use agent::calls::names::{self, Part, STEP, Who};
use agent::calls::{teams, watch};
use objc2::rc::{Retained, autoreleasepool};
use objc2::msg_send;
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSRunningApplication, NSWorkspace};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, NSURL};

use crate::sound;

type Element = Retained<AnyObject>;
/// What was found: the parts, the elements to go with them, and where the people are.
type Found = (Vec<Part>, Vec<Element>, Vec<Range<usize>>);
/// The apps that describe their windows because this one has asked for it: the process, how it was asked, and the app.
type Woken = Vec<(i32, &'static str, Element)>;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> u8;
    fn AXIsProcessTrustedWithOptions(options: &NSDictionary<NSString, AnyObject>) -> u8;
    fn AXUIElementCreateApplication(pid: i32) -> *mut AnyObject;
    fn AXUIElementCreateSystemWide() -> *mut AnyObject;
    fn AXUIElementCopyAttributeValue(element: &AnyObject, name: &NSString, value: *mut *mut AnyObject) -> i32;
    fn AXUIElementCopyMultipleAttributeValues(element: &AnyObject, names: &NSArray<NSString>, options: u32, values: *mut *mut NSArray<AnyObject>) -> i32;
    fn AXUIElementSetAttributeValue(element: &AnyObject, name: &NSString, value: &AnyObject) -> i32;
    fn AXUIElementSetMessagingTimeout(element: &AnyObject, seconds: f32) -> i32;
}

/// The page is looked for this often while it is not found, and gone through as a whole this often once it is, because people come and go.
const AGAIN: Duration = Duration::from_secs(3);
const WHOLE: Duration = Duration::from_secs(8);
/// Teams changes between its large window and the small one, so it is looked for more often.
const TEAMS: Duration = Duration::from_secs(4);
/// A browser that does not answer is not waited for.
const ANSWERS: f32 = 0.5;
const PATIENCE: Duration = Duration::from_millis(1_500);
/// So many parts are looked at, at most.
const PAGE: usize = 6_000;
const TILE: usize = 200;
const WINDOW: usize = 1_500;
/// The page is written down so many times, for the day on which the names are not found any more.
const NOTES: u32 = 3;
/// The two ways to ask a program that is made of web pages to describe them.
const SPEAKING: &str = "AXEnhancedUserInterface";
const MANUAL: &str = "AXManualAccessibility";
/// So many windows of Teams are looked into, at most.
const WINDOWS: usize = 4;

/// Whether the person lets this app read what other apps show.
pub fn is_allowed() -> bool {
    // SAFETY: a plain question.
    unsafe { AXIsProcessTrusted() != 0 }
}

/// Has macOS ask the person, which leads them to System Settings.
pub fn ask() {
    let yes = NSNumber::new_bool(true);
    let options = NSDictionary::<NSString, AnyObject>::from_slices(&[&*NSString::from_str("AXTrustedCheckOptionPrompt")], &[yes.as_ref()]);
    // SAFETY: the option is the one that Apple names, with a number that is a BOOL.
    _ = unsafe { AXIsProcessTrustedWithOptions(&options) };
}

/// Somebody who looks at the page until this is dropped or told to end.
pub struct Eyes {
    end: Option<Sender<()>>,
    worker: Option<JoinHandle<()>>,
}

impl Eyes {
    /// Waits until the browser is as it was before.
    pub fn end(mut self) {
        self.end = None;
        self.worker.take().map(JoinHandle::join);
    }
}

/// Looks at the page as long as the call goes on. `at` says how many seconds are recorded, and while that stands still nobody looks.
pub fn look(who: Arc<Mutex<Who>>, at: impl Fn() -> f32 + Send + 'static) -> Option<Eyes> {
    let (end, ends) = channel();
    let worker = std::thread::Builder::new().name("meet".into()).spawn(move || {
        // SAFETY: the element is owned, and the time holds for everything that this app asks others.
        unsafe { Element::from_raw(AXUIElementCreateSystemWide()).inspect(|all| _ = AXUIElementSetMessagingTimeout(all, ANSWERS)) };
        let mut woken: Woken = vec![];
        go_on(&ends, &who, &at, &mut woken);
        // A browser that goes on describing its pages is slower than it has to be.
        woken.iter().for_each(|(_, way, app)| _ = set(app, way, false));
    }).ok()?;
    Some(Eyes { end: Some(end), worker: Some(worker) })
}

fn go_on(ends: &Receiver<()>, who: &Mutex<Who>, at: &impl Fn() -> f32, woken: &mut Woken) {
    let (mut page, mut tiles): (Option<Element>, Vec<Element>) = (None, vec![]);
    let (mut looked, mut last, mut noted, mut every) = (None::<Instant>, -1.0, 0, WHOLE);
    while let Err(RecvTimeoutError::Timeout) = ends.recv_timeout(Duration::from_secs_f32(STEP)) {
        let now = at();
        if now == last {
            continue;
        }
        last = now;
        autoreleasepool(|_| {
            if looked.is_none_or(|time| time.elapsed() > if tiles.is_empty() { AGAIN } else { every }) {
                looked = Some(Instant::now());
                tiles.clear();
                let seen = if sound::is_in_teams() == Some(true) {
                    // When that call is over is known without its window.
                    (page, every) = (None, TEAMS);
                    in_teams(woken)
                } else {
                    every = WHOLE;
                    // The same page as long as it answers.
                    page = page.take().filter(is_meet).or_else(|| find(woken));
                    page.as_ref().map(|page| {
                        let (parts, elements, is_whole) = walk(page, PAGE);
                        if is_whole {
                            locked(who).stay(now, &parts);
                        }
                        let found = names::tiles(&parts);
                        (parts, elements, found)
                    })
                };
                if let Some((parts, elements, found)) = seen {
                    tiles.extend(found.iter().map(|tile| elements[tile.start].clone()));
                    // Before the first people are there, and some time later once more.
                    if parts.len() > 50 && noted < NOTES && now > [5.0, 60.0, 300.0][noted as usize] {
                        noted += 1;
                        locked(who).note(now, &parts, found.len());
                    }
                }
            }
            let all: Vec<Vec<Part>> = tiles.iter().map(|tile| walk(tile, TILE).0).filter(|parts| !parts.is_empty()).collect();
            if all.len() < tiles.len() {
                // Somebody left, or the page has moved everybody.
                looked = looked.map(|time| time.checked_sub(every - AGAIN).unwrap_or(time));
            }
            if !all.is_empty() {
                locked(who).look(now, &all);
            }
        });
    }
}

pub fn locked(who: &Mutex<Who>) -> std::sync::MutexGuard<'_, Who> {
    who.lock().unwrap_or_else(PoisonError::into_inner)
}

fn value(element: &AnyObject, name: &str) -> Option<Element> {
    let mut out = null_mut();
    // SAFETY: whoever copies a value owns it, and where there is an error there is none.
    unsafe {
        let status = AXUIElementCopyAttributeValue(element, &NSString::from_str(name), &raw mut out);
        Retained::from_raw(out).filter(|_| status == 0)
    }
}

fn set(element: &AnyObject, name: &str, on: bool) -> bool {
    // SAFETY: the value is a number that is a BOOL, and an attribute that the app does not know is refused.
    unsafe { AXUIElementSetAttributeValue(element, &NSString::from_str(name), NSNumber::new_bool(on).as_ref()) == 0 }
}

fn is_yes(element: &AnyObject, name: &str) -> bool {
    value(element, name).and_then(|is| is.downcast::<NSNumber>().ok()).is_some_and(|is| is.as_bool())
}

fn text(value: Element) -> Option<String> {
    value.downcast::<NSString>().ok().map(|text| text.to_string())
}

fn list(value: Element) -> Vec<Element> {
    value.downcast::<NSArray>().map(|all| all.to_vec()).unwrap_or_default()
}

fn role(element: &AnyObject) -> String {
    value(element, "AXRole").and_then(text).unwrap_or_default()
}

fn is_meet(page: &Element) -> bool {
    value(page, "AXURL").and_then(|url| url.downcast::<NSURL>().ok()).and_then(|url| url.absoluteString()).is_some_and(|url| url.to_string().starts_with("https://meet.google.com/"))
}

/// The page of the call in one of the browsers. The app that Chrome makes of Meet is one as well, by its name.
fn find(woken: &mut Woken) -> Option<Element> {
    let mut seen = HashSet::new();
    for app in NSWorkspace::sharedWorkspace().runningApplications().to_vec() {
        // SAFETY: the method gives a pid_t.
        let pid: i32 = unsafe { msg_send![&app, processIdentifier] };
        let name = app.bundleIdentifier().map(|name| name.to_string()).unwrap_or_default();
        if pid <= 0 || !watch::app(&name).is_some_and(|one| one.1) || !seen.insert(pid) {
            continue;
        }
        // SAFETY: the element is owned. An app that is gone gives no values.
        let Some(app) = (unsafe { Element::from_raw(AXUIElementCreateApplication(pid)) }) else { continue };
        let windows: Vec<Element> = value(&app, "AXWindows").map(list).unwrap_or_default().into_iter().filter(|window| value(window, "AXTitle").and_then(text).is_some_and(|title| title.contains("Meet"))).collect();
        if windows.is_empty() {
            continue;
        }
        wake(pid, &app, SPEAKING, woken);
        if let Some(page) = windows.iter().find_map(page_in) {
            return Some(page);
        }
    }
    None
}

/// Asks an app to describe what it shows, unless it does so already. It takes some seconds until that is there, and until then there is nothing.
fn wake(pid: i32, app: &Element, way: &'static str, woken: &mut Woken) {
    if is_yes(app, way) {
        return;
    }
    // Teams can say that it does not know this, and does it all the same.
    set(app, way, true);
    if !woken.iter().any(|one| (one.0, one.1) == (pid, way)) {
        woken.push((pid, way, app.clone()));
    }
}

/// The window of Teams with the call, and the people in it. The windows with chats and the calendar are not looked into.
fn in_teams(woken: &mut Woken) -> Option<Found> {
    let is_teams = |app: &NSRunningApplication| app.bundleIdentifier().and_then(|name| watch::app(&name.to_string())).is_some_and(|one| one.0 == teams::APP);
    let app = NSWorkspace::sharedWorkspace().runningApplications().to_vec().into_iter().find(|app| is_teams(app))?;
    // SAFETY: the method gives a pid_t.
    let pid: i32 = unsafe { msg_send![&app, processIdentifier] };
    // SAFETY: the element is owned. An app that is gone gives no values.
    let app = unsafe { Element::from_raw(AXUIElementCreateApplication(pid)) }?;
    [SPEAKING, MANUAL].into_iter().for_each(|way| wake(pid, &app, way, woken));
    let mut windows: Vec<(u32, Element)> = value(&app, "AXWindows").map(list).unwrap_or_default().into_iter().filter_map(|window| Some((teams::rank(&value(&window, "AXTitle").and_then(text).unwrap_or_default())?, window))).collect();
    windows.sort_by_key(|one| one.0);
    let mut empty: Option<Found> = None;
    for (_, window) in windows.into_iter().filter(|one| !is_yes(&one.1, "AXMinimized")).take(WINDOWS) {
        let (parts, elements, _) = walk(&window, PAGE);
        let found = teams::tiles(&parts);
        if !found.is_empty() {
            return Some((parts, elements, found));
        }
        // The largest one is worth a note where nobody is found.
        if empty.as_ref().is_none_or(|one| one.0.len() < parts.len()) {
            empty = Some((parts, elements, found));
        }
    }
    empty
}

/// The page of Meet in a window. Other pages are not looked into.
fn page_in(window: &Element) -> Option<Element> {
    let (mut next, end) = (vec![window.clone()], Instant::now() + PATIENCE);
    let mut count = 0;
    while let Some(one) = next.pop() {
        count += 1;
        if count > WINDOW || Instant::now() > end {
            return None;
        }
        if role(&one) == "AXWebArea" {
            if is_meet(&one) {
                return Some(one);
            }
            continue;
        }
        next.extend(value(&one, "AXChildren").map(list).unwrap_or_default().into_iter().rev());
    }
    None
}

/// Everything in an element, from the top down, the elements to go with it, and whether there was time for all of it.
fn walk(root: &Element, most: usize) -> (Vec<Part>, Vec<Element>, bool) {
    let names = NSArray::from_retained_slice(&["AXRole", "AXTitle", "AXDescription", "AXValue", "AXDOMClassList", "AXChildren"].map(NSString::from_str));
    let (mut parts, mut elements, end) = (vec![], vec![], Instant::now() + PATIENCE);
    let mut next = vec![(0, root.clone())];
    while let Some((depth, one)) = next.pop() {
        if parts.len() >= most || Instant::now() > end {
            return (parts, elements, false);
        }
        let mut out = null_mut();
        // SAFETY: whoever copies the values owns the list. Where one is missing there is something else in its place, which is none of the kinds that are asked for below.
        let all = unsafe {
            let status = AXUIElementCopyMultipleAttributeValues(&one, &names, 0, &raw mut out);
            Retained::from_raw(out).filter(|_| status == 0)
        };
        let Some(all) = all.map(|all| all.to_vec()).filter(|all| all.len() == names.count()) else { continue };
        let words = |n: usize| text(all[n].clone()).filter(|words| !words.trim().is_empty());
        let mut said: Vec<String> = (1..4).filter_map(words).collect();
        said.dedup();
        parts.push(Part { depth, role: words(0).unwrap_or_default(), words: said, classes: list(all[4].clone()).into_iter().filter_map(text).collect() });
        next.extend(list(all[5].clone()).into_iter().rev().map(|child| (depth + 1, child)));
        elements.push(one);
    }
    (parts, elements, true)
}
