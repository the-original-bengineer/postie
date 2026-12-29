//! `--tour <folder> --album postie`: what this version adds to the original, with the invented mail of `trial/src/album.rs`, an invented calendar and an invented company.
//! The pictures say what a check without a Mac cannot: whether it looks as it should.
use agenda::book::Book;
use agenda::staff::{Mate, Staff};
use agenda::{Answer, Calendar, Event, Guest};
use agent::claude::Said;
use engine::when;

use super::*;
use crate::side::{self, Side};
use crate::{calls, card, claude, client, hover, mates, missed, needs, papers, plan, planner, quick, recorder, start, stead, waits, week};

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
    // The tour clicks this event in the visible working day, even on an overnight run.
    let now = when::now();
    let soon = when::by_clock(now, (when::minute(now).div_ceil(15) * 15 + 15).clamp(9 * 60 + 30, 17 * 60));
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
    let hold = |day: i32, hour: u32, minute: u32| Event { is_mine: true, ..event(agenda::HOLD_TITLE, at(day, hour, minute), 60, ANA, Answer::Yes, &[]) };
    events.extend([hold(monday + 1, 16, 0), hold(monday + 2, 10, 0), hold(monday + 4, 9, 30)]);
    events.sort_by_key(|one| one.start);
    let mut book = Book { calendars, events, from: at(-30, 0, 0), till: at(60, 0, 0), ..Book::default() };
    for one in &book.calendars {
        book.coverage.entry(one.account.clone()).or_default().insert(one.id.clone(), (book.from, book.till));
    }
    let rule = agenda::series::Rule { lines: vec!["RRULE:FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR".into()], start: at(-30, 9, 0) };
    book.rules.entry(ANA.into()).or_default().insert("standup".into(), rule);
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
        Some(event) => {
            // RSVP controls are for an upcoming invitation, even if the visible work day has ended.
            let start = when::now() + 900;
            let upcoming = Event { start, end: start + (event.end - event.start), ..event.clone() };
            quick::event(mtm, &upcoming)
        }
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

/// Has an agent write a draft for the open conversation, on the way that every agent takes.
fn writes() {
    let (mut dir, open) = (std::path::PathBuf::new(), crate::agents::before().open);
    crate::with_mails(|mails| dir = mails.dir().into());
    let given = json!({ "reply_to": open, "body": "Hi Laura,\n\nThe uncoated paper is fine, and I like the darker green for the cover. I will send you the last page on Friday.\n\nCould you tell the printer that we need [120 or 150?] copies?" });
    let asked = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "write_draft", "arguments": given } }).to_string();
    _ = std::thread::spawn(move || agent::talk::run(&dir, agent::Reach::All, std::io::Cursor::new(asked), std::io::sink()));
}

/// What comes from a helper while it works.
fn uses(tool: &str) -> Vec<Said> {
    vec![Said::Using(tool.into())]
}

pub fn steps() -> Vec<Step> {
    vec![
        ("dress", dress, Late(|| { let mut all = false; with_window(|w| all = w.list.len() > 20); all }), Nothing),
        ("mail", || first_of("winter menu"), Late(|| !mails().is_empty()), Main),
        ("a word about what was done", || crate::toast::show("Three conversations archived", Some(("Undo", Box::new(|| ()))), 60.0), Here(|| crate::toast::window().is_some()), Main),
        ("another one after it", || crate::toast::show("Marked as done", Some(("Undo", Box::new(|| ()))), 60.0), Here(|| crate::toast::window().is_some()), Main),
        ("without the sidebar", || { crate::toast::hide(); with_window(|w| w.header.run(crate::header::Do::Sidebar)); }, Here(|| crate::toast::window().is_none()), Main),
        ("my day beside the mail", || { with_window(|w| w.header.run(crate::header::Do::Sidebar)); side::toggle(Side::Day); }, Here(|| true), Main),
        ("claude beside the mail", || { side::toggle(Side::Day); side::toggle(Side::Claude); }, Here(|| true), Main),
        ("the panel for an open mail", claude::pretend, Late(|| claude::told().contains("say yes") && claude::told().contains("with this mail")), Main),
        ("claude reads", || claude::play(Some("Say yes"), uses("read_conversation")), Here(|| true), Main),
        ("claude thinks", || claude::play(None, uses("free_times")), Here(|| true), Main),
        ("claude writes", || { claude::play(None, uses("write_draft")); writes(); }, Late(|| agent::desk::latest().0 > 0), Main),
        ("a draft on a card", || claude::play(None, vec![Said::Text("Here it is. I left a gap where only you know the number of copies.".into()), Said::Done]), Late(|| claude::told().contains("open and send")), Main),
        ("a draft on a card in the dark", || theme("dark"), Here(|| crate::draw::themed(|t| t.dark)), Main),
        ("which model answers", || { theme("light"); claude::card(); }, Late(|| { let told = start::choose("nothing"); told.contains("opus") && told.contains("how hard") }), Main),
        ("another model", || _ = start::choose("Opus"), Late(|| claude::taste(agent::Helper::Claude).model == "opus"), Main),
        ("it thinks less", || start::slide(0), Late(|| claude::taste(agent::Helper::Claude).effort == "low"), Main),
        ("it thinks harder", || start::slide(2), Late(|| claude::taste(agent::Helper::Claude).effort == "high"), Main),
        ("the panel without a mail", || { start::close(); theme("light"); with_window(|w| w.reader.close(None)); claude::begin(); }, Late(|| claude::told().contains("ask about your mail") && claude::told().contains("what needs me today")), Main),
        ("the same panel in the dark", || theme("dark"), Here(|| crate::draw::themed(|t| t.dark)), Main),
        ("mail in the dark", || { prefs::choose(|settings| settings.agents = false); side::toggle(Side::Claude); first_of("winter menu"); }, Here(|| crate::draw::themed(|t| t.dark)), Main),
        ("needs you by time", || { theme("light"); with_window(|w| w.places.choose(Place { account: None, folder: Folder::Needs })); }, Late(|| stead::is(stead::What::Needs) && ["Thursday's call", "Messestand", "Forty more", "olive oil", "Dinner"].iter().all(|words| needs::told().contains(words))), Main),
        ("an answer that is open", || needs::pretend("Forty more"), Here(|| stead::is(stead::What::Needs)), Main),
        ("needs you side by side", || stead::choose("Side by side"), Here(|| stead::is(stead::What::Needs)), Main),
        ("the same in the dark", || theme("dark"), Here(|| crate::draw::themed(|t| t.dark)), Main),
        ("what can leave the inbox", || { theme("light"); stead::choose("By time"); stead::clear_out(); }, Late(|| stead::is(stead::What::Needs) && needs::is_looking()), Main),
        ("a batch that is open", || stead::choose("Invitations"), Here(needs::is_looking), Main),
        ("the same page in the dark", || theme("dark"), Here(|| crate::draw::themed(|t| t.dark)), Main),
        ("follow up", || { theme("light"); needs::look_through(false); with_window(|w| w.places.choose(Place { account: None, folder: Folder::Waits })); }, Late(|| stead::is(stead::What::Waits)), Main),
        ("a nudge that is open", || waits::pretend(""), Here(|| stead::is(stead::What::Waits)), Main),
        ("the same nudge in the dark", || theme("dark"), Here(|| crate::draw::themed(|t| t.dark)), Main),
        ("all clients", || { theme("light"); needs::look_through(false); with_window(|w| w.places.choose(Place { account: None, folder: Folder::Clients })); }, Late(|| stead::is(stead::What::Client) && client::told() > 2), Main),
        ("all clients as cards", || client::show_as(1), Late(|| stead::is(stead::What::Client) && client::chosen().is_none()), Main),
        ("all clients in a list", || client::show_as(2), Late(|| stead::is(stead::What::Client) && client::chosen().is_none()), Main),
        ("the weeks with all clients", || client::show_as(3), Late(|| stead::is(stead::What::Client) && client::chosen().is_none()), Main),
        ("one client", || { client::show_as(0); client::open("chenandmoss.example"); }, Late(|| stead::is(stead::What::Client) && client::has_files()), Main),
        ("what was agreed with a client", client::pretend, Late(|| !agent::agreed::of(&brief::dir(), "chenandmoss.example").entries.is_empty()), Main),
        ("the client in the dark", || theme("dark"), Here(|| crate::draw::themed(|t| t.dark)), Main),
        ("everything with one client in time", || { theme("light"); client::show_as(1); }, Late(|| stead::is(stead::What::Client) && client::chosen().is_some()), Main),
        ("files with one client", || client::show_as(2), Late(|| stead::is(stead::What::Client) && client::chosen().is_some()), Main),
        ("clients who are quiet", || { client::show_as(0); with_window(|w| w.header.search("")); missed::pretend(&[("casaoliva.example", 23, 6.0), ("weber-messebau.example", 41, 12.0)]); }, Late(|| stead::is(stead::What::Client) && client::chosen().is_none() && !missed::all().is_empty()), Main),
        ("all files", || { with_window(|w| w.places.choose(Place { account: None, folder: Folder::Files })); }, Late(|| stead::is(stead::What::Files) && papers::told().1 > 1), Main),
        ("a look at a file", || papers::pretend("contract"), Late(|| stead::is(stead::What::Files) && papers::has_look()), Main),
        ("that file opened", || papers::open_first("contract"), Late(crate::files::shows_one), Main),
        ("the file closed again", crate::files::stop_looking, Here(|| !crate::files::looks()), Nothing),
        ("all files by date", || { papers::close_look(); papers::show(1); }, Late(|| stead::is(stead::What::Files)), Main),
        ("all files in a list", || papers::show(2), Late(|| stead::is(stead::What::Files)), Main),
        ("only contracts in the dark", || { papers::show(0); stead::choose("Contracts"); theme("dark"); }, Here(|| crate::draw::themed(|t| t.dark)), Main),
        ("all calls", || { theme("light"); stead::choose("All"); with_window(|w| w.header.search("")); calls::pretend(); with_window(|w| w.places.choose(Place { account: None, folder: Folder::Calls })); }, Late(|| stead::is(stead::What::Calls) && calls::told().0 > 2), Main),
        ("a call that is written up", || calls::open(calls::told().1), Late(|| stead::is(stead::What::Calls)), Main),
        ("the words behind a line of it", || stead::choose("ask the workshop"), Late(|| stead::is(stead::What::Calls)), Main),
        ("ways to share it", || stead::choose("Share"), Here(calls::is_shared), Cards),
        ("what was said in it", || calls::turn_to(1), Late(|| stead::is(stead::What::Calls)), Main),
        ("the call in the dark", || theme("dark"), Here(|| crate::draw::themed(|t| t.dark)), Main),
        ("my notes of a call", || { theme("light"); calls::turn_to(2); }, Late(|| stead::is(stead::What::Calls)), Main),
        ("a call on the page of its client", || { calls::turn_to(0); client::open("chenandmoss.example"); }, Late(|| stead::is(stead::What::Client) && client::chosen().is_some()), Main),
        ("a call goes on", || recorder::pretend(calls::live().map(|call| (call, recorder::Stage::Records, 754.0))), Here(|| visible_window(hover::is_bar).is_some()), Of::Window(hover::is_bar)),
        ("notes beside a call", || (), Here(|| visible_window(hover::is_notes).is_some()), Of::Window(hover::is_notes)),
        ("a question in the middle of it", || hover::ask::pretend("What did I miss?", ""), Here(hover::ask::is_working), Of::Window(hover::is_notes)),
        ("what came back", || hover::ask::pretend("What did I miss?", "**Laura asked you for the price in writing.**\n- They take the thicker paper, for $240 more (#1798413456@221)\n- The allergens go on the back"), Here(|| !hover::ask::is_working()), Of::Window(hover::is_notes)),
        ("a call that is over", || recorder::pretend(calls::live().map(|call| (call, recorder::Stage::Writes, 754.0))), Here(|| visible_window(hover::is_bar).is_some()), Of::Window(hover::is_bar)),
        ("no call any more", || recorder::pretend(None), Here(|| visible_window(hover::is_bar).is_none()), Nothing),
        ("the week", || { theme("light"); week::open(); }, Here(week::is_shown), Main),
        ("mail over an hour", || week::hold(true), Here(week::is_shown), Main),
        ("an event", || { week::hold(false); week::choose("Cover"); }, Here(card::is_open), Cards),
        ("its guests", || card::choose("6 of"), Here(card::is_open), Cards),
        ("an invitation without an answer", || { card::close(); week::choose("Paper"); }, Here(card::is_open), Cards),
        ("right clicks", || { card::close(); println!("on an event: {}\non an hour: {}\nfor mail on an hour: {}", offers("Cover"), offers("nothing"), dropped()); }, Here(|| offers("Cover").contains("Not Going") && offers("nothing").contains("New Event at 20:00")), Nothing),
        ("colleagues", mates::open, Here(|| mates::told(None) > 1), Cards),
        ("everybody at the company", || { company(); if mates::told(None) == 0 { mates::open(); } else { mates::arrived(); } }, Here(|| mates::told(None) > 11), Cards),
        ("one of them", || { if mates::told(None) == 0 { mates::open(); } _ = mates::told(Some("des")); }, Here(|| mates::told(None) == 3), Cards),
        ("a new event", || { mates::close(); week::draw(2, 18 * 60, 19 * 60); }, Late(|| visible_window(plan::is_it).is_some()), Of::Window(plan::is_it)),
        ("where it would stand", || plan::type_in("Dinner with Laura 6pm for 90 min"), Here(|| week::haunted().contains("Dinner")), Main),
        ("the week in the dark", || { plan::shut(); theme("dark"); }, Here(|| crate::draw::themed(|t| t.dark)), Main),
        ("the brief", || { theme("light"); mail(); brief::pretend(Some(at(0, 10, 0))); brief::open(); }, Here(|| is_day("Good ")), Main),
        ("the brief in the rain", || weather::pretend(Air { cloud: 0.8, rain: 0.6, wind: 0.3, ..Air::default() }, 17.0), Here(brief::is_shown), Main),
        ("the brief in a storm", || weather::pretend(Air { cloud: 1.0, rain: 0.9, wind: 0.7, thunder: 1.0, ..Air::default() }, 19.0), Here(brief::is_shown), Main),
        ("the brief in a small window", || { weather::pretend(Air { cloud: 0.1, ..Air::default() }, 26.0); with_window(|w| w.window.setContentSize(NSSize::new(960.0, 620.0))); }, Here(brief::is_shown), Main),
        ("the brief in the dark", || { with_window(|w| w.window.setContentSize(NSSize::new(1440.0, 880.0))); theme("dark"); }, Here(brief::is_shown), Main),
        ("the end of the day", || { theme("light"); weather::pretend(Air { cloud: 0.3, ..Air::default() }, 19.0); brief::pretend(Some(at(0, 19, 10))); }, Late(|| is_day("That was your day") && brief::told(None).contains("you promised")), Main),
        ("a promise that is done", || brief::press("Done: "), Late(|| brief::told(None).contains("promises kept")), Main),
        ("the end of the day in the dark", || theme("dark"), Here(|| is_day("That was your day")), Main),
        ("the end of the week", || { theme("light"); brief::pretend_friday(true); }, Late(|| is_day("That was your week") && brief::told(None).contains("still open")), Main),
        ("the look in the settings", || { brief::pretend(None); theme("light"); mail(); prefs::open(Tab::Appearance, None); }, Late(|| visible_window(prefs::is_it).is_some()), Of::Window(prefs::is_it)),
        ("the look before", || { shut(); prefs::choose(|settings| settings.look = "classic".into()); first_of("winter menu"); }, Here(|| !settings::is_sky()), Main),
    ]
}
