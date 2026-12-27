//! The weather of the person's city, for the brief. Nobody is asked before the brief is open, and then every half hour for as long as it is.
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

use agenda::weather::{self, AGAIN, City, FRESH, Kind, Weather};
use dispatch2::DispatchQueue;
use engine::sync::Reply;
use engine::when;
use engine::worker::{Done, Request};

use crate::button::Pick;
use crate::{net, planner, settings};

thread_local! {
    static NOW: RefCell<Option<Rc<Weather>>> = const { RefCell::new(None) };
    static SEND: OnceCell<Box<dyn Fn(Request, Done)>> = const { OnceCell::new() };
    /// When somebody was asked last, and for which city an answer is on its way.
    static ASKED: Cell<u32> = const { Cell::new(0) };
    static WANTED: RefCell<String> = const { RefCell::new(String::new()) };
}

/// The name of the city that is meant: the one that the person typed, or the one of the clock.
pub fn city() -> String {
    let typed = settings::with(|settings| settings.city.trim().to_string());
    if typed.is_empty() { weather::city_of(&planner::zone()).unwrap_or_default() } else { typed }
}

/// What is known, if it still says something about now.
pub fn now() -> Option<Rc<Weather>> {
    let on = settings::with(|settings| settings.weather);
    NOW.with_borrow(Clone::clone).filter(|one| on && one.knows(when::now()))
}

/// Trial only: from now on the weather is this.
pub fn pretend(air: weather::Air, degrees: f64) {
    NOW.set(Some(Rc::new(Weather::invented(when::now(), air, degrees))));
    crate::brief::weathered();
}

/// Sends a request and hands the answer to the thread of the window. An answer that is no good is none.
fn send(request: Request, then: impl FnOnce(Option<Vec<u8>>) + Send + 'static) {
    SEND.with(|send| send.get_or_init(|| Box::new(net::sender()))(request, Box::new(move |reply| {
        let answer = match reply { Reply::Answer(200, bytes) => Some(bytes), _ => None };
        DispatchQueue::main().exec_async(move || then(answer));
    })));
}

/// Looks after the weather, if that is due. `brief` hears of it when there is something new.
pub fn look() {
    let (time, name) = (when::now(), city());
    // A trial works with invented mail, and asks nobody anything.
    if !settings::with(|settings| settings.weather) || name.is_empty() || crate::option("--data").is_some() {
        return;
    }
    let known = settings::with(|settings| (settings.city_found.0 == name).then(|| settings.city_found.1.clone()));
    let is_same = known.as_ref().is_some_and(|city| NOW.with_borrow(|now| now.as_ref().is_some_and(|now| now.city == *city)));
    let is_new = WANTED.with_borrow(|wanted| *wanted != name);
    if !is_new && time < ASKED.get().saturating_add(if is_same { FRESH } else { AGAIN }) {
        return;
    }
    ASKED.set(time);
    WANTED.set(name.clone());
    match known {
        Some(city) => ask(city),
        None => find(&name.clone(), move |found| if let Some(city) = found.into_iter().next() {
            settings::change(|settings| settings.city_found = (name, city.clone()));
            ask(city);
        }),
    }
}

fn ask(city: City) {
    send(weather::ask(&city), move |answer| {
        if let Some(new) = answer.and_then(|answer| weather::read(&city, &answer, when::now())) {
            NOW.set(Some(Rc::new(new)));
            crate::brief::weathered();
        }
    });
}

/// The cities with this name.
fn find(name: &str, then: impl FnOnce(Vec<City>) + Send + 'static) {
    let zone = planner::zone();
    send(weather::search(name), move |answer| then(answer.map(|answer| weather::cities(&answer, &zone)).unwrap_or_default()));
}

/// The person wants the weather, or does not want it any more, or that of another city.
pub fn renew() {
    ASKED.set(0);
    NOW.set(None);
    if crate::brief::is_shown() {
        look();
    }
    crate::brief::weathered();
}

/// The person types the name of a city. When they stop for a moment, it is looked for, and Settings says which one was found.
pub fn typed() {
    thread_local! { static TURN: Cell<u32> = const { Cell::new(0) } }
    let turn = TURN.get() + 1;
    TURN.set(turn);
    crate::later(900, move || if TURN.get() == turn {
        let name = city();
        if name.is_empty() || crate::option("--data").is_some() {
            return crate::prefs::found("");
        }
        find(&name.clone(), move |all| {
            // They may have gone on typing in the meantime.
            if city() != name {
                return;
            }
            let Some(one) = all.into_iter().next() else { return crate::prefs::found("There is no city with this name, or no internet") };
            crate::prefs::found(&one.whole());
            settings::change(|settings| settings.city_found = (name, one));
            renew();
        });
    });
}

/// The symbol for it.
pub fn icon(kind: Kind, is_night: bool) -> Pick {
    match (kind, is_night) {
        (Kind::Clear, false) => |i| &i.sun,
        (Kind::Clear, true) => |i| &i.moon,
        (Kind::Fair, false) => |i| &i.fair,
        (Kind::Fair, true) => |i| &i.fair_night,
        (Kind::Cloud, _) => |i| &i.cloud,
        (Kind::Wind, _) => |i| &i.wind,
        (Kind::Fog, _) => |i| &i.fog,
        (Kind::Rain, _) => |i| &i.rain,
        (Kind::Snow, _) => |i| &i.snow,
        (Kind::Storm, _) => |i| &i.storm,
    }
}

/// The colour of that symbol, in a light or a dark window.
pub fn tint(kind: Kind, dark: bool) -> u32 {
    match kind {
        Kind::Clear | Kind::Fair => if dark { 0xffd27a } else { 0xc96a08 },
        Kind::Rain | Kind::Snow | Kind::Storm => if dark { 0x9cc4ff } else { 0x2468dd },
        Kind::Cloud | Kind::Wind | Kind::Fog => if dark { 0xf5f5f8 } else { 0x1c1a1e },
    }
}
