//! The page beside Needs You: how many conversations wait for the person, a button that has Claude read them, and everything else of the last weeks in batches that can leave the
//! Inbox. Nothing goes before the person says so, one batch at a time, and Undo brings each back. What belongs to which batch is worked out by `agent::rest`.
use std::cell::RefCell;
use std::collections::HashSet;

use agent::rest::Rest;
use dispatch2::DispatchQueue;
use engine::changes::Action;
use engine::index::Row;
use engine::when;
use objc2::MainThreadOnly;

use crate::button::{Button, Pick, Style};
use crate::draw::{Pen, rect, rgb, rgba, themed};
use crate::forms::{Form, Page};
use crate::mails::Told;
use crate::stead::{self, What};
use crate::{claude, deed, grouped, settings, toast, with_mails};

const SIDE: f64 = 28.0;
/// Lines that are longer than this are hard to follow.
const WIDEST: f64 = 680.0;
const NARROW: f64 = 460.0;
const CARD: f64 = 66.0;
const DISC: f64 = 38.0;
const LINE: f64 = 34.0;
const BUTTON: f64 = 30.0;
/// So many lines of a batch are shown. Whoever wants to see more has the Inbox for that.
const MOST: usize = 60;

#[derive(Default)]
struct State {
    /// What needs the person, what does not, and of how many of the first nobody has said anything yet.
    live: Vec<Row>,
    rests: Vec<(Rest, Row)>,
    unread: usize,
    known: bool,
    /// The engine is asked right now.
    asked: bool,
    /// So many were to be read when Claude began.
    begun: usize,
    open: HashSet<Rest>,
    /// The person wants to keep these in the Inbox.
    kept: HashSet<u32>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

/// Whether there is anything to say.
pub fn has_words() -> bool {
    STATE.with_borrow(|state| state.known && !(state.live.is_empty() && state.rests.is_empty()))
}

/// Trial only: the subjects of everything that waits for the person.
pub fn told() -> String {
    let (live, mut words) = (STATE.with_borrow(|state| state.live.clone()), String::new());
    with_mails(|mails| live.iter().filter_map(|row| mails.told(*row)).for_each(|one| words += &format!("{}\n", one.words)));
    words
}

/// Asks the engine what there is now. The page changes only when that is something else than before.
pub fn want() {
    if STATE.with_borrow_mut(|state| std::mem::replace(&mut state.asked, true)) {
        return;
    }
    with_mails(|mails| mails.rests(|live, rests, unread| DispatchQueue::main().exec_async(move || {
        let is_new = STATE.with_borrow_mut(|state| {
            state.asked = false;
            let same = |a: &Row, b: &Row| (a.mail, a.count) == (b.mail, b.count);
            let is_same = state.known && state.unread == unread && state.live.len() == live.len() && state.rests.len() == rests.len()
                && state.live.iter().zip(&live).all(|(a, b)| same(a, b)) && state.rests.iter().zip(&rests).all(|(a, b)| a.0 == b.0 && same(&a.1, &b.1));
            (state.live, state.rests, state.unread, state.known) = (live, rests, unread, true);
            !is_same
        });
        if is_new {
            stead::renew();
        }
    })));
}

/// Somebody has sorted, or the person wants to look.
pub fn renew() {
    if stead::is(What::Clear) || claude::is_clearing() {
        want();
    }
}

fn sort() {
    let begun = STATE.with_borrow_mut(|state| { state.begun = state.unread; state.unread });
    claude::clear_out(|how| {
        match how {
            Ok(true) => toast::show("Claude has read everything in Needs You", None, 6.0),
            Ok(false) => {}
            Err(why) => toast::warn(&format!("Claude could not go on. {why}")),
        }
        crate::relist();
        stead::renew();
    });
    if begun > 0 {
        stead::renew();
    }
}

/// These leave the Inbox, without those that the person wants to keep.
fn archive(which: Vec<Rest>) {
    let mails: Vec<u32> = STATE.with_borrow(|state| state.rests.iter().filter(|(rest, row)| which.contains(rest) && !state.kept.contains(&row.mail)).map(|one| one.1.mail).collect());
    if mails.is_empty() {
        return;
    }
    let back = deed::back();
    with_mails(|all| all.act(&mails, Action::Archive));
    toast::show(&format!("Archived {}", conversations(mails.len())), Some(back), 12.0);
    STATE.with_borrow_mut(|state| state.rests.retain(|one| !mails.contains(&one.1.mail)));
    stead::renew();
}

fn count_of(n: usize) -> String {
    grouped(n as u64)
}

fn conversations(n: usize) -> String {
    if n == 1 { "1 conversation".into() } else { format!("{} conversations", count_of(n)) }
}

/// The picture of a batch.
fn look(rest: Rest) -> (Pick, u32) {
    match rest {
        Rest::Settled => (|i| &i.spark, 0x7b_61_f5),
        Rest::Calendar => (|i| &i.today, 0xe0_57_4f),
        Rest::Notice => (|i| &i.notifications, 0x3f_7f_e8),
        Rest::Copy => (|i| &i.people, 0x1f_9a_a8),
        Rest::Thanks => (|i| &i.check, 0x2e_a0_66),
        Rest::News => (|i| &i.email, 0xe8_8a_1c),
        Rest::Stranger => (|i| &i.person, 0x7a_80_8c),
    }
}

/// "Laura, Tom and 82 more".
fn whose(rows: &[Row]) -> String {
    let mut names: Vec<String> = vec![];
    with_mails(|mails| for row in rows.iter().take(12) {
        let Some(one) = mails.told(*row) else { continue };
        let name = one.name;
        if names.len() < 3 && !names.contains(&name) {
            names.push(name);
        }
    });
    let rest = rows.len().saturating_sub(names.len());
    if rest == 0 { names.join(", ") } else { format!("{} and {} more", names.join(", "), count_of(rest)) }
}

fn button(form: &Form, right: f64, y: f64, words: &str, style: Style, act: impl Fn() + Clone + Send + 'static) -> f64 {
    let wide = themed(|t| t.side.width(words)).ceil() + 30.0;
    // What it does may take the page away on which it stands.
    let button = Button::new(form.page.mtm(), rect(right - wide, y, wide, BUTTON), None, words, "", style, false, move || DispatchQueue::main().exec_async(act.clone()));
    form.known(words, rect(right - wide, y, wide, BUTTON));
    form.add(&button);
    right - wide - 8.0
}

/// Puts it all on the page.
pub fn fill(page: &Page) {
    let form = Form::new(page);
    let room = (page.frame().size.width - 2.0 * SIDE).clamp(200.0, WIDEST);
    let x = ((page.frame().size.width - room) / 2.0).max(SIDE);
    let mut y = 30.0;
    STATE.with_borrow(|state| {
        let live = state.live.len();
        let title = match live { 0 => "Nothing waits for you".into(), 1 => "1 conversation waits for you".into(), n => format!("{} conversations wait for you", count_of(n)) };
        form.known(&title, rect(x, y, room, 28.0));
        form.paint(rect(x, y, room, 28.0), move |pen, t, area| _ = pen.text(&t.subject, &t.text, &title, area.origin.x, area.origin.y, 28.0, area.size.width));
        y += 32.0;
        y = say(&form, x, y, room, "In each of them somebody asks you something or needs your decision.") + 18.0;
        if live > 0 {
            y = claude_card(&form, state, x, y, room) + 28.0;
        }
        batches(&form, state, x, y, room);
    });
}

fn say(form: &Form, x: f64, y: f64, wide: f64, words: &str) -> f64 {
    let lines = themed(|t| Pen::lines(&t.note, words, wide));
    let high = 18.0 * lines as f64;
    form.known(words, rect(x, y, wide, high));
    let words = words.to_string();
    form.paint(rect(x, y, wide, high), move |pen, t, area| pen.paragraph(&t.note, &t.grey, &words, area.origin.x, area.origin.y, 18.0, area.size.width, lines));
    y + high
}

/// What Claude can do here, or how far it is.
fn claude_card(form: &Form, state: &State, x: f64, y: f64, room: f64) -> f64 {
    let (reads, is_let_in) = (claude::is_clearing(), settings::with(|settings| settings.agents));
    let done = state.begun.saturating_sub(state.unread);
    let (head, words) = if reads {
        ("Claude is reading\u{2026}".to_string(), if state.begun > 0 { format!("{} of {} done. You can go on working.", count_of(done), count_of(state.begun)) } else { "You can go on working.".into() })
    } else if state.unread == 0 {
        ("Claude has read all of these".into(), "Its reason stands in the list, under each name.".into())
    } else if is_let_in {
        ("What is still live?".into(), format!("Claude reads the {} that nobody has looked at and says what each one needs. They go to Anthropic for that.", if state.unread == 1 { "one".into() } else { count_of(state.unread) }))
    } else {
        ("What is still live?".into(), "Claude can read these and say. Turn it on in its panel first.".into())
    };
    let (narrow, inner) = (room < NARROW, room - 34.0);
    let wide = if narrow { inner } else { inner - 170.0 };
    let lines = themed(|t| Pen::lines(&t.note, &words, wide - 34.0)) as f64;
    let has_button = reads || state.unread > 0;
    let high = 50.0 + 18.0 * lines + if reads { 14.0 } else { 0.0 } + if narrow && has_button { BUTTON + 10.0 } else { 0.0 };
    form.paint(rect(x, y, room, high), move |pen, t, area| {
        pen.round(area, 14.0, &t.field);
        pen.gradient(rect(area.origin.x + 16.0, area.origin.y + 16.0, 24.0, 24.0), 0x8a_6f_ff, (0x5b_45_d6, 1.0), true, false, 1.0);
        pen.icon(&t.icons.spark, area.origin.x + 21.0, area.origin.y + 21.0, 14.0, &t.on_accent);
    });
    form.known(&head, rect(x + 50.0, y + 14.0, wide - 34.0, 20.0));
    form.paint(rect(x + 50.0, y + 14.0, wide - 34.0, 20.0), move |pen, t, area| _ = pen.text(&t.strong, &t.text, &head, area.origin.x, area.origin.y, 20.0, area.size.width));
    let mut under = say(form, x + 50.0, y + 36.0, wide - 34.0, &words);
    if reads {
        let share = if state.begun == 0 { 0.0 } else { done as f64 / state.begun as f64 };
        form.paint(rect(x + 50.0, under + 8.0, wide - 34.0, 5.0), move |pen, t, area| {
            pen.round(area, 2.5, &t.pill);
            pen.round(rect(area.origin.x, area.origin.y, (area.size.width * share).max(5.0), 5.0), 2.5, &t.accent);
        });
        under += 14.0;
    }
    if has_button {
        let (right, top) = if narrow { (x + room - 16.0, under + 8.0) } else { (x + room - 16.0, y + (high - BUTTON) / 2.0) };
        if reads {
            button(form, right, top, "Stop", Style::Framed, claude::stop_clearing);
        } else if is_let_in {
            button(form, right, top, "Sort with Claude", Style::Full, sort);
        } else {
            button(form, right, top, "Open Claude", Style::Framed, || if !claude::is_open() { claude::toggle() });
        }
    }
    y + high
}

fn batches(form: &Form, state: &State, x: f64, mut y: f64, room: f64) {
    let all: Vec<(Rest, &str, &str, Vec<Row>)> = Rest::ALL.into_iter().map(|(rest, title, why)| (rest, title, why, state.rests.iter().filter(|one| one.0 == rest).map(|one| one.1).collect::<Vec<_>>())).filter(|one| !one.3.is_empty()).collect();
    if all.is_empty() {
        return form.page.end(y + 10.0);
    }
    let goes = |rows: &[Row]| rows.iter().filter(|row| !state.kept.contains(&row.mail)).count();
    let total: usize = all.iter().map(|one| goes(&one.3)).sum();
    form.known("Can leave your Inbox", rect(x, y, room, 24.0));
    form.paint(rect(x, y + 3.0, room, 24.0), |pen, t, area| _ = pen.text(&t.strong, &t.text, "Can leave your Inbox", area.origin.x, area.origin.y, 24.0, area.size.width));
    let mut beside = x + room;
    if all.len() > 1 && total > 0 {
        let which: Vec<Rest> = all.iter().map(|one| one.0).collect();
        beside = button(form, x + room, y, &format!("Archive All {}", count_of(total)), Style::Framed, move || {
            let which = which.clone();
            crate::ask(&format!("Archive {}?", conversations(total)), "They leave your Inbox and stay in your mail. Undo brings them back.", &["Archive".into()], move |_| archive(which.clone()));
        });
    }
    y = say(form, x, y + 28.0, beside - x, "From the last 30 days. They ask nothing of you, and stay in your mail when they leave.").max(y + 28.0) + 14.0;
    for (rest, title, why, rows) in all {
        let (is_open, count, left) = (state.open.contains(&rest), rows.len(), goes(&rows));
        let shown = rows.len().min(MOST);
        let more = rows.len() - shown;
        let high = CARD + if is_open { shown as f64 * LINE + 10.0 + if more > 0 { 26.0 } else { 0.0 } } else { 0.0 };
        let (icon, color) = look(rest);
        form.paint(rect(x, y, room, high), move |pen, t, area| {
            pen.round(area, 14.0, &t.field);
            let disc = rect(area.origin.x + 14.0, area.origin.y + (CARD - DISC) / 2.0, DISC, DISC);
            pen.disc(disc, &rgba(color, if t.dark { 0.3 } else { 0.14 }));
            pen.icon(icon(&t.icons), disc.origin.x + 10.0, disc.origin.y + 10.0, 18.0, &rgb(if t.dark { 0xff_ff_ff } else { color }));
        });
        // The buttons are views of their own and get their clicks before this.
        let mut end = x + room - 14.0;
        if left > 0 {
            end = button(form, end, y + (CARD - BUTTON) / 2.0, &format!("Archive {}", count_of(left)), Style::Framed, move || archive(vec![rest]));
        }
        let text = x + 14.0 + DISC + 12.0;
        let (space, who) = (end - text - 22.0, format!("{why} {}", whose(&rows)));
        form.known(&format!("{title}, {}", conversations(count)), rect(text, y + 13.0, space, 20.0));
        form.known(&who, rect(text, y + 33.0, space, 18.0));
        form.paint(rect(text, y, space + 22.0, CARD), move |pen, t, area| {
            let used = pen.text(&t.strong, &t.text, title, area.origin.x, area.origin.y + 13.0, 20.0, area.size.width - 60.0);
            pen.text(&t.note, &t.grey, &count_of(count), area.origin.x + used + 7.0, area.origin.y + 13.0, 20.0, 60.0);
            pen.text(&t.note, &t.grey, &who, area.origin.x, area.origin.y + 33.0, 18.0, area.size.width - 22.0);
            pen.icon(if is_open { &t.icons.below } else { &t.icons.next }, area.origin.x + area.size.width - 16.0, area.origin.y + CARD / 2.0 - 7.0, 14.0, &t.grey);
        });
        if is_open {
            let mut lines: Vec<Option<Told>> = vec![];
            with_mails(|mails| lines.extend(rows.iter().take(shown).map(|row| mails.told(*row))));
            for (n, one) in lines.into_iter().enumerate() {
                if let Some(one) = one {
                    line(form, &one, state.kept.contains(&one.mail), rect(x + 6.0, y + CARD + n as f64 * LINE, room - 12.0, LINE));
                }
            }
            if more > 0 {
                let words = format!("and {} more", count_of(more));
                form.paint(rect(text, y + CARD + shown as f64 * LINE + 4.0, 300.0, 20.0), move |pen, t, area| _ = pen.text(&t.note, &t.grey, &words, area.origin.x, area.origin.y, 20.0, 300.0));
            }
        }
        form.hit(rect(x, y, room, CARD), 14.0, move || {
            STATE.with_borrow_mut(|state| if !state.open.remove(&rest) { state.open.insert(rest); });
            stead::renew();
        });
        y += high + 10.0;
    }
    form.page.end(y + 24.0);
}

/// One conversation of a batch. The ring says whether it goes with the others.
fn line(form: &Form, one: &Told, is_kept: bool, area: objc2_core_foundation::CGRect) {
    let (mail, name, words, date) = (one.mail, one.name.clone(), one.words.clone(), when::in_list(one.date, when::now()));
    let ring = rect(area.origin.x + 18.0, area.origin.y + 8.0, 18.0, 18.0);
    form.known(&format!("{name}, {words}, {date}{}", if is_kept { ", stays" } else { "" }), area);
    form.paint(area, move |pen, t, area| {
        if is_kept {
            pen.border(ring, 9.0, &t.grey);
        } else {
            pen.disc(ring, &t.accent);
            pen.icon(&t.icons.check, ring.origin.x + 3.0, ring.origin.y + 3.0, 12.0, &t.on_accent);
        }
        let (text, right) = (area.origin.x + 58.0, area.origin.x + area.size.width - 12.0);
        let wide = right - pen.text_right(&t.time, &t.grey, &date, right, area.origin.y, LINE) - text - 12.0;
        let used = pen.text(&t.chosen, &t.text, &name, text, area.origin.y, LINE, wide * 0.4);
        pen.text(&t.side, &t.grey, &words, text + used + 10.0, area.origin.y, LINE, wide - used - 10.0);
    });
    form.hit(rect(area.origin.x, area.origin.y, 46.0, LINE), 10.0, move || {
        STATE.with_borrow_mut(|state| if !state.kept.remove(&mail) { state.kept.insert(mail); });
        stead::renew();
    });
    form.hit(area, 10.0, move || DispatchQueue::main().exec_async(move || claude::go_to(mail)));
}
