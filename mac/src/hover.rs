//! What floats over a call that is recorded: a bar with the time and what can be done, and a panel for the person's own notes with what is being said under them and a line to ask about it, which `ask` has. Both can be put away, and the
//! menu bar brings them back. Whoever sees the shared screen does not see them, and neither takes the keyboard from the call until somebody types in it.
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::f64::consts::TAU;
use std::rc::Rc;
use std::time::Instant;

use agent::calls::{self, Voice};
use dispatch2::DispatchQueue;
use engine::when;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSAccessibility, NSColor, NSScreen, NSScrollView, NSScrollerStyle, NSTextView};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSPoint, NSSize, NSString};

use crate::calls::page::{Ink, Which, capsule, capsule_wide, card, chip, chip_wide, height, ink, line, mixed, paragraph, star, width, write_in};
use crate::draw::{Pen, rect, rgba, themed};
use crate::forms::{Form, Page};
use crate::icons::Icon;
use crate::meeting::{self, Panel};
use crate::recorder::{self, Stage};
use crate::spark::Play;
use crate::{settings, tray};

pub mod ask;

const HIGH: f64 = 52.0;
const EDGE: f64 = 18.0;
/// Between two things on the bar, and how high its buttons are.
const GAP: f64 = 14.0;
const BUTTON: f64 = 38.0;
/// How loud it is right now, as so many bars, each in a colour of its own and with as much room after it as it is wide.
const BARS: [u32; 8] = [0xff9d5c, 0xf59a7c, 0xd592c8, 0xb98cff, 0x8f95ff, 0x5e9fff, 0x5cbbe0, 0x5ed8be];
const BAR: f64 = 3.0;
const WIDE: f64 = 370.0;
const TALL: f64 = 660.0;
const LEFT: f64 = 22.0;
/// Where the notes of the person begin, and how high the part with the words of the call and the line to ask is under them. On a low screen the notes keep some room.
const NOTES: f64 = 60.0;
const SAID: f64 = 372.0;
const LEAST: f64 = 130.0;
/// So many paragraphs of the call are in the panel. All of them are on its page.
const LATELY: usize = 40;
const HINT: &str = "Jot anything. Claude fills in the rest after the call.";
/// What each voice is written in on a light panel and on a dark one: the person, the others, and whoever is not known yet.
const MINE: (u32, u32) = (0x0a4fae, 0xa3c5ff);
const THEIRS: [(u32, u32); 4] = [(0x08706a, 0x7fdcd0), (0x6a34b8, 0xcdb0ff), (0xa33a20, 0xffb39c), (0x3f6212, 0xbfe08a)];
const NOBODY: (u32, u32) = (0x855000, 0xffd09a);

struct Notes {
    panel: Retained<Panel>,
    text: Retained<NSTextView>,
    /// What lies under the notes, with the hint that is there until something is written.
    page: Retained<Page>,
    is_empty: Cell<bool>,
    lower: ask::Part,
    /// The call that these notes are for.
    id: u32,
}

#[derive(Default)]
struct State {
    bar: Option<(Retained<Panel>, Retained<Page>)>,
    notes: Option<Notes>,
    /// The person has put the bar away for this call.
    is_away: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

/// A button on these windows may be at work right now, and what it does can take it away.
fn soon(act: impl Fn() + Copy + Send + 'static) -> impl Fn() {
    move || DispatchQueue::main().exec_async(act)
}

/// The panel with the notes, if it is open.
fn notes<R>(f: impl FnOnce(&Notes) -> R) -> Option<R> {
    STATE.with_borrow(|state| state.notes.as_ref().map(f))
}

/// A call begins, so both come.
pub fn begin() {
    shut();
    ask::end();
    STATE.with_borrow_mut(|state| state.is_away = false);
    renew();
    if recorder::is_on() && settings::with(|settings| settings.call_notes) {
        open_notes();
    }
}

/// Takes both away.
pub fn shut() {
    note();
    let (bar, notes) = STATE.with_borrow_mut(|state| (state.bar.take(), state.notes.take()));
    bar.as_ref().inspect(|(panel, page)| { page.halt(); panel.orderOut(None); });
    notes.as_ref().inspect(|notes| { notes.lower.halt(); notes.panel.orderOut(None); });
    // One of their buttons may still be on its way out.
    if let Some(mtm) = MainThreadMarker::new() {
        let old = dispatch2::MainThreadBound::new((bar, notes), mtm);
        DispatchQueue::main().exec_async(move || drop(old));
    }
    tray::renew();
}

pub fn is_away() -> bool {
    STATE.with_borrow(|state| state.is_away)
}

pub fn has_notes() -> bool {
    STATE.with_borrow(|state| state.notes.is_some())
}

/// Puts the bar away, or brings it back.
pub fn hide(is_away: bool) {
    STATE.with_borrow_mut(|state| state.is_away = is_away);
    renew();
}

/// Opens the panel with the notes, or closes it. The next call begins as this one was left.
pub fn turn_notes() {
    let opens = !has_notes();
    if opens { open_notes() } else { close_notes() }
    settings::change(|settings| settings.call_notes = opens);
    renew();
}

/// Lays the bar out anew, because something else can be done now.
pub fn renew() {
    tray::renew();
    if recorder::is_on() {
        ask::lay();
    } else {
        close_notes();
        ask::end();
    }
    let is_there = recorder::with(|_| ()).is_some() || recorder::asks().is_some();
    if !is_there || is_away() && recorder::asks().is_none() {
        let old = STATE.with_borrow_mut(|state| state.bar.take());
        if let Some((panel, page)) = old {
            page.halt();
            panel.orderOut(None);
        }
        return;
    }
    let Some(mtm) = MainThreadMarker::new() else { return };
    let bar = STATE.with_borrow(|state| state.bar.clone());
    let (panel, page, is_new) = match bar {
        Some((panel, page)) => (panel, page, false),
        None => {
            let (panel, blur) = meeting::window(mtm, rect(0.0, 0.0, 400.0, HIGH), "Call", themed(|t| t.dark));
            let page = Page::new(mtm, 400.0);
            page.bare();
            page.eager();
            page.on_escape(|| {});
            blur.addSubview(&page);
            panel.setContentView(Some(&blur));
            meeting::round(&blur, HIGH / 2.0);
            STATE.with_borrow_mut(|state| state.bar = Some((panel.clone(), page.clone())));
            (panel, page, true)
        }
    };
    page.clear();
    let wide = fill(&page);
    let screen = screen(mtm);
    let old = panel.frame();
    // It grows to both sides, wherever the person has put it.
    let middle = if is_new { screen.origin.x + screen.size.width / 2.0 } else { old.origin.x + old.size.width / 2.0 };
    let y = if is_new { screen.origin.y + screen.size.height - HIGH - 10.0 } else { old.origin.y };
    panel.setFrame_display(rect((middle - wide / 2.0).round(), y, wide, HIGH), false);
    page.setFrame(rect(0.0, 0.0, wide, HIGH));
    page.end(HIGH);
    panel.invalidateShadow();
    panel.orderFrontRegardless();
}

fn screen(mtm: MainThreadMarker) -> CGRect {
    NSScreen::mainScreen(mtm).map_or(rect(0.0, 0.0, 1440.0, 900.0), |screen| screen.visibleFrame())
}

/// The ground of these windows, over what macOS lets through of the call behind them.
pub fn ground(form: &Form, area: CGRect) {
    form.paint(area, |pen, t, area| {
        let (color, much) = if t.dark { meeting::GROUND } else { (0xf7faff, 0.94) };
        pen.fill(area, &rgba(color, much));
    });
}

/// Puts what belongs there now on the bar. Gives how wide it is.
fn fill(page: &Page) -> f64 {
    let form = Form::new(page);
    ground(&form, rect(0.0, 0.0, 1_600.0, HIGH));
    let mut x = 18.0;
    let words = |x: f64, words: &str| x + line(&form, |l| &l.bold, Ink::Dark, words, rect(x, 0.0, 420.0, HIGH)) + GAP;
    let press = |x: f64, words: &str, main: bool, act: fn()| {
        let wide = capsule_wide(words, 16.0, None);
        capsule(&form, rect(x, (HIGH - BUTTON) / 2.0, wide, BUTTON), None, words, main, act);
        x + wide + if main { 8.0 } else { GAP }
    };
    if let Some(app) = recorder::asks() {
        x = words(x, &format!("A call in {app}. Record it?"));
        x = press(x, "Record", true, recorder::begin);
        return press(x, "Not this one", false, recorder::decline) + 8.0 - GAP;
    }
    let Some((stage, trouble, id)) = recorder::with(|now| (now.stage, now.trouble.clone(), now.call.id)) else { return 100.0 };
    match stage {
        Stage::Records | Stage::Rests => {
            let rests = stage == Stage::Rests;
            form.paint(rect(x, (HIGH - 9.0) / 2.0, 9.0, 9.0), move |pen, _, area| {
                let (color, much) = if rests { (0x8a909b, 1.0) } else { (0xe0362b, glint()) };
                pen.disc(area, &rgba(color, much));
            });
            x = words(x + 9.0 + GAP, if rests { "Paused, nothing is kept" } else { "Recording" });
            form.paint(rect(x, (HIGH - 22.0) / 2.0, WAVE, 22.0), move |pen, _, area| wave(pen, area, rests));
            x += WAVE + GAP;
            // As wide as the time will be in an hour, so that the buttons stay where they are.
            let wide = width(|l| &l.time, if recorder::with(|now| now.seconds > 3_500.0) == Some(true) { "0:00:00" } else { "00:00" }).max(38.0);
            form.paint(rect(x, 0.0, wide, HIGH), |pen, t, area| {
                let time = recorder::with(|now| calls::clock(now.seconds)).unwrap_or_default();
                crate::calls::page::looks(|l| _ = pen.text(&l.time, &t.text, &time, area.origin.x, area.origin.y, HIGH, area.size.width));
            });
            x = press(x + wide + GAP, if rests { "Resume" } else { "Pause" }, false, recorder::rest);
            x = press(x, "Stop", false, recorder::end);
            if !has_notes() {
                x = press(x, "Notes and Ask", false, turn_notes);
            }
            x = told(&form, x, &trouble);
            x = icon(&form, x, "Don\u{2019}t keep this call", |i| &i.trash, recorder::drop_it);
        }
        Stage::Reads | Stage::Writes => {
            star(&form, x, (HIGH - 20.0) / 2.0, 20.0, if stage == Stage::Reads { Play::Reads } else { Play::Thinks });
            x = words(x + 20.0 + 10.0, if stage == Stage::Reads { "Reading the transcript" } else { "Writing your summary" });
            x = told(&form, x, &trouble);
        }
        Stage::Done => {
            form.paint(rect(x, (HIGH - 20.0) / 2.0, 20.0, 20.0), |pen, t, area| {
                pen.disc(area, &t.accent);
                pen.icon(&t.icons.check, area.origin.x + 4.0, area.origin.y + 4.0, 12.0, &t.on_accent);
            });
            x = words(x + 20.0 + 10.0, "Your call is saved");
            let wide = capsule_wide("Open", 16.0, None);
            capsule(&form, rect(x, (HIGH - BUTTON) / 2.0, wide, BUTTON), None, "Open", true, move || { hide(true); crate::calls::open(id); });
            x = told(&form, x + wide + 8.0, &trouble);
        }
    }
    icon(&form, x, "Hide this bar", |i| &i.close, || hide(true)) + 4.0
}

/// Says what is missing in this call, if anything is. Gives where the next thing on the bar begins.
fn told(form: &Form, x: f64, trouble: &str) -> f64 {
    if trouble.is_empty() {
        return x;
    }
    let is_one_sided = trouble == recorder::ONE_SIDED;
    let short: String = if is_one_sided { "Hears only you".into() } else { trouble.chars().take(60).collect() };
    let area = rect(x + 4.0, (HIGH - BUTTON) / 2.0, width(|l| &l.bold, &short).min(420.0) + 32.0, BUTTON);
    form.known(trouble, area);
    form.paint(rect(area.origin.x + 8.0, (HIGH - 15.0) / 2.0, 15.0, 15.0), |pen, t, area| pen.icon(&t.icons.warning, area.origin.x, area.origin.y, 15.0, &t.flagged));
    line(form, |l| &l.bold, Ink::Open, &short, rect(area.origin.x + 29.0, 0.0, area.size.width - 28.0, HIGH));
    let x = area.origin.x + area.size.width + 8.0;
    if is_one_sided {
        let wide = capsule_wide("Allow\u{2026}", 16.0, None);
        capsule(form, rect(x, area.origin.y, wide, BUTTON), None, "Allow\u{2026}", true, recorder::allow);
        return x + wide + 8.0;
    }
    let trouble = trouble.to_string();
    form.hit(area, BUTTON / 2.0, move || DispatchQueue::main().exec_async({ let trouble = trouble.clone(); move || crate::say("Something is missing in this call", &trouble, None) }));
    x
}

fn icon(form: &Form, x: f64, words: &str, pick: fn(&crate::icons::Icons) -> &Icon, act: fn()) -> f64 {
    let area = rect(x - 4.0, (HIGH - BUTTON) / 2.0, BUTTON, BUTTON);
    form.known(words, area);
    form.paint(area, move |pen, t, area| pen.icon(pick(&t.icons), area.origin.x + 11.0, area.origin.y + 11.0, 16.0, &rgba(t.text_hex, 0.66)));
    form.hit(area, BUTTON / 2.0, soon(act));
    x + BUTTON - 4.0
}

/// How much of the red dot is seen now: it breathes while the call is recorded.
fn glint() -> f64 {
    thread_local! { static SINCE: Instant = Instant::now(); }
    if crate::touch::is_still() { 1.0 } else { 0.68 + 0.32 * (SINCE.with(Instant::elapsed).as_secs_f64() / 1.6 * TAU).cos() }
}

/// How loud it was in the last moments, as a few bars in the colours of the mark.
fn wave(pen: &Pen, area: CGRect, rests: bool) {
    recorder::with(|now| bars(pen, area, &now.wave, rests));
}

/// So wide are the bars together.
pub const WAVE: f64 = BARS.len() as f64 * 2.0 * BAR - BAR;

pub fn bars(pen: &Pen, area: CGRect, wave: &VecDeque<f32>, rests: bool) {
    // The newest is at the right.
    for (n, color) in BARS.iter().enumerate() {
        let level = wave.len().checked_sub(BARS.len() - n).and_then(|at| wave.get(at)).copied().unwrap_or(0.0);
        // The ear hears quiet things louder than they are.
        let high = if rests { 4.0 } else { 4.0 + (f64::from(level).sqrt() * 2.2).min(1.0) * (area.size.height - 4.0) };
        pen.round(rect(area.origin.x + n as f64 * 2.0 * BAR, area.origin.y + (area.size.height - high) / 2.0, BAR, high), BAR / 2.0, &rgba(*color, if rests { 0.45 } else { 1.0 }));
    }
}

/// Another moment has passed.
pub fn tick() {
    tray::renew();
    let mut warns = false;
    STATE.with_borrow(|state| if let Some(notes) = &state.notes {
        let is_empty = notes.text.string().length() == 0;
        if notes.is_empty.replace(is_empty) != is_empty {
            notes.page.setNeedsDisplay(true);
        }
    });
    STATE.with_borrow(|state| if let Some((_, page)) = &state.bar {
        page.setNeedsDisplay(true);
        // Something went wrong since the bar was laid out.
        warns = recorder::with(|now| !now.trouble.is_empty() && !page.words().contains(&now.trouble.to_lowercase())) == Some(true);
    });
    if warns {
        renew();
    }
}

fn open_notes() {
    let (Some(mtm), Some(call)) = (MainThreadMarker::new(), recorder::with(|now| now.call.clone())) else { return };
    if has_notes() {
        return;
    }
    let screen = screen(mtm);
    // The card of the meeting has that corner, folded or not.
    let high = TALL.min(screen.size.height - 2.0 * EDGE - meeting::takes());
    let area = rect(screen.origin.x + screen.size.width - WIDE - EDGE, screen.origin.y + screen.size.height - high - EDGE - meeting::takes(), WIDE, high);
    let dark = themed(|t| t.dark);
    let (panel, blur) = meeting::window(mtm, area, &call.title, dark);
    let page = Page::new(mtm, WIDE);
    page.bare();
    page.eager();
    page.on_escape(turn_notes);
    page.setFrame(rect(0.0, 0.0, WIDE, high));
    let form = Form::new(&page);
    form.paint(rect(0.0, 0.0, WIDE, high), |pen, t, area| {
        let (color, much) = if t.dark { (0x1b1e28, 0.86) } else { (0xffffff, 1.0) };
        pen.fill(area, &rgba(color, much));
    });
    let button = chip_wide("Hide");
    line(&form, |l| &l.title, Ink::Dark, &call.title, rect(LEFT, 13.0, WIDE - LEFT - button - 26.0, 24.0));
    let from = when::in_list(call.start(), call.start());
    let since = if call.event.is_empty() { format!("recorded since {from}") } else { format!("from your {from} invite") };
    let under = match crate::calls::client_of(&call) { Some(client) => format!("{client}, {since}"), None => since[..1].to_uppercase() + &since[1..] };
    line(&form, |l| &l.plain, Ink::Grey, &under, rect(LEFT, 38.0, WIDE - LEFT - button - 26.0, 19.0));
    chip(&form, rect(WIDE - 14.0 - button, 14.0, button, 30.0), 15.0, "Hide", turn_notes);
    let below = high - SAID.min(high - NOTES - LEAST);
    form.paint(rect(LEFT, NOTES + 10.0, WIDE - 2.0 * LEFT, 27.0), |pen, t, area| {
        if STATE.with_borrow(|state| state.notes.as_ref().is_none_or(|notes| notes.is_empty.get())) {
            crate::calls::page::looks(|l| pen.paragraph(&l.write, &ink(t, Ink::Own(0x757a83, 0x7c808a)), HINT, area.origin.x, area.origin.y, 27.0, area.size.width, 2));
        }
    });
    form.paint(rect(0.0, below, WIDE, high - below), |pen, t, area| pen.fill(area, &card(t)));
    page.end(high);

    // The page counts from the top, so what lies on it does as well. A text view keeps five points free at both sides.
    let around = scroller(mtm, rect(LEFT - 5.0, NOTES + 14.0, WIDE - 2.0 * LEFT + 15.0, below - NOTES - 22.0));
    let text = NSTextView::initWithFrame(NSTextView::alloc(mtm), rect(0.0, 0.0, WIDE - 2.0 * LEFT + 10.0, below - NOTES - 22.0));
    let color = if dark { NSColor::whiteColor() } else { NSColor::blackColor() };
    write_in(&text, &call.notes, 16.0, 7.5, &color);
    text.setAccessibilityLabel(Some(&NSString::from_str("Your notes")));
    around.setDocumentView(Some(&text));
    page.addSubview(&around);
    let lower = Rc::new(ask::Lower::new(mtm, &page, below, high));
    blur.addSubview(&page);
    panel.setContentView(Some(&blur));
    meeting::round(&blur, 18.0);
    let is_empty = Cell::new(call.notes.is_empty());
    STATE.with_borrow_mut(|state| state.notes = Some(Notes { panel: panel.clone(), text, page, is_empty, lower, id: call.id }));
    ask::lay();
    ask::write(true);
    self::said();
    panel.invalidateShadow();
    panel.orderFrontRegardless();
}

fn scroller(mtm: MainThreadMarker, area: CGRect) -> Retained<NSScrollView> {
    let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), area);
    scroll.setHasVerticalScroller(true);
    scroll.setScrollerStyle(NSScrollerStyle::Overlay);
    scroll.setAutohidesScrollers(true);
    scroll.setDrawsBackground(false);
    scroll
}

fn close_notes() {
    note();
    let Some(old) = STATE.with_borrow_mut(|state| state.notes.take()) else { return };
    old.lower.halt();
    old.panel.orderOut(None);
    let old = dispatch2::MainThreadBound::new(old, MainThreadMarker::new().expect("windows are only on the main thread"));
    DispatchQueue::main().exec_async(move || drop(old));
}

/// Takes over what the person has written so far.
pub fn note() {
    let written = STATE.with_borrow(|state| state.notes.as_ref().map(|notes| (notes.id, notes.text.string().to_string())));
    if let Some((id, words)) = written {
        recorder::noted(id, words);
    }
}

/// The words begin at the top, where a moment is that the person wants to see, or end at the foot with the newest ones.
fn to_head() {
    notes(|notes| notes.lower.said.clone()).inspect(|page| page.scrollPoint(NSPoint::new(0.0, 0.0)));
}

fn to_foot() {
    if let Some(lower) = notes(|notes| notes.lower.clone()) {
        lower.said.scrollPoint(NSPoint::new(0.0, (lower.said.frame().size.height - lower.scroll.contentSize().height).max(0.0)));
    }
}

/// Somebody said something. The newest words stay in sight, unless the person has scrolled up to read or has gone to a moment.
pub fn said() {
    let Some((scroll, page)) = notes(|notes| (notes.lower.scroll.clone(), notes.lower.said.clone())) else { return };
    let moment = ask::moment();
    let Some((all, loading, reads, marked)) = recorder::with(|now| {
        let mut all = now.call.spoken();
        let at = moment.and_then(|moment| all.iter().rposition(|line| line.from <= moment + 0.5));
        // From a moment on everything is there, with what came right before it.
        let from = at.map_or(all.len().saturating_sub(LATELY), |at| at.saturating_sub(1));
        all.drain(..from);
        let color = |voice: Voice| match voice { Voice::Me => MINE, Voice::Other(n) if n > 0 && !now.call.names.contains_key(&n) => NOBODY, Voice::Other(n) => THEIRS[usize::from(n.saturating_sub(1)) % THEIRS.len()] };
        (all.into_iter().map(|line| (color(line.voice), now.call.by(line.voice), line.words)).collect::<Vec<_>>(), now.loading, now.reads(), at.map(|at| at - from))
    }) else { return };
    let seen = scroll.contentView().bounds();
    let is_low = moment.is_none() && seen.origin.y + seen.size.height > page.frame().size.height - 40.0;
    page.clear();
    page.setFrameSize(NSSize::new(WIDE, 10.0));
    let (form, mut y, wide) = (Form::new(&page), 0.0, WIDE - 2.0 * LEFT);
    let say = |y: f64, words: &str| y + paragraph(&form, |l| &l.plain, Ink::Grey, words, LEFT, y, 19.0, wide) + 10.0;
    if let Some(share) = loading {
        y = say(y, &format!("Getting the speech model for the first time, {} %. The sound is recorded, and the words follow.", (share * 100.0) as u32));
    } else if all.is_empty() {
        y = say(y, if reads { "The words come here a few seconds after they are said." } else { "Only the sound is recorded." });
    }
    let parts: Vec<Vec<(Which, Ink, String)>> = all.into_iter().map(|(color, name, words)| -> Vec<(Which, Ink, String)> { vec![(|l| &l.bold, Ink::Own(color.0, color.1), format!("{name} ")), (|l| &l.plain, Ink::Dark, words)] }).collect();
    // The first words stand at the foot, where the newest ones always are.
    let high = parts.iter().map(|parts| height(parts, 19.0, wide) + 10.0).sum::<f64>() - 10.0;
    y = y.max(seen.size.height - high);
    let count = parts.len();
    for (n, parts) in parts.into_iter().enumerate() {
        if marked == Some(n) {
            let high = height(&parts, 19.0, wide);
            form.paint(rect(LEFT - 8.0, y - 4.0, wide + 16.0, high + 8.0), |pen, t, area| pen.round(area, 8.0, &t.mark));
        }
        y += mixed(&form, parts, LEFT, y, 19.0, wide) + if n + 1 < count { 10.0 } else { 0.0 };
    }
    page.end(y);
    let top = if is_low { (page.frame().size.height - seen.size.height).max(0.0) } else { seen.origin.y };
    page.scrollPoint(NSPoint::new(0.0, top));
}

/// Trial only: the windows, to take their pictures.
pub fn is_bar(window: &objc2_app_kit::NSWindow) -> bool {
    STATE.with_borrow(|state| state.bar.as_ref().is_some_and(|(panel, _)| std::ptr::addr_eq(Retained::as_ptr(panel), window)))
}

pub fn is_notes(window: &objc2_app_kit::NSWindow) -> bool {
    STATE.with_borrow(|state| state.notes.as_ref().is_some_and(|notes| std::ptr::addr_eq(Retained::as_ptr(&notes.panel), window)))
}
