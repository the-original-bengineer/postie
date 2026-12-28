//! One client on one page, with all clients beside it to go from one to the next. The page says first where things stand and what is open, then what was agreed, and the calls. Beside that are the next
//! meeting, the people and the newest files. Two more sides of it have everything in the order in which it happened, and all files.
use agent::agreed::Entry;
use engine::firms::Firm;
use engine::when;

use super::{One, ask, face, filter, go_on, go_to_day, invite, keep_name, logo, menu, open, put_off, rename, show, star, stop, to_all, turn_to, unfold, write};
use crate::calls::page::{Ink, button, capsule, capsule_wide, card, ink, line, link, looks, paragraph, segments, star as mark, width};
use crate::client::text;
use crate::draw::{Pen, rect, rgb};
use crate::forms::{Form, Page};
use crate::look::{Chip, ROUND, SIDE, Stand, TOP, age, chips, hair, pill, pill_wide, white, white_wide};
use crate::papers::page::{Item, grid as files_grid, small};
use crate::spark::{self, Play};

/// What stands beside the overview, and what lies between them. With less room than this it goes under it.
const RAIL: f64 = 250.0;
const GAP: f64 = 30.0;
const BESIDE: f64 = 690.0;
const LINE: f64 = 54.0;
/// So many people are on the page. The search finds the rest.
const PEOPLE: usize = 6;
const LATEST: usize = 2;
/// A line of the list of clients.
const ROW: f64 = 52.0;
const EDGE: f64 = 8.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Overview,
    Timeline,
    Files,
}

impl Tab {
    pub const ALL: [Self; 3] = [Self::Overview, Self::Timeline, Self::Files];
}

/// What waits for one of the two.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Due {
    pub is_yours: bool,
    pub mail: u32,
    pub date: u32,
    pub name: String,
    pub address: String,
    pub trusted: bool,
    pub words: String,
}

/// What Claude has said about where things stand, or what it does about it.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Said {
    /// The person has not let Claude read their mail.
    Off,
    #[default]
    Nothing,
    /// It reads right now.
    Reads,
    /// What it said, and when.
    Told(String, u32),
}

/// One thing that was settled, with the mail that says so.
#[derive(Clone, Debug, PartialEq)]
pub struct Settled {
    pub words: String,
    pub kind: &'static str,
    pub color: u32,
    pub mail: u32,
    pub date: u32,
    /// The person can take it off the list. A file that both have signed stays.
    pub entry: Option<Entry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Mail,
    Call,
    Meeting,
    Agreed,
    File,
}

impl Kind {
    pub const ALL: [(Self, &str); 5] = [(Self::Mail, "Mail"), (Self::Call, "Calls"), (Self::Meeting, "Meetings"), (Self::Agreed, "Agreed"), (Self::File, "Files")];
}

/// Where a press on something in the timeline leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    /// A mail and its date.
    Mail(u32, u32),
    Call(u32),
    Day(u32),
    File(u32, usize),
}

/// Something that happened, or will.
#[derive(Clone, Debug, PartialEq)]
pub struct Moment {
    pub kind: Kind,
    pub time: u32,
    pub title: String,
    pub about: String,
    /// Whose turn it is with it, for a mail that is open.
    pub stand: Option<Stand>,
    pub to: To,
}

/// Everything about the client on the page.
#[derive(Clone, Default)]
pub struct Whole {
    pub one: One,
    pub tab: Tab,
    pub renames: bool,
    /// There is a calendar that an event can go in, and one to read.
    pub may_invite: bool,
    pub has_calendar: bool,
    /// The list of clients is not beside this.
    pub is_alone: bool,
    pub open: Vec<Due>,
    pub said: Said,
    /// The newest first, and whether all of it is shown.
    pub agreed: Vec<Settled>,
    pub is_whole: bool,
    /// When Claude looked last for what was agreed.
    pub looked: u32,
    pub next_long: String,
    pub files: Vec<Item>,
    pub moments: Vec<Moment>,
    pub kind: Option<Kind>,
}

/// So much of what was agreed is seen at first.
const SETTLED: usize = 6;

/// All clients in a narrow column, with a dot for how it stands.
pub fn list(page: &Page, all: &[One], now: u32) {
    let form = Form::new(page);
    let (x, wide) = (EDGE, page.frame().size.width - 2.0 * EDGE);
    let chosen = super::chosen();
    form.hit(rect(x, EDGE, 104.0, 36.0), 10.0, to_all);
    form.paint(rect(x + 8.0, EDGE + 11.0, 14.0, 14.0), |pen, t, area| pen.icon(&t.icons.back, area.origin.x, area.origin.y, 14.0, &t.accent));
    line(&form, |l| &l.plain, Ink::Link, "All clients", rect(x + 27.0, EDGE, 90.0, 36.0));
    let mut y = EDGE + 36.0;
    for one in all {
        form.page.part(&format!("client {}", one.firm.place));
        let (area, place) = (rect(x, y, wide, ROW), one.firm.place.clone());
        if chosen.as_ref() == Some(&place) {
            form.paint(area, |pen, t, area| pen.round(area, 12.0, &rgb(if t.dark { 0x1c3f66 } else { 0xd9eaff })));
        }
        form.hit(area, 12.0, move || open(&place));
        logo(&form, &one.firm, rect(x + 10.0, y + 10.0, 32.0, 32.0));
        let inner = wide - 52.0 - 30.0;
        line(&form, |l| &l.bold, Ink::Dark, &one.firm.name, rect(x + 52.0, y + 8.0, inner, 19.0));
        line(&form, |l| &l.small, Ink::Grey, &one.when(now), rect(x + 52.0, y + 27.0, inner, 17.0));
        let (dot, stand) = (rect(x + wide - 19.0, y + 21.5, 9.0, 9.0), one.stand);
        form.known(stand.name(), dot);
        form.paint(dot, move |pen, _, area| pen.disc(area, &rgb(stand.dot())));
        y += ROW;
    }
    page.end(y + EDGE);
}

/// Puts the client on the page.
pub fn fill(page: &Page, of: &Whole, now: u32) {
    let form = Form::new(page);
    let room = (page.frame().size.width - 2.0 * SIDE).max(200.0);
    let mut y = head(&form, of, room);
    let names = ["Overview", "Timeline", "Files"];
    segments(&form, SIDE, y, 32.0, &names.map(|name| width(|l| &l.bold, name) + 28.0), &names, of.tab as usize, false, |n| turn_to(Tab::ALL[n]));
    y += 38.0 + 20.0;
    let end = match of.tab {
        Tab::Overview if room >= BESIDE => {
            let end = overview(&form, of, y, room - RAIL - GAP, now);
            end.max(rail(&form, of, SIDE + room - RAIL, y, RAIL, now))
        }
        Tab::Overview => {
            let end = overview(&form, of, y, room, now);
            rail(&form, of, SIDE, end, room.min(520.0), now)
        }
        Tab::Timeline => timeline(&form, of, y, room.min(720.0), now),
        Tab::Files if of.files.is_empty() => {
            line(&form, |l| &l.said, Ink::Grey, "No contracts, decks or other documents yet.", rect(SIDE, y, room, 20.0));
            y + 20.0
        }
        Tab::Files => files_grid(&form, &of.files, SIDE, y, room, 150.0, |item| item.about_from()),
    };
    page.end(end + SIDE);
}

/// Who it is, and what can be done with them. Gives where the page goes on.
fn head(form: &Form, of: &Whole, room: f64) -> f64 {
    let (firm, mut y) = (&of.one.firm, TOP);
    if of.is_alone {
        let back = rect(SIDE - 8.0, y - 12.0, 100.0, 28.0);
        form.hit(back, 8.0, to_all);
        form.paint(rect(SIDE - 4.0, y - 5.0, 14.0, 14.0), |pen, t, area| pen.icon(&t.icons.back, area.origin.x, area.origin.y, 14.0, &t.accent));
        line(form, |l| &l.plain, Ink::Link, "All clients", rect(SIDE + 15.0, y - 12.0, 90.0, 28.0));
        y += 26.0;
    }
    // From the right: more, the invitation, a new message.
    let has_people = !firm.people.is_empty();
    let (new, ask) = (capsule_wide("New Message", 16.0, Some(|i| &i.pencil)), capsule_wide("Invite", 16.0, Some(|i| &i.today)));
    let all = 38.0 + if has_people { new + 10.0 + if of.may_invite { ask + 10.0 } else { 0.0 } } else { 0.0 };
    let is_beside = room > all + 70.0 + 200.0;
    let (left, wide) = (SIDE + 70.0, if is_beside { room - 70.0 - all - 14.0 } else { room - 70.0 });
    let (mut at, high) = if is_beside { (SIDE + room - all, y + 10.0) } else { (SIDE, y + 68.0) };
    logo(form, firm, rect(SIDE, y, 56.0, 56.0));
    if of.renames {
        let mut own = Form::new(form.page);
        (own.x, own.y) = (left, y + 4.0);
        let till = (left + 260.0).min(left + wide - 80.0);
        rename(&mut own, &firm.name, till);
        capsule(form, rect(till + 8.0, y + 1.0, 74.0, 30.0), None, "Keep", true, keep_name);
    } else {
        let used = line(form, |l| &l.head, Ink::Dark, &firm.name, rect(left, y + 2.0, wide - 36.0, 32.0));
        let (area, is_first) = (rect(left + used + 4.0, y + 3.0, 30.0, 30.0), of.one.is_first);
        form.hit(area, 15.0, star);
        text(form, area, if is_first { "Is at the top of your clients" } else { "Keep at the top of your clients" }, move |pen, t, area, _| {
            let (x, y) = (area.origin.x + 6.0, area.origin.y + 6.0);
            if is_first { pen.icon(&t.icons.star_full, x, y, 18.0, &rgb(0xe0a312)) } else { pen.icon(&t.icons.star, x, y, 18.0, &ink(t, Ink::Grey)) }
        });
    }
    let sums = if firm.last == 0 { firm.place.clone() } else { format!("{} from them, {} from you", super::plural(firm.received as usize, "mail"), crate::grouped(firm.sent.into())) };
    line(form, |l| &l.plain, Ink::Grey, &sums, rect(left, y + 36.0, wide, 18.0));
    if has_people {
        let to = firm.people[0].address.clone();
        capsule(form, rect(at, high, new, 38.0), Some(|i| &i.pencil), "New Message", true, move || write(&to));
        at += new + 10.0;
        if of.may_invite {
            capsule(form, rect(at, high, ask, 38.0), Some(|i| &i.today), "Invite", false, invite);
            at += ask + 10.0;
        }
    }
    let more = rect(at, high, 38.0, 38.0);
    form.known("More", more);
    form.press(more, 19.0, move || menu(more));
    form.paint(more, |pen, t, area| {
        pen.round(area, 19.0, &button(t));
        pen.icon(&t.icons.more, area.origin.x + 11.0, area.origin.y + 11.0, 16.0, &ink(t, Ink::Dark));
    });
    if is_beside { y + 76.0 } else { high + 56.0 }
}

/// The name of a part of the page. Gives where that part begins.
fn heading(form: &Form, x: f64, y: f64, room: f64, words: &str) -> f64 {
    line(form, |l| &l.strong, Ink::Dark, words, rect(x, y, room, 20.0));
    y + 30.0
}

fn overview(form: &Form, of: &Whole, mut y: f64, room: f64, now: u32) -> f64 {
    let page = form.page;
    if of.one.stand == Stand::Quiet {
        page.part("quiet");
        y = quiet(form, of, y, room);
    }
    page.part("stands");
    y = stands(form, of, y, room, now) + 26.0;
    if !of.open.is_empty() {
        page.part("open");
        y = due(form, &of.open, y, room, now) + 26.0;
    }
    page.part("agreed");
    y = agreed(form, of, y, room, now) + 26.0;
    page.part("calls");
    crate::calls::of_client(form, &of.one.firm.place, SIDE, y, room)
}

fn quiet(form: &Form, of: &Whole, y: f64, room: f64) -> f64 {
    let first = of.one.firm.people.first().map(|one| (agenda::day::first(if one.name.is_empty() { &one.address } else { &one.name }).to_string(), one.address.clone()));
    let words = first.as_ref().map(|first| format!("Write to {}", first.0)).unwrap_or_default();
    let used = if words.is_empty() { 0.0 } else { white_wide(&words) + 14.0 };
    let wide = room - 52.0 - used - 18.0;
    let about = format!("{}. {}.", of.one.line, of.one.who);
    let lines = looks(|l| Pen::lines(&l.said, &about, wide)).max(1) as f64;
    let high = (21.0 * lines + 32.0).max(68.0);
    form.paint(rect(SIDE, y, room, high), |pen, t, area| {
        pen.round(area, 18.0, &Stand::Quiet.ground(t));
        pen.icon(&t.icons.waits, area.origin.x + 18.0, area.origin.y + (area.size.height - 20.0) / 2.0, 20.0, &Stand::Quiet.ink(t));
    });
    paragraph(form, |l| &l.said, Ink::Dark, &about, SIDE + 52.0, y + (high - 21.0 * lines) / 2.0, 21.0, wide);
    if let Some((_, address)) = first {
        white(form, rect(SIDE + room - 18.0 - used + 14.0, y + (high - 36.0) / 2.0, used - 14.0, 36.0), &words, move || write(&address));
    }
    y + high + 26.0
}

/// What Claude says about how things are, or the button that asks for it.
fn stands(form: &Form, of: &Whole, y: f64, room: f64, now: u32) -> f64 {
    let (left, wide) = (SIDE + 20.0, room - 40.0);
    let hint = "A few lines on what they want, what you wait for and what comes next. The mail with them goes to Anthropic for that.";
    let (words, is_told) = match &of.said {
        Said::Off => ("Claude can say in a few lines what they want, what you wait for and what comes next. Turn it on in the panel first.", false),
        Said::Nothing => (hint, false),
        Said::Reads => ("Claude is reading your mail with them", false),
        Said::Told(words, _) => (&**words, true),
    };
    let (step, inner) = if is_told { (23.0, wide.min(580.0)) } else { (19.5, wide.min(560.0)) };
    let lines = looks(|l| Pen::lines(if is_told { &l.body } else { &l.plain }, words, inner)).max(1) as f64;
    let high = 16.0 + 34.0 + 6.0 + step * lines + if is_told { 26.0 } else { 0.0 } + 18.0;
    form.paint(rect(SIDE, y, room, high), |pen, t, area| spark::wash(pen, area, 18.0, if t.dark { 0.2 } else { 0.115 }));
    if of.said == Said::Reads {
        mark(form, left, y + 24.0, 18.0, Play::Reads);
    } else {
        form.paint(rect(left, y + 24.0, 18.0, 18.0), |pen, _, area| spark::draw(pen, (area.origin.x, area.origin.y), 18.0, Play::Reads, 0.0));
    }
    line(form, |l| &l.strong, Ink::Dark, "Where things stand", rect(left + 28.0, y + 16.0, 200.0, 34.0));
    let words_of_button = match of.said { Said::Off => "Open the panel", Said::Nothing => "Ask Claude", Said::Reads => "Stop", Said::Told(..) => "" };
    if !words_of_button.is_empty() {
        let used = white_wide(words_of_button);
        white(form, rect(SIDE + room - 20.0 - used, y + 14.0, used, 38.0), words_of_button, if of.said == Said::Reads { stop } else { ask });
    }
    let top = y + 56.0;
    paragraph(form, if is_told { |l| &l.body } else { |l| &l.plain }, if is_told { Ink::Dark } else { Ink::Soft }, words, left, top, step, inner);
    if let Said::Told(_, made) = &of.said {
        let by = format!("Claude, {}.", soft(&when::in_mail(*made, now)));
        let used = line(form, |l| &l.small, Ink::Grey, &by, rect(left, top + step * lines + 4.0, wide - 90.0, 28.0));
        link(form, left + used - 2.0, top + step * lines + 4.0, "Look again", ask);
    }
    y + high
}

/// "Today" inside a sentence.
pub fn soft(words: &str) -> String {
    if words.starts_with("Today") || words.starts_with("Yesterday") || words.starts_with("Tomorrow") { words[..1].to_lowercase() + &words[1..] } else { words.into() }
}

fn due(form: &Form, all: &[Due], y: f64, room: f64, now: u32) -> f64 {
    let y = heading(form, SIDE, y, room, "Open between you");
    form.paint(rect(SIDE, y, room, 8.0 + LINE * all.len() as f64), |pen, t, area| pen.round(area, ROUND, &card(t)));
    for (n, one) in all.iter().enumerate() {
        let (top, mail) = (y + 4.0 + LINE * n as f64, one.mail);
        form.press(rect(SIDE + 6.0, top, room - 12.0, LINE), 11.0, move || go_on(mail));
        face(form, &one.name, &one.address, one.trusted, rect(SIDE + 16.0, top + 11.0, 32.0, 32.0));
        let stand = if one.is_yours { Stand::Yours } else { Stand::Theirs };
        let wide = pill_wide(stand.name());
        pill(form, SIDE + room - 16.0 - wide, top + LINE / 2.0, stand.name(), stand);
        let inner = room - 60.0 - wide - 28.0;
        line(form, |l| &l.bold, Ink::Dark, &one.words, rect(SIDE + 60.0, top + 8.0, inner, 20.0));
        line(form, |l| &l.small, Ink::Grey, &since(one, now), rect(SIDE + 60.0, top + 28.0, inner, 18.0));
    }
    y + 8.0 + LINE * all.len() as f64
}

/// "Laura Chen, since Friday", or "You wrote to Joost Visser on 24 Dec".
pub fn since(one: &Due, now: u32) -> String {
    let day = crate::calls::page::on_day(one.date, now);
    if one.is_yours { format!("{}, since {}", one.name, soft(&day)) } else if day == "Today" || day == "Yesterday" { format!("You wrote to {} {}", one.name, soft(&day)) } else { format!("You wrote to {} on {day}", one.name) }
}

fn agreed(form: &Form, of: &Whole, y: f64, room: f64, now: u32) -> f64 {
    line(form, |l| &l.strong, Ink::Dark, "What you agreed", rect(SIDE, y, 200.0, 30.0));
    let words = match (&of.said, of.looked) {
        (Said::Reads, _) => "Reading your mail",
        (Said::Off, _) => "",
        (_, 0) => "Find it in your mail",
        _ if of.agreed.is_empty() => "Nothing found, look again",
        _ => "",
    };
    if !words.is_empty() {
        let (wide, reads) = (width(|l| &l.plain, words) + 46.0, of.said == Said::Reads);
        let area = rect(SIDE + room - wide, y, wide, 30.0);
        if !reads {
            form.press(area, 15.0, ask);
        }
        text(form, area, words, move |pen, t, area, words| {
            pen.round(area, 15.0, &card(t));
            if !reads {
                spark::draw(pen, (area.origin.x + 12.0, area.origin.y + 8.0), 14.0, Play::Reads, 0.0);
            }
            looks(|l| _ = pen.text(&l.plain, &ink(t, Ink::Dark), words, area.origin.x + 32.0, area.origin.y, 30.0, area.size.width));
        });
        if reads {
            mark(form, area.origin.x + 12.0, y + 8.0, 14.0, Play::Reads);
        }
    }
    if of.agreed.is_empty() {
        return y + 30.0;
    }
    let mut y = y + 40.0;
    let shown = if of.is_whole { of.agreed.len() } else { of.agreed.len().min(SETTLED) };
    let link_wide = width(|l| &l.small, SHOW) + 16.0;
    let inner = room - 42.0 - link_wide - 36.0;
    let highs: Vec<f64> = of.agreed.iter().take(shown).map(|one| 20.0 + 19.5 * looks(|l| Pen::lines(&l.plain, &one.words, inner)).clamp(1, 4) as f64 + 18.0).collect();
    form.paint(rect(SIDE, y, room, 12.0 + highs.iter().sum::<f64>()), |pen, t, area| pen.round(area, ROUND, &card(t)));
    y += 6.0;
    for (one, high) in of.agreed.iter().zip(&highs) {
        let color = one.color;
        form.paint(rect(SIDE + 18.0, y + 15.0, 10.0, 10.0), move |pen, _, area| pen.disc(area, &rgb(color)));
        paragraph(form, |l| &l.plain, Ink::Dark, &one.words, SIDE + 42.0, y + 10.0, 19.5, inner);
        line(form, |l| &l.small, Ink::Grey, &format!("{}, {}", one.kind, soft(&crate::calls::page::on_day(one.date, now))), rect(SIDE + 42.0, y + high - 28.0, inner, 18.0));
        let (mail, date) = (one.mail, one.date);
        let area = rect(SIDE + room - 34.0 - link_wide, y + (high - 28.0) / 2.0, link_wide, 28.0);
        form.press(area, 8.0, move || show(mail, date));
        line(form, |l| &l.small, Ink::Link, SHOW, rect(area.origin.x + 8.0, area.origin.y, link_wide - 8.0, 28.0));
        if let Some(entry) = one.entry.clone() {
            let off = rect(SIDE + room - 34.0, y + (high - 24.0) / 2.0, 24.0, 24.0);
            form.press(off, 12.0, move || put_off(&entry));
            text(form, off, "Take this off the list", |pen, t, area, _| pen.icon(&t.icons.close, area.origin.x + 7.0, area.origin.y + 7.0, 10.0, &ink(t, Ink::Grey)));
        }
        y += high;
    }
    y += 6.0;
    if of.agreed.len() > SETTLED {
        link(form, SIDE + 8.0, y + 4.0, &if of.is_whole { "Show less".to_string() } else { format!("Show all {}", of.agreed.len()) }, unfold);
        y += 32.0;
    }
    y
}

const SHOW: &str = "Show the mail";

/// What stands beside the overview.
fn rail(form: &Form, of: &Whole, x: f64, mut y: f64, room: f64, now: u32) -> f64 {
    let page = form.page;
    if of.has_calendar {
        page.part("next");
        y = heading(form, x, y, room, "Next");
        let (title, under) = match &of.one.next {
            Some((_, title)) => (title.as_str(), of.next_long.as_str()),
            None => ("No meeting planned", if of.may_invite { "Invite them" } else { "" }),
        };
        let area = rect(x, y, room, if under.is_empty() { 47.0 } else { 66.0 });
        match of.one.next.as_ref().map(|next| next.0) {
            Some(start) => form.press(area, ROUND, move || go_to_day(start)),
            None if of.may_invite => form.press(area, ROUND, invite),
            None => {}
        }
        form.paint(area, |pen, t, area| pen.round(area, ROUND, &card(t)));
        line(form, |l| &l.bold, Ink::Dark, title, rect(x + 16.0, y + 13.0, room - 32.0, 20.0));
        line(form, |l| &l.small, Ink::Grey, under, rect(x + 16.0, y + 33.0, room - 32.0, 18.0));
        y += area.size.height + 24.0;
    }
    y = people(form, &of.one.firm, x, y, room, now);
    if !of.files.is_empty() {
        page.part("files");
        line(form, |l| &l.strong, Ink::Dark, "Latest files", rect(x, y, room, 20.0));
        let count: usize = of.files.iter().map(Item::count).sum();
        let words = format!("All {count}");
        let wide = width(|l| &l.plain, &words) + 16.0;
        link(form, x + room - wide + 8.0, y - 4.0, &words, || turn_to(Tab::Files));
        y += 30.0;
        let wide = (room - 10.0) / 2.0;
        for (n, item) in of.files.iter().take(LATEST).enumerate() {
            small(form, item, x + n as f64 * (wide + 10.0), y, wide);
        }
        y += 104.0 + 24.0 + 24.0;
    }
    y - 24.0
}

fn people(form: &Form, firm: &Firm, x: f64, y: f64, room: f64, now: u32) -> f64 {
    if firm.people.is_empty() {
        return y;
    }
    form.page.part("people");
    let shown = firm.people.len().min(PEOPLE);
    let mut y = heading(form, x, y, room, &if firm.people.len() > shown { format!("People, the {shown} closest of {}", firm.people.len()) } else { "People".into() });
    form.paint(rect(x, y, room, 12.0 + 47.0 * shown as f64), |pen, t, area| pen.round(area, ROUND, &card(t)));
    y += 6.0;
    for person in firm.people.iter().take(shown) {
        let to = person.address.clone();
        form.press(rect(x + 6.0, y, room - 12.0, 47.0), 11.0, move || write(&to));
        face(form, &person.name, &person.address, true, rect(x + 16.0, y + 8.5, 30.0, 30.0));
        line(form, |l| &l.bold, Ink::Dark, if person.name.is_empty() { &person.address } else { &person.name }, rect(x + 56.0, y + 6.0, room - 72.0, 19.0));
        line(form, |l| &l.small, Ink::Grey, &format!("Last mail {}", soft(&when::in_list(person.last, now))), rect(x + 56.0, y + 24.0, room - 72.0, 17.0));
        y += 47.0;
    }
    y + 6.0 + 24.0
}

/// Everything in the order in which it happened, what comes first.
fn timeline(form: &Form, of: &Whole, y: f64, room: f64, now: u32) -> f64 {
    let there = |kind: Kind| of.moments.iter().any(|one| one.kind == kind);
    let kinds = std::iter::once((None, "Everything")).chain(Kind::ALL.into_iter().filter(|one| there(one.0) || of.kind == Some(one.0)).map(|(kind, name)| (Some(kind), name)));
    let all = kinds.map(|(kind, name)| Chip { name: name.into(), count: None, is_on: of.kind == kind, act: Box::new(move || filter(kind)) }).collect();
    let mut y = chips(form, SIDE, y, room, usize::MAX, all) + 22.0;
    let shown: Vec<&Moment> = of.moments.iter().filter(|one| of.kind.is_none_or(|kind| one.kind == kind)).collect();
    if shown.is_empty() {
        line(form, |l| &l.said, Ink::Grey, "Nothing of this kind yet.", rect(SIDE, y, room, 20.0));
        return y + 20.0;
    }
    for group in shown.chunk_by(|a, b| age(a.time, now) == age(b.time, now)) {
        let name = age(group[0].time, now);
        form.page.part(&format!("group {name}"));
        line(form, |l| &l.strong, Ink::Dark, &name, rect(SIDE, y, room, 20.0));
        y += 26.0;
        // What comes next stands at the top of its group, and else what was last.
        for one in group {
            y = moment(form, one, y, room, now);
        }
        y += 14.0;
    }
    y
}

fn moment(form: &Form, one: &Moment, y: f64, room: f64, now: u32) -> f64 {
    form.page.part(&format!("moment {:?} {} {}", one.kind, one.time, one.title));
    let date = if one.time > now { soft_date(one.time, now) } else { crate::calls::page::on_day(one.time, now) };
    let used = width(|l| &l.small, &date);
    let (left, inner) = (SIDE + 48.0, room - 48.0 - used - 24.0);
    let lines = looks(|l| Pen::lines(&l.bold, &one.title, inner)).clamp(1, 2);
    let high = 11.0 + 19.5 * lines as f64 + 18.0 + 14.0;
    let to = one.to;
    form.hit(rect(SIDE, y, room, high), 12.0, move || super::follow(to));
    if let super::To::File(mail, n) = to {
        form.twice(move || crate::papers::open_twice(mail, n));
    }
    let (kind, stand) = (one.kind, one.stand);
    form.paint(rect(SIDE, y, 34.0, high), move |pen, t, area| {
        let (x, y) = (area.origin.x, area.origin.y);
        pen.fill(rect(x + 16.0, y, 2.0, area.size.height), &hair(t));
        // Whatever has no colour of its own is grey.
        let stand = match kind { Kind::Mail => stand, Kind::Call | Kind::Meeting => Some(Stand::Theirs), Kind::Agreed => Some(Stand::Good), Kind::File => None };
        let (ground, color) = stand.map_or_else(|| (rgb(if t.dark { 0x36393f } else { 0xebecef }), ink(t, Ink::Soft)), |stand| (stand.ground(t), stand.ink(t)));
        pen.disc(rect(x + 1.0, y + 9.0, 32.0, 32.0), &ground);
        let icon = match kind { Kind::Mail => &t.icons.email, Kind::Call => &t.icons.calls, Kind::Meeting => &t.icons.today, Kind::Agreed => &t.icons.check, Kind::File => &t.icons.papers };
        pen.icon(icon, x + 9.0, y + 17.0, 16.0, &color);
    });
    let title = one.title.clone();
    text(form, rect(left, y + 11.0, inner, 19.5 * lines as f64), &title, move |pen, t, area, words| looks(|l| pen.paragraph(&l.bold, &ink(t, Ink::Dark), words, area.origin.x, area.origin.y, 19.5, area.size.width, lines)));
    line(form, |l| &l.small, Ink::Grey, &one.about, rect(left, y + 11.0 + 19.5 * lines as f64, inner, 18.0));
    line(form, |l| &l.small, Ink::Grey, &date, rect(SIDE + room - used - 10.0, y + 11.0, used + 2.0, 19.5));
    y + high
}

/// "Tomorrow", "In 4 days" or "8 Jan" for what is still to come.
fn soft_date(time: u32, now: u32) -> String {
    let days = (when::midnight(time, 0).saturating_sub(when::midnight(now, 0)) + 43_200) / 86_400;
    match days { 0 => "Today".into(), 1 => "Tomorrow".into(), 2..=21 => format!("In {days} days"), _ => super::day(time, now) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u32 = 86_400;

    #[test]
    fn says_since_when_something_is_open() {
        let now = when::midnight(1_798_416_000, 0) + 12 * 3_600;
        let of = |is_yours: bool, ago: u32| since(&Due { is_yours, name: "Laura Chen".into(), date: now - ago * DAY, ..Due::default() }, now);
        assert_eq!([of(true, 0), of(true, 1), of(false, 0)], ["Laura Chen, since today", "Laura Chen, since yesterday", "You wrote to Laura Chen today"]);
        assert!(of(false, 3).starts_with("You wrote to Laura Chen on ") && !of(false, 3).contains("today"));
    }

    #[test]
    fn says_how_far_away_it_is() {
        let now = when::midnight(1_798_416_000, 0) + 12 * 3_600;
        assert_eq!([soft_date(now + 3_600, now), soft_date(now + DAY, now), soft_date(now + 4 * DAY, now)], ["Today", "Tomorrow", "In 4 days"]);
    }
}
