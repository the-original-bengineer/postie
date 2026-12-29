//! Records a call while it goes on: who uses the microphone says when it begins and when it is over, `sound` gives what is said, and the program `listen` beside this one turns it into words. After it the
//! voices are told apart, the sound is made small, and the helper that the person has chosen writes the summary. `agent::calls` decides and keeps all of it. `hover` has the two windows for it.
//!
//! What was said stays on this Mac, except for the words, which go to that helper. It is only asked where the person lets agents in.
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use agenda::Event;
use agent::calls::hear::{self, Cut, Echo, Levels, Pace, Piece, RATE, Rate, Tape};
use agent::calls::names::{self, Who};
use agent::calls::watch::{self, Do, Room, Starts, Used, Watch};
use agent::calls::{self, Call, Line, Voice};
use agent::claude::{Question, Said, Stop};
use agent::{Helper, Reach};
use dispatch2::DispatchQueue;
use engine::{firms, when};
use objc2_app_kit::NSWorkspace;
use objc2_foundation::{NSBundle, NSString, NSURL};
use serde_json::Value;

use crate::brief::{dir, meeting_of};
use crate::meet::{self, Eyes};
use crate::sound::{self, Leave, Source};
use crate::{agents, claude, hover, planner, settings, toast, update, with_mails};

/// It looks every so often who uses the microphone.
const LOOKS: Duration = Duration::from_secs(2);
/// And empties the sound of the call every so often.
const TAKES: Duration = Duration::from_millis(100);
/// Where one side does not come, it is asked for again after so long.
const AGAIN: Duration = Duration::from_secs(3);
/// When the others are not heard at all for so many seconds, although their app plays something, macOS keeps them back.
const DEAF: f32 = 30.0;
/// And the tap is made anew when it gave only zeros for so long.
const STILL: Duration = Duration::from_secs(15);
/// What the person reads then. It goes once the others are heard.
pub const ONE_SIDED: &str = "Mailwoot hears only you, not the others. Press Allow, and macOS asks whether it may.";
/// What was said so far is written down after so many seconds.
const KEEPS: f32 = 10.0;
/// A recording that is shorter and has no words was none.
const SHORT: f32 = 20.0;
/// A helper gets so long for a summary.
const PATIENCE: u64 = 10 * 60_000;
/// So many levels make the wave in the bar.
pub const WAVE: usize = 28;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Records,
    Rests,
    /// The last words are still being read, and the voices told apart.
    Reads,
    Writes,
    Done,
}

/// The call that is recorded or was just recorded.
pub struct Now {
    pub call: Call,
    pub stage: Stage,
    pub seconds: f32,
    /// How loud it was lately, the newest last.
    pub wave: VecDeque<f32>,
    /// How much of the model for speech is here, while it is fetched for the first time.
    pub loading: Option<f64>,
    /// What does not work, in words for the person.
    pub trouble: String,
    orders: Option<Sender<Order>>,
    worker: Option<JoinHandle<()>>,
    kept: f32,
    heard: [bool; 2],
    /// Since when the others could be heard, in seconds of the recording.
    open: f32,
    /// The meeting has its call on Google Meet.
    on_meet: bool,
    /// How loud it was from the beginning.
    levels: Levels,
    /// Words may still come.
    reads: bool,
    /// Who speaks, as Meet shows it, and whoever looks at that.
    who: Arc<Mutex<Who>>,
    eyes: Option<Eyes>,
    /// How many seconds there are, for them.
    clock: Arc<AtomicU32>,
}

enum Order {
    Rest(bool),
    /// Hands out what is being said right now.
    Hurry,
    End,
}

/// What the program that reads speech says.
enum Told {
    Loading(f64),
    Ready,
    Line(Line),
    /// There is no more, and why, if it did not end well.
    Over(Option<String>),
}

thread_local! {
    /// The newest one last. Before it are those whose words are still being read, because one call often follows the other.
    static NOW: RefCell<Vec<Now>> = const { RefCell::new(vec![]) };
    static WATCH: RefCell<Watch> = RefCell::default();
    /// The app about whose call the bar asks.
    static ASKS: Cell<Option<&'static str>> = const { Cell::new(None) };
    /// Which apps were at it when it was looked last.
    static USED: RefCell<Vec<Used>> = const { RefCell::new(vec![]) };
    /// The meeting that the person went to last from here, and when.
    static GOES: RefCell<Option<(Event, u32)>> = const { RefCell::new(None) };
    /// The call that a helper writes up now, and those that wait for it.
    static SUMS: RefCell<Summaries> = RefCell::default();
    /// Calls whose words are read once more from their sound.
    static READS: RefCell<Vec<u32>> = const { RefCell::new(vec![]) };
}

pub fn with<R>(f: impl FnOnce(&Now) -> R) -> Option<R> {
    NOW.with_borrow(|all| all.last().map(f))
}

fn change(id: u32, f: impl FnOnce(&mut Now)) -> bool {
    NOW.with_borrow_mut(|all| all.iter_mut().find(|now| now.call.id == id).map(f)).is_some()
}

fn forget(id: u32) {
    let old = NOW.with_borrow_mut(|all| all.iter().position(|now| now.call.id == id).map(|n| all.remove(n)));
    drop(old);
    if with(|_| ()).is_none() { hover::shut() } else { hover::renew() }
}

impl Now {
    /// Takes over what Meet has shown until now, and keeps how its page is made beside the call.
    fn seen(&mut self) {
        let who = meet::locked(&self.who);
        (self.call.turns, self.call.people) = (who.turns(), who.people());
        if !who.log().is_empty() {
            _ = std::fs::write(meet_log(&dir(), self.call.id), who.log());
        }
    }

    pub fn reads(&self) -> bool {
        self.reads
    }

    /// What the page of the call says about whether the person is still there. While it rests nobody looks at it.
    fn room(&self) -> Room {
        match meet::locked(&self.who).room(self.seconds) {
            Room::In if self.stage == Stage::Rests => Room::Meet,
            Room::Unseen if self.on_meet => Room::Meet,
            room => room,
        }
    }
}

/// Whether sound is being recorded, or it rests in the middle of a call.
pub fn is_on() -> bool {
    with(|now| matches!(now.stage, Stage::Records | Stage::Rests)) == Some(true)
}

/// All automatic restarts, including memory reclamation, use the same decision.
pub fn can_restart() -> bool {
    NOW.with_borrow(|all| all.iter().all(|now| now.stage == Stage::Done))
        && READS.with_borrow(Vec::is_empty) && SUMS.with_borrow(Summaries::idle)
}

/// The app in which the person has a call now.
pub fn app() -> Option<&'static str> {
    USED.with_borrow(|used| used.iter().find(|one| one.hears).map(|one| one.app))
}

pub fn asks() -> Option<&'static str> {
    ASKS.get()
}

/// Whether something happens with this call right now, in words for the person.
pub fn doing(id: u32) -> Option<&'static str> {
    let stage = NOW.with_borrow(|all| all.iter().find(|now| now.call.id == id).map(|now| now.stage));
    match stage {
        Some(Stage::Records | Stage::Rests) => return Some("Recording now"),
        Some(Stage::Reads) => return Some("Reading the transcript\u{2026}"),
        _ => {}
    }
    if READS.with_borrow(|all| all.contains(&id)) {
        return Some("Reading the transcript\u{2026}");
    }
    sums(id).map(|_| "Writing your summary\u{2026}")
}

/// Begins to look for calls, once, and goes on with what was cut short when the app ended.
pub fn start() {
    let begun = std::thread::Builder::new().name("calls".into()).spawn(|| {
        loop {
            std::thread::sleep(LOOKS);
            let used = sound::used();
            // Silence is an input. Watch owns both the grace period and the decision to stop.
            DispatchQueue::main().exec_async(move || looked(used));
        }
    });
    if let Err(trouble) = begun {
        eprintln!("Nobody looks for calls: {trouble}");
    }
    let dir = dir();
    clean_sounds();
    let all = calls::all(&dir);
    if !all.is_empty() {
        ask_early();
    }
    for call in all.into_iter().filter(|call| call.end == 0) {
        cut_short(&dir, call);
    }
}

/// To macOS a new build of a home-made app can be another app, and it asks again about the microphone and the others. Better now than in the middle of a call, and once for each build.
fn ask_early() {
    let (starts, asked) = settings::with(|settings| (Starts::read(&settings.records_calls), settings.asked_sound.clone()));
    let is_open = matches!(sound::leave(), Leave::Open | Leave::Refused);
    if starts == Starts::Never || asked == update::own_version() || sound::is_allowed().is_some() && !is_open {
        return;
    }
    settings::change(|settings| settings.asked_sound = update::own_version().into());
    let others = move || if is_open { _ = std::thread::Builder::new().name("allow".into()).spawn(sound::ask_others) };
    // One question after the other.
    if sound::is_allowed().is_none() { sound::ask(move |_| others()) } else { others() }
}

fn clean_sounds() {
    let dir = dir();
    let _ = std::thread::Builder::new().name("audio expiry".into()).spawn(move || {
        if let Err(why) = calls::clear_sounds(&dir, when::now()) {
            DispatchQueue::main().exec_async(move || toast::warn(&format!("Some expired recordings could not be removed. {why}")));
        }
    });
    crate::later(3_600_000, clean_sounds);
}

fn discard(dir: &Path, id: u32) {
    if let Err(why) = calls::drop_sound(dir, id) {
        DispatchQueue::main().exec_async(move || toast::warn(&format!("The recording could not be removed. {why}")));
    }
}

fn looked(used: Vec<Used>) {
    let now = when::now();
    USED.set(used.clone());
    let starts = settings::with(|settings| Starts::read(&settings.records_calls));
    let book = planner::book();
    let event = (!used.is_empty() && !is_on()).then(|| watch::meeting(&book.events, now)).flatten();
    let room = with(Now::room).unwrap_or_default();
    match WATCH.with_borrow_mut(|watch| watch.look(now, &used, starts, event.is_some(), room)) {
        Do::Nothing => {}
        Do::Begin(app) => if let Some(event) = event { begin_for(Start::Automatic(app, event.clone())) },
        Do::Joined(app) => if let Some((event, at)) = GOES.take() { begin_for(Start::Joined(app, event, at)) },
        Do::Ask(app) => {
            ASKS.set(Some(app));
            hover::renew();
        }
        Do::Drop => {
            ASKS.set(None);
            hover::renew();
        }
        Do::End => end(),
    }
}

/// The person goes to this meeting from here, so a recording that begins now belongs to it.
pub fn goes(event: &Event) {
    GOES.set(Some((event.clone(), when::now())));
}

/// What can be done about recording a meeting now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offer {
    Nothing,
    /// The person can go there, and say whether it is to be recorded.
    Join,
    /// They are in the call already.
    Here,
    /// It is being recorded.
    Runs,
}

pub fn offer(event: &Event) -> Offer {
    let now = when::now();
    if !watch::is_near(event, now) {
        return Offer::Nothing;
    }
    if is_on() && with(|now| now.call.event == meeting_of(event).key) == Some(true) {
        return Offer::Runs;
    }
    // Another meeting that goes on at the same time may be the one that they are in.
    let is_it = || watch::meeting(&planner::book().events, now).is_some_and(|one| one.account == event.account && one.id == event.id && one.start == event.start);
    if !is_on() && USED.with_borrow(|used| used.iter().any(|one| one.hears)) && is_it() {
        return Offer::Here;
    }
    if event.call.is_empty() { Offer::Nothing } else { Offer::Join }
}

/// Goes to a meeting whose recording the person has decided about already. It begins once they are in the call, and nobody asks them again.
pub fn join(event: &Event, records: bool) {
    // That is another call, or the card would not offer it.
    if records {
        end();
    }
    planner::join(event);
    ASKS.set(None);
    WATCH.with_borrow_mut(|watch| watch.means(when::now(), records));
    hover::renew();
}

/// Records the call that the person is in as this meeting.
pub fn here(event: &Event) {
    goes(event);
    begin();
}

/// Whether macOS says that the others may be heard.
pub fn may_hear() -> bool {
    sound::leave() == Leave::Given
}

/// Has macOS ask whether the others may be heard.
pub fn allow() {
    // They are allowed, and it was an earlier call that has only one side.
    if may_hear() && with(|now| now.trouble == ONE_SIDED) != Some(true) {
        return toast::show("Mailwoot can hear the others in your next call", None, 6.0);
    }
    _ = std::thread::Builder::new().name("allow".into()).spawn(|| {
        let is_given = sound::ask_others();
        DispatchQueue::main().exec_async(move || allowed(is_given));
    });
}

fn allowed(is_given: bool) {
    if !is_given {
        return by_hand();
    }
    NOW.with_borrow_mut(|all| if let Some(now) = all.last_mut() {
        now.open = now.seconds;
        if now.trouble == ONE_SIDED {
            now.trouble.clear();
        }
    });
    hover::renew();
    crate::calls::renew();
    crate::prefs::allowed();
    toast::show("Mailwoot can hear the others now", None, 6.0);
}

/// macOS did not ask, or the person has said no. They can change it in System Settings, where the app may still be missing.
fn by_hand() {
    let place = NSBundle::mainBundle().bundlePath().to_string();
    let folder = Path::new(&place).parent().unwrap_or(Path::new("/Applications")).to_string_lossy().into_owned();
    let folder = std::env::var("HOME").ok().and_then(|home| folder.strip_prefix(&home).map(|rest| format!("~{rest}"))).unwrap_or(folder);
    let words = format!("Scroll to the lower list, System Audio Recording Only, and turn Mailwoot on there. If it is not in that list, press + under it, press Shift+Cmd+G, type {folder} and choose Mailwoot.");
    // The bar floats over the app of the call, and the question would open behind that.
    crate::bring();
    crate::ask("macOS has to let Mailwoot hear the others", &words, &["Open System Settings".into()], |_| {
        if let Some(page) = NSURL::URLWithString(&NSString::from_str("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture")) {
            NSWorkspace::sharedWorkspace().openURL(&page);
        }
    });
}

/// The person does not want this call.
pub fn decline() {
    ASKS.set(None);
    WATCH.with_borrow_mut(Watch::declined);
    hover::renew();
}

/// Begins to record, by itself or because the person says so. macOS asks for the microphone the first time.
pub fn begin() {
    begin_for(Start::Manual);
}

#[derive(Clone)]
enum Start {
    Manual,
    Joined(&'static str, Event, u32),
    Automatic(&'static str, Event),
}

fn begin_for(request: Start) {
    if is_on() || !crate::has_accounts() {
        return;
    }
    if sound::is_allowed().is_none() {
        return sound::ask(move |allowed| {
            let expected = request.clone();
            DispatchQueue::main().exec_async(move || if allowed { begin_for(expected) } else { decline() });
        });
    }
    ASKS.set(None);
    if sound::is_allowed() != Some(true) {
        hover::renew();
        return toast::warn("Allow microphone access in System Settings before recording a call.");
    }
    let (dir, started) = (dir(), when::now());
    let book = planner::book();
    let hears = |app: &str| USED.with_borrow(|used| used.iter().any(|one| one.app == app && one.hears));
    let current = || watch::meeting(&book.events, started);
    let event = match request {
        Start::Manual => GOES.take().filter(|(event, at)| started.saturating_sub(*at) < watch::WAITS && event.end > started)
            .map(|one| one.0).or_else(|| current().cloned()),
        Start::Joined(app, event, at) => {
            if !hears(app) || started.saturating_sub(at) >= watch::WAITS || event.end <= started { return; }
            Some(event)
        }
        Start::Automatic(app, expected) => {
            if !hears(app) || current() != Some(&expected) || !settings::with(|s| Starts::read(&s.records_calls) == Starts::Alone) { return; }
            GOES.take();
            Some(expected)
        }
    }.as_ref().map(planner::named);
    let on_meet = event.as_ref().is_some_and(|event| event.call.contains("meet.google.com"));
    let mut call = call_of(started, event.as_ref());
    call.discard_sound = !settings::with(|s| s.keeps_sound);
    let call = match calls::create(&dir, call) {
        Ok(call) => call,
        Err(trouble) => return toast::warn(&format!("The call is not being recorded. {trouble}")),
    };
    let id = call.id;
    let (orders, told) = channel();
    let words = listen(move |told| DispatchQueue::main().exec_async(move || heard(id, told)));
    let (reads, trouble) = match &words { Err(why) => (false, why.clone()), Ok(_) if sound::leave() == Leave::Refused => (true, ONE_SIDED.into()), Ok(_) => (true, String::new()) };
    let file = calls::folder(&dir, id).join("sound.wav");
    let worker = std::thread::Builder::new().name("recorder".into()).spawn(move || {
        let end = record(&file, &told, words.ok(), |seconds, levels, trouble| DispatchQueue::main().exec_async(move || rolled(id, seconds, levels, trouble)));
        DispatchQueue::main().exec_async(move || taped(id, end));
    });
    let Ok(worker) = worker else { _ = calls::remove(&dir, id); return toast::warn("The call is not being recorded. This Mac is too busy.") };
    WATCH.with_borrow_mut(|watch| watch.began(started));
    let (who, clock) = (Arc::new(Mutex::new(Who::new(crate::brief::own_names()))), Arc::new(AtomicU32::new(0)));
    let eyes = if settings::with(|settings| settings.reads_meet) && meet::is_allowed() {
        let clock = clock.clone();
        meet::look(who.clone(), move || f32::from_bits(clock.load(Ordering::Relaxed)))
    } else { None };
    NOW.with_borrow_mut(|all| {
        all.retain(|now| now.stage == Stage::Reads);
        all.push(Now { call, stage: Stage::Records, seconds: 0.0, wave: VecDeque::new(), loading: None, trouble, orders: Some(orders), worker: Some(worker), kept: 0.0, heard: [false; 2], open: 0.0, on_meet, levels: Levels::default(), reads, who, eyes, clock });
    });
    crate::meeting::rest();
    hover::begin();
    crate::calls::renew();
}

/// What is known of a call when it begins: its meeting, who comes, and which client that is.
fn call_of(id: u32, event: Option<&Event>) -> Call {
    let Some(event) = event else { return Call { id, title: format!("Call at {}", when::at(id)), ..Call::default() } };
    let meeting = meeting_of(event);
    let own = firms::place(&event.account);
    let mut addresses = vec![];
    with_mails(|mails| addresses.extend(mails.accounts.borrow().iter().map(|one| one.address.clone())));
    let guests = calls::others(meeting.guests, &addresses, &crate::brief::own_names());
    let client = guests.iter().filter_map(|guest| firms::place(&guest.1)).find(|place| Some(place) != own.as_ref()).unwrap_or_default();
    Call { id, title: if event.title.trim().is_empty() { "Call".into() } else { event.title.clone() }, event: meeting.key, account: event.account.clone(), guests, client, ..Call::default() }
}

pub fn rest() {
    NOW.with_borrow_mut(|all| if let Some(now) = all.last_mut() {
        let rests = now.stage == Stage::Records;
        if rests || now.stage == Stage::Rests {
            now.stage = if rests { Stage::Rests } else { Stage::Records };
            now.orders.as_ref().inspect(|orders| _ = orders.send(Order::Rest(rests)));
        }
    });
    hover::renew();
}

/// The person asks about the call, so the words of right now are wanted before somebody has finished speaking.
pub fn hurry() {
    with(|now| if let Some(orders) = &now.orders { _ = orders.send(Order::Hurry) });
}

/// The call as it is at this moment, with whose turn it was as far as the page of the call has shown it.
pub fn so_far() -> Option<Call> {
    with(|now| {
        let who = meet::locked(&now.who);
        Call { long: now.seconds, turns: who.turns(), people: who.people(), ..now.call.clone() }
    })
}

/// The call is over, or the person says so.
pub fn end() {
    if !is_on() {
        return;
    }
    hover::note();
    with(|now| now.call.id).inspect(|id| crate::tray::ended(*id));
    WATCH.with_borrow_mut(Watch::ended);
    NOW.with_borrow_mut(|all| if let Some(now) = all.last_mut() {
        now.stage = Stage::Reads;
        now.eyes = None;
        now.orders.take().inspect(|orders| _ = orders.send(Order::End));
    });
    hover::renew();
    crate::calls::renew();
}

/// The person does not want to keep this call. It can be taken back for some seconds.
pub fn drop_it() {
    let Some(id) = with(|now| now.call.id) else { return };
    end();
    hover::hide(true);
    crate::calls::hide(id);
}

/// The app ends. The sound gets its proper end, and the rest is done when it starts again.
pub fn leave() {
    crate::calls::leave();
    if !is_on() {
        return;
    }
    hover::note();
    let worker = NOW.with_borrow_mut(|all| all.last_mut().and_then(|now| {
        now.eyes.take().map(Eyes::end);
        now.seen();
        _ = keep(&now.call);
        now.orders.take().inspect(|orders| _ = orders.send(Order::End));
        now.worker.take()
    }));
    worker.map(JoinHandle::join);
}

/// What the person has written while they spoke.
pub fn noted(id: u32, words: String) {
    change(id, |now| now.call.notes = words);
}

/// Some more sound was recorded.
fn rolled(id: u32, seconds: f32, levels: [f32; 2], trouble: Option<String>) {
    let (mut keeps, mut is_well_again) = (None, false);
    let is_it = change(id, |now| {
        now.seconds = seconds;
        now.clock.store(seconds.to_bits(), Ordering::Relaxed);
        now.wave.push_back(levels[0].max(levels[1]));
        if now.wave.len() > WAVE {
            now.wave.pop_front();
        }
        for (side, level) in levels.into_iter().enumerate() {
            now.heard[side] |= level > 0.0;
        }
        if let Some(trouble) = trouble {
            now.trouble = trouble;
        }
        now.levels.add(levels[0].max(levels[1]));
        let plays = USED.with_borrow(|used| used.iter().any(|one| one.plays));
        if now.trouble.is_empty() && seconds - now.open > DEAF && !now.heard[1] && plays {
            now.trouble = ONE_SIDED.into();
        } else if now.heard[1] && now.trouble == ONE_SIDED {
            now.trouble.clear();
            is_well_again = true;
        }
        if seconds - now.kept > KEEPS {
            now.kept = seconds;
            now.call.long = seconds;
            now.call.levels = now.levels.told();
            now.seen();
            keeps = Some(now.call.clone());
        }
    });
    if is_it {
        hover::note();
        if is_well_again { hover::renew() } else { hover::tick() }
    }
    if let Some(call) = keeps && let Err(trouble) = keep(&call) {
        change(id, |now| now.trouble = format!("The call cannot be saved. {trouble}"));
    }
}

/// Writes down what the recording knows. The person may have given the call another name or client on its page meanwhile, and that stays.
fn keep(call: &Call) -> std::io::Result<()> {
    calls::change(&dir(), call.id, |old| {
        old.discard_sound |= call.discard_sound;
        (old.lines, old.notes, old.long, old.end) = (call.lines.clone(), call.notes.clone(), call.long, call.end);
        (old.turns, old.people, old.levels) = (call.turns.clone(), call.people.clone(), call.levels.clone());
    }).map(|_| ())
}

/// How the page of Meet or the window of Teams was made during a call, without what stood on it.
pub fn meet_log(dir: &Path, id: u32) -> PathBuf {
    calls::folder(dir, id).join("meet.txt")
}

fn heard(id: u32, told: Told) {
    let mut is_over = None;
    change(id, |now| match told {
        Told::Loading(share) => now.loading = Some(share),
        Told::Ready => now.loading = None,
        Told::Line(line) => calls::add(&mut now.call.lines, line),
        Told::Over(why) => is_over = Some(why),
    });
    if let Some(why) = is_over {
        return read(id, why);
    }
    hover::said();
}

/// The recording has stopped and its file is whole.
fn taped(id: u32, end: Result<f32, String>) {
    let mut has_words = true;
    change(id, |now| {
        now.worker = None;
        // The disk is full, or something else of that kind.
        if matches!(now.stage, Stage::Records | Stage::Rests) {
            now.stage = Stage::Reads;
        }
        match end {
            Ok(long) => now.call.long = long,
            Err(why) => now.trouble = format!("The sound could not be saved. {why}"),
        }
        now.call.end = when::now();
        now.call.levels = now.levels.told();
        has_words = now.reads;
        now.orders = None;
    });
    hover::renew();
    // Nobody reads the words, so nobody will say that they are over.
    if !has_words {
        read(id, None);
    }
}

/// All words are there that will come.
fn read(id: u32, why: Option<String>) {
    let mut call = None;
    change(id, |now| {
        now.reads = false;
        if let Some(why) = why {
            now.trouble = why;
        }
        // The words can be over before the call is, when their program breaks.
        if now.stage == Stage::Reads && now.call.end > 0 {
            now.seen();
            call = Some(now.call.clone());
        }
    });
    let Some(mut call) = call else { return hover::renew() };
    let dir = dir();
    // The person did not want it, and its folder is gone already.
    if crate::calls::is_gone(id) {
        return forget(id);
    }
    if call.long < SHORT && call.lines.is_empty() {
        _ = calls::remove(&dir, id);
        forget(id);
        crate::calls::renew();
        return toast::show("The call was too short to keep", None, 6.0);
    }
    call.discard_sound |= !settings::with(|s| s.keeps_sound);
    if let Err(why) = keep(&call) {
        if call.discard_sound { discard(&dir, id); }
        toast::warn(&format!("The call could not be saved. {why}"));
        return done(id);
    }
    after(id);
}

/// What takes a while when a call is over: whose voice is whose, and a smaller file. Then comes the summary.
fn after(id: u32) {
    let dir = dir();
    let keeps = calls::of(&dir, id).is_some_and(|call| !call.discard_sound);
    let begun = std::thread::Builder::new().name("call over".into()).spawn(move || {
        let file = calls::folder(&dir, id).join("sound.wav");
        if let Some(call) = calls::of(&dir, id) && (call.guests.len() != 1 || call.people.len() > 1) && call.lines.iter().any(|line| line.voice != Voice::Me) && file.is_file() {
            let turns = voices(&file);
            if !turns.is_empty() {
                _ = calls::change(&dir, id, |call| call.lines = calls::tell_apart(&call.lines, &turns));
            }
        }
        // Whose voice it is, where Meet has shown that.
        _ = calls::change(&dir, id, names::settle);
        if !keeps {
            discard(&dir, id);
        } else if file.is_file() {
            shrink(&file);
        }
        DispatchQueue::main().exec_async(move || settled(id));
    });
    if begun.is_err() {
        if !keeps { discard(&crate::brief::dir(), id); }
        settled(id);
    }
}

/// Makes the file about eight times smaller, with a tool of macOS. The large one stays where that does not work.
fn shrink(file: &Path) {
    let (new, small) = (file.with_file_name("sound.new"), file.with_file_name("sound.m4a"));
    let made = Command::new("/usr/bin/afconvert").args(["-f", "m4af", "-d", "aac", "-b", "64000"]).arg(file).arg(&new).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    if made.is_ok_and(|status| status.success()) && std::fs::metadata(&new).is_ok_and(|about| about.len() > 0) && std::fs::rename(&new, small).is_ok() {
        _ = std::fs::remove_file(file);
    } else {
        _ = std::fs::remove_file(new);
    }
}

/// The words are as they will stay. Now the call goes to the mail that it belongs to, and somebody writes the summary.
fn settled(id: u32) {
    READS.with_borrow_mut(|all| all.retain(|one| *one != id));
    link(id);
    change(id, |now| {
        if let Some(call) = calls::of(&dir(), id) {
            now.call = call;
        }
    });
    if !crate::calls::is_hidden(id) && sum(id) {
        change(id, |now| now.stage = Stage::Writes);
    } else {
        done(id);
    }
    hover::renew();
    crate::calls::renew();
}

/// The call is finished, with a summary or without.
fn done(id: u32) {
    if change(id, |now| now.stage = Stage::Done) {
        hover::renew();
        let is_done = move || NOW.with_borrow(|all| all.iter().any(|now| now.call.id == id && now.stage == Stage::Done));
        // Another call goes on already, so this one says no more.
        let is_last = with(|now| now.call.id == id) == Some(true);
        crate::later(if is_last { 20_000 } else { 0 }, move || if is_done() { forget(id) });
    }
    crate::calls::renew();
}

/// Finds the newest mail with the people of a call, unless the person has chosen one.
fn link(id: u32) {
    let Some(call) = calls::of(&dir(), id).filter(|call| call.mail.is_none() && !call.guests.is_empty()) else { return };
    let query = agent::brief::with(&call.guests.iter().map(|guest| guest.1.as_str()).collect::<Vec<_>>());
    with_mails(|mails| mails.look(&query, None, move |found| DispatchQueue::main().exec_async(move || {
        let mut last = None;
        with_mails(|mails| last = mails.newest(&found));
        if let Some(last) = last {
            _ = calls::change(&dir(), id, |call| if call.mail.is_none() { call.mail = Some((last.mail, last.date)) });
            crate::calls::renew();
        }
    })));
}

/// Who writes the summary: the one that the panel shows, if the person lets them in.
pub fn writer() -> Option<Helper> {
    settings::with(|settings| settings.agents.then(|| if settings.chatgpt && settings.shows_chatgpt { Helper::ChatGpt } else { Helper::Claude }))
}

/// Who writes the summary of this call right now, or will as soon as another one is done.
pub fn sums(id: u32) -> Option<Helper> {
    SUMS.with_borrow(|sums| sums.helper(id))
}

/// Has the helper write the summary of a call. Says whether it will.
pub fn sum(id: u32) -> bool {
    writer().is_some_and(|helper| sum_by(id, helper))
}

fn may_summarize(helper: Helper) -> bool {
    settings::with(|settings| settings.agents && (helper != Helper::ChatGpt || settings.chatgpt))
}

#[derive(Default)]
struct Summaries {
    running: Option<(u32, Helper, Stop)>,
    waiting: VecDeque<(u32, Helper)>,
}

impl Summaries {
    fn idle(&self) -> bool {
        self.running.is_none() && self.waiting.is_empty()
    }

    fn helper(&self, id: u32) -> Option<Helper> {
        self.running.as_ref().filter(|one| one.0 == id).map(|one| one.1)
            .or_else(|| self.waiting.iter().find(|one| one.0 == id).map(|one| one.1))
    }

    fn enqueue(&mut self, id: u32, helper: Helper) {
        if self.helper(id).is_none() { self.waiting.push_back((id, helper)); }
    }

    fn claim(&mut self) -> Option<(u32, Helper, Stop)> {
        if self.running.is_some() { return None; }
        let (id, helper) = self.waiting.pop_front()?;
        let job = (id, helper, Stop::default());
        self.running = Some(job.clone());
        Some(job)
    }

    fn revoke(&mut self) -> VecDeque<(u32, Helper)> {
        // Keep the running slot until its process exits. Another helper must never inherit its call.
        if let Some((_, _, stop)) = &self.running { stop.now(); }
        std::mem::take(&mut self.waiting)
    }
}

pub fn revoke_summaries() {
    hover::ask::revoke();
    agents::sums(None);
    for (id, _) in SUMS.with_borrow_mut(Summaries::revoke) { done(id); }
}

/// Use the selected helper for this call even if another call is still being written up.
pub fn sum_by(id: u32, helper: Helper) -> bool {
    if !may_summarize(helper) || calls::of(&dir(), id).is_none_or(|call| call.lines.is_empty()) {
        return false;
    }
    SUMS.with_borrow_mut(|sums| sums.enqueue(id, helper));
    next();
    crate::calls::renew();
    sums(id).is_some()
}

/// Only claim a job after checking the current permission.
fn next() {
    if writer().is_none() { return revoke_summaries(); }
    let Some((id, helper, stop)) = SUMS.with_borrow_mut(Summaries::claim) else { return };
    if !may_summarize(helper) || crate::calls::is_hidden(id) || calls::of(&dir(), id).is_none_or(|call| call.lines.is_empty()) {
        SUMS.with_borrow_mut(|sums| sums.running = None);
        done(id);
        return next();
    }
    let (dir, app, taste) = (dir(), agents::way(), claude::taste(helper));
    agents::sums(Some(id));
    let late = stop.clone();
    crate::later(PATIENCE, move || late.now());
    let begun = std::thread::Builder::new().name("summary".into()).spawn(move || {
        let before = calls::of(&dir, id).map(|call| call.summary.made);
        let mut wrong = None;
        match helper.find() {
            Some(program) => {
                let question = Question { program, at: dir.join("claude"), app, session: None, reach: Reach::Call, taste, text: calls::question().into() };
                helper.ask(&question, &stop, |said| if let Said::Wrong(why) = said { wrong = Some(why) });
            }
            None => wrong = Some(format!("{} is not on this Mac.", helper.program().0)),
        }
        let is_new = calls::of(&dir, id).is_some_and(|call| !call.summary.is_empty() && Some(call.summary.made) != before);
        if is_new {
            wrong = None;
            _ = calls::change(&dir, id, |call| call.summary.by = helper.name().into());
        }
        DispatchQueue::main().exec_async(move || {
            SUMS.with_borrow_mut(|sums| sums.running = None);
            agents::sums(None);
            change(id, |now| if let Some(call) = calls::of(&crate::brief::dir(), id) { now.call = call });
            done(id);
            if !is_new && !crate::calls::is_hidden(id) && writer().is_some() {
                toast::warn(&format!("{} could not write up your call. {}", helper.name(), wrong.unwrap_or_else(|| "Try again from the page of the call.".into())));
            }
            next();
        });
    });
    if begun.is_err() {
        SUMS.with_borrow_mut(|sums| sums.running = None);
        agents::sums(None);
        done(id);
        toast::warn("The call summary could not start. Try again on the Calls page.");
        next();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revoking_permission_does_not_occupy_the_next_slot() {
        let mut queue = Summaries::default();
        queue.enqueue(11, Helper::Claude);
        let (id, helper, token) = queue.claim().unwrap();
        assert_eq!((id, helper), (11, Helper::Claude));
        queue.enqueue(11, Helper::ChatGpt);
        queue.enqueue(12, Helper::ChatGpt);
        assert_eq!(queue.revoke(), [(12, Helper::ChatGpt)]);
        assert!(token.is_stopped());
        queue.enqueue(13, Helper::Claude);
        assert!(queue.claim().is_none());
        queue.running = None;
        assert_eq!(queue.claim().unwrap().0, 13);
        queue.running = None;
        assert!(queue.idle());
    }

    #[test]
    fn background_restart_waits_for_recording_and_processing() {
        for stage in [Stage::Records, Stage::Rests, Stage::Reads, Stage::Writes, Stage::Done] {
            set_trial_call(Some((Call::default(), stage, 1.0)));
            assert_eq!(can_restart(), stage == Stage::Done);
        }
        set_trial_call(None);
        READS.set(vec![1]);
        assert!(!can_restart());
        READS.set(vec![]);
        SUMS.with_borrow_mut(|sums| sums.enqueue(1, Helper::Claude));
        assert!(!can_restart());
        SUMS.set(Summaries::default());
        assert!(can_restart());
    }
}

/// The app ended in the middle of a call. Its sound is there up to that moment, and the words are read from it.
fn cut_short(dir: &Path, mut call: Call) {
    let file = calls::folder(dir, call.id).join("sound.wav");
    call.long = hear::mend(&file).unwrap_or(call.long);
    if call.long < 1.0 && call.lines.is_empty() {
        _ = calls::remove(dir, call.id);
        return;
    }
    call.end = call.start().saturating_add(call.long as u32);
    call.discard_sound |= !settings::with(|s| s.keeps_sound);
    let saved = calls::change(dir, call.id, |old| {
        (old.long, old.end, old.discard_sound) = (call.long, call.end, call.discard_sound);
    });
    if call.discard_sound || !call.is_kept && call.end.saturating_add(calls::SOUND_KEPT) <= when::now() {
        discard(dir, call.id);
    } else if saved.is_ok() {
        read_again(call.id);
    }
    if let Err(why) = saved { toast::warn(&format!("The interrupted call could not be saved. {why}")); }
}

/// Reads the words of a call from its sound, once more or for the first time.
pub fn read_again(id: u32) {
    let dir = dir();
    let Some(file) = calls::sound(&dir, id) else { return };
    if READS.with_borrow(|all| all.contains(&id)) {
        return;
    }
    READS.with_borrow_mut(|all| all.push(id));
    crate::calls::renew();
    let fail = move |why: String| DispatchQueue::main().exec_async(move || {
        READS.with_borrow_mut(|all| all.retain(|one| *one != id));
        toast::warn(&format!("The words of the call could not be read. {why}"));
        crate::calls::renew();
    });
    let begun = std::thread::Builder::new().name("read again".into()).spawn(move || {
        let sides = match open(&file) { Ok(sides) => sides, Err(why) => return fail(why) };
        let (tell, told) = channel();
        let words = match listen(move |told| _ = tell.send(told)) { Ok(words) => words, Err(why) => return fail(why) };
        let levels = Levels::of(&sides).told();
        let mut echo = Echo::default();
        let own = [echo.take(&sides[0], &sides[1]), echo.end()].concat();
        for (voice, side) in [(Voice::Me, &own), (Voice::Other(0), &sides[1])] {
            let mut cut = Cut::default();
            cut.take(side, |piece| _ = words.send((voice, piece)));
            cut.end(|piece| _ = words.send((voice, piece)));
        }
        drop(words);
        let (mut lines, mut wrong) = (vec![], None);
        for one in told {
            match one {
                Told::Line(line) => calls::add(&mut lines, line),
                Told::Over(why) => wrong = why,
                _ => {}
            }
        }
        if let Some(why) = wrong {
            return fail(why);
        }
        if let Err(trouble) = calls::change(&dir, id, |call| (call.lines, call.names, call.levels) = (lines, Default::default(), levels)) {
            return fail(trouble.to_string());
        }
        DispatchQueue::main().exec_async(move || after(id));
    });
    if begun.is_err() {
        READS.with_borrow_mut(|all| all.retain(|one| *one != id));
    }
}

/// Both sides of a call from its file. One that was made small is made large again, because the voices are told apart from that as well.
fn open(file: &Path) -> Result<[Vec<f32>; 2], String> {
    let whole = file.with_file_name("sound.wav");
    if file != whole {
        let made = Command::new("/usr/bin/afconvert").args(["-f", "WAVE", "-d", "LEI16@16000"]).arg(file).arg(&whole).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        if !made.is_ok_and(|status| status.success()) {
            _ = std::fs::remove_file(&whole);
            return Err("Its sound cannot be opened.".into());
        }
    }
    let sides = hear::read(&whole).map_err(|trouble| trouble.to_string())?;
    if file != whole {
        // Written anew, so that it begins as every other one does.
        let tape = Tape::new(&whole).and_then(|mut tape| { tape.take(&sides[0], &sides[1])?; tape.end() });
        tape.map_err(|trouble| trouble.to_string())?;
    }
    Ok(sides)
}

/// One side of a call on its way.
struct Side {
    voice: Voice,
    source: Option<Source>,
    /// One that is just being opened. macOS lets that wait for as long as it asks the person, and the other side goes on meanwhile.
    opens: Option<Receiver<Result<Source, String>>>,
    tried: Option<Instant>,
    rate: Rate,
    pace: Pace,
    asked: Instant,
    cut: Cut,
    count: usize,
    /// Nothing has come from this source yet.
    is_fresh: bool,
    /// Since when there is nothing but zeros, and whether there ever was anything else.
    still: Instant,
    was_heard: bool,
}

impl Side {
    fn new(voice: Voice) -> Self {
        let (rate, now) = (48_000.0, Instant::now());
        Self { voice, source: None, opens: None, tried: None, rate: Rate::new(rate), pace: Pace::new(rate), asked: now, cut: Cut::default(), count: 0, is_fresh: true, still: now, was_heard: false }
    }

    /// Sees to it that there is sound, also after the person has put on headphones. Says why there is none.
    fn wake(&mut self) -> Option<String> {
        // Zeros can be silence. But a tap can also go deaf, and one from before the person allowed it stays deaf. Both hear again when they are made anew.
        let is_deaf = self.voice != Voice::Me && self.still.elapsed() > if self.was_heard { 4 * STILL } else { STILL };
        if self.source.as_ref().is_some_and(|source| is_deaf || source.is_old()) {
            // The old one has to go before there can be a new one.
            self.source = None;
            self.tried = None;
        }
        if let Some(opens) = &self.opens {
            let Ok(opened) = opens.try_recv() else { return None };
            self.opens = None;
            return Some(match opened {
                Ok(source) => {
                    let rate = source.rate();
                    (self.rate, self.pace, self.asked, self.still, self.is_fresh) = (Rate::new(rate), Pace::new(rate), Instant::now(), Instant::now(), true);
                    self.source = Some(source);
                    String::new()
                }
                Err(why) => why,
            });
        }
        if self.source.is_some() || self.tried.is_some_and(|tried| tried.elapsed() < AGAIN) {
            return None;
        }
        self.tried = Some(Instant::now());
        let ((tell, told), is_mine) = (channel(), self.voice == Voice::Me);
        let begun = std::thread::Builder::new().name("listen".into()).spawn(move || _ = tell.send(if is_mine { Source::microphone() } else { Source::others() }));
        self.opens = begun.is_ok().then_some(told);
        None
    }

    /// What came since the last time, at the rate for speech. Where nothing came the time goes on with silence, so that both sides stay beside each other.
    fn take(&mut self, due: usize) -> Vec<f32> {
        let (mut raw, mut new) = (vec![], vec![]);
        if let Some(source) = &self.source {
            source.take(&mut raw);
            // The first ones say when it began, and not how many there are in a second.
            let since = std::mem::replace(&mut self.asked, Instant::now()).elapsed().as_secs_f64();
            if !self.is_fresh && let Some(rate) = self.pace.take(raw.len(), since) {
                self.rate = Rate::new(rate);
            }
        }
        if raw.iter().any(|sample| *sample != 0.0) {
            (self.still, self.was_heard) = (Instant::now(), true);
        }
        self.rate.take(&raw, &mut new);
        let there = self.count + new.len();
        if there + if self.is_fresh && !new.is_empty() { 0 } else { RATE / 2 } < due {
            let mut whole = vec![0.0; due - there];
            whole.append(&mut new);
            new = whole;
        }
        self.is_fresh &= raw.is_empty();
        self.count += new.len();
        new
    }
}

/// What the person is told while they speak a sentence for `dictate`.
pub enum Heard {
    /// How loud it is, and whether anything was said so far.
    Level(f32, bool),
    /// The part that reads speech gets ready, so far as a part of one.
    Loading(f64),
    Words(String),
    /// The microphone is off again, and whether anything was said. The last words are still on their way.
    Closed(bool),
    /// There are no more words. Whether all of them could be read.
    Over(bool),
    /// It cannot listen, and why.
    Deaf(String),
}

/// What `dictate` is to do: go on, take what was said so far, or forget it.
pub const LISTENS: u8 = 0;
pub const ENOUGH: u8 = 1;
pub const FORGETS: u8 = 2;

/// The person has said what they wanted after so much quiet, and will say nothing after so much more of it. Nobody speaks one sentence for longer than the last of these.
const SAID: Duration = Duration::from_millis(1_300);
const SILENT: Duration = Duration::from_secs(8);
const LONGEST: Duration = Duration::from_secs(90);

/// Listens to the microphone alone until the person stops talking, and reads what they say. It runs on a thread of its own and keeps no sound. The program that reads speech starts at once, because it needs a moment as well.
pub fn dictate(order: &AtomicU8, tell: impl Fn(Heard) + Clone + Send + 'static) {
    let told = tell.clone();
    let words = listen(move |one| told(match one {
        Told::Loading(share) => Heard::Loading(share),
        Told::Ready => Heard::Loading(1.0),
        Told::Line(line) => Heard::Words(line.words),
        Told::Over(why) => Heard::Over(why.is_none()),
    }));
    let Ok(words) = words else { return tell(Heard::Deaf("Speech cannot be read in this build. Type it instead.".into())) };
    let (mut side, begun) = (Side::new(Voice::Me), Instant::now());
    // Since when there is sound, and when the last piece of speech ended.
    let (mut since, mut last): (Option<Instant>, Option<Instant>) = (None, None);
    loop {
        std::thread::sleep(TAKES);
        let order = order.load(Ordering::Relaxed);
        if order == FORGETS {
            return;
        }
        if let Some(why) = side.wake().filter(|why| !why.is_empty()) {
            return tell(Heard::Deaf(why));
        }
        if side.source.is_some() && since.is_none() {
            since = Some(Instant::now());
        }
        let new = side.take(since.map_or(0, |since| (since.elapsed().as_secs_f64() * RATE as f64) as usize));
        side.cut.take(&new, |piece| {
            last = Some(Instant::now());
            _ = words.send((Voice::Me, piece));
        });
        let speaks = side.cut.is_open();
        tell(Heard::Level(hear::level(&new), speaks || last.is_some()));
        let is_done = !speaks && last.map_or_else(|| since.unwrap_or(begun).elapsed() > SILENT, |last| last.elapsed() > SAID);
        if order == ENOUGH || is_done || begun.elapsed() > LONGEST {
            break;
        }
    }
    side.source = None;
    side.cut.end(|piece| {
        last = Some(Instant::now());
        _ = words.send((Voice::Me, piece));
    });
    tell(Heard::Closed(last.is_some()));
}

/// Records until it is told to end. Gives how many seconds there are.
fn record(file: &Path, orders: &Receiver<Order>, words: Option<Sender<(Voice, Piece)>>, tell: impl Fn(f32, [f32; 2], Option<String>)) -> Result<f32, String> {
    let mut tape = Tape::new(file).map_err(|trouble| trouble.to_string())?;
    let (mut sides, mut echo) = ([Side::new(Voice::Me), Side::new(Voice::Other(0))], Echo::default());
    let give = |voice: Voice, piece: Piece| if let Some(words) = &words { _ = words.send((voice, piece)) };
    // How long it has been recording, without the times in which it rested.
    let (mut before, mut since) = (Duration::ZERO, Some(Instant::now()));
    let mut troubles = [String::new(), String::new()];
    let mut looked: Option<Instant> = None;
    loop {
        match orders.recv_timeout(TAKES) {
            Ok(Order::End) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(Order::Rest(true)) => if let Some(at) = since.take() { before += at.elapsed() },
            Ok(Order::Hurry) => for side in &mut sides {
                let voice = side.voice;
                side.cut.hurry(|piece| give(voice, piece));
            },
            Ok(Order::Rest(false)) => since = since.or(Some(Instant::now())),
            Err(RecvTimeoutError::Timeout) => {}
        }
        let mut news = None;
        if looked.is_none_or(|at| at.elapsed() > Duration::from_millis(300)) {
            looked = Some(Instant::now());
            for (side, trouble) in sides.iter_mut().zip(&mut troubles) {
                if let Some(why) = side.wake() && *trouble != why {
                    *trouble = why;
                    news = Some(());
                }
            }
        }
        let news = news.map(|()| troubles.iter().find(|one| !one.is_empty()).cloned().unwrap_or_default());
        let Some(at) = since else {
            // What is said now is for nobody.
            sides[0].cut.take(&echo.rest(), |piece| give(Voice::Me, piece));
            for side in &mut sides {
                (side.asked, side.still) = (Instant::now(), Instant::now());
                side.source.as_ref().inspect(|source| source.take(&mut vec![]));
                side.cut.end(|piece| give(side.voice, piece));
            }
            continue;
        };
        let long = before + at.elapsed();
        let due = (long.as_secs_f64() * RATE as f64) as usize;
        let new = [sides[0].take(due), sides[1].take(due)];
        tape.take(&new[0], &new[1]).map_err(|trouble| trouble.to_string())?;
        // The file has the microphone as it was, and only the words are read without the others in it.
        for (side, new) in sides.iter_mut().zip([&echo.take(&new[0], &new[1]), &new[1]]) {
            let voice = side.voice;
            side.cut.take(new, |piece| give(voice, piece));
        }
        tell(long.as_secs_f32(), [hear::level(&new[0]), hear::level(&new[1])], news);
    }
    sides[0].cut.take(&echo.end(), |piece| give(Voice::Me, piece));
    for side in &mut sides {
        let voice = side.voice;
        side.source = None;
        side.cut.end(|piece| give(voice, piece));
    }
    tape.end().map_err(|trouble| trouble.to_string())
}

/// How it begins when there is nobody who could read the words.
const NO_WORDS: &str = "Only the sound is kept.";

fn helper() -> Option<PathBuf> {
    let own = std::env::current_exe().ok()?;
    Some(own.parent()?.parent()?.join("Helpers/listen")).filter(|path| path.is_file())
}

/// Whether the program that reads speech came with this build.
pub fn can_read() -> bool {
    helper().is_some()
}

/// Starts the program that turns speech into words. What is sent to it comes back as lines in the same order, and it ends once nobody can send any more.
fn listen(tell: impl Fn(Told) + Send + 'static) -> Result<Sender<(Voice, Piece)>, String> {
    let program = helper().ok_or(format!("{NO_WORDS} The part that reads speech did not come with this build. It needs Xcode's command line tools."))?;
    let wrong = |trouble: std::io::Error| format!("{NO_WORDS} The part that reads speech does not start: {trouble}");
    let mut child = Command::new(program).arg("hear").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(wrong)?;
    let (Some(mut input), Some(output)) = (child.stdin.take(), child.stdout.take()) else { return Err(NO_WORDS.into()) };
    let (words, pieces) = channel::<(Voice, Piece)>();
    // Which piece belongs to an answer, and when it was said.
    let sent: Arc<Mutex<VecDeque<(u32, Voice, f32, f32)>>> = Arc::default();
    let asked = sent.clone();
    std::thread::Builder::new().name("speech in".into()).spawn(move || {
        for (n, (voice, piece)) in pieces.into_iter().enumerate() {
            let (id, from) = (n as u32, piece.at as f32 / RATE as f32);
            asked.lock().unwrap_or_else(PoisonError::into_inner).push_back((id, voice, from, from + piece.sound.len() as f32 / RATE as f32));
            let mut bytes = Vec::with_capacity(8 + piece.sound.len() * 4);
            bytes.extend_from_slice(&id.to_le_bytes());
            bytes.extend_from_slice(&(piece.sound.len() as u32).to_le_bytes());
            piece.sound.iter().for_each(|sample| bytes.extend_from_slice(&sample.to_le_bytes()));
            if input.write_all(&bytes).is_err() {
                break;
            }
        }
    }).map_err(wrong)?;
    std::thread::Builder::new().name("speech out".into()).spawn(move || {
        let mut why = None;
        for line in BufReader::new(output).lines().map_while(Result::ok) {
            let Ok(line) = serde_json::from_str::<Value>(&line) else { continue };
            if let Some(share) = line["loading"].as_f64() {
                tell(Told::Loading(share));
            } else if line["ready"] == true {
                tell(Told::Ready);
            } else if let Some(wrong) = line["wrong"].as_str() {
                why = Some(format!("The words cannot be read. {wrong}"));
            } else if let Some(id) = line["id"].as_u64() {
                let mut sent = sent.lock().unwrap_or_else(PoisonError::into_inner);
                while let Some((n, voice, from, till)) = sent.pop_front() {
                    if u64::from(n) == id {
                        tell(Told::Line(said(&line, voice, from, till)));
                        break;
                    }
                }
            }
        }
        let is_well = child.wait().is_ok_and(|status| status.success());
        tell(Told::Over(if is_well { None } else { why.or(Some("The part that reads speech has stopped. The sound is kept, so the words can be read again from the page of the call.".into())) }));
    }).map_err(wrong)?;
    Ok(words)
}

fn said(line: &Value, voice: Voice, from: f32, till: f32) -> Line {
    let words: Vec<&str> = line["words"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let times: Vec<f32> = line["times"].as_array().into_iter().flatten().filter_map(Value::as_f64).map(|at| from + at as f32).collect();
    Line { from, till, voice, words: words.join(" "), times: if times.len() == words.len() { times } else { vec![] } }
}

/// Who of the others speaks when. Where that cannot be said there is nothing, and all of them stay one voice.
fn voices(file: &Path) -> Vec<(f32, f32, u16)> {
    let Some(program) = helper() else { return vec![] };
    let Ok(told) = Command::new(program).arg("voices").arg(file).stdin(Stdio::null()).stderr(Stdio::null()).output() else { return vec![] };
    let turn = |line: &[u8]| {
        let line: Value = serde_json::from_slice(line).ok()?;
        Some((line["from"].as_f64()? as f32, line["till"].as_f64()? as f32, u16::try_from(line["voice"].as_u64()?).ok()?))
    };
    if told.status.success() { told.stdout.split(|byte| *byte == b'\n').filter_map(turn).collect() } else { vec![] }
}

/// Trial only: a call that goes on, with nobody who records it.
pub fn pretend(now: Option<(Call, Stage, f32)>) {
    set_trial_call(now);
    if with(|_| ()).is_some() { hover::begin() } else { hover::shut() }
}

fn set_trial_call(now: Option<(Call, Stage, f32)>) {
    ASKS.set(None);
    NOW.set(now.into_iter().map(|(call, stage, seconds)| Now {
        call, stage, seconds, wave: (0..WAVE).map(|n| 0.02 + 0.06 * ((n * 7 % 11) as f32 / 11.0)).collect(), loading: None, trouble: String::new(), orders: None, worker: None, kept: 0.0, heard: [true; 2], open: 0.0, on_meet: false, levels: Levels::default(), reads: true, who: Arc::default(), eyes: None, clock: Arc::default(),
    }).collect());
}
