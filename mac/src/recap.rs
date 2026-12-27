//! The mail after a meeting, from the notes that Granola made of it. It begins only when the person asks for it: then the notes of that one meeting come from Granola, Claude writes a mail from them if the person has let
//! agents in, and it opens in the window for writing. Nothing here sends anything. `agent::granola` speaks with Granola, and `agent::recap` says what Claude gets.
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::sync::{Mutex, PoisonError};

use agenda::{Answer, Event, day};
use agent::claude::{self, Question, Said, Stop, Taste};
use agent::granola::{Found, Key, Line, Listed, Trouble};
use agent::recap::{self, Call, Notes};
use agent::{Helper, Reach};
use dispatch2::DispatchQueue;
use engine::google::Door;
use engine::when;
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSString, NSURL};

use crate::{agents, brief, composer, meeting, net, planner, settings, toast};

/// Claude may take so long for one mail, in milliseconds.
const PATIENCE: u64 = 4 * 60_000;
/// After a meeting is over the person is asked within this, as soon as they look at the window.
const SOON: u32 = 60 * 60;
/// So many notes are offered when it is not clear which ones belong to a meeting.
const CHOICES: usize = 4;

thread_local! {
    /// The meeting that somebody writes about now. There is none at any other time, so nobody can ask for its notes.
    static CALL: RefCell<Option<Call>> = const { RefCell::new(None) };
    static BODY: RefCell<Option<String>> = const { RefCell::new(None) };
    static IS_BUSY: Cell<bool> = const { Cell::new(false) };
    /// Meetings after which the person was asked already.
    static OFFERED: RefCell<HashSet<(String, u32)>> = RefCell::default();
}

/// A key can be good for one time only, so one after the other.
static LINE: Mutex<()> = Mutex::new(());

pub fn is_connected() -> bool {
    net::granola().is_some_and(|key| !key.is_empty())
}

/// What the agent may read now, and only while it writes.
pub fn call() -> Option<Call> {
    CALL.with_borrow(Clone::clone)
}

/// The agent hands over its text.
pub fn written(key: &str, body: String) -> Result<(), String> {
    if CALL.with_borrow(|call| call.as_ref().is_none_or(|call| call.meeting.key != key)) {
        return Err("The person does not wait for this mail any more.".into());
    }
    BODY.set(Some(body));
    Ok(())
}

/// Opens Granola's page in the browser, and waits for what it brings back.
pub fn connect() {
    let trouble = |why: String| DispatchQueue::main().exec_async(move || crate::say("Granola is not connected yet", &why, None));
    let Some(random) = planner::random::<48>() else { return trouble("macOS could not make a safe key for this. Try again.".into()) };
    std::thread::spawn(move || {
        let mut line = Line::new(Key::default(), Box::new(net::courier()));
        let mut door = match Door::ajar(&random, net::sha256) {
            Ok(door) => door,
            Err(why) => return trouble(why.to_string()),
        };
        let entry = match line.enter(&mut door) {
            Ok(entry) => entry,
            Err(why) => return trouble(why.to_string()),
        };
        let page = door.page.clone();
        DispatchQueue::main().exec_async(move || {
            if NSURL::URLWithString(&NSString::from_str(&page)).is_some_and(|page| NSWorkspace::sharedWorkspace().openURL(&page)) {
                toast::show("Granola asks you in your browser whether Mailwoot may see your notes", None, 8.0);
            } else {
                crate::say("Granola is not connected yet", "Your browser did not open. Choose a default browser in System Settings and try again.", None);
            }
        });
        match door.wait() {
            Ok(Ok(code)) => match line.exchange(&entry, &code) {
                Ok(()) => {
                    let _one = LINE.lock().unwrap_or_else(PoisonError::into_inner);
                    let is_kept = net::keep_granola(&line.key.written());
                    DispatchQueue::main().exec_async(move || {
                        crate::prefs::updated();
                        if is_kept {
                            toast::show("Granola is connected. After a meeting you can write the recap from its notes.", None, 8.0);
                        } else {
                            toast::warn("macOS did not keep the key of Granola, so you have to connect it again after a restart.");
                        }
                    });
                }
                Err(why) => trouble(why.to_string()),
            },
            Ok(Err(_)) => DispatchQueue::main().exec_async(|| toast::warn("Granola was not connected, because its page was closed or answered with no.")),
            Err(_) => return,
        }
        crate::forward();
    });
}

pub fn disconnect() {
    std::thread::spawn(|| {
        // Whoever fetches notes now would write their new key after this.
        let _one = LINE.lock().unwrap_or_else(PoisonError::into_inner);
        let is_gone = net::keep_granola("");
        DispatchQueue::main().exec_async(move || {
            crate::prefs::updated();
            if !is_gone {
                toast::warn("macOS did not let go of the key of Granola. Try again.");
            }
        });
    });
}

/// Does something with Granola, not on the thread of the window, and keeps the key that there is after it, also when it did not work.
fn with_line<T: Send + 'static>(act: impl FnOnce(&mut Line) -> Result<T, Trouble> + Send + 'static, then: impl FnOnce(Result<T, Trouble>) + Send + 'static) {
    std::thread::spawn(move || {
        let done = {
            let _one = LINE.lock().unwrap_or_else(PoisonError::into_inner);
            match net::granola().as_deref().and_then(Key::read) {
                None => Err(Trouble::SignIn),
                Some(key) => {
                    let mut line = Line::new(key.clone(), Box::new(net::courier()));
                    let done = act(&mut line);
                    if line.key != key {
                        net::keep_granola(&line.key.written());
                    }
                    done
                }
            }
        };
        DispatchQueue::main().exec_async(move || then(done));
    });
}

/// Writes the mail after this meeting. `settled` is what the person ticked off on the card over it, and `note` what they wrote there.
pub fn write(event: &Event, settled: Vec<String>, note: String) {
    let event = planner::named(event);
    let call = Call { meeting: brief::meeting_of(&event), settled, note, notes: Notes::default() };
    let account = event.account;
    if !is_connected() {
        return open(&account, &call.meeting, &recap::plain(&call));
    }
    if IS_BUSY.replace(true) {
        return toast::warn("The last recap is still being written.");
    }
    toast::wait("Looking for your notes in Granola\u{2026}", 60.0);
    let meeting = call.meeting.clone();
    let look = move |line: &mut Line| match line.find(&meeting)? {
        Found::One(one) => Ok((line.notes(&one)?, vec![])),
        Found::Several(all) => Ok((None, all)),
        Found::Nothing => Ok((None, vec![])),
    };
    with_line(look, move |done| match done {
        Ok((Some(notes), _)) => compose(account, Call { notes, ..call }),
        Ok((None, all)) if !all.is_empty() => choose(account, call, all),
        Ok(_) => without(account, call, "Granola has no summary for this meeting yet", "It can take a few minutes after a meeting until there is one."),
        Err(why) => without(account, call, "Your notes did not come", &why.to_string()),
    });
}

/// Only the person knows which notes belong to this meeting. Those of others would go to the wrong people.
fn choose(account: String, call: Call, mut all: Vec<Listed>) {
    IS_BUSY.set(false);
    toast::hide();
    crate::bring();
    all.truncate(CHOICES);
    let names: Vec<String> = all.iter().map(Listed::shown).collect();
    let title = format!("Which notes belong to \u{201c}{}\u{201d}?", call.meeting.title);
    crate::ask(&title, "Granola has notes from that time, but neither their title nor their people say for sure that they are of this meeting.", &names, move |n| {
        if IS_BUSY.replace(true) {
            return toast::warn("The last recap is still being written.");
        }
        toast::wait("Getting your notes from Granola\u{2026}", 60.0);
        let (one, account, call) = (all[n].clone(), account.clone(), call.clone());
        with_line(move |line| line.notes(&one), move |done| match done {
            Ok(Some(notes)) => compose(account, Call { notes, ..call }),
            Ok(None) => without(account, call, "Granola has no summary for this meeting yet", "It can take a few minutes after a meeting until there is one."),
            Err(why) => without(account, call, "Your notes did not come", &why.to_string()),
        });
    });
}

/// There are no notes, and the person may write without them.
fn without(account: String, call: Call, title: &str, why: &str) {
    IS_BUSY.set(false);
    toast::hide();
    crate::bring();
    crate::ask(title, why, &["Write Without Notes".into()], move |_| open(&account, &call.meeting, &recap::plain(&call)));
}

/// Has Claude write the mail from the notes. Where it may not or cannot, the notes stand in the mail as they are.
fn compose(account: String, call: Call) {
    let plain = recap::plain(&call);
    let meeting = call.meeting.clone();
    if !settings::with(|settings| settings.agents) {
        IS_BUSY.set(false);
        toast::hide();
        return open(&account, &meeting, &plain);
    }
    toast::wait("Claude writes your recap\u{2026}", PATIENCE as f64 / 1_000.0);
    CALL.set(Some(call));
    BODY.set(None);
    let (at, stop, app) = (brief::dir().join("claude"), Stop::default(), agents::way());
    let late = stop.clone();
    crate::later(PATIENCE, move || _ = std::thread::spawn(move || late.now()));
    std::thread::spawn(move || {
        let run = || -> Result<(), String> {
            let program = Helper::Claude.find().ok_or("Claude Code is not on this Mac.")?;
            let (mut wrong, mut over) = (None, false);
            let question = Question { program, at, app, session: None, reach: Reach::Recap, taste: Taste::default(), text: recap::question().into() };
            claude::ask(&question, &stop, |said| match said {
                Said::Wrong(why) => wrong = Some(why),
                Said::Done => over = true,
                _ => {}
            });
            match wrong {
                Some(why) => Err(why),
                None if over => Ok(()),
                None => Err("It took too long.".into()),
            }
        };
        let how = run();
        DispatchQueue::main().exec_async(move || {
            CALL.set(None);
            IS_BUSY.set(false);
            toast::hide();
            // A text that is here is whole, whatever happened after it.
            let text = BODY.take();
            open(&account, &meeting, text.as_deref().unwrap_or(&plain));
            if text.is_none() {
                let why = how.err().map_or(String::new(), |why| format!(" {why}"));
                toast::warn(&format!("Claude could not write it, so your notes are in the mail as they are.{why}"));
            }
        });
    });
}

fn open(account: &str, meeting: &agent::brief::Meeting, text: &str) {
    let to: Vec<String> = meeting.guests.iter().map(|(name, address)| engine::compose::person(name, address)).collect();
    composer::write_for(account, &to.join(", "), &format!("{}: follow-up", meeting.title), text);
}

/// Each half minute: a meeting with others that is over is worth a mail, and one press begins it. Nothing is read before that.
pub fn tick() {
    if IS_BUSY.get() || !is_connected() || !crate::in_sight() {
        return;
    }
    let (now, today) = (when::now(), brief::today());
    let is_over = |event: &&Event| event.end <= now && now < event.end + SOON && !event.whole_day && !event.is_veiled && event.said != Answer::No && !day::people(event).is_empty();
    // The card over a meeting has the same button.
    let last = today.all.iter().filter(is_over).filter(|event| !meeting::is_of(event)).max_by_key(|event| event.end);
    let Some(event) = last.filter(|event| OFFERED.with_borrow_mut(|all| all.insert((event.id.clone(), event.start)))) else { return };
    let own = event.clone();
    toast::show(&format!("{} is over", event.title), Some(("Write Recap", Box::new(move || write(&own, vec![], String::new())))), 20.0);
}
