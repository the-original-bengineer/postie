//! Speaks with Google Calendar. Every call that changes something for others says so in its address: `sendUpdates=all` has Google write to the guests.
use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::sync::mpsc::channel;
use std::time::Duration;

use engine::google::{Code, Google, Token};
use engine::sync::{Method, Reply};
use engine::when;
use engine::worker::{Done, Request};
use serde_json::{Value, json};

use crate::series::{self, Grip, Rule};
use crate::staff::{self, Mate};
use crate::{Answer, Calendar, Event, Guest, Repeat, Wish, clock};

/// To see and change events, to know which calendars there are, and to see when somebody is busy. Not to delete a calendar or to share one.
pub const SCOPES: [&str; 3] =
    ["https://www.googleapis.com/auth/calendar.events", "https://www.googleapis.com/auth/calendar.calendarlist.readonly", "https://www.googleapis.com/auth/calendar.events.freebusy"];
const HOME: &str = "https://www.googleapis.com/calendar/v3";
const PEOPLE: &str = "https://people.googleapis.com/v1";
const BUSY: u32 = 0x8a_8f_98;
/// Google asks for patience when it is asked too much.
const TRIES: u32 = 4;

/// Why something did not work.
#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    /// There is no way to Google.
    Away,
    /// The person has to sign in again with this address.
    SignIn(String),
    /// The project of the key does not have the API for this yet.
    Off,
    /// The person has not allowed this on Google's page.
    Closed,
    /// The calendar or the event is not there, or not for this person.
    Gone,
    Deleted,
    /// Somebody else has changed it since.
    Changed,
    Other(String),
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, out: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Away => write!(out, "Google Calendar could not be reached. Look at the internet connection of this Mac."),
            Self::SignIn(address) => write!(out, "Google wants you to connect the calendar of {address} again."),
            Self::Off => write!(out, "The Google Calendar API is not turned on in your Google project yet. Turn it on there, wait a minute, and try again."),
            Self::Closed => write!(out, "You have not allowed this on Google\u{2019}s page yet."),
            Self::Gone | Self::Deleted => write!(out, "It is not there any more, or it is not shared with you."),
            Self::Changed => write!(out, "Somebody has changed this event in the meantime. What you changed is filled in again, so look at it and save once more."),
            Self::Other(why) => write!(out, "Google said no: {why}"),
        }
    }
}

type Result<T> = std::result::Result<T, Trouble>;

pub struct Line {
    pub google: Google,
    pub home: String,
    /// Where the directory of a company is.
    people: String,
    /// How the time zone of this Mac is called, such as Australia/Melbourne.
    pub zone: String,
    send: Box<dyn Fn(Request, Done)>,
    /// The key of each address that stays.
    pub keys: BTreeMap<String, String>,
    /// And the one that is good for an hour, with its end.
    tokens: HashMap<String, (String, u32)>,
}

/// A part of an address.
pub(crate) fn escape(text: &str) -> String {
    text.bytes().fold(String::new(), |mut out, byte| {
        let _ = if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) { write!(out, "{}", byte as char) } else { write!(out, "%{byte:02X}") };
        out
    })
}

/// A moment as Google writes it, such as 2026-12-28T09:00:00+11:00 or with a Z.
pub fn moment(text: &str) -> Option<u32> {
    let (day, rest) = text.split_once('T')?;
    let mut day = day.split('-').map(str::parse::<i64>);
    let (year, month, day) = (day.next()?.ok()?, day.next()?.ok()?, day.next()?.ok()?);
    let (clock, away) = match rest.find(['Z', 'z', '+', '-']) {
        Some(at) if rest[at..].starts_with(['Z', 'z']) => (&rest[..at], 0),
        Some(at) => {
            let (hours, minutes) = rest[at + 1..].split_once(':')?;
            let far = hours.parse::<i64>().ok()? * 3600 + minutes.parse::<i64>().ok()? * 60;
            (&rest[..at], if rest[at..].starts_with('-') { -far } else { far })
        }
        None => return None,
    };
    let mut clock = clock.split(':');
    let (hour, minute) = (clock.next()?.parse::<i64>().ok()?, clock.next()?.parse::<i64>().ok()?);
    let second = clock.next().and_then(|second| second.split('.').next()?.parse::<i64>().ok()).unwrap_or(0);
    u32::try_from(engine::query::days(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second - away).ok()
}

/// The same for Google, in Greenwich.
fn written(time: u32) -> String {
    let (day, second) = (i64::from(time / 86_400), time % 86_400);
    let mut year = 1970 + day / 366;
    while engine::query::days(year + 1, 1, 1) <= day {
        year += 1;
    }
    let month = (1..=12).rev().find(|month| engine::query::days(year, *month, 1) <= day).unwrap_or(1);
    format!("{year}-{month:02}-{:02}T{:02}:{:02}:{:02}Z", day - engine::query::days(year, month, 1) + 1, second / 3600, second / 60 % 60, second % 60)
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().trim().to_string()
}

fn color(text: &str) -> Option<u32> {
    u32::from_str_radix(text.strip_prefix('#')?, 16).ok()
}

/// Where the call of an event is: at Google, at another service that Google knows, or a link in the words of the event.
fn call(event: &Value) -> String {
    let points = event["conferenceData"]["entryPoints"].as_array().cloned().unwrap_or_default();
    let video = points.iter().find(|point| point["entryPointType"] == "video").map(|point| text(&point["uri"]));
    let known = ["https://meet.google.com/", "https://teams.microsoft.com/", "https://us02web.zoom.us/", "https://zoom.us/", "https://teams.live.com/"];
    let named = || {
        let all = format!("{} {}", text(&event["location"]), text(&event["description"]));
        all.split(|c: char| c.is_whitespace() || "<>\"'()".contains(c)).find(|word| known.iter().any(|one| word.starts_with(one)) || word.starts_with("https://") && word.split('/').nth(2).is_some_and(|host| host.ends_with(".zoom.us"))).map(String::from)
    };
    video.or_else(|| Some(text(&event["hangoutLink"])).filter(|link| !link.is_empty())).or_else(named).filter(|link| link.starts_with("https://")).unwrap_or_default()
}

/// One event as Google gives it. `None` for one that was canceled.
pub fn event(calendar: &Calendar, given: &Value) -> Option<Event> {
    if given["status"] == "cancelled" {
        return None;
    }
    let whole_day = given["start"]["date"].is_string();
    let at = |side: &str| if whole_day { clock::read(&format!("{}T00:00", given[side]["date"].as_str()?)) } else { moment(given[side]["dateTime"].as_str()?) };
    let (start, end) = (at("start")?, at("end")?);
    let guests: Vec<Guest> = given["attendees"].as_array().into_iter().flatten().map(|one| Guest {
        name: text(&one["displayName"]), address: text(&one["email"]), said: Answer::read(one["responseStatus"].as_str().unwrap_or_default()), is_me: one["self"] == true,
        is_host: one["organizer"] == true, is_room: one["resource"] == true, is_extra: one["optional"] == true,
    }).collect();
    let is_mine = given["organizer"]["self"] == true;
    let kind = given["eventType"].as_str().unwrap_or_default();
    // Without a word about it Google gives only the time.
    let is_veiled = given["summary"].is_null() && (calendar.only_busy || given["visibility"] == "private" && !is_mine);
    let about = text(&given["description"]);
    Some(Event {
        account: calendar.account.clone(), calendar: calendar.id.clone(), id: text(&given["id"]), uid: text(&given["iCalUID"]), etag: text(&given["etag"]),
        title: if is_veiled { "Busy".into() } else { Some(text(&given["summary"])).filter(|title| !title.is_empty()).unwrap_or("No title".into()) },
        start, end, whole_day, place: text(&given["location"]),
        about: if about.contains('<') { engine::compose::plain(&about).replace("\r\n", "\n").trim().to_string() } else { about.replace("&nbsp;", " ").replace("&amp;", "&") },
        said: guests.iter().find(|guest| guest.is_me).map_or(Answer::Yes, |me| me.said),
        host: Some(text(&given["organizer"]["displayName"])).filter(|name| !name.is_empty()).unwrap_or_else(|| text(&given["organizer"]["email"])),
        call: call(given), page: text(&given["htmlLink"]), series: text(&given["recurringEventId"]),
        // An hour that was moved to whole days still has its hour here.
        due: given["originalStartTime"]["dateTime"].as_str().and_then(moment).or_else(|| clock::read(&format!("{}T00:00", given["originalStartTime"]["date"].as_str()?))).unwrap_or(0),
        is_free: given["transparency"] == "transparent" || matches!(kind, "workingLocation" | "birthday"),
        may_change: calendar.may_write && (is_mine || given["guestsCanModify"] == true) && matches!(kind, "" | "default"),
        guests, is_mine, is_veiled,
    })
}

/// What Google is told about a wish. For one that changes an event only what is another one now, but always the time as a whole.
pub fn body(wish: &Wish, zone: &str, random: &str) -> Value {
    let old = wish.old.as_deref();
    let time = |at: u32| {
        let local = clock::written(at);
        if wish.whole_day { json!({ "date": local[..10] }) } else { json!({ "dateTime": format!("{local}:00"), "timeZone": zone }) }
    };
    let (mut start, mut end) = (time(wish.start), time(wish.end));
    // Google keeps what is not named, and an event with a day and an hour is none.
    if old.is_some_and(|old| old.whole_day != wish.whole_day) {
        let other = if wish.whole_day { "dateTime" } else { "date" };
        (start[other], end[other]) = (Value::Null, Value::Null);
    }
    let mut body = json!({ "summary": wish.title.trim(), "start": start, "end": end });
    if old.is_none() {
        body["id"] = if wish.create_id.is_empty() { crate::event_id(random) } else { wish.create_id.clone() }.into();
    }
    if old.is_none_or(|old| old.place != wish.place) {
        body["location"] = wish.place.trim().into();
    }
    if old.is_none_or(|old| old.about != wish.about) {
        body["description"] = wish.about.trim().into();
    }
    // Those who are asked already keep what they have said, and rooms stay booked.
    let invited = wish.invited();
    let known: Vec<&Guest> = old.map(|old| old.guests.iter().collect()).unwrap_or_default();
    let is_same = known.iter().filter(|guest| !guest.is_me && !guest.is_room).map(|guest| guest.address.to_lowercase()).collect::<std::collections::BTreeSet<_>>()
        == invited.iter().map(|one| one.1.to_lowercase()).collect();
    if !is_same || old.is_none() && !invited.is_empty() {
        let stays = |guest: &&&Guest| guest.is_me || guest.is_room || invited.iter().any(|one| one.1.eq_ignore_ascii_case(&guest.address));
        let mut all: Vec<Value> = known.iter().filter(stays).map(|guest| {
            json!({ "email": guest.address, "displayName": guest.name, "responseStatus": guest.said.word(), "optional": guest.is_extra, "resource": guest.is_room })
        }).collect();
        if !known.iter().any(|guest| guest.is_me) && !invited.is_empty() {
            // Whoever invites comes too.
            all.push(json!({ "email": wish.account, "responseStatus": "accepted" }));
        }
        for (name, address) in invited.iter().filter(|one| !one.1.eq_ignore_ascii_case(&wish.account) && !known.iter().any(|guest| guest.address.eq_ignore_ascii_case(&one.1))) {
            all.push(if name.is_empty() { json!({ "email": address }) } else { json!({ "email": address, "displayName": name }) });
        }
        body["attendees"] = all.into();
    }
    let had = old.is_some_and(|old| old.call.starts_with("https://meet.google.com/"));
    if wish.meets && !had && old.is_none_or(|old| old.call.is_empty()) {
        let request = if wish.meet_id.is_empty() { random } else { &wish.meet_id };
        body["conferenceData"] = json!({ "createRequest": { "requestId": request, "conferenceSolutionKey": { "type": "hangoutsMeet" } } });
    } else if !wish.meets && had {
        body["conferenceData"] = Value::Null;
    }
    if old.is_none() && wish.repeats != Repeat::Never {
        body["recurrence"] = Repeat::ALL.iter().filter(|one| one.0 == wish.repeats).map(|one| one.2).collect::<Vec<_>>().into();
    }
    body
}

impl Line {
    pub fn new(google: Google, zone: String, keys: BTreeMap<String, String>, send: impl Fn(Request, Done) + 'static) -> Self {
        // A trial brings a Google of its own.
        let (home, people) = if google.api_uri == "https://gmail.googleapis.com" { (HOME.into(), PEOPLE.into()) } else { (format!("{}/calendar/v3", google.api_uri), format!("{}/people/v1", google.api_uri)) };
        Self { google, home, people, zone, send: Box::new(send), keys, tokens: HashMap::new() }
    }

    fn carry(&self, request: Request) -> Reply {
        let (tell, told) = channel();
        (self.send)(request, Box::new(move |reply| _ = tell.send(reply)));
        // The system ends a call by itself long before this.
        told.recv_timeout(Duration::from_secs(120)).unwrap_or(Reply::Lost)
    }

    /// Takes what the browser brought for an address. Google says whose calendars these are.
    pub fn enter(&mut self, code: &Code) -> Result<String> {
        let token = match self.carry(self.google.exchange(code)) {
            Reply::Answer(200, body) => serde_json::from_slice::<Token>(&body).map_err(|trouble| Trouble::Other(trouble.to_string()))?,
            Reply::Answer(_, body) => return Err(Trouble::Other(why(&body))),
            _ => return Err(Trouble::Away),
        };
        if SCOPES.iter().any(|scope| !token.allows(scope)) || token.refresh_token.is_empty() {
            return Err(Trouble::Other("its page has boxes for your calendars, and one was left empty. Connect again and tick all of them.".into()));
        }
        // Until its name is known it stands under none.
        self.tokens.insert(String::new(), (token.access_token.clone(), when::now() + 3_000));
        let all = self.ask("", Method::Get, "/users/me/calendarList?maxResults=250", None, vec![]);
        self.tokens.remove("");
        let account = all?["items"].as_array().into_iter().flatten().find(|one| one["primary"] == true).map(|one| text(&one["id"])).ok_or_else(|| Trouble::Other("this account has no calendar.".into()))?;
        self.keys.insert(account.clone(), token.refresh_token);
        self.tokens.insert(account.clone(), (token.access_token, when::now() + 3_000));
        Ok(account)
    }

    fn token(&mut self, account: &str) -> Result<String> {
        if let Some((token, end)) = self.tokens.get(account) && *end > when::now() {
            return Ok(token.clone());
        }
        let key = self.keys.get(account).filter(|key| !key.is_empty()).ok_or_else(|| Trouble::SignIn(account.into()))?;
        match self.carry(self.google.refresh(key)) {
            Reply::Answer(200, body) => {
                let token = serde_json::from_slice::<Token>(&body).map_err(|trouble| Trouble::Other(trouble.to_string()))?;
                // It ends a little earlier here than there.
                let end = when::now() + u32::try_from(token.expires_in - 120).unwrap_or(0);
                self.tokens.insert(account.into(), (token.access_token.clone(), end));
                Ok(token.access_token)
            }
            Reply::Answer(400..=499, _) => Err(Trouble::SignIn(account.into())),
            Reply::Answer(_, body) => Err(Trouble::Other(why(&body))),
            _ => Err(Trouble::Away),
        }
    }

    fn ask(&mut self, account: &str, method: Method, path: &str, body: Option<&Value>, more: Vec<(&'static str, String)>) -> Result<Value> {
        self.call(account, method, &format!("{}{path}", self.home), body, more)
    }

    fn call(&mut self, account: &str, method: Method, url: &str, body: Option<&Value>, more: Vec<(&'static str, String)>) -> Result<Value> {
        let mut is_new = false;
        for n in 0..TRIES {
            let token = self.token(account)?;
            let request = Request { method, url: url.into(), token, kind: "application/json", body: body.map(|body| body.to_string().into_bytes()), more: more.clone() };
            let (code, said) = match self.carry(request) {
                Reply::Answer(code, said) => (code, said),
                Reply::Unsent => return Err(Trouble::Away),
                // It may have been done, so it is not sent a second time.
                Reply::Lost if method == Method::Get => continue,
                Reply::Lost => return Err(Trouble::Other("there was no answer. It may have been done, so look before you repeat it.".into())),
            };
            let reason = || serde_json::from_slice::<Value>(&said).ok().map(|said| format!("{} {}", said["error"]["errors"][0]["reason"], said["error"]["details"])).unwrap_or_default();
            match code {
                200..=299 => return Ok(serde_json::from_slice(&said).unwrap_or_default()),
                401 if !is_new && !account.is_empty() => {
                    is_new = true;
                    self.tokens.remove(account);
                }
                401 => return Err(Trouble::SignIn(account.into())),
                403 if reason().contains("accessNotConfigured") || reason().contains("SERVICE_DISABLED") => return Err(Trouble::Off),
                403 if reason().contains("SCOPE_INSUFFICIENT") || reason().contains("insufficientPermissions") => return Err(Trouble::Closed),
                403 | 429 if code == 429 || reason().contains("ateLimitExceeded") => std::thread::sleep(Duration::from_millis(400 << n)),
                404 => return Err(Trouble::Gone),
                410 => return Err(Trouble::Deleted),
                412 => return Err(Trouble::Changed),
                500..=599 if method == Method::Get => std::thread::sleep(Duration::from_millis(400 << n)),
                _ => return Err(Trouble::Other(why(&said))),
            }
        }
        Err(Trouble::Away)
    }

    /// Everything that Google lists for this address, the main one first.
    pub fn calendars(&mut self, account: &str) -> Result<Vec<Calendar>> {
        let (mut all, mut page) = (vec![], String::new());
        loop {
            let said = self.ask(account, Method::Get, &format!("/users/me/calendarList?maxResults=250{page}"), None, vec![])?;
            for one in said["items"].as_array().ok_or_else(|| Trouble::Other("The calendar list was incomplete.".into()))? {
                if text(&one["id"]).is_empty() { return Err(Trouble::Other("A calendar had no identifier.".into())); }
                let role = one["accessRole"].as_str().unwrap_or_default();
                all.push(Calendar {
                    account: account.into(), id: text(&one["id"]), name: Some(text(&one["summaryOverride"])).filter(|name| !name.is_empty()).unwrap_or_else(|| text(&one["summary"])),
                    color: color(&text(&one["backgroundColor"])).unwrap_or(0x3f_7c_f4), may_write: matches!(role, "owner" | "writer"), is_main: one["primary"] == true, is_guest: false,
                    only_busy: role == "freeBusyReader", shown: one["selected"] == true, trouble: String::new(),
                });
            }
            match said["nextPageToken"].as_str() {
                Some(next) => page = format!("&pageToken={}", escape(next)),
                None => break,
            }
        }
        all.sort_by_key(|one| (!one.is_main, !one.may_write, one.name.to_lowercase()));
        Ok(all)
    }

    /// Everybody whom the directory at the company of this address lists.
    pub fn directory(&mut self, account: &str) -> Result<Vec<Mate>> {
        let (mut all, mut page) = (vec![], String::new());
        // That is 20,000 people. Nobody looks through more of them.
        for _ in 0..20 {
            let url = format!("{}/people:listDirectoryPeople?readMask=names,emailAddresses,organizations,photos&sources=DIRECTORY_SOURCE_TYPE_DOMAIN_PROFILE&pageSize=1000{page}", self.people);
            let said = self.call(account, Method::Get, &url, None, vec![])?;
            all.extend(said["people"].as_array().into_iter().flatten().filter_map(staff::mate));
            match said["nextPageToken"].as_str() {
                Some(next) => page = format!("&pageToken={}", escape(next)),
                None => break,
            }
        }
        Ok(all)
    }

    /// What stands in a calendar between these moments. Of somebody who only shows when they are busy just that.
    pub fn events(&mut self, calendar: &Calendar, from: u32, till: u32) -> Result<Vec<Event>> {
        let (mut all, mut page) = (vec![], String::new());
        loop {
            let path = format!("/calendars/{}/events?singleEvents=true&orderBy=startTime&maxResults=2500&timeMin={}&timeMax={}{page}", escape(&calendar.id), escape(&written(from)), escape(&written(till)));
            let said = match self.ask(&calendar.account, Method::Get, &path, None, vec![]) {
                // A colleague may show less than an event.
                Err(Trouble::Gone | Trouble::Deleted | Trouble::Other(_)) if calendar.is_guest => return self.veiled(calendar, from, till),
                said => said?,
            };
            let incomplete = || Trouble::Other("The calendar response was incomplete.".into());
            for one in said["items"].as_array().ok_or_else(incomplete)? {
                if one["status"] == "cancelled" { continue; }
                let event = event(calendar, one).filter(|one| one.start < one.end && !one.id.is_empty()).ok_or_else(incomplete)?;
                all.push(event);
            }
            match said["nextPageToken"].as_str() {
                Some(next) => page = format!("&pageToken={}", escape(next)),
                None => return Ok(all),
            }
        }
    }

    fn veiled(&mut self, calendar: &Calendar, from: u32, till: u32) -> Result<Vec<Event>> {
        let busy = self.busy(&calendar.account, std::slice::from_ref(&calendar.id), from, till)?.remove(&calendar.id).flatten().ok_or(Trouble::Gone)?;
        Ok(busy.into_iter().map(|(start, end)| Event {
            account: calendar.account.clone(), calendar: calendar.id.clone(), id: format!("busy {start}"), title: "Busy".into(), start, end, is_veiled: true, said: Answer::Yes, ..Event::default()
        }).collect())
    }

    /// When these are busy. Nothing for whoever does not show that.
    pub fn busy(&mut self, account: &str, ids: &[String], from: u32, till: u32) -> Result<HashMap<String, Option<Vec<(u32, u32)>>>> {
        let mut all = HashMap::new();
        for some in ids.chunks(40) {
            let items: Vec<Value> = some.iter().map(|id| json!({ "id": id })).collect();
            let said = self.ask(account, Method::Post, "/freeBusy", Some(&json!({ "timeMin": written(from), "timeMax": written(till), "items": items })), vec![])?;
            for id in some {
                let one = &said["calendars"][id];
                let times = one["busy"].as_array().filter(|_| one["errors"].is_null() || one["errors"].as_array().is_some_and(Vec::is_empty));
                all.insert(id.clone(), times.and_then(|times| times.iter().map(|time| {
                    let (start, end) = (moment(time["start"].as_str()?)?, moment(time["end"].as_str()?)?);
                    (start < end).then_some((start, end))
                }).collect()));
            }
        }
        Ok(all)
    }

    /// Only a missing ID permits another POST. A deleted event, an unreadable reply or a different ID does not.
    pub fn created(&mut self, wish: &Wish) -> Result<Option<Event>> {
        let path = format!("/calendars/{}/events/{}", escape(&wish.calendar), escape(&wish.create_id));
        let said = match self.ask(&wish.account, Method::Get, &path, None, vec![]) {
            Err(Trouble::Gone) => return Ok(None),
            other => other?,
        };
        let calendar = Calendar { account: wish.account.clone(), id: wish.calendar.clone(), may_write: true, ..Calendar::default() };
        event(&calendar, &said).filter(|one| one.id == wish.create_id && !one.etag.is_empty()).map(Some)
            .ok_or_else(|| Trouble::Other("the original event could not be verified. No invitation was resent.".into()))
    }

    /// Puts it into the calendar, or changes what stands there. The guests hear of it from Google.
    pub fn save(&mut self, wish: &Wish, random: &str) -> Result<Event> {
        let calendar = Calendar { account: wish.account.clone(), id: wish.calendar.clone(), may_write: true, ..Calendar::default() };
        let body = body(wish, &self.zone, random);
        let how = "sendUpdates=all&conferenceDataVersion=1";
        let said = match &wish.old {
            None => self.ask(&wish.account, Method::Post, &format!("/calendars/{}/events?{how}", escape(&wish.calendar)), Some(&body), vec![])?,
            Some(old) => {
                if old.account != wish.account || old.calendar != wish.calendar || old.id.is_empty() || old.etag.is_empty() {
                    return Err(Trouble::Changed);
                }
                let more = vec![("If-Match", old.etag.clone())];
                self.ask(&old.account, Method::Patch, &format!("/calendars/{}/events/{}?{how}", escape(&old.calendar), escape(&old.id)), Some(&body), more)?
            }
        };
        let expected = wish.old.as_ref().map_or_else(|| text(&body["id"]), |one| one.id.clone());
        event(&calendar, &said).filter(|one| one.id == expected && !one.etag.is_empty())
            .ok_or_else(|| Trouble::Other("the saved event could not be verified. Check your calendar before trying again.".into()))
    }

    /// How often everything comes back that repeats in this time. Without it Postie still knows its days.
    pub fn rules(&mut self, calendar: &Calendar, from: u32, till: u32) -> Result<BTreeMap<String, Rule>> {
        let (mut all, mut page) = (BTreeMap::new(), String::new());
        loop {
            let path = format!("/calendars/{}/events?singleEvents=false&maxResults=2500&fields=nextPageToken,items(id,status,start,recurrence)&timeMin={}&timeMax={}{page}", escape(&calendar.id), escape(&written(from)), escape(&written(till)));
            let said = self.ask(&calendar.account, Method::Get, &path, None, vec![])?;
            for one in said["items"].as_array().into_iter().flatten() {
                let start = one["start"]["dateTime"].as_str().and_then(moment).or_else(|| clock::read(&format!("{}T00:00", one["start"]["date"].as_str()?)));
                if let (Some(lines), Some(start)) = (one["recurrence"].as_array(), start) {
                    all.insert(text(&one["id"]), Rule { lines: lines.iter().map(text).collect(), start });
                }
            }
            match said["nextPageToken"].as_str() {
                Some(next) => page = format!("&pageToken={}", escape(next)),
                None => return Ok(all),
            }
        }
    }

    fn path(calendar: &str, id: &str) -> String {
        format!("/calendars/{}/events/{}", escape(calendar), escape(id))
    }

    /// One event as Google has it, with its times by the clock of this zone.
    pub fn raw(&mut self, account: &str, calendar: &str, id: &str, zone: &str) -> Result<Value> {
        self.ask(account, Method::Get, &format!("{}?timeZone={}", Self::path(calendar, id), escape(zone)), None, vec![])
    }

    /// Changes what stands there, if it is still that. The guests hear of it from Google.
    pub fn patch(&mut self, account: &str, calendar: &str, now: &Value, patch: &Value) -> Result<Value> {
        let path = format!("{}?sendUpdates=all&conferenceDataVersion=1", Self::path(calendar, &text(&now["id"])));
        self.ask(account, Method::Patch, &path, Some(patch), vec![("If-Match", text(&now["etag"]))])
    }

    pub fn insert(&mut self, account: &str, calendar: &str, new: &Value) -> Result<Value> {
        let more = if new["attachments"].is_array() { "&supportsAttachments=true" } else { "" };
        let path = format!("/calendars/{}/events?sendUpdates=all&conferenceDataVersion=1{more}", escape(calendar));
        self.ask(account, Method::Post, &path, Some(new), vec![])
    }

    pub fn delete(&mut self, account: &str, calendar: &str, now: &Value) -> Result<()> {
        let path = format!("{}?sendUpdates=all", Self::path(calendar, &text(&now["id"])));
        match self.ask(account, Method::Delete, &path, None, vec![("If-Match", text(&now["etag"]))]) {
            Ok(_) | Err(Trouble::Gone | Trouble::Deleted) => Ok(()),
            Err(trouble) => Err(trouble),
        }
    }

    /// Everything about the series of this event: the event, its master and the zone of both, when those would begin that were taken out of it, and how many came before.
    pub fn whole(&mut self, event: &Event) -> Result<Whole> {
        let mut zone = self.zone.clone();
        let mut one = self.raw(&event.account, &event.calendar, &event.id, &zone)?;
        if text(&one["etag"]) != event.etag || text(&one["recurringEventId"]) != event.series {
            return Err(Trouble::Changed);
        }
        let mut all = self.raw(&event.account, &event.calendar, &event.series, &zone)?;
        if let Some(other) = all["start"]["timeZone"].as_str().filter(|other| *other != zone).map(String::from) {
            zone = other;
            one = self.raw(&event.account, &event.calendar, &event.id, &zone)?;
            all = self.raw(&event.account, &event.calendar, &event.series, &zone)?;
        }
        let due = series::due(&one).ok_or(Trouble::Changed)?;
        let (mut gone, mut before, mut page) = (vec![], 0, String::new());
        loop {
            let path = format!("{}/instances?showDeleted=true&maxResults=2500&fields=nextPageToken,items(status,start,originalStartTime)&timeZone={}{page}", Self::path(&event.calendar, &event.series), escape(&zone));
            let said = self.ask(&event.account, Method::Get, &path, None, vec![])?;
            for (at, one) in said["items"].as_array().into_iter().flatten().filter_map(|one| Some((series::due(one)?, one))) {
                before += usize::from(at < due);
                if one["status"] == "cancelled" { gone.push(at); }
            }
            match said["nextPageToken"].as_str() {
                Some(next) => page = format!("&pageToken={}", escape(next)),
                None => break,
            }
        }
        Ok(Whole { one, all, zone, gone, before })
    }

    /// Takes it out, and with `all` every one of its series. The guests hear that it does not take place.
    pub fn remove(&mut self, event: &Event, all: bool) -> Result<()> {
        let id = if all && !event.series.is_empty() { &event.series } else { &event.id };
        let version = if id == &event.id { event.etag.clone() } else { text(&self.ask(&event.account, Method::Get, &Self::path(&event.calendar, id), None, vec![])?["etag"]) };
        if id.is_empty() || version.is_empty() { return Err(Trouble::Changed); }
        // One that is gone already is what was wanted.
        self.delete(&event.account, &event.calendar, &json!({ "id": id, "etag": version }))
    }

    /// Says whether the person comes. With `quiet` the host hears it from somebody else, such as a mail.
    pub fn answer(&mut self, given: &Event, said: Answer, all: bool, quiet: bool) -> Result<Event> {
        let id = if all && !given.series.is_empty() { &given.series } else { &given.id };
        let path = format!("/calendars/{}/events/{}", escape(&given.calendar), escape(id));
        // Google takes the list of guests only as a whole, so the newest one is changed and sent back.
        let now = self.ask(&given.account, Method::Get, &path, None, vec![])?;
        let mut guests = now["attendees"].as_array().cloned().unwrap_or_default();
        let me = guests.iter_mut().find(|one| one["self"] == true).ok_or_else(|| Trouble::Other("you are not among its guests.".into()))?;
        me["responseStatus"] = said.word().into();
        let more = now["etag"].as_str().map(|etag| ("If-Match", etag.to_string())).into_iter().collect();
        let how = if quiet { "none" } else { "all" };
        let done = self.ask(&given.account, Method::Patch, &format!("{path}?sendUpdates={how}"), Some(&json!({ "attendees": guests })), more)?;
        let calendar = Calendar { account: given.account.clone(), id: given.calendar.clone(), may_write: true, ..Calendar::default() };
        event(&calendar, &done).ok_or(Trouble::Gone)
    }

    /// The event that a mail invites to.
    pub fn find(&mut self, account: &str, uid: &str) -> Result<Event> {
        let calendar = Calendar { account: account.into(), id: account.into(), may_write: true, ..Calendar::default() };
        let said = self.ask(account, Method::Get, &format!("/calendars/{}/events?iCalUID={}", escape(account), escape(uid)), None, vec![])?;
        said["items"].as_array().into_iter().flatten().find_map(|one| event(&calendar, one)).ok_or(Trouble::Gone)
    }
}

pub struct Whole {
    pub one: Value,
    pub all: Value,
    pub zone: String,
    pub gone: Vec<i64>,
    pub before: usize,
}

impl Whole {
    pub fn grip(&self, here: &str) -> Grip<'_> {
        Grip { one: &self.one, all: &self.all, zone: &self.zone, is_here: self.zone == here, gone: &self.gone, before: self.before }
    }
}

/// A calendar of somebody that Google does not list.
pub fn guest(account: &str, address: &str, color: u32) -> Calendar {
    Calendar { account: account.into(), id: address.to_lowercase(), name: address.into(), color: if color == 0 { BUSY } else { color }, is_guest: true, shown: true, ..Calendar::default() }
}

fn why(body: &[u8]) -> String {
    let said: Value = serde_json::from_slice(body).unwrap_or_default();
    [&said["error"]["message"], &said["error_description"], &said["error"]].iter().find_map(|one| one.as_str()).unwrap_or("there was no reason.").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_writes_moments() {
        assert_eq!(moment("1970-01-02T00:00:00Z"), Some(86_400));
        assert_eq!(moment("2026-12-28T09:00:00+11:00"), moment("2026-12-27T22:00:00Z"));
        assert_eq!(moment("2026-12-28T09:00:00.000-03:30"), moment("2026-12-28T12:30:00Z"));
        for wrong in ["", "2026-12-28", "2026-12-28T09:00:00", "2026-12T09:00Z", "x-y-zT1:2Z"] {
            assert_eq!(moment(wrong), None, "{wrong}");
        }
        for time in [0, 951_782_399, 1_798_400_000, 4_000_000_000] {
            assert_eq!(moment(&written(time)), Some(time));
        }
        assert_eq!(escape("a b/ü@x.y#z"), "a%20b%2F%C3%BC%40x.y%23z");
    }

    fn mine() -> Calendar {
        Calendar { account: "ben@x.example".into(), id: "ben@x.example".into(), may_write: true, ..Calendar::default() }
    }

    #[test]
    fn reads_an_event() {
        let given = json!({
            "id": "e1", "iCalUID": "u1", "etag": "\"3\"", "summary": " Plan ", "start": { "dateTime": "2026-12-28T09:00:00Z" }, "end": { "dateTime": "2026-12-28T10:00:00Z" }, "status": "confirmed",
            "description": "<p>See <b>this</b></p>", "location": "Room 1", "organizer": { "email": "laura@x.example", "displayName": "Laura" }, "htmlLink": "https://calendar.example/e1",
            "attendees": [{ "email": "laura@x.example", "organizer": true, "responseStatus": "accepted" }, { "email": "ben@x.example", "self": true, "responseStatus": "needsAction" }],
            "conferenceData": { "entryPoints": [{ "entryPointType": "phone", "uri": "tel:1" }, { "entryPointType": "video", "uri": "https://meet.google.com/abc" }] },
        });
        let one = event(&mine(), &given).unwrap();
        assert_eq!((&*one.title, &*one.about, &*one.host, &*one.call, one.end - one.start), ("Plan", "See this", "Laura", "https://meet.google.com/abc", 3600));
        assert!(one.said == Answer::Open && !one.may_change && !one.is_mine && one.others().count() == 1 && one.is_busy());
        let with = |name: &str, value: Value| { let mut given = given.clone(); given[name] = value; event(&mine(), &given) };
        assert!(with("status", "cancelled".into()).is_none());
        assert!(with("guestsCanModify", true.into()).unwrap().may_change && with("organizer", json!({ "self": true })).unwrap().may_change);
        assert!(!with("transparency", "transparent".into()).unwrap().is_busy());
        let day = with("start", json!({ "date": "2026-12-28" })).map(|_| ()).is_none();
        assert!(day, "an end with an hour is none for a whole day");
        let mut whole = given.clone();
        (whole["start"], whole["end"]) = (json!({ "date": "2026-12-28" }), json!({ "date": "2026-12-29" }));
        let whole = event(&mine(), &whole).unwrap();
        assert!(whole.whole_day && whole.start == clock::read("2026-12-28T00:00").unwrap() && whole.end - whole.start == 86_400);
        assert_eq!(event(&Calendar { only_busy: true, ..mine() }, &json!({ "start": { "dateTime": "2026-12-28T09:00:00Z" }, "end": { "dateTime": "2026-12-28T10:00:00Z" } })).unwrap().title, "Busy");
    }

    #[test]
    fn finds_the_call_in_the_words() {
        assert_eq!(call(&json!({ "description": "Join: <https://acme.zoom.us/j/1?pwd=2> now" })), "https://acme.zoom.us/j/1?pwd=2");
        assert_eq!(call(&json!({ "location": "https://teams.microsoft.com/l/x", "description": "https://shop.example" })), "https://teams.microsoft.com/l/x");
        assert_eq!(call(&json!({ "description": "https://evilzoom.us/j http://meet.google.com/x", "hangoutLink": "javascript:alert(1)" })), "");
    }

    #[test]
    fn writes_a_wish() {
        let at = |text: &str| clock::read(text).unwrap();
        let wish = Wish {
            account: "ben@x.example".into(), calendar: "ben@x.example".into(), title: " Plan ".into(), start: at("2026-12-28T09:00"), end: at("2026-12-28T09:30"),
            guests: vec!["Laura <laura@x.example>".into(), "tom@y.example".into()], meets: true, repeats: Repeat::Weekly, ..Wish::default()
        };
        assert_eq!(wish.lacks(), None);
        let said = body(&wish, "Australia/Melbourne", "r1");
        assert_eq!(said["start"], json!({ "dateTime": "2026-12-28T09:00:00", "timeZone": "Australia/Melbourne" }));
        assert_eq!(said["attendees"], json!([{ "email": "ben@x.example", "responseStatus": "accepted" }, { "email": "laura@x.example", "displayName": "Laura" }, { "email": "tom@y.example" }]));
        assert_eq!((&said["conferenceData"]["createRequest"]["requestId"], &said["recurrence"], &said["summary"]), (&json!("r1"), &json!(["RRULE:FREQ=WEEKLY"]), &json!("Plan")));
        let alone = body(&Wish { guests: vec![], meets: false, repeats: Repeat::Never, whole_day: true, end: at("2026-12-29T00:00"), ..wish.clone() }, "Z", "r");
        assert!(alone["attendees"].is_null() && alone["conferenceData"].is_null() && alone["recurrence"].is_null() && alone["end"] == json!({ "date": "2026-12-29" }));

        // A change names only what is another one, and nobody loses what they have said.
        let guest = |address: &str, said, is_me, is_room| Guest { address: address.into(), said, is_me, is_room, ..Guest::default() };
        let old = Event {
            account: "ben@x.example".into(), calendar: "ben@x.example".into(), id: "e1".into(), title: "Plan".into(), start: wish.start, end: wish.end, call: "https://meet.google.com/abc".into(),
            guests: vec![guest("ben@x.example", Answer::Yes, true, false), guest("laura@x.example", Answer::No, false, false), guest("room@x.example", Answer::Yes, false, true)], ..Event::default()
        };
        let same = Wish::of(&old);
        assert_eq!(same.guests, ["laura@x.example"]);
        let said = body(&Wish { title: "Plans".into(), ..same.clone() }, "Z", "r");
        assert_eq!(said.as_object().unwrap().keys().collect::<Vec<_>>(), ["end", "start", "summary"]);
        let said = body(&Wish { guests: vec!["Laura@x.example".into(), "tom@y.example".into()], meets: false, ..same.clone() }, "Z", "r");
        assert_eq!(said["attendees"].as_array().unwrap().iter().map(|one| (one["email"].as_str().unwrap(), one["responseStatus"].as_str())).collect::<Vec<_>>(),
            [("ben@x.example", Some("accepted")), ("laura@x.example", Some("declined")), ("room@x.example", Some("accepted")), ("tom@y.example", None)]);
        assert!(said.as_object().unwrap().contains_key("conferenceData") && said["conferenceData"].is_null());
        assert_eq!(body(&Wish { whole_day: true, ..same }, "Z", "r")["start"], json!({ "date": "2026-12-28", "dateTime": null }));
        assert!(Wish { guests: vec!["Laura".into()], ..wish.clone() }.lacks().unwrap().contains("Laura") && Wish { end: wish.start, ..wish }.lacks().is_some());
    }

    #[test]
    fn a_move_says_only_when() {
        let guest = |address: &str, is_me| Guest { address: address.into(), said: Answer::Yes, is_me, ..Guest::default() };
        let event = Event {
            title: "Boats".into(), start: 1_800_000_000, end: 1_800_003_600, about: "Bring the plan".into(), place: "Room 2".into(), call: "https://meet.google.com/abc".into(), series: "s".into(), is_mine: true,
            guests: vec![guest("me@home.example", true), guest("laura@boats.example", false)], ..Event::default()
        };
        let moved = body(&Wish { start: event.start + 1_800, end: event.end + 1_800, ..Wish::of(&event) }, "Australia/Melbourne", "x");
        let said: Vec<&String> = moved.as_object().unwrap().keys().collect();
        assert_eq!(said, ["end", "start", "summary"], "nobody loses what they have answered, and nothing else is written anew");
        assert_eq!(moved["start"]["dateTime"], format!("{}:00", clock::written(1_800_001_800)));
    }
}
