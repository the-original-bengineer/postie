//! Which file goes along with a mail that keeps a promise from a call. `agent::calls::enclose` judges, and here is what it needs: the files on this Mac by their names, from Spotlight. That goes on beside
//! everything else and is known a moment later. What the person has said about the file always counts for more.
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, UNIX_EPOCH};

use agent::calls::Call;
use agent::calls::enclose::{self, Fit, Found, Local};
use agent::calls::letter::{Choice, File, Source};
use block2::RcBlock;
use dispatch2::DispatchQueue;
use engine::when;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSModalResponse, NSModalResponseOK, NSOpenPanel, NSWorkspace};
use objc2_foundation::NSString;

use super::{change, shown_anew};
use crate::{composer, files, toast, with_front_window, with_mails};

/// Spotlight has so long, and gives so many files.
const LONG: Duration = Duration::from_secs(4);
const MOST: usize = 2_000;
/// What was found is looked for again after this, because the person may have made the file since.
const AGAIN: Duration = Duration::from_secs(60);

type Key = (u32, String);

#[derive(Default)]
struct Known {
    found: Option<Arc<Found>>,
    /// When it was looked for last.
    since: Option<Instant>,
}

thread_local! {
    /// What was found for a call and the words for what was promised in it.
    static KNOWN: RefCell<HashMap<Key, Known>> = RefCell::default();
}

/// What goes along with one of these mails, as far as anybody knows.
#[derive(Clone, Debug, PartialEq)]
pub enum Goes {
    /// It says all there is, so nothing was promised to hang on it. Or the person wants none.
    Nothing,
    Looks,
    /// This one, and why.
    With(File, String),
    /// One of these, each with what speaks for it. The person says which.
    Which(Vec<(File, String)>),
    /// Nothing was found.
    Missing,
}

impl Goes {
    /// Whether the person has something to say before the mail is as it should be.
    pub fn is_open(&self) -> bool {
        matches!(self, Self::Looks | Self::Which(_) | Self::Missing)
    }

    pub fn chosen(self) -> Option<File> {
        if let Self::With(file, _) = self { Some(file) } else { None }
    }
}

/// What goes along with the mail for this promise. Where nobody has looked for it yet, that begins now.
pub fn file(call: &Call, n: usize) -> Goes {
    let Some(letter) = call.summary.tasks.get(n).and_then(|task| task.letter.as_ref()) else { return Goes::Nothing };
    if letter.thing.is_empty() && !matches!(letter.choice, Choice::This(_)) {
        return Goes::Nothing;
    }
    let names: Vec<&str> = call.guests.iter().filter(|guest| letter.to.contains(&guest.1)).map(|guest| agenda::day::first(&guest.0)).filter(|name| !name.is_empty()).collect();
    judge(&letter.choice, known(call, &letter.thing).as_deref(), &agenda::day::list(&names, 2), when::now())
}

fn judge(choice: &Choice, found: Option<&Found>, to: &str, now: u32) -> Goes {
    let told = |fit: &Fit| (fit.file.clone(), fit.told(to, now));
    match (choice, found) {
        (Choice::Without, _) => Goes::Nothing,
        (Choice::This(file), found) => Goes::With(file.clone(), found.and_then(|found| found.fits.iter().find(|fit| fit.file == *file)).map_or("You chose this one".into(), |fit| format!("You chose this one. {}", told(fit).1))),
        (Choice::Open, None) => Goes::Looks,
        (Choice::Open, Some(found)) => match &found.fits[..] {
            [] => Goes::Missing,
            [first, ..] if found.is_sure => { let (file, why) = told(first); Goes::With(file, why) }
            all => Goes::Which(all.iter().map(told).collect()),
        },
    }
}

/// The promises that go with the recap of this call, each with its file.
pub fn with_recap(call: &Call) -> Vec<(usize, Goes)> {
    // Without a text that somebody has written, no line of it can say that a file is attached.
    if call.recap.text.is_empty() { vec![] } else { call.letters().0.into_iter().map(|n| (n, file(call, n))).collect() }
}

/// The other files that were found for this promise.
pub fn others(call: &Call, n: usize) -> Vec<File> {
    let Some(letter) = call.summary.tasks.get(n).and_then(|task| task.letter.as_ref()) else { return vec![] };
    let now = file(call, n).chosen();
    known(call, &letter.thing).map(|found| found.fits.iter().map(|fit| fit.file.clone()).filter(|file| Some(file) != now.as_ref()).collect()).unwrap_or_default()
}

fn known(call: &Call, thing: &str) -> Option<Arc<Found>> {
    if thing.is_empty() {
        return None;
    }
    let key = (call.id, thing.to_string());
    let (found, begins) = KNOWN.with_borrow_mut(|all| {
        let one = all.entry(key.clone()).or_default();
        let begins = one.since.is_none_or(|since| since.elapsed() > AGAIN);
        if begins {
            one.since = Some(Instant::now());
        }
        (one.found.clone(), begins)
    });
    if begins {
        look(key, Arc::new(call.clone()));
    }
    found
}

fn look((id, thing): Key, call: Arc<Call>) {
    with_mails(|mails| mails.clients(move |firms| {
        let query = enclose::query(&thing, &call, &firms);
        // The mail goes on meanwhile.
        std::thread::spawn(move || {
            let (local, is_all) = query.map_or((vec![], true), |query| on_this_mac(&query));
            DispatchQueue::main().exec_async(move || with_mails(|mails| {
                let key = (id, thing.clone());
                mails.enclosed(thing, call, local, move |mut found| {
                    // Another one that fits as well may be among those that nobody has seen.
                    found.is_sure &= is_all;
                    DispatchQueue::main().exec_async(move || came(key, found));
                });
            }));
        });
    }));
}

fn came(key: Key, found: Found) {
    let is_new = KNOWN.with_borrow_mut(|all| {
        let one = all.entry(key).or_default();
        let is_new = one.found.as_deref() != Some(&found);
        one.found = Some(Arc::new(found));
        is_new
    });
    if is_new {
        shown_anew();
    }
}

/// The files of the person that Spotlight has for this, with the time of their last change, and whether these are all.
fn on_this_mac(query: &str) -> (Vec<Local>, bool) {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    let Ok(mut child) = Command::new("/usr/bin/mdfind").arg("-onlyin").arg(&home).arg(query).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else { return (vec![], false) };
    let Some(out) = child.stdout.take() else { return (vec![], false) };
    let child = Arc::new(Mutex::new(child));
    let end = |child: &Mutex<Child>| { let mut child = child.lock().unwrap_or_else(PoisonError::into_inner); _ = child.kill(); _ = child.wait(); };
    let (late, since) = (child.clone(), Instant::now());
    std::thread::spawn(move || {
        std::thread::sleep(LONG);
        end(&late);
    });
    let lines = BufReader::new(out).lines().map_while(Result::ok).map(PathBuf::from).filter(|path| enclose::is_own(path, &home)).take(MOST);
    let all: Vec<Local> = lines.map(|path| {
        let changed = std::fs::metadata(&path).and_then(|about| about.modified()).ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok()).map_or(0, |time| u32::try_from(time.as_secs()).unwrap_or(0));
        Local { path, changed }
    }).collect();
    end(&child);
    let is_all = all.len() < MOST && since.elapsed() < LONG;
    (all, is_all)
}

/// The person has said what goes along.
pub fn say(id: u32, n: usize, choice: Choice) {
    change(id, |call| if let Some(letter) = call.summary.tasks.get_mut(n).and_then(|task| task.letter.as_mut()) { letter.choice = choice });
}

/// The person looks for the file themselves.
pub fn choose(id: u32, n: usize) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let panel = NSOpenPanel::openPanel(mtm);
    panel.setAllowsMultipleSelection(false);
    panel.setCanChooseDirectories(false);
    panel.setPrompt(Some(&NSString::from_str("Choose")));
    let chosen = panel.clone();
    let done = RcBlock::new(move |button: NSModalResponse| if button == NSModalResponseOK && let Some(path) = chosen.URLs().firstObject().and_then(|url| url.path()) {
        let path = PathBuf::from(path.to_string());
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        say(id, n, Choice::This(File { name, source: Source::Mac(path) }));
    });
    with_front_window(|window| panel.beginSheetModalForWindow_completionHandler(window, &done));
}

/// Shows the person what is in a file.
pub fn open(file: &File) {
    match &file.source {
        Source::Mac(path) if path.exists() => _ = NSWorkspace::sharedWorkspace().openURL(&files::url(path)),
        Source::Mac(_) => toast::warn("This file is not there any more. Choose it again."),
        Source::Mail { mail, date, n } => if is_there(*mail, *date) { files::get(*mail, *n, files::Want::Open) } else { toast::warn("The mail with this file is not here any more. Choose the file again.") },
    }
}

fn is_there(mail: u32, date: u32) -> bool {
    let mut is_there = false;
    with_mails(|mails| is_there = mails.is_of(mail, date));
    is_there
}

/// Notes down that the promise goes with the mail with this marker, and with which file.
pub fn goes(call: &mut Call, n: usize, marker: &str, file: Option<&File>) {
    if let Some(letter) = call.summary.tasks.get_mut(n).and_then(|task| task.letter.as_mut()) {
        letter.marker = marker.into();
        if let Some(file) = file {
            letter.choice = Choice::This(file.clone());
        }
    }
}

/// Puts the file into the mail with this marker.
pub fn enclose(marker: &str, file: &File) {
    match &file.source {
        Source::Mac(path) => composer::attach_to(marker, path),
        Source::Mail { mail, date, .. } if is_there(*mail, *date) => composer::attach_from(marker, *mail, &file.name),
        Source::Mail { .. } => toast::warn(&format!("The mail with \u{201c}{}\u{201d} is not here any more, so nothing is attached.", file.name)),
    }
}

#[cfg(test)]
mod tests {
    use agent::calls::enclose::Where;

    use super::*;

    #[test]
    fn a_file_goes_along_only_when_it_is_sure_or_was_chosen() {
        let file = |name: &str| File { name: name.into(), source: Source::Mac(format!("/Users/ann/{name}").into()) };
        let fit = |name: &str| Fit { file: file(name), place: Where::Mac, date: 0, is_theirs: true, is_whole: true };
        let found = |names: &[&str], is_sure: bool| Found { fits: names.iter().map(|name| fit(name)).collect(), is_sure };
        let judge = |choice: &Choice, found: Option<&Found>| judge(choice, found, "Laura", 1_000);
        assert_eq!(judge(&Choice::Open, Some(&found(&["a.pdf"], true))).chosen(), Some(file("a.pdf")));
        for open in [judge(&Choice::Open, None), judge(&Choice::Open, Some(&found(&["a.pdf", "b.pdf"], false))), judge(&Choice::Open, Some(&found(&["a.pdf"], false))), judge(&Choice::Open, Some(&Found::default()))] {
            assert!(open.is_open() && open.chosen().is_none());
        }
        assert_eq!(judge(&Choice::Without, Some(&found(&["a.pdf"], true))), Goes::Nothing);
        assert_eq!(judge(&Choice::This(file("b.pdf")), Some(&found(&["a.pdf"], true))).chosen(), Some(file("b.pdf")));
    }
}
