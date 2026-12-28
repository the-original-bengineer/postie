//! When the person is busy, from the calendars that this Mac knows. Only those times leave this file: no titles, no places and no people.
use std::sync::mpsc::channel;
use std::time::Duration;

use agent::free::Calendar;
use block2::RcBlock;
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::msg_send;
use objc2_foundation::{NSArray, NSDate, NSError};

use crate::settings;

/// The numbers of Apple's `EKAuthorizationStatus`, `EKEventAvailability`, `EKEventStatus`, `EKCalendarType` and `EKParticipantStatus`.
const ALLOWED: isize = 3;
const FREE: isize = 1;
const UNKNOWN: isize = -1;
const CANCELED: isize = 3;
const SUBSCRIBED: isize = 3;
const BIRTHDAYS: isize = 4;
const DECLINED: isize = 3;

const OFF: &str = "The person has not let agents see when they are free. They can turn that on in Settings, Claude and ChatGPT. Until then ask them for times.";

/// The store of all calendars. The framework is only loaded for people who want this.
fn store() -> Option<Retained<AnyObject>> {
    if !crate::library("EventKit") {
        return None;
    }
    let store = AnyClass::get(c"EKEventStore")?;
    // SAFETY: the usual way to make an object.
    Some(unsafe { msg_send![store, new] })
}

/// Asks macOS whether the calendars may be read. It asks the person once and remembers what they said.
pub fn ask(then: fn(bool)) {
    let Some(store) = store() else { return then(false) };
    // It has to live until the person has answered.
    let alive = store.clone();
    let block = RcBlock::new(move |yes: Bool, _trouble: *mut NSError| {
        let _ = &alive;
        let yes = yes.as_bool();
        DispatchQueue::main().exec_async(move || then(yes));
    });
    // SAFETY: the method and the block have the types of Apple's headers, and macOS 14 has them. The block may run on any thread.
    unsafe { msg_send![&store, requestFullAccessToEventsWithCompletion: &*block] }
}

/// What stands in the calendars between these moments, and when the person works. Those of Google that are connected here count, and without them the ones of macOS.
/// In words for the agent why that cannot be said.
pub fn read(from: u32, till: u32, guests: &[String]) -> Option<Result<Calendar, String>> {
    let (tell, told) = channel();
    // The settings belong to the thread of the window.
    DispatchQueue::main().exec_async(move || _ = tell.send((settings::with(|settings| (settings.sees_calendar, settings.day_starts, settings.day_ends)), !crate::planner::book().accounts().is_empty() || !crate::planner::book().incomplete.is_empty())));
    let ((is_on, starts, ends), is_connected) = told.recv_timeout(Duration::from_secs(10)).ok()?;
    if !is_on {
        return Some(Err(OFF.into()));
    }
    if is_connected {
        let found = crate::planner::busy(from, till, guests);
        return Some(found.map(|found| Calendar { busy: found.busy, starts, ends, hidden: found.unknown_guests }).ok_or_else(|| "The calendar could not be read right now. Ask the person for times.".into()));
    }
    Some(busy(from, till).map(|busy| Calendar { busy, starts, ends, hidden: guests.to_vec() }).ok_or_else(|| "macOS does not let this app read the calendars. The person can allow it in System Settings, Privacy & Security, Calendars.".into()))
}

fn busy(from: u32, till: u32) -> Option<Vec<(u32, u32)>> {
    let store = store()?;
    let date = |time: u32| NSDate::dateWithTimeIntervalSince1970(f64::from(time));
    // SAFETY: the methods and their types are those of Apple's headers. A store may be asked on any thread, and this one is used on this thread alone.
    unsafe {
        let allowed: isize = msg_send![AnyClass::get(c"EKEventStore")?, authorizationStatusForEntityType: 0_usize];
        if allowed != ALLOWED {
            return None;
        }
        let which: Retained<AnyObject> = msg_send![&store, predicateForEventsWithStartDate: &*date(from), endDate: &*date(till), calendars: None::<&NSArray<AnyObject>>];
        let found: Option<Retained<NSArray<AnyObject>>> = msg_send![&store, eventsMatchingPredicate: &*which];
        Some(found?.to_vec().iter().filter_map(|event| time(event)).collect())
    }
}

/// From when till when somebody is taken by this. `None` where they are not: it is only a note, or they have said no.
///
/// # Safety
/// `event` is an `EKEvent`.
unsafe fn time(event: &AnyObject) -> Option<(u32, u32)> {
    // SAFETY: the methods and their types are those of Apple's headers.
    unsafe {
        let (whole_day, shown, state): (bool, isize, isize) = (msg_send![event, isAllDay], msg_send![event, availability], msg_send![event, status]);
        let calendar: Option<Retained<AnyObject>> = msg_send![event, calendar];
        let kind: isize = calendar.map_or(0, |calendar| msg_send![&calendar, type]);
        // A whole day is most often a birthday or a holiday, so it only counts where somebody has marked it as taken.
        if shown == FREE || whole_day && shown == UNKNOWN || state == CANCELED || matches!(kind, SUBSCRIBED | BIRTHDAYS) {
            return None;
        }
        let people: Option<Retained<NSArray<AnyObject>>> = msg_send![event, attendees];
        for one in people.map(|people| people.to_vec()).unwrap_or_default() {
            let (is_me, says): (bool, isize) = (msg_send![&one, isCurrentUser], msg_send![&one, participantStatus]);
            if is_me && says == DECLINED {
                return None;
            }
        }
        let (starts, ends): (Option<Retained<NSDate>>, Option<Retained<NSDate>>) = (msg_send![event, startDate], msg_send![event, endDate]);
        let second = |date: Retained<NSDate>| date.timeIntervalSince1970().clamp(0.0, f64::from(u32::MAX)) as u32;
        Some((second(starts?), second(ends?)))
    }
}
