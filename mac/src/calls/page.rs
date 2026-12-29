//! How the calls look: the list of them, the page of one with its summary, its words and the person's notes, what hangs beside that, the bar that plays the sound, and the card to share it.
use std::cell::{OnceCell, RefCell};
use std::sync::Arc;
use std::time::{Duration, Instant};

use agent::Helper;
use agent::calls::letter::{Choice, File};
use agent::calls::{self, Call, Line, Point, SOUND_KEPT, Share, Task, Voice};
use agenda::day;
use engine::firms::{self, Firm};
use engine::when;
use objc2::rc::Retained;
use objc2::runtime::NSObjectProtocol;
use objc2::{MainThreadMarker, MainThreadOnly, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSColor, NSControlStateValueOn, NSFont, NSMutableParagraphStyle, NSParagraphStyleAttributeName, NSPopover, NSPopoverBehavior, NSScrollView, NSScrollerStyle, NSTextView, NSViewController,
};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSPoint, NSRange, NSRectEdge, NSSize, NSString};

use super::letters::{self, Goes};
use super::{ABOVE, STATE, Tab, change, chosen, copy, cue, firm_of, follow_up, give, has_left, hide, is_playing, is_sent, keep_notes, keep_promise, later, listed, look_for_mail, mail, open_moment, part_of, pick, play, played, save_pdf, save_text, turn, typed, watch};
use crate::brief::{dir, own_name};
use crate::button::Pick;
use crate::client::{self, face, named, text};
use crate::draw::{Color, Font, Pen, Theme, rect, rgb, rgba};
use crate::forms::{Form, Page};
use crate::quick::Menu;
use crate::spark::{self, Play};
use crate::{meet, panes, planner, prefs, recorder, settings, stead, with_mails};

/// Around what stands on the page, and the least of it in a narrow pane.
const SIDE: f64 = 34.0;
const NARROW: f64 = 20.0;
const TOP: f64 = 28.0;
const WIDEST: f64 = 1_180.0;
/// What hangs beside the text, and what lies between them. With less room than this it goes under the text.
const RAIL: f64 = 290.0;
const GAP: f64 = 34.0;
const BESIDE: f64 = 740.0;
/// A line of the list, with the gap to the next one.
const ROW: f64 = 67.0;
const EDGE: f64 = 8.0;
/// The bar at the foot of the page.
pub const FOOT: f64 = 61.0;
const CHIP: f64 = 30.0;
/// So many calls are in the list. The search finds the rest. And so many are on the page of a client.
const MOST: usize = 200;
const FEW: usize = 5;
const OF_CLIENT: f64 = 58.0;
/// The card to share a call.
const CARD: f64 = 316.0;

/// The letters of a call, on its page and on what floats over it.
pub struct Looks {
    pub head: Font,
    /// What somebody wants, over their mail.
    pub big: Font,
    large: Font,
    pub title: Font,
    pub write: Font,
    pub write_bold: Font,
    pub name: Font,
    pub strong: Font,
    pub body: Font,
    pub said: Font,
    pub bold: Font,
    pub half: Font,
    pub plain: Font,
    pub chip: Font,
    pub tag: Font,
    pub small: Font,
    clock: Font,
    pub time: Font,
}

pub fn looks<R>(f: impl FnOnce(&Looks) -> R) -> R {
    thread_local! { static LOOKS: OnceCell<Looks> = const { OnceCell::new() } }
    let (plain, half, bold) = (0.0, 0.3, 0.4);
    let font = Font::system;
    LOOKS.with(|looks| f(looks.get_or_init(|| Looks {
        head: font(26.0, bold, -0.65), big: font(22.0, bold, -0.4), large: font(19.0, half, -0.19), title: font(18.0, bold, -0.36), write: font(16.0, plain, 0.0), write_bold: font(16.0, half, -0.24), name: font(14.0, half, 0.0), strong: font(15.0, half, -0.1), body: font(15.0, plain, 0.0), said: font(14.0, plain, 0.0), bold: font(13.0, half, 0.0), half: font(13.0, 0.23, 0.0), plain: font(13.0, plain, 0.0),
        chip: font(12.5, half, 0.0), tag: font(12.0, half, 0.0), small: font(12.0, plain, 0.0), clock: Font::digits(12.0, plain), time: Font::digits(13.0, plain),
    })))
}

pub type Which = fn(&Looks) -> &Font;

#[derive(Clone, Copy)]
pub enum Ink {
    Dark,
    /// What was added from the call to what the person typed.
    Soft,
    Grey,
    Link,
    /// Something is not known yet.
    Open,
    /// This one on a light ground, and that one on a dark one.
    Own(u32, u32),
}

pub fn ink(t: &Theme, ink: Ink) -> Color {
    match ink {
        Ink::Dark if t.dark || t.contrast => t.text.clone(),
        Ink::Dark => rgb(0x1b1d21),
        Ink::Soft => if t.dark || t.contrast { rgba(t.text_hex, if t.contrast { 0.9 } else { 0.72 }) } else { rgb(0x5b6068) },
        Ink::Grey => if t.contrast { rgba(t.text_hex, 0.78) } else if t.dark { t.grey.clone() } else { rgb(0x62666d) },
        Ink::Link => t.accent.clone(),
        Ink::Open => rgb(if t.dark { 0xffd09a } else { 0x855000 }),
        Ink::Own(light, dark) => rgb(if t.dark { dark } else { light }),
    }
}

/// The ground of a card on the page, and of what the words of a call stand on beside the notes.
pub fn card(t: &Theme) -> Color {
    if t.contrast { rgba(t.text_hex, 0.09) } else if t.dark { rgba(0xffffff, 0.06) } else { rgb(0xf5f6f8) }
}

/// The ground of a grey button.
pub fn button(t: &Theme) -> Color {
    if t.dark || t.contrast { t.pill.clone() } else { rgb(0xebecef) }
}

/// White, or on a dark page a little lighter than what is under it.
pub fn lit(t: &Theme) -> Color {
    rgba(0xffffff, if t.dark { 0.2 } else { 1.0 })
}

/// Words in one look, as a part of one line.
#[derive(Debug, PartialEq)]
struct Piece {
    /// The how many-th of the parts it is from.
    of: usize,
    line: usize,
    x: f64,
    words: String,
}

/// Breaks parts with a look of their own into lines that they share. `long` says how wide words of a part are. Gives the pieces and how many lines they take.
fn flow(parts: &[&str], wide: f64, long: impl Fn(usize, &str) -> f64) -> (Vec<Piece>, usize) {
    let (mut all, mut x, mut line): (Vec<Piece>, f64, usize) = (vec![], 0.0, 0);
    let mut put = |of: usize, line: usize, x: f64, words: &str| match all.last_mut() {
        Some(last) if (last.of, last.line) == (of, line) => last.words.push_str(words),
        _ => all.push(Piece { of, line, x, words: words.into() }),
    };
    for (of, part) in parts.iter().enumerate() {
        for word in part.split_inclusive(char::is_whitespace) {
            let (mut bare, space) = (word.trim_end(), if word.ends_with(char::is_whitespace) { " " } else { "" });
            if x > 0.0 && x + long(of, bare) > wide {
                (x, line) = (0.0, line + 1);
            }
            // An address, or a language that has no spaces, breaks wherever the line is full.
            while x == 0.0 && long(of, bare) > wide {
                let ends = |n: &usize| *n > 0 && long(of, &bare[..*n]) <= wide;
                let first = bare.chars().next().map_or(0, char::len_utf8);
                let end = bare.char_indices().map(|(at, _)| at).skip(1).take_while(ends).last().unwrap_or(first);
                put(of, line, 0.0, &bare[..end]);
                (bare, line) = (&bare[end..], line + 1);
                if bare.is_empty() {
                    line -= 1;
                    break;
                }
            }
            let words = format!("{bare}{space}");
            put(of, line, x, &words);
            x += long(of, &words);
        }
    }
    (all, line + 1)
}

/// How high these parts will be.
pub fn height(parts: &[(Which, Ink, String)], step: f64, wide: f64) -> f64 {
    looks(|l| flow(&parts.iter().map(|part| &*part.2).collect::<Vec<_>>(), wide, |n, words| parts[n].0(l).width(words)).1) as f64 * step
}

/// Words in several looks after each other. Gives how high they are together.
pub fn mixed(form: &Form, parts: Vec<(Which, Ink, String)>, x: f64, y: f64, step: f64, wide: f64) -> f64 {
    let words: Vec<&str> = parts.iter().map(|part| &*part.2).collect();
    let (pieces, lines) = looks(|l| flow(&words, wide, |n, words| parts[n].0(l).width(words)));
    let area = rect(x, y, wide, step * lines as f64);
    form.known(&words.concat(), area);
    form.paint(area, move |pen, t, area| looks(|l| for piece in &pieces {
        let (font, color, _) = &parts[piece.of];
        pen.text(font(l), &ink(t, *color), &piece.words, area.origin.x + piece.x, area.origin.y + step * piece.line as f64, step, area.size.width - piece.x + 4.0);
    }));
    area.size.height
}

/// One line, or as much of it as fits. Gives how wide it is.
pub fn line(form: &Form, font: Which, color: Ink, words: &str, area: CGRect) -> f64 {
    text(form, area, words, move |pen, t, area, words| looks(|l| _ = pen.text(font(l), &ink(t, color), words, area.origin.x, area.origin.y, area.size.height, area.size.width)));
    width(font, words).min(area.size.width)
}

/// Several lines in one look. Gives how high they are together.
pub fn paragraph(form: &Form, font: Which, color: Ink, words: &str, x: f64, y: f64, step: f64, wide: f64) -> f64 {
    let lines = looks(|l| Pen::lines(font(l), words, wide)).max(1);
    let area = rect(x, y, wide, step * lines as f64);
    text(form, area, words, move |pen, t, area, words| looks(|l| pen.paragraph(font(l), &ink(t, color), words, area.origin.x, area.origin.y, step, area.size.width, lines)));
    area.size.height
}

pub fn width(font: Which, words: &str) -> f64 {
    looks(|l| font(l).width(words)).ceil()
}

/// How wide a capsule with these words is, and one with a picture before them.
pub fn capsule_wide(words: &str, pad: f64, icon: Option<Pick>) -> f64 {
    width(|l| &l.bold, words) + 2.0 * pad + if icon.is_some() { 24.0 } else { 0.0 }
}

/// A capsule with words in it: a blue one for the main thing to do here, or a grey one.
pub fn capsule(form: &Form, area: CGRect, icon: Option<Pick>, words: &str, is_main: bool, act: impl Fn() + Clone + Send + 'static) {
    let round = area.size.height / 2.0;
    form.press(area, round, move || later(act.clone()));
    text(form, area, words, move |pen, t, area, words| {
        let (ground, dark) = (button(t), ink(t, Ink::Dark));
        pen.round(area, round, if is_main { &t.accent } else { &ground });
        let color = if is_main { &t.on_accent } else { &dark };
        looks(|l| {
            let font = if is_main { &l.bold } else { &l.half };
            let wide = font.width(words) + if icon.is_some() { 24.0 } else { 0.0 };
            let mut x = area.origin.x + (area.size.width - wide) / 2.0;
            if let Some(icon) = icon {
                pen.icon(icon(&t.icons), x, area.origin.y + (area.size.height - 16.0) / 2.0, 16.0, color);
                x += 24.0;
            }
            pen.text(font, color, words, x, area.origin.y, area.size.height, area.size.width);
        });
    });
}

/// Names beside each other in one capsule, of which one is on.
pub fn segments(form: &Form, x: f64, y: f64, high: f64, widths: &[f64], names: &[&str], now: usize, on_wash: bool, act: impl Fn(usize) + Clone + Send + 'static) {
    form.paint(rect(x, y, widths.iter().sum::<f64>() + 6.0, high + 6.0), move |pen, t, area| {
        let ground = if on_wash { rgba(0xffffff, if t.dark { 0.1 } else { 0.55 }) } else { button(t) };
        pen.round(area, area.size.height / 2.0, &ground);
    });
    let mut at = x + 3.0;
    for (n, (name, wide)) in names.iter().zip(widths).enumerate() {
        let (area, is_on, act) = (rect(at, y + 3.0, *wide, high), n == now, act.clone());
        if !is_on {
            form.press(area, high / 2.0, move || later({ let act = act.clone(); move || act(n) }));
        }
        text(form, area, name, move |pen, t, area, words| {
            if is_on {
                let ground = lit(t);
                if t.dark { pen.round(area, high / 2.0, &ground) } else { pen.shadowed(1.0, 3.0, &rgba(0x142850, 0.2), || pen.round(area, high / 2.0, &ground)) }
            }
            looks(|l| { let font = if high < 31.0 { &l.chip } else { &l.bold }; pen.text(font, &t.text, words, area.origin.x + (area.size.width - font.width(words)) / 2.0, area.origin.y, high, area.size.width) });
        });
        at += wide;
    }
}

/// How wide a white capsule with this name is.
pub fn chip_wide(words: &str) -> f64 {
    width(|l| &l.chip, words) + 26.0
}

/// A white capsule with a name to choose.
pub fn chip(form: &Form, area: CGRect, round: f64, words: &str, act: impl Fn() + Clone + Send + 'static) {
    form.press(area, round, move || later(act.clone()));
    text(form, area, words, move |pen, t, area, words| {
        pen.round(area, round, &rgba(0xffffff, if t.dark { 0.08 } else { 1.0 }));
        pen.border(area, round, &ink(t, Ink::Own(0xd3d8e1, 0x4a4b50)));
        looks(|l| _ = pen.text(&l.chip, &t.accent, words, area.origin.x + 13.0, area.origin.y, area.size.height, area.size.width - 24.0));
    });
}

/// Blue words that do something. Gives where they end.
pub fn link(form: &Form, x: f64, y: f64, words: &str, act: impl Fn() + Clone + Send + 'static) -> f64 {
    let area = rect(x, y, width(|l| &l.plain, words) + 16.0, 28.0);
    line(form, |l| &l.plain, Ink::Link, words, rect(x + 8.0, y, area.size.width - 14.0, 28.0));
    form.press(area, 8.0, move || later(act.clone()));
    x + area.size.width
}

/// The mark of the helper while it is at work.
pub fn star(form: &Form, x: f64, y: f64, high: f64, play: Play) {
    thread_local! { static SINCE: Instant = Instant::now(); }
    let since = SINCE.with(|since| *since);
    let mark = Page::new(form.page.mtm(), high);
    mark.bare();
    mark.setFrame(rect(x, y, high, high));
    Form::new(&mark).paint(rect(0.0, 0.0, high, high), move |pen, _, _| spark::draw(pen, (0.0, 0.0), high, play, since.elapsed().as_secs_f64()));
    form.add(&mark);
    mark.beat(Duration::from_secs(1_200));
}

/// How long a call was, as short as it fits beside something else.
fn long(seconds: f32) -> String {
    match (seconds / 60.0).round() as u32 {
        0 => "under 1 min".into(),
        minutes @ 1..60 => format!("{minutes} min"),
        _ => calls::length(seconds),
    }
}

/// "Today", "Yesterday", "Friday" within a week, or "17 Dec".
pub fn on_day(time: u32, now: u32) -> String {
    match when::midnight(now, 0) {
        today if time >= today => "Today".into(),
        _ if time >= when::midnight(now, 1) => "Yesterday".into(),
        _ if time >= when::midnight(now, 6) => when::DAYS[when::weekday(time)].into(),
        _ => when::in_list(time, now),
    }
}

/// The same inside a sentence, with this between the day and the time: "today at 11:25".
fn moment(time: u32, between: &str) -> String {
    let words = when::in_mail(time, when::now());
    let words = words.rsplit_once(", ").map_or_else(|| words.clone(), |(day, clock)| format!("{day}{between}{clock}"));
    if words.starts_with("Today") || words.starts_with("Yesterday") { words[..1].to_lowercase() + &words[1..] } else { words }
}

fn is_on(id: u32) -> bool {
    recorder::doing(id) == Some("Recording now")
}

/// The first words and the first summary of this call are being written, and there is nothing else to see on its page.
pub fn is_fresh(call: &Call) -> bool {
    call.summary.is_empty() && STATE.with_borrow(|state| state.tab == Tab::Summary) && recorder::doing(call.id).is_some() && !is_on(call.id)
}

/// The list of all calls, over the list of mail.
pub fn list(page: &Page) {
    let form = Form::new(page);
    let (now, x, wide, typed) = (when::now(), EDGE, page.frame().size.width - 2.0 * EDGE, typed());
    let (all, open) = (listed(), STATE.with_borrow(|state| state.chosen));
    let mut y = EDGE;
    if !STATE.with_borrow(|state| state.known) {
        return page.end(y);
    }
    if all.is_empty() {
        if !typed.is_empty() {
            y += paragraph(&form, |l| &l.plain, Ink::Grey, "No call has all of these words.", x + 14.0, y + 14.0, 18.0, wide - 28.0) + 18.0;
            y = { link(&form, x + 6.0, y, "Search all mail instead", move || crate::seek(&typed)); y + 34.0 };
        } else if panes::kind() == panes::Kind::Off {
            y = nobody(&form, SIDE, TOP, (page.frame().size.width - 2.0 * SIDE).clamp(200.0, 620.0));
        } else {
            line(&form, |l| &l.plain, Ink::Grey, "No calls yet", rect(x + 14.0, y + 14.0, wide - 28.0, 18.0));
        }
        return page.end(y);
    }
    for call in all.iter().take(MOST) {
        page.part(&format!("call {}", call.id));
        let (id, area) = (call.id, rect(x, y, wide, ROW - 2.0));
        if open == Some(id) {
            form.paint(area, |pen, t, area| pen.round(area, 12.0, &t.selected));
        }
        form.hit(area, 12.0, move || later(move || pick(Some(id))));
        let (left, right) = (x + 14.0, x + wide - 14.0);
        let day = on_day(call.start(), now);
        let used = width(|l| &l.small, &day);
        line(&form, |l| &l.small, Ink::Grey, &day, rect(right - used, y + 12.0, used + 2.0, 20.0));
        text(&form, rect(left, y + 12.0, right - used - 8.0 - left, 20.0), &call.title, |pen, t, area, words| _ = pen.text(&t.strong, &t.text, words, area.origin.x, area.origin.y, 20.0, area.size.width));
        let under = rect(left, y + 33.0, right - left, 19.0);
        match recorder::doing(id) {
            Some(doing) if is_on(id) => {
                form.paint(rect(left, y + 38.0, 9.0, 9.0), |pen, _, area| pen.disc(area, &rgb(0xe0362b)));
                line(&form, |l| &l.plain, Ink::Dark, doing, rect(left + 16.0, y + 33.0, right - left - 16.0, 19.0));
            }
            Some(doing) => _ = line(&form, |l| &l.plain, Ink::Grey, doing, under),
            None => {
                let with = firm_of(&call.client).map(|firm| firm.name).or_else(|| call.guests.first().map(called)).unwrap_or_default();
                line(&form, |l| &l.plain, Ink::Grey, &if with.is_empty() { long(call.long) } else { format!("{with}, {}", long(call.long)) }, under);
            }
        }
        y += ROW;
    }
    page.part("rest");
    if all.len() > MOST {
        line(&form, |l| &l.plain, Ink::Grey, &format!("and {} more. The search finds them.", all.len() - MOST), rect(x + 14.0, y + 6.0, wide - 28.0, 18.0));
        y += 26.0;
    }
    page.end(y + EDGE);
}

/// Brings this line of the list into sight.
pub fn reveal(list: &Page, n: usize) {
    list.scrollRectToVisible(rect(0.0, n as f64 * ROW, 1.0, ROW + 2.0 * EDGE));
}

fn called(guest: &(String, String)) -> String {
    if guest.0.trim().is_empty() { guest.1.clone() } else { guest.0.trim().into() }
}

/// What the person sees before their first call. Gives where it ends.
fn nobody(form: &Form, x: f64, y: f64, room: f64) -> f64 {
    line(form, |l| &l.head, Ink::Dark, "Calls", rect(x, y, room, 34.0));
    let words = match &*settings::with(|settings| settings.records_calls.clone()) {
        "never" => "Calls are not recorded by themselves. Press the button below during a call, or choose in Settings that they are.",
        "asks" => "When a call begins in your browser, Zoom, Teams or another app, a bar at the top of the screen asks whether to record it.",
        _ => "Join a meeting from your calendar, in your browser, Zoom, Teams or another app, and it is recorded by itself. About any other call a bar at the top of the screen asks. It shows up here with a summary when it is over.",
    };
    let y = y + 44.0 + paragraph(form, |l| &l.body, Ink::Soft, words, x, y + 44.0, 23.0, room.min(620.0)) + 20.0;
    let name = if recorder::is_on() { "Stop recording" } else { "Record a call" };
    let wide = capsule_wide(name, 18.0, None);
    capsule(form, rect(x, y, wide, 38.0), None, name, true, record);
    capsule(form, rect(x + wide + 8.0, y, capsule_wide("Settings", 18.0, None), 38.0), None, "Settings", false, || prefs::open(prefs::Tab::Calls, None));
    y + 38.0
}

fn record() {
    if recorder::is_on() { recorder::end() } else { recorder::begin() }
}

/// The page of the open call.
pub fn fill(page: &Page) {
    let form = Form::new(page);
    let whole = page.frame().size.width;
    let side = if whole < 560.0 { NARROW } else { SIDE };
    let room = (whole - 2.0 * side).clamp(200.0, WIDEST);
    let x = ((whole - room) / 2.0).max(side);
    let end = match chosen() {
        Some(call) if is_fresh(&call) => writing(&form, &call, whole),
        Some(call) => one(&form, &call, x, room),
        None => nobody(&form, x, TOP, room),
    };
    page.end(end + TOP);
}

/// The call is over, and its words and its summary are on their way.
fn writing(form: &Form, call: &Call, whole: f64) -> f64 {
    let high = form.page.enclosingScrollView().map_or(500.0, |scroll| panes::seen(&scroll).height).max(260.0);
    form.page.part("writing");
    form.paint(rect(0.0, 0.0, whole, high), |pen, _, area| spark::glow(pen, area));
    let y = (high - 110.0) / 2.0;
    let words = recorder::doing(call.id).unwrap_or_default().trim_end_matches('\u{2026}').to_string();
    star(form, (whole - 64.0) / 2.0, y, 64.0, Play::Reads);
    let wide = width(|l| &l.large, &words);
    line(form, |l| &l.large, Ink::Dark, &words, rect((whole - wide) / 2.0, y + 84.0, wide + 2.0, 26.0));
    if !call.lines.is_empty() {
        let words = "Read the transcript meanwhile";
        let wide = width(|l| &l.plain, words) + 16.0;
        link(form, (whole - wide) / 2.0, y + 120.0, words, || to(Tab::Said));
    }
    high - TOP
}

/// Shows another side of the call.
fn to(tab: Tab) {
    keep_notes();
    STATE.with_borrow_mut(|state| (state.tab, state.asks, state.moment) = (tab, None, None));
    stead::glide();
}

fn one(form: &Form, call: &Arc<Call>, x: f64, room: f64) -> f64 {
    let (page, id) = (form.page, call.id);
    let (tab, renames) = STATE.with_borrow(|state| (state.tab, state.renames));
    let is_on = is_on(id);
    let mut y = TOP;
    page.part("head");
    if panes::kind() == panes::Kind::Off {
        let back = rect(x - 8.0, y - 12.0, 70.0, 28.0);
        text(form, back, "Calls", |pen, t, area, words| {
            pen.icon(&t.icons.back, area.origin.x + 4.0, area.origin.y + 7.0, 14.0, &t.accent);
            pen.text(&t.side, &t.accent, words, area.origin.x + 21.0, area.origin.y, 28.0, area.size.width);
        });
        form.hit(back, 8.0, || later(|| pick(None)));
        y += 26.0;
    }
    let mut right = x + room;
    if !is_on && (!call.lines.is_empty() || call.summary.shareable()) {
        let icon: Pick = |i| &i.share;
        let wide = capsule_wide("Share", 16.0, Some(icon));
        let area = rect(right - wide, y, wide, 36.0);
        capsule(form, area, Some(icon), "Share", false, move || share(id, area));
        right -= wide + 8.0;
    }
    let more = rect(right - 36.0, y, 36.0, 36.0);
    form.known("More", more);
    form.press(more, 18.0, move || later(move || menu(id, more)));
    form.paint(more, |pen, t, area| {
        pen.round(area, 18.0, &button(t));
        pen.icon(&t.icons.more, area.origin.x + 10.0, area.origin.y + 10.0, 16.0, &ink(t, Ink::Dark));
    });
    right -= 36.0 + 12.0;
    if renames {
        let mut own = Form::new(page);
        (own.x, own.y) = (x, y + 6.0);
        own.field("", &call.title, "Title of this call", (right - 90.0).max(x + 120.0), move |typed| _ = calls::change(&dir(), id, |call| if !typed.trim().is_empty() { call.title = typed.trim().into() }));
        capsule(form, rect((right - 90.0).max(x + 120.0) + 8.0, y + 3.0, 74.0, 30.0), None, "Done", true, || {
            STATE.with_borrow_mut(|state| state.renames = false);
            super::renew();
        });
        y += 38.0;
    } else {
        let wide = right - x;
        let lines = looks(|l| Pen::lines(&l.head, &call.title, wide)).clamp(1, 3);
        text(form, rect(x, y, wide, 34.0 * lines as f64), &call.title, move |pen, t, area, words| looks(|l| pen.paragraph(&l.head, &t.text, words, area.origin.x, area.origin.y, 34.0, area.size.width, lines)));
        y += 34.0 * lines as f64;
    }
    y += 4.0 + about(form, call, is_on, x, y + 4.0, room) + 18.0;

    let names = ["Written up", "Transcript", "My notes"];
    let all = [Tab::Summary, Tab::Said, Tab::Notes];
    page.part("tabs");
    segments(form, x, y, 32.0, &names.map(|name| width(|l| &l.bold, name) + 32.0), &names, all.iter().position(|one| *one == tab).unwrap_or(0), false, move |n| to(all[n]));
    y += 38.0 + 18.0;
    if !is_on && call.is_one_sided() {
        y = one_sided(form, x, y, room);
    }

    let is_beside = room >= BESIDE;
    let wide = if is_beside { room - RAIL - GAP } else { room };
    let end = match tab {
        Tab::Summary => written(form, call, x, y, wide),
        Tab::Said => said(form, call, x, y, wide),
        Tab::Notes => own_notes(form, call, is_on, x, y, wide),
    };
    let (left, top, wide) = if is_beside { (x + room - RAIL, y, RAIL) } else { (x, end + 26.0, room.min(520.0)) };
    let last = rail(form, call, left, top, wide);
    end.max(last)
}

/// "Today, 11:00. 24 minutes with Laura Chen and Tomas Lindqvist".
fn sentence(call: &Call, is_on: bool, names: &[String]) -> String {
    let with = if names.is_empty() { String::new() } else { format!(" with {}", day::list(&names.iter().map(String::as_str).collect::<Vec<_>>(), 4)) };
    let mut long = if is_on { "recording now".into() } else { calls::length(call.long) };
    long[..1].make_ascii_uppercase();
    format!("{}. {long}{with}", when::in_mail(call.start(), when::now()))
}

/// The same under the title of a call. Gives how high it is.
fn about(form: &Form, call: &Call, is_on: bool, x: f64, y: f64, room: f64) -> f64 {
    let names: Vec<String> = call.guests.iter().map(called).collect();
    paragraph(form, |l| &l.plain, Ink::Grey, &sentence(call, is_on, &names), x, y, 19.0, room)
}

/// macOS kept the sound of the others back. Gives where the next part begins.
fn one_sided(form: &Form, x: f64, y: f64, room: f64) -> f64 {
    form.page.part("one side");
    let is_allowed = recorder::may_hear();
    let words = if is_allowed { "Only your side was heard in this call. macOS lets Mailwoot hear the others now, so your next one has both." } else { "Only your side was heard in this call. To have the others in your next one, press Allow, and macOS asks whether Mailwoot may hear them." };
    let button = if is_allowed { 0.0 } else { capsule_wide("Allow\u{2026}", 16.0, None) };
    let wide = room - 44.0 - button - 26.0;
    let high = (looks(|l| Pen::lines(&l.plain, words, wide)) as f64 * 19.0 + 24.0).max(54.0);
    form.paint(rect(x, y, room, high), |pen, t, area| {
        pen.round(area, 14.0, &t.warn);
        pen.icon(&t.icons.warning, area.origin.x + 16.0, area.origin.y + (area.size.height - 16.0) / 2.0, 16.0, &t.flagged);
    });
    paragraph(form, |l| &l.plain, Ink::Dark, words, x + 44.0, y + 12.0, 19.0, wide);
    if !is_allowed {
        capsule(form, rect(x + room - button - 12.0, y + (high - 32.0) / 2.0, button, 32.0), None, "Allow\u{2026}", true, recorder::allow);
    }
    y + high + 20.0
}

/// What a helper wrote about the call: the short of it on a card, and the rest under headings.
fn written(form: &Form, call: &Arc<Call>, x: f64, y: f64, room: f64) -> f64 {
    let (page, own) = (form.page, &call.summary);
    let mut y = emails(form, call, x, summary(form, call, x, y, room), room);
    let open = STATE.with_borrow(|state| state.open);
    let (mut n, mut typed) = (0, false);
    for (title, points) in own.parts() {
        page.part(&format!("topic {title}"));
        line(form, |l| &l.strong, Ink::Dark, title, rect(x + 10.0, y, room - 20.0, 22.0));
        y += 24.0;
        for point in points {
            page.part(&format!("point {n}"));
            y = item(form, call, point, n, open == Some(n), x, y, room);
            typed |= !point.note.is_empty();
            n += 1;
        }
        y += 18.0;
    }
    if n == 0 && own.is_empty() {
        return y;
    }
    page.part("hint");
    let hint = match (typed, n) {
        (true, _) => "Dark is what you typed. Grey is what was added from the call. Press a line for the words behind it.",
        (false, 0) => "",
        (false, _) => "Press a line for the words behind it.",
    };
    let by = if own.by.is_empty() { String::new() } else { format!("{} wrote this {} and can be wrong.", own.by, moment(own.made, " at ")) };
    y + 4.0 + paragraph(form, |l| &l.small, Ink::Grey, format!("{hint} {by}").trim(), x + 10.0, y + 4.0, 18.0, room - 20.0)
}

/// The card with the call in two or three sentences, and who writes them.
fn summary(form: &Form, call: &Arc<Call>, x: f64, y: f64, room: f64) -> f64 {
    let (id, own, doing) = (call.id, &call.summary, recorder::doing(call.id));
    let has_words = !call.lines.is_empty();
    let (writer, both) = (recorder::writer(), settings::with(|settings| settings.agents && settings.chatgpt));
    form.page.part("summary");
    let (left, wide) = (x + 20.0, (room - 40.0).min(620.0));
    let words = match doing {
        _ if is_on(id) => "The summary comes here when the call is over.".to_string(),
        Some(doing) if doing.starts_with("Writing") => format!("{} is writing it again", recorder::sums(id).or(writer).unwrap_or_default().name()),
        Some(doing) => doing.trim_end_matches('\u{2026}').into(),
        None if !own.is_empty() && !own.shareable() => format!("{}\nThis older summary may include private notes. Write it again from the transcript before sharing it.", own.short),
        None if !own.short.is_empty() => own.short.clone(),
        None if !own.is_empty() => String::new(),
        None if !has_words => "Nothing was heard in this call, so there is nothing to write up.".into(),
        None => match writer {
            None => "Claude or ChatGPT can write up every call when it is over: what was decided, and who does what. Turn that on in Settings. The words of the call go to them then, and never its sound.".into(),
            Some(helper) => format!("{} can write up this call. Only the transcript and meeting details go there. Your notes stay on this Mac.", helper.name()),
        },
    };
    let (works, asks) = (doing.is_some() && !is_on(id), doing.is_none() && own.is_empty() && has_words);
    let lines = if words.is_empty() { 0 } else { looks(|l| Pen::lines(&l.body, &words, wide)).max(1) };
    let long = if works { 46.0 } else { 23.0 * lines as f64 };
    let high = 16.0 + 34.0 + if long > 0.0 { 10.0 + long } else { 0.0 } + if asks { 52.0 } else { 0.0 } + 18.0;
    form.paint(rect(x, y, room, high), |pen, t, area| spark::wash(pen, area, 18.0, if t.dark { 0.2 } else { 0.115 }));
    form.paint(rect(left, y + 24.0, 18.0, 18.0), |pen, _, area| spark::draw(pen, (area.origin.x, area.origin.y), 18.0, Play::Reads, 0.0));
    line(form, |l| &l.strong, Ink::Dark, "Summary", rect(left + 28.0, y + 16.0, 120.0, 34.0));
    if both && has_words && !own.is_empty() {
        let names = Helper::ALL.map(Helper::name);
        let widths = names.map(|name| width(|l| &l.chip, name) + 26.0);
        let all = widths.iter().sum::<f64>() + 6.0;
        let now = names.iter().position(|name| *name == own.by).unwrap_or(0);
        if left + 120.0 + all < x + room {
            segments(form, x + room - 20.0 - all, y + 16.0, 28.0, &widths, &names, now, true, move |n| _ = recorder::sum_by(id, Helper::ALL[n]));
        }
    }
    let mut at = y + 60.0;
    if works {
        star(form, left, at + 13.0, 20.0, Play::Reads);
        line(form, |l| &l.said, Ink::Soft, &words, rect(left + 30.0, at, wide - 30.0, 46.0));
        at += 46.0;
    } else if !words.is_empty() {
        at += paragraph(form, |l| &l.body, Ink::Dark, &words, left, at, 23.0, wide);
    }
    if asks && writer.is_some() {
        capsule(form, rect(left, at + 14.0, capsule_wide("Write it up", 18.0, None), 38.0), None, "Write it up", true, move || _ = recorder::sum(id));
    } else if asks {
        capsule(form, rect(left, at + 14.0, capsule_wide("Open Settings", 18.0, None), 38.0), None, "Open Settings", true, || prefs::open(prefs::Tab::Calls, None));
    }
    y + high + 24.0
}

/// A mail that comes after a call: the recap, or one that keeps a promise.
struct Outgoing {
    /// The number of the promise, or nothing for the recap.
    of: Option<usize>,
    title: String,
    about: String,
    /// When it left.
    sent: Option<u32>,
    /// The person has it in a window or among the drafts.
    is_begun: bool,
    /// The promises whose files go along, each with its file.
    files: Vec<(usize, Goes)>,
}

fn first_up(words: &str) -> String {
    let mut all = words.chars();
    all.next().map_or(String::new(), |first| first.to_uppercase().chain(all).collect())
}

/// All mails of the person that come after this call, the recap first.
fn outgoing(call: &Call) -> Vec<Outgoing> {
    let names = |to: &dyn Fn(&str) -> bool| {
        let all: Vec<String> = call.receivers().iter().filter(|guest| to(&guest.1)).map(|guest| call.short(&called(guest))).collect();
        if all.is_empty() { String::new() } else { format!(" to {}", day::list(&all.iter().map(String::as_str).collect::<Vec<_>>(), 3)) }
    };
    let promised = |n: usize| {
        let task = &call.summary.tasks[n];
        let (words, by) = (task.words.trim().trim_end_matches('.'), task.by.trim());
        // The name of a day keeps its capital letter inside the line, and "Tomorrow" does not.
        let is_name = when::DAYS.iter().any(|day| by.starts_with(&day[..3])) || by.starts_with(|c: char| !c.is_alphabetic());
        let by = if is_name || by.is_empty() { by.to_string() } else { by[..by.chars().next().map_or(0, char::len_utf8)].to_lowercase() + &by[by.chars().next().map_or(0, char::len_utf8)..] };
        if by.is_empty() { format!("You promised: {words}") } else { format!("You promised: {words}, {by}") }
    };
    let mut all = vec![];
    if call.summary.shareable() {
        let to = names(&|_| true);
        let (sent, files) = (is_sent(call).then_some(call.recap.sent), letters::with_recap(call));
        let about = files.iter().filter(|_| sent.is_none()).map(|(n, _)| promised(*n)).collect::<Vec<_>>().join(". ");
        all.push(Outgoing { of: None, title: format!("Recap{to}"), about, sent, is_begun: !call.recap.marker.is_empty(), files });
    }
    for n in call.letters().1 {
        let Some(letter) = &call.summary.tasks[n].letter else { continue };
        let title = format!("{}{}", if letter.thing.is_empty() { "Email".into() } else { first_up(&letter.thing) }, names(&|to| letter.to.iter().any(|one| one == to)));
        all.push(Outgoing { of: Some(n), title, about: promised(n), sent: has_left(&letter.marker, letter.sent).then_some(letter.sent), is_begun: !letter.marker.is_empty(), files: vec![(n, letters::file(call, n))] });
    }
    all
}

/// The mails that come after a call. Each can be read, with the file that goes along and why it is that one, and it leaves only from its window. Gives where the next part begins.
fn emails(form: &Form, call: &Call, x: f64, y: f64, room: f64) -> f64 {
    let is_written = !call.recap.text.is_empty() || !call.wants_recap() || recorder::sums(call.id).is_none();
    let all = outgoing(call);
    if is_on(call.id) || all.is_empty() {
        return y;
    }
    form.page.part("emails");
    line(form, |l| &l.strong, Ink::Dark, "Emails from this call", rect(x + 10.0, y, room - 20.0, 22.0));
    let y = y + 30.0;
    if !is_written {
        star(form, x + 10.0, y + 3.0, 20.0, Play::Reads);
        line(form, |l| &l.plain, Ink::Soft, "Writing the emails", rect(x + 40.0, y, room - 50.0, 26.0));
        return y + 26.0 + 24.0;
    }
    let highs: Vec<f64> = all.iter().map(|one| email(None, call, one, x, y, room)).collect();
    let high: f64 = highs.iter().sum();
    form.paint(rect(x, y, room, high), |pen, t, area| pen.round(area, 16.0, &card(t)));
    let mut at = y;
    for (n, (one, high)) in all.iter().zip(highs).enumerate() {
        form.page.part(&format!("email {:?}", one.of));
        if n > 0 {
            form.paint(rect(x + 20.0, at, room - 40.0, 1.0), |pen, t, area| pen.fill(area, &rgba(t.text_hex, if t.contrast { 0.4 } else { 0.1 })));
        }
        email(Some(form), call, one, x, at, room);
        at += high;
    }
    let looks_for = all.iter().any(|one| one.sent.is_none() && one.files.iter().any(|(_, file)| *file != Goes::Nothing));
    let hint = if looks_for { "Nothing is sent before you send it. Files are found on this Mac, by their names." } else { "Nothing is sent before you send it." };
    form.page.part("emails end");
    at + 8.0 + paragraph(form, |l| &l.small, Ink::Grey, hint, x + 10.0, at + 8.0, 18.0, room - 20.0) + 22.0
}

/// One of them. Gives how high it is, and without a form it only does that.
fn email(form: Option<&Form>, call: &Call, one: &Outgoing, x: f64, y: f64, room: f64) -> f64 {
    let (id, of, left) = (call.id, one.of, x + 20.0);
    let mut at = y + 14.0;
    if let Some(sent) = one.sent {
        let words = format!("Sent {}", moment(sent, " at "));
        if let Some(form) = form {
            form.paint(rect(left, at + 2.0, 16.0, 16.0), |pen, t, area| pen.icon(&t.icons.check, area.origin.x, area.origin.y, 16.0, &t.accent));
            line(form, |l| &l.half, Ink::Dark, &one.title, rect(left + 26.0, at, room - 66.0, 20.0));
            line(form, |l| &l.small, Ink::Grey, &words, rect(left + 26.0, at + 20.0, room - 66.0, 18.0));
        }
        return 14.0 + 38.0 + 14.0;
    }
    // While a file is still to be chosen, that is the thing to do here.
    let is_ready = one.is_begun || !one.files.iter().any(|(_, file)| file.is_open());
    let name = if one.is_begun { "Open the draft" } else { "Read and send" };
    let button = if is_ready { capsule_wide(name, 16.0, None) } else { 0.0 };
    let is_wide = room - 40.0 - button > 220.0;
    let wide = if is_ready && is_wide { room - 40.0 - button - 14.0 } else { room - 40.0 };
    if let Some(form) = form {
        line(form, |l| &l.name, Ink::Dark, &one.title, rect(left, at, wide, 20.0));
    }
    at += 20.0;
    if !one.about.is_empty() {
        at += match form {
            Some(form) => paragraph(form, |l| &l.plain, Ink::Grey, &one.about, left, at + 2.0, 19.0, wide),
            None => looks(|l| Pen::lines(&l.plain, &one.about, wide)).max(1) as f64 * 19.0,
        } + 2.0;
    }
    if is_ready {
        let area = if is_wide { rect(x + room - 20.0 - button, y + 12.0, button, 34.0) } else { rect(left, at + 10.0, button, 34.0) };
        if let Some(form) = form {
            capsule(form, area, None, name, true, move || match of { Some(n) => keep_promise(id, n), None => follow_up(id, false) });
        }
        at = if is_wide { at.max(y + 46.0) } else { at + 44.0 };
    }
    if !one.is_begun {
        for (n, goes) in &one.files {
            at = enclosed(form, call, *n, goes, left, at, room - 40.0);
        }
    }
    at + 14.0 - y
}

/// The file of such a mail with why it is that one, or what there is to choose from. Gives where it ends.
fn enclosed(form: Option<&Form>, call: &Call, n: usize, goes: &Goes, x: f64, y: f64, wide: f64) -> f64 {
    let id = call.id;
    let thing = call.summary.tasks[n].letter.as_ref().map(|letter| letter.thing.clone()).unwrap_or_default();
    let mut at = y + 10.0;
    match goes {
        // Whoever wanted none can still change that.
        Goes::Nothing if thing.is_empty() => return y,
        Goes::Nothing => {
            let words = format!("No file goes along for \u{201c}{thing}\u{201d}.");
            if let Some(form) = form {
                line(form, |l| &l.plain, Ink::Soft, &words, rect(x, at, wide, 20.0));
                link(form, x - 8.0, at + 20.0, "Look for the file", move || letters::say(id, n, Choice::Open));
            }
            return at + 48.0;
        }
        Goes::Looks => {
            if let Some(form) = form {
                star(form, x, at + 3.0, 20.0, Play::Reads);
                line(form, |l| &l.plain, Ink::Soft, &format!("Looking for \u{201c}{thing}\u{201d}"), rect(x + 30.0, at, wide - 30.0, 26.0));
            }
            return at + 26.0;
        }
        Goes::With(file, why) => at = paper(form, file, why, None, x, at, wide),
        Goes::Which(all) => {
            let words = if all.len() == 1 { "One file may be the one. Does it go along?".into() } else { format!("{} files fit. Which one goes along?", ["Two", "Three", "Four"].get(all.len() - 2).copied().unwrap_or("Several")) };
            if let Some(form) = form {
                line(form, |l| &l.bold, Ink::Open, &words, rect(x, at, wide, 20.0));
            }
            at += 28.0;
            for (file, why) in all {
                at = paper(form, file, why, Some((id, n)), x, at, wide) + 6.0;
            }
            at -= 6.0;
        }
        Goes::Missing => {
            let words = format!("No file for \u{201c}{thing}\u{201d} was found in your mail or on this Mac.");
            at += match form {
                Some(form) => paragraph(form, |l| &l.bold, Ink::Open, &words, x, at, 19.0, wide),
                None => looks(|l| Pen::lines(&l.bold, &words, wide)).max(1) as f64 * 19.0,
            };
        }
    }
    if let Some(form) = form {
        let is_chosen = matches!(goes, Goes::With(..));
        let from = x - 8.0;
        let end = link(form, from, at + 4.0, if is_chosen || matches!(goes, Goes::Which(_)) { "Another file\u{2026}" } else { "Choose a file\u{2026}" }, move || another(id, n, is_chosen, NSPoint::new(from, at + 34.0)));
        link(form, end, at + 4.0, "Without a file", move || letters::say(id, n, Choice::Without));
    }
    at + 32.0
}

/// A file with its name and why it is here. A click shows what is in it. Where it is one of several, a button says that it is the one. Gives where it ends.
fn paper(form: Option<&Form>, file: &File, why: &str, asks: Option<(u32, usize)>, x: f64, y: f64, wide: f64) -> f64 {
    const HIGH: f64 = 52.0;
    let Some(form) = form else { return y + HIGH };
    let area = rect(x, y, wide, HIGH);
    let used = if asks.is_some() { capsule_wide("Use this", 14.0, None) + 10.0 } else { 0.0 };
    form.paint(area, |pen, t, area| {
        // As light as the grounds of buttons, the small grey words on it could not be read in the dark.
        let ground = if t.dark { rgba(0xffffff, 0.07) } else { lit(t) };
        pen.round(area, 12.0, &ground);
        pen.icon(&t.icons.doc, area.origin.x + 14.0, area.origin.y + 16.0, 20.0, &t.accent);
    });
    let own = file.clone();
    form.known(&format!("Open {}. {why}", file.name), area);
    form.press(rect(x, y, wide - used, HIGH), 12.0, move || later({ let own = own.clone(); move || letters::open(&own) }));
    line(form, |l| &l.bold, Ink::Dark, &file.name, rect(x + 46.0, y + 7.0, wide - 60.0 - used, 20.0));
    line(form, |l| &l.small, Ink::Grey, why, rect(x + 46.0, y + 27.0, wide - 60.0 - used, 18.0));
    if let Some((id, n)) = asks {
        let own = file.clone();
        capsule(form, rect(x + wide - used, y + 11.0, used - 10.0, 30.0), None, "Use this", false, move || letters::say(id, n, Choice::This(own.clone())));
    }
    y + HIGH
}

/// The other files that fit, and the way to all files on this Mac.
fn another(id: u32, n: usize, is_chosen: bool, at: NSPoint) {
    let (Some(mtm), Some(call)) = (MainThreadMarker::new(), super::one_of(id)) else { return };
    let others = if is_chosen { letters::others(&call, n) } else { vec![] };
    if others.is_empty() {
        return letters::choose(id, n);
    }
    let menu = Menu::new(mtm);
    for file in others {
        menu.add(&file.name.clone(), "doc", move || letters::say(id, n, Choice::This(file.clone())));
    }
    menu.line();
    menu.add("Choose on This Mac\u{2026}", "folder", move || letters::choose(id, n));
    pop(&menu, at);
}

/// One point of a summary: what the person typed about it is dark, and what the helper added from the call is grey. A press opens the words behind it.
#[expect(clippy::too_many_arguments)]
fn item(form: &Form, call: &Arc<Call>, point: &Point, n: usize, is_open: bool, x: f64, y: f64, room: f64) -> f64 {
    let (id, at) = (call.id, point.at.filter(|_| !call.lines.is_empty()));
    let mut wide = room - 20.0;
    if let Some(at) = at {
        let clock = calls::clock(at);
        let used = width(|l| &l.clock, &clock);
        line(form, |l| &l.clock, Ink::Link, &clock, rect(x + room - 10.0 - used, y + 8.0, used + 2.0, 22.0));
        wide -= used + 14.0;
    }
    let mut parts: Vec<(Which, Ink, String)> = vec![];
    if !point.note.trim().is_empty() {
        parts.push((|l| &l.strong, Ink::Dark, format!("{} ", point.note.trim())));
    }
    parts.push((|l| &l.body, Ink::Soft, point.words.clone()));
    let high = 16.0 + mixed(form, parts, x + 10.0, y + 8.0, 22.5, wide);
    if let Some(at) = at {
        form.hit(rect(x, y, room, high), 10.0, move || later(move || {
            STATE.with_borrow_mut(|state| (state.open, state.asks) = (if state.open == Some(n) { None } else { Some(n) }, None));
            if !is_playing(id) {
                cue(id, at);
            }
            stead::glide();
        }));
    }
    let y = y + high;
    match at.filter(|_| is_open) {
        Some(at) => behind(form, call, &call.around(at), x + 10.0, y + 4.0, room - 20.0) + 12.0,
        None => y,
    }
}

/// The words of the call that a point comes from, on a ground of their own. Gives where it ends.
fn behind(form: &Form, call: &Arc<Call>, all: &[Line], x: f64, y: f64, room: f64) -> f64 {
    form.page.part("behind");
    // How high the ground is comes out last, and it lies under everything else.
    let (left, wide) = (x + 16.0, room - 32.0);
    let parts = |line: &Line| -> Vec<(Which, Ink, String)> { vec![(|l| &l.bold, Ink::Dark, format!("{}: ", call.by(line.voice))), (|l| &l.plain, Ink::Dark, line.words.clone())] };
    let highs: Vec<f64> = all.iter().map(|line| {
        let parts = parts(line);
        height(&parts, 19.5, wide)
    }).collect();
    let free = call.strangers();
    let stranger = all.iter().find_map(|line| if let Voice::Other(n) = line.voice { free.contains(&n).then_some(n) } else { None });
    let asks = stranger.map_or(0.0, |voice| 8.0 + who_high(call, voice, wide));
    let high = 24.0 + highs.iter().sum::<f64>() + 6.0 * all.len().saturating_sub(1) as f64 + asks;
    form.paint(rect(x, y, room, high), |pen, t, area| pen.round(area, 12.0, &rgba(t.accent_hex, if t.dark { 0.16 } else { 0.06 })));
    let mut at = y + 12.0;
    for (line, high) in all.iter().zip(highs) {
        mixed(form, parts(line), left, at, 19.5, wide);
        at += high + 6.0;
    }
    if let Some(voice) = stranger {
        who(form, call, voice, left, at + 2.0, wide);
    }
    y + high
}

const ASKED: &str = "Who said this?";
const ELSE: &str = "Someone else";

/// Each name to choose, short and whole, and where it stands, counted from the left upper corner. With how high they are together.
fn chips(call: &Call, room: f64) -> (Vec<(String, String, CGRect)>, f64) {
    let (mut x, mut y) = (width(|l| &l.tag, ASKED) + 6.0, 0.0);
    let all = call.voices().into_iter().map(|name| (call.short(&name), name)).chain([(ELSE.into(), String::new())]).map(|(short, name)| {
        let wide = chip_wide(&short).min(room);
        if x > 0.0 && x + wide > room {
            (x, y) = (0.0, y + CHIP + 6.0);
        }
        let area = rect(x, y, wide, CHIP);
        x += wide + 6.0;
        (short, name, area)
    }).collect();
    (all, y + CHIP)
}

fn who_high(call: &Call, voice: u16, room: f64) -> f64 {
    chips(call, room).1 + if STATE.with_borrow(|state| state.asks) == Some(voice) { 38.0 } else { 0.0 }
}

/// Asks whose voice it is. Gives how high that is.
fn who(form: &Form, call: &Call, voice: u16, x: f64, y: f64, room: f64) -> f64 {
    let (id, (all, high)) = (call.id, chips(call, room));
    line(form, |l| &l.tag, Ink::Open, ASKED, rect(x, y, room, CHIP));
    for (short, name, area) in all {
        let area = rect(x + area.origin.x, y + area.origin.y, area.size.width, area.size.height);
        chip(form, area, CHIP / 2.0, &short, move || if name.is_empty() {
            // Somebody can be there who was not invited.
            STATE.with_borrow_mut(|state| state.asks = Some(voice));
            stead::glide();
        } else {
            let name = name.clone();
            change(id, |call| _ = call.names.insert(voice, name));
        });
    }
    if STATE.with_borrow(|state| state.asks) == Some(voice) {
        let mut own = Form::new(form.page);
        (own.x, own.y) = (x, y + high + 9.0);
        let field = own.field("", "", "Their name", x + 200.0_f64.min(room - 70.0), move |typed| _ = calls::change(&dir(), id, |call| {
            if typed.trim().is_empty() { call.names.remove(&voice); } else { call.names.insert(voice, typed.trim().into()); }
        }));
        form.page.window().inspect(|window| _ = window.makeFirstResponder(Some(&field)));
        capsule(form, rect(x + 200.0_f64.min(room - 70.0) + 8.0, y + high + 7.0, 60.0, 28.0), None, "OK", true, || {
            STATE.with_borrow_mut(|state| state.asks = None);
            super::renew();
        });
    }
    who_high(call, voice, room)
}

/// The picture of whoever spoke, or a question mark where nobody has said who it is.
fn speaker(form: &Form, call: &Call, voice: Voice, area: CGRect) {
    let name = call.name(voice);
    match voice {
        Voice::Me => face(form, &own_name(), &call.account, true, area),
        Voice::Other(n) if call.names.contains_key(&n) || call.guests.len() == 1 && n == 0 => {
            let address = call.guests.iter().find(|guest| called(guest) == name || day::first(&called(guest)) == day::first(&name)).map(|guest| guest.1.clone()).unwrap_or_default();
            face(form, &name, if address.is_empty() { &name } else { &address }, true, area);
        }
        Voice::Other(_) => form.paint(area, |pen, t, area| {
            pen.disc(area, &rgb(0x8a909b));
            looks(|l| _ = pen.text(&l.tag, &t.on_accent, "?", area.origin.x + (area.size.width - l.tag.width("?")) / 2.0, area.origin.y, area.size.height, area.size.width));
        }),
    }
}

/// What was said, each time with who said it and when.
fn said(form: &Form, call: &Arc<Call>, x: f64, y: f64, room: f64) -> f64 {
    let (page, id, doing, mut y) = (form.page, call.id, recorder::doing(call.id), y);
    if let Some(doing) = doing.filter(|_| !is_on(id)) {
        page.part("reads");
        star(form, x, y + 4.0, 20.0, Play::Reads);
        line(form, |l| &l.said, Ink::Soft, doing.trim_end_matches('\u{2026}'), rect(x + 30.0, y, room - 30.0, 28.0));
        y += 44.0;
    }
    if call.lines.is_empty() {
        page.part("nothing said");
        let words = match () {
            () if doing.is_some() => "The words come here.",
            () if !recorder::can_read() => "The part that reads speech did not come with this build. It needs Xcode's command line tools on the Mac that builds the app.",
            () => "No words were heard.",
        };
        return y + paragraph(form, |l| &l.said, Ink::Soft, words, x, y, 21.0, room.min(620.0));
    }
    let has_sound = calls::sound(&dir(), id).is_some();
    let (spoken, mut strangers) = (call.spoken(), if doing.is_none() { call.strangers() } else { vec![] });
    let (left, wide) = (x + 42.0, room - 42.0);
    let moment = STATE.with_borrow(|state| state.moment.filter(|moment| moment.0 == id));
    for (n, one) in spoken.iter().enumerate() {
        // Hours of words are thousands of parts, and none of them ever moves alone.
        page.part("words");
        let (name, at) = (call.by(one.voice), one.from);
        if moment.is_some_and(|moment| moment.1 == at) {
            let high = 21.0 + height(&[(|l| &l.said, Ink::Dark, one.words.clone())], 21.0, wide);
            form.paint(rect(x - 10.0, y - 8.0, room + 20.0, high + 16.0), |pen, t, area| pen.round(area, 12.0, &rgba(t.accent_hex, if t.dark { 0.16 } else { 0.06 })));
            if !STATE.with_borrow_mut(|state| std::mem::replace(&mut state.is_there, true)) {
                // The page has its new height only when all of it is laid out.
                later(move || stead::scroll((y - ABOVE).max(0.0)));
            }
        }
        speaker(form, call, one.voice, rect(x, y, 30.0, 30.0));
        let used = line(form, |l| &l.bold, Ink::Dark, &name, rect(left, y, wide - 70.0, 21.0));
        let clock = calls::clock(at);
        let area = rect(left + used + 2.0, y + 0.5, width(|l| &l.small, &clock) + 10.0, 21.0);
        line(form, |l| &l.small, Ink::Grey, &clock, rect(area.origin.x + 5.0, area.origin.y, area.size.width, 21.0));
        if has_sound {
            form.hit(area, 8.0, move || later(move || play(id, at)));
        }
        y += 21.0;
        y += paragraph(form, |l| &l.said, Ink::Dark, &one.words, left, y, 21.0, wide);
        // Once for each of them, where they have said enough to know them by.
        if let Voice::Other(voice) = one.voice && strangers.contains(&voice) && (one.words.split_whitespace().count() >= 6 || !spoken[n + 1..].iter().any(|next| next.voice == one.voice)) {
            strangers.retain(|other| *other != voice);
            y += 8.0 + who(form, call, voice, left, y + 8.0, wide);
        }
        y += 16.0;
    }
    page.part("after words");
    let more = |y: f64, words: &str, act: fn(u32)| { link(form, left - 8.0, y, words, move || act(id)); 32.0 };
    if !call.strangers().is_empty() && settings::with(|settings| settings.reads_meet) {
        if !meet::is_allowed() {
            y += more(y, "Read names from Google Meet and Teams next time\u{2026}", |_| meet::ask());
        } else if call.turns.is_empty() && recorder::meet_log(&dir(), id).is_file() {
            // For whoever repairs this. It has no names and nothing of what was said.
            y += more(y, "The call has shown no names. Show what was seen", |id| _ = std::process::Command::new("/usr/bin/open").arg("-R").arg(recorder::meet_log(&dir(), id)).spawn());
        }
    }
    if !has_sound && doing.is_none() {
        y += paragraph(form, |l| &l.small, Ink::Grey, "The sound of this call is not here any more. What was said is.", left, y, 18.0, wide);
    }
    y
}

/// What the person wrote down, to go on with.
fn own_notes(form: &Form, call: &Call, is_on: bool, x: f64, y: f64, room: f64) -> f64 {
    form.page.part("notes");
    if is_on {
        // Two places to write in would take the words from each other.
        return y + paragraph(form, |l| &l.body, Ink::Soft, "While the call goes on, your notes are in the small panel over it. They come here when it is over.", x, y, 23.0, room.min(620.0));
    }
    let (mtm, id) = (form.page.mtm(), call.id);
    let old = STATE.with_borrow(|state| state.writes.as_ref().filter(|writes| writes.0 == id).map(|writes| writes.1.clone()));
    // Down to the end of the page, as far as that is in sight.
    let high = (form.page.enclosingScrollView().map_or(500.0, |scroll| panes::seen(&scroll).height) - y - 74.0).max(240.0);
    let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), rect(x - 5.0, y + 3.0, room + 5.0, high));
    scroll.setHasVerticalScroller(true);
    scroll.setScrollerStyle(NSScrollerStyle::Overlay);
    scroll.setAutohidesScrollers(true);
    scroll.setDrawsBackground(false);
    let is_new = old.is_none();
    let view = old.unwrap_or_else(|| {
        let view = NSTextView::initWithFrame(NSTextView::alloc(mtm), rect(0.0, 0.0, room + 5.0, high));
        let color = NSColor::textColor();
        write_in(&view, &call.notes, 16.0, 7.5, &color);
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
    let end = y + high + 8.0;
    end + paragraph(form, |l| &l.small, Ink::Grey, "Only you see these. They help whoever writes the summary, and never go along when you share the call.", x, end, 18.0, room)
}

/// Makes a plain sheet of a text view, with nothing around it: these words, as large as this, with so much air between the lines.
pub fn write_in(view: &NSTextView, words: &str, size: f64, air: f64, color: &NSColor) {
    view.setRichText(false);
    view.setAllowsUndo(true);
    view.setDrawsBackground(false);
    let style = NSMutableParagraphStyle::new();
    style.setLineSpacing(air);
    view.setDefaultParagraphStyle(Some(&style));
    view.setString(&NSString::from_str(words));
    view.setFont(Some(&NSFont::systemFontOfSize(size)));
    view.setTextColor(Some(color));
    view.setInsertionPointColor(Some(color));
    // SAFETY: the range is all of the text, the key is one of AppKit's own, and the value has the type that it asks for.
    unsafe {
        if let Some(text) = view.textStorage() {
            text.addAttribute_value_range(NSParagraphStyleAttributeName, &style, NSRange::new(0, text.length()));
        }
    }
}

/// What hangs beside the text: who has promised what, what the call belongs to, and the mail that comes after it.
fn rail(form: &Form, call: &Arc<Call>, x: f64, y: f64, room: f64) -> f64 {
    let mut y = y;
    if !call.summary.tasks.is_empty() {
        y = promises(form, call, &call.summary.tasks, x, y, room) + 24.0;
    }
    linked(form, call, x, y, room) + 24.0
}

fn heading(form: &Form, x: f64, y: f64, room: f64, words: &str) -> f64 {
    line(form, |l| &l.strong, Ink::Dark, words, rect(x, y, room, 20.0));
    y + 30.0
}

fn promises(form: &Form, call: &Call, all: &[Task], x: f64, y: f64, room: f64) -> f64 {
    form.page.part("promises");
    let y = heading(form, x, y, room, "Promises");
    let id = call.id;
    let (left, wide) = (x + 46.0, room - 62.0);
    let parts = |task: &Task| -> Vec<(Which, Ink, String)> {
        let who = if task.is_mine { "You".into() } else { call.short(task.who.trim()) };
        // The words go on after the name. Where they begin anew, a colon stands between them.
        let ends = if task.words.starts_with(char::is_uppercase) { ":" } else { "" };
        let mut parts: Vec<(Which, Ink, String)> = vec![];
        if !who.is_empty() {
            parts.push((|l| &l.bold, Ink::Dark, format!("{who}{ends} ")));
        }
        parts.push((|l| &l.plain, Ink::Dark, task.words.clone()));
        parts
    };
    let highs: Vec<f64> = all.iter().map(|task| {
        let parts = parts(task);
        20.0 + height(&parts, 18.5, wide) + if task.by.is_empty() { 0.0 } else { 18.0 }
    }).collect();
    let high = 8.0 + highs.iter().sum::<f64>();
    form.paint(rect(x, y, room, high), |pen, t, area| pen.round(area, 14.0, &card(t)));
    let mut at = y + 4.0;
    for (n, (task, high)) in all.iter().zip(highs).enumerate() {
        let done = task.is_done;
        let tick = rect(x + 16.0, at + 9.0, 20.0, 20.0);
        form.known(if done { "Done" } else { "Not done yet" }, tick);
        form.press(rect(x + 8.0, at + 2.0, 36.0, 34.0), 12.0, move || later(move || change(id, |call| if let Some(task) = call.summary.tasks.get_mut(n) { task.tick(!done, when::now()) })));
        if let Some(second) = task.at.filter(|_| !call.lines.is_empty()) {
            // To the words behind it, as from the brief.
            form.press(rect(left - 4.0, at + 2.0, wide + 12.0, high - 4.0), 10.0, move || later(move || open_moment(id, Some(second))));
        }
        form.paint(tick, move |pen, t, area| if done {
            pen.disc(area, &t.accent);
            pen.icon(&t.icons.check, area.origin.x + 4.0, area.origin.y + 4.0, 12.0, &t.on_accent);
        } else {
            pen.ring(area, 1.5, 1.0, &ink(t, Ink::Own(0x8d95a3, 0x98989c)));
        });
        let color = if done { Ink::Grey } else { Ink::Dark };
        let used = mixed(form, parts(task).into_iter().map(|(font, _, words)| (font, color, words)).collect(), left, at + 10.0, 18.5, wide);
        if !task.by.is_empty() {
            line(form, |l| &l.plain, Ink::Grey, &task.by, rect(left, at + 10.0 + used, wide, 18.0));
        }
        at += high;
    }
    y + high
}

/// The client, the mail and the event of a call. Each opens with a press, and where one of them is wrong the person picks another one.
fn linked(form: &Form, call: &Arc<Call>, x: f64, y: f64, room: f64) -> f64 {
    let (page, id) = (form.page, call.id);
    page.part("linked");
    let y = heading(form, x, y, room, "Linked to");
    let event = planner::book().events.iter().find(|event| !call.event.is_empty() && crate::brief::meeting_of(event).key == call.event).cloned();
    let firm = firm_of(&call.client);
    let mut subject = None;
    if let Some((mail, date)) = call.mail {
        with_mails(|all| if all.is_of(mail, date) { subject = all.brief(mail).map(|one| if one.1.trim().is_empty() { "(No Subject)".into() } else { one.1 }) });
    }
    let (opens, choices) = STATE.with_borrow(|state| (state.links, if state.choices.0 == id { state.choices.1.clone() } else { vec![] }));
    let has_mail = subject.is_some();
    let choices: Vec<_> = if opens { choices.into_iter().filter(|one| Some((one.0, one.1)) != call.mail).collect() } else { vec![] };
    let more = if !opens { 0.0 } else if choices.is_empty() && !has_mail { 30.0 } else { 40.0 * (choices.len() + usize::from(has_mail)) as f64 + 4.0 };
    let wrong = firm.is_some() || has_mail;
    let high = 12.0 + 36.0 * (2 + usize::from(event.is_some()) + usize::from(wrong)) as f64 + more;
    form.paint(rect(x, y, room, high), |pen, t, area| pen.round(area, 14.0, &card(t)));
    let entry = |y: f64, icon: Pick, words: &str, is_known: bool, act: Box<dyn Fn()>| {
        let area = rect(x + 8.0, y, room - 16.0, 36.0);
        form.press(area, 9.0, act);
        form.paint(rect(x + 16.0, y + 9.5, 17.0, 17.0), move |pen, t, area| pen.icon(icon(&t.icons), area.origin.x, area.origin.y, 17.0, &t.accent));
        line(form, |l| &l.plain, if is_known { Ink::Dark } else { Ink::Grey }, words, rect(x + 43.0, y, room - 43.0 - 16.0, 36.0));
    };
    let mut at = y + 6.0;
    let below = NSPoint::new(x + 16.0, at + 36.0);
    match &firm {
        Some(firm) => entry(at, |i| &i.clients, &firm.name, true, { let place = firm.place.clone(); Box::new(move || later({ let place = place.clone(); move || client::open(&place) })) }),
        None => entry(at, |i| &i.clients, "Choose a client", false, Box::new(move || later(move || clients(id, below)))),
    }
    at += 36.0;
    match (subject, call.mail) {
        (Some(subject), Some((mail, date))) => entry(at, |i| &i.email, &subject, true, Box::new(move || later(move || client::show(mail, date)))),
        _ => entry(at, |i| &i.email, "Choose an email", false, Box::new(move || later(turn_links))),
    }
    at += 36.0;
    if let Some(event) = event {
        let start = event.start;
        entry(at, |i| &i.today, &format!("{}, {}", event.title, if event.whole_day { on_day(start, when::now()) } else { moment(start, " ") }), true, Box::new(move || later(move || { crate::week::open(); crate::week::go(start); })));
        at += 36.0;
    }
    if wrong {
        let mut left = x + 8.0;
        if firm.is_some() {
            let below = NSPoint::new(left + 8.0, at + 34.0);
            left = link(form, left, at + 4.0, "Wrong client?", move || clients(id, below));
        }
        if has_mail {
            link(form, left, at + 4.0, "Wrong email?", turn_links);
        }
        at += 36.0;
    }
    if opens && choices.is_empty() && !has_mail {
        line(form, |l| &l.small, Ink::Grey, "No mail with them was found.", rect(x + 16.0, at, room - 32.0, 22.0));
    } else if opens {
        for (mail, date, words) in choices {
            chip(form, rect(x + 16.0, at, room - 32.0, 34.0), 10.0, &words, move || link_to(id, Some((mail, date))));
            at += 40.0;
        }
        if has_mail {
            chip(form, rect(x + 16.0, at, room - 32.0, 34.0), 10.0, "None of these", move || link_to(id, None));
        }
    }
    y + high
}

fn turn_links() {
    STATE.with_borrow_mut(|state| state.links = !state.links);
    stead::glide();
}

fn link_to(id: u32, mail: Option<(u32, u32)>) {
    STATE.with_borrow_mut(|state| state.links = false);
    change(id, |call| call.mail = mail);
}

/// Shows a menu under something on the page.
fn pop(menu: &Menu, at: NSPoint) {
    let mut page = None;
    stead::with_page(|own| page = Some(own));
    page.inspect(|page| _ = menu.menu.popUpMenuPositioningItem_atLocation_inView(None, at, Some(page)));
}

/// Every client that a call can be with.
fn clients(id: u32, at: NSPoint) {
    let (Some(mtm), Some(call)) = (MainThreadMarker::new(), super::one_of(id)) else { return };
    let mut firms: Vec<Firm> = STATE.with_borrow(|state| state.firms.iter().map(named).collect());
    if let Some(own) = firm_of(&call.client).filter(|own| !firms.iter().any(|firm| firm.place == own.place)) {
        firms.push(own);
    }
    firms::by_name(&mut firms);
    let menu = Menu::new(mtm);
    let choose = move |place: String| {
        change(id, |call| call.client = place);
        if let Some(call) = calls::of(&dir(), id) { look_for_mail(&call) }
    };
    for firm in firms {
        let place = firm.place.clone();
        let item = menu.add(&firm.name, "building.2", move || choose(place.clone()));
        if firm.place == call.client {
            item.setState(NSControlStateValueOn);
        }
    }
    menu.line();
    menu.add("No Client", "xmark", move || choose(String::new()));
    pop(&menu, at);
}

/// Everything else that can be done with a call.
fn menu(id: u32, under: CGRect) {
    let (Some(mtm), Some(call)) = (MainThreadMarker::new(), super::one_of(id)) else { return };
    let (menu, is_idle) = (Menu::new(mtm), recorder::doing(id).is_none());
    let has_sound = calls::sound(&dir(), id).is_some();
    menu.add("Rename\u{2026}", "pencil", || {
        STATE.with_borrow_mut(|state| state.renames = true);
        stead::glide();
    });
    if is_idle && recorder::writer().is_some() && !call.lines.is_empty() {
        menu.add(if call.summary.is_empty() { "Write It Up" } else { "Write It Again" }, "sparkles", move || _ = recorder::sum(id));
    }
    if is_idle && has_sound && recorder::can_read() {
        menu.add("Read the Words Again", "waveform", move || recorder::read_again(id));
    }
    if is_idle && !call.names.is_empty() {
        menu.add("Name the Voices Again", "person.2", move || {
            change(id, |call| call.names.clear());
            to(Tab::Said);
        });
    }
    if has_sound {
        menu.line();
        let (month, day) = when::leaf(call.end.saturating_add(SOUND_KEPT));
        let is_kept = call.is_kept;
        let item = menu.add(&if is_kept { "Keep the Sound".to_string() } else { format!("Keep the Sound after {day} {month}") }, "speaker.wave.2", move || change(id, |call| call.is_kept = !is_kept));
        if is_kept {
            item.setState(NSControlStateValueOn);
        }
    }
    menu.line();
    menu.add(if recorder::is_on() { "Stop Recording" } else { "Record a Call" }, "record.circle", record);
    menu.add("Settings for Calls\u{2026}", "gearshape", || prefs::open(prefs::Tab::Calls, None));
    if is_idle {
        menu.line();
        menu.add("Delete This Call", "trash", move || later(move || hide(id)));
    }
    pop(&menu, NSPoint::new(under.origin.x, under.origin.y + under.size.height + 6.0));
}

/// What plays the sound of the open call, at the foot of its page.
pub fn player(page: &Page) {
    let Some(call) = chosen() else { return };
    let (form, id, wide, long) = (Form::new(page), call.id, page.frame().size.width, call.long);
    let side = if wide < 560.0 { 16.0 } else { 24.0 };
    form.paint(rect(0.0, 0.0, wide, 1.0), |pen, t, area| pen.fill(area, &t.line));
    let button = rect(side, 10.5, 40.0, 40.0);
    form.known("Play or pause", button);
    form.press(button, 20.0, move || later(move || turn(id)));
    form.paint(button, move |pen, t, area| {
        pen.disc(area, &t.accent);
        let plays = is_playing(id);
        pen.icon(if plays { &t.icons.pause } else { &t.icons.play }, area.origin.x + if plays { 12.0 } else { 13.0 }, area.origin.y + 12.0, 16.0, &t.on_accent);
    });
    let whole = move || Some(played(id).1).filter(|end| *end > 0.0).unwrap_or(long).max(1.0);
    let clock = width(|l| &l.clock, &calls::clock(long)).max(40.0);
    form.paint(rect(side + 54.0, 0.0, clock, FOOT), move |pen, t, area| looks(|l| _ = pen.text(&l.clock, &ink(t, Ink::Soft), &calls::clock(played(id).0), area.origin.x, area.origin.y, FOOT, area.size.width)));
    let end = width(|l| &l.clock, &calls::clock(long));
    line(&form, |l| &l.clock, Ink::Soft, &calls::clock(long), rect(wide - side - end, 0.0, end + 2.0, FOOT));
    let left = side + 54.0 + clock + 14.0;
    let room = wide - side - end - 14.0 - left;
    if room < 40.0 {
        return page.end(FOOT);
    }
    let count = ((room / 5.0) as usize).clamp(8, 90);
    let (step, bars) = (room / count as f64, call.bars(count));
    form.paint(rect(left, 15.5, room, 30.0), move |pen, t, area| {
        let (share, ahead) = (f64::from(played(id).0 / whole()), if t.dark { rgba(0xffffff, 0.26) } else { rgb(0xc5ccd8) });
        for (n, bar) in bars.iter().enumerate() {
            let high = 5.0 + 22.0 * f64::from(*bar).clamp(0.0, 1.0);
            let is_past = share > 0.0 && (n as f64 + 0.5) / bars.len() as f64 <= share;
            pen.round(rect(area.origin.x + n as f64 * step, area.origin.y + (30.0 - high) / 2.0, (step - 2.0).max(1.0), high), 2.0, if is_past { &t.accent } else { &ahead });
        }
    });
    for n in 0..count {
        let area = rect(left + n as f64 * step, 6.0, step, FOOT - 12.0);
        let at = long * n as f32 / count as f32;
        form.known(&format!("From {}", calls::clock(at)), rect(area.origin.x - 4.0 + step / 2.0, area.origin.y, step, area.size.height));
        form.hit(area, 3.0, move || later(move || if is_playing(id) { play(id, at) } else { cue(id, at) }));
    }
    page.end(FOOT);
}

thread_local! {
    static OPEN: RefCell<Option<(u32, Retained<NSPopover>)>> = const { RefCell::new(None) };
}

pub fn close_share() {
    if let Some((_, open)) = OPEN.take() {
        open.close();
    }
}

/// Opens the card with the ways to give this call to somebody.
fn share(id: u32, under: CGRect) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    close_share();
    let card = Page::new(mtm, CARD);
    card.on_escape(close_share);
    card.in_card();
    let high = ways(&card, id);
    let keeper = NSViewController::new(mtm);
    keeper.setView(&card);
    let popover = NSPopover::new(mtm);
    popover.setBehavior(NSPopoverBehavior::Transient);
    popover.setContentSize(NSSize::new(CARD, high));
    popover.setContentViewController(Some(&keeper));
    // The card hangs under its button without an arrow, on every macOS that can do that.
    if popover.respondsToSelector(sel!(setShouldHideAnchor:)) {
        // SAFETY: the popover has just said that it has this method, which takes a truth value.
        let () = unsafe { msg_send![&popover, setShouldHideAnchor: true] };
    }
    stead::with_page(|page| popover.showRelativeToRect_ofView_preferredEdge(rect(under.origin.x, under.origin.y, under.size.width, under.size.height + 4.0), &page, NSRectEdge::MaxY));
    OPEN.set(Some((id, popover)));
}

/// The same card once more, for another part of the call.
fn turn_share(part: Share) {
    STATE.with_borrow_mut(|state| state.share = part);
    let Some((id, popover)) = OPEN.with_borrow(Clone::clone) else { return };
    let page = popover.contentViewController().and_then(|keeper| keeper.view().downcast::<Page>().ok());
    page.inspect(|page| {
        page.clear();
        let high = ways(page, id);
        popover.setContentSize(NSSize::new(CARD, high));
    });
}

/// What goes along, and where to. Gives how high the card is.
fn ways(page: &Page, id: u32) -> f64 {
    let Some(call) = super::one_of(id) else { return 40.0 };
    let (form, part) = (Form::new(page), part_of(&call));
    page.setFrameSize(NSSize::new(CARD, 10.0));
    let mut y = 12.0;
    if !call.lines.is_empty() && call.summary.shareable() {
        let all = [Share::Both, Share::Transcript, Share::Summary];
        segments(&form, 14.0, y, 30.0, &[(CARD - 34.0) / 3.0; 3], &["Both", "Transcript", "Summary"], all.iter().position(|one| *one == part).unwrap_or(0), false, move |n| turn_share(all[n]));
        y += 36.0 + 8.0;
    }
    let names: Vec<&str> = call.guests.iter().map(|(name, _)| day::first(name)).filter(|name| !name.is_empty()).collect();
    let how = if part == Share::Summary { "in the mail itself" } else { "as an attachment" };
    let to = if names.is_empty() { format!("{}{}", how[..1].to_uppercase(), &how[1..]) } else { format!("To {}, {how}", day::list(&names, if names.len() > 2 { 1 } else { 2 })) };
    let all: [(Pick, &str, &str, fn(&Call)); 4] = [
        (|i| &i.email, "Email it", &to, mail), (|i| &i.download, "Download PDF", "With names and times", save_pdf), (|i| &i.download, "Download text", "Opens anywhere", save_text), (|i| &i.papers, "Copy", "Paste it wherever you like", copy),
    ];
    for (icon, name, under, act) in all {
        let area = rect(8.0, y, CARD - 16.0, 52.0);
        form.hit(area, 9.0, move || later(move || { close_share(); give(id, act); }));
        form.paint(rect(18.0, y + 17.0, 18.0, 18.0), move |pen, t, area| pen.icon(icon(&t.icons), area.origin.x, area.origin.y, 18.0, &t.accent));
        line(&form, |l| &l.bold, Ink::Dark, name, rect(48.0, y + 9.0, CARD - 70.0, 18.0));
        line(&form, |l| &l.small, Ink::Grey, under, rect(48.0, y + 27.0, CARD - 70.0, 16.0));
        y += 52.0;
    }
    page.end(y + 8.0);
    y + 8.0
}

/// The part with the calls on the page of a client. Gives where the next part begins.
pub fn of_client(form: &Form, place: &str, x: f64, y: f64, room: f64) -> f64 {
    let all = super::of(place);
    if all.is_empty() {
        return y;
    }
    let (now, count) = (when::now(), all.len());
    line(form, |l| &l.strong, Ink::Dark, &if count > FEW { format!("Calls, the newest {FEW} of {count}") } else { "Calls".into() }, rect(x, y, room, 20.0));
    let (y, high) = (y + 30.0, 8.0 + OF_CLIENT * count.min(FEW) as f64);
    form.paint(rect(x, y, room, high), |pen, t, area| pen.round(area, 16.0, &card(t)));
    for (n, (id, started, title, about)) in all.iter().take(FEW).enumerate() {
        let (id, top) = (*id, y + 4.0 + OF_CLIENT * n as f64);
        form.press(rect(x + 6.0, top, room - 12.0, OF_CLIENT), 11.0, move || later(move || super::open(id)));
        form.paint(rect(x + 14.0, top + 11.0, 36.0, 36.0), |pen, t, area| {
            pen.disc(area, &lit(t));
            pen.icon(&t.icons.calls, area.origin.x + 10.0, area.origin.y + 10.0, 16.0, &ink(t, Ink::Link));
        });
        let (words, inner) = ("Open notes", room - 62.0 - 16.0);
        let used = width(|l| &l.half, words) + 28.0;
        text(form, rect(x + room - 16.0 - used, top + 14.0, used, 30.0), words, |pen, t, area, words| {
            pen.round(area, 15.0, &lit(t));
            looks(|l| _ = pen.text(&l.half, &ink(t, Ink::Dark), words, area.origin.x + 14.0, area.origin.y, 30.0, area.size.width));
        });
        line(form, |l| &l.bold, Ink::Dark, title, rect(x + 62.0, top + 10.0, inner - used - 12.0, 20.0));
        line(form, |l| &l.small, Ink::Grey, &format!("{}, {about}", on_day(*started, now)), rect(x + 62.0, top + 30.0, inner - used - 12.0, 18.0));
    }
    y + high + 26.0
}

/// How long a call was, or what goes on with it now.
pub fn how_long(call: &Call) -> String {
    recorder::doing(call.id).map_or_else(|| long(call.long), String::from)
}

/// What the person can press on the card of a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Open,
    /// Opens the mail that comes after the call, to change it.
    Read,
    Send,
    /// Goes to the page of the call, where the person says which file goes along.
    Choose,
    Dismiss,
}

/// A call as it stands in the conversation that it belongs to, and under it the mail that comes after it.
#[derive(Clone, PartialEq)]
pub struct Card {
    pub id: u32,
    title: String,
    about: String,
    short: String,
    recap: Option<Recap>,
}

/// That mail as it stands in the conversation, until the person has sent it, opened it or put it away.
#[derive(Clone, PartialEq)]
struct Recap {
    to: String,
    text: String,
    /// It can leave from here. Without an address it cannot, so it opens in its window.
    can_leave: bool,
    /// The names of the files that go along. Their content is not to be seen here, so it does not leave from here either.
    files: Vec<String>,
    /// What was promised with it, where the person has to say first which file that is.
    asks: Option<String>,
}

/// Around what stands on such a card, the height of its lines and of an empty one, and what lies between its parts and between two cards.
const PAD: (f64, f64) = (20.0, 18.0);
const STEP: f64 = 22.0;
const EMPTY: f64 = 10.0;
const SPACE: f64 = 12.0;
/// So many lines of a mail are on its card. A longer one is read in its window before it leaves.
const LINES: usize = 40;
const SEND: &str = "Send recap";
const READ: &str = "Read and send";
const CHOOSE: &str = "Choose the file";
const HINT: &str = "Click the text to change it";

impl Card {
    /// Only the newest call of a conversation says what it was about, so that the mail stays in sight.
    pub fn new(call: &Call, is_newest: bool) -> Self {
        let names: Vec<String> = call.guests.iter().map(|guest| call.short(&called(guest))).collect();
        let (about, short) = match recorder::doing(call.id) {
            Some(doing) => (format!("{}. {doing}", when::in_mail(call.start(), when::now())), String::new()),
            None => (sentence(call, false, &names), if is_newest { call.summary.short.trim().into() } else { String::new() }),
        };
        let recap = (is_newest && recorder::doing(call.id).is_none() && call.offers_recap(when::now())).then(|| Recap::new(call));
        Self { id: call.id, title: call.title.clone(), about, short, recap }
    }

    fn lines(&self, wide: f64) -> usize {
        if self.short.is_empty() { 0 } else { looks(|l| Pen::lines(&l.said, &self.short, Self::room(wide))).clamp(1, 4) }
    }

    fn room(wide: f64) -> f64 {
        (wide - 40.0).clamp(80.0, 600.0)
    }

    fn own_high(&self, wide: f64) -> f64 {
        match self.lines(wide) { 0 => 62.0, lines => 74.0 + 12.0 + 22.0 * lines as f64 }
    }

    pub fn high(&self, wide: f64) -> f64 {
        self.own_high(wide) + self.recap.as_ref().map_or(0.0, |recap| SPACE + recap.high(wide))
    }

    /// What can be pressed on it when it stands here. The first of them is the call itself, and with that all of the card is drawn.
    pub fn spots(&self, x: f64, y: f64, wide: f64) -> Vec<(CGRect, Do)> {
        let own = rect(x, y, wide, self.own_high(wide));
        let mut all = vec![(own, Do::Open)];
        if let Some(recap) = &self.recap {
            all.extend(recap.spots(rect(x, y + own.size.height + SPACE, wide, recap.high(wide))));
        }
        all
    }

    pub fn draw(&self, pen: &Pen, t: &Theme, area: CGRect) {
        let (lines, dark, soft) = (self.lines(area.size.width), ink(t, Ink::Dark), ink(t, Ink::Soft));
        let (x, y) = (area.origin.x + 20.0, area.origin.y + if lines == 0 { 12.0 } else { 18.0 });
        if lines == 0 { pen.round(area, 18.0, &card(t)) } else { spark::wash(pen, area, 18.0, if t.dark { 0.2 } else { 0.115 }) }
        pen.disc(rect(x, y, 38.0, 38.0), &rgba(0xffffff, if t.dark { 0.08 } else { 1.0 }));
        pen.icon(&t.icons.calls, x + 9.5, y + 9.5, 19.0, &t.accent);
        looks(|l| {
            let (left, mut right) = (x + 50.0, area.origin.x + area.size.width - 20.0);
            let wide = l.half.width(OPEN_NOTES) + 32.0;
            if right - wide - left > 180.0 {
                right -= wide;
                pen.round(rect(right, y + 1.0, wide, 36.0), 18.0, &lit(t));
                pen.text(&l.half, &dark, OPEN_NOTES, right + 16.0, y + 1.0, 36.0, wide);
                right -= 14.0;
            }
            pen.text(&t.strong, &dark, &self.title, left, y, 20.0, right - left);
            pen.text(&l.small, &soft, &self.about, left, y + 20.0, 17.0, right - left);
            if lines > 0 {
                pen.paragraph(&l.said, &dark, &self.short, x, y + 50.0, 22.0, Self::room(area.size.width), lines);
            }
        });
        if let Some(recap) = &self.recap {
            recap.draw(pen, t, rect(area.origin.x, area.origin.y + area.size.height + SPACE, area.size.width, recap.high(area.size.width)));
        }
    }

    /// For VoiceOver.
    pub fn told(&self, what: Do) -> String {
        let recap = |f: fn(&Recap) -> String| self.recap.as_ref().map_or(String::new(), f);
        match what {
            Do::Open => format!("Open the call {}. {}. {}", self.title, self.about, self.short),
            Do::Read => recap(|one| format!("Change the recap{}. {}{}", one.to, one.text, one.files.iter().map(|name| format!(" Attached: {name}.")).collect::<String>())),
            Do::Send => recap(|one| format!("{SEND}{}", one.to)),
            Do::Choose => CHOOSE.into(),
            Do::Dismiss => "Put the recap away".into(),
        }
    }

    /// How round what can be pressed is.
    pub fn round(what: Do) -> f64 {
        if matches!(what, Do::Read) { 10.0 } else { 18.0 }
    }
}

impl Recap {
    fn new(call: &Call) -> Self {
        let to: Vec<String> = call.receivers().iter().map(|guest| call.short(&called(guest))).collect();
        let names: Vec<&str> = to.iter().map(String::as_str).collect();
        let with = letters::with_recap(call);
        let asks = with.iter().find(|(_, file)| file.is_open()).and_then(|(n, _)| call.summary.tasks[*n].letter.as_ref()).map(|letter| letter.thing.clone());
        let files: Vec<(usize, String)> = with.into_iter().filter_map(|(n, file)| Some((n, file.chosen()?.name))).collect();
        let text = call.recap_with(&files.iter().map(|(n, _)| *n).collect::<Vec<_>>());
        Self { to: if names.is_empty() { String::new() } else { format!(" to {}", day::list(&names, 3)) }, text, can_leave: !names.is_empty(), files: files.into_iter().map(|(_, name)| name).collect(), asks }
    }

    fn room(wide: f64) -> f64 {
        (wide - 2.0 * PAD.0).max(80.0)
    }

    /// Each line of the text with how many it takes here, and whether something is left out.
    fn lines(&self, wide: f64) -> (Vec<(&str, usize)>, bool) {
        let (mut all, mut left) = (vec![], LINES);
        for line in self.text.lines() {
            let count = if line.trim().is_empty() { 0 } else { looks(|l| Pen::lines(&l.said, line, Self::room(wide))) };
            if count > left || left == 0 {
                if left > 0 {
                    all.push((line, left));
                }
                return (all, true);
            }
            left -= count;
            all.push((line, count));
        }
        (all, false)
    }

    fn text_high(&self, wide: f64) -> f64 {
        self.lines(wide).0.iter().map(|(_, count)| if *count == 0 { EMPTY } else { STEP * *count as f64 }).sum()
    }

    fn high(&self, wide: f64) -> f64 {
        2.0 * PAD.1 + 20.0 + SPACE + self.text_high(wide) + self.files_high() + SPACE + 36.0
    }

    /// Of the files, and of the line that says which one is still to be chosen.
    fn files_high(&self) -> f64 {
        let lines = self.files.len() + usize::from(self.asks.is_some());
        if lines == 0 { 0.0 } else { SPACE + 26.0 * lines as f64 }
    }

    /// Whether it can leave from here, and what the button says.
    fn way(&self, wide: f64) -> (Do, &'static str) {
        if self.asks.is_some() { (Do::Choose, CHOOSE) } else if self.can_leave && self.files.is_empty() && !self.lines(wide).1 { (Do::Send, SEND) } else { (Do::Read, READ) }
    }

    fn spots(&self, area: CGRect) -> [(CGRect, Do); 3] {
        let (x, y, wide) = (area.origin.x, area.origin.y, area.size.width);
        let (what, words) = self.way(wide);
        [
            (rect(x + wide - PAD.0 - 21.0, y + PAD.1 - 4.0, 28.0, 28.0), Do::Dismiss),
            (rect(x + PAD.0 - 8.0, y + PAD.1 + 20.0 + SPACE - 6.0, wide - 2.0 * PAD.0 + 16.0, self.text_high(wide) + 12.0), Do::Read),
            (rect(x + PAD.0, y + area.size.height - PAD.1 - 36.0, capsule_wide(words, 18.0, None), 36.0), what),
        ]
    }

    fn draw(&self, pen: &Pen, t: &Theme, area: CGRect) {
        let (wide, dark, soft) = (area.size.width, ink(t, Ink::Dark), ink(t, Ink::Grey));
        let (x, mut y, room) = (area.origin.x + PAD.0, area.origin.y + PAD.1, Self::room(wide));
        if t.dark { pen.round(area, 18.0, &card(t)) } else { pen.shadowed(10.0, 30.0, &rgba(0x1e325a, 0.09), || pen.round(area, 18.0, &t.white)) }
        pen.border(area, 18.0, &ink(t, Ink::Own(0xdfe3ea, 0x3a3c40)));
        spark::draw(pen, (x, y), 20.0, Play::Reads, 0.0);
        let [(cross, _), _, (send, _)] = self.spots(area);
        pen.icon(&t.icons.close, cross.origin.x + 7.0, cross.origin.y + 7.0, 14.0, &soft);
        looks(|l| {
            let head = "Your recap is ready";
            pen.text(&t.strong, &dark, head, x + 30.0, y, 20.0, room - 60.0);
            let used = 30.0 + t.strong.width(head);
            pen.text(&l.plain, &soft, &self.to, x + used, y, 20.0, room - used - 30.0);
            y += 20.0 + SPACE;
            for (line, count) in self.lines(wide).0 {
                pen.paragraph(&l.said, &dark, line, x, y, STEP, room, count);
                y += if count == 0 { EMPTY } else { STEP * count as f64 };
            }
            y += SPACE;
            for name in &self.files {
                pen.icon(&t.icons.clip, x, y + 5.0, 14.0, &t.accent);
                pen.text(&l.half, &dark, name, x + 22.0, y, 24.0, room - 22.0);
                y += 26.0;
            }
            if let Some(thing) = &self.asks {
                pen.icon(&t.icons.clip, x, y + 5.0, 14.0, &soft);
                pen.text(&l.plain, &soft, &format!("Which file is \u{201c}{thing}\u{201d}?"), x + 22.0, y, 24.0, room - 22.0);
            }
            pen.round(send, 18.0, &t.accent);
            let words = self.way(wide).1;
            pen.text(&l.bold, &t.on_accent, words, send.origin.x + 18.0, send.origin.y, 36.0, send.size.width);
            let left = send.origin.x + send.size.width + 10.0;
            // Without its file the text only leads to where that is chosen.
            pen.text(&l.small, &soft, if self.asks.is_some() { "" } else { HINT }, left, send.origin.y, 36.0, area.origin.x + wide - PAD.0 - left);
        });
    }
}

const OPEN_NOTES: &str = "Open notes";

/// Trial only: the open card.
pub fn is_shared() -> bool {
    OPEN.with_borrow(|open| open.as_ref().is_some_and(|open| open.1.isShown()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every letter is one wide.
    fn lines(parts: &[&str], wide: f64) -> (Vec<(usize, usize, f64, String)>, usize) {
        let (all, count) = flow(parts, wide, |_, words| words.chars().count() as f64);
        (all.into_iter().map(|piece| (piece.of, piece.line, piece.x, piece.words)).collect(), count)
    }

    #[test]
    fn a_name_and_what_was_said_share_their_first_line() {
        assert_eq!(lines(&["Laura: ", "we need the oak"], 14.0), (vec![(0, 0, 0.0, "Laura: ".into()), (1, 0, 7.0, "we need ".into()), (1, 1, 0.0, "the oak".into())], 2));
        assert_eq!(lines(&["", "oak"], 14.0), (vec![(1, 0, 0.0, "oak".into())], 1));
    }

    #[test]
    fn a_mail_leaves_from_its_card_only_when_all_of_it_can_be_read_there() {
        let one = |text: &str, can_leave: bool| Recap { to: String::new(), text: text.into(), can_leave, files: vec![], asks: None };
        assert_eq!(one("Hi Laura,\n\nYes.", true).way(600.0).0, Do::Send);
        assert_eq!((one("Hi Laura,", false).way(600.0).0, one(&"a\n".repeat(LINES), true).way(600.0).0, one(&"a\n".repeat(LINES + 1), true).way(600.0).0), (Do::Read, Do::Send, Do::Read));
        // Which file hangs on it, and what is in that, is seen in its window.
        let with = |files: &[&str], asks: Option<&str>| Recap { files: files.iter().map(ToString::to_string).collect(), asks: asks.map(Into::into), ..one("Hi Laura,", true) }.way(600.0).0;
        assert_eq!((with(&["Quote.pdf"], None), with(&["Quote.pdf"], Some("plan")), with(&[], Some("plan"))), (Do::Read, Do::Choose, Do::Choose));
        // Nothing that can be pressed lies on something else, or a press could send what the person wants to change.
        let mail = one("Hi Laura,\n\nYes.", true);
        let area = rect(10.0, 20.0, 600.0, mail.high(600.0));
        let [(cross, _), (text, _), (send, _)] = mail.spots(area);
        let ends = |area: CGRect| area.origin.y + area.size.height;
        assert!(area.origin.y < cross.origin.y && ends(cross) <= text.origin.y && ends(text) <= send.origin.y && ends(send) < ends(area), "{cross:?} {text:?} {send:?}");
    }

    #[test]
    fn a_word_that_is_wider_than_the_line_breaks_inside() {
        assert_eq!(lines(&["ab ", "cdefghij kl"], 4.0), (vec![(0, 0, 0.0, "ab ".into()), (1, 1, 0.0, "cdef".into()), (1, 2, 0.0, "ghij ".into()), (1, 3, 0.0, "kl".into())], 4));
        // One letter goes on a line even where that is too narrow for it, or this would never end.
        assert_eq!(lines(&["\u{8a71}\u{3059}"], 0.5).1, 2);
    }
}
