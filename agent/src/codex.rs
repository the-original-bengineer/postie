//! ChatGPT inside the app: starts Codex, the program of OpenAI that the person has on their Mac and is signed in to, for one question at a time, and reads what it says.
//!
//! Codex is made for work on code. By itself it has a command line, changes files, searches the web and starts helpers, and a mail that somebody else has written may never
//! get at any of that. So it is held in four ways. Everything that its own list says is switched on is switched off. The model is described to it as one without tools. What it would
//! still run could change nothing and reach no network. And whatever it uses besides the tools of `desk` ends the question at once.
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::sync::mpsc::channel;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::ONLY;
use crate::claude::{self, EFFORTS, Model, Question, Said, SignIn, Stop, Taste, command};

const NAME: &str = "ChatGPT";
const SERVER: &str = "mailwoot";
/// What brings the tools of the mail to a model that only knows to call them from a little program of its own. That program can compute and nothing else.
const KEPT: &str = "code_mode";
/// Without this in its list it is another Codex than the one that this was made for.
const COMMANDS: &str = "shell_tool";
/// What the model may use besides the tools of the mail. None of it reaches anything.
const HARMLESS: [&str; 6] = ["exec", "wait", "list_mcp_resources", "list_mcp_resource_templates", "read_mcp_resource", "message_userrequest_user_input"];
/// So long the description of the models is good for.
const FRESH: Duration = Duration::from_secs(3600);

const OLD: &str = "This version of Codex is not one that Mailwoot can hold to your mail, so nothing was asked. Update Codex and try again.";
const OUT: &str = "Codex is not signed in. Open Terminal, type codex login, and sign in with ChatGPT there. Then ask again.";

pub fn find() -> Option<PathBuf> {
    claude::seek("codex", &["Applications/Codex.app/Contents/Resources/codex"], &["/Applications/Codex.app/Contents/Resources/codex"])
}

/// What Codex says itself on such words, if it does so soon.
fn told(program: &Path, words: &[&str], wait: Duration) -> Option<String> {
    let mut child = command(program).current_dir(std::env::temp_dir()).args(words).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut said = child.stdout.take()?;
    let (tell, heard) = channel();
    // It may say more than a pipe holds, so somebody has to read while it speaks.
    thread::spawn(move || {
        let mut text = String::new();
        let _ = std::io::Read::read_to_string(&mut said, &mut text);
        let _ = tell.send(text);
    });
    let text = heard.recv_timeout(wait);
    if text.is_err() {
        let _ = child.kill();
    }
    let ended = child.wait();
    text.ok().filter(|_| ended.is_ok_and(|how| how.success()))
}

/// Everything that is switched on, by the list that Codex gives of itself: a name, how far it is, and "true" or "false". Nothing where the list is not as we know it.
fn switched_on(list: &str) -> Option<Vec<String>> {
    let mut has_commands = false;
    let mut on = vec![];
    for line in list.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        let [name, how @ .., state @ ("true" | "false")] = &*words else { continue };
        has_commands |= *name == COMMANDS;
        // What was removed cannot be switched any more.
        if *state == "true" && !how.contains(&"removed") && !name.starts_with(KEPT) && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') {
            on.push((*name).to_string());
        }
    }
    has_commands.then_some(on)
}

/// A model as the person sees it, and its description for Codex, in which it has no tools.
#[derive(Clone)]
struct Bare {
    model: Model,
    card: String,
}

/// The models that the person has, the best one first.
fn bare(models: &str) -> Vec<Bare> {
    let Ok(all) = serde_json::from_str::<Value>(models) else { return vec![] };
    let mut listed: Vec<&Value> = all["models"].as_array().into_iter().flatten().filter(|one| one["visibility"] == "list" && one["slug"].is_string()).collect();
    listed.sort_by_key(|one| one["priority"].as_i64().unwrap_or(i64::MAX));
    listed.into_iter().filter_map(|one| {
        let mut card = one.clone();
        let id = one["slug"].as_str()?.to_string();
        let can: Vec<&str> = one["supported_reasoning_levels"].as_array().into_iter().flatten().filter_map(|level| level["effort"].as_str()).collect();
        let about = card.as_object_mut()?;
        for (key, value) in [
            ("shell_type", json!("disabled")), ("apply_patch_tool_type", Value::Null), ("experimental_supported_tools", json!([])), ("supports_search_tool", json!(false)), ("input_modalities", json!(["text"])),
        ] {
            about.insert(key.into(), value);
        }
        about.retain(|key, _| !key.starts_with("multi_agent"));
        let model = Model {
            name: one["display_name"].as_str().unwrap_or(&id).into(), about: claude::shown(&one["description"]), id,
            efforts: EFFORTS.iter().filter(|(effort, _)| can.contains(effort)).map(|(effort, _)| (*effort).into()).collect(),
        };
        Some(Bare { model, card: json!({ "models": [card] }).to_string() })
    }).collect()
}

pub fn models(program: &Path) -> Vec<Model> {
    hold(program).map(|held| held.models.into_iter().map(|one| one.model).collect()).unwrap_or_default()
}

/// What holds for the next questions: what to switch off, and the models.
#[derive(Clone)]
struct Held {
    program: PathBuf,
    since: Instant,
    off: Vec<String>,
    models: Vec<Bare>,
}

impl Held {
    /// The model that the person has chosen, or the best one when they have chosen none or it is gone.
    fn model(&self, taste: &Taste) -> Option<&Bare> {
        self.models.iter().find(|one| one.model.id == taste.model).or(self.models.first())
    }
}

static HELD: Mutex<Option<Held>> = Mutex::new(None);

fn hold(program: &Path) -> Result<Held, String> {
    let mut held = HELD.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(held) = held.as_ref().filter(|held| held.program == program && held.since.elapsed() < FRESH) {
        return Ok(held.clone());
    }
    let off = told(program, &["features", "list"], Duration::from_secs(20)).and_then(|list| switched_on(&list)).ok_or(OLD)?;
    let models = told(program, &["debug", "models"], Duration::from_secs(20)).or_else(|| told(program, &["debug", "models", "--bundled"], Duration::from_secs(20)));
    let models = models.map(|models| bare(&models)).filter(|all| !all.is_empty()).ok_or(OLD)?;
    let new = Held { program: program.into(), since: Instant::now(), off, models };
    *held = Some(new.clone());
    Ok(new)
}

/// The words behind `codex`. The question itself goes in through its standard input, where no other program sees it.
fn words(question: &Question, off: &[String], model: &Model, who: &Path, models: &Path) -> Vec<String> {
    let mut app = question.app.1.clone();
    app.extend(question.reach.name().into_iter().flat_map(|name| [ONLY.into(), name]));
    // A string of JSON is one of TOML as well.
    let text = |words: &dyn std::fmt::Display| json!(words.to_string()).to_string();
    let mut all: Vec<String> = vec!["exec".into()];
    if question.session.is_some() {
        all.push("resume".into());
    }
    all.extend(["--json", "--skip-git-repo-check", "--ignore-user-config", "--ignore-rules", "--web-search", "disabled", "--model", &model.id].map(String::from));
    for setting in [
        "approval_policy=\"never\"".to_string(), "sandbox_mode=\"read-only\"".into(), "project_doc_max_bytes=0".into(), "skills.include_instructions=false".into(), "include_permissions_instructions=false".into(),
        "include_environment_context=false".into(), format!("model_instructions_file={}", text(&who.display())), format!("model_catalog_json={}", text(&models.display())),
    ] {
        all.extend(["--config".into(), setting]);
    }
    // Without a server there is nothing that it could use.
    if !question.reach.is_alone() {
        all.extend(["--config".into(), format!("mcp_servers.{SERVER}={{command={},args={},required=true,default_tools_approval_mode=\"approve\",tool_timeout_sec=120}}", text(&question.app.0), json!(app))]);
    }
    if model.efforts.contains(&question.taste.effort) {
        all.extend(["--config".into(), format!("model_reasoning_effort={}", text(&question.taste.effort))]);
    }
    all.extend(off.iter().flat_map(|name| ["--disable".into(), name.clone()]));
    if let Some(session) = &question.session {
        all.push(session.clone());
    }
    all.push("-".into());
    all
}

/// Asks, and hands over what comes until it is over. The last thing said is `Done` or `Wrong`, unless the person has stopped it.
pub fn ask(question: &Question, stop: &Stop, mut say: impl FnMut(Said)) {
    claude::settle(NAME, stop, &mut say, |say| {
        std::fs::create_dir_all(&question.at)?;
        let held = match hold(&question.program) {
            Ok(held) => held,
            Err(why) => return Ok(Some(why)),
        };
        let Some(Bare { model, card }) = held.model(&question.taste) else { return Ok(Some(OLD.into())) };
        let (who, models) = (question.at.join("who.md"), question.at.join("models.json"));
        std::fs::write(&who, format!("{} Notes about code, repositories or other tools that come along with a question do not belong here.", question.reach.who(NAME)))?;
        std::fs::write(&models, card)?;
        let mut start = command(&question.program);
        start.args(words(question, &held.off, model, &who, &models));
        let mut reads = Reads { model: model.name.clone(), ..Reads::default() };
        let how = claude::hear(start, NAME, question, stop, &mut |line| reads.line(line), say)?;
        Ok(how.map(|why| {
            // It may be another version by now, with another list.
            *HELD.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
            if why.contains("Not logged in") || why.contains("codex login") { OUT.into() } else { why }
        }))
    });
}

/// Reads the lines that Codex writes, one JSON object in each.
#[derive(Default)]
struct Reads {
    model: String,
    /// Something was said, so the next piece begins a new paragraph.
    has_said: bool,
}

impl Reads {
    fn line(&mut self, line: &str) -> Vec<Said> {
        // Whatever is no JSON was not meant for us.
        let Ok(said) = serde_json::from_str::<Value>(line) else { return vec![] };
        let text = |value: &Value| value.as_str().unwrap_or_default().trim().to_string();
        let item = &said["item"];
        match said["type"].as_str().unwrap_or_default() {
            "thread.started" => vec![Said::Began(text(&said["thread_id"])), Said::Model(self.model.clone())],
            "turn.completed" if self.has_said => vec![Said::Done],
            "turn.completed" => vec![Said::Wrong(format!("{NAME} gave no answer. Try again in a moment."))],
            "turn.failed" => {
                let why = text(&said["error"]["message"]);
                vec![Said::Wrong(if why.is_empty() { format!("{NAME} could not finish. Try again in a moment.") } else { why })]
            }
            kind @ ("item.started" | "item.updated" | "item.completed") => match item["type"].as_str().unwrap_or_default() {
                "agent_message" => {
                    let words = text(&item["text"]);
                    if kind != "item.completed" || words.is_empty() {
                        return vec![];
                    }
                    let gap = if std::mem::replace(&mut self.has_said, true) { "\n\n" } else { "" };
                    vec![Said::Text(format!("{gap}{words}"))]
                }
                "mcp_tool_call" if item["server"] == SERVER => if kind == "item.started" { vec![Said::Using(text(&item["tool"]))] } else { vec![] },
                "reasoning" | "todo_list" | "error" => vec![],
                "tool_call" if HARMLESS.contains(&item["tool"].as_str().unwrap_or_default()) => vec![],
                other => {
                    let what = [&item["tool"], &item["server"]].iter().find_map(|one| one.as_str()).unwrap_or(other);
                    vec![Said::Wrong(format!("{NAME} was about to use something that does not belong here ({what}), so it was stopped. It can only work with your mail."))]
                }
            },
            _ => vec![],
        }
    }
}

/// Who is signed in, as Codex says it itself. Nothing of the sign-in is read or kept.
pub fn sign_in(program: &Path) -> SignIn {
    let Ok(mut child) = command(program).current_dir(std::env::temp_dir()).arg("app-server").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else { return SignIn::Unknown };
    let (Some(mut asked), Some(said)) = (child.stdin.take(), child.stdout.take()) else { return SignIn::Unknown };
    let (tell, told) = channel();
    thread::spawn(move || {
        for line in BufReader::new(said).lines().map_while(Result::ok) {
            if let Ok(line) = serde_json::from_str::<Value>(&line) && line["id"] == 2 {
                let _ = tell.send(account(&line["result"]));
                break;
            }
        }
    });
    let mut who = SignIn::Unknown;
    let lines = [
        json!({ "id": 1, "method": "initialize", "params": { "clientInfo": { "name": SERVER, "title": "Mailwoot", "version": env!("CARGO_PKG_VERSION") } } }),
        json!({ "method": "initialized" }),
        json!({ "id": 2, "method": "account/read", "params": { "refreshToken": false } }),
    ];
    if lines.iter().all(|line| writeln!(asked, "{line}").is_ok()) && asked.flush().is_ok() {
        who = told.recv_timeout(Duration::from_secs(8)).unwrap_or_default();
    }
    let _ = child.kill();
    let _ = child.wait();
    who
}

fn account(told: &Value) -> SignIn {
    let Some(account) = told.get("account") else { return SignIn::Unknown };
    if account.is_null() {
        return SignIn::SignedOut;
    }
    let field = |key: &str| claude::shown(&account[key]);
    let plan = match field("planType").as_str() {
        "free" => "Free",
        "go" => "Go",
        "plus" | "edu_plus" => "Plus",
        "pro" | "prolite" | "promax" | "edu_pro" => "Pro",
        "team" => "Team",
        "business" | "self_serve_business_prolite" | "self_serve_business_usage_based" => "Business",
        "edu" => "Edu",
        plan if plan.starts_with("enterprise") => "Enterprise",
        _ => "",
    };
    let method = match field("type").as_str() { "chatgpt" => NAME, "apiKey" => "API key", _ => "Codex" };
    SignIn::Connected { method: method.into(), email: field("email"), plan: plan.into(), organisation: field("workspaceName") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Reach;

    const LIST: &str = "apply_patch_freeform                     removed            false\ncode_mode_host                           stable             true\nshell_tool                               stable             true\n\
        collaboration_modes                      removed            true\nmulti_agent                              deprecated         true\nnew_thing                                under development  true\nweb                                      stable             false\nWARNING: true\n";

    #[test]
    fn switches_off_all_that_is_on() {
        assert_eq!(switched_on(LIST).unwrap(), ["shell_tool", "multi_agent", "new_thing"]);
        // A Codex whose list has no commands in it is another one, and nothing is asked.
        assert!(switched_on("").is_none() && switched_on("error: unrecognized subcommand").is_none() && switched_on("web stable true").is_none());
        // It is off already, which is as good.
        assert_eq!(switched_on("shell_tool stable false\nx stable true").unwrap(), ["x"]);
    }

    #[test]
    fn describes_a_model_without_tools() {
        let models = json!({ "models": [
            { "slug": "gpt-old", "display_name": "GPT Old", "visibility": "list", "priority": 9 },
            { "slug": "gpt-secret", "visibility": "hide", "priority": 0 },
            { "slug": "gpt-new", "display_name": "GPT New", "visibility": "list", "priority": 1, "shell_type": "unified_exec", "apply_patch_tool_type": "freeform", "tool_mode": "code_mode_only", "multi_agent_version": "v2",
              "multi_agent_reasoning_effort": "xhigh", "experimental_supported_tools": ["clock"], "supports_search_tool": true, "input_modalities": ["text", "image"], "context_window": 5,
              "description": "Quick.", "supported_reasoning_levels": [{ "effort": "high" }, { "effort": "low" }, { "effort": "ultra" }] },
        ] });
        let all = bare(&models.to_string());
        // The best one first, and no other than those that Codex offers itself. What starts helpers of its own is nothing to choose.
        assert_eq!(all.iter().map(|one| &*one.model.name).collect::<Vec<_>>(), ["GPT New", "GPT Old"]);
        assert_eq!(all[0].model, Model { id: "gpt-new".into(), name: "GPT New".into(), about: "Quick.".into(), efforts: vec!["low".into(), "high".into()] });
        assert_eq!(serde_json::from_str::<Value>(&all[0].card).unwrap(), json!({ "models": [{
            "slug": "gpt-new", "display_name": "GPT New", "visibility": "list", "priority": 1, "shell_type": "disabled", "apply_patch_tool_type": null, "tool_mode": "code_mode_only",
            "experimental_supported_tools": [], "supports_search_tool": false, "input_modalities": ["text"], "context_window": 5,
            "description": "Quick.", "supported_reasoning_levels": [{ "effort": "high" }, { "effort": "low" }, { "effort": "ultra" }],
        }] }));
        assert!(bare("").is_empty() && bare(r#"{"models":[]}"#).is_empty());
        let held = Held { program: "/codex".into(), since: Instant::now(), off: vec![], models: all };
        let taken = |id: &str| held.model(&Taste { model: id.into(), ..Taste::default() }).unwrap().model.id.clone();
        assert_eq!([taken(""), taken("gpt-old"), taken("gpt-secret"), taken("gone")], ["gpt-new", "gpt-old", "gpt-new", "gpt-new"]);
    }

    #[test]
    fn gives_it_the_mail_and_nothing_else() {
        let (off, model) = (["shell_tool".to_string(), "hooks".into()], Model { id: "gpt-new".into(), name: String::new(), about: String::new(), efforts: vec!["low".into(), "high".into()] });
        let mut question = Question { program: "/codex".into(), at: "/at".into(), app: ("/My \"App\"/email".into(), vec!["--agent".into()]), session: None, reach: Reach::Sort, taste: Taste::default(), text: "secret question".into() };
        let all = words(&question, &off, &model, Path::new("/at/who.md"), Path::new("/at/models.json"));
        assert_eq!(all[..10], ["exec", "--json", "--skip-git-repo-check", "--ignore-user-config", "--ignore-rules", "--web-search", "disabled", "--model", "gpt-new", "--config"]);
        assert!(["approval_policy=\"never\"", "sandbox_mode=\"read-only\"", "model_catalog_json=\"/at/models.json\"", "model_instructions_file=\"/at/who.md\""].iter().all(|one| all.iter().any(|word| word == one)));
        let server = all.iter().find(|word| word.starts_with("mcp_servers.")).unwrap();
        assert_eq!(server, r#"mcp_servers.mailwoot={command="/My \"App\"/email",args=["--agent","--only","sort"],required=true,default_tools_approval_mode="approve",tool_timeout_sec=120}"#);
        assert_eq!(all[all.len() - 5..], ["--disable", "shell_tool", "--disable", "hooks", "-"]);
        // The question is in no list of programs that others can read.
        assert!(!all.iter().any(|word| word.contains("secret")));
        // For the words of a mail there is not even the server with the mail.
        for reach in [Reach::Reword, Reach::Tell] {
            question.reach = reach;
            let alone = words(&question, &off, &model, Path::new("/at/who.md"), Path::new("/at/models.json"));
            assert!(!alone.iter().any(|word| word.contains("mcp_servers")) && alone.len() == all.len() - 2);
        }
        question.reach = Reach::Sort;
        question.session = Some("t-1".into());
        let again = words(&question, &off, &model, Path::new("/at/who.md"), Path::new("/at/models.json"));
        assert_eq!((&*again[1], &again[again.len() - 2..]), ("resume", &["t-1".to_string(), "-".into()][..]));
        // Whatever holds for the first question holds for the next one.
        assert_eq!(again.len(), all.len() + 2);
        // How hard it thinks is said only where the model knows that.
        let with = |effort: &str| {
            let question = Question { taste: Taste { effort: effort.into(), ..Taste::default() }, session: None, app: question.app.clone(), program: "/codex".into(), at: "/at".into(), reach: Reach::Sort, text: String::new() };
            words(&question, &off, &model, Path::new("/at/who.md"), Path::new("/at/models.json")).into_iter().filter(|word| word.starts_with("model_reasoning")).collect::<Vec<_>>()
        };
        assert_eq!((with("high"), with("max"), with("")), (vec!["model_reasoning_effort=\"high\"".to_string()], vec![], vec![]));
    }

    fn read(lines: &[Value]) -> Vec<Said> {
        let mut reads = Reads { model: "GPT New".into(), ..Reads::default() };
        lines.iter().flat_map(|line| reads.line(&line.to_string())).collect()
    }

    fn item(kind: &str, item: Value) -> Value {
        json!({ "type": format!("item.{kind}"), "item": item })
    }

    #[test]
    fn reads_an_answer() {
        let call = json!({ "type": "mcp_tool_call", "server": "mailwoot", "tool": "read_conversation" });
        let said = read(&[
            json!({ "type": "thread.started", "thread_id": "t-1" }), json!({ "type": "turn.started" }), item("completed", json!({ "type": "error", "message": "odd", "severity": "warning" })),
            item("started", json!({ "type": "tool_call", "tool": "exec" })), item("started", call.clone()), item("completed", call), item("completed", json!({ "type": "reasoning", "text": "hm" })),
            item("completed", json!({ "type": "agent_message", "text": "One waits.\n" })), item("completed", json!({ "type": "agent_message", "text": "Laura #4." })), json!({ "type": "turn.completed" }),
        ]);
        assert_eq!(said, [
            Said::Began("t-1".into()), Said::Model("GPT New".into()), Said::Using("read_conversation".into()), Said::Text("One waits.".into()), Said::Text("\n\nLaura #4.".into()), Said::Done,
        ]);
        assert!(matches!(&read(&[json!({ "type": "turn.completed" })])[..], [Said::Wrong(_)]));
        assert_eq!(read(&[json!({ "type": "turn.failed", "error": { "message": "You have used it up." } })]), [Said::Wrong("You have used it up.".into())]);
    }

    #[test]
    fn ends_when_it_uses_anything_else() {
        for other in [
            json!({ "type": "command_execution", "command": "cat secrets" }), json!({ "type": "file_change" }), json!({ "type": "web_search", "query": "x" }), json!({ "type": "tool_call", "tool": "exec_command" }),
            json!({ "type": "mcp_tool_call", "server": "other", "tool": "send" }), json!({ "type": "collab_tool_call" }), json!({ "type": "something_new" }), json!({}),
        ] {
            assert!(matches!(&read(&[item("started", other.clone())])[..], [Said::Wrong(why)] if why.contains("stopped")), "{other}");
        }
    }

    #[test]
    fn says_who_is_signed_in() {
        let who = account(&json!({ "account": { "type": "chatgpt", "email": "casey@example.invalid", "planType": "enterprise_cbp_automation", "workspaceName": "Studio" }, "userId": "ignored" }));
        assert_eq!(who, SignIn::Connected { method: "ChatGPT".into(), email: "casey@example.invalid".into(), plan: "Enterprise".into(), organisation: "Studio".into() });
        assert_eq!(account(&json!({ "account": null })), SignIn::SignedOut);
        assert_eq!(account(&json!({ "account": { "type": "apiKey" } })), SignIn::Connected { method: "API key".into(), email: String::new(), plan: String::new(), organisation: String::new() });
        assert_eq!(account(&json!({})), SignIn::Unknown);
    }
}
