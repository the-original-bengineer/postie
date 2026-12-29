//! An event that repeats, changed as a whole or from one day on. Google keeps the rule of a series in one place, its master, and gives each day as an event of its own. Everything
//! here is a plain function of what Google has said, so what goes there can be tried without it.
//!
//! What is over stays as it was when a change is for this one and all later ones: the old series ends before this day, and a new one begins on it, as Google asks for it.
use std::collections::BTreeSet;

use engine::query::days;
use engine::when;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::line::{Trouble, moment};
use crate::{Event, Repeat, Wish, clock};

/// How many of a series a change is for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reach {
    #[default]
    One,
    /// This one and all after it.
    Later,
    All,
}

/// What the Mac keeps of a series beside its days.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    /// As Google writes them: RRULE, EXDATE and so on.
    pub lines: Vec<String>,
    /// When the first one begins.
    pub start: u32,
}

const DAY: i64 = 86_400;
const NAMES: [&str; 7] = ["SU", "MO", "TU", "WE", "TH", "FR", "SA"];

/// Year, month and day of a day since 1970.
fn date(day: i64) -> (i64, i64, i64) {
    let mut year = 1970 + day.div_euclid(366);
    while days(year + 1, 1, 1) <= day {
        year += 1;
    }
    let month = (1..=12).rev().find(|month| days(year, *month, 1) <= day).unwrap_or(1);
    (year, month, day - days(year, month, 1) + 1)
}

/// How many days this month has, counted from the beginning of our time.
fn long(month: i64) -> i64 {
    let first = |month: i64| days(month.div_euclid(12), month.rem_euclid(12) + 1, 1);
    first(month + 1) - first(month)
}

fn weekday(day: i64) -> usize {
    (day + 4).rem_euclid(7) as usize
}

/// A time by the clock in seconds, whatever its zone is: `2026-12-28T09:00:00`, or with only the day.
fn civil(text: &str) -> Option<i64> {
    let number = |from: usize, till: usize| text.get(from..till)?.parse::<i64>().ok();
    let day = days(number(0, 4)?, number(5, 7)?, number(8, 10)?) * DAY;
    Some(if text.len() < 19 { day } else { day + number(11, 13)? * 3600 + number(14, 16)? * 60 + number(17, 19)? })
}

fn written(time: i64, whole: bool) -> String {
    let ((year, month, day), second) = (date(time.div_euclid(DAY)), time.rem_euclid(DAY));
    if whole { format!("{year:04}-{month:02}-{day:02}") } else { format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}", second / 3600, second / 60 % 60, second % 60) }
}

/// The same as rules have it, without its signs.
fn short(time: i64, whole: bool) -> String {
    written(time, whole).replace(['-', ':'], "")
}

/// `20261228T090000`, with a Z or without, or only the day.
fn unshort(text: &str) -> Option<i64> {
    let number = |from: usize, till: usize| text.get(from..till)?.parse::<i64>().ok();
    let day = days(number(0, 4)?, number(4, 6)?, number(6, 8)?) * DAY;
    Some(if text.len() < 15 { day } else { day + number(9, 11)? * 3600 + number(11, 13)? * 60 + number(13, 15)? })
}

type Parts = Vec<(String, String)>;

fn parts(line: &str) -> Option<Parts> {
    line.strip_prefix("RRULE:")?.split(';').filter(|part| !part.is_empty()).map(|part| part.split_once('=').map(|(name, value)| (name.to_uppercase(), value.to_uppercase()))).collect()
}

fn line(parts: &Parts) -> String {
    format!("RRULE:{}", parts.iter().map(|(name, value)| format!("{name}={value}")).collect::<Vec<_>>().join(";"))
}

fn part<'a>(parts: &'a Parts, name: &str) -> Option<&'a str> {
    parts.iter().find(|one| one.0 == name).map(|one| &*one.1)
}

fn set(parts: &mut Parts, name: &str, value: Option<String>) {
    let at = parts.iter().position(|one| one.0 == name);
    match (at, value) {
        (Some(at), Some(value)) => parts[at].1 = value,
        (Some(at), None) => _ = parts.remove(at),
        (None, Some(value)) => parts.push((name.into(), value)),
        (None, None) => {}
    }
}

/// The one rule of a series. `None` where there are several, or none.
fn single(lines: &[String]) -> Option<Parts> {
    let mut all = lines.iter().filter(|line| line.starts_with("RRULE:"));
    let first = parts(all.next()?)?;
    all.next().is_none().then_some(first)
}

/// Whether the rule names a day in a way that this does not know.
fn is_odd(rule: &Parts) -> bool {
    ["BYSETPOS", "BYMONTH", "BYYEARDAY", "BYWEEKNO", "BYHOUR", "BYMINUTE", "BYSECOND"].iter().any(|name| part(rule, name).is_some())
}

/// "2TU" is the second Tuesday, "-1FR" the last Friday, and "TU" each of them.
fn nth(text: &str) -> Option<(i64, usize)> {
    let (number, name) = text.split_at_checked(text.len().checked_sub(2)?)?;
    Some((if number.is_empty() { 0 } else { number.trim_start_matches('+').parse().ok()? }, NAMES.iter().position(|one| *one == name)?))
}

/// How each day of a series finds its new day, when one of them goes to another.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Way {
    Days(i64),
    /// This many months on, and there on this day of the month.
    Date(i64, i64),
    /// This many months on, and there on the first, second or last of a weekday.
    Nth(i64, i64, usize),
}

impl Way {
    fn day(self, day: i64) -> Option<i64> {
        let (year, month, _) = date(day);
        let month = year * 12 + month - 1;
        let at = |month: i64, day: i64| (1..=long(month)).contains(&day).then(|| days(month.div_euclid(12), month.rem_euclid(12) + 1, day));
        match self {
            Self::Days(more) => Some(day + more),
            Self::Date(more, day) => at(month + more, day),
            Self::Nth(more, n, name) => {
                let first = 1 + (name as i64 - weekday(at(month + more, 1)?) as i64).rem_euclid(7);
                at(month + more, if n < 0 { first + (long(month + more) - first) / 7 * 7 } else { first + (n - 1) * 7 })
            }
        }
    }
}

/// The rule for a series whose one day goes from `from` to `to`. `None` where that is no answer for all of them: whoever moves the Friday of a daily meeting means this Friday.
fn follow(lines: &[String], from: i64, to: i64) -> Option<(Vec<String>, Way)> {
    if from == to {
        return Some((lines.to_vec(), Way::Days(0)));
    }
    let mut rule = single(lines)?;
    if is_odd(&rule) {
        return None;
    }
    let (by_day, by_date) = (part(&rule, "BYDAY").map(String::from), part(&rule, "BYMONTHDAY").map(String::from));
    let ((year, month, _), (new_year, new_month, new_day)) = (date(from), date(to));
    let months = (new_year - year) * 12 + new_month - month;
    let way = match (part(&rule, "FREQ")?, by_day.as_deref(), by_date.as_deref()) {
        ("DAILY", None, None) if part(&rule, "INTERVAL").is_some_and(|n| n != "1") => Way::Days(to - from),
        ("WEEKLY", None, None) => Way::Days(to - from),
        ("WEEKLY", Some(one), None) if nth(one) == Some((0, weekday(from))) => {
            set(&mut rule, "BYDAY", Some(NAMES[weekday(to)].into()));
            Way::Days(to - from)
        }
        ("MONTHLY" | "YEARLY", None, None) => Way::Date(months, new_day),
        ("MONTHLY", None, Some(day)) if day.parse() == Ok(date(from).2) => {
            set(&mut rule, "BYMONTHDAY", Some(new_day.to_string()));
            Way::Date(months, new_day)
        }
        ("MONTHLY", Some(one), None) => {
            let (n, name) = nth(one)?;
            if n == 0 || name != weekday(from) {
                return None;
            }
            let last = new_day + 7 > long(new_year * 12 + new_month - 1);
            let n = if last && (n < 0 || new_day > 28) { -1 } else { (new_day - 1) / 7 + 1 };
            set(&mut rule, "BYDAY", Some(format!("{n}{}", NAMES[weekday(to)])));
            Way::Nth(months, n, weekday(to))
        }
        _ => return None,
    };
    Some((lines.iter().map(|one| if one.starts_with("RRULE:") { line(&rule) } else { one.clone() }).collect(), way))
}

impl Repeat {
    /// What a rule is called on the card, or `None` for one that Postie does not offer itself.
    pub fn of(lines: &[String]) -> Option<Self> {
        let rule = single(lines)?;
        if is_odd(&rule) {
            return None;
        }
        let (by_day, by_date) = (part(&rule, "BYDAY"), part(&rule, "BYMONTHDAY"));
        let mut names: Vec<&str> = by_day.unwrap_or_default().split(',').collect();
        names.sort_unstable();
        Some(match (part(&rule, "FREQ")?, part(&rule, "INTERVAL").unwrap_or("1")) {
            ("DAILY", "1") if by_day.is_none() => Self::Daily,
            ("WEEKLY", "1") if names == ["FR", "MO", "TH", "TU", "WE"] => Self::Workdays,
            ("WEEKLY", "1") if names.len() == 1 => Self::Weekly,
            ("WEEKLY", "2") if names.len() == 1 => Self::Fortnightly,
            ("MONTHLY", "1") if by_day.is_none() && by_date.is_none_or(|day| !day.contains([',', '-'])) => Self::Monthly,
            ("YEARLY", "1") if by_day.is_none() && by_date.is_none() => Self::Yearly,
            _ => return None,
        })
    }
}

/// "every week on Tuesday", for one of them that begins at this moment. Nothing for a rule that is too odd for a few words.
pub fn words(lines: &[String], one: u32) -> String {
    let Some(rule) = single(lines).filter(|rule| !is_odd(rule)) else { return String::new() };
    let every = |what: &str| match part(&rule, "INTERVAL").unwrap_or("1") {
        "1" => format!("every {what}"),
        "2" => format!("every other {what}"),
        n => format!("every {n} {what}s"),
    };
    let on: Option<Vec<(i64, usize)>> = part(&rule, "BYDAY").map(|names| names.split(',').filter_map(nth).collect());
    let list = |all: &[&str]| match all { [] => String::new(), [one] => (*one).to_string(), [rest @ .., last] => format!("{} and {last}", rest.join(", ")) };
    let long = match (part(&rule, "FREQ"), on) {
        (Some("DAILY"), None) => every("day"),
        (Some("WEEKLY"), _) if Repeat::of(lines) == Some(Repeat::Workdays) => "every weekday".into(),
        (Some("WEEKLY"), on) => {
            let mut on: Vec<usize> = on.map_or_else(|| vec![when::weekday(one)], |on| on.into_iter().map(|one| one.1).collect());
            on.sort_by_key(|day| (day + 6) % 7);
            format!("{} on {}", every("week"), list(&on.iter().map(|day| when::DAYS[*day]).collect::<Vec<_>>()))
        }
        (Some("MONTHLY"), None) => every("month"),
        (Some("MONTHLY"), Some(on)) => match &*on {
            [(n @ (-1 | 1..=4), day)] => format!("{} on the {} {}", every("month"), if *n < 0 { "last" } else { ["first", "second", "third", "fourth"][*n as usize - 1] }, when::DAYS[*day]),
            _ => return String::new(),
        },
        (Some("YEARLY"), None) => every("year"),
        _ => return String::new(),
    };
    let end = part(&rule, "UNTIL").and_then(unshort).and_then(|end| {
        let (year, month, day) = date(end.div_euclid(DAY));
        clock::read(&format!("{year}-{month:02}-{day:02}T12:00"))
    });
    match end {
        Some(end) => format!("{long} until {}", when::on_which_day(end, when::now())),
        None => long,
    }
}

/// One day of a series and its master, both as Google gives them, with their times by the clock of the series.
pub struct Grip<'a> {
    pub one: &'a Value,
    pub all: &'a Value,
    /// The zone in which the series lives, and whether it is the one of this Mac.
    pub zone: &'a str,
    pub is_here: bool,
    /// When those would begin that were taken out of the series one by one.
    pub gone: &'a [i64],
    /// How many came before this one.
    pub before: usize,
}

fn time(value: &Value) -> Option<(i64, bool)> {
    value["date"].as_str().map(|day| (civil(day), true)).or_else(|| value["dateTime"].as_str().map(|at| (civil(at), false))).and_then(|(at, whole)| Some((at?, whole)))
}

/// When this one of a series would begin by its rule, by the clock of the series.
pub fn due(one: &Value) -> Option<i64> {
    time(&one["originalStartTime"]).or_else(|| time(&one["start"])).map(|time| time.0)
}

/// How far the clock of the series is before Greenwich on that day.
fn ahead(one: &Value) -> i64 {
    let at = if one["originalStartTime"]["dateTime"].is_string() { &one["originalStartTime"] } else { &one["start"] };
    at["dateTime"].as_str().and_then(|text| Some(civil(text)? - i64::from(moment(text)?))).unwrap_or(0)
}

/// What Google is asked for.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    /// The master is another one now. With what it was in the same places before.
    All { patch: Value, was: Value },
    /// The old series ends, and a new one begins. `until` is the mark by which the shortened one is known.
    Split { patch: Value, was: Value, until: String, new: Value },
}

fn odd(why: &str) -> Trouble {
    Trouble::Other(why.into())
}

fn lines(all: &Value) -> Vec<String> {
    all["recurrence"].as_array().into_iter().flatten().filter_map(|one| Some(one.as_str()?.to_string())).collect()
}

impl Grip<'_> {
    /// The moments in a line such as `EXDATE;TZID=Australia/Melbourne:20261228T090000,20260804T090000`, by the clock of the series.
    fn moments(&self, line: &str) -> Vec<i64> {
        let far = ahead(self.one);
        line.split_once(':').map_or(vec![], |(_, all)| all.split(',').filter_map(|one| Some(unshort(one)? + if one.ends_with('Z') { far } else { 0 })).collect())
    }

    fn list(&self, name: &str, all: &BTreeSet<i64>, whole: bool) -> Option<String> {
        let how = if whole { ";VALUE=DATE".to_string() } else { format!(";TZID={}", self.zone) };
        (!all.is_empty()).then(|| format!("{name}{how}:{}", all.iter().map(|one| short(*one, whole)).collect::<Vec<_>>().join(",")))
    }

    /// The end of a rule after its days have moved, in the form that goes with them.
    fn until(&self, end: &str, more: i64, was_whole: bool, whole: bool) -> Option<String> {
        let (far, given) = (ahead(self.one), unshort(end)?);
        let local = if end.len() < 15 { given } else { given + far };
        Some(match (end.len() < 15, whole) {
            (_, true) => short(local.div_euclid(DAY) * DAY + more.div_euclid(DAY) * DAY, true),
            (true, false) => format!("{}Z", short(local + DAY - 1 + if was_whole { 0 } else { more } - far, false)),
            (false, false) => format!("{}Z", short(given + more, false)),
        })
    }

    /// The rules of the old series when it ends before this day, and the mark of that end.
    fn shortened(&self) -> Result<(Vec<String>, String), Trouble> {
        let (due, whole) = (due(self.one).ok_or_else(|| odd("this event has no time."))?, time(&self.all["start"]).is_some_and(|start| start.1));
        let end = if whole { short(due - DAY, true) } else { format!("{}Z", short(due - 1 - ahead(self.one), false)) };
        let mut all = vec![];
        for one in lines(self.all) {
            if let Some(mut rule) = parts(&one) {
                set(&mut rule, "COUNT", None);
                set(&mut rule, "UNTIL", Some(end.clone()));
                all.push(line(&rule));
            } else if one.starts_with("RDATE") {
                all.extend(self.list("RDATE", &self.moments(&one).into_iter().filter(|at| *at < due).collect(), whole));
            } else {
                all.push(one);
            }
        }
        if !all.iter().any(|one| one.starts_with("RRULE:")) {
            return Err(odd("this event repeats in a way that Postie cannot divide. Change it in Google Calendar."));
        }
        Ok((all, end))
    }

    pub fn is_first(&self) -> bool {
        matches!((time(&self.all["start"]), due(self.one)), (Some((first, _)), Some(due)) if due <= first)
    }

    /// Takes away this one and all later ones: what the master gets, and what it was.
    pub fn end(&self) -> Result<(Value, Value), Trouble> {
        let (rules, _) = self.shortened()?;
        Ok((json!({ "recurrence": rules }), json!({ "recurrence": self.with_gone() })))
    }

    /// The rules as they are, and those who were taken out one by one stay out, whatever Google remembers of them when the times change.
    fn with_gone(&self) -> Vec<String> {
        let mut rules = lines(self.all);
        let whole = time(&self.all["start"]).is_some_and(|start| start.1);
        let known: BTreeSet<i64> = rules.iter().filter(|one| one.starts_with("EXDATE")).flat_map(|one| self.moments(one)).collect();
        rules.extend(self.list("EXDATE", &self.gone.iter().copied().filter(|at| !known.contains(at)).collect(), whole));
        rules
    }

    /// What the person has changed on one of them, for the others. `id` and `meet` are names that nobody has yet.
    pub fn change(&self, wish: &Wish, here: &str, id: &str, meet: &str) -> Result<Change, Trouble> {
        let old = wish.old.as_deref().ok_or_else(|| odd("there is no event to change."))?;
        let missing = || odd("the series could not be read.");
        let (due, (first, was_whole), (last, _)) = (due(self.one).ok_or_else(missing)?, time(&self.all["start"]).ok_or_else(missing)?, time(&self.all["end"]).ok_or_else(missing)?);
        let is_moved = (wish.start, wish.end, wish.whole_day) != (old.start, old.end, old.whole_day);
        let (whole, far) = (wish.whole_day, ahead(self.one));
        let local = |at: u32| if whole || self.is_here { i64::from(at) + i64::from(when::offset(at)) } else { i64::from(at) + far };
        let (to, length) = if is_moved { (local(wish.start), local(wish.end) - local(wish.start)) } else { (due, last - first) };
        let whole = if is_moved { whole } else { was_whole };
        // A day has no zone, and one with an hour that had none before lives where the person is.
        let zone = if was_whole { here } else { self.zone };

        let (from_day, to_day) = (due.div_euclid(DAY), to.div_euclid(DAY));
        let is_later = wish.reach == Reach::Later && !self.is_first();
        let given = lines(self.all);
        let (rules, way) = match wish.again {
            Some(_) => (vec![], Way::Days(to_day - from_day)),
            None => follow(&given, from_day, to_day).ok_or_else(|| odd("this event repeats on several days, so only one of them at a time can go to another day."))?,
        };
        let carry = |at: i64| Some(way.day(at.div_euclid(DAY))? * DAY + if is_moved { to.rem_euclid(DAY) } else { at.rem_euclid(DAY) });
        let start = if is_later || wish.again.is_some() { to } else { carry(first).ok_or_else(|| odd("not every month has this day. Choose another one."))? };

        // The end of the series goes along with its days, or the last one would fall off.
        let mut new = vec![];
        let ends = |mut rule: Parts| -> Result<String, Trouble> {
            let old = single(&given);
            let end = part(&rule, "UNTIL").map(String::from).or_else(|| old.as_ref().and_then(|old| part(old, "UNTIL")).filter(|_| wish.again.is_some()).map(String::from));
            if let Some(end) = end {
                let more = if wish.again.is_some() { 0 } else { to - due };
                set(&mut rule, "UNTIL", Some(self.until(&end, more, was_whole, whole).ok_or_else(missing)?));
            }
            let count = part(&rule, "COUNT").or_else(|| old.as_ref().and_then(|old| part(old, "COUNT")).filter(|_| wish.again.is_some())).and_then(|count| count.parse::<usize>().ok());
            if let Some(count) = count {
                if given.iter().filter(|one| one.starts_with("RRULE:")).count() > 1 {
                    return Err(odd("this event repeats in a way that Postie cannot divide. Change it in Google Calendar."));
                }
                // Google counts those as well that the rule leaves out.
                let out = given.iter().filter(|one| one.starts_with("EXDATE")).flat_map(|one| self.moments(one)).filter(|at| *at < due).count();
                set(&mut rule, "COUNT", Some(if is_later { count.saturating_sub(self.before + out).max(1) } else { count }.to_string()));
            }
            Ok(line(&rule))
        };
        if let Some(again) = wish.again {
            let words = Repeat::ALL.iter().find(|one| one.0 == again).map_or("", |one| one.2);
            if let Some(rule) = parts(words) {
                new.push(ends(rule)?);
            }
        }
        for one in &rules {
            if let Some(rule) = parts(one) {
                new.push(ends(rule)?);
            } else if !one.starts_with("EXDATE") && !one.starts_with("RDATE") {
                new.push(one.clone());
            }
        }
        let stays = |at: &i64| !is_later || *at >= due;
        let (mut out, mut more) = (BTreeSet::new(), BTreeSet::new());
        for one in &given {
            let into = if one.starts_with("EXDATE") { &mut out } else if one.starts_with("RDATE") { &mut more } else { continue };
            into.extend(self.moments(one).into_iter().filter(stays).filter_map(carry));
        }
        out.extend(self.gone.iter().copied().filter(stays).filter_map(carry));
        // The one that the person has in front of them is never among those that are left out.
        out.remove(&to);
        let named = Grip { zone, ..*self };
        if !new.is_empty() {
            new.extend(named.list("RDATE", &more, whole));
            new.extend(named.list("EXDATE", &out, whole));
        }

        let mut patch = self.fields(wish, old, meet);
        let at = |time: i64| if whole { json!({ "date": written(time, true) }) } else { json!({ "dateTime": written(time, false), "timeZone": zone }) };
        if is_later {
            return self.split(wish, old, &patch, (at(start), at(start + length)), &new, is_moved, (id, meet));
        }
        if is_moved || wish.again.is_some() {
            let (mut start, mut end) = (at(start), at(start + length));
            if whole != was_whole {
                let other = if whole { "dateTime" } else { "date" };
                (start[other], end[other]) = (Value::Null, Value::Null);
            }
            (patch["start"], patch["end"]) = (start, end);
            patch["recurrence"] = if new.is_empty() { Value::Null } else { new.into() };
        }
        let mut was = json!({});
        for name in patch.as_object().into_iter().flat_map(|all| all.keys()) {
            was[name] = self.all[name].clone();
        }
        if was["start"].is_object() {
            if whole != was_whole {
                let other = if whole { "date" } else { "dateTime" };
                (was["start"][other], was["end"][other]) = (Value::Null, Value::Null);
            }
            was["recurrence"] = self.with_gone().into();
        }
        Ok(Change::All { patch, was })
    }

    /// What is another one now apart from the time. The guests are those of the master, with whom the person has added and without whom they have taken away.
    fn fields(&self, wish: &Wish, old: &Event, meet: &str) -> Value {
        let mut patch = json!({});
        let was = Wish::of(old);
        for (name, new, old) in [("summary", &wish.title, &was.title), ("location", &wish.place, &was.place), ("description", &wish.about, &was.about)] {
            if new != old {
                patch[name] = new.trim().into();
            }
        }
        let (now, before) = (wish.invited(), was.invited());
        let has = |all: &[(String, String)], address: &str| all.iter().any(|one| one.1.eq_ignore_ascii_case(address));
        let mut guests: Vec<Value> = self.all["attendees"].as_array().cloned().unwrap_or_default();
        let address = |one: &Value| one["email"].as_str().unwrap_or_default().to_string();
        let new: Vec<_> = now.iter().filter(|one| !has(&before, &one.1) && !one.1.eq_ignore_ascii_case(&wish.account) && !guests.iter().any(|guest| address(guest).eq_ignore_ascii_case(&one.1))).collect();
        let is_gone = |one: &Value| has(&before, &address(one)) && !has(&now, &address(one));
        if !new.is_empty() || guests.iter().any(is_gone) {
            guests.retain(|one| !is_gone(one));
            if !guests.iter().any(|one| one["self"] == true) {
                guests.push(json!({ "email": wish.account, "responseStatus": "accepted" }));
            }
            guests.extend(new.into_iter().map(|(name, address)| if name.is_empty() { json!({ "email": address }) } else { json!({ "email": address, "displayName": name }) }));
            patch["attendees"] = guests.into();
        }
        if wish.meets && old.call.is_empty() {
            patch["conferenceData"] = room(meet);
        } else if !wish.meets && old.call.starts_with("https://meet.google.com/") {
            patch["conferenceData"] = Value::Null;
        }
        patch
    }

    fn split(&self, wish: &Wish, old: &Event, patch: &Value, (start, end): (Value, Value), rules: &[String], is_moved: bool, (id, meet): (&str, &str)) -> Result<Change, Trouble> {
        const SAME: [&str; 14] = ["summary", "description", "location", "colorId", "visibility", "transparency", "reminders", "guestsCanModify", "guestsCanInviteOthers", "guestsCanSeeOtherGuests", "attachments",
            "extendedProperties", "source", "attendees"];
        let mut new = json!({ "id": crate::event_id(id), "start": start, "end": end });
        for name in SAME {
            let value = patch.get(name).unwrap_or(&self.all[name]);
            if !value.is_null() {
                new[name] = value.clone();
            }
        }
        if !rules.is_empty() {
            new["recurrence"] = rules.into();
        }
        for one in new["attendees"].as_array_mut().into_iter().flatten().filter_map(Value::as_object_mut) {
            let keeps = one.get("self") == Some(&true.into()) || one.get("resource") == Some(&true.into()) || !is_moved;
            // Who said yes to another time has not said it to this one.
            if !keeps {
                one.insert("responseStatus".into(), "needsAction".into());
            }
            ["self", "organizer", "id"].iter().for_each(|name| _ = one.remove(*name));
        }
        // Google asks for a room of its own for each series. The one of another service goes along.
        let is_meet = old.call.starts_with("https://meet.google.com/") || self.all["conferenceData"]["conferenceSolution"]["key"]["type"] == "hangoutsMeet";
        if wish.meets && (old.call.is_empty() || is_meet) {
            new["conferenceData"] = room(meet);
        } else if wish.meets && self.all["conferenceData"].is_object() {
            new["conferenceData"] = self.all["conferenceData"].clone();
        }
        let (short, until) = self.shortened()?;
        Ok(Change::Split { patch: json!({ "recurrence": short }), was: json!({ "recurrence": self.with_gone() }), until, new })
    }
}

fn room(meet: &str) -> Value {
    json!({ "createRequest": { "requestId": meet, "conferenceSolutionKey": { "type": "hangoutsMeet" } } })
}

/// Shows the others of a series where they will stand, while Google hears of it.
pub fn carried(events: &mut [Event], wish: &Wish) {
    let Some(old) = &wish.old else { return };
    let (days, long) = (((i64::from(when::midnight(wish.start, 0)) - i64::from(when::midnight(old.due(), 0))) as f64 / DAY as f64).round() as i32, wish.end - wish.start);
    let is_moved = (wish.start, wish.end) != (old.start, old.end) && wish.whole_day == old.whole_day;
    for one in events.iter_mut().filter(|one| is_moved && one.is_of(old) && (wish.reach == Reach::All || one.due() >= old.due())) {
        let start = when::by_clock(when::midnight(one.due(), -days), when::minute(wish.start));
        (one.start, one.end) = (start, start + long);
    }
}

/// What the person is about to do with one of a series.
pub enum Deed<'a> {
    /// Another time for it, and that in words.
    Move(&'a Wish, String),
    Change(&'a Wish),
    Delete,
}

/// The question before anything goes out: its title, what it says, and the answers with what each is for.
#[derive(Debug, PartialEq)]
pub struct Question {
    pub title: String,
    pub about: String,
    pub answers: Vec<(&'static str, Reach)>,
}

pub const ONE: (&str, Reach) = ("Only This One", Reach::One);
pub const LATER: (&str, Reach) = ("This and All Later", Reach::Later);
pub const ALL: (&str, Reach) = ("All of Them", Reach::All);

/// Asks which of them are meant, and offers only what can be done.
pub fn question(event: &Event, rule: Option<&Rule>, others: &[&Event], deed: &Deed, now: u32) -> Question {
    let (wish, goes) = match deed { Deed::Move(wish, _) | Deed::Change(wish) => (Some(*wish), false), Deed::Delete => (None, true) };
    // Whom the person has just added hears of it too.
    let mut asked: BTreeSet<String> = event.others().filter(|guest| !guest.is_room).map(|guest| guest.address.to_lowercase()).collect();
    asked.extend(wish.into_iter().flat_map(Wish::invited).map(|one| one.1.to_lowercase()));
    let guests = asked.len();
    let again = wish.and_then(|wish| wish.again);
    let day = |at: u32| (i64::from(at) + i64::from(when::offset(at))).div_euclid(DAY);
    let is_moved = wish.is_some_and(|wish| (wish.start, wish.end, wish.whole_day) != (event.start, event.end, event.whole_day));
    let fits = again.is_some() || !is_moved || wish.is_none_or(|wish| rule.is_none_or(|rule| follow(&rule.lines, day(event.due()), day(wish.start)).is_some()));
    // For the first of them all later ones are all of them.
    let is_first = rule.is_some_and(|rule| event.due() <= rule.start);
    let may_divide = event.is_mine && fits && !is_first;
    let answers = if again.is_some() { vec![if is_first { ALL } else { LATER }] } else {
        let mut all = vec![ONE];
        all.extend(may_divide.then_some(LATER));
        all.extend(fits.then_some(ALL));
        all
    };
    let title = match deed {
        Deed::Move(_, to) => format!("Move \u{201c}{}\u{201d} to {to}?", event.title),
        Deed::Change(_) if again.is_some() => format!("Change how often \u{201c}{}\u{201d} repeats?", event.title),
        Deed::Change(_) => format!("Change only this \u{201c}{}\u{201d}, or more of them?", event.title),
        Deed::Delete => format!("{} \u{201c}{}\u{201d}?", if event.is_mine { "Delete" } else { "Remove" }, event.title),
    };
    let often = rule.map(|rule| words(&rule.lines, event.due())).filter(|often| !often.is_empty());
    let mut about = vec![match (&often, fits) {
        (Some(often), true) => format!("It repeats {often}."),
        (Some(often), false) => format!("It repeats {often}, so only this one can go to another day."),
        (None, true) => "It repeats.".into(),
        (None, false) => "Only this one of its series can go to another day.".into(),
    }];
    if again.is_some() && !is_first {
        about.push("This one and all later ones change. Those before stay as they are.".into());
    }
    let has = |reach: Reach| answers.iter().any(|one| one.1 == reach);
    if !event.is_mine && goes {
        about.push("It leaves your calendar and stays in those of the others.".into());
    } else if guests > 0 {
        let who = if guests == 1 { "Its guest gets".to_string() } else { format!("Its {guests} guests get") };
        let divides = has(Reach::Later) && !goes;
        about.push(match (divides, answers.len()) {
            (true, 1) => format!("{who} two emails: one ends the old series, and one invites to the new one."),
            (true, _) => format!("{who} an email. With {} it is two: one ends the old series, and one invites to the new one.", LATER.0),
            _ => format!("{who} an email."),
        });
    }
    if has(Reach::Later) && !goes && wish.is_some_and(|wish| wish.meets) && event.call.starts_with("https://meet.google.com/") {
        about.push("The new series gets a new Meet link.".into());
    }
    let is_other = |one: &&&Event| one.start != one.due() || one.title != event.title || one.place != event.place || one.end - one.start != event.end - event.start;
    if !goes && answers.len() > 1 && others.iter().filter(|one| one.is_of(event) && (has(Reach::All) || one.due() >= event.due())).any(|one| is_other(&one)) {
        about.push("Some were changed on their own. They follow too, and Undo does not bring that back.".into());
    }
    if has(Reach::All) && rule.is_some_and(|rule| rule.start < now) && !is_first {
        about.push(format!("{} includes those that are over.", ALL.0));
    }
    Question { title, about: about.join(" "), answers }
}

/// What takes back a change of a series, or brings back what was deleted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Back {
    pub account: String,
    pub calendar: String,
    /// The event at Google that gets back what it was, and what it has to be now for that.
    pub id: String,
    pub was: Value,
    pub now: Value,
    /// The new series, which goes again, with what it has to be.
    pub new: Option<(String, Value)>,
    pub title: String,
    pub start: u32,
    /// So many people get an email about it.
    pub guests: usize,
}

/// Whether nobody has changed this in the meantime. What the guests have answered does not count.
pub fn is_still(now: &Value, then: &Value) -> bool {
    // The same moment is written with another zone when it is asked for in another way.
    let at = |one: &Value| one["dateTime"].as_str().and_then(moment).map_or_else(|| one["date"].to_string(), |at| at.to_string());
    ["status", "summary", "location", "description", "recurrence"].iter().all(|name| then.get(name).is_none_or(|then| now.get(name).unwrap_or(&Value::Null) == then))
        && ["start", "end"].iter().all(|name| then.get(name).is_none_or(|then| at(&now[name]) == at(then)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Guest;

    fn day(text: &str) -> i64 {
        civil(text).unwrap() / DAY
    }

    #[test]
    fn a_rule_follows_its_day() {
        let to = |rule: &str, from: &str, till: &str| follow(&[format!("RRULE:{rule}")], day(from), day(till)).map(|(lines, way)| (lines[0][6..].to_string(), way));
        let is = |rule: &str, from: &str, till: &str, new: &str, first: &str, first_new: &str| {
            let (rule, way) = to(rule, from, till).unwrap();
            assert_eq!((&*rule, written(way.day(day(first)).unwrap() * DAY, true)), (new, first_new.to_string()));
        };
        is("FREQ=WEEKLY;BYDAY=TU", "2027-03-02", "2027-03-04", "FREQ=WEEKLY;BYDAY=TH", "2027-01-05", "2027-01-07");
        is("FREQ=WEEKLY", "2027-03-02", "2027-03-01", "FREQ=WEEKLY", "2027-01-05", "2027-01-04");
        // The second Tuesday becomes the second Wednesday, also in a month where that is the week after.
        is("FREQ=MONTHLY;BYDAY=2TU", "2027-03-09", "2027-03-10", "FREQ=MONTHLY;BYDAY=2WE", "2027-06-08", "2027-06-09");
        is("FREQ=MONTHLY;BYDAY=2TU", "2027-03-09", "2027-03-10", "FREQ=MONTHLY;BYDAY=2WE", "2026-12-08", "2026-12-09");
        is("FREQ=MONTHLY;BYDAY=2TU", "2027-03-09", "2027-03-10", "FREQ=MONTHLY;BYDAY=2WE", "2027-09-14", "2027-09-08");
        is("FREQ=MONTHLY;BYDAY=-1FR", "2027-03-26", "2027-03-25", "FREQ=MONTHLY;BYDAY=-1TH", "2027-01-29", "2027-01-28");
        is("FREQ=MONTHLY;BYMONTHDAY=15", "2027-03-15", "2027-03-20", "FREQ=MONTHLY;BYMONTHDAY=20", "2027-01-15", "2027-01-20");
        is("FREQ=MONTHLY", "2027-01-31", "2027-02-01", "FREQ=MONTHLY", "2026-12-31", "2027-01-01");
        is("FREQ=YEARLY", "2027-01-31", "2027-02-02", "FREQ=YEARLY", "2025-01-31", "2025-02-02");
        for none in ["FREQ=DAILY", "FREQ=WEEKLY;BYDAY=MO,TU", "FREQ=WEEKLY;BYDAY=WE", "FREQ=MONTHLY;BYDAY=TU;BYSETPOS=2", "FREQ=MONTHLY;BYMONTHDAY=9,20"] {
            assert_eq!(to(none, "2027-03-09", "2027-03-10"), None, "{none}");
            assert!(to(none, "2027-03-09", "2027-03-09").is_some());
        }
    }

    #[test]
    fn says_how_often() {
        let at = clock::read("2027-03-09T10:00").unwrap();
        let says = |rule: &str| words(&[format!("RRULE:{rule}")], at);
        for (rule, words) in [
            ("FREQ=WEEKLY", "every week on Tuesday"), ("FREQ=WEEKLY;BYDAY=WE,MO", "every week on Monday and Wednesday"), ("FREQ=WEEKLY;INTERVAL=2;BYDAY=TU", "every other week on Tuesday"),
            ("FREQ=WEEKLY;WKST=SU;BYDAY=MO,TU,WE,TH,FR", "every weekday"), ("FREQ=DAILY", "every day"), ("FREQ=MONTHLY;BYDAY=2TU", "every month on the second Tuesday"), ("FREQ=MONTHLY;BYDAY=-1FR", "every month on the last Friday"),
            ("FREQ=MONTHLY;INTERVAL=3", "every 3 months"), ("FREQ=YEARLY", "every year"), ("FREQ=MONTHLY;BYSETPOS=1;BYDAY=MO", ""), ("FREQ=HOURLY", ""),
        ] {
            assert_eq!(says(rule), words);
        }
        assert!(says("FREQ=WEEKLY;UNTIL=20270601T000000Z").starts_with("every week on Tuesday until Tuesday, "));
        for (repeat, _, rule) in Repeat::ALL.iter().skip(1) {
            assert_eq!(Repeat::of(&[(*rule).to_string()]), Some(*repeat));
        }
        assert_eq!(Repeat::of(&["RRULE:FREQ=WEEKLY;INTERVAL=3".into()]), None);
    }

    #[test]
    fn asks_what_can_be_done() {
        let at = |text: &str| clock::read(text).unwrap();
        let event = Event {
            id: "s_1".into(), title: "Sync".into(), series: "s".into(), start: at("2027-03-09T10:00"), end: at("2027-03-09T10:30"), due: at("2027-03-09T10:00"), is_mine: true, call: "https://meet.google.com/a".into(),
            guests: vec![Guest { address: "a@x.example".into(), ..Guest::default() }, Guest { address: "b@x.example".into(), ..Guest::default() }], ..Event::default()
        };
        let rule = |text: &str, start: &str| Rule { lines: vec![format!("RRULE:{text}")], start: at(start) };
        let weekly = rule("FREQ=WEEKLY", "2027-01-05T10:00");
        let moved = Wish { start: at("2027-03-10T10:00"), end: at("2027-03-10T10:30"), ..Wish::of(&event) };
        let asks = |event: &Event, rule: &Rule, others: &[&Event], deed: &Deed| question(event, Some(rule), others, deed, at("2027-03-01T10:00"));
        let to = || Deed::Move(&moved, "Wednesday, 10 March, 10:00".into());
        let said = asks(&event, &weekly, &[], &to());
        assert_eq!((&*said.title, &*said.answers), ("Move \u{201c}Sync\u{201d} to Wednesday, 10 March, 10:00?", &[ONE, LATER, ALL][..]));
        assert_eq!(said.about, "It repeats every week on Tuesday. Its 2 guests get an email. With This and All Later it is two: one ends the old series, and one invites to the new one. The new series gets a new Meet link. All of Them includes those that are over.");
        // Each weekday cannot go to the next day, and the first of all has none before it.
        let said = asks(&event, &rule("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR", "2027-01-05T10:00"), &[], &to());
        assert!(said.answers == [ONE] && said.about.contains("every weekday, so only this one can go to another day."));
        assert_eq!(asks(&event, &rule("FREQ=WEEKLY", "2027-03-09T10:00"), &[], &to()).answers, [ONE, ALL]);
        let theirs = Event { is_mine: false, ..event.clone() };
        let said = asks(&theirs, &weekly, &[], &Deed::Delete);
        assert!(said.answers == [ONE, ALL] && said.title.starts_with("Remove") && said.about.contains("stays in those of the others") && !said.about.contains("email"));
        let said = asks(&event, &weekly, &[], &Deed::Delete);
        assert!(said.answers == [ONE, LATER, ALL] && !said.about.contains("two") && !said.about.contains("Meet"));
        let often = Wish { again: Some(Repeat::Monthly), ..Wish::of(&event) };
        assert_eq!(asks(&event, &weekly, &[], &Deed::Change(&often)).answers, [LATER]);
        let alone = Event { guests: vec![], ..event.clone() };
        let first = Wish { guests: vec!["a@x.example".into()], ..Wish::of(&alone) };
        assert!(asks(&alone, &weekly, &[], &Deed::Change(&first)).about.contains("Its guest gets an email") && !asks(&alone, &weekly, &[], &Deed::Delete).about.contains("email"));
        let apart = Event { id: "s_2".into(), start: at("2027-03-17T10:00"), end: at("2027-03-17T10:30"), due: at("2027-03-16T10:00"), ..event.clone() };
        assert!(asks(&event, &weekly, &[&event, &apart], &to()).about.contains("Some were changed on their own"));
        let same = Event { start: apart.due, end: apart.due + 1800, ..apart.clone() };
        assert!(!asks(&event, &weekly, &[&event, &same], &to()).about.contains("Some were"));

        // The window shows them at their new time before Google does.
        let mut all = [event.clone(), Event { id: "s_0".into(), start: at("2027-03-02T10:00"), end: at("2027-03-02T10:30"), due: at("2027-03-02T10:00"), ..event.clone() }, same];
        carried(&mut all, &Wish { reach: Reach::Later, ..moved });
        assert_eq!(all.map(|one| clock::written(one.start)), ["2027-03-10T10:00", "2027-03-02T10:00", "2027-03-17T10:00"]);
    }
}
