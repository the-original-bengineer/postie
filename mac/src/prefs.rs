//! The window with the settings. The pages, their words and their order are Edison's, without what needs Edison's server.
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{BTreeSet, HashSet};
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};

use agent::Helper;
use agent::claude::SignIn;
use dispatch2::{DispatchQueue, MainThreadBound};
use engine::names::picture;
use engine::store::Account;
use engine::worker::Event;
use engine::{compose, page, rich, when};
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAccessibility, NSAutoresizingMaskOptions as Fit, NSBackingStoreType, NSColor, NSColorPanel, NSControlStateValueOff, NSControlTextEditingDelegate, NSDatePicker, NSDatePickerElementFlags, NSDatePickerStyle, NSEvent,
    NSFont, NSImage, NSModalResponseOK, NSOpenPanel, NSProgressIndicator, NSProgressIndicatorStyle, NSScrollView, NSScrollerStyle, NSSearchField, NSSearchFieldDelegate, NSSplitViewController, NSSplitViewItem, NSSwitch, NSTextField, NSTextFieldDelegate, NSView, NSWindow,
    NSWindowButton, NSWindowCollectionBehavior, NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{NSArray, NSData, NSDate, NSLocale, NSNotification, NSObjectProtocol, NSRect, NSSize, NSString, NSURL, NSUserDefaults, ns_string};

use crate::bar::{Bar, Item};
use crate::button::{Button, Pick, Style};
use crate::composer::{FONTS, SIZES};
use crate::deed::{self, Deed};
use crate::preview::{Code, Preview};
use crate::draw::{Pen, rect, rgb, themed};
use crate::editor::{Editor, Format, Given};
use crate::faces;
use crate::forms::{Form, LEFT, Page, STEP, put, right};
use crate::keys::{self, KEYS};
use crate::marks::{self, About, Is};
use crate::settings::{self, Own, Rule, Settings, Text};
use crate::sidebar::{delete_label, make_label, rename_label};
use crate::touch::{Touch, fade};
use crate::{login, panes, place, with_mails};

mod away;
pub use away::away_is_known;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tab {
    General,
    Accounts,
    Appearance,
    Notifications,
    Shortcuts,
    Labels,
    Actions,
    Rules,
    Blocked,
    Signatures,
    Templates,
    Times,
    Away,
    Brief,
    Calendar,
    Calls,
    Agents,
}

/// The pages in the order of the sidebar. Two of them have a second side, see `Tab::sides`.
const TABS: [(Tab, &str, Pick); 15] = [
    (Tab::General, "General", |i| &i.general),
    (Tab::Accounts, "Accounts", |i| &i.accounts),
    (Tab::Appearance, "Appearance", |i| &i.appearance),
    (Tab::Notifications, "Notifications", |i| &i.notifications),
    (Tab::Shortcuts, "Shortcuts", |i| &i.shortcuts),
    (Tab::Labels, "Labels", |i| &i.labels),
    (Tab::Actions, "Quick Actions", |i| &i.actions),
    (Tab::Rules, "Rules and Blocked", |i| &i.rules),
    (Tab::Signatures, "Signatures, Templates", |i| &i.signatures),
    (Tab::Times, "Snooze, Send Later", |i| &i.snooze),
    (Tab::Away, "Out of Office", |i| &i.away),
    (Tab::Brief, "Brief", |i| &i.sun),
    (Tab::Calendar, "Calendar", |i| &i.today),
    (Tab::Calls, "Calls", |i| &i.calls),
    (Tab::Agents, "Claude and ChatGPT", |i| &i.spark),
];

impl Tab {
    /// The heading over the page in the sidebar.
    fn group(self) -> &'static str {
        match self {
            Tab::General | Tab::Accounts | Tab::Appearance | Tab::Notifications | Tab::Shortcuts => "Postie",
            Tab::Labels | Tab::Actions | Tab::Rules | Tab::Blocked | Tab::Signatures | Tab::Templates | Tab::Times | Tab::Away => "Mail",
            Tab::Brief | Tab::Calendar | Tab::Calls | Tab::Agents => "Your Day",
        }
    }

    /// The two sides of a page that has two lists, with their names. The first one stands in the sidebar for both.
    fn sides(self) -> Option<[(Tab, &'static str); 2]> {
        match self {
            Tab::Rules | Tab::Blocked => Some([(Tab::Rules, "Rules"), (Tab::Blocked, "Blocked Senders")]),
            Tab::Signatures | Tab::Templates => Some([(Tab::Signatures, "Signatures"), (Tab::Templates, "Templates")]),
            _ => None,
        }
    }

    /// The page in the sidebar that this one belongs to.
    fn row(self) -> Tab {
        self.sides().map_or(self, |sides| sides[0].0)
    }
}

/// A page, and beside it the names of all pages under the search.
const WIDE: f64 = 851.0;
const HIGH: f64 = 640.0;
const SIDE: f64 = 220.0;
const TOP: f64 = 46.0;
const ROW: f64 = 32.0;
/// The room of a heading over a group of pages.
const GROUP: f64 = 28.0;
/// Where the right half of a page with a list begins.
const HALF: f64 = 306.0;
/// Where the fields beside a list begin.
const BESIDE: f64 = HALF + 14.0;

/// Edison's colours for accounts.
const COLORS: [u32; 24] = [
    0xf44336, 0xef9a9a, 0xec407a, 0xf8bbd0, 0x9c27b0, 0xf497fd, 0x673ab7, 0xb39ddb, 0x3f51b5, 0xb2c2ff, 0x2196f3, 0xb6e3ff, 0x00bcd4, 0x8ee6e6, 0x4caf50, 0xbfecb8, 0xfdd835, 0xf8f88c, 0xfb8c00, 0xffd38a, 0x6d4c41,
    0xa1887f, 0xa4a4a4, settings::NO_COLOR,
];

/// What a quick button or a swipe can do: the name in the settings, and the one for people.
const DEEDS: [(&str, &str); 10] = [
    ("none", "None"), ("archive", "Archive"), ("trash", "Trash"), ("spam", "Mark as Spam"), ("read", "Mark Read/Unread"), ("flag", "Flag/Unflag"), ("pin", "Pin/Unpin"), ("snooze", "Snooze"),
    ("folder", "Move to Folder"), ("label", "Apply Labels"),
];

struct Prefs {
    window: Retained<NSWindow>,
    board: Retained<Board>,
    scroll: Retained<NSScrollView>,
    page: Retained<Page>,
    search: Retained<NSSearchField>,
    _bar: Retained<Bar>,
    tab: Cell<Tab>,
    /// The account that a page is about, by its address.
    account: RefCell<String>,
    /// The signature or the template that is open.
    text: Cell<usize>,
    editor: RefCell<Option<Retained<Editor>>>,
    /// How the HTML that is written by hand looks.
    preview: RefCell<Option<Retained<Preview>>>,
    /// The switch of the rule that is open, what stands under it, and how many mails fit.
    rule: RefCell<Option<(Retained<NSSwitch>, Retained<NSTextField>)>>,
    fit: RefCell<Vec<u32>>,
    /// Among the blocked: the ones that fit this, and the ones that are ticked.
    find: RefCell<String>,
    ticked: RefCell<BTreeSet<String>>,
    /// The command that gets new keys.
    asking: Cell<Option<usize>>,
    /// All words of every page, for the search.
    words: OnceCell<Vec<(Tab, String)>>,
}

thread_local! {
    static OPEN: RefCell<Option<Rc<Prefs>>> = const { RefCell::new(None) };
    /// How far the model for drafts is, while its page is shown.
    static COMING: RefCell<Option<Retained<NSProgressIndicator>>> = const { RefCell::new(None) };
}

fn with(f: impl FnOnce(&Rc<Prefs>)) {
    if let Some(prefs) = OPEN.with_borrow(Clone::clone) {
        f(&prefs);
    }
}

#[derive(Default)]
struct BoardState {
    prefs: RefCell<Weak<Prefs>>,
    touch: Touch,
}

define_class!(
    /// The sidebar: the names of the pages. Nothing is drawn behind them, so that its material shows.
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "EmailBoard"]
    #[ivars = BoardState]
    struct Board;

    impl Board {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let (Some(pen), Some(prefs)) = (Pen::current(), self.ivars().prefs.borrow().upgrade()) else { return };
            themed(|t| {
                let mut group = "";
                for (row, (y, (tab, name, icon))) in placed(prefs.tabs()).into_iter().enumerate() {
                    let mine = tab.row() == prefs.tab.get().row();
                    if std::mem::replace(&mut group, tab.group()) != group {
                        pen.text(&t.note, &t.grey, group, 20.0, y - 22.0, 18.0, SIDE - 40.0);
                    }
                    let area = rect(10.0, y, SIDE - 20.0, ROW);
                    if mine {
                        pen.round(area, 9.0, &t.idle);
                    }
                    self.ivars().touch.draw(&pen, t, row, area, 9.0);
                    pen.icon(icon(&t.icons), 20.0, y + 7.0, 18.0, &t.accent);
                    pen.text(if mine { &t.chosen } else { &t.side }, &t.text, name, 46.0, y, ROW, SIDE - 66.0);
                }
            });
        }

        /// The keyboard starts here, so that opening the window does not start a search.
        #[unsafe(method(acceptsFirstResponder))]
        fn accepts_first_responder(&self) -> bool {
            true
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            let by = match event.keyCode() {
                126 => -1,
                125 => 1,
                // SAFETY: hands a key we do not use to the class above.
                _ => return unsafe { msg_send![super(self), keyDown: event] },
            };
            with(|prefs| {
                let tabs = prefs.tabs();
                let next = tabs.iter().position(|tab| tab.0.row() == prefs.tab.get().row()).map_or(Some(0), |at| at.checked_add_signed(by));
                if let Some((tab, ..)) = next.and_then(|at| tabs.get(at)) {
                    prefs.show(*tab, false);
                }
            });
        }

        #[unsafe(method(mouseMoved:))]
        fn moved(&self, event: &NSEvent) {
            self.ivars().touch.over(self, self.at(event));
        }

        #[unsafe(method(mouseExited:))]
        fn exited(&self, _event: &NSEvent) {
            self.ivars().touch.over(self, None);
        }

        #[unsafe(method(mouseDown:))]
        fn down(&self, event: &NSEvent) {
            let at = self.at(event);
            self.ivars().touch.down(self, at);
            with(|prefs| if let Some((tab, ..)) = at.and_then(|row| prefs.tabs().get(row).copied()) { prefs.show(tab, false) });
        }

        #[unsafe(method(mouseUp:))]
        fn up(&self, event: &NSEvent) {
            self.ivars().touch.up(self, self.at(event));
        }

        #[unsafe(method_id(accessibilityChildren))]
        fn children(&self) -> Option<Retained<NSArray>> {
            let mut rows = vec![];
            with(|prefs| rows = placed(prefs.tabs()).iter().map(|(y, (tab, name, _))| {
                let tab = *tab;
                About { words: (*name).into(), area: rect(8.0, *y, SIDE - 16.0, ROW), is: Is::Pick(prefs.tab.get().row() == tab.row(), Rc::new(move || with(|prefs| prefs.show(tab, false)))) }
            }).collect());
            Some(marks::all(self, rows))
        }

        /// Escape closes the window, as in the system's own settings.
        #[unsafe(method(cancelOperation:))]
        fn cancel(&self, _sender: Option<&objc2::runtime::AnyObject>) {
            self.window().inspect(|window| window.performClose(None));
        }
    }

    // SAFETY: the protocol has no extra conditions.
    unsafe impl NSObjectProtocol for Board {}

    // SAFETY: the method has the signature that AppKit calls.
    unsafe impl NSControlTextEditingDelegate for Board {
        #[unsafe(method(controlTextDidChange:))]
        fn sought(&self, _note: &NSNotification) {
            with(Prefs::seek);
        }
    }

    // SAFETY: the protocol has no extra conditions.
    unsafe impl NSTextFieldDelegate for Board {}
    // SAFETY: the protocol has no extra conditions.
    unsafe impl NSSearchFieldDelegate for Board {}
);

impl Board {
    fn at(&self, event: &NSEvent) -> Option<usize> {
        let at = self.convertPoint_fromView(event.locationInWindow(), None);
        let mut row = None;
        with(|prefs| row = placed(prefs.tabs()).iter().position(|(y, _)| (*y..*y + ROW).contains(&at.y)));
        row.filter(|_| at.x < SIDE)
    }
}

/// Where each of these pages stands in the sidebar, with room for a heading before each group.
fn placed<P>(tabs: Vec<(Tab, &'static str, P)>) -> Vec<(f64, (Tab, &'static str, P))> {
    let (mut y, mut group) = (TOP, "");
    tabs.into_iter().map(|tab| {
        if std::mem::replace(&mut group, tab.0.group()) != group {
            y += GROUP;
        }
        y += ROW;
        (y - ROW, tab)
    }).collect()
}

/// The page that was open last, also before the last start.
pub fn last() -> Tab {
    TABS.get(NSUserDefaults::standardUserDefaults().integerForKey(ns_string!("Settings page")) as usize).map_or(Tab::General, |tab| tab.0)
}

/// Opens the window, or brings it to the front.
pub fn open(tab: Tab, account: Option<u16>) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let there = OPEN.with_borrow(Option::is_some);
    if !there {
        let prefs = Prefs::new(mtm);
        OPEN.set(Some(prefs));
    }
    with(|prefs| {
        if let Some(own) = all().into_iter().find(|own| Some(own.id) == account) {
            *prefs.account.borrow_mut() = own.address;
        }
        if !there || account.is_some() || tab != last() {
            prefs.show(tab, false);
        }
        if !there {
            prefs.window.center();
            prefs.window.makeFirstResponder(Some(&prefs.board));
        }
        prefs.window.makeKeyAndOrderFront(None);
    });
}

/// Whether this is the window with the settings.
pub fn is_it(window: &NSWindow) -> bool {
    OPEN.with_borrow(|open| open.as_ref().is_some_and(|prefs| std::ptr::eq(&*prefs.window, window)))
}

/// The window was closed.
pub fn closed(window: &NSWindow) {
    if is_it(window) && let (Some(gone), Some(mtm)) = (OPEN.take(), MainThreadMarker::new()) {
        // Its views may still be at work in the call that closed it.
        let gone = MainThreadBound::new(gone, mtm);
        DispatchQueue::main().exec_async(move || drop(gone));
    }
}

/// The accounts or the labels are others now.
pub fn renew() {
    with(|prefs| {
        let typing = prefs.window.firstResponder().is_some_and(|there| there.downcast::<objc2_app_kit::NSText>().is_ok());
        if !typing && matches!(prefs.tab.get(), Tab::Labels | Tab::Accounts | Tab::Notifications | Tab::Calendar | Tab::Away) {
            again();
        }
    });
}

/// macOS lets the app hear calls now, so nothing asks for that any more.
pub fn allowed() {
    with(|prefs| if prefs.tab.get() == Tab::Calls { again() });
}

/// Builds the page once more, after the click that asks for it is over.
fn again() {
    DispatchQueue::main().exec_async(|| with(|prefs| prefs.show(prefs.tab.get(), true)));
}

fn all() -> Vec<Account> {
    let mut all = vec![];
    with_mails(|mails| all.clone_from(&mails.accounts.borrow()));
    all
}

/// From the menu bar. The page follows, if it is open.
pub fn choose(change: impl FnOnce(&mut Settings)) {
    set(change);
    with(|_| again());
}

fn set(change: impl FnOnce(&mut Settings)) {
    settings::change(change);
    crate::settle();
}

/// The same while a person types, which should not draw the whole mail window at every letter.
fn set_text(change: impl FnOnce(&mut Settings)) {
    settings::change(change);
    crate::settle_soon();
}

fn set_own(address: &str, change: impl FnOnce(&mut Own)) {
    set_text(|settings| change(settings.accounts.entry(address.into()).or_default()));
}

fn names(all: &[&str]) -> Vec<String> {
    all.iter().map(ToString::to_string).collect()
}

/// The number of `now` among the values, or the first one.
fn among<T: PartialEq>(values: &[T], now: &T) -> usize {
    values.iter().position(|value| value == now).unwrap_or(0)
}

/// A button as wide as its words, which starts at `x`, or ends there with `ends`.
fn press(form: &Form, x: f64, y: f64, ends: bool, words: &str, act: impl Fn() + 'static) -> Retained<Button> {
    let wide = themed(|t| t.side.width(words)).ceil() + 32.0;
    let area = rect(if ends { x - wide } else { x }, y, wide, 30.0);
    let button = Button::new(form.page.mtm(), area, None, words, "", Style::Framed, false, act);
    form.known(words, rect(area.origin.x + 16.0, y + 4.0, wide - 32.0, 22.0));
    form.add(&button);
    button
}

/// Grey words alone on a section.
fn nothing(form: &mut Form, words: &'static str) {
    form.row();
    form.known(words, rect(LEFT, form.y, themed(|t| t.note.width(words)), 24.0));
    form.paint(rect(LEFT, form.y, WIDE - 2.0 * LEFT, 24.0), move |pen, t, area| _ = pen.text(&t.note, &t.grey, words, area.origin.x, area.origin.y, 24.0, area.size.width));
    form.y += STEP;
}

impl Prefs {
    fn new(mtm: MainThreadMarker) -> Rc<Self> {
        // Apple dims the buttons that make a window of settings small or large: it is one key away, and as large as its page.
        let how = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Resizable | NSWindowStyleMask::FullSizeContentView;
        // SAFETY: the usual way to make a window. `OPEN` holds it until it is closed, so AppKit may not release it as well.
        let window = unsafe {
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), rect(0.0, 0.0, SIDE + WIDE, HIGH), how, NSBackingStoreType::Buffered, false);
            window.setReleasedWhenClosed(false);
            window
        };
        window.setCollectionBehavior(NSWindowCollectionBehavior::FullScreenNone);
        window.setBackgroundColor(Some(&themed(|t| t.ground())));
        let ((side, at_side), (right, at_page)) = (crate::pane(mtm, SIDE, HIGH), crate::pane(mtm, WIDE, HIGH));
        let all = Fit::ViewWidthSizable | Fit::ViewHeightSizable;
        // SAFETY: the usual way to make a view.
        let board: Retained<Board> = unsafe { msg_send![super(Board::alloc(mtm).set_ivars(BoardState::default())), initWithFrame: rect(0.0, 0.0, SIDE, HIGH)] };
        board.setWantsLayer(true);
        board.setAutoresizingMask(all);
        Touch::watch(&board, false);
        at_side.addSubview(&board);
        let page = Page::new(mtm, WIDE);
        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), rect(0.0, 0.0, WIDE, HIGH));
        scroll.setHasVerticalScroller(true);
        scroll.setScrollerStyle(NSScrollerStyle::Overlay);
        scroll.setDrawsBackground(false);
        scroll.setAutomaticallyAdjustsContentInsets(false);
        scroll.setAutoresizingMask(all);
        scroll.setDocumentView(Some(&page));
        at_page.addSubview(&scroll);
        let search = NSSearchField::initWithFrame(NSSearchField::alloc(mtm), rect(10.0, 6.0, SIDE - 20.0, 30.0));
        search.setPlaceholderString(Some(ns_string!("Search")));
        search.setAccessibilityLabel(Some(ns_string!("Search settings")));
        // SAFETY: the board lives as long as the field on it.
        unsafe { search.setDelegate(Some(ProtocolObject::from_ref(&*board))) };
        board.addSubview(&search);
        let panes = NSSplitViewController::new(mtm);
        for (item, wide) in [(NSSplitViewItem::sidebarWithViewController(&side), SIDE), (NSSplitViewItem::splitViewItemWithViewController(&right), WIDE)] {
            item.setMinimumThickness(wide);
            item.setMaximumThickness(wide);
            item.setCanCollapse(false);
            panes.addSplitViewItem(&item);
        }
        window.setContentViewController(Some(&panes));
        let bar = Bar::new(&window, "settings", vec![Item::Side, Item::Stretch]);
        window.setContentSize(NSSize::new(SIDE + WIDE + 1.0, HIGH));
        window.setContentMinSize(NSSize::new(SIDE + WIDE + 1.0, 600.0));
        window.setContentMaxSize(NSSize::new(SIDE + WIDE + 1.0, 4000.0));
        window.standardWindowButton(NSWindowButton::ZoomButton).inspect(|button| button.setEnabled(false));
        let this = Rc::new(Self {
            window, board, scroll, page, search, _bar: bar, tab: Cell::new(Tab::General), account: RefCell::default(), text: Cell::new(0), rule: RefCell::default(), fit: RefCell::default(), editor: RefCell::default(), preview: RefCell::default(), find: RefCell::default(),
            ticked: RefCell::default(), asking: Cell::new(None), words: OnceCell::new(),
        });
        *this.board.ivars().prefs.borrow_mut() = Rc::downgrade(&this);
        this
    }

    /// The pages that have what is typed in the search, and without a search all of them.
    fn tabs(&self) -> Vec<(Tab, &'static str, Pick)> {
        let sought = self.search.stringValue().to_string().trim().to_lowercase();
        if sought.is_empty() {
            return TABS.to_vec();
        }
        let words = self.words.get_or_init(|| {
            let page = Page::new(self.page.mtm(), 800.0);
            TABS.iter().flat_map(|(tab, name, _)| tab.sides().map_or(vec![(*tab, *name)], Vec::from)).map(|(tab, name)| {
                page.clear();
                self.fill(tab, &page);
                (tab, name.to_lowercase() + "\n" + &page.words())
            }).collect()
        });
        // Of a page with two sides the one that is open stays, if it has the words too.
        let fits = |tab: Tab| words.iter().filter(|(one, words)| one.row() == tab && words.contains(&sought)).map(|one| one.0).max_by_key(|one| *one == self.tab.get());
        TABS.iter().filter_map(|(tab, name, icon)| fits(*tab).map(|tab| (tab, *name, *icon))).collect()
    }

    fn seek(self: &Rc<Self>) {
        let tabs = self.tabs();
        let open = if tabs.is_empty() || tabs.iter().any(|tab| tab.0 == self.tab.get()) { self.tab.get() } else { tabs[0].0 };
        if open != self.tab.get() {
            self.show(open, false);
        } else {
            self.mark();
        }
        self.board.setNeedsDisplay(true);
    }

    fn mark(&self) {
        if let Some(y) = self.page.seek(self.search.stringValue().to_string().trim()) {
            self.page.scrollRectToVisible(rect(0.0, (y - 60.0).max(0.0), 10.0, 160.0));
        }
    }

    fn show(&self, tab: Tab, keep: bool) {
        if !keep {
            self.text.set(0);
            self.ticked.borrow_mut().clear();
            self.find.borrow_mut().clear();
            self.asking.set(None);
        }
        self.tab.set(tab);
        if let Some(n) = TABS.iter().position(|one| one.0 == tab.row()) {
            self.window.setTitle(&NSString::from_str(TABS[n].1));
            NSUserDefaults::standardUserDefaults().setInteger_forKey(n as isize, ns_string!("Settings page"));
        }
        fade(&self.scroll);
        let seen = self.page.visibleRect();
        self.page.clear();
        self.fill(tab, &self.page);
        if keep { _ = self.page.scrollRectToVisible(seen) } else { self.page.scrollPoint(objc2_foundation::NSPoint::new(0.0, 0.0)) }
        self.mark();
        self.board.setNeedsDisplay(true);
    }

    fn fill(&self, tab: Tab, page: &Page) {
        let mut form = Form::new(page);
        let now = settings::with(Settings::clone);
        if let Some(sides) = tab.sides() {
            self.turns(&mut form, tab, sides);
        }
        match tab {
            Tab::General => general(&mut form, &now),
            Tab::Notifications => self.notifications(&mut form, &now),
            Tab::Labels => self.labels(&mut form, &now),
            Tab::Accounts => self.accounts(&mut form, &now),
            Tab::Appearance => appearance(&mut form, &now),
            Tab::Actions => actions(&mut form, &now),
            Tab::Shortcuts => self.shortcuts(&mut form),
            Tab::Signatures => self.texts(&mut form, &now, false),
            Tab::Templates => self.texts(&mut form, &now, true),
            Tab::Times => {
                times(&mut form, "Snooze", "What the clock button of a message offers. A snoozed message leaves the Inbox and comes back at that time.", (now.snooze, now.snooze_day), |settings| (&mut settings.snooze, &mut settings.snooze_day));
                times(&mut form, "Send Later", "What Send Later offers in a new message. The message leaves by itself at that time.", (now.later, now.later_day), |settings| (&mut settings.later, &mut settings.later_day));
            }
            Tab::Away => self.away(&mut form),
            Tab::Brief => brief(&mut form, &now),
            Tab::Calendar => calendar(&mut form, &now),
            Tab::Calls => calls(&mut form, &now),
            Tab::Agents => agents(&mut form, &now),
            Tab::Blocked => self.blocked(&mut form, &now),
            Tab::Rules => self.rules(&mut form, &now),
        }
        form.done();
    }

    /// The two sides of a page beside each other, one of them open.
    fn turns(&self, form: &mut Form, open: Tab, sides: [(Tab, &'static str); 2]) {
        let mut x = LEFT - 5.0;
        for (tab, name) in sides {
            let wide = themed(|t| t.chosen.width(name)).ceil() + 28.0;
            let button = Button::new(form.page.mtm(), rect(x, form.y + 3.0, wide, 26.0), None, name, "", Style::Side, false, move || with(|prefs| prefs.show(tab, false)));
            button.is_on(tab == open);
            form.known(name, rect(x + 14.0, form.y + 5.0, wide - 28.0, 22.0));
            form.add(&button);
            x += wide;
        }
        form.paint(rect(LEFT - 8.0, form.y, x - LEFT + 11.0, 32.0), |pen, t, area| pen.round(area, 16.0, &t.pill));
        form.y += 44.0;
    }

    /// The account that the page is about.
    fn chosen(&self) -> Option<Account> {
        let all = all();
        let at = all.iter().position(|own| own.address == *self.account.borrow()).unwrap_or(0);
        all.into_iter().nth(at)
    }

    /// The accounts under each other, one of them chosen.
    fn list(&self, form: &mut Form) {
        let x = LEFT - 8.0;
        let chosen = self.chosen().map(|own| own.address);
        for own in all() {
            let (area, mine) = (rect(x, form.y, HALF - LEFT, 64.0), chosen.as_ref() == Some(&own.address));
            let (letter, colors) = picture("", &own.address);
            let (name, address) = (own.name.clone(), own.address.clone());
            form.known(&format!("{name} {address}"), rect(x + 66.0, form.y + 14.0, 160.0, 36.0));
            form.hit(area, 8.0, move || {
                with(|prefs| prefs.account.borrow_mut().clone_from(&own.address));
                again();
            });
            form.paint(area, move |pen, t, area| {
                let (x, y) = (area.origin.x, area.origin.y);
                if mine {
                    pen.round(area, 8.0, &t.selected);
                }
                if let Some(face) = faces::face(&address, true) {
                    pen.face(&face, rect(x + 12.0, y + 12.0, 40.0, 40.0), &t.line);
                } else {
                    pen.gradient(rect(x + 12.0, y + 12.0, 40.0, 40.0), colors.0, (colors.1, 1.0), true, false, 1.0);
                    pen.text(&t.initial, &t.on_accent, &letter, x + 32.0 - t.initial.width(&letter) / 2.0, y + 13.0, 38.0, 40.0);
                }
                let max = area.size.width - 74.0;
                if name == address {
                    pen.text(&t.label, &t.text, &name, x + 66.0, y, 64.0, max);
                } else {
                    pen.text(&t.label, &t.text, &name, x + 66.0, y + 13.0, 18.0, max);
                    pen.text(&t.time, &t.grey, &address, x + 66.0, y + 33.0, 18.0, max);
                }
            });
            form.y += 66.0;
        }
    }

    fn notifications(&self, form: &mut Form, now: &Settings) {
        if now.knows_silence {
            form.head("Notifications Are Off");
            form.row();
            form.before("macOS holds back notifications from Mailwoot");
            press(form, WIDE - LEFT, form.y - 3.0, true, "Open System Settings", crate::notify::open_settings);
            form.y += STEP;
        } else if crate::notify::may() == Some(crate::notify::May::Unasked) {
            form.head("Notifications Are Off");
            form.row();
            form.before("New mail comes in without a banner and without a sound");
            press(form, WIDE - LEFT, form.y - 3.0, true, "Turn On Notifications", crate::notify::turn_on);
            form.y += STEP;
        }
        form.head("New Mail");
        let top = form.y;
        form.y += 4.0;
        self.list(form);
        let end = form.y;
        let Some(own) = self.chosen() else { return form.say("There is no account yet. Add one on the Accounts page.", 500.0) };
        let mine = now.accounts.get(&own.address).cloned().unwrap_or_default();
        (form.x, form.y) = (BESIDE, top + 4.0);
        form.small(&own.name);
        form.say(match &*mine.notify {
            "none" => "You are not notified of new mail in this account.",
            "important" if own.service.is_empty() => "You are notified of mail that Gmail marks as important in this account.",
            _ => "You are notified of all new mail in this account.",
        }, 380.0);
        // Other services do not say what is important.
        for (value, name) in [("none", "None"), ("", "All mail"), ("important", "Important mail only")].into_iter().filter(|(value, _)| *value != "important" || own.service.is_empty()) {
            let address = own.address.clone();
            form.radio(name, mine.notify == value, move |_| {
                set_own(&address, |own| own.notify = value.into());
                again();
            });
            form.y -= 9.0;
        }
        form.x = LEFT;
        form.y = form.y.max(end) + 10.0;
        form.paint(rect(HALF, top + 4.0, 1.0, form.y - top - 14.0), |pen, t, area| pen.fill(area, &t.line));
        form.head("Sound and Dock");
        form.check("Play a sound for new mail", now.notification_sound, |on| set(|settings| settings.notification_sound = on));
        form.choice("Number on the Dock icon:", &names(&["Unread mail", "None"]), usize::from(now.count_badge == "hide"), |n| set(|settings| settings.count_badge = ["unread", "hide"][n].into()));
        if crate::notify::may() == Some(crate::notify::May::NoNumber) && now.count_badge != "hide" {
            form.row();
            form.before("This number is off for Mailwoot in the settings of macOS");
            press(form, WIDE - LEFT, form.y - 3.0, true, "Open System Settings", crate::notify::open_settings);
            form.y += STEP;
        }
        form.row();
        form.before("Banners, and what they show while the screen is locked");
        press(form, WIDE - LEFT, form.y - 3.0, true, "Open System Settings", crate::notify::open_settings);
        form.y += STEP;
        form.head("Muted Senders");
        form.say("Their mail comes into your Inbox without a notification. To add somebody, open the menu of a message with the right mouse button and choose Mute Notifications from Sender.", form.wide());
        if now.muted.is_empty() {
            return nothing(form, "You have not muted anyone.");
        }
        for address in now.muted.clone() {
            form.row();
            form.before(&address);
            press(form, WIDE - LEFT, form.y - 3.0, true, "Unmute", move || {
                set(|settings| settings.muted.retain(|one| *one != address));
                again();
            });
            form.y += STEP;
        }
    }

    fn labels(&self, form: &mut Form, now: &Settings) {
        let end = WIDE - LEFT;
        form.say("Manage your list of labels and decide what's shown in your menu list. Removing a label won't remove messages with that label.", 580.0);
        let all = all();
        let Some(own) = self.chosen() else { return form.say("There is no account yet. Add one on the Accounts page.", 500.0) };
        let addresses: Vec<String> = all.iter().map(|own| own.address.clone()).collect();
        let at = among(&addresses, &own.address);
        let account = own.id;
        press(form, end, 16.0, true, "New Label", move || make_label(account));
        form.part();
        form.choice("Account:", &all.iter().map(|own| own.name.clone()).collect::<Vec<_>>(), at, move |n| {
            with(|prefs| prefs.account.borrow_mut().clone_from(&addresses[n]));
            again();
        });
        let mut labels = vec![];
        with_mails(|mails| labels = mails.labels(own.id));
        form.part();
        if labels.is_empty() {
            return nothing(form, "This account has no labels of your own.");
        }
        form.row();
        form.paint(rect(LEFT, form.y, end - LEFT, 24.0), |pen, t, area| {
            pen.text(&t.note, &t.grey, "Label", area.origin.x, area.origin.y, 24.0, 200.0);
            pen.text_right(&t.note, &t.grey, "Show in menu", area.origin.x + area.size.width, area.origin.y, 24.0);
        });
        form.y += STEP;
        for (number, gmail, name) in labels {
            let key = (own.address.clone(), gmail);
            form.row();
            form.before(&name);
            form.switch(&format!("Show {name} in the menu"), !now.hidden_labels.contains(&key), move |on| set(|settings| {
                settings.hidden_labels.retain(|hidden| *hidden != key);
                if !on {
                    settings.hidden_labels.push(key.clone());
                }
            }));
            form.add(&Button::icon(form.page.mtm(), (end - 62.0, form.y + 12.0), |i| &i.trash, 16.0, &format!("Delete {name}"), move || delete_label(account, number)));
            form.add(&Button::icon(form.page.mtm(), (end - 96.0, form.y + 12.0), |i| &i.pencil, 16.0, &format!("Rename {name}"), move || rename_label(account, number)));
            form.y += STEP;
        }
    }

    fn accounts(&self, form: &mut Form, now: &Settings) {
        let mtm = form.page.mtm();
        form.part();
        form.y += 4.0;
        let top = form.y;
        self.list(form);
        press(form, LEFT, form.y + 10.0, false, "Add Account", crate::add_account);
        let end = form.y + 60.0;
        let Some(own) = self.chosen() else { return };
        let mine = now.accounts.get(&own.address).cloned().unwrap_or_default();
        (form.x, form.y) = (BESIDE, top + 4.0);
        if crate::is_lost(&own.address) {
            let address = own.address.clone();
            form.say(&format!("{}, so no new mail comes for this account.", crate::ending(&address)), WIDE - LEFT - form.x);
            press(form, form.x, form.y - 6.0, false, "Sign In Again", move || crate::sign_in_to(&address));
            form.y += 36.0;
        }
        if faces::is_shy(&own.address) && !crate::is_lost(&own.address) {
            let address = own.address.clone();
            form.say("This account came before Mailwoot could show your Google photo. Google asks you once.", WIDE - LEFT - form.x);
            press(form, form.x, form.y - 6.0, false, "Show My Photo", move || crate::sign_in_to(&address));
            form.y += 36.0;
        }
        if let Some(far) = crate::still_coming() {
            form.say(&far, WIDE - LEFT - form.x);
        }
        form.small(&format!("{} Account", own.service()));
        form.column = 104.0;
        let till = WIDE - LEFT;
        let line = |form: &mut Form, words: &str, value: &str, hint: &str, change: fn(&mut Own, String)| {
            let address = own.address.clone();
            form.field(words, value, hint, till, move |typed| set_own(&address, |own| change(own, typed)));
        };
        line(form, "Description:", if mine.name.is_empty() { &own.name } else { &mine.name }, "", |own, typed| own.name = typed.trim().into());
        line(form, "Sender Name:", &mine.sender, "The name that others see", |own, typed| own.sender = typed.trim().into());
        line(form, "Always Cc:", &mine.cc, "Comma-separated email addresses", |own, typed| own.cc = typed);
        line(form, "Always Bcc:", &mine.bcc, "Comma-separated email addresses", |own, typed| own.bcc = typed);
        form.y += 8.0;
        let left = form.before("Color:");
        // An account that has none of its own got one out of another row, and the nearest one here stands for it.
        let color = mine.color.unwrap_or_else(|| {
            let far = |one: u32| (0..3).map(|n| (one >> (8 * n) & 255).abs_diff(own.color >> (8 * n) & 255).pow(2)).sum::<u32>();
            COLORS.into_iter().filter(|one| *one != settings::NO_COLOR).min_by_key(|one| far(*one)).unwrap_or(own.color)
        });
        for (n, one) in COLORS.into_iter().enumerate() {
            let area = rect(left + (n % 12) as f64 * 29.0, form.y + (n / 12) as f64 * 29.0, 24.0, 24.0);
            form.paint(area, move |pen, t, area| {
                if one == settings::NO_COLOR {
                    pen.border(area, 12.0, &t.line);
                    pen.icon(&t.icons.close, area.origin.x + 6.0, area.origin.y + 6.0, 12.0, &t.grey);
                } else {
                    pen.disc(area, &rgb(one));
                }
                if one == color {
                    pen.icon(&t.icons.check, area.origin.x + 5.0, area.origin.y + 5.0, 14.0, if one == settings::NO_COLOR { &t.text } else { &t.on_accent });
                }
            });
            let address = own.address.clone();
            form.hit(area, 12.0, move || {
                set_own(&address, |own| own.color = Some(one));
                again();
            });
        }
        form.y += 66.0;
        form.column = 0.0;
        form.say("A small strip in this color marks the messages of this account where several accounts are shown together. It can be turned off on the Appearance page.", till - form.x);
        form.y += 8.0;
        form.small("Aliases");
        form.say(&if own.service.is_empty() {
            "Other addresses that this account may write from. Gmail has to know them first, under \u{201c}Send mail as\u{201d} in its settings.".to_string()
        } else {
            format!("Other addresses that this account may write from. {} has to allow them first.", own.service())
        }, till - form.x);
        line(form, "", &mine.aliases, "Comma-separated email addresses", |own, typed| own.aliases = typed);
        form.y += 14.0;
        form.small("Order and Removal");
        let mut x = form.x;
        let all: Vec<String> = all().into_iter().map(|own| own.address).collect();
        let at = among(&all, &own.address);
        for (words, by) in [("Move Up", -1_isize), ("Move Down", 1)] {
            let other = at.checked_add_signed(by).filter(|other| *other < all.len());
            let all = all.clone();
            let button = Button::new(mtm, rect(x, form.y, 104.0, 34.0), None, words, "", Style::Framed, false, move || if let Some(other) = other {
                let mut order = all.clone();
                order.swap(at, other);
                set(|settings| settings.order = order);
                again();
            });
            button.is_off(other.is_none());
            form.add(&button);
            x += 114.0;
        }
        let (id, address) = (own.id, own.address.clone());
        form.add(&Button::new(mtm, rect(x, form.y, 150.0, 34.0), None, "Remove Account", "", Style::Framed, false, move || {
            let gone = address.clone();
            let text = format!("Its mail is taken off this Mac, with its color, names and other settings here. At {} everything stays as it is, and you can add the account again.", crate::service(&address));
            crate::ask(&format!("Remove {address}?"), &text, &["Remove Account".into()], move |_| {
                with_mails(|mails| mails.tell(Event::Forget(id)));
                crate::planner::disconnect(&gone);
                crate::away::forget(&gone);
                faces::forget(&gone);
                let gone = gone.clone();
                crate::with_window(|w| if w.place().account == Some(id) { w.places.choose(crate::mails::START) });
                REMOVED.with_borrow_mut(|all| all.push(gone));
            });
        }));
        form.known("Move Up Move Down Remove Account", rect(form.x, form.y, x + 150.0 - form.x, 34.0));
        form.y = (form.y + 50.0).max(end);
        form.paint(rect(HALF, top, 1.0, form.y - top - 16.0), |pen, t, area| pen.fill(area, &t.line));
        form.x = LEFT;
    }

    fn shortcuts(&self, form: &mut Form) {
        press(form, WIDE - LEFT, 16.0, true, "Reset to Defaults", || {
            set(|settings| settings.keys.clear());
            again();
        });
        form.say("To customize a shortcut, click it in the list below and enter a replacement on your keyboard. Click somewhere else to keep the old one.", 560.0);
        let mut group = "";
        for (n, key) in KEYS.iter().enumerate() {
            if key.group != group {
                group = key.group;
                form.head(group);
            }
            let (asking, words) = (self.asking.get() == Some(n), keys::words(&key.keys()));
            form.row();
            form.before(key.name);
            let area = rect(LEFT - 10.0, form.y - 4.0, WIDE - 2.0 * LEFT + 20.0, 32.0);
            form.paint(area, move |pen, t, area| {
                let (font, color, words) = if asking { (&t.side, &t.accent, "Type the new keys\u{2026}") } else if words.is_empty() { (&t.side, &t.grey, "None") } else { (&t.side, &t.grey, &*words) };
                pen.text_right(font, color, words, area.origin.x + area.size.width - 10.0, area.origin.y, 32.0);
            });
            form.hit(area, 8.0, move || {
                with(|prefs| prefs.asking.set(Some(n)));
                DispatchQueue::main().exec_async(move || with(|prefs| prefs.record(n)));
            });
            form.y += STEP;
        }
    }

    /// Waits for the new keys of a command.
    fn record(self: &Rc<Self>, n: usize) {
        self.show(Tab::Shortcuts, true);
        self.page.listen(Rc::new(move |event: Option<Retained<NSEvent>>| {
            let typed = event.as_ref().map(|event| keys::pressed(event));
            if typed.as_ref().is_some_and(String::is_empty) {
                return;
            }
            with(|prefs| prefs.asking.set(None));
            again();
            // A click somewhere else keeps the old ones.
            let Some(typed) = typed else { return };
            let name = KEYS[n].name;
            set(|settings| {
                // Keys do one thing only, so whoever had them loses them.
                for key in KEYS.iter().filter(|key| key.name != name && (matches!(key.what, keys::What::Write(_)) == matches!(KEYS[n].what, keys::What::Write(_)))) {
                    let old = settings.keys.get(key.name).cloned().unwrap_or_else(|| key.usual().into());
                    if old.split(',').any(|one| one == typed) {
                        settings.keys.insert(key.name.into(), old.split(',').filter(|one| *one != typed).collect::<Vec<_>>().join(","));
                    }
                }
                if typed == KEYS[n].usual() { settings.keys.remove(name) } else { settings.keys.insert(name.into(), typed.clone()) };
            });
        }));
    }

    /// The page with the signatures, or the one with the templates.
    fn texts(&self, form: &mut Form, now: &Settings, templates: bool) {
        fn of(settings: &mut Settings, templates: bool) -> &mut Vec<Text> {
            if templates { &mut settings.templates } else { &mut settings.signatures }
        }
        let mtm = form.page.mtm();
        let (one, about) = if templates {
            ("Template", "Answers that you send often. In a new message, choose one under More, Templates. Changes are saved as you type.")
        } else {
            ("Signature", "A signature stands at the end of your messages. Each account can have its own, or several accounts share one. Changes are saved as you type.")
        };
        form.say(about, form.wide());
        form.part();
        let all = if templates { &now.templates } else { &now.signatures };
        let add = move || {
            set(|settings| of(settings, templates).push(Text { title: format!("New {one}"), ..Text::default() }));
            with(|prefs| prefs.text.set(usize::MAX));
            again();
        };
        if all.is_empty() {
            press(form, WIDE - LEFT, form.y - 3.0, true, &format!("New {one}"), add);
            return nothing(form, if templates { "No templates yet." } else { "No signatures yet." });
        }
        form.y += 4.0;
        let top = form.y;
        let open = self.text.get().min(all.len().saturating_sub(1));
        for (n, text) in all.iter().enumerate() {
            let area = rect(LEFT - 8.0, form.y, HALF - LEFT, 54.0);
            let title = if text.title.is_empty() { format!("Untitled {one}") } else { text.title.clone() };
            let preview = compose::plain(&text.html).split_whitespace().collect::<Vec<_>>().join(" ");
            form.known(&title, rect(LEFT + 8.0, form.y + 8.0, 180.0, 18.0));
            form.hit(area, 8.0, move || {
                with(|prefs| prefs.text.set(n));
                again();
            });
            form.paint(area, move |pen, t, area| {
                if n == open {
                    pen.round(area, 8.0, &t.selected);
                }
                pen.text(&t.label, &t.text, &title, area.origin.x + 16.0, area.origin.y + 8.0, 18.0, area.size.width - 32.0);
                pen.text(&t.time, &t.grey, &preview, area.origin.x + 16.0, area.origin.y + 28.0, 18.0, area.size.width - 32.0);
            });
            form.y += 56.0;
        }
        press(form, LEFT, form.y + 10.0, false, &format!("New {one}"), add);
        let end = form.y + 60.0;
        // The search builds this page too, out of sight.
        let seen = std::ptr::eq(form.page, &*self.page);
        if seen {
            self.editor.replace(None);
            self.preview.replace(None);
        }
        let Some(text) = all.get(open) else {
            form.y = end;
            return;
        };
        (form.x, form.y) = (BESIDE, top);
        let till = WIDE - LEFT;
        let put_in = move |change: &dyn Fn(&mut Text)| set_text(|settings| if let Some(text) = of(settings, templates).get_mut(open) { change(text) });
        // Two fields under each other begin in one line.
        form.column = if templates { 62.0 } else { 0.0 };
        form.field("Name:", &text.title, "", till, move |typed| put_in(&|text| text.title.clone_from(&typed)));
        if templates {
            form.field("Subject:", &text.subject, "", till, move |typed| put_in(&|text| text.subject.clone_from(&typed)));
        }
        form.column = 0.0;
        let bar = form.y + 2.0;
        if text.raw && !templates {
            self.by_hand(form, text, (bar, till), seen, put_in);
        } else {
        let area = rect(form.x, bar, till - form.x, 300.0);
        form.paint(area, |pen, t, area| {
            pen.border(area, 8.0, &t.line);
            pen.fill(rect(area.origin.x + 10.0, area.origin.y + 42.0, area.size.width - 20.0, 1.0), &t.line);
        });
        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), rect(form.x + 12.0, bar + 50.0, till - form.x - 24.0, 240.0));
        scroll.setHasVerticalScroller(true);
        scroll.setScrollerStyle(NSScrollerStyle::Overlay);
        scroll.setDrawsBackground(false);
        let editor = Editor::new(mtm, rect(0.0, 0.0, till - form.x - 24.0, 240.0));
        editor.setMinSize(NSSize::new(0.0, 240.0));
        editor.setAccessibilityLabel(Some(&NSString::from_str(one)));
        scroll.setDocumentView(Some(&editor));
        form.add(&scroll);
        editor.write(&rich::from_html(&text.html), &held);
        let weak = objc2::rc::Weak::from_retained(&editor);
        editor.ivars().changed.replace(Some(Box::new(move || if let Some(editor) = weak.load() {
            let html = if editor.is_empty() { String::new() } else { rich::to_html(&editor.read()) };
            put_in(&|text| text.html.clone_from(&html));
        })));
        editor.ivars().given.replace(Some(Box::new(|given| match given {
            Given::Picture(bytes) => insert_picture("picture.png", &bytes),
            Given::Files(paths) => paths.iter().for_each(|path| insert_file(path)),
            Given::Text(lines) => with(|prefs| if let Some(editor) = &*prefs.editor.borrow() { editor.paste_in(&lines, &held) }),
        })));
        // The bar over the text.
        let with_editor = |act: fn(&Editor)| move || with(|prefs| if let Some(editor) = &*prefs.editor.borrow() { act(editor) });
        let mut x = form.x + 22.0;
        let icons: [(Pick, &str, fn(&Editor)); 9] = [
            (|i| &i.bold, "Bold", |e| e.format(Format::Bold, &held)),
            (|i| &i.italic, "Italic", |e| e.format(Format::Italic, &held)),
            (|i| &i.underline, "Underline", |e| e.format(Format::Under, &held)),
            (|i| &i.strike, "Strikethrough", |e| e.format(Format::Strike, &held)),
            (|i| &i.clear, "Clear formatting", |e| e.format(Format::Clear, &held)),
            (|i| &i.square, "Text color", |e| {
                e.window().inspect(|window| _ = window.makeFirstResponder(Some(e)));
                NSColorPanel::sharedColorPanel(e.mtm()).orderFront(None);
            }),
            (|i| &i.link, "Link", |e| {
                let (look, _) = e.here();
                crate::prompt("Where should the link lead?", if look.link.is_empty() { "https://" } else { &look.link }, "Save", |to| with(|prefs| if let Some(editor) = &*prefs.editor.borrow() {
                    editor.link(&compose::address_of(&to));
                }));
            }),
            (|i| &i.inline, "Picture", |_| choose_picture()),
            (|i| &i.bullets, "Bulleted list", |e| e.format(Format::Bullets, &held)),
        ];
        for (icon, hint, act) in icons {
            form.add(&Button::icon(mtm, (x, bar + 21.0), icon, 17.0, hint, with_editor(act)));
            x += 31.0;
        }
        let font = form.menu(rect(x - 10.0, bar + 8.0, 100.0, 26.0), "Font", &FONTS.map(String::from), 0, |n| with(|prefs| if let Some(editor) = &*prefs.editor.borrow() {
            editor.dress(&|look| look.family = if n == 0 { String::new() } else { FONTS[n].into() });
        }));
        font.setFrameSize(NSSize::new(118.0, 26.0));
        form.menu(rect(right(&font) + 4.0, bar + 8.0, 60.0, 26.0), "Size", &SIZES.map(|size| size.to_string()), 2, |n| with(|prefs| if let Some(editor) = &*prefs.editor.borrow() {
            editor.dress(&|look| look.size = Some(SIZES[n]).filter(|size| *size != 14));
        }));
        if seen {
            self.editor.replace(Some(editor));
        }
        }
        form.y = bar + 314.0;
        if templates {
            form.add(&Button::new(mtm, rect(form.x, form.y, 170.0, 34.0), None, "Insert First Name", "", Style::Framed, false, || with(|prefs| if let Some(editor) = &*prefs.editor.borrow() {
                editor.insert(&rich::from_html(FIRST_NAME), &held);
            })));
            form.known("Insert First Name", rect(form.x, form.y, 170.0, 34.0));
            form.y += 46.0;
            form.say(&format!("{FIRST_NAME} becomes the first name of the person that the message goes to."), till - form.x);
        } else {
            let (raw, html) = (text.raw, text.html.clone());
            press(form, form.x, form.y + 8.0, false, if raw { "Edit without HTML" } else { "Edit as HTML" }, move || {
                let turn = move || {
                    set(|settings| if let Some(text) = settings.signatures.get_mut(open) { text.raw = !raw });
                    again();
                };
                let small = html.to_ascii_lowercase();
                if raw && ["<table", "<style", "<div style", "background"].iter().any(|part| small.contains(part)) {
                    let text = "The visual editor has text, links, pictures and lists. Tables and other layout are lost once you change something there.";
                    return crate::ask("Edit this signature without HTML?", text, &["Edit without HTML".into()], move |_| turn());
                }
                turn();
            });
            form.y += 56.0;
            form.small("Put this signature under mail from");
            for own in crate::prefs::all() {
                let on = now.accounts.get(&own.address).is_some_and(|mine| mine.signature == open + 1);
                form.check(&own.name, on, move |on| {
                    set_own(&own.address, |own| own.signature = if on { open + 1 } else { 0 });
                });
            }
            form.y += 10.0;
        }
        let title = text.title.clone();
        form.add(&Button::new(mtm, rect(form.x, form.y, 170.0, 34.0), Some((|i| &i.trash, 16.0)), &format!("Delete {one}"), "", Style::Framed, false, move || {
            crate::ask(&format!("Delete \u{201c}{title}\u{201d}?"), "This cannot be taken back.", &["Delete".into()], move |_| {
                set(|settings| {
                    let texts = of(settings, templates);
                    if open < texts.len() {
                        texts.remove(open);
                    }
                    if !templates {
                        // The accounts count them, so the ones behind it move up.
                        for own in settings.accounts.values_mut().filter(|own| own.signature > open) {
                            own.signature = if own.signature == open + 1 { 0 } else { own.signature - 1 };
                        }
                    }
                });
                again();
            });
        }));
        form.known(&format!("Delete {one}"), rect(form.x, form.y, 170.0, 34.0));
        form.paint(rect(HALF, top, 1.0, (form.y + 34.0).max(end - 20.0) - top), |pen, t, area| pen.fill(area, &t.line));
        form.y = (form.y + 50.0).max(end);
        form.x = LEFT;
    }

    /// A signature as HTML, with what becomes of it under it.
    fn by_hand(&self, form: &mut Form, text: &Text, (top, till): (f64, f64), seen: bool, put_in: impl Fn(&dyn Fn(&mut Text)) + 'static) {
        let (mtm, x, wide) = (form.page.mtm(), form.x, till - form.x);
        let scroll = |y: f64, high: f64, inside: &NSView| {
            let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), rect(x + 10.0, y + 8.0, wide - 20.0, high - 16.0));
            scroll.setHasVerticalScroller(true);
            scroll.setScrollerStyle(NSScrollerStyle::Overlay);
            scroll.setDrawsBackground(false);
            scroll.setDocumentView(Some(inside));
            scroll
        };
        for (y, high) in [(top, 140.0), (top + 170.0, 144.0)] {
            form.paint(rect(x, y, wide, high), |pen, t, area| {
                pen.round(area, 8.0, &t.white);
                pen.border(area, 8.0, &t.line);
            });
        }
        let preview = Preview::new(mtm, rect(0.0, 0.0, wide - 20.0, 128.0));
        preview.show(&text.html);
        let code = Code::new(mtm, rect(0.0, 0.0, wide - 20.0, 124.0), &text.html, move |html| {
            with(|prefs| if let Some(preview) = &*prefs.preview.borrow() { preview.show(&html) });
            put_in(&|text| text.html.clone_from(&html));
        });
        code.setMinSize(NSSize::new(0.0, 124.0));
        form.add(&scroll(top, 140.0, &code));
        form.y = top + 146.0;
        form.known("Preview", rect(x, form.y, 60.0, 18.0));
        form.small("Preview");
        form.add(&scroll(top + 170.0, 144.0, &preview));
        if seen {
            self.preview.replace(Some(preview));
        }
    }

    fn blocked(&self, form: &mut Form, now: &Settings) {
        form.say("Senders you have blocked appear here. To unblock somebody, remove them from the list.", 760.0);
        form.part();
        let find = self.find.borrow().to_lowercase();
        let mut all: Vec<&(String, u32)> = now.blocked.iter().filter(|(who, _)| who.to_lowercase().contains(&find)).collect();
        all.sort_by_key(|(_, since)| std::cmp::Reverse(*since));
        let (count, ticked) = (now.blocked.len(), self.ticked.borrow().clone());
        if count == 0 {
            return nothing(form, "You have not blocked anyone.");
        }
        let shown: Vec<String> = all.iter().map(|(who, _)| who.clone()).collect();
        let every = !shown.is_empty() && shown.iter().all(|who| ticked.contains(who));
        // A ring to tick, and words after it. A click on either does it.
        let ring = |form: &Form, wide: f64, on: bool, who: Vec<String>, words: String| {
            form.paint(rect(LEFT, form.y, wide, 24.0), move |pen, t, area| {
                let ring = rect(area.origin.x, area.origin.y + 3.0, 18.0, 18.0);
                if on {
                    pen.disc(ring, &t.accent);
                    pen.icon(&t.icons.check, ring.origin.x + 3.0, ring.origin.y + 3.0, 12.0, &t.on_accent);
                } else {
                    pen.border(ring, 9.0, &t.grey);
                }
                pen.text(&t.plain_small, &t.text, &words, area.origin.x + 30.0, area.origin.y, 24.0, area.size.width - 30.0);
            });
            form.hit(rect(LEFT - 10.0, form.y - 4.0, wide + 20.0, 32.0), 8.0, move || {
                with(|prefs| {
                    let mut ticked = prefs.ticked.borrow_mut();
                    who.iter().for_each(|who| if on { _ = ticked.remove(who) } else { _ = ticked.insert(who.clone()) });
                });
                again();
            });
        };
        form.row();
        ring(form, 140.0, every, shown, if ticked.is_empty() { format!("{count} blocked") } else { format!("{} selected", ticked.len()) });
        if !ticked.is_empty() {
            press(form, LEFT + 170.0, form.y - 3.0, false, "Unblock", move || {
                deed::unblock(&ticked.iter().cloned().collect::<Vec<_>>());
                with(|prefs| prefs.ticked.borrow_mut().clear());
                again();
            });
        }
        form.x = WIDE - LEFT - 200.0;
        form.field("", &self.find.borrow(), "Find a contact", WIDE - LEFT, |typed| {
            with(|prefs| *prefs.find.borrow_mut() = typed);
            // The page is built again around the field, which gets the keyboard back.
            DispatchQueue::main().exec_async(|| with(|prefs| {
                prefs.show(Tab::Blocked, true);
                prefs.page.subviews().to_vec().iter().filter_map(|view| view.downcast_ref::<NSTextField>()).for_each(|field| {
                    prefs.window.makeFirstResponder(Some(field));
                    field.currentEditor().inspect(|editor| editor.setSelectedRange(objc2_foundation::NSRange::new(editor.string().length(), 0)));
                });
            }));
        });
        form.x = LEFT;
        if all.is_empty() {
            nothing(form, "Nobody fits these letters.");
        }
        for (who, _) in all {
            form.row();
            form.known(who, rect(LEFT + 30.0, form.y, themed(|t| t.plain_small.width(who)), 24.0));
            let words = who.strip_prefix('@').map_or_else(|| who.clone(), |domain| format!("Everybody at {domain}"));
            ring(form, WIDE - 2.0 * LEFT, self.ticked.borrow().contains(who), vec![who.clone()], words);
            form.y += STEP;
        }
    }
}

/// Begins a rule on its page.
pub fn new_rule(rule: Rule) {
    set_text(|settings| settings.rules.push(rule));
    open(Tab::Rules, None);
    with(|prefs| prefs.text.set(usize::MAX));
    again();
}

/// For trials: presses the button or the switch with these words on the page.
pub fn press_on_page(words: &str) {
    let views = OPEN.with_borrow(|prefs| prefs.as_ref().map(|prefs| prefs.page.subviews().to_vec())).unwrap_or_default();
    for view in views.iter().filter(|view| view.accessibilityLabel().is_some_and(|label| label.to_string() == words)) {
        if let Some(switch) = view.downcast_ref::<NSSwitch>() {
            // SAFETY: a click by hand comes with nobody too.
            unsafe { switch.performClick(None) };
        } else {
            view.accessibilityPerformPress();
        }
    }
}

/// Changes the rule that is open. Another condition or another deed turns it off until the person says that it is right.
fn change_rule(n: usize, change: impl FnOnce(&mut Rule)) {
    let mut stopped = false;
    settings::change(|settings| if let Some(rule) = settings.rules.get_mut(n) {
        let before = rule.does();
        change(rule);
        if rule.does() != before {
            stopped = std::mem::take(&mut rule.on);
        }
    });
    if stopped {
        deed::tell_own_rules();
        with(|prefs| {
            if let Some((switch, _)) = &*prefs.rule.borrow() {
                switch.setState(NSControlStateValueOff);
            }
            // The list at the left says it too.
            prefs.page.setNeedsDisplay(true);
        });
    }
    count_fits(n);
}

/// Asks how many mails fit the rule that is open, and says it under its switch.
fn count_fits(n: usize) {
    let Some(rule) = settings::with(|settings| settings.rules.get(n).cloned()) else { return };
    let (lacks, on) = (rule.lacks(), rule.on);
    let words = move |all: usize| match (lacks, on, all) {
        (Some(lacks), ..) => lacks.to_string(),
        (_, true, 0) => "Every new mail that fits is handled as it comes in.".into(),
        (_, true, _) => format!("Every new mail that fits is handled as it comes in. {} already.", fitting(all)),
        (_, false, 0) => "No mail on this Mac fits. Check the words, or turn the rule on for mail to come.".into(),
        (_, false, _) => format!("{}. Look at what it finds, then turn the rule on.", fitting(all)),
    };
    let text = rule.text();
    with_mails(|mails| mails.fits(&rule, move |fit| DispatchQueue::main().exec_async(move || with(|prefs| {
        // The person may have written on, or opened another one.
        if prefs.tab.get() == Tab::Rules && settings::with(|settings| settings.rules.get(n).is_some_and(|rule| rule.text() == text)) {
            if let Some((_, label)) = &*prefs.rule.borrow() {
                label.setStringValue(&NSString::from_str(&words(fit.len())));
            }
            prefs.fit.replace(fit);
        }
    }))));
}

fn fitting(count: usize) -> String {
    if count == 1 { "1 message on this Mac fits".into() } else { format!("{count} messages on this Mac fit") }
}

impl Prefs {
    /// The rules at the left, and the one that is open beside them, as signatures and templates are.
    fn rules(&self, form: &mut Form, now: &Settings) {
        let mtm = form.page.mtm();
        form.say("A rule does with new mail what you would do by hand, on every account or on one. You see which mail it finds before you turn it on, and nothing happens without a rule that you made.", form.wide());
        form.part();
        let add = || {
            set_text(|settings| settings.rules.push(Rule::default()));
            with(|prefs| prefs.text.set(usize::MAX));
            again();
        };
        if now.rules.is_empty() {
            press(form, WIDE - LEFT, form.y - 3.0, true, "New Rule", add);
            return nothing(form, "No rules yet.");
        }
        form.y += 4.0;
        let top = form.y;
        let open = self.text.get().min(now.rules.len() - 1);
        for (n, rule) in now.rules.iter().enumerate() {
            let area = rect(LEFT - 8.0, form.y, HALF - LEFT, 54.0);
            form.known(&rule.name(), rect(LEFT + 8.0, form.y + 8.0, 180.0, 18.0));
            form.hit(area, 8.0, move || {
                with(|prefs| prefs.text.set(n));
                again();
            });
            // As it is now, because the fields beside it change it.
            form.paint(area, move |pen, t, area| {
                let Some((title, on, since)) = settings::with(|settings| settings.rules.get(n).map(|rule| (rule.name(), rule.on, rule.since))) else { return };
                let state = if on { format!("On since {}", when::in_mail(since, when::now())) } else { "Off".into() };
                if n == open {
                    pen.round(area, 8.0, &t.selected);
                }
                pen.text(&t.label, &t.text, &title, area.origin.x + 16.0, area.origin.y + 8.0, 18.0, area.size.width - 32.0);
                pen.text(&t.time, if on { &t.accent } else { &t.grey }, &state, area.origin.x + 16.0, area.origin.y + 28.0, 18.0, area.size.width - 32.0);
            });
            form.y += 56.0;
        }
        press(form, LEFT, form.y + 10.0, false, "New Rule", add);
        let end = form.y + 60.0;
        // The search builds this page too, out of sight.
        let seen = std::ptr::eq(form.page, &*self.page);
        let rule = &now.rules[open];
        (form.x, form.y) = (BESIDE, top);
        let till = WIDE - LEFT;
        form.column = 110.0;
        form.before("Use this rule");
        let switch = form.switch("Use this rule", rule.on, move |on| {
            let lacks = settings::with(|settings| settings.rules.get(open).and_then(Rule::lacks));
            settings::change(|settings| if let Some(rule) = settings.rules.get_mut(open) {
                (rule.on, rule.since) = (on && lacks.is_none(), when::now());
            });
            deed::tell_own_rules();
            again();
        });
        form.y += 30.0;
        let label = NSTextField::wrappingLabelWithString(&NSString::from_str(" "), mtm);
        // AppKit writes two points inside its field.
        label.setFrame(rect(form.x - 2.0, form.y, till - form.x + 2.0, 36.0));
        label.setTextColor(Some(&NSColor::secondaryLabelColor()));
        label.setFont(Some(&NSFont::systemFontOfSize(12.0)));
        form.add(&label);
        form.y += 44.0;
        form.field("Name:", &rule.title, "What it is for", till, move |typed| {
            change_rule(open, |rule| rule.title = typed);
            with(|prefs| prefs.page.setNeedsDisplay(true));
        });
        form.y += 6.0;
        form.small("When a new message has");
        form.field("From:", &rule.from, "Names, addresses or @domains, with commas between", till, move |typed| change_rule(open, |rule| rule.from = typed));
        form.field("To:", &rule.to, "One of your addresses, for example", till, move |typed| change_rule(open, |rule| rule.to = typed));
        form.field("Subject:", &rule.subject, "Words in the subject", till, move |typed| change_rule(open, |rule| rule.subject = typed));
        form.field("Text:", &rule.words, "Words anywhere in the message", till, move |typed| change_rule(open, |rule| rule.words = typed));
        let own = all();
        let addresses: Vec<String> = std::iter::once(String::new()).chain(own.iter().map(|own| own.address.clone())).collect();
        let shown: Vec<String> = std::iter::once("All accounts".into()).chain(own.iter().map(|own| own.name.clone())).collect();
        form.choice("Account:", &shown, among(&addresses, &rule.account), move |n| {
            change_rule(open, |rule| rule.account.clone_from(&addresses[n]));
            // Another account has other labels.
            again();
        });
        form.y += 6.0;
        form.small("Then");
        form.check("Mark it as read", rule.read, move |on| change_rule(open, |rule| rule.read = on));
        form.check("Flag it", rule.flag, move |on| change_rule(open, |rule| rule.flag = on));
        let mut labels = vec![];
        with_mails(|mails| labels = own.iter().filter(|own| rule.account.is_empty() || own.address == rule.account).flat_map(|own| mails.labels(own.id)).map(|label| label.2).collect());
        labels.push(rule.label.clone());
        labels.sort_by_key(|label| label.to_lowercase());
        labels.dedup();
        labels.retain(|label| !label.is_empty());
        labels.insert(0, String::new());
        let shown: Vec<String> = labels.iter().map(|label| if label.is_empty() { "None".into() } else { label.clone() }).collect();
        form.choice("Label:", &shown, among(&labels, &rule.label), move |n| change_rule(open, |rule| rule.label.clone_from(&labels[n])));
        const PLACES: [&str; 3] = ["", "archive", "trash"];
        form.choice("Where it goes:", &names(&["Leave it in the Inbox", "Archive it", "Move it to Trash"]), among(&PLACES, &rule.place.as_str()), move |n| change_rule(open, |rule| rule.place = PLACES[n].into()));
        form.y += 10.0;
        press(form, form.x, form.y, false, "Show These Mails", move || {
            let rule = settings::with(|settings| settings.rules.get(open).cloned()).unwrap_or_default();
            if !rule.text().is_empty() {
                // What it moved to Trash is only found there.
                crate::seek(&if rule.on && rule.place == "trash" { format!("{} in:trash", rule.text()) } else { rule.text() });
            }
        });
        press(form, till, form.y, true, "Do It with These Now", move || {
            let Some(rule) = settings::with(|settings| settings.rules.get(open).cloned()) else { return };
            let fit = OPEN.with_borrow(|prefs| prefs.as_ref().map(|prefs| prefs.fit.borrow().clone())).unwrap_or_default();
            if let Some(lacks) = rule.lacks() {
                return crate::say("This rule is not finished", lacks, None);
            }
            match fit.len() {
                0 => crate::say("No mail fits", "Nothing on this Mac fits this rule yet. New mail that does is handled once the rule is on.", None),
                n => crate::ask(&format!("Do this with {} now?", if n == 1 { "1 message".into() } else { format!("{n} messages") }), "You can take it back right after.", &["Do It".into()], move |_| deed::rule_now(&rule, fit.clone())),
            }
        });
        form.y += 50.0;
        press(form, form.x, form.y, false, "Delete Rule", move || {
            let title = settings::with(|settings| settings.rules.get(open).map(Rule::name)).unwrap_or_default();
            crate::ask(&format!("Delete \u{201c}{title}\u{201d}?"), "Mail that it has handled stays as it is.", &["Delete".into()], move |_| {
                settings::change(|settings| if open < settings.rules.len() { _ = settings.rules.remove(open) });
                deed::tell_own_rules();
                again();
            });
        });
        form.paint(rect(HALF, top, 1.0, (form.y + 34.0).max(end - 20.0) - top), |pen, t, area| pen.fill(area, &t.line));
        form.y = (form.y + 50.0).max(end);
        (form.x, form.column) = (LEFT, 0.0);
        if seen {
            self.rule.replace(Some((switch, label)));
            count_fits(open);
        }
    }
}

thread_local! {
    /// Addresses whose settings go as soon as the engine has let go of their mail.
    static REMOVED: RefCell<Vec<String>> = const { RefCell::new(vec![]) };
}

/// These accounts are left. The settings of one that was removed go now, and not before: the engine may have said no.
pub fn left(accounts: &[Account]) {
    let gone: HashSet<String> = REMOVED.take().into_iter().filter(|address| !accounts.iter().any(|own| own.address == *address)).collect();
    if !gone.is_empty() {
        settings::change(|settings| {
            settings.accounts.retain(|address, _| !gone.contains(address));
            settings.order.retain(|address| !gone.contains(address));
            settings.hidden_labels.retain(|(address, _)| !gone.contains(address));
        });
    }
}

/// Pictures have come that a signature may show.
pub fn pictured() {
    with(|prefs| if let Some(preview) = &*prefs.preview.borrow() { preview.renew() });
}

/// The photo of an account came.
pub fn faced() {
    with(|prefs| prefs.page.setNeedsDisplay(true));
}

pub fn seen_pictures() -> Vec<String> {
    let mut all = vec![];
    with(|prefs| all = prefs.preview.borrow().as_ref().map(|preview| preview.pictures()).unwrap_or_default());
    all
}

/// Stands in a template for the first name of the person that it goes to.
pub const FIRST_NAME: &str = "{First Name}";

/// The picture that a signature holds in its own address.
fn held(name: &str) -> Option<Retained<NSImage>> {
    NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(&page::inside(name)?))
}

fn insert_picture(name: &str, bytes: &[u8]) {
    let kind = compose::kind_of(name);
    if !kind.starts_with("image/") || bytes.len() > 2 << 20 {
        return crate::ask("This picture cannot be used", "Take a PNG, JPEG or GIF picture of up to 2 MB. It goes along with every message.", &[], |_| {});
    }
    let line = rich::Line { pieces: vec![rich::Piece::Picture(compose::packed(kind, bytes), None)], ..rich::Line::default() };
    with(|prefs| if let Some(editor) = &*prefs.editor.borrow() { editor.insert(&[line], &held) });
}

fn insert_file(path: &std::path::Path) {
    if let Ok(bytes) = std::fs::read(path) {
        insert_picture(&path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(), &bytes);
    }
}

fn choose_picture() {
    with(|prefs| {
        let panel = NSOpenPanel::openPanel(prefs.window.mtm());
        let chosen = panel.clone();
        let done = block2::RcBlock::new(move |button| if button == NSModalResponseOK && let Some(path) = chosen.URL().and_then(|url| url.path()) {
            insert_file(path.to_string().as_ref());
        });
        panel.beginSheetModalForWindow_completionHandler(&prefs.window, &done);
    });
}

/// Whether new versions come by themselves, and what is known about the next one.
fn updates(form: &mut Form, now: &Settings) {
    use crate::update::{self, State};
    let own = update::own_version();
    form.head("Updates");
    if let Some(why) = update::obstacle() {
        form.row();
        return form.say(&format!("Mailwoot {own}. {why}"), WIDE - 2.0 * LEFT);
    }
    form.check("Install updates automatically", now.auto_update, |on| {
        set(|settings| settings.auto_update = on);
        if on {
            update::check();
        }
    });
    let state = update::state();
    let words = match &state {
        State::Idle => format!("Mailwoot {own}"),
        State::Asking => "Looking for a new version\u{2026}".into(),
        State::Newest => format!("Mailwoot {own} is the newest version"),
        State::Loading(version) if update::is_built_here() => format!("Building Mailwoot {version} in the background\u{2026}"),
        State::Loading(version) => format!("Getting Mailwoot {version}\u{2026}"),
        State::Ready(version) => format!("Mailwoot {version} is ready and starts with the next launch"),
        State::Failed(why) => (*why).into(),
    };
    form.row();
    form.before(&words);
    match &state {
        State::Ready(_) => _ = press(form, WIDE - LEFT, form.y - 3.0, true, update::RESTART, update::restart),
        State::Asking | State::Loading(_) => {}
        _ => _ = press(form, WIDE - LEFT, form.y - 3.0, true, "Check Now", update::check),
    }
    form.y += STEP;
    let news = if matches!(state, State::Ready(_)) { update::news() } else { vec![] };
    if !news.is_empty() {
        form.row();
        news.iter().for_each(|one| form.say(one, WIDE - 2.0 * LEFT));
    }
    if state == State::Failed(engine::update::NOT_BUILT) && let Some(log) = update::log_of_build() {
        form.row();
        form.before("What went wrong is in the log");
        press(form, WIDE - LEFT, form.y - 3.0, true, "Show Log", move || _ = std::process::Command::new("/usr/bin/open").arg("-t").arg(&log).spawn());
        form.y += STEP;
    }
}

/// The model that writes drafts of answers: whether it is here, and how to get it or be rid of it.
fn drafts(form: &mut Form) {
    use crate::drafts::{self, State};
    if !drafts::can() {
        return;
    }
    form.head("Drafts of Answers");
    form.row();
    let state = drafts::state();
    let (words, button, act): (String, _, fn()) = match state {
        State::Missing => ("Qwen, for better drafts".into(), "Download", drafts::get),
        State::Coming(_) => (format!("Getting Qwen, {}", drafts::size()), "Stop", drafts::stop),
        State::Here => (format!("Qwen is on this Mac and takes {}", drafts::size()), "Delete", drafts::remove),
        State::Failed(_) => ("Qwen is not here yet".into(), "Try Again", drafts::get),
    };
    let ends = form.before(&words);
    let button = press(form, WIDE - LEFT, form.y - 3.0, true, button, act);
    if let State::Coming(part) = state {
        let bar = NSProgressIndicator::new(form.page.mtm());
        bar.setStyle(NSProgressIndicatorStyle::Bar);
        bar.setIndeterminate(false);
        bar.setDoubleValue(part as f64);
        bar.setFrame(rect(ends + 12.0, form.y + 4.0, (button.frame().origin.x - ends - 28.0).max(40.0), 16.0));
        form.add(&bar);
        COMING.set(Some(bar));
    }
    form.y += STEP;
    let about = format!("While Claude and ChatGPT are off, the star in an answer asks a model on this Mac, which writes one from the message and from the notes that you have typed. Apple Intelligence does that where it is on and knows the language of the mail. Qwen, an open model, knows more languages and keeps closer to your notes. You download it once, {}, and it writes all drafts from then on. No mail leaves this Mac, and you send each answer yourself.", drafts::size());
    form.say(if let State::Failed(why) = state { why } else { &about }, WIDE - 2.0 * LEFT);
}

/// So many of a hundred parts of the model are here.
pub fn model_comes(part: u64) {
    COMING.with_borrow(|bar| if let Some(bar) = bar { bar.setDoubleValue(part as f64) });
}

/// Something about the next version, or about the model for drafts, is known now.
pub fn updated() {
    with(|prefs| if prefs.tab.get() == Tab::General { again() });
}

/// Whether an agent may work with the mail, and what the person gives it so that it finds the way.
fn agents(form: &mut Form, now: &Settings) {
    form.part();
    form.check("Let agents on this Mac work with your mail", now.agents, |on| {
        set(|settings| settings.agents = on);
        crate::agents::settle();
        again();
    });
    form.row();
    form.say(
        "An agent such as Claude can then read and search your mail and what was said in your recorded calls, archive, label, flag and snooze mail, and write drafts. It cannot send, delete or unsubscribe. \
         What it reads goes to the company that runs the agent.",
        WIDE - 2.0 * LEFT,
    );
    if now.agents {
        form.check("Let ChatGPT answer in the panel too", now.chatgpt, |on| {
            set(|settings| settings.chatgpt = on);
            again();
        });
        if now.chatgpt {
            form.row();
            form.say("ChatGPT works through Codex on this Mac, with your own account and with the same limits as Claude. What it reads goes to OpenAI.", WIDE - 2.0 * LEFT);
        }
        accounts(form, now);
        tells(form, now);
        form.head("What Claude Does by Itself");
        let midnight = when::midnight(when::now(), 0);
        let clock = move |minutes: u16| when::at(midnight + u32::from(minutes) * 60);
        form.check("Claude sorts Needs You every morning", now.sorts_needs, |on| {
            set(|settings| settings.sorts_needs = on);
            again();
        });
        if now.sorts_needs {
            const HOURS: std::ops::Range<u8> = 5..13;
            let names: Vec<String> = HOURS.map(|hour| clock(u16::from(hour) * 60)).collect();
            form.choice("Not before", &names, usize::from(now.sorts_at.saturating_sub(HOURS.start)), |n| set(|settings| settings.sorts_at = HOURS.start + n as u8));
            form.check("It also drafts answers to the easy ones, up to 8 a day", now.writes_replies, |on| set(|settings| settings.writes_replies = on));
            form.check("It also drafts nudges for what you wait for, up to 5 a day", now.writes_nudges, |on| set(|settings| settings.writes_nudges = on));
            form.row();
            form.say("It also notes what you promised in mail that you sent. New conversations in Needs You and your sent mail of the last days go to Anthropic then without you asking each time. Drafts wait for you to read, fix and send, and leave a gap in [brackets] where only you know the answer. It counts towards your Claude account.", WIDE - 2.0 * LEFT);
        }
        form.check("Claude prepares your meetings", now.prepares_meetings, |on| {
            set(|settings| settings.prepares_meetings = on);
            if !on {
                agent::brief::forget(&crate::brief::dir());
            }
            crate::brief::renew();
            again();
        });
        if now.prepares_meetings {
            form.row();
            form.say("Before a meeting Claude gets its title, time and guests, and reads your mail with them. That goes to Anthropic without you asking each time, and counts towards your Claude account. Turning it off forgets what was found out.", WIDE - 2.0 * LEFT);
        }
        form.head("What They Know");
        form.check("Let agents see when you are free", now.sees_calendar, |on| {
            set(|settings| settings.sees_calendar = on);
            again();
            // The calendars that are connected here need no word of macOS.
            if on && crate::planner::book().calendars.is_empty() {
                crate::diary::ask(|yes| if !yes {
                    set(|settings| settings.sees_calendar = false);
                    again();
                    crate::ask("Mailwoot may not see your calendars", "To allow it, open System Settings, choose Privacy & Security, then Calendars, and give Mailwoot full access.", &["Open System Settings".into()], |_| {
                        if let Some(page) = NSURL::URLWithString(&NSString::from_str("x-apple.systempreferences:com.apple.preference.security?Privacy_Calendars")) {
                            NSWorkspace::sharedWorkspace().openURL(&page);
                        }
                    });
                });
            }
        });
        if now.sees_calendar {
            form.row();
            let from = if crate::planner::book().calendars.is_empty() { "the calendars in the Calendar app" } else { "your Google calendar" };
            form.say(&format!("They get the free times from {from}, and no titles, places or people."), WIDE - 2.0 * LEFT);
        }
        form.row();
        let known = crate::style::is_known();
        form.before(if known { "There are notes about how you write" } else { "There are no notes about how you write yet" });
        press(form, WIDE - LEFT, form.y - 3.0, true, if known { "Show Notes" } else { "Learn from Sent Mail" }, move || if known { crate::style::open() } else { crate::claude::learn() });
        form.y += STEP;
        form.row();
        form.before("Show Claude the way to this app");
        press(form, WIDE - LEFT, form.y - 3.0, true, "Copy Setup", || {
            crate::paper::keep(&crate::agents::setup());
            crate::toast::show("Copied. Paste it into the settings file of Claude.", None, 5.0);
        });
        form.y += STEP;
    }
}

thread_local! {
    /// Who is signed in to the program of each helper, as it said a moment ago. `None` inside is a program that is not on this Mac.
    static SIGNED_IN: RefCell<[Option<(Instant, Option<SignIn>)>; 2]> = const { RefCell::new([None, None]) };
    /// The helpers whose programs are being asked.
    static ASKS: Cell<[bool; 2]> = const { Cell::new([false; 2]) };
}

/// Asks the program of a helper who is signed in, unless that is known since a moment ago. The tour, whose pictures are kept, asks nobody. The page says so once it has answered.
fn ask_who(helper: Helper) {
    const FRESH: Duration = Duration::from_secs(60);
    let (n, mut asks) = (helper as usize, ASKS.get());
    if asks[n] || crate::option("--tour").is_some() || SIGNED_IN.with_borrow(|all| all[n].as_ref().is_some_and(|(at, _)| at.elapsed() < FRESH)) {
        return;
    }
    asks[n] = true;
    ASKS.set(asks);
    std::thread::spawn(move || {
        let who = helper.find().map(|program| helper.sign_in(&program));
        DispatchQueue::main().exec_async(move || {
            let mut asks = ASKS.get();
            asks[n] = false;
            ASKS.set(asks);
            let is_new = SIGNED_IN.with_borrow_mut(|all| all[n].replace((Instant::now(), who.clone())).is_none_or(|(_, before)| before != who));
            with(|prefs| if is_new && prefs.tab.get() == Tab::Agents { again() });
        });
    });
}

/// Whose account a helper works with, and on which plan, in one line.
fn whose(program: &str, who: Option<&Option<SignIn>>) -> String {
    match who {
        None => format!("Asking {program}\u{2026}"),
        Some(None) => format!("{program} is not on this Mac"),
        Some(Some(SignIn::SignedOut)) => "Not signed in".into(),
        Some(Some(SignIn::Unknown)) => format!("{program} does not say who is signed in"),
        Some(Some(SignIn::Connected { method, email, plan, organisation })) => {
            let plan = if plan.is_empty() { String::new() } else { format!("{plan} plan") };
            let parts: Vec<&str> = [if email.is_empty() { method.as_str() } else { email }, organisation, &plan].into_iter().filter(|part| !part.is_empty()).collect();
            parts.join(" \u{b7} ")
        }
    }
}

/// The accounts that the helpers work with. They belong to their programs, so all that can be done here is to say how to use another one.
fn accounts(form: &mut Form, now: &Settings) {
    form.head(if now.chatgpt { "Accounts" } else { "Account" });
    for helper in Helper::ALL.into_iter().filter(|helper| *helper == Helper::Claude || now.chatgpt) {
        ask_who(helper);
        let who = SIGNED_IN.with_borrow(|all| all[helper as usize].as_ref().map(|(_, who)| who.clone()));
        form.row();
        form.before(helper.name());
        press(form, WIDE - LEFT, form.y - 3.0, true, "Copy Command", move || crate::start::copy(helper));
        form.y += 26.0;
        form.say(&whose(helper.program().0, who.as_ref()), WIDE - 2.0 * LEFT - 160.0);
    }
    form.row();
    let programs = if now.chatgpt { "These are the accounts of Claude Code and Codex on this Mac." } else { "This is the account of Claude Code on this Mac." };
    form.say(&format!("{programs} To use another one, copy the command, run it in Terminal and sign in."), WIDE - 2.0 * LEFT);
}

/// The calendars at Google, and the day of the person.
fn calendar(form: &mut Form, now: &Settings) {
    form.head("Google Calendar");
    let locked = crate::planner::book().locked.clone();
    for address in crate::planner::accounts() {
        form.row();
        form.before(&address);
        if !crate::planner::is_connected(&address) || locked.contains(&address) {
            let words = if locked.contains(&address) { "Connect Again" } else { "Connect Google Calendar" };
            press(form, WIDE - LEFT, form.y - 3.0, true, words, move || crate::planner::connect(&address));
        } else {
            press(form, WIDE - LEFT, form.y - 3.0, true, "Disconnect", move || {
                let own = address.clone();
                crate::ask(&format!("Disconnect the calendar of {address}?"), "It goes from this Mac. At Google everything stays as it is.", &["Disconnect".into()], move |_| crate::planner::disconnect(&own));
            });
        }
        form.y += STEP;
    }
    form.head("Your Day");
    let halves: Vec<u16> = (0..48).map(|n| n * 30).collect();
    let names: Vec<String> = halves.iter().map(|minutes| when::at(when::by_clock(when::now(), (*minutes).into()))).collect();
    form.choice("Your day starts at", &names, among(&halves, &now.day_starts), |n| set(|settings| settings.day_starts = n as u16 * 30));
    form.choice("Your day ends at", &names, among(&halves, &now.day_ends), |n| set(|settings| settings.day_ends = n as u16 * 30));
    form.check("Hold the times that you offer in a mail until one is taken", now.holds_times, |on| {
        set(|settings| settings.holds_times = on);
        if on {
            crate::holds::begin();
        }
        again();
    });
    if now.holds_times {
        let book = crate::planner::book();
        for account in book.accounts() {
            let Some(primary) = book.primary(&account) else { continue };
            let calendar = primary.id.clone();
            let on = book.hold_calendar(&account).is_some();
            form.check(&format!("Allow holds on the primary calendar of {account}"), on, move |on| {
                crate::planner::ask(agenda::work::Ask::AllowHolds { account: account.clone(), calendar: calendar.clone(), on });
            });
        }
    }
    form.head("Meetings");
    let (minutes, names): (Vec<u16>, Vec<String>) = crate::planner::REMINDERS.iter().map(|(minutes, name)| (*minutes, name.to_string())).unzip();
    form.choice("Remind me of meetings", &names, among(&minutes, &now.event_reminder), |n| set(|settings| settings.event_reminder = crate::planner::REMINDERS.get(n).map_or(0, |one| one.0)));
    form.check("Show a small card when a meeting begins", now.meeting_card, |on| set(|settings| settings.meeting_card = on));
}

thread_local! {
    /// Beside the field for the city: the one that was found.
    static CITY: RefCell<Option<Retained<NSTextField>>> = const { RefCell::new(None) };
}

/// Says which city was found for what the person has typed.
pub fn found(words: &str) {
    CITY.with_borrow(|label| if let Some(label) = label { label.setStringValue(&NSString::from_str(words)) });
}

/// The brief: the weather in it, and the look back when the day is over.
fn brief(form: &mut Form, now: &Settings) {
    form.part();
    form.check("Show the weather of your city", now.weather, |on| {
        set(|settings| settings.weather = on);
        crate::weather::renew();
        again();
    });
    if now.weather {
        let clock = agenda::weather::city_of(&crate::planner::zone()).unwrap_or_default();
        form.row();
        let field = form.field("City", &now.city, &clock, LEFT + 230.0, |typed| {
            settings::change(|settings| settings.city = typed.trim().into());
            crate::weather::typed();
        });
        let label = NSTextField::labelWithString(&NSString::from_str(&if now.city_found.0 == crate::weather::city() { now.city_found.1.whole() } else { String::new() }), form.page.mtm());
        label.setFont(Some(&NSFont::systemFontOfSize(13.0)));
        label.setTextColor(Some(&objc2_app_kit::NSColor::secondaryLabelColor()));
        label.setFrame(rect(right(&field) + 14.0, field.frame().origin.y + 4.0, 260.0, 18.0));
        form.add(&label);
        CITY.set(Some(label));
        form.row();
        form.say("Without one it is the city that the clock of this Mac is set to. The weather comes from Open-Meteo.com, which gets the city and a place rounded to about a kilometre, and nothing about you or your mail.", WIDE - 2.0 * LEFT);
    }
    form.check("Say how your day went when it is over", now.wraps_up, |on| set(|settings| settings.wraps_up = on));
}

/// The small window for an email from any app.
fn tells(form: &mut Form, now: &Settings) {
    use crate::hotkey::{self, TELL};
    form.head("Tell Mailwoot from Any App");
    let names: Vec<String> = TELL.iter().map(|one| keys::words(one.0)).chain(["Off".into()]).collect();
    form.choice("Keys", &names, TELL.iter().position(|one| one.0 == now.tell_key).unwrap_or(TELL.len()), |n| {
        set(|settings| settings.tell_key = TELL.get(n).map(|one| one.0).unwrap_or_default().into());
        hotkey::settle();
        again();
    });
    if hotkey::is_tell_taken() {
        form.row();
        form.say("macOS does not give these keys to Mailwoot, perhaps because another app has them. Choose others here, or use Tell Somebody in the menu bar.", WIDE - 2.0 * LEFT);
    }
    if crate::recorder::can_read() {
        form.check("Listen as soon as the window opens", now.tell_listens, |on| set(|settings| settings.tell_listens = on));
    }
    form.row();
    form.say(
        "Say or type \u{201c}tell Laura I\u{2019}m running 10 late\u{201d}, and the email is written. Nothing leaves before you press Send. Your voice is turned into words on this Mac and not kept. The words, your name and the notes about how you write go to the company that runs the agent, and none of your contacts do. \
         While you are in a call it opens without listening.",
        WIDE - 2.0 * LEFT,
    );
}

/// How a call begins to be recorded, and what stays of it.
fn calls(form: &mut Form, now: &Settings) {
    use agent::calls::watch::Starts;
    form.part();
    let names: Vec<String> = Starts::ALL.iter().map(|one| one.2.to_string()).collect();
    let chosen = Starts::ALL.iter().position(|one| one.0 == Starts::read(&now.records_calls)).unwrap_or(0);
    form.choice("When you join a call", &names, chosen, |n| {
        set(|settings| settings.records_calls = Starts::ALL[n].1.into());
        crate::calls::renew();
    });
    form.check(&format!("Start or stop recording from any app with {}", keys::words(crate::tray::RECORD)), now.record_key, |on| {
        set(|settings| settings.record_key = on);
        crate::hotkey::settle();
        again();
    });
    if crate::hotkey::is_taken() {
        form.row();
        form.say("macOS does not give these keys to Mailwoot, perhaps because another app has them. You can still start a recording from the menu bar.", WIDE - 2.0 * LEFT);
    }
    form.check("Read who is speaking from Google Meet and Teams", now.reads_meet, |on| {
        set(|settings| settings.reads_meet = on);
        again();
    });
    if now.reads_meet && !crate::meet::is_allowed() {
        form.row();
        form.before("macOS has to allow that");
        press(form, WIDE - LEFT, form.y - 3.0, true, "Allow\u{2026}", crate::meet::ask);
        form.y += STEP;
        form.say("Turn Mailwoot on under Privacy & Security, Accessibility. While a call is recorded it reads the names and who speaks from the page of the call, or from its window in the Teams app, and nothing from other pages and windows.", WIDE - 2.0 * LEFT);
    }
    if matches!(crate::sound::leave(), crate::sound::Leave::Open | crate::sound::Leave::Refused) {
        form.row();
        form.before("macOS has to let Mailwoot hear the others");
        press(form, WIDE - LEFT, form.y - 3.0, true, "Allow\u{2026}", crate::recorder::allow);
        form.y += STEP;
        form.say("Without that a recording has only your side. macOS lists it under Privacy & Security, Screen & System Audio Recording, in the lower list with the name System Audio Recording Only.", WIDE - 2.0 * LEFT);
    }
    form.check("Keep the sound for 30 days", now.keeps_sound, |on| set(|settings| settings.keeps_sound = on));
    form.row();
    form.say("Calls are recorded and turned into words on this Mac. The first one fetches the speech model, about 630 MB. When a call is over, the assistant that you use here writes the summary, if it may read your mail. It gets the transcript, title and guests. Your notes and the sound stay on this Mac.", WIDE - 2.0 * LEFT);
}

fn general(form: &mut Form, now: &Settings) {
    updates(form, now);
    if let Some(is_ours) = crate::is_default() {
        form.head("Default App");
        form.row();
        form.before(if is_ours { "Mailwoot opens the email links on web pages" } else { "Another app opens the email links on web pages" });
        if !is_ours {
            press(form, WIDE - LEFT, form.y - 3.0, true, "Use Mailwoot", crate::make_default);
        }
        form.y += STEP;
    }
    form.head("General");
    form.check("Open Mailwoot at login", login::state() == login::State::On, |on| {
        let done = login::set(on);
        set(|settings| settings.opens_at_login = on && done);
        if !done {
            again();
            crate::ask("macOS has to allow this", "To let Mailwoot open at login, open System Settings, choose General, then Login Items, and turn on Mailwoot.", &["Open System Settings".into()], |_| login::open_system_settings());
        }
    });
    form.check("Show Mailwoot in the menu bar", now.menu_bar_icon, |on| {
        set(|settings| settings.menu_bar_icon = on);
        again();
    });
    if now.menu_bar_icon {
        use agent::menu::Beside;
        let names: Vec<String> = Beside::ALL.iter().map(|one| one.2.to_string()).collect();
        let chosen = Beside::ALL.iter().position(|one| one.0 == Beside::read(&now.menu_bar_beside)).unwrap_or(0);
        form.choice("Beside the icon:", &names, chosen, |n| set(|settings| settings.menu_bar_beside = Beside::ALL[n].1.into()));
    }
    form.check("Mark messages that Gmail thinks are important", now.show_important, |on| set(|settings| settings.show_important = on));
    form.check("Show labels", now.show_labels, |on| set(|settings| settings.show_labels = on));
    const AFTER: [&str; 3] = ["next", "previous", "return"];
    form.choice("After archiving or deleting:", &names(&["Open the next one", "Open the previous one", "Return to the list"]), among(&AFTER, &&*now.action_after_remove), |n| set(|settings| settings.action_after_remove = AFTER[n].into()));
    let mut from = vec![String::new()];
    from.extend(all().into_iter().map(|own| own.address));
    let shown: Vec<_> = from.iter().map(|address| if address.is_empty() { "The account that fits best".into() } else { address.clone() }).collect();
    form.choice("Send new messages from:", &shown, among(&from, &now.default_account), move |n| set(|settings| settings.default_account.clone_from(&from[n])));
    form.check("Play a sound when a message is sent", now.send_sound, |on| set(|settings| settings.send_sound = on));
    const UNDO: [i64; 5] = [5, 15, 30, 60, 0];
    form.choice("Time to undo sending:", &names(&["5 seconds", "15 seconds", "30 seconds", "60 seconds", "Off"]), among(&UNDO, &now.undo_send_delay), |n| set(|settings| settings.undo_send_delay = UNDO[n]));
    form.head("Reading and Responding");
    const READ: [i64; 4] = [0, 500, 2000, -1];
    form.choice("Mark as read:", &names(&["At once", "After half a second", "After 2 seconds", "Only by hand"]), among(&READ, &now.mark_as_read_delay), |n| set(|settings| settings.mark_as_read_delay = READ[n]));
    form.check("Load images automatically", now.autoload_images, |on| set(|settings| settings.autoload_images = on));
    form.check("Include the original message in replies", now.include_original, |on| {
        set(|settings| settings.include_original = on);
        again();
    });
    const COPIES: [&str; 3] = ["none", "cc", "cc+bcc"];
    form.choice("Fields of a new message:", &names(&["To", "To and Cc", "To, Cc and Bcc"]), among(&COPIES, &&*now.show_cc_and_bcc), |n| set(|settings| settings.show_cc_and_bcc = COPIES[n].into()));
    if now.include_original {
        form.check("Show the original message while writing a reply", now.show_original, |on| set(|settings| settings.show_original = on));
    }
    form.check("Make the original message editable in replies and forwards", now.edit_original, |on| set(|settings| settings.edit_original = on));
    form.check("Group messages by conversation", now.conversations, |on| set(|settings| settings.conversations = on));
    form.check("Show the newest message of a conversation first", now.newest_first, |on| set(|settings| settings.newest_first = on));
    form.check("Use the text replacements of macOS while typing", now.autocorrect, |on| {
        set(|settings| settings.autocorrect = on);
        crate::composer::help();
    });
    form.check("Check spelling while typing", now.checks_spelling, |on| {
        set(|settings| settings.checks_spelling = on);
        crate::composer::help();
    });
    drafts(form);
    form.head("Attachments");
    form.check("Show attachments in Finder after saving them", now.open_folder_after_download, |on| set(|settings| settings.open_folder_after_download = on));
    form.check("Attach dropped pictures instead of placing them in the text", now.drop_as_attachment, |on| set(|settings| settings.drop_as_attachment = on));
    let folder = std::path::Path::new(&now.download_folder).file_name().map(|name| name.to_string_lossy().into_owned());
    let mut folders = names(&["Downloads", "Choose Folder\u{2026}"]);
    if let Some(folder) = &folder {
        folders.insert(1, folder.clone());
    }
    let (at, last) = (usize::from(folder.is_some()), folders.len() - 1);
    form.choice("Save attachments to:", &folders, at, move |n| {
        if n == last {
            choose_folder();
        } else if n == 0 {
            set(|settings| settings.download_folder.clear());
            again();
        }
    });
    form.head("Mail on This Mac");
    let mut room = 0;
    with_mails(|mails| room = place::room(mails.dir()));
    form.say(&format!("Mailwoot uses {} on this Mac and tidies up by itself once a day. The text of mail older than 90 days stays at your mail service until you open it.", engine::compose::size(room)), form.wide());
    form.y += 6.0;
    for (words, button, all) in [("Get a fresh copy of all mail", "Get All Mail Again", false), ("Start as on the first day", "Remove Accounts and Settings", true)] {
        form.row();
        form.before(words);
        press(form, WIDE - LEFT, form.y - 3.0, true, button, move || crate::clean(all));
        form.y += STEP;
    }
    form.head("Privacy");
    form.row();
    form.before("Your mail goes only between this Mac and your mail service");
    press(form, WIDE - LEFT, form.y - 3.0, true, "Privacy Policy", || if let Some(page) = NSURL::URLWithString(&NSString::from_str("https://mailwoot.com/privacy/")) {
        NSWorkspace::sharedWorkspace().openURL(&page);
    });
    form.y += STEP;
}

fn choose_folder() {
    with(|prefs| {
        let panel = NSOpenPanel::openPanel(prefs.window.mtm());
        panel.setCanChooseFiles(false);
        panel.setCanChooseDirectories(true);
        panel.setCanCreateDirectories(true);
        let chosen = panel.clone();
        let done = block2::RcBlock::new(move |button| {
            if button == NSModalResponseOK && let Some(path) = chosen.URL().and_then(|url| url.path()) {
                set(|settings| settings.download_folder = path.to_string());
            }
            // Without a choice the menu goes back to what it was.
            again();
        });
        panel.beginSheetModalForWindow_completionHandler(&prefs.window, &done);
    });
}

/// Cards of which one is chosen, each with a drawing on it.
fn cards(form: &mut Form, wide: f64, high: f64, all: &[(&'static str, &'static str)], now: &str, draw: fn(&Pen, &crate::draw::Theme, f64, f64, &str, bool), then: fn(&mut Settings, &str)) {
    for (n, (value, name)) in all.iter().copied().enumerate() {
        let (area, mine) = (rect(LEFT + n as f64 * (wide + 20.0), form.y, wide, high), value == now);
        form.known(name, rect(area.origin.x + 20.0, area.origin.y + high - 36.0, wide - 40.0, 20.0));
        form.hit(area, 8.0, move || {
            set(|settings| then(settings, value));
            again();
        });
        form.paint(area, move |pen, t, area| {
            pen.border(area, 8.0, if mine { &t.accent } else { &t.line });
            draw(pen, t, area.origin.x, area.origin.y, value, mine);
            let used = t.plain_small.width(name);
            pen.text(&t.plain_small, if mine { &t.accent } else { &t.grey }, name, area.origin.x + (wide - used) / 2.0, area.origin.y + high - 34.0, 20.0, wide);
        });
    }
    form.y += high + 24.0;
}

fn appearance(form: &mut Form, now: &Settings) {
    form.head("Style");
    let look = if settings::is_sky() { "sky" } else if settings::is_paper() { "paper" } else { "classic" };
    cards(form, 176.0, 146.0, &[("sky", "Sky"), ("classic", "Classic"), ("paper", "Paper")], look, |pen, t, x, y, value, mine| {
        // The same window three times: sheets on the light of a sky, rows with lines and one in colour, or a card in the list beside a sheet.
        let (color, window) = (if mine { &t.accent } else { &t.grey }, rect(x + 28.0, y + 20.0, 120.0, 78.0));
        if value == "sky" {
            pen.round(window, 8.0, &rgb(if t.dark { 0x2a3348 } else { 0xd6e2f3 }));
            for (left, wide) in [(6.0, 40.0), (52.0, 62.0)] {
                let sheet = rect(window.origin.x + left, y + 32.0, wide, 60.0);
                pen.shadowed(1.0, 4.0, &t.shade, || pen.round(sheet, 6.0, &t.white));
                for n in 0..4 {
                    pen.round(rect(sheet.origin.x + 6.0, sheet.origin.y + 9.0 + 12.0 * f64::from(n), wide - 12.0 - if n == 3 { 14.0 } else { 0.0 }, 4.0), 2.0, if n == 0 { color } else { &t.pill });
                }
            }
            pen.disc(rect(window.origin.x + 98.0, y + 23.0, 6.0, 6.0), &t.white);
            pen.disc(rect(window.origin.x + 107.0, y + 23.0, 6.0, 6.0), &rgb(0xf6b545));
            return pen.border(window, 8.0, color);
        }
        let paper = value == "paper";
        if paper {
            pen.round(window, 8.0, &t.field);
            pen.round(rect(x + 82.0, y + 26.0, 60.0, 66.0), 5.0, &t.white);
            pen.border(rect(x + 82.0, y + 26.0, 60.0, 66.0), 5.0, color);
        }
        for n in 0..4 {
            let row = rect(x + 34.0, y + 26.0 + 17.0 * f64::from(n), 42.0, 14.0);
            if n == 1 {
                pen.round(row, 4.0, if paper { &t.white } else { color });
                if paper {
                    pen.border(row, 4.0, color);
                }
            } else if !paper && n == 2 {
                pen.fill(rect(row.origin.x, row.origin.y + 15.0, 42.0, 1.0), &t.line);
            }
            pen.round(rect(row.origin.x + 5.0, row.origin.y + 5.0, 26.0, 4.0), 2.0, if n == 1 && !paper { &t.white } else { &t.pill });
        }
        if !paper {
            pen.fill(rect(x + 80.0, window.origin.y, 1.0, 78.0), &t.line);
        }
        for (n, (wide, high)) in [(34.0, 7.0), (44.0, 4.0), (40.0, 4.0), (44.0, 4.0), (24.0, 4.0)].into_iter().enumerate() {
            pen.round(rect(x + 90.0, y + 34.0 + 10.0 * n as f64, wide, high), high / 2.0, if n == 0 { color } else { &t.pill });
        }
        pen.border(window, 8.0, color);
    }, |settings, value| settings.look = value.into());
    form.say("Sky lets everything float on the light of the hour, as in your brief. Classic goes from edge to edge, with lines between. Paper lays the open message on a sheet, beside a quieter list.", form.wide());
    form.head("Reading Pane");
    cards(form, 176.0, 146.0, &panes::ALL.map(|one| (one.1, one.2)), panes::ALL.iter().find(|one| one.0 == panes::kind()).map_or("", |one| one.1), |pen, t, x, y, value, mine| {
        // A small window: the sidebar, rows of the list, and the mail as a darker sheet.
        let (color, window) = (if mine { &t.accent } else { &t.grey }, rect(x + 28.0, y + 20.0, 120.0, 78.0));
        let sheet = match value { "right" => rect(x + 86.0, y + 26.0, 56.0, 66.0), "bottom" => rect(x + 56.0, y + 60.0, 86.0, 32.0), _ => rect(0.0, 0.0, 0.0, 0.0) };
        let (wide, rows) = match value { "right" => (24.0, 6), "bottom" => (86.0, 3), _ => (86.0, 6) };
        pen.fill(rect(window.origin.x + 22.0, window.origin.y, 1.0, 78.0), &t.line);
        for n in 0..4 {
            pen.round(rect(window.origin.x + 6.0, window.origin.y + 8.0 + 11.0 * f64::from(n), 11.0, 4.0), 2.0, &t.pill);
        }
        for n in 0..rows {
            pen.round(rect(x + 56.0, y + 28.0 + 11.0 * f64::from(n), wide, 5.0), 2.5, &t.pill);
        }
        pen.round(sheet, 4.0, color);
        pen.border(window, 8.0, color);
    }, |settings, value| settings.reading_pane = value.into());
    form.say("Off gives the list the whole window. A message opens over it, and Escape leads back to the list.", form.wide());
    form.head("General");
    let sizes: Vec<u8> = (80..=140).step_by(5).collect();
    let shown: Vec<String> = sizes.iter().map(|size| if *size == 100 { "100% (Default)".into() } else { format!("{size}%") }).collect();
    form.choice("Interface size:", &shown, among(&sizes, &now.zoom), move |n| set(|settings| settings.zoom = sizes[n]));
    form.check("Show icons in the sidebar", now.sidebar_icons, |on| set(|settings| settings.sidebar_icons = on));
    form.check("Show attachments in the message list", now.attachment_cards, |on| set(|settings| settings.attachment_cards = on));
    if !panes::is_wide() {
        form.choice("Preview lines:", &names(&["None", "1 line", "2 lines", "3 lines", "4 lines"]), usize::from(now.lines()), |n| set(|settings| *(if settings.look == "paper" { &mut settings.paper_lines } else { &mut settings.preview_lines }) = n as u8));
    }
    form.head("Date and Time");
    const ORDER: [&str; 3] = ["dmy", "mdy", "ymd"];
    form.choice("Date format:", &names(&["DD/MM/YY", "MM/DD/YY", "YY/MM/DD"]), among(&ORDER, &&*now.date_format), |n| set(|settings| settings.date_format = ORDER[n].into()));
    form.check("Use 24-hour clock", now.hours_24, |on| set(|settings| settings.hours_24 = on));
    form.head("Account Colors");
    form.check("Show account colors in the message list", now.account_colors, |on| set(|settings| settings.account_colors = on));
    form.head("Layout");
    cards(form, 220.0, 146.0, &[("yes", "Profile Pictures"), ("no", "No Profile Pictures")], if now.profile_pictures { "yes" } else { "no" }, |pen, t, x, y, value, mine| {
        let (color, left) = (if mine { &t.accent } else { &t.pill }, if value == "yes" { 76.0 } else { 28.0 });
        if value == "yes" {
            pen.disc(rect(x + 28.0, y + 38.0, 36.0, 36.0), color);
        }
        pen.fill(rect(x + left, y + 38.0, 110.0, 14.0), color);
        pen.fill(rect(x + left, y + 60.0, 220.0 - left - 28.0, 14.0), color);
    }, |settings, value| settings.profile_pictures = value == "yes");
    if now.profile_pictures {
        form.check("Use photos from Contacts", now.contact_photos, |on| {
            set(|settings| settings.contact_photos = on);
            if on {
                faces::ask(|yes| if yes { crate::settle() } else {
                    set(|settings| settings.contact_photos = false);
                    again();
                    crate::ask("Mailwoot may not see your contacts", "To allow it, open System Settings, choose Privacy & Security, then Contacts, and turn on Mailwoot.", &["Open System Settings".into()], |_| {
                        if let Some(page) = NSURL::URLWithString(&NSString::from_str("x-apple.systempreferences:com.apple.preference.security?Privacy_Contacts")) {
                            NSWorkspace::sharedWorkspace().openURL(&page);
                        }
                    });
                });
            }
        });
        form.say("Companies show the logo from their own website. Photos of people come from Contacts, and stay on this Mac.", form.wide());
    }
    form.head("Theme");
    cards(form, 176.0, 112.0, &[("light", "Light Mode"), ("dark", "Dark Mode"), ("auto", "Use System Settings")], &now.theme, |pen, t, x, y, value, _| {
        let colors = match value { "light" => [0xe0e3e6, 0xffffff, 0x0e90ff], "dark" => [0x7a7d80, 0x101010, 0x0e90ff], _ => [0xffffff, 0x101010, 0x0e90ff] };
        for (n, color) in colors.into_iter().enumerate() {
            let disc = rect(x + 42.0 + 28.0 * n as f64, y + 28.0, 36.0, 36.0);
            pen.disc(disc, &rgb(color));
            pen.border(disc, 18.0, &t.line);
        }
    }, |settings, value| settings.theme = value.into());
    form.check("Adapt messages to the dark theme", now.adaptive_color, |on| set(|settings| settings.adaptive_color = on));
    form.say("Messages take on dark colors, so that white pages do not glare. Without it every message stands on white paper.", form.wide());
    form.head("App Icon");
    let names = crate::emblem::ALL.map(|one| one.1.to_string());
    let now = crate::emblem::ALL.iter().position(|one| one.0 == now.icon).unwrap_or(0);
    form.choice("Icon in the Dock", &names, now, |n| set(|settings| settings.icon = crate::emblem::ALL[n].0.into()));
}

fn actions(form: &mut Form, now: &Settings) {
    let shown: Vec<String> = DEEDS.iter().map(|deed| deed.1.to_string()).collect();
    let at = |value: &str| DEEDS.iter().position(|deed| deed.0 == value).unwrap_or(0);
    form.head("Quick Actions");
    form.check("Show quick actions under the pointer in the message list", now.quick_actions, |on| set(|settings| settings.quick_actions = on));
    let quick = now.quick.clone();
    form.paint(rect(LEFT + 14.0, form.y, 472.0, 132.0), move |pen, t, area| {
        let (x, y) = (area.origin.x, area.origin.y);
        pen.border(area, 8.0, &t.line);
        pen.disc(rect(x + 18.0, y + 20.0, 48.0, 48.0), &t.pill);
        for (line, wide, high) in [(20.0, 120.0, 22.0), (48.0, 200.0, 20.0), (74.0, 330.0, 36.0)] {
            pen.fill(rect(x + 86.0, y + line, wide, high), &t.pill);
        }
        for (n, deed) in quick.iter().rev().filter_map(|name| Deed::named(name)).enumerate() {
            let disc = rect(x + 421.0 - 39.0 * n as f64, y + 14.0, 30.0, 30.0);
            pen.disc(disc, &t.white);
            pen.icon(deed.icon(0)(&t.icons), disc.origin.x + 6.0, disc.origin.y + 6.0, 18.0, &t.grey);
        }
    });
    form.y += 156.0;
    for n in 0..4 {
        form.choice(&format!("Action {}:", n + 1), &shown, at(&now.quick[n]), move |chosen| {
            set(|settings| settings.quick[n] = DEEDS[chosen].0.into());
            again();
        });
    }
    form.head("Swipe Actions");
    form.check("Enable swipe actions", now.swipe_actions, |on| set(|settings| settings.swipe_actions = on));
    let each: [(&str, &str, fn(&mut Settings) -> &mut String); 4] = [
        ("Left short swipe:", &now.left_short_action, |s| &mut s.left_short_action), ("Left long swipe:", &now.left_long_action, |s| &mut s.left_long_action),
        ("Right short swipe:", &now.right_short_action, |s| &mut s.right_short_action), ("Right long swipe:", &now.right_long_action, |s| &mut s.right_long_action),
    ];
    // A swipe ends at once, so what has to ask first is left out.
    for (words, value, of) in each {
        form.choice(words, &shown[..7], at(value).min(6), move |chosen| set(|settings| *of(settings) = DEEDS[chosen].0.into()));
    }
}

/// The times for coming back later, or the ones for sending later.
fn times(form: &mut Form, title: &str, about: &str, (at, day): ([u16; 3], u8), of: fn(&mut Settings) -> (&mut [u16; 3], &mut u8)) {
    form.head(title);
    form.row();
    form.say(about, form.wide());
    let midnight = when::midnight(when::now(), 0);
    // The clock of these fields follows our own setting, not the one of the Mac.
    let clock = NSLocale::localeWithLocaleIdentifier(&NSString::from_str(if settings::with(|settings| settings.hours_24) { "en_GB" } else { "en_US" }));
    for (n, words) in ["Later today", "Tomorrow", "Next week"].into_iter().enumerate() {
        form.row();
        form.before(words);
        let date = NSDatePicker::initWithFrame(NSDatePicker::alloc(form.page.mtm()), rect(0.0, 0.0, 90.0, 26.0));
        date.setDatePickerStyle(NSDatePickerStyle::TextFieldAndStepper);
        date.setDatePickerElements(NSDatePickerElementFlags::HourMinute);
        date.setLocale(Some(&clock));
        date.setDateValue(&NSDate::dateWithTimeIntervalSince1970(f64::from(midnight + u32::from(at[n]) * 60)));
        date.setAccessibilityLabel(Some(&NSString::from_str(words)));
        date.sizeToFit();
        let size = date.frame().size;
        let x = WIDE - LEFT - size.width;
        put(&date, x, form.y + (24.0 - size.height) / 2.0);
        if n == 2 {
            let days = form.menu(rect(0.0, form.y - 1.0, 100.0, 26.0), "Day of next week", &when::DAYS.map(String::from), day.into(), move |chosen| set(|settings| *of(settings).1 = chosen as u8));
            put(&days, x - 10.0 - days.frame().size.width, form.y - 1.0);
        }
        form.listen_to(&date, move |from| if let Ok(date) = from.downcast::<NSDatePicker>() {
            let minutes = (date.dateValue().timeIntervalSince1970() as i64 - i64::from(midnight)).div_euclid(60).rem_euclid(1440) as u16;
            set(|settings| of(settings).0[n] = minutes);
        });
        form.add(&date);
        form.y += STEP;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_whose_account_it_is() {
        let who = |organisation: &str, email: &str, plan: &str| Some(SignIn::Connected { method: "claude.ai".into(), email: email.into(), plan: plan.into(), organisation: organisation.into() });
        assert_eq!(whose("Claude Code", Some(&who("Studio", "casey@example.invalid", "Team"))), "casey@example.invalid \u{b7} Studio \u{b7} Team plan");
        assert_eq!(whose("Claude Code", Some(&who("", "", ""))), "claude.ai");
        assert_eq!(whose("Codex", Some(&Some(SignIn::SignedOut))), "Not signed in");
        assert_eq!(whose("Codex", Some(&None)), "Codex is not on this Mac");
        assert_eq!(whose("Codex", None), "Asking Codex\u{2026}");
    }
}
