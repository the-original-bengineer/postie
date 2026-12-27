//! `--tour <folder> --album postie`: what this version adds to the original, with the invented mail of `trial/src/album.rs`, an invented calendar and an invented company.
//! The pictures say what a check without a Mac cannot: whether it looks as it should.
use agenda::book::Book;
use agenda::staff::{Mate, Staff};
use agenda::{Answer, Calendar, Event, Guest};
use engine::when;

use super::*;
use crate::side::{self, Side};
use crate::{card, clear, client, mates, plan, planner, quick, stead, week};

const ANA: &str = "ana@studionorte.example";

/// Who comes: name, address, and what they have said.
type Who = (&'static str, &'static str, Answer);
const LAURA: Who = ("Laura Chen", "laura@chenandmoss.example", Answer::Yes);
const TOMAS: Who = ("Tomas Moss", "tomas@chenandmoss.example", Answer::Yes);
const HANNAH: Who = ("", "hannah@chenandmoss.example", Answer::Open);
const BRAM: Who = ("Bram de Wit", "bram@cafedewit.example", Answer::Maybe);
const JOAO: Who = ("Jo\u{e3}o Lima", "joao@studionorte.example", Answer::Yes);
const MEI: Who = ("Mei Sato", "mei@studionorte.example", Answer::No);
const PAUL: Who = ("Paul Adler", "paul@studionorte.example", Answer::Yes);

/// The day from today on, by the clock of the person.
fn at(days: i32, hour: u32, minute: u32) -> u32 {
    when::by_clock(when::midnight(when::now(), -days), hour * 60 + minute)
}

fn event(title: &str, start: u32, minutes: u32, calendar: &str, said: Answer, all: &[Who]) -> Event {
    let is_mine = said == Answer::Yes && all.first().is_none_or(|first| first.1.ends_with("studionorte.example"));
    let mut guests: Vec<Guest> = all.iter().enumerate().map(|(n, who)| Guest { name: who.0.into(), address: who.1.into(), said: who.2, is_host: n == 0 && !is_mine, ..Guest::default() }).collect();
    if !guests.is_empty() {
        guests.push(Guest { name: "Ana Reyes".into(), address: ANA.into(), said, is_me: true, is_host: is_mine, ..Guest::default() });
    }
    Event {
        account: ANA.into(), calendar: calendar.into(), id: format!("{title}{start}"), title: title.into(), start, end: start + minutes * 60, guests, said, is_mine, may_change: is_mine,
        host: if is_mine { ANA.into() } else { all.first().map(|who| who.1.into()).unwrap_or_default() },
        call: if all.len() > 1 { "https://meet.google.com/abc-defg-hij".into() } else { String::new() }, page: "https://calendar.google.com/x".into(), ..Event::default()
    }
}

/// A week as somebody with a small studio has it.
fn calendar() {
    let one = |id: &str, name: &str, color: u32| Calendar { account: ANA.into(), id: id.into(), name: name.into(), color, may_write: true, shown: true, ..Calendar::default() };
    let calendars = vec![
        Calendar { is_main: true, ..one(ANA, ANA, 0x9f_db_e3) }, one("workshop", "Workshop", 0xe6_7c_73),
        Calendar { may_write: false, ..one("holidays", "Holidays", 0x0b_80_43) },
        Calendar { is_guest: true, may_write: false, ..one(JOAO.1, JOAO.0, 0x8e_24_aa) },
    ];
    let soon = when::now().div_ceil(900) * 900 + 900;
    let mut events = vec![Event {
        about: "Hi all,\n\n\n\nPlease bring the proof of page four, and say if the uncoated paper is fine.\n\nThanks,\nLaura".into(), series: "cover".into(), place: "Studio, second floor".into(),
        ..event("Cover for the winter menu", soon, 45, ANA, Answer::Yes, &[LAURA, TOMAS, HANNAH, BRAM, PAUL, MEI, JOAO])
    }];
    // The week that the calendar shows, whatever day it begins with on this Mac.
    let monday = -(agenda::grid::week(when::now(), week::first()).abs_diff(when::midnight(when::now(), 0)) as i32 / 86_400) + i32::from(week::first() == 0);
    for day in monday..monday + 7 {
        let n = day - monday;
        if n < 5 && day != 0 {
            events.push(Event { series: "standup".into(), ..event("Studio standup", at(day, 9, 0), 15, ANA, Answer::Yes, &[JOAO, MEI, PAUL]) });
        }
        match n {
            0 => events.push(event("Paper samples", at(day, 11, 0), 60, ANA, Answer::Open, &[LAURA, TOMAS])),
            1 => events.extend([event("Print run", at(day, 10, 0), 150, "workshop", Answer::Yes, &[]), event("Call with Bram", at(day, 14, 0), 30, ANA, Answer::Yes, &[BRAM])]),
            2 => events.push(event("Lunch with Lucia", at(day, 12, 30), 60, ANA, Answer::Yes, &[])),
            3 => events.extend([event("Proofs", at(day, 15, 0), 60, ANA, Answer::Maybe, &[LAURA, HANNAH]), event("Cut the cards", at(day, 15, 30), 90, "workshop", Answer::Yes, &[])]),
            4 => events.push(Event { whole_day: true, start: at(day, 0, 0), end: at(day + 1, 0, 0), ..event("Midwinter fair", at(day, 0, 0), 60, "holidays", Answer::Yes, &[]) }),
            _ => {}
        }
        if n < 4 {
            events.push(Event { is_veiled: true, ..event("Busy", at(day, 13, 0), 90, JOAO.1, Answer::Yes, &[]) });
        }
    }
    // Three times that were offered to Bram, and wait for his answer.
    let hold = |day: i32, hour: u32, minute: u32| Event { is_mine: true, ..event("Hold for Bram: Times for the tasting", at(day, hour, minute), 60, ANA, Answer::Yes, &[]) };
    events.extend([hold(monday + 1, 16, 0), hold(monday + 2, 10, 0), hold(monday + 4, 9, 30)]);
    events.sort_by_key(|one| one.start);
    let mut book = Book { calendars, events, from: at(-30, 0, 0), till: at(60, 0, 0), ..Book::default() };
    book.colleagues.push((ANA.into(), JOAO.1.into()));
    book.names.insert(JOAO.1.into(), JOAO.0.into());
    planner::pretend(book, Staff::default());
}

/// Everybody at the studio, as the directory has them.
fn company() {
    let mut staff = Staff::default();
    let all = [(JOAO.0, "joao", "Printer"), (MEI.0, "mei", "Designer"), (PAUL.0, "paul", "Workshop"), ("Alma Ruiz", "alma", "Accounts"), ("Dora Klein", "dora", "Designer"), ("Emil Novak", "emil", "Binding"), ("Greta Holm", "greta", "Shop"), ("Hugo Baptista", "hugo", "Shop"), ("Iris Lund", "iris", "Designer"), ("Karim Aziz", "karim", "Printer"), ("Lena Vogt", "lena", "Office"), ("Noor Bakker", "noor", "Photos")];
    staff.fill(ANA, all.into_iter().map(|(name, address, role)| Mate { name: name.into(), address: format!("{address}@studionorte.example"), role: role.into(), photo: String::new() }).collect(), when::now());
    planner::pretend((*planner::book()).clone(), staff);
}

fn dress() {
    settings::change(|settings| (settings.look, settings.weather) = ("sky".into(), true));
    settings::change(|settings| _ = settings.accounts.insert(ANA.into(), settings::Own { name: "Studio".into(), sender: "Ana Reyes".into(), ..settings::Own::default() }));
    weather::pretend(Air { cloud: 0.25, ..Air::default() }, 21.0);
    calendar();
    crate::settle();
    with_window(|w| w.window.setContentSize(NSSize::new(1440.0, 880.0)));
}

/// What the menu of a right click has, one word after the other.
fn offers(title: &str) -> String {
    let mtm = MainThreadMarker::new().expect("steps run on the main thread");
    let menu = match planner::book().events.iter().find(|one| one.title.starts_with(title)) {
        Some(event) => quick::event(mtm, event),
        None => quick::hour(mtm, when::midnight(when::now(), 0), 20 * 60, || ()),
    };
    menu.itemArray().to_vec().iter().map(|item| item.title().to_string()).collect::<Vec<_>>().join(" | ")
}

/// What mail that is dropped on an hour can become.
fn dropped() -> String {
    let mtm = MainThreadMarker::new().expect("steps run on the main thread");
    let mut first = vec![];
    with_window(|w| first.extend(w.list.mail(0)));
    let wish = plan::of_mails(&first, at(1, 10, 0), at(1, 10, 30));
    let menu = wish.map(|wish| quick::dropped(mtm, wish, (crate::draw::rect(0.0, 0.0, 1.0, 1.0), NSView::new(mtm))));
    menu.map(|menu| menu.itemArray().to_vec().iter().map(|item| item.title().to_string()).collect::<Vec<_>>().join(" | ")).unwrap_or_default()
}

fn mail() {
    with_window(|w| { w.header.search(""); w.places.choose(START); });
}

fn is_day(hello: &str) -> bool {
    brief::is_shown() && brief::told(None).contains(hello)
}

pub fn steps() -> Vec<Step> {
    vec![
        ("dress", dress, Late(|| { let mut all = false; with_window(|w| all = w.list.len() > 20); all }), Nothing),
        ("the week", || { theme("light"); week::open(); }, Here(week::is_shown), Main),
        ("a new event", || week::draw(2, 18 * 60, 19 * 60), Here(other), Front),
        ("a new event a little later", || (), Late(|| { std::thread::sleep(std::time::Duration::from_millis(40)); other() }), Front),
        ("typed", || crate::plan::type_in("Lunch with Laura thu 1pm"), Here(other), Front),
    ]
}
