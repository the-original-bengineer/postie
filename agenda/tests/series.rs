//! A repeating event as a whole, with a Google that is made up here and keeps its rules: it makes the days of a series from its master, forgets what was changed on single days when
//! the time of the series changes, and writes each letter to the guests into a list.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use agenda::book::Book;
use agenda::line::{Line, moment};
use agenda::series::{Back, Reach};
use agenda::staff::Staff;
use agenda::work::{Ask, Tell, Work};
use agenda::{Event, Repeat, Wish, clock};
use engine::google::Google;
use engine::query::days;
use engine::sync::{Method, Reply};
use engine::when;
use engine::worker::Request;
use serde_json::{Value, json};

const ME: &str = "ben@northlane.example";
const LAURA: &str = "laura@northlane.example";
const HERE: &str = "Here/Zone";
const FAR: &str = "Far/Zone";
const DAY: i64 = 86_400;
const NAMES: [&str; 7] = ["SU", "MO", "TU", "WE", "TH", "FR", "SA"];

#[derive(Default)]
struct Cloud {
    all: BTreeMap<String, Value>,
    /// Single days that are not as the rule says, by their own name.
    apart: BTreeMap<String, Value>,
    count: u32,
    /// What went out: the way, and to which event.
    mail: Vec<String>,
    fails: Option<&'static str>,
    is_away: bool,
}

fn civil(text: &str) -> i64 {
    let n = |a: usize, b: usize| text[a..b].parse::<i64>().unwrap();
    let day = days(n(0, 4), n(5, 7), n(8, 10)) * DAY;
    if text.len() < 19 { day } else { day + n(11, 13) * 3600 + n(14, 16) * 60 }
}

fn text(at: i64) -> String {
    let day = at.div_euclid(DAY);
    let (mut y, mut m) = (1970, 1);
    while days(y + 1, 1, 1) <= day { y += 1 }
    while m < 12 && days(y, m + 1, 1) <= day { m += 1 }
    format!("{y:04}-{m:02}-{:02}T{:02}:{:02}:00", day - days(y, m, 1) + 1, at.rem_euclid(DAY) / 3600, at.rem_euclid(DAY) / 60 % 60)
}

fn short(at: i64) -> String {
    text(at).replace(['-', ':'], "")
}

/// A time by the clock of a zone as a moment, and back.
fn moment_of(at: i64, zone: &str) -> i64 {
    if zone == FAR { at - 36_000 } else { i64::from(clock::read(&text(at)[..16]).unwrap()) }
}

fn clock_of(at: i64, zone: &str) -> i64 {
    at + if zone == FAR { 36_000 } else { i64::from(when::offset(at as u32)) }
}

fn time(value: &Value) -> (i64, bool, String) {
    let zone = value["timeZone"].as_str().unwrap_or(HERE).to_string();
    if let Some(day) = value["date"].as_str() { return (civil(day), true, zone) }
    let given = value["dateTime"].as_str().unwrap();
    (if given.len() == 19 { civil(given) } else { clock_of(i64::from(moment(given).unwrap()), &zone) }, false, zone)
}

fn shown(at: i64, whole: bool, zone: &str, asked: &str) -> Value {
    if whole { return json!({ "date": &text(at)[..10] }) }
    let moment = moment_of(at, zone);
    let local = clock_of(moment, asked);
    let far = local - moment;
    json!({ "dateTime": format!("{}{}{:02}:{:02}", text(local), if far < 0 { '-' } else { '+' }, far.abs() / 3600, far.abs() / 60 % 60), "timeZone": zone })
}

/// When the days of a series begin, by its own clock.
fn begins(one: &Value) -> Vec<i64> {
    let (start, whole, zone) = time(&one["start"]);
    let lines: Vec<&str> = one["recurrence"].as_array().into_iter().flatten().map(|line| line.as_str().unwrap()).collect();
    let part = |name: &str| lines.iter().find_map(|line| line.strip_prefix("RRULE:"))?.split(';').find_map(|part| part.strip_prefix(name)?.strip_prefix('='));
    let unshort = |text: &str| civil(&if text.len() < 15 { format!("{}-{}-{}", &text[..4], &text[4..6], &text[6..8]) } else { format!("{}-{}-{}T{}:{}:00", &text[..4], &text[4..6], &text[6..8], &text[9..11], &text[11..13]) }) + if text.len() > 14 { text[13..15].parse::<i64>().unwrap() } else { 0 };
    let every: i64 = part("INTERVAL").map_or(1, |n| n.parse().unwrap());
    let until = part("UNTIL").map(|end| {
        assert_eq!(end.len() < 15, whole, "Google refuses an end of another kind than the start");
        if whole { unshort(end) } else { clock_of(unshort(end), &zone) }
    });
    let count = part("COUNT").map(|n| n.parse::<usize>().unwrap());
    let names: Vec<String> = part("BYDAY").map_or(vec![], |all| all.split(',').map(String::from).collect());
    let first = start.div_euclid(DAY);
    let week = |day: i64| (day + 3).div_euclid(7);
    let of_month = |day: i64| text(day * DAY)[8..10].parse::<i64>().unwrap();
    let name = |day: i64| NAMES[(day + 4).rem_euclid(7) as usize];
    let fits = |day: i64| match part("FREQ").unwrap() {
        "DAILY" => (day - first) % every == 0,
        "WEEKLY" => (week(day) - week(first)) % every == 0 && if names.is_empty() { name(day) == name(first) } else { names.iter().any(|one| one == name(day)) },
        "MONTHLY" => match names.first() {
            None => of_month(day) == part("BYMONTHDAY").map_or(of_month(first), |n| n.parse().unwrap()),
            Some(one) => one[one.len() - 2..] == *name(day) && one[..one.len() - 2].parse::<i64>().unwrap() == (of_month(day) - 1) / 7 + 1,
        },
        _ => panic!("no such rule here"),
    };
    let out: Vec<i64> = lines.iter().filter_map(|line| line.strip_prefix("EXDATE")).flat_map(|line| line.split_once(':').unwrap().1.split(',')).map(unshort).collect();
    let mut all: Vec<i64> = (first..first + 900).filter(|day| *day == first || fits(*day)).map(|day| day * DAY + start.rem_euclid(DAY)).filter(|at| until.is_none_or(|end| *at <= end)).collect();
    all.truncate(count.unwrap_or(usize::MAX));
    all.retain(|at| !out.contains(at));
    all
}

impl Cloud {
    fn error(code: u16) -> Reply {
        Reply::Answer(code, json!({ "error": { "code": code, "message": "No." } }).to_string().into_bytes())
    }

    fn view(one: &Value, asked: &str) -> Value {
        let mut one = one.clone();
        for side in ["start", "end", "originalStartTime"] {
            if one[side].is_object() {
                let (at, whole, zone) = time(&one[side]);
                one[side] = shown(at, whole, &zone, asked);
            } else {
                one.as_object_mut().unwrap().remove(side);
            }
        }
        for guest in one["attendees"].as_array_mut().into_iter().flatten() {
            if guest["email"] == ME { guest["self"] = true.into() }
        }
        one
    }

    /// The days of one series, also those that were taken out.
    fn days(&self, id: &str) -> Vec<Value> {
        let master = &self.all[id];
        if !master["recurrence"].is_array() || master["status"] == "cancelled" { return vec![] }
        let ((start, whole, zone), (end, ..)) = (time(&master["start"]), time(&master["end"]));
        begins(master).into_iter().map(|at| {
            let name = format!("{id}_{}", short(at));
            self.apart.get(&name).cloned().unwrap_or_else(|| {
                let mut one = master.clone();
                one.as_object_mut().unwrap().remove("recurrence");
                (one["id"], one["recurringEventId"], one["originalStartTime"]) = (name.into(), id.into(), shown(at, whole, &zone, &zone));
                (one["start"], one["end"]) = (shown(at, whole, &zone, &zone), shown(at + end - start, whole, &zone, &zone));
                one
            })
        }).collect()
    }

    fn find(&self, id: &str) -> Option<Value> {
        self.all.get(id).cloned().or_else(|| self.days(id.rsplit_once('_')?.0).into_iter().find(|one| one["id"] == id))
    }

    fn answer(&mut self, request: &Request) -> Reply {
        let ok = |value: Value| Reply::Answer(200, value.to_string().into_bytes());
        if self.is_away { return Reply::Unsent }
        if request.url.ends_with("/token") {
            return ok(json!({ "access_token": "hour", "expires_in": 3600, "refresh_token": "", "scope": "" }));
        }
        let path = request.url.strip_prefix("https://cloud.example/calendar/v3").unwrap();
        let body: Value = request.body.as_ref().map_or(Value::Null, |body| serde_json::from_slice(body).unwrap());
        if path.starts_with("/users/me") {
            return ok(json!({ "items": [{ "id": ME, "summary": ME, "accessRole": "owner", "primary": true, "selected": true }] }));
        }
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        assert!(request.method == Method::Get || !query.contains("timeZone"), "Google knows this only where something is read");
        let asked = if query.contains("timeZone=Far") || request.method != Method::Get { FAR } else { HERE };
        let rest = path.strip_prefix("/calendars/ben%40northlane.example/events").unwrap().trim_start_matches('/');
        let way = format!("{:?}", request.method);
        if self.fails.is_some_and(|fails| way == fails) { return Self::error(400) }
        self.count += 1;
        let etag = Value::from(format!("\"{}\"", self.count));
        if let Some(id) = rest.strip_suffix("/instances") {
            return ok(json!({ "items": self.days(id).iter().map(|one| Self::view(one, asked)).collect::<Vec<_>>() }));
        }
        match (request.method, rest) {
            (Method::Get, "") if query.contains("singleEvents=false") => ok(json!({ "items": self.all.values().filter(|one| one["status"] != "cancelled").map(|one| Self::view(one, HERE)).collect::<Vec<_>>() })),
            (Method::Get, "") => {
                let ids: Vec<String> = self.all.keys().cloned().collect();
                let all = ids.iter().flat_map(|id| if self.all[id]["recurrence"].is_array() { self.days(id) } else { vec![self.all[id].clone()] });
                ok(json!({ "items": all.filter(|one| one["status"] != "cancelled").map(|one| Self::view(&one, HERE)).collect::<Vec<_>>() }))
            }
            (Method::Post, "") => {
                assert!(query.contains("sendUpdates=all"));
                let mut new = body;
                let id = new["id"].as_str().unwrap().to_string();
                assert!(new["attendees"].as_array().into_iter().flatten().all(|one| one["self"].is_null()));
                (new["etag"], new["organizer"], new["iCalUID"]) = (etag, json!({ "email": ME, "self": true }), id.clone().into());
                if new["conferenceData"]["createRequest"].is_object() { new["conferenceData"] = meet("new") }
                self.mail.push(format!("new {}", new["summary"].as_str().unwrap()));
                self.all.insert(id, new.clone());
                ok(Self::view(&new, asked))
            }
            (Method::Get, id) => self.find(id).map_or_else(|| Self::error(404), |one| ok(Self::view(&one, asked))),
            (method, id) => {
                let Some(mut one) = self.find(id) else { return Self::error(404) };
                assert!(query.contains("sendUpdates=all"));
                if !request.more.iter().any(|(name, value)| *name == "If-Match" && one["etag"] == **value) { return Self::error(412) }
                if method == Method::Delete && one["status"] == "cancelled" { return Self::error(410) }
                let body = if method == Method::Delete { json!({ "status": "cancelled" }) } else { body };
                self.mail.push(format!("{way} {id}"));
                let old = begins_or_none(&one);
                for (name, value) in body.as_object().unwrap() {
                    if let (Some(into), Some(from)) = (one[name].as_object_mut(), value.as_object()) {
                        from.iter().for_each(|(name, value)| _ = into.insert(name.clone(), value.clone()));
                        into.retain(|_, value| !value.is_null());
                    } else {
                        one[name] = value.clone();
                    }
                    if value.is_null() { one.as_object_mut().unwrap().remove(name); }
                }
                one["etag"] = etag;
                if one["conferenceData"]["createRequest"].is_object() { one["conferenceData"] = meet("made") }
                if self.all.contains_key(id) {
                    if one["status"] == "confirmed" { one.as_object_mut().unwrap().remove("status"); }
                    self.all.insert(id.into(), one.clone());
                    if body["start"].is_object() && begins_or_none(&one) != old {
                        self.apart.retain(|_, other| other["recurringEventId"] != id);
                    } else {
                        for other in self.apart.values_mut().filter(|other| other["recurringEventId"] == id) {
                            body.as_object().unwrap().iter().filter(|(name, _)| !["start", "end", "recurrence", "status"].contains(&&***name)).for_each(|(name, value)| other[name] = value.clone());
                        }
                    }
                } else {
                    self.apart.insert(id.into(), one.clone());
                }
                if method == Method::Delete { Reply::Answer(204, vec![]) } else { ok(Self::view(&one, asked)) }
            }
        }
    }
}

fn begins_or_none(one: &Value) -> Vec<i64> {
    if one["recurrence"].is_array() { begins(one) } else { vec![] }
}

fn meet(name: &str) -> Value {
    json!({ "conferenceSolution": { "key": { "type": "hangoutsMeet" } }, "entryPoints": [{ "entryPointType": "video", "uri": format!("https://meet.google.com/{name}") }] })
}

struct Trial {
    cloud: Arc<Mutex<Cloud>>,
    told: Arc<Mutex<Vec<String>>>,
    backs: Arc<Mutex<Vec<Back>>>,
    work: Work<Box<dyn Fn(Tell)>>,
    /// The day on which the series begins, by the clock.
    first: i64,
}

impl Trial {
    /// A series that begins on this weekday, some weeks before today.
    fn new(name: &str, weekday: usize, rule: &str, more: &Value) -> Self {
        let dir = std::env::temp_dir().join(format!("agenda-series-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("google.json"), r#"{"installed":{"client_id":"ours","client_secret":"s","auth_uri":"https://login.example/a","token_uri":"https://cloud.example/token","api_uri":"https://cloud.example"}}"#).unwrap();
        let today = civil(&clock::written(when::now())[..10]) / DAY;
        let first = (today - 28 + (weekday as i64 - (today + 4)).rem_euclid(7)) * DAY + 10 * 3600;
        let mut master = json!({ "id": "sync", "iCalUID": "uid", "etag": "\"0\"", "summary": "Sync", "organizer": { "email": ME, "self": true }, "recurrence": [rule], "colorId": "7",
            "start": { "dateTime": text(first), "timeZone": HERE }, "end": { "dateTime": text(first + 1800), "timeZone": HERE } });
        more.as_object().unwrap().iter().for_each(|(name, value)| master[name] = value.clone());
        let cloud = Arc::new(Mutex::new(Cloud { all: [("sync".to_string(), master)].into(), ..Cloud::default() }));
        let (told, backs) = (Arc::new(Mutex::new(vec![])), Arc::new(Mutex::new(vec![])));
        let (sky, words, all) = (cloud.clone(), told.clone(), backs.clone());
        let line = Line::new(Google::read(&dir.join("google.json")).unwrap(), HERE.into(), [(ME.to_string(), "key".to_string())].into(), move |request, done| done(sky.lock().unwrap().answer(&request)));
        let tell: Box<dyn Fn(Tell)> = Box::new(move |tell| words.lock().unwrap().push(match tell {
            Tell::Turned { words, back, .. } => { all.lock().unwrap().extend(back.map(|back| *back)); words }
            Tell::Saved { words, .. } | Tell::Done(words) => words,
            Tell::Trouble(why, _) => format!("trouble {why}"),
            Tell::Unsaved { why, .. } => format!("unsaved {why}"),
            _ => return,
        }));
        let mut trial = Self { cloud, told, backs, work: Work { line, book: Book::open(&dir), staff: Staff::open(&dir), dir, tell, own: Default::default() }, first };
        trial.work.do_it(Ask::Look);
        assert!(trial.told().is_empty());
        trial
    }

    fn told(&self) -> Vec<String> { std::mem::take(&mut self.told.lock().unwrap()) }
    fn mail(&self) -> Vec<String> { std::mem::take(&mut self.cloud.lock().unwrap().mail) }

    /// The days of the next months as they stand in the calendar of the person, by the clock, with their titles.
    fn all(&self) -> Vec<(String, String)> {
        let mut all: Vec<_> = self.work.book.events.iter().filter(|one| i64::from(one.start) < self.first + 200 * DAY).map(|one| (clock::written(one.start), one.title.clone())).collect();
        all.sort();
        all
    }

    /// The one that begins so many days after the first, at this hour.
    fn on(&self, days: i64) -> Event {
        let at = text(self.first + days * DAY)[..16].to_string();
        self.work.book.events.iter().find(|one| clock::written(one.due()) == at).unwrap_or_else(|| panic!("nothing on {at}")).clone()
    }

    fn save(&mut self, wish: Wish) { self.work.do_it(Ask::Save { wish: Box::new(wish), random: "x1".into() }) }
    fn remove(&mut self, event: Event, reach: Reach) { self.work.do_it(Ask::Remove { event: Box::new(event), reach, operation: "x2".into() }) }

    fn back(&mut self) -> Vec<String> {
        let back = self.backs.lock().unwrap().pop().expect("something to take back");
        self.work.do_it(Ask::Back { back: Box::new(back), operation: "x3".into() });
        self.told()
    }
}

impl Drop for Trial {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.work.dir); }
}

/// The same event on another day and at another hour, by the clock.
fn moved(event: &Event, days: i64, minutes: i64, reach: Reach) -> Wish {
    let at = |time: u32| clock::read(&text(civil(&format!("{}:00", clock::written(time))) + days * DAY + minutes * 60)[..16]).unwrap();
    Wish { start: at(event.start), end: at(event.end), reach, ..Wish::of(event) }
}

fn guests() -> Value {
    json!({ "attendees": [{ "email": ME, "self": true, "responseStatus": "accepted" }, { "email": LAURA, "responseStatus": "accepted" }], "conferenceData": meet("old") })
}

#[test]
fn moves_all_of_them_and_back() {
    let mut trial = Trial::new("all", 2, "RRULE:FREQ=WEEKLY;BYDAY=TU", &json!({}));
    let before = trial.all();
    assert_eq!(trial.work.book.rule(&trial.on(35)).unwrap().lines, ["RRULE:FREQ=WEEKLY;BYDAY=TU"]);
    // One was taken out before, and stays out at its new time as well.
    trial.remove(trial.on(42), Reach::One);
    assert_eq!((trial.told(), trial.all().len()), (vec!["This one was removed".to_string()], before.len() - 1));
    trial.save(moved(&trial.on(35), 1, 90, Reach::All));
    assert_eq!(trial.told(), ["All of them changed"]);
    let all = trial.all();
    assert_eq!((all.len(), &all[0].0, &all[5].0, &all[6].0), (before.len() - 1, &text(trial.first + DAY + 5400)[..16].to_string(), &text(trial.first + 36 * DAY + 5400)[..16].to_string(), &text(trial.first + 50 * DAY + 5400)[..16].to_string()));
    assert_eq!(trial.back(), ["\u{201c}Sync\u{201d} is back as it was"]);
    assert_eq!(trial.all(), before.iter().filter(|one| !one.0.starts_with(&text(trial.first + 42 * DAY)[..10])).cloned().collect::<Vec<_>>());
}

#[test]
fn moves_this_one_and_all_later_ones() {
    let mut trial = Trial::new("later", 2, "RRULE:FREQ=WEEKLY;BYDAY=TU", &guests());
    let before = trial.all();
    trial.remove(trial.on(49), Reach::One);
    trial.told();
    trial.mail();
    let without = trial.all();
    trial.save(Wish { title: "Longer sync".into(), guests: vec![LAURA.into(), "tom@post.example".into()], ..moved(&trial.on(35), 2, 60, Reach::Later) });
    assert_eq!(trial.told(), ["This one and all later ones changed, and their guests were told"]);
    let mail = trial.mail();
    assert_eq!(mail, ["Patch sync", "new Longer sync"], "one letter for each part");
    let all = trial.all();
    // What is over stays as it was, and what was taken out stays out.
    assert_eq!((all.len(), &all[..5]), (before.len() - 1, &before[..5]));
    let at = |days: i64| (text(trial.first + days * DAY + 3600)[..16].to_string(), "Longer sync".to_string());
    assert_eq!(all[5..8], [at(37), at(44), at(58)]);
    let new = trial.cloud.lock().unwrap().all["ex1"].clone();
    assert_eq!((&new["colorId"], new["attendees"].as_array().unwrap().iter().map(|one| one["responseStatus"].as_str()).collect::<Vec<_>>()), (&json!("7"), vec![Some("accepted"), Some("needsAction"), Some("needsAction")]));
    assert!(new["conferenceData"] == meet("new") && trial.work.book.splits.is_empty());
    assert_eq!(trial.back(), ["\u{201c}Longer sync\u{201d} is back as it was, and its guests were told"]);
    assert_eq!(trial.all(), without);
    assert_eq!(trial.mail(), ["Patch sync", "Delete ex1"]);
}

#[test]
fn a_change_that_breaks_off_loses_nothing() {
    let mut trial = Trial::new("breaks", 2, "RRULE:FREQ=WEEKLY;BYDAY=TU", &json!({}));
    let before = trial.all();
    trial.cloud.lock().unwrap().fails = Some("Post");
    trial.save(Wish { title: "New".into(), reach: Reach::Later, ..Wish::of(&trial.on(35)) });
    assert!(trial.told()[0].starts_with("unsaved Google said no") && trial.work.book.splits.is_empty());
    trial.work.do_it(Ask::Look);
    assert_eq!(trial.all(), before);
    // The Mac was turned off between both. The next start puts the later ones back.
    let split = agenda::book::Split { account: ME.into(), calendar: ME.into(), series: "sync".into(), until: "20200101T000000Z".into(), was: json!({ "recurrence": ["RRULE:FREQ=WEEKLY;BYDAY=TU"] }) };
    trial.cloud.lock().unwrap().fails = None;
    trial.cloud.lock().unwrap().all.get_mut("sync").unwrap()["recurrence"] = json!(["RRULE:FREQ=WEEKLY;BYDAY=TU;UNTIL=20200101T000000Z"]);
    trial.work.book.splits.insert("egone".into(), split);
    trial.work.book.save(&trial.work.dir).unwrap();
    trial.work.book = Book::open(&trial.work.dir);
    trial.cloud.lock().unwrap().is_away = true;
    trial.save(Wish { title: "New".into(), reach: Reach::All, ..Wish::of(&trial.on(35)) });
    assert!(trial.told()[0].contains("not finished yet") && trial.work.book.splits.len() == 1);
    trial.cloud.lock().unwrap().is_away = false;
    // The event on the card is an older one than what is put back, so the person looks at it once more.
    trial.save(Wish { title: "New".into(), reach: Reach::All, ..Wish::of(&trial.on(35)) });
    assert!(trial.told()[0].starts_with("unsaved Somebody") && trial.work.book.splits.is_empty());
    trial.save(Wish { title: "New".into(), reach: Reach::All, ..Wish::of(&trial.on(35)) });
    assert_eq!((trial.told(), trial.work.book.splits.len(), trial.all().len()), (vec!["All of them changed".to_string()], 0, before.len()));
}

#[test]
fn changes_words_and_guests_of_all() {
    let mut trial = Trial::new("words", 4, "RRULE:FREQ=WEEKLY;COUNT=9", &guests());
    // This one has another name and hour already, and only what the person changes now goes to the others.
    trial.save(Wish { title: "Sync at the site".into(), ..moved(&trial.on(35), 0, 30, Reach::One) });
    trial.told();
    let one = trial.on(35);
    trial.save(Wish { place: "Room 2".into(), guests: vec!["tom@post.example".into()], reach: Reach::All, ..Wish::of(&one) });
    assert_eq!(trial.told(), ["All of them changed, and their guests were told"]);
    let master = trial.cloud.lock().unwrap().all["sync"].clone();
    assert_eq!((&master["summary"], &master["location"], &master["recurrence"], &master["conferenceData"]), (&json!("Sync"), &json!("Room 2"), &json!(["RRULE:FREQ=WEEKLY;COUNT=9"]), &meet("old")));
    assert_eq!(master["attendees"].as_array().unwrap().iter().map(|one| one["email"].as_str().unwrap()).collect::<Vec<_>>(), [ME, "tom@post.example"]);
    assert_eq!(trial.back().len(), 1);
    assert_eq!(trial.cloud.lock().unwrap().all["sync"]["attendees"].as_array().unwrap().len(), 2);
    // Of nine, five are over. The new series has the other four.
    trial.save(Wish { title: "Rest".into(), reach: Reach::Later, ..Wish::of(&trial.on(42)) });
    trial.told();
    assert_eq!(trial.all().iter().filter(|one| one.1 == "Rest").count(), 3);
    assert_eq!(trial.all().len(), 9);
}

#[test]
fn deletes_and_brings_back() {
    let mut trial = Trial::new("deletes", 1, "RRULE:FREQ=WEEKLY;BYDAY=MO,WE,FR", &guests());
    let before = trial.all();
    for (reach, stays, words) in [(Reach::One, before.len() - 1, "This one was canceled, and the guests were told"), (Reach::Later, 15, "This one and all later ones were canceled, and the guests were told"), (Reach::All, 0, "All of them were canceled, and the guests were told")] {
        trial.remove(trial.on(35), reach);
        assert_eq!((trial.told(), trial.all().len()), (vec![words.to_string()], stays));
        trial.work.do_it(Ask::Look);
        assert_eq!(trial.all().len(), stays, "Google says the same");
        assert_eq!(trial.back(), ["\u{201c}Sync\u{201d} is back as it was, and its guests were told"]);
        assert_eq!(trial.all(), before);
    }
    // Somebody was faster.
    trial.remove(trial.on(35), Reach::Later);
    trial.cloud.lock().unwrap().all.get_mut("sync").unwrap()["summary"] = "Other".into();
    trial.cloud.lock().unwrap().all.get_mut("sync").unwrap()["recurrence"] = json!(["RRULE:FREQ=DAILY;COUNT=2"]);
    trial.told();
    assert!(trial.back()[0].contains("somebody has changed it"));
    // Another hour for all is fine, and another day is none for a series with three of them.
    let mut trial = Trial::new("days", 1, "RRULE:FREQ=WEEKLY;BYDAY=MO,WE,FR", &json!({}));
    trial.save(moved(&trial.on(35), 1, 0, Reach::All));
    assert!(trial.told()[0].contains("repeats on several days") && trial.mail().is_empty());
    trial.save(moved(&trial.on(35), 0, 60, Reach::All));
    assert!(trial.told() == ["All of them changed"] && trial.all().iter().all(|one| one.0.ends_with("T11:00")));
}

#[test]
fn changes_how_often() {
    let mut trial = Trial::new("often", 2, "RRULE:FREQ=WEEKLY;BYDAY=TU", &json!({}));
    let before = trial.all();
    trial.save(Wish { again: Some(Repeat::Fortnightly), reach: Reach::Later, ..Wish::of(&trial.on(35)) });
    assert_eq!(trial.told(), ["This one and all later ones changed"]);
    let at = |days: i64| (text(trial.first + days * DAY)[..16].to_string(), "Sync".to_string());
    assert_eq!((&trial.all()[..5], &trial.all()[5..7]), (&before[..5], &[at(35), at(49)][..]));
    trial.back();
    trial.save(Wish { again: Some(Repeat::Never), reach: Reach::Later, ..Wish::of(&trial.on(35)) });
    assert_eq!((trial.told().len(), trial.all().len()), (1, 6));
    trial.back();
    assert_eq!(trial.all(), before);
    // From the first one on it is the same series.
    trial.save(Wish { again: Some(Repeat::Never), reach: Reach::All, ..Wish::of(&trial.on(0)) });
    assert_eq!((trial.told().len(), trial.all().len(), trial.cloud.lock().unwrap().all["sync"]["recurrence"].is_null()), (1, 1, true));
    trial.back();
    assert_eq!(trial.all(), before);
}

#[test]
fn keeps_the_clock_of_a_series_from_elsewhere() {
    let more = |first: i64| json!({ "start": { "dateTime": text(first), "timeZone": FAR }, "end": { "dateTime": text(first + 3600), "timeZone": FAR } });
    let today = civil(&clock::written(when::now())[..10]);
    let first = (today / DAY - 21 + (3 - (today / DAY + 4)).rem_euclid(7)) * DAY + 15 * 3600;
    let mut trial = Trial::new("far", 3, "RRULE:FREQ=WEEKLY;BYDAY=WE;UNTIL=20991231T135959Z", &more(first));
    let one = trial.work.book.events.iter().find(|one| i64::from(one.start) > today).unwrap().clone();
    trial.save(moved(&one, 1, 0, Reach::All));
    assert_eq!(trial.told(), ["All of them changed"]);
    let master = trial.cloud.lock().unwrap().all["sync"].clone();
    assert_eq!((&master["start"], &master["recurrence"]), (&json!({ "dateTime": text(first + DAY), "timeZone": FAR }), &json!(["RRULE:FREQ=WEEKLY;BYDAY=TH;UNTIL=21000101T135959Z"])));
}

#[test]
fn whole_days_and_hours() {
    let day = |days: i64| text((civil(&clock::written(when::now())[..10]) / DAY - 28 + days) * DAY)[..10].to_string();
    let mut trial = Trial::new("whole", 0, "RRULE:FREQ=DAILY;INTERVAL=7;UNTIL=20991231", &json!({ "start": { "date": day(0) }, "end": { "date": day(1) } }));
    let before = trial.all();
    let one = trial.work.book.events.iter().find(|one| clock::written(one.start).starts_with(&day(28))).unwrap().clone();
    let at = |text: String| clock::read(&text).unwrap();
    // The whole day becomes an hour, one day later.
    trial.save(Wish { start: at(format!("{}T09:00", day(29))), end: at(format!("{}T10:00", day(29))), whole_day: false, reach: Reach::Later, ..Wish::of(&one) });
    assert_eq!(trial.told(), ["This one and all later ones changed"]);
    let all = trial.all();
    assert_eq!((all.len(), &all[..4], &all[4].0, &all[5].0), (before.len(), &before[..4], &format!("{}T09:00", day(29)), &format!("{}T09:00", day(36))));
    trial.back();
    assert_eq!(trial.all(), before);
    let one = trial.work.book.events.iter().find(|one| clock::written(one.start).starts_with(&day(28))).unwrap().clone();
    trial.save(Wish { start: at(format!("{}T09:00", day(28))), end: at(format!("{}T10:00", day(28))), whole_day: false, reach: Reach::All, ..Wish::of(&one) });
    assert!(trial.told() == ["All of them changed"] && trial.all().iter().all(|one| one.0.ends_with("T09:00")));
    trial.back();
    assert_eq!(trial.all(), before);
}
