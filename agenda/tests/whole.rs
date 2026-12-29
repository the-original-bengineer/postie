//! The calendar from the sign-in to the last change, with a Google that is made up here: the real requests, and answers as Google writes them.
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};

use agenda::book::Book;
use agenda::line::{Line, SCOPES, Trouble};
use agenda::series::Reach;
use agenda::staff::{self, Staff, Why};
use agenda::work::{Ask, Tell, Work};
use agenda::{Answer, Event, Repeat, Wish, clock};
use engine::google::Google;
use engine::sync::{Method, Reply};
use engine::when;
use engine::worker::Request;
use serde_json::{Value, json};

#[derive(Default)]
struct Cloud {
    /// By calendar.
    events: BTreeMap<String, Vec<Value>>,
    count: u32,
    /// What was asked: the way, the path and the body.
    asked: Vec<(String, String, Value)>,
    is_away: bool,
    lose_create_reply: bool,
    omit_busy: bool,
    busy_calls: Vec<(String, String)>,
    is_off: bool,
    refuses: bool,
    expired: bool,
    /// What the person has allowed besides the calendars, and what is turned on for it.
    shows_staff: bool,
    has_people: bool,
}

const ME: &str = "ben@northlane.example";
const LAURA: &str = "laura@northlane.example";

/// Google says each time with its own zone.
fn zoned(event: &mut Value) {
    for side in ["start", "end"] {
        if let Some(time) = event[side]["dateTime"].as_str().filter(|time| time.len() == 19).map(String::from) {
            let far = when::offset(clock::read(&time).unwrap());
            event[side]["dateTime"] = format!("{time}{}{:02}:{:02}", if far < 0 { '-' } else { '+' }, far.abs() / 3600, far.abs() / 60 % 60).into();
        }
    }
}

impl Cloud {
    fn error(code: u16, reason: &str) -> Reply {
        Reply::Answer(code, json!({ "error": { "code": code, "message": format!("No: {reason}"), "errors": [{ "reason": reason }] } }).to_string().into_bytes())
    }

    fn answer(&mut self, request: &Request) -> Reply {
        if self.is_away {
            return Reply::Unsent;
        }
        let ok = |value: Value| Reply::Answer(200, value.to_string().into_bytes());
        let body = request.body.clone().unwrap_or_default();
        if request.url.ends_with("/token") {
            let form = String::from_utf8(body).unwrap();
            if self.refuses {
                return Reply::Answer(400, br#"{"error":"invalid_grant"}"#.to_vec());
            }
            let token = if form.contains("refresh_token=second") { "second-token" } else { "hour" };
            return ok(json!({ "access_token": token, "expires_in": 3600, "refresh_token": if form.contains("authorization_code") { "stays" } else { "" }, "scope": format!("{} {}", SCOPES.join(" "), if self.shows_staff { staff::SCOPE } else { "" }) }));
        }
        if let Some(query) = request.url.strip_prefix("https://cloud.example/people/v1/people:listDirectoryPeople?") {
            assert!(request.token == "hour" && request.method == Method::Get && body.is_empty() && query.contains("DOMAIN_PROFILE"));
            // This one says no in another way than the calendar.
            let no = |reason: &str| Reply::Answer(403, json!({ "error": { "code": 403, "message": "No.", "status": "PERMISSION_DENIED", "details": [{ "@type": "type.googleapis.com/google.rpc.ErrorInfo", "reason": reason }] } }).to_string().into_bytes());
            return match (self.shows_staff, self.has_people, query.contains("&pageToken=two%2B")) {
                (false, ..) => no("ACCESS_TOKEN_SCOPE_INSUFFICIENT"),
                (_, false, _) => no("SERVICE_DISABLED"),
                (.., false) => ok(json!({ "people": [{ "names": [{ "displayName": "Laura Stone" }], "emailAddresses": [{ "value": LAURA }], "organizations": [{ "title": "Designer" }] }], "nextPageToken": "two+" })),
                (.., true) => ok(json!({ "people": [{ "names": [{ "displayName": "Ben" }], "emailAddresses": [{ "value": ME }] }, { "names": [{ "displayName": "Room" }] }] })),
            };
        }
        let path = request.url.strip_prefix("https://cloud.example/calendar/v3").expect("nothing goes anywhere else");
        let body: Value = serde_json::from_slice(&body).unwrap_or_default();
        self.asked.push((format!("{:?}", request.method), path.into(), body.clone()));
        if std::mem::take(&mut self.expired) || !matches!(request.token.as_str(), "hour" | "second-token") {
            return Self::error(401, "authError");
        }
        if self.is_off {
            return Self::error(403, "accessNotConfigured");
        }
        if path.starts_with("/users/me/calendarList") {
            return ok(json!({ "items": [
                { "id": "holidays#x", "summary": "Holidays", "accessRole": "reader", "backgroundColor": "#0b8043", "selected": true },
                { "id": ME, "summary": ME, "summaryOverride": "Ben", "accessRole": "owner", "backgroundColor": "#3f7cf4", "primary": true, "selected": true },
                { "id": "team", "summary": "Team", "accessRole": "writer", "backgroundColor": "#8e24aa" },
            ] }));
        }
        if path == "/freeBusy" {
            let id = body["items"][0]["id"].as_str().unwrap().to_string();
            self.busy_calls.push((id.clone(), request.token.clone()));
            if self.omit_busy && id == LAURA { return ok(json!({ "calendars": {} })); }
            let calendars: serde_json::Map<String, Value> = body["items"].as_array().unwrap().iter().map(|one| {
                let id = one["id"].as_str().unwrap();
                if id == ME { return (id.into(), json!({"busy": []})); }
                (id.to_string(), if id == LAURA { json!({ "busy": [{ "start": body["timeMin"], "end": body["timeMax"] }] }) } else { json!({ "errors": [{ "reason": "notFound" }], "busy": [] }) })
            }).collect();
            return ok(json!({ "calendars": calendars }));
        }
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let mut parts = path.strip_prefix("/calendars/").unwrap().split('/');
        let calendar = parts.next().unwrap().replace("%40", "@").replace("%23", "#");
        assert_eq!(parts.next(), Some("events"));
        let id = parts.next().map(String::from);
        let Some(events) = self.events.get_mut(&calendar) else { return Self::error(404, "notFound") };
        self.count += 1;
        let etag = format!("\"{}\"", self.count);
        match (request.method, id) {
            (Method::Get, None) => {
                let uid = query.strip_prefix("iCalUID=");
                ok(json!({ "items": events.iter().filter(|one| uid.is_none_or(|uid| one["iCalUID"] == uid)).collect::<Vec<_>>() }))
            }
            (Method::Post, None) => {
                assert!(query.contains("sendUpdates=all") && query.contains("conferenceDataVersion=1"));
                let mut new = body;
                assert!(new["id"].is_string());
                if events.iter().any(|one| one["id"] == new["id"]) { return Self::error(409, "duplicate"); }
                (new["iCalUID"], new["etag"]) = (format!("u{etag}").replace('"', "").into(), etag.into());
                new["organizer"] = json!({ "email": calendar, "self": true });
                zoned(&mut new);
                for one in new["attendees"].as_array_mut().into_iter().flatten() {
                    if one["email"] == ME { one["self"] = true.into() }
                }
                if new["conferenceData"]["createRequest"].is_object() {
                    new["conferenceData"] = json!({ "entryPoints": [{ "entryPointType": "video", "uri": "https://meet.google.com/new" }] });
                }
                events.push(new.clone());
                if std::mem::take(&mut self.lose_create_reply) { return Reply::Lost; }
                ok(new)
            }
            (method, Some(id)) => {
                let Some(at) = events.iter().position(|one| one["id"] == *id) else { return Self::error(410, "deleted") };
                if request.more.iter().any(|(name, value)| *name == "If-Match" && events[at]["etag"] != **value) {
                    return Self::error(412, "conditionNotMet");
                }
                match method {
                    Method::Get => ok(events[at].clone()),
                    Method::Delete => {
                        events.remove(at);
                        events.retain(|one| one["recurringEventId"] != *id);
                        Reply::Answer(204, vec![])
                    }
                    _ => {
                        for (name, value) in body.as_object().unwrap() {
                            events[at][name] = value.clone();
                        }
                        events[at]["etag"] = etag.into();
                        zoned(&mut events[at]);
                        ok(events[at].clone())
                    }
                }
            }
            _ => panic!("nobody asks this"),
        }
    }
}

fn at(text: &str) -> u32 {
    clock::read(text).unwrap()
}

struct Trial {
    cloud: Arc<Mutex<Cloud>>,
    told: Arc<Mutex<Vec<String>>>,
    work: Work<Box<dyn Fn(Tell)>>,
}

impl Trial {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("agenda-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("google.json"), r#"{"installed":{"client_id":"ours","client_secret":"s","auth_uri":"https://login.example/a","token_uri":"https://cloud.example/token","api_uri":"https://cloud.example"}}"#).unwrap();
        let google = Google::read(&dir.join("google.json")).unwrap();
        let (cloud, told) = (Arc::new(Mutex::new(Cloud::default())), Arc::new(Mutex::new(vec![])));
        let (sky, words) = (cloud.clone(), told.clone());
        let line = Line::new(google, "Australia/Melbourne".into(), BTreeMap::new(), move |request, done| done(sky.lock().unwrap().answer(&request)));
        let tell: Box<dyn Fn(Tell)> = Box::new(move |tell| words.lock().unwrap().push(match tell {
            Tell::Book(_) | Tell::Busy(_) | Tell::Staff(_, None) => return,
            Tell::Staff(staff, Some(account)) => format!("staff {account} {}", staff.of(&account).map_or(0, |list| list.mates.len())),
            Tell::Done(words) | Tell::Saved { words, .. } | Tell::Turned { words, .. } => words,
            Tell::Held(offer, events) => format!("held {offer}: {}", events.iter().map(|event| event.as_ref().map_or("-", |event| &event.title)).collect::<Vec<_>>().join(", ")),
            Tell::Key(account, key) => format!("key {account} {key}"),
            Tell::Trouble(why, waited) => format!("trouble {waited} {why}"),
            Tell::Unsaved { wish, why, .. } => format!("unsaved {} at {} {why}", wish.title, wish.start),
        }));
        Self { cloud, told, work: Work { line, book: Book::open(&dir), staff: Staff::open(&dir), dir, tell, own: Default::default() } }
    }

    fn connect(&mut self) {
        self.enter(false);
    }

    fn enter(&mut self, everyone: bool) {
        let door = self.work.line.google.door_to(ME, &SCOPES, &[7; 48], |_| [0; 32]).unwrap();
        assert!(door.page.contains("calendar.events%20https") && door.page.contains("login_hint=ben%40northlane.example") && !door.page.contains("gmail"), "{}", door.page);
        let of = |name: &str| door.page.split('&').find_map(|part| part.strip_prefix(name)).unwrap().to_string();
        let (place, state) = (of("redirect_uri=http%3A%2F%2F").replace("%3A", ":"), of("state="));
        let browser = std::thread::spawn(move || {
            let mut browser = TcpStream::connect(place).unwrap();
            write!(browser, "GET /?state={state}&code=c HTTP/1.1\r\n\r\n").unwrap();
            browser.read_to_string(&mut String::new()).unwrap();
        });
        let code = door.wait().unwrap().unwrap();
        browser.join().unwrap();
        self.work.do_it(Ask::Enter { code, everyone });
    }

    fn told(&self) -> Vec<String> {
        std::mem::take(&mut self.told.lock().unwrap())
    }

    fn asked(&self) -> Vec<(String, String, Value)> {
        std::mem::take(&mut self.cloud.lock().unwrap().asked)
    }

    fn event(&self, title: &str) -> Event {
        self.work.book.events.iter().find(|one| one.title == title).unwrap_or_else(|| panic!("{title} is not there")).clone()
    }
}

impl Drop for Trial {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.work.dir);
    }
}

fn given(id: &str, title: &str, from: u32, more: Value) -> Value {
    let time = |at: u32| json!({ "dateTime": format!("{}:00Z", &clock::written(at.wrapping_sub(when::offset(at) as u32))) });
    let mut all = json!({ "id": id, "iCalUID": format!("uid-{id}"), "etag": "\"0\"", "summary": title, "start": time(from), "end": time(from + 3600), "organizer": { "self": true, "email": ME } });
    more.as_object().unwrap().iter().for_each(|(name, value)| all[name] = value.clone());
    all
}

#[test]
fn connects_and_shows_the_week() {
    let mut trial = Trial::new("connects");
    let today = when::midnight(when::now(), 0);
    {
        let mut cloud = trial.cloud.lock().unwrap();
        cloud.events.insert(ME.into(), vec![given("a", "Plan", today + 9 * 3600, json!({})), given("b", "Off", today, json!({ "status": "cancelled" }))]);
        cloud.events.insert("holidays#x".into(), vec![]);
        cloud.events.insert("team".into(), vec![]);
    }
    trial.connect();
    assert_eq!(trial.told(), [format!("key {ME} stays"), format!("The calendar of {ME} is connected")]);
    let book = &trial.work.book;
    assert_eq!(book.calendars.iter().map(|one| (&*one.name, one.shown, one.may_write)).collect::<Vec<_>>(), [("Ben", true, true), ("Team", false, true), ("Holidays", true, false)]);
    assert_eq!(book.seen(today, today + 86_400).iter().map(|(one, calendar)| (&*one.title, calendar.color)).collect::<Vec<_>>(), [("Plan", 0x3f7cf4)]);
    assert_eq!(book.busy(today, today + 86_400), Some(vec![(today + 9 * 3600, today + 10 * 3600)]));
    // The one that nobody looks at was not asked for.
    assert!(trial.asked().iter().all(|one| !one.1.contains("/calendars/team/")));

    // A colleague who shows only when they are busy, and somebody who shows nothing.
    trial.work.do_it(Ask::Add { account: ME.into(), address: " Laura@Northlane.example ".into(), name: "Laura".into() });
    assert!(trial.told().is_empty() && trial.work.book.events.iter().any(|one| one.calendar == LAURA && one.is_veiled && one.title == "Busy"));
    trial.work.do_it(Ask::Add { account: ME.into(), address: "nobody@else.example".into(), name: String::new() });
    let guests = |book: &Book| book.calendars.iter().filter(|one| one.is_guest).map(|one| (one.name.clone(), one.color, one.trouble.is_empty())).collect::<Vec<_>>();
    let both = guests(&trial.work.book);
    assert!(trial.told().is_empty() && both[0].0 == "Laura" && both[0].2 && both[1].0 == "nobody@else.example" && !both[1].2 && both[0].1 != both[1].1);
    // Who shares nothing still says so, and everybody has their colour, when somebody goes and comes.
    trial.work.do_it(Ask::Drop { account: ME.into(), address: LAURA.into() });
    assert_eq!(guests(&trial.work.book), both[1..]);
    trial.work.do_it(Ask::Add { account: ME.into(), address: LAURA.into(), name: String::new() });
    assert_eq!(guests(&trial.work.book), [both[1].clone(), (LAURA.into(), both[0].1, true)]);
    trial.work.do_it(Ask::Drop { account: ME.into(), address: "nobody@else.example".into() });
    assert_eq!(trial.work.book.calendars.len(), 4);
    let (tell, told) = channel();
    trial.work.do_it(Ask::Busy { account: ME.into(), ids: vec![LAURA.into(), "nobody@else.example".into()], from: today, till: today + 60, tell });
    assert_eq!(told.recv().unwrap(), [(LAURA.to_string(), Some(vec![(today, today + 60)])), ("nobody@else.example".into(), None)]);

    // Stale events stay visible across restarts but can no longer establish free time.
    trial.cloud.lock().unwrap().is_away = true;
    let before = trial.work.book.clone();
    trial.work.do_it(Ask::Look);
    for after in [&trial.work.book, &Book::open(&trial.work.dir)] {
        assert_eq!(after.events, before.events);
        assert_eq!(after.calendars, before.calendars);
        assert_eq!(after.busy(today, today + 60), None);
        assert!(after.incomplete.contains(ME));
    }
    // And away with it all.
    trial.work.do_it(Ask::Forget(ME.into()));
    assert!(trial.told().contains(&format!("key {ME} ")) && Book::open(&trial.work.dir).calendars.is_empty());
}

#[test]
fn invites_changes_and_cancels() {
    let mut trial = Trial::new("invites");
    trial.cloud.lock().unwrap().events.extend([(ME.to_string(), vec![]), ("holidays#x".into(), vec![])]);
    trial.connect();
    trial.told();
    let day = clock::written(when::now() + 3 * 86_400)[..10].to_string();
    let wish = Wish {
        account: ME.into(), calendar: ME.into(), title: "Sizes".into(), start: at(&format!("{day}T14:00")), end: at(&format!("{day}T14:30")), guests: vec![format!("Laura <{LAURA}>"), "tom@post.example".into()],
        meets: true, ..Wish::default()
    };
    trial.asked();
    trial.work.do_it(Ask::Save { wish: Box::new(wish.clone()), random: "r1".into() });
    assert_eq!(trial.told(), ["Invites sent to 2 people"]);
    let made = trial.event("Sizes");
    assert_eq!((made.start, made.end, &*made.call, made.others().count(), made.may_change, made.said), (wish.start, wish.end, "https://meet.google.com/new", 2, true, Answer::Yes));

    // One change by the person, and one that somebody else was faster with.
    let changed = Wish { title: "Final sizes".into(), start: wish.start + 1800, end: wish.end + 1800, ..Wish::of(&made) };
    trial.asked();
    trial.work.do_it(Ask::Save { wish: Box::new(changed), random: "r2".into() });
    assert_eq!(trial.told(), ["Event changed, and its guests were told"]);
    let (way, path, body) = trial.asked().remove(0);
    assert!(way == "Patch" && path.contains("sendUpdates=all") && body["attendees"].is_null() && body["conferenceData"].is_null(), "{body}");
    assert_eq!(trial.event("Final sizes").start, wish.start + 1800);
    // The person was quicker than Google, so this one was made on what stood there before. It is meant for what their own change has made of it.
    trial.work.do_it(Ask::Save { wish: Box::new(Wish { place: "Studio".into(), ..Wish::of(&made) }), random: "r3".into() });
    assert_eq!(trial.told(), ["Event changed, and its guests were told"]);
    let now = trial.event("Final sizes");
    assert_eq!((now.start, &*now.place), (wish.start + 1800, "Studio"));
    for events in trial.cloud.lock().unwrap().events.values_mut() {
        events.iter_mut().filter(|one| one["summary"] == "Final sizes").for_each(|one| one["etag"] = "\"somebody\"".into());
    }
    trial.work.do_it(Ask::Save { wish: Box::new(Wish { title: "Late".into(), ..Wish::of(&now) }), random: "r4".into() });
    // What the person changed stays, and what somebody else did stays as well.
    assert!(trial.told()[0].starts_with(&format!("unsaved Late at {} Somebody has changed this event", at(&format!("{day}T14:30")))));

    // A refresh has shown somebody else's version. An older local receipt no longer authorises a rebase.
    trial.work.do_it(Ask::Save { wish: Box::new(Wish { title: "Earlier".into(), ..Wish::of(&made) }), random: "r5".into() });
    assert!(trial.told()[0].starts_with("unsaved Earlier"));
    assert_eq!(trial.event("Final sizes").etag, "\"somebody\"");

    trial.work.do_it(Ask::Remove { event: Box::new(trial.event("Final sizes")), reach: Reach::One, operation: "x".into() });
    assert_eq!(trial.told(), ["Event canceled, and its guests were told"]);
    assert!(trial.work.book.events.is_empty() && trial.asked().iter().any(|one| one.0 == "Delete" && one.1.ends_with("?sendUpdates=all")));

    trial.work.do_it(Ask::Save { wish: Box::new(Wish { title: "Gym".into(), guests: vec![], meets: false, repeats: Repeat::Workdays, ..wish }), random: "r".into() });
    assert_eq!(trial.told(), ["Added to your calendar"]);
    assert!(trial.asked().iter().any(|one| one.2["recurrence"] == json!(["RRULE:FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR"])));
}

#[test]
fn a_lost_hold_receipt_is_recovered_before_releasing_the_offer() {
    let mut trial = Trial::new("lost-hold");
    trial.work.line.keys.insert(ME.into(), "test-only".into());
    trial.cloud.lock().unwrap().events.extend([(ME.to_string(), vec![]), ("holidays#x".into(), vec![])]);
    trial.work.do_it(Ask::Look);
    trial.work.do_it(Ask::AllowHolds { account: ME.into(), calendar: ME.into(), on: true });
    trial.told();
    let time = when::midnight(when::now(), -2) + 36_000;
    let wish = |start| Wish { account: ME.into(), calendar: ME.into(), title: agenda::HOLD_TITLE.into(), start, end: start + 3600, ..Wish::default() };
    trial.cloud.lock().unwrap().lose_create_reply = true;
    trial.work.do_it(Ask::Hold { offer: 7, wishes: vec![Some((wish(time), "a".into())), Some((wish(time + 7200), "b".into()))] });
    assert_eq!(trial.told(), ["held 7: Time held, Time held"]);
    assert_eq!(trial.asked().iter().filter(|one| one.0 == "Post").count(), 2);
    assert_eq!(trial.cloud.lock().unwrap().events[ME].len(), 2);
    trial.work.do_it(Ask::Free { events: trial.work.book.events.clone(), words: None });
    assert!(trial.cloud.lock().unwrap().events[ME].is_empty());
}

#[test]
fn holds_several_times_and_frees_them() {
    let mut trial = Trial::new("holds");
    trial.cloud.lock().unwrap().events.extend([(ME.to_string(), vec![]), ("holidays#x".into(), vec![])]);
    trial.connect();
    trial.told();
    let start = when::midnight(when::now(), -2) + 36_000;
    trial.work.do_it(Ask::AllowHolds { account: ME.into(), calendar: ME.into(), on: true });
    let wish = |n: u32| Wish { account: ME.into(), calendar: ME.into(), title: agenda::HOLD_TITLE.into(), start: start + n * 7_200, end: start + n * 7_200 + 3_600, ..Wish::default() };
    trial.work.do_it(Ask::Hold { offer: 7, wishes: vec![Some((wish(0), "a".into())), None, Some((wish(2), "c".into()))] });
    assert_eq!(trial.told(), ["held 7: Time held, -, Time held"], "one word for all of them");
    // Nobody but the person hears of these.
    assert!(trial.asked().iter().filter(|one| one.0 == "Post").all(|one| one.2["attendees"].is_null() && one.2["conferenceData"].is_null()));
    let (one, two) = (trial.work.book.events[0].clone(), trial.work.book.events[1].clone());
    trial.work.do_it(Ask::Free { events: vec![one], words: None });
    assert!(trial.told().is_empty() && trial.work.book.events.len() == 1);
    trial.work.do_it(Ask::Free { events: vec![two], words: Some("The times are free again".into()) });
    assert_eq!((trial.told(), trial.work.book.events.len()), (vec!["The times are free again".to_string()], 0));
    trial.cloud.lock().unwrap().is_away = true;
    trial.work.do_it(Ask::Hold { offer: 8, wishes: vec![Some((wish(0), "d".into()))] });
    assert_eq!(trial.told(), ["held 8: -"]);
}

#[test]
fn answers_an_invitation() {
    let mut trial = Trial::new("answers");
    let from = when::midnight(when::now(), 0) + 2 * 86_400 + 10 * 3600;
    let guests = json!([{ "email": LAURA, "organizer": true, "responseStatus": "accepted" }, { "email": ME, "self": true, "responseStatus": "needsAction", "comment": "kept" }]);
    let more = json!({ "organizer": { "email": LAURA, "displayName": "Laura" }, "attendees": guests, "recurringEventId": "series" });
    trial.cloud.lock().unwrap().events.extend([(ME.to_string(), vec![given("one", "Weekly", from, more.clone()), given("series", "Series", from + 7 * 86_400, more)]), ("holidays#x".into(), vec![])]);
    trial.connect();
    trial.told();
    let event = trial.event("Weekly");
    assert!(event.said == Answer::Open && !event.may_change && event.host == "Laura");
    trial.asked();
    trial.work.do_it(Ask::Answer { event: Box::new(event.clone()), said: Answer::Yes, all: false });
    assert_eq!((trial.told(), trial.event("Weekly").said), (vec!["Accepted".to_string()], Answer::Yes));
    let patch = trial.asked().into_iter().find(|one| one.0 == "Patch").unwrap();
    assert!(patch.1.contains("/events/one?sendUpdates=all") && patch.2["attendees"][1]["comment"] == "kept" && patch.2["attendees"][0]["responseStatus"] == "accepted");
    trial.work.do_it(Ask::Answer { event: Box::new(event), said: Answer::No, all: true });
    assert!(trial.asked().iter().any(|one| one.0 == "Patch" && one.1.contains("/events/series?")) && trial.event("Series").said == Answer::No);
    trial.told();
    // The mail was answered, so Google is told without a second letter to the host.
    trial.work.do_it(Ask::Mailed { account: ME.into(), uid: "uid-one".into(), said: Answer::Maybe });
    assert!(trial.told().is_empty() && trial.asked().iter().any(|one| one.0 == "Patch" && one.1.ends_with("sendUpdates=none")));
    assert_eq!(trial.event("Series").said, Answer::Maybe);
}

#[test]
fn shows_who_works_there() {
    let mut trial = Trial::new("staff");
    trial.cloud.lock().unwrap().events.extend([(ME.to_string(), vec![]), ("holidays#x".into(), vec![])]);
    trial.connect();
    trial.work.do_it(Ask::Add { account: ME.into(), address: LAURA.into(), name: String::new() });
    trial.told();
    // Nobody asks for the directory by themselves.
    trial.work.do_it(Ask::Look);
    assert!(trial.told().is_empty() && trial.work.staff.lists.is_empty());
    // The person has left the box empty, or the project lacks the People API. The calendars go on in any case.
    trial.enter(true);
    assert_eq!(trial.told(), [format!("key {ME} stays"), format!("staff {ME} 0")]);
    assert_eq!(trial.work.staff.of(ME).unwrap().why, Why::Closed);
    trial.cloud.lock().unwrap().shows_staff = true;
    trial.enter(true);
    assert_eq!((trial.told().len(), &trial.work.staff.of(ME).unwrap().why, trial.work.book.locked.len()), (2, &Why::Off, 0));
    trial.cloud.lock().unwrap().has_people = true;
    trial.work.do_it(Ask::Everyone { account: ME.into(), waited: true });
    assert_eq!(trial.told(), [format!("staff {ME} 2")]);
    // Laura has her name in the calendar now too, and all of it is there after a restart.
    assert!(trial.work.book.calendars.iter().any(|one| one.is_guest && one.name == "Laura Stone"));
    assert_eq!(Staff::open(&trial.work.dir), trial.work.staff);
    trial.cloud.lock().unwrap().is_away = true;
    trial.work.do_it(Ask::Everyone { account: ME.into(), waited: true });
    assert!(trial.told()[0].starts_with("trouble true") && trial.work.staff.is_whole(ME));
    trial.work.do_it(Ask::Forget(ME.into()));
    assert!(Staff::open(&trial.work.dir).lists.is_empty());
}

#[test]
fn says_what_is_missing() {
    let mut trial = Trial::new("missing");
    trial.cloud.lock().unwrap().is_off = true;
    trial.connect();
    assert!(trial.told()[0].contains("true The Google Calendar API is not turned on"));
    {
        let mut cloud = trial.cloud.lock().unwrap();
        cloud.is_off = false;
        cloud.events.extend([(ME.to_string(), vec![]), ("holidays#x".into(), vec![])]);
    }
    trial.connect();
    // A key that has ended in the meantime is made anew without a word.
    trial.told();
    trial.cloud.lock().unwrap().expired = true;
    trial.work.do_it(Ask::Look);
    assert!(trial.told().is_empty() && trial.work.book.locked.is_empty());
    // The person has taken the access away at Google. That is said when they wait for something, and otherwise once.
    trial.cloud.lock().unwrap().refuses = true;
    trial.cloud.lock().unwrap().expired = true;
    trial.work.do_it(Ask::Look);
    assert!(trial.told().iter().all(|one| one.contains("connect the calendar of ben@northlane.example again")) && trial.work.book.locked.contains(ME));
    assert_eq!(trial.work.line.calendars(ME), Err(Trouble::SignIn(ME.into())));
    trial.cloud.lock().unwrap().refuses = false;
    trial.connect();
    assert!(trial.work.book.locked.is_empty());
}

fn own_calendar(address: &str) -> agenda::Calendar {
    agenda::Calendar { account: address.into(), id: address.into(), is_main: true, may_write: true, shown: true, ..Default::default() }
}

#[test]
fn review_failed_range_load_does_not_prove_free_time() {
    let mut trial = Trial::new("unavailable");
    trial.work.line.keys.insert(ME.into(), "test-only".into());
    trial.work.book.calendars.push(own_calendar(ME));
    let (start, end) = (1_800_000_000, 1_800_003_600);
    trial.cloud.lock().unwrap().is_away = true;
    trial.work.do_it(Ask::See(start, end));
    assert_eq!(trial.work.book.busy(start, end), None);
    trial.work.book = Book::open(&trial.work.dir);
    assert_eq!(trial.work.book.busy(start, end), None);
    trial.cloud.lock().unwrap().is_away = false;
    trial.cloud.lock().unwrap().events.insert(ME.into(), vec![]);
    trial.work.do_it(Ask::See(start, end));
    assert_eq!(Book::open(&trial.work.dir).busy(start, end), Some(vec![]));
}

#[test]
fn every_account_needs_its_own_complete_answer() {
    let mut trial = Trial::new("two-calendars");
    let (from, till) = (1_800_000_000, 1_800_003_600);
    for (address, key) in [(ME, "first"), (LAURA, "second")] {
        trial.work.line.keys.insert(address.into(), key.into());
        trial.work.book.calendars.push(own_calendar(address));
    }
    trial.cloud.lock().unwrap().events.insert(ME.into(), vec![]);
    trial.work.do_it(Ask::See(from, till));
    assert_eq!(trial.work.book.busy(from, till), None);
    assert_eq!(Book::open(&trial.work.dir).busy(from, till), None);
    let mut query = |guests| {
        let (tell, told) = channel();
        trial.work.do_it(Ask::Availability { guests, from, till, tell });
        told.recv().unwrap()
    };
    trial.cloud.lock().unwrap().omit_busy = true;
    assert!(query(vec![]).is_none());
    assert_eq!(trial.cloud.lock().unwrap().busy_calls, [(ME.into(), "hour".into()), (LAURA.into(), "second-token".into())]);
    trial.cloud.lock().unwrap().omit_busy = false;
    let answer = query(vec!["missing@example.org".into()]).unwrap();
    assert_eq!(answer.busy, [(from, till)]);
    assert_eq!(answer.unknown_guests, ["missing@example.org"]);
    trial.cloud.lock().unwrap().events.insert(LAURA.into(), vec![]);
    trial.work.do_it(Ask::See(from, till));
    assert_eq!(trial.work.book.busy(from, till), Some(vec![]));
}

#[test]
fn review_reopened_create_can_reconcile_by_event_id() {
    let mut trial = Trial::new("lost-create");
    trial.work.line.keys.insert(ME.into(), "test-only".into());
    trial.cloud.lock().unwrap().events.insert(ME.into(), vec![]);
    trial.cloud.lock().unwrap().lose_create_reply = true;
    let wish = Wish { account: ME.into(), calendar: ME.into(), title: "Focus".into(), start: 1_800_000_000, end: 1_800_003_600,
        meets: true, guests: vec![LAURA.into()], ..Wish::default() };
    let save = |wish, operation: &str| Ask::Save { wish: Box::new(wish), random: operation.into() };
    trial.work.do_it(save(wish.clone(), "0bcd123456789"));
    assert!(trial.told()[0].starts_with("unsaved"));
    let post = trial.asked().remove(0).2;
    assert!(post["id"].is_string());
    assert_ne!(post["id"], post["conferenceData"]["createRequest"]["requestId"]);
    trial.work.book = Book::open(&trial.work.dir);
    let pending = trial.work.book.pending_creates.values().next().unwrap().clone();
    assert_eq!(pending.create_id, post["id"]);
    trial.work.do_it(save(pending, "0abc987654321"));
    let calls = trial.asked();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "Get");
    assert!(calls[0].1.ends_with(&trial.event("Focus").id));
    assert!(Book::open(&trial.work.dir).pending_creates.is_empty());
    trial.work.do_it(save(wish, "0def987654321"));
    assert_eq!(trial.work.book.events.len(), 2, "a genuinely new event has a new ID");
}

#[test]
fn undo_is_conditional_even_when_an_edit_has_not_synced() {
    let mut trial = Trial::new("undo-etag");
    trial.work.line.keys.insert(ME.into(), "test-only".into());
    trial.cloud.lock().unwrap().events.insert(ME.into(), vec![]);
    let wish = Wish { account: ME.into(), calendar: ME.into(), title: "Focus".into(), start: 1_800_000_000, end: 1_800_003_600, ..Wish::default() };
    trial.work.do_it(Ask::Save { wish: Box::new(wish), random: "0bcd123456789".into() });
    let saved = trial.event("Focus");
    trial.told();
    {
        let mut cloud = trial.cloud.lock().unwrap();
        let event = &mut cloud.events.get_mut(ME).unwrap()[0];
        event["etag"] = "edited".into();
        event["attendees"] = json!([{ "email": LAURA }]);
    }
    trial.work.do_it(Ask::UndoCreate(Box::new(saved)));
    assert!(trial.told()[0].starts_with("trouble true"));
    assert_eq!(trial.cloud.lock().unwrap().events[ME].len(), 1);
    assert_eq!(trial.work.book.events.len(), 1);
}
