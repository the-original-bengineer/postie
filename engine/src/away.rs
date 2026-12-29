//! The answers that Google gives for somebody who is away. They are a setting of the account at Google, so they go out while this Mac sleeps, and
//! nothing here ever answers a mail by itself. To read the setting the key for mail is enough. To change it Google wants a yes of its own, which is
//! asked for when somebody turns this on for the first time.
use std::sync::mpsc::channel;
use std::time::Duration;

use serde_json::{Value, json};

use crate::google::{Code, Google, Token};
use crate::sync::{Method, Reply};
use crate::worker::{Done, Request};
use crate::{compose, rich, when};

/// Google has nothing smaller that lets an app change this.
pub const SCOPE: &str = "https://www.googleapis.com/auth/gmail.settings.basic";

/// What is set at Google.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Away {
    pub on: bool,
    /// Without one it begins at once.
    pub from: Option<u32>,
    /// The first moment that no longer counts. Without one it goes on until somebody ends it.
    pub till: Option<u32>,
    pub subject: String,
    pub html: String,
    pub only_contacts: bool,
    pub only_firm: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Off,
    /// It is set and begins then.
    Coming(u32),
    On(Option<u32>),
    /// It has ended by itself. Google still calls that one on.
    Over,
}

/// Why something did not work.
#[derive(Clone, Debug, PartialEq)]
pub enum Trouble {
    Unreached,
    /// The key is no longer good, or there is none.
    SignIn,
    /// The person has not allowed this on Google's page.
    Closed,
    /// The person has allowed it for this other account.
    Stranger(String),
    /// Somebody has changed it since, and this is what is there now.
    Changed(Box<Away>),
    Other(String),
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, out: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Self::Unreached => write!(out, "Google could not be reached. Look at the internet connection of this Mac and try again."),
            Self::SignIn => write!(out, "Google wants you to sign in again."),
            Self::Closed => write!(out, "Google\u{2019}s page was closed, or its box for your Gmail settings was left empty. Nothing has changed."),
            Self::Stranger(other) => write!(out, "You chose {other} on Google\u{2019}s page, which is another account. Nothing has changed. Try again and choose the right one."),
            Self::Changed(_) => write!(out, "It was changed in Gmail in the meantime. You see what is there now, so look at it before you change it."),
            Self::Other(why) => write!(out, "Google said no: {why}"),
        }
    }
}

type Result<T> = std::result::Result<T, Trouble>;

impl Away {
    /// As Google gives it. What it leaves out is off.
    pub fn read(given: &Value) -> Option<Self> {
        given.as_object()?;
        let time = |name: &str| match &given[name] {
            // Google writes long numbers as text, and thousandths of a second.
            Value::String(text) => text.parse::<u64>().ok(),
            other => other.as_u64(),
        }.filter(|time| *time > 0).and_then(|time| u32::try_from(time / 1000).ok());
        let text = |name: &str| given[name].as_str().unwrap_or_default().to_string();
        let plain = || rich::safe(&text("responseBodyPlainText")).replace("\r\n", "\n").replace('\n', "<br>");
        Some(Self {
            on: given["enableAutoReply"] == true, from: time("startTime"), till: time("endTime"), subject: text("responseSubject"),
            html: Some(text("responseBodyHtml")).filter(|html| !html.is_empty()).unwrap_or_else(plain),
            only_contacts: given["restrictToContacts"] == true, only_firm: given["restrictToDomain"] == true,
        })
    }

    /// As Google takes it, and always all of it: what is not named there would be gone.
    pub fn body(&self) -> Value {
        let mut body = json!({
            "enableAutoReply": self.on, "responseSubject": self.subject.trim(), "responseBodyHtml": self.html,
            "restrictToContacts": self.only_contacts, "restrictToDomain": self.only_firm,
        });
        for (name, time) in [("startTime", self.from), ("endTime", self.till)] {
            if let Some(time) = time {
                body[name] = (u64::from(time) * 1000).to_string().into();
            }
        }
        body
    }

    pub fn state(&self, now: u32) -> State {
        match (self.on, self.from, self.till) {
            (false, ..) => State::Off,
            (_, _, Some(till)) if till <= now => State::Over,
            (_, Some(from), _) if from > now => State::Coming(from),
            (_, _, till) => State::On(till),
        }
    }

    /// The last day that counts, as its midnight.
    pub fn last_day(&self) -> Option<u32> {
        self.till.map(|till| when::midnight(till.saturating_sub(1), 0))
    }

    pub fn is_blank(&self) -> bool {
        compose::plain(&self.html).trim().is_empty()
    }

    /// What is wrong with it before it can be turned on.
    pub fn lacks(&self, now: u32) -> Option<&'static str> {
        match (self.from, self.till) {
            _ if self.is_blank() => Some("Write what people should read while you are away."),
            (_, Some(till)) if till <= now => Some("The last day is over. Choose one that is still to come."),
            (Some(from), Some(till)) if till <= from => Some("The last day is before the first one."),
            _ => None,
        }
    }
}

/// "Friday, 9 January", with the year only where the day is more than half a year away. Around New Year nobody needs it.
pub fn named(day: u32, now: u32) -> String {
    when::on_which_day(day, if day.abs_diff(now) < 183 * 86_400 { day } else { now })
}

/// Words to begin with, which say when the person is back. Nobody is back on a Saturday or a Sunday.
pub fn suggestion(till: Option<u32>, now: u32, name: &str) -> String {
    let rest = till.map_or("I am out of the office at the moment and will answer when I am back.".into(), |till| {
        let mut back = when::midnight(till, 0);
        while matches!(when::weekday(back), 0 | 6) {
            back = when::midnight(back, -1);
        }
        format!("I am out of the office and back on {}. I will answer you then.", named(back, now))
    });
    let name = if name.trim().is_empty() { String::new() } else { format!("<div><br></div><div>{}</div>", rich::safe(name.trim())) };
    format!("<div>Thank you for your email. {rest}</div>{name}")
}

/// Speaks with Google about it, one call after the other. Whoever uses it waits, so not on the main thread.
pub struct Line<'a> {
    pub google: &'a Google,
    pub send: &'a dyn Fn(Request, Done),
}

impl Line<'_> {
    fn carry(&self, request: Request) -> Reply {
        let (tell, told) = channel();
        (self.send)(request, Box::new(move |reply| _ = tell.send(reply)));
        // The system ends a call by itself long before this.
        told.recv_timeout(Duration::from_secs(120)).unwrap_or(Reply::Lost)
    }

    /// Something that is good for an hour, for a key that stays.
    fn token(&self, key: &str) -> Result<String> {
        if key.is_empty() {
            return Err(Trouble::SignIn);
        }
        match self.carry(self.google.refresh(key)) {
            Reply::Answer(200, said) => serde_json::from_slice::<Token>(&said).map(|token| token.access_token).map_err(|trouble| Trouble::Other(trouble.to_string())),
            Reply::Answer(400 | 401, _) => Err(Trouble::SignIn),
            Reply::Answer(_, said) => Err(Trouble::Other(why(&said))),
            _ => Err(Trouble::Unreached),
        }
    }

    fn call(&self, token: &str, method: Method, path: &str, body: Option<Value>) -> Result<Value> {
        let url = format!("{}/gmail/v1/users/me/settings/{path}", self.google.api_uri);
        match self.carry(Request { method, url, token: token.into(), kind: "application/json", body: body.map(|body| body.to_string().into_bytes()), more: vec![] }) {
            Reply::Answer(200..=299, said) => serde_json::from_slice(&said).map_err(|_| Trouble::Other("its answer was incomplete.".into())),
            Reply::Answer(401, _) => Err(Trouble::SignIn),
            Reply::Answer(403, said) if ["SCOPE_INSUFFICIENT", "insufficientPermissions"].iter().any(|word| String::from_utf8_lossy(&said).contains(word)) => Err(Trouble::SignIn),
            Reply::Answer(_, said) => Err(Trouble::Other(why(&said))),
            _ => Err(Trouble::Unreached),
        }
    }

    fn now(&self, token: &str) -> Result<Away> {
        Away::read(&self.call(token, Method::Get, "vacation", None)?).ok_or_else(|| Trouble::Other("its answer was incomplete.".into()))
    }

    /// What is set now. The key for mail may do this.
    pub fn look(&self, key: &str) -> Result<Away> {
        self.now(&self.token(key)?)
    }

    /// Takes what the browser brought and gives the key that stays. The person can choose any of their accounts on Google's page, so it has to be this one.
    pub fn admit(&self, code: &Code, address: &str) -> Result<String> {
        let token = match self.carry(self.google.exchange(code)) {
            Reply::Answer(200, said) => serde_json::from_slice::<Token>(&said).map_err(|trouble| Trouble::Other(trouble.to_string()))?,
            Reply::Answer(_, said) => return Err(Trouble::Other(why(&said))),
            _ => return Err(Trouble::Unreached),
        };
        if !token.allows(SCOPE) || token.refresh_token.is_empty() {
            return Err(Trouble::Closed);
        }
        let all = self.call(&token.access_token, Method::Get, "sendAs", None)?;
        let own = all["sendAs"].as_array().into_iter().flatten().find(|one| one["isPrimary"] == true).and_then(|one| one["sendAsEmail"].as_str()).unwrap_or_default();
        match own {
            "" => Err(Trouble::Other("it did not say whose account this is.".into())),
            own if own.eq_ignore_ascii_case(address) => Ok(token.refresh_token),
            other => Err(Trouble::Stranger(other.into())),
        }
    }

    /// Sets it, but not over something that was set elsewhere since the person has looked. Gives what Google has afterwards.
    pub fn set(&self, key: &str, was: &Away, new: &Away) -> Result<Away> {
        let token = self.token(key)?;
        let there = self.now(&token)?;
        if there != *was {
            return Err(Trouble::Changed(there.into()));
        }
        let said = self.call(&token, Method::Put, "vacation", Some(new.body()));
        // An answer that got lost says nothing about what happened, so Google is asked what it has.
        if let Err(trouble) = said && trouble != Trouble::Unreached {
            return Err(trouble);
        }
        let there = self.now(&token)?;
        // It mends the HTML in its own way. The rest has to be what was asked for.
        let same = |one: &Away| (one.on, one.from, one.till, one.only_contacts, one.only_firm, one.is_blank());
        if same(&there) == same(new) { Ok(there) } else { Err(Trouble::Other("it did not keep the change. Look at it and try again.".into())) }
    }
}

fn why(said: &[u8]) -> String {
    let said: Value = serde_json::from_slice(said).unwrap_or_default();
    [&said["error"]["message"], &said["error_description"], &said["error"]].iter().find_map(|one| one.as_str()).unwrap_or("there was no reason.").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const DAY: u32 = 86_400;

    fn away() -> Away {
        Away { on: true, from: Some(1_800_000_000), till: Some(1_800_000_000 + 5 * DAY), subject: "Away".into(), html: "<div>Back soon</div>".into(), only_contacts: true, only_firm: false }
    }

    #[test]
    fn comes_back_from_google_as_it_went() {
        let body = away().body();
        assert_eq!((&body["startTime"], &body["enableAutoReply"], &body["restrictToContacts"]), (&json!("1800000000000"), &json!(true), &json!(true)));
        assert_eq!(Away::read(&body), Some(away()));
        // What is false or empty is not there at all.
        assert_eq!(Away::read(&json!({})), Some(Away::default()));
        assert_eq!(Away::read(&json!("no")), None);
        let open = Away { from: None, till: None, ..away() }.body();
        assert!(open["startTime"].is_null() && open["endTime"].is_null());
        assert_eq!(Away::read(&json!({ "responseBodyPlainText": "1 < 2\nBen" })).unwrap().html, "1 &lt; 2<br>Ben");
    }

    #[test]
    fn knows_whether_it_is_on() {
        let (one, from) = (away(), 1_800_000_000);
        assert_eq!(one.state(from - 1), State::Coming(from));
        assert_eq!((one.state(from), one.state(from + 5 * DAY - 1)), (State::On(one.till), State::On(one.till)));
        // Google goes on calling it on after its last day.
        assert_eq!(one.state(from + 5 * DAY), State::Over);
        assert_eq!(Away { on: false, ..away() }.state(from), State::Off);
        assert_eq!(Away { till: None, from: None, ..away() }.state(from), State::On(None));
    }

    #[test]
    fn the_last_day_counts_as_a_whole() {
        let first = when::midnight(1_800_000_000, 0);
        let one = Away { from: Some(first), till: Some(when::midnight(first, -3)), ..away() };
        assert_eq!(one.last_day(), Some(when::midnight(first, -2)));
        assert_eq!(one.lacks(first), None);
        assert!(one.lacks(when::midnight(first, -3)).is_some() && Away { html: "<div><br></div>".into(), ..one.clone() }.lacks(first).is_some());
        assert!(Away { from: one.till, ..one.clone() }.lacks(first).is_some());
        assert_eq!(Away { till: None, ..one }.lacks(first), None);
    }

    #[test]
    fn suggests_a_day_on_which_people_work() {
        // Whatever the clock of this computer is, the seven days from here on have one Saturday.
        let now = when::midnight(1_800_000_000, 0);
        for days in 0..7 {
            let till = when::midnight(now, -days);
            let words = compose::plain(&suggestion(Some(till), now, "Ben <x>"));
            assert!(!words.contains("Saturday") && !words.contains("Sunday") && words.trim_end().ends_with("Ben <x>"), "{words}");
            if !matches!(when::weekday(till), 0 | 6) {
                assert!(words.contains(&when::on_which_day(till, till)) && !words.contains("202"), "{words}");
            }
        }
        assert!(suggestion(None, now, " ").contains("when I am back"));
    }

    /// An invented Google that keeps the setting, and says what was asked of it.
    struct Fake {
        has: RefCell<Value>,
        asked: RefCell<Vec<String>>,
        /// The change is done, but its answer is lost.
        loses: bool,
        ignores: bool,
        owner: &'static str,
        scope: &'static str,
    }

    impl Fake {
        fn new(has: &Away) -> Self {
            Self { has: has.body().into(), asked: RefCell::default(), loses: false, ignores: false, owner: "me@x.example", scope: SCOPE }
        }

        fn say(&self, request: Request) -> Reply {
            let body = String::from_utf8(request.body.unwrap_or_default()).unwrap();
            let last = request.url.rsplit('/').next().unwrap_or_default().to_string();
            let is_put = matches!(request.method, Method::Put);
            self.asked.borrow_mut().push(if is_put { "put".into() } else { last.clone() });
            let good = |body: Value| Reply::Answer(200, body.to_string().into_bytes());
            match &*last {
                "t" if body.contains("old-key") => Reply::Answer(400, br#"{"error":"invalid_grant"}"#.to_vec()),
                "t" => good(json!({ "access_token": "a", "expires_in": 3599, "refresh_token": "new-key", "scope": self.scope })),
                "sendAs" => good(json!({ "sendAs": [{ "sendAsEmail": "other@x.example" }, { "sendAsEmail": self.owner, "isPrimary": true }] })),
                "vacation" if request.token != "a" => Reply::Answer(401, vec![]),
                "vacation" if is_put => {
                    if !self.ignores {
                        *self.has.borrow_mut() = serde_json::from_str(&body).unwrap();
                    }
                    if self.loses { Reply::Lost } else { good(self.has.borrow().clone()) }
                }
                "vacation" => good(self.has.borrow().clone()),
                _ => Reply::Answer(404, vec![]),
            }
        }

        fn with<T>(&self, then: impl FnOnce(&Line) -> T) -> T {
            let google: Google = serde_json::from_str(r#"{"client_id":"c","client_secret":"s","auth_uri":"https://login.example/a","token_uri":"https://login.example/t"}"#).unwrap();
            then(&Line { google: &google, send: &|request, done| done(self.say(request)) })
        }
    }

    #[test]
    fn turns_on_and_off_what_the_person_has_seen() {
        let (off, on) = (Away::default(), away());
        let google = Fake::new(&off);
        assert_eq!(google.with(|line| line.look("key")), Ok(off.clone()));
        assert_eq!(google.with(|line| line.set("key", &off, &on)), Ok(on.clone()));
        // Its words and days stay for the next time.
        let ended = Away { on: false, ..on.clone() };
        assert_eq!(google.with(|line| line.set("key", &on, &ended)), Ok(ended.clone()));
        assert_eq!(Away::read(&google.has.borrow()), Some(ended));
    }

    #[test]
    fn never_goes_over_what_was_set_elsewhere() {
        let google = Fake::new(&away());
        assert_eq!(google.with(|line| line.set("key", &Away::default(), &Away { html: "x".into(), ..away() })), Err(Trouble::Changed(away().into())));
        assert!(!google.asked.borrow().iter().any(|one| one == "put"));
    }

    #[test]
    fn a_lost_answer_is_looked_up() {
        let google = Fake { loses: true, ..Fake::new(&Away::default()) };
        assert_eq!(google.with(|line| line.set("key", &Away::default(), &away())), Ok(away()));
        assert_eq!(google.asked.borrow().iter().filter(|one| *one == "put").count(), 1);
        let google = Fake { loses: true, ignores: true, ..Fake::new(&Away::default()) };
        assert!(matches!(google.with(|line| line.set("key", &Away::default(), &away())), Err(Trouble::Other(_))));
    }

    #[test]
    fn an_ended_key_asks_for_a_new_one() {
        let google = Fake::new(&away());
        for key in ["", "old-key"] {
            assert_eq!(google.with(|line| line.look(key)), Err(Trouble::SignIn));
        }
        assert_eq!(*google.asked.borrow(), ["t"]);
    }

    #[test]
    fn takes_the_yes_only_from_this_account() {
        let google: Google = serde_json::from_str(r#"{"client_id":"c","client_secret":"s","auth_uri":"https://login.example/a","token_uri":"https://login.example/t"}"#).unwrap();
        let code = || {
            let door = google.door_to("me@x.example", &[SCOPE], &[7; 48], |_| [0; 32]).unwrap();
            let part = |name: &str| door.page.split(['?', '&']).find_map(|pair| pair.strip_prefix(name)).unwrap().replace("%3A", ":").replace("%2F", "/");
            let (to, state) = (part("redirect_uri="), part("state="));
            let browser = std::thread::spawn(move || {
                use std::io::{Read, Write};
                let mut browser = std::net::TcpStream::connect(to.strip_prefix("http://").unwrap()).unwrap();
                write!(browser, "GET /?state={state}&code=c HTTP/1.1\r\n\r\n").unwrap();
                browser.read_to_string(&mut String::new()).unwrap();
            });
            let code = door.wait().unwrap().unwrap();
            browser.join().unwrap();
            code
        };
        let ask = |fake: Fake| fake.with(|line| line.admit(&code(), "Me@x.example"));
        assert_eq!(ask(Fake::new(&away())), Ok("new-key".into()));
        assert_eq!(ask(Fake { owner: "you@x.example", ..Fake::new(&away()) }), Err(Trouble::Stranger("you@x.example".into())));
        assert_eq!(ask(Fake { scope: "openid", ..Fake::new(&away()) }), Err(Trouble::Closed));
    }
}
