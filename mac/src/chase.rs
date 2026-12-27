//! Nudges that the person has asked for in advance. `agent::chase` knows which mail waits for an answer and says when a nudge is wanted. Here it is written, by Claude where the person lets agents
//! in and in a few plain words otherwise, and lies ready as a draft. When somebody answers, a nudge that nobody has touched goes away again. Only the person sends one.
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::{Duration, Instant};

use agent::Reach;
use agent::chase::{self, Chase, News, PLANS};
use agent::claude::{self, Question, Said, Stop, Taste};
use agent::desk;
use dispatch2::DispatchQueue;
use engine::when;

use crate::brief::dir;
use crate::composer::{self, Start};
use crate::mails::Mails;
use crate::{agents, settings, toast, with_mails, with_window};

/// Claude gets so long for one, and after that it is written without it.
const PATIENCE: u64 = 5 * 60_000;
/// Where it could not be written, as without a network, it is tried again after this.
const PAUSE: Duration = Duration::from_secs(20 * 60);

thread_local! {
    static LOOKS: Cell<bool> = const { Cell::new(false) };
    /// One is being written right now.
    static WRITES: Cell<bool> = const { Cell::new(false) };
    static TRIED: RefCell<HashMap<u32, Instant>> = RefCell::default();
}

/// When in the morning a nudge is ready: with what was snoozed.
fn minutes() -> u32 {
    settings::with(|settings| u32::from(settings.snooze[1]))
}

/// Looks whether somebody has answered, or whether a nudge is wanted now. `planner` does so each half minute.
pub fn look() {
    if WRITES.get() || chase::open(&dir()).is_empty() || !crate::has_accounts() || LOOKS.replace(true) {
        return;
    }
    with_mails(|mails| mails.chases(minutes(), |news| DispatchQueue::main().exec_async(move || {
        LOOKS.set(false);
        for one in news {
            match one {
                News::Due(one) => due(one),
                News::Answered(one) => answered(&one),
            }
        }
    })));
}

fn due(one: Chase) {
    let Some(at) = one.mail else { return };
    if TRIED.with_borrow(|tried| tried.get(&at.0).is_some_and(|tried| tried.elapsed() < PAUSE)) || WRITES.replace(true) {
        return;
    }
    TRIED.with_borrow_mut(|tried| _ = tried.insert(at.0, Instant::now()));
    let (dir, app, stop) = (dir(), agents::way(), Stop::default());
    let lets_in = settings::with(|settings| settings.agents);
    let late = stop.clone();
    crate::later(PATIENCE, move || _ = std::thread::spawn(move || late.now()));
    let begun = std::thread::Builder::new().name("nudge".into()).spawn(move || {
        let before = desk::written(&dir);
        if lets_in && let Some(program) = claude::find() {
            let question = Question { program, at: dir.join("claude"), app, session: None, reach: Reach::Chase(at.0), taste: Taste::default(), text: chase::question(&one) };
            claude::ask(&question, &stop, |said| if let Said::Wrong(why) = said { eprintln!("Claude wrote no nudge: {why}") });
        }
        let by_claude = desk::written(&dir).difference(&before).next().cloned();
        let marker = match by_claude {
            Some(marker) => Ok(marker),
            None => agents::desk(&dir).and_then(|desk| desk.nudge(at.0, &chase::plain(&one))),
        };
        let done = marker.and_then(|marker| chase::ready(&dir, at, &marker, when::now()).map(|()| marker).map_err(|trouble| trouble.to_string()));
        DispatchQueue::main().exec_async(move || {
            WRITES.set(false);
            match done {
                Ok(marker) => {
                    TRIED.with_borrow_mut(|tried| _ = tried.remove(&at.0));
                    renew();
                    toast::show(&format!("A nudge for {} is ready", one.name()), Some(("Read", Box::new(move || read(&marker)))), 15.0);
                }
                Err(why) => eprintln!("There is no nudge yet: {why}"),
            }
        });
    });
    if begun.is_err() {
        WRITES.set(false);
    }
}

/// Opens the nudge in a window, where the person reads and sends it.
pub fn read(marker: &str) {
    let mut draft = None;
    with_mails(|mails| draft = mails.marked(marker));
    match draft {
        Some(draft) => composer::open(Start::Draft(draft)),
        None => toast::show("This draft is not here any more", None, 5.0),
    }
}

/// Nobody needs the nudge any more. If the person has changed it, it is theirs and stays.
fn answered(one: &Chase) {
    renew();
    if one.draft.is_empty() {
        return;
    }
    let (dir, marker, name) = (dir(), one.draft.clone(), one.name().to_string());
    _ = std::thread::Builder::new().name("nudge".into()).spawn(move || {
        let Some(draft) = agents::desk(&dir).ok().and_then(|desk| desk.untouched(&marker)) else { return };
        DispatchQueue::main().exec_async(move || {
            agents::remove_nudge(draft, move |receipt| {
                if receipt == engine::worker::Receipt::Applied {
                    renew();
                    toast::show(&format!("{name} has answered, so the nudge is gone"), None, 8.0);
                }
            });
        });
    });
}

/// What the person has chosen for the mail that they write under this name.
pub fn wanted(marker: &str) -> Option<usize> {
    let all = chase::open(&dir());
    let one = all.iter().find(|one| !marker.is_empty() && one.marker == marker && one.mail.is_none())?;
    PLANS.iter().position(|plan| *plan.1 == *one.steps)
}

/// The person wants this plan for the mail with this name, or none.
pub fn want(marker: &str, plan: Option<usize>) {
    let steps = plan.and_then(|n| PLANS.get(n)).map(|plan| plan.1.to_vec()).unwrap_or_default();
    keep(chase::set(&dir(), Chase { marker: marker.into(), steps, ..Chase::default() }));
}

/// The mail with this name leaves at this time, or with 0 it does not after all.
pub fn leaves(marker: &str, at: u32, account: &str, to: Option<(String, String)>, title: &str) {
    if wanted(marker).is_some() {
        keep(chase::leaves(&dir(), marker, at, |one| if let Some(to) = to { (one.account, one.to, one.title) = (account.into(), to, title.into()) }));
    }
}

/// It stays with what the person has. Only where it cannot be written down they hear of it, because then no nudge would come.
fn keep(done: std::io::Result<()>) {
    if let Err(trouble) = done {
        toast::warn(&format!("The nudges could not be noted: {trouble}"));
    }
}

/// The one that waits in the conversation of this mail.
pub fn of(mail: u32) -> Option<Chase> {
    let mut found = None;
    with_mails(|mails| found = mails.opened(mail).and_then(|open| chase::with(mails.dir(), &[(open.mail, open.date)])));
    found
}

/// "on Thursday", or the day itself where that is further away.
pub fn day(time: u32) -> String {
    let now = when::now();
    if time <= now {
        "today".into()
    } else if time < when::midnight(now, -7) {
        format!("on {}", when::DAYS[when::weekday(time)])
    } else {
        format!("on {}", when::on_which_day(time, now))
    }
}

/// What a row in Follow Up says about it.
pub fn told(one: &Chase) -> Option<String> {
    if !one.draft.is_empty() {
        return Some("A nudge is ready".into());
    }
    one.due(minutes()).map(|due| format!("Nudge {}", day(due)))
}

/// Asks when nudges are to be ready for a mail that was sent already.
pub fn ask(mail: u32) {
    let (mut open, mut account) = (None, String::new());
    with_mails(|mails| {
        open = mails.opened(mail).filter(|open| open.mine);
        account = mails.address_of(mail);
    });
    let Some(open) = open else { return };
    let (now, sent) = (when::now(), when::midnight(open.date, 0));
    // The days count from today, because the mail may be some days old.
    let gone = u16::try_from((when::midnight(now, 0).saturating_sub(sent) + 43_200) / 86_400).unwrap_or(0);
    let first = |days: u16| Chase { mail: Some((open.mail, open.date)), steps: vec![days], ..Chase::default() }.due(minutes()).unwrap_or(now);
    let plans: Vec<(String, String, u32, Vec<u16>)> = PLANS.iter().map(|(name, steps)| {
        let steps: Vec<u16> = steps.iter().enumerate().map(|(n, days)| if n == 0 { days + gone } else { *days }).collect();
        (name.to_string(), format!("First {}", day(first(steps[0]))), first(steps[0]), steps)
    }).collect();
    let choices = plans.iter().map(|(name, time, at, _)| (name.clone(), time.clone(), *at)).collect();
    let (to, title, at) = ((open.name.clone(), open.address.clone()), open.subject.clone(), (open.mail, open.date));
    with_window(|w| crate::moment::ask(&w.window, "Nudge if Nobody Answers", "Have It Ready", choices, move |until| {
        let own = || vec![u16::try_from((when::midnight(until, 0).saturating_sub(sent) + 43_200) / 86_400).unwrap_or(1).max(1)];
        let steps = plans.iter().find(|plan| plan.2 == until).map_or_else(own, |plan| plan.3.clone());
        let one = Chase { account: account.clone(), to: to.clone(), title: title.clone(), steps, mail: Some(at), ..Chase::default() };
        let due = one.due(minutes()).unwrap_or(until);
        keep(chase::set(&dir(), one));
        renew();
        toast::show(&format!("If nobody answers, a nudge is ready {}", day(due)), Some(("Undo", Box::new(move || {
            keep(chase::stop(&dir(), at));
            renew();
        }))), 8.0);
    }));
}

/// No nudges any more for the conversations of these mails.
pub fn stop(mails: &[u32]) {
    let all: Vec<Chase> = mails.iter().filter_map(|mail| of(*mail)).collect();
    all.iter().filter_map(|one| one.mail).for_each(|mail| keep(chase::stop(&dir(), mail)));
    renew();
    if let [one] = &all[..] {
        let one = one.clone();
        toast::show(&format!("No more nudges for {}", one.name()), Some(("Undo", Box::new(move || {
            keep(chase::set(&dir(), one.clone()));
            renew();
        }))), 6.0);
    }
}

fn renew() {
    crate::relist();
    crate::brief::renew();
    with_mails(Mails::counts);
}
