//! One event, on a card beside it: when and where it is, who comes, and what the person can do with it.
use std::cell::RefCell;

use agenda::work::Ask;
use agenda::{Answer, Event, Wish};
use engine::when;
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSColor, NSFont, NSPopover, NSPopoverBehavior, NSTextField, NSView, NSViewController};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSRectEdge, NSSize, NSString};

use crate::button::{Button, Style};
use crate::draw::{Font, Pen, Theme, account, rect, themed};
use crate::forms::{Form, Page};
use crate::{plan, planner, with_window};

const WIDE: f64 = 340.0;
const LEFT: f64 = 18.0;
/// The words begin behind the dot with the colour of the calendar.
const IN: f64 = 38.0;
const GUESTS: usize = 8;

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

/// Lines of text under each other.
struct Lines<'a> {
    form: Form<'a>,
    y: f64,
}

impl Lines<'_> {
    fn say(&mut self, words: &str, font: fn(&Theme) -> &Font, grey: bool, step: f64, most: usize) {
        let wide = WIDE - IN - LEFT;
        let lines = themed(|t| Pen::lines(font(t), words, wide)).clamp(1, most);
        let area = rect(IN, self.y, wide, step * lines as f64);
        self.form.known(words, area);
        let words = words.to_string();
        self.form.paint(area, move |pen, t, area| pen.paragraph(font(t), if grey { &t.grey } else { &t.text }, &words, area.origin.x, area.origin.y, step, area.size.width, lines));
        self.y += area.size.height;
    }

    /// Words that the person may want to copy.
    fn plain(&mut self, mtm: MainThreadMarker, words: &str, most: isize) {
        let label = NSTextField::wrappingLabelWithString(&NSString::from_str(words), mtm);
        label.setFont(Some(&NSFont::systemFontOfSize(13.0)));
        label.setTextColor(Some(&NSColor::labelColor()));
        label.setMaximumNumberOfLines(most);
        label.setPreferredMaxLayoutWidth(WIDE - IN - LEFT + 4.0);
        let high = label.intrinsicContentSize().height.ceil();
        label.setFrame(rect(IN - 2.0, self.y, WIDE - IN - LEFT + 4.0, high));
        self.form.add(&label);
        self.y += high;
    }

    /// Buttons beside each other. The words of the chosen one stand on the accent colour.
    fn buttons(&mut self, mtm: MainThreadMarker, x: f64, all: Vec<(&str, bool, Box<dyn Fn()>)>) {
        let mut x = x;
        for (words, main, act) in all {
            let button = Button::new(mtm, rect(0.0, 0.0, 80.0, 28.0), None, words, "", if main { Style::Full } else { Style::Framed }, false, act);
            let wide = button.room();
            button.setFrame(rect(x, self.y, wide, 28.0));
            self.form.add(&button);
            x += wide + 8.0;
        }
        self.y += 28.0;
    }
}

pub fn show(event: &Event, color: u32, area: CGRect, of: &NSView) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    close();
    let page = Page::new(mtm, WIDE);
    let (book, now, named) = (planner::book(), when::now(), planner::named(event));
    let calendar = book.calendars.iter().find(|one| one.is(event));
    let mut lines = Lines { form: Form::new(&page), y: 16.0 };
    lines.form.paint(rect(LEFT, 21.0, 11.0, 11.0), move |pen, t, area| pen.round(area, 3.5, &account(color, t.dark)));
    lines.say(&event.title, |t| &t.said, false, 20.0, 4);
    lines.y += 4.0;
    lines.say(&time(event), |t| &t.note, false, 18.0, 3);
    let name = calendar.map(|one| one.name.as_str()).unwrap_or_default();
    let host = if event.is_mine || event.host.is_empty() || event.is_veiled { String::new() } else { format!(", from {}", named.host) };
    lines.say(&format!("{name}{host}{}", if event.series.is_empty() { "" } else { ". Repeats" }), |t| &t.note, true, 18.0, 2);
    if !event.call.is_empty() && event.end > now.saturating_sub(3600) {
        lines.y += 12.0;
        let one = event.clone();
        lines.buttons(mtm, IN, vec![("Join Video Call", true, Box::new(move || {
            planner::join(&one);
            close();
        }))]);
    }
    if !event.place.is_empty() {
        lines.y += 12.0;
        lines.plain(mtm, &event.place, 3);
    }
    let people: Vec<_> = named.guests.iter().filter(|guest| !guest.is_room).collect();
    if !people.is_empty() {
        lines.y += 12.0;
        let coming = people.iter().filter(|guest| guest.said == Answer::Yes).count();
        lines.say(&format!("{} {}, {coming} coming", people.len(), if people.len() == 1 { "guest" } else { "guests" }), |t| &t.label, false, 20.0, 1);
        for guest in people.iter().take(GUESTS) {
            let said = match guest.said { Answer::Open => "\u{2013}", Answer::Yes => "Yes", Answer::Maybe => "Maybe", Answer::No => "No" };
            let (name, y) = (if guest.is_me { "You".to_string() } else { guest.shown().to_string() }, lines.y);
            let row = rect(IN, y, WIDE - IN - LEFT, 20.0);
            lines.form.known(&format!("{name}, {}", if guest.said == Answer::Open { "no answer yet" } else { said }), row);
            lines.form.paint(row, move |pen, t, area| {
                let wide = pen.text_right(&t.note, &t.grey, said, area.origin.x + area.size.width, area.origin.y, 20.0);
                pen.text(&t.note, &t.text, &name, area.origin.x, area.origin.y, 20.0, area.size.width - wide - 10.0);
            });
            lines.y += 20.0;
        }
        if people.len() > GUESTS {
            lines.say(&format!("and {} more", people.len() - GUESTS), |t| &t.note, true, 20.0, 1);
        }
    }
    if !event.about.trim().is_empty() {
        lines.y += 12.0;
        lines.plain(mtm, event.about.trim(), 10);
    }
    let may_write = calendar.is_some_and(|one| one.may_write);
    if may_write && !event.is_mine && event.guests.iter().any(|guest| guest.is_me) {
        lines.y += 16.0;
        let all = [("Accept", Answer::Yes), ("Maybe", Answer::Maybe), ("Decline", Answer::No)];
        lines.buttons(mtm, IN, all.into_iter().map(|(words, said)| {
            let event = event.clone();
            (words, event.said == said, Box::new(move || answer(&event, said)) as Box<dyn Fn()>)
        }).collect());
    }
    if may_write && !event.is_veiled {
        lines.y += 12.0;
        let mut all: Vec<(&str, bool, Box<dyn Fn()>)> = vec![];
        if event.may_change {
            let event = event.clone();
            all.push(("Change\u{2026}", false, Box::new(move || {
                close();
                plan::open(Wish::of(&event));
            })));
        }
        let event = event.clone();
        all.push((if event.is_mine { "Delete\u{2026}" } else { "Remove\u{2026}" }, false, Box::new(move || remove(&event))));
        lines.buttons(mtm, IN, all);
    }
    let high = lines.y + 18.0;
    page.setFrameSize(NSSize::new(WIDE, high));
    page.on_escape(close);
    let keeper = NSViewController::new(mtm);
    keeper.setView(&page);
    let popover = NSPopover::new(mtm);
    popover.setBehavior(NSPopoverBehavior::Transient);
    popover.setContentSize(NSSize::new(WIDE, high));
    popover.setContentViewController(Some(&keeper));
    popover.showRelativeToRect_ofView_preferredEdge(area, of, NSRectEdge::MaxX);
    OPEN.set(Some(popover));
}

/// Closes the card and gives the keys back to the window, so that a question hangs there and not on the card that goes.
fn leave() {
    close();
    with_window(|w| w.window.makeKeyWindow());
}

fn answer(event: &Event, said: Answer) {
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

fn remove(event: &Event) {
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
