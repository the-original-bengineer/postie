//! Claude beside the mail: a panel at the right edge that asks Claude Code on this Mac, which works with the mail through the tools of `agents`.
//!
//! While it is closed nothing of it exists. What Claude writes is shown as plain text: only the numbers of conversations are links, and they lead into this app.
use std::cell::{Cell, OnceCell, RefCell};

use agent::claude::{self, Question, Said, Stop};
use agent::{Reach, morning};
use dispatch2::DispatchQueue;
use objc2::rc::{Retained, Weak};
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSAutoresizingMaskOptions as Fit, NSColor, NSControl, NSControlTextEditingDelegate, NSEvent, NSFocusRingType, NSFont, NSFontAttributeName, NSForegroundColorAttributeName,
    NSLinkAttributeName, NSMutableParagraphStyle, NSParagraphStyleAttributeName, NSScrollView, NSScrollerStyle, NSTextDelegate, NSTextField, NSTextFieldDelegate, NSTextView, NSTextViewDelegate, NSView,
    NSViewController,
};
use objc2_foundation::{NSAttributedString, NSMutableAttributedString, NSMutableDictionary, NSRange, NSRect, NSSize, NSString};

use crate::button::{Button, Style};
use crate::draw::{Pen, rect, themed};
use crate::{agents, panes, settings, toast, with_mails, with_window};

const WIDE: f64 = 340.0;
const HEAD: f64 = 44.0;
/// The box for the question, and the air around it.
const BOX: f64 = 70.0;
const AIR: f64 = 12.0;
const ROW: f64 = 34.0;

/// What the person asks most, whether it is about what is open, and when it is offered.
type Usual = (&'static str, &'static str, bool, fn() -> bool);
const USUAL: [Usual; 7] = [
    ("What needs me today?", "What needs me today? Go through my inbox, sort what waits for me, and tell me what to do first.", false, || true),
    (
        "Who hasn't replied?", "Who hasn't replied to me? Go through Follow Up, and sort out what is settled. For at most 5 where I really wait for something, write a short friendly nudge as a draft, unless there is a draft already. \
         Then tell me whom I wait for, for what and how long.",
        false, || true,
    ),
    ("Summarise this", "Summarise this conversation: what it is about, where it stands, and what is asked of me.", true, || true),
    ("Draft a reply to this", "Draft a reply to this conversation, in the way I write.", true, || true),
    (
        "Suggest times to meet", "Draft a reply to this conversation that suggests two or three times to meet when I am free. If the mail names days or a length, keep to those.",
        true, || settings::with(|settings| settings.sees_calendar),
    ),
    (
        "Set up a meeting", "Prepare an invite with propose_invite for a meeting with the people of this conversation. Take the time that we agreed on. If there is none, take the next one in my hours \
         when I and they are free, from free_times with them as guests. Then tell me in a line which time you took and why.",
        true, || !crate::planner::book().calendars.is_empty(),
    ),
    ("Learn how I write", claude::LEARN, false, || !crate::style::is_known()),
];
/// The morning sort may take so long, in milliseconds. And so often somebody looks whether it is time.
const PATIENCE: u64 = 15 * 60_000;
const EVERY: u64 = 5 * 60_000;

const HELLO: &str = "Ask about your mail. Claude can search and read it, archive, label, flag and snooze, write drafts the way you write, and prepare invites.\n\nIt cannot send or delete, and what it organises can be undone. What it reads goes to Anthropic.";
const CLOSED: &str = "Claude can help with your mail here, but nothing on this Mac may work with it yet.\n\nIf you turn this on, Claude can search and read your mail, archive, label, flag and snooze it, write drafts and prepare invites. \
    It cannot send or delete. What it reads goes to Anthropic. You can turn it off again in Settings.";
const MISSING: &str = "Claude Code is not on this Mac. This panel works through it, with your own Claude account. Install it, sign in once in Terminal, and ask again.";

#[derive(Clone, Copy, PartialEq)]
enum Who {
    Person,
    Claude,
    /// Something that did not work.
    Trouble,
    /// What Claude does right now.
    Doing,
}

#[derive(Default)]
pub struct State {
    scroll: OnceCell<Retained<NSScrollView>>,
    words: OnceCell<Retained<NSTextView>>,
    field: OnceCell<Retained<NSTextField>>,
    /// Sends the question, or stops the answer.
    send: OnceCell<Retained<Button>>,
    /// A new conversation, and away with the panel.
    head: RefCell<Vec<Retained<Button>>>,
    usual: RefCell<Vec<Retained<Button>>>,
    /// Lets Claude at the mail, or leads to where Claude Code is.
    help: RefCell<Vec<Retained<Button>>>,
    /// What was said, each with where it starts in the text.
    said: RefCell<Vec<(Who, String, usize)>>,
    session: RefCell<Option<String>>,
    /// The question that is being answered. What comes from an older one is dropped.
    asked: Cell<u64>,
    stop: RefCell<Option<Stop>>,
    has_begun: Cell<bool>,
    is_missing: Cell<bool>,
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
            let Some(pen) = Pen::current() else { return };
            let NSSize { width, height } = self.bounds().size;
            themed(|t| {
                pen.text(&t.heading, &t.text, "Claude", 16.0, 0.0, HEAD, width - 100.0);
                if settings::with(|settings| settings.agents) {
                    pen.border(rect(AIR, height - BOX - AIR, width - 2.0 * AIR, BOX), 10.0, &t.line);
                }
            });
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
    static OPEN: Cell<bool> = const { Cell::new(false) };
    /// The morning sort that is going on, and its number.
    static MORNING: RefCell<Option<Stop>> = const { RefCell::new(None) };
    static TURN: Cell<u64> = const { Cell::new(0) };
}

pub fn is_open() -> bool {
    OPEN.get()
}

fn with_panel(f: impl FnOnce(&Panel)) {
    let panel = PANEL.with(|panel| panel.get().map(|(_, panel)| panel.clone()));
    if let Some(panel) = panel {
        f(&panel);
    }
}

/// Opens the panel, or closes it. What was said in it stays until the app ends.
pub fn toggle() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let open = !OPEN.get();
    with_window(|w| {
        let keeper = PANEL.with(|panel| {
            let (keeper, _) = panel.get_or_init(|| {
                let (keeper, ground) = crate::pane(mtm, WIDE, w.window.frame().size.height);
                let panel = Panel::new(mtm, ground.bounds());
                panel.setAutoresizingMask(Fit::ViewWidthSizable | Fit::ViewHeightSizable);
                ground.addSubview(&panel);
                (keeper, panel)
            });
            keeper.clone()
        });
        OPEN.set(open);
        if !open {
            // The keys may not stay in something that is gone.
            w.window.makeFirstResponder(Some(&w.list));
        }
        panes::hold(&w.window);
        w.panes.beside(open.then_some(keeper));
        w.window.layoutIfNeeded();
        w.header.place();
    });
    if open {
        with_panel(|panel| {
            panel.renew();
            panel.focus();
        });
    }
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
    if let Some(stop) = MORNING.take() {
        stop.now();
    }
}

/// Opens the panel and has Claude make notes about how the person writes.
pub fn learn() {
    crate::bring();
    if !is_open() {
        toggle();
    }
    with_panel(|panel| if panel.ivars().stop.borrow().is_some() { toast::show("Claude is still answering. Try again in a moment.", None, 5.0) } else { panel.ask(claude::LEARN) });
}

/// From now on looks every few minutes whether it is time for the morning sort. The first time the mail of the night has come by then.
pub fn mornings() {
    crate::later(EVERY / 2, look);
}

fn look() {
    let (on, hour, nudges) = settings::with(|settings| (settings.agents && settings.sorts_needs, settings.sorts_at, settings.writes_nudges));
    if on && MORNING.with_borrow(Option::is_none) && crate::has_accounts() {
        let mut dir = std::path::PathBuf::new();
        with_mails(|mails| dir = mails.dir().into());
        let now = engine::when::now();
        if morning::is_due(&dir, now, hour) && morning::begins(&dir, now) {
            sort(dir, nudges);
        }
    }
    crate::later(EVERY, look);
}

/// Has Claude sort what needs the person, with nobody watching. It gets no more tools than that needs.
fn sort(dir: std::path::PathBuf, nudges: bool) {
    let (stop, app, turn) = (Stop::default(), agents::way(), TURN.get() + 1);
    TURN.set(turn);
    MORNING.set(Some(stop.clone()));
    crate::later(PATIENCE, move || if TURN.get() == turn && let Some(stop) = MORNING.with_borrow(Clone::clone) {
        std::thread::spawn(move || stop.now());
    });
    let begun = std::thread::Builder::new().name("morning".into()).spawn(move || {
        let run = || -> Result<bool, String> {
            let (unsorted, waiting) = morning::work(&dir)?;
            if unsorted == 0 && (waiting == 0 || !nudges) {
                return Ok(false);
            }
            let program = claude::find().ok_or("Claude Code is not on this Mac.")?;
            let (mut wrong, mut over) = (None, false);
            let question = Question { program, at: dir.join("claude"), app, session: None, reach: if nudges { Reach::Nudge } else { Reach::Sort }, text: morning::question(nudges) };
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
        if how.is_ok() {
            morning::ends(&dir, engine::when::now());
        }
        DispatchQueue::main().exec_async(move || {
            MORNING.set(None);
            TURN.set(TURN.get() + 1);
            match how {
                Ok(true) => toast::show("Claude sorted what needs you", Some(("Show", Box::new(|| with_window(|w| w.places.choose(crate::mails::Place { account: None, folder: engine::place::Folder::Needs }))))), 10.0),
                Ok(false) => {}
                Err(why) => toast::warn(&format!("The morning sort did not work. {why}")),
            }
        });
    });
    if begun.is_err() {
        MORNING.set(None);
    }
}

/// Shows the conversation of a mail that Claude named: in the list where it stands, in the Inbox, or else in a window of its own.
fn go_to(mail: u32) {
    let (mut there, mut inbox) = (None, false);
    with_mails(|mails| {
        there = mails.conversation(mail);
        inbox = mails.is_in_inbox(mail);
    });
    let Some((_, all)) = there else { return toast::show("This conversation is not here any more", None, 5.0) };
    with_window(|w| match w.list.find(&all).filter(|_| !crate::week::is_shown()) {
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

        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), rect(0.0, HEAD, area.size.width, 100.0));
        scroll.setHasVerticalScroller(true);
        scroll.setScrollerStyle(NSScrollerStyle::Overlay);
        scroll.setDrawsBackground(false);
        let words = NSTextView::initWithFrame(NSTextView::alloc(mtm), rect(0.0, 0.0, area.size.width, 100.0));
        words.setAutoresizingMask(Fit::ViewWidthSizable);
        words.setEditable(false);
        words.setDrawsBackground(false);
        words.setTextContainerInset(NSSize::new(11.0, 4.0));
        words.setAccessibilityLabel(Some(&NSString::from_str("Conversation with Claude")));
        words.setDelegate(Some(ProtocolObject::from_ref(&*this)));
        scroll.setDocumentView(Some(&words));
        this.addSubview(&scroll);

        let field = NSTextField::initWithFrame(NSTextField::alloc(mtm), rect(0.0, 0.0, 100.0, 50.0));
        field.setPlaceholderString(Some(&NSString::from_str("Ask Claude about your mail")));
        field.setAccessibilityLabel(Some(&NSString::from_str("Question for Claude")));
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
        let send = Button::icon(mtm, (0.0, 0.0), |i| &i.sent, 18.0, "Ask, or Stop the Answer", with(|this| if !this.halt() { this.ask_typed() }));
        this.addSubview(&send);
        let head = [
            Button::icon(mtm, (0.0, 0.0), |i| &i.plus, 18.0, "New Conversation", with(Self::begin_again)),
            Button::icon(mtm, (0.0, 0.0), |i| &i.close, 16.0, "Close", || DispatchQueue::main().exec_async(|| if is_open() { toggle() })),
        ];
        let usual = USUAL.map(|(name, words, needs_open, _)| {
            let owner = owner.clone();
            Button::new(mtm, rect(0.0, 0.0, 200.0, 28.0), None, name, "", Style::Framed, false, move || {
                if needs_open && agents::before().open.is_none() {
                    return toast::show("Open a conversation first", None, 4.0);
                }
                if let Some(this) = owner.load() {
                    this.ask(words);
                }
            })
        });
        let help = [
            Button::new(mtm, rect(0.0, 0.0, 200.0, 30.0), None, "Turn On", "", Style::Full, false, || {
                crate::prefs::choose(|settings| settings.agents = true);
                agents::settle();
                dress();
                with_panel(Self::focus);
            }),
            Button::new(mtm, rect(0.0, 0.0, 200.0, 30.0), None, "Get Claude Code", "", Style::Full, false, || {
                if let Some(url) = objc2_foundation::NSURL::URLWithString(&NSString::from_str("https://claude.com/claude-code")) {
                    objc2_app_kit::NSWorkspace::sharedWorkspace().openURL(&url);
                }
            }),
        ];
        head.iter().chain(&usual).chain(&help).for_each(|button| this.addSubview(button));
        *state.head.borrow_mut() = head.into();
        *state.usual.borrow_mut() = usual.into();
        *state.help.borrow_mut() = help.into();
        state.send.set(send).ok();
        state.scroll.set(scroll).ok();
        state.words.set(words).ok();
        state.field.set(field).ok();
        this.renew();
        this
    }

    /// Every part at its place.
    fn place(&self) {
        let state = self.ivars();
        let (Some(scroll), Some(field), Some(send)) = (state.scroll.get(), state.field.get(), state.send.get()) else { return };
        let NSSize { width, height } = self.bounds().size;
        for (button, x) in state.head.borrow().iter().zip([width - 72.0, width - 40.0]) {
            button.setFrameOrigin(objc2_foundation::NSPoint::new(x, (HEAD - 30.0) / 2.0));
        }
        let top = height - BOX - AIR;
        field.setFrame(rect(AIR + 8.0, top + 8.0, (width - 2.0 * AIR - 52.0).max(20.0), BOX - 16.0));
        send.setFrameOrigin(objc2_foundation::NSPoint::new(width - AIR - 36.0, top + BOX - 36.0));
        let mut end = if field.isHidden() { height - AIR } else { top - AIR };
        for button in state.help.borrow().iter().rev().chain(state.usual.borrow().iter().rev()).filter(|button| !button.isHidden()) {
            end -= ROW;
            button.setFrame(rect(AIR, end + 2.0, width - 2.0 * AIR, ROW - 6.0));
        }
        scroll.setFrame(rect(0.0, HEAD, width, (end - HEAD - 4.0).max(0.0)));
        self.setNeedsDisplay(true);
    }

    /// Shows what fits now: what is missing, what could be asked, or what was said.
    fn renew(&self) {
        let state = self.ivars();
        let on = settings::with(|settings| settings.agents);
        let quiet = state.said.borrow().is_empty();
        let show = |all: &[Retained<Button>], there: &dyn Fn(usize) -> bool| all.iter().enumerate().for_each(|(n, button)| button.setHidden(!there(n)));
        show(&state.usual.borrow(), &|n| on && quiet && USUAL[n].3());
        show(&state.help.borrow(), &|n| if n == 0 { !on } else { on && state.is_missing.get() });
        if let (Some(field), Some(send)) = (state.field.get(), state.send.get()) {
            field.setFont(Some(&NSFont::systemFontOfSize(13.0 * panes::zoom())));
            field.setHidden(!on);
            send.setHidden(!on);
            send.shows(if state.stop.borrow().is_some() { |i| &i.square } else { |i| &i.sent });
        }
        self.place();
        self.write(0);
        self.subviews().to_vec().iter().for_each(|view| view.setNeedsDisplay(true));
    }

    fn focus(&self) {
        if let (Some(field), Some(window)) = (self.ivars().field.get().filter(|field| !field.isHidden()), self.window()) {
            window.makeFirstResponder(Some(field));
        }
    }

    fn begin_again(&self) {
        self.halt();
        let state = self.ivars();
        // Whatever still comes belongs to the conversation before.
        state.asked.set(state.asked.get() + 1);
        state.said.borrow_mut().clear();
        state.session.take();
        state.is_missing.set(false);
        self.renew();
        self.focus();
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
        let state = self.ivars();
        if state.stop.borrow().is_some() || !settings::with(|settings| settings.agents) {
            return;
        }
        let number = state.asked.get() + 1;
        state.asked.set(number);
        state.has_begun.set(false);
        state.is_missing.set(false);
        let stop = Stop::default();
        *state.stop.borrow_mut() = Some(stop.clone());
        state.said.borrow_mut().extend([(Who::Person, words.to_string(), 0), (Who::Doing, "Thinking\u{2026}".into(), 0)]);
        self.renew();
        self.to_end();
        let (text, session, app) = (claude::seen(&agents::before(), words), state.session.borrow().clone(), agents::way());
        let mut at = std::path::PathBuf::new();
        with_mails(|mails| at = mails.dir().join("claude"));
        let begun = std::thread::Builder::new().name("claude".into()).spawn(move || {
            let tell = move |said: Option<Said>| DispatchQueue::main().exec_async(move || with_panel(|panel| panel.heard(number, said)));
            match claude::find() {
                Some(program) => claude::ask(&Question { program, at, app, session, reach: Reach::All, text }, &stop, |said| tell(Some(said))),
                None => tell(None),
            }
        });
        if let Err(trouble) = begun {
            self.heard(number, Some(Said::Wrong(format!("Claude could not be started: {trouble}"))));
        }
    }

    /// Something came for this question. `None` says that Claude Code is not here.
    fn heard(&self, number: u64, said: Option<Said>) {
        let state = self.ivars();
        if state.asked.get() != number || state.stop.borrow().is_none() {
            return;
        }
        let over = {
            let mut all = state.said.borrow_mut();
            let mut doing = |words: Option<&str>| {
                if all.last().is_some_and(|last| last.0 == Who::Doing) {
                    all.pop();
                }
                all.extend(words.map(|words| (Who::Doing, words.to_string(), 0)));
            };
            match said {
                Some(Said::Began(session)) => {
                    state.has_begun.set(true);
                    *state.session.borrow_mut() = Some(session);
                    false
                }
                Some(Said::Text(text)) => {
                    doing(None);
                    match all.last_mut() {
                        Some((Who::Claude, words, _)) => words.push_str(&text),
                        _ => all.push((Who::Claude, text.trim_start().into(), 0)),
                    }
                    false
                }
                Some(Said::Using(tool)) => {
                    doing(Some(claude::doing(&tool)));
                    false
                }
                Some(Said::Done) => {
                    doing(None);
                    true
                }
                Some(Said::Wrong(why)) => {
                    doing(None);
                    all.push((Who::Trouble, why, 0));
                    // If this conversation cannot go on, the next question begins another one.
                    if !state.has_begun.get() {
                        state.session.take();
                    }
                    true
                }
                None => {
                    doing(None);
                    all.push((Who::Trouble, MISSING.into(), 0));
                    state.is_missing.set(true);
                    true
                }
            }
        };
        if over {
            state.stop.take();
            let low = self.is_at_end();
            self.renew();
            if low {
                self.to_end();
            }
            if let Some(words) = state.words.get() {
                toast::speak(words, "Claude has answered");
            }
        } else if !state.is_due.replace(true) {
            // An answer comes in many small pieces. They are shown a few times a second.
            crate::later(60, || with_panel(|panel| {
                panel.ivars().is_due.set(false);
                let low = panel.is_at_end();
                // Everything before this question stays as it is, so whoever has chosen something there keeps that.
                let first = panel.ivars().said.borrow().iter().rposition(|one| one.0 == Who::Person).unwrap_or(0);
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
        {
            let mut said = state.said.borrow_mut();
            if said.last().is_some_and(|last| last.0 == Who::Doing) {
                said.pop();
            }
            said.push((Who::Trouble, "Stopped.".into(), 0));
        }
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
        let state = self.ivars();
        // SAFETY: the text of the view is only used here, and nobody else changes it meanwhile.
        let Some(whole) = state.words.get().and_then(|words| unsafe { words.textStorage() }) else { return };
        let mut said = state.said.borrow_mut();
        let text = NSMutableAttributedString::new();
        let from = if first == 0 { 0 } else { said.get(first).map_or(whole.length(), |one| one.2).min(whole.length()) };
        for (who, words, start) in said.iter_mut().skip(first) {
            *start = from + text.length();
            piece(&text, *who, words, from == 0 && text.length() == 0);
        }
        if said.is_empty() {
            piece(&text, Who::Doing, if settings::with(|settings| settings.agents) { HELLO } else { CLOSED }, true);
        }
        whole.beginEditing();
        whole.replaceCharactersInRange_withAttributedString(NSRange::new(from, whole.length() - from), &text);
        whole.endEditing();
    }
}

/// One thing that was said, behind the others.
fn piece(text: &NSMutableAttributedString, who: Who, words: &str, is_first: bool) {
    let size = 13.0 * panes::zoom();
    let (bold, usual) = (NSFont::boldSystemFontOfSize(size - 1.0), NSFont::systemFontOfSize(size));
    let add = |part: &str, font: &NSFont, color: &NSColor, before: f64, link: Option<&str>| {
        let style = NSMutableParagraphStyle::new();
        style.setLineSpacing(2.0);
        style.setParagraphSpacingBefore(before);
        let looks = NSMutableDictionary::<NSString, AnyObject>::new();
        let set = |key: &NSString, value: &AnyObject| {
            // SAFETY: a string is copied as a key, and each value has the type that AppKit expects for it.
            unsafe { looks.setObject_forKey(value, ProtocolObject::from_ref(key)) };
        };
        // SAFETY: the keys are constants of AppKit.
        unsafe {
            set(NSFontAttributeName, font);
            set(NSForegroundColorAttributeName, color);
            set(NSParagraphStyleAttributeName, &style);
            link.iter().for_each(|link| set(NSLinkAttributeName, &NSString::from_str(link)));
        }
        // SAFETY: the values have the types that AppKit expects.
        let part = unsafe { NSAttributedString::new_with_attributes(&NSString::from_str(part), &looks) };
        text.appendAttributedString(&part);
    };
    let (plain, grey) = (NSColor::labelColor(), NSColor::secondaryLabelColor());
    let above = if is_first { 0.0 } else { 12.0 };
    match who {
        Who::Person | Who::Claude => {
            add(if who == Who::Person { "You\n" } else { "Claude\n" }, &bold, &grey, above, None);
            let words = words.trim_end();
            let mut at = 0;
            let links = if who == Who::Claude { claude::links(words) } else { vec![] };
            for (place, _) in links {
                add(&words[at..place.start], &usual, &plain, 0.0, None);
                add(&words[place.clone()], &usual, &plain, 0.0, Some(&words[place.clone()]));
                at = place.end;
            }
            add(&format!("{}\n", &words[at..]), &usual, &plain, 0.0, None);
        }
        Who::Trouble => add(&format!("{words}\n"), &usual, &NSColor::systemRedColor(), above, None),
        Who::Doing => add(&format!("{words}\n"), &usual, &grey, above, None),
    }
}
