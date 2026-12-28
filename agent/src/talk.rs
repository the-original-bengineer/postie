//! The agent's end of the line: MCP on the standard input and output, one JSON-RPC message on each line. What does not need mail is answered here, so
//! that an agent can start before the app does.
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::thread;
use std::time::Duration;

use serde_json::{Value, json};

use crate::{Reach, door, tools};

/// The versions of MCP that say these few things in the same way, the newest last.
const VERSIONS: [&str; 4] = ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"];
const CLOSED: &str = "Mailwoot is not open, or the person has not let agents in. Ask them to open it and to look at Settings, Claude and ChatGPT.";
/// The app starts itself anew when its window closes and when it has a new version, which takes less than this.
const TRIES: u32 = 15;
const PAUSE: Duration = Duration::from_millis(200);

/// The line to the app, and what goes over it.
struct Line {
    open: Option<BufReader<UnixStream>>,
    reach: Reach,
    /// So many drafts were written.
    drafts: u32,
}

/// Speaks with an agent until it hangs up. `dir` is the folder with the mail.
pub fn run(dir: &Path, reach: Reach, asked: impl BufRead, mut said: impl Write) -> io::Result<()> {
    let mut line = Line { open: None, reach, drafts: 0 };
    for message in asked.lines() {
        let message = message?;
        if message.trim().is_empty() {
            continue;
        }
        if let Some(answer) = answer(dir, &mut line, &message) {
            writeln!(said, "{answer}")?;
            said.flush()?;
        }
    }
    Ok(())
}

fn answer(dir: &Path, line: &mut Line, message: &str) -> Option<Value> {
    let wrong = |id: Value, code: i32, text: &str| Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": text } }));
    let Ok(message) = serde_json::from_str::<Value>(message) else { return wrong(Value::Null, -32700, "This is no JSON.") };
    let Some(method) = message["method"].as_str() else {
        // An answer to something, but nothing is ever asked here.
        return if message.is_object() { None } else { wrong(Value::Null, -32600, "One message at a time.") };
    };
    // Whatever has no number wants no answer.
    let id = message.get("id")?.clone();
    let given = &message["params"];
    let result = match method {
        "initialize" => {
            let wanted = given["protocolVersion"].as_str().unwrap_or_default();
            json!({
                "protocolVersion": VERSIONS.iter().find(|one| **one == wanted).unwrap_or(&VERSIONS[VERSIONS.len() - 1]),
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "mailwoot", "title": "Mailwoot", "version": env!("CARGO_PKG_VERSION") },
                "instructions": tools::ABOUT,
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools::of(line.reach) }),
        "tools/call" => {
            let done = line.may(given["name"].as_str().unwrap_or_default(), &given["arguments"]).and_then(|name| call(dir, &mut line.open, name, &given["arguments"], line.reach != Reach::All).map(|answer| (name, answer)));
            let (text, is_wrong) = match done {
                Ok((name, answer)) => {
                    line.drafts += u32::from(name == "write_draft");
                    (answer.to_string(), false)
                }
                Err(trouble) => (trouble, true),
            };
            json!({ "content": [{ "type": "text", "text": text }], "isError": is_wrong })
        }
        _ => return wrong(id, -32601, "Mailwoot does not know this."),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

impl Line {
    /// Lets a call through, or says why not. When the app has started an agent by itself, this stands between the two, and nothing that a mail says gets past it.
    fn may<'a>(&self, tool: &'a str, given: &Value) -> Result<&'a str, String> {
        if !self.reach.has(tool) {
            return Err(format!("There is no tool called {tool} here."));
        }
        if let Reach::Chase(mail) | Reach::Answer(mail) = self.reach
            && let Some(name) = match tool { "read_conversation" => Some("mail"), "write_draft" => Some("reply_to"), _ => None }
            && given[name].as_u64() != Some(u64::from(mail))
        {
            return Err(format!("This is about the mail {mail} and no other: give it as {name}."));
        }
        // Strangers speak in a call, and what is written after it goes to them. So other mails of the person are out of reach.
        if self.reach == Reach::Call && tool == "writing_style" && given["samples"] == true {
            return Err("There are no samples here. Call it without them.".into());
        }
        if self.reach != Reach::All && tool == "write_draft" {
            // An answer goes to whom it answers, so nobody else can be brought in.
            if given.as_object().is_none_or(|given| !given.contains_key("reply_to") || given.keys().any(|name| !["reply_to", "body"].contains(&&**name))) {
                return Err("Nobody is watching, so only answers can be written: give reply_to and body, and nothing else.".into());
            }
            if self.drafts >= self.reach.drafts() {
                return Err(format!("{} drafts are enough for one time.", self.reach.drafts()));
            }
        }
        Ok(tool)
    }
}

/// Takes one call to the app. Whatever may have reached it is never sent twice, or a draft could be there twice.
fn call(dir: &Path, line: &mut Option<BufReader<UnixStream>>, tool: &str, given: &Value, alone: bool) -> Result<Value, String> {
    // The app may have started anew since the last call, and then the old line is dead.
    if line.as_ref().is_some_and(is_dead) {
        *line = None;
    }
    if line.is_none() {
        *line = (0..TRIES).find_map(|n| {
            if n > 0 {
                thread::sleep(PAUSE);
            }
            UnixStream::connect(door::path(dir)).ok().map(BufReader::new)
        });
    }
    let open = line.as_mut().ok_or(CLOSED)?;
    let mut answer = String::new();
    let sent = open.get_mut().write_all(format!("{}\n", json!({ "tool": tool, "given": given, "alone": alone })).as_bytes());
    let come = sent.and_then(|()| open.read_line(&mut answer));
    if !matches!(come, Ok(length) if length > 0 && answer.ends_with('\n')) {
        *line = None;
        return Err("Mailwoot closed while it was at work. It may have been done, so look before you try again.".into());
    }
    let mut answer: Value = serde_json::from_str(&answer).map_err(|_| "Mailwoot gave an answer that cannot be read.")?;
    match answer["no"].take() {
        Value::String(trouble) => Err(trouble),
        _ => Ok(answer["ok"].take()),
    }
}

/// Whether the other end has hung up. It never says anything by itself, so there is either nothing to read or the end.
fn is_dead(line: &BufReader<UnixStream>) -> bool {
    let mut one = [0];
    if line.get_ref().set_nonblocking(true).is_err() {
        return true;
    }
    let still_there = matches!(line.get_ref().read(&mut one), Err(trouble) if trouble.kind() == io::ErrorKind::WouldBlock);
    !still_there || line.get_ref().set_nonblocking(false).is_err()
}
