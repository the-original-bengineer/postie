//! All recorded calls on one page, and each on a page of its own: the summary, what was said by whom, the person's notes, the client and the mail that it belongs to, and the ways to give it to
//! somebody. `agent::calls` keeps them in the folder of the mail and `recorder` makes them. Nothing leaves this Mac before the person sends it.
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};

use agent::brief as notes;
use agent::calls::{self, Call, Point, SOUND_KEPT, Share, Voice};
use dispatch2::DispatchQueue;
use engine::firms::{self, Firm};
use engine::people::Person;
use engine::place::Folder;
use engine::when;
use objc2::rc::Retained;
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, msg_send};
use objc2_app_kit::{NSAccessibility, NSBorderType, NSFont, NSPrintInfo, NSPrintJobSavingURL, NSPrintOperation, NSPrintSaveJob, NSScrollView, NSSound, NSTextView};
use objc2_foundation::{NSRange, NSSize, NSString};

use crate::brief::{dir, own_name};
use crate::button::Pick;
use crate::client::{self, button, ground, grey, heading, logo, named, pill, text};
use crate::draw::{Pen, rect, themed};
use crate::forms::{Form, Page};
use crate::mails::Place;
use crate::stead::{self, What};
use crate::{composer, files, meet, panes, planner, prefs, reader, recorder, settings, toast, with_mails, with_window};

const SIDE: f64 = 28.0;
const WIDEST: f64 = 720.0;
const ROW: f64 = 64.0;
const CHIP: f64 = 30.0;
const BUTTON: f64 = 30.0;
/// So many calls are on the page. The search finds the rest.
const MOST: usize = 100;
/// So many on the page of a client, and so many over a conversation.
const FEW: usize = 5;
const OVER: usize = 3;
/// So many conversations to choose from, and so many voices to name at once.
const CHOICES: usize = 10;
const VOICES: usize = 4;
/// A call that was taken away can come back for so many seconds.
const BACK: u64 = 10;
const COLOR: u32 = 0x3f_7f_e8;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum Tab {
    #[default]
    Summary,
    Said,
    Notes,
}

#[derive(Default)]
struct State {
    all: Arc<Vec<Call>>,
    known: bool,
    /// They are being read right now, and there was something new since that began.
    loads: bool,
    stale: bool,
    chosen: Option<u32>,
    tab: Tab,
    share: Share,
    /// The person gives this call another title right now.
    renames: bool,
    hidden: HashSet<u32>,
    gone: HashSet<u32>,
    firms: Arc<Vec<Firm>>,
    /// The conversations that a call can belong to: which mail, its date, and what it is about.
    choices: (u32, Vec<(u32, u32, String)>),
    sound: Option<(u32, Retained<NSSound>)>,
    /// What is being said at this second shall be in sight.
    goes: Option<f32>,
    /// Where the person writes, for which call, and what was saved of it.
    writes: Option<(u32, Retained<NSTextView>, String)>,
    typed: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

/// The mail that a call belongs to, each with its date. The thread of the list asks for it as well.
static LINKED: RwLock<Option<Arc<HashSet<(u32, u32)>>>> = RwLock::new(None);

pub fn linked() -> Arc<HashSet<(u32, u32)>> {
    LINKED.read().unwrap_or_else(PoisonError::into_inner).clone().unwrap_or_default()
}

/// Reads the calls, once. After that only `renew` does.
pub fn want() {
    if !STATE.with_borrow(|state| state.known) {
        load();
    }
}

/// Something about the calls is different now.
pub fn renew() {
    load();
}

fn load() {
    if STATE.with_borrow_mut(|state| { state.stale = true; std::mem::replace(&mut state.loads, true) }) {
        return;
    }
    STATE.with_borrow_mut(|state| state.stale = false);
    let dir = dir();
    std::thread::spawn(move || {
        let all = calls::all(&dir);
        DispatchQueue::main().exec_async(move || loaded(all));
    });
}

fn loaded(all: Vec<Call>) {
    let again = STATE.with_borrow_mut(|state| {
        (state.all, state.known, state.loads) = (Arc::new(all), true, false);
        state.stale
    });
    if again {
        return load();
    }
    let mail: HashSet<(u32, u32)> = shown().iter().filter_map(|call| call.mail).collect();
    let is_new = *linked() != mail;
    *LINKED.write().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(mail));
    if is_new {
        crate::relist();
    }
    reader::all().iter().for_each(|reader| reader.paper.called());
    if stead::is(What::Calls) || stead::is(What::Client) || is_here() {
        stead::renew();
    }
}

fn is_here() -> bool {
    let mut here = false;
    with_window(|w| here = w.place().folder == Folder::Calls);
    here
}

/// All of them without those that the person has taken away, the newest first.
fn shown() -> Vec<Call> {
    STATE.with_borrow(|state| state.all.iter().filter(|call| !state.hidden.contains(&call.id)).cloned().collect())
}

fn one_of(id: u32) -> Option<Call> {
    STATE.with_borrow(|state| state.all.iter().find(|call| call.id == id && !state.hidden.contains(&id)).cloned())
}

/// The newest calls that belong to a conversation with these mails: number, title, and when that was with how it ended.
pub fn with(mails: &[u32]) -> Vec<(u32, String, String)> {
    want();
    let now = when::now();
    let mut is_of = vec![];
    with_mails(|all| STATE.with_borrow(|state| is_of = state.all.iter().filter(|call| !state.hidden.contains(&call.id)).filter(|call| call.mail.is_some_and(|(mail, date)| mails.contains(&mail) && all.is_of(mail, date))).take(OVER).cloned().collect()));
    is_of.iter().map(|call| (call.id, call.title.clone(), about(call, now))).collect()
}

fn about(call: &Call, now: u32) -> String {
    let end = match recorder::doing(call.id) {
        Some(doing) => doing.to_string(),
        None if !call.summary.short.is_empty() => call.summary.short.clone(),
        None => calls::length(call.long),
    };
    format!("{} \u{b7} {end}", when::in_mail(call.id, now))
}

/// Shows the page of all calls, or of this one.
pub fn open(id: u32) {
    show(Some(id));
}

fn show(id: Option<u32>) {
    choose(id);
    with_window(|w| {
        w.window.makeKeyAndOrderFront(None);
        if w.place().folder != Folder::Calls {
            w.places.choose(Place { account: None, folder: Folder::Calls });
        }
        w.reader.close(None);
        if !w.header.typed().trim().is_empty() {
            w.header.search("");
        }
    });
    want();
    stead::renew();
    stead::scroll(0.0);
}

fn choose(id: Option<u32>) {
    keep_notes();
    let old = STATE.with_borrow_mut(|state| {
        (state.chosen, state.renames, state.goes) = (id, false, None);
        if state.sound.as_ref().map(|sound| sound.0) != id { state.sound.take() } else { None }
    });
    old.inspect(|(_, sound)| _ = sound.stop());
    with_mails(|mails| mails.clients(|firms| DispatchQueue::main().exec_async(move || STATE.with_borrow_mut(|state| state.firms = firms))));
    if let Some(call) = id.and_then(|id| calls::of(&dir(), id)) {
        look_for_mail(&call);
    }
}

/// Finds the conversations that this call can belong to.
fn look_for_mail(call: &Call) {
    let guests: Vec<&str> = call.guests.iter().map(|guest| guest.1.as_str()).collect();
    let query = if !call.client.is_empty() { firms::search(&call.client) } else if !guests.is_empty() { notes::with(&guests) } else { return STATE.with_borrow_mut(|state| state.choices = (call.id, vec![])) };
    let id = call.id;
    with_mails(|mails| mails.look(&query, None, move |found| DispatchQueue::main().exec_async(move || {
        let (mut all, now) = (vec![], when::now());
        with_mails(|mails| all = mails.latest(&found, CHOICES).into_iter().map(|one| (one.mail, one.date, format!("{}, {} {}", if one.subject.trim().is_empty() { "(No Subject)" } else { &one.subject }, one.name, when::in_list(one.date, now)))).collect());
        STATE.with_borrow_mut(|state| state.choices = (id, all));
        if stead::is(What::Calls) {
            stead::renew();
        }
    })));
}

/// Changes a call and shows it.
fn change(id: u32, act: impl FnOnce(&mut Call)) {
    if let Err(trouble) = calls::change(&dir(), id, act) {
        toast::warn(&format!("The call could not be saved. {trouble}"));
    }
    renew();
}

/// Takes a call away. It can come back for some seconds, and then its folder goes.
pub fn hide(id: u32) {
    STATE.with_borrow_mut(|state| {
        state.hidden.insert(id);
        if state.chosen == Some(id) {
            state.chosen = None;
        }
    });
    renew();
    toast::until("Call deleted", ("Undo", Box::new(move || {
        if is_gone(id) {
            return;
        }
        STATE.with_borrow_mut(|state| _ = state.hidden.remove(&id));
        renew();
        // The summary was not worth writing a moment ago.
        if calls::of(&dir(), id).is_some_and(|call| call.end > 0 && call.summary.is_empty()) && recorder::doing(id).is_none() {
            recorder::sum(id);
        }
    })), BACK as f64);
    crate::later(BACK * 1000 + 1500, move || if is_hidden(id) { remove(id) });
}

fn remove(id: u32) {
    STATE.with_borrow_mut(|state| _ = state.gone.insert(id));
    if let Err(trouble) = calls::remove(&dir(), id) {
        eprintln!("A call could not be deleted: {trouble}");
    }
    renew();
}

pub fn is_hidden(id: u32) -> bool {
    STATE.with_borrow(|state| state.hidden.contains(&id))
}

pub fn is_gone(id: u32) -> bool {
    STATE.with_borrow(|state| state.gone.contains(&id))
}

/// The app ends, so nobody will take back what was deleted.
pub fn leave() {
    keep_notes();
    let all: Vec<u32> = STATE.with_borrow(|state| state.hidden.difference(&state.gone).copied().collect());
    all.into_iter().for_each(|id| {
        STATE.with_borrow_mut(|state| _ = state.gone.insert(id));
        _ = calls::remove(&dir(), id);
    });
}

/// Whether the page belongs beside the list now. Where it would lie over the list, a search shows the list instead.
pub fn is_wanted() -> bool {
    let mut typed = String::new();
    with_window(|w| typed = w.header.typed());
    STATE.with_borrow(|state| state.known) && (typed.trim().is_empty() || panes::kind() != panes::Kind::Off)
}

/// The page is about to be laid out anew, and the place where the person writes stays the same one.
pub fn before() {
    let typed = STATE.with_borrow(|state| state.writes.as_ref().is_some_and(|(_, text, _)| {
        let first = text.window().and_then(|window| window.firstResponder());
        first.is_some_and(|first| std::ptr::addr_eq(Retained::as_ptr(&first), Retained::as_ptr(text)))
    }));
    STATE.with_borrow_mut(|state| state.typed = typed);
}

pub fn fill(page: &Page) {
    let form = Form::new(page);
    let room = (page.frame().size.width - 2.0 * SIDE).clamp(200.0, WIDEST);
    let x = ((page.frame().size.width - room) / 2.0).max(SIDE);
    let mut typed = String::new();
    with_window(|w| typed = w.header.typed());
    let chosen = STATE.with_borrow(|state| state.chosen).and_then(one_of);
    let end = match chosen.filter(|_| typed.trim().is_empty()) {
        Some(call) => one(&form, &call, x, room),
        None => everything(&form, &typed, x, room),
    };
    page.end(end + 24.0);
}

/// What a click does may take the page away on which it was.
fn later(act: impl FnOnce() + Send + 'static) {
    DispatchQueue::main().exec_async(act);
}

/// The client of a call as the person calls them.
fn firm_of(place: &str) -> Option<Firm> {
    (!place.is_empty()).then(|| {
        let known = STATE.with_borrow(|state| state.firms.iter().find(|firm| firm.place == place).cloned());
        named(&known.unwrap_or_else(|| Firm { place: place.into(), name: firms::name(place), people: vec![Person { address: format!("info@{place}"), ..Person::default() }], ..Firm::default() }))
    })
}

fn everything(form: &Form, typed: &str, x: f64, room: f64) -> f64 {
    let now = when::now();
    let words: Vec<String> = typed.to_lowercase().split_whitespace().map(String::from).collect();
    let all: Vec<Call> = shown().into_iter().filter(|call| calls::fits(call, &words)).collect();
    let mut y = 30.0;
    form.page.part("title");
    text(form, rect(x, y, room, 28.0), "Calls", |pen, t, area, words| _ = pen.text(&t.subject, &t.text, words, area.origin.x, area.origin.y, 28.0, area.size.width));
    grey(form, rect(x, y + 32.0, room, 18.0), "What was said, what was decided and who does what.");
    y += 64.0;
    let (icon, name): (Pick, _) = if recorder::is_on() { (|i| &i.square, "Stop Recording") } else { (|i| &i.record, "Record a Call") };
    let at = button(form, x, y, icon, name, || if recorder::is_on() { recorder::end() } else { recorder::begin() });
    button(form, at, y, |i| &i.general, "Settings", || prefs::open(prefs::Tab::General, None));
    y += BUTTON + 26.0;
    if all.is_empty() {
        let words = if !words.is_empty() {
            "No call has all of these words."
        } else {
            match &*settings::with(|settings| settings.records_calls.clone()) {
                "never" => "Calls are not recorded by themselves. Press the button above during a call, or choose in Settings that they are.",
                "asks" => "When a call begins in your browser, Zoom, Teams or another app, a bar at the top of the screen asks whether to record it.",
                _ => "Join a meeting from your calendar, in your browser, Zoom, Teams or another app, and it is recorded by itself. About any other call a bar at the top of the screen asks. It shows up here with a summary when it is over.",
            }
        };
        return y + say(form, x, y, room, words) + 20.0;
    }
    for call in all.iter().take(MOST) {
        form.page.part(&format!("call {}", call.id));
        row(form, call, x, y, room, now, true);
        y += ROW + 8.0;
    }
    if all.len() > MOST {
        form.page.part("rest");
        grey(form, rect(x, y, room, 18.0), &format!("and {} more. The search finds them.", all.len() - MOST));
        y += 26.0;
    }
    y
}

/// Grey words over as many lines as they need. Gives how high they are.
fn say(form: &Form, x: f64, y: f64, room: f64, words: &str) -> f64 {
    let lines = themed(|t| Pen::lines(&t.note, words, room));
    text(form, rect(x, y, room, 18.0 * lines as f64), words, move |pen, t, area, words| pen.paragraph(&t.note, &t.grey, words, area.origin.x, area.origin.y, 18.0, area.size.width, lines));
    18.0 * lines as f64
}

/// One call on a ground of its own.
fn row(form: &Form, call: &Call, x: f64, y: f64, room: f64, now: u32, has_client: bool) {
    form.paint(rect(x, y, room, ROW), |pen, t, area| pen.round(area, 14.0, &t.field));
    let doing = recorder::doing(call.id);
    let is_on = doing == Some("Recording now");
    form.paint(rect(x + 18.0, y + (ROW - 24.0) / 2.0, 24.0, 24.0), move |pen, t, area| pen.icon(&t.icons.calls, area.origin.x, area.origin.y, 24.0, if is_on { &t.draft } else { &t.accent }));
    let mut end = x + room - 34.0;
    if let Some(firm) = firm_of(&call.client).filter(|_| has_client) {
        end = pill(form, end, y + ROW / 2.0, &firm.name, COLOR) - 8.0;
    }
    let left = x + 58.0;
    text(form, rect(left, y + 12.0, end - left, 20.0), &call.title, |pen, t, area, words| _ = pen.text(&t.strong, &t.text, words, area.origin.x, area.origin.y, 20.0, area.size.width));
    grey(form, rect(left, y + 32.0, end - left, 18.0), &about(call, now));
    form.paint(rect(x + room - 28.0, y + ROW / 2.0 - 7.0, 14.0, 14.0), |pen, t, area| pen.icon(&t.icons.next, area.origin.x, area.origin.y, 14.0, &t.grey));
    let id = call.id;
    form.hit(rect(x, y, room, ROW), 14.0, move || later(move || show(Some(id))));
}

/// The part with the calls on the page of a client. Gives where the next part begins.
pub fn of_client(form: &Form, place: &str, x: f64, y: f64, room: f64) -> f64 {
    want();
    let all: Vec<Call> = shown().into_iter().filter(|call| call.client == place).collect();
    if all.is_empty() {
        return y;
    }
    let (now, count) = (when::now(), all.len());
    let mut y = heading(form, x, y, room, &if count > FEW { format!("Calls, the newest {FEW} of {count}") } else { "Calls".into() });
    for call in all.iter().take(FEW) {
        row(form, call, x, y, room, now, false);
        y += ROW + 8.0;
    }
    y + 16.0
}

/// A name to choose among others. Gives where the next one begins.
fn chip(form: &Form, x: f64, y: f64, words: &str, on: bool, act: impl Fn() + 'static) -> f64 {
    let wide = themed(|t| t.side.width(words)).ceil() + 26.0;
    let area = rect(x, y, wide, CHIP);
    form.press(area, CHIP / 2.0, act);
    text(form, area, words, move |pen, t, area, words| {
        pen.round(area, CHIP / 2.0, if on { &t.accent } else { &t.field });
        pen.text(&t.side, if on { &t.on_accent } else { &t.text }, words, area.origin.x + 13.0, area.origin.y, CHIP, area.size.width);
    });
    x + wide + 7.0
}

/// Words that do something. Gives where they end.
fn link(form: &Form, x: f64, y: f64, words: &str, act: impl FnOnce() + Clone + Send + 'static) -> f64 {
    let area = rect(x, y, themed(|t| t.side.width(words)).ceil() + 16.0, 26.0);
    text(form, area, words, |pen, t, area, words| _ = pen.text(&t.side, &t.accent, words, area.origin.x + 8.0, area.origin.y, 26.0, area.size.width));
    form.hit(area, 8.0, move || later(act.clone()));
    area.origin.x + area.size.width + 4.0
}

fn one(form: &Form, call: &Call, x: f64, room: f64) -> f64 {
    let (page, id, now) = (form.page, call.id, when::now());
    let (tab, renames) = STATE.with_borrow(|state| (state.tab, state.renames));
    let doing = recorder::doing(id);
    let is_on = doing == Some("Recording now");
    let mut y = 18.0;
    page.part("head");
    let back = rect(x - 8.0, y, 70.0, 26.0);
    text(form, back, "Calls", |pen, t, area, words| {
        pen.icon(&t.icons.back, area.origin.x + 4.0, area.origin.y + 6.0, 14.0, &t.accent);
        pen.text(&t.side, &t.accent, words, area.origin.x + 21.0, area.origin.y, 26.0, area.size.width);
    });
    form.hit(back, 8.0, || later(|| show(None)));
    y += 38.0;
    if renames {
        let mut line = Form::new(page);
        (line.x, line.y) = (x, y + 2.0);
        line.field("", &call.title, "Title of this call", x + room, move |typed| _ = calls::change(&dir(), id, |call| if !typed.trim().is_empty() { call.title = typed.trim().into() }));
        y += 32.0;
    } else {
        let lines = themed(|t| Pen::lines(&t.subject, &call.title, room)).clamp(1, 3);
        text(form, rect(x, y, room, 26.0 * lines as f64), &call.title, move |pen, t, area, words| pen.paragraph(&t.subject, &t.text, words, area.origin.x, area.origin.y, 26.0, area.size.width, lines));
        y += 26.0 * lines as f64 + 4.0;
    }
    let names: Vec<&str> = call.guests.iter().map(|(name, address)| if name.trim().is_empty() { address.as_str() } else { name.as_str() }).collect();
    let with = if names.is_empty() { String::new() } else { format!(" \u{b7} {}", agenda::day::list(&names, 4)) };
    grey(form, rect(x, y, room, 18.0), &format!("{} \u{b7} {}{with}", when::in_mail(id, now), calls::length(call.long)));
    y += 30.0;

    if let Some(doing) = doing {
        page.part("doing");
        text(form, rect(x, y, room, 40.0), doing, |pen, t, area, words| {
            pen.round(area, 14.0, &t.band);
            pen.icon(&t.icons.calls, area.origin.x + 14.0, area.origin.y + 11.0, 18.0, &t.accent);
            pen.text(&t.side, &t.text, words, area.origin.x + 42.0, area.origin.y, 40.0, area.size.width - 56.0);
        });
        y += 54.0;
    }
    if !is_on && call.is_one_sided() {
        page.part("one side");
        let words = "Only your side was heard in this call. To hear the others next time, turn Mailwoot on in System Settings, under Screen & System Audio Recording.";
        let (wide, about) = (room - 150.0, themed(|t| Pen::lines(&t.side, words, room - 150.0)) as f64 * 19.0 + 24.0);
        let area = rect(x, y, room, about.max(BUTTON + 20.0));
        form.paint(area, |pen, t, area| {
            pen.round(area, 14.0, &t.band);
            pen.icon(&t.icons.warning, area.origin.x + 14.0, area.origin.y + (area.size.height - 16.0) / 2.0, 16.0, &t.draft);
        });
        text(form, rect(x + 42.0, y + 12.0, wide, about - 24.0), words, |pen, t, area, words| pen.paragraph(&t.side, &t.text, words, area.origin.x, area.origin.y, 19.0, area.size.width, 9));
        let wide = themed(|t| t.side.width("Allow\u{2026}")).ceil() + 52.0;
        button(form, x + room - wide - 10.0, y + (area.size.height - BUTTON) / 2.0, |i| &i.calls, "Allow\u{2026}", recorder::allow);
        y += area.size.height + 16.0;
    }
    if !is_on {
        y = player(form, call, x, y, room);
    }

    page.part("tabs");
    let mut at = x;
    for (one, name) in [(Tab::Summary, "Written Up"), (Tab::Said, "Transcript"), (Tab::Notes, "My Notes")] {
        at = chip(form, at, y, name, one == tab, move || {
            keep_notes();
            STATE.with_borrow_mut(|state| state.tab = one);
            stead::glide();
        });
    }
    y += CHIP + 20.0;
    y = match tab {
        Tab::Summary => summary(form, call, doing, x, y, room),
        Tab::Said => said(form, call, doing, x, y, room),
        Tab::Notes => own_notes(form, call, is_on, x, y, room),
    };
    if !is_on {
        y = share(form, call, x, y, room);
    }
    y = linked_to(form, call, x, y, room);

    page.part("foot");
    let mut at = link(form, x - 8.0, y, if renames { "Keep This Title" } else { "Rename" }, move || {
        STATE.with_borrow_mut(|state| state.renames = !renames);
        renew();
    });
    let has_sound = calls::sound(&dir(), id).is_some();
    if doing.is_none() {
        if has_sound && recorder::can_read() {
            at = link(form, at, y, "Read the Words Again", move || recorder::read_again(id));
        }
        link(form, at, y, "Delete This Call", move || { hide(id); show(None); });
    }
    y + 40.0
}

/// The bar that plays the sound, and how long it stays. Gives where the next part begins.
fn player(form: &Form, call: &Call, x: f64, y: f64, room: f64) -> f64 {
    form.page.part("sound");
    let (id, dir) = (call.id, dir());
    if calls::sound(&dir, id).is_none() {
        grey(form, rect(x, y, room, 18.0), "The sound of this call is not here any more. What was said is.");
        return y + 34.0;
    }
    let plays = is_playing(id);
    form.paint(rect(x, y, room, 48.0), |pen, t, area| pen.round(area, 14.0, &t.field));
    let icon = |x: f64, words: &str, pick: Pick, act: fn(u32)| {
        let area = rect(x, y + 8.0, 32.0, 32.0);
        form.known(words, area);
        form.press(area, 16.0, move || later(move || act(id)));
        form.paint(area, move |pen, t, area| pen.icon(pick(&t.icons), area.origin.x + 8.0, area.origin.y + 8.0, 16.0, &t.accent));
    };
    icon(x + 10.0, if plays { "Pause" } else { "Play" }, if plays { |i| &i.pause } else { |i| &i.play }, turn);
    icon(x + 44.0, "Back 15 seconds", |i| &i.sooner, |id| { let at = played(id).0; play(id, (at - 15.0).max(0.0)); });
    let long = call.long;
    let bar = rect(x + 90.0, y, room - 90.0 - 16.0, 48.0);
    form.paint(bar, move |pen, t, area| {
        let (at, end) = played(id);
        let end = if end > 0.0 { end } else { long };
        let clock = format!("{} / {}", calls::clock(at), calls::clock(end));
        let wide = pen.text_right(&t.time, &t.grey, &clock, area.origin.x + area.size.width, area.origin.y, 48.0);
        let line = (area.size.width - wide - 16.0).max(10.0);
        pen.round(rect(area.origin.x, area.origin.y + 22.0, line, 4.0), 2.0, &t.line);
        pen.round(rect(area.origin.x, area.origin.y + 22.0, (line * f64::from(at / end.max(1.0)).clamp(0.0, 1.0)).max(4.0), 4.0), 2.0, &t.accent);
    });
    let words = if call.is_kept { "The sound stays until you delete the call.".to_string() } else { format!("The sound is deleted by itself on {}.", { let (month, day) = when::leaf(id + SOUND_KEPT); format!("{day} {month}") }) };
    let wide = themed(|t| t.note.width(&words)).ceil();
    grey(form, rect(x + 4.0, y + 56.0, room, 18.0), &words);
    let kept = call.is_kept;
    if wide + 130.0 < room {
        link(form, x + wide + 8.0, y + 52.0, if kept { "Delete It After 30 Days" } else { "Keep It" }, move || change(id, |call| call.is_kept = !kept));
    }
    y + 94.0
}

fn is_playing(id: u32) -> bool {
    STATE.with_borrow(|state| state.sound.as_ref().is_some_and(|(of, sound)| *of == id && sound.isPlaying()))
}

/// Where the sound of a call is, and how long it is. Before it was played it is not open, and then both are 0.
fn played(id: u32) -> (f32, f32) {
    STATE.with_borrow(|state| state.sound.as_ref().filter(|(of, _)| *of == id).map_or((0.0, 0.0), |(_, sound)| (sound.currentTime() as f32, sound.duration() as f32)))
}

/// Plays a call, or stops for now.
fn turn(id: u32) {
    if is_playing(id) {
        STATE.with_borrow(|state| if let Some((_, sound)) = &state.sound { sound.pause(); });
        return stead::glide();
    }
    let (at, end) = played(id);
    play(id, if end > 0.0 && at > end - 0.5 { 0.0 } else { at });
}

/// Plays a call from this second on.
fn play(id: u32, at: f32) {
    let Some(file) = calls::sound(&dir(), id) else { return };
    if STATE.with_borrow(|state| state.sound.as_ref().map(|sound| sound.0)) != Some(id) {
        let sound = NSSound::initWithContentsOfFile_byReference(NSSound::alloc(), &NSString::from_str(&file.to_string_lossy()), true);
        let Some(sound) = sound else { return toast::warn("The sound of this call cannot be played.") };
        STATE.with_borrow_mut(|state| state.sound = Some((id, sound)));
    }
    let was = is_playing(id);
    STATE.with_borrow(|state| if let Some((_, sound)) = &state.sound {
        sound.setCurrentTime(f64::from(at));
        // One that was paused goes on, and any other one begins.
        if !was && !sound.resume() {
            sound.play();
        }
    });
    if !was {
        stead::glide();
        roll(id);
    }
}

/// The time goes on while something is played. Where nobody sees the page any more it ends.
fn roll(id: u32) {
    crate::later(200, move || {
        if !is_playing(id) {
            return stead::glide();
        }
        if stead::is(What::Calls) {
            stead::redraw();
            return roll(id);
        }
        STATE.with_borrow(|state| if let Some((_, sound)) = &state.sound { sound.pause(); });
    });
}

/// Shows where that was said, and plays it.
fn go(id: u32, at: f32) {
    STATE.with_borrow_mut(|state| (state.tab, state.goes) = (Tab::Said, Some(at)));
    play(id, at);
    stead::renew();
}

fn summary(form: &Form, call: &Call, doing: Option<&str>, x: f64, y: f64, room: f64) -> f64 {
    let (page, id, own, mut y) = (form.page, call.id, &call.summary, y);
    let writer = recorder::writer();
    if own.is_empty() {
        page.part("no summary");
        let words = match (doing, writer) {
            (Some(_), _) => "The summary comes here when the call is over.".to_string(),
            _ if call.lines.is_empty() && call.notes.trim().is_empty() => "Nothing was heard in this call, so there is nothing to write up.".into(),
            (None, None) => "Claude or ChatGPT can write up every call when it is over: what was decided, and who does what. Turn that on in Settings. The words of the call go to them then, and never its sound.".into(),
            (None, Some(helper)) => format!("{} can write up this call. Its words and your notes go there, and never its sound.", helper.name()),
        };
        y += say(form, x, y, room, &words) + 12.0;
        if doing.is_none() && writer.is_none() {
            button(form, x, y, |i| &i.spark, "Open Settings", || prefs::open(prefs::Tab::General, None));
            y += BUTTON;
        } else if doing.is_none() && !(call.lines.is_empty() && call.notes.trim().is_empty()) {
            button(form, x, y, |i| &i.spark, "Write It Up", move || _ = recorder::sum(id));
            y += BUTTON;
        }
        return y + 26.0;
    }
    if !own.short.is_empty() {
        page.part("short");
        y = paragraph(form, x, y, room, &own.short) + 22.0;
    }
    let points = |title: &str, all: &[Point], mut y: f64| {
        page.part("points");
        y = heading(form, x, y, room, title);
        for point in all {
            y = item(form, id, x, y, room, &point.words, &point.note, point.at);
        }
        y + 18.0
    };
    for (title, all) in own.parts() {
        y = points(title, all, y);
    }
    if !own.tasks.is_empty() {
        page.part("tasks");
        y = heading(form, x, y, room, "Who does what");
        for task in &own.tasks {
            let who = if task.is_mine { "You" } else { &task.who };
            let under = [who, &task.by].into_iter().filter(|one| !one.is_empty()).collect::<Vec<_>>().join(" \u{b7} ");
            y = item(form, id, x, y, room, &task.words, &under, task.at);
        }
        y += 18.0;
    }
    page.part("written by");
    let words = format!("{} wrote this {} and can be wrong.", if own.by.is_empty() { "A helper" } else { &own.by }, when::in_mail(own.made, when::now()));
    grey(form, rect(x, y, room, 18.0), &words);
    if doing.is_none() && writer.is_some() {
        link(form, x + themed(|t| t.note.width(&words)).ceil() + 4.0, y - 4.0, "Write It Again", move || _ = recorder::sum(id));
    }
    y + 40.0
}

fn paragraph(form: &Form, x: f64, y: f64, room: f64, words: &str) -> f64 {
    let lines = themed(|t| Pen::lines(&t.side, words, room));
    text(form, rect(x, y, room, 21.0 * lines as f64), words, move |pen, t, area, words| pen.paragraph(&t.side, &t.text, words, area.origin.x, area.origin.y, 21.0, area.size.width, lines));
    y + 21.0 * lines as f64
}

/// One point of a summary, with the time at which it was said. That time leads there.
fn item(form: &Form, id: u32, x: f64, y: f64, room: f64, words: &str, under: &str, at: Option<f32>) -> f64 {
    form.paint(rect(x + 4.0, y + 8.0, 5.0, 5.0), |pen, t, area| pen.disc(area, &t.accent));
    let mut wide = room - 20.0;
    if let Some(at) = at {
        let clock = calls::clock(at);
        let size = themed(|t| t.time.width(&clock)).ceil() + 14.0;
        let area = rect(x + room - size, y, size, 21.0);
        text(form, area, &clock, |pen, t, area, words| _ = pen.text(&t.time, &t.accent, words, area.origin.x + 7.0, area.origin.y, 21.0, area.size.width));
        form.hit(area, 8.0, move || later(move || go(id, at)));
        wide -= size + 8.0;
    }
    let mut end = paragraph(form, x + 20.0, y, wide, words);
    if !under.is_empty() {
        grey(form, rect(x + 20.0, end, wide, 18.0), under);
        end += 18.0;
    }
    end + 8.0
}

fn said(form: &Form, call: &Call, doing: Option<&str>, x: f64, y: f64, room: f64) -> f64 {
    let (page, id, mut y) = (form.page, call.id, y);
    let has_sound = calls::sound(&dir(), id).is_some();
    if call.lines.is_empty() {
        page.part("nothing said");
        let words = match () {
            () if doing.is_some() => "The words come here.",
            () if !recorder::can_read() => "The part that reads speech did not come with this build. It needs Xcode's command line tools on the Mac that builds the app.",
            () => "No words were heard.",
        };
        return y + say(form, x, y, room, words) + 26.0;
    }
    if doing.is_none() {
        y = strangers(form, call, x, y, room);
    }
    let goes = STATE.with_borrow_mut(|state| state.goes.take());
    let spoken = call.spoken();
    let target = goes.and_then(|at| spoken.iter().rposition(|line| line.from <= at + 0.5));
    for (n, line) in spoken.iter().enumerate() {
        // Hours of words are thousands of parts, and none of them ever moves alone.
        page.part("words");
        if target == Some(n) {
            let top = (y - 90.0).max(0.0);
            crate::later(60, move || stead::scroll(top));
        }
        let (name, is_mine, at) = (call.name(line.voice), line.voice == Voice::Me, line.from);
        let used = themed(|t| t.strong.width(&name)).ceil().min(room - 80.0);
        text(form, rect(x, y, used + 2.0, 20.0), &name, move |pen, t, area, words| _ = pen.text(&t.strong, if is_mine { &t.accent } else { &t.text }, words, area.origin.x, area.origin.y, 20.0, area.size.width));
        let clock = calls::clock(at);
        let area = rect(x + used + 6.0, y, themed(|t| t.time.width(&clock)).ceil() + 14.0, 20.0);
        text(form, area, &clock, |pen, t, area, words| _ = pen.text(&t.time, &t.grey, words, area.origin.x + 7.0, area.origin.y, 20.0, area.size.width));
        if has_sound {
            form.hit(area, 8.0, move || later(move || play(id, at)));
        }
        y = paragraph(form, x, y + 21.0, room, &line.words) + 16.0;
    }
    page.part("after words");
    if !call.names.is_empty() && doing.is_none() {
        link(form, x - 8.0, y, "The Names Are Wrong", move || change(id, |call| call.names.clear()));
        y += 34.0;
    }
    y + 14.0
}

/// Asks whose voice it is, with what they said, once for each that has no name yet.
fn strangers(form: &Form, call: &Call, x: f64, y: f64, room: f64) -> f64 {
    let (id, mut y) = (call.id, y);
    let mut free: Vec<String> = call.guests.iter().map(|(name, address)| if name.trim().is_empty() { address.clone() } else { name.trim().to_string() }).collect();
    // Meet has seen who came.
    let came: Vec<String> = call.people.iter().filter(|name| !free.iter().any(|guest| guest.to_lowercase().contains(&name.to_lowercase()))).cloned().collect();
    free.extend(came);
    free.retain(|name| !call.names.values().any(|one| one == name));
    for voice in call.strangers().into_iter().take(VOICES) {
        let Some(sample) = call.sample(voice) else { continue };
        form.page.part(&format!("voice {voice}"));
        let quote = format!("\u{201c}{}\u{201d}", sample.words);
        let lines = themed(|t| Pen::lines(&t.note, &quote, room - 32.0)).clamp(1, 2);
        // The names wrap, so how high it is comes out before anything is drawn.
        let (left, right) = (x + 16.0, x + room - 16.0);
        let widths: Vec<f64> = free.iter().map(|name| themed(|t| t.side.width(name)).ceil() + 33.0).collect();
        let (mut at, mut rows) = (left, 1);
        for wide in &widths {
            if at > left && at + wide > right {
                (at, rows) = (left, rows + 1);
            }
            at += wide;
        }
        let names = if free.is_empty() { 0.0 } else { f64::from(rows) * (CHIP + 7.0) };
        let high = 42.0 + 18.0 * lines as f64 + names + 40.0;
        form.paint(rect(x, y, room, high), |pen, t, area| pen.round(area, 14.0, &t.band));
        text(form, rect(left, y + 10.0, room - 32.0, 20.0), &format!("Who said this? ({})", call.name(Voice::Other(voice))), |pen, t, area, words| _ = pen.text(&t.strong, &t.text, words, area.origin.x, area.origin.y, 20.0, area.size.width));
        let from = sample.from;
        text(form, rect(left, y + 32.0, room - 32.0, 18.0 * lines as f64), &quote, move |pen, t, area, words| pen.paragraph(&t.note, &t.grey, words, area.origin.x, area.origin.y, 18.0, area.size.width, lines));
        if calls::sound(&dir(), id).is_some() {
            form.hit(rect(left - 6.0, y + 30.0, room - 20.0, 18.0 * lines as f64 + 4.0), 8.0, move || later(move || play(id, from)));
        }
        let (mut at, mut line) = (left, y + 42.0 + 18.0 * lines as f64);
        for (name, wide) in free.iter().zip(&widths) {
            if at > left && at + wide > right {
                (at, line) = (left, line + CHIP + 7.0);
            }
            let own = name.clone();
            at = chip(form, at, line, name, false, move || { let own = own.clone(); later(move || change(id, |call| _ = call.names.insert(voice, own))) });
        }
        // Somebody can be there who was not invited.
        let mut own = Form::new(form.page);
        (own.x, own.y) = (left, y + high - 34.0);
        own.field("", "", if free.is_empty() { "Type their name" } else { "Or somebody else" }, left + 220.0, move |typed| _ = calls::change(&dir(), id, |call| {
            if typed.trim().is_empty() { call.names.remove(&voice); } else { call.names.insert(voice, typed.trim().into()); }
        }));
        button(form, left + 230.0, y + high - 37.0, |i| &i.check, "OK", renew);
        y += high + 12.0;
    }
    if call.strangers().is_empty() || !settings::with(|settings| settings.reads_meet) {
        return y;
    }
    form.page.part("names");
    if !meet::is_allowed() {
        link(form, x - 8.0, y, "Read Names from Google Meet Next Time\u{2026}", meet::ask);
        return y + 40.0;
    }
    // For whoever repairs this. It has no names and nothing of what was said.
    let log = recorder::meet_log(&dir(), id);
    if call.turns.is_empty() && log.is_file() {
        link(form, x - 8.0, y, "Meet Has Shown No Names. Show What Was Seen", move || _ = std::process::Command::new("/usr/bin/open").arg("-R").arg(&log).spawn());
        y += 40.0;
    }
    y
}

fn own_notes(form: &Form, call: &Call, is_on: bool, x: f64, y: f64, room: f64) -> f64 {
    form.page.part("notes");
    if is_on {
        // Two places to write in would take the words from each other.
        return y + say(form, x, y, room, "While the call goes on, your notes are in the small panel over it. They come here when it is over.") + 26.0;
    }
    let (mtm, id) = (form.page.mtm(), call.id);
    let old = STATE.with_borrow(|state| state.writes.as_ref().filter(|writes| writes.0 == id).map(|writes| writes.1.clone()));
    let high = 260.0;
    let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), rect(x, y, room, high));
    scroll.setHasVerticalScroller(true);
    scroll.setBorderType(NSBorderType::BezelBorder);
    let is_new = old.is_none();
    let view = old.unwrap_or_else(|| {
        let view = NSTextView::initWithFrame(NSTextView::alloc(mtm), rect(0.0, 0.0, room, high));
        view.setRichText(false);
        view.setAllowsUndo(true);
        view.setFont(Some(&NSFont::systemFontOfSize(14.0)));
        view.setTextContainerInset(NSSize::new(6.0, 8.0));
        view.setString(&NSString::from_str(&call.notes));
        view.setAccessibilityLabel(Some(&NSString::from_str("My notes")));
        view
    });
    scroll.setDocumentView(Some(&view));
    form.add(&scroll);
    if is_new {
        STATE.with_borrow_mut(|state| state.writes = Some((id, view, call.notes.clone())));
        watch(id);
    } else if STATE.with_borrow(|state| state.typed) {
        form.page.window().inspect(|window| _ = window.makeFirstResponder(Some(&view)));
    }
    y + high + 10.0 + say(form, x, y + high + 10.0, room, "Only you see these. They help whoever writes the summary, and never go along when you share the call.") + 26.0
}

/// Keeps what the person writes, a moment after they do.
fn watch(id: u32) {
    crate::later(1_000, move || if STATE.with_borrow(|state| state.writes.as_ref().is_some_and(|writes| writes.0 == id)) {
        write_down();
        watch(id);
    });
}

fn write_down() {
    let new = STATE.with_borrow_mut(|state| state.writes.as_mut().and_then(|(id, text, saved)| {
        let now = text.string().to_string();
        (now != *saved).then(|| { saved.clone_from(&now); (*id, now) })
    }));
    if let Some((id, words)) = new && let Err(trouble) = calls::change(&dir(), id, |call| call.notes = words) {
        toast::warn(&format!("Your notes could not be saved. {trouble}"));
    }
}

/// The person goes somewhere else.
fn keep_notes() {
    write_down();
    if let Some((id, text, words)) = STATE.with_borrow_mut(|state| state.writes.take()) {
        STATE.with_borrow_mut(|state| if let Some(call) = Arc::make_mut(&mut state.all).iter_mut().find(|call| call.id == id) { call.notes = words });
        // It may be the one that has the keyboard right now.
        if let Some(mtm) = MainThreadMarker::new() {
            let old = dispatch2::MainThreadBound::new(text, mtm);
            later(move || drop(old));
        }
    }
}

fn share(form: &Form, call: &Call, x: f64, y: f64, room: f64) -> f64 {
    let id = call.id;
    if call.lines.is_empty() && call.summary.is_empty() {
        return y;
    }
    form.page.part("share");
    let mut y = heading(form, x, y, room, "Share it");
    let part = part_of(call);
    let mut at = x;
    for (one, name) in [(Share::Both, "Summary and Transcript"), (Share::Summary, "Only the Summary"), (Share::Transcript, "Only the Transcript")] {
        let has = match one { Share::Both => !call.summary.is_empty() && !call.lines.is_empty(), Share::Summary => !call.summary.is_empty(), Share::Transcript => !call.lines.is_empty() };
        if has {
            at = chip(form, at, y, name, one == part, move || {
                STATE.with_borrow_mut(|state| state.share = one);
                stead::glide();
            });
        }
    }
    y += CHIP + 12.0;
    let mut at = x;
    let ways: [(Pick, &str, fn(&Call)); 4] = [(|i| &i.email, "Email It", mail), (|i| &i.pdf, "Save as PDF", save_pdf), (|i| &i.plain, "Save as Text", save_text), (|i| &i.papers, "Copy", copy)];
    for (icon, name, act) in ways {
        let wide = themed(|t| t.side.width(name)).ceil() + 52.0;
        if at > x && at + wide > x + room {
            (at, y) = (x, y + BUTTON + 8.0);
        }
        at = button(form, at, y, icon, name, move || {
            keep_notes();
            // As it is on the disk now, with every name that was just given.
            if let Some(call) = calls::of(&dir(), id) { act(&call) }
        });
    }
    y + BUTTON + 26.0
}

/// What goes along when the person shares this call. Without a summary it is the transcript.
fn part_of(call: &Call) -> Share {
    let part = STATE.with_borrow(|state| state.share);
    match (call.summary.is_empty(), call.lines.is_empty()) {
        (true, _) => Share::Transcript,
        (_, true) => Share::Summary,
        _ => part,
    }
}

fn words(call: &Call, part: Share) -> String {
    calls::text(call, part, &when::in_full(call.id), &own_name())
}

/// Opens a mail to the others. The summary is in it, and the transcript hangs on it. The person reads it and sends it.
fn mail(call: &Call) {
    let part = part_of(call);
    let to: Vec<String> = call.guests.iter().map(|(name, address)| engine::compose::person(name, address)).collect();
    let names: Vec<&str> = call.guests.iter().map(|(name, _)| agenda::day::first(name)).filter(|name| !name.is_empty()).collect();
    let hello = if names.is_empty() { "Hi,".to_string() } else { format!("Hi {},", agenda::day::list(&names, 3)) };
    let begin = match part { Share::Transcript => "Here is the transcript of our call.", Share::Summary => "Here are the notes from our call.", Share::Both => "Here are the notes from our call. The transcript is attached." };
    let body = if part == Share::Transcript { format!("{hello}\n\n{begin}\n") } else { format!("{hello}\n\n{begin}\n\n{}", words(call, Share::Summary)) };
    let mut file = None;
    if part != Share::Summary {
        let folder = std::env::temp_dir().join(format!("mailwoot/calls/{}", call.id));
        let path = folder.join(format!("{}.pdf", calls::file_name(call, Share::Transcript)));
        if std::fs::create_dir_all(&folder).is_err() || !pdf(call, Share::Transcript, &path) {
            return toast::warn("The transcript could not be made into a PDF, so there is no mail either.");
        }
        file = Some(path);
    }
    composer::write_for(&call.account, &to.join(", "), &format!("{}: notes", call.title), &body);
    file.inspect(|file| composer::attach_to_new(std::slice::from_ref(file)));
}

fn save(call: &Call, end: &str, write: impl FnOnce(&Path) -> bool) {
    let folder = files::downloads();
    let path: PathBuf = files::free(&folder, &format!("{}.{end}", calls::file_name(call, part_of(call))));
    if std::fs::create_dir_all(&folder).is_ok() && write(&path) { files::saved(vec![path]) } else { toast::warn("The call could not be saved. Look at the folder for attachments in Settings.") }
}

fn save_pdf(call: &Call) {
    save(call, "pdf", |path| pdf(call, part_of(call), path));
}

fn save_text(call: &Call) {
    save(call, "txt", |path| std::fs::write(path, words(call, part_of(call))).is_ok());
}

fn copy(call: &Call) {
    crate::paper::keep(&words(call, part_of(call)));
    toast::show("Copied", None, 4.0);
}

/// Writes a call as a PDF, black on white. AppKit breaks its lines and its pages.
fn pdf(call: &Call, part: Share, path: &Path) -> bool {
    let Some(mtm) = MainThreadMarker::new() else { return false };
    let info = NSPrintInfo::new();
    info.setTopMargin(56.0);
    info.setBottomMargin(56.0);
    info.setLeftMargin(56.0);
    info.setRightMargin(56.0);
    info.setVerticallyCentered(false);
    info.setHorizontallyCentered(false);
    let url = files::url(path);
    // SAFETY: the keys are the ones that AppKit exports, with the types that they ask for.
    unsafe {
        info.setJobDisposition(NSPrintSaveJob);
        let about = info.dictionary();
        let () = msg_send![&about, setObject: &*url, forKey: NSPrintJobSavingURL];
    }
    let view = NSTextView::initWithFrame(NSTextView::alloc(mtm), rect(0.0, 0.0, info.paperSize().width - 112.0, 100.0));
    let words = words(call, part);
    view.setString(&NSString::from_str(&words));
    view.setFont(Some(&NSFont::systemFontOfSize(11.0)));
    // SAFETY: a name that AppKit has had since macOS 10.14. Paper is white, whatever the window looks like.
    objc2_app_kit::NSAppearanceCustomization::setAppearance(&*view, objc2_app_kit::NSAppearance::appearanceNamed(unsafe { objc2_app_kit::NSAppearanceNameAqua }).as_deref());
    for (range, size) in heads(&words) {
        view.setFont_range(&NSFont::boldSystemFontOfSize(size), range);
    }
    view.sizeToFit();
    let job = NSPrintOperation::printOperationWithView_printInfo(&view, &info);
    job.setJobTitle(Some(&NSString::from_str(&call.title)));
    job.setShowsPrintPanel(false);
    job.setShowsProgressPanel(false);
    job.runOperation() && path.is_file()
}

/// Which lines are printed bold and how large: the title, the headings, and who speaks. Places are counted as macOS does, in units of UTF-16.
fn heads(words: &str) -> Vec<(NSRange, f64)> {
    let (mut all, mut at, mut before, mut talks) = (vec![], 0, "", false);
    let lines: Vec<&str> = words.split('\n').collect();
    for (n, line) in lines.iter().copied().enumerate() {
        let long = line.encode_utf16().count();
        // Headings differ from call to call. Each stands alone, with its points right under it.
        let is_head = n > 0 && !talks && before.is_empty() && (line == "Transcript" || lines.get(n + 1).is_some_and(|next| next.starts_with("- ")) && !line.starts_with("- "));
        let speaks = talks && before.is_empty() && line.rsplit_once("  ").is_some_and(|(_, clock)| clock.contains(':') && clock.chars().all(|c| c.is_ascii_digit() || c == ':'));
        if long > 0 && (n == 0 || is_head || speaks) {
            all.push((NSRange::new(at, long), if n == 0 { 18.0 } else if is_head { 13.0 } else { 11.0 }));
        }
        talks |= is_head && line == "Transcript";
        before = line;
        at += long + 1;
    }
    all
}

/// The client, the mail and the event of a call, each of which the person can change.
fn linked_to(form: &Form, call: &Call, x: f64, y: f64, room: f64) -> f64 {
    let (page, id) = (form.page, call.id);
    page.part("linked");
    let mut y = heading(form, x, y, room, "Belongs to");
    let event = planner::book().events.iter().find(|event| !call.event.is_empty() && crate::brief::meeting_of(event).key == call.event).cloned();
    ground(form, x, y, room, 2 + usize::from(event.is_some()));
    let line = 46.0;
    let label = |y: f64, words: &str| text(form, rect(x + 14.0, y, 70.0, line), words, |pen, t, area, words| _ = pen.text(&t.side, &t.grey, words, area.origin.x, area.origin.y, 46.0, area.size.width));
    let most = room - 90.0 - 90.0;

    label(y, "Client");
    let mut firms: Vec<Firm> = STATE.with_borrow(|state| state.firms.iter().map(named).collect());
    if let Some(own) = firm_of(&call.client).filter(|own| !firms.iter().any(|firm| firm.place == own.place)) {
        firms.insert(0, own);
    }
    let places: Vec<String> = std::iter::once(String::new()).chain(firms.iter().map(|firm| firm.place.clone())).collect();
    let names: Vec<String> = std::iter::once("None".to_string()).chain(firms.iter().map(|firm| firm.name.clone())).collect();
    let now = places.iter().position(|place| *place == call.client).unwrap_or(0);
    fit(form.menu(rect(x + 86.0, y + 10.0, 100.0, 26.0), "Client", &names, now, move |n| {
        let place = places.get(n).cloned().unwrap_or_default();
        later(move || {
            change(id, |call| call.client = place);
            if let Some(call) = calls::of(&dir(), id) { look_for_mail(&call) }
        });
    }), most);
    if let Some(firm) = firm_of(&call.client) {
        logo(form, &firm, rect(x + room - 104.0, y + 11.0, 24.0, 24.0));
        let place = firm.place.clone();
        link(form, x + room - 72.0, y + 10.0, "Show", move || client::open(&place));
    }
    y += line;

    label(y, "Email");
    let mut mails: Vec<(u32, u32, String)> = STATE.with_borrow(|state| if state.choices.0 == id { state.choices.1.clone() } else { vec![] });
    if let Some((mail, date)) = call.mail && !mails.iter().any(|one| (one.0, one.1) == (mail, date)) {
        let mut subject = None;
        // Another mail of a conversation that is in the list is the same choice.
        with_mails(|all| if all.is_of(mail, date) {
            let with = all.conversation(mail).map(|one| one.1).unwrap_or_default();
            if let Some(one) = mails.iter_mut().find(|one| with.contains(&one.0)) { (one.0, one.1) = (mail, date) } else { subject = all.brief(mail).map(|one| one.1) }
        });
        if let Some(subject) = subject {
            mails.insert(0, (mail, date, subject));
        }
    }
    let names: Vec<String> = std::iter::once("None".to_string()).chain(mails.iter().map(|one| one.2.clone())).collect();
    let now = call.mail.and_then(|mail| mails.iter().position(|one| (one.0, one.1) == mail)).map_or(0, |n| n + 1);
    fit(form.menu(rect(x + 86.0, y + 10.0, 100.0, 26.0), "Email", &names, now, move |n| {
        let mail = n.checked_sub(1).and_then(|n| mails.get(n)).map(|one| (one.0, one.1));
        later(move || change(id, |call| call.mail = mail));
    }), most);
    if let Some((mail, date)) = call.mail {
        link(form, x + room - 72.0, y + 10.0, "Show", move || client::show(mail, date));
    }
    y += line;

    if let Some(event) = event {
        label(y, "Calendar");
        text(form, rect(x + 90.0, y, most, line), &format!("{}, {}", event.title, crate::card::time(&event)), |pen, t, area, words| _ = pen.text(&t.side, &t.text, words, area.origin.x, area.origin.y, 46.0, area.size.width));
        let start = event.start;
        link(form, x + room - 72.0, y + 10.0, "Show", move || { crate::week::open(); crate::week::go(start); });
        y += line;
    }
    y + 22.0
}

/// A long name does not push the menu over what stands beside it.
fn fit(menu: Retained<objc2_app_kit::NSPopUpButton>, most: f64) {
    let size = menu.frame().size;
    if size.width > most {
        menu.setFrameSize(NSSize::new(most, size.height));
    }
}

/// Trial only: three calls that nobody had, one of them with everything on it.
pub fn pretend() {
    use agent::calls::{Line, Summary, Task, Topic};
    let (now, dir) = (when::now(), dir());
    let guests = |all: &[(&str, &str)]| all.iter().map(|(name, address)| (name.to_string(), address.to_string())).collect::<Vec<_>>();
    let line = |from: f32, till: f32, voice: Voice, words: &str| Line { from, till, voice, words: words.into(), times: vec![] };
    let place = "chenandmoss.example";
    let mut mail = None;
    with_mails(|mails| if let Some(last) = mails.latest(&crate::tour::mails(), 200).into_iter().find(|one| mails.sender(one.mail).is_some_and(|who| who.1.ends_with(place))) { mail = Some((last.mail, last.date)) });
    let people = guests(&[("Laura Chen", "laura@chenandmoss.example"), ("Owen Moss", "owen@chenandmoss.example")]);
    let point = |words: &str, note: &str, at: f32| Point { words: words.into(), note: note.into(), at: Some(at) };
    let task = |who: &str, words: &str, by: &str, at: f32, is_mine: bool| Task { who: who.into(), words: words.into(), by: by.into(), at: Some(at), is_mine, is_done: false };
    let first = Call {
        id: now - 5_400, end: now - 3_500, title: "The winter panels".into(), guests: people.clone(), client: place.into(), mail, long: 1_884.0, names: HashMap::from([(1, "Laura Chen".to_string())]).into_iter().collect(),
        lines: vec![
            line(2.0, 9.0, Voice::Me, "Good to see you both. Shall we start with the big panel?"),
            line(10.0, 24.0, Voice::Other(1), "Yes. We measured the wall again, and it takes three metres and forty now, so the panel can be wider than we said."),
            line(26.0, 38.0, Voice::Other(2), "That changes the frame as well. I would rather have oak than the painted one, if the price stays under six thousand."),
            line(40.0, 52.0, Voice::Me, "Oak works. I send you the new price tomorrow, and then the panels can be with you on the twelfth of January."),
            line(54.0, 63.0, Voice::Other(1), "The twelfth is good, before ten in the morning if you can."),
        ],
        notes: "wall 3.40 m\nask the workshop about oak".into(),
        summary: Summary {
            short: "The big panel gets wider because the wall is 3.40 m, and its frame is oak. The panels arrive on 12 January, and a new price comes first.".into(),
            topics: vec![
                Topic { name: "The big panel".into(), points: vec![point("It is as wide as the wall allows, which is 3.40 m now.", "wall 3.40 m", 10.0), point("Owen would rather have an oak frame than a painted one, as long as the price stays under 6,000.", "ask the workshop about oak", 26.0)] },
                Topic { name: "Delivery".into(), points: vec![point("The panels come on 12 January, before ten in the morning.", "", 54.0)] },
            ],
            tasks: vec![task("", "Send the new price", "tomorrow", 40.0, true), task("Owen Moss", "Confirm the oak frame", "", 26.0, false)],
            by: "Claude".into(), made: now - 3_400, ..Summary::default()
        },
        ..Call::default()
    };
    let second = Call { id: now - 90_000, end: now - 89_000, title: "Call at 14:05".into(), long: 760.0, lines: vec![line(1.0, 6.0, Voice::Other(0), "Can you hear me now?")], ..Call::default() };
    let third = Call { id: now - 180_000, end: now - 177_000, title: "Prices for the spring".into(), guests: people[..1].to_vec(), client: place.into(), long: 2_640.0, summary: Summary { short: "The spring prices stay as they are until March.".into(), by: "Claude".into(), made: now - 176_000, ..Summary::default() }, ..Call::default() };
    for call in [first, second, third] {
        if let Err(trouble) = calls::save(&dir, &call) {
            println!("a call was not saved: {trouble}");
        }
    }
    renew();
}

/// Trial only: how many calls there are, and the newest one.
pub fn told() -> (usize, u32) {
    let all = shown();
    (all.len(), all.first().map_or(0, |call| call.id))
}

/// Trial only: the page of a call shows its words, its notes or what was written about it.
pub fn turn_to(n: usize) {
    STATE.with_borrow_mut(|state| state.tab = [Tab::Summary, Tab::Said, Tab::Notes][n]);
    stead::renew();
}

/// Trial only: this call as it is while it goes on.
pub fn live() -> Option<Call> {
    shown().into_iter().next().map(|call| Call { id: when::now(), end: 0, summary: Default::default(), notes: "wall 3.40 m".into(), ..call })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pdf_has_its_headings_where_macos_counts_them() {
        let words = "Caf\u{e9} \u{1f642}\n14:00, 3 minutes\n\nThey met.\n\nPaper\n- Transcript\n\nTranscript\n\nLaura  0:12\nDecided\n\nYou  1:02:03\nA time  soon";
        let units: Vec<u16> = words.encode_utf16().collect();
        let all: Vec<(String, f64)> = heads(words).into_iter().map(|(range, size)| (String::from_utf16(&units[range.location..range.location + range.length]).unwrap(), size)).collect();
        let all: Vec<(&str, f64)> = all.iter().map(|(words, size)| (words.as_str(), *size)).collect();
        assert_eq!(all, [("Caf\u{e9} \u{1f642}", 18.0), ("Paper", 13.0), ("Transcript", 13.0), ("Laura  0:12", 11.0), ("You  1:02:03", 11.0)]);
    }
}
