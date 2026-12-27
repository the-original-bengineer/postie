//! The panel at the right edge where the person asks Claude or ChatGPT about their mail. Each works through its own program on this Mac, and with the mail through the tools of `agents`.
//!
//! While it is closed nothing of it exists. An answer is shown as text: only the numbers of conversations are links, and they lead into this app.
use std::cell::{Cell, OnceCell, RefCell};
use std::time::{Duration, Instant};

use agent::claude::{self, Question, Said, SignIn, Stop};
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
use crate::forms::Page;
use crate::side::{self, Side};
use crate::start::{self, How, USUAL};
use crate::{agents, panes, settings, toast, with_mails, with_window};

const WIDE: f64 = 340.0;
/// The slider with the names, and the line with the account under it, which is there only where a helper is let at the mail.
const HEAD: f64 = 50.0;
const ACCOUNT: f64 = 26.0;
const SLIDER: f64 = 30.0;
/// The box for the question, the words under it, and the air around both.
const BOX: f64 = 72.0;
const FOOT: f64 = 26.0;
const AIR: f64 = 12.0;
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
    session: Option<String>,
    model: String,
    account: SignIn,
    is_missing: bool,
    looked: Option<Instant>,
}

#[derive(Default)]
pub struct State {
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
            if let Some(mail) = link.downcast_ref::<NSString>().and_then(|link| link.to_string().strip_prefix('#')?.parse().ok()) {
                // The view is still at work in this click.
                DispatchQueue::main().exec_async(move || go_to(mail));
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
    with_panel(|panel| {
        panel.renew();
        panel.focus();
        panel.look(false);
    });
}

/// The look or a setting is another one.
pub fn dress() {
    with_panel(Panel::renew);
}

/// The app ends, and so does an answer that is still coming.
pub fn end() {
    with_panel(|panel| if let Some(stop) = panel.ivars().stop.take() {
        stop.now();
    });
    for stop in [MORNING.take(), PREPARING.take(), CLEARING.take()].into_iter().flatten() {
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
            panel.ask(claude::LEARN);
        }
    });
}

/// Opens the panel and asks this, because the person has pressed a button that says so. Where nobody is let at the mail yet, the panel says how that is done.
pub fn ask_about(words: String) {
    crate::bring();
    if !is_open() {
        toggle();
    }
    with_panel(|panel| if is_let_in(panel.ivars().helper.get()) && !panel.is_busy() { panel.ask(&words) });
}

/// The person has pressed one of the usual questions.
pub fn ask_usual(n: usize) {
    if USUAL[n].needs_open && agents::before().open.is_none() {
        return toast::show("Open a conversation first", None, 4.0);
    }
    with_panel(|panel| panel.ask(USUAL[n].words));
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
            let question = Question { program, at: dir.join("claude"), app, session: None, reach: Reach::morning(nudges, replies), text: morning::question(nudges, replies) };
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
    static CLEARING: RefCell<Option<Stop>> = const { RefCell::new(None) };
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
/// to the person (`clear`). `then` hears how it went: whether all of it is done, or why not.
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
                let question = Question { program: program.clone(), at: dir.join("claude"), app: app.clone(), session: None, reach: Reach::Sort, text: morning::clear(round == 0) };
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
            let question = Question { program, at: dir.join("claude"), app, session: None, reach: Reach::Brief, text: agent::brief::question().into() };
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

/// Shows the conversation of a mail that Claude named: in the list where it stands, in the Inbox, or else in a window of its own.
pub fn go_to(mail: u32) {
    let (mut there, mut inbox) = (None, false);
    with_mails(|mails| {
        there = mails.conversation(mail);
        inbox = mails.is_in_inbox(mail);
    });
    let Some((_, all)) = there else { return toast::show("This conversation is not here any more", None, 5.0) };
    with_window(|w| match w.list.find(&all).filter(|_| !crate::is_covered()) {
        Some(n) => w.open(n),
        None if inbox => w.come_up(Some(mail)),
        None => DispatchQueue::main().exec_async(move || crate::reader::popout(mail)),
    });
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

        let rolls = || {
            let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), rect(0.0, HEAD, area.size.width, 100.0));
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
        this.addSubview(&scroll);
        let (around, page) = (rolls(), Page::new(mtm, area.size.width));
        around.setDocumentView(Some(&page));
        this.addSubview(&around);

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
        this.addSubview(&field);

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
        sides.iter().chain([&account]).chain(&head).chain([&send]).for_each(|button| this.addSubview(button));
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
        rect(AIR, height - FOOT - BOX, (width - 2.0 * AIR).max(20.0), BOX)
    }

    fn paint(&self, pen: &Pen, t: &Theme) {
        let (state, NSSize { width, height }) = (self.ivars(), self.bounds().size);
        pen.fill(self.bounds(), &t.white);
        pen.fill(rect(0.0, 0.0, 1.0, height), &t.line);
        pen.fill(rect(1.0, self.top() - 1.0, width, 1.0), &t.line);
        if let [first, last] = &**state.sides.borrow() {
            let (from, to) = (first.frame(), last.frame());
            pen.round(rect(from.origin.x, from.origin.y, to.origin.x + to.size.width - from.origin.x, SLIDER), SLIDER / 2.0, &t.pill);
        }
        if state.field.get().is_some_and(|field| !field.isHidden()) {
            let area = self.space();
            pen.round(area, 16.0, &t.field);
            pen.border(area, 16.0, &t.line);
            let words = format!("{} can draft and tidy up. Only you can send.", state.helper.get().name());
            let long = t.time.width(&words).min(width - 2.0 * AIR);
            pen.text(&t.time, &t.grey, &words, (width - long) / 2.0, height - FOOT, FOOT, width - 2.0 * AIR);
        }
    }

    /// Every part at its place.
    fn place(&self) {
        let state = self.ivars();
        let (Some(scroll), Some((around, _)), Some(field), Some(send), Some(account)) = (state.scroll.get(), state.start.get(), state.field.get(), state.send.get(), state.account.get()) else { return };
        let NSSize { width, height } = self.bounds().size;
        let mut x = AIR;
        for side in &*state.sides.borrow() {
            side.setFrame(rect(x, (HEAD - SLIDER) / 2.0, side.room(), SLIDER));
            x += side.room();
        }
        for (button, x) in state.head.borrow().iter().zip([width - 72.0, width - 40.0]) {
            button.setFrameOrigin(NSPoint::new(x, (HEAD - 30.0) / 2.0));
        }
        account.setFrame(rect(6.0, HEAD - 5.0, account.room().min(width - 12.0).max(40.0), 24.0));
        let (top, space) = (self.top(), self.space());
        field.setFrame(rect(space.origin.x + 10.0, space.origin.y + 9.0, (space.size.width - 56.0).max(20.0), BOX - 18.0));
        send.setFrameOrigin(NSPoint::new(space.origin.x + space.size.width - 37.0, space.origin.y + BOX - 37.0));
        let end = if field.isHidden() { height } else { space.origin.y - 8.0 };
        let area = rect(1.0, top, (width - 1.0).max(1.0), (end - top).max(0.0));
        scroll.setFrame(area);
        around.setFrame(area);
        // While it slides it may be narrower than anything that stands on it.
        if !around.isHidden() && state.laid.get() != area.size.width.max(200.0) {
            self.lay();
        }
        self.setNeedsDisplay(true);
    }

    /// Makes the page anew that stands there before a conversation.
    fn lay(&self) {
        let state = self.ivars();
        if let Some((around, page)) = state.start.get() {
            let wide = around.frame().size.width.max(200.0);
            state.laid.set(wide);
            start::fill(page, wide, state.helper.get(), self.how());
        }
    }

    /// Shows what fits now: what is missing, what could be asked, or what was said.
    fn renew(&self) {
        let (state, how) = (self.ivars(), self.how());
        let (helper, is_busy) = (state.helper.get(), state.stop.borrow().is_some());
        let (quiet, line) = self.with_talk(|talk| (talk.said.is_empty(), start::line(how, &talk.account, &talk.model)));
        for (side, one) in state.sides.borrow().iter().zip(Helper::ALL) {
            side.is_on(one == helper);
        }
        if let (Some(field), Some(send), Some(account)) = (state.field.get(), state.send.get(), state.account.get()) {
            let is_ready = matches!(how, How::Ready | How::SignedOut);
            field.setFont(Some(&NSFont::systemFontOfSize(13.0 * panes::zoom())));
            field.setPlaceholderString(Some(&NSString::from_str(&format!("Ask {} about your mail", helper.name()))));
            field.setAccessibilityLabel(Some(&NSString::from_str(&format!("Question for {}", helper.name()))));
            field.setHidden(!is_ready);
            send.setHidden(!is_ready);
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
        if state.helper.get() != helper {
            return;
        }
        if is_new {
            self.renew();
        } else if was_asked && self.how() != How::Ready {
            toast::show("Nothing has changed yet", None, 4.0);
        }
    }

    fn show_account(&self) {
        let state = self.ivars();
        if let Some(button) = state.account.get() {
            let (who, model) = self.with_talk(|talk| (talk.account.clone(), talk.model.clone()));
            start::account(button.frame(), self, state.helper.get(), &who, &model);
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
        self.renew();
        self.focus();
        self.look(false);
    }

    fn ask_typed(&self) {
        let Some(field) = self.ivars().field.get() else { return };
        let typed = field.stringValue().to_string();
        if !typed.trim().is_empty() && self.ivars().stop.borrow().is_none() {
            field.setStringValue(&NSString::new());
            self.ask(typed.trim());
        }
    }

    fn ask(&self, words: &str) {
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
            talk.said.extend([(Who::Person, words.to_string(), 0), (Who::Doing, "Thinking\u{2026}".into(), 0)]);
            talk.session.clone()
        });
        self.renew();
        self.focus();
        self.to_end();
        let (text, app) = (claude::seen(&agents::before(), words), agents::way());
        let mut at = std::path::PathBuf::new();
        with_mails(|mails| at = mails.dir().join(match helper { Helper::Claude => "claude", Helper::ChatGpt => "chatgpt" }));
        let begun = std::thread::Builder::new().name("helper".into()).spawn(move || {
            let tell = move |said: Option<Said>| DispatchQueue::main().exec_async(move || with_panel(|panel| panel.heard(number, said)));
            match helper.find() {
                Some(program) => helper.ask(&Question { program, at, app, session, reach: Reach::All, text }, &stop, |said| tell(Some(said))),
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
            let mut doing = |words: Option<&str>| {
                if all.last().is_some_and(|last| last.0 == Who::Doing) {
                    all.pop();
                }
                all.extend(words.map(|words| (Who::Doing, words.to_string(), 0)));
            };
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
                    doing(None);
                    match all.last_mut() {
                        Some((Who::Helper, words, _)) => words.push_str(&text),
                        _ => all.push((Who::Helper, text.trim_start().into(), 0)),
                    }
                }
                Some(Said::Using(tool)) => doing(Some(claude::doing(&tool))),
                Some(Said::Done) => {
                    doing(None);
                    is_over = true;
                }
                Some(Said::Wrong(why)) => {
                    doing(None);
                    all.push((Who::Trouble, why, 0));
                    // If this conversation cannot go on, the next question begins another one.
                    if !state.has_begun.get() {
                        talk.session = None;
                    }
                    (is_over, went_wrong) = (true, true);
                }
                None => {
                    doing(None);
                    all.push((Who::Trouble, format!("{} is not on this Mac. Begin a new conversation to see how to get it.", helper.program().0), 0));
                    talk.is_missing = true;
                    is_over = true;
                }
            }
        });
        if has_model && let Some(account) = state.account.get() {
            let line = self.with_talk(|talk| start::line(How::Ready, &talk.account, &talk.model));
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
                panel.write(first);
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
            if talk.said.last().is_some_and(|last| last.0 == Who::Doing) {
                talk.said.pop();
            }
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
                voice::write(&text, *who, words, from == 0 && text.length() == 0);
            }
            from
        });
        whole.beginEditing();
        whole.replaceCharactersInRange_withAttributedString(NSRange::new(from, whole.length() - from), &text);
        whole.endEditing();
    }
}
