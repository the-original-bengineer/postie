//! What the pages of the clients and of the files share: whose turn it is and its colour, the colour of a company, the capsules to choose a view, the line to find something, the bars of the last weeks,
//! and a file as a picture of what is in it. A file is not fetched for that, so its cover says what kind it is and whom it is from.
use dispatch2::DispatchQueue;
use engine::firms::{PIECES, TALKED};
use engine::papers::Kind;
use engine::when;
use objc2_core_foundation::CGRect;

use crate::button::Pick;
use crate::calls::page::{Ink, button, card, ink, line, lit, looks, width};
use crate::client::text;
use crate::draw::{Color, Pen, Theme, rect, rgb, rgba};
use crate::forms::Form;

/// Around what stands on such a page.
pub const SIDE: f64 = 30.0;
pub const TOP: f64 = 26.0;
/// The corners of a card, and how high the capsules of a page are.
pub const ROUND: f64 = 16.0;
pub const HIGH: f64 = 38.0;
const CHIP: f64 = 30.0;
/// The cover of a file with its name under it, and the least width of one.
pub const COVER: f64 = 156.0;
const NAMED: f64 = 42.0;

/// How it stands with a client.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stand {
    Yours,
    Theirs,
    Quiet,
    #[default]
    Good,
}

impl Stand {
    pub const ALL: [Self; 4] = [Self::Yours, Self::Theirs, Self::Quiet, Self::Good];

    pub fn name(self) -> &'static str {
        match self {
            Self::Yours => "Your turn",
            Self::Theirs => "Their turn",
            Self::Quiet => "Gone quiet",
            Self::Good => "All good",
        }
    }

    pub fn dot(self) -> u32 {
        match self {
            Self::Yours => 0xf5871f,
            Self::Theirs => 0x3f7fe8,
            Self::Quiet => 0x8a55d8,
            Self::Good => 0x2f9e5b,
        }
    }

    pub fn ink(self, t: &Theme) -> Color {
        let (light, dark) = match self {
            Self::Yours => (0x8f4700, 0xffc78a),
            Self::Theirs => (0x0a4fae, 0xa9ceff),
            Self::Quiet => (0x6a35b8, 0xd3bbff),
            Self::Good => (0x17663a, 0x9be0b5),
        };
        rgb(if t.dark { dark } else { light })
    }

    pub fn ground(self, t: &Theme) -> Color {
        let (light, dark) = match self {
            Self::Yours => (0xffe9d1, 0x4d3518),
            Self::Theirs => (0xdeebff, 0x1f3a60),
            Self::Quiet => (0xefe6fc, 0x3b2b56),
            Self::Good => (0xdff3e6, 0x1f4430),
        };
        rgb(if t.dark { dark } else { light })
    }
}

/// A company has one colour on all of these pages, told by its address.
pub fn tint(place: &str) -> u32 {
    const ALL: [u32; 11] = [0x1f7a6d, 0xb4472f, 0x7a5230, 0x2f62c4, 0xb7791f, 0x2b8fb0, 0x6b5a8e, 0x3d4754, 0x5d7d2a, 0x8a2f55, 0xd0632b];
    ALL[place.bytes().fold(0_u32, |all, byte| all.wrapping_mul(31).wrapping_add(byte.into())) as usize % ALL.len()]
}

/// The first letter of a company on its colour, where there is no logo.
pub fn letter(pen: &Pen, t: &Theme, name: &str, color: u32, area: CGRect) {
    pen.disc(area, &rgb(color));
    let first: String = name.trim().chars().next().map_or("?".into(), |c| c.to_uppercase().collect());
    looks(|l| {
        let font = match area.size.width { wide if wide > 44.0 => &l.head, wide if wide > 32.0 => &l.title, _ => &l.bold };
        pen.text(font, &t.on_accent, &first, area.origin.x + (area.size.width - font.width(&first)) / 2.0, area.origin.y, area.size.height, area.size.width);
    });
}

/// The line between two lines, and under the names of columns.
pub fn hair(t: &Theme) -> Color {
    rgb(if t.dark { 0x383b42 } else { 0xe4e7ec })
}

/// What a cover stands on.
fn stage(t: &Theme) -> Color {
    if t.contrast { t.line.clone() } else { rgb(if t.dark { 0x33363d } else { 0xeceff4 }) }
}

pub fn pill_wide(words: &str) -> f64 {
    width(|l| &l.tag, words) + 18.0
}

/// A few words on the colour of how it stands, from here on.
pub fn pill(form: &Form, x: f64, middle: f64, words: &str, stand: Stand) {
    let area = rect(x, middle - 10.5, pill_wide(words), 21.0);
    text(form, area, words, move |pen, t, area, words| {
        pen.round(area, 10.5, &stand.ground(t));
        looks(|l| _ = pen.text(&l.tag, &stand.ink(t), words, area.origin.x + 9.0, area.origin.y, 21.0, area.size.width));
    });
}

pub fn views_wide(all: &[(Pick, &str)]) -> f64 {
    all.iter().map(|(_, name)| view_wide(name)).sum::<f64>() + 6.0
}

fn view_wide(name: &str) -> f64 {
    width(|l| &l.bold, name) + 51.0
}

/// The ways to see a page beside each other in one capsule, each with its picture.
pub fn views(form: &Form, x: f64, y: f64, all: &[(Pick, &'static str)], now: usize, act: impl Fn(usize) + Clone + 'static) {
    form.paint(rect(x, y, views_wide(all), HIGH), |pen, t, area| pen.round(area, HIGH / 2.0, &button(t)));
    let (mut at, high) = (x + 3.0, HIGH - 6.0);
    for (n, (icon, name)) in all.iter().enumerate() {
        let (area, is_on, icon, act) = (rect(at, y + 3.0, view_wide(name), high), n == now, *icon, act.clone());
        if !is_on {
            form.press(area, high / 2.0, move || act(n));
        }
        text(form, area, name, move |pen, t, area, words| {
            if is_on {
                let ground = lit(t);
                if t.dark { pen.round(area, high / 2.0, &ground) } else { pen.shadowed(1.0, 3.0, &rgba(0x142850, 0.2), || pen.round(area, high / 2.0, &ground)) }
            }
            let dark = ink(t, Ink::Dark);
            pen.icon(icon(&t.icons), area.origin.x + 14.0, area.origin.y + 8.0, 16.0, &dark);
            looks(|l| _ = pen.text(&l.bold, &dark, words, area.origin.x + 37.0, area.origin.y, high, area.size.width));
        });
        at += view_wide(name);
    }
}

/// How wide the two arrows are together.
pub const ARROWS: f64 = 72.0;

/// Goes back and on, with two arrows in one capsule that `names` says for whoever listens.
pub fn arrows(form: &Form, x: f64, y: f64, names: [&'static str; 2], act: impl Fn(isize) + Clone + Send + 'static) {
    form.paint(rect(x, y, ARROWS, HIGH), |pen, t, area| pen.round(area, HIGH / 2.0, &button(t)));
    let icons: [Pick; 2] = [|i| &i.back, |i| &i.next];
    for (n, (name, icon)) in names.into_iter().zip(icons).enumerate() {
        let (area, act) = (rect(x + 3.0 + n as f64 * 33.0, y + 3.0, 33.0, HIGH - 6.0), act.clone());
        form.press(area, (HIGH - 6.0) / 2.0, move || DispatchQueue::main().exec_async({ let act = act.clone(); move || act(if n == 0 { -1 } else { 1 }) }));
        form.known(name, area);
        form.paint(area, move |pen, t, area| pen.icon(icon(&t.icons), area.origin.x + 9.0, area.origin.y + 8.5, 15.0, &ink(t, Ink::Dark)));
    }
}

/// The line in which the person types to find something on this page.
pub fn find(form: &Form, area: CGRect, value: &str, hint: &'static str, then: impl Fn(String) + 'static) {
    form.paint(area, |pen, t, area| {
        pen.round(area, area.size.height / 2.0, &button(t));
        pen.icon(&t.icons.search, area.origin.x + 12.0, area.origin.y + 11.0, 16.0, &ink(t, Ink::Grey));
    });
    form.search(rect(area.origin.x + 34.0, area.origin.y + 10.0, area.size.width - 46.0, 18.0), value, hint, then);
}

/// The name of a page with a line under it, the line to find something and the ways to see it. Gives where the page goes on.
#[expect(clippy::too_many_arguments)]
pub fn head(form: &Form, x: f64, room: f64, title: &str, about: &str, (typed, hint): (&str, &'static str), all: &[(Pick, &'static str)], now: usize, find_: impl Fn(String) + 'static, act: impl Fn(usize) + Clone + 'static) -> f64 {
    let (views_room, field) = (views_wide(all), 210.0);
    // Where they do not fit beside the name they go under it.
    let is_beside = room > views_room + field + 24.0 + 220.0;
    let left = if is_beside { views_room + field + 36.0 } else { 0.0 };
    line(form, |l| &l.head, Ink::Dark, title, rect(x, TOP, room - left, 32.0));
    line(form, |l| &l.plain, Ink::Grey, about, rect(x, TOP + 35.0, room - left, 18.0));
    let (mut at, y) = if is_beside { (x + room - views_room - 12.0 - field, TOP + 8.0) } else { (x, TOP + 68.0) };
    find(form, rect(at, y, field, HIGH), typed, hint, find_);
    at += field + 12.0;
    views(form, at, y, all, now, act);
    if is_beside { TOP + 77.0 } else { y + HIGH + 24.0 }
}

/// One name to choose, with how many there are.
pub struct Chip {
    pub name: String,
    pub count: Option<usize>,
    pub is_on: bool,
    pub act: Box<dyn Fn()>,
}

/// Names to choose from, in as many lines as they need. A thin line stands before the one with the number `gap`. Gives where the next part begins.
pub fn chips(form: &Form, x: f64, y: f64, room: f64, gap: usize, all: Vec<Chip>) -> f64 {
    let (mut left, mut y) = (x, y);
    for (n, one) in all.into_iter().enumerate() {
        let count = one.count.map(|count| crate::grouped(count as u64)).unwrap_or_default();
        let more = if count.is_empty() { 0.0 } else { width(|l| &l.small, &count) + 6.0 };
        let wide = width(|l| &l.plain, &one.name) + more + 26.0;
        let line = if n == gap && left > x { 18.0 } else { 0.0 };
        if left > x && left + line + wide > x + room {
            (left, y) = (x, y + CHIP + 7.0);
        } else if line > 0.0 {
            form.paint(rect(left + 5.0, y + 5.0, 1.0, 20.0), |pen, t, area| pen.fill(area, &hair(t)));
            left += line;
        }
        let (area, is_on, act) = (rect(left, y, wide, CHIP), one.is_on, one.act);
        form.press(area, CHIP / 2.0, act);
        form.known(&if count.is_empty() { one.name.clone() } else { format!("{}, {count}", one.name) }, area);
        let name = one.name;
        form.paint(area, move |pen, t, area| {
            let (dark, white) = (ink(t, Ink::Dark), if t.dark { rgb(0x1f2126) } else { t.on_accent.clone() });
            let (ground, low) = if is_on { (dark.clone(), white.clone()) } else { (card(t), ink(t, Ink::Grey)) };
            pen.round(area, CHIP / 2.0, &ground);
            let used = looks(|l| pen.text(&l.plain, if is_on { &white } else { &dark }, &name, area.origin.x + 13.0, area.origin.y, CHIP, area.size.width));
            looks(|l| _ = pen.text(&l.small, &low, &count, area.origin.x + 19.0 + used, area.origin.y, CHIP, area.size.width));
        });
        left += wide + 7.0;
    }
    y + CHIP
}

pub fn white_wide(words: &str) -> f64 {
    width(|l| &l.half, words) + 32.0
}

/// A white capsule for what can be done, on a ground that has a colour.
pub fn white(form: &Form, area: CGRect, words: &str, act: impl Fn() + 'static) {
    let round = area.size.height / 2.0;
    form.press(area, round, act);
    text(form, area, words, move |pen, t, area, words| {
        pen.round(area, round, &lit(t));
        looks(|l| _ = pen.text(&l.half, &ink(t, Ink::Dark), words, area.origin.x + 16.0, area.origin.y, area.size.height, area.size.width));
    });
}

/// Under which name something of this moment stands among others: "Coming up", "Today", "The last days", "Earlier in December", "November" or "December 2025".
pub fn age(time: u32, now: u32) -> String {
    let (today, month) = (when::midnight(now, 0), when::month(time));
    let (name, year) = month.split_once(' ').unwrap_or((&month, ""));
    if time > now {
        "Coming up".into()
    } else if time >= today {
        "Today".into()
    } else if time >= when::midnight(now, 6) {
        "The last days".into()
    } else if month == when::month(now) {
        format!("Earlier in {name}")
    } else if when::month(now).ends_with(year) {
        name.into()
    } else {
        month
    }
}

/// How much of the height a piece with so many mails and calls takes. It is the same for every client, so two of them can be compared.
fn tall(count: u16) -> f64 {
    let count = f64::from(count);
    0.16 + 0.84 * count / (count + 4.0)
}

/// How much was written and said in the last weeks. While somebody is quiet, the time since then has their colour.
pub fn bars(pen: &Pen, t: &Theme, all: &[u16; PIECES], gap: f64, area: CGRect, is_middle: bool, is_quiet: bool) {
    let wide = (area.size.width - gap * (PIECES - 1) as f64) / PIECES as f64;
    let last = all.iter().rposition(|count| *count > 0);
    let (much, none, quiet) = (rgb(if t.dark { 0x4c86d6 } else { 0x8db8f3 }), rgb(if t.dark { 0x474b54 } else { 0xd5dae3 }), Stand::Quiet.ground(t));
    for (n, count) in all.iter().enumerate() {
        let high = if *count == 0 { 4.0 } else { (area.size.height * tall(*count)).round() };
        let y = area.origin.y + if is_middle { (area.size.height - high) / 2.0 } else { area.size.height - high };
        let color = if *count > 0 { &much } else if is_quiet && last.is_none_or(|last| n > last) { &quiet } else { &none };
        pen.round(rect(area.origin.x + n as f64 * (wide + gap), y, wide, high), if gap > 3.0 { 4.0 } else { 3.0 }, color);
    }
}

/// The months of the last weeks, each with how far along it begins.
pub fn months(now: u32) -> Vec<(f64, String)> {
    let mut all: Vec<(f64, String)> = vec![];
    for n in 0..TALKED {
        let name = when::month(when::midnight(now, i32::try_from(TALKED - 1 - n).unwrap_or(0)));
        let name = name.split(' ').next().unwrap_or_default().to_string();
        if all.last().is_none_or(|last| last.1 != name) {
            all.push((f64::from(n) / f64::from(TALKED), name));
        }
    }
    // Two names would lie over each other where the first month has only some days left.
    if all.len() > 1 && all[1].0 < 0.1 {
        all.remove(0);
    }
    all
}

/// The names of columns that can be sorted by, each with where it begins and how wide it is. The arrow stands behind the one that counts.
pub fn columns(form: &Form, y: f64, x: f64, room: f64, all: &[(&'static str, f64, f64)], sort: Option<(usize, bool)>, act: impl Fn(usize) + Clone + 'static) -> f64 {
    for (n, (name, left, wide)) in all.iter().enumerate() {
        let (is_on, up) = (sort.is_some_and(|sort| sort.0 == n), sort.is_some_and(|sort| sort.1));
        let used = width(if is_on { |l| &l.bold } else { |l| &l.half }, name);
        let act = act.clone();
        form.hit(rect(left - 6.0, y, (used + 26.0).min(*wide), 24.0), 7.0, move || act(n));
        line(form, if is_on { |l| &l.bold } else { |l| &l.half }, if is_on { Ink::Dark } else { Ink::Grey }, name, rect(*left, y, used + 2.0, 24.0));
        if is_on {
            form.paint(rect(left + used + 5.0, y + 7.0, 10.0, 10.0), move |pen, t, area| pen.icon(if up { &t.icons.up } else { &t.icons.below }, area.origin.x, area.origin.y, 10.0, &ink(t, Ink::Dark)));
        }
    }
    form.paint(rect(x, y + 28.0, room, 1.0), |pen, t, area| pen.fill(area, &hair(t)));
    y + 29.0
}

/// The picture of a file.
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub kind: Kind,
    pub color: u32,
    pub name: String,
    pub about: String,
    /// How many versions of it there are, or how many of a kind lie here.
    pub badge: String,
    pub is_pile: bool,
    pub is_on: bool,
}

/// How many of these stand beside each other, and how wide each one is.
pub fn grid(room: f64, least: f64, gap: f64) -> (usize, f64) {
    let count = ((room + gap) / (least + gap)).floor().max(1.0);
    (count as usize, (room - gap * (count - 1.0)) / count)
}

/// How high a tile is with the names under it.
pub const TILE: f64 = COVER + NAMED;

/// A file that opens with a press.
pub fn tile(form: &Form, x: f64, y: f64, wide: f64, one: &Tile, act: impl Fn() + 'static) {
    form.press(rect(x - 6.0, y - 6.0, wide + 12.0, TILE + 10.0), 18.0, act);
    let own = one.clone();
    form.paint(rect(x, y, wide, COVER), move |pen, t, area| stand(pen, t, &own, area, 0.72, 0.8));
    if !one.badge.is_empty() {
        badge(form, x + wide - 8.0, y + COVER - 8.0, &one.badge);
    }
    line(form, |l| &l.bold, Ink::Dark, &one.name, rect(x, y + COVER + 8.0, wide, 18.0));
    line(form, |l| &l.small, Ink::Grey, &one.about, rect(x, y + COVER + 26.0, wide, 16.0));
}

fn badge(form: &Form, right: f64, low: f64, words: &str) {
    let wide = pill_wide(words);
    text(form, rect(right - wide, low - 21.0, wide, 21.0), words, |pen, t, area, words| {
        pen.round(area, 10.5, &rgb(if t.dark { 0x1f2126 } else { 0xffffff }));
        looks(|l| _ = pen.text(&l.tag, &ink(t, Ink::Dark), words, area.origin.x + 9.0, area.origin.y, 21.0, area.size.width));
    });
}

/// The cover on its ground, as wide and as high as these parts of it at most.
pub fn stand(pen: &Pen, t: &Theme, one: &Tile, area: CGRect, wide: f64, high: f64) {
    if one.is_on {
        pen.round(rect(area.origin.x - 3.0, area.origin.y - 3.0, area.size.width + 6.0, area.size.height + 6.0), 17.0, &t.accent);
    }
    pen.round(area, 14.0, &stage(t));
    let (w, h) = shape(one.kind);
    let scale = (area.size.width * wide / w).min(area.size.height * high / h);
    let (w, h) = (w * scale, h * scale);
    let at = rect(area.origin.x + (area.size.width - w) / 2.0, area.origin.y + (area.size.height - h) / 2.0, w, h);
    pen.inside(area, 14.0, || {
        if one.is_pile {
            for (degrees, x, y) in [(7.0, 9.0, -2.0), (-5.0, -7.0, 1.0)] {
                let at = rect(at.origin.x + x, at.origin.y + y, w, h);
                pen.turned(degrees, (at.origin.x + w / 2.0, at.origin.y + h / 2.0), || cover(pen, one.kind, one.color, at));
            }
        }
        cover(pen, one.kind, one.color, at);
    });
}

/// Slides lie, and everything else stands.
fn shape(kind: Kind) -> (f64, f64) {
    if kind == Kind::Deck { (156.0, 96.0) } else { (120.0, 156.0) }
}

/// What a file of this kind looks like from afar, in the colour of whom it is with.
pub fn cover(pen: &Pen, kind: Kind, color: u32, area: CGRect) {
    let s = area.size.width / shape(kind).0;
    let at = |x: f64, y: f64, wide: f64, high: f64| rect(area.origin.x + x * s, area.origin.y + y * s, wide * s, high * s);
    let (own, pale, dark, white) = (rgb(color), rgb(0xd3d9e4), rgb(0xaeb6c5), rgb(0xffffff));
    let bar = |x: f64, y: f64, wide: f64, high: f64, color: &Color| pen.round(at(x, y, wide, high), high * s / 2.0, color);
    let shade = rgba(0x192850, 0.2);
    if kind == Kind::Deck {
        pen.shadowed(3.0 * s, 7.0 * s, &shade, || pen.round(area, 6.0 * s, &own));
        pen.inside(area, 6.0 * s, || {
            pen.disc(at(84.0, 30.0, 80.0, 80.0), &rgba(0xffffff, 0.18));
            pen.disc(at(120.0, 6.0, 36.0, 36.0), &rgba(0xffffff, 0.22));
        });
        bar(16.0, 36.0, 72.0, 9.0, &white);
        return bar(16.0, 54.0, 48.0, 5.0, &white);
    }
    pen.shadowed(3.0 * s, 7.0 * s, &shade, || pen.round(area, 5.0 * s, &white));
    pen.border(area, 5.0 * s, &rgb(0xdfe3ea));
    match kind {
        Kind::Contract => {
            bar(16.0, 20.0, 62.0, 7.0, &own);
            bar(16.0, 34.0, 40.0, 4.0, &pale);
            [88.0, 80.0, 86.0, 58.0, 88.0, 72.0].iter().enumerate().for_each(|(n, wide)| bar(16.0, 54.0 + 9.0 * n as f64, *wide, 4.0, &pale));
            // Somebody has written their name there.
            for (n, (x, y)) in [(18.0, 131.0), (21.0, 124.0), (25.0, 119.0), (28.0, 123.0), (29.5, 128.0), (33.0, 128.5), (36.0, 125.0), (39.0, 126.5), (42.0, 129.0), (47.0, 127.0)].iter().enumerate() {
                pen.turned([-62.0, -58.0, 20.0, 72.0, 30.0, -40.0, -25.0, 45.0, 0.0, -25.0][n], (area.origin.x + (x + 2.5) * s, area.origin.y + (y + 1.1) * s), || bar(*x, *y, 6.0, 2.2, &own));
            }
            bar(16.0, 139.0, 38.0, 1.5, &dark);
            bar(68.0, 139.0, 36.0, 1.5, &dark);
        }
        Kind::Bill => {
            pen.round(at(16.0, 18.0, 20.0, 20.0), 6.0 * s, &own);
            bar(72.0, 20.0, 32.0, 4.0, &pale);
            bar(82.0, 29.0, 22.0, 4.0, &pale);
            for (n, wide) in [48.0, 40.0, 52.0, 36.0].iter().enumerate() {
                bar(16.0, 56.0 + 13.0 * n as f64, *wide, 4.0, &pale);
                bar(88.0, 56.0 + 13.0 * n as f64, 16.0, 4.0, &pale);
            }
            bar(16.0, 110.0, 88.0, 1.5, &dark);
            pen.round(at(66.0, 120.0, 38.0, 14.0), 5.0 * s, &own);
        }
        Kind::Order => {
            pen.round(at(16.0, 18.0, 88.0, 24.0), 6.0 * s, &rgba(color, 0.18));
            bar(24.0, 28.0, 34.0, 5.0, &own);
            for (n, wide) in [50.0, 60.0, 44.0, 54.0, 38.0].iter().enumerate() {
                let y = 54.0 + 17.0 * n as f64;
                pen.round(at(16.0, y, 9.0, 9.0), 2.5 * s, &dark);
                pen.round(at(17.5, y + 1.5, 6.0, 6.0), 1.5 * s, &white);
                bar(32.0, y + 3.0, *wide, 4.0, &pale);
            }
        }
        Kind::Table => {
            pen.inside(area, 5.0 * s, || {
                pen.fill(at(0.0, 0.0, 120.0, 22.0), &own);
                let line = rgb(0xdfe3ea);
                (1..8).for_each(|n| pen.fill(at(0.0, 22.0 + 16.5 * f64::from(n), 120.0, 1.0), &line));
                [34.0, 63.0, 92.0].iter().for_each(|x| pen.fill(at(*x, 22.0, 1.0, 134.0), &line));
            });
            for (n, (first, third)) in [(18.0, 14.0), (14.0, 10.0), (20.0, 13.0), (16.0, 9.0), (18.0, 14.0), (12.0, 11.0), (17.0, 12.0), (15.0, 10.0)].iter().enumerate() {
                let y = 28.0 + 16.5 * n as f64;
                bar(8.0, y, *first, 4.0, &dark);
                bar(42.0, y, 12.0, 4.0, &pale);
                bar(71.0, y, *third, 4.0, &pale);
                if n % 3 == 0 { bar(99.0, y, 13.0, 4.0, &own) } else { bar(99.0, y, 10.0, 4.0, &pale) }
            }
        }
        Kind::Document | Kind::Deck => {
            bar(16.0, 20.0, 70.0, 7.0, &own);
            [88.0, 84.0, 88.0, 50.0].iter().enumerate().for_each(|(n, wide)| bar(16.0, 40.0 + 9.0 * n as f64, *wide, 4.0, &pale));
            bar(16.0, 84.0, 44.0, 5.0, &dark);
            [88.0, 80.0, 86.0, 62.0].iter().enumerate().for_each(|(n, wide)| bar(16.0, 97.0 + 9.0 * n as f64, *wide, 4.0, &pale));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grid_fills_its_room() {
        for room in [140.0, 330.0, 700.0, 1_180.0] {
            let (count, wide) = grid(room, 148.0, 16.0);
            assert!((wide * count as f64 + 16.0 * (count - 1) as f64 - room).abs() < 0.01);
            assert!(count == 1 || (148.0..296.0 + 16.0).contains(&wide), "{room}: {count} of {wide}");
        }
    }

    #[test]
    fn more_mail_is_a_taller_bar() {
        assert!([0, 1, 2, 5, 20, 200].map(tall).windows(2).all(|two| two[0] < two[1]) && tall(u16::MAX) <= 1.0);
    }

    #[test]
    fn names_the_months_of_twelve_weeks() {
        let all = months(1_798_416_000);
        assert!((3..=4).contains(&all.len()) && all.windows(2).all(|two| two[0].0 < two[1].0));
        assert_eq!(all.last().unwrap().1, "December");
    }

    #[test]
    fn puts_a_moment_in_its_group() {
        let now = when::midnight(1_798_416_000, 0) + 12 * 3_600;
        let of = |ago: i64| age((i64::from(now) - ago * 86_400) as u32, now);
        assert_eq!([of(-2), of(0), of(3), of(10), of(35), of(400)], ["Coming up", "Today", "The last days", "Earlier in December", "November", "November 2025"]);
    }

    #[test]
    fn a_company_keeps_its_colour() {
        assert_eq!(tint("chenandmoss.example"), tint("chenandmoss.example"));
    }
}
