//! What floats over a call that is recorded: a bar with the time and what can be done, and a panel for the person's own notes with what is being said under them. Both can be put away, and the
//! menu bar brings them back. Whoever sees the shared screen does not see them, and neither takes the keyboard from the call until somebody types in it.
use std::cell::RefCell;

use agent::calls::{self, Voice};
use dispatch2::DispatchQueue;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSAccessibility, NSColor, NSFont, NSScreen, NSScrollView, NSScrollerStyle, NSTextView};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSPoint, NSSize, NSString};

use crate::brief::{Lines, Look, with_fonts};
use crate::draw::{Pen, rect, rgb, rgba};
use crate::forms::{Form, Page};
use crate::icons::Icon;
use crate::meeting::{self, Panel};
use crate::recorder::{self, Stage, WAVE};
use crate::{settings, tray};

const HIGH: f64 = 46.0;
const EDGE: f64 = 18.0;
const WIDE: f64 = 340.0;
const TALL: f64 = 540.0;
const LEFT: f64 = 18.0;
/// Where the notes of the person begin and end, and where the words of the call begin.
const NOTES: (f64, f64) = (72.0, 200.0);
const SAID: f64 = 244.0;
/// So many paragraphs of the call are in the panel. All of them are on its page.
const LATELY: usize = 40;
const RED: u32 = 0xff5a4f;
const GREY: u32 = 0xb9bdd0;
const WHITE: u32 = 0xf5f5f8;

struct Notes {
    panel: Retained<Panel>,
    text: Retained<NSTextView>,
    scroll: Retained<NSScrollView>,
    said: Retained<Page>,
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

/// A call begins, so both come.
pub fn begin() {
    shut();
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
    notes.as_ref().inspect(|notes| { notes.said.halt(); notes.panel.orderOut(None); });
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
    if !recorder::is_on() {
        close_notes();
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
            let (panel, blur) = meeting::window(mtm, rect(0.0, 0.0, 400.0, HIGH), "Call");
            let page = Page::new(mtm, 400.0);
            page.bare();
            page.eager();
            page.on_escape(|| {});
            blur.addSubview(&page);
            panel.setContentView(Some(&blur));
            if let Some(layer) = blur.layer() {
                layer.setCornerRadius(HIGH / 2.0);
            }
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

/// Puts what belongs there now on the bar. Gives how wide it is.
fn fill(page: &Page) -> f64 {
    let lines = Lines { form: Form::new(page), look: Look::of(true) };
    let mut x = 18.0;
    let words = |x: f64, words: &str| x + lines.text(|f| &f.stop, WHITE, words, x, 0.0, HIGH, 360.0) + 14.0;
    let press = |x: f64, words: &str, main: bool, act: fn()| x + lines.button(|f| &f.strong, words, x, 9.0, 28.0, 13.0, main, soon(act)) + 8.0;
    if let Some(app) = recorder::asks() {
        x = words(x, &format!("A call in {app}. Record it?"));
        x = press(x, "Record", true, recorder::begin);
        x = press(x, "Not This One", false, recorder::decline);
        return x + 6.0;
    }
    let Some((stage, trouble, id)) = recorder::with(|now| (now.stage, now.trouble.clone(), now.call.id)) else { return 100.0 };
    match stage {
        Stage::Records | Stage::Rests => {
            let rests = stage == Stage::Rests;
            lines.form.paint(rect(x, 18.0, 10.0, 10.0), move |pen, _, area| pen.disc(area, &rgb(if rests { GREY } else { RED })));
            x += 22.0;
            lines.form.paint(rect(x, 9.0, WAVE as f64 * 4.0, 28.0), move |pen, _, area| wave(pen, area, rests));
            x += WAVE as f64 * 4.0 + 12.0;
            // As wide as the longest time, so that the buttons stay where they are.
            let clock = rect(x, 0.0, with_fonts(|f| f.stop.width("0:00:00")).ceil(), HIGH);
            lines.form.known(if rests { "Paused" } else { "Recording" }, clock);
            lines.form.paint(clock, |pen, _, area| {
                let time = recorder::with(|now| calls::clock(now.seconds)).unwrap_or_default();
                with_fonts(|f| _ = pen.text(&f.stop, &rgb(WHITE), &time, area.origin.x, area.origin.y, HIGH, area.size.width));
            });
            x += clock.size.width + 12.0;
            x = press(x, if rests { "Go On" } else { "Pause" }, false, recorder::rest);
            x = press(x, "Stop", true, recorder::end);
            x = press(x, if has_notes() { "Hide Notes" } else { "Notes" }, false, turn_notes);
            x = icon(&lines, x, "Don\u{2019}t keep this call", |i| &i.trash, recorder::drop_it);
            x = icon(&lines, x, "Hide this bar", |i| &i.close, || hide(true));
        }
        Stage::Reads | Stage::Writes => {
            x = words(x, if stage == Stage::Reads { "Reading the transcript\u{2026}" } else { "Writing your summary\u{2026}" });
            x = icon(&lines, x, "Hide this bar", |i| &i.close, || hide(true));
        }
        Stage::Done => {
            x = words(x, "Your call is saved");
            x += lines.button(|f| &f.strong, "Open", x, 9.0, 28.0, 13.0, true, move || DispatchQueue::main().exec_async(move || { hide(true); crate::calls::open(id); })) + 8.0;
            x = icon(&lines, x, "Hide this bar", |i| &i.close, || hide(true));
        }
    }
    if trouble == recorder::ONE_SIDED {
        lines.form.known(&trouble, rect(x, 0.0, 1.0, HIGH));
        lines.form.paint(rect(x + 2.0, 15.0, 15.0, 15.0), |pen, t, area| pen.icon(&t.icons.warning, area.origin.x, area.origin.y, 15.0, &rgb(0xffc46b)));
        x = words(x + 24.0, "Hears only you");
        x = press(x, "Allow\u{2026}", true, recorder::allow);
    } else if !trouble.is_empty() {
        let short: String = trouble.chars().take(70).collect();
        let area = rect(x + 4.0, 0.0, with_fonts(|f| f.plain.width(&short)).ceil().min(430.0) + 24.0, HIGH);
        lines.form.known(&trouble, area);
        lines.form.paint(area, move |pen, t, area| {
            pen.icon(&t.icons.warning, area.origin.x, area.origin.y + 15.0, 15.0, &rgb(0xffc46b));
            with_fonts(|f| pen.text(&f.plain, &rgb(0xffd9a0), &short, area.origin.x + 22.0, area.origin.y, HIGH, area.size.width - 20.0));
        });
        lines.form.hit(area, 8.0, move || DispatchQueue::main().exec_async({ let trouble = trouble.clone(); move || crate::say("Something is missing in this call", &trouble, None) }));
        x += area.size.width + 8.0;
    }
    x + 8.0
}

fn icon(lines: &Lines, x: f64, words: &str, pick: fn(&crate::icons::Icons) -> &Icon, act: fn()) -> f64 {
    let area = rect(x, 9.0, 28.0, 28.0);
    lines.form.known(words, area);
    lines.form.paint(area, move |pen, t, area| pen.icon(pick(&t.icons), area.origin.x + 7.0, area.origin.y + 7.0, 14.0, &rgb(GREY)));
    lines.form.hit(area, 14.0, soon(act));
    x + 30.0
}

/// How loud it was lately, as a row of thin lines.
fn wave(pen: &Pen, area: CGRect, rests: bool) {
    recorder::with(|now| {
        let ahead = WAVE - now.wave.len().min(WAVE);
        for n in 0..WAVE {
            let level = n.checked_sub(ahead).and_then(|n| now.wave.get(n)).copied().unwrap_or(0.0);
            // The ear hears quiet things louder than they are.
            let high = 3.0 + (f64::from(level).sqrt() * 2.2).min(1.0) * (area.size.height - 5.0);
            pen.round(rect(area.origin.x + n as f64 * 4.0, area.origin.y + (area.size.height - high) / 2.0, 2.0, high), 1.0, &rgba(WHITE, if rests { 0.3 } else { 0.85 }));
        }
    });
}

/// Another moment has passed.
pub fn tick() {
    let mut warns = false;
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
    let (Some(mtm), Some((id, title, written))) = (MainThreadMarker::new(), recorder::with(|now| (now.call.id, now.call.title.clone(), now.call.notes.clone()))) else { return };
    if has_notes() {
        return;
    }
    let screen = screen(mtm);
    // The card of the meeting has that corner, folded or not.
    let high = TALL.min(screen.size.height - 2.0 * EDGE - meeting::takes());
    let area = rect(screen.origin.x + screen.size.width - WIDE - EDGE, screen.origin.y + screen.size.height - high - EDGE - meeting::takes(), WIDE, high);
    let (panel, blur) = meeting::window(mtm, area, &title);
    let page = Page::new(mtm, WIDE);
    page.bare();
    page.eager();
    page.on_escape(turn_notes);
    page.setFrame(rect(0.0, 0.0, WIDE, high));
    let lines = Lines { form: Form::new(&page), look: Look::of(true) };
    lines.text(|f| &f.fact, WHITE, &title, LEFT, 16.0, 22.0, WIDE - 2.0 * LEFT - 34.0);
    let close = rect(WIDE - LEFT - 26.0, 13.0, 28.0, 28.0);
    lines.form.known("Hide the notes", close);
    lines.form.paint(close, |pen, t, area| pen.icon(&t.icons.close, area.origin.x + 8.0, area.origin.y + 8.0, 12.0, &rgb(GREY)));
    lines.form.hit(close, 14.0, soon(turn_notes));
    lines.text(|f| &f.date, GREY, "Your notes", LEFT, 46.0, 18.0, 200.0);
    lines.form.paint(rect(LEFT - 6.0, NOTES.0 - 4.0, WIDE - 2.0 * LEFT + 12.0, NOTES.1 - NOTES.0 + 8.0), |pen, _, area| pen.round(area, 12.0, &rgba(0xffffff, 0.09)));
    lines.text(|f| &f.date, GREY, "What\u{2019}s being said", LEFT, SAID - 26.0, 18.0, 200.0);
    page.end(high);

    // The page counts from the top, so what lies on it does as well.
    let around = scroller(mtm, rect(LEFT, NOTES.0, WIDE - 2.0 * LEFT, NOTES.1 - NOTES.0));
    let text = NSTextView::initWithFrame(NSTextView::alloc(mtm), rect(0.0, 0.0, WIDE - 2.0 * LEFT, NOTES.1 - NOTES.0));
    text.setRichText(false);
    text.setAllowsUndo(true);
    text.setDrawsBackground(false);
    text.setFont(Some(&NSFont::systemFontOfSize(14.0)));
    text.setTextColor(Some(&NSColor::whiteColor()));
    text.setInsertionPointColor(Some(&NSColor::whiteColor()));
    text.setString(&NSString::from_str(&written));
    text.setAccessibilityLabel(Some(&NSString::from_str("Your notes")));
    around.setDocumentView(Some(&text));
    page.addSubview(&around);
    let scroll = scroller(mtm, rect(0.0, SAID, WIDE, high - SAID - 14.0));
    let said = Page::new(mtm, WIDE);
    said.bare();
    said.eager();
    said.on_escape(turn_notes);
    scroll.setDocumentView(Some(&said));
    page.addSubview(&scroll);
    blur.addSubview(&page);
    panel.setContentView(Some(&blur));
    if let Some(layer) = blur.layer() {
        layer.setCornerRadius(22.0);
    }
    STATE.with_borrow_mut(|state| state.notes = Some(Notes { panel: panel.clone(), text, scroll, said, id }));
    self::said();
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
    old.said.halt();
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

/// Somebody said something. The newest words stay in sight, unless the person has scrolled up to read.
pub fn said() {
    let Some((scroll, page)) = STATE.with_borrow(|state| state.notes.as_ref().map(|notes| (notes.scroll.clone(), notes.said.clone()))) else { return };
    let Some((all, loading, reads)) = recorder::with(|now| {
        let mut all = now.call.spoken();
        all.drain(..all.len().saturating_sub(LATELY));
        (all.into_iter().map(|line| (line.voice == Voice::Me, now.call.name(line.voice), line.words)).collect::<Vec<_>>(), now.loading, now.reads())
    }) else { return };
    let seen = scroll.contentView().bounds();
    let is_low = seen.origin.y + seen.size.height > page.frame().size.height - 40.0;
    page.clear();
    page.setFrameSize(NSSize::new(WIDE, 10.0));
    let lines = Lines { form: Form::new(&page), look: Look::of(true) };
    let (mut y, wide) = (2.0, WIDE - 2.0 * LEFT);
    if let Some(share) = loading {
        y += lines.paragraph(|f| &f.plain, GREY, &format!("Getting the speech model for the first time, {} %. The sound is recorded, and the words follow.", (share * 100.0) as u32), LEFT, y, 19.0, wide, 4).0 + 12.0;
    } else if all.is_empty() {
        y += lines.paragraph(|f| &f.plain, GREY, if reads { "The words come here a few seconds after they are said." } else { "Only the sound is recorded." }, LEFT, y, 19.0, wide, 3).0 + 12.0;
    }
    for (is_mine, name, words) in all {
        lines.text(|f| &f.strong, if is_mine { 0xa3c5ff } else { 0xffd09a }, &name, LEFT, y, 18.0, wide);
        y += 18.0;
        y += lines.paragraph(|f| &f.people, WHITE, &words, LEFT, y, 20.0, wide, 60).0 + 10.0;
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
