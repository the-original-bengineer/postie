//! Whose calendar shall stand beside the person's own: a card with a search and the people of their company. A tick lays a calendar over the week at once, another one takes it away.
//! What the card knows comes from `agenda::staff`. Here it is only drawn.
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use agenda::staff::{Crowd, Firm, Row, Why};
use agenda::work::Ask;
use engine::when;
use objc2::rc::Retained;
use objc2::runtime::{ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSControl, NSControlTextEditingDelegate, NSEvent, NSPopover, NSPopoverBehavior, NSScrollView, NSScrollerStyle, NSSearchField, NSSearchFieldDelegate, NSTextField, NSTextFieldDelegate, NSTextView, NSView,
    NSViewController,
};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSArray, NSNotification, NSObjectProtocol, NSPoint, NSRect, NSRectEdge, NSSize, NSString};

use crate::draw::{Pen, account, rect, themed};
use crate::forms::{Form, Page};
use crate::icons::{Icon, Icons};
use crate::marks::{self, About, Is};
use crate::touch::{Touch, fade};
use crate::{faces, planner, shelf, with_mails, with_window};

const WIDE: f64 = 360.0;
/// The field and the air around it.
const TOP: f64 = 54.0;
const ROW: f64 = 46.0;
const HEAD: f64 = 28.0;
const LEFT: f64 = 16.0;
const FACE: f64 = 30.0;
const TEXT: f64 = 58.0;
const TICK: f64 = 20.0;
/// So high the list is at least and at most. A longer one scrolls, and shows by a cut line that it does.
const LEAST: f64 = 3.0 * ROW;
const MOST: f64 = 8.4 * ROW;
const STEP: f64 = 16.0;

/// Where the person turns on what is missing, and where Google says how a company shares its directory.
const PEOPLE_API: &str = "https://console.cloud.google.com/apis/library/people.googleapis.com";
const SHARING: &str = "https://support.google.com/a/answer/6343701";

#[derive(Default)]
pub struct State {
    crowd: RefCell<Option<Crowd>>,
    /// What stands under each other, and how high each begins.
    rows: RefCell<Vec<(f64, Row)>>,
    typed: RefCell<String>,
    /// The line that Return ticks.
    now: Cell<Option<usize>>,
    /// Ticks that the calendar has not heard of yet.
    wants: RefCell<HashMap<String, bool>>,
    /// Google is asked for a directory right now.
    waits: Cell<bool>,
    touch: Touch,
    /// How high the list was made.
    room: Cell<f64>,
    root: OnceCell<Retained<NSView>>,
    foot: RefCell<Option<Retained<Page>>>,
    /// The one before, whose line may still be at work.
    old: RefCell<Option<Retained<Page>>>,
}

thread_local! {
    static OPEN: RefCell<Option<(Retained<NSPopover>, Retained<Mates>)>> = const { RefCell::new(None) };
    /// The one before. Its lines may still be at work when it goes.
    static GONE: RefCell<Option<(Retained<NSPopover>, Retained<Mates>)>> = const { RefCell::new(None) };
}

define_class!(
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "EmailMates"]
    #[ivars = State]
    pub struct Mates;

    impl Mates {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, dirty: NSRect) {
            if let Some(pen) = Pen::current() {
                self.paint(&pen, dirty);
            }
        }

        #[unsafe(method_id(accessibilityChildren))]
        fn children(&self) -> Option<Retained<NSArray>> {
            let rows = self.ivars().rows.borrow();
            Some(marks::all(self, rows.iter().enumerate().map(|(n, (y, row))| {
                let this = self.retain();
                let act: Rc<dyn Fn()> = Rc::new(move || this.press(n));
                let (words, is) = match row {
                    Row::Heading(words) => (words.clone(), Is::Text),
                    Row::One(one) => ([one.shown(), &self.under(&one.address, &one.role)].into_iter().filter(|word| !word.is_empty()).collect::<Vec<_>>().join(", "), Is::Pick(self.is_on(&one.address), act)),
                    Row::New(address) => (format!("Add {address}"), Is::Pick(self.is_on(address), act)),
                };
                About { words, area: rect(0.0, *y, WIDE, high(row)), is }
            }).collect()))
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
            self.ivars().touch.down(self, self.at(event));
        }

        #[unsafe(method(mouseDragged:))]
        fn dragged(&self, event: &NSEvent) {
            self.ivars().touch.drag(self, self.at(event));
        }

        #[unsafe(method(mouseUp:))]
        fn up(&self, event: &NSEvent) {
            if let Some(n) = self.ivars().touch.up(self, self.at(event)) {
                self.press(n);
            }
        }
    }

    // SAFETY: the protocol has no extra conditions.
    unsafe impl NSObjectProtocol for Mates {}

    // SAFETY: the methods have the signatures that AppKit calls.
    unsafe impl NSControlTextEditingDelegate for Mates {
        #[unsafe(method(controlTextDidChange:))]
        fn changed(&self, note: &NSNotification) {
            if let Some(field) = note.object().and_then(|field| field.downcast::<NSTextField>().ok()) {
                self.look(&field.stringValue().to_string());
            }
        }

        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn command(&self, field: &NSControl, _editor: &NSTextView, command: Sel) -> bool {
            self.done(field, command)
        }
    }

    // SAFETY: the protocol has no extra conditions.
    unsafe impl NSTextFieldDelegate for Mates {}
    // SAFETY: the protocol has no extra conditions.
    unsafe impl NSSearchFieldDelegate for Mates {}
);

fn high(row: &Row) -> f64 {
    if matches!(row, Row::Heading(_)) { HEAD } else { ROW }
}

fn crowd() -> Crowd {
    let (mut mail, mut own) = (Default::default(), vec![]);
    with_mails(|mails| {
        mail = mails.people();
        own.extend(mails.accounts.borrow().iter().map(|own| own.address.clone()));
    });
    Crowd::new(&planner::book(), &planner::staff(), mail, &own, when::now())
}

fn with_open(f: impl FnOnce(&NSPopover, &Mates)) {
    let open = OPEN.with_borrow(Clone::clone).filter(|(popover, _)| popover.isShown());
    if let Some((popover, mates)) = open {
        f(&popover, &mates);
    }
}

/// Trial only: types this into the search, and says how many lines there are.
pub fn told(typed: Option<&str>) -> usize {
    let mut lines = 0;
    with_open(|_, mates| {
        typed.inspect(|typed| mates.look(typed));
        lines = mates.ivars().rows.borrow().len();
    });
    lines
}

/// Something in the calendars is another one now.
pub fn renew() {
    with_open(|_, mates| {
        let wants = mates.ivars().wants.take();
        let still = wants.into_iter().filter(|(address, on)| mates.is_on(address) != *on).collect();
        mates.ivars().wants.replace(still);
        mates.setNeedsDisplay(true);
    });
}

/// The directory of a company came, or it is known now why it does not.
pub fn arrived() {
    with_open(|popover, mates| {
        mates.ivars().waits.set(false);
        mates.ivars().crowd.replace(Some(crowd()));
        let typed = mates.ivars().typed.borrow().clone();
        if typed.is_empty() { mates.fill() } else { mates.look(&typed) }
        mates.fit(Some(popover));
    });
}

/// Pictures of people came.
pub fn faced() {
    with_open(|_, mates| mates.setNeedsDisplay(true));
}

/// The window looks another way now.
pub fn dress() {
    with_open(|_, mates| mates.dress());
}

pub fn close() {
    if let Some((popover, mates)) = OPEN.take() {
        popover.close();
        drop(GONE.replace(Some((popover, mates))));
    }
}

/// Opens the card beside the line that asks for it.
pub fn open() {
    let (Some(mtm), Some((of, area))) = (MainThreadMarker::new(), shelf::place_to_add()) else { return };
    if planner::book().accounts().is_empty() {
        return;
    }
    close();
    let root = crate::root(mtm, WIDE, TOP + LEAST).into_super();
    // SAFETY: the usual way to make a view.
    let mates: Retained<Mates> = unsafe { msg_send![super(Mates::alloc(mtm).set_ivars(State::default())), initWithFrame: rect(0.0, 0.0, WIDE, LEAST)] };
    mates.setWantsLayer(true);
    Touch::watch(&mates, false);
    let field = NSSearchField::initWithFrame(NSSearchField::alloc(mtm), rect(14.0, 13.0, WIDE - 28.0, 30.0));
    field.setPlaceholderString(Some(&NSString::from_str("Search people, or type an email address")));
    field.setAccessibilityLabel(Some(&NSString::from_str("Whose calendar do you want to see?")));
    let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), rect(0.0, TOP, WIDE, LEAST));
    scroll.setHasVerticalScroller(true);
    scroll.setScrollerStyle(NSScrollerStyle::Overlay);
    scroll.setDrawsBackground(false);
    scroll.setDocumentView(Some(&mates));
    root.addSubview(&field);
    root.addSubview(&scroll);
    // SAFETY: the view is in the same card as the field.
    unsafe { field.setDelegate(Some(ProtocolObject::from_ref(&*mates))) };
    let state = mates.ivars();
    state.root.set(root.clone()).ok();
    state.crowd.replace(Some(crowd()));
    mates.fill();
    mates.fit(None);
    mates.dress();
    let keeper = NSViewController::new(mtm);
    keeper.setView(&root);
    let popover = NSPopover::new(mtm);
    popover.setBehavior(NSPopoverBehavior::Transient);
    popover.setContentSize(root.frame().size);
    popover.setContentViewController(Some(&keeper));
    popover.showRelativeToRect_ofView_preferredEdge(area, &of, NSRectEdge::MaxX);
    OPEN.set(Some((popover, mates.clone())));
    if let Some(window) = root.window() {
        window.makeKeyWindow();
        window.makeFirstResponder(Some(&field));
    }
    // What was missing the last time may be there by now, such as an API that the person has just turned on.
    let firms: Vec<Firm> = state.crowd.borrow().iter().flat_map(|crowd| crowd.open().cloned().collect::<Vec<_>>()).collect();
    for firm in firms.into_iter().filter(|firm| !matches!(firm.why, Why::Nothing | Why::Closed)) {
        planner::ask(Ask::Everyone { account: firm.account, waited: false });
    }
}

impl Mates {
    /// The ground reaches under the field and under the end of the list.
    fn dress(&self) {
        if let Some(layer) = self.ivars().root.get().and_then(|root| root.layer()) {
            themed(|t| layer.setBackgroundColor(Some(&t.white)));
        }
        self.setNeedsDisplay(true);
    }

    /// Whether this calendar stands beside the person's own, or will in a moment.
    fn is_on(&self, address: &str) -> bool {
        self.ivars().wants.borrow().get(address).copied().unwrap_or_else(|| planner::book().calendars.iter().any(|one| one.id.eq_ignore_ascii_case(address) && (one.is_guest || one.shown)))
    }

    /// What stands under a name.
    fn under(&self, address: &str, role: &str) -> String {
        let book = planner::book();
        let trouble = book.calendars.iter().find(|one| one.id.eq_ignore_ascii_case(address) && !one.trouble.is_empty()).filter(|_| self.is_on(address));
        match trouble {
            Some(_) => "Shares no calendar with you".into(),
            None if role.is_empty() => address.into(),
            None => format!("{role} \u{b7} {address}"),
        }
    }

    fn at(&self, event: &NSEvent) -> Option<usize> {
        let y = self.convertPoint_fromView(event.locationInWindow(), None).y;
        self.ivars().rows.borrow().iter().position(|(top, row)| !matches!(row, Row::Heading(_)) && (*top..*top + ROW).contains(&y))
    }

    fn look(&self, typed: &str) {
        let state = self.ivars();
        *state.typed.borrow_mut() = typed.trim().into();
        self.fill();
        // Whoever types wants the first one that fits, and whoever only looks has chosen nobody.
        let first = state.rows.borrow().iter().position(|(_, row)| !matches!(row, Row::Heading(_)));
        state.now.set(first.filter(|_| !typed.trim().is_empty()));
        self.scrollPoint(NSPoint::new(0.0, 0.0));
    }

    /// Puts the lines under each other.
    fn fill(&self) {
        let state = self.ivars();
        let found = state.crowd.borrow().as_ref().map(|crowd| crowd.rows(&state.typed.borrow(), when::now())).unwrap_or_default();
        let mut y = if matches!(found.first(), Some(Row::Heading(_))) { 0.0 } else { 2.0 };
        let mut rows = vec![];
        for row in found {
            let next = y + high(&row);
            rows.push((y, row));
            y = next;
        }
        state.now.set(None);
        state.rows.replace(rows);
        self.setFrameSize(NSSize::new(WIDE, (y + 8.0).max(state.room.get())));
        self.setNeedsDisplay(true);
    }

    /// Makes the card as high as what is in it.
    fn fit(&self, popover: Option<&NSPopover>) {
        let state = self.ivars();
        let Some(root) = state.root.get() else { return };
        let long = state.rows.borrow().last().map_or(0.0, |(y, row)| y + high(row) + 8.0);
        let room = long.clamp(LEAST, MOST).round();
        state.room.set(room);
        self.setFrameSize(NSSize::new(WIDE, long.max(room)));
        if let Some(scroll) = self.enclosingScrollView() {
            scroll.setFrame(rect(0.0, TOP, WIDE, room));
        }
        if let Some(old) = state.foot.take() {
            old.removeFromSuperview();
            drop(state.old.replace(Some(old)));
        }
        let mut all = TOP + room;
        if let Some(foot) = self.foot() {
            foot.setFrameOrigin(NSPoint::new(0.0, all));
            all += foot.frame().size.height;
            root.addSubview(&foot);
            state.foot.replace(Some(foot));
        }
        let size = NSSize::new(WIDE, all);
        match popover {
            Some(popover) => popover.setContentSize(size),
            None => root.setFrameSize(size),
        }
        self.setNeedsDisplay(true);
    }

    /// Under the list: how everybody at a company comes into it, as long as they are not.
    fn foot(&self) -> Option<Retained<Page>> {
        let state = self.ivars();
        let firms: Vec<Firm> = state.crowd.borrow().as_ref()?.open().cloned().collect();
        if firms.is_empty() {
            return None;
        }
        let page = Page::new(self.mtm(), WIDE);
        let form = Form::new(&page);
        form.paint(rect(0.0, 0.0, WIDE, 1.0), |pen, t, area| pen.fill(area, &t.line));
        let mut y = 5.0;
        for firm in firms {
            let (icon, title, words) = self.offer(&firm);
            let lines = themed(|t| Pen::lines(&t.time, &words, WIDE - TEXT - LEFT)).clamp(1, 5);
            let area = rect(6.0, y, WIDE - 12.0, 34.0 + STEP * lines as f64);
            let this = self.retain();
            form.hit(area, 10.0, move || this.fetch(&firm));
            form.known(&title, rect(TEXT, y + 7.0, WIDE - TEXT - LEFT, 20.0));
            form.known(&words, rect(TEXT, y + 27.0, WIDE - TEXT - LEFT, STEP * lines as f64));
            form.paint(area, move |pen, t, area| {
                let (top, wide) = (area.origin.y, WIDE - TEXT - LEFT);
                pen.icon(icon(&t.icons), LEFT + (FACE - 20.0) / 2.0, top + 8.0, 20.0, &t.accent);
                pen.text(&t.name, &t.accent, &title, TEXT, top + 6.0, 20.0, wide);
                pen.paragraph(&t.time, &t.grey, &words, TEXT, top + 26.0, STEP, wide, lines);
            });
            y += area.size.height + 2.0;
        }
        page.setFrameSize(NSSize::new(WIDE, y + 4.0));
        page.on_escape(close);
        page.in_card();
        Some(page)
    }

    /// What is said about a company whose people are not all here.
    fn offer(&self, firm: &Firm) -> (fn(&Icons) -> &Icon, String, String) {
        let name = &firm.name;
        if self.ivars().waits.get() {
            return (|i| &i.waits, format!("Asking for everyone at {name}\u{2026}"), "This takes a few seconds.".into());
        }
        match &firm.why {
            Why::Nothing => (|i| &i.people, format!("Show Everyone at {name}"), "Google asks you once in your browser. The list stays on this Mac.".into()),
            Why::Closed => (|i| &i.people, format!("Show Everyone at {name}"), "The box for the directory of your organisation was left empty on Google\u{2019}s page. Press here and tick it.".into()),
            Why::Off => (|i| &i.warning, "Turn On the People API".into(), "It is off in your Google project. Press here, then Enable on Google\u{2019}s page. Wait a minute and open this list again.".into()),
            Why::Kept => (|i| &i.warning, format!("{name} does not share its directory"), "An administrator can turn on contact sharing for apps, under Directory settings in the Google Admin console. Press here to see how.".into()),
            Why::Other(why) => (|i| &i.refresh, format!("Try Again for {name}"), why.clone()),
        }
    }

    fn fetch(&self, firm: &Firm) {
        if self.ivars().waits.get() {
            return;
        }
        match firm.why {
            Why::Nothing | Why::Closed => {
                close();
                // What is said from here on hangs at the window, and not at the card that goes.
                with_window(|w| w.window.makeKeyWindow());
                planner::everyone(&firm.account, &firm.name);
            }
            Why::Off => _ = crate::paper::open_page(PEOPLE_API),
            Why::Kept => _ = crate::paper::open_page(SHARING),
            Why::Other(_) => {
                self.ivars().waits.set(true);
                planner::ask(Ask::Everyone { account: firm.account.clone(), waited: false });
                with_open(|popover, mates| mates.fit(Some(popover)));
            }
        }
    }

    fn done(&self, field: &NSControl, command: Sel) -> bool {
        let state = self.ivars();
        let by = if command == sel!(moveDown:) { 1 } else if command == sel!(moveUp:) { -1 } else { 0 };
        if by != 0 {
            let lines: Vec<usize> = state.rows.borrow().iter().enumerate().filter(|(_, (_, row))| !matches!(row, Row::Heading(_))).map(|(n, _)| n).collect();
            let at = state.now.get().and_then(|now| lines.iter().position(|n| *n == now));
            let next = at.map_or(0, |at| at.saturating_add_signed(by)).min(lines.len().saturating_sub(1));
            if let Some(n) = lines.get(next) {
                state.now.set(Some(*n));
                let y = state.rows.borrow()[*n].0;
                // The first one brings its heading along.
                let top = if next == 0 { 0.0 } else { y };
                self.scrollRectToVisible(rect(0.0, top, WIDE, y + ROW - top));
                self.setNeedsDisplay(true);
            }
        } else if command == sel!(insertNewline:) {
            if let Some(n) = state.now.get() {
                self.press(n);
                if !state.typed.borrow().is_empty() && let Some(field) = field.downcast_ref::<NSTextField>() {
                    // The next name takes the place of this one.
                    // SAFETY: selects the words of the field, which nobody has to have sent.
                    unsafe { field.selectText(None) };
                }
            }
        } else if command == sel!(cancelOperation:) {
            if state.typed.borrow().is_empty() {
                close();
            } else {
                field.setStringValue(&NSString::from_str(""));
                self.look("");
            }
        } else {
            return false;
        }
        true
    }

    /// Lays the calendar of this line over the week, or takes it away.
    fn press(&self, n: usize) {
        let state = self.ivars();
        let Some((_, row)) = state.rows.borrow().get(n).cloned() else { return };
        let (address, name, through) = match row {
            Row::Heading(_) => return,
            Row::One(one) => (one.address.clone(), one.name.clone(), one.account.clone()),
            Row::New(address) => (address.clone(), String::new(), state.crowd.borrow().as_ref().map(|crowd| crowd.through(&address).to_string()).unwrap_or_default()),
        };
        let on = self.is_on(&address);
        let book = planner::book();
        planner::ask(match book.calendars.iter().find(|one| one.id.eq_ignore_ascii_case(&address)) {
            // It was here by itself, because Google lists it for the person.
            Some(one) if !one.is_guest => Ask::Show { account: one.account.clone(), id: one.id.clone(), on: !on },
            Some(one) if on => Ask::Drop { account: one.account.clone(), address: address.clone() },
            // Pressed twice before the calendar has heard of the first time.
            None if on => Ask::Drop { account: through, address: address.clone() },
            _ => Ask::Add { account: through, address: address.clone(), name },
        });
        state.wants.borrow_mut().insert(address, !on);
        state.now.set(state.now.get().map(|_| n));
        fade(self);
    }

    fn paint(&self, pen: &Pen, dirty: CGRect) {
        let (state, book) = (self.ivars(), planner::book());
        let seen = |y: f64, high: f64| y < dirty.origin.y + dirty.size.height && y + high > dirty.origin.y;
        let rows = state.rows.borrow();
        themed(|t| {
            // Since macOS 26 the card is glass, and that shows only where nothing covers it.
            if !crate::glass::is_there() {
                pen.fill(dirty, &t.white);
            }
            for (n, (y, row)) in rows.iter().enumerate().filter(|(_, (y, row))| seen(*y, high(row))) {
                let (address, name, role) = match row {
                    Row::Heading(words) => {
                        pen.text(&t.tag, &t.grey, words, LEFT, y + 8.0, HEAD - 10.0, WIDE - 2.0 * LEFT);
                        continue;
                    }
                    Row::One(one) => (one.address.as_str(), one.name.as_str(), one.role.as_str()),
                    Row::New(address) => (address.as_str(), "", ""),
                };
                let area = rect(6.0, y + 1.0, WIDE - 12.0, ROW - 2.0);
                if state.now.get() == Some(n) {
                    pen.round(area, 10.0, &t.selected);
                }
                state.touch.draw(pen, t, n, area, 10.0);
                let disc = rect(LEFT, y + (ROW - FACE) / 2.0, FACE, FACE);
                if let Row::One(one) = row && !one.photo.is_empty() {
                    faces::theirs(address, &one.photo);
                }
                if let Some(face) = faces::portrait(address) {
                    pen.face(&face, disc, &t.line);
                } else {
                    let (letter, colors) = engine::names::picture(name, address);
                    pen.gradient(disc, colors.0, (colors.1, 1.0), true, false, 1.0);
                    pen.text(&t.chosen, &t.on_accent, &letter, LEFT + (FACE - t.chosen.width(&letter)) / 2.0, disc.origin.y, FACE, FACE);
                }
                let (on, wide) = (self.is_on(address), WIDE - TEXT - TICK - 30.0);
                let own = book.calendars.iter().find(|one| one.id.eq_ignore_ascii_case(address));
                let troubled = on && own.is_some_and(|one| !one.trouble.is_empty());
                if name.is_empty() && !troubled {
                    pen.middle(&t.name, &t.text, address, TEXT, *y, ROW, wide);
                } else {
                    pen.text(&t.name, &t.text, if name.is_empty() { address } else { name }, TEXT, y + 4.0, 20.0, wide);
                    pen.text(&t.time, if troubled { &t.flagged } else { &t.grey }, &self.under(address, role), TEXT, y + 23.0, 17.0, wide);
                }
                let tick = rect(WIDE - LEFT - TICK, y + (ROW - TICK) / 2.0, TICK, TICK);
                if on {
                    // The colour that the calendar has in the week.
                    match own.filter(|_| !troubled) {
                        Some(one) => pen.disc(tick, &account(one.color, t.dark)),
                        None => pen.disc(tick, if troubled { &t.faint } else { &t.accent }),
                    }
                    pen.icon(&t.icons.check, tick.origin.x + 4.5, tick.origin.y + 4.5, 11.0, &t.on_accent);
                } else {
                    pen.border(tick, TICK / 2.0, &t.faint);
                }
            }
            if rows.is_empty() {
                let words = if state.typed.borrow().is_empty() { "Nobody from your company has written to you yet. Type a name or an email address." } else { "Nobody by that name. Type their whole email address, and you can add them." };
                pen.paragraph(&t.side, &t.grey, words, LEFT + 6.0, 20.0, 19.0, WIDE - 2.0 * LEFT - 12.0, 3);
            }
        });
    }
}
