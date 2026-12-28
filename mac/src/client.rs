//! Everything with one client on one page: what is open between them and the person, the meetings, the people there and the files that went back and forth. The list beside it has
//! their mail. Before one is chosen the page lists all clients. `engine::firms` works out who they are, and nothing here needs an agent.
use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Arc;

use agenda::{Event, Wish, day};
use agent::agreed::{self, Entry};
use dispatch2::{DispatchQueue, MainThreadBound};
use engine::firms::{self, Firm};
use engine::index::Row;
use engine::place::Folder;
use engine::when;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_core_foundation::CGRect;
use objc2_core_graphics::CGColor;

use crate::button::{Button, Pick, Style};
use crate::draw::{Font, Pen, Theme, rect, rgb, rgba, themed};
use crate::forms::{Form, Page};
use crate::mails::Told;
use crate::spark::{self, Play};
use crate::stead::{self, What};
use crate::{card, claude, composer, faces, grouped, icons, missed, panes, papers, plan, planner, settings, toast, week, with_mails, with_window};

const SIDE: f64 = 28.0;
const WIDEST: f64 = 680.0;
const CARD: f64 = 64.0;
const LINE: f64 = 46.0;
const FACE: f64 = 32.0;
const BUTTON: f64 = 30.0;
/// So many of each are on the page of one client, and so many clients on the page of all.
const OPEN: usize = 8;
const PEOPLE: usize = 8;
const FILES: usize = 8;
const COMING: usize = 3;
const SETTLED: usize = 8;
const MOST: usize = 80;
/// Between them and the person, and between the person and them.
const YOURS: u32 = 0xe8_8a_1c;
const THEIRS: u32 = 0x3f_7f_e8;
/// Nobody has heard from them.
const QUIET: u32 = 0x8a_55_d8;

#[derive(Default)]
struct State {
    all: Arc<Vec<Firm>>,
    known: bool,
    asked: bool,
    /// What waits for the person, and what they wait for.
    needs: Vec<Row>,
    waits: Vec<Row>,
    /// The client on the page, all mails with them, and the files among these.
    place: String,
    mails: HashSet<u32>,
    files: Vec<(u32, u32, String, String)>,
    /// The person gives this client another name right now.
    renames: String,
    /// The client of whom everything that was agreed is shown.
    unfolds: String,
}

thread_local! {
    /// Where the page would lie over the list: the client whose mail the person wants to see instead.
    static MAIL_OF: RefCell<Option<String>> = const { RefCell::new(None) };
    static STATE: RefCell<State> = RefCell::default();
}

/// The place that the search in the toolbar asks for.
pub fn chosen() -> Option<String> {
    let mut typed = String::new();
    with_window(|w| typed = w.header.typed());
    typed.trim().strip_prefix("with:").filter(|place| !place.is_empty() && !place.contains(char::is_whitespace)).map(str::to_string)
}

/// Whether there is anything to show.
pub fn has_words() -> bool {
    STATE.with_borrow(|state| state.known && !state.all.is_empty())
}

/// Opens the page of this client.
pub fn open(place: &str) {
    let text = firms::search(place);
    with_window(|w| {
        if w.place().folder != Folder::Clients {
            w.places.choose(crate::mails::Place { account: None, folder: Folder::Clients });
        }
        w.reader.close(None);
        w.header.search(&text);
    });
    stead::renew();
}

/// Asks the engine what there is now. The page changes only when that is something else than before.
pub fn want() {
    if STATE.with_borrow_mut(|state| std::mem::replace(&mut state.asked, true)) {
        return;
    }
    with_mails(|mails| {
        mails.owed(|needs, waits| DispatchQueue::main().exec_async(move || {
            let key = |rows: &[Row]| rows.iter().map(|row| (row.mail, row.count)).collect::<Vec<_>>();
            let is_new = STATE.with_borrow_mut(|state| {
                let is_new = key(&state.needs) != key(&needs) || key(&state.waits) != key(&waits);
                (state.needs, state.waits) = (needs, waits);
                is_new
            });
            if is_new {
                stead::renew();
            }
        }));
        mails.clients(|all| DispatchQueue::main().exec_async(move || {
            let is_new = STATE.with_borrow_mut(|state| {
                state.asked = false;
                let is_new = !state.known || state.all != all;
                (state.all, state.known) = (all, true);
                is_new
            });
            if is_new {
                stead::renew();
            }
        }));
    });
    missed::want();
    let Some(place) = chosen() else { return };
    with_mails(|mails| mails.look(&firms::search(&place), None, move |found| DispatchQueue::main().exec_async(move || {
        let found_set: HashSet<u32> = found.iter().copied().collect();
        if STATE.with_borrow(|state| state.place == place && state.mails == found_set) {
            return;
        }
        let mut files = vec![];
        with_mails(|mails| files = mails.files_among(&found, FILES));
        STATE.with_borrow_mut(|state| (state.place, state.mails, state.files) = (place, found_set, files));
        stead::renew();
    })));
}

/// The clients whom the person wants to see first come first, each with the name that the person has for it.
pub fn in_order(all: &[Firm]) -> Vec<Firm> {
    let first = settings::with(|settings| settings.clients_first.clone());
    let mut all: Vec<Firm> = all.iter().map(named).collect();
    all.sort_by_key(|firm| !first.contains(&firm.place));
    all
}

pub fn named(firm: &Firm) -> Firm {
    let own = settings::with(|settings| settings.client_names.get(&firm.place).cloned()).filter(|name| !name.trim().is_empty());
    Firm { name: own.unwrap_or_else(|| firm.name.clone()), ..firm.clone() }
}

pub fn is_with(event: &Event, place: &str) -> bool {
    event.others().any(|guest| firms::place(&guest.address).as_deref() == Some(place)) || firms::place(&event.host).as_deref() == Some(place)
}

/// The meetings with this client: those that come, and the last one that was.
fn meetings(place: &str) -> (Vec<Event>, Option<Event>) {
    let (book, now) = (planner::book(), when::now());
    let mut all: Vec<Event> = book.events.iter().filter(|event| !event.is_veiled && event.said != agenda::Answer::No && is_with(event, place)).cloned().collect();
    all.sort_by_key(|event| event.start);
    all.dedup_by(|a, b| a.uid == b.uid && !a.uid.is_empty() && a.start == b.start);
    let last = all.iter().rev().find(|event| event.end <= now).cloned();
    (all.into_iter().filter(|event| event.end > now).take(COMING).collect(), last)
}

/// Puts it all on the page.
pub fn fill(page: &Page) {
    let form = Form::new(page);
    let room = (page.frame().size.width - 2.0 * SIDE).clamp(200.0, WIDEST);
    let x = ((page.frame().size.width - room) / 2.0).max(SIDE);
    let end = match chosen() {
        Some(place) => one(&form, &place, x, room),
        None => everybody(&form, x, room),
    };
    page.end(end + 24.0);
}

pub fn text(form: &Form, area: CGRect, words: &str, paint: impl Fn(&Pen, &Theme, CGRect, &str) + 'static) {
    form.known(words, area);
    let words = words.to_string();
    form.paint(area, move |pen, t, area| paint(pen, t, area, &words));
}

pub fn grey(form: &Form, area: CGRect, words: &str) {
    text(form, area, words, |pen, t, area, words| _ = pen.text(&t.note, &t.grey, words, area.origin.x, area.origin.y, area.size.height, area.size.width));
}

fn centre(pen: &Pen, font: &Font, color: &CGColor, words: &str, area: CGRect) {
    pen.text(font, color, words, area.origin.x + (area.size.width - font.width(words)) / 2.0, area.origin.y, area.size.height, area.size.width);
}

/// The logo of a company, or its first letter.
pub fn logo(form: &Form, firm: &Firm, area: CGRect) {
    let (address, name) = (firm.people.first().map(|one| one.address.clone()).unwrap_or_default(), firm.name.clone());
    form.paint(area, move |pen, t, area| match faces::firm(&address) {
        Some(face) => pen.face(&face, area, &t.line),
        None => {
            let (letter, colors) = engine::names::picture(&name, &address);
            pen.gradient(area, colors.0, (colors.1, 1.0), true, false, 1.0);
            centre(pen, if area.size.width > 40.0 { &t.subject } else { &t.initial }, &t.on_accent, &letter, area);
        }
    });
}

pub fn plural(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{} {one}s", grouped(n as u64)) }
}

fn everybody(form: &Form, x: f64, room: f64) -> f64 {
    let (all, needs, waits) = STATE.with_borrow(|state| (state.all.clone(), state.needs.clone(), state.waits.clone()));
    let all = in_order(&all);
    let mut y = 30.0;
    text(form, rect(x, y, room, 28.0), "Clients", |pen, t, area, words| _ = pen.text(&t.subject, &t.text, words, area.origin.x, area.origin.y, 28.0, area.size.width));
    grey(form, rect(x, y + 32.0, room, 18.0), "The companies that you write with, the closest first.");
    y += 68.0;
    // Which company each open conversation is with.
    let places = |rows: &[Row]| -> Vec<String> {
        let mut all = vec![];
        with_mails(|mails| all.extend(rows.iter().filter_map(|row| firms::place(&mails.told(*row)?.address))));
        all
    };
    let (needs, waits) = (places(&needs), places(&waits));
    let first = settings::with(|settings| settings.clients_first.clone());
    for firm in all.iter().take(MOST) {
        let count = |all: &[String]| all.iter().filter(|place| **place == firm.place).count();
        let (yours, theirs, is_first) = (count(&needs), count(&waits), first.contains(&firm.place));
        let next = meetings(&firm.place).0.into_iter().next();
        let mut about = vec![];
        if let Some(event) = &next {
            about.push(format!("Next: {}", when::in_mail(event.start, when::now())));
        }
        about.push(format!("Last mail {}", when::in_list(firm.last, when::now())));
        let about = about.join(" \u{b7} ");
        let quiet = missed::of(&firm.place);
        form.paint(rect(x, y, room, CARD), |pen, t, area| pen.round(area, 14.0, &t.field));
        logo(form, firm, rect(x + 14.0, y + (CARD - 38.0) / 2.0, 38.0, 38.0));
        let mut end = x + room - 34.0;
        for (n, words, color) in [(theirs, "for them", THEIRS), (yours, "for you", YOURS)] {
            if n > 0 {
                end = pill(form, end, y + CARD / 2.0, &format!("{n} {words}"), color) - 6.0;
            }
        }
        if let Some(silence) = quiet {
            end = pill(form, end, y + CARD / 2.0, &format!("Quiet for {}", silence.long()), QUIET) - 6.0;
        }
        let left = x + 66.0;
        text(form, rect(left, y + 12.0, end - left - 8.0, 20.0), &firm.name, move |pen, t, area, words| {
            let used = pen.text(&t.strong, &t.text, words, area.origin.x, area.origin.y, 20.0, area.size.width - 20.0);
            if is_first {
                pen.icon(&t.icons.star_full, area.origin.x + used + 6.0, area.origin.y + 3.0, 13.0, &rgb(0xf0_b4_1c));
            }
        });
        grey(form, rect(left, y + 32.0, end - left - 8.0, 18.0), &about);
        form.paint(rect(x + room - 28.0, y + CARD / 2.0 - 7.0, 14.0, 14.0), |pen, t, area| pen.icon(&t.icons.next, area.origin.x, area.origin.y, 14.0, &t.grey));
        let place = firm.place.clone();
        form.hit(rect(x, y, room, CARD), 14.0, move || later({ let place = place.clone(); move || open(&place) }));
        y += CARD + 8.0;
    }
    y
}

/// What a click does may take the page away on which it was.
fn later(act: impl FnOnce() + Send + 'static) {
    DispatchQueue::main().exec_async(act);
}

/// A few words on their own colour. Gives where they begin.
pub fn pill(form: &Form, right: f64, middle: f64, words: &str, color: u32) -> f64 {
    let wide = themed(|t| t.tag.width(words)).ceil() + 18.0;
    text(form, rect(right - wide, middle - 10.0, wide, 20.0), words, move |pen, t, area, words| {
        pen.round(area, 10.0, &rgba(color, if t.dark { 0.32 } else { 0.15 }));
        centre(pen, &t.tag, &rgb(if t.dark { 0xff_ff_ff } else { color }), words, area);
    });
    right - wide
}

pub fn heading(form: &Form, x: f64, y: f64, room: f64, words: &str) -> f64 {
    text(form, rect(x, y, room, 20.0), words, |pen, t, area, words| _ = pen.text(&t.strong, &t.text, words, area.origin.x, area.origin.y, 20.0, area.size.width));
    y + 28.0
}

/// The ground under lines that belong together, with a thin line between them.
pub fn ground(form: &Form, x: f64, y: f64, room: f64, count: usize) {
    form.paint(rect(x, y, room, count as f64 * LINE), move |pen, t, area| {
        pen.round(area, 14.0, &t.field);
        for n in 1..count {
            pen.fill(rect(area.origin.x + 14.0, area.origin.y + n as f64 * LINE, area.size.width - 28.0, 1.0), &t.line);
        }
    });
}

fn one(form: &Form, place: &str, x: f64, room: f64) -> f64 {
    let now = when::now();
    let (all, needs, waits, mails, files) = STATE.with_borrow(|state| {
        let is_it = state.place == place;
        (state.all.clone(), state.needs.clone(), state.waits.clone(), if is_it { state.mails.clone() } else { HashSet::new() }, if is_it { state.files.clone() } else { vec![] })
    });
    let firm = named(&all.iter().find(|firm| firm.place == place).cloned().unwrap_or_else(|| Firm { place: place.into(), name: firms::name(place), ..Firm::default() }));
    let renames = STATE.with_borrow(|state| state.renames == place);
    let mut y = 18.0;

    // Back to all of them.
    let back = rect(x - 8.0, y, 84.0, 26.0);
    text(form, back, "Clients", |pen, t, area, words| {
        pen.icon(&t.icons.back, area.origin.x + 4.0, area.origin.y + 6.0, 14.0, &t.accent);
        pen.text(&t.side, &t.accent, words, area.origin.x + 21.0, area.origin.y, 26.0, area.size.width);
    });
    form.hit(back, 8.0, || later(|| with_window(|w| w.header.search(""))));
    y += 38.0;

    logo(form, &firm, rect(x, y, 56.0, 56.0));
    if renames {
        let (mut line, own) = (Form::new(form.page), firm.place.clone());
        (line.x, line.y) = (x + 70.0, y + 5.0);
        let field = line.field("", &firm.name, "Name of this client", x + room - 60.0, move |typed| settings::change(|settings| _ = settings.client_names.insert(own.clone(), typed.trim().to_string())));
        // The keys go there once the page stands.
        let field = MainThreadBound::new(field, form.page.mtm());
        later(move || if let Some(mtm) = MainThreadMarker::new() { field.get(mtm).window().inspect(|window| _ = window.makeFirstResponder(Some(&**field.get(mtm)))); });
    } else {
        text(form, rect(x + 70.0, y + 4.0, room - 120.0, 28.0), &firm.name, |pen, t, area, words| _ = pen.text(&t.subject, &t.text, words, area.origin.x, area.origin.y, 28.0, area.size.width));
    }
    let sums = if firm.last == 0 { firm.place.clone() } else { format!("{} \u{b7} {} from them, {} from you", firm.place, grouped(u64::from(firm.received)), grouped(u64::from(firm.sent))) };
    grey(form, rect(x + 70.0, y + 32.0, room - 120.0, 18.0), &sums);
    let is_first = settings::with(|settings| settings.clients_first.contains(&firm.place));
    let star = rect(x + room - 34.0, y + 11.0, 34.0, 34.0);
    text(form, star, if is_first { "Is at the top of your clients" } else { "Keep at the top of your clients" }, move |pen, t, area, _| {
        if is_first {
            pen.icon(&t.icons.star_full, area.origin.x + 8.0, area.origin.y + 8.0, 18.0, &rgb(0xf0_b4_1c));
        } else {
            pen.icon(&t.icons.star, area.origin.x + 8.0, area.origin.y + 8.0, 18.0, &t.grey);
        }
    });
    let own = firm.place.clone();
    form.hit(star, 17.0, move || {
        settings::change(|settings| if is_first { settings.clients_first.retain(|one| *one != own) } else { settings.clients_first.push(own.clone()) });
        stead::renew();
    });
    y += 74.0;

    // Whoever is closest gets a new mail, and everybody who is around gets the invitation.
    let to = firm.people.first().map(|one| one.address.clone()).unwrap_or_default();
    let guests: Vec<(String, String)> = firm.people.iter().take(2).map(|one| (one.name.clone(), one.address.clone())).collect();
    let mut at = x;
    if !to.is_empty() {
        at = button(form, at, y, |i| &i.pencil, "New Message", move || composer::write_for("", &to, "", ""));
        if planner::book().calendars.iter().any(|one| one.may_write) {
            at = button(form, at, y, |i| &i.today, "Invite", move || plan::begin(Wish { guests: guests.iter().map(|(name, address)| engine::compose::person(name, address)).collect(), meets: true, ..Wish::default() }));
        }
    }
    if panes::kind() == panes::Kind::Off {
        let own = firm.place.clone();
        at = button(form, at, y, |i| &i.inboxes, "Show Mail", move || { MAIL_OF.set(Some(own.clone())); stead::renew(); });
    }
    let about = format!(
        "Where do things stand with {}? Look at the mail with them ({}) and tell me in a few lines what they want from me, what I wait for from them, what was agreed last and what comes next.",
        firm.name, firms::search(&firm.place)
    );
    button(form, at, y, |i| &i.spark, "Ask Claude", move || claude::ask_about(about.clone()));
    y += BUTTON + 26.0;

    if let Some(silence) = missed::of(&firm.place) {
        let words = missed::words(&silence);
        let high = 22.0 + 18.0 * themed(|t| Pen::lines(&t.note, &words, room - 54.0)).min(2) as f64;
        text(form, rect(x, y, room, high), &words, |pen, t, area, words| {
            pen.round(area, 14.0, &rgba(QUIET, if t.dark { 0.22 } else { 0.1 }));
            pen.icon(&t.icons.waits, area.origin.x + 16.0, area.origin.y + 13.0, 15.0, &rgb(if t.dark { 0xcd_b4_ff } else { QUIET }));
            pen.paragraph(&t.note, &t.text, words, area.origin.x + 42.0, area.origin.y + 11.0, 18.0, area.size.width - 54.0, 2);
        });
        y += high + 22.0;
    }

    // What is open, with whoever waits for the person first.
    let mut open: Vec<(bool, Told)> = vec![];
    let is_theirs = |row: &&Row| mails.contains(&row.mail);
    with_mails(|all| {
        open.extend(needs.iter().filter(is_theirs).filter_map(|row| Some((true, all.told(*row)?))));
        open.extend(waits.iter().filter(is_theirs).filter_map(|row| Some((false, all.told(*row)?))));
    });
    let more = open.len().saturating_sub(OPEN);
    open.truncate(OPEN);
    y = heading(form, x, y, room, "Open between you");
    if open.is_empty() {
        grey(form, rect(x, y, room, 18.0), "Nothing. Nobody waits for an answer.");
        y += 34.0;
    } else {
        ground(form, x, y, room, open.len());
        for (is_yours, one) in open {
            let area = rect(x, y, room, LINE);
            face(form, &one.name, &one.address, one.trusted, rect(x + 14.0, y + 7.0, FACE, FACE));
            let from = pill(form, x + room - 14.0, y + LINE / 2.0, if is_yours { "Your turn" } else { "Their turn" }, if is_yours { YOURS } else { THEIRS });
            let space = from - x - 58.0 - 10.0;
            text(form, rect(x + 58.0, y + 5.0, space, 19.0), &one.name, |pen, t, area, words| _ = pen.text(&t.chosen, &t.text, words, area.origin.x, area.origin.y, 19.0, area.size.width));
            grey(form, rect(x + 58.0, y + 23.0, space, 17.0), &format!("{} \u{b7} {}", when::in_list(one.date, now), one.words));
            let mail = one.mail;
            form.hit(area, 12.0, move || later(move || claude::go_to(mail)));
            y += LINE;
        }
        if more > 0 {
            grey(form, rect(x + 14.0, y + 6.0, room, 18.0), &format!("and {} more", more));
            y += 20.0;
        }
        y += 24.0;
    }

    y = agreements(form, &firm, &files, x, y, room);

    if week::is_connected() {
        let (coming, last) = meetings(&firm.place);
        y = heading(form, x, y, room, "Meetings");
        let count = coming.len() + usize::from(last.is_some());
        if count == 0 {
            grey(form, rect(x, y, room, 18.0), "None in the calendar.");
            y += 34.0;
        } else {
            ground(form, x, y, room, count);
            for (event, is_over) in coming.iter().map(|event| (event, false)).chain(last.iter().map(|event| (event, true))) {
                let color = planner::book().calendars.iter().find(|one| one.is(event)).map_or(THEIRS, |one| one.color);
                form.paint(rect(x + 14.0, y + 9.0, 4.0, LINE - 18.0), move |pen, _, area| pen.round(area, 2.0, &rgba(color, if is_over { 0.4 } else { 1.0 })));
                let from = pill(form, x + room - 14.0, y + LINE / 2.0, &if is_over { "Last one".into() } else { day::away(now, event) }, if is_over { 0x7a_80_8c } else { THEIRS });
                let space = from - x - 30.0 - 10.0;
                text(form, rect(x + 30.0, y + 5.0, space, 19.0), &event.title, |pen, t, area, words| _ = pen.text(&t.chosen, &t.text, words, area.origin.x, area.origin.y, 19.0, area.size.width));
                grey(form, rect(x + 30.0, y + 23.0, space, 17.0), &card::time(event));
                let start = event.start;
                form.hit(rect(x, y, room, LINE), 12.0, move || later(move || { week::open(); week::go(start); }));
                y += LINE;
            }
            y += 24.0;
        }
    }

    y = crate::calls::of_client(form, &firm.place, x, y, room);

    if !firm.people.is_empty() {
        let shown = firm.people.len().min(PEOPLE);
        y = heading(form, x, y, room, &if firm.people.len() > shown { format!("People, the {shown} closest of {}", firm.people.len()) } else { "People".to_string() });
        ground(form, x, y, room, shown);
        for person in firm.people.iter().take(shown) {
            let name = if person.name.is_empty() { person.address.clone() } else { person.name.clone() };
            face(form, &person.name, &person.address, true, rect(x + 14.0, y + 7.0, FACE, FACE));
            let date = when::in_list(person.last, now);
            let wide = themed(|t| t.time.width(&date)).ceil();
            text(form, rect(x + room - 14.0 - wide, y, wide, LINE), &date, |pen, t, area, words| _ = pen.text(&t.time, &t.grey, words, area.origin.x, area.origin.y, LINE, area.size.width + 2.0));
            let space = room - 58.0 - 24.0 - wide;
            text(form, rect(x + 58.0, y + 5.0, space, 19.0), &name, |pen, t, area, words| _ = pen.text(&t.chosen, &t.text, words, area.origin.x, area.origin.y, 19.0, area.size.width));
            grey(form, rect(x + 58.0, y + 23.0, space, 17.0), &if person.name.is_empty() { plural(person.received as usize, "mail") } else { person.address.clone() });
            let to = person.address.clone();
            form.hit(rect(x, y, room, LINE), 12.0, move || { let to = to.clone(); later(move || composer::write_for("", &to, "", "")) });
            y += LINE;
        }
        y += 24.0;
    }

    if !files.is_empty() {
        y = heading(form, x, y, room, "Files");
        ground(form, x, y, room, files.len());
        for (mail, date, from, name) in files {
            let (icon, color, _) = icons::of_file(&name.rsplit_once('.').map(|(_, kind)| kind.to_lowercase()).unwrap_or_default());
            form.paint(rect(x + 20.0, y + 13.0, 20.0, 20.0), move |pen, t, area| pen.icon(icon(&t.icons), area.origin.x, area.origin.y, 20.0, &rgb(color)));
            text(form, rect(x + 58.0, y + 5.0, room - 72.0, 19.0), &name, |pen, t, area, words| pen.middle(&t.chosen, &t.text, words, area.origin.x, area.origin.y, 19.0, area.size.width));
            grey(form, rect(x + 58.0, y + 23.0, room - 72.0, 17.0), &format!("{from} \u{b7} {}", when::in_list(date, now)));
            form.hit(rect(x, y, room, LINE), 12.0, move || later(move || claude::go_to(mail)));
            y += LINE;
        }
        let (words, place) = ("Show all files, by version", firm.place.clone());
        let area = rect(x + 6.0, y + 6.0, themed(|t| t.side.width(words)).ceil() + 16.0, 26.0);
        text(form, area, words, |pen, t, area, words| _ = pen.text(&t.side, &t.accent, words, area.origin.x + 8.0, area.origin.y, 26.0, area.size.width));
        form.hit(area, 8.0, move || { let place = place.clone(); later(move || papers::open(&place)) });
        y += 56.0;
    }

    let words = if renames { "Keep This Name" } else { "Rename" };
    let area = rect(x - 8.0, y, themed(|t| t.side.width(words)).ceil() + 16.0, 26.0);
    text(form, area, words, move |pen, t, area, words| _ = pen.text(&t.side, if renames { &t.accent } else { &t.grey }, words, area.origin.x + 8.0, area.origin.y, 26.0, area.size.width));
    let own = firm.place.clone();
    form.hit(area, 8.0, move || {
        STATE.with_borrow_mut(|state| state.renames = if renames { String::new() } else { own.clone() });
        stead::renew();
    });
    let (place, name) = (firm.place.clone(), firm.name.clone());
    let words = "This Is Not a Client";
    let area = rect(area.origin.x + area.size.width + 6.0, y, themed(|t| t.side.width(words)).ceil() + 16.0, 26.0);
    text(form, area, words, |pen, t, area, words| _ = pen.text(&t.side, &t.grey, words, area.origin.x + 8.0, area.origin.y, 26.0, area.size.width));
    form.hit(area, 8.0, move || { let (place, name) = (place.clone(), name.clone()); later(move || leave_out(place, name)) });
    y + 40.0
}

/// Something new was noted about a client, or Claude begins to look or ends.
pub fn agreed() {
    if stead::is(What::Client) {
        stead::renew();
    }
}

/// A file that both sides have signed says so in its name.
fn is_signed(name: &str) -> bool {
    let low = name.to_lowercase();
    ["signed", "unterschrieben", "sign\u{e9}", "firmado", "firmato", "getekend"].iter().any(|word| low.contains(word)) && !["unsigned", "to be signed", "not signed", "for signature"].iter().any(|word| low.contains(word))
}

/// What was settled with a client, the newest first: a line down the side, a dot for each, and the mail that says so behind it.
fn agreements(form: &Form, firm: &Firm, files: &[(u32, u32, String, String)], x: f64, y: f64, room: f64) -> f64 {
    let (now, page) = (when::now(), agreed::of(&crate::brief::dir(), &firm.place));
    let color = |kind: agreed::Kind| match kind { agreed::Kind::Price => 0x2f_9e_5b, agreed::Kind::Date => THEIRS, agreed::Kind::Scope => QUIET };
    // What it says, what kind of thing that is, its colour, the mail with its date, and the entry behind it.
    let mut all: Vec<(String, &str, u32, (u32, u32), Option<Entry>)> = page.entries.iter().filter(|one| !one.is_off).map(|one| (one.words.clone(), one.kind.title(), color(one.kind), (one.mail, one.date), Some(one.clone()))).collect();
    all.extend(files.iter().filter(|file| is_signed(&file.3)).map(|(mail, date, _, name)| (name.rsplit_once('.').map_or(&**name, |one| one.0).to_string(), "Signed", YOURS, (*mail, *date), None)));
    all.sort_by_key(|one| std::cmp::Reverse(one.3.1));
    let is_whole = STATE.with_borrow(|state| state.unfolds == firm.place);
    let shown = if is_whole { all.len() } else { all.len().min(SETTLED) };

    let mut y = heading(form, x, y, room, "What you agreed");
    if shown > 0 {
        let space = room - 46.0 - 44.0;
        let highs: Vec<f64> = all.iter().take(shown).map(|one| 34.0 + 19.0 * themed(|t| Pen::lines(&t.side, &one.0, space)).clamp(1, 3) as f64).collect();
        let whole: f64 = highs.iter().sum();
        let (first, last) = (highs[0], highs[shown - 1]);
        form.paint(rect(x, y, room, whole), move |pen, t, area| {
            pen.round(area, 14.0, &t.field);
            if shown > 1 {
                pen.fill(rect(area.origin.x + 21.5, area.origin.y + first.min(24.0), 1.5, area.size.height - first.min(24.0) - last + 20.0), &t.line);
            }
        });
        for ((words, kind, color, (mail, date), entry), high) in all.into_iter().take(shown).zip(highs) {
            form.paint(rect(x + 17.0, y + 15.0, 10.0, 10.0), move |pen, t, area| {
                pen.disc(rect(area.origin.x - 3.0, area.origin.y - 3.0, 16.0, 16.0), &t.field);
                pen.disc(area, &rgb(color));
            });
            text(form, rect(x + 46.0, y + 10.0, space, high - 34.0), &words, |pen, t, area, words| pen.paragraph(&t.side, &t.text, words, area.origin.x, area.origin.y, 19.0, area.size.width, 3));
            grey(form, rect(x + 46.0, y + high - 24.0, space, 17.0), &format!("{kind} \u{b7} {}", when::in_list(date, now)));
            if let Some(entry) = entry {
                let (off, place) = (rect(x + room - 36.0, y + high / 2.0 - 12.0, 24.0, 24.0), firm.place.clone());
                text(form, off, "Take this off the list", |pen, t, area, _| pen.icon(&t.icons.close, area.origin.x + 7.0, area.origin.y + 7.0, 10.0, &t.grey));
                form.press(off, 12.0, move || put_off(&place, &entry));
            }
            form.hit(rect(x, y, room, high), 12.0, move || later(move || show(mail, date)));
            y += high;
        }
        y += 10.0;
    }
    if shown < page.entries.iter().filter(|one| !one.is_off).count() || is_whole {
        let (words, place) = (if is_whole { "Show Less" } else { "Show All" }, firm.place.clone());
        let area = rect(x + 6.0, y, themed(|t| t.side.width(words)).ceil() + 16.0, 26.0);
        text(form, area, words, |pen, t, area, words| _ = pen.text(&t.side, &t.accent, words, area.origin.x + 8.0, area.origin.y, 26.0, area.size.width));
        form.hit(area, 8.0, move || {
            STATE.with_borrow_mut(|state| state.unfolds = if is_whole { String::new() } else { place.clone() });
            stead::glide();
        });
        y += 34.0;
    }

    let lets_in = settings::with(|settings| settings.agents);
    match claude::agreeing() {
        Some((place, since)) if place == firm.place => {
            let mark = Page::new(form.page.mtm(), 26.0);
            mark.bare();
            mark.setFrame(rect(x, y + 2.0, 26.0, 26.0));
            Form::new(&mark).paint(rect(0.0, 0.0, 26.0, 26.0), move |pen, _, _| spark::draw(pen, (0.0, 0.0), 26.0, Play::Thinks, since.elapsed().as_secs_f64()));
            form.add(&mark);
            mark.beat(std::time::Duration::from_secs(600));
            let words = format!("Claude is reading your mail with {}\u{2026}", firm.name);
            let wide = themed(|t| t.side.width(&words)).ceil();
            text(form, rect(x + 36.0, y, wide + 4.0, BUTTON), &words, |pen, t, area, words| _ = pen.text(&t.side, &t.text, words, area.origin.x, area.origin.y, BUTTON, area.size.width));
            button(form, x + 36.0 + wide + 14.0, y, |i| &i.square, "Stop", claude::stop_agreeing);
            y += BUTTON;
        }
        busy => {
            let words = if !lets_in {
                "Claude can list the prices, dates and scope that you settled, each with the mail that says so. Turn it on in the panel first.".to_string()
            } else if page.looked == 0 {
                format!("Claude can go through your mail with {} and list the prices, dates and scope that you settled, each with the mail that says so. That mail goes to Anthropic then.", firm.name)
            } else {
                format!("Claude looked {}. It reads only newer mail the next time.", when::in_mail(page.looked, now))
            };
            let lines = themed(|t| Pen::lines(&t.note, &words, room)).clamp(1, 3);
            text(form, rect(x, y, room, 18.0 * lines as f64), &words, move |pen, t, area, words| pen.paragraph(&t.note, &t.grey, words, area.origin.x, area.origin.y, 18.0, area.size.width, lines));
            y += 18.0 * lines as f64 + 10.0;
            let client = agreed::Client { place: firm.place.clone(), name: firm.name.clone() };
            if !lets_in {
                button(form, x, y, |i| &i.spark, "Open the Panel", || crate::side::set(Some(crate::side::Side::Claude)));
            } else if busy.is_none() {
                button(form, x, y, |i| &i.spark, if page.looked == 0 { "Find What You Agreed" } else { "Look Again" }, move || claude::agree(client.clone()));
            }
            y += BUTTON;
        }
    }
    y + 26.0
}

/// Opens the mail that says so. After all mail was fetched anew its number belongs to another one.
pub fn show(mail: u32, date: u32) {
    let mut is_it = false;
    with_mails(|mails| is_it = mails.is_of(mail, date));
    if is_it { claude::go_to(mail) } else { toast::show("This mail is not here any more", None, 5.0) }
}

fn put_off(place: &str, entry: &Entry) {
    let put = |place: &str, entry: &Entry, is_off: bool| {
        if let Err(trouble) = agreed::put(&crate::brief::dir(), place, entry, is_off) {
            toast::warn(&format!("That could not be saved: {trouble}"));
        }
        stead::glide();
    };
    put(place, entry, true);
    let (place, entry) = (place.to_string(), entry.clone());
    toast::show("Taken off the list", Some(("Undo", Box::new(move || put(&place, &entry, false)))), 6.0);
}

/// This company is no client from now on. Its mail stays as it is.
fn leave_out(place: String, name: String) {
    settings::change(|settings| settings.no_clients.push(place.clone()));
    with_window(|w| w.header.search(""));
    crate::relist();
    want();
    toast::show(&format!("{name} is no client any more"), Some(("Undo", Box::new(move || {
        settings::change(|settings| settings.no_clients.retain(|one| *one != place));
        crate::relist();
        want();
    }))), 6.0);
}

pub fn face(form: &Form, name: &str, address: &str, trusted: bool, area: CGRect) {
    let (name, address) = (name.to_string(), address.to_string());
    form.paint(area, move |pen, t, area| match faces::guest(&address).filter(|_| trusted) {
        Some(face) => pen.face(&face, area, &t.line),
        None => {
            let (letter, colors) = engine::names::picture(&name, &address);
            pen.gradient(area, colors.0, (colors.1, 1.0), true, false, 1.0);
            centre(pen, &t.answer, &t.on_accent, &letter, area);
        }
    });
}

/// A button with a picture. Gives where the next one begins.
pub fn button(form: &Form, x: f64, y: f64, icon: Pick, words: &str, act: impl Fn() + Clone + Send + 'static) -> f64 {
    let wide = themed(|t| t.side.width(words)).ceil() + 52.0;
    let button = Button::new(form.page.mtm(), rect(x, y, wide, BUTTON), Some((icon, 15.0)), words, "", Style::Framed, false, move || later(act.clone()));
    form.known(words, rect(x, y, wide, BUTTON));
    form.add(&button);
    x + wide + 8.0
}

/// Whether the page of a client or of all of them belongs beside the list now.
pub fn is_wanted() -> bool {
    let mut typed = String::new();
    with_window(|w| typed = w.header.typed());
    let place = chosen();
    let is_aside = place.is_some() && MAIL_OF.with_borrow(|of| *of == place);
    if !is_aside {
        MAIL_OF.take();
    }
    has_words() && (typed.trim().is_empty() || place.is_some()) && !(is_aside && panes::kind() == panes::Kind::Off)
}

/// Pictures of people came.
pub fn faced() {
    if stead::is(What::Client) {
        stead::renew();
    }
}

/// Trial only: a few things were agreed with the client on the page.
pub fn pretend() {
    let (place, mut mails) = STATE.with_borrow(|state| (state.place.clone(), state.mails.iter().copied().collect::<Vec<_>>()));
    mails.sort_unstable();
    let said = [
        (agreed::Kind::Price, "The print costs 4,800, half of it up front."), (agreed::Kind::Scope, "The studio hangs the panels, and the frames come from the gallery."), (agreed::Kind::Date, "The panels arrive on 12 January, before ten in the morning."),
        (agreed::Kind::Price, "The price goes to 5,200 from 4,800, because the big panel became wider."),
    ];
    let mut new = vec![];
    with_mails(|all| new.extend(said.into_iter().zip(&mails).filter_map(|((kind, words), mail)| Some(Entry { kind, words: words.into(), mail: *mail, date: all.opened(*mail)?.date, is_off: false }))));
    _ = agreed::add(&crate::brief::dir(), &place, new);
    _ = agreed::looked(&crate::brief::dir(), &place, when::now());
    settings::change(|settings| settings.agents = true);
    stead::renew();
}

/// Trial only: whether the files of the client on the page are there.
pub fn has_files() -> bool {
    STATE.with_borrow(|state| !state.files.is_empty())
}

pub fn with_all(f: impl FnOnce(&[Firm])) {
    let all = STATE.with_borrow(|state| state.all.clone());
    f(&all);
}

/// Trial only: how many clients there are.
pub fn told() -> usize {
    STATE.with_borrow(|state| state.all.len())
}
