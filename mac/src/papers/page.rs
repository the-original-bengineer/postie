//! All files as pictures of what they are: in shelves by client, by date, or as a list that can be sorted. A press opens more about one beside them, with the mail that it came with and what was before it.
use engine::papers::Kind;

use super::{close_look, look, looked, open_file, open_twice, show_kind, show_who, sort_by, turn_to, typed, whole};
use crate::button::Pick;
use crate::calls::page::{Ink, capsule, capsule_wide, card, line, link, looks, paragraph, width};
use crate::client::{logo, open as open_client, page::soft};
use crate::draw::{Pen, rect, rgb};
use crate::forms::{Form, Page};
use crate::look::{Chip, ROUND, SIDE, TILE, Tile, age, chips, columns, cover, grid as beside, hair, head, stand, tile};

const VIEWS: [(Pick, &str); 3] = [(|i| &i.shelf, "By client"), (|i| &i.today, "By date"), (|i| &i.rows, "List")];
const LEAST: f64 = 148.0;
const ACROSS: f64 = 16.0;
const DOWN: f64 = 14.0;
const LINE: f64 = 46.0;
/// So many lines of tiles of one client are seen at first.
const ROWS: usize = 2;
/// So many files are on the page. The line to find something has the rest.
const MOST: usize = 400;
/// What stands beside the files when one of them is looked at.
pub const LOOK: f64 = 304.0;
const OLDER: usize = 8;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View {
    #[default]
    Client,
    Date,
    List,
}

impl View {
    pub const ALL: [Self; 3] = [Self::Client, Self::Date, Self::List];
}

/// An older version of a file, or the next one in a pile.
#[derive(Clone, Debug, PartialEq)]
pub struct Older {
    pub mail: u32,
    pub n: usize,
    pub name: String,
    pub day: String,
}

/// A file with its versions, or a pile of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub tile: Tile,
    pub mail: u32,
    pub n: usize,
    pub date: u32,
    pub day: String,
    /// Whom it is with, and whether that is a client.
    pub firm: engine::firms::Firm,
    pub is_client: bool,
    /// Empty for the person themselves.
    pub from: String,
    /// So many of a kind lie here, or 1.
    pub many: usize,
    pub older: Vec<Older>,
}

impl Item {
    pub fn count(&self) -> usize {
        self.many
    }

    fn sender(&self) -> &str {
        if self.from.is_empty() { "You" } else { &self.from }
    }

    pub fn about_from(&self) -> String {
        format!("{}, {}", self.sender(), soft(&self.day))
    }

    fn about_client(&self) -> String {
        format!("{}, {}", self.firm.name, soft(&self.day))
    }
}

/// What the person has chosen on this page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sight {
    pub view: View,
    pub sort: Option<(usize, bool)>,
    pub typed: String,
    pub kind: Option<Kind>,
    /// Only what they have sent themselves, or only what others have.
    pub is_mine: Option<bool>,
}

impl Sight {
    /// Whether this is what the person looks for, whatever its kind.
    fn has(&self, one: &Item) -> bool {
        self.is_mine.is_none_or(|is_mine| is_mine == one.from.is_empty()) && self.typed.to_lowercase().split_whitespace().all(|word| {
            let has = |text: &str| text.to_lowercase().contains(word);
            has(&one.tile.name) || has(&one.firm.name) || has(&one.firm.place) || has(one.sender()) || one.older.iter().any(|older| has(&older.name))
        })
    }
}

fn words(count: usize) -> String {
    if count == 1 { "1 file".into() } else { format!("{} files", crate::grouped(count as u64)) }
}

fn sum(all: &[&Item]) -> usize {
    all.iter().map(|one| one.many).sum()
}

/// Puts it all on the page. The files come with the newest first, those of the clients before the others.
pub fn fill(page: &Page, all: &[Item], sight: &Sight, now: u32) {
    let form = Form::new(page);
    let room = (page.frame().size.width - 2.0 * SIDE).max(200.0);
    let y = head(&form, SIDE, room, "Files", "What went back and forth, the newest version on top.", (&sight.typed, "Name, client or sender"), &VIEWS, sight.view as usize, typed, |n| turn_to(View::ALL[n]));
    let found: Vec<&Item> = all.iter().filter(|one| sight.has(one)).collect();
    let mut capsules: Vec<Chip> = std::iter::once((None, "All")).chain(Kind::ALL.into_iter().map(|(kind, name)| (Some(kind), name))).filter_map(|(kind, name)| {
        let count = found.iter().filter(|one| kind.is_none_or(|kind| one.tile.kind == kind)).map(|one| one.many).sum();
        (count > 0 || kind == sight.kind).then(|| Chip { name: name.into(), count: Some(count), is_on: sight.kind == kind, act: Box::new(move || show_kind(kind)) })
    }).collect();
    let gap = capsules.len();
    capsules.extend([(false, "From them"), (true, "From you")].map(|(is_mine, name)| {
        let is_on = sight.is_mine == Some(is_mine);
        Chip { name: name.into(), count: None, is_on, act: Box::new(move || show_who((!is_on).then_some(is_mine))) }
    }));
    let y = chips(&form, SIDE, y, room, gap, capsules) + 26.0;
    let shown: Vec<&Item> = found.into_iter().filter(|one| sight.kind.is_none_or(|kind| one.tile.kind == kind)).collect();
    let end = if shown.is_empty() {
        line(&form, |l| &l.said, Ink::Grey, "No file fits that.", rect(SIDE, y, room, 20.0));
        y + 20.0
    } else {
        match sight.view {
            View::Client => shelves(&form, &shown, y, room),
            View::Date => dates(&form, shown, y, room, now),
            View::List => list(&form, shown, sight.sort, y, room),
        }
    };
    page.end(end + SIDE);
}

/// Files beside and under each other. Gives where they end.
pub fn grid(form: &Form, all: &[Item], x: f64, y: f64, room: f64, least: f64, about: impl Fn(&Item) -> String) -> f64 {
    tiles(form, &all.iter().collect::<Vec<_>>(), x, y, room, least, about)
}

fn tiles(form: &Form, all: &[&Item], x: f64, y: f64, room: f64, least: f64, about: impl Fn(&Item) -> String) -> f64 {
    let (count, wide) = beside(room, least, ACROSS);
    for (n, one) in all.iter().enumerate() {
        form.page.part(&format!("file {} {}", one.mail, one.n));
        let (mail, file) = (one.mail, one.n);
        let own = Tile { about: about(one), is_on: looked() == Some((mail, file)), ..one.tile.clone() };
        tile(form, x + (n % count) as f64 * (wide + ACROSS), y + (n / count) as f64 * (TILE + DOWN), wide, &own, move || look(mail, file));
        form.twice(move || open_twice(mail, file));
    }
    y + all.len().div_ceil(count) as f64 * (TILE + DOWN) - DOWN
}

/// The same without the names under it, for the page of a client.
pub fn small(form: &Form, one: &Item, x: f64, y: f64, wide: f64) {
    let (mail, n) = (one.mail, one.n);
    let own = Tile { is_on: looked() == Some((mail, n)), ..one.tile.clone() };
    form.press(rect(x, y, wide, 104.0 + 24.0), 14.0, move || look(mail, n));
    form.twice(move || open_twice(mail, n));
    form.paint(rect(x, y, wide, 104.0), move |pen, t, area| stand(pen, t, &own, area, 0.7, 0.78));
    line(form, |l| &l.small, Ink::Dark, &one.tile.name, rect(x, y + 108.0, wide, 17.0));
}

/// A shelf for each client, and then those of everybody else.
fn shelves(form: &Form, all: &[&Item], mut y: f64, room: f64) -> f64 {
    let (count, _) = beside(room, LEAST, ACROSS);
    let mut shelves: Vec<(&str, Vec<&Item>)> = vec![];
    for one in all {
        match shelves.iter_mut().find(|shelf| shelf.0 == one.firm.place) {
            Some(shelf) => shelf.1.push(one),
            None => shelves.push((&one.firm.place, vec![one])),
        }
    }
    let (mut left, mut others) = (MOST, false);
    let total = shelves.len();
    for (n, (place, files)) in shelves.into_iter().enumerate() {
        if left == 0 {
            form.page.part("rest");
            line(form, |l| &l.plain, Ink::Grey, &format!("and files with {} more. Type a name above to find them.", total - n), rect(SIDE, y, room, 20.0));
            return y + 20.0;
        }
        let firm = &files[0].firm;
        if !files[0].is_client && !others && n > 0 {
            form.page.part("others");
            line(form, |l| &l.strong, Ink::Grey, "Everyone else", rect(SIDE, y, room, 24.0));
            y += 40.0;
        }
        others |= !files[0].is_client;
        form.page.part(&format!("of {place}"));
        logo(form, firm, rect(SIDE, y, 28.0, 28.0));
        let used = line(form, |l| &l.strong, Ink::Dark, &firm.name, rect(SIDE + 38.0, y, room - 230.0, 28.0));
        line(form, |l| &l.plain, Ink::Grey, &words(sum(&files)), rect(SIDE + 48.0 + used, y, 90.0, 28.0));
        if files[0].is_client {
            let (words, place) = ("Open client", place.to_string());
            link(form, SIDE + room - width(|l| &l.plain, words) - 12.0, y, words, move || open_client(&place));
        }
        y += 40.0;
        let shown = if whole(place) || files.len() <= count * ROWS { files.len() } else { count * ROWS };
        y = tiles(form, &files[..shown], SIDE, y, room, LEAST, Item::about_from);
        left = left.saturating_sub(shown);
        if shown < files.len() {
            form.page.part(&format!("all of {place}"));
            let place = place.to_string();
            link(form, SIDE - 8.0, y + 8.0, &format!("Show all {}", files.len()), move || super::unfold(&place));
            y += 36.0;
        }
        y += 30.0;
    }
    y - 30.0
}

fn dates(form: &Form, mut all: Vec<&Item>, mut y: f64, room: f64, now: u32) -> f64 {
    all.sort_by_key(|one| std::cmp::Reverse(one.date));
    let more = all.len().saturating_sub(MOST);
    all.truncate(MOST);
    let name = |one: &Item| match &*age(one.date, now) { "Today" | "The last days" | "Coming up" => "The last 7 days".to_string(), name => name.to_string() };
    for group in all.chunk_by(|a, b| name(a) == name(b)) {
        let title = name(group[0]);
        form.page.part(&format!("group {title}"));
        let used = line(form, |l| &l.strong, Ink::Dark, &title, rect(SIDE, y, room - 100.0, 28.0));
        line(form, |l| &l.plain, Ink::Grey, &words(sum(group)), rect(SIDE + 10.0 + used, y, 90.0, 28.0));
        y = tiles(form, group, SIDE, y + 40.0, room, LEAST, Item::about_client) + 30.0;
    }
    rest(form, more, y, room)
}

fn rest(form: &Form, more: usize, y: f64, room: f64) -> f64 {
    if more == 0 {
        return y - 30.0;
    }
    form.page.part("rest");
    line(form, |l| &l.plain, Ink::Grey, &format!("and {} more. Type a name above to find them.", crate::grouped(more as u64)), rect(SIDE, y, room, 20.0));
    y + 20.0
}

/// Sorts by one of the columns. The newest and those with the most versions come first.
fn in_order(all: &mut [&Item], by: usize, turned: bool) {
    let low = |text: &str| text.to_lowercase();
    all.sort_by(|a, b| {
        let how = match by {
            0 => low(&a.tile.name).cmp(&low(&b.tile.name)),
            1 => low(&a.firm.name).cmp(&low(&b.firm.name)),
            2 => low(a.sender()).cmp(&low(b.sender())),
            3 => (b.older.len(), b.many).cmp(&(a.older.len(), a.many)),
            _ => b.date.cmp(&a.date),
        };
        if turned { how.reverse() } else { how }
    });
}

fn list(form: &Form, mut all: Vec<&Item>, sort: Option<(usize, bool)>, y: f64, room: f64) -> f64 {
    let (by, turned) = sort.unwrap_or((4, false));
    in_order(&mut all, by, turned);
    let more = all.len().saturating_sub(MOST);
    all.truncate(MOST);
    let is_wide = room >= 760.0;
    let (from, versions, date) = (if is_wide { 150.0 } else { 0.0 }, if is_wide { 110.0 } else { 0.0 }, 92.0);
    let rest_ = room - from - versions - date;
    let name = (rest_ * 0.62).floor();
    let at = [SIDE + 6.0, SIDE + name, SIDE + rest_, SIDE + rest_ + from, SIDE + rest_ + from + versions];
    let names = [("Name", at[0], name), ("Client", at[1], rest_ - name), ("From", at[2], from), ("Versions", at[3], versions), ("Date", at[4], date)];
    let names: Vec<_> = names.into_iter().filter(|one| one.2 > 0.0).collect();
    // A column that is left out is never the one that was pressed.
    let which: Vec<usize> = if is_wide { (0..5).collect() } else { vec![0, 1, 4] };
    let shown = which.iter().position(|n| *n == by).map(|n| (n, turned));
    let mut y = columns(form, y, SIDE, room, &names, shown, move |n| sort_by(which[n]));
    for one in &all {
        form.page.part(&format!("file {} {}", one.mail, one.n));
        let area = rect(SIDE - 6.0, y, room + 12.0, LINE);
        let (mail, n) = (one.mail, one.n);
        if looked() == Some((mail, n)) {
            form.paint(area, |pen, t, area| pen.round(area, 9.0, &rgb(if t.dark { 0x1c3f66 } else { 0xd9eaff })));
        }
        form.hit(area, 9.0, move || look(mail, n));
        form.twice(move || open_twice(mail, n));
        let (kind, color) = (one.tile.kind, one.tile.color);
        form.paint(rect(at[0], y + 7.0, 26.0, 32.0), move |pen: &Pen, _, area| {
            let (w, h) = if kind == Kind::Deck { (26.0, 16.0) } else { (24.6, 32.0) };
            cover(pen, kind, color, rect(area.origin.x + (26.0 - w) / 2.0, area.origin.y + (32.0 - h) / 2.0, w, h));
        });
        line(form, |l| &l.bold, Ink::Dark, &one.tile.name, rect(at[0] + 38.0, y, name - 60.0, LINE));
        line(form, |l| &l.plain, Ink::Dark, &one.firm.name, rect(at[1], y, rest_ - name - 12.0, LINE));
        if is_wide {
            line(form, |l| &l.plain, Ink::Dark, one.sender(), rect(at[2], y, from - 12.0, LINE));
            line(form, |l| &l.plain, Ink::Dark, &one.tile.badge, rect(at[3], y, versions - 12.0, LINE));
        }
        line(form, |l| &l.plain, Ink::Dark, &one.day, rect(at[4], y, date, LINE));
        form.paint(rect(SIDE, y + LINE, room, 1.0), |pen, t, area| pen.fill(area, &hair(t)));
        y += LINE + 1.0;
    }
    rest(form, more, y + 30.0, room)
}

/// What a file of this kind is called alone.
fn called(one: &Item) -> &'static str {
    let low = one.tile.name.to_lowercase();
    match one.tile.kind {
        Kind::Contract => "Contract",
        Kind::Bill if one.many > 1 => "Quotes and invoices",
        Kind::Bill if ["quot", "estimate", "angebot", "devis", "offerte"].iter().any(|word| low.contains(word)) => "Quote",
        Kind::Bill if low.contains("receipt") => "Receipt",
        Kind::Bill => "Invoice",
        Kind::Order if one.many > 1 => "Orders",
        Kind::Order => "Order",
        Kind::Deck => "Deck",
        Kind::Table => "Sheet",
        Kind::Document => "Document",
    }
}

/// More about the file that was pressed, beside all of them.
pub fn preview(page: &Page, one: &Item) {
    let form = Form::new(page);
    let (x, room) = (20.0, page.frame().size.width - 40.0);
    line(&form, |l| &l.strong, Ink::Dark, called(one), rect(x, 18.0, room - 40.0, 22.0));
    let shut = rect(x + room - 27.0, 12.0, 34.0, 34.0);
    form.known("Close the preview", shut);
    form.press(shut, 17.0, close_look);
    form.paint(shut, |pen, t, area| pen.icon(&t.icons.close, area.origin.x + 11.0, area.origin.y + 11.0, 12.0, &crate::calls::page::ink(t, Ink::Dark)));
    page.part("cover");
    let (mail, n, own) = (one.mail, one.n, one.tile.clone());
    form.press(rect(x, 58.0, room, 250.0), 14.0, move || open_file(mail, n));
    form.known("Open", rect(x, 58.0, room, 250.0));
    form.paint(rect(x, 58.0, room, 250.0), move |pen, t, area| stand(pen, t, &own, area, 0.76, 0.88));
    page.part("name");
    let mut y = 326.0;
    let lines = looks(|l| Pen::lines(&l.write_bold, &one.tile.name, room)).clamp(1, 4) as f64;
    y += paragraph(&form, |l| &l.write_bold, Ink::Dark, &one.tile.name, x, y, 21.5, room).min(21.5 * lines) + 4.0;
    let from = if one.from.is_empty() { "You sent it".to_string() } else { format!("From {}", one.from) };
    y += paragraph(&form, |l| &l.plain, Ink::Grey, &format!("{}. {from}, {}.", one.firm.name, soft(&one.day)), x, y, 19.5, room) + 18.0;
    let show = capsule_wide("Show the mail", 14.0, Some(|i| &i.email));
    capsule(&form, rect(x, y, room - show - 8.0, 38.0), None, if matches!(crate::files::stage(mail, n).0, crate::files::Stage::Coming(_)) { "Opening\u{2026}" } else { "Open" }, true, move || open_file(mail, n));
    capsule(&form, rect(x + room - show, y, show, 38.0), Some(|i| &i.email), "Show the mail", false, move || crate::claude::go_to(mail));
    y += 54.0;
    if !one.older.is_empty() {
        page.part("older");
        line(&form, |l| &l.strong, Ink::Dark, &if one.many > 1 { format!("The latest of {}", one.many) } else { "Older versions".into() }, rect(x, y, room, 20.0));
        y += 28.0;
        let shown = &one.older[..one.older.len().min(OLDER)];
        form.paint(rect(x, y, room, 8.0 + 35.0 * shown.len() as f64), |pen, t, area| pen.round(area, ROUND, &card(t)));
        y += 4.0;
        for older in shown {
            let (mail, n) = (older.mail, older.n);
            form.press(rect(x + 6.0, y, room - 12.0, 35.0), 11.0, move || open_file(mail, n));
            let wide = width(|l| &l.small, &older.day);
            line(&form, |l| &l.plain, Ink::Dark, &older.name, rect(x + 16.0, y, room - 42.0 - wide, 35.0));
            line(&form, |l| &l.small, Ink::Grey, &older.day, rect(x + room - 16.0 - wide, y, wide + 2.0, 35.0));
            y += 35.0;
        }
        y += 4.0;
    }
    page.end(y + 20.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str, firm: &str, from: &str, date: u32, older: usize) -> Item {
        let old = Older { mail: 1, n: 0, name: "Menu.pdf".into(), day: String::new() };
        Item {
            tile: Tile { kind: Kind::Document, color: 0, name: name.into(), about: String::new(), badge: String::new(), is_pile: false, is_on: false }, mail: 0, n: 0, date, day: String::new(),
            firm: engine::firms::Firm { name: firm.into(), place: "chenandmoss.example".into(), ..Default::default() }, is_client: true, from: from.into(), many: 1, older: vec![old; older],
        }
    }

    #[test]
    fn finds_a_file_by_its_name_its_client_and_its_sender() {
        let one = item("Spring menu.pdf", "Chen & Moss", "Laura Chen", 10, 0);
        let has = |typed: &str, is_mine: Option<bool>| Sight { typed: typed.into(), is_mine, ..Sight::default() }.has(&one);
        assert!(has("", None) && has("spring chen", None) && has("laura", Some(false)) && !has("laura", Some(true)) && !has("autumn", None));
    }

    #[test]
    fn sorts_the_list() {
        let (a, b, c) = (item("alder.pdf", "Weber", "", 10, 2), item("Birch.pdf", "Chen", "Laura", 30, 0), item("cedar.pdf", "Lund", "Maja", 20, 1));
        let order = |by: usize, turned: bool| { let mut all = vec![&c, &a, &b]; in_order(&mut all, by, turned); all.iter().map(|one| one.tile.name.chars().next().unwrap().to_ascii_lowercase()).collect::<String>() };
        assert_eq!([order(0, false), order(1, false), order(2, false), order(3, false), order(4, false), order(4, true)], ["abc", "bca", "bca", "acb", "bca", "acb"]);
    }
}
