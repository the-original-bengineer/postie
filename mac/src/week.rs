//! The calendar in the window with the mail: a week or a day, drawn like everything else here, and beside it whose calendars are in it.
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

use agenda::grid::{self, Bar, Block};
use agenda::work::Ask;
use agenda::{Answer, Calendar, Event, Wish};
use dispatch2::DispatchQueue;
use engine::place::Folder;
use engine::when;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSAutoresizingMaskOptions as Fit, NSEvent, NSScrollView, NSScrollerStyle, NSView, NSViewController};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize};

use crate::button::{Button, Style};
use crate::draw::{Pen, Theme, account, rect, rgb, rgba, themed};
use crate::keys::What;
use crate::mails::{Place, START};
use crate::marks::{self, About, Is};
use crate::touch::Touch;
use crate::{Window, card, plan, planner, settings, subs, with_window};

/// The line with the buttons, the one with the days, and an event over whole days, of which so many rows are shown at most.
const BAR: f64 = 52.0;
const HEAD: f64 = 48.0;
const ROW: f64 = 22.0;
const ROWS: usize = 4;
const ROWS_OF_A_DAY: usize = 12;
/// An hour, and the room for its name.
const HOUR: f64 = 48.0;
const GUTTER: f64 = 58.0;
/// The list of the calendars. In a narrow window the days have its room.
const SIDE: f64 = 216.0;
const LEAST: f64 = 780.0;
const LINE: f64 = 28.0;
const NOW: u32 = 0xea4335;

const HELLO: &str = "See your week beside your mail, look into the calendars of your colleagues, and send invites with a video call. Google asks you once in your browser. After that everything is here.";
const ABOUT_ADD: &str = "Type the email address of a colleague. You see what they share with you, which at most companies is at least when they are busy.";

#[derive(Clone)]
enum Hit {
    Event(usize),
    Day(u32),
    Show(String, String, bool),
    Drop(String, String),
    Add,
    Connect(String),
}

/// What is on the screen now.
#[derive(Default)]
struct Seen {
    /// The midnights, and the one after the last day.
    days: Vec<u32>,
    events: Vec<(Event, u32)>,
    /// For each day what stands on it. `Block::n` counts the events above.
    blocks: Vec<Vec<Block>>,
    bars: Vec<Bar>,
    calendars: Vec<Calendar>,
    /// Those whose access has ended, and those that have none yet.
    locked: Vec<String>,
    apart: Vec<String>,
}

#[derive(Default)]
pub struct State {
    scroll: OnceCell<Retained<NSScrollView>>,
    grid: OnceCell<Retained<Grid>>,
    /// Today, back, on, a day, a week, and a new event.
    bar: RefCell<Vec<Retained<Button>>>,
    help: RefCell<Vec<Retained<Button>>>,
    /// Any moment of the first day, and how many there are.
    from: Cell<u32>,
    seen: RefCell<Seen>,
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
            let all = hits.iter().enumerate().map(|(n, (area, words, hit))| {
                let press: Rc<dyn Fn()> = Rc::new(move || with_board(|board| board.press(n)));
                About { words: words.clone(), area: *area, is: if let Hit::Show(_, _, on) = hit { Is::Pick(!*on, press) } else { Is::Press(press) } }
            }).collect();
            Some(marks::all(self, all))
        }
    }
);

#[derive(Default)]
pub struct GridState {
    touch: Touch,
    /// The person draws a new event: on which day, and from which minute to which.
    making: Cell<Option<(usize, u32, u32)>>,
    /// Where the press began that this may become.
    began: Cell<Option<(usize, u32)>>,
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
                themed(|t| with_board(|board| self.paint(&pen, t, dirty, &board.ivars().seen.borrow())));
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
            if hit.is_none() && let Some((day, minute)) = self.time(event) {
                if event.clickCount() == 2 {
                    let from = minute / 30 * 30;
                    return make(day, from, from + 60);
                }
                self.ivars().began.set(Some((day, minute)));
            }
        }

        /// A pull over free hours makes an event there, by quarters.
        #[unsafe(method(mouseDragged:))]
        fn dragged(&self, event: &NSEvent) {
            let state = self.ivars();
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
            if let Some((day, from, till)) = state.making.take() {
                self.setNeedsDisplay(true);
                make(day, from, till);
            } else if let Some(n) = state.touch.up(self, self.hit(event)) {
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
            let mut all = vec![];
            with_board(|board| {
                let seen = board.ivars().seen.borrow();
                for (n, (area, event)) in self.areas(&seen).into_iter().enumerate() {
                    let press: Rc<dyn Fn()> = Rc::new(move || with_board(|board| if let Some(grid) = board.ivars().grid.get() { grid.press(n) }));
                    all.push(About { words: words(&seen.events[event].0), area, is: Is::Press(press) });
                }
            });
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
    if !SHOWN.replace(true) {
        w.panes.cover(Some(keeper), &[]);
        w.header.place();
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
    let page = subs::view();
    let mut of_mail: Vec<&NSView> = vec![&w.reader.scroll];
    of_mail.extend(page.as_deref());
    w.panes.cover(None, &of_mail);
    w.header.place();
    w.window.makeFirstResponder(Some(&w.list));
}

/// Something in the calendars is another one now.
pub fn renew() {
    with_board(Board::fill);
    if is_shown() {
        with_window(Window::tell);
    }
}

/// The time goes on, and with it the line that shows it.
pub fn tick() {
    if is_shown() {
        with_board(|board| if let Some(grid) = board.ivars().grid.get() { grid.setNeedsDisplay(true) });
    }
}

pub fn dress() {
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

fn days(count: u8) {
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

fn count() -> usize {
    if settings::with(|settings| settings.calendar_days) == 1 { 1 } else { 7 }
}

fn rows() -> usize {
    if count() == 1 { ROWS_OF_A_DAY } else { ROWS }
}

/// On which day the week begins for this Mac, 0 for a Sunday.
fn first() -> usize {
    // SAFETY: the methods and their types are those of Apple's headers.
    unsafe {
        let calendar: Retained<AnyObject> = msg_send![objc2::class!(NSCalendar), currentCalendar];
        let first: usize = msg_send![&calendar, firstWeekday];
        first.saturating_sub(1) % 7
    }
}

/// An event at a time that the person has drawn.
fn make(day: usize, from: u32, till: u32) {
    let mut midnight = None;
    with_board(|board| midnight = board.ivars().seen.borrow().days.get(day).copied());
    if let Some(midnight) = midnight {
        plan::begin(Wish { start: when::by_clock(midnight, from), end: when::by_clock(midnight, till), ..Wish::default() });
    }
}

/// An event in one line, for whoever listens.
fn words(event: &Event) -> String {
    let time = if event.whole_day { "All day".to_string() } else { format!("{} to {}", when::at(event.start), when::at(event.end)) };
    let said = match event.said { _ if event.is_mine || event.is_veiled => "", Answer::Open => ", not answered", Answer::Maybe => ", maybe", Answer::No => ", declined", Answer::Yes => "" };
    format!("{}, {time}{said}", event.title)
}

/// A colour towards black on a light ground, or towards white on a dark one, so that words in it can be read.
fn ink(hex: u32, dark: bool) -> u32 {
    let part = |shift: u32| {
        let value = hex >> shift & 255;
        (if dark { value + (255 - value) * 6 / 10 } else { value * 55 / 100 }) << shift
    };
    part(16) | part(8) | part(0)
}

/// The ground of an event, with the bar at its left, by whether the person comes.
fn ground(pen: &Pen, t: &Theme, event: &Event, hex: u32, area: CGRect, over: bool) {
    let line = account(hex, t.dark);
    pen.round(area, 5.0, &t.white);
    let strong = if over { 0.08 } else { 0.0 } + if t.dark { 0.30 } else { 0.18 };
    match event.said {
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

fn is_in(area: &CGRect, at: NSPoint) -> bool {
    (area.origin.x..area.origin.x + area.size.width).contains(&at.x) && (area.origin.y..area.origin.y + area.size.height).contains(&at.y)
}

impl Board {
    fn new(mtm: MainThreadMarker, area: NSRect) -> Retained<Self> {
        // SAFETY: the usual way to make a view, twice.
        let (this, grid): (Retained<Self>, Retained<Grid>) = unsafe {
            (
                msg_send![super(Self::alloc(mtm).set_ivars(State::default())), initWithFrame: area],
                msg_send![super(Grid::alloc(mtm).set_ivars(GridState::default())), initWithFrame: rect(0.0, 0.0, area.size.width, 24.0 * HOUR + 1.0)],
            )
        };
        this.setWantsLayer(true);
        let state = this.ivars();
        state.from.set(when::now());
        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), rect(0.0, BAR + HEAD, area.size.width, 100.0));
        scroll.setHasVerticalScroller(true);
        scroll.setScrollerStyle(NSScrollerStyle::Overlay);
        scroll.setDrawsBackground(false);
        scroll.setDocumentView(Some(&grid));
        this.addSubview(&scroll);
        Touch::watch(&this, false);
        Touch::watch(&grid, false);
        let framed = |words: &str, act: fn()| Button::new(mtm, rect(0.0, 0.0, 60.0, 28.0), None, words, "", Style::Framed, false, act);
        let bar = [
            framed("Today", || go(when::now())),
            Button::icon(mtm, (0.0, 0.0), |i| &i.back, 16.0, "Earlier", || with_board(|board| board.step(-1))),
            Button::icon(mtm, (0.0, 0.0), |i| &i.next, 16.0, "Later", || with_board(|board| board.step(1))),
            Button::new(mtm, rect(0.0, 0.0, 50.0, 28.0), None, "Day", "", Style::Quiet, false, || days(1)),
            Button::new(mtm, rect(0.0, 0.0, 50.0, 28.0), None, "Week", "", Style::Quiet, false, || days(7)),
            Button::new(mtm, rect(0.0, 0.0, 100.0, 28.0), None, "New Event", "", Style::Full, false, plan::blank),
        ];
        bar.iter().for_each(|button| this.addSubview(button));
        *state.bar.borrow_mut() = bar.into();
        state.scroll.set(scroll).ok();
        state.grid.set(grid).ok();
        this
    }

    /// Brings the working hours into sight, once.
    fn begin(&self) {
        if let (false, Some(grid)) = (self.ivars().has_begun.replace(true), self.ivars().grid.get()) {
            let hour = f64::from(settings::with(|settings| settings.day_starts)) / 60.0;
            grid.scrollPoint(NSPoint::new(0.0, ((hour - 1.0).max(0.0) * HOUR).floor()));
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
        let (state, book, count) = (self.ivars(), planner::book(), count());
        let first = if count == 7 { grid::week(state.from.get(), first()) } else { when::midnight(state.from.get(), 0) };
        let days: Vec<u32> = (0..=count as i32).map(|n| when::midnight(first, -n)).collect();
        let found: Vec<(Event, u32)> = book.seen(days[0], days[count]).into_iter().map(|(event, calendar)| (event.clone(), calendar.color)).collect();
        let is_long = |event: &Event| event.whole_day || event.end.saturating_sub(event.start) >= 86_400;
        // An event that belongs to the other kind has no time here, so it stands nowhere.
        let times = |long: bool| found.iter().map(|(event, _)| if is_long(event) == long { (event.start, event.end) } else { (0, 0) }).collect::<Vec<_>>();
        let (long, short) = (times(true), times(false));
        let accounts = planner::accounts();
        *state.seen.borrow_mut() = Seen {
            blocks: days[..count].iter().map(|day| grid::day(&short, *day)).collect(), bars: grid::bars(&long, &days),
            locked: book.accounts().into_iter().filter(|one| book.locked.contains(one)).collect(), apart: accounts.into_iter().filter(|one| !planner::is_connected(one)).collect(),
            calendars: book.calendars.clone(), events: found, days,
        };
        self.place();
        dress();
    }

    fn is_connected(&self) -> bool {
        !self.ivars().seen.borrow().calendars.is_empty()
    }

    /// Where the days end and the list of calendars begins.
    fn edge(&self) -> f64 {
        let wide = self.bounds().size.width;
        if wide < LEAST { wide } else { wide - SIDE }
    }

    /// Where the hours begin.
    fn top(&self) -> f64 {
        let rows = self.ivars().seen.borrow().bars.iter().map(|bar| bar.row + 1).max().unwrap_or(0).min(rows());
        BAR + HEAD + if rows == 0 { 0.0 } else { rows as f64 * ROW + 6.0 }
    }

    /// Every part at its place.
    fn place(&self) {
        let state = self.ivars();
        let (Some(scroll), Some(grid)) = (state.scroll.get(), state.grid.get()) else { return };
        let (NSSize { width, height }, edge, top, there) = (self.bounds().size, self.edge(), self.top(), self.is_connected());
        scroll.setFrame(rect(0.0, top, edge, (height - top).max(10.0)));
        grid.setFrameSize(NSSize::new(edge, 24.0 * HOUR + 1.0));
        scroll.setHidden(!there);
        let bar = state.bar.borrow();
        if let [today, back, on, day, week, new] = &**bar {
            let y = (BAR - 28.0) / 2.0;
            let sized = |button: &Button, x: f64| button.setFrame(rect(x, y, button.room(), 28.0));
            sized(today, 16.0);
            let after = 16.0 + today.room();
            back.setFrameOrigin(NSPoint::new(after + 6.0, y - 1.0));
            on.setFrameOrigin(NSPoint::new(after + 34.0, y - 1.0));
            sized(new, width - 16.0 - new.room());
            sized(week, width - 28.0 - new.room() - week.room());
            sized(day, width - 30.0 - new.room() - week.room() - day.room());
            day.is_on(count() == 1);
            week.is_on(count() == 7);
            bar.iter().for_each(|button| button.setHidden(!there));
        }
        self.offer(there, width, height);
        self.aim();
        self.setNeedsDisplay(true);
    }

    /// The buttons that connect a calendar, while there is none.
    fn offer(&self, there: bool, width: f64, height: f64) {
        let mut help = self.ivars().help.borrow_mut();
        help.drain(..).for_each(|button| button.removeFromSuperview());
        if there {
            return;
        }
        let accounts = self.ivars().seen.borrow().apart.clone();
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

    /// Everything that can be pressed here, with where it is.
    fn aim(&self) {
        let (state, seen, mut hits) = (self.ivars(), self.ivars().seen.borrow(), vec![]);
        if seen.calendars.is_empty() {
            return drop(state.hits.replace(hits));
        }
        let edge = self.edge();
        let column = (edge - GUTTER) / (seen.days.len().max(2) - 1) as f64;
        if seen.days.len() > 2 {
            for (n, day) in seen.days[..seen.days.len() - 1].iter().enumerate() {
                hits.push((rect(GUTTER + n as f64 * column + 2.0, BAR + 2.0, column - 4.0, HEAD - 4.0), when::on_which_day(*day, when::now()), Hit::Day(*day)));
            }
        }
        for bar in seen.bars.iter().filter(|bar| bar.row < rows()) {
            let area = rect(GUTTER + bar.first as f64 * column + 1.0, BAR + HEAD + bar.row as f64 * ROW, (bar.last - bar.first + 1) as f64 * column - 4.0, ROW - 2.0);
            hits.push((area, words(&seen.events[bar.n].0), Hit::Event(bar.n)));
        }
        if self.bounds().size.width > edge {
            let (left, wide, mut y) = (edge + 8.0, SIDE - 16.0, BAR + 8.0);
            let mut account = "";
            for one in &seen.calendars {
                if one.account != account {
                    y += if account.is_empty() { 0.0 } else { 14.0 };
                    account = &one.account;
                    y += LINE - 4.0;
                    if seen.locked.contains(&one.account) {
                        hits.push((rect(left, y, wide, LINE), format!("Connect {account} again"), Hit::Connect(account.into())));
                        y += LINE;
                    }
                }
                if one.is_guest {
                    hits.push((rect(left + wide - 26.0, y + 2.0, 24.0, LINE - 4.0), format!("Remove {}", one.name), Hit::Drop(one.account.clone(), one.id.clone())));
                }
                hits.push((rect(left, y, wide - if one.is_guest { 28.0 } else { 0.0 }, LINE), one.name.clone(), Hit::Show(one.account.clone(), one.id.clone(), !one.shown)));
                y += LINE;
            }
            hits.push((rect(left, y + 8.0, wide, LINE), "Add a Colleague\u{2019}s Calendar".into(), Hit::Add));
            y += LINE + 20.0;
            for address in &seen.apart {
                hits.push((rect(left, y, wide, LINE), format!("Connect {address}"), Hit::Connect(address.clone())));
                y += LINE;
            }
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
            Hit::Day(day) => {
                self.ivars().from.set(day);
                days(1);
            }
            Hit::Show(account, id, on) => planner::ask(Ask::Show { account, id, on }),
            Hit::Drop(account, address) => planner::ask(Ask::Drop { account, address }),
            Hit::Connect(address) => planner::connect(&address),
            Hit::Add => add(),
        }
    }

    fn paint(&self, pen: &Pen, t: &Theme) {
        let (state, NSSize { width, height }) = (self.ivars(), self.bounds().size);
        pen.fill(self.bounds(), &t.white);
        let (seen, edge, top, now) = (state.seen.borrow(), self.edge(), self.top(), when::now());
        if seen.calendars.is_empty() {
            let (wide, middle) = (420.0_f64.min(width - 60.0), height / 2.0);
            pen.icon(&t.icons.today, (width - 40.0) / 2.0, middle - 100.0, 40.0, &t.grey);
            let words = "Your Calendar";
            pen.text(&t.said, &t.text, words, (width - t.said.width(words)) / 2.0, middle - 50.0, 22.0, width);
            let lines = Pen::lines(&t.note, HELLO, wide);
            pen.paragraph(&t.note, &t.grey, HELLO, (width - wide) / 2.0, middle - 22.0, 18.0, wide, lines);
            return;
        }
        let bar = state.bar.borrow();
        if let [_, _, on, day, ..] = &**bar {
            let (left, right) = (on.frame().origin.x + 38.0, day.frame().origin.x - 10.0);
            pen.text(&t.said, &t.text, &self.title(), left, 0.0, BAR, (right - left).max(0.0));
        }
        let today = when::midnight(now, 0);
        let column = (edge - GUTTER) / (seen.days.len().max(2) - 1) as f64;
        for (n, day) in seen.days.iter().take(seen.days.len().saturating_sub(1)).enumerate() {
            let x = GUTTER + n as f64 * column;
            let (name, (_, number)) = (when::DAYS[when::weekday(*day)], when::leaf(*day));
            let is_today = *day == today;
            let short = if column < 110.0 { &name[..3] } else { name };
            pen.text(&t.tag, if is_today { &t.accent } else { &t.grey }, short, x + 8.0, BAR + 4.0, 16.0, column - 12.0);
            if is_today {
                let wide = t.said.width(&number).max(12.0) + 12.0;
                pen.round(rect(x + 4.0, BAR + 21.0, wide, 22.0), 11.0, &t.accent);
                pen.text(&t.said, &t.on_accent, &number, x + 4.0 + (wide - t.said.width(&number)) / 2.0, BAR + 21.0, 22.0, column);
            } else {
                pen.text(&t.said, &t.text, &number, x + 8.0, BAR + 21.0, 22.0, column);
            }
        }
        let more = seen.bars.iter().filter(|bar| bar.row >= rows()).count();
        if !seen.bars.is_empty() {
            pen.text(&t.tag, &t.grey, &if more > 0 { format!("+{more}") } else { "All day".into() }, 10.0, BAR + HEAD, ROW - 2.0, GUTTER - 12.0);
        }
        for (n, (area, words, hit)) in state.hits.borrow().iter().enumerate() {
            let (x, y, wide, high) = (area.origin.x, area.origin.y, area.size.width, area.size.height);
            let over = state.touch.behind(n) != crate::touch::Behind::Nothing;
            if !matches!(hit, Hit::Event(_)) {
                state.touch.draw(pen, t, n, *area, 7.0);
            }
            match hit {
                Hit::Event(n) => {
                    let (event, color) = &seen.events[*n];
                    ground(pen, t, event, *color, *area, over);
                    pen.text(&t.time, &rgb(ink(*color, t.dark)), &event.title, x + 9.0, y, high, wide - 14.0);
                }
                Hit::Day(_) => {}
                Hit::Show(account, id, _) => if let Some(one) = seen.calendars.iter().find(|one| one.account == *account && one.id == *id) {
                    let color = crate::draw::account(one.color, t.dark);
                    let tick = rect(x + 8.0, y + 7.0, 14.0, 14.0);
                    if one.shown {
                        pen.round(tick, 4.0, &color);
                        pen.icon(&t.icons.check, x + 10.0, y + 9.0, 10.0, &t.white);
                    } else {
                        pen.border(tick, 4.0, &color);
                    }
                    let grey = !one.shown || !one.trouble.is_empty();
                    pen.text(&t.side, if grey { &t.grey } else { &t.text }, words, x + 30.0, y, high, wide - 36.0);
                },
                Hit::Drop(..) => if over {
                    pen.icon(&t.icons.close, x + 6.0, y + 6.0, 12.0, &t.grey);
                },
                Hit::Add => {
                    pen.icon(&t.icons.plus, x + 7.0, y + 6.0, 16.0, &t.accent);
                    pen.text(&t.side, &t.accent, words, x + 30.0, y, high, wide - 34.0);
                }
                Hit::Connect(_) => _ = pen.text(&t.side, &t.accent, words, x + 8.0, y, high, wide - 14.0),
            }
        }
        // The address over the calendars of each account.
        let mut account = "";
        for (area, _, hit) in state.hits.borrow().iter() {
            let (Hit::Show(one, ..) | Hit::Connect(one)) = hit else { continue };
            if *one != account && let Some(known) = seen.calendars.iter().find(|own| own.account == *one) {
                account = &known.account;
                pen.text(&t.tag, &t.grey, account, area.origin.x + 8.0, area.origin.y - LINE + 4.0, LINE - 4.0, SIDE - 32.0);
            }
        }
        if width > edge {
            pen.fill(rect(edge, BAR, 1.0, height - BAR), &t.line);
        }
        pen.fill(rect(0.0, top - 1.0, edge, 1.0), &t.line);
    }
}

fn add() {
    let Some(account) = planner::book().accounts().into_iter().next() else { return };
    crate::prompt_with(ABOUT_ADD, "Add a colleague\u{2019}s calendar", "", "Add", move |address| {
        if engine::compose::is_address(&address) {
            planner::ask(Ask::Add { account: account.clone(), address });
        } else {
            let words = format!("{address} is no email address");
            DispatchQueue::main().exec_async(move || crate::toast::warn(&words));
        }
    });
}

impl Grid {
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
        let mut hit = None;
        with_board(|board| hit = self.areas(&board.ivars().seen.borrow()).iter().rposition(|(area, _)| is_in(area, at)));
        hit
    }

    /// The day and the minute under the pointer.
    fn time(&self, event: &NSEvent) -> Option<(usize, u32)> {
        let at = self.convertPoint_fromView(event.locationInWindow(), None);
        let column = (self.bounds().size.width - GUTTER) / count() as f64;
        (at.x >= GUTTER).then(|| ((((at.x - GUTTER) / column) as usize).min(count() - 1), (at.y / HOUR * 60.0).clamp(0.0, 1439.0) as u32))
    }

    fn press(&self, n: usize) {
        let mut found = None;
        with_board(|board| {
            let seen = board.ivars().seen.borrow();
            found = self.areas(&seen).get(n).map(|(area, event)| (*area, seen.events[*event].clone()));
        });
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
            ground(pen, t, event, *color, area, state.touch.behind(n) != crate::touch::Behind::Nothing);
            let (x, y, wide, high) = (area.origin.x + 9.0, area.origin.y, area.size.width - 13.0, area.size.height);
            let ink = if event.said == Answer::No || event.end < now { rgba(ink(*color, t.dark), 0.65) } else { rgb(ink(*color, t.dark)) };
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
