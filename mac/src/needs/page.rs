//! How Needs You looks: the answers laid between the meetings of today, or the people at the left and the open answer beside them. Either way the mail and the answer to it unfold right here. Under both stands
//! one line about what can leave the Inbox, and behind it the page to look through that.
use agent::needs::{Note, Wants};
use agent::rest::Rest;
use agent::slots::{self, Job, Pace, Step};
use agenda::day;
use engine::papers::Kind;
use engine::when;
use objc2_core_foundation::CGRect;

use super::{act, archive, done, later_menu, look_through, open, pick_time, placed, read_all, see_file, send, show_as, sort, stop_sort, tick_all, tick_one, unfold, use_way, window, write_box, writes};
use crate::button::Pick;
use crate::calls::page::{Ink, button, capsule, capsule_wide, card, chip, chip_wide, ink, line, lit, link, looks, on_day, paragraph, star, width};
use crate::client::{face, text};
use crate::draw::{Pen, rect, rgb, rgba};
use crate::forms::{Form, Page};
use crate::look::{HIGH, ROUND, SIDE, Stand, TOP, Tile, hair, pill, pill_wide, stand, views, views_wide};
use crate::mails::Told;
use crate::spark::{self, Play};

const VIEWS: [(Pick, &str); 2] = [(|i| &i.today, "By time"), (|i| &i.sidebar, "Side by side")];
/// The hours, the line beside them, and where the answers begin.
const CLOCK: f64 = 48.0;
const RAIL: f64 = 96.0;
const DAY: f64 = 116.0;
const ROW: f64 = 54.0;
const FACE: f64 = 34.0;
const CHIP: f64 = 32.0;
/// Where there is less room than this for the answers, a row has two lines and no columns.
const COLUMNS: f64 = 800.0;
/// And where there is less than this, the answer stands under the mail.
const BESIDE: f64 = 640.0;
/// The list at the left of the second view.
pub const LIST: f64 = 312.0;
pub const FOOT: f64 = 56.0;
/// The title over the list and the answer beside it.
pub const HEAD: f64 = 94.0;
/// So many lines of a mail are read here. The rest is one press away.
const LINES: usize = 26;
/// So many lines of a batch are shown.
const MOST: usize = 60;
const BATCH: f64 = 66.0;
const ONE: f64 = 34.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Time,
    Side,
}

impl View {
    pub const ALL: [Self; 2] = [Self::Time, Self::Side];
}

/// Somebody who waits for an answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub told: Told,
    pub firm: String,
    pub subject: String,
    pub note: Note,
    /// An agent has read it, and the note is what it said.
    pub is_known: bool,
    pub files: Vec<(usize, Tile)>,
}

impl Item {
    /// What nobody has said is a guess: an answer that is written takes a moment to read, and any other one some sentences.
    pub fn job(&self) -> Job {
        let minutes = match self.note.minutes { 0 if self.told.ready => 2, 0 => 5, minutes => minutes };
        Job { by: self.note.by, since: self.told.date, minutes, is_known: self.is_known }
    }
}

/// What stands beside the mail that is open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Opened {
    pub mail: u32,
    /// What they wrote, or nothing while it is on its way.
    pub words: Option<String>,
    /// What the text of the answer is, and what there is to say about it.
    pub text: String,
    pub says: String,
    pub is_open: bool,
    /// Times when the person is free, and which of them they have chosen.
    pub times: Vec<(u32, bool)>,
    /// Claude writes this answer now, or could.
    pub is_writing: bool,
    pub can_write: bool,
}

/// What stands in the calendar today: from when till when, how it is called, and whether it is a call.
pub type Meeting = (u32, u32, String, bool);

#[derive(Clone, Debug, Default)]
pub struct Whole {
    pub now: u32,
    /// The most urgent first.
    pub items: Vec<Item>,
    /// How many there are, also those that are not here.
    pub total: usize,
    pub view: View,
    pub opened: Option<Opened>,
    /// Of how many of them nobody has said anything, and how many of those Claude has read by now.
    pub unread: usize,
    pub reading: Option<(usize, usize)>,
    pub is_let_in: bool,
    pub meetings: Vec<Meeting>,
    pub ends: u32,
}

/// Mail of one kind that can leave the Inbox.
#[derive(Clone, Debug)]
pub struct Batch {
    pub rest: Rest,
    pub title: &'static str,
    pub who: String,
    pub look: (Pick, u32),
    /// The first of them, if the batch is open.
    pub rows: Vec<(Told, bool)>,
    pub count: usize,
    pub goes: usize,
    pub is_open: bool,
}

pub fn count(n: usize) -> String {
    crate::grouped(n as u64)
}

pub fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{} {many}", count(n)) }
}

/// "11 people wait for you. 4 answers are written and ready to check."
fn about(of: &Whole) -> String {
    let ready = of.items.iter().filter(|one| one.told.ready).count();
    let wait = match of.total { 0 => return "Nobody waits for you.".into(), n => plural(n, "person waits for you.", "people wait for you.") };
    match ready { 0 => wait, 1 => format!("{wait} 1 answer is written and ready to check."), n => format!("{wait} {n} answers are written and ready to check.") }
}

/// Until when it is wanted, or since when they wait, and whether that is a day that counts.
pub fn due(item: &Item, now: u32) -> (String, bool) {
    let (by, since) = (item.note.by, item.told.date);
    let words = match by {
        0 => {
            let days = now.saturating_sub(since) / 86_400;
            let day = on_day(since, now);
            return (match &*day { _ if days >= 7 => format!("Waiting {days} days"), "Today" => "Since today".into(), "Yesterday" => "Since yesterday".into(), day => format!("Since {day}") }, false);
        }
        by if by < when::midnight(now, 0) => format!("Was due {}", match &*on_day(by, now) { "Yesterday" => "yesterday", day => day }),
        by if by < when::midnight(now, -1) => "Today".into(),
        by if by < when::midnight(now, -2) => "Tomorrow".into(),
        by if by < when::midnight(now, -7) => format!("By {}", when::DAYS[when::weekday(by)]),
        by => format!("By {}", when::short(by)),
    };
    (words, true)
}

/// "5 minutes, and you have 18".
fn room_for(jobs: &[Job], from: u32, till: u32) -> String {
    let needs: u32 = jobs.iter().map(|job| job.minutes).sum();
    let words = if needs == 1 { "1 minute".to_string() } else { format!("{needs} minutes") };
    match (till - from) / 60 {
        0 => words,
        has if has >= 120 => format!("{words}, and you have {} hours", has / 60),
        has => format!("{words}, and you have {has}"),
    }
}

/// The title of the page, what it is about, and the ways to see it. Gives where the page goes on.
fn head(form: &Form, of: &Whole, room: f64) -> f64 {
    let views_room = views_wide(&VIEWS);
    let is_beside = room > views_room + 300.0;
    let left = if is_beside { room - views_room - 24.0 } else { room };
    line(form, |l| &l.head, Ink::Dark, "Needs You", rect(SIDE, TOP, left, 32.0));
    let high = paragraph(form, |l| &l.plain, Ink::Grey, &about(of), SIDE, TOP + 35.0, 18.0, left);
    let y = if is_beside { TOP + 8.0 } else { TOP + 35.0 + high + 12.0 };
    views(form, if is_beside { SIDE + room - views_room } else { SIDE }, y, &VIEWS, of.view as usize, |n| show_as(View::ALL[n]));
    if is_beside { TOP + 35.0 + high.max(18.0) + 24.0 } else { y + HIGH + 24.0 }
}

/// The same over both parts of the second view, where it stays while they scroll.
pub fn top(page: &Page, of: &Whole) {
    let form = Form::new(page);
    let wide = page.frame().size.width;
    head(&form, of, wide - 2.0 * SIDE);
    form.paint(rect(0.0, HEAD - 1.0, wide, 1.0), |pen, t, area| pen.fill(area, &hair(t)));
    page.end(HEAD);
}

/// What nobody has read yet has no day and no reason, so Claude can read it. While it does, this says how far it is.
fn unread(form: &Form, of: &Whole, x: f64, y: f64, room: f64) -> f64 {
    if of.unread == 0 && of.reading.is_none() {
        return y;
    }
    form.page.part("unread");
    let (words, name, icon): (String, &str, Option<Pick>) = match of.reading {
        Some((_, 0)) => ("Claude is reading. You can go on working.".into(), "Stop", None),
        Some((done, all)) => (format!("Claude has read {} of {}. You can go on working.", count(done), count(all)), "Stop", None),
        None if of.is_let_in => (format!("Claude has not read {} of these yet, so their days and minutes are a guess. They go to Anthropic for that.", count(of.unread)), "Sort with Claude", None),
        None => (format!("Nobody has read {} of these yet, so their days and minutes are a guess. Claude can, once you turn it on in its panel.", count(of.unread)), "Open Claude", None),
    };
    let wide = capsule_wide(name, 16.0, icon);
    let inner = room - 48.0 - wide - 24.0;
    let lines = looks(|l| Pen::lines(&l.plain, &words, inner)).max(1) as f64;
    let high = (19.0 * lines + 24.0).max(50.0);
    form.paint(rect(x, y, room, high), |pen, t, area| spark::wash(pen, area, ROUND, if t.dark { 0.16 } else { 0.12 }));
    star(form, x + 16.0, y + (high - 18.0) / 2.0, 18.0, if of.reading.is_some() { Play::Reads } else { Play::Writes });
    paragraph(form, |l| &l.plain, Ink::Dark, &words, x + 46.0, y + (high - 19.0 * lines) / 2.0, 19.0, inner);
    let area = rect(x + room - wide - 12.0, y + (high - CHIP) / 2.0, wide, CHIP);
    match of.reading {
        Some(_) => capsule(form, area, icon, name, false, stop_sort),
        None => capsule(form, area, icon, name, false, sort),
    }
    y + high + 20.0
}

/// Puts it all on the page. In the second view it is only what stands at the left.
pub fn fill(page: &Page, of: &Whole, is_beside: bool) {
    let form = Form::new(page);
    if is_beside {
        return list(&form, of);
    }
    let room = (page.frame().size.width - 2.0 * SIDE).max(200.0);
    let y = head(&form, of, room);
    let y = unread(&form, of, SIDE, y, room);
    let y = if of.items.is_empty() { clear(&form, y, room, CLEAR) } else if of.view == View::Time { by_time(&form, of, y, room) } else { by_pace(&form, of, y, room) };
    page.end(y + SIDE);
}

const CLEAR: [&str; 2] = ["Today is clear", "Nobody waits for an answer from you."];

/// Nothing is left on a page like this one.
pub fn clear(form: &Form, y: f64, room: f64, says: [&str; 2]) -> f64 {
    form.page.part("clear");
    form.paint(rect(SIDE + room / 2.0 - 24.0, y + 60.0, 48.0, 48.0), |pen, t, area| {
        pen.disc(area, &Stand::Good.ground(t));
        pen.icon(&t.icons.check, area.origin.x + 13.0, area.origin.y + 13.0, 22.0, &Stand::Good.ink(t));
    });
    for (words, top, high, is_head) in [(says[0], 122.0, 26.0, true), (says[1], 150.0, 20.0, false)] {
        let wide = width(if is_head { |l| &l.title } else { |l| &l.said }, words) + 2.0;
        line(form, if is_head { |l| &l.title } else { |l| &l.said }, if is_head { Ink::Dark } else { Ink::Grey }, words, rect(SIDE + (room - wide) / 2.0, y + top, wide, high));
    }
    y + 190.0
}

/// The order in which the answers stand on the page, so that the next one opens when one is done.
pub fn order(of: &Whole) -> Vec<u32> {
    let mail = |n: &usize| of.items[*n].told.mail;
    if of.view == View::Side {
        return of.items.iter().map(|one| one.told.mail).collect();
    }
    let (steps, rest) = today(of);
    steps.iter().flat_map(|step| if let Step::Free { jobs, .. } = step { jobs.iter().map(mail).collect() } else { vec![] }).chain(rest.iter().map(mail)).collect()
}

fn today(of: &Whole) -> (Vec<Step>, Vec<usize>) {
    let jobs: Vec<Job> = of.items.iter().map(Item::job).collect();
    slots::day(&jobs, &of.meetings.iter().map(|one| (one.0, one.1)).collect::<Vec<_>>(), of.now, of.ends)
}

fn by_time(form: &Form, of: &Whole, y: f64, room: f64) -> f64 {
    let (steps, rest) = today(of);
    let jobs: Vec<Job> = of.items.iter().map(Item::job).collect();
    let (x, wide) = (DAY, SIDE + room - DAY);
    let mut y = y;
    // A thin line goes down beside the hours, in the colour of what each part of the day is.
    let rail = |from: f64, till: f64, color: Option<u32>| form.paint(rect(RAIL, from, 2.0, till - from), move |pen, t, area| match color { Some(color) => pen.fill(area, &rgb(color)), None => pen.fill(area, &hair(t)) });
    let clock = |time: u32, y: f64, color: Ink| {
        let words = when::at(time);
        let wide = width(|l| &l.tag, &words);
        line(form, |l| &l.tag, color, &words, rect((RAIL - 14.0 - wide).max(4.0).min(SIDE + CLOCK), y, wide + 2.0, 24.0));
    };
    let mut after: Option<bool> = None;
    for step in &steps {
        match step {
            Step::Busy(n) => {
                let (start, end, title, is_call) = of.meetings[*n].clone();
                form.page.part(&format!("meeting {start} {title}"));
                rail(y - 6.0, y + 38.0 + 14.0, Some(Stand::Theirs.dot()));
                clock(start, y + 7.0, Ink::Own(0x0a4fae, 0xa9ceff));
                let span = day::span(start, end);
                text(form, rect(x, y, wide, 38.0), &format!("{title}, {span}"), move |pen, t, area, _| {
                    pen.round(area, 12.0, &Stand::Theirs.ground(t));
                    let ink = Stand::Theirs.ink(t);
                    pen.icon(&t.icons.today, area.origin.x + 14.0, area.origin.y + 11.0, 16.0, &ink);
                    looks(|l| {
                        let used = pen.text_right(&l.plain, &ink, &span, area.origin.x + area.size.width - 14.0, area.origin.y, 38.0);
                        pen.text(&l.bold, &ink, &title, area.origin.x + 42.0, area.origin.y, 38.0, area.size.width - used - 70.0);
                    });
                });
                after = Some(is_call);
                y += 38.0 + 18.0;
            }
            Step::Free { from, till, jobs: mine, is_last } => {
                let is_now = *from <= of.now;
                let title = match after { _ if is_now => "Now", _ if *is_last => "Before you finish", Some(true) => "After the call", _ => "After the meeting" };
                form.page.part(&format!("part {title} {from}"));
                let top = y;
                clock(*from, y + 1.0, if is_now { Ink::Own(0x8f4700, 0xffc78a) } else { Ink::Grey });
                section(form, title, &room_for(&mine.iter().map(|n| jobs[*n]).collect::<Vec<_>>(), *from, *till), x + 10.0, y, wide - 10.0);
                y += 30.0;
                for n in mine {
                    y = row(form, of, &of.items[*n], x, y, wide);
                }
                form.page.part(&format!("rail {title} {from}"));
                rail(top - 6.0, y + 6.0, is_now.then_some(Stand::Yours.dot()));
                y += 14.0;
            }
        }
    }
    if !rest.is_empty() {
        form.page.part("another day");
        section(form, if steps.is_empty() { "Not today" } else { "Another day" }, "These can wait", x + 10.0, y + 4.0, wide - 10.0);
        y += 34.0;
        for n in rest {
            y = row(form, of, &of.items[n], x, y, wide);
        }
    }
    more(form, of, x + 10.0, y, wide)
}

/// The second view in a narrow window: the same groups, and the answer unfolds under its line.
fn by_pace(form: &Form, of: &Whole, mut y: f64, room: f64) -> f64 {
    for (pace, name) in Pace::ALL {
        let mine: Vec<&Item> = of.items.iter().filter(|one| one.job().pace(of.now) == pace).collect();
        if mine.is_empty() {
            continue;
        }
        group(form, pace, name, mine.len(), SIDE, y, room);
        y += 30.0;
        for one in mine {
            y = row(form, of, one, SIDE - 10.0, y, room + 20.0);
        }
        y += 18.0;
    }
    more(form, of, SIDE, y, room)
}

/// Of very many only the most urgent are on the page.
fn more(form: &Form, of: &Whole, x: f64, y: f64, room: f64) -> f64 {
    let left = of.total.saturating_sub(of.items.len());
    if left == 0 {
        return y;
    }
    form.page.part("more");
    line(form, |l| &l.plain, Ink::Grey, &format!("and {} more, which come up as you go", count(left)), rect(x, y + 6.0, room, 20.0));
    y + 32.0
}

pub fn section(form: &Form, title: &str, about: &str, x: f64, y: f64, room: f64) {
    let used = line(form, |l| &l.strong, Ink::Dark, title, rect(x, y, room, 24.0));
    line(form, |l| &l.plain, Ink::Grey, about, rect(x + used + 11.0, y + 0.5, room - used - 11.0, 24.0));
}

fn group(form: &Form, pace: Pace, name: &str, count: usize, x: f64, y: f64, room: f64) {
    form.page.part(name);
    let color = match pace { Pace::Today => Stand::Yours, Pace::Week => Stand::Theirs, Pace::Later => Stand::Good }.dot();
    form.paint(rect(x, y + 7.5, 9.0, 9.0), move |pen, _, area| pen.disc(area, &rgb(color)));
    let used = line(form, |l| &l.name, Ink::Dark, name, rect(x + 17.0, y, room - 60.0, 24.0));
    line(form, |l| &l.plain, Ink::Grey, &count.to_string(), rect(x + 25.0 + used, y, 40.0, 24.0));
}

#[derive(Clone, Copy)]
enum Sign {
    None,
    Star,
    Icon(Pick),
}

/// What a button of a line does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Do {
    Open,
    Way(usize),
    File(usize),
}

/// The one or two buttons that fit what is asked, and the line that they stand on. They open the answer, and none of them sends.
fn buttons(item: &Item, is_wide: bool) -> Vec<(Sign, String, Do)> {
    if item.told.ready {
        return vec![(Sign::Star, "Review and send".into(), Do::Open)];
    }
    if item.told.draft.is_some() {
        return vec![(Sign::None, "Go on".into(), Do::Open)];
    }
    let ways = &item.note.ways;
    // Longer names would leave no room for what is asked.
    if is_wide && ways.len() == 2 && ways.iter().map(|way| way.0.chars().count()).sum::<usize>() <= 26 {
        return ways.iter().enumerate().map(|(n, way)| (Sign::None, way.0.clone(), Do::Way(n))).collect();
    }
    match (item.note.wants, item.files.first()) {
        (Wants::Time, _) => vec![(Sign::Icon(|i| &i.today), "Offer times".into(), Do::Open)],
        (Wants::File, Some((n, tile))) => vec![(Sign::Icon(|i| &i.drafts), format!("Open the {}", called(tile.kind)), Do::File(*n))],
        _ => vec![(Sign::None, "Answer".into(), Do::Open)],
    }
}

fn called(kind: Kind) -> &'static str {
    match kind { Kind::Contract => "contract", Kind::Deck => "deck", Kind::Bill => "bill", Kind::Order => "order", Kind::Table => "sheet", Kind::Document => "document" }
}

/// Puts the buttons of a line at its right end. Gives where they begin.
fn put_buttons(form: &Form, item: &Item, right: f64, middle: f64, is_wide: bool) -> f64 {
    let (mail, mut at) = (item.told.mail, right);
    for (sign, words, what) in buttons(item, is_wide).into_iter().rev() {
        let before = if matches!(sign, Sign::None) { 0.0 } else { 22.0 };
        let wide = width(|l| &l.half, &words) + before + 28.0;
        let area = rect(at - wide, middle - CHIP / 2.0, wide, CHIP);
        form.press(area, CHIP / 2.0, move || act(mail, what));
        text(form, area, &words, move |pen, t, area, words| {
            pen.round(area, CHIP / 2.0, &button(t));
            let (x, y) = (area.origin.x + 14.0, area.origin.y + 8.0);
            match sign {
                Sign::None => {}
                Sign::Star => spark::draw(pen, (x - 1.0, y), 16.0, Play::Reads, 0.0),
                Sign::Icon(icon) => pen.icon(icon(&t.icons), x - 1.0, y, 16.0, &ink(t, Ink::Dark)),
            }
            looks(|l| _ = pen.text(&l.half, &ink(t, Ink::Dark), words, x + before, area.origin.y, CHIP, area.size.width));
        });
        at -= wide + 8.0;
    }
    at
}

/// One of them on a line, and under it the mail and the answer where it is open.
fn row(form: &Form, of: &Whole, item: &Item, x: f64, y: f64, wide: f64) -> f64 {
    let (mail, told) = (item.told.mail, &item.told);
    let opened = of.opened.as_ref().filter(|opened| opened.mail == mail);
    form.page.part(&format!("row {mail}"));
    // The ground lies under everything else, and how high it is comes out at the end.
    let (words, is_dated) = due(item, of.now);
    let color = if is_dated { Ink::Own(0x8f4700, 0xffc78a) } else { Ink::Grey };
    let minutes = format!("{} min", item.job().minutes);
    let end = opened.map_or(y + ROW, |opened| y + ROW + within(None, item, opened, x + 58.0, y + ROW, wide - 76.0) + 18.0);
    if opened.is_some() {
        form.paint(rect(x, y, wide, end - y), |pen, t, area| pen.round(area, ROUND, &card(t)));
    }
    let left = x + 58.0;
    face(form, &told.name, &told.address, told.trusted, rect(x + 10.0, y + (ROW - FACE) / 2.0, FACE, FACE));
    let right = x + wide - 10.0;
    if wide >= COLUMNS {
        let buttons_room = (wide * 0.24).max(264.0);
        let name = (wide * 0.17).clamp(140.0, 190.0);
        let says = left + name + 16.0;
        let times = right - buttons_room;
        line(form, |l| &l.name, Ink::Dark, &told.name, rect(left, y + 9.0, name, 18.0));
        line(form, |l| &l.small, Ink::Grey, &item.firm, rect(left, y + 27.0, name, 17.0));
        let (due_room, long) = (width(|l| &l.plain, &words), width(|l| &l.plain, &minutes));
        line(form, |l| &l.plain, Ink::Grey, &minutes, rect(times - long, y, long + 2.0, ROW));
        line(form, |l| &l.plain, color, &words, rect(times - 62.0 - due_room, y, due_room + 2.0, ROW));
        line(form, if opened.is_some() { |l| &l.name } else { |l| &l.said }, Ink::Dark, &told.words, rect(says, y, times - 62.0 - due_room - 16.0 - says, ROW));
        if opened.is_none() {
            put_buttons(form, item, right, y + ROW / 2.0, true);
        }
    } else {
        let stops = if opened.is_none() { put_buttons(form, item, right, y + ROW / 2.0, false) } else { right };
        let words = format!("{words}, {minutes}");
        let room = (stops - left - 6.0).max(60.0);
        let used = line(form, |l| &l.name, Ink::Dark, &told.name, rect(left, y + 9.0, room, 18.0));
        if room - used > 90.0 {
            line(form, |l| &l.small, color, &words, rect(left + used + 9.0, y + 9.5, room - used - 9.0, 18.0));
        }
        line(form, |l| &l.plain, Ink::Dark, &told.words, rect(left, y + 27.0, room, 18.0));
    }
    if let Some(opened) = opened {
        form.page.part(&format!("open {mail}"));
        within(Some(form), item, opened, x + 58.0, y + ROW, wide - 76.0);
    }
    form.hit(rect(x, y, wide, ROW), ROUND, move || open(mail));
    placed(mail, rect(x, y - 30.0, wide, end - y + 50.0));
    end + if opened.is_some() { 8.0 } else { 0.0 }
}

/// The mail and the answer, beside each other or under each other. Without a page it only says how high they are.
fn within(form: Option<&Form>, item: &Item, opened: &Opened, x: f64, y: f64, room: f64) -> f64 {
    if room >= BESIDE {
        let (gap, left) = (34.0, ((room - 34.0) * 0.5).round());
        let one = letter(form, item, opened, x, y + 4.0, left);
        one.max(answer(form, item, opened, x + left + gap, y, room - left - gap, false)) + 4.0
    } else {
        let one = letter(form, item, opened, x, y + 4.0, room) + 22.0;
        one + answer(form, item, opened, x, y + one, room, false)
    }
}

/// What they wrote, and the documents that came with it. Gives how high it is.
fn letter(form: Option<&Form>, item: &Item, opened: &Opened, x: f64, y: f64, room: f64) -> f64 {
    let top = y;
    let mut y = y;
    if let Some(form) = form {
        line(form, |l| &l.plain, Ink::Grey, &item.subject, rect(x, y, room, 20.0));
    }
    y += 28.0;
    let say = |words: &str, color: Ink, y: f64, most: usize| {
        let lines = looks(|l| Pen::lines(&l.body, words, room)).clamp(1, most);
        if let Some(form) = form {
            text(form, rect(x, y, room, 23.0 * lines as f64), words, move |pen, t, area, words| looks(|l| pen.paragraph(&l.body, &ink(t, color), words, area.origin.x, area.origin.y, 23.0, area.size.width, lines)));
        }
        lines
    };
    let mut left = LINES;
    let mut is_cut = false;
    match &opened.words {
        None => { say("The text is on its way.", Ink::Grey, y, 1); y += 23.0; }
        Some(words) => for part in words.split('\n') {
            if left == 0 {
                is_cut = true;
                break;
            }
            if part.trim().is_empty() {
                y += 13.0;
                continue;
            }
            let lines = say(part.trim_end(), Ink::Dark, y, left);
            is_cut |= lines == left && looks(|l| Pen::lines(&l.body, part, room)) > lines;
            left -= lines;
            y += 23.0 * lines as f64;
        }
    }
    let mail = item.told.mail;
    if !item.files.is_empty() {
        y += 16.0;
        let (gap, tile_wide) = (12.0, ((room - 24.0) / 3.0).min(150.0));
        for (n, (file, tile)) in item.files.iter().take(3).enumerate() {
            let at = rect(x + n as f64 * (tile_wide + gap), y, tile_wide, 104.0);
            if let Some(form) = form {
                let (own, file) = (tile.clone(), *file);
                form.press(rect(at.origin.x, y, tile_wide, 128.0), 14.0, move || see_file(mail, file));
                form.paint(at, move |pen, t, area| stand(pen, t, &own, area, 0.7, 0.78));
                line(form, |l| &l.small, Ink::Dark, &tile.name, rect(at.origin.x, y + 108.0, tile_wide, 17.0));
            }
        }
        y += 128.0;
    }
    y += 6.0;
    if let Some(form) = form {
        link(form, x - 8.0, y, if is_cut { "Read all of it" } else { "Open the conversation" }, move || read_all(mail));
    }
    y + 28.0 - top
}

/// So high is the sheet to write on, as long as what is written there.
pub fn sheet_high(words: &str, room: f64) -> f64 {
    let lines: usize = looks(|l| words.split('\n').map(|part| Pen::lines(&l.body, part, room - 34.0).max(1)).sum());
    (lines as f64 * 23.0 + 46.0).clamp(150.0, 340.0)
}

/// The names in as many lines as they need. Gives where each goes, and how high they are together.
fn flow(names: &[String], room: f64) -> (Vec<CGRect>, f64) {
    let (mut at, mut y) = (0.0, 0.0);
    let all = names.iter().map(|name| {
        let wide = chip_wide(name).min(room);
        if at > 0.0 && at + wide > room {
            (at, y) = (0.0, y + 38.0);
        }
        let area = rect(at, y, wide, 30.0);
        at += wide + 8.0;
        area
    }).collect::<Vec<_>>();
    let high = if all.is_empty() { 0.0 } else { y + 30.0 };
    (all, high)
}

/// "Tue 29 Dec, 10:30".
fn slot(time: u32) -> String {
    format!("{} {}, {}", &when::DAYS[when::weekday(time)][..3], when::short(time), when::at(time))
}

/// Where the person writes: what helps them, the sheet, and what can be done with it. `is_card` gives it a ground of its own. Gives how high it is.
fn answer(form: Option<&Form>, item: &Item, opened: &Opened, x: f64, y: f64, room: f64, is_card: bool) -> f64 {
    let (mail, top) = (item.told.mail, y);
    let edge = if is_card { 16.0 } else { 0.0 };
    let (inner, left) = (room - 2.0 * edge, x + edge);
    let times: Vec<String> = opened.times.iter().map(|one| slot(one.0)).collect();
    let ways: Vec<String> = if item.told.draft.is_some() { vec![] } else { item.note.ways.iter().map(|way| way.0.clone()).collect() };
    let ((ways_at, ways_high), (times_at, times_high)) = (flow(&ways, inner), flow(&times, inner));
    let high = sheet_high(&opened.text, inner);
    let (sends, nothing, late) = (capsule_wide("Send", 22.0, Some(|i| &i.sent)), capsule_wide("Nothing to do", 14.0, None), capsule_wide("Later", 14.0, None));
    let elsewhere = "Open in a window";
    // Where the way out has no room among the buttons it stands under the sheet.
    let (out, below) = (width(|l| &l.plain, elsewhere) + 16.0, room - sends - nothing - late - 8.0);
    let is_below = below < out + 12.0;
    let writes_high = if opened.can_write || opened.is_writing || is_below { 40.0 } else { 0.0 };
    let ground = 16.0 + 24.0 + 12.0 + if ways_high > 0.0 { ways_high + 12.0 } else { 0.0 } + if times_high > 0.0 { 24.0 + times_high + 12.0 } else { 0.0 } + high + writes_high + edge;
    let end = ground + 16.0 + 38.0;
    let Some(form) = form else { return end };
    if is_card {
        form.paint(rect(x, top, room, ground), |pen, t, area| pen.round(area, ROUND, &card(t)));
    }
    let mut y = top + 16.0;
    let used = line(form, |l| &l.strong, Ink::Dark, "Your answer", rect(left + 4.0, y, inner, 24.0));
    let long = width(|l| &l.plain, &opened.says).min(inner - used - 24.0);
    line(form, |l| &l.plain, if opened.is_open { Ink::Open } else { Ink::Grey }, &opened.says, rect(left + inner - long - 4.0, y, long + 2.0, 24.0));
    y += 36.0;
    if ways_high > 0.0 {
        for (n, (name, at)) in ways.iter().zip(&ways_at).enumerate() {
            chip(form, rect(left + at.origin.x, y + at.origin.y, at.size.width, at.size.height), 15.0, name, move || use_way(mail, n));
        }
        y += ways_high + 12.0;
    }
    if times_high > 0.0 {
        line(form, |l| &l.small, Ink::Grey, "You are free then. Choose what to offer.", rect(left + 4.0, y, inner, 18.0));
        y += 24.0;
        for (((time, is_on), name), at) in opened.times.iter().zip(&times).zip(&times_at) {
            let (time, is_on) = (*time, *is_on);
            let area = rect(left + at.origin.x, y + at.origin.y, at.size.width, at.size.height);
            form.press(area, 15.0, move || pick_time(mail, time));
            text(form, area, name, move |pen, t, area, words| {
                let white = rgb(if t.dark { 0x1f2126 } else { 0xffffff });
                pen.round(area, 15.0, &*if is_on { ink(t, Ink::Dark) } else { rgba(0xffffff, if t.dark { 0.08 } else { 1.0 }) });
                if !is_on {
                    pen.border(area, 15.0, &ink(t, Ink::Own(0xd3d8e1, 0x4a4b50)));
                }
                looks(|l| _ = pen.text(&l.chip, if is_on { &white } else { &t.accent }, words, area.origin.x + 13.0, area.origin.y, 30.0, area.size.width - 20.0));
            });
        }
        y += times_high + 12.0;
    }
    form.paint(rect(left, y, inner, high), |pen, t, area| if t.dark { pen.round(area, 14.0, &rgba(0xffffff, 0.07)) } else { pen.round(area, 14.0, &lit(t)) });
    write_box(form, mail, &opened.text, rect(left + 12.0, y + 12.0, inner - 20.0, high - 20.0));
    y += high;
    if opened.is_writing {
        star(form, left + 4.0, y + 14.0, 18.0, Play::Writes);
        line(form, |l| &l.plain, Ink::Soft, "Claude is writing. You read it before it leaves.", rect(left + 32.0, y + 9.0, inner - 32.0, 28.0));
    } else if opened.can_write {
        link(form, left - 4.0, y + 9.0, "Have Claude write it", move || writes(mail));
    }
    // Three things can be done, and a fourth is the way out for whoever wants to add a file or somebody else.
    if is_below && !opened.is_writing {
        link(form, left + inner - out + 4.0, y + 9.0, elsewhere, move || window(mail));
    }
    let y = top + ground + 16.0;
    capsule(form, rect(x + room - sends, y, sends, 38.0), Some(|i| &i.sent), "Send", true, move || send(mail));
    capsule(form, rect(x, y, nothing, 38.0), None, "Nothing to do", false, move || done(mail));
    let area = rect(x + nothing + 8.0, y, late, 38.0);
    capsule(form, area, None, "Later", false, move || later_menu(mail, (area.origin.x, area.origin.y + 44.0), is_card));
    if !is_below {
        link(form, area.origin.x + late + 4.0, y + 5.0, elsewhere, move || window(mail));
    }
    end
}

/// Everybody at the left of the second view.
fn list(form: &Form, of: &Whole) {
    let wide = form.page.frame().size.width;
    let mut y = 14.0;
    let (x, room) = (SIDE - 10.0, wide - SIDE - 10.0);
    for (pace, name) in Pace::ALL {
        let mine: Vec<&Item> = of.items.iter().filter(|one| one.job().pace(of.now) == pace).collect();
        if mine.is_empty() {
            continue;
        }
        group(form, pace, name, mine.len(), SIDE, y, room);
        y += 30.0;
        for one in mine {
            let (told, mail) = (&one.told, one.told.mail);
            let is_on = of.opened.as_ref().is_some_and(|opened| opened.mail == mail);
            let lines = looks(|l| Pen::lines(&l.plain, &told.words, room - 66.0)).clamp(1, 2);
            let high = 20.0 + 19.0 + 18.0 * lines as f64;
            form.page.part(&format!("row {mail}"));
            let area = rect(x, y, room, high);
            if is_on {
                form.paint(area, |pen, t, area| pen.round(area, 12.0, &t.selected));
            }
            form.hit(area, 12.0, move || open(mail));
            placed(mail, rect(x, y - 40.0, room, high + 80.0));
            face(form, &told.name, &told.address, told.trusted, rect(x + 10.0, y + 11.0, FACE, FACE));
            let (words, is_dated) = due(one, of.now);
            let long = width(|l| &l.small, &words);
            let (left, right) = (x + 55.0, x + room - 10.0);
            line(form, |l| &l.small, if is_dated { Ink::Own(0x8f4700, 0xffc78a) } else { Ink::Grey }, &words, rect(right - long, y + 10.0, long + 2.0, 18.0));
            line(form, |l| &l.name, Ink::Dark, &told.name, rect(left, y + 9.0, right - long - 8.0 - left, 19.0));
            text(form, rect(left, y + 29.0, room - 66.0, 18.0 * lines as f64), &told.words, move |pen, t, area, words| looks(|l| pen.paragraph(&l.plain, &ink(t, Ink::Soft), words, area.origin.x, area.origin.y, 18.0, area.size.width, lines)));
            y += high + 4.0;
        }
        y += 14.0;
    }
    form.page.end(more(form, of, SIDE, y, room) + 12.0);
}

/// What stands beside the list: the open answer.
pub fn right(page: &Page, of: &Whole) {
    let form = Form::new(page);
    let room = (page.frame().size.width - 2.0 * SIDE).max(200.0);
    let y = unread(&form, of, SIDE, 22.0, room);
    let open = of.opened.as_ref().and_then(|opened| Some((opened, of.items.iter().find(|one| one.told.mail == opened.mail)?)));
    let Some((opened, item)) = open else { return page.end(clear(&form, y, room, CLEAR)) };
    let (told, gap) = (&item.told, 34.0);
    let is_beside = room >= BESIDE;
    let wide = if is_beside { ((room - gap) * 0.49).round() } else { room };
    page.part(&format!("open {}", told.mail));
    face(&form, &told.name, &told.address, told.trusted, rect(SIDE, y, 46.0, 46.0));
    let (words, is_dated) = due(item, of.now);
    let long = if is_dated { pill_wide(&words) } else { 0.0 };
    line(&form, |l| &l.strong, Ink::Dark, &told.name, rect(SIDE + 60.0, y + 3.0, wide - 68.0 - long, 21.0));
    let since = match &*on_day(told.date, of.now) { "Today" => "since today".into(), "Yesterday" => "since yesterday".into(), day => format!("since {day}") };
    line(&form, |l| &l.plain, Ink::Grey, &if item.firm.is_empty() { since } else { format!("{}, {since}", item.firm) }, rect(SIDE + 60.0, y + 24.0, wide - 68.0 - long, 19.0));
    if is_dated {
        pill(&form, SIDE + wide - long, y + 23.0, &words, Stand::Yours);
    }
    let mut low = y + 64.0;
    low += paragraph(&form, |l| &l.big, Ink::Dark, &told.words, SIDE, low, 29.0, wide) + 18.0;
    low += letter(Some(&form), item, opened, SIDE, low, wide);
    let end = if is_beside { low.max(y + answer(Some(&form), item, opened, SIDE + wide + gap, y, room - wide - gap, true)) } else { low + 24.0 + answer(Some(&form), item, opened, SIDE, low + 24.0, room, true) };
    page.end(end + SIDE);
}

/// The line at the foot: how much else can leave the Inbox, or how much of it goes now.
pub fn foot(page: &Page, of: &[Batch], is_looking: bool) {
    let form = Form::new(page);
    let wide = page.frame().size.width;
    form.paint(rect(0.0, 0.0, wide, 1.0), |pen, t, area| pen.fill(area, &hair(t)));
    form.paint(rect(SIDE, 20.0, 18.0, 18.0), |pen, t, area| pen.icon(&t.icons.inbox, area.origin.x, area.origin.y, 18.0, &ink(t, Ink::Grey)));
    let (all, goes) = (of.iter().map(|one| one.count).sum::<usize>(), of.iter().map(|one| one.goes).sum::<usize>());
    let (words, name) = if is_looking { (format!("{} of {} are ticked", count(goes), count(all)), format!("Archive {}", count(goes))) } else { (format!("{} can leave your Inbox", plural(all, "other email", "other emails")), "Look through them".into()) };
    let long = capsule_wide(&name, 18.0, None);
    line(&form, |l| &l.said, Ink::Dark, &words, rect(SIDE + 30.0, 1.0, wide - 2.0 * SIDE - 42.0 - long, FOOT - 1.0));
    let area = rect(wide - SIDE - long, (FOOT - 36.0) / 2.0 + 0.5, long, 36.0);
    if !is_looking {
        capsule(&form, area, None, &name, false, || look_through(true));
    } else if goes > 0 {
        capsule(&form, area, None, &name, true, archive);
    }
    page.end(FOOT);
}

/// What can leave the Inbox, in batches with a tick each. All of them are ticked at first.
pub fn rests(page: &Page, of: &[Batch], now: u32) {
    let form = Form::new(page);
    let room = (page.frame().size.width - 2.0 * SIDE).max(200.0);
    let back = capsule_wide("Back to Needs You", 16.0, Some(|i| &i.back));
    line(&form, |l| &l.head, Ink::Dark, "Can leave your Inbox", rect(SIDE, TOP, room - back - 16.0, 32.0));
    let high = paragraph(&form, |l| &l.plain, Ink::Grey, "From the last 30 days. They ask nothing of you, and stay in your mail when they leave.", SIDE, TOP + 35.0, 18.0, room - back - 24.0);
    capsule(&form, rect(SIDE + room - back, TOP + 8.0, back, HIGH), Some(|i| &i.back), "Back to Needs You", false, || look_through(false));
    let mut y = TOP + 35.0 + high + 24.0;
    for one in of {
        let (rest, shown) = (one.rest, one.rows.len().min(MOST));
        let more = one.count.saturating_sub(shown);
        let high = BATCH + if one.is_open { shown as f64 * ONE + 10.0 + if more > 0 { 26.0 } else { 0.0 } } else { 0.0 };
        page.part(&format!("batch {}", one.title));
        form.paint(rect(SIDE, y, room, high), |pen, t, area| pen.round(area, ROUND, &card(t)));
        ring(&form, SIDE + 16.0, y + (BATCH - 20.0) / 2.0, 20.0, one.goes > 0, one.goes < one.count, &format!("{}, all of them", one.title));
        form.hit(rect(SIDE + 6.0, y + 13.0, 40.0, 40.0), 12.0, move || tick_all(rest));
        let (icon, color) = one.look;
        form.paint(rect(SIDE + 52.0, y + 14.0, 38.0, 38.0), move |pen, t, area| {
            pen.disc(area, &rgba(color, if t.dark { 0.26 } else { 0.13 }));
            pen.icon(icon(&t.icons), area.origin.x + 10.0, area.origin.y + 10.0, 18.0, &rgb(color));
        });
        let left = SIDE + 104.0;
        let used = line(&form, |l| &l.name, Ink::Dark, one.title, rect(left, y + 13.0, room - 160.0, 20.0));
        line(&form, |l| &l.plain, Ink::Grey, &count(one.count), rect(left + used + 8.0, y + 13.0, 60.0, 20.0));
        line(&form, |l| &l.plain, Ink::Grey, &one.who, rect(left, y + 33.0, room - 104.0 - 44.0, 19.0));
        let is_open = one.is_open;
        form.paint(rect(SIDE + room - 32.0, y + BATCH / 2.0 - 7.0, 14.0, 14.0), move |pen, t, area| pen.icon(if is_open { &t.icons.below } else { &t.icons.next }, area.origin.x, area.origin.y, 14.0, &ink(t, Ink::Grey)));
        form.hit(rect(SIDE, y, room, BATCH), ROUND, move || unfold(rest));
        if is_open {
            page.part(&format!("within {}", one.title));
            for (n, (told, goes)) in one.rows.iter().take(shown).enumerate() {
                let (mail, y) = (told.mail, y + BATCH + n as f64 * ONE);
                ring(&form, SIDE + 62.0, y + 8.0, 18.0, *goes, false, &told.name);
                form.hit(rect(SIDE + 52.0, y, 38.0, ONE), 10.0, move || tick_one(mail));
                let date = when::in_list(told.date, now);
                let long = width(|l| &l.small, &date);
                let wide = room - 104.0 - 16.0 - long - 12.0;
                let used = line(&form, |l| &l.half, Ink::Dark, &told.name, rect(left, y, wide * 0.4, ONE));
                line(&form, |l| &l.plain, Ink::Grey, &told.words, rect(left + used + 10.0, y, wide - used - 10.0, ONE));
                line(&form, |l| &l.small, Ink::Grey, &date, rect(SIDE + room - 16.0 - long, y, long + 2.0, ONE));
                form.hit(rect(left - 6.0, y, room - 104.0, ONE), 10.0, move || read_all(mail));
            }
            if more > 0 {
                line(&form, |l| &l.plain, Ink::Grey, &format!("and {} more", count(more)), rect(left, y + BATCH + shown as f64 * ONE + 4.0, 300.0, 20.0));
            }
        }
        y += high + 10.0;
    }
    page.end(y + SIDE);
}

/// A tick, or a ring where it stays. Of a batch of which only some go the ring has a line in it.
fn ring(form: &Form, x: f64, y: f64, size: f64, is_on: bool, is_part: bool, name: &str) {
    text(form, rect(x, y, size, size), &format!("{name}{}", if is_on { "" } else { ", stays" }), move |pen, t, area, _| {
        if !is_on {
            return pen.border(area, size / 2.0, &ink(t, Ink::Grey));
        }
        pen.disc(area, &t.accent);
        if is_part {
            pen.round(rect(area.origin.x + 5.0, area.origin.y + size / 2.0 - 1.0, size - 10.0, 2.0), 1.0, &t.on_accent);
        } else {
            pen.icon(&t.icons.check, area.origin.x + 3.5, area.origin.y + 3.5, size - 7.0, &t.on_accent);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(mail: u32, since: u32, note: Note) -> Item {
        Item { told: Told { mail, date: since, ..Told::default() }, is_known: true, note, ..Item::default() }
    }

    #[test]
    fn says_when_an_answer_is_wanted() {
        let now = when::midnight(1_798_416_000, 0) + 13 * 3_600;
        let by = |days: i64| due(&item(1, now, Note { by: (i64::from(now) + days * 86_400) as u32, ..Note::default() }), now);
        assert_eq!([by(0), by(1), by(-1)], [("Today".into(), true), ("Tomorrow".into(), true), ("Was due yesterday".into(), true)]);
        assert!(by(3).0.starts_with("By ") && by(3).0.ends_with("day"));
        let since = |days: u32| due(&item(1, now - days * 86_400, Note::default()), now).0;
        assert_eq!([since(0), since(1), since(9)], ["Since today", "Since yesterday", "Waiting 9 days"]);
    }

    #[test]
    fn the_button_fits_what_is_asked() {
        let names = |item: &Item| buttons(item, true).into_iter().map(|one| (one.1, one.2)).collect::<Vec<_>>();
        let way = |name: &str| (name.to_string(), "x".to_string());
        let note = |wants: Wants, ways: Vec<(String, String)>| item(1, 0, Note { wants, ways, ..Note::default() });
        assert_eq!(names(&note(Wants::Words, vec![])), [("Answer".into(), Do::Open)]);
        assert_eq!(names(&note(Wants::Time, vec![])), [("Offer times".into(), Do::Open)]);
        assert_eq!(names(&note(Wants::Words, vec![way("Yes"), way("No")])), [("Yes".into(), Do::Way(0)), ("No".into(), Do::Way(1))]);
        assert_eq!(buttons(&note(Wants::Words, vec![way("Yes"), way("No")]), false)[0].1, "Answer", "a narrow line has no room for two");
        assert_eq!(names(&note(Wants::Words, vec![way("The longest name there"), way("Another long name")])), [("Answer".into(), Do::Open)]);
        assert_eq!(names(&note(Wants::File, vec![])), [("Answer".into(), Do::Open)], "without a file there is none to open");
        let mut with = note(Wants::File, vec![way("Yes"), way("No")]);
        with.told.ready = true;
        with.told.draft = Some(3);
        assert_eq!(names(&with), [("Review and send".into(), Do::Open)], "an answer that is written comes first");
    }

    #[test]
    fn everybody_is_on_the_page_once_in_either_view() {
        let now = when::midnight(1_798_416_000, 0) + 13 * 3_600;
        let mut of = Whole { now, items: (0..9).map(|n| item(n, now - n * 86_400, Note { by: if n % 3 == 0 { now } else { 0 }, minutes: 20 * n, ..Note::default() })).collect(), ends: now + 4 * 3_600, meetings: vec![(now + 1_800, now + 3_600, "Call".into(), true)], ..Whole::default() };
        for view in View::ALL {
            of.view = view;
            let mut all = order(&of);
            all.sort_unstable();
            assert_eq!(all, (0..9).collect::<Vec<_>>());
        }
    }

    #[test]
    fn says_how_much_time_there_is() {
        let jobs = [Job { minutes: 1, ..Job::default() }, Job { minutes: 4, ..Job::default() }];
        assert_eq!([room_for(&jobs, 0, 18 * 60), room_for(&jobs[..1], 0, 0), room_for(&jobs, 0, 3 * 3_600)], ["5 minutes, and you have 18", "1 minute", "5 minutes, and you have 3 hours"]);
    }
}
