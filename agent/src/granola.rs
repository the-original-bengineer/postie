//! Granola, which notes down what is said in the meetings of the person. They sign in once in their browser, and from then on this looks up the notes of one meeting at a time, when the person asks for that. It speaks MCP
//! with Granola's own server, as any agent does. That server also has tools that change and share notes. None of them has a call here.
use std::fmt::Write as _;
use std::time::Duration;

use engine::google::{Code, Door};
use engine::sync::{Method, Reply};
use engine::when;
use engine::worker::Request;
use serde_json::{Value, json};

use crate::brief::Meeting;
use crate::clock;
use crate::recap::Notes;

pub const NAME: &str = "Granola";
const SERVER: &str = "https://mcp.granola.ai";
const VERSION: &str = "2025-06-18";
/// The notes of a meeting begin so long before it at most, and so long after its start.
const EARLY: u32 = 30 * 60;
const LATE: u32 = 20 * 60;
/// So long no answer means that there is none.
const PATIENCE: Duration = Duration::from_secs(90);

/// Why something did not work.
#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    Away,
    /// The person has to connect again.
    SignIn,
    /// It was asked too often.
    Busy,
    Other(String),
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, out: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Away => write!(out, "Granola could not be reached. Look at the internet connection of this Mac."),
            Self::SignIn => write!(out, "Granola wants you to connect it again, in Settings, General, Meeting Notes."),
            Self::Busy => write!(out, "Granola was asked too often. Try again in a while."),
            Self::Other(why) => write!(out, "Granola said no: {why}"),
        }
    }
}

type Result<T> = std::result::Result<T, Trouble>;

/// An answer, with the name that the server gives to this conversation, if it gives one.
pub type Told = (Reply, String);
/// Carries a request, and hands over what comes back.
pub type Carry = Box<dyn Fn(Request, Box<dyn FnOnce(Reply, String) + Send>)>;

/// What stays on this Mac so that the person need not sign in again.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Key {
    client: String,
    /// Where new tokens come from.
    door: String,
    refresh: String,
    token: String,
    /// When the token ends.
    end: u32,
}

impl Key {
    pub fn read(text: &str) -> Option<Self> {
        let one: Value = serde_json::from_str(text).ok()?;
        let word = |name: &str| one[name].as_str().map(String::from);
        Some(Self { client: word("client")?, door: word("door").filter(|door| is_safe(door))?, refresh: word("refresh")?, token: word("token")?, end: one["end"].as_u64().and_then(|end| u32::try_from(end).ok())? })
    }

    pub fn written(&self) -> String {
        json!({ "client": self.client, "door": self.door, "refresh": self.refresh, "token": self.token, "end": self.end }).to_string()
    }
}

/// Where the person signs in, and as whom this app does.
pub struct Entry {
    client: String,
    door: String,
}

/// One meeting that Granola has notes of.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Listed {
    pub id: String,
    pub title: String,
    /// As Granola writes it, and when that is by the clock here.
    pub date: String,
    pub start: Option<u32>,
    pub people: Vec<String>,
}

/// What there is for a meeting.
#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    /// These are its notes.
    One(Listed),
    /// It could be one of these, which only the person can say.
    Several(Vec<Listed>),
    Nothing,
}

pub struct Line {
    server: String,
    carry: Carry,
    pub key: Key,
    session: String,
    has_begun: bool,
    count: u32,
}

/// Keys go only over a safe line, or to this Mac itself in a trial.
fn is_safe(address: &str) -> bool {
    address.starts_with("https://") || cfg!(test) && address.starts_with("http://127.0.0.1")
}

fn form(pairs: &[(&str, &str)]) -> String {
    pairs.iter().fold(String::new(), |mut out, (name, value)| {
        let _ = write!(out, "{}{name}=", if out.is_empty() { "" } else { "&" });
        for byte in value.bytes() {
            let _ = if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) { write!(out, "{}", byte as char) } else { write!(out, "%{byte:02X}") };
        }
        out
    })
}

fn other(why: impl Into<String>) -> Trouble {
    Trouble::Other(why.into())
}

impl Line {
    pub fn new(key: Key, carry: Carry) -> Self {
        Self::at(SERVER, key, carry)
    }

    fn at(server: &str, key: Key, carry: Carry) -> Self {
        Self { server: server.into(), carry, key, session: String::new(), has_begun: false, count: 0 }
    }

    fn place(&self) -> String {
        format!("{}/mcp", self.server)
    }

    fn carry(&self, request: Request) -> Told {
        let (tell, told) = std::sync::mpsc::channel();
        (self.carry)(request, Box::new(move |reply, session| _ = tell.send((reply, session))));
        told.recv_timeout(PATIENCE).unwrap_or((Reply::Lost, String::new()))
    }

    fn json(&self, method: Method, url: String, body: Option<&Value>) -> Result<Value> {
        let request = Request { method, url, token: String::new(), kind: "application/json", body: body.map(|body| body.to_string().into_bytes()), more: vec![("Accept", "application/json".into())] };
        match self.carry(request).0 {
            Reply::Answer(200..=299, body) => serde_json::from_slice(&body).map_err(|_| other("its answer cannot be read.")),
            Reply::Answer(429, _) => Err(Trouble::Busy),
            Reply::Answer(code, body) => Err(other(why(code, &body))),
            _ => Err(Trouble::Away),
        }
    }

    /// Finds the page on which the person signs in, says there who this app is, and has the browser come back to `door`.
    pub fn enter(&self, door: &mut Door) -> Result<Entry> {
        // The server says who signs people in for it. Where it does not, it does so itself.
        let own = self.json(Method::Get, format!("{}/.well-known/oauth-protected-resource", self.server), None).ok();
        let issuer = own.as_ref().and_then(|own| own["authorization_servers"][0].as_str()).unwrap_or(&self.server).trim_end_matches('/').to_string();
        if !is_safe(&issuer) {
            return Err(other("its sign-in is not on a safe line."));
        }
        // What belongs to a longer address stands before that path.
        let from = issuer.find("://").map_or(0, |at| at + 3);
        let (host, path) = issuer[from..].find('/').map_or((&*issuer, ""), |at| issuer.split_at(from + at));
        let about = self.json(Method::Get, format!("{host}/.well-known/oauth-authorization-server{path}"), None)?;
        let place = |name: &str| about[name].as_str().filter(|address| is_safe(address)).map(String::from).ok_or_else(|| other("its sign-in has changed. Look for a newer version of Mailwoot."));
        let (page, token, register) = (place("authorization_endpoint")?, place("token_endpoint")?, place("registration_endpoint")?);
        let me = self.json(Method::Post, register, Some(&json!({
            "client_name": "Mailwoot", "redirect_uris": [door.address()], "grant_types": ["authorization_code", "refresh_token"], "response_types": ["code"], "token_endpoint_auth_method": "none",
        })))?;
        let client = me["client_id"].as_str().ok_or_else(|| other("it did not let this app in."))?.to_string();
        let place = self.place();
        let mut asked = vec![("client_id", &*client), ("response_type", "code"), ("resource", &*place)];
        // Without this one some services give a key for an hour only.
        let scopes = |all: &Value| all["scopes_supported"].as_array().into_iter().flatten().filter_map(Value::as_str).map(String::from).collect::<Vec<_>>();
        let mut wanted = own.as_ref().map(&scopes).unwrap_or_default();
        if scopes(&about).iter().any(|scope| scope == "offline_access") && !wanted.iter().any(|scope| scope == "offline_access") {
            wanted.push("offline_access".into());
        }
        let wanted = wanted.join(" ");
        if !wanted.is_empty() {
            asked.push(("scope", &wanted));
        }
        door.lead(&page, &asked);
        Ok(Entry { client, door: token })
    }

    /// Takes what the browser brought.
    pub fn exchange(&mut self, entry: &Entry, code: &Code) -> Result<()> {
        self.key = Key { client: entry.client.clone(), door: entry.door.clone(), ..Key::default() };
        self.token(&[("grant_type", "authorization_code"), ("code", code.code()), ("code_verifier", code.verifier()), ("redirect_uri", code.door())])
    }

    fn token(&mut self, asked: &[(&str, &str)]) -> Result<()> {
        let place = self.place();
        let body = form(&[asked, &[("client_id", &self.key.client), ("resource", &place)]].concat());
        let request = Request { method: Method::Post, url: self.key.door.clone(), token: String::new(), kind: "application/x-www-form-urlencoded", body: Some(body.into_bytes()), more: vec![("Accept", "application/json".into())] };
        let given: Value = match self.carry(request).0 {
            Reply::Answer(200..=299, body) => serde_json::from_slice(&body).map_err(|_| other("its answer cannot be read."))?,
            Reply::Answer(429, _) => return Err(Trouble::Busy),
            Reply::Answer(400..=499, _) => return Err(Trouble::SignIn),
            Reply::Answer(code, body) => return Err(other(why(code, &body))),
            _ => return Err(Trouble::Away),
        };
        self.key.token = given["access_token"].as_str().filter(|token| !token.is_empty()).ok_or(Trouble::SignIn)?.into();
        // Each key that stays may be good for one time only, and then a new one comes with the answer.
        if let Some(refresh) = given["refresh_token"].as_str() {
            self.key.refresh = refresh.into();
        }
        let long = given["expires_in"].as_u64().and_then(|long| u32::try_from(long).ok()).unwrap_or(3_600);
        self.key.end = when::now().saturating_add(long.saturating_sub(60));
        Ok(())
    }

    fn renew(&mut self) -> Result<()> {
        if self.key.refresh.is_empty() {
            return Err(Trouble::SignIn);
        }
        let key = self.key.refresh.clone();
        self.token(&[("grant_type", "refresh_token"), ("refresh_token", &key)])
    }

    /// One message to the server, and its answer to that.
    fn say(&mut self, method: &str, params: Value, wants_answer: bool) -> Result<Value> {
        self.count += 1;
        let mut message = json!({ "jsonrpc": "2.0", "method": method, "params": params });
        if wants_answer {
            message["id"] = self.count.into();
        }
        let mut more = vec![("Accept", "application/json, text/event-stream".to_string())];
        if method != "initialize" {
            more.push(("MCP-Protocol-Version", VERSION.into()));
        }
        if !self.session.is_empty() {
            more.push(("Mcp-Session-Id", self.session.clone()));
        }
        let request = Request { method: Method::Post, url: self.place(), token: self.key.token.clone(), kind: "application/json", body: Some(message.to_string().into_bytes()), more };
        let (reply, session) = self.carry(request);
        if !session.is_empty() {
            self.session = session;
        }
        match reply {
            Reply::Answer(200..=299, _) if !wants_answer => Ok(Value::Null),
            Reply::Answer(200..=299, body) => {
                let answer = heard(&body, self.count).ok_or_else(|| other("its answer cannot be read."))?;
                match answer["error"]["message"].as_str() {
                    Some(why) => Err(other(short(why))),
                    None => Ok(answer["result"].clone()),
                }
            }
            Reply::Answer(401, _) => Err(Trouble::SignIn),
            Reply::Answer(429, _) => Err(Trouble::Busy),
            Reply::Answer(code, body) => Err(other(why(code, &body))),
            _ => Err(Trouble::Away),
        }
    }

    fn begin(&mut self) -> Result<()> {
        if self.has_begun {
            return Ok(());
        }
        self.say("initialize", json!({ "protocolVersion": VERSION, "capabilities": {}, "clientInfo": { "name": "Mailwoot", "version": env!("CARGO_PKG_VERSION") } }), true)?;
        self.say("notifications/initialized", json!({}), false)?;
        self.has_begun = true;
        Ok(())
    }

    /// The words that one of Granola's tools gives. Only the two below are ever asked for, and both only read.
    fn call(&mut self, tool: &str, given: Value) -> Result<String> {
        let mut is_new = false;
        if self.key.token.is_empty() || self.key.end <= when::now() {
            self.renew()?;
            is_new = true;
        }
        let mut done = self.begin().and_then(|()| self.say("tools/call", json!({ "name": tool, "arguments": given }), true));
        // A key can end before its time.
        if done == Err(Trouble::SignIn) && !is_new {
            self.renew()?;
            (self.has_begun, self.session) = (false, String::new());
            done = self.begin().and_then(|()| self.say("tools/call", json!({ "name": tool, "arguments": given }), true));
        }
        let done = done?;
        let words: Vec<&str> = done["content"].as_array().into_iter().flatten().filter(|part| part["type"] == "text").filter_map(|part| part["text"].as_str()).collect();
        let words = words.join("\n");
        if done["isError"] == true {
            return Err(if words.to_lowercase().contains("rate limit") { Trouble::Busy } else { other(short(&words)) });
        }
        Ok(words)
    }

    /// Looks for the notes of this meeting among those of the days around it.
    pub fn find(&mut self, meeting: &Meeting) -> Result<Found> {
        let day = |time: u32| clock::written(time)[..10].to_string();
        let text = self.call("list_meetings", json!({ "time_range": "custom", "custom_start": day(when::midnight(meeting.start, 1)), "custom_end": day(when::midnight(meeting.start, -1)) }))?;
        let all = listed(&text);
        if all.is_empty() && !text.contains("<meetings_data") && !text.to_lowercase().contains("no meeting") {
            return Err(other("it lists meetings in a way that this version of Mailwoot does not know."));
        }
        Ok(among(meeting, all))
    }

    /// The summary of these notes. What the person typed for themselves in Granola is left there, because it may not be meant for the others.
    pub fn notes(&mut self, one: &Listed) -> Result<Option<Notes>> {
        let text = self.call("get_meetings", json!({ "meeting_ids": [one.id] }))?;
        Ok(summary(&text, &one.id).map(|text| Notes { source: NAME.into(), title: one.title.clone(), text }))
    }
}

/// A few words of what a server says, for the person.
fn short(text: &str) -> String {
    let line = crate::brief::tidy(text);
    if line.is_empty() { "it gave no reason.".into() } else { line }
}

fn why(code: u16, body: &[u8]) -> String {
    let said: Value = serde_json::from_slice(body).unwrap_or_default();
    let words = [&said["error_description"], &said["error"]["message"], &said["message"], &said["error"]].into_iter().find_map(Value::as_str);
    words.map_or(format!("error {code}."), short)
}

/// The answer with this number, which comes as it is or as one of several events.
fn heard(body: &[u8], id: u32) -> Option<Value> {
    if let Ok(answer) = serde_json::from_slice::<Value>(body) {
        return Some(answer);
    }
    let text = std::str::from_utf8(body).ok()?.replace("\r\n", "\n");
    text.split("\n\n").find_map(|event| {
        let data: Vec<&str> = event.lines().filter_map(|line| line.strip_prefix("data:")).map(|line| line.strip_prefix(' ').unwrap_or(line)).collect();
        serde_json::from_str::<Value>(&data.join("\n")).ok().filter(|answer| answer["id"] == id)
    })
}

fn decoded(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#39;", "'").replace("&amp;", "&")
}

/// What stands behind this name in the head of an element. A title can have quotation marks of its own, so the value ends where another name or the end follows.
fn attribute(head: &str, name: &str) -> Option<String> {
    let begins = format!(" {name}=\"");
    let value = &head[head.find(&begins)? + begins.len()..];
    let ends = |rest: &str| {
        let rest = rest.trim_start();
        rest.is_empty() || rest == "/" || rest.split_once("=\"").is_some_and(|(name, _)| !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)))
    };
    let end = value.match_indices('"').map(|(at, _)| at).find(|at| ends(&value[at + 1..]))?;
    Some(decoded(&value[..end]))
}

/// The meetings in an answer, each with its head and what stands in it.
fn elements(text: &str) -> Vec<(&str, &str)> {
    let mut all = vec![];
    let mut rest = text;
    while let Some(at) = rest.find("<meeting ") {
        rest = &rest[at + "<meeting".len()..];
        // The head ends right behind a value. A ">" in a title stands behind something else.
        let Some(end) = rest.match_indices('>').map(|(at, _)| at).find(|at| rest[..*at].ends_with(['"', '/'])) else { break };
        let next = rest[end..].find("<meeting ").map_or(rest.len(), |at| end + at);
        all.push((&rest[..end], &rest[end + 1..next]));
        rest = &rest[next..];
    }
    all
}

/// The addresses in a text, in small letters.
fn addresses(text: &str) -> Vec<String> {
    text.split(|c: char| c.is_whitespace() || "<>,;()\"".contains(c)).filter(|word| engine::compose::is_address(word)).map(str::to_lowercase).collect()
}

fn listed(text: &str) -> Vec<Listed> {
    elements(text).into_iter().filter_map(|(head, body)| {
        let date = attribute(head, "date").unwrap_or_default();
        Some(Listed { id: attribute(head, "id").filter(|id| !id.is_empty())?, title: attribute(head, "title").unwrap_or_default(), start: moment(&date), date, people: addresses(&decoded(body)) })
    }).collect()
}

/// "Feb 4, 2026 7:30 PM" by the clock of this Mac, or a moment as machines write it.
fn moment(text: &str) -> Option<u32> {
    if let Some(moment) = agenda::line::moment(text) {
        return Some(moment);
    }
    const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let words: Vec<String> = text.split(|c: char| c.is_whitespace() || c == ',').filter(|word| !word.is_empty() && !word.eq_ignore_ascii_case("at")).map(str::to_lowercase).collect();
    let [month, day, year, time, rest @ ..] = &*words else { return None };
    let month = MONTHS.iter().position(|one| month.starts_with(one))? + 1;
    let (day, year): (u32, u32) = (day.parse().ok()?, year.parse().ok()?);
    let half = ["am", "pm"].into_iter().find(|half| time.ends_with(half) || rest.first().is_some_and(|word| word == half));
    let (hour, minute) = time.trim_end_matches(['a', 'p', 'm']).split_once(':')?;
    let (hour, minute): (u32, u32) = (hour.parse().ok()?, minute.get(..2)?.parse().ok()?);
    let hour = match half { Some("pm") => hour % 12 + 12, Some(_) => hour % 12, None => hour };
    clock::read(&format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}"))
}

fn words(title: &str) -> Vec<String> {
    title.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(String::from).collect()
}

/// Which of these are the notes of the meeting. A summary that goes to the wrong people cannot be taken back, so the time alone is not enough: the title or somebody who was there has to be the same as well.
fn among(meeting: &Meeting, all: Vec<Listed>) -> Found {
    let is_near = |start: u32| start.saturating_add(EARLY) >= meeting.start && start <= meeting.start.saturating_add(LATE);
    // Granola does not say whether its times are those of the person or of Greenwich.
    let near = |one: &Listed| one.start.is_none_or(|start| is_near(start) || u32::try_from(i64::from(start) + i64::from(when::offset(start))).is_ok_and(is_near));
    let close: Vec<Listed> = all.into_iter().filter(near).collect();
    let title = words(&meeting.title);
    let is_same = |one: &Listed| one.start.is_some() && (!title.is_empty() && words(&one.title) == title || one.people.iter().any(|who| meeting.guests.iter().any(|guest| guest.1.eq_ignore_ascii_case(who))));
    let mut same = close.iter().filter(|one| is_same(one));
    match (same.next(), same.next()) {
        (Some(one), None) => Found::One(one.clone()),
        _ if close.is_empty() => Found::Nothing,
        _ => Found::Several(close),
    }
}

/// What the summary of this meeting says. `None` while Granola has not written one yet.
fn summary(text: &str, id: &str) -> Option<String> {
    let begin = text.find("<meeting ")?;
    let whole = elements(text);
    // Only one was asked for. The words in it could look like another one, and then the first is meant.
    if attribute(whole.first()?.0, "id")? != id {
        return None;
    }
    let body = &text[begin..];
    let from = body.find("<summary>")? + "<summary>".len();
    let till = from + body[from..].find("</summary>")?;
    let words = decoded(body[from..till].trim());
    (words.chars().any(char::is_alphanumeric) && !words.eq_ignore_ascii_case("no summary")).then_some(words)
}

impl Listed {
    /// How the person knows it again, with the time as Granola writes it.
    pub fn shown(&self) -> String {
        let title = crate::brief::tidy(&self.title);
        [if title.is_empty() { "No title" } else { &title }, &crate::brief::tidy(&self.date)].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read as _, Write as _};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, Mutex};

    const LIST: &str = r#"<meetings_data from="Jan 11, 2027" to="Jan 13, 2027" count="3">
<meeting id="one" title="Sizes &amp; "colour" > round 2" date="Jan 12, 2027 2:02 PM">
    <known_participants>
    Ben (note creator) from Northlane <ben@northlane.example>, Laura Webb from Post <Laura@post.example>
    </known_participants>
</meeting>
<meeting id="two" title="" date="Jan 12, 2027 2:10 PM">
    <known_participants>Ben (note creator) <ben@northlane.example></known_participants>
</meeting>
<meeting id="three" title="Weekly" date="Jan 12, 2027 5:00 PM"></meeting>
</meetings_data>"#;

    fn meeting(title: &str, guest: &str, start: &str) -> Meeting {
        Meeting { title: title.into(), start: clock::read(start).unwrap(), guests: vec![(String::new(), guest.into())], ..Meeting::default() }
    }

    #[test]
    fn reads_what_granola_lists() {
        let all = listed(LIST);
        assert_eq!(all.iter().map(|one| (&*one.id, &*one.title)).collect::<Vec<_>>(), [("one", "Sizes & \"colour\" > round 2"), ("two", ""), ("three", "Weekly")]);
        assert_eq!(all[0].people, ["ben@northlane.example", "laura@post.example"]);
        assert_eq!((all[0].start, all[2].start), (clock::read("2027-01-12T14:02"), clock::read("2027-01-12T17:00")));
        assert_eq!((all[0].shown(), all[1].shown()), ("Sizes & \"colour\" > round 2, Jan 12, 2027 2:02 PM".into(), "No title, Jan 12, 2027 2:10 PM".into()));
        assert!(listed("").is_empty() && listed("<meeting id=\"x").is_empty() && listed("<meeting title=\"x\" date=\"\"></meeting>").is_empty());
    }

    #[test]
    fn reads_the_time_in_each_way() {
        let noon = clock::read("2027-01-12T12:30");
        for text in ["Jan 12, 2027 12:30 PM", "January 12, 2027 at 12:30\u{202f}PM", "Jan 12, 2027, 12:30", "Jan 12, 2027 12:30pm GMT+11"] {
            assert_eq!(moment(text), noon, "{text}");
        }
        assert_eq!(moment("Jan 12, 2027 12:05 AM"), clock::read("2027-01-12T00:05"));
        assert_eq!(moment("2027-01-12T12:30:00Z"), Some(1_799_757_000));
        for text in ["", "yesterday", "Jan 12, 2027", "Foo 12, 2027 1:00 PM", "Feb 31, 2027 1:00 PM", "Jan 12, 2027 1:0\u{e4} PM"] {
            assert_eq!(moment(text), None, "{text}");
        }
    }

    #[test]
    fn never_takes_the_notes_of_others() {
        let found = |one: &Meeting| match among(one, listed(LIST)) {
            Found::One(one) => one.id,
            Found::Several(all) => all.iter().map(|one| &*one.id).collect::<Vec<_>>().join(" "),
            Found::Nothing => "-".into(),
        };
        // Somebody who was there, or the same title.
        assert_eq!(found(&meeting("Call", "laura@post.example", "2027-01-12T14:00")), "one");
        assert_eq!(found(&meeting("sizes & colour: round 2", "tom@other.example", "2027-01-12T14:00")), "one");
        // The same hour alone says nothing about whose notes they are, also where there is only one.
        assert_eq!(found(&meeting("Contract", "tom@other.example", "2027-01-12T14:00")), "one two");
        assert_eq!(found(&meeting("Contract", "tom@other.example", "2027-01-12T17:00")), "three");
        assert!(matches!(among(&meeting("Contract", "tom@other.example", "2027-01-12T17:00"), listed(LIST)), Found::Several(_)));
        // The same people at another hour had another meeting.
        assert_eq!(found(&meeting("Sizes", "laura@post.example", "2027-01-12T10:00")), "-");
        // Two that fit are a question for the person.
        let twice = format!("{LIST}{}", LIST.replace("\"one\"", "\"four\""));
        assert!(matches!(among(&meeting("Call", "laura@post.example", "2027-01-12T14:00"), listed(&twice)), Found::Several(all) if all.len() == 4));
        // Without a title of its own a meeting is not the same as another one without.
        assert!(matches!(among(&meeting("", "tom@other.example", "2027-01-12T14:00"), listed(LIST)), Found::Several(_)));
    }

    #[test]
    fn takes_the_summary_and_nothing_private() {
        let text = "<meetings_data count=\"1\"><meeting id=\"one\" title=\"a\" date=\"\"><private_notes>They seem unsure</private_notes><summary>\n### Next\n- Tom &amp; Ana <meeting id=\"x\"></summary></meeting></meetings_data>";
        assert_eq!(summary(text, "one").as_deref(), Some("### Next\n- Tom & Ana <meeting id=\"x\">"));
        assert_eq!(summary(text, "two"), None);
        assert_eq!(summary("<meeting id=\"one\" title=\"\" date=\"\"><private_notes>Hm</private_notes></meeting>", "one"), None);
        assert_eq!(summary("<meeting id=\"one\" title=\"\" date=\"\"><summary> </summary></meeting>", "one"), None);
    }

    #[test]
    fn finds_the_answer_among_events() {
        assert_eq!(heard(br#"{"id":4,"result":1}"#, 4).unwrap()["result"], 1);
        let events = b"event: message\r\ndata: {\"method\":\"notifications/progress\"}\r\n\r\n: still here\r\n\r\ndata: {\"id\":4,\r\ndata: \"result\":2}\r\n\r\n";
        assert_eq!(heard(events, 4).unwrap()["result"], 2);
        assert!(heard(events, 5).is_none() && heard(b"<html>", 1).is_none());
    }

    /// Takes the requests as the network of macOS does, over plain HTTP to this computer.
    fn carry() -> Carry {
        Box::new(|request: Request, done| {
            let (host, path) = request.url.strip_prefix("http://").unwrap().split_once('/').unwrap();
            let mut line = TcpStream::connect(host).unwrap();
            let body = request.body.unwrap_or_default();
            let mut head = format!("{} /{path} HTTP/1.1\r\nHost: {host}\r\nContent-Length: {}\r\nConnection: close\r\n", if request.method == Method::Get { "GET" } else { "POST" }, body.len());
            if !request.token.is_empty() { head += &format!("Authorization: Bearer {}\r\n", request.token); }
            request.more.iter().for_each(|(name, value)| head += &format!("{name}: {value}\r\n"));
            line.write_all(&[head.as_bytes(), b"\r\n", &body].concat()).unwrap();
            let mut answer = String::new();
            line.read_to_string(&mut answer).unwrap();
            let (head, body) = answer.split_once("\r\n\r\n").unwrap();
            let session = head.lines().find_map(|one| one.strip_prefix("Mcp-Session-Id: ")).unwrap_or_default().to_string();
            done(Reply::Answer(head[9..12].parse().unwrap(), body.as_bytes().to_vec()), session);
        })
    }

    /// A Granola of our own: it signs in, wants its session named, and ends the first key early.
    fn granola() -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let (server, seen) = (format!("http://{}", listener.local_addr().unwrap()), Arc::new(Mutex::new(vec![])));
        let (home, log) = (server.clone(), seen.clone());
        std::thread::spawn(move || for line in listener.incoming() {
            let mut line = line.unwrap();
            let (mut asked, mut part) = (vec![], [0; 4096]);
            let (head, body) = loop {
                let count = line.read(&mut part).unwrap();
                asked.extend(&part[..count]);
                let text = String::from_utf8_lossy(&asked).into_owned();
                let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
                let long: usize = head.lines().find_map(|one| one.strip_prefix("Content-Length: ")).unwrap().parse().unwrap();
                if body.len() >= long { break (head.to_string(), body.to_string()); }
            };
            let path = head.split(' ').nth(1).unwrap().to_string();
            let json: Value = serde_json::from_str(&body).unwrap_or_default();
            let what = if path == "/mcp" { json["params"]["name"].as_str().or(json["method"].as_str()).unwrap().to_string() } else { path.clone() };
            log.lock().unwrap().push(format!("{what} {body}"));
            let words = |text: &str| format!("event: message\ndata: {}\n\n", json!({ "jsonrpc": "2.0", "id": json["id"], "result": { "content": [{ "type": "text", "text": text }] } }));
            let has = |name: &str| head.contains(name);
            let (code, more, answer) = match &*what {
                "/.well-known/oauth-protected-resource" => (200, "", json!({ "authorization_servers": [format!("{home}/auth")], "scopes_supported": ["notes"] }).to_string()),
                "/.well-known/oauth-authorization-server/auth" => (200, "", json!({
                    "authorization_endpoint": format!("{home}/page"), "token_endpoint": format!("{home}/token"), "registration_endpoint": format!("{home}/register"), "scopes_supported": ["notes", "offline_access"],
                }).to_string()),
                "/register" => (201, "", json!({ "client_id": "us" }).to_string()),
                "/token" if body.contains("refresh_token=again-1") => (200, "", json!({ "access_token": "second", "refresh_token": "again-2", "expires_in": 3600 }).to_string()),
                "/token" if body.contains("code=4%2F0") => (200, "", json!({ "access_token": "first", "refresh_token": "again-1", "expires_in": 3600 }).to_string()),
                "/token" => (400, "", json!({ "error": "invalid_grant" }).to_string()),
                _ if !has("Bearer second") => (401, "", String::new()),
                "initialize" => (200, "Mcp-Session-Id: s-7\r\n", json!({ "jsonrpc": "2.0", "id": json["id"], "result": {} }).to_string()),
                _ if !has("Mcp-Session-Id: s-7") || !has("MCP-Protocol-Version: ") => (400, "", String::new()),
                "notifications/initialized" => (202, "", String::new()),
                "list_meetings" => (200, "", words(LIST)),
                "get_meetings" => (200, "", words(&LIST.replace("</known_participants>\n</meeting>\n<meeting id=\"two\"", "</known_participants><private_notes>Hm</private_notes><summary>- 3.2 m</summary></meeting><meeting id=\"two\""))),
                _ => (404, "", String::new()),
            };
            write!(line, "HTTP/1.1 {code} X\r\n{more}Content-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len()).unwrap();
        });
        (server, seen)
    }

    #[test]
    fn signs_in_and_brings_the_notes() {
        let (server, seen) = granola();
        let mut line = Line::at(&server, Key::default(), carry());
        let mut door = Door::ajar(&[7; 48], |_| [0; 32]).unwrap();
        let entry = line.enter(&mut door).unwrap();
        assert!(door.page.starts_with(&format!("{server}/page?client_id=us&response_type=code&resource=")) && door.page.contains("&scope=notes%20offline_access&redirect_uri=http%3A%2F%2F127.0.0.1%3A"), "{}", door.page);
        let state = door.page.split("&state=").nth(1).unwrap().split('&').next().unwrap().to_string();
        let home = door.address().strip_prefix("http://").unwrap().to_string();
        assert!(seen.lock().unwrap().iter().any(|one| one.starts_with("/register") && one.contains(&home)));
        let browser = std::thread::spawn(move || {
            let mut line = TcpStream::connect(home.split('/').next().unwrap()).unwrap();
            write!(line, "GET /?state={state}&code=4%2F0 HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
            _ = line.read_to_string(&mut String::new());
        });
        let code = door.wait().unwrap().unwrap();
        browser.join().unwrap();
        line.exchange(&entry, &code).unwrap();
        assert!(seen.lock().unwrap().iter().any(|one| one.starts_with("/token") && one.contains("&code_verifier=") && one.contains("&client_id=us&resource=")));
        assert_eq!(Key::read(&line.key.written()), Some(line.key.clone()));

        // The first key has ended before its time, and the next one is asked for without the person.
        let Found::One(one) = line.find(&meeting("Call", "laura@post.example", "2027-01-12T14:00")).unwrap() else { panic!() };
        assert_eq!((&*line.key.token, &*line.key.refresh), ("second", "again-2"));
        assert_eq!(line.notes(&one).unwrap(), Some(Notes { source: NAME.into(), title: one.title.clone(), text: "- 3.2 m".into() }));
        let asked: Vec<String> = seen.lock().unwrap().iter().filter(|one| one.starts_with("list_meetings") || one.starts_with("get_meetings")).cloned().collect();
        assert!(asked.len() == 2 && asked[0].contains(r#""custom_start":"2027-01-11""#) && asked[0].contains(r#""custom_end":"2027-01-13""#) && asked[1].contains(r#"["one"]"#), "{asked:?}");

        // A key that nobody takes any more ends in a word to the person, and not in a loop.
        line.key.end = 0;
        assert_eq!(line.find(&Meeting { start: 1_000_000, ..Meeting::default() }), Err(Trouble::SignIn));
    }

    #[test]
    fn keeps_no_key_for_an_unsafe_place() {
        let key = Key { client: "a".into(), door: "http://elsewhere.example/token".into(), ..Key::default() };
        assert_eq!(Key::read(&key.written()), None);
        assert!(Key::read("").is_none() && Key::read("{}").is_none());
    }
}
