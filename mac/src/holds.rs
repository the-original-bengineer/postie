//! The times that the person offers in a mail are blocked in their calendar until somebody takes one of them. `agent::holds` finds the offer and the answer. Here the calendar follows: an
//! offer puts its times there, the answer frees the others, and an invite from the other side frees them all. None of these events has a guest, so nobody else hears of them.
use std::cell::Cell;

use agenda::work::Ask;
use agenda::{Event, Wish, day};
use agent::holds::{self, Hold, News};
use dispatch2::DispatchQueue;
use engine::when;

use crate::brief::dir;
use crate::{plan, planner, settings, toast, with_mails};

thread_local! {
    static LOOKS: Cell<bool> = const { Cell::new(false) };
}

fn name(hold: &Hold) -> String {
    day::first(if hold.to.0.is_empty() { &hold.to.1 } else { &hold.to.0 }).to_string()
}

/// Whether an event only keeps a time free for somebody.
pub fn is_hold(event: &Event) -> bool {
    event.is_mine && event.title == agenda::HOLD_TITLE && event.others().next().is_none()
}

/// Looks whether something was offered or taken. `planner` does so each half minute, and when mail came.
pub fn look() {
    if !crate::has_accounts() || LOOKS.replace(true) {
        return;
    }
    // Finish earlier releases even after the person turns off new automatic holds.
    reconcile();
    if !settings::with(|settings| settings.holds_times) {
        LOOKS.set(false);
        return;
    }
    with_mails(|mails| mails.offers(|news| DispatchQueue::main().exec_async(move || {
        LOOKS.set(false);
        for one in news {
            match one {
                News::Offered(hold) => if let Err(why) = offered(&hold, |wishes| holds::reserve(&dir(), &hold, wishes)) { toast::warn(why) },
                News::Picked(hold, n) => picked(&hold, n),
            }
        }
        met();
    })));
}

/// The person wants this from now on. What they offered before stays as it is.
pub fn begin() {
    _ = holds::begin(&dir(), when::now());
}

fn reconcile() {
    match holds::reconcile(&dir(), &planner::book().events) {
        Ok(events) if !events.is_empty() => planner::free(events, None),
        Ok(_) => {}
        Err(why) => toast::warn(&format!("Could not confirm the held times. {why}")),
    }
}

fn offered(hold: &Hold, reserve: impl FnOnce(&[Option<(Wish, String)>]) -> std::io::Result<()>) -> Result<(), &'static str> {
    let book = planner::book();
    let place = book.hold_calendar(&hold.account).ok_or("No times held. Allow holds on the sending account’s primary calendar in Calendar settings.")?;
    let mut unknown = false;
    let mut wishes = Vec::with_capacity(hold.times.len());
    for &(start, end) in &hold.times {
        wishes.push(match book.busy(start, end) {
            Some(taken) if taken.is_empty() => {
                let id = planner::name().ok_or("No times held. macOS could not generate an event ID.")?;
                let wish = Wish { account: place.account.clone(), calendar: place.id.clone(), title: agenda::HOLD_TITLE.into(), start, end, ..Wish::default() };
                Some((wish, id))
            }
            Some(_) => None,
            None => { unknown = true; None }
        });
    }
    if wishes.iter().any(Option::is_some) {
        reserve(&wishes).map_err(|_| "Could not save the offer on this Mac. No times held.")?;
        planner::ask(Ask::Hold { offer: hold.mail, wishes });
    }
    if unknown { return Err("Skipped times where your availability could not be confirmed."); }
    Ok(())
}

/// The calendar has them now.
pub fn held(offer: u32, events: &[Option<Event>]) {
    reconcile();
    let count = events.iter().flatten().count();
    let Some(hold) = holds::open(&dir()).into_iter().find(|one| one.mail == offer) else { return };
    match count {
        0 => toast::warn("No held times confirmed yet. Check your calendar before offering them again."),
        _ => toast::show(&format!("Holding {} for {}", if count == 1 { "1 time".into() } else { format!("{count} times") }, name(&hold)), Some(("Undo", Box::new(move || free_all(offer, "The times are free again")))), 12.0),
    }
}

/// What stands in the calendar for each time of an offer, as far as the person has left it alone.
fn standing(hold: &Hold) -> Vec<Option<Event>> {
    let book = planner::book();
    hold.events.iter().map(|(account, calendar, id, version)| book.events.iter().find(|one| {
        !id.is_empty() && !version.is_empty() && account.eq_ignore_ascii_case(&hold.account) &&
        (&one.account, &one.calendar, &one.id, &one.etag) == (account, calendar, id, version) && is_hold(one)
    }).cloned()).collect()
}

/// The answer takes this time, so the others are free again.
fn picked(hold: &Hold, n: usize) {
    let events = standing(hold);
    let others: Vec<Event> = events.iter().enumerate().filter(|(at, _)| *at != n).filter_map(|(_, event)| event.clone()).collect();
    let mine = events.get(n).cloned().flatten();
    let (start, end) = hold.times[n];
    let when = format!("{}, {}", when::on_which_day(start, when::now()), when::at(start));
    let rest = match others.len() { 0 => String::new(), 1 => " Releasing the other time.".into(), count => format!(" Releasing the other {count} times.") };
    if !others.is_empty() {
        planner::free(others, None);
    }
    let words = format!("{} takes {when}.", name(hold));
    if !crate::in_sight() {
        crate::notify::meeting(&words, rest.trim(), "Right click it in your calendar to send the invite.");
    }
    let wish = wish(hold, (start, end), mine.as_ref());
    toast::show(&format!("{words}{rest}"), Some(("Invite\u{2026}", Box::new(move || send(&wish)))), 30.0);
}

/// The invite to whoever may choose. The time that is held becomes it, so that it does not stand there twice.
fn wish(hold: &Hold, (start, end): (u32, u32), held: Option<&Event>) -> Wish {
    Wish {
        account: hold.account.clone(), title: hold.title.clone(), start, end, guests: vec![engine::compose::person(&hold.to.0, &hold.to.1)], meets: true, about: String::new(),
        ..held.map(Wish::of).unwrap_or_default()
    }
}

/// Opens the card with the invite, which goes out when the person saves it. After that `met` sees it and frees what is still held.
fn send(wish: &Wish) {
    plan::open(plan::housed(wish.clone()).unwrap_or_else(|| wish.clone()));
}

/// The person invites them to this held time.
pub fn invite(event: &Event) {
    if let Some((hold, _)) = holds::of_event(&dir(), &event.account, &event.calendar, &event.id) {
        send(&wish(&hold, (event.start, event.end), Some(event)));
    }
}

/// Whoever may choose has sent an invite for one of these times, or comes to something there. Then nothing has to be held any more.
fn met() {
    let book = planner::book();
    for hold in holds::open(&dir()) {
        let is_there = |event: &Event| event.account.eq_ignore_ascii_case(&hold.account) && !is_hold(event) && event.said != agenda::Answer::No && event.others().any(|guest| guest.address.eq_ignore_ascii_case(&hold.to.1)) && hold.times.iter().any(|(start, end)| event.start < *end && event.end > *start);
        if book.events.iter().any(is_there) {
            free_all(hold.mail, &format!("You meet {}, so the times that you held are free again", name(&hold)));
        }
    }
}

/// Takes everything out again that is held for this offer.
pub fn free_all(offer: u32, words: &str) {
    let hold = holds::open(&dir()).into_iter().find(|one| one.mail == offer);
    if let Err(why) = holds::end(&dir(), offer) {
        return toast::warn(&format!("Could not save this change. The times are still held. {why}"));
    }
    let events: Vec<Event> = hold.iter().flat_map(standing).flatten().collect();
    if !events.is_empty() {
        planner::free(events, Some(words.into()));
    }
}

/// The other times of the offer that this event is held for, and the offer.
pub fn beside(event: &Event) -> Option<(u32, usize, String)> {
    let (hold, _) = holds::of_event(&dir(), &event.account, &event.calendar, &event.id).filter(|_| is_hold(event))?;
    let others = standing(&hold).into_iter().flatten().count().saturating_sub(1);
    Some((hold.mail, others, name(&hold)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: &str = "work@example.org";

    fn route(destination: &str, primary: bool, authorized: bool, covered: bool) -> Option<Wish> {
        let mut book = agenda::book::Book { from: 1_799_000_000, till: 1_810_000_000, ..Default::default() };
        let calendar = agenda::Calendar { account: destination.into(), id: if primary { destination.into() } else { "team".into() },
            is_main: primary, may_write: true, shown: true, ..Default::default() };
        if authorized { book.hold_calendars.insert(destination.into(), calendar.id.clone()); }
        if covered { book.fill(&calendar, vec![]); }
        book.calendars.push(calendar);
        let rx = planner::review_queue(book);
        let hold = Hold { account: WORK.into(), mail: 12, to: ("Customer".into(), "customer@example.org".into()), title: "Confidential subject".into(),
            times: vec![(1_800_000_000, 1_800_003_600)], ..Default::default() };
        let sent = offered(&hold, |_| Ok(()));
        match rx.try_recv() {
            Ok(Ask::Hold { wishes, .. }) => { assert!(sent.is_ok()); wishes.into_iter().flatten().next().map(|one| one.0) }
            _ => { assert!(sent.is_err()); None }
        }
    }

    #[test]
    fn review_hold_same_mailbox() {
        let wish = route(WORK, true, true, true).unwrap();
        assert_eq!(wish.account, WORK);
        assert_eq!(wish.calendar, WORK);
        assert_eq!(wish.title, "Time held");
        assert!(wish.about.is_empty() && wish.guests.is_empty() && wish.place.is_empty());
    }

    #[test] fn review_hold_does_not_fall_back_to_another_account() { assert!(route("personal@example.org", true, true, true).is_none()); }
    #[test] fn review_hold_does_not_fall_back_to_shared_calendar() { assert!(route(WORK, false, true, true).is_none()); }
    #[test] fn review_hold_requires_permission() { assert!(route(WORK, true, false, true).is_none()); }
    #[test] fn review_hold_unknown_time() { assert!(route(WORK, true, true, false).is_none()); }
}

