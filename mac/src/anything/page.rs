//! How the search over everything looks: the kinds on top, the results under each other with their words marked, and what the keys do at the foot.
use std::cell::OnceCell;

use agent::anything::{Hit, Kind, Open, on_day};
use engine::firms::Firm;
use engine::people::Person;
use engine::when;
use engine::words::marked;
use objc2_core_foundation::CGRect;

use super::{Seen, again, pick, press};
use crate::button::Pick;
use crate::client::{face, logo, text};
use crate::draw::{Color, Font, Pen, Theme, rect, rgb, rgba};
use crate::forms::{Form, Page};
use crate::{grouped, icons};

/// The corners of the panel, what is over the results, and what is under them.
pub const ROUND: f64 = 24.0;
pub const TOP: f64 = 52.0;
pub const FOOT: f64 = 37.0;
const CHIP: f64 = 30.0;
/// A result, the line over each kind, and how far both keep from the edge.
const ROW: f64 = 50.0;
const HEAD: f64 = 30.0;
const EDGE: f64 = 8.0;
const SIGN: f64 = 34.0;
/// With less room than this the foot says only what Return does.
const NARROW: f64 = 500.0;

struct Looks {
    title: Font,
    under: Font,
    head: Font,
    chip: Font,
    count: Font,
}

fn looks<R>(f: impl FnOnce(&Looks) -> R) -> R {
    thread_local! { static LOOKS: OnceCell<Looks> = const { OnceCell::new() } }
    let font = Font::system;
    LOOKS.with(|looks| f(looks.get_or_init(|| Looks { title: font(14.0, 0.3, 0.0), under: font(12.5, 0.0, 0.0), head: font(12.5, 0.3, 0.0), chip: font(13.0, 0.23, 0.0), count: font(12.0, 0.0, 0.0) })))
}

fn grey(t: &Theme) -> Color {
    if t.dark { rgba(0xffffff, 0.62) } else { rgb(0x5f646d) }
}

/// The ground of what can be pressed.
fn soft(t: &Theme) -> Color {
    rgba(t.text_hex, if t.dark { 0.1 } else { 0.055 })
}

/// Behind a word that was found.
fn mark(t: &Theme) -> Color {
    rgb(if t.dark { 0x6b5313 } else { 0xffe9a8 })
}

fn count(n: usize) -> String {
    if n > 99 { "99+".into() } else { n.to_string() }
}

/// The ground, the kinds and the foot. The results lie between them.
pub fn frame(page: &Page, seen: &Seen, high: f64) {
    let (form, wide) = (Form::new(page), page.frame().size.width);
    form.paint(rect(0.0, 0.0, wide, high), |pen, t, area| {
        // Glass alone would let the words of the mail through, and nobody could read both. Where macOS has none this is all there is.
        let much = if !crate::glass::is_there() { 1.0 } else if t.dark { 0.86 } else { 0.84 };
        pen.round(area, ROUND, &rgba(if t.dark { 0x262932 } else { 0xffffff }, much));
    });
    let typed = !seen.sought.is_empty();
    let all: Vec<(Option<Kind>, &str, usize)> = std::iter::once((None, "All", seen.counts.iter().map(|one| one.1).sum())).chain(Kind::ALL.into_iter().map(|(kind, name)| (Some(kind), name, seen.count(kind)))).collect();
    let told = |n: usize| if typed && n > 0 { count(n) } else { String::new() };
    let needs = |pad: f64, told: &dyn Fn(usize) -> String| -> Vec<f64> {
        looks(|l| all.iter().map(|(_, name, n)| { let n = told(*n); (l.chip.width(name) + if n.is_empty() { 0.0 } else { l.count.width(&n) + 5.0 } + 2.0 * pad).ceil() }).collect())
    };
    let room = wide - 28.0;
    let fits = |all: &[f64]| all.iter().sum::<f64>() + 6.0 * (all.len() - 1) as f64 <= room;
    // In a narrow window the numbers go first, and then the air around the names.
    let none = |_: usize| String::new();
    let (mut pad, mut counts) = (11.0, true);
    let mut each = needs(pad, &told);
    if !fits(&each) {
        (pad, counts) = (9.0, false);
        each = needs(pad, &none);
    }
    while !fits(&each) && pad > 4.0 {
        pad -= 1.0;
        each = needs(pad, &none);
    }
    let mut x = 14.0;
    for ((kind, name, n), wide) in all.into_iter().zip(each) {
        let (area, on, is_there) = (rect(x, 14.0, wide, CHIP), seen.only == kind, !typed || n > 0 || kind.is_none());
        let n = if counts { told(n) } else { String::new() };
        form.known(&if n.is_empty() { name.to_string() } else { format!("{name}, {n}") }, area);
        form.press(area, CHIP / 2.0, move || pick(kind));
        form.paint(area, move |pen, t, area| pen.faint(if is_there { 1.0 } else { 0.45 }, || looks(|l| {
            let ground = if on { t.text.clone() } else { soft(t) };
            pen.round(area, CHIP / 2.0, &ground);
            let ink = if on { rgb(if t.dark { 0x1b1d21 } else { 0xffffff }) } else { t.text.clone() };
            let used = pen.text(&l.chip, &ink, name, area.origin.x + pad, area.origin.y, CHIP, area.size.width);
            let ink = if on { ink } else { grey(t) };
            pen.text(&l.count, &ink, &n, area.origin.x + pad + used + 5.0, area.origin.y, CHIP, area.size.width);
        })));
        x += wide + 6.0;
    }
    form.paint(rect(0.0, high - FOOT, wide, 1.0), |pen, t, area| pen.fill(area, &t.line));
    let area = rect(18.0, high - FOOT, wide - 36.0, FOOT);
    let keys = "Arrow keys choose, Tab changes the kind";
    let used = if wide < NARROW || !typed { 0.0 } else { looks(|l| l.under.width(keys)).ceil() };
    if used > 0.0 {
        text(&form, rect(wide - 18.0 - used, area.origin.y, used, FOOT), keys, |pen, t, area, words| looks(|l| _ = pen.text(&l.under, &grey(t), words, area.origin.x, area.origin.y, FOOT, area.size.width + 2.0)));
    }
    text(&form, rect(area.origin.x, area.origin.y, area.size.width - used - 12.0, FOOT), &seen.foot(), |pen, t, area, words| looks(|l| _ = pen.text(&l.under, &grey(t), words, area.origin.x, area.origin.y, FOOT, area.size.width)));
    page.end(high);
}

/// The results, or before anything is typed what the person has looked for last. Gives where the chosen one stands.
pub fn fill(page: &Page, seen: &Seen) -> Option<CGRect> {
    let (form, wide) = (Form::new(page), page.frame().size.width);
    let (mut y, mut chosen) = (0.0, None);
    if seen.sought.is_empty() {
        if seen.recent.is_empty() {
            y = say(&form, y + 6.0, wide, "Mail, people, clients, files, what was said in your calls, and your calendar.");
        } else {
            y = head(&form, y, wide, "You looked for", None);
            for (n, (words, kind)) in seen.recent.iter().enumerate() {
                let (area, words, kind) = (rect(EDGE, y, wide - 2.0 * EDGE, ROW), words.clone(), *kind);
                let hit = Hit { title: words.clone(), under: String::new(), date: 0, open: Open::Mail(0) };
                line(&form, area, hit, Some((|i| &i.search, kind.map_or("everywhere", Kind::name).into())), vec![], seen.at == Some(n), move || again(&words, kind));
                if seen.at == Some(n) { chosen = Some(area) }
                y += ROW;
            }
        }
        page.end(y + 8.0);
        return chosen;
    }
    let mut n = 0;
    let groups: Vec<_> = seen.shown().collect();
    if groups.is_empty() {
        y = say(&form, y + 6.0, wide, &if seen.is_early { "Searching\u{2026}".to_string() } else { format!("Nothing has \u{201c}{}\u{201d} in it.", seen.typed.trim()) });
    }
    for group in groups {
        let more = (group.count > group.hits.len() && seen.only.is_none()).then_some((group.count, group.kind));
        y = head(&form, y, wide, group.kind.name(), more);
        for hit in &group.hits {
            let (area, at) = (rect(EDGE, y, wide - 2.0 * EDGE, ROW), n);
            line(&form, area, hit.clone(), None, seen.marks.clone(), seen.at == Some(n), move || press(at));
            if seen.at == Some(n) { chosen = Some(area) }
            (y, n) = (y + ROW, n + 1);
        }
        if seen.only.is_some() && group.count > group.hits.len() {
            y = say(&form, y, wide, &format!("and {} more. Another word finds them.", grouped((group.count - group.hits.len()) as u64)));
        }
        y += 4.0;
    }
    page.end(y + 4.0);
    chosen
}

fn say(form: &Form, y: f64, wide: f64, words: &str) -> f64 {
    let lines = looks(|l| Pen::lines(&l.under, words, wide - 40.0)).clamp(1, 3);
    text(form, rect(20.0, y + 8.0, wide - 40.0, 19.0 * lines as f64), words, move |pen, t, area, words| looks(|l| pen.paragraph(&l.under, &grey(t), words, area.origin.x, area.origin.y, 19.0, area.size.width, lines)));
    y + 19.0 * lines as f64 + 24.0
}

/// The name of a kind, and at the right the way to all of it. Gives where the first result stands.
fn head(form: &Form, y: f64, wide: f64, words: &str, more: Option<(usize, Kind)>) -> f64 {
    text(form, rect(18.0, y, 200.0, HEAD), words, |pen, t, area, words| looks(|l| _ = pen.text(&l.head, &grey(t), words, area.origin.x, area.origin.y, HEAD, area.size.width)));
    if let Some((count, kind)) = more {
        let words = format!("Show all {}", grouped(count as u64));
        let used = looks(|l| l.under.width(&words)).ceil();
        let area = rect(wide - 26.0 - used, y + 3.0, used + 16.0, HEAD - 6.0);
        text(form, area, &words, |pen, t, area, words| looks(|l| _ = pen.text(&l.under, &t.accent, words, area.origin.x + 8.0, area.origin.y, area.size.height, area.size.width)));
        form.hit(area, area.size.height / 2.0, move || pick(Some(kind)));
    }
    y + HEAD
}

/// One result: what it is, its name with the line under it, and when it was. `own` is a sign and a word at the end instead of those of its kind.
fn line(form: &Form, area: CGRect, hit: Hit, own: Option<(Pick, String)>, marks: Vec<String>, is_chosen: bool, act: impl Fn() + 'static) {
    form.hit(area, 12.0, act);
    form.known(&[&*hit.title, &hit.under].into_iter().filter(|words| !words.is_empty()).collect::<Vec<_>>().join(", "), area);
    if is_chosen {
        form.paint(area, |pen, t, area| pen.round(area, 12.0, &t.accent));
    }
    let sign = rect(area.origin.x + 10.0, area.origin.y + (ROW - SIGN) / 2.0, SIGN, SIGN);
    let icon: Option<Pick> = match &hit.open {
        _ if own.is_some() => own.as_ref().map(|own| own.0),
        Open::Mail(_) => Some(|i| &i.email),
        Open::Call(..) => Some(|i| &i.calls),
        Open::Event(..) => Some(|i| &i.today),
        Open::File(..) => Some(icons::of_file(&hit.title.rsplit_once('.').map(|(_, kind)| kind.to_lowercase()).unwrap_or_default()).0),
        Open::Person(address) => {
            face(form, &hit.title, address, false, sign);
            None
        }
        Open::Client(place) => {
            // A company is known by any address there.
            logo(form, &Firm { place: place.clone(), name: hit.title.clone(), people: vec![Person { address: format!("info@{place}"), ..Person::default() }], ..Firm::default() }, sign);
            None
        }
    };
    if let Some(icon) = icon {
        form.paint(sign, move |pen, t, area| {
            let ground = if is_chosen { rgba(0xffffff, 0.2) } else { soft(t) };
            pen.round(area, 10.0, &ground);
            pen.icon(icon(&t.icons), area.origin.x + 8.0, area.origin.y + 8.0, 18.0, if is_chosen { &t.on_accent } else { &t.accent });
        });
    }
    let end = match (&own, &hit.open, hit.date) {
        (Some((_, words)), ..) => words.clone(),
        (_, _, 0) => String::new(),
        (_, Open::Event(..), date) => on_day(date, when::now()),
        (.., date) => when::in_list(date, when::now()),
    };
    let left = sign.origin.x + SIGN + 12.0;
    form.paint(rect(left, area.origin.y, area.origin.x + area.size.width - 10.0 - left, ROW), move |pen, t, area| looks(|l| {
        let (ink, soft) = if is_chosen { (t.on_accent.clone(), t.on_accent.clone()) } else { (t.text.clone(), grey(t)) };
        let ground = if is_chosen { rgba(0xffffff, 0.28) } else { mark(t) };
        let used = if end.is_empty() { 0.0 } else { pen.text_right(&l.under, &soft, &end, area.origin.x + area.size.width, area.origin.y, ROW) + 14.0 };
        let (room, y) = (area.size.width - used, area.origin.y);
        if hit.under.is_empty() {
            return marks_in(pen, &l.title, &hit.title, &marks, (&ink, &ground), rect(area.origin.x, y, room, ROW));
        }
        marks_in(pen, &l.title, &hit.title, &marks, (&ink, &ground), rect(area.origin.x, y + 6.0, room, 19.0));
        marks_in(pen, &l.under, &hit.under, &marks, (&soft, &ground), rect(area.origin.x, y + 25.0, room, 18.0));
    }));
}

/// A line of words, and a ground behind those that were looked for.
fn marks_in(pen: &Pen, font: &Font, words: &str, marks: &[String], (ink, ground): (&Color, &Color), area: CGRect) {
    let high = area.size.height.min(19.0);
    let top = area.origin.y + (area.size.height - high) / 2.0;
    // Counted in the units of Apple's text drawing, and a letter can have two of them.
    let place = |unit: usize| {
        let mut units = 0;
        let at = words.char_indices().find(|(_, c)| { let is_it = units >= unit; units += c.len_utf16(); is_it }).map_or(words.len(), |(at, _)| at);
        font.width(&words[..at])
    };
    // Where the line is cut there is a sign for that, and no word under it.
    let end = if font.width(words) > area.size.width { area.size.width - font.width("\u{2026}") - 2.0 } else { area.size.width };
    for (from, to) in marked(words, marks) {
        let (from, to) = (place(from), place(to).min(end));
        if from < to {
            pen.round(rect(area.origin.x + from - 1.0, top + 1.0, to - from + 2.0, high - 2.0), 3.0, ground);
        }
    }
    pen.text(font, ink, words, area.origin.x, area.origin.y, area.size.height, area.size.width);
}
