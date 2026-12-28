//! One event, on a card beside it: when it is, who comes, and what the person can do with it. The colour of its calendar lies over the top like light.
use std::cell::RefCell;

use agenda::work::Ask;
use agenda::{Answer, Event, Guest, Wish, day};
use engine::when;
use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::{NSColor, NSFont, NSPopover, NSPopoverBehavior, NSTextField, NSView, NSViewController};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSRectEdge, NSSize, NSString};

use crate::button::{Button, Style};
use crate::draw::{Font, Pen, Theme, account, rect, rgb, rgba, themed};
use crate::forms::{Form, Page};
use crate::icons::{Icon, Icons};
use crate::recorder::{self, Offer};
use crate::{faces, plan, planner, with_window};

const WIDE: f64 = 360.0;
const LEFT: f64 = 20.0;
const ROOM: f64 = WIDE - 2.0 * LEFT;
/// What stands beside a small symbol begins here.
const IN: f64 = 46.0;
/// So far down the colour of the calendar shines.
const LIGHT: f64 = 150.0;
/// More people than this stand as faces beside each other until the person wants to see them one by one.
const FEW: usize = 3;
const FACE: f64 = 34.0;
const STEP: f64 = 28.0;
/// So many faces have room beside each other.
const FACES: usize = 8;
const ROW: f64 = 38.0;
/// And so many people under each other.
const MOST: usize = 14;
const YES: u32 = 0x2e_a0_66;
const MAYBE: u32 = 0xe8_8a_1c;
const NO: u32 = 0xe0_4b_45;

thread_local! {
    static OPEN: RefCell<Option<Retained<NSPopover>>> = const { RefCell::new(None) };
    /// The one that closed last. Its button is still at work when it goes, so it stays until the next one does.
    static GONE: RefCell<Option<Retained<NSPopover>>> = const { RefCell::new(None) };
}

pub fn close() {
    if let Some(open) = OPEN.take() {
        open.close();
        drop(GONE.replace(Some(open)));
    }
}

/// "Monday, 28 December, 14:00 – 14:30".
pub fn time(event: &Event) -> String {
    let (now, day) = (when::now(), when::on_which_day(event.start, when::now()));
    let last = event.end.max(event.start + 1) - 1;
    let same = when::midnight(event.start, 0) == when::midnight(last, 0);
    match (event.whole_day, same) {
        (true, true) => day,
        (true, false) => format!("{day} \u{2013} {}", when::on_which_day(last, now)),
        (false, true) => format!("{day}, {} \u{2013} {}", when::at(event.start), when::at(event.end)),
        (false, false) => format!("{day}, {} \u{2013} {}, {}", when::at(event.start), when::on_which_day(event.end, now), when::at(event.end)),
    }
}

/// Green, orange or red.
fn tint(said: Answer) -> u32 {
    match said { Answer::Yes => YES, Answer::Maybe => MAYBE, _ => NO }
}

/// What somebody has said, as a small round sign. On a ground of the same colour only the white in it is seen.
fn sign(pen: &Pen, t: &Theme, said: Answer, x: f64, y: f64, size: f64) {
    let area = rect(x, y, size, size);
    let icon: Option<fn(&Icons) -> &Icon> = match said {
        Answer::Open => return pen.border(area, size / 2.0, &t.faint),
        Answer::Yes => Some(|i| &i.check),
        Answer::Maybe => None,
        Answer::No => Some(|i| &i.close),
    };
    pen.disc(area, &rgb(tint(said)));
    match icon {
        Some(icon) => pen.icon(icon(&t.icons), x + size * 0.21, y + size * 0.21, size * 0.58, &t.on_accent),
        None => _ = pen.text(&t.tag, &t.on_accent, "?", x + (size - t.tag.width("?")) / 2.0, y, size, size),
    }
}

/// The face of a guest, or the first letter of their name.
fn face(pen: &Pen, t: &Theme, guest: &Guest, area: CGRect) {
    if let Some(face) = faces::guest(&guest.address) {
        return pen.face(&face, area, &t.line);
    }
    let name = day::called(guest);
    let (letter, colors) = engine::names::picture(&name, &guest.address);
    pen.gradient(area, colors.0, (colors.1, 1.0), true, false, 1.0);
    pen.text(&t.chosen, &t.on_accent, &letter, area.origin.x + (area.size.width - t.chosen.width(&letter)) / 2.0, area.origin.y, area.size.height, area.size.width);
}

/// One thing under the other.
struct Lines<'a> {
    form: Form<'a>,
    y: f64,
}

impl Lines<'_> {
    fn say(&mut self, words: &str, font: fn(&Theme) -> &Font, grey: bool, step: f64, most: usize) {
        let lines = themed(|t| Pen::lines(font(t), words, ROOM)).clamp(1, most);
        let area = rect(LEFT, self.y, ROOM, step * lines as f64);
        self.form.known(words, area);
        let words = words.to_string();
        self.form.paint(area, move |pen, t, area| pen.paragraph(font(t), if grey { &t.grey } else { &t.text }, &words, area.origin.x, area.origin.y, step, area.size.width, lines));
        self.y += area.size.height;
    }

    /// Words that the person may want to copy.
    fn plain(&mut self, words: &str, x: f64, most: isize) {
        let (mtm, wide) = (self.form.page.mtm(), WIDE - LEFT - x + 4.0);
        let label = NSTextField::wrappingLabelWithString(&NSString::from_str(words), mtm);
        label.setFont(Some(&NSFont::systemFontOfSize(13.0)));
        label.setTextColor(Some(&NSColor::labelColor()));
        label.setMaximumNumberOfLines(most);
        label.setPreferredMaxLayoutWidth(wide);
        let high = label.intrinsicContentSize().height.ceil();
        label.setFrame(rect(x - 2.0, self.y, wide, high));
        self.form.add(&label);
        self.y += high;
    }

    /// A button as wide as the card. It does its work and closes the card.
    fn press(&mut self, icon: (crate::button::Pick, f64), words: &str, style: Style, event: &Event, act: impl Fn(&Event) + 'static) {
        self.y += 16.0;
        let own = event.clone();
        let button = Button::new(self.form.page.mtm(), rect(LEFT, self.y, ROOM, 38.0), Some(icon), words, "", style, false, move || {
            act(&own);
            close();
        });
        self.form.add(&button);
        self.y += 38.0;
    }

    fn rule(&mut self) {
        self.y += 16.0;
        self.form.paint(rect(LEFT, self.y, ROOM, 1.0), |pen, t, area| pen.fill(area, &t.line));
        self.y += 15.0;
    }

    /// How far away it is, on a ground in the colour of its calendar, and what can be done with it as symbols at the right.
    fn top(&mut self, event: &Event, color: u32, may_write: bool) {
        let words = day::away(when::now(), event);
        let area = rect(LEFT, self.y, themed(|t| t.answer.width(&words)).ceil() + 40.0, 28.0);
        self.form.known(&words, area);
        self.form.paint(area, move |pen, t, area| {
            pen.round(area, 14.0, &rgba(color, if t.dark { 0.3 } else { 0.32 }));
            pen.disc(rect(area.origin.x + 11.0, area.origin.y + 10.0, 8.0, 8.0), &account(color, t.dark));
            pen.text(&t.answer, &t.text, &words, area.origin.x + 26.0, area.origin.y, 28.0, area.size.width);
        });
        let (mtm, y) = (self.form.page.mtm(), self.y + 14.0);
        let mut x = WIDE - LEFT - 9.0;
        if may_write && !event.is_veiled {
            let own = event.clone();
            self.form.add(&Button::icon(mtm, (x, y), |i| &i.trash, 16.0, if event.is_mine { "Delete\u{2026}" } else { "Remove\u{2026}" }, move || remove(&own)));
            x -= 34.0;
        }
        if may_write && event.may_change {
            let own = event.clone();
            self.form.add(&Button::icon(mtm, (x, y), |i| &i.pencil, 16.0, "Change\u{2026}", move || {
                close();
                plan::open(Wish::of(&own));
            }));
        }
        self.y += 28.0;
    }

    /// Who comes. A few stand under each other. More of them are faces beside each other, and a press shows each of them.
    fn people(&mut self, people: &[Guest], all: bool, turn: impl Fn() + 'static) {
        let coming = people.iter().filter(|guest| guest.said == Answer::Yes).count();
        let (words, missing) = (format!("{coming} of {} coming", people.len()), day::missing(people));
        let is_crowd = people.len() > FEW;
        let begins = self.y;
        if is_crowd && !all {
            let (faces, more) = if people.len() > FACES { (FACES - 1, people.len() - FACES + 1) } else { (people.len(), 0) };
            // Those who come stand first, and the others are pale. Who that is stands in words under them.
            let mut row: Vec<Guest> = people.to_vec();
            row.sort_by_key(|guest| guest.said != Answer::Yes);
            for (n, guest) in row.into_iter().take(faces).enumerate() {
                self.form.paint(rect(LEFT + n as f64 * STEP, self.y, FACE, FACE), move |pen, t, area| {
                    pen.disc(rect(area.origin.x - 2.0, area.origin.y - 2.0, FACE + 4.0, FACE + 4.0), &t.white);
                    face(pen, t, &guest, area);
                    if guest.said != Answer::Yes {
                        pen.disc(rect(area.origin.x - 0.5, area.origin.y - 0.5, FACE + 1.0, FACE + 1.0), &rgba(t.white_hex, 0.6));
                    }
                });
            }
            if more > 0 {
                self.form.paint(rect(LEFT + faces as f64 * STEP, self.y, FACE, FACE), move |pen, t, area| {
                    pen.disc(rect(area.origin.x - 2.0, area.origin.y - 2.0, FACE + 4.0, FACE + 4.0), &t.white);
                    pen.disc(area, &t.pill);
                    let words = format!("+{more}");
                    pen.text(&t.tag, &t.text, &words, area.origin.x + (FACE - t.tag.width(&words)) / 2.0, area.origin.y, FACE, FACE);
                });
            }
            self.y += FACE + 12.0;
        }
        let title = self.y;
        self.say(&words, |t| &t.label, false, 20.0, 1);
        if !missing.is_empty() {
            self.say(&missing, |t| &t.time, true, 17.0, 3);
        }
        if is_crowd {
            // The arrow stands at the end of the line that says how many come.
            self.form.paint(rect(LEFT, title, ROOM, 20.0), move |pen, t, area| {
                pen.icon(if all { &t.icons.up } else { &t.icons.below }, area.origin.x + ROOM - 14.0, area.origin.y + 3.0, 14.0, &t.grey);
            });
            self.form.hit(rect(LEFT - 8.0, begins - 8.0, ROOM + 16.0, self.y - begins + 14.0), 12.0, turn);
        }
        if is_crowd && !all {
            return;
        }
        self.y += 6.0;
        for guest in people.iter().take(MOST) {
            let (guest, row) = (guest.clone(), rect(LEFT, self.y, ROOM, ROW));
            let name = if guest.is_me { "You".to_string() } else { day::called(&guest) };
            let under = if guest.is_host { "Organiser".to_string() } else if guest.name.is_empty() && !guest.is_me { guest.address.clone() } else if guest.is_extra { "Optional".into() } else { String::new() };
            let said = match guest.said { Answer::Open => "no answer yet", Answer::Yes => "coming", Answer::Maybe => "maybe", Answer::No => "not coming" };
            self.form.known(&[&*name, &*under, said].into_iter().filter(|word| !word.is_empty()).collect::<Vec<_>>().join(", "), row);
            self.form.paint(row, move |pen, t, area| {
                let (x, y) = (area.origin.x, area.origin.y);
                face(pen, t, &guest, rect(x, y + 5.0, 28.0, 28.0));
                let used = pen.text(&t.side, &t.text, &name, x + 40.0, y, ROW, ROOM - 70.0);
                if ROOM - 80.0 - used > 60.0 {
                    pen.text(&t.time, &t.grey, &under, x + 48.0 + used, y + 0.5, ROW, ROOM - 80.0 - used);
                }
                sign(pen, t, guest.said, x + ROOM - 17.0, y + 11.0, 16.0);
            });
            self.y += ROW;
        }
        if people.len() > MOST {
            self.say(&format!("and {} more", people.len() - MOST), |t| &t.time, true, 20.0, 1);
        }
    }

    /// What the person says to it: three words on one ground, each with its sign. The one that counts is filled with its colour.
    fn answer(&mut self, event: &Event) {
        self.say(if event.said == Answer::Open { "Are you going?" } else { "Your answer" }, |t| &t.tag, event.said != Answer::Open, 18.0, 1);
        self.y += 4.0;
        self.form.paint(rect(LEFT, self.y, ROOM, 40.0), |pen, t, area| pen.round(area, 20.0, &t.pill));
        let wide = (ROOM - 6.0) / 3.0;
        for (n, (words, said)) in [("Going", Answer::Yes), ("Maybe", Answer::Maybe), ("Not going", Answer::No)].into_iter().enumerate() {
            let (own, is_on) = (event.clone(), event.said == said);
            let area = rect(LEFT + 3.0 + n as f64 * wide, self.y + 3.0, wide, 34.0);
            self.form.hit(area, 17.0, move || if !is_on { answer(&own, said) });
            self.form.known(&if is_on { format!("{words}, your answer") } else { words.to_string() }, area);
            self.form.paint(area, move |pen, t, area| {
                let (font, size) = (if is_on { &t.chosen } else { &t.side }, 15.0);
                let begins = area.origin.x + (area.size.width - size - 6.0 - font.width(words)) / 2.0;
                let color = tint(said);
                if is_on {
                    pen.shadowed(1.0, 4.0, &rgba(color, 0.4), || pen.round(area, 17.0, &rgb(color)));
                }
                sign(pen, t, said, begins, area.origin.y + (34.0 - size) / 2.0, size);
                pen.text(font, if is_on { &t.on_accent } else { &t.text }, words, begins + size + 6.0, area.origin.y, 34.0, area.size.width);
            });
        }
        self.y += 40.0;
    }
}

/// Puts everything on the page. Says how high it is.
fn fill(page: &Retained<Page>, event: &Event, color: u32, all: bool) -> f64 {
    let (book, now, named) = (planner::book(), when::now(), planner::named(event));
    let calendar = book.calendars.iter().find(|one| one.is(event));
    let may_write = calendar.is_some_and(|one| one.may_write);
    let mut lines = Lines { form: Form::new(page), y: 18.0 };
    lines.form.paint(rect(0.0, 0.0, WIDE, LIGHT), move |pen, t, area| pen.gradient(area, color, (color, 0.0), false, false, if t.dark { 0.26 } else { 0.34 }));
    lines.top(event, color, may_write);
    lines.y += 14.0;
    lines.say(&event.title, |t| &t.subject, false, 25.0, 4);
    lines.y += 5.0;
    lines.say(&time(event), |t| &t.side, false, 19.0, 3);
    // Whose calendar it is only says something where there are several.
    let whose = calendar.filter(|one| !one.is_main || book.accounts().len() > 1).map(|one| one.name.clone());
    let host = (!event.is_mine && !event.host.is_empty() && !event.is_veiled).then(|| format!("From {}", named.host));
    let more: Vec<String> = [host, (!event.series.is_empty()).then(|| "Repeats".to_string()), whose].into_iter().flatten().collect();
    if !more.is_empty() {
        lines.say(&more.join(" \u{b7} "), |t| &t.side, true, 19.0, 2);
    }
    let offer = recorder::offer(event);
    if offer == Offer::Runs {
        lines.y += 12.0;
        lines.say("Mailwoot is recording this call", |t| &t.side, true, 19.0, 1);
    }
    if offer == Offer::Here {
        lines.press((|i| &i.record, 17.0), "Record This Call", Style::Full, event, recorder::here);
    }
    if !event.call.is_empty() && event.end > now.saturating_sub(3600) {
        let kind = day::place(event);
        let words = format!("Join {}", if kind == "Video call" { "Video Call" } else { &kind });
        if offer == Offer::Join {
            // Whoever goes there from here says at once whether it is recorded, and nobody asks them later.
            lines.press((|i| &i.call, 17.0), "Join and Record", Style::Full, event, |event| recorder::join(event, true));
            lines.y -= 8.0;
            lines.press((|i| &i.call, 17.0), "Join Without Recording", Style::Framed, event, |event| recorder::join(event, false));
        } else {
            // It only calls for a press when it is time.
            let is_main = offer == Offer::Nothing && event.start < now + 3600;
            if offer == Offer::Here {
                lines.y -= 8.0;
            }
            lines.press((|i| &i.call, 17.0), &words, if is_main { Style::Full } else { Style::Framed }, event, planner::join);
        }
    }
    if !event.place.is_empty() {
        lines.y += 14.0;
        lines.form.paint(rect(LEFT, lines.y, 18.0, 18.0), |pen, t, area| pen.icon(&t.icons.place, area.origin.x, area.origin.y - 1.0, 17.0, &t.grey));
        lines.plain(&event.place, IN, 3);
    }
    // Whoever has asked for it stands first, and the person after them.
    let mut people: Vec<Guest> = named.guests.iter().filter(|guest| !guest.is_room).cloned().collect();
    people.sort_by_key(|guest| (!guest.is_host, !guest.is_me));
    if !people.is_empty() {
        lines.rule();
        let (own, event) = (page.retain(), event.clone());
        lines.people(&people, all, move || {
            own.clear();
            let high = fill(&own, &event, color, !all);
            OPEN.with_borrow(|open| if let Some(open) = open { open.setContentSize(NSSize::new(WIDE, high)) });
            own.setFrameSize(NSSize::new(WIDE, high));
            own.setNeedsDisplay(true);
        });
    }
    let about = day::tidy(&event.about);
    if !about.is_empty() {
        lines.rule();
        lines.plain(&about, LEFT, 8);
    }
    if may_write && !event.is_mine && event.guests.iter().any(|guest| guest.is_me) {
        lines.rule();
        lines.answer(event);
    }
    lines.y + 20.0
}

pub fn show(event: &Event, color: u32, area: CGRect, of: &NSView) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    close();
    let page = Page::new(mtm, WIDE);
    let high = fill(&page, event, color, false);
    page.setFrameSize(NSSize::new(WIDE, high));
    page.on_escape(close);
    page.in_card();
    let keeper = NSViewController::new(mtm);
    keeper.setView(&page);
    let popover = NSPopover::new(mtm);
    popover.setBehavior(NSPopoverBehavior::Transient);
    popover.setContentSize(NSSize::new(WIDE, high));
    popover.setContentViewController(Some(&keeper));
    popover.showRelativeToRect_ofView_preferredEdge(area, of, NSRectEdge::MaxX);
    OPEN.set(Some(popover));
}

/// Trial only: a click on these words of the open card.
pub fn choose(words: &str) {
    let page = OPEN.with_borrow(|open| open.as_ref().and_then(|open| open.contentViewController())).map(|keeper| keeper.view());
    page.and_then(|page| page.downcast::<Page>().ok()).inspect(|page| page.choose(words));
}

pub fn is_open() -> bool {
    OPEN.with_borrow(|open| open.as_ref().is_some_and(|open| open.isShown()))
}

/// Pictures of people came.
pub fn faced() {
    OPEN.with_borrow(|open| if let Some(page) = open.as_ref().filter(|open| open.isShown()).and_then(|open| open.contentViewController()) { page.view().setNeedsDisplay(true) });
}

/// Closes the card and gives the keys back to the window, so that a question hangs there and not on the card that goes.
fn leave() {
    close();
    with_window(|w| w.window.makeKeyWindow());
}

pub fn answer(event: &Event, said: Answer) {
    leave();
    let event = Box::new(event.clone());
    if event.series.is_empty() {
        return planner::ask(Ask::Answer { event, said, all: false });
    }
    let word = match said { Answer::Yes => "Accept", Answer::Maybe => "Say maybe to", _ => "Decline" };
    crate::ask(&format!("{word} only this one, or all of them?"), "This event repeats. The host hears your answer.", &["Only This One".into(), "All of Them".into()], move |n| {
        planner::ask(Ask::Answer { event: event.clone(), said, all: n == 1 });
    });
}

pub fn remove(event: &Event) {
    leave();
    let guests = event.others().filter(|guest| !guest.is_room).count();
    let about = match (event.is_mine, guests) {
        (true, 0) => "This cannot be undone.".to_string(),
        (true, 1) => "Its guest gets an email that it does not take place. This cannot be undone.".into(),
        (true, n) => format!("Its {n} guests get an email that it does not take place. This cannot be undone."),
        (false, _) => "It leaves your calendar and stays in those of the others.".into(),
    };
    let (word, event) = (if event.is_mine { "Delete" } else { "Remove" }, Box::new(event.clone()));
    let buttons = if event.series.is_empty() { vec![format!("{word} Event")] } else { vec!["Only This One".into(), "All of Them".into()] };
    crate::ask(&format!("{word} \u{201c}{}\u{201d}?", event.title), &about, &buttons, move |n| planner::ask(Ask::Remove { event: event.clone(), all: n == 1 }));
}
