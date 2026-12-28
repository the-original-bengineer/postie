//! The panel at the right edge where the person asks Claude or ChatGPT about their mail. Each works through its own program on this Mac, and with the mail through the tools of `agents`.
//!
//! While it is closed nothing of it exists. An answer is shown as text: only the numbers of conversations are links, and they lead into this app.
use std::cell::{Cell, OnceCell, RefCell};
use std::time::{Duration, Instant};

use agent::agreed;
use agent::claude::{self, EFFORTS, Goal, Model, Question, Said, SignIn, Stop, Taste};
use agent::{Helper, Reach, answer, morning};
use dispatch2::DispatchQueue;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSAutoresizingMaskOptions as Fit, NSControl, NSControlTextEditingDelegate, NSEvent, NSFocusRingType, NSFont, NSScrollView, NSScrollerStyle, NSTextDelegate, NSTextField, NSTextFieldDelegate,
    NSTextView, NSTextViewDelegate, NSView, NSViewController,
};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSMutableAttributedString, NSNotification, NSPoint, NSRange, NSRect, NSSize, NSString};

use crate::answer::{self as voice, Who};
use crate::button::{Button, Style};
use crate::draw::{Pen, Theme, rect, themed};
use crate::forms::{Form, Page};
use crate::side::{self, Side};
use crate::spark::{self, Light, Play};
use crate::start::{self, How, USUAL};
use crate::{agents, calls, glass, panes, settings, toast, with_mails, with_window};

const WIDE: f64 = 340.0;
/// The slider with the names, and the line with the account under it, which is there only where a helper is let at the mail.
const HEAD: f64 = 50.0;
const ACCOUNT: f64 = 26.0;
const SLIDER: f64 = 30.0;
/// The box for the question with the line over it that says what the helper sees, and the air around it. It floats over the end of what was said.
const BOX: f64 = 88.0;
const SEES: f64 = 26.0;
const AIR: f64 = 12.0;
/// So much stays free under the last word, so that the box covers nothing.
const TAIL: f64 = BOX + AIR + 14.0;
/// The glow over the top, and where what was said comes out of it and goes under the box.
const GLOW: f64 = 260.0;
const FADES: (f64, f64) = (18.0, 46.0);
/// The line that says what goes on, between the last word and the box.
const DOING: f64 = 38.0;
/// So long it is good to know who is signed in.
const FRESH: Duration = Duration::from_secs(60);

/// The morning sort may take so long, in milliseconds. And so often somebody looks whether it is time.
const PATIENCE: u64 = 15 * 60_000;
const EVERY: u64 = 5 * 60_000;

/// What was said with one helper, and what is known about it. Each has a conversation of its own.
#[derive(Default)]
struct Talk {
    /// Each with where it starts in the text.
    said: Vec<(Who, String, usize)>,
    /// What it does right now, in what way that moves, and where the room for it is in the text.
    doing: Option<(Play, String)>,
    room: usize,
    session: Option<String>,
    model: String,
    /// What can be chosen, once that is known, and whether somebody is asking for it.
    models: Vec<Model>,
    asks_models: bool,
    account: SignIn,
    is_missing: bool,
    looked: Option<Instant>,
}

/// The card of a draft that the helper has written. It lies over the text, where room is kept for it.
struct Card {
    marker: String,
    page: Retained<Page>,
    high: f64,
    /// How wide it was when it was laid out, and which draft of all it was then.
    of: (f64, u64),
}

#[derive(Default)]
pub struct State {
    /// The light over the top, what holds all that scrolls and lets it fade at its ends, and the ring around the box while an answer comes.
    light: OnceCell<Retained<Light>>,
    holder: OnceCell<Retained<NSView>>,
    ring: OnceCell<Retained<Light>>,
    /// The grounds under the names and under the question, as they lie in the panel, each with the page on it.
    bar: OnceCell<(Retained<NSView>, Retained<Page>)>,
    boxed: OnceCell<(Retained<NSView>, Retained<Page>)>,
    /// What the helper sees when it is asked now.
    sees: RefCell<String>,
    doing: OnceCell<Retained<Page>>,
    cards: RefCell<Vec<Card>>,
    /// How many drafts there were when somebody looked last, and which one is the newest of each card.
    drafts: Cell<u64>,
    /// The next time the page comes up in parts.
    arrives: Cell<bool>,
    /// The next time all of the text is written, and not only the end of it.
    afresh: Cell<bool>,
    /// The conversation, and the page that stands there before one has begun.
    scroll: OnceCell<Retained<NSScrollView>>,
    words: OnceCell<Retained<NSTextView>>,
    start: OnceCell<(Retained<NSScrollView>, Retained<Page>)>,
    /// How wide the page is.
    laid: Cell<f64>,
    field: OnceCell<Retained<NSTextField>>,
    /// Sends the question, or stops the answer.
    send: OnceCell<Retained<Button>>,
    /// The names of the helpers, and the account under them.
    sides: RefCell<Vec<Retained<Button>>>,
    account: OnceCell<Retained<Button>>,
    /// A new conversation, and away with the panel.
    head: RefCell<Vec<Retained<Button>>>,
    helper: Cell<Helper>,
    talks: RefCell<[Talk; 2]>,
    /// The question that is being answered. What comes from an older one is dropped.
    asked: Cell<u64>,
    stop: RefCell<Option<Stop>>,
    has_begun: Cell<bool>,
    /// The text is about to be written again, with everything that came until then.
    is_due: Cell<bool>,
}

define_class!(
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "EmailClaude"]
    #[ivars = State]
    pub struct Panel;

    impl Panel {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(setFrameSize:))]
        fn set_size(&self, size: NSSize) {
            // SAFETY: the method of the class above takes the same size.
            let () = unsafe { msg_send![super(self), setFrameSize: size] };
            self.place();
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            if let Some(pen) = Pen::current() {
                themed(|t| self.paint(&pen, t));
            }
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {
            self.focus();
        }
    }

    // SAFETY: the protocol has no extra conditions.
    unsafe impl NSObjectProtocol for Panel {}

    // SAFETY: the methods have the signatures that AppKit calls.
    unsafe impl NSControlTextEditingDelegate for Panel {
        /// Return asks, and with Option it makes a new line. Escape stops an answer, and otherwise gives the keys back to the list.
        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn command(&self, _field: &NSControl, _editor: &NSTextView, command: Sel) -> bool {
            self.done(command)
        }

        #[unsafe(method(controlTextDidChange:))]
        fn typed(&self, _note: &NSNotification) {
            self.weigh();
        }
    }

    // SAFETY: the protocol has no extra conditions.
    unsafe impl NSTextFieldDelegate for Panel {}

    // SAFETY: the protocol has no extra conditions.
    unsafe impl NSTextDelegate for Panel {}

    // SAFETY: the method has the signature that AppKit calls.
    unsafe impl NSTextViewDelegate for Panel {
        /// Nothing but our own links is followed, so no answer can lead out of this app.
        #[unsafe(method(textView:clickedOnLink:atIndex:))]
        fn clicked(&self, _view: &NSTextView, link: &AnyObject, _at: usize) -> bool {
            if let Some(goal) = link.downcast_ref::<NSString>().and_then(|link| Goal::read(link.to_string().strip_prefix('#')?)) {
                // The view is still at work in this click.
                DispatchQueue::main().exec_async(move || match goal {
                    Goal::Mail(mail) => go_to(mail),
                    Goal::Call(call, second) => calls::show(call, second.map(|second| second as f32)),
                });
            }
            true
        }
    }
);

thread_local! {
    static PANEL: OnceCell<(Retained<NSViewController>, Retained<Panel>)> = const { OnceCell::new() };
    /// The morning sort that is going on, and its number.
    static MORNING: RefCell<Option<Stop>> = const { RefCell::new(None) };
    /// The same for a meeting that Claude prepares.
    static PREPARING: RefCell<Option<Stop>> = const { RefCell::new(None) };
    static TURN: Cell<u64> = const { Cell::new(0) };
}

pub fn is_open() -> bool {
    side::open() == Some(Side::Claude)
}

fn with_panel(f: impl FnOnce(&Panel)) {
    let panel = PANEL.with(|panel| panel.get().map(|(_, panel)| panel.clone()));
    if let Some(panel) = panel {
        f(&panel);
    }
}

/// Whether the person has let this helper at their mail.
fn is_let_in(helper: Helper) -> bool {
    settings::with(|settings| settings.agents && (helper == Helper::Claude || settings.chatgpt))
}

/// Opens the panel, or closes it. What was said in it stays until the app ends.
pub fn toggle() {
    side::toggle(Side::Claude);
}

pub fn keeper(w: &crate::Window) -> Retained<NSViewController> {
    PANEL.with(|panel| {
        let (keeper, _) = panel.get_or_init(|| {
            let mtm = w.window.mtm();
            let (keeper, ground) = crate::pane(mtm, WIDE, w.window.frame().size.height);
            let panel = Panel::new(mtm, ground.bounds());
            panel.setAutoresizingMask(Fit::ViewWidthSizable | Fit::ViewHeightSizable);
            ground.addSubview(&panel);
            (keeper, panel)
        });
        keeper.clone()
    })
}

pub fn opened() {
    start::turned();
    with_panel(|panel| {
        panel.ivars().arrives.set(true);
        panel.renew();
        panel.focus();
        panel.look(false);
    });
}

/// The look or a setting is another one.
pub fn dress() {
    with_panel(|panel| {
        panel.ivars().light.get().inspect(|light| light.dress());
        panel.ivars().cards.borrow_mut().iter_mut().for_each(|card| card.of.0 = 0.0);
        panel.renew();
    });
}

/// Another conversation may be open now, or none.
pub fn turned() {
    if is_open() && start::turned() {
        noticed();
    }
}

fn noticed() {
    with_panel(Panel::notices);
}

/// The app ends, and so does an answer that is still coming.
pub fn end() {
    with_panel(|panel| if let Some(stop) = panel.ivars().stop.take() {
        stop.now();
    });
    for stop in [MORNING.take(), PREPARING.take(), CLEARING.take(), ANSWERING.take().map(|one| one.1)].into_iter().flatten() {
        stop.now();
    }
}

/// Who is at work in the panel right now. Whoever else comes in from this Mac is Claude, as far as the app can know.
pub fn at_work() -> &'static str {
    let mut name = Helper::Claude.name();
    with_panel(|panel| if panel.ivars().stop.borrow().is_some() { name = panel.ivars().helper.get().name() });
    name
}

/// Opens the panel and has the helper in it make notes about how the person writes.
pub fn learn() {
    crate::bring();
    if !is_open() {
        toggle();
    }
    with_panel(|panel| {
        if !is_let_in(panel.ivars().helper.get()) {
            panel.choose(Helper::Claude);
        }
        if !panel.is_busy() {
            panel.ask("Learn how I write", claude::LEARN);
        }
    });
}

/// The person has pressed one of the usual questions.
pub fn ask_usual(n: usize) {
    if USUAL[n].needs_open && agents::before().open.is_none() {
        return toast::show("Open a conversation first", None, 4.0);
    }
    ask_as(USUAL[n].name, USUAL[n].words);
}

/// The person has pressed a button that asks this. They see `shown`, and the helper gets all of it.
pub fn ask_as(shown: &str, words: &str) {
    let (shown, words) = (shown.to_string(), words.to_string());
    // The button stands on a page that goes when the question comes.
    DispatchQueue::main().exec_async(move || with_panel(|panel| if !panel.is_busy() { panel.ask(&shown, &words) }));
}

/// The same from outside of the panel, which opens for it. Whoever has not turned the helper on yet finds the button for that there.
pub fn open_and_ask(shown: &str, words: &str) {
    if !is_open() {
        side::set(Some(Side::Claude));
    }
    let mut is_busy = false;
    with_panel(|panel| is_busy = panel.is_busy());
    if is_busy { toast::show("It is still answering. Ask again when it is done.", None, 5.0) } else { ask_as(shown, words) }
}

/// Lets the helper that is seen at the mail.
pub fn turn_on() {
    with_panel(|panel| {
        let helper = panel.ivars().helper.get();
        crate::prefs::choose(|settings| {
            settings.agents = true;
            settings.chatgpt |= helper == Helper::ChatGpt;
        });
        agents::settle();
        panel.renew();
        panel.focus();
        panel.look(true);
    });
}

/// The person says that the program is there now, or that they have signed in.
pub fn look_again() {
    with_panel(|panel| panel.look(true));
}

/// From now on looks every few minutes whether it is time for the morning sort. The first time the mail of the night has come by then.
pub fn mornings() {
    crate::later(EVERY / 2, look);
}

fn look() {
    let (on, hour, writes) = settings::with(|settings| (settings.agents && settings.sorts_needs, settings.sorts_at, (settings.writes_nudges, settings.writes_replies)));
    if on && MORNING.with_borrow(Option::is_none) && !is_clearing() && crate::has_accounts() {
        let mut dir = std::path::PathBuf::new();
        with_mails(|mails| dir = mails.dir().into());
        let now = engine::when::now();
        if morning::is_due(&dir, now, hour) && morning::begins(&dir, now) {
            sort(dir, writes);
        }
    }
    crate::later(EVERY, look);
}

/// Has Claude sort what needs the person, with nobody watching, and write nudges and easy answers where the person wants them. It gets no more tools than that needs.
fn sort(dir: std::path::PathBuf, (nudges, replies): (bool, bool)) {
    let (stop, app, turn) = (Stop::default(), agents::way(), TURN.get() + 1);
    TURN.set(turn);
    MORNING.set(Some(stop.clone()));
    crate::later(PATIENCE, move || if TURN.get() == turn && let Some(stop) = MORNING.with_borrow(Clone::clone) {
        std::thread::spawn(move || stop.now());
    });
    let begun = std::thread::Builder::new().name("morning".into()).spawn(move || {
        let before = agent::desk::written(&dir);
        let run = || -> Result<bool, String> {
            let work = morning::work(&dir)?;
            if work.unsorted + work.sent == 0 && (work.waits == 0 || !nudges) && (work.open == 0 || !replies) {
                return Ok(false);
            }
            let program = claude::find().ok_or("Claude Code is not on this Mac.")?;
            let (mut wrong, mut over) = (None, false);
            let question = Question { program, at: dir.join("claude"), app, session: None, reach: Reach::morning(nudges, replies), taste: Taste::default(), text: morning::question(nudges, replies) };
            claude::ask(&question, &stop, |said| match said {
                Said::Wrong(why) => wrong = Some(why),
                Said::Done => over = true,
                _ => {}
            });
            match wrong {
                Some(why) => Err(why),
                None if over => Ok(true),
                None => Err("It took too long.".into()),
            }
        };
        let how = run();
        let written = agent::desk::written(&dir).difference(&before).count();
        if how.is_ok() {
            morning::ends(&dir, engine::when::now());
        }
        DispatchQueue::main().exec_async(move || {
            MORNING.set(None);
            TURN.set(TURN.get() + 1);
            match how {
                Ok(true) => toast::show(&match written { 0 => "Claude sorted what needs you".into(), 1 => "Claude wrote a draft for you to read".into(), some => format!("Claude wrote {some} drafts for you to read") }, Some(("Show", Box::new(|| with_window(|w| w.places.choose(crate::mails::Place { account: None, folder: engine::place::Folder::Needs }))))), 10.0),
                Ok(false) => {}
                Err(why) => toast::warn(&format!("The morning sort did not work. {why}")),
            }
        });
    });
    if begun.is_err() {
        MORNING.set(None);
    }
}

/// So many times Claude is asked at most while Needs You is cleared out. Each time it reads up to 60 conversations.
const ROUNDS: usize = 20;

thread_local! {
    static AGREEING: RefCell<Option<(String, Instant, Stop)>> = const { RefCell::new(None) };
    static CLEARING: RefCell<Option<Stop>> = const { RefCell::new(None) };
    static ANSWERING: RefCell<Option<(u32, Stop)>> = const { RefCell::new(None) };
}

/// Claude is going through Needs You because the person has asked for it.
pub fn is_clearing() -> bool {
    CLEARING.with_borrow(Option::is_some)
}

pub fn stop_clearing() {
    if let Some(stop) = CLEARING.with_borrow(Clone::clone) {
        std::thread::spawn(move || stop.now());
    }
}

/// Has Claude read everything in Needs You that nobody has looked at, and note what is still live. It can sort and do nothing else, and what leaves the Inbox is up
/// to the person (`needs`). `then` hears how it went: whether all of it is done, or why not.
pub fn clear_out(then: fn(Result<bool, String>)) {
    if is_clearing() || !crate::has_accounts() {
        return;
    }
    let mut dir = std::path::PathBuf::new();
    with_mails(|mails| dir = mails.dir().into());
    let (stop, app) = (Stop::default(), agents::way());
    CLEARING.set(Some(stop.clone()));
    let begun = std::thread::Builder::new().name("clear".into()).spawn(move || {
        let run = || -> Result<bool, String> {
            let program = claude::find().ok_or("Claude Code is not on this Mac.")?;
            let mut left = usize::MAX;
            for round in 0..ROUNDS {
                let unsorted = morning::work(&dir)?.unsorted;
                if round > 0 && unsorted == 0 {
                    return Ok(true);
                }
                if unsorted >= left {
                    // It has read what it could. The rest stays in the list, where the person sees it.
                    return Ok(false);
                }
                left = unsorted;
                let (mut wrong, mut over) = (None, false);
                let question = Question { program: program.clone(), at: dir.join("claude"), app: app.clone(), session: None, reach: Reach::Sort, taste: Taste::default(), text: morning::clear(round == 0) };
                claude::ask(&question, &stop, |said| match said {
                    Said::Wrong(why) => wrong = Some(why),
                    Said::Done => over = true,
                    _ => {}
                });
                if stop.is_stopped() {
                    return Ok(false);
                }
                match wrong {
                    Some(why) => return Err(why),
                    None if !over => return Err("It ended before it was done.".into()),
                    None => {}
                }
            }
            Ok(false)
        };
        let how = run();
        DispatchQueue::main().exec_async(move || {
            CLEARING.set(None);
            then(how);
        });
    });
    if begun.is_err() {
        CLEARING.set(None);
    }
}

/// Claude is reading for a meeting right now.
pub fn is_preparing() -> bool {
    PREPARING.with_borrow(Option::is_some)
}

/// Has Claude find out what matters for this meeting, with nobody watching. It sees the title, the time and the guests of this one and of no other, it can
/// read mail, and all that it can do is to note down what it found (`agent::brief`).
pub fn prepare(one: agent::brief::Meeting) {
    if is_preparing() || !crate::has_accounts() {
        return;
    }
    let (dir, stop, app) = (crate::brief::dir(), Stop::default(), agents::way());
    if !agent::brief::begins(&dir, &one.key, engine::when::now()) {
        return;
    }
    agents::prepares(Some(one));
    PREPARING.set(Some(stop.clone()));
    let late = stop.clone();
    crate::later(PATIENCE, move || _ = std::thread::spawn(move || late.now()));
    let begun = std::thread::Builder::new().name("brief".into()).spawn(move || {
        let run = || -> Result<(), String> {
            let program = claude::find().ok_or("Claude Code is not on this Mac.")?;
            let (mut wrong, mut over) = (None, false);
            let question = Question { program, at: dir.join("claude"), app, session: None, reach: Reach::Brief, taste: Taste::default(), text: agent::brief::question().into() };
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
            PREPARING.set(None);
            agents::prepares(None);
            if let Err(why) = how && crate::brief::is_shown() {
                toast::warn(&format!("Claude could not prepare your meeting. {why}"));
            }
            crate::brief::prepared();
        });
    });
    if begun.is_err() {
        PREPARING.set(None);
        agents::prepares(None);
    }
}

/// The mail to which Claude writes an answer right now.
pub fn answering() -> Option<u32> {
    ANSWERING.with_borrow(|now| now.as_ref().map(|now| now.0))
}

/// Has Claude write the draft of an answer to this one mail, because the person has asked for it. It reads that conversation and how the person writes, and it can write this one draft. It sends nothing. `then` hears
/// how it went.
pub fn answer(mail: u32, then: fn(Result<(), String>)) {
    if answering().is_some() || !crate::has_accounts() {
        return;
    }
    let (dir, stop, app, taste) = (crate::brief::dir(), Stop::default(), agents::way(), taste(Helper::Claude));
    ANSWERING.set(Some((mail, stop.clone())));
    let late = stop.clone();
    crate::later(PATIENCE, move || _ = std::thread::spawn(move || late.now()));
    let begun = std::thread::Builder::new().name("answer".into()).spawn(move || {
        let run = || -> Result<(), String> {
            let program = claude::find().ok_or("Claude Code is not on this Mac.")?;
            let (mut wrong, mut over) = (None, false);
            let question = Question { program, at: dir.join("claude"), app, session: None, reach: Reach::Answer(mail), taste, text: morning::answer(mail) };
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
            ANSWERING.set(None);
            then(how);
        });
    });
    if begun.is_err() {
        ANSWERING.set(None);
    }
}

/// The client for whom Claude looks what was agreed, and since when it does.
pub fn agreeing() -> Option<(String, Instant)> {
    AGREEING.with_borrow(|now| now.as_ref().map(|(place, since, _)| (place.clone(), *since)))
}

pub fn stop_agreeing() {
    if let Some((.., stop)) = AGREEING.with_borrow(Clone::clone) {
        std::thread::spawn(move || stop.now());
    }
}

/// Has Claude go through the mail with this client and note what was agreed (`agent::agreed`), because the person has asked for it. It can search and read, and write nothing but those notes.
pub fn agree(client: agreed::Client) {
    if agreeing().is_some() || !crate::has_accounts() {
        return;
    }
    let (dir, stop, app, taste) = (crate::brief::dir(), Stop::default(), agents::way(), taste(Helper::Claude));
    let before = agreed::of(&dir, &client.place);
    agents::settles(Some(client.clone()));
    AGREEING.set(Some((client.place.clone(), Instant::now(), stop.clone())));
    let late = stop.clone();
    crate::later(PATIENCE, move || _ = std::thread::spawn(move || late.now()));
    let begun = std::thread::Builder::new().name("agreed".into()).spawn(move || {
        let started = engine::when::now();
        let run = || -> Result<bool, String> {
            let program = claude::find().ok_or("Claude Code is not on this Mac.")?;
            let (mut wrong, mut over) = (None, false);
            let question = Question { program, at: dir.join("claude"), app, session: None, reach: Reach::Agreed, taste, text: agreed::question(before.looked == 0) };
            claude::ask(&question, &stop, |said| match said {
                Said::Wrong(why) => wrong = Some(why),
                Said::Done => over = true,
                _ => {}
            });
            match wrong {
                _ if stop.is_stopped() => Ok(false),
                Some(why) => Err(why),
                None => Ok(over),
            }
        };
        let how = run();
        if how == Ok(true) {
            _ = agreed::looked(&dir, &client.place, started);
        }
        let after = agreed::of(&dir, &client.place);
        let (new, says) = (after.entries.len().saturating_sub(before.entries.len()), after.stood > before.stood);
        DispatchQueue::main().exec_async(move || {
            AGREEING.set(None);
            agents::settles(None);
            crate::client::agreed();
            let (name, place) = (client.name, client.place);
            match how {
                Ok(_) if new > 0 => toast::show(&format!("{} agreed with {name}", if new == 1 { "1 thing".into() } else { format!("{new} things") }), Some(("Show", Box::new(move || crate::client::open(&place)))), 8.0),
                Ok(true) if says => toast::show(&format!("Claude wrote where things stand with {name}"), Some(("Show", Box::new(move || crate::client::open(&place)))), 6.0),
                Ok(true) => toast::show(&format!("Nothing new was agreed with {name}"), None, 6.0),
                Ok(false) => {}
                Err(why) => toast::warn(&format!("Claude could not look. {why}")),
            }
        });
    });
    if begun.is_err() {
        AGREEING.set(None);
        agents::settles(None);
    }
    crate::client::agreed();
}

/// Shows the conversation of a mail that Claude named: in the list where it stands, in the Inbox, or else in a window of its own.
pub fn go_to(mail: u32) {
    let (mut there, mut inbox) = (None, false);
    with_mails(|mails| {
        there = mails.conversation(mail);
        inbox = mails.is_in_inbox(mail);
    });
    let Some((_, all)) = there else { return toast::show("This conversation is not here any more", None, 5.0) };
    with_window(|w| {
        // The page with all files or clients makes room, and comes back when the mail is closed.
        crate::stead::narrow(w);
        match w.list.find(&all).filter(|_| !crate::is_covered()) {
            Some(n) => w.open(n),
            None if inbox => w.come_up(Some(mail)),
            None => DispatchQueue::main().exec_async(move || crate::reader::popout(mail)),
        }
        crate::stead::renew();
    });
}

/// Which model the person wants for the questions that they ask in the panel, and how hard it is to think.
pub fn taste(helper: Helper) -> Taste {
    settings::with(|settings| settings.helper_models.get(helper.name()).cloned()).map(|(model, effort)| Taste { model, effort }).unwrap_or_default()
}

/// The next question goes to this one.
pub fn choose(helper: Helper, new: Taste) {
    let is_other = new.model != taste(helper).model;
    settings::change(|settings| _ = settings.helper_models.insert(helper.name().into(), (new.model, new.effort)));
    with_panel(|panel| {
        if is_other {
            panel.ivars().talks.borrow_mut()[helper as usize].model.clear();
        }
        panel.says_model();
    });
}

/// What is known about a helper: who is signed in, which model has answered last, and which there are. `None` while somebody is still asking for those.
pub fn known(helper: Helper) -> (SignIn, String, Option<Vec<Model>>) {
    let mut all = Default::default();
    with_panel(|panel| {
        let talk = &panel.ivars().talks.borrow()[helper as usize];
        all = (talk.account.clone(), talk.model.clone(), (!talk.asks_models).then(|| talk.models.clone()));
    });
    all
}

/// The model that has answered, or else the one that the person has chosen, and how hard it thinks if they said so.
fn model_line(helper: Helper, talk: &Talk) -> String {
    let taste = taste(helper);
    let name = if talk.model.is_empty() { talk.models.iter().find(|one| one.id == taste.model).map_or("", |one| &one.name) } else { &talk.model };
    match EFFORTS.iter().find(|one| one.0 == taste.effort) {
        Some((_, effort)) if !name.is_empty() => format!("{name}, {effort}"),
        _ => name.into(),
    }
}

/// Trial only: somebody lets Claude at the mail and is signed in, without any program.
pub fn pretend() {
    crate::prefs::choose(|settings| settings.agents = true);
    agents::settle();
    with_panel(|panel| panel.with_talk(|talk| {
        (talk.is_missing, talk.looked) = (false, Some(Instant::now()));
        talk.account = SignIn::Connected { method: "claude.ai".into(), email: "ana@studionorte.example".into(), plan: "Pro".into(), organisation: String::new() };
    }));
    begin();
}

/// Trial only: the card with the models.
pub fn card() {
    with_panel(Panel::show_account);
}

/// Trial only: a new conversation.
pub fn begin() {
    with_panel(Panel::begin_again);
}

/// Trial only: this was asked, if anything was, and then all of this came for it.
pub fn play(asked: Option<&str>, all: Vec<Said>) {
    with_panel(|panel| {
        let state = panel.ivars();
        if let Some(words) = asked {
            state.asked.set(state.asked.get() + 1);
            *state.stop.borrow_mut() = Some(Stop::default());
            panel.with_talk(|talk| talk.said.push((Who::Person, words.into(), 0)));
            panel.renew();
        }
        let number = state.asked.get();
        all.into_iter().for_each(|said| panel.heard(number, Some(said)));
    });
}

/// Trial only: what stands on the page and on the cards.
pub fn told() -> String {
    let mut all = String::new();
    with_panel(|panel| {
        let state = panel.ivars();
        match state.start.get().filter(|(around, _)| !around.isHidden()) {
            Some((_, page)) => all = page.words(),
            None => all.extend(state.cards.borrow().iter().map(|card| card.page.words())),
        }
    });
    all
}

impl Panel {
    fn done(&self, command: Sel) -> bool {
        if command == sel!(insertNewline:) {
            self.ask_typed();
        } else if command == sel!(cancelOperation:) {
            if !self.halt() {
                with_window(|w| _ = w.window.makeFirstResponder(Some(&w.list)));
            }
        } else {
            return false;
        }
        true
    }

    fn new(mtm: MainThreadMarker, area: NSRect) -> Retained<Self> {
        // SAFETY: the usual way to make a view.
        let this: Retained<Self> = unsafe { msg_send![super(Self::alloc(mtm).set_ivars(State::default())), initWithFrame: area] };
        this.setWantsLayer(true);
        let state = this.ivars();
        state.helper.set(if settings::with(|settings| settings.shows_chatgpt) { Helper::ChatGpt } else { Helper::Claude });
        state.drafts.set(agent::desk::latest().0);

        let light = Light::top(mtm, rect(1.0, 0.0, area.size.width - 1.0, GLOW));
        this.addSubview(&light);
        let holder = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, HEAD, area.size.width, 100.0));
        holder.setWantsLayer(true);
        this.addSubview(&holder);
        let rolls = || {
            let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), holder.bounds());
            scroll.setAutoresizingMask(Fit::ViewWidthSizable | Fit::ViewHeightSizable);
            scroll.setHasVerticalScroller(true);
            scroll.setScrollerStyle(NSScrollerStyle::Overlay);
            scroll.setDrawsBackground(false);
            scroll
        };
        let scroll = rolls();
        let words = NSTextView::initWithFrame(NSTextView::alloc(mtm), rect(0.0, 0.0, area.size.width, 100.0));
        words.setAutoresizingMask(Fit::ViewWidthSizable);
        words.setEditable(false);
        words.setDrawsBackground(false);
        words.setTextContainerInset(NSSize::new(11.0, 14.0));
        words.setDelegate(Some(ProtocolObject::from_ref(&*this)));
        voice::prepare(&words);
        scroll.setDocumentView(Some(&words));
        holder.addSubview(&scroll);
        let (around, page) = (rolls(), Page::new(mtm, area.size.width));
        page.bare();
        around.setDocumentView(Some(&page));
        holder.addSubview(&around);

        // The box for the question is glass over what was said, and so is the ground of the names. The ring lies around the box.
        let boxed = Page::new(mtm, area.size.width - 2.0 * AIR);
        boxed.bare();
        boxed.setFrameSize(NSSize::new(area.size.width - 2.0 * AIR, BOX));
        Form::new(&boxed).paint(rect(0.0, 0.0, 10.0, BOX), |pen, t, _| with_panel(|panel| panel.paint_box(pen, t)));
        let bar = Page::new(mtm, 200.0);
        bar.bare();
        bar.setFrameSize(NSSize::new(200.0, SLIDER));
        Form::new(&bar).paint(rect(0.0, 0.0, 10.0, SLIDER), |pen, t, _| with_panel(|panel| panel.paint_bar(pen, t)));
        let (on_box, on_bar, ring) = (glass::under(&boxed), glass::under(&bar), Light::ring(mtm, 23.0));
        this.addSubview(&on_box);
        this.addSubview(&ring);
        this.addSubview(&on_bar);

        let field = NSTextField::initWithFrame(NSTextField::alloc(mtm), rect(0.0, 0.0, 100.0, 50.0));
        field.setBezeled(false);
        field.setDrawsBackground(false);
        field.setFocusRingType(NSFocusRingType::None);
        if let Some(cell) = field.cell() {
            cell.setWraps(true);
            cell.setScrollable(false);
        }
        // SAFETY: the field is inside this view and goes with it.
        unsafe { field.setDelegate(Some(ProtocolObject::from_ref(&*this))) };
        boxed.addSubview(&field);

        let owner = Weak::from_retained(&this);
        let with = |then: fn(&Self)| {
            let owner = owner.clone();
            move || if let Some(this) = owner.load() { then(&this) }
        };
        let send = Button::new(mtm, rect(0.0, 0.0, 30.0, 30.0), Some((|i| &i.sent, 15.0)), "", "Ask, or Stop the Answer", Style::Full, false, with(|this| if !this.halt() { this.ask_typed() }));
        let sides = [
            Button::new(mtm, rect(0.0, 0.0, 80.0, SLIDER), None, Helper::Claude.name(), "Ask Claude", Style::Side, false, with(|this| this.choose(Helper::Claude))),
            Button::new(mtm, rect(0.0, 0.0, 80.0, SLIDER), None, Helper::ChatGpt.name(), "Ask ChatGPT", Style::Side, false, with(|this| this.choose(Helper::ChatGpt))),
        ];
        let account = Button::new(mtm, rect(0.0, 0.0, 100.0, 24.0), None, "Show Account", "The Model and the Account", Style::Fold, false, with(Self::show_account));
        let head = [
            Button::icon(mtm, (0.0, 0.0), |i| &i.plus, 18.0, "New Conversation", with(Self::begin_again)),
            Button::icon(mtm, (0.0, 0.0), |i| &i.close, 16.0, "Close", || DispatchQueue::main().exec_async(|| if is_open() { toggle() })),
        ];
        [&account].into_iter().chain(&head).for_each(|button| this.addSubview(button));
        sides.iter().for_each(|button| bar.addSubview(button));
        boxed.addSubview(&send);
        let doing = Page::new(mtm, area.size.width);
        doing.bare();
        let since = Instant::now();
        Form::new(&doing).paint(rect(0.0, 0.0, 10.0, DOING), move |pen, t, _| with_panel(|panel| panel.paint_doing(pen, t, since.elapsed().as_secs_f64())));
        state.light.set(light).ok();
        state.holder.set(holder).ok();
        state.ring.set(ring).ok();
        state.bar.set((on_bar, bar)).ok();
        state.boxed.set((on_box, boxed)).ok();
        state.doing.set(doing).ok();
        *state.head.borrow_mut() = head.into();
        *state.sides.borrow_mut() = sides.into();
        state.account.set(account).ok();
        state.send.set(send).ok();
        state.scroll.set(scroll).ok();
        state.start.set((around, page)).ok();
        state.words.set(words).ok();
        state.field.set(field).ok();
        this.renew();
        this
    }

    /// What is known about the helper that is seen, and what was said with it.
    fn with_talk<R>(&self, f: impl FnOnce(&mut Talk) -> R) -> R {
        let state = self.ivars();
        f(&mut state.talks.borrow_mut()[state.helper.get() as usize])
    }

    fn how(&self) -> How {
        if !is_let_in(self.ivars().helper.get()) {
            return How::Off;
        }
        self.with_talk(|talk| if talk.is_missing { How::Missing } else if talk.account == SignIn::SignedOut { How::SignedOut } else { How::Ready })
    }

    /// Where the head ends.
    fn top(&self) -> f64 {
        HEAD + if self.ivars().account.get().is_some_and(|account| !account.isHidden()) { ACCOUNT } else { 0.0 }
    }

    /// Where the question is typed.
    fn space(&self) -> CGRect {
        let NSSize { width, height } = self.bounds().size;
        rect(AIR, height - AIR - BOX, (width - 2.0 * AIR).max(20.0), BOX)
    }

    fn paint(&self, pen: &Pen, t: &Theme) {
        pen.fill(self.bounds(), &t.white);
        pen.fill(rect(0.0, 0.0, 1.0, self.bounds().size.height), &t.line);
    }

    /// What stands in the box besides the field: what the helper sees when it is asked now. Where macOS has no glass, the box has a ground of its own.
    fn paint_box(&self, pen: &Pen, t: &Theme) {
        let Some((_, page)) = self.ivars().boxed.get() else { return };
        let area = page.bounds();
        if !glass::is_there() {
            pen.shadowed(1.0, 6.0, &t.shade, || pen.round(area, 22.0, &t.white));
            pen.border(area, 22.0, &t.line);
        }
        let (icon, words) = start::about();
        pen.icon(icon(&t.icons), 14.0, 10.0, 13.0, &t.grey);
        pen.text(&t.time, &t.grey, &words, 33.0, 6.0, 21.0, area.size.width - 47.0);
    }

    fn paint_bar(&self, pen: &Pen, t: &Theme) {
        if !glass::is_there() && let Some((_, page)) = self.ivars().bar.get() {
            pen.round(page.bounds(), SLIDER / 2.0, &t.pill);
        }
    }

    fn paint_doing(&self, pen: &Pen, t: &Theme, seconds: f64) {
        let Some(page) = self.ivars().doing.get() else { return };
        let Some((play, words)) = self.with_talk(|talk| talk.doing.clone()) else { return };
        spark::doing(pen, t, rect(16.0, 0.0, page.bounds().size.width - 28.0, DOING), play, &words, seconds);
    }

    /// Every part at its place.
    fn place(&self) {
        let state = self.ivars();
        let (Some(holder), Some((around, _)), Some(field), Some(send), Some(account)) = (state.holder.get(), state.start.get(), state.field.get(), state.send.get(), state.account.get()) else { return };
        let (Some((on_box, _)), Some((on_bar, _)), Some(ring)) = (state.boxed.get(), state.bar.get(), state.ring.get()) else { return };
        let NSSize { width, height } = self.bounds().size;
        let mut x = 0.0;
        for side in &*state.sides.borrow() {
            side.setFrame(rect(x, 0.0, side.room(), SLIDER));
            x += side.room();
        }
        on_bar.setFrame(rect(AIR, (HEAD - SLIDER) / 2.0, x, SLIDER));
        for (button, x) in state.head.borrow().iter().zip([width - 72.0, width - 40.0]) {
            button.setFrameOrigin(NSPoint::new(x, (HEAD - 30.0) / 2.0));
        }
        account.setFrame(rect(6.0, HEAD - 5.0, account.room().min(width - 12.0).max(40.0), 24.0));
        let (top, space) = (self.top(), self.space());
        on_box.setFrame(space);
        ring.setFrame(rect(space.origin.x - 2.0, space.origin.y - 2.0, space.size.width + 4.0, BOX + 4.0));
        field.setFrame(rect(12.0, SEES + 3.0, (space.size.width - 60.0).max(20.0), BOX - SEES - 12.0));
        send.setFrameOrigin(NSPoint::new(space.size.width - 38.0, BOX - 38.0));
        let area = rect(1.0, top, (width - 1.0).max(1.0), (height - top).max(0.0));
        let is_wider = (holder.frame().size.width - area.size.width).abs() > 0.5;
        holder.setFrame(area);
        spark::soften(holder, FADES.0, if field.isHidden() { 0.0 } else { FADES.1 });
        // While it slides it may be narrower than anything that stands on it.
        if !around.isHidden() && state.laid.get() != area.size.width.max(200.0) {
            self.lay();
        } else if is_wider && around.isHidden() {
            // The cards between the words are as wide as the panel, and as high as they need to be then.
            self.write(0);
        }
        self.setNeedsDisplay(true);
    }

    /// Makes the page anew that stands there before a conversation.
    fn lay(&self) {
        let state = self.ivars();
        if let Some((around, page)) = state.start.get() {
            let (wide, helper, how) = (around.frame().size.width.max(200.0), state.helper.get(), self.how());
            state.laid.set(wide);
            let fill = || start::fill(page, wide, helper, how, if how == How::Ready { TAIL } else { 12.0 });
            if state.arrives.take() { page.arrive(fill) } else { fill() }
        }
    }

    /// What matters may be something else now, and what the helper sees.
    fn notices(&self) {
        let state = self.ivars();
        let sees = start::about().1;
        if *state.sees.borrow() != sees {
            *state.sees.borrow_mut() = sees;
            state.boxed.get().inspect(|(_, page)| page.setNeedsDisplay(true));
        }
        let is_quiet = self.with_talk(|talk| talk.said.is_empty());
        if let Some((_, page)) = state.start.get().filter(|_| is_quiet && self.how() == How::Ready) {
            page.glide(|| self.lay());
        }
    }

    /// Shows what fits now: what is missing, what could be asked, or what was said.
    fn renew(&self) {
        let (state, how) = (self.ivars(), self.how());
        let (helper, is_busy) = (state.helper.get(), state.stop.borrow().is_some());
        let (quiet, line) = self.with_talk(|talk| (talk.said.is_empty(), start::line(how, &talk.account, &model_line(helper, talk))));
        for (side, one) in state.sides.borrow().iter().zip(Helper::ALL) {
            side.is_on(one == helper);
        }
        if let (Some(field), Some(send), Some(account)) = (state.field.get(), state.send.get(), state.account.get()) {
            let is_ready = matches!(how, How::Ready | How::SignedOut);
            field.setFont(Some(&NSFont::systemFontOfSize(13.0 * panes::zoom())));
            field.setPlaceholderString(Some(&NSString::from_str("Ask, or say what to do")));
            field.setAccessibilityLabel(Some(&NSString::from_str(&format!("Question for {}", helper.name()))));
            field.setHidden(!is_ready);
            send.setHidden(!is_ready);
            state.boxed.get().inspect(|(on_box, _)| on_box.setHidden(!is_ready));
            state.ring.get().inspect(|ring| ring.is_on(is_busy && is_ready));
            send.shows(if is_busy { |i| &i.square } else { |i| &i.sent });
            account.setHidden(how == How::Off);
            // The first word is for whoever listens, and the eye gets the rest.
            account.says(&format!("Show {line}"));
        }
        if let (Some(scroll), Some((around, _)), Some(words)) = (state.scroll.get(), state.start.get(), state.words.get()) {
            words.setAccessibilityLabel(Some(&NSString::from_str(&format!("Conversation with {}", helper.name()))));
            scroll.setHidden(quiet);
            around.setHidden(!quiet);
        }
        self.weigh();
        self.place();
        if quiet {
            self.lay();
        }
        self.write(0);
        self.subviews().to_vec().iter().for_each(|view| view.setNeedsDisplay(true));
        [state.bar.get(), state.boxed.get()].into_iter().flatten().for_each(|(_, page)| page.setNeedsDisplay(true));
    }

    /// There is something to press at the end of the box only with a question in it, or with an answer to stop.
    fn weigh(&self) {
        let state = self.ivars();
        if let (Some(field), Some(send)) = (state.field.get(), state.send.get()) {
            send.is_off(state.stop.borrow().is_none() && field.stringValue().to_string().trim().is_empty());
        }
    }

    fn focus(&self) {
        if let (Some(field), Some(window)) = (self.ivars().field.get().filter(|field| !field.isHidden()), self.window()) {
            window.makeFirstResponder(Some(field));
        }
    }

    /// Says so when an answer is still coming, because only one at a time does.
    fn is_busy(&self) -> bool {
        let is_busy = self.ivars().stop.borrow().is_some();
        if is_busy {
            toast::show(&format!("{} is still answering. Stop it, or wait a moment.", self.ivars().helper.get().name()), None, 5.0);
        }
        is_busy
    }

    /// Goes over to this helper. What was said with the other one waits there.
    fn choose(&self, helper: Helper) {
        let state = self.ivars();
        if state.helper.get() != helper {
            if self.is_busy() {
                return;
            }
            settings::change(|settings| settings.shows_chatgpt = helper == Helper::ChatGpt);
            state.helper.set(helper);
            state.arrives.set(true);
            self.renew();
            self.to_end();
            self.look(false);
        }
        self.focus();
    }

    /// Asks the program of the helper who is signed in, unless that is known since a moment ago.
    fn look(&self, again: bool) {
        let helper = self.ivars().helper.get();
        let is_known = self.with_talk(|talk| {
            let is_known = !again && talk.looked.is_some_and(|at| at.elapsed() < FRESH);
            if !is_known {
                talk.looked = Some(Instant::now());
            }
            is_known
        });
        if is_known || !is_let_in(helper) {
            return;
        }
        std::thread::spawn(move || {
            let found = helper.find().map(|program| helper.sign_in(&program));
            DispatchQueue::main().exec_async(move || with_panel(|panel| panel.knows(helper, found, again)));
        });
    }

    /// This is signed in, or the program is not there at all.
    fn knows(&self, helper: Helper, found: Option<SignIn>, was_asked: bool) {
        let state = self.ivars();
        let is_new = {
            let talk = &mut state.talks.borrow_mut()[helper as usize];
            let is_missing = found.is_none();
            // A program that does not answer in time says nothing about who is signed in.
            let account = match found { Some(SignIn::Unknown) => talk.account.clone(), other => other.unwrap_or_default() };
            let is_new = (talk.is_missing, &talk.account) != (is_missing, &account);
            (talk.is_missing, talk.account) = (is_missing, account);
            is_new
        };
        self.offer(helper);
        if state.helper.get() != helper {
            return;
        }
        if is_new {
            self.renew();
        } else if was_asked && self.how() != How::Ready {
            toast::show("Nothing has changed yet", None, 4.0);
        }
    }

    /// Finds out which models there are, once. That of Codex takes a moment, and what it says goes by the account.
    fn offer(&self, helper: Helper) {
        {
            let talk = &mut self.ivars().talks.borrow_mut()[helper as usize];
            if helper == Helper::Claude && talk.models.is_empty() {
                talk.models = claude::models();
            }
            if !talk.models.is_empty() || talk.is_missing || std::mem::replace(&mut talk.asks_models, true) {
                return;
            }
        }
        std::thread::spawn(move || {
            let all = helper.find().map(|program| helper.models(&program)).unwrap_or_default();
            DispatchQueue::main().exec_async(move || with_panel(|panel| {
                {
                    let talk = &mut panel.ivars().talks.borrow_mut()[helper as usize];
                    (talk.models, talk.asks_models) = (all, false);
                }
                panel.says_model();
            }));
        });
    }

    /// The line under the names, and the card that it opens, say what holds now.
    fn says_model(&self) {
        let (state, how) = (self.ivars(), self.how());
        let line = self.with_talk(|talk| start::line(how, &talk.account, &model_line(state.helper.get(), talk)));
        if let Some(account) = state.account.get() {
            account.says(&format!("Show {line}"));
            self.place();
        }
        DispatchQueue::main().exec_async(start::account_again);
    }

    fn show_account(&self) {
        let state = self.ivars();
        if let Some(button) = state.account.get() {
            self.offer(state.helper.get());
            start::account(button.frame(), self, state.helper.get());
        }
    }

    fn begin_again(&self) {
        self.halt();
        let state = self.ivars();
        // Whatever still comes belongs to the conversation before.
        state.asked.set(state.asked.get() + 1);
        self.with_talk(|talk| {
            talk.said.clear();
            talk.session = None;
            talk.model.clear();
        });
        state.arrives.set(true);
        self.renew();
        self.focus();
        self.look(false);
    }

    fn ask_typed(&self) {
        let Some(field) = self.ivars().field.get() else { return };
        let typed = field.stringValue().to_string();
        if !typed.trim().is_empty() && self.ivars().stop.borrow().is_none() {
            field.setStringValue(&NSString::new());
            self.ask(typed.trim(), typed.trim());
        }
    }

    /// Asks this. What the person sees of it is `shown`.
    fn ask(&self, shown: &str, words: &str) {
        let (state, helper) = (self.ivars(), self.ivars().helper.get());
        if state.stop.borrow().is_some() || !is_let_in(helper) {
            return;
        }
        let number = state.asked.get() + 1;
        state.asked.set(number);
        state.has_begun.set(false);
        let stop = Stop::default();
        *state.stop.borrow_mut() = Some(stop.clone());
        let session = self.with_talk(|talk| {
            talk.said.push((Who::Person, shown.to_string(), 0));
            talk.doing = Some((Play::Thinks, "Thinking\u{2026}".into()));
            talk.session.clone()
        });
        self.renew();
        self.focus();
        self.to_end();
        let (text, app, taste) = (claude::seen(&agents::before(), words), agents::way(), taste(helper));
        let mut at = std::path::PathBuf::new();
        with_mails(|mails| at = mails.dir().join(match helper { Helper::Claude => "claude", Helper::ChatGpt => "chatgpt" }));
        let begun = std::thread::Builder::new().name("helper".into()).spawn(move || {
            let tell = move |said: Option<Said>| DispatchQueue::main().exec_async(move || with_panel(|panel| panel.heard(number, said)));
            match helper.find() {
                Some(program) => helper.ask(&Question { program, at, app, session, reach: Reach::All, taste, text }, &stop, |said| tell(Some(said))),
                None => tell(None),
            }
        });
        if let Err(trouble) = begun {
            self.heard(number, Some(Said::Wrong(format!("{} could not be started: {trouble}", helper.name()))));
        }
    }

    /// Something came for this question. `None` says that the program of the helper is not here.
    fn heard(&self, number: u64, said: Option<Said>) {
        let (state, helper) = (self.ivars(), self.ivars().helper.get());
        if state.asked.get() != number || state.stop.borrow().is_none() {
            return;
        }
        let (mut is_over, mut went_wrong, mut has_model) = (false, false, false);
        self.with_talk(|talk| {
            let all = &mut talk.said;
            // The drafts that it has written since the last word are cards, each under what was said before it. One that was changed goes to the end.
            let (count, marker) = agent::desk::latest();
            if count > state.drafts.replace(count) {
                let was = all.len();
                all.retain(|one| one.0 != Who::Card || one.1 != marker);
                if all.len() != was {
                    state.afresh.set(true);
                }
                all.push((Who::Card, marker, 0));
            }
            match said {
                Some(Said::Began(session)) => {
                    state.has_begun.set(true);
                    talk.session = Some(session);
                }
                Some(Said::Model(model)) => {
                    let name = if helper == Helper::Claude { answer::model(&model) } else { model };
                    has_model = talk.model != name;
                    talk.model = name;
                }
                Some(Said::Text(text)) => {
                    talk.doing = Some((Play::Writes, String::new()));
                    match all.last_mut() {
                        Some((Who::Helper, words, _)) => words.push_str(&text),
                        _ => all.push((Who::Helper, text.trim_start().into(), 0)),
                    }
                }
                Some(Said::Using(tool)) => talk.doing = Some((Play::of(&tool), claude::doing(&tool).into())),
                Some(Said::Done) => {
                    talk.doing = None;
                    is_over = true;
                }
                Some(Said::Wrong(why)) => {
                    talk.doing = None;
                    all.push((Who::Trouble, why, 0));
                    // If this conversation cannot go on, the next question begins another one.
                    if !state.has_begun.get() {
                        talk.session = None;
                    }
                    (is_over, went_wrong) = (true, true);
                }
                None => {
                    talk.doing = None;
                    all.push((Who::Trouble, format!("{} is not on this Mac. Begin a new conversation to see how to get it.", helper.program().0), 0));
                    talk.is_missing = true;
                    is_over = true;
                }
            }
        });
        if has_model && let Some(account) = state.account.get() {
            let line = self.with_talk(|talk| start::line(How::Ready, &talk.account, &model_line(helper, talk)));
            account.says(&format!("Show {line}"));
            self.place();
        }
        if is_over {
            state.stop.take();
            let low = self.is_at_end();
            self.renew();
            if low {
                self.to_end();
            }
            if let Some(words) = state.words.get() {
                toast::speak(words, &format!("{} has answered", helper.name()));
            }
            // It may be that nobody is signed in any more.
            if went_wrong {
                self.look(true);
            }
        } else if !state.is_due.replace(true) {
            // An answer comes in many small pieces. They are shown a few times a second.
            crate::later(60, || with_panel(|panel| {
                panel.ivars().is_due.set(false);
                let low = panel.is_at_end();
                // Everything before this question stays as it is, so whoever has chosen something there keeps that.
                let first = panel.with_talk(|talk| talk.said.iter().rposition(|one| one.0 == Who::Person)).unwrap_or(0);
                panel.write(if panel.ivars().afresh.take() { 0 } else { first });
                if low {
                    panel.to_end();
                }
            }));
        }
    }

    /// Ends an answer that is still coming. Says whether there was one.
    fn halt(&self) -> bool {
        let state = self.ivars();
        let Some(stop) = state.stop.take() else { return false };
        // It waits for a program for a moment, which nobody has to see.
        std::thread::spawn(move || stop.now());
        self.with_talk(|talk| {
            talk.doing = None;
            talk.said.push((Who::Stopped, "Stopped.".into(), 0));
        });
        self.renew();
        self.to_end();
        true
    }

    fn is_at_end(&self) -> bool {
        self.ivars().scroll.get().is_none_or(|scroll| {
            let (seen, whole) = (scroll.contentView().bounds(), scroll.documentView().map_or(0.0, |view| view.frame().size.height));
            seen.origin.y + seen.size.height >= whole - 40.0
        })
    }

    fn to_end(&self) {
        if let Some(words) = self.ivars().words.get() {
            words.scrollRangeToVisible(NSRange::new(words.string().length(), 0));
        }
    }

    /// Writes everything from the `first` thing that was said on. That one stands in the text already, or it is the very first.
    fn write(&self, first: usize) {
        // SAFETY: the text of the view is only used here, and nobody else changes it meanwhile.
        let Some(whole) = self.ivars().words.get().and_then(|words| unsafe { words.textStorage() }) else { return };
        let text = NSMutableAttributedString::new();
        let from = self.with_talk(|talk| {
            let from = if first == 0 { 0 } else { talk.said.get(first).map_or(whole.length(), |one| one.2).min(whole.length()) };
            for (who, words, start) in talk.said.iter_mut().skip(first) {
                *start = from + text.length();
                match who {
                    Who::Card => voice::gap(&text, self.card(words)),
                    _ => voice::write(&text, *who, words, from == 0 && text.length() == 0),
                }
            }
            talk.room = from + text.length();
            if talk.doing.is_some() {
                voice::gap(&text, DOING);
            }
            if !talk.said.is_empty() {
                voice::gap(&text, TAIL);
            }
            from
        });
        whole.beginEditing();
        whole.replaceCharactersInRange_withAttributedString(NSRange::new(from, whole.length() - from), &text);
        whole.endEditing();
        self.settle();
    }

    /// Lays out the card of the draft with this marker, unless it is as it should be already. Gives how high it is.
    fn card(&self, marker: &str) -> f64 {
        let state = self.ivars();
        let wide = state.holder.get().map_or(200.0, |holder| holder.frame().size.width).max(200.0);
        let mut cards = state.cards.borrow_mut();
        let n = cards.iter().position(|card| card.marker == marker).unwrap_or_else(|| {
            let page = Page::new(self.mtm(), wide);
            page.bare();
            cards.push(Card { marker: marker.into(), page, high: 0.0, of: (0.0, 0) });
            cards.len() - 1
        });
        let (card, of) = (&mut cards[n], (wide, state.drafts.get()));
        if card.of != of {
            let is_new = card.of.1 == 0;
            let page = card.page.clone();
            let mut high = 0.0;
            if is_new { page.arrive(|| high = start::draft(&page, wide, marker)) } else { high = start::draft(&page, wide, marker) }
            (card.high, card.of) = (high, of);
        }
        card.high
    }

    /// Puts what lies over the text where room is kept for it: the cards, and the line that says what goes on.
    fn settle(&self) {
        let state = self.ivars();
        let (Some(words), Some(doing)) = (state.words.get(), state.doing.get()) else { return };
        // SAFETY: both belong to the view, which has had the older layout since `voice::prepare`.
        let (Some(layout), Some(room)) = (unsafe { words.layoutManager() }, unsafe { words.textContainer() }) else { return };
        let (cards, goes_on) = self.with_talk(|talk| (talk.said.iter().filter(|one| one.0 == Who::Card).map(|one| (one.1.clone(), one.2)).collect::<Vec<_>>(), talk.doing.is_some().then_some(talk.room)));
        if !cards.is_empty() || goes_on.is_some() {
            layout.ensureLayoutForTextContainer(&room);
        }
        let from = words.textContainerOrigin().y;
        // SAFETY: a null pointer means that nobody wants to know how far the line goes.
        let y = |at: usize| from + unsafe { layout.lineFragmentRectForGlyphAtIndex_effectiveRange(layout.glyphIndexForCharacterAtIndex(at), std::ptr::null_mut()) }.origin.y;
        let mut old = vec![];
        state.cards.borrow_mut().retain(|card| {
            let place = cards.iter().find(|one| one.0 == card.marker);
            match place {
                Some((_, at)) => {
                    let is_new = card.page.window().is_none();
                    card.page.setFrameOrigin(NSPoint::new(0.0, y(*at)));
                    if is_new {
                        words.addSubview(&card.page);
                        card.page.arrive(|| _ = start::draft(&card.page, card.of.0, &card.marker));
                    }
                }
                None => old.push(card.page.clone()),
            }
            place.is_some()
        });
        for page in old {
            page.halt();
            page.removeFromSuperview();
        }
        match goes_on {
            Some(at) => {
                doing.setFrame(rect(0.0, y(at), words.frame().size.width, DOING));
                if doing.window().is_none() {
                    words.addSubview(doing);
                }
                doing.beat(Duration::from_millis(PATIENCE));
            }
            None => {
                doing.halt();
                doing.removeFromSuperview();
            }
        }
    }
}
