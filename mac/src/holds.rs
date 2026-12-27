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

/// "Hold for Bram: Times for the tasting".
fn title(hold: &Hold) -> String {
    let name = name(hold);
    if hold.title.is_empty() { format!("Hold for {name}") } else { format!("Hold for {name}: {}", hold.title) }
}

fn name(hold: &Hold) -> String {
    day::first(if hold.to.0.is_empty() { &hold.to.1 } else { &hold.to.0 }).to_string()
}

/// Whether an event only keeps a time free for somebody.
pub fn is_hold(event: &Event) -> bool {
    event.is_mine && event.title.starts_with("Hold for ") && event.others().next().is_none()
}

/// Looks whether something was offered or taken. `planner` does so each half minute, and when mail came.
pub fn look() {
    if !settings::with(|settings| settings.holds_times) || !planner::book().calendars.iter().any(|one| one.may_write) || !crate::has_accounts() || LOOKS.replace(true) {
        return;
    }
    with_mails(|mails| mails.offers(|news| DispatchQueue::main().exec_async(move || {
        LOOKS.set(false);
        for one in news {
            match one {
                News::Offered(hold) => offered(&hold),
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

fn offered(hold: &Hold) {
    let book = planner::book();
    let place = plan::housed(Wish { account: hold.account.clone(), ..Wish::default() });
    let Some(place) = place else { return };
    let about = format!("You offered this time to {} in \u{201c}{}\u{201d}. It is freed when another one is taken.", if hold.to.0.is_empty() { &hold.to.1 } else { &hold.to.0 }, hold.title);
    let wishes: Vec<Option<Wish>> = hold.times.iter().map(|(start, end)| {
        // Where something stands already, a second event would only hide it.
        let is_taken = book.busy(*start, *end).unwrap_or_default().iter().any(|(a, b)| a < end && b > start);
        // What is further away than this Mac looks could not be found again to free it.
        (!is_taken && *end < book.till).then(|| Wish { title: title(hold), about: about.clone(), start: *start, end: *end, ..place.clone() })
    }).collect();
    if wishes.iter().all(Option::is_none) {
        return;
    }
    planner::ask(Ask::Hold { offer: hold.mail, wishes: wishes.into_iter().map(|wish| wish.map(|wish| (wish, planner::name()))).collect() });
}

/// The calendar has them now.
pub fn held(offer: u32, events: &[Option<Event>]) {
    let names = events.iter().map(|event| event.as_ref().map(|event| (event.calendar.clone(), event.id.clone())).unwrap_or_default()).collect();
    if let Err(trouble) = holds::put(&dir(), offer, names) {
        return toast::warn(&format!("The held times could not be noted: {trouble}"));
    }
    let count = events.iter().flatten().count();
    let Some(hold) = holds::open(&dir()).into_iter().find(|one| one.mail == offer) else { return };
    match count {
        0 => toast::warn("The times that you offered could not be put into your calendar."),
        _ => toast::show(&format!("Holding {} for {}", if count == 1 { "1 time".into() } else { format!("{count} times") }, name(&hold)), Some(("Undo", Box::new(move || free_all(offer, "The times are free again")))), 12.0),
    }
}

/// What stands in the calendar for each time of an offer, as far as the person has left it alone.
fn standing(hold: &Hold) -> Vec<Option<Event>> {
    let book = planner::book();
    hold.events.iter().map(|(calendar, id)| book.events.iter().find(|one| !id.is_empty() && one.id == *id && one.calendar == *calendar && is_hold(one)).cloned()).collect()
}

/// The answer takes this time, so the others are free again.
fn picked(hold: &Hold, n: usize) {
    let events = standing(hold);
    let others: Vec<Event> = events.iter().enumerate().filter(|(at, _)| *at != n).filter_map(|(_, event)| event.clone()).collect();
    let mine = events.get(n).cloned().flatten();
    let names = hold.events.iter().enumerate().map(|(at, name)| if at == n { name.clone() } else { Default::default() }).collect();
    _ = holds::put(&dir(), hold.mail, names);
    let (start, end) = hold.times[n];
    let when = format!("{}, {}", when::on_which_day(start, when::now()), when::at(start));
    let rest = match others.len() { 0 => String::new(), 1 => " The other time is free again.".into(), count => format!(" The other {count} times are free again.") };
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
    if let Some((hold, _)) = holds::of_event(&dir(), &event.calendar, &event.id) {
        send(&wish(&hold, (event.start, event.end), Some(event)));
    }
}

/// Whoever may choose has sent an invite for one of these times, or comes to something there. Then nothing has to be held any more.
fn met() {
    let book = planner::book();
    for hold in holds::open(&dir()) {
        let is_there = |event: &Event| !is_hold(event) && event.said != agenda::Answer::No && event.others().any(|guest| guest.address.eq_ignore_ascii_case(&hold.to.1)) && hold.times.iter().any(|(start, end)| event.start < *end && event.end > *start);
        if book.events.iter().any(is_there) {
            free_all(hold.mail, &format!("You meet {}, so the times that you held are free again", name(&hold)));
        }
    }
}

/// Takes everything out again that is held for this offer.
pub fn free_all(offer: u32, words: &str) {
    let hold = holds::open(&dir()).into_iter().find(|one| one.mail == offer);
    _ = holds::end(&dir(), offer);
    let events: Vec<Event> = hold.iter().flat_map(standing).flatten().collect();
    if !events.is_empty() {
        planner::free(events, Some(words.into()));
    }
}

/// The other times of the offer that this event is held for, and the offer.
pub fn beside(event: &Event) -> Option<(u32, usize, String)> {
    let (hold, _) = holds::of_event(&dir(), &event.calendar, &event.id).filter(|_| is_hold(event))?;
    let others = standing(&hold).into_iter().flatten().count().saturating_sub(1);
    Some((hold.mail, others, name(&hold)))
}

