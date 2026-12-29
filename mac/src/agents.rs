//! Agents such as Claude, on the side of the app. What they may do is written down in the crate `agent`. Here it is done, on the thread of the window
//! and in the same way as when the person does it, so that they see it and can take it back.
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use agent::agreed::Client;
use agent::brief::Meeting;
use agent::free::Calendar;
use agent::{App, Before, ONLY, Reach, TALK, Writer, door};
use dispatch2::DispatchQueue;
use engine::changes::Action;
use engine::compose::Origin;
use engine::when;
use engine::outbox::DraftRevision;
use engine::place::Folder;
use engine::worker::{Assistant, Event, Paper, Receipt};
use serde_json::json;

use crate::deed::{many, next_name};
use crate::{calls, composer, settings, toast, with_mails, with_window};

/// The window answers within this, unless something is wrong.
const SOON: Duration = Duration::from_secs(10);
/// An old mail comes from its service first.
const LATER: Duration = Duration::from_secs(30);
/// The engine remembers no more of them.
const KEPT: usize = 20;

static IS_OPEN: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// What agents did, by the numbers with which it can be taken back, the newest last.
    static DONE: RefCell<Vec<u32>> = const { RefCell::new(vec![]) };
    // Main queue only. A composer opened during a save waits for its exact replacement.
    static WRITING: RefCell<Vec<(DraftRevision, bool)>> = const { RefCell::new(vec![]) };
    static HAS_DOOR: Cell<bool> = const { Cell::new(false) };
    /// The one meeting that Claude prepares now. There is none at any other time, so nobody can ask for one.
    static MEETING: RefCell<Option<Meeting>> = const { RefCell::new(None) };
    /// The one client about whom the person asks what was agreed, while Claude looks for that.
    static CLIENT: RefCell<Option<Client>> = const { RefCell::new(None) };
    /// The one call whose summary is written now.
    static CALL: Cell<Option<u32>> = const { Cell::new(None) };
}

/// The other half of this, without a window and without mail: it speaks with the agent that started it.
pub fn talk() {
    let dir = crate::option("--data").map_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("Library/Application Support").join(crate::ID), PathBuf::from);
    // A name that nobody knows means less, not more.
    let reach = crate::option(ONLY).map_or(Reach::All, |name| Reach::read(&name).unwrap_or(Reach::Sort));
    if let Err(trouble) = agent::talk::run(&dir, reach, std::io::stdin().lock(), std::io::stdout().lock()) {
        eprintln!("The agent cannot be heard: {trouble}");
    }
}

/// Lets agents in or not, as the settings say. The door is only made when it is wanted for the first time.
pub fn settle() {
    let on = settings::with(|settings| settings.agents);
    IS_OPEN.store(on, Ordering::Relaxed);
    // Without a helper nobody could write what the person tells there.
    crate::hotkey::settle();
    if !on { return crate::recorder::revoke_summaries(); }
    crate::hover::ask::lay();
    if HAS_DOOR.get() {
        return;
    }
    with_mails(|mails| match door::open(mails.dir(), Arc::new(Mac)) {
        Ok(()) => HAS_DOOR.set(true),
        Err(trouble) => {
            eprintln!("Agents cannot come in: {trouble}");
            toast::warn("Agents cannot reach this app. Restart Mailwoot and try again.");
        }
    });
}

/// This program and the words that make it the agent's end of the line.
pub fn way() -> (String, Vec<String>) {
    let program = std::env::current_exe().map(|path| path.to_string_lossy().into_owned()).unwrap_or_default();
    let mut words = vec![TALK.to_string()];
    if let Some(dir) = crate::option("--data") {
        words.extend(["--data".into(), dir]);
    }
    (program, words)
}

/// What Claude needs in its settings to find this app.
pub fn setup() -> String {
    let (program, words) = way();
    serde_json::to_string_pretty(&json!({ "mcpServers": { "mailwoot": { "command": program, "args": words } } })).unwrap_or_default()
}

/// What the person has before them.
pub fn before() -> Before {
    let mut before = Before { place: "The window is closed".into(), ..Before::default() };
    with_window(|window| {
        let typed = window.header.typed().trim().to_string();
        with_mails(|mails| before.place = if typed.is_empty() { mails.title(window.place()) } else { format!("Results for {typed}") });
        // What lies behind the calendar is not what the person sees.
        if !crate::is_covered() {
            before.open = window.reader.opened();
            // The list of the calls lies over the one of the mail, and a mail from the page of a call over that page.
            if window.place().folder == Folder::Calls {
                before.call = calls::seen().map(|call| call.0).filter(|_| before.open.is_none());
            } else {
                before.picked = window.list.meant();
            }
        }
    });
    before
}

/// Has something done on the thread of the window, which hands its end to whoever is to say when it is over.
fn there<T: Send + 'static>(wait: Duration, act: impl FnOnce(Sender<T>) + Send + 'static) -> Option<T> {
    let (tell, told) = channel();
    DispatchQueue::main().exec_async(move || act(tell));
    told.recv_timeout(wait).ok()
}

fn submit(command: Assistant, done: impl FnOnce(Receipt) + Send + 'static) {
    with_mails(|mails| mails.tell(Event::Assistant(command, Box::new(move |receipt| {
        DispatchQueue::main().exec_async(move || done(receipt));
    }))));
}

fn take_back(name: u32, tell: Option<Sender<Receipt>>) {
    submit(Assistant::Undo(name), move |receipt| {
        if !matches!(receipt, Receipt::Unknown | Receipt::Rejected) {
            DONE.with_borrow_mut(|done| done.retain(|one| *one != name));
        }
        match receipt {
            Receipt::Applied => toast::show("Agent took back its last change", None, 5.0),
            Receipt::Partial => toast::show("Partly undone. Your later changes were kept.", None, 6.0),
            Receipt::Expired => toast::warn("That change can no longer be undone."),
            _ => {}
        }
        if let Some(tell) = tell { _ = tell.send(receipt); }
    });
}

/// Opening a draft and submitting a change both enter here on the main queue.
pub fn wait_for_draft(mail: Option<u32>, marker: &str) -> bool {
    WRITING.with_borrow_mut(|pending| {
        let Some((_, open)) = pending.iter_mut().find(|(old, _)| Some(old.mail) == mail || old.marker == marker) else { return false };
        *open = true;
        true
    })
}

fn change_draft(command: Assistant, expected: Option<DraftRevision>, done: impl FnOnce(Receipt) + Send + 'static) {
    if let Some(old) = &expected {
        if composer::is_writing(&old.marker) || WRITING.with_borrow(|all| all.iter().any(|(one, _)| one.marker == old.marker)) {
            return done(Receipt::Rejected);
        }
        WRITING.with_borrow_mut(|all| all.push((old.clone(), false)));
    }
    submit(command, move |receipt| {
        let reopen = expected.filter(|old| WRITING.with_borrow_mut(|all| {
            all.iter().position(|(one, _)| one == old).is_some_and(|n| all.remove(n).1)
        }));
        done(receipt);
        if let Some(old) = reopen {
            let mut current = None;
            with_mails(|mails| current = mails.marked(&old.marker));
            match current {
                Some(mail) => composer::open(composer::Start::Draft(mail)),
                None => toast::show("This draft is no longer available.", None, 5.0),
            }
        }
    });
}

pub fn remove_nudge(old: DraftRevision, done: impl FnOnce(Receipt) + Send + 'static) {
    change_draft(Assistant::Remove(old.clone()), Some(old), done);
}

fn said(count: usize, action: Action) -> String {
    let what = many(count);
    match action {
        Action::Archive => format!("Agent archived {what}"),
        Action::Inbox => format!("Agent moved {what} to Inbox"),
        Action::Read => format!("Agent marked {what} as read"),
        Action::Unread => format!("Agent marked {what} as unread"),
        Action::Flag => format!("Agent flagged {what}"),
        Action::Unflag => format!("Agent took the flag off {what}"),
        Action::Snooze(until) => format!("Agent snoozed {what} until {}", when::in_mail(until, when::now())),
        Action::Remind(until) => format!("Agent set a reminder for {}", when::in_mail(until, when::now())),
        Action::Unremind => "Agent canceled a reminder".into(),
        Action::Label(_) => format!("Agent put a label on {what}"),
        Action::Unlabel(_) => format!("Agent took a label off {what}"),
        Action::Trash | Action::Spam | Action::Move(..) | Action::Pin | Action::Unpin => format!("Agent changed {what}"),
    }
}

/// From now on this is the meeting that Claude may read about, or none.
pub fn prepares(one: Option<Meeting>) {
    MEETING.set(one);
}

/// From now on this is the client whose agreements Claude may note, or none.
pub fn settles(one: Option<Client>) {
    CLIENT.set(one);
}

/// From now on this is the call whose summary may be written, or none.
pub fn sums(one: Option<u32>) {
    CALL.set(one);
}

/// For what the app itself writes in the same way, on a thread that is not the one of the window.
pub fn desk(dir: &std::path::Path) -> Result<agent::desk::Desk, String> {
    agent::desk::Desk::open(dir, Arc::new(Mac))
}

struct Mac;

impl App for Mac {
    fn is_open(&self) -> bool {
        IS_OPEN.load(Ordering::Relaxed)
    }

    fn find(&self, text: &str, account: Option<u16>) -> Option<Vec<u32>> {
        let text = text.to_string();
        there(LATER, move |tell| with_mails(|mails| mails.look(&text, account, move |found| _ = tell.send(found))))
    }

    fn act(&self, mails: &[u32], action: Action) -> Receipt {
        if matches!(action, Action::Trash | Action::Spam) { return Receipt::Rejected; }
        let mails = mails.to_vec();
        there(SOON, move |tell| {
            let mut targets = vec![];
            with_mails(|all| targets = all.targets(&mails, action).into_iter()
                .filter(|one| one.flags & engine::index::DRAFT == 0).map(|one| one.id).collect());
            if targets.is_empty() { return drop(tell.send(Receipt::Rejected)); }
            let name = (action != Action::Read).then(next_name);
            submit(Assistant::Act { mails: targets, action, name: name.unwrap_or(0) }, move |receipt| {
                if receipt == Receipt::Applied {
                    if let Some(name) = name {
                        DONE.with_borrow_mut(|done| {
                            done.push(name);
                            if done.len() > KEPT { done.remove(0); }
                        });
                    }
                    if matches!(action, Action::Archive | Action::Move(..) | Action::Snooze(_)) {
                        crate::reader::gone(&mails);
                    }
                    toast::show(&said(mails.len(), action), name.map(|name| ("Undo", Box::new(move || take_back(name, None)) as Box<dyn Fn()>)), 8.0);
                }
                _ = tell.send(receipt);
            });
        }).unwrap_or(Receipt::Unknown)
    }

    fn undo(&self) -> Receipt {
        there(SOON, |tell: Sender<Receipt>| {
            match DONE.with_borrow(|done| done.last().copied()) {
                Some(name) => take_back(name, Some(tell)),
                None => _ = tell.send(Receipt::Expired),
            }
        }).unwrap_or(Receipt::Unknown)
    }

    fn origin(&self, mail: u32) -> Option<Origin> {
        there(LATER, move |tell| with_mails(|mails| mails.tell(Event::Whole(mail, Box::new(move |whole| _ = tell.send(whole.map(|whole| whole.origin())))))))?
    }

    fn writer(&self, address: &str) -> Option<Writer> {
        let address = address.to_string();
        there(SOON, move |tell| {
            let (name, (cc, bcc), which, quotes) = settings::with(|settings| (settings.sender(&address), settings.copies(&address), settings.signature_of(&address), settings.include_original));
            _ = tell.send(Writer { name, signature: composer::signature(which), cc, bcc, quotes });
        })
    }

    fn marker(&self, address: &str) -> String {
        composer::marker(address)
    }

    fn draft(&self, paper: Paper, expected: Option<DraftRevision>, automatic: bool) -> Receipt {
        there(SOON, move |tell| {
            let command = Assistant::Draft { paper, expected: expected.clone(), automatic };
            change_draft(command, expected, move |receipt| {
                if matches!(receipt, Receipt::Saved(_)) {
                    toast::show("Agent saved a draft in Drafts.", None, 8.0);
                }
                _ = tell.send(receipt);
            });
        }).unwrap_or(Receipt::Unknown)
    }

    fn is_writing(&self, marker: &str) -> Option<bool> {
        let marker = marker.to_string();
        there(SOON, move |tell| _ = tell.send(composer::is_writing(&marker)))
    }

    fn before(&self) -> Option<Before> {
        there(SOON, |tell| _ = tell.send(before()))
    }

    fn sorted(&self) {
        DispatchQueue::main().exec_async(crate::relist);
    }

    fn styled(&self) {
        DispatchQueue::main().exec_async(|| {
            crate::style::renew();
            crate::claude::dress();
            crate::prefs::updated();
            toast::show("Your way of writing is noted", Some(("Show", Box::new(crate::style::open))), 10.0);
        });
    }

    fn calendar(&self, from: u32, till: u32, guests: &[String]) -> Option<Result<Calendar, String>> {
        crate::diary::read(from, till, guests)
    }

    fn propose(&self, wish: agenda::Wish) -> Option<Result<(), String>> {
        there(SOON, |tell| _ = tell.send(crate::plan::propose(wish)))
    }

    fn meeting(&self) -> Option<Result<Meeting, String>> {
        there(SOON, |tell| {
            let on = settings::with(|settings| settings.prepares_meetings);
            let one = MEETING.with_borrow(Clone::clone).filter(|_| on);
            _ = tell.send(one.ok_or("The person has not asked for any meeting to be prepared now.".to_string()));
        })
    }

    fn prepared(&self) {
        DispatchQueue::main().exec_async(crate::brief::prepared);
    }

    fn client(&self) -> Option<Result<Client, String>> {
        there(SOON, |tell| _ = tell.send(CLIENT.with_borrow(Clone::clone).ok_or("The person asks about no client now.".to_string())))
    }

    fn agreed(&self) {
        DispatchQueue::main().exec_async(crate::client::agreed);
    }

    fn call(&self) -> Option<Result<u32, String>> {
        there(SOON, |tell| _ = tell.send(CALL.get().ok_or("No call waits for a summary now.".to_string())))
    }

    fn summed(&self) {
        DispatchQueue::main().exec_async(crate::calls::renew);
    }
}
