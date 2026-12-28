//! How Follow Up looks: who owes an answer, the longest first, each on one line. The nudge unfolds right under it.
use engine::when;

use super::{later_menu, open, placed, read_all, send, stop, write_box};
use crate::calls::page::{Ink, capsule, capsule_wide, card, ink, line, link, lit, looks, width};
use crate::client::{face, text};
use crate::draw::{Pen, rect, rgba};
use crate::forms::{Form, Page};
use crate::look::{ROUND, SIDE, TOP};
use crate::mails::Told;
use crate::needs::page::{clear, plural, section, sheet_high};

const ROW: f64 = 54.0;
const FACE: f64 = 34.0;
/// Where the words of a line begin.
const WORDS: f64 = 58.0;
/// Where there is less room than this a line has no columns.
const COLUMNS: f64 = 700.0;
/// Nobody reads a nudge in lines that are longer than this.
const WIDEST: f64 = 720.0;
/// So many lines of the mail stand over the nudge. The rest is one press away.
const LINES: usize = 4;
/// From so many days on a wait is a long one.
const LONG: u32 = 8;

/// Somebody who owes the person an answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub told: Told,
    pub firm: String,
    /// The person wrote last. Otherwise the other one did, and has promised something.
    pub is_mine: bool,
    /// When a nudge will be ready that the person has asked for, and how many were sent.
    pub planned: String,
    pub sent: usize,
}

/// What unfolds under the one that is open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Opened {
    pub mail: u32,
    /// What was written last, in one piece.
    pub words: String,
    /// What the text of the nudge is, and what there is to say about it.
    pub text: String,
    pub says: &'static str,
}

#[derive(Clone, Debug, Default)]
pub struct Whole {
    pub now: u32,
    pub items: Vec<Item>,
    /// How many there are, also those that are not here.
    pub total: usize,
    pub opened: Option<Opened>,
}

/// How many midnights lie between.
fn days(since: u32, now: u32) -> u32 {
    (when::midnight(now, 0).saturating_sub(when::midnight(since, 0)) + 43_200) / 86_400
}

fn ago(since: u32, now: u32) -> String {
    match days(since, now) {
        0 => "today".into(),
        1 => "yesterday".into(),
        n => format!("{n} days ago"),
    }
}

fn about(total: usize) -> String {
    // With nobody on it, the page says so in its middle.
    if total == 0 { String::new() } else { plural(total, "person owes you an answer", "people owe you an answer") }
}

/// The company and what is planned, as one line under the name.
fn under(firm: &str, planned: &str) -> String {
    match (firm, planned) {
        ("", only) | (only, "") => only.into(),
        (firm, planned) => format!("{firm}, {}", planned.replacen(['A', 'N'], &planned[..1].to_lowercase(), 1)),
    }
}

/// Puts it all on the page.
pub fn fill(page: &Page, of: &Whole) {
    let form = Form::new(page);
    let room = (page.frame().size.width - 2.0 * SIDE).max(200.0);
    line(&form, |l| &l.head, Ink::Dark, "Follow Up", rect(SIDE, TOP, room, 32.0));
    line(&form, |l| &l.plain, Ink::Grey, &about(of.total), rect(SIDE, TOP + 35.0, room, 18.0));
    let mut y = TOP + 77.0;
    if of.items.is_empty() {
        return page.end(clear(&form, y, room, ["Nothing to follow up", "Nobody owes you an answer."]) + SIDE);
    }
    let (long, week): (Vec<&Item>, Vec<&Item>) = of.items.iter().partition(|one| days(one.told.date, of.now) >= LONG);
    for (name, mine) in [("More than a week", long), ("This week", week)] {
        if mine.is_empty() {
            continue;
        }
        page.part(name);
        section(&form, name, &mine.len().to_string(), SIDE, y, room);
        y += 30.0;
        for one in mine {
            y = row(&form, of, one, SIDE - 10.0, y, room + 20.0);
        }
        y += 18.0;
    }
    let left = of.total.saturating_sub(of.items.len());
    if left > 0 {
        page.part("more");
        line(&form, |l| &l.plain, Ink::Grey, &format!("and {left} more, which come up as you go"), rect(SIDE, y, room, 20.0));
        y += 26.0;
    }
    page.end(y + SIDE);
}

/// One of them on a line, and under it the nudge where it is open.
fn row(form: &Form, of: &Whole, item: &Item, x: f64, y: f64, wide: f64) -> f64 {
    let (mail, told) = (item.told.mail, &item.told);
    let opened = of.opened.as_ref().filter(|opened| opened.mail == mail);
    form.page.part(&format!("row {mail}"));
    let inner = (wide - WORDS - 18.0).min(WIDEST);
    // The ground lies under everything else, and how high it is comes out first.
    let end = y + ROW + opened.map_or(0.0, |opened| within(None, of, item, opened, x + WORDS, y + ROW, inner) + 18.0);
    if opened.is_some() {
        form.paint(rect(x, y, wide, end - y), |pen, t, area| pen.round(area, ROUND, &card(t)));
    }
    face(form, &told.name, &told.address, told.trusted, rect(x + 10.0, y + (ROW - FACE) / 2.0, FACE, FACE));
    let (left, is_open) = (x + WORDS, opened.is_some());
    let arrow = x + wide - 24.0;
    form.paint(rect(arrow, y + ROW / 2.0 - 7.0, 14.0, 14.0), move |pen, t, area| pen.icon(if is_open { &t.icons.below } else { &t.icons.next }, area.origin.x, area.origin.y, 14.0, &ink(t, Ink::Grey)));
    let since = ago(told.date, of.now);
    let long = width(|l| &l.plain, &since);
    let right = arrow - 14.0 - long;
    line(form, |l| &l.plain, Ink::Grey, &since, rect(right, y, long + 2.0, ROW));
    let under = under(&item.firm, &item.planned);
    if wide >= COLUMNS {
        let name = (wide * 0.24).clamp(150.0, 240.0);
        // Who belongs to no company stands in the middle of the line.
        let top = if under.is_empty() { y + (ROW - 18.0) / 2.0 } else { y + 9.0 };
        line(form, |l| &l.name, Ink::Dark, &told.name, rect(left, top, name, 18.0));
        line(form, |l| &l.small, Ink::Grey, &under, rect(left, y + 27.0, name, 17.0));
        let says = left + name + 16.0;
        line(form, if is_open { |l| &l.name } else { |l| &l.said }, Ink::Dark, &told.words, rect(says, y, right - 16.0 - says, ROW));
    } else {
        let room = right - 14.0 - left;
        let used = line(form, |l| &l.name, Ink::Dark, &told.name, rect(left, y + 9.0, room, 18.0));
        if room - used > 70.0 {
            line(form, |l| &l.small, Ink::Grey, &under, rect(left + used + 9.0, y + 9.5, room - used - 9.0, 18.0));
        }
        line(form, |l| &l.plain, Ink::Dark, &told.words, rect(left, y + 27.0, room, 18.0));
    }
    if let Some(opened) = opened {
        form.page.part(&format!("open {mail}"));
        within(Some(form), of, item, opened, left, y + ROW, inner);
    }
    form.hit(rect(x, y, wide, ROW), ROUND, move || open(mail));
    placed(mail, rect(x, y - 30.0, wide, end - y + 50.0));
    end + if is_open { 8.0 } else { 0.0 }
}

/// What was written last, the nudge, and what can be done with it. Without a page it only says how high that is.
fn within(form: Option<&Form>, of: &Whole, item: &Item, opened: &Opened, x: f64, top: f64, room: f64) -> f64 {
    let mail = item.told.mail;
    let since = ago(item.told.date, of.now);
    let said = if item.is_mine { format!("You wrote {since}") } else { format!("{} wrote {since}", item.told.name) };
    let said = if opened.words.is_empty() { format!("{said}.") } else { format!("{said}: \u{201c}{}\u{201d}", opened.words) };
    let lines = looks(|l| Pen::lines(&l.plain, &said, room)).clamp(1, LINES);
    let high = 19.0 * lines as f64;
    let writes = sheet_high(&opened.text, room);
    let y = top + 4.0;
    let end = 4.0 + high + 6.0 + 28.0 + 12.0 + 24.0 + 8.0 + writes + 14.0 + 38.0;
    let Some(form) = form else { return end };
    text(form, rect(x, y, room, high), &said, move |pen, t, area, words| looks(|l| pen.paragraph(&l.plain, &ink(t, Ink::Grey), words, area.origin.x, area.origin.y, 19.0, area.size.width, lines)));
    let y = y + high + 6.0;
    link(form, x - 8.0, y, "Open the conversation", move || read_all(mail));
    let y = y + 28.0 + 12.0;
    let used = line(form, |l| &l.strong, Ink::Dark, "Your nudge", rect(x, y, room, 24.0));
    let long = width(|l| &l.plain, opened.says).min(room - used - 24.0);
    line(form, |l| &l.plain, Ink::Grey, opened.says, rect(x + room - long - 4.0, y, long + 2.0, 24.0));
    let y = y + 24.0 + 8.0;
    form.paint(rect(x, y, room, writes), |pen, t, area| if t.dark { pen.round(area, 14.0, &rgba(0xffffff, 0.07)) } else { pen.round(area, 14.0, &lit(t)) });
    write_box(form, mail, &opened.text, rect(x + 12.0, y + 12.0, room - 20.0, writes - 20.0));
    let y = y + writes + 14.0;
    let mut at = x;
    let mut place = |words: &str, is_main: bool| {
        let wide = capsule_wide(words, if is_main { 22.0 } else { 14.0 }, is_main.then_some(|i| &i.sent));
        let area = rect(at, y, wide, 38.0);
        at += wide + 8.0;
        area
    };
    let (sends, late, stops) = (place("Send", true), place("Later", false), place("Stop waiting", false));
    capsule(form, sends, Some(|i| &i.sent), "Send", true, move || send(mail));
    capsule(form, late, None, "Later", false, move || later_menu(mail, (late.origin.x, late.origin.y + 44.0)));
    capsule(form, stops, None, "Stop waiting", false, move || stop(mail));
    end
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_is_planned_after_the_company() {
        assert_eq!([under("", ""), under("Whitlock", ""), under("", "A nudge is ready")], ["", "Whitlock", "A nudge is ready"]);
        assert_eq!([under("Whitlock", "Nudge tomorrow"), under("Whitlock", "A nudge is ready")], ["Whitlock, nudge tomorrow", "Whitlock, a nudge is ready"]);
    }

    #[test]
    fn counts_the_days_by_the_calendar() {
        let now = when::midnight(1_798_416_000, 0) + 9 * 3_600;
        let at = |days: i32, hour: u32| ago(when::midnight(now, days) + hour * 3_600, now);
        assert_eq!([at(0, 8), at(1, 23), at(2, 1), at(12, 12)], ["today", "yesterday", "2 days ago", "12 days ago"]);
        assert_eq!([about(0), about(1), about(3)], ["", "1 person owes you an answer", "3 people owe you an answer"]);
    }
}
