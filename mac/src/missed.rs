//! Clients who have gone quiet: who usually writes far more often than they do now. `engine::rhythm` hears it, on this Mac and without an agent. Here is who is worth a word: not those with
//! whom there was or will be a meeting, and not those whom the person has put off.
use std::cell::{Cell, RefCell};

use agenda::Answer;
use dispatch2::DispatchQueue;
use engine::firms::{self, Firm};
use engine::rhythm::Silence;
use engine::when;

use crate::{client, planner, settings, toast, with_mails};

/// So long nobody hears of a client whom they have put off, in days.
const REST: u32 = 30;
/// A meeting so many days ago or ahead says that nobody has gone anywhere.
const NEAR: (u32, u32) = (10, 21);

thread_local! {
    static NOW: RefCell<Vec<(Firm, Silence)>> = const { RefCell::new(vec![]) };
    static ASKED: Cell<bool> = const { Cell::new(false) };
    // The tour supplies its own client history. An outstanding mail query can return after it.
    static PRETENDING: Cell<bool> = const { Cell::new(false) };
}

/// Asks the engine, and tells whoever shows it when it is something else than before.
pub fn want() {
    if PRETENDING.get() || ASKED.replace(true) {
        return;
    }
    with_mails(|mails| mails.quiet(|all| DispatchQueue::main().exec_async(move || {
        ASKED.set(false);
        if PRETENDING.get() { return; }
        if NOW.with_borrow(|now| *now != all) {
            NOW.set(all);
            changed();
        }
    })));
}

fn changed() {
    crate::brief::missed();
    client::faced();
    crate::claude::news();
}

/// The words about it.
pub fn words(silence: &Silence) -> String {
    format!("Nothing from them in {}. You normally talk {}.", silence.long(), silence.often())
}

/// Whether there was a meeting with them lately, or one is to come.
fn meets(place: &str) -> bool {
    let (book, now) = (planner::book(), when::now());
    book.events.iter().filter(|event| !event.is_veiled && event.said != Answer::No && event.end + NEAR.0 * 86_400 > now && event.start < now + NEAR.1 * 86_400).any(|event| client::is_with(event, place))
}

/// How long this client has been quiet, whether or not the person has put them off.
pub fn of(place: &str) -> Option<Silence> {
    let found = NOW.with_borrow(|now| now.iter().find(|one| one.0.place == place).map(|one| one.1));
    found.filter(|_| !meets(place))
}

/// Those who are worth a word now, the ones at the top of the clients first, each with the name that the person has for them.
pub fn all() -> Vec<(Firm, Silence)> {
    let (first, rests) = settings::with(|settings| (settings.clients_first.clone(), settings.not_missed.clone()));
    let now = when::now();
    let mut all: Vec<(Firm, Silence)> = NOW.with_borrow(|all| all.iter().filter(|one| rests.get(&one.0.place).is_none_or(|until| *until <= now)).map(|(firm, silence)| (client::named(firm), *silence)).collect());
    all.retain(|one| !meets(&one.0.place));
    all.sort_by_key(|one| !first.contains(&one.0.place));
    all
}

/// The person does not want to hear about this client for a while.
pub fn put_off(place: &str) {
    let (place, until) = (place.to_string(), when::now() + REST * 86_400);
    settings::change(|settings| {
        settings.not_missed.retain(|_, until| *until > when::now());
        settings.not_missed.insert(place.clone(), until);
    });
    changed();
    toast::show(&format!("You hear about {} again in a month", firms::name(&place)), Some(("Undo", Box::new(move || {
        settings::change(|settings| _ = settings.not_missed.remove(&place));
        changed();
    }))), 6.0);
}

/// Trial only: these have gone quiet, so many days ago, and usually write once in so many.
pub fn pretend(all: &[(&str, u32, f64)]) {
    PRETENDING.set(true);
    let mut found = vec![];
    client::with_all(|firms| found.extend(all.iter().filter_map(|(place, days, usual)| Some((firms.iter().find(|firm| firm.place == *place)?.clone(), Silence { days: *days, usual: *usual })))));
    NOW.set(found);
    changed();
}
