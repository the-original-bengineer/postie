//! Being out of the office: what Google has set for each account, what the person fills in, and the way between both. The page for it is in the
//! settings, and while it is on a button at the foot of the sidebar says so.
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use dispatch2::DispatchQueue;
use engine::away::{self, Away, Line, SCOPE, State, Trouble};
use engine::google::Google;
use engine::when;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSString, NSURL};

use crate::{net, planner, prefs, quiet, settings, toast, with_mails, with_window};

/// So often the button is looked at again, in thousandths of a second, because the days begin and end by themselves.
const TICK: u64 = 5 * 60_000;
/// So many seconds what Google has said holds: somebody can turn it off on their phone. Whoever opens the page has it asked again sooner.
const FRESH: u32 = 3600;
const FRESH_PAGE: u32 = 20;

/// What the person fills in.
#[derive(Clone, Default)]
pub struct Wish {
    pub away: Away,
    /// They have changed something here that Google does not know.
    pub touched: bool,
    /// The words are theirs. Until then the ones that this app suggests follow the days.
    pub worded: bool,
}

#[derive(Clone, Default)]
pub struct Own {
    /// What is set at Google, once that is known.
    pub known: Option<Away>,
    pub wish: Wish,
    /// A change is on its way to Google.
    pub busy: bool,
    /// Google is asked what it has. Nobody has to wait for that.
    looks: bool,
    pub trouble: Option<Trouble>,
    asked: u32,
}

thread_local! {
    static ALL: RefCell<BTreeMap<String, Own>> = const { RefCell::new(BTreeMap::new()) };
    /// Only the last page that was opened in the browser counts.
    static ATTEMPT: Cell<u64> = const { Cell::new(0) };
}

pub fn of(address: &str) -> Own {
    ALL.with_borrow(|all| all.get(address).cloned().unwrap_or_default())
}

fn change(address: &str, change: impl FnOnce(&mut Own)) {
    ALL.with_borrow_mut(|all| change(all.entry(address.into()).or_default()));
}

/// The person changes something on the page. Suggested words follow the days, and come back when they are others now.
pub fn wish(address: &str, edit: impl FnOnce(&mut Wish)) -> Option<String> {
    let mut words = None;
    change(address, |own| {
        edit(&mut own.wish);
        own.wish.touched = true;
        if !own.wish.worded {
            own.wish.away.html = suggest(address, own.wish.away.till);
            words = Some(own.wish.away.html.clone());
        }
    });
    words
}

fn suggest(address: &str, till: Option<u32>) -> String {
    away::suggestion(till, when::now(), &settings::with(|settings| settings.sender(address)))
}

/// Where the person begins: at what is set, or, where nothing is, at a week from today.
fn first(address: &str, known: &Away) -> Wish {
    let now = when::now();
    if matches!(known.state(now), State::On(_) | State::Coming(_)) {
        return Wish { away: known.clone(), touched: false, worded: true };
    }
    // The words and the days of last time are over, and nobody should send them out again by accident.
    let till = Some(when::midnight(now, -7));
    let away = Away { on: true, from: Some(when::midnight(now, 0)), till, subject: String::new(), html: suggest(address, till), ..known.clone() };
    Wish { away, touched: false, worded: false }
}

/// From now on the button at the foot of the sidebar is right, without anybody opening the page.
pub fn start() {
    thread_local! { static TICKS: Cell<bool> = const { Cell::new(false) } }
    if !TICKS.replace(true) {
        tick();
    }
}

fn tick() {
    if !quiet::on() {
        planner::accounts().iter().for_each(|address| look(address, FRESH));
        press();
    }
    crate::later(TICK, tick);
}

fn google() -> Option<Google> {
    let mut google = None;
    with_mails(|mails| google = mails.google());
    google
}

/// The page is open, so what it shows should be new.
pub fn look_soon(address: &str) {
    look(address, FRESH_PAGE);
}

pub fn look_again(address: &str) {
    look(address, 0);
}

/// Asks Google what is set, unless that was done just now.
fn look(address: &str, fresh: u32) {
    let (own, now) = (of(address), when::now());
    if own.busy || own.looks || own.asked != 0 && now.saturating_sub(own.asked) < fresh {
        return;
    }
    let Some(google) = google() else { return };
    let key = net::keys(false).and_then(|keys| keys.get(address).cloned()).unwrap_or_default();
    change(address, |own| (own.looks, own.asked) = (true, now));
    let address = address.to_string();
    std::thread::spawn(move || {
        let said = Line { google: &google, send: &net::sender() }.look(&key);
        DispatchQueue::main().exec_async(move || {
            let mut is_news = false;
            change(&address, |own| {
                own.looks = false;
                let was = (own.known.clone(), own.trouble.clone());
                match said {
                    // The person has pressed the button while this was on its way, so it may be old.
                    _ if own.busy => {}
                    Ok(away) => took(&address, own, away),
                    // What was known a moment ago is still the best guess, and the next look comes by itself.
                    Err(trouble) => own.trouble = own.known.is_none().then_some(trouble),
                }
                is_news = was != (own.known.clone(), own.trouble.clone());
            });
            // Somebody may be typing on the page, which is built again only for something new.
            if is_news {
                renew();
            }
        });
    });
}

/// This is what Google has now. What the person is filling in stays as it is.
fn took(address: &str, own: &mut Own, away: Away) {
    own.trouble = None;
    if !own.wish.touched {
        own.wish = first(address, &away);
    }
    own.known = Some(away);
}

/// The page and the button say what is known now.
fn renew() {
    prefs::away_is_known();
    press();
}

/// Only the button does.
fn press() {
    let now = when::now();
    let on: Vec<(String, Option<u32>)> = ALL.with_borrow(|all| all.iter().filter_map(|(address, own)| match own.known.as_ref()?.state(now) {
        State::On(_) => Some((address.clone(), own.known.as_ref()?.last_day())),
        _ => None,
    }).collect());
    with_window(|w| w.foot.away(says(&on), on.first().map(|one| one.0.clone()).unwrap_or_default()));
}

/// What the button says. Nothing while everybody is here.
fn says(on: &[(String, Option<u32>)]) -> Option<String> {
    match on {
        [] => None,
        [(_, Some(last))] => Some(format!("Out of office until {}", when::short(*last))),
        [_] => Some("Out of office".into()),
        several => Some(format!("Out of office in {} accounts", several.len())),
    }
}

/// How it stands, in one line.
pub fn stands(away: &Away) -> String {
    let now = when::now();
    let day = |time: u32| away::named(time, now);
    match (away.state(now), away.last_day()) {
        (State::Off | State::Over, _) => "Off".into(),
        (State::Coming(from), Some(last)) => format!("Starts on {}, and ends after {}", day(from), day(last)),
        (State::Coming(from), None) => format!("Starts on {}", day(from)),
        (State::On(_), Some(last)) => format!("On until the end of {}", day(last)),
        (State::On(_), None) => "On until you turn it off".into(),
    }
}

/// Turns on what the person has filled in, or changes what is on.
pub fn turn_on(address: &str) {
    let mut away = of(address).wish.away;
    away.on = true;
    if let Some(lacks) = away.lacks(when::now()) {
        return crate::say("Out of office is not on yet", lacks, None);
    }
    set(address, away);
}

pub fn turn_off(address: &str) {
    if let Some(known) = of(address).known {
        set(address, Away { on: false, ..known });
    }
}

/// The page begins again at what Google has.
pub fn drop_changes(address: &str) {
    change(address, |own| if let Some(known) = own.known.clone() { own.wish = first(address, &known) });
    prefs::away_is_known();
}

/// The words of last time, for whoever wants them again.
pub fn take_last(address: &str) {
    change(address, |own| if let Some(known) = &own.known {
        (own.wish.away.html, own.wish.away.subject) = (known.html.clone(), known.subject.clone());
        (own.wish.worded, own.wish.touched) = (true, true);
    });
    prefs::away_is_known();
}

fn set(address: &str, new: Away) {
    let own = of(address);
    let (Some(was), false, Some(google)) = (own.known, own.busy, google()) else { return };
    let key = net::settings_key(address);
    // Without a key Google need not be asked for what it will not allow.
    if key.is_empty() {
        return allow(address, new);
    }
    change(address, |own| own.busy = true);
    prefs::away_is_known();
    let address = address.to_string();
    std::thread::spawn(move || {
        let said = Line { google: &google, send: &net::sender() }.set(&key, &was, &new);
        DispatchQueue::main().exec_async(move || {
            change(&address, |own| own.busy = false);
            match said {
                Ok(there) => {
                    change(&address, |own| {
                        own.wish.touched = false;
                        own.asked = when::now();
                        took(&address, own, there.clone());
                    });
                    told(&address, was, &there);
                }
                Err(Trouble::SignIn) => {
                    net::keep_settings(&address, "");
                    allow(&address, new);
                }
                Err(trouble) => {
                    if let Trouble::Changed(there) = &trouble {
                        change(&address, |own| {
                            own.wish.touched = false;
                            took(&address, own, (**there).clone());
                        });
                    }
                    crate::say("Out of office was not changed", &trouble.to_string(), None);
                }
            }
            renew();
        });
    });
}

/// Says what has happened, and takes it back with one press.
fn told(address: &str, was: Away, there: &Away) {
    let address = address.to_string();
    let words = match there.state(when::now()) {
        State::Off | State::Over => "Out of office is off".into(),
        State::Coming(from) => format!("Out of office starts on {}", away::named(from, when::now())),
        State::On(_) => "Out of office is on".into(),
    };
    toast::show(&words, Some(("Undo", Box::new(move || set(&address, was.clone())))), 10.0);
}

/// Asks for the permission in the browser, and goes on with this once it is there.
fn allow(address: &str, new: Away) {
    let trouble = |why: &str| crate::say("Out of office was not changed", why, None);
    let Some(google) = google() else {
        let mut missing = String::new();
        with_mails(|mails| missing = mails.no_google());
        return trouble(&missing);
    };
    let door = planner::random::<48>().ok_or("macOS could not make a safe key for this. Try again.".to_string())
        .and_then(|random| google.door_to(address, &[SCOPE], &random, net::sha256).map_err(|trouble| trouble.to_string()));
    let door = match door {
        Ok(door) => door,
        Err(why) => return trouble(&why),
    };
    let opened = NSURL::URLWithString(&NSString::from_str(&format!("{}&hl=en", door.page))).is_some_and(|page| NSWorkspace::sharedWorkspace().openURL(&page));
    if !opened {
        return trouble("Your browser did not open. Choose a default browser in System Settings and try again.");
    }
    toast::show("Google asks you once in your browser whether Mailwoot may change your Gmail settings", None, 8.0);
    let (attempt, address) = (ATTEMPT.get() + 1, address.to_string());
    ATTEMPT.set(attempt);
    std::thread::spawn(move || {
        let said = match door.wait() {
            Ok(Ok(code)) => Line { google: &google, send: &net::sender() }.admit(&code, &address),
            Ok(Err(_)) => Err(Trouble::Closed),
            Err(_) => return,
        };
        DispatchQueue::main().exec_async(move || {
            // Whoever has pressed the button once more since then goes by the newer page.
            if attempt != ATTEMPT.get() {
                return;
            }
            match said {
                Ok(key) => {
                    if !net::keep_settings(&address, &key) {
                        toast::warn("macOS did not keep this permission. After the next start Google asks you again.");
                    }
                    set(&address, new);
                }
                Err(trouble) => crate::say("Out of office was not changed", &trouble.to_string(), None),
            }
        });
        crate::forward();
    });
}

/// The account leaves this Mac, and its permission goes with it. What is set at Google stays.
pub fn forget(address: &str) {
    ALL.with_borrow_mut(|all| all.remove(address));
    net::keep_settings(address, "");
    renew();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_button_is_there_only_while_it_is_on() {
        let last = when::midnight(1_800_000_000, 0);
        assert_eq!(says(&[]), None);
        assert_eq!(says(&[("a".into(), Some(last))]), Some(format!("Out of office until {}", when::short(last))));
        assert_eq!(says(&[("a".into(), None)]).as_deref(), Some("Out of office"));
        assert_eq!(says(&[("a".into(), None), ("b".into(), Some(last))]).as_deref(), Some("Out of office in 2 accounts"));
    }
}
