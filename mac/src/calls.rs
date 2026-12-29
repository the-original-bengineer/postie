//! All recorded calls, and what can be done with one: name its voices, link it to a client and a mail, play it, write in its notes, and give it to somebody. `page` draws the list of them and the
//! page of each. `agent::calls` keeps them in the folder of the mail and `recorder` makes them. Nothing leaves this Mac before the person sends it.
mod letters;
pub mod page;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};

use agent::brief as notes;
use agent::calls::letter::File;
use agent::calls::recap::were_all_on;
use agent::calls::{self, Call, Point, Share, Task, Voice};
use dispatch2::DispatchQueue;
use engine::firms::{self, Firm};
use engine::people::Person;
use engine::place::Folder;
use engine::when;
use objc2::rc::Retained;
use objc2::{AnyThread, MainThreadMarker, MainThreadOnly, msg_send};
use objc2_app_kit::{NSFont, NSPrintInfo, NSPrintJobSavingURL, NSPrintOperation, NSPrintSaveJob, NSSound, NSTextView};
use objc2_foundation::{NSRange, NSString};
use letters::Goes;
pub use page::{Card, Do, FOOT, fill, is_shared, list, of_client, player};

use crate::brief::{dir, own_name};
use crate::client::named;
use crate::draw::rect;
use crate::mails::Place;
use crate::stead::{self, What};
use crate::{composer, files, panes, reader, recorder, toast, with_mails, with_window};

/// So many over a conversation.
const OVER: usize = 3;
/// So many conversations to choose from.
const CHOICES: usize = 10;
/// What was said and found stands so far under the upper edge of the page.
const ABOVE: f64 = 90.0;
/// A call that was taken away can come back for so many seconds.
const BACK: u64 = 10;

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum Tab {
    #[default]
    Summary,
    Said,
    Notes,
}

#[derive(Default)]
struct State {
    all: Vec<Arc<Call>>,
    /// What stands in the summaries that somebody is to do, by the call.
    tasks: Vec<(u32, Vec<Task>)>,
    known: bool,
    /// They are being read right now, and there was something new since that began.
    loads: bool,
    stale: bool,
    chosen: Option<u32>,
    tab: Tab,
    share: Share,
    /// The person gives this call another title right now.
    renames: bool,
    hidden: HashSet<u32>,
    gone: HashSet<u32>,
    firms: Arc<Vec<Firm>>,
    /// The conversations that a call can belong to: which mail, its date, and what it is about.
    choices: (u32, Vec<(u32, u32, String)>),
    sound: Option<(u32, Retained<NSSound>)>,
    /// The mails to the others that were opened just now, by their markers, and which call each is about.
    mails: HashMap<String, u32>,
    /// The second of this call that the person was brought to. What was said then has a ground of its own, and once it was laid out the page goes there.
    moment: Option<(u32, f32)>,
    is_there: bool,
    /// The words behind this line of the summary are open.
    open: Option<usize>,
    /// The person types the name of this voice, because it is nobody who was invited.
    asks: Option<u16>,
    /// The person looks for another mail that the call belongs to.
    links: bool,
    /// Where the person writes, for which call, and what was saved of it.
    writes: Option<(u32, Retained<NSTextView>, String)>,
    typed: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
}

/// The mail that a call belongs to, each with its date. The thread of the list asks for it as well.
static LINKED: RwLock<Option<Arc<HashSet<(u32, u32)>>>> = RwLock::new(None);

pub fn linked() -> Arc<HashSet<(u32, u32)>> {
    LINKED.read().unwrap_or_else(PoisonError::into_inner).clone().unwrap_or_default()
}

/// Reads the calls, once. After that only `renew` does. Beside their list one of them is always open.
pub fn want() {
    if !STATE.with_borrow(|state| state.known) {
        return load();
    }
    if is_here() && panes::kind() != panes::Kind::Off && chosen().is_none() && let Some(first) = shown().first() {
        choose(Some(first.id));
    }
}

/// Reads the calls if nobody has yet, and opens none of them.
pub fn want_all() {
    if !STATE.with_borrow(|state| state.known) {
        load();
    }
}

/// Something about the calls is different now.
pub fn renew() {
    load();
}

fn load() {
    if STATE.with_borrow_mut(|state| { state.stale = true; std::mem::replace(&mut state.loads, true) }) {
        return;
    }
    STATE.with_borrow_mut(|state| state.stale = false);
    let dir = dir();
    std::thread::spawn(move || {
        let all = calls::all(&dir);
        DispatchQueue::main().exec_async(move || loaded(all));
    });
}

fn loaded(all: Vec<Call>) {
    let again = STATE.with_borrow_mut(|state| {
        (state.all, state.known, state.loads) = (all.into_iter().map(Arc::new).collect(), true, false);
        state.stale
    });
    if again {
        return load();
    }
    let mail: HashSet<(u32, u32)> = shown().iter().filter_map(|call| call.mail).collect();
    let is_new = *linked() != mail;
    *LINKED.write().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(mail));
    if is_new {
        crate::relist();
    }
    crate::anything::stocked();
    let tasks: Vec<(u32, Vec<Task>)> = shown().iter().filter(|call| !call.summary.tasks.is_empty()).map(|call| (call.id, call.summary.tasks.clone())).collect();
    if STATE.with_borrow_mut(|state| { let is_new = state.tasks != tasks; state.tasks = tasks; is_new }) {
        // What was promised in a call stands there too.
        crate::brief::renew();
    }
    reader::all().iter().for_each(|reader| reader.paper.called());
    with_window(|w| {
        w.places.setNeedsDisplay(true);
        if w.place().folder == Folder::Calls { w.tell() }
    });
    if stead::is(What::Calls) || stead::is(What::Client) || is_here() {
        stead::renew();
    }
}

/// The file for a mail after a call was found, or none was.
fn shown_anew() {
    crate::brief::renew();
    reader::all().iter().for_each(|reader| reader.paper.called());
    if stead::is(What::Calls) {
        stead::renew();
    }
}

fn is_here() -> bool {
    let mut here = false;
    with_window(|w| here = w.place().folder == Folder::Calls);
    here
}

/// All of them without those that the person has taken away, the newest first.
pub fn shown() -> Vec<Arc<Call>> {
    STATE.with_borrow(|state| state.all.iter().filter(|call| !state.hidden.contains(&call.id)).cloned().collect())
}

fn chosen() -> Option<Arc<Call>> {
    STATE.with_borrow(|state| state.chosen).and_then(one_of)
}

/// Whether this meeting was recorded. Its notes and the mail after it belong to that call then.
pub fn has(event: &str) -> bool {
    want_all();
    !event.is_empty() && shown().iter().any(|call| call.event == event)
}

/// The call whose page the person sees, with its title.
pub fn seen() -> Option<(u32, String)> {
    chosen().filter(|_| is_here()).map(|call| (call.id, call.title.clone()))
}

/// Whether anything was recorded yet.
pub fn are_there() -> bool {
    want_all();
    count() > 0
}

/// How many there are.
fn count() -> u32 {
    STATE.with_borrow(|state| state.all.iter().filter(|call| !state.hidden.contains(&call.id)).count() as u32)
}

fn typed() -> String {
    let mut typed = String::new();
    with_window(|w| typed = w.header.typed().trim().to_string());
    typed
}

/// Those in the list: all of them, or the ones with every word that the person has typed.
fn listed() -> Vec<Arc<Call>> {
    let words: Vec<String> = typed().to_lowercase().split_whitespace().map(String::from).collect();
    shown().into_iter().filter(|call| calls::fits(call, &words)).collect()
}

/// The small line under the name of the place.
pub fn tell() -> String {
    if !STATE.with_borrow(|state| state.known) { String::new() } else if typed().is_empty() { format!("{} recorded", count()) } else { format!("{} found", listed().len()) }
}

/// The one after or before the open one in the list. Says whether the list of calls is there at all.
pub fn step(by: isize) -> bool {
    stead::with_list(|list| {
        let all = listed();
        let now = STATE.with_borrow(|state| state.chosen).and_then(|id| all.iter().position(|call| call.id == id));
        let Some(last) = all.len().checked_sub(1) else { return };
        let next = now.map_or(0, |now| now.saturating_add_signed(by).min(last));
        page::reveal(list, next);
        pick(Some(all[next].id));
    })
}

fn one_of(id: u32) -> Option<Arc<Call>> {
    STATE.with_borrow(|state| state.all.iter().find(|call| call.id == id && !state.hidden.contains(&id)).cloned())
}

/// The newest calls that belong to a conversation with these mails.
pub fn with(mails: &[u32]) -> Vec<Card> {
    want();
    let mut is_of = vec![];
    with_mails(|all| STATE.with_borrow(|state| is_of = state.all.iter().filter(|call| !state.hidden.contains(&call.id)).filter(|call| call.mail.is_some_and(|(mail, date)| mails.contains(&mail) && all.is_of(mail, date))).take(OVER).cloned().collect()));
    is_of.iter().enumerate().map(|(n, call)| Card::new(call, n == 0)).collect()
}

/// Calls for this client, with their recording IDs and actual start times.
pub fn of(place: &str) -> Vec<(u32, u32, String, String)> {
    want();
    shown().into_iter().filter(|call| call.client == place).map(|call| (call.id, call.start(), call.title.clone(), page::how_long(&call))).collect()
}

/// Does what the person has pressed on that card.
pub fn act(id: u32, what: Do) {
    match what {
        Do::Open => open(id),
        Do::Read => follow_up(id, false),
        Do::Send => follow_up(id, true),
        Do::Choose => open_at(id, None),
        Do::Dismiss => {
            change(id, |call| call.recap.is_off = true);
            toast::show("The recap stays on the page of the call", Some(("Undo", Box::new(move || change(id, |call| call.recap.is_off = false)))), 6.0);
        }
    }
}

/// Goes to this call from somewhere else in the app.
pub fn open(id: u32) {
    with_window(|w| {
        w.window.makeKeyAndOrderFront(None);
        if !w.header.typed().trim().is_empty() {
            w.header.search("");
        }
        if w.place().folder != Folder::Calls {
            w.places.choose(Place { account: None, folder: Folder::Calls });
        }
    });
    pick(Some(id));
}

/// The same, and goes to these words if somebody has said them in it.
pub fn open_at(id: u32, said: Option<String>) {
    STATE.with_borrow_mut(|state| state.tab = if said.is_some() { Tab::Said } else { Tab::Summary });
    open(id);
    let Some(said) = said else { return };
    // The page is made in the next turn, so this comes after it.
    crate::later(60, move || if STATE.with_borrow(|state| state.chosen) == Some(id) {
        stead::with_page(|page| {
            let y = page.seek(&said);
            page.seek("");
            y.inspect(|y| stead::scroll((y - ABOVE).max(0.0)));
        });
    });
}

/// Goes to a call that a helper has named, and to what was said at this second. It can be gone by now.
pub fn show(id: u32, at: Option<f32>) {
    if is_hidden(id) || calls::of(&dir(), id).is_none() {
        return toast::show("This call is not here any more", None, 5.0);
    }
    crate::brief::close();
    open_moment(id, at);
}

/// Goes to what was said in a call at this second. The next press on the button plays it from there. Where nobody knows when it was, only the call opens.
pub fn open_moment(id: u32, at: Option<f32>) {
    let from = at.and_then(|at| Some(one_of(id).map_or_else(|| calls::of(&dir(), id), |call| Some((*call).clone()))?.around(at).first()?.from));
    open_at(id, None);
    let Some(from) = from else { return };
    STATE.with_borrow_mut(|state| (state.tab, state.moment, state.is_there) = (Tab::Said, Some((id, from)), false));
    if !is_playing(id) {
        cue(id, from);
    }
}

/// Opens a call, or shows only the list where the page would lie over it.
fn pick(id: Option<u32>) {
    let is_new = STATE.with_borrow(|state| state.chosen) != id;
    page::close_share();
    choose(id);
    with_window(|w| w.reader.close(None));
    want();
    stead::renew();
    if is_new {
        stead::scroll(0.0);
    }
}

/// Where the page of a call lies over the list, it goes. Says whether there was one.
pub fn back() -> bool {
    let is_over = is_here() && panes::kind() == panes::Kind::Off && STATE.with_borrow(|state| state.chosen).is_some();
    if is_over {
        choose(None);
        stead::renew();
    }
    is_over
}

fn choose(id: Option<u32>) {
    id.into_iter().for_each(crate::tray::opened);
    keep_notes();
    let old = STATE.with_borrow_mut(|state| {
        if state.chosen != id {
            (state.renames, state.open, state.asks, state.links, state.moment) = (false, None, None, false, None);
        }
        state.chosen = id;
        if state.sound.as_ref().map(|sound| sound.0) != id { state.sound.take() } else { None }
    });
    old.inspect(|(_, sound)| _ = sound.stop());
    with_mails(|mails| mails.clients(|firms| DispatchQueue::main().exec_async(move || STATE.with_borrow_mut(|state| state.firms = firms))));
    if let Some(call) = id.and_then(|id| calls::of(&dir(), id)) {
        look_for_mail(&call);
    }
}

/// Finds the conversations that this call can belong to.
fn look_for_mail(call: &Call) {
    let guests: Vec<&str> = call.guests.iter().map(|guest| guest.1.as_str()).collect();
    let query = if !call.client.is_empty() { firms::search(&call.client) } else if !guests.is_empty() { notes::with(&guests) } else { return STATE.with_borrow_mut(|state| state.choices = (call.id, vec![])) };
    let id = call.id;
    with_mails(|mails| mails.look(&query, None, move |found| DispatchQueue::main().exec_async(move || {
        let (mut all, now) = (vec![], when::now());
        with_mails(|mails| all = mails.latest(&found, CHOICES).into_iter().map(|one| (one.mail, one.date, format!("{}, {} {}", if one.subject.trim().is_empty() { "(No Subject)" } else { &one.subject }, one.name, when::in_list(one.date, now)))).collect());
        STATE.with_borrow_mut(|state| state.choices = (id, all));
        if stead::is(What::Calls) {
            stead::renew();
        }
    })));
}

/// Changes a call and shows it.
fn change(id: u32, act: impl FnOnce(&mut Call)) {
    if let Err(trouble) = calls::change(&dir(), id, act) {
        toast::warn(&format!("The call could not be saved. {trouble}"));
    }
    renew();
}

/// Takes a call away. It can come back for some seconds, and then its folder goes.
pub fn hide(id: u32) {
    STATE.with_borrow_mut(|state| {
        state.hidden.insert(id);
        if state.chosen == Some(id) {
            state.chosen = None;
        }
    });
    renew();
    toast::until("Call deleted", ("Undo", Box::new(move || {
        if is_gone(id) {
            return;
        }
        STATE.with_borrow_mut(|state| _ = state.hidden.remove(&id));
        renew();
        // The summary was not worth writing a moment ago.
        if calls::of(&dir(), id).is_some_and(|call| call.end > 0 && call.summary.is_empty()) && recorder::doing(id).is_none() {
            recorder::sum(id);
        }
    })), BACK as f64);
    crate::later(BACK * 1000 + 1500, move || if is_hidden(id) { remove(id) });
}

fn remove(id: u32) {
    STATE.with_borrow_mut(|state| _ = state.gone.insert(id));
    if let Err(trouble) = calls::remove(&dir(), id) {
        eprintln!("A call could not be deleted: {trouble}");
    }
    renew();
}

pub fn is_hidden(id: u32) -> bool {
    STATE.with_borrow(|state| state.hidden.contains(&id))
}

pub fn is_gone(id: u32) -> bool {
    STATE.with_borrow(|state| state.gone.contains(&id))
}

/// The app ends, so nobody will take back what was deleted.
pub fn leave() {
    keep_notes();
    let all: Vec<u32> = STATE.with_borrow(|state| state.hidden.difference(&state.gone).copied().collect());
    all.into_iter().for_each(|id| {
        STATE.with_borrow_mut(|state| _ = state.gone.insert(id));
        _ = calls::remove(&dir(), id);
    });
}

/// Whether the page belongs beside the list now. Where it would lie over the list, it does so only with a call on it.
pub fn is_wanted() -> bool {
    STATE.with_borrow(|state| state.known) && (panes::kind() != panes::Kind::Off || chosen().is_some())
}

/// Whether the open call can be played, so that the bar for that stands under its page.
pub fn has_player() -> bool {
    chosen().is_some_and(|call| recorder::doing(call.id) != Some("Recording now") && !page::is_fresh(&call) && calls::sound(&dir(), call.id).is_some())
}

/// The page is about to be laid out anew, and the place where the person writes stays the same one.
pub fn before() {
    let typed = STATE.with_borrow(|state| state.writes.as_ref().is_some_and(|(_, text, _)| {
        let first = text.window().and_then(|window| window.firstResponder());
        first.is_some_and(|first| std::ptr::addr_eq(Retained::as_ptr(&first), Retained::as_ptr(text)))
    }));
    STATE.with_borrow_mut(|state| state.typed = typed);
}

/// How the client of a call is called.
pub fn client_of(call: &Call) -> Option<String> {
    firm_of(&call.client).map(|firm| firm.name)
}

/// What a click does may take the page away on which it was.
fn later(act: impl FnOnce() + Send + 'static) {
    DispatchQueue::main().exec_async(act);
}

/// The client of a call as the person calls them.
fn firm_of(place: &str) -> Option<Firm> {
    (!place.is_empty()).then(|| {
        let known = STATE.with_borrow(|state| state.firms.iter().find(|firm| firm.place == place).cloned());
        named(&known.unwrap_or_else(|| Firm { place: place.into(), name: firms::name(place), people: vec![Person { address: format!("info@{place}"), ..Person::default() }], ..Firm::default() }))
    })
}

fn is_playing(id: u32) -> bool {
    STATE.with_borrow(|state| state.sound.as_ref().is_some_and(|(of, sound)| *of == id && sound.isPlaying()))
}

/// Where the sound of a call is, and how long it is. Before it was played it is not open, and then both are 0.
fn played(id: u32) -> (f32, f32) {
    STATE.with_borrow(|state| state.sound.as_ref().filter(|(of, _)| *of == id).map_or((0.0, 0.0), |(_, sound)| (sound.currentTime() as f32, sound.duration() as f32)))
}

/// Plays a call, or stops for now.
fn turn(id: u32) {
    if is_playing(id) {
        STATE.with_borrow(|state| if let Some((_, sound)) = &state.sound { sound.pause(); });
        return stead::redraw_foot();
    }
    let (at, end) = played(id);
    play(id, if end > 0.0 && at > end - 0.5 { 0.0 } else { at });
}

/// Opens the sound of a call, unless that one is open already. Says whether it is.
fn load_sound(id: u32) -> bool {
    if STATE.with_borrow(|state| state.sound.as_ref().map(|sound| sound.0)) == Some(id) {
        return true;
    }
    let Some(file) = calls::sound(&dir(), id) else { return false };
    let Some(sound) = NSSound::initWithContentsOfFile_byReference(NSSound::alloc(), &NSString::from_str(&file.to_string_lossy()), true) else { return false };
    STATE.with_borrow_mut(|state| state.sound = Some((id, sound)));
    true
}

/// The next press on the button plays from this second on. While it plays already, it goes there at once.
fn cue(id: u32, at: f32) {
    if load_sound(id) {
        STATE.with_borrow(|state| if let Some((_, sound)) = &state.sound { sound.setCurrentTime(f64::from(at)) });
        stead::redraw_foot();
    }
}

/// Plays a call from this second on.
fn play(id: u32, at: f32) {
    if !load_sound(id) {
        return toast::warn("The sound of this call cannot be played.");
    }
    let was = is_playing(id);
    STATE.with_borrow(|state| if let Some((_, sound)) = &state.sound {
        sound.setCurrentTime(f64::from(at));
        // One that was paused goes on, and any other one begins.
        if !was && !sound.resume() {
            sound.play();
        }
    });
    stead::redraw_foot();
    if !was {
        roll(id);
    }
}

/// The time goes on while something is played. Where nobody sees the page any more it ends.
fn roll(id: u32) {
    crate::later(200, move || {
        stead::redraw_foot();
        if !is_playing(id) {
            return;
        }
        if stead::is(What::Calls) {
            return roll(id);
        }
        STATE.with_borrow(|state| if let Some((_, sound)) = &state.sound { sound.pause(); });
    });
}

/// Keeps what the person writes, a moment after they do.
fn watch(id: u32) {
    crate::later(1_000, move || if STATE.with_borrow(|state| state.writes.as_ref().is_some_and(|writes| writes.0 == id)) {
        write_down();
        watch(id);
    });
}

fn write_down() {
    let new = STATE.with_borrow_mut(|state| state.writes.as_mut().and_then(|(id, text, saved)| {
        let now = text.string().to_string();
        (now != *saved).then(|| { saved.clone_from(&now); (*id, now) })
    }));
    if let Some((id, words)) = new && let Err(trouble) = calls::change(&dir(), id, |call| call.notes = words) {
        toast::warn(&format!("Your notes could not be saved. {trouble}"));
    }
}

/// The person goes somewhere else.
fn keep_notes() {
    write_down();
    if let Some((id, text, words)) = STATE.with_borrow_mut(|state| state.writes.take()) {
        STATE.with_borrow_mut(|state| if let Some(call) = state.all.iter_mut().find(|call| call.id == id) { Arc::make_mut(call).notes = words });
        // It may be the one that has the keyboard right now.
        if let Some(mtm) = MainThreadMarker::new() {
            let old = dispatch2::MainThreadBound::new(text, mtm);
            later(move || drop(old));
        }
    }
}

/// Does this with a call that is shared, as it is on the disk now, with every name that was just given.
fn give(id: u32, act: fn(&Call)) {
    keep_notes();
    if let Some(call) = calls::of(&dir(), id) {
        act(&call);
    }
}

/// What goes along when the person shares this call. Without a summary it is the transcript.
fn part_of(call: &Call) -> Share {
    let part = STATE.with_borrow(|state| state.share);
    match (!call.summary.shareable(), call.lines.is_empty()) {
        (true, _) => Share::Transcript,
        (_, true) => Share::Summary,
        _ => part,
    }
}

fn words(call: &Call, part: Share) -> String {
    calls::text(call, part, &when::in_full(call.start()), &own_name())
}

/// Opens a mail to the others. The summary is in it, and the transcript hangs on it. The person reads it and sends it.
fn mail(call: &Call) {
    write(call, part_of(call));
}

/// Opens the mail that comes after a call, as it was written with the summary. Where nobody has written one, the summary itself is in it. The person reads it, changes it and sends it, or has read it
/// already and sends it `at_once`.
fn follow_up(id: u32, at_once: bool) {
    keep_notes();
    let Some(call) = calls::of(&dir(), id) else { return };
    if !call.summary.shareable() { return; }
    let marker = &call.recap.marker;
    // Two presses are one mail. The first of them may have had to wait for the text of the mail that this one answers.
    if !marker.is_empty() && (at_once || is_sent(&call) || composer::go_on(marker)) {
        return;
    }
    let with = letters::with_recap(&call);
    // Which file goes along is for the person to say, and they see it before it leaves.
    if with.iter().any(|(_, file)| file.is_open()) && call.recap.marker.is_empty() {
        return open_at(id, None);
    }
    let files: Vec<(usize, File)> = with.into_iter().filter_map(|(n, file)| Some((n, file.chosen()?))).collect();
    let at_once = at_once && files.is_empty();
    let mut old = None;
    if let Some((mail, date)) = call.mail {
        with_mails(|mails| if mails.is_of(mail, date) { old = mails.newest_with(mail, |from, to| call.may_answer(from, to)) });
    }
    if let Some(old) = old && !crate::deed::has_text(&[old], move || follow_up(id, at_once)) {
        return;
    }
    let (to, text) = (receivers(&call), if call.recap.text.is_empty() { letter(&call, Share::Summary) } else { call.recap_with(&files.iter().map(|(n, _)| *n).collect::<Vec<_>>()) });
    let new = match old { Some(old) => composer::answer_for(old, &to, &text), None => composer::new_for(&call.account, &to, &subject(&call), &text) };
    let Some(new) = new else { return };
    if !marker.is_empty() {
        toast::show("This is the recap as it was written. If you changed it before, that one is in Drafts.", None, 8.0);
    }
    STATE.with_borrow_mut(|state| _ = state.mails.insert(new.clone(), id));
    change(id, |call| {
        call.recap.marker.clone_from(&new);
        files.iter().for_each(|(n, file)| letters::goes(call, *n, &new, Some(file)));
    });
    files.iter().for_each(|(_, file)| letters::enclose(&new, file));
    if at_once {
        composer::send_now(&new);
    }
}

/// Opens the mail that keeps this promise, with its file, or the recap where it goes with that one. Where the person has to say first which file it is, the page of the call opens. They read it and send it.
pub fn keep_promise(id: u32, n: usize) {
    keep_notes();
    let Some(call) = calls::of(&dir(), id) else { return };
    let Some(letter) = call.summary.tasks.get(n).and_then(|task| task.letter.as_ref()) else { return };
    let marker = &letter.marker;
    if !marker.is_empty() && (has_left(marker, letter.sent) || composer::go_on(marker)) {
        return;
    }
    if call.letters().0.contains(&n) && marker.is_empty() {
        return follow_up(id, false);
    }
    let file = letters::file(&call, n);
    if file.is_open() {
        return open_at(id, None);
    }
    let mut old = None;
    if let Some((mail, date)) = call.mail {
        with_mails(|mails| if mails.is_of(mail, date) { old = mails.newest_with(mail, |from, to| were_all_on(&letter.to, from, to)) });
    }
    if let Some(old) = old && !crate::deed::has_text(&[old], move || keep_promise(id, n)) {
        return;
    }
    let to = call.receivers().iter().filter(|guest| letter.to.contains(&guest.1)).map(|(name, address)| engine::compose::person(name, address)).collect::<Vec<_>>().join(", ");
    let subject = if letter.thing.is_empty() { call.title.clone() } else { format!("{}: {}", call.title, letter.thing) };
    let new = match old { Some(old) => composer::answer_for(old, &to, &letter.text), None => composer::new_for(&call.account, &to, &subject, &letter.text) };
    let Some(new) = new else { return };
    if !marker.is_empty() {
        toast::show("This is the email as it was written. If you changed it before, that one is in Drafts.", None, 8.0);
    }
    let file = file.chosen();
    if file.is_none() && !letter.thing.is_empty() {
        toast::show("No file is attached. Look whether the text still speaks of one.", None, 8.0);
    }
    STATE.with_borrow_mut(|state| _ = state.mails.insert(new.clone(), id));
    change(id, |call| letters::goes(call, n, &new, file.as_ref()));
    file.inspect(|file| letters::enclose(&new, file));
}

/// What the button beside a promise in the brief says, if a mail for it is written: whether it can be read, or its file is to be chosen first.
pub fn way_to_keep(id: u32, n: usize) -> Option<&'static str> {
    let call = one_of(id)?;
    call.summary.tasks.get(n)?.letter.as_ref().filter(|letter| letter.sent == 0)?;
    match letters::file(&call, n) {
        Goes::Looks => None,
        file => Some(if file.is_open() { "Choose the file" } else { "Read the email" }),
    }
}

/// The mail with this marker leaves at this time with so many files, or with 0 it does not after all.
pub fn leaves(marker: &str, at: u32, files: usize) {
    let is_of = |call: &Call| call.recap.marker == marker || call.summary.tasks.iter().any(|task| task.letter.as_ref().is_some_and(|letter| letter.marker == marker));
    let id = STATE.with_borrow(|state| state.mails.get(marker).copied().or_else(|| state.all.iter().find(|call| !marker.is_empty() && is_of(call)).map(|call| call.id)));
    if let Some(id) = id {
        change(id, |call| call.leaves(marker, at, files));
    }
}

/// Whether the mail after a call has left.
fn is_sent(call: &Call) -> bool {
    has_left(&call.recap.marker, call.recap.sent)
}

/// Whether the mail with this marker, which leaves then, has done so. One that leaves later is still among the drafts, and the person may take it back from there.
fn has_left(marker: &str, at: u32) -> bool {
    let mut has_left = at > 0;
    with_mails(|mails| has_left = has_left && mails.marked(marker).is_none());
    has_left
}

fn receivers(call: &Call) -> String {
    call.receivers().iter().map(|(name, address)| engine::compose::person(name, address)).collect::<Vec<_>>().join(", ")
}

fn subject(call: &Call) -> String {
    format!("{}: notes", call.title)
}

/// A plain mail with these parts of the call, as nobody has written it.
fn letter(call: &Call, part: Share) -> String {
    let names: Vec<&str> = call.guests.iter().map(|(name, _)| agenda::day::first(name)).filter(|name| !name.is_empty()).collect();
    let hello = if names.is_empty() { "Hi,".to_string() } else { format!("Hi {},", agenda::day::list(&names, 3)) };
    let begin = match part { Share::Transcript => "Here is the transcript of our call.", Share::Summary => "Here are the notes from our call.", Share::Both => "Here are the notes from our call. The transcript is attached." };
    if part == Share::Transcript { format!("{hello}\n\n{begin}\n") } else { format!("{hello}\n\n{begin}\n\n{}", words(call, Share::Summary)) }
}

fn write(call: &Call, part: Share) {
    let mut file = None;
    if part != Share::Summary {
        let folder = std::env::temp_dir().join(format!("mailwoot/calls/{}", call.id));
        let path = folder.join(format!("{}.pdf", calls::file_name(call, Share::Transcript)));
        if std::fs::create_dir_all(&folder).is_err() || !pdf(call, Share::Transcript, &path) {
            return toast::warn("The transcript could not be made into a PDF, so there is no mail either.");
        }
        file = Some(path);
    }
    composer::write_for(&call.account, &receivers(call), &subject(call), &letter(call, part));
    file.inspect(|file| composer::attach_to_new(std::slice::from_ref(file)));
}

fn save(call: &Call, end: &str, write: impl FnOnce(&Path) -> bool) {
    let folder = files::downloads();
    let path: PathBuf = files::free(&folder, &format!("{}.{end}", calls::file_name(call, part_of(call))));
    if std::fs::create_dir_all(&folder).is_ok() && write(&path) { files::saved(vec![path]) } else { toast::warn("The call could not be saved. Look at the folder for attachments in Settings.") }
}

fn save_pdf(call: &Call) {
    save(call, "pdf", |path| pdf(call, part_of(call), path));
}

fn save_text(call: &Call) {
    save(call, "txt", |path| std::fs::write(path, words(call, part_of(call))).is_ok());
}

fn copy(call: &Call) {
    crate::paper::keep(&words(call, part_of(call)));
    toast::show("Copied", None, 4.0);
}

/// Writes a call as a PDF, black on white. AppKit breaks its lines and its pages.
fn pdf(call: &Call, part: Share, path: &Path) -> bool {
    let Some(mtm) = MainThreadMarker::new() else { return false };
    let info = NSPrintInfo::new();
    info.setTopMargin(56.0);
    info.setBottomMargin(56.0);
    info.setLeftMargin(56.0);
    info.setRightMargin(56.0);
    info.setVerticallyCentered(false);
    info.setHorizontallyCentered(false);
    let url = files::url(path);
    // SAFETY: the keys are the ones that AppKit exports, with the types that they ask for.
    unsafe {
        info.setJobDisposition(NSPrintSaveJob);
        let about = info.dictionary();
        let () = msg_send![&about, setObject: &*url, forKey: NSPrintJobSavingURL];
    }
    let view = NSTextView::initWithFrame(NSTextView::alloc(mtm), rect(0.0, 0.0, info.paperSize().width - 112.0, 100.0));
    let words = words(call, part);
    view.setString(&NSString::from_str(&words));
    view.setFont(Some(&NSFont::systemFontOfSize(11.0)));
    // SAFETY: a name that AppKit has had since macOS 10.14. Paper is white, whatever the window looks like.
    objc2_app_kit::NSAppearanceCustomization::setAppearance(&*view, objc2_app_kit::NSAppearance::appearanceNamed(unsafe { objc2_app_kit::NSAppearanceNameAqua }).as_deref());
    for (range, size) in heads(&words) {
        view.setFont_range(&NSFont::boldSystemFontOfSize(size), range);
    }
    view.sizeToFit();
    let job = NSPrintOperation::printOperationWithView_printInfo(&view, &info);
    job.setJobTitle(Some(&NSString::from_str(&call.title)));
    job.setShowsPrintPanel(false);
    job.setShowsProgressPanel(false);
    job.runOperation() && path.is_file()
}

/// Which lines are printed bold and how large: the title, the headings, and who speaks. Places are counted as macOS does, in units of UTF-16.
fn heads(words: &str) -> Vec<(NSRange, f64)> {
    let (mut all, mut at, mut before, mut talks) = (vec![], 0, "", false);
    let lines: Vec<&str> = words.split('\n').collect();
    for (n, line) in lines.iter().copied().enumerate() {
        let long = line.encode_utf16().count();
        // Headings differ from call to call. Each stands alone, with its points right under it.
        let is_head = n > 0 && !talks && before.is_empty() && (line == "Transcript" || lines.get(n + 1).is_some_and(|next| next.starts_with("- ")) && !line.starts_with("- "));
        let speaks = talks && before.is_empty() && line.rsplit_once("  ").is_some_and(|(_, clock)| clock.contains(':') && clock.chars().all(|c| c.is_ascii_digit() || c == ':'));
        if long > 0 && (n == 0 || is_head || speaks) {
            all.push((NSRange::new(at, long), if n == 0 { 18.0 } else if is_head { 13.0 } else { 11.0 }));
        }
        talks |= is_head && line == "Transcript";
        before = line;
        at += long + 1;
    }
    all
}

/// Trial only: three calls that nobody had, one of them with everything on it.
pub fn pretend() {
    use agent::calls::{Line, Summary, Topic, recap::Recap};
    let (now, dir) = (when::now(), dir());
    let guests = |all: &[(&str, &str)]| all.iter().map(|(name, address)| (name.to_string(), address.to_string())).collect::<Vec<_>>();
    let line = |from: f32, till: f32, voice: Voice, words: &str| Line { from, till, voice, words: words.into(), times: vec![] };
    let place = "chenandmoss.example";
    let mut mail = None;
    with_mails(|mails| if let Some(last) = mails.latest(&crate::tour::mails(), 200).into_iter().find(|one| mails.sender(one.mail).is_some_and(|who| who.1.ends_with(place))) { mail = Some((last.mail, last.date)) });
    let people = guests(&[("Laura Chen", "laura@chenandmoss.example"), ("Owen Moss", "owen@chenandmoss.example")]);
    let point = |words: &str, note: &str, at: f32| Point { words: words.into(), note: note.into(), at: Some(at) };
    let task = |who: &str, words: &str, by: &str, at: f32, is_mine: bool| Task { who: who.into(), words: words.into(), by: by.into(), at: Some(at), is_mine, ..Task::default() };
    let first = Call {
        id: now - 5_400, end: now - 3_500, title: "The winter panels".into(), guests: people.clone(), client: place.into(), mail, long: 1_884.0, names: HashMap::from([(1, "Laura Chen".to_string())]).into_iter().collect(),
        lines: vec![
            line(2.0, 9.0, Voice::Me, "Good to see you both. Shall we start with the big panel?"),
            line(10.0, 24.0, Voice::Other(1), "Yes. We measured the wall again, and it takes three metres and forty now, so the panel can be wider than we said."),
            line(26.0, 38.0, Voice::Other(2), "That changes the frame as well. I would rather have oak than the painted one, if the price stays under six thousand."),
            line(40.0, 52.0, Voice::Me, "Oak works. I send you the new price tomorrow, and then the panels can be with you on the twelfth of January."),
            line(54.0, 63.0, Voice::Other(1), "The twelfth is good, before ten in the morning if you can."),
        ],
        notes: "wall 3.40 m\nask the workshop about oak".into(),
        summary: Summary {
            short: "The big panel gets wider because the wall is 3.40 m, and its frame is oak. The panels arrive on 12 January, and a new price comes first.".into(),
            topics: vec![
                Topic { name: "The big panel".into(), points: vec![point("It is as wide as the wall allows, which is 3.40 m now.", "wall 3.40 m", 10.0), point("Owen would rather have an oak frame than a painted one, as long as the price stays under 6,000.", "ask the workshop about oak", 26.0)] },
                Topic { name: "Delivery".into(), points: vec![point("The panels come on 12 January, before ten in the morning.", "", 54.0)] },
            ],
            tasks: vec![task("", "Send the new price", "tomorrow", 40.0, true), task("Owen Moss", "Confirm the oak frame", "", 26.0, false)],
            by: "Claude".into(), transcript_only: true, made: now - 3_400, ..Summary::default()
        },
        recap: Recap {
            text: "Hi Laura, hi Owen,\n\nThank you for the call.\n\n- The big panel is 3.40 m wide now, as wide as the wall.\n- The frame is oak, if the price stays under 6,000.\n- The panels come on 12 January, before ten in the morning.\n\n\
                I send you the new price tomorrow. Owen, can you then confirm the oak?".into(),
            ..Recap::default()
        },
        ..Call::default()
    };
    let second = Call { id: now - 90_000, end: now - 89_000, title: "Call at 14:05".into(), long: 760.0, lines: vec![line(1.0, 6.0, Voice::Other(0), "Can you hear me now?")], ..Call::default() };
    let third = Call { id: now - 180_000, end: now - 177_000, title: "Prices for the spring".into(), guests: people[..1].to_vec(), client: place.into(), long: 2_640.0, summary: Summary { transcript_only: true, short: "The spring prices stay as they are until March.".into(), by: "Claude".into(), made: now - 176_000, ..Summary::default() }, ..Call::default() };
    for call in [first, second, third] {
        if let Err(trouble) = calls::create(&dir, call) {
            println!("a call was not saved: {trouble}");
        }
    }
    renew();
}

/// Trial only: how many calls there are, and the newest one.
pub fn told() -> (usize, u32) {
    let all = shown();
    (all.len(), all.first().map_or(0, |call| call.id))
}

/// Trial only: the page of a call shows its words, its notes or what was written about it.
pub fn turn_to(n: usize) {
    page::close_share();
    STATE.with_borrow_mut(|state| state.tab = [Tab::Summary, Tab::Said, Tab::Notes][n]);
    stead::renew();
}

/// Trial only: this call as it is while it goes on.
pub fn live() -> Option<Call> {
    shown().first().map(|call| Call { id: when::now(), end: 0, summary: Default::default(), notes: "wall 3.40 m".into(), ..(**call).clone() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pdf_has_its_headings_where_macos_counts_them() {
        let words = "Caf\u{e9} \u{1f642}\n14:00, 3 minutes\n\nThey met.\n\nPaper\n- Transcript\n\nTranscript\n\nLaura  0:12\nDecided\n\nYou  1:02:03\nA time  soon";
        let units: Vec<u16> = words.encode_utf16().collect();
        let all: Vec<(String, f64)> = heads(words).into_iter().map(|(range, size)| (String::from_utf16(&units[range.location..range.location + range.length]).unwrap(), size)).collect();
        let all: Vec<(&str, f64)> = all.iter().map(|(words, size)| (words.as_str(), *size)).collect();
        assert_eq!(all, [("Caf\u{e9} \u{1f642}", 18.0), ("Paper", 13.0), ("Transcript", 13.0), ("Laura  0:12", 11.0), ("You  1:02:03", 11.0)]);
    }
}
