//! All clients on one page, in four ways: by whose turn it is, as cards, as a list that can be sorted, and by the weeks in which there was mail. It takes the whole window beside the sidebar.
use std::cmp::Ordering;

use engine::firms::PIECES;
use engine::when;
use objc2_core_foundation::CGRect;

use super::{One, Sight, View, choose_view, faces, logo, open, sort_by, typed};
use crate::button::Pick;
use crate::calls::page::{Ink, card, line, looks, paragraph, width};
use crate::draw::{Pen, rect, rgb};
use crate::forms::{Form, Page};
use crate::look::{ROUND, SIDE, Stand, bars, columns, grid, hair, head, months, pill, pill_wide};

const VIEWS: [(Pick, &str); 4] = [(|i| &i.turns, "Turns"), (|i| &i.cards, "Cards"), (|i| &i.rows, "List"), (|i| &i.weeks, "Weeks")];
/// A column of the first view has at least this room, or fewer of them stand beside each other.
const COLUMN: f64 = 190.0;
/// A line of the list, and of the weeks with what stands before and behind them.
const LINE: f64 = 46.0;
const WEEKS: f64 = 57.0;
const NAME: f64 = 190.0;
const COMES: f64 = 210.0;

/// "3 wait for you, 2 have gone quiet."
fn about(all: &[One]) -> String {
    let count = |stand: Stand| all.iter().filter(|one| one.stand == stand).count();
    let one = |n: usize, one: &str, many: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {many}") };
    match (count(Stand::Yours), count(Stand::Quiet)) {
        (0, 0) => "Nobody waits for you.".into(),
        (0, quiet) => format!("Nobody waits for you, {}.", one(quiet, "has gone quiet", "have gone quiet")),
        (yours, 0) => format!("{}.", one(yours, "waits for you", "wait for you")),
        (yours, quiet) => format!("{}, {}.", one(yours, "waits for you", "wait for you"), one(quiet, "has gone quiet", "have gone quiet")),
    }
}

/// Puts it all on the page.
pub fn fill(page: &Page, all: &[One], sight: &Sight, now: u32) {
    let form = Form::new(page);
    let room = (page.frame().size.width - 2.0 * SIDE).max(200.0);
    let y = head(&form, SIDE, room, "Clients", &about(all), (&sight.typed, "Find a client"), &VIEWS, sight.view as usize, typed, |n| choose_view(View::ALL[n]));
    let low = sight.typed.trim().to_lowercase();
    let mut found: Vec<&One> = all.iter().filter(|one| low.is_empty() || one.firm.name.to_lowercase().contains(&low) || one.firm.place.contains(&low) || one.firm.people.iter().any(|person| person.name.to_lowercase().contains(&low) || person.address.contains(&low))).collect();
    let end = if found.is_empty() {
        line(&form, |l| &l.said, Ink::Grey, "No client has that name.", rect(SIDE, y, room, 20.0));
        y + 20.0
    } else {
        match sight.view {
            View::Turns => turns(&form, &found, y, room),
            View::Cards => cards(&form, &found, y, room, now),
            View::List => {
                let (by, turned) = sight.sort.unwrap_or_default();
                in_order(&mut found, by, turned);
                list(&form, &found, Some((by, turned)), y, room, now)
            }
            View::Weeks => weeks(&form, &found, y, room, now),
        }
    };
    page.end(end + SIDE);
}

/// Sorts by one of the columns of the list. What is most to do, newest or most comes first. By name, those at the top stay there.
fn in_order(all: &mut [&One], by: usize, turned: bool) {
    all.sort_by(|a, b| {
        let top = if by == 0 { b.is_first.cmp(&a.is_first) } else { Ordering::Equal };
        let how = match by {
            0 => a.firm.name.to_lowercase().cmp(&b.firm.name.to_lowercase()),
            1 => a.stand.cmp(&b.stand),
            2 => b.firm.last.cmp(&a.firm.last),
            // Whoever has no meeting comes behind all others.
            3 => a.next.as_ref().map_or(u32::MAX, |next| next.0).cmp(&b.next.as_ref().map_or(u32::MAX, |next| next.0)),
            _ => b.files.cmp(&a.files),
        };
        top.then(if turned { how.reverse() } else { how })
    });
}

fn star(form: &Form, x: f64, y: f64, size: f64) {
    form.known("At the top of your clients", rect(x, y, size, size));
    form.paint(rect(x, y, size, size), |pen, t, area| pen.icon(&t.icons.star_full, area.origin.x, area.origin.y, area.size.width, &rgb(0xf0b41c)));
}

fn press(form: &Form, area: CGRect, round: f64, one: &One) {
    let place = one.firm.place.clone();
    form.press(area, round, move || open(&place));
}

/// One column for each way it can stand, or two under two others where there is less room.
fn turns(form: &Form, all: &[&One], y: f64, room: f64) -> f64 {
    let gap = 18.0;
    let beside = if room >= 4.0 * COLUMN + 3.0 * gap { 4 } else if room >= 2.0 * COLUMN + gap { 2 } else { 1 };
    let wide = (room - gap * (beside - 1) as f64) / beside as f64;
    let (mut top, mut low) = (y, y);
    for (n, stand) in Stand::ALL.into_iter().enumerate() {
        if n > 0 && n % beside == 0 {
            top = low + 28.0;
        }
        let x = SIDE + (n % beside) as f64 * (wide + gap);
        let mine: Vec<&&One> = all.iter().filter(|one| one.stand == stand).collect();
        form.page.part(stand.name());
        form.paint(rect(x + 4.0, top + 6.5, 9.0, 9.0), move |pen, _, area| pen.disc(area, &rgb(stand.dot())));
        let used = line(form, |l| &l.strong, Ink::Dark, stand.name(), rect(x + 21.0, top, wide - 60.0, 22.0));
        line(form, |l| &l.plain, Ink::Grey, &mine.len().to_string(), rect(x + 29.0 + used, top, 40.0, 22.0));
        let mut at = top + 34.0;
        for one in mine {
            at = turn(form, one, x, at, wide) + 10.0;
        }
        low = low.max(at);
    }
    low
}

/// A client in its column: who it is, what it is about, and since when. Gives where the card ends.
fn turn(form: &Form, one: &One, x: f64, y: f64, wide: f64) -> f64 {
    let inner = wide - 28.0;
    let lines = |words: &str, small: bool| looks(|l| Pen::lines(if small { &l.small } else { &l.plain }, words, inner)).clamp(1, 3) as f64;
    let (about, who) = (19.0 * lines(&one.line, false), 17.0 * lines(&one.who, true));
    let area = rect(x, y, wide, 14.0 + 34.0 + 10.0 + about + 5.0 + who + 14.0);
    form.page.part(&format!("client {}", one.firm.place));
    press(form, area, ROUND, one);
    form.paint(area, |pen, t, area| pen.round(area, ROUND, &card(t)));
    logo(form, &one.firm, rect(x + 14.0, y + 14.0, 34.0, 34.0));
    let more = if one.is_first { 20.0 } else { 0.0 };
    line(form, |l| &l.name, Ink::Dark, &one.firm.name, rect(x + 58.0, y + 14.0, inner - 44.0 - more, 34.0));
    if one.is_first {
        star(form, x + wide - 28.0, y + 24.0, 14.0);
    }
    paragraph(form, |l| &l.plain, Ink::Dark, &one.line, x + 14.0, y + 58.0, 19.0, inner);
    paragraph(form, |l| &l.small, Ink::Grey, &one.who, x + 14.0, y + 63.0 + about, 17.0, inner);
    y + area.size.height
}

fn cards(form: &Form, all: &[&One], y: f64, room: f64, now: u32) -> f64 {
    let (gap, high) = (16.0, 206.0);
    let (beside, wide) = grid(room, 250.0, gap);
    for (n, one) in all.iter().enumerate() {
        let (x, y) = (SIDE + (n % beside) as f64 * (wide + gap), y + (n / beside) as f64 * (high + gap));
        let (left, inner) = (x + 18.0, wide - 36.0);
        form.page.part(&format!("client {}", one.firm.place));
        press(form, rect(x, y, wide, high), ROUND, one);
        form.paint(rect(x, y, wide, high), |pen, t, area| pen.round(area, ROUND, &card(t)));
        logo(form, &one.firm, rect(left, y + 18.0, 48.0, 48.0));
        pill(form, left + inner - pill_wide(one.stand.name()), y + 28.5, one.stand.name(), one.stand);
        let used = line(form, |l| &l.write_bold, Ink::Dark, &one.firm.name, rect(left, y + 79.0, inner - 22.0, 21.0));
        if one.is_first {
            star(form, left + used + 7.0, y + 83.0, 13.0);
        }
        line(form, |l| &l.plain, Ink::Grey, &one.when(now), rect(left, y + 101.0, inner, 19.0));
        let (counts, is_quiet) = (one.bars, one.stand == Stand::Quiet);
        form.paint(rect(left, y + 131.0, inner, 34.0), move |pen, t, area| bars(pen, t, &counts, 2.0, area, false, is_quiet));
        faces(form, &one.firm, 3, left, y + 175.0 - 1.0, 22.0);
        let words = files(one.files);
        let wide = width(|l| &l.small, &words);
        line(form, |l| &l.small, Ink::Grey, &words, rect(left + inner - wide, y + 176.0, wide + 2.0, 18.0));
    }
    y + all.len().div_ceil(beside) as f64 * (high + gap) - gap
}

fn files(count: usize) -> String {
    match count { 0 => "No files".into(), 1 => "1 file".into(), n => format!("{} files", crate::grouped(n as u64)) }
}

fn list(form: &Form, all: &[&One], sort: Option<(usize, bool)>, y: f64, room: f64, now: u32) -> f64 {
    // What stands behind the name and the state has the same room in every line, and those two share the rest.
    let is_wide = room >= 820.0;
    let (last, next, count) = (110.0, if is_wide { 170.0 } else { 0.0 }, if is_wide { 70.0 } else { 0.0 });
    let rest = room - last - next - count;
    let name = (rest * 0.36).clamp(130.0, 260.0);
    let at = [SIDE, SIDE + name, SIDE + rest, SIDE + rest + last, SIDE + rest + last + next];
    let mut names = vec![("Client", at[0], name), ("Where it stands", at[1], rest - name), ("Last mail", at[2], last)];
    if is_wide {
        names.extend([("Next meeting", at[3], next), ("Files", at[4], count)]);
    }
    let mut y = columns(form, y, SIDE, room, &names, sort, sort_by);
    for one in all {
        form.page.part(&format!("client {}", one.firm.place));
        let place = one.firm.place.clone();
        form.hit(rect(SIDE - 8.0, y, room + 16.0, LINE), 10.0, move || open(&place));
        logo(form, &one.firm, rect(at[0], y + 8.0, 30.0, 30.0));
        let used = line(form, |l| &l.name, Ink::Dark, &one.firm.name, rect(at[0] + 42.0, y, name - 54.0 - if one.is_first { 18.0 } else { 0.0 }, LINE));
        if one.is_first {
            star(form, at[0] + 48.0 + used, y + 17.0, 12.0);
        }
        pill(form, at[1], y + LINE / 2.0, one.stand.name(), one.stand);
        let left = at[1] + pill_wide(one.stand.name()) + 10.0;
        line(form, |l| &l.plain, Ink::Grey, &one.line, rect(left, y, at[2] - left - 16.0, LINE));
        line(form, |l| &l.plain, Ink::Dark, &when::in_list(one.firm.last, now), rect(at[2], y, last - 8.0, LINE));
        if is_wide {
            line(form, |l| &l.plain, Ink::Dark, &one.next.as_ref().map(|next| format!("{}, {}", super::day(next.0, now), when::at(next.0))).unwrap_or_default(), rect(at[3], y, next - 8.0, LINE));
            line(form, |l| &l.plain, Ink::Dark, &if one.files == 0 { String::new() } else { crate::grouped(one.files as u64) }, rect(at[4], y, count, LINE));
        }
        form.paint(rect(SIDE, y + LINE, room, 1.0), |pen, t, area| pen.fill(area, &hair(t)));
        y += LINE + 1.0;
    }
    y
}

/// When there was much and when there was little, and behind today what is in the calendar.
fn weeks(form: &Form, all: &[&One], y: f64, room: f64, now: u32) -> f64 {
    let comes = if room >= 700.0 { COMES } else { 0.0 };
    let left = SIDE + NAME + 16.0;
    let wide = room - NAME - 16.0 - if comes > 0.0 { comes + 16.0 } else { 0.0 };
    for (part, name) in months(now) {
        line(form, |l| &l.small, Ink::Grey, &name, rect(left + wide * part, y, (wide * (1.0 - part)).max(20.0), 18.0));
    }
    let right = left + wide + 16.0;
    if comes > 0.0 {
        line(form, |l| &l.tag, Ink::Dark, "Today, and what comes", rect(right, y, comes, 18.0));
    }
    let mut y = y + 24.0;
    for one in all {
        form.page.part(&format!("client {}", one.firm.place));
        let place = one.firm.place.clone();
        form.hit(rect(SIDE - 8.0, y + 1.0, room + 16.0, WEEKS - 1.0), 10.0, move || open(&place));
        form.paint(rect(SIDE, y, room, 1.0), |pen, t, area| pen.fill(area, &hair(t)));
        logo(form, &one.firm, rect(SIDE, y + 14.0, 30.0, 30.0));
        line(form, |l| &l.name, Ink::Dark, &one.firm.name, rect(SIDE + 40.0, y + 1.0, NAME - 40.0, WEEKS - 1.0));
        let (counts, is_quiet) = (one.bars, one.stand == Stand::Quiet);
        form.paint(rect(left, y + 9.0, wide, 40.0), move |pen, t, area| bars(pen, t, &counts, 4.0, area, true, is_quiet));
        if let Some(long) = one.quiet.as_ref().filter(|_| is_quiet) {
            let words = format!("Quiet for {long}");
            pill(form, left + wide - 6.0 - pill_wide(&words), y + 29.0, &words, Stand::Quiet);
        }
        if comes > 0.0 {
            form.paint(rect(right, y + 1.0, 2.0, WEEKS - 1.0), |pen, _, area| pen.fill(area, &rgb(Stand::Yours.dot())));
            let (color, words) = match &one.next {
                Some((start, title)) => (Ink::Dark, format!("{}, {title}", super::day(*start, now))),
                None => (Ink::Grey, "Nothing planned".into()),
            };
            line(form, |l| &l.half, color, &words, rect(right + 14.0, y + 1.0, comes - 14.0, WEEKS - 1.0));
        }
        y += WEEKS;
    }
    form.page.part("");
    line(form, |l| &l.small, Ink::Grey, "A taller bar means more mail and calls in those days.", rect(SIDE, y + 14.0, room, 18.0));
    y + 32.0
}

/// So many pieces has a client who was never there.
pub const NONE: [u16; PIECES] = [0; PIECES];

#[cfg(test)]
mod tests {
    use super::*;

    fn one(name: &str, stand: Stand, last: u32, next: Option<u32>) -> One {
        One { firm: engine::firms::Firm { name: name.into(), last, ..Default::default() }, stand, next: next.map(|start| (start, "Kick-off".into())), ..One::default() }
    }

    #[test]
    fn says_how_many_wait() {
        let of = |yours: usize, quiet: usize| about(&(0..yours).map(|_| one("a", Stand::Yours, 0, None)).chain((0..quiet).map(|_| one("b", Stand::Quiet, 0, None))).collect::<Vec<_>>());
        assert_eq!([of(3, 2), of(1, 1), of(0, 1), of(2, 0), of(0, 0)], ["3 wait for you, 2 have gone quiet.", "1 waits for you, 1 has gone quiet.", "Nobody waits for you, 1 has gone quiet.", "2 wait for you.", "Nobody waits for you."]);
    }

    #[test]
    fn sorts_by_each_column() {
        let (a, b, c) = (one("Alder", Stand::Good, 30, None), one("birch", Stand::Yours, 10, Some(90)), one("Cedar", Stand::Quiet, 20, Some(80)));
        let order = |by: usize, turned: bool| { let mut all = vec![&c, &a, &b]; in_order(&mut all, by, turned); all.iter().map(|one| one.firm.name.chars().next().unwrap().to_ascii_lowercase()).collect::<String>() };
        assert_eq!([order(0, false), order(0, true), order(1, false), order(2, false), order(3, false)], ["abc", "cba", "bca", "acb", "cba"]);
        let d = One { is_first: true, ..one("Delta", Stand::Good, 0, None) };
        let mut all = vec![&a, &d, &b];
        in_order(&mut all, 0, true);
        assert_eq!(all.iter().map(|one| &*one.firm.name).collect::<Vec<_>>(), ["Delta", "birch", "Alder"]);
    }
}
