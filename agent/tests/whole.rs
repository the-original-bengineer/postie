//! An agent at work, from its first message to the store and back: the real protocol, the real socket and the real engine, on invented mail.
//! Only the window is missing, and the mail service, so what would go there stays in the store.
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use agent::{App, Writer, door, talk};
use engine::changes::{Action, Undo};
use engine::compose::Origin;
use engine::index::{DRAFT, FLAGGED, GONE, INBOX, LIST, SENT, SPAM, TRASH, UNREAD};
use engine::outbox::Written;
use engine::place::Folder;
use engine::query::{Context, mails_without};
use engine::store::Store;
use engine::when;
use engine::words::Words;
use engine::worker::Paper;
use serde_json::{Value, json};

struct Fake {
    dir: PathBuf,
    open: AtomicBool,
    store: Mutex<Store>,
    undo: Mutex<Vec<Undo>>,
    drafts: Mutex<Vec<String>>,
    count: AtomicU32,
}

fn now() -> i64 {
    i64::from(when::now()) * 1000
}

impl App for Fake {
    fn is_open(&self) -> bool {
        self.open.load(Ordering::Relaxed)
    }

    fn find(&self, text: &str, account: Option<u16>) -> Option<Vec<u32>> {
        let store = self.store.lock().unwrap();
        let (index, words, now) = (store.load(false).ok()?, Words::open(&self.dir.join("words")).ok()?, when::now());
        let context = Context { now, offset: &when::offset, account, place: &|name| Folder::named(name).map(|folder| folder.filter(account, when::midnight(now, 0))) };
        Some(mails_without(GONE | TRASH | SPAM, text, &index, &words, &context, &|mail, body| store.read(mail, body).unwrap_or_default()))
    }

    fn act(&self, mails: &[u32], action: Action) -> bool {
        let mut store = self.store.lock().unwrap();
        let all: Vec<u32> = mails.iter().flat_map(|mail| store.conversation(*mail).unwrap()).map(|(mail, _)| mail).filter(|mail| mail.flags & (DRAFT | TRASH | SPAM) == 0).map(|mail| mail.id).collect();
        let (_, undo) = store.act(&all, action, now()).unwrap();
        if action != Action::Read {
            self.undo.lock().unwrap().push(undo);
        }
        true
    }

    fn undo(&self) -> bool {
        let Some(undo) = self.undo.lock().unwrap().pop() else { return false };
        self.store.lock().unwrap().undo(&undo, now()).unwrap();
        true
    }

    fn origin(&self, mail: u32) -> Option<Origin> {
        let head = self.store.lock().unwrap().head(mail).ok()?;
        Some(Origin { id: format!("<{mail}@origin.example>"), from: head.from, to: head.to, subject: head.subject, ..Origin::default() })
    }

    fn writer(&self, _: &str) -> Option<Writer> {
        Some(Writer { name: "Ben, of Northlane".into(), signature: "<div class=\"mailwoot_quote\"><br>Ben, Northlane</div>".into(), quotes: true, ..Writer::default() })
    }

    fn marker(&self, address: &str) -> String {
        format!("{}@{}", self.count.fetch_add(1, Ordering::Relaxed), address.split('@').nth(1).unwrap())
    }

    fn draft(&self, paper: Paper) -> bool {
        self.drafts.lock().unwrap().push(String::from_utf8(paper.raw.clone()).unwrap());
        let written = Written { account: paper.account, raw: &paper.raw, marker: &paper.marker, thread: paper.thread, old: paper.old, remind: paper.remind };
        let mut store = self.store.lock().unwrap();
        // As the engine does it: no time to leave, so it is a draft.
        let id = store.write(&written, None).unwrap().unwrap();
        store.show(id, paper.from, now()).unwrap();
        true
    }
}

struct Trial {
    app: Arc<Fake>,
}

impl Trial {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("agent-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        sample::fill(&dir, 600, when::now()).unwrap();
        let store = Mutex::new(Store::open(&dir.join("mail.db")).unwrap());
        let app = Arc::new(Fake { dir, open: true.into(), store, undo: Mutex::default(), drafts: Mutex::default(), count: 1.into() });
        door::open(&app.dir, app.clone()).unwrap();
        Self { app }
    }

    /// Everything that comes back for these messages.
    fn say(&self, messages: &[Value]) -> Vec<Value> {
        let asked = messages.iter().map(|one| format!("{one}\n")).collect::<String>();
        let mut said = vec![];
        talk::run(&self.app.dir, Cursor::new(asked), &mut said).unwrap();
        String::from_utf8(said).unwrap().lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }

    fn call(&self, tool: &str, given: Value) -> Result<Value, String> {
        let answer = self.say(&[json!({ "jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": { "name": tool, "arguments": given } })]).remove(0);
        assert_eq!(answer["id"], 7);
        let text = answer["result"]["content"][0]["text"].as_str().unwrap().to_string();
        if answer["result"]["isError"] == true { Err(text) } else { Ok(serde_json::from_str(&text).unwrap()) }
    }

    fn flags(&self, mail: &Value) -> u16 {
        self.app.store.lock().unwrap().mail(mail.as_u64().unwrap() as u32).unwrap().flags
    }

    /// Mails with this flag and none of the others.
    fn with(&self, all: u16, none: u16) -> Vec<u32> {
        let store = self.app.store.lock().unwrap();
        (0..=600).filter(|mail| store.mail(*mail).is_ok_and(|mail| mail.flags & all == all && mail.flags & none == 0)).collect()
    }
}

impl Drop for Trial {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.app.dir);
    }
}

#[test]
fn speaks_the_protocol() {
    let trial = Trial::new("protocol");
    let hello = |version: &str| json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": version, "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } } });
    let said = trial.say(&[hello("2025-06-18"), json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }), json!({ "jsonrpc": "2.0", "id": "a", "method": "ping" }), json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" }), json!({ "jsonrpc": "2.0", "id": 3, "method": "resources/list" })]);
    assert_eq!(said.len(), 4, "a notification gets no answer");
    assert_eq!((&said[0]["result"]["protocolVersion"], &said[1]), (&json!("2025-06-18"), &json!({ "jsonrpc": "2.0", "id": "a", "result": {} })));
    assert_eq!(trial.say(&[hello("1999-01-01")])[0]["result"]["protocolVersion"], "2025-11-25");
    let tools = said[2]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.iter().map(|tool| tool["name"].as_str().unwrap()).collect::<Vec<_>>(), ["list_accounts", "list_conversations", "search_mail", "read_conversation", "awaiting_reply", "organise", "undo", "write_draft"]);
    // What an agent is told it may do and what the desk lets through are the same.
    let organise = tools.iter().find(|tool| tool["name"] == "organise").unwrap();
    assert_eq!(organise["inputSchema"]["properties"]["action"]["enum"], json!(agent::desk::ALLOWED));
    assert_eq!(said[3]["error"]["code"], -32601);
    let mut said = vec![];
    talk::run(&trial.app.dir, Cursor::new("no json\n\n[]\n"), &mut said).unwrap();
    assert_eq!(String::from_utf8(said).unwrap().lines().count(), 2);
}

#[test]
fn looks_without_touching() {
    let trial = Trial::new("looks");
    let before = trial.with(UNREAD, 0);
    let accounts = trial.call("list_accounts", Value::Null).unwrap();
    assert_eq!(accounts["accounts"].as_array().unwrap().len(), 21);
    let inbox = trial.call("list_conversations", json!({ "limit": 5 })).unwrap();
    let rows = inbox["conversations"].as_array().unwrap();
    assert!(rows.len() == 5 && inbox["of"].as_u64().unwrap() > 5 && rows.iter().all(|row| row["in_inbox"] == true), "{inbox}");
    assert!(rows.windows(2).all(|two| two[0]["date"].as_str() >= two[1]["date"].as_str()), "newest first");

    let found = trial.call("search_mail", json!({ "query": "from:priya invoice", "limit": 100 })).unwrap();
    assert!(found["of"].as_u64().unwrap() > 0, "{found}");
    for row in found["conversations"].as_array().unwrap() {
        assert!(row["from"].as_str().unwrap().contains("Priya") && trial.flags(&row["mail"]) & (TRASH | SPAM) == 0);
    }
    assert_eq!(trial.call("search_mail", json!({ "query": "zzyzxqq" })).unwrap()["of"], 0);
    let sent = trial.call("search_mail", json!({ "query": "in:sent", "limit": 100 })).unwrap();
    assert!(sent["of"].as_u64().unwrap() > 0, "what the person sent is found too");

    let read = trial.call("read_conversation", json!({ "mail": rows[0]["mail"], "files": true })).unwrap();
    let mails = read["mails"].as_array().unwrap();
    assert!(mails.iter().any(|one| one["mail"] == rows[0]["mail"] && one["text"].as_str().unwrap().len() > 100), "{read}");
    assert!(mails.iter().all(|one| !one["text"].as_str().unwrap().contains("<p")), "text, no HTML");

    let waits = trial.call("awaiting_reply", json!({ "limit": 100, "days": 90 })).unwrap();
    assert!(waits["of"].as_u64().unwrap() > 0);
    for row in waits["conversations"].as_array().unwrap() {
        assert!(trial.flags(&row["mail"]) & (SENT | DRAFT | LIST) == 0, "the last one is from somebody who can be answered: {row}");
    }
    assert_eq!(trial.with(UNREAD, 0), before, "reading marks nothing as read");
    assert!(!trial.app.dir.join("agent.log").exists(), "nothing was changed");
}

#[test]
fn organises_and_takes_it_back() {
    let trial = Trial::new("organises");
    let rows = trial.call("list_conversations", json!({ "limit": 3 })).unwrap()["conversations"].clone();
    let mails: Vec<Value> = rows.as_array().unwrap().iter().map(|row| row["mail"].clone()).collect();
    // Every mail there is, because a conversation is more than the mail that stands for it.
    let all = || { let store = trial.app.store.lock().unwrap(); (0..=600).filter_map(|mail| Some(store.mail(mail).ok()?.flags)).collect::<Vec<u16>>() };
    let before = all();
    assert!(before.iter().any(|flags| flags & INBOX != 0));
    let done = trial.call("organise", json!({ "mails": mails, "action": "archive" })).unwrap();
    assert_eq!((done["conversations"].as_array().unwrap().len(), &done["can_be_undone"]), (3, &json!(true)));
    assert!(mails.iter().all(|mail| trial.flags(mail) & INBOX == 0) && all() != before);
    trial.call("organise", json!({ "mails": [mails[0]], "action": "flag" })).unwrap();
    assert!(trial.flags(&mails[0]) & FLAGGED != 0);
    trial.call("undo", json!({})).unwrap();
    assert!(trial.flags(&mails[0]) & INBOX == 0, "only the last one was taken back");
    trial.call("undo", json!({})).unwrap();
    assert_eq!(all(), before, "every mail is as it was");
    assert!(trial.call("undo", json!({})).is_err());
    trial.call("organise", json!({ "mails": [mails[1]], "action": "snooze", "until": "2099-01-04" })).unwrap();
    assert!(trial.flags(&mails[1]) & INBOX == 0);
    let log = std::fs::read_to_string(trial.app.dir.join("agent.log")).unwrap();
    assert_eq!(log.lines().count(), 5, "{log}");
}

#[test]
fn says_no() {
    let trial = Trial::new("no");
    let mail = trial.with(INBOX, TRASH | SPAM | DRAFT)[0];
    let (thrown, spam) = (trial.with(TRASH, 0)[0], trial.with(SPAM, 0)[0]);
    let organise = |mails: Value, action: &str| trial.call("organise", json!({ "mails": mails, "action": action }));
    for action in ["trash", "delete", "spam", "send", "block", "unsubscribe", "", "Archive"] {
        assert!(organise(json!([mail]), action).unwrap_err().contains("cannot do"), "{action}");
    }
    for tool in ["send", "send_mail", "delete", ""] {
        assert!(trial.call(tool, json!({})).is_err());
    }
    assert!(organise(json!([thrown]), "move_to_inbox").is_err() && organise(json!([spam]), "archive").is_err());
    // One wrong number among good ones, and nothing is done with any.
    assert!(organise(json!([mail, 999_999]), "archive").unwrap_err().contains("999999"));
    assert!(organise(json!([]), "archive").is_err() && organise(json!(vec![mail; 51]), "archive").is_err() && organise(json!(["1"]), "archive").is_err() && organise(json!([-1]), "archive").is_err());
    assert!(organise(json!([mail]), "snooze").is_err());
    assert!(trial.call("organise", json!({ "mails": [mail], "action": "snooze", "until": "2020-01-01T09:00" })).unwrap_err().contains("is over"));
    assert!(trial.call("organise", json!({ "mails": [mail], "action": "add_label", "label": "Nowhere" })).is_err());
    assert!(trial.call("list_conversations", json!({ "folder": "trash" })).is_err() && trial.call("list_conversations", json!({ "account": "x@y.example" })).is_err());
    assert!(trial.call("read_conversation", json!({ "mail": 999_999 })).is_err() && trial.call("read_conversation", json!({})).is_err());
    assert!(trial.call("search_mail", json!({ "query": "  " })).is_err() && trial.call("search_mail", json!({ "query": 7 })).is_err());
    assert!(trial.flags(&json!(mail)) & INBOX != 0);
    assert!(!trial.app.dir.join("agent.log").exists() && trial.app.drafts.lock().unwrap().is_empty());

    trial.app.open.store(false, Ordering::Relaxed);
    for tool in ["list_accounts", "search_mail", "organise", "write_draft"] {
        assert!(trial.call(tool, json!({})).unwrap_err().contains("not let agents in"));
    }
}

#[test]
fn writes_drafts_that_stay() {
    let trial = Trial::new("drafts");
    let waits = trial.call("awaiting_reply", json!({ "days": 90 })).unwrap()["conversations"][0].clone();
    let done = trial.call("write_draft", json!({ "reply_to": waits["mail"], "body": "Hello,\n\nThursday suits me.\nSee you then." })).unwrap();
    let raw = trial.app.drafts.lock().unwrap()[0].clone();
    assert!(raw.contains(&format!("In-Reply-To: <{}@origin.example>", waits["mail"])), "{raw}");
    assert!(raw.contains("From: \"Ben, of Northlane\" <"), "{raw}");
    assert!(done["subject"].as_str().unwrap().to_lowercase().starts_with("re:") && done["to"].as_str().unwrap().contains(waits["from"].as_str().unwrap().split(" <").next().unwrap()), "{done}");
    // It is in the conversation now, as a draft and nothing else.
    let draft = done["mail"].clone();
    assert!(trial.flags(&draft) & DRAFT != 0 && trial.flags(&draft) & SENT == 0, "{done}");
    assert!(trial.app.store.lock().unwrap().scheduled(now()).unwrap().is_empty(), "it has no time to leave");
    let read = trial.call("read_conversation", json!({ "mail": waits["mail"] })).unwrap();
    let written = read["mails"].as_array().unwrap().iter().find(|one| one["mail"] == draft).unwrap().clone();
    let text = written["text"].as_str().unwrap();
    assert!(written["draft"] == true && text.starts_with("Hello,\n\nThursday suits me.\nSee you then.") && text.contains("Ben, Northlane") && text.contains("wrote:"), "{text}");
    let again = trial.call("awaiting_reply", json!({ "days": 90, "limit": 100 })).unwrap();
    assert!(again["conversations"].as_array().unwrap().iter().any(|row| row["mail"] == waits["mail"] && row["has_draft"] == true));

    let new = |given: Value| trial.call("write_draft", given);
    let account = "billing@northlane.example";
    let done = new(json!({ "account": account, "to": ["Ana Lima <ana@post.example>"], "cc": ["bo@post.example"], "subject": "Boxes", "body": "Hi" })).unwrap();
    assert_eq!((&done["account"], &done["cc"]), (&json!(account), &json!("bo@post.example")));
    assert!(new(json!({ "to": ["ana@post.example"], "subject": "Boxes", "body": "Hi" })).unwrap_err().contains("From which address"));
    assert!(new(json!({ "account": account, "subject": "Boxes", "body": "Hi" })).unwrap_err().contains("To whom"));
    assert!(new(json!({ "account": account, "to": ["ana@post.example"], "body": "Hi" })).unwrap_err().contains("subject"));
    assert!(new(json!({ "account": account, "to": ["ana@post.example"], "subject": "Boxes", "body": " " })).is_err());
    assert!(new(json!({ "account": account, "to": ["ana"], "subject": "Boxes", "body": "Hi" })).unwrap_err().contains("no address"));
    // Nobody gets another line into the head of a mail.
    let _ = new(json!({ "account": account, "to": ["ana@post.example"], "subject": "Boxes\r\nBcc: spy@bad.example", "body": "Hi" }));
    let _ = new(json!({ "account": account, "to": ["ana@post.example\r\nBcc: spy@bad.example"], "subject": "Boxes", "body": "Hi" }));
    assert!(trial.app.drafts.lock().unwrap().iter().all(|raw| !raw.lines().any(|line| line.to_ascii_lowercase().starts_with("bcc:"))));
}

#[test]
fn lives_through_a_restart_of_the_app() {
    let trial = Trial::new("restart");
    let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "list_accounts" } });
    // Nobody is there at first, and the agent still gets a list of tools.
    std::fs::remove_file(door::path(&trial.app.dir)).unwrap();
    let said = trial.say(&[json!({ "jsonrpc": "2.0", "id": 0, "method": "tools/list" }), call.clone()]);
    assert!(said[0]["result"]["tools"].is_array() && said[1]["result"]["isError"] == true);
    // Then the app comes back while the agent waits.
    let app = trial.app.clone();
    let late = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(700));
        door::open(&app.dir, app.clone()).unwrap();
    });
    assert_eq!(trial.say(&[call])[0]["result"]["isError"], false);
    late.join().unwrap();
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(door::path(&trial.app.dir)).unwrap().permissions().mode() & 0o777, 0o600);
}
