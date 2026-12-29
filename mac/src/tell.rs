//! The small window that a key opens over any app: the person says or types "tell Laura I'm running 10 late", and the mail is there to be read and sent. It listens at once, except in a call. Claude or ChatGPT
//! writes the words, and whom the name means is found on this Mac. Where more than one person fits it asks, and nothing leaves before the person has seen the address and the words and presses Send.
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::ptr::{NonNull, null_mut};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use agenda::day;
use agent::claude::{Question, Said, Stop};
use agent::tell::{self, Ask, Choice, Found, ROWS, Told};
use agent::{Helper, Reach};
use block2::RcBlock;
use dispatch2::{DispatchQueue, MainThreadBound};
use engine::people::People;
use engine::{compose, ready, when};
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAccessibility, NSAnimatablePropertyContainer, NSApplication, NSColor, NSEvent, NSEventMask, NSEventModifierFlags as Held, NSFocusRingType, NSFont, NSScreen, NSTextField, NSTextInputClient, NSTextView, NSView, NSVisualEffectView,
};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSPointInRect, NSRange, NSString};

use crate::calls::page::{Ink, capsule, capsule_wide, line, looks, paragraph, width};
use crate::draw::{Pen, Theme, rect, rgba, themed};
use crate::forms::{Form, Page};
use crate::meeting::{self, Panel};
use crate::recorder::{self, ENOUGH, FORGETS, Heard, LISTENS};
use crate::spark::{self, Light, Play};
use crate::{agents, brief, claude, client, composer, hover, needs, planner, prefs, settings, sound, touch};

const WIDE: f64 = 620.0;
const EDGE: f64 = 14.0;
const INNER: f64 = WIDE - 2.0 * EDGE;
const GAP: f64 = 12.0;
const ROUND: f64 = 28.0;
/// The box for the sentence, a button in it, a row with a person, and the buttons at the foot.
const BOX: f64 = 58.0;
const DOT: f64 = 40.0;
const ROW: f64 = 58.0;
const BIG: f64 = 40.0;
const HEAD: f64 = 30.0;
/// A line of small words, and one of the mail.
const SMALL: f64 = 20.0;
const STEP: f64 = 22.5;
/// So high is the text of the mail at least and at most.
const TEXT: (f64, f64) = (110.0, 320.0);
/// How far down on the screen it opens, as a part of its height.
const DOWN: f64 = 0.2;
/// How long an answer may take, and how long what was not sent waits for the person to come back.
const PATIENCE: u64 = 3 * 60_000;
const KEPT: Duration = Duration::from_secs(600);
/// So many levels are kept for the bars.
const WAVE: usize = 8;

const NAME: &str = "Tell Mailwoot";
const HINT: &str = "Say it, or type it";
const TYPED: &str = "Tell Laura I\u{2019}m running 10 late";

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Step {
    /// The person says or types whom to tell what.
    #[default]
    Asks,
    Works,
    /// Somebody has to be picked.
    Which,
    Ready,
    Sent,
}

/// What one recipient waits for.
#[derive(Clone, Default)]
struct Pick {
    said: String,
    title: String,
    rows: Vec<Choice>,
    typed: String,
    found: Vec<Choice>,
    /// Somebody who is there already gets another one in their place.
    instead: Option<usize>,
}

struct Open {
    panel: Retained<Panel>,
    blur: Retained<NSVisualEffectView>,
    page: Retained<Page>,
    ring: Retained<Light>,
    /// Where the subject and the text are written.
    subject: Option<Retained<NSTextField>>,
    text: Option<Retained<NSTextView>>,
}

#[derive(Default)]
struct State {
    open: Option<Open>,
    step: Step,
    words: String,
    /// What to do about the sound that comes in, while the microphone is on.
    ear: Option<Arc<AtomicU8>>,
    /// The microphone is off, and the last words are still being read.
    reads: bool,
    /// Something was said.
    speaks: bool,
    wave: VecDeque<f32>,
    /// How far the part that reads speech is, while it gets ready.
    loading: Option<f64>,
    /// Said under the box instead of the usual words.
    note: String,
    /// The sentence was no mail, so the panel beside the mail can have it.
    is_other: bool,
    stop: Option<Stop>,
    since: Option<Instant>,
    /// Names for whom nobody is found yet, and those that are found, each with what the person called them.
    left: VecDeque<String>,
    to: Vec<(String, Choice)>,
    pick: Pick,
    people: Option<People>,
    /// Who is in a meeting today, and the account that has it.
    today: Vec<(Choice, String)>,
    subject: String,
    text: String,
    /// The mail that is on its way.
    marker: String,
    /// When it was closed.
    closed: Option<Instant>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
    /// The number of the last question, sentence or mail. What comes back for an older one is not listened to.
    static TURN: Cell<u64> = const { Cell::new(0) };
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with_borrow_mut(f)
}

fn next() -> u64 {
    TURN.set(TURN.get() + 1);
    TURN.get()
}

fn step() -> Step {
    with(|state| state.step)
}

fn is_there() -> bool {
    with(|state| state.open.is_some())
}

/// Something is written here that would be lost if the program began anew.
pub fn busy() -> bool {
    with(|state| state.open.is_some() || state.closed.is_some() && has_words(state))
}

fn has_words(state: &State) -> bool {
    !state.words.trim().is_empty() || !state.text.trim().is_empty()
}

/// Old views may be at work right now, so they go a moment later.
fn drop_later<T: 'static>(old: T) {
    if let Some(mtm) = MainThreadMarker::new() {
        let old = MainThreadBound::new(old, mtm);
        DispatchQueue::main().exec_async(move || drop(old));
    }
}

/// The key was pressed. Once more it ends the sentence, or closes the window.
pub fn turn() {
    if !is_there() {
        return open();
    }
    let ear = with(|state| state.ear.clone().filter(|_| state.speaks));
    match ear {
        Some(ear) => ear.store(ENOUGH, Ordering::Relaxed),
        None if step() == Step::Sent => {
            shut();
            open();
        }
        None => shut(),
    }
}

/// Opens it where the person works, without bringing the app to the front. What was not sent a moment ago is still there.
pub fn open() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    if !crate::has_accounts() {
        return crate::bring();
    }
    if is_there() {
        let panel = with(|state| state.open.as_ref().map(|open| open.panel.clone()));
        return panel.iter().for_each(|panel| panel.makeKeyAndOrderFront(None));
    }
    watch();
    let is_kept = with(|state| state.closed.take().is_some_and(|closed| closed.elapsed() < KEPT) && has_words(state));
    if !is_kept {
        with(|state| *state = State::default());
    }
    let mouse = NSEvent::mouseLocation();
    let screens = NSScreen::screens(mtm).to_vec();
    let screen = screens.iter().find(|screen| NSPointInRect(mouse, screen.frame())).or(screens.first()).map_or(rect(0.0, 0.0, 1440.0, 900.0), |screen| screen.visibleFrame());
    let top = screen.origin.y + screen.size.height * (1.0 - DOWN);
    let (panel, blur) = meeting::window(mtm, rect((screen.origin.x + (screen.size.width - WIDE) / 2.0).round(), top.round() - 100.0, WIDE, 100.0), NAME, themed(|t| t.dark));
    // It is there to be typed into.
    panel.setBecomesKeyOnlyIfNeeded(false);
    meeting::round(&blur, ROUND);
    let page = Page::new(mtm, WIDE);
    with(|state| state.open = Some(Open { panel: panel.clone(), blur, page, ring: Light::ring(mtm, ROUND - EDGE + 4.0), subject: None, text: None }));
    lay(true);
    panel.setAlphaValue(0.0);
    panel.makeKeyAndOrderFront(None);
    focus();
    touch::glide(0.16, move || panel.animator().setAlphaValue(1.0), || {});
    // In a call the others would hear it, and this would write down what the person says to them.
    if !is_kept && recorder::writer().is_some() && settings::with(|settings| settings.tell_listens) && !recorder::is_on() && recorder::app().is_none() {
        listen();
    }
}

/// Closes it. Whatever was written stays for a while, in case the person comes back.
pub fn shut() {
    keep();
    hush();
    let old = with(|state| {
        if let Some(stop) = state.stop.take() {
            stop.now();
        }
        match state.step {
            Step::Works => state.step = Step::Asks,
            Step::Sent => { let open = state.open.take(); *state = State { open, ..State::default() }; }
            _ => {}
        }
        state.closed = Some(Instant::now());
        state.open.take()
    });
    next();
    let Some(open) = old else { return };
    open.page.halt();
    open.panel.orderOut(None);
    drop_later(open);
    crate::later(KEPT.as_millis() as u64 + 1_000, || with(|state| if state.closed.is_some_and(|closed| closed.elapsed() >= KEPT) { *state = State::default() }));
}

/// The same, and nothing of it stays.
fn finish() {
    shut();
    with(|state| *state = State::default());
}

/// The microphone goes off, and what was said is not read.
fn hush() {
    let ear = with(|state| {
        (state.reads, state.speaks, state.loading) = (false, false, None);
        state.wave.clear();
        state.ear.take()
    });
    if let Some(ear) = ear {
        ear.store(FORGETS, Ordering::Relaxed);
    }
}

/// Turns the microphone on. macOS asks the person the first time.
fn listen() {
    if !recorder::can_read() || with(|state| state.ear.is_some()) {
        return;
    }
    match sound::is_allowed() {
        Some(true) => {}
        Some(false) => return note("Mailwoot may not use the microphone. System Settings has that under Privacy & Security, Microphone. You can type it here."),
        None => {
            let number = next();
            return sound::ask(move |yes| DispatchQueue::main().exec_async(move || if TURN.get() == number && is_there() && step() == Step::Asks {
                if yes { listen() } else { note("Without the microphone you can type it here.") }
            }));
        }
    }
    let (number, ear) = (next(), Arc::new(AtomicU8::new(LISTENS)));
    with(|state| {
        (state.ear, state.reads, state.speaks, state.is_other) = (Some(ear.clone()), false, false, false);
        state.words.clear();
        state.note.clear();
    });
    let begun = std::thread::Builder::new().name("dictate".into()).spawn(move || recorder::dictate(&ear, move |what| DispatchQueue::main().exec_async(move || heard(number, what))));
    if begun.is_err() {
        hush();
    }
    show_words();
    lay(false);
}

fn heard(number: u64, what: Heard) {
    if TURN.get() != number || !is_there() || step() != Step::Asks {
        return;
    }
    match what {
        Heard::Level(level, speaks) => with(|state| {
            state.speaks = speaks;
            state.wave.push_back(level);
            if state.wave.len() > WAVE {
                state.wave.pop_front();
            }
            state.open.iter().for_each(|open| open.page.setNeedsDisplay(true));
        }),
        Heard::Loading(share) => {
            with(|state| state.loading = (share < 1.0).then_some(share));
            lay(false);
        }
        Heard::Words(words) => {
            with(|state| if !words.trim().is_empty() {
                if !state.words.is_empty() { state.words.push(' ') }
                state.words.push_str(words.trim());
            });
            show_words();
        }
        Heard::Closed(spoke) => {
            with(|state| {
                (state.ear, state.reads, state.speaks) = (None, spoke, false);
                state.wave.clear();
            });
            if !spoke {
                next();
            }
            lay(false);
        }
        Heard::Deaf(why) => {
            next();
            hush();
            note(&why);
        }
        Heard::Over(is_well) => {
            next();
            hush();
            let has = with(|state| !state.words.trim().is_empty());
            match (is_well, has) {
                (true, true) => go(),
                // What came may be only half of it, so the person looks first.
                (false, true) => note("Not all of it could be read. Look at it, then press Return."),
                (true, false) => note("I did not catch that. Say it again, or type it."),
                (false, false) => note("Your words could not be read. Type it here instead."),
            }
        }
    }
}

/// Says something under the box.
fn note(words: &str) {
    with(|state| state.note = words.into());
    lay(false);
}

/// What was heard goes into the field, with the cursor behind it.
fn show_words() {
    let (words, field) = with(|state| (state.words.clone(), state.open.as_ref().and_then(|open| open.page.finder())));
    let Some(field) = field else { return };
    field.setStringValue(&NSString::from_str(&words));
    if let Some(editor) = field.currentEditor() {
        // As much as the field really has: a place behind its end would end the program.
        editor.setSelectedRange(NSRange::new(editor.string().length(), 0));
    }
}

/// The person types, so nobody listens any more.
fn typed(words: String) {
    let was = with(|state| {
        let was = (state.words.trim().is_empty(), state.ear.is_some() || state.reads, !state.note.is_empty());
        state.words = words;
        state.note.clear();
        state.is_other = false;
        was
    });
    if was.1 {
        next();
        hush();
    }
    if was.1 || was.2 || was.0 != with(|state| state.words.trim().is_empty()) {
        lay(false);
    }
}

fn turn_ear() {
    if with(|state| state.ear.is_some() || state.reads) {
        next();
        hush();
        lay(false);
    } else {
        listen();
    }
    focus();
}

/// The sentence goes to the helper.
fn go() {
    // Whoever presses Return while they still speak is done with it.
    if let Some(ear) = with(|state| state.ear.clone().filter(|_| state.words.trim().is_empty() || state.speaks)) {
        return ear.store(ENOUGH, Ordering::Relaxed);
    }
    // The last words are still on their way, and it goes on by itself once they are here.
    if with(|state| state.reads) {
        return;
    }
    let said = with(|state| state.words.trim().to_string());
    let Some(helper) = recorder::writer().filter(|_| !said.is_empty() && step() == Step::Asks) else { return };
    hush();
    let now = when::now();
    let own = composer::accounts();
    let me = own.first().map(|(_, name, address)| if name.trim().is_empty() || name.contains('@') { address.split('@').next().unwrap_or(address).to_string() } else { name.clone() }).unwrap_or_default();
    let ask = Ask { me, style: agent::style::read(&brief::dir()).map(|style| style.text).unwrap_or_default(), now: format!("{}, {}", when::DAYS[when::weekday(now)], when::at(now)), said };
    let number = next();
    let stop = ask_helper(helper, number, tell::question(&ask));
    with(|state| {
        (state.step, state.stop, state.since, state.is_other) = (Step::Works, Some(stop), Some(Instant::now()), false);
        state.note.clear();
        state.to.clear();
        state.left.clear();
    });
    lay(true);
}

/// Asks the helper on a thread of its own. What comes back stops it.
fn ask_helper(helper: Helper, number: u64, text: String) -> Stop {
    let (dir, app, taste, stop) = (brief::dir(), agents::way(), claude::taste(helper), Stop::default());
    let mine = stop.clone();
    let begun = std::thread::Builder::new().name("tell".into()).spawn(move || {
        let (mut words, mut wrong) = (String::new(), None);
        match helper.find() {
            // A folder of its own, because what a helper is told lies in it as a file.
            Some(program) => helper.ask(&Question { program, at: dir.join("tell"), app, session: None, reach: Reach::Tell, taste, text }, &mine, |said| match said {
                Said::Text(text) => words.push_str(&text),
                Said::Wrong(why) => wrong = Some(why),
                _ => {}
            }),
            None => wrong = Some(format!("{} is not on this Mac. Open its panel beside your mail to see how to get it.", helper.program().0)),
        }
        DispatchQueue::main().exec_async(move || answered(number, wrong.map_or(Ok(words), Err)));
    });
    if let Err(trouble) = begun {
        let why = format!("{} could not be started: {trouble}", helper.name());
        DispatchQueue::main().exec_async(move || answered(number, Err(why)));
    }
    let late = stop.clone();
    crate::later(PATIENCE, move || {
        late.now();
        answered(number, Err("This took too long. Please try again.".into()));
    });
    stop
}

fn answered(number: u64, said: Result<String, String>) {
    if TURN.get() != number || !is_there() || step() != Step::Works {
        return;
    }
    with(|state| state.stop = None);
    let (why, is_other) = match said.map(|said| tell::read(&said)) {
        Ok(Some(Told::Mail { to, subject, text })) => {
            with(|state| (state.left, state.subject, state.text) = (to.into(), subject, text));
            know();
            return find();
        }
        Ok(Some(Told::Other)) => ("That does not sound like an email to somebody.".to_string(), true),
        Ok(None) => ("No email came back. Please try again.".into(), false),
        Err(why) => (why, false),
    };
    with(|state| (state.step, state.note, state.is_other) = (Step::Asks, why, is_other));
    lay(true);
}

fn stop() {
    next();
    with(|state| {
        if let Some(stop) = state.stop.take() {
            stop.now();
        }
        state.step = Step::Asks;
    });
    lay(true);
}

/// Everybody whom a name can mean, and who is in a meeting today.
fn know() {
    let now = when::now();
    let mut today: Vec<(Choice, String)> = vec![];
    for event in planner::book().next(when::midnight(now, 0), when::midnight(now, -1)).into_iter().map(planner::named) {
        for guest in day::people(&event).into_iter().filter(|guest| compose::is_address(&guest.address)) {
            if !today.iter().any(|(one, _)| one.address.eq_ignore_ascii_case(&guest.address)) {
                let choice = Choice { name: day::called(guest), address: guest.address.clone(), why: format!("in your {} today", when::at(event.start)) };
                today.push((choice, event.account.clone()));
            }
        }
    }
    let people = planner::people();
    with(|state| (state.people, state.today) = (Some(people), today));
}

/// Finds the people for the names that are left, and asks where that is not certain.
fn find() {
    let own: Vec<String> = composer::accounts().into_iter().map(|own| own.2).collect();
    while let Some(said) = with(|state| state.left.front().cloned()) {
        let found = with(|state| {
            let today: Vec<Choice> = state.today.iter().map(|one| one.0.clone()).collect();
            tell::find(&said, state.people.as_ref().map(People::list).unwrap_or_default(), &today, &own, when::now())
        });
        let (title, rows) = match found {
            Found::One(one) => {
                take(&said, one);
                continue;
            }
            Found::Some(rows) if rows.len() > 1 => (format!("Which {said}?"), rows),
            Found::Some(rows) => (format!("Is this the right {said}?"), rows),
            Found::Alike(rows) => (format!("Nobody is called {said}. Whom do you mean?"), rows),
            Found::Nobody => (format!("Who is {said}?"), vec![]),
        };
        return pick(Pick { said, title, rows, ..Pick::default() });
    }
    if with(|state| state.to.is_empty()) {
        // Those of today are the likeliest when nobody was named.
        let rows = with(|state| state.today.iter().map(|one| one.0.clone()).filter(|one| !own.iter().any(|own| own.eq_ignore_ascii_case(&one.address))).take(ROWS).collect());
        return pick(Pick { title: "Who is it for?".into(), rows, ..Pick::default() });
    }
    with(|state| state.step = Step::Ready);
    lay(true);
}

fn pick(pick: Pick) {
    with(|state| (state.step, state.pick) = (Step::Which, pick));
    lay(true);
}

/// This one is meant with the name that comes next.
fn take(said: &str, choice: Choice) {
    with(|state| {
        state.left.pop_front();
        state.text = tell::greet(&state.text, said, &choice.name);
        if !state.to.iter().any(|(_, one)| one.address.eq_ignore_ascii_case(&choice.address)) {
            state.to.push((said.into(), choice));
        }
    });
}

/// The person has picked somebody.
fn chosen(choice: Choice) {
    let (said, instead) = with(|state| (state.pick.said.clone(), state.pick.instead));
    match instead {
        Some(n) => with(|state| {
            let first = |one: &Choice| day::first(&one.name).to_string();
            let Some(old) = state.to.get(n).map(|one| first(&one.1)) else { return };
            state.text = tell::rename(&state.text, &old, &first(&choice));
            state.to[n].1 = choice;
            let mut seen: Vec<String> = vec![];
            state.to.retain(|(_, one)| { let address = one.address.to_lowercase(); let is_new = !seen.contains(&address); seen.push(address); is_new });
        }),
        None => take(&said, choice),
    }
    find();
}

/// The one with this number in the list.
fn choose(n: usize) -> bool {
    if step() != Step::Which {
        return false;
    }
    let choice = with(|state| if state.pick.typed.trim().is_empty() { &state.pick.rows } else { &state.pick.found }.get(n).cloned());
    let is_one = choice.is_some();
    choice.into_iter().for_each(chosen);
    is_one
}

/// Another name or an address is typed instead of picking from the list.
fn seek(words: String) {
    with(|state| {
        let typed = words.trim();
        let mut found: Vec<Choice> = vec![];
        if !typed.is_empty() {
            let of = |one: &engine::people::Person| Choice { name: one.name.clone(), address: one.address.clone(), why: state.today.iter().find(|(near, _)| near.address.eq_ignore_ascii_case(&one.address)).map(|near| near.0.why.clone()).unwrap_or_default() };
            if compose::is_address(typed) {
                let known = state.people.as_ref().and_then(|people| people.list().iter().find(|one| one.address.eq_ignore_ascii_case(typed)).map(of));
                found.push(known.unwrap_or_else(|| Choice { address: typed.to_lowercase(), ..Choice::default() }));
            } else if let Some(people) = &state.people {
                found = people.suggest(typed, when::now(), &[], ROWS).into_iter().map(of).collect();
            }
        }
        (state.pick.typed, state.pick.found) = (words, found);
    });
    lay(false);
}

/// Somebody else instead of the one who is there.
fn change(n: usize) {
    keep();
    let Some((said, now)) = with(|state| state.to.get(n).cloned()) else { return };
    let rows = with(|state| {
        let today: Vec<Choice> = state.today.iter().map(|one| one.0.clone()).collect();
        let found = if said.is_empty() { Found::Nobody } else { tell::find(&said, state.people.as_ref().map(People::list).unwrap_or_default(), &today, &[], when::now()) };
        match found { Found::One(one) => vec![one], Found::Some(all) | Found::Alike(all) => all, Found::Nobody => vec![now] }
    });
    pick(Pick { title: "Who is it for?".into(), said, rows, instead: Some(n), ..Pick::default() });
}

/// What the person has changed in the mail is taken over from its fields.
fn keep() {
    with(|state| if state.step == Step::Ready && let Some(open) = &state.open {
        if let Some(field) = &open.subject {
            state.subject = field.stringValue().to_string();
        }
        if let Some(text) = &open.text {
            state.text = text.string().to_string();
        }
    });
}

/// The account that sends it: the one whose meeting they are in, or the usual one.
fn sender() -> (String, bool) {
    let own = composer::accounts();
    let has = |address: &str| own.iter().any(|one| one.2.eq_ignore_ascii_case(address));
    let near = with(|state| state.to.iter().find_map(|(_, to)| state.today.iter().find(|(one, _)| one.address.eq_ignore_ascii_case(&to.address)).map(|one| one.1.clone())));
    let usual = settings::with(|settings| settings.default_account.clone());
    let from = near.filter(|one| has(one)).or(Some(usual).filter(|one| has(one))).or(own.first().map(|one| one.2.clone())).unwrap_or_default();
    (from, own.len() > 1)
}

/// Makes the mail out of it, in sight or not, and gives its marker.
fn hand_over(seen: bool) -> Option<String> {
    keep();
    let (to, subject, text) = with(|state| (state.to.iter().map(|(_, one)| compose::person(&one.name, &one.address)).collect::<Vec<_>>().join(", "), state.subject.clone(), state.text.clone()));
    composer::begun_for(&sender().0, &to, &subject, &text, seen)
}

/// Brings the app itself to the front, for what is asked or opened there.
fn come() {
    if let Some(mtm) = MainThreadMarker::new() {
        NSApplication::sharedApplication(mtm).activate();
    }
}

fn open_in_full() {
    if hand_over(true).is_some() {
        finish();
        come();
    }
}

fn send() {
    if step() != Step::Ready {
        return;
    }
    keep();
    let gap = with(|state| ready::gaps(&state.subject).into_iter().chain(ready::gaps(&state.text)).next().map(String::from));
    if let Some(gap) = gap {
        note(&format!("Fill in {gap} first. Only you know that."));
        return show(&gap);
    }
    if with(|state| state.text.trim().is_empty()) {
        return note("There is nothing in this email yet.");
    }
    let Some(marker) = hand_over(false) else { return };
    composer::send_now(&marker);
    if !composer::is_off(&marker) {
        // Something is to be asked, and its window is there with that.
        finish();
        return come();
    }
    let number = next();
    let wait = delay();
    with(|state| (state.step, state.marker) = (Step::Sent, marker));
    lay(true);
    crate::later(wait.max(2) * 1_000, move || if TURN.get() == number && step() == Step::Sent { finish() });
}

/// For so many seconds it can be taken back.
fn delay() -> u64 {
    settings::with(|settings| settings.undo_send_delay).clamp(0, 60) as u64
}

/// It opens in its own window again, with everything in it.
fn undo() {
    let marker = with(|state| state.marker.clone());
    finish();
    composer::take_back(&marker);
}

/// These words in the mail are chosen, so that the next key replaces them.
fn show(words: &str) {
    let Some((panel, text)) = with(|state| state.open.as_ref().and_then(|open| Some((open.panel.clone(), open.text.clone()?)))) else { return };
    let range = text.string().rangeOfString(&NSString::from_str(words));
    if range.length > 0 {
        panel.makeFirstResponder(Some(&text));
        text.setSelectedRange(range);
        text.scrollRangeToVisible(range);
    }
}

fn start_over() {
    keep();
    next();
    with(|state| {
        (state.step, state.pick) = (Step::Asks, Pick::default());
        state.to.clear();
        state.left.clear();
        state.text.clear();
        state.note.clear();
    });
    lay(true);
}

fn ask_instead() {
    let words = with(|state| state.words.trim().to_string());
    finish();
    crate::bring();
    claude::open_and_ask(&words, &words);
}

/// Puts the keyboard where the person goes on.
fn focus() {
    let Some((panel, page, text)) = with(|state| state.open.as_ref().map(|open| (open.panel.clone(), open.page.clone(), open.text.clone()))) else { return };
    let has_rows = with(|state| !state.pick.rows.is_empty());
    match (step(), page.finder(), text) {
        (Step::Asks, Some(field), _) => _ = panel.makeFirstResponder(Some(&field)),
        // With a list a number picks from it. The first letter goes into the field.
        (Step::Which, Some(field), _) if !has_rows => _ = panel.makeFirstResponder(Some(&field)),
        (Step::Ready, _, Some(text)) => _ = panel.makeFirstResponder(Some(&text)),
        _ => _ = panel.makeFirstResponder(Some(&page)),
    }
}

/// Puts on the window what belongs there now. A new step gets a new page.
fn lay(is_new: bool) {
    keep();
    let Some((panel, blur, old, ring)) = with(|state| state.open.as_ref().map(|open| (open.panel.clone(), open.blur.clone(), open.page.clone(), open.ring.clone()))) else { return };
    let page = if is_new {
        let page = Page::new(panel.mtm(), WIDE);
        page.bare();
        page.eager();
        page.on_escape(shut);
        let gone = with(|state| state.open.as_mut().map(|open| {
            open.page = page.clone();
            (open.subject.take(), open.text.take())
        }));
        drop_later(gone);
        page
    } else {
        old.clear();
        old.clone()
    };
    let form = Form::new(&page);
    hover::ground(&form, rect(0.0, 0.0, WIDE, 1_600.0));
    let high = match step() {
        _ if recorder::writer().is_none() => nobody(&form),
        Step::Asks => asks(&form, &ring),
        Step::Works => works(&form, &ring),
        Step::Which => which(&form),
        Step::Ready => written(&form),
        Step::Sent => sent(&form),
    }.ceil();
    // The upper edge stays where it is.
    let was = panel.frame();
    panel.setFrame_display(rect(was.origin.x, was.origin.y + was.size.height - high, WIDE, high), false);
    page.setFrame(rect(0.0, 0.0, WIDE, high));
    page.end(high);
    if is_new {
        blur.addSubview(&page);
        old.halt();
        old.removeFromSuperview();
        drop_later(old);
    }
    // The text was taken out and put back, and has lost the keyboard over that.
    if is_new || step() == Step::Ready {
        focus();
    }
    panel.invalidateShadow();
}

/// The box with its ring of colours.
fn boxed(form: &Form, ring: &Light) {
    let area = rect(EDGE, EDGE, INNER, BOX);
    form.paint(area, |pen, t, area| pen.round(area, ROUND - EDGE + 4.0, &t.white));
    ring.setFrame(rect(area.origin.x - 2.0, area.origin.y - 2.0, area.size.width + 4.0, area.size.height + 4.0));
    ring.is_on(true);
    form.add(ring);
}

/// A ground on which one can press.
fn plate(pen: &Pen, t: &Theme, area: CGRect, round: f64) {
    pen.round(area, round, &rgba(0xffffff, if t.dark { 0.1 } else { 0.8 }));
    pen.border(area, round, &*if t.dark { rgba(0xffffff, 0.14) } else { rgba(0x1e2850, 0.14) });
}

fn dot(form: &Form, x: f64, name: &str, icon: crate::button::Pick, size: f64, is_main: bool, act: Option<fn()>) {
    let area = rect(x, EDGE + (BOX - DOT) / 2.0, DOT, DOT);
    let can = act.is_some();
    if let Some(act) = act {
        form.press(area, DOT / 2.0, move || DispatchQueue::main().exec_async(act));
    }
    form.known(name, area);
    form.paint(area, move |pen, t, area| pen.faint(if can { 1.0 } else { 0.4 }, || {
        if is_main { pen.disc(area, &t.accent) } else { plate(pen, t, area, DOT / 2.0) }
        pen.icon(icon(&t.icons), area.origin.x + (DOT - size) / 2.0, area.origin.y + (DOT - size) / 2.0, size, if is_main { &t.on_accent } else { &t.text });
    }));
}

/// A few small lines under what is above them. Gives where they end.
fn under(form: &Form, words: &str, y: f64) -> f64 {
    y + paragraph(form, |l| &l.plain, Ink::Soft, words, EDGE + 8.0, y, SMALL, INNER - 16.0)
}

fn asks(form: &Form, ring: &Light) -> f64 {
    let (words, listens, reads, loading, told, is_other) = with(|state| (state.words.clone(), state.ear.is_some(), state.reads, state.loading, state.note.clone(), state.is_other));
    boxed(form, ring);
    form.paint(rect(EDGE + 16.0, EDGE + 18.0, 22.0, 22.0), |pen, _, area| spark::draw(pen, (area.origin.x, area.origin.y), 22.0, Play::Reads, 0.0));
    let mut right = EDGE + INNER - 9.0 - DOT;
    dot(form, right, "Write it", |i| &i.go, 18.0, true, (listens || !words.trim().is_empty() && !reads).then_some(go as fn()));
    if recorder::can_read() {
        right -= DOT + 8.0;
        dot(form, right, if listens { "Stop listening" } else { "Speak" }, if listens { |i| &i.halt } else { |i| &i.mic }, if listens { 14.0 } else { 18.0 }, false, Some(turn_ear));
    }
    if listens {
        right -= hover::WAVE + 14.0;
        let area = rect(right, EDGE + (BOX - 22.0) / 2.0, hover::WAVE, 22.0);
        form.known("Listening", area);
        form.paint(area, |pen, _, area| STATE.with_borrow(|state| hover::bars(pen, area, &state.wave, false)));
    }
    let hint = if listens { HINT } else { TYPED };
    let left = EDGE + 16.0 + 22.0 + 12.0;
    form.search(rect(left, EDGE + (BOX - 25.0) / 2.0, right - 12.0 - left, 25.0), &words, hint, typed);
    if let Some(field) = form.page.finder() {
        field.setFont(Some(&NSFont::systemFontOfSize(18.0)));
        field.setPlaceholderString(Some(&NSString::from_str(hint)));
        field.setAccessibilityLabel(Some(&NSString::from_str("Whom do you want to tell what?")));
        field.setTextColor(Some(&NSColor::labelColor()));
        // Only Return is a yes, and not that the keyboard goes elsewhere.
        field.cell().inspect(|cell| cell.setSendsActionOnEndEditing(false));
        form.listen_to(&field, |_| DispatchQueue::main().exec_async(go));
    }
    let says = match loading {
        _ if !told.is_empty() => told,
        Some(share) if listens || reads => format!("Getting ready to read speech, {:.0} percent. The first time takes a few minutes. You can type meanwhile.", share.clamp(0.0, 1.0) * 100.0),
        _ if reads => "Reading what you said\u{2026}".into(),
        _ if listens => "Listening on this Mac. When you stop talking, the email is written.".into(),
        _ => "Press Return and the email is written. Nothing is sent before you press Send.".into(),
    };
    let mut y = under(form, &says, EDGE + BOX + GAP);
    if is_other {
        let words = format!("Ask {} Instead", recorder::writer().unwrap_or_default().name());
        capsule(form, rect(EDGE + 8.0, y + 8.0, capsule_wide(&words, 16.0, None), 34.0), None, &words, false, ask_instead);
        y += 42.0;
    }
    y + EDGE
}

fn works(form: &Form, ring: &Light) -> f64 {
    let (said, since) = with(|state| (state.words.trim().to_string(), state.since.unwrap_or_else(Instant::now)));
    boxed(form, ring);
    let area = rect(EDGE + 16.0, EDGE, INNER - 90.0, BOX);
    form.known("Writing your email\u{2026}", area);
    form.paint(area, move |pen, t, area| spark::doing(pen, t, area, Play::Writes, "Writing your email\u{2026}", since.elapsed().as_secs_f64()));
    form.page.beat(Duration::from_millis(PATIENCE));
    dot(form, EDGE + INNER - 9.0 - DOT, "Stop", |i| &i.halt, 14.0, false, Some(stop));
    under(form, &format!("\u{201c}{said}\u{201d}"), EDGE + BOX + GAP) + EDGE
}

/// A name, or the address of whom nobody knows one.
fn called(one: &Choice) -> &str {
    if one.name.trim().is_empty() { &one.address } else { &one.name }
}

fn which(form: &Form) -> f64 {
    let pick = with(|state| state.pick.clone());
    let mut y = EDGE;
    line(form, |l| &l.title, Ink::Dark, &pick.title, rect(EDGE + 8.0, y, INNER - 16.0, HEAD));
    y += HEAD + 6.0;
    let is_typed = !pick.typed.trim().is_empty();
    let rows = if is_typed { &pick.found } else { &pick.rows };
    for (n, one) in rows.iter().enumerate() {
        let area = rect(EDGE, y, INNER, ROW);
        form.press(area, 16.0, move || DispatchQueue::main().exec_async(move || _ = choose(n)));
        form.paint(area, |pen, t, area| plate(pen, t, area, 16.0));
        client::face(form, &one.name, &one.address, true, rect(EDGE + 10.0, y + 10.0, 38.0, 38.0));
        let (left, wide) = (EDGE + 60.0, INNER - 60.0 - 48.0);
        let about = [one.address.as_str(), &one.why].into_iter().filter(|part| !part.is_empty() && *part != called(one)).collect::<Vec<_>>().join(", ");
        line(form, |l| &l.strong, Ink::Dark, called(one), if about.is_empty() { rect(left, y, wide, ROW) } else { rect(left, y + 9.0, wide, 21.0) });
        line(form, |l| &l.plain, Ink::Soft, &about, rect(left, y + 30.0, wide, 18.0));
        let key = (n + 1).to_string();
        form.paint(rect(EDGE + INNER - 38.0, y + (ROW - 22.0) / 2.0, 24.0, 22.0), move |pen, t, area| {
            pen.round(area, 6.0, &rgba(t.text_hex, 0.08));
            looks(|l| _ = pen.text(&l.tag, &t.text, &key, area.origin.x + (area.size.width - l.tag.width(&key)) / 2.0, area.origin.y, area.size.height, area.size.width));
        });
        y += ROW + 7.0;
    }
    if is_typed && rows.is_empty() {
        y = under(form, "Nobody in your mail is called that. A whole address works too.", y) + 8.0;
    }
    let area = rect(EDGE, y + 3.0, INNER, 40.0);
    form.paint(area, |pen, t, area| {
        pen.round(area, 13.0, &t.white);
        pen.border(area, 13.0, &rgba(t.text_hex, 0.14));
        pen.icon(&t.icons.search, area.origin.x + 14.0, area.origin.y + 12.5, 15.0, &t.grey);
    });
    let hint = if pick.rows.is_empty() { "Type a name or an address" } else { "Somebody else? Type a name or an address" };
    form.search(rect(EDGE + 38.0, y + 13.0, INNER - 52.0, 20.0), &pick.typed, hint, seek);
    if let Some(field) = form.page.finder() {
        field.setFont(Some(&NSFont::systemFontOfSize(14.0)));
        field.setTextColor(Some(&NSColor::labelColor()));
        field.cell().inspect(|cell| cell.setSendsActionOnEndEditing(false));
        form.listen_to(&field, |_| DispatchQueue::main().exec_async(|| if with(|state| !state.pick.typed.trim().is_empty()) { _ = choose(0) }));
    }
    y += 43.0 + GAP;
    let (words, act): (&str, fn()) = if pick.instead.is_some() { ("Back", || { with(|state| state.step = Step::Ready); lay(true); }) } else { ("Start Over", start_over) };
    capsule(form, rect(EDGE, y, capsule_wide(words, 18.0, None), BIG), None, words, false, act);
    y + BIG + EDGE
}

fn written(form: &Form) -> f64 {
    let (to, subject, text, told, old) = with(|state| {
        let old = state.open.as_ref().map(|open| (open.subject.clone(), open.text.clone())).unwrap_or_default();
        (state.to.clone(), state.subject.clone(), state.text.clone(), state.note.clone(), old)
    });
    let (mtm, mut y) = (form.page.mtm(), EDGE);
    // One person has room for a face. Several stand under each other, and each address is seen.
    let is_one = to.len() == 1;
    let (high, size) = if is_one { (50.0, 38.0) } else { (36.0, 26.0) };
    for (n, (_, one)) in to.iter().enumerate() {
        client::face(form, &one.name, &one.address, true, rect(EDGE + 6.0, y + (high - size) / 2.0, size, size));
        let wide = capsule_wide("Change", 13.0, None);
        let (left, most) = (EDGE + 6.0 + size + 12.0, INNER - size - wide - 36.0);
        let (name, about) = (format!("To {}", called(one)), if called(one) == one.address { "" } else { &one.address });
        if is_one && !about.is_empty() {
            line(form, |l| &l.write_bold, Ink::Dark, &name, rect(left, y + 4.0, most, 22.0));
            line(form, |l| &l.plain, Ink::Soft, about, rect(left, y + 26.0, most, 18.0));
        } else {
            let long = line(form, |l| &l.strong, Ink::Dark, &name, rect(left, y, most, high));
            line(form, |l| &l.plain, Ink::Soft, about, rect(left + long + 8.0, y, (most - long - 8.0).max(0.0), high));
        }
        let tall = if is_one { 32.0 } else { 28.0 };
        capsule(form, rect(EDGE + INNER - wide - 4.0, y + (high - tall) / 2.0, wide, tall), None, "Change", false, move || change(n));
        y += high;
    }
    y += 8.0;

    let lines = looks(|l| text.split('\n').map(|line| Pen::lines(&l.body, line, INNER - 44.0).max(1)).sum::<usize>());
    // Many people leave less room for the text, which scrolls.
    let tall = (lines as f64 * STEP + 24.0).clamp(TEXT.0, (TEXT.1 - (to.len() as f64 - 1.0) * 24.0).max(TEXT.0));
    let (from, several) = sender();
    let head = 44.0;
    form.paint(rect(EDGE, y, INNER, head + tall), |pen, t, area| {
        pen.round(area, 18.0, &t.white);
        pen.border(area, 18.0, &rgba(t.text_hex, 0.12));
    });
    let field = old.0.unwrap_or_else(|| {
        let field = NSTextField::initWithFrame(NSTextField::alloc(mtm), rect(0.0, 0.0, 10.0, 10.0));
        field.setBordered(false);
        field.setDrawsBackground(false);
        field.setFocusRingType(NSFocusRingType::None);
        field.setFont(Some(&NSFont::boldSystemFontOfSize(15.0)));
        field.setTextColor(Some(&NSColor::labelColor()));
        field.setPlaceholderString(Some(&NSString::from_str("Subject")));
        field.setAccessibilityLabel(Some(&NSString::from_str("Subject")));
        field.cell().inspect(|cell| cell.setScrollable(true));
        field.setStringValue(&NSString::from_str(&subject));
        field
    });
    field.setFrame(rect(EDGE + 14.0, y + 14.0, INNER - 28.0, 22.0));
    form.add(&field);
    let view = needs::sheet(form, old.1, &text, rect(EDGE + 11.0, y + head, INNER - 22.0, tall - 8.0), "Your email");
    with(|state| if let Some(open) = &mut state.open { (open.subject, open.text) = (Some(field), Some(view)) });
    y += head + tall + GAP;
    if !told.is_empty() {
        y = under(form, &told, y - 4.0) + 8.0;
    } else if several {
        y = under(form, &format!("Goes out from {from}"), y - 4.0) + 8.0;
    }

    let mut x = EDGE;
    for (words, act) in [("Start Over", start_over as fn()), ("Open in Mailwoot", open_in_full)] {
        let wide = capsule_wide(words, 18.0, None);
        capsule(form, rect(x, y, wide, BIG), None, words, false, act);
        x += wide + 8.0;
    }
    let wide = capsule_wide("Send  \u{2318}\u{21a9}", 30.0, None);
    capsule(form, rect(EDGE + INNER - wide, y, wide, BIG), None, "Send  \u{2318}\u{21a9}", true, send);
    y + BIG + EDGE
}

fn sent(form: &Form) -> f64 {
    let names = with(|state| match &*state.to {
        [] => String::new(),
        [(_, one)] => called(one).to_string(),
        [(_, one), rest @ ..] => format!("{} and {} more", called(one), rest.len()),
    });
    form.paint(rect(EDGE + 8.0, EDGE + 4.0, 32.0, 32.0), |pen, t, area| {
        pen.disc(area, &t.accent);
        pen.icon(&t.icons.check, area.origin.x + 8.0, area.origin.y + 8.0, 16.0, &t.on_accent);
    });
    let words = if crate::is_offline() { format!("Goes to {names} as soon as this Mac is online") } else { format!("On its way to {names}") };
    let undoes = delay() > 0;
    let wide = width(|l| &l.bold, "Undo") + 36.0;
    line(form, |l| &l.write_bold, Ink::Dark, &words, rect(EDGE + 54.0, EDGE, INNER - 54.0 - if undoes { wide + 16.0 } else { 0.0 }, 40.0));
    if undoes {
        capsule(form, rect(EDGE + INNER - wide, EDGE, wide, BIG), None, "Undo", false, undo);
    }
    EDGE + BIG + EDGE
}

/// Nobody is there who could write, so it says who can, and where they are let in.
fn nobody(form: &Form) -> f64 {
    line(form, |l| &l.title, Ink::Dark, "Let Claude or ChatGPT write it", rect(EDGE + 8.0, EDGE, INNER - 16.0, HEAD));
    let y = under(form, "Turn one of them on in Settings. After that you say here whom to tell what, and the email is there to be read and sent.", EDGE + HEAD + 4.0) + GAP;
    capsule(form, rect(EDGE + 4.0, y, capsule_wide("Open Settings", 20.0, None), BIG), None, "Open Settings", true, || {
        finish();
        come();
        prefs::open(prefs::Tab::Agents, None);
    });
    y + BIG + EDGE
}

/// Hears the keys that mean something here, and the clicks elsewhere, for as long as the program runs.
fn watch() {
    thread_local! { static WATCHES: Cell<bool> = const { Cell::new(false) } }
    if WATCHES.replace(true) {
        return;
    }
    let keys = RcBlock::new(move |event: NonNull<NSEvent>| {
        // SAFETY: AppKit hands over a valid event.
        if is_key(unsafe { event.as_ref() }) { null_mut() } else { event.as_ptr() }
    });
    let here = RcBlock::new(move |event: NonNull<NSEvent>| {
        // SAFETY: as above.
        clicked(unsafe { event.as_ref() });
        event.as_ptr()
    });
    let elsewhere = RcBlock::new(move |event: NonNull<NSEvent>| {
        // SAFETY: as above.
        clicked(unsafe { event.as_ref() });
    });
    let clicks = NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown;
    // SAFETY: the first two blocks give back the event that they got, or null. macOS tells about clicks in other apps without a permission, and not where they went.
    unsafe {
        std::mem::forget(NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &keys));
        std::mem::forget(NSEvent::addLocalMonitorForEventsMatchingMask_handler(clicks, &here));
    }
    std::mem::forget(NSEvent::addGlobalMonitorForEventsMatchingMask_handler(clicks, &elsewhere));
}

/// A click beside it closes it while there is nothing in it.
fn clicked(event: &NSEvent) {
    let Some(panel) = with(|state| state.open.as_ref().map(|open| open.panel.clone())) else { return };
    if NSPointInRect(NSEvent::mouseLocation(), panel.frame()) && event.window(panel.mtm()).is_some() {
        return;
    }
    let is_blank = with(|state| match state.step { Step::Asks => state.words.trim().is_empty() && !state.speaks && !state.reads, Step::Sent => true, _ => false });
    // The question of macOS whether this app may use the microphone lies beside it as well.
    if is_blank && sound::is_allowed().is_some() {
        DispatchQueue::main().exec_async(shut);
    }
}

/// Whether this key was for the window and has done what it does there.
fn is_key(event: &NSEvent) -> bool {
    let Some(panel) = with(|state| state.open.as_ref().map(|open| open.panel.clone())) else { return false };
    if event.window(panel.mtm()).is_none_or(|window| Retained::as_ptr(&window).cast::<NSView>() != Retained::as_ptr(&panel).cast::<NSView>()) {
        return false;
    }
    let writes = panel.firstResponder().and_then(|one| one.downcast::<NSTextView>().ok());
    // A letter that is still being put together takes Escape and Return for itself.
    if writes.as_ref().is_some_and(|text| text.hasMarkedText()) {
        return false;
    }
    let held = event.modifierFlags();
    let typed = event.charactersIgnoringModifiers().map(|typed| typed.to_string().to_lowercase()).unwrap_or_default();
    match event.keyCode() {
        53 => shut(),
        36 | 76 if held.contains(Held::Command) => if !event.isARepeat() { DispatchQueue::main().exec_async(|| if step() == Step::Ready { send() } else { go() }) },
        _ if held.contains(Held::Command) => match &*typed {
            "w" => shut(),
            // The person is in another app as they see it, so a key such as Command and Q must not end this one.
            letter if letter.chars().all(char::is_alphabetic) && !matches!(letter, "a" | "c" | "v" | "x" | "z") => {}
            _ => return false,
        },
        _ if step() == Step::Which && writes.is_none() && !held.intersects(Held::Control | Held::Option) => {
            if let Some(n) = typed.parse::<usize>().ok().and_then(|n| n.checked_sub(1)) {
                // A key that is held down must not answer the next question too.
                if !event.isARepeat() {
                    DispatchQueue::main().exec_async(move || _ = choose(n));
                }
                return true;
            }
            // Whoever just types looks for somebody else.
            if typed.chars().all(char::is_alphabetic) && !typed.is_empty() && let Some(field) = with(|state| state.open.as_ref().and_then(|open| open.page.finder())) {
                panel.makeFirstResponder(Some(&field));
            }
            return false;
        }
        _ => return false,
    }
    true
}
