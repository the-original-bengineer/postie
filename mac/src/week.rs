//! The calendar in the window with the mail: a week or a day, drawn like everything else here. `Grid` has the hours, which also stand in the day beside the mail.
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

use agenda::grid::{self, Bar, Block};
use agenda::work::Ask;
use agenda::{Answer, Event, Wish};
use dispatch2::{DispatchQueue, MainThreadBound};
use engine::place::Folder;
use engine::when;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{NSAutoresizingMaskOptions as Fit, NSCursor, NSDragOperation, NSDraggingInfo, NSEvent, NSMenu, NSScrollView, NSScrollerStyle, NSView, NSViewController};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSString};

use crate::button::{Button, Style};
use crate::calls::page::{Ink, capsule, capsule_wide, line, segments, width};
use crate::draw::{Pen, Theme, account, rect, rgb, rgba, themed};
use crate::forms::{Form, Page};
use crate::keys::What;
use crate::look::{self, HIGH, SIDE, TOP};
use crate::mails::{Place, START};
use crate::marks::{self, About, Is};
use crate::touch::{Touch, fade};
use crate::{Window, card, plan, planner, quick, settings, today, with_window};

/// The line with the days, and an event over whole days, of which so many rows are shown at most.
const HEAD: f64 = 48.0;
const ROW: f64 = 22.0;
const ROWS: usize = 4;
const ROWS_OF_A_DAY: usize = 12;
/// An hour, and the room for its name.
const HOUR: f64 = 48.0;
const HOURS: f64 = 24.0 * HOUR + 1.0;
const GUTTER: f64 = 58.0;
const NOW: u32 = 0xea4335;

const HELLO: &str = "See your week beside your mail, look into the calendars of your colleagues, and send invites with a video call. Google asks you once in your browser. After that everything is here.";
#[derive(Clone)]
enum Hit {
    Event(usize),
    Day(u32),
}

/// What stands in some days.
#[derive(Default)]
pub struct Seen {
    /// The midnights, and the one after the last day.
    pub days: Vec<u32>,
    pub events: Vec<(Event, u32)>,
    /// For each day what stands on it. `Block::n` counts the events above.
    blocks: Vec<Vec<Block>>,
    pub bars: Vec<Bar>,
}

impl Seen {
    /// What the person wants to see of so many days, from the one with this moment on, with the calendars of other people or without.
    pub fn of(first: u32, count: usize, others: bool) -> Rc<Self> {
        let days: Vec<u32> = (0..=count as i32).map(|n| when::midnight(first, -n)).collect();
        let events: Vec<(Event, u32)> = planner::book().seen(days[0], days[count]).into_iter().filter(|(_, calendar)| others || !calendar.is_guest).map(|(event, calendar)| (event.clone(), calendar.color)).collect();
        let is_long = |event: &Event| event.whole_day || event.end.saturating_sub(event.start) >= 86_400;
        // An event that belongs to the other kind has no time here, so it stands nowhere.
        let times = |long: bool| events.iter().map(|(event, _)| if is_long(event) == long { (event.start, event.end) } else { (0, 0) }).collect::<Vec<_>>();
        let (long, short) = (times(true), times(false));
        Rc::new(Self { blocks: days[..count].iter().map(|day| grid::day(&short, *day)).collect(), bars: grid::bars(&long, &days), events, days })
    }
}

#[derive(Default)]
pub struct State {
    scroll: OnceCell<Retained<NSScrollView>>,
    grid: OnceCell<Retained<Grid>>,
    /// What days these are, and the way to others. It ends here.
    head: OnceCell<Retained<Page>>,
    named: RefCell<Option<(String, f64, usize)>>,
    ends: Cell<f64>,
    help: RefCell<Vec<Retained<Button>>>,
    /// Any moment of the first day, and how many there are.
    from: Cell<u32>,
    seen: RefCell<Rc<Seen>>,
    hits: RefCell<Vec<(CGRect, String, Hit)>>,
    touch: Touch,
    /// The morning was brought to the top once.
    has_begun: Cell<bool>,
}

define_class!(
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "EmailWeek"]
    #[ivars = State]
    pub struct Board;

    impl Board {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn takes_keys(&self) -> bool {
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
            self.window().inspect(|window| _ = window.makeFirstResponder(Some(self)));
            self.ivars().touch.down(self, self.at(event));
        }

        #[unsafe(method_id(menuForEvent:))]
        fn menu(&self, event: &NSEvent) -> Option<Retained<NSMenu>> {
            self.offers(event)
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

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            if !key(event) {
                // SAFETY: hands a key we do not use to the class above.
                let () = unsafe { msg_send![super(self), keyDown: event] };
            }
        }

        #[unsafe(method_id(accessibilityChildren))]
        fn children(&self) -> Option<Retained<NSArray>> {
            let hits = self.ivars().hits.borrow();
            let all = hits.iter().enumerate().map(|(n, (area, words, _))| {
                let press: Rc<dyn Fn()> = Rc::new(move || with_board(|board| board.press(n)));
                About { words: words.clone(), area: *area, is: Is::Press(press) }
            }).collect();
            Some(marks::all(self, all))
        }
    }
);

/// An event in the hand of the person: moved as a whole, or pulled at its lower edge.
struct Pull {
    event: Event,
    color: u32,
    /// Its day and its minutes, and where the hand took it.
    day: usize,
    from: u32,
    till: u32,
    at: (usize, u32),
    stretches: bool,
    /// Where it stands now, once it has moved at all.
    now: Option<(usize, u32, u32)>,
}

/// The lower edge of an event, by which it is pulled longer or shorter, is so high.
const EDGE: f64 = 7.0;
/// Mail that is dropped on an hour takes so many minutes there at first.
const DROPPED: u32 = 30;

#[derive(Default)]
pub struct GridState {
    seen: RefCell<Rc<Seen>>,
    touch: Touch,
    /// The person draws a new event: on which day, and from which minute to which.
    making: Cell<Option<(usize, u32, u32)>>,
    /// Where the press began that this may become.
    began: Cell<Option<(usize, u32)>>,
    pull: RefCell<Option<Pull>>,
}

define_class!(
    /// The hours, with what stands in them.
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "EmailHours"]
    #[ivars = GridState]
    pub struct Grid;

    impl Grid {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn takes_keys(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, dirty: NSRect) {
            if let Some(pen) = Pen::current() {
                themed(|t| self.paint(&pen, t, dirty, &self.ivars().seen.borrow()));
            }
        }

        #[unsafe(method(mouseMoved:))]
        fn moved(&self, event: &NSEvent) {
            self.ivars().touch.over(self, self.hit(event));
        }

        #[unsafe(method(mouseExited:))]
        fn exited(&self, _event: &NSEvent) {
            self.ivars().touch.over(self, None);
        }

        #[unsafe(method(mouseDown:))]
        fn down(&self, event: &NSEvent) {
            self.window().inspect(|window| _ = window.makeFirstResponder(Some(self)));
            card::close();
            let hit = self.hit(event);
            self.ivars().touch.down(self, hit);
            self.ivars().making.set(None);
            self.ivars().began.set(None);
            self.ivars().pull.replace(hit.and_then(|n| self.take(n, event)));
            if hit.is_none() && let Some((day, minute)) = self.time(event) {
                if event.clickCount() == 2 {
                    let from = minute / 30 * 30;
                    return self.make(day, from, from + 60);
                }
                self.ivars().began.set(Some((day, minute)));
            }
        }

        #[unsafe(method_id(menuForEvent:))]
        fn menu(&self, event: &NSEvent) -> Option<Retained<NSMenu>> {
            self.offers(event)
        }

        /// A pull over free hours makes an event there, by quarters.
        #[unsafe(method(mouseDragged:))]
        fn dragged(&self, event: &NSEvent) {
            let state = self.ivars();
            if state.pull.borrow().is_some() {
                return self.pull(event);
            }
            state.touch.drag(self, self.hit(event));
            if let (Some((day, began)), Some((_, minute))) = (state.began.get(), self.time(event)) && (state.making.get().is_some() || minute.abs_diff(began) >= 8) {
                let (from, till) = (began.min(minute) / 15 * 15, began.max(minute).next_multiple_of(15));
                state.making.set(Some((day, from, till.max(from + 15).min(1440))));
                self.setNeedsDisplay(true);
            }
        }

        #[unsafe(method(mouseUp:))]
        fn up(&self, event: &NSEvent) {
            let state = self.ivars();
            state.began.set(None);
            if let Some(Pull { event, now: Some(now), from, till, day, stretches, .. }) = state.pull.take() {
                self.setNeedsDisplay(true);
                if now != (day, from, till) {
                    self.put(&event, now, stretches);
                }
            } else if let Some((day, from, till)) = state.making.take() {
                self.setNeedsDisplay(true);
                self.make(day, from, till);
            } else if let Some(n) = state.touch.up(self, self.hit(event)) {
                self.press(n);
            }
        }

        /// Mail from the list can be dropped on an hour.
        #[unsafe(method(draggingEntered:))]
        fn drag_entered(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            self.hover(info)
        }

        #[unsafe(method(draggingUpdated:))]
        fn drag_moved(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            self.hover(info)
        }

        #[unsafe(method(draggingExited:))]
        fn drag_left(&self, _info: Option<&ProtocolObject<dyn NSDraggingInfo>>) {
            self.ivars().making.set(None);
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(performDragOperation:))]
        fn dropped(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            self.land(info)
        }

        /// Over the lower edge of an event that can be moved the pointer says that it can be pulled.
        #[unsafe(method(resetCursorRects))]
        fn cursors(&self) {
            // The one that takes its place came with macOS 15.
            #[expect(deprecated)]
            let edge = NSCursor::resizeUpDownCursor();
            let seen = self.ivars().seen.borrow().clone();
            for (area, n) in self.areas(&seen) {
                if area.size.height > 3.0 * EDGE && !seen.events[n].0.is_veiled && planner::is_fixed(&seen.events[n].0).is_none() {
                    self.addCursorRect_cursor(rect(area.origin.x, area.origin.y + area.size.height - EDGE, area.size.width, EDGE), &edge);
                }
            }
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            // Escape puts back what is in the hand.
            if event.keyCode() == 53 && self.ivars().pull.take().is_some() {
                return self.setNeedsDisplay(true);
            }
            if !key(event) {
                // SAFETY: hands a key we do not use to the class above.
                let () = unsafe { msg_send![super(self), keyDown: event] };
            }
        }

        #[unsafe(method_id(accessibilityChildren))]
        fn children(&self) -> Option<Retained<NSArray>> {
            let seen = self.ivars().seen.borrow().clone();
            let all = self.areas(&seen).into_iter().enumerate().map(|(n, (area, event))| {
                let this = self.retain();
                About { words: words(&seen.events[event].0), area, is: Is::Press(Rc::new(move || this.press(n))) }
            }).collect();
            Some(marks::all(self, all))
        }
    }
);

thread_local! {
    static BOARD: OnceCell<(Retained<NSViewController>, Retained<Board>)> = const { OnceCell::new() };
    static SHOWN: Cell<bool> = const { Cell::new(false) };
    /// Where the person was before they came here with the button.
    static FROM: Cell<Option<Place>> = const { Cell::new(None) };
}

pub fn is_shown() -> bool {
    SHOWN.get()
}

/// An event that the person is putting together right now: when it begins and ends, and what it is called.
pub type Ghost = (u32, u32, String);

thread_local! {
    static GHOST: RefCell<Option<Ghost>> = const { RefCell::new(None) };
}

/// Shows where this event would stand, or no longer does.
pub fn ghost(now: Option<Ghost>) {
    if GHOST.with_borrow(|old| *old == now) {
        return;
    }
    GHOST.set(now);
    with_board(|board| if let Some(grid) = board.ivars().grid.get() { fade(grid) });
    today::ghosted();
}

/// Trial only: the event that stands there only for now.
pub fn haunted() -> String {
    GHOST.with_borrow(|ghost| ghost.as_ref().map(|ghost| ghost.2.clone()).unwrap_or_default())
}

/// Trial only: a double click on free hours of a day of the week that is shown.
pub fn draw(day: usize, from: u32, till: u32) {
    with_board(|board| _ = board.ivars().grid.get().inspect(|grid| grid.make(day, from, till)));
}

/// Trial only: a click on the event whose title begins like this.
pub fn choose(title: &str) {
    with_board(|board| if let Some(grid) = board.ivars().grid.get() {
        let seen = grid.ivars().seen.borrow().clone();
        let found = grid.areas(&seen).iter().position(|(_, n)| seen.events[*n].0.title.starts_with(title));
        if let Some(n) = found {
            grid.press(n);
        }
    });
}

/// Goes to the event with this title that begins at this moment, and opens its card.
pub fn point(start: u32, title: String) {
    look_at(start);
    // The calendar may have come this very moment, and its places are known once it was laid out.
    crate::later(120, move || with_board(|board| if let Some(grid) = board.ivars().grid.get().filter(|_| is_shown()) {
        let seen = grid.ivars().seen.borrow().clone();
        let areas = grid.areas(&seen);
        if let Some(n) = areas.iter().position(|(_, n)| (seen.events[*n].0.start, &seen.events[*n].0.title) == (start, &title)) {
            let area = areas[n].0;
            grid.scrollRectToVisible(rect(area.origin.x, area.origin.y - HOUR, area.size.width, area.size.height + 2.0 * HOUR));
            grid.press(n);
        }
    }));
}

/// Trial only: mail is held over an hour, or not any more.
pub fn hold(on: bool) {
    with_board(|board| if let Some(grid) = board.ivars().grid.get() {
        grid.ivars().making.set(on.then_some((1, 17 * 60 + 30, 18 * 60)));
        grid.setNeedsDisplay(true);
    });
}

fn with_board(f: impl FnOnce(&Board)) {
    let board = BOARD.with(|board| board.get().map(|(_, board)| board.clone()));
    if let Some(board) = board {
        f(&board);
    }
}

/// Goes to the calendar, as if the person had chosen it at the left.
pub fn open() {
    with_window(|w| {
        if w.place().folder != Folder::Calendar {
            FROM.set(Some(w.place()));
        }
        w.places.choose(Place { folder: Folder::Calendar, ..START });
    });
}

/// The button in the toolbar: to the calendar, and from there back to where the person was.
pub fn toggle() {
    if !is_shown() {
        return open();
    }
    let mut back = FROM.take().unwrap_or(START);
    // The account may have gone in the meantime.
    crate::with_mails(|mails| if back.account.is_some_and(|id| !mails.accounts.borrow().iter().any(|own| own.id == id)) { back = START });
    with_window(|w| w.places.choose(back));
}

/// Puts the calendar into the place of the list and the mail.
pub fn show(w: &Window) {
    let mtm = w.window.mtm();
    w.header.name("Calendar");
    let keeper = BOARD.with(|board| {
        board.get_or_init(|| {
            let (keeper, ground) = crate::pane(mtm, 900.0, w.window.frame().size.height);
            let board = Board::new(mtm, ground.bounds());
            board.setAutoresizingMask(Fit::ViewWidthSizable | Fit::ViewHeightSizable);
            ground.addSubview(&board);
            (keeper, board)
        }).0.clone()
    });
    crate::stead::narrow(w);
    if !SHOWN.replace(true) {
        crate::side::make_room(w, true);
        w.panes.cover(Some(keeper), &[]);
        w.header.place();
        crate::shelf::turn(true);
    }
    renew();
    with_board(|board| {
        board.begin();
        board.look();
        w.window.makeFirstResponder(Some(board));
    });
}

/// Brings the list and the mail back.
pub fn hide(w: &Window) {
    if !SHOWN.replace(false) {
        return;
    }
    card::close();
    let page = crate::stead::view();
    let mut of_mail: Vec<&NSView> = vec![&w.reader.scroll];
    of_mail.extend(page.as_deref());
    w.panes.cover(None, &of_mail);
    crate::side::make_room(w, false);
    w.header.place();
    crate::shelf::turn(false);
    w.window.makeFirstResponder(Some(&w.list));
}

/// Something in the calendars is another one now.
pub fn renew() {
    with_board(Board::fill);
    crate::shelf::renew();
    crate::today::renew();
    crate::brief::renew();
    if is_shown() {
        with_window(|w| {
            w.tell();
            // A calendar that has just been connected takes new events.
            w.header.place();
        });
    }
}

/// The time goes on, and with it the line that shows it.
pub fn tick() {
    crate::today::tick();
    if is_shown() {
        with_board(|board| if let Some(grid) = board.ivars().grid.get() { grid.setNeedsDisplay(true) });
    }
}

pub fn dress() {
    crate::today::dress();
    crate::shelf::dress();
    crate::switch::dress();
    with_board(|board| {
        board.setNeedsDisplay(true);
        board.ivars().grid.get().inspect(|grid| grid.setNeedsDisplay(true));
    });
}

/// The small line under the name of the window.
pub fn told() -> String {
    let open = planner::unanswered();
    if !planner::book().locked.is_empty() {
        "Not connected".into()
    } else if open > 0 {
        format!("{open} without an answer")
    } else if planner::is_busy() {
        "Updating\u{2026}".into()
    } else {
        String::new()
    }
}

/// Goes to the day with this moment.
pub fn go(time: u32) {
    with_board(|board| {
        board.ivars().from.set(time);
        board.fill();
        board.look();
    });
}

/// Goes to the day of this moment, unless it is in sight already.
pub fn look_at(time: u32) {
    let mut is_seen = true;
    with_board(|board| is_seen = board.ivars().seen.borrow().days.windows(2).any(|two| (two[0]..two[1]).contains(&time)));
    if is_shown() && !is_seen {
        go(time);
    }
}

/// While the calendar is in front, no key may do something to a mail that nobody sees. Says whether this one ends here.
pub fn takes(what: What) -> bool {
    if !is_shown() || crate::reader::front().is_some() {
        return false;
    }
    with_board(|board| if let Some(grid) = board.ivars().grid.get() {
        match what {
            What::Step(by) => {
                let y = grid.visibleRect().origin.y + by as f64 * HOUR;
                grid.scrollPoint(NSPoint::new(0.0, y.max(0.0)));
            }
            What::Leaf(by) | What::Page(by) => crate::keys::turn(grid, by),
            _ => {}
        }
    });
    matches!(what, What::Deed(_) | What::Important(_) | What::Open | What::Back | What::Step(_) | What::Leaf(_) | What::Page(_) | What::Hit(_) | What::Toggle | What::Select(_) | What::None)
}

fn key(event: &NSEvent) -> bool {
    match (event.keyCode(), crate::keys::pressed(event).as_str()) {
        // It is the second one of two, such as G then T.
        _ if crate::keys::began() => return crate::keys::down(event),
        (123, "left") => with_board(|board| board.step(-1)),
        (124, "right") => with_board(|board| board.step(1)),
        (_, "t") => go(when::now()),
        (_, "d") => days(1),
        (_, "w") => days(7),
        (_, "n") => plan::blank(),
        _ => return crate::keys::down(event),
    }
    true
}

pub fn days(count: u8) {
    settings::change(|settings| settings.calendar_days = count);
    with_board(|board| {
        let (now, seen) = (when::now(), board.ivars().seen.borrow().days.clone());
        // A single day is today, if that is in the week.
        if count == 1 && seen.len() > 2 && seen[0] <= now && now < seen[seen.len() - 1] && board.ivars().from.get() == seen[0] {
            board.ivars().from.set(now);
        }
        board.fill();
        board.look();
    });
}

/// Whether the whole week is there, and not a single day.
pub fn is_long() -> bool {
    count() == 7
}

/// Shows this day alone.
pub fn only(day: u32) {
    with_board(|board| board.ivars().from.set(day));
    days(1);
}

fn count() -> usize {
    if settings::with(|settings| settings.calendar_days) == 1 { 1 } else { 7 }
}

fn rows() -> usize {
    if count() == 1 { ROWS_OF_A_DAY } else { ROWS }
}

/// On which day the week begins for this Mac, 0 for a Sunday.
pub fn first() -> usize {
    // SAFETY: the methods and their types are those of Apple's headers.
    unsafe {
        let calendar: Retained<AnyObject> = msg_send![objc2::class!(NSCalendar), currentCalendar];
        let first: usize = msg_send![&calendar, firstWeekday];
        first.saturating_sub(1) % 7
    }
}

/// An event in one line, for whoever listens.
pub fn words(event: &Event) -> String {
    let time = if event.whole_day { "All day".to_string() } else { format!("{} to {}", when::at(event.start), when::at(event.end)) };
    let said = match event.said { _ if event.is_mine || event.is_veiled => "", Answer::Open => ", not answered", Answer::Maybe => ", maybe", Answer::No => ", declined", Answer::Yes => "" };
    format!("{}, {time}{said}", event.title)
}

/// A colour towards black on a light ground, or towards white on a dark one, so that words in it can be read.
pub fn ink(hex: u32, dark: bool) -> u32 {
    let part = |shift: u32| {
        let value = hex >> shift & 255;
        (if dark { value + (255 - value) * 6 / 10 } else { value * 55 / 100 }) << shift
    };
    part(16) | part(8) | part(0)
}

/// An event over whole days.
pub fn bar(pen: &Pen, t: &Theme, event: &Event, color: u32, area: CGRect, over: bool) {
    ground(pen, t, event, color, area, over);
    pen.text(&t.time, &rgb(ink(color, t.dark)), &event.title, area.origin.x + 9.0, area.origin.y, area.size.height, area.size.width - 14.0);
}

/// Whether there is any calendar here.
pub fn is_connected() -> bool {
    !planner::book().calendars.is_empty()
}

/// Whether the calendar is in front and can take a new event.
pub fn is_ready() -> bool {
    is_shown() && is_connected()
}

/// An event among the hours, with its title and as much else as there is room for.
fn block(pen: &Pen, t: &Theme, event: &Event, color: u32, area: CGRect, over: bool, now: u32) {
    ground(pen, t, event, color, area, over);
    let (x, y, wide, high) = (area.origin.x + 9.0, area.origin.y, area.size.width - 13.0, area.size.height);
    let ink = if event.said == Answer::No || event.end < now { rgba(ink(color, t.dark), 0.65) } else { rgb(ink(color, t.dark)) };
    let time = format!("{} \u{2013} {}", when::at(event.start), when::at(event.end));
    if high < 34.0 {
        let title = pen.text(&t.tag, &ink, &event.title, x, y, high.min(20.0), wide);
        if wide - title > 50.0 {
            pen.text(&t.tag, &t.grey, &when::at(event.start), x + title + 6.0, y, high.min(20.0), wide - title - 6.0);
        }
    } else {
        let lines = Pen::lines(&t.tag, &event.title, wide).clamp(1, (((high - 20.0) / 14.0) as usize).max(1));
        pen.paragraph(&t.tag, &ink, &event.title, x, y + 3.0, 14.0, wide, lines);
        pen.text(&t.tag, &t.grey, &time, x, y + 4.0 + 14.0 * lines as f64, 14.0, wide);
        if !event.place.is_empty() && high > 38.0 + 14.0 * lines as f64 {
            pen.text(&t.tag, &t.grey, &event.place, x, y + 18.0 + 14.0 * lines as f64, 14.0, wide);
        }
    }
}

/// The ground of an event, with the bar at its left, by whether the person comes.
pub fn ground(pen: &Pen, t: &Theme, event: &Event, hex: u32, area: CGRect, over: bool) {
    let line = account(hex, t.dark);
    pen.round(area, 5.0, &t.white);
    let strong = if over { 0.08 } else { 0.0 } + if t.dark { 0.30 } else { 0.18 };
    match event.said {
        // It only keeps the time free, so it looks like something that is still open.
        _ if crate::holds::is_hold(event) => {
            pen.round(area, 5.0, &rgba(hex, strong * 0.4));
            pen.border(area, 5.0, &rgba(hex, 0.7));
        }
        Answer::Open | Answer::No if !event.is_mine && !event.is_veiled => pen.border(area, 5.0, &rgba(hex, if event.said == Answer::No { 0.35 } else { 0.9 })),
        _ => pen.round(area, 5.0, &rgba(hex, if event.is_veiled || event.said == Answer::Maybe { strong * 0.6 } else { strong })),
    }
    if over && !matches!(event.said, Answer::Yes) {
        pen.round(area, 5.0, &t.over);
    }
    if event.said != Answer::No {
        pen.round(rect(area.origin.x, area.origin.y, 3.0, area.size.height), 1.5, &line);
    }
}

pub fn is_in(area: &CGRect, at: NSPoint) -> bool {
    (area.origin.x..area.origin.x + area.size.width).contains(&at.x) && (area.origin.y..area.origin.y + area.size.height).contains(&at.y)
}

impl Board {
    fn new(mtm: MainThreadMarker, area: NSRect) -> Retained<Self> {
        // SAFETY: the usual way to make a view.
        let this: Retained<Self> = unsafe { msg_send![super(Self::alloc(mtm).set_ivars(State::default())), initWithFrame: area] };
        let grid = Grid::new(mtm, area.size.width);
        this.setWantsLayer(true);
        let state = this.ivars();
        state.from.set(when::now());
        let scroll = grid.scroll();
        this.addSubview(&scroll);
        Touch::watch(&this, false);
        let head = Page::new(mtm, area.size.width);
        this.addSubview(&head);
        state.head.set(head).ok();
        state.scroll.set(scroll).ok();
        state.grid.set(grid).ok();
        this
    }

    /// Brings the working hours into sight, once.
    fn begin(&self) {
        if let (false, Some(grid)) = (self.ivars().has_begun.replace(true), self.ivars().grid.get()) {
            grid.begin(u32::from(settings::with(|settings| settings.day_starts)).saturating_sub(60));
        }
    }

    /// Asks for what stands in the days that are seen.
    fn look(&self) {
        let days = self.ivars().seen.borrow().days.clone();
        if let (Some(from), Some(till)) = (days.first(), days.last()) {
            planner::ask(Ask::See(*from, *till));
        }
    }

    fn step(&self, by: isize) {
        card::close();
        let first = self.ivars().seen.borrow().days.first().copied().unwrap_or_else(when::now);
        self.ivars().from.set(when::midnight(first, -(by.signum() as i32 * count() as i32)));
        self.fill();
        self.look();
    }

    /// Works out anew what is to be seen.
    fn fill(&self) {
        let (state, count) = (self.ivars(), count());
        let from = if count == 7 { grid::week(state.from.get(), first()) } else { state.from.get() };
        let seen = Seen::of(from, count, true);
        state.seen.replace(seen.clone());
        crate::shelf::mark(seen.days[0], seen.days[count]);
        state.grid.get().inspect(|grid| grid.see(seen));
        self.place();
    }

    /// Where the hours begin.
    fn top(&self) -> f64 {
        let rows = self.ivars().seen.borrow().bars.iter().map(|bar| bar.row + 1).max().unwrap_or(0).min(rows());
        self.ivars().ends.get() + HEAD + if rows == 0 { 0.0 } else { rows as f64 * ROW + 6.0 }
    }

    /// Every part at its place.
    fn place(&self) {
        let state = self.ivars();
        let (Some(scroll), Some(grid)) = (state.scroll.get(), state.grid.get()) else { return };
        self.name();
        let (NSSize { width, height }, edge, top, there) = (self.bounds().size, self.bounds().size.width, self.top(), is_connected());
        scroll.setFrame(rect(0.0, top, edge, (height - top).max(10.0)));
        grid.stretch(edge);
        scroll.setHidden(!there);
        self.offer(there, width, height);
        self.aim();
        self.setNeedsDisplay(true);
    }

    /// Writes what days these are at the top, as on every other page, with the way to others beside it, or under it where there is no room.
    fn name(&self) {
        let state = self.ivars();
        let Some(page) = state.head.get() else { return };
        page.setHidden(!is_connected());
        let now = (format!("{}\n{}", self.title(), self.about()), self.bounds().size.width, count());
        if state.named.borrow().as_ref() == Some(&now) {
            return;
        }
        state.named.replace(Some(now));
        page.clear();
        page.setFrame(rect(0.0, 0.0, self.bounds().size.width, 10.0));
        let form = Form::new(page);
        let room = (page.frame().size.width - 2.0 * SIDE).max(200.0);
        let (today, views) = (capsule_wide("Today", 16.0, None), ["Day", "Week"].map(|name| width(|l| &l.bold, name) + 28.0));
        let needs = today + 10.0 + look::ARROWS + 10.0 + views.iter().sum::<f64>() + 6.0;
        let is_beside = room > needs + 260.0;
        let left = if is_beside { room - needs - 20.0 } else { room };
        line(&form, |l| &l.head, Ink::Dark, &self.title(), rect(SIDE, TOP, left, 32.0));
        line(&form, |l| &l.plain, Ink::Grey, &self.about(), rect(SIDE, TOP + 35.0, left, 18.0));
        let (mut x, y) = if is_beside { (SIDE + room - needs, TOP + 8.0) } else { (SIDE, TOP + 65.0) };
        capsule(&form, rect(x, y, today, HIGH), None, "Today", false, || go(when::now()));
        x += today + 10.0;
        look::arrows(&form, x, y, ["Earlier", "Later"], |by| with_board(|board| board.step(by)));
        segments(&form, x + look::ARROWS + 10.0, y, HIGH - 6.0, &views, &["Day", "Week"], usize::from(count() == 7), false, |n| days(if n == 0 { 1 } else { 7 }));
        let end = if is_beside { TOP + 67.0 } else { y + HIGH + 12.0 };
        page.end(end);
        page.setFrame(rect(0.0, 0.0, self.bounds().size.width, end));
        state.ends.set(end);
    }

    /// The line under the name: which week this is, and how much stands in it.
    fn about(&self) -> String {
        let seen = self.ivars().seen.borrow();
        let events = match seen.events.len() {
            0 => "nothing planned".to_string(),
            1 => "1 event".into(),
            n => format!("{n} events"),
        };
        match &*seen.days {
            [first, _, ..] => format!("Week {}, {events}", grid::number(*first)),
            _ => events,
        }
    }

    /// The buttons that connect a calendar, while there is none.
    fn offer(&self, there: bool, width: f64, height: f64) {
        let mut help = self.ivars().help.borrow_mut();
        help.drain(..).for_each(|button| button.removeFromSuperview());
        if there {
            return;
        }
        let accounts = planner::accounts();
        let mtm = self.mtm();
        let make = |words: &str, act: Box<dyn Fn()>| Button::new(mtm, rect(0.0, 0.0, 200.0, 32.0), None, words, "", Style::Full, false, act);
        if accounts.is_empty() {
            help.push(make("Add Your Google Account", Box::new(crate::add_account)));
        }
        for address in accounts {
            let words = format!("Connect {address}");
            help.push(make(&words, Box::new(move || planner::connect(&address))));
        }
        for (n, button) in help.iter().enumerate() {
            let wide = button.room();
            button.setFrame(rect(((width - wide) / 2.0).round(), (height / 2.0 + 44.0 + 40.0 * n as f64).round(), wide, 32.0));
            self.addSubview(button);
        }
    }

    fn title(&self) -> String {
        let days = &self.ivars().seen.borrow().days;
        match &**days {
            [day, _] => when::on_which_day(*day, when::now()),
            [first, .., end] => {
                let (a, b) = (when::month(*first), when::month(end - 1));
                if a == b {
                    return a;
                }
                let ((one, year), (other, last)) = (a.split_once(' ').unwrap_or_default(), b.split_once(' ').unwrap_or_default());
                if year == last { format!("{one} \u{2013} {other} {year}") } else { format!("{a} \u{2013} {b}") }
            }
            _ => String::new(),
        }
    }

    /// What can be done with an event over the whole day.
    fn offers(&self, event: &NSEvent) -> Option<Retained<NSMenu>> {
        card::close();
        let n = self.at(event)?;
        let found = match self.ivars().hits.borrow().get(n) { Some((_, _, Hit::Event(n))) => *n, _ => return None };
        let event = self.ivars().seen.borrow().events.get(found)?.0.clone();
        Some(quick::event(self.mtm(), &event))
    }

    /// Everything that can be pressed here, with where it is.
    fn aim(&self) {
        let (state, seen, mut hits) = (self.ivars(), self.ivars().seen.borrow(), vec![]);
        if !is_connected() {
            return drop(state.hits.replace(hits));
        }
        let (edge, high) = (self.bounds().size.width, state.ends.get());
        let column = (edge - GUTTER) / (seen.days.len().max(2) - 1) as f64;
        if seen.days.len() > 2 {
            for (n, day) in seen.days[..seen.days.len() - 1].iter().enumerate() {
                hits.push((rect(GUTTER + n as f64 * column + 2.0, high + 2.0, column - 4.0, HEAD - 4.0), when::on_which_day(*day, when::now()), Hit::Day(*day)));
            }
        }
        for bar in seen.bars.iter().filter(|bar| bar.row < rows()) {
            let area = rect(GUTTER + bar.first as f64 * column + 1.0, high + HEAD + bar.row as f64 * ROW, (bar.last - bar.first + 1) as f64 * column - 4.0, ROW - 2.0);
            hits.push((area, words(&seen.events[bar.n].0), Hit::Event(bar.n)));
        }
        state.hits.replace(hits);
    }

    fn at(&self, event: &NSEvent) -> Option<usize> {
        let at = self.convertPoint_fromView(event.locationInWindow(), None);
        self.ivars().hits.borrow().iter().position(|(area, ..)| is_in(area, at))
    }

    fn press(&self, n: usize) {
        let Some((area, _, hit)) = self.ivars().hits.borrow().get(n).cloned() else { return };
        match hit {
            Hit::Event(n) => {
                let event = self.ivars().seen.borrow().events.get(n).cloned();
                if let Some((event, color)) = event {
                    card::show(&event, color, area, self);
                }
            }
            Hit::Day(day) => only(day),
        }
    }

    fn paint(&self, pen: &Pen, t: &Theme) {
        let (state, NSSize { width, height }) = (self.ivars(), self.bounds().size);
        pen.fill(self.bounds(), &t.white);
        let (seen, edge, top, now) = (state.seen.borrow(), width, self.top(), when::now());
        if !is_connected() {
            let (wide, middle) = (420.0_f64.min(width - 60.0), height / 2.0);
            pen.icon(&t.icons.today, (width - 40.0) / 2.0, middle - 100.0, 40.0, &t.grey);
            let words = "Your Calendar";
            pen.text(&t.said, &t.text, words, (width - t.said.width(words)) / 2.0, middle - 50.0, 22.0, width);
            let lines = Pen::lines(&t.note, HELLO, wide);
            pen.paragraph(&t.note, &t.grey, HELLO, (width - wide) / 2.0, middle - 22.0, 18.0, wide, lines);
            return;
        }
        let high = state.ends.get();
        let today = when::midnight(now, 0);
        let column = (edge - GUTTER) / (seen.days.len().max(2) - 1) as f64;
        for (n, day) in seen.days.iter().take(seen.days.len().saturating_sub(1)).enumerate() {
            let x = GUTTER + n as f64 * column;
            let (name, (_, number)) = (when::DAYS[when::weekday(*day)], when::leaf(*day));
            let is_today = *day == today;
            let short = if column < 110.0 { &name[..3] } else { name };
            pen.text(&t.tag, if is_today { &t.accent } else { &t.grey }, short, x + 8.0, high + 4.0, 16.0, column - 12.0);
            if is_today {
                let wide = t.said.width(&number).max(12.0) + 12.0;
                pen.round(rect(x + 4.0, high + 21.0, wide, 22.0), 11.0, &t.accent);
                pen.text(&t.said, &t.on_accent, &number, x + 4.0 + (wide - t.said.width(&number)) / 2.0, high + 21.0, 22.0, column);
            } else {
                pen.text(&t.said, &t.text, &number, x + 8.0, high + 21.0, 22.0, column);
            }
        }
        let more = seen.bars.iter().filter(|bar| bar.row >= rows()).count();
        if !seen.bars.is_empty() {
            pen.text(&t.tag, &t.grey, &if more > 0 { format!("+{more}") } else { "All day".into() }, 10.0, high + HEAD, ROW - 2.0, GUTTER - 12.0);
        }
        for (n, (area, _, hit)) in state.hits.borrow().iter().enumerate() {
            match hit {
                Hit::Event(event) => {
                    let (event, color) = &seen.events[*event];
                    self::bar(pen, t, event, *color, *area, state.touch.behind(n) != crate::touch::Behind::Nothing);
                }
                Hit::Day(_) => state.touch.draw(pen, t, n, *area, 7.0),
            }
        }
        pen.fill(rect(0.0, top - 1.0, edge, 1.0), &t.line);
    }
}

impl Grid {
    pub fn new(mtm: MainThreadMarker, wide: f64) -> Retained<Self> {
        // SAFETY: the usual way to make a view.
        let this: Retained<Self> = unsafe { msg_send![super(Self::alloc(mtm).set_ivars(GridState::default())), initWithFrame: rect(0.0, 0.0, wide, HOURS)] };
        this.setWantsLayer(true);
        Touch::watch(&this, false);
        this.registerForDraggedTypes(&NSArray::from_retained_slice(&[NSString::from_str(crate::list::DRAG)]));
        this
    }

    /// Puts the hours into a view that scrolls.
    pub fn scroll(&self) -> Retained<NSScrollView> {
        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(self.mtm()), rect(0.0, 0.0, self.frame().size.width, 100.0));
        scroll.setHasVerticalScroller(true);
        scroll.setScrollerStyle(NSScrollerStyle::Overlay);
        scroll.setDrawsBackground(false);
        scroll.setDocumentView(Some(self));
        scroll
    }

    pub fn see(&self, seen: Rc<Seen>) {
        self.ivars().seen.replace(seen);
        self.setNeedsDisplay(true);
        self.window().inspect(|window| window.invalidateCursorRectsForView(self));
    }

    /// Takes the event with this number into the hand. One that goes over midnight has no single place in a day, so it stays, and so does what a colleague does.
    fn take(&self, n: usize, event: &NSEvent) -> Option<Pull> {
        let (seen, at) = (self.ivars().seen.borrow().clone(), self.time(event)?);
        let (area, n) = *self.areas(&seen).get(n)?;
        let (own, color) = seen.events[n].clone();
        let block = *seen.blocks.get(at.0)?.iter().find(|block| block.n == n)?;
        let midnight = *seen.days.get(at.0)?;
        let is_whole = own.start >= midnight && own.end <= when::midnight(midnight, -1);
        let y = self.convertPoint_fromView(event.locationInWindow(), None).y;
        (is_whole && !own.is_veiled).then(|| Pull {
            event: own, color, day: at.0, from: block.from, till: block.till, at, now: None,
            stretches: area.size.height > 3.0 * EDGE && y > area.origin.y + area.size.height - EDGE,
        })
    }

    /// The hand has moved on.
    fn pull(&self, event: &NSEvent) {
        let state = self.ivars();
        let Some((day, minute)) = self.time(event) else { return };
        let mut fixed = None;
        if let Some(pull) = &mut *state.pull.borrow_mut() {
            // A hand that only presses shakes a little.
            if pull.now.is_none() && day == pull.at.0 && minute.abs_diff(pull.at.1) < 5 {
                return;
            }
            if pull.now.is_none() {
                state.touch.rest();
                fixed = planner::is_fixed(&pull.event);
            }
            pull.now = Some(if pull.stretches {
                (pull.day, pull.from, grid::stretched(pull.from, minute))
            } else {
                let (from, till) = grid::pulled(pull.from, pull.till, minute as i32 - pull.at.1 as i32);
                (day, from, till)
            });
        }
        if let Some(why) = fixed {
            state.pull.replace(None);
            crate::toast::warn(&why);
        }
        self.autoscroll(event);
        self.setNeedsDisplay(true);
    }

    /// The hand has let go of an event here.
    fn put(&self, event: &Event, (day, from, till): (usize, u32, u32), stretches: bool) {
        let Some(midnight) = self.ivars().seen.borrow().days.get(day).copied() else { return };
        let start = if stretches { event.start } else { when::by_clock(midnight, from) };
        planner::shift(event, start, if stretches { when::by_clock(midnight, till) } else { start + (event.end - event.start) });
    }

    pub fn stretch(&self, wide: f64) {
        self.setFrameSize(NSSize::new(wide, HOURS));
        self.setNeedsDisplay(true);
    }

    /// Brings these minutes of the day to the top.
    pub fn begin(&self, minutes: u32) {
        self.scrollPoint(NSPoint::new(0.0, (f64::from(minutes) / 60.0 * HOUR).floor()));
    }

    /// An event at a time that the person has drawn, beside where they drew it.
    fn make(&self, day: usize, from: u32, till: u32) {
        let midnight = self.ivars().seen.borrow().days.get(day).copied();
        let column = self.column();
        let area = rect(GUTTER + day as f64 * column, f64::from(from) / 60.0 * HOUR, column, f64::from(till - from) / 60.0 * HOUR);
        if let Some(midnight) = midnight {
            plan::begin_at(Wish { start: when::by_clock(midnight, from), end: when::by_clock(midnight, till), ..Wish::default() }, (area, self));
        }
    }

    /// Where the mail under the hand would stand.
    fn hover(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
        let place = crate::list::dragged(info).filter(|_| is_connected()).and_then(|_| self.moment(info.draggingLocation())).map(|(day, minute)| {
            let from = (minute / 15 * 15).min(1440 - DROPPED);
            (day, from, from + DROPPED)
        });
        if self.ivars().making.replace(place) != place {
            self.setNeedsDisplay(true);
        }
        if place.is_some() { NSDragOperation::Move } else { NSDragOperation::None }
    }

    /// The hand has let go of mail here. It has to be back before a menu can come.
    fn land(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
        let (Some(mails), Some(place)) = (crate::list::dragged(info), self.ivars().making.get()) else { return false };
        let this = MainThreadBound::new(self.retain(), self.mtm());
        DispatchQueue::main().exec_async(move || if let Some(mtm) = MainThreadMarker::new() { this.get(mtm).offer(&mails, place) });
        true
    }

    /// Mail was dropped here. Its place stays marked until the person has chosen what becomes of it.
    fn offer(&self, mails: &[u32], (day, from, till): (usize, u32, u32)) {
        self.ivars().making.set(Some((day, from, till)));
        self.setNeedsDisplay(true);
        let midnight = self.ivars().seen.borrow().days.get(day).copied();
        let wish = midnight.and_then(|midnight| plan::of_mails(mails, when::by_clock(midnight, from), when::by_clock(midnight, till)));
        if let Some(wish) = wish {
            let column = self.column();
            let area = rect(GUTTER + day as f64 * column, f64::from(from) / 60.0 * HOUR, column, f64::from(till - from) / 60.0 * HOUR);
            let menu = quick::dropped(self.mtm(), wish, (area, self.retain().into_super()));
            menu.popUpMenuPositioningItem_atLocation_inView(None, NSPoint::new(area.origin.x + 12.0, area.origin.y + area.size.height + 4.0), Some(self));
        }
        self.ivars().making.set(None);
        self.setNeedsDisplay(true);
    }

    fn column(&self) -> f64 {
        (self.bounds().size.width - GUTTER) / self.ivars().seen.borrow().blocks.len().max(1) as f64
    }

    /// Where each event stands, and which one it is. The later ones lie over the ones before.
    fn areas(&self, seen: &Seen) -> Vec<(CGRect, usize)> {
        let column = (self.bounds().size.width - GUTTER) / seen.blocks.len().max(1) as f64;
        seen.blocks.iter().enumerate().flat_map(|(day, blocks)| blocks.iter().map(move |block| {
            let (left, wide) = (GUTTER + day as f64 * column + 1.0, column - 8.0);
            let part = wide / block.spot.of.max(1) as f64;
            let (y, high) = (f64::from(block.from) / 60.0 * HOUR, f64::from(block.till - block.from) / 60.0 * HOUR);
            (rect(left + block.spot.at as f64 * part, y + 1.0, part * block.spot.over.max(1) as f64 - 2.0, high - 2.0), block.n)
        })).collect()
    }

    fn hit(&self, event: &NSEvent) -> Option<usize> {
        let at = self.convertPoint_fromView(event.locationInWindow(), None);
        self.areas(&self.ivars().seen.borrow()).iter().rposition(|(area, _)| is_in(area, at))
    }

    /// Over an event what can be done with it, and over a free hour what could stand there. When a colleague is busy says nothing about what they do, so that counts as free.
    fn offers(&self, event: &NSEvent) -> Option<Retained<NSMenu>> {
        card::close();
        let seen = self.ivars().seen.borrow().clone();
        let found = self.hit(event).and_then(|n| self.areas(&seen).get(n).map(|(_, event)| seen.events[*event].0.clone())).filter(|event| !event.is_veiled);
        if let Some(event) = found {
            return Some(quick::event(self.mtm(), &event));
        }
        let (day, minute) = self.time(event)?;
        let (from, this) = (minute / 30 * 30, self.retain());
        Some(quick::hour(self.mtm(), *seen.days.get(day)?, from, move || this.make(day, from, (from + 60).min(1440))))
    }

    /// The day and the minute under the pointer.
    fn time(&self, event: &NSEvent) -> Option<(usize, u32)> {
        self.moment(event.locationInWindow())
    }

    fn moment(&self, at: NSPoint) -> Option<(usize, u32)> {
        let at = self.convertPoint_fromView(at, None);
        let last = self.ivars().seen.borrow().blocks.len().max(1) - 1;
        (at.x >= GUTTER).then(|| ((((at.x - GUTTER) / self.column()) as usize).min(last), (at.y / HOUR * 60.0).clamp(0.0, 1439.0) as u32))
    }

    fn press(&self, n: usize) {
        let seen = self.ivars().seen.borrow().clone();
        let found = self.areas(&seen).get(n).map(|(area, event)| (*area, seen.events[*event].clone()));
        if let Some((area, (event, color))) = found {
            card::show(&event, color, area, self);
        }
    }

    fn paint(&self, pen: &Pen, t: &Theme, dirty: NSRect, seen: &Seen) {
        let (state, NSSize { width, height }) = (self.ivars(), self.bounds().size);
        pen.fill(dirty, &t.white);
        let (count, now) = (seen.blocks.len().max(1), when::now());
        let column = (width - GUTTER) / count as f64;
        for hour in 0..24_u32 {
            let y = f64::from(hour) * HOUR;
            if hour > 0 {
                pen.fill(rect(GUTTER - 6.0, y, width - GUTTER + 6.0, 1.0), &t.line);
                let words = when::at(when::by_clock(seen.days.first().copied().unwrap_or(now), hour * 60));
                // "9 AM" says as much as "9:00 AM".
                pen.text_right(&t.tag, &t.faint, &words.replace(":00 ", " "), GUTTER - 12.0, y - 8.0, 16.0);
            }
        }
        for n in 0..count {
            pen.fill(rect(GUTTER + n as f64 * column - 4.0, 0.0, 1.0, height), &t.line);
        }
        for (n, (area, event)) in self.areas(seen).into_iter().enumerate() {
            if area.origin.y > dirty.origin.y + dirty.size.height || area.origin.y + area.size.height < dirty.origin.y {
                continue;
            }
            let (event, color) = &seen.events[event];
            if state.pull.borrow().as_ref().is_some_and(|pull| pull.now.is_some() && (&pull.event.id, &pull.event.calendar) == (&event.id, &event.calendar)) {
                // Its place stays marked until the hand lets go.
                pen.round(area, 5.0, &rgba(*color, 0.1));
                continue;
            }
            block(pen, t, event, *color, area, state.touch.behind(n) != crate::touch::Behind::Nothing, now);
        }
        if let Some(Pull { event, color, now: Some((day, from, till)), stretches, .. }) = &*state.pull.borrow() {
            let midnight = seen.days.get(*day).copied().unwrap_or(now);
            let area = rect(GUTTER + *day as f64 * column + 1.0, f64::from(*from) / 60.0 * HOUR + 1.0, column - 10.0, f64::from(till - from) / 60.0 * HOUR - 2.0);
            let start = if *stretches { event.start } else { when::by_clock(midnight, *from) };
            // It says the time that it would have here.
            let there = Event { start, end: if *stretches { when::by_clock(midnight, *till) } else { start + (event.end - event.start) }, ..event.clone() };
            pen.shadowed(4.0, 14.0, &t.shade, || pen.round(area, 5.0, &t.white));
            block(pen, t, &there, *color, area, true, now);
            pen.border(area, 5.0, &account(*color, t.dark));
        }
        if let Some((start, end, title)) = GHOST.with_borrow(Clone::clone) {
            // It may go over midnight, and then it stands on two days.
            for (day, midnight) in seen.days.iter().enumerate().take(count) {
                let next = when::midnight(*midnight, -1);
                if end <= *midnight || start >= next {
                    continue;
                }
                let from = if start <= *midnight { 0.0 } else { f64::from(when::minute(start)) };
                let till = if end >= next { 1440.0 } else { f64::from(when::minute(end)) };
                let area = rect(GUTTER + day as f64 * column + 1.0, from / 60.0 * HOUR + 1.0, column - 10.0, ((till - from) / 60.0 * HOUR - 2.0).max(14.0));
                pen.round(area, 6.0, &rgba(t.accent_hex, if t.dark { 0.3 } else { 0.16 }));
                pen.border(area, 6.0, &rgba(t.accent_hex, 0.55));
                pen.round(rect(area.origin.x, area.origin.y, 3.0, area.size.height), 1.5, &t.accent);
                let (name, wide) = (if title.trim().is_empty() { "New event" } else { title.trim() }, area.size.width - 16.0);
                pen.text(&t.tag, &t.accent, name, area.origin.x + 9.0, area.origin.y + if area.size.height < 34.0 { 0.0 } else { 2.0 }, area.size.height.min(18.0), wide);
                if area.size.height >= 34.0 {
                    pen.text(&t.tag, &t.accent, &format!("{} \u{2013} {}", when::at(start), when::at(end)), area.origin.x + 9.0, area.origin.y + 18.0, 14.0, wide);
                }
            }
        }
        if let Some((day, from, till)) = state.making.get() {
            let area = rect(GUTTER + day as f64 * column + 1.0, f64::from(from) / 60.0 * HOUR + 1.0, column - 10.0, f64::from(till - from) / 60.0 * HOUR - 2.0);
            pen.round(area, 5.0, &rgba(t.accent_hex, 0.25));
            pen.border(area, 5.0, &t.accent);
            let midnight = seen.days.get(day).copied().unwrap_or(now);
            let words = format!("{} \u{2013} {}", when::at(when::by_clock(midnight, from)), when::at(when::by_clock(midnight, till)));
            pen.text(&t.tag, &t.accent, &words, area.origin.x + 8.0, area.origin.y, area.size.height.min(20.0), area.size.width - 12.0);
        }
        if let Some(day) = seen.days.windows(2).position(|day| (day[0]..day[1]).contains(&now)) {
            let (x, y) = (GUTTER + day as f64 * column, f64::from(when::minute(now)) / 60.0 * HOUR);
            pen.fill(rect(x - 3.0, y, column, 2.0), &rgb(NOW));
            pen.disc(rect(x - 8.0, y - 4.0, 10.0, 10.0), &rgb(NOW));
        }
    }
}
