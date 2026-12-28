//! The brief: how the day stands, what comes next and who waits, on a sheet of glass over the light of the hour. The sun stands where the day is now. Whoever
//! drags it along its way sees the rest of the day under it, in the weather of that hour.
//!
//! Everything here is read from this Mac. Only when the person has turned it on does Claude prepare the next meeting (`agent::brief`).
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use agenda::Event;
use agenda::wrap::{self, Week};
use agenda::day::{self, Day, Done, Waits};
use agenda::sky::{self, Sky, Sun, Way, mix};
use agenda::weather::{Air, CREDIT, hand};
use agent::brief::{self as notes, Brief, Fact, Meeting};
use agent::promises::{self, Promise};
use dispatch2::DispatchQueue;
use engine::firms;
use engine::pace::{self, Pace};
use engine::place::Folder;
use engine::when;
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAutoresizingMaskOptions as Fit, NSCursor, NSEvent, NSGlassEffectView, NSPopover, NSPopoverBehavior, NSScrollView, NSScrollerStyle, NSView, NSViewController, NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState,
    NSVisualEffectView, NSWorkspace,
};
use objc2_core_foundation::{CGPoint, CGRect};
use objc2_core_graphics::{CGColorSpace, CGContext, CGGradient, CGGradientDrawingOptions, CGLineJoin, CGPath};
use objc2_foundation::{NSArray, NSPoint, NSRect, NSRectEdge, NSRunLoop, NSRunLoopCommonModes, NSSize, NSString, NSURL};
use objc2_quartz_core::{CADisplayLink, CAGradientLayer, CALayer};

use crate::button::{Button, Style};
use crate::composer::{self, Start};
use crate::draw::{Font, Pen, rect, rgb, rgba, themed};
use crate::forms::{Form, Page};
use crate::keys::What;
use crate::mails::{Last, Place, START, Told, Worked};
use crate::marks::{self, About, Is};
use crate::sky::{Heaven, SUN, Shape, changed, colour, glint, radial};
use crate::touch::{come, fade, is_still, slide};
use crate::{Window, air, calls, claude, client, glass, meeting, missed, planner, settings, toast, weather, week, with_mails, with_window};

/// Around the words on the sky, and around the sheet of glass.
const LEFT: f64 = 40.0;
const RIGHT: f64 = 52.0;
const AROUND: f64 = 16.0;
const ROUND: f64 = 30.0;
/// Inside the sheet, and between its two halves. Under so much width they stand under each other.
const PAD: f64 = 34.0;
const GAP: f64 = 68.0;
const TWO: f64 = 820.0;
/// The sun rises so far over the ends of its way in a window that is high enough, and at least so far.
const HIGH: (f64, f64) = (210.0, 58.0);
/// The first line stands beside the toolbar, and in a window without the sidebar under it, because the buttons are at the left then.
const TOP: f64 = 26.0;
/// Between the words and the highest place of the sun, and between the ends of its way and the sheet.
const OVER: f64 = 40.0;
const UNDER: f64 = 48.0;
/// In a page that is lower than this the words are smaller and the sun comes nearer to them, so that the sheet gets the room.
const LOW: f64 = 830.0;
const NEARER: f64 = 26.0;
/// The sheet needs so much height for a meeting and four who wait.
const NEEDS: f64 = 452.0;
/// How near to a meeting the sun has to be let go to stand at it, in seconds.
const NEAR: u32 = 900;
/// So many who wait are shown.
const ROWS: usize = 4;
/// And so many promises.
const PROMISED: usize = 4;
/// So many clients who have gone quiet. More at once would be a list and no news.
const MISSED: usize = 2;
/// Claude prepares the next meeting so long before it, also when nobody looks.
const AHEAD: u32 = 45 * 60;

/// The colours of the sheet.
#[derive(Clone, Copy)]
pub struct Look {
    pub dark: bool,
    pub ink: u32,
    pub grey: u32,
    pub line: (u32, f64),
    pub soft: (u32, f64),
    pub link: u32,
    pub good: (u32, u32, f64),
    pub open: (u32, u32, f64),
}

impl Look {
    pub fn now() -> Self {
        Self::of(themed(|t| t.dark))
    }

    pub fn of(dark: bool) -> Self {
        if dark {
            Self { dark, ink: 0xf5f5f8, grey: 0xb9bdd0, line: (0xffffff, 0.13), soft: (0xffffff, 0.1), link: 0xa3c5ff, good: (0x7fdcb0, 0x5ad296, 0.18), open: (0xffd09a, 0xffa046, 0.2) }
        } else {
            Self { dark, ink: 0x1c1a1e, grey: 0x5a5760, line: (0x321c0e, 0.12), soft: (0xffffff, 0.6), link: 0x1b52b4, good: (0x136246, 0x1f7a5c, 0.15), open: (0x8a3d00, 0xf5861f, 0.2) }
        }
    }
}

pub struct Fonts {
    pub date: Font,
    hello: Vec<(f64, Font)>,
    pub words: Font,
    pub stop: Font,
    pub time: Font,
    pub title: Font,
    pub lesser: Font,
    pub head: Font,
    pub people: Font,
    pub fact: Font,
    pub plain: Font,
    pub strong: Font,
    pub small: Font,
    pub button: Font,
    pub letter: Font,
    pub heat: Font,
}

impl Fonts {
    fn new() -> Self {
        let (plain, medium, semibold, bold) = (0.0, 0.23, 0.3, 0.4);
        let font = Font::system;
        Self {
            date: font(13.0, semibold, 0.0), hello: [64.0, 54.0, 44.0, 36.0, 28.0].map(|size| (size, font(size, bold, size * -0.036))).into(), words: font(19.0, plain, -0.15),
            stop: font(14.0, semibold, -0.07), time: font(12.5, plain, 0.0), title: font(34.0, bold, -1.0), lesser: font(25.0, bold, -0.6), head: font(20.0, bold, -0.4), people: font(14.0, plain, 0.0),
            fact: font(15.0, plain, -0.07), plain: font(13.0, plain, 0.0), strong: font(13.0, medium, 0.0), small: font(12.0, plain, 0.0), button: font(15.0, semibold, 0.0), letter: font(16.0, semibold, 0.0), heat: font(36.0, semibold, -1.4),
        }
    }

    /// The largest greeting that fits a page of this size, and how high its line is.
    fn hello(&self, text: &str, page: NSSize) -> (&Font, f64) {
        let (wide, most) = (page.width - 2.0 * LEFT, if page.height < LOW { 44.0 } else { 64.0 });
        let (size, font) = self.hello.iter().find(|(size, font)| *size <= most && font.width(text) <= wide).unwrap_or(&self.hello[self.hello.len() - 1]);
        (font, size * 1.04)
    }
}

pub fn with_fonts<R>(f: impl FnOnce(&Fonts) -> R) -> R {
    thread_local! { static FONTS: OnceCell<Fonts> = const { OnceCell::new() } }
    FONTS.with(|fonts| f(fonts.get_or_init(Fonts::new)))
}

/// The sun rolls along its way.
#[derive(Clone, Copy)]
struct Roll {
    from: f64,
    to: f64,
    since: Instant,
    seconds: f64,
}

/// The person holds the page at this place, and has moved since or not.
#[derive(Clone, Copy)]
struct Held {
    at: NSPoint,
    stop: Option<usize>,
    drags: bool,
}

/// The glass of the sheet, the light on it, and the page with the words.
struct Sheet {
    glass: Retained<NSView>,
    /// Its y axis points down.
    root: Retained<CALayer>,
    fill: Retained<CAGradientLayer>,
    through: Retained<CAGradientLayer>,
    edge: Retained<CAGradientLayer>,
    storm: Retained<CALayer>,
    page: Retained<Page>,
}

#[derive(Default)]
pub struct State {
    heaven: OnceCell<Retained<Heaven>>,
    over: OnceCell<Retained<Over>>,
    sheet: OnceCell<Sheet>,
    sun: OnceCell<Retained<Disc>>,
    back: OnceCell<Retained<Button>>,
    day: RefCell<Day>,
    sky: Cell<Sky>,
    way: Cell<Way>,
    /// What floats over the sky at the left and at the right takes so much of the page.
    edges: Cell<(f64, f64)>,
    /// Where the greeting begins, and how wide the words may be.
    words: Cell<CGRect>,
    /// The moment that the person looks at, if that is not now.
    seen: Cell<Option<u32>>,
    roll: Cell<Option<Roll>>,
    link: RefCell<Option<Retained<CADisplayLink>>>,
    held: Cell<Option<Held>>,
    /// The meeting that stands on the sheet, by its key.
    about: RefCell<String>,
    waits: RefCell<Vec<Told>>,
    total: Cell<usize>,
    owes: RefCell<Option<Told>>,
    /// What the person has promised and not kept, and what they got done today.
    promises: RefCell<Vec<Promise>>,
    /// What they have ticked off in the last days, and when.
    kept: RefCell<Vec<(u32, String)>>,
    done: RefCell<Done>,
    /// The newest mail with the people of a meeting, by the key of the meeting.
    last: RefCell<HashMap<String, Option<Last>>>,
    /// The draft that is unfolded, by the mail that it answers.
    unfolded: Cell<Option<u32>>,
    /// What was ticked off just now and still stands there with its tick, and since when.
    ticked: RefCell<Vec<(Key, Instant)>>,
    glints: Cell<bool>,
    /// The person wants to see their week, also when it is not over yet. How it went, and how soon they answered in it and in the one before.
    weekly: Cell<bool>,
    week: RefCell<Week>,
    paces: Cell<(Pace, Pace)>,
}

define_class!(
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "PostieBrief"]
    #[ivars = State]
    pub struct Board;

    impl Board {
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

        /// The toolbar may have come or gone.
        #[unsafe(method(layout))]
        fn layout(&self) {
            // SAFETY: the method takes nothing and gives nothing back.
            let () = unsafe { msg_send![super(self), layout] };
            self.place();
        }

        /// The next frame of the sun that rolls.
        #[unsafe(method(step:))]
        fn step(&self, _link: &CADisplayLink) {
            let state = self.ivars();
            if state.roll.get().is_none_or(|roll| roll.since.elapsed().as_secs_f64() >= roll.seconds) {
                state.roll.set(None);
                if let Some(link) = state.link.take() {
                    link.invalidate();
                }
            }
            self.paint(0.0);
        }
    }
);

define_class!(
    /// The words on the sky and the way of the sun, with the meetings along it.
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "PostieBriefWords"]
    #[ivars = ()]
    struct Over;

    impl Over {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn takes_keys(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            if let Some(pen) = Pen::current() {
                with_board(|board| board.draw(&pen));
            }
        }

        #[unsafe(method(mouseDown:))]
        fn down(&self, event: &NSEvent) {
            self.window().inspect(|window| _ = window.makeFirstResponder(Some(self)));
            let at = self.convertPoint_fromView(event.locationInWindow(), None);
            with_board(|board| board.hold(at));
        }

        #[unsafe(method(mouseDragged:))]
        fn dragged(&self, event: &NSEvent) {
            let at = self.convertPoint_fromView(event.locationInWindow(), None);
            with_board(|board| board.drag(at));
        }

        #[unsafe(method(mouseUp:))]
        fn up(&self, _event: &NSEvent) {
            with_board(Board::let_go);
        }

        #[unsafe(method(resetCursorRects))]
        fn cursors(&self) {
            with_board(|board| {
                let (x, y) = board.sun_at();
                self.addCursorRect_cursor(rect(x - 34.0, y - 34.0, 68.0, 68.0), &NSCursor::openHandCursor());
                for (area, _) in board.stops() {
                    self.addCursorRect_cursor(area, &NSCursor::pointingHandCursor());
                }
            });
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            let mut taken = false;
            with_board(|board| taken = board.key(event));
            if !taken && !crate::keys::down(event) {
                // SAFETY: hands a key we do not use to the class above.
                let () = unsafe { msg_send![super(self), keyDown: event] };
            }
        }

        #[unsafe(method_id(accessibilityChildren))]
        fn children(&self) -> Option<Retained<NSArray>> {
            let mut all = vec![];
            with_board(|board| all = board.marks());
            Some(marks::all(self, all))
        }
    }
);

define_class!(
    /// The sun over all of it, or the moon.
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "PostieSun"]
    #[ivars = ()]
    struct Disc;

    impl Disc {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        /// The page under it hears where it is taken.
        #[unsafe(method_id(hitTest:))]
        fn hit(&self, _at: NSPoint) -> Option<Retained<NSView>> {
            None
        }

        #[unsafe(method(isAccessibilityElement))]
        fn is_element(&self) -> bool {
            false
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            if let Some(pen) = Pen::current() {
                with_board(|board| crate::sky::sun(&pen, &board.ivars().sky.get(), if board.ivars().held.get().is_some_and(|held| held.drags) { 1.0 } else { 0.0 }));
            }
        }
    }
);

thread_local! {
    static BOARD: OnceCell<(Retained<NSViewController>, Retained<Board>)> = const { OnceCell::new() };
    static SHOWN: Cell<bool> = const { Cell::new(false) };
    /// Counts what is looked up for the page, so that an old answer changes nothing.
    static TURN: Cell<u32> = const { Cell::new(0) };
    static WEATHER: RefCell<Option<Retained<NSPopover>>> = const { RefCell::new(None) };
    /// Trial only: it is this late.
    static EVENING: Cell<Option<u32>> = const { Cell::new(None) };
}

/// Trial only: it is Friday afternoon of this week, or now again.
pub fn pretend_friday(on: bool) {
    let monday = wrap::begins(when::now());
    EVENING.set(on.then(|| when::by_clock(when::midnight(monday, -4), 18 * 60 + 10)));
    renew();
}

/// Trial only: work is over, or goes on.
pub fn pretend(is_evening: bool) {
    let now = when::now();
    EVENING.set(is_evening.then(|| when::by_clock(now, 19 * 60 + 10)));
    renew();
}

/// Trial only: a click on these words of the sheet.
pub fn press(words: &str) {
    with_board(|board| _ = board.ivars().sheet.get().inspect(|sheet| sheet.page.choose(words)));
}

pub fn is_shown() -> bool {
    SHOWN.get()
}

/// The sky of the brief is there, and so dark that only light signs are seen on it.
pub fn is_night() -> bool {
    let mut is_pale = false;
    with_board(|board| is_pale = board.ivars().sky.get().is_pale);
    is_shown() && is_pale
}

fn with_board(f: impl FnOnce(&Board)) {
    let board = BOARD.with(|board| board.get().map(|(_, board)| board.clone()));
    if let Some(board) = board {
        f(&board);
    }
}

pub fn toggle() {
    if is_shown() { close() } else { open() }
}

pub fn open() {
    with_window(|w| {
        w.window.makeKeyAndOrderFront(None);
        show(w);
    });
}

pub fn close() {
    with_window(|w| {
        hide(w);
        // What was there before comes back, and that can be the calendar.
        if w.place().folder == Folder::Calendar {
            week::show(w);
        }
    });
}

/// Away from the brief to the mail, also when the calendar lies under it.
pub fn to_mail() {
    with_window(|w| if w.place().folder == Folder::Calendar { w.places.choose(START) } else { hide(w) });
}

fn show(w: &Window) {
    if SHOWN.get() {
        return;
    }
    let mtm = w.window.mtm();
    // A mail that lies over the list would lie over this too.
    w.back_to_list();
    week::hide(w);
    crate::stead::narrow(w);
    let keeper = BOARD.with(|board| {
        board.get_or_init(|| {
            let size = w.window.frame().size;
            let board = Board::new(mtm, rect(0.0, 0.0, size.width.max(600.0), size.height));
            let keeper = NSViewController::new(mtm);
            keeper.setView(&board);
            (keeper, board)
        }).0.clone()
    });
    SHOWN.set(true);
    w.panes.fill(keeper);
    w.header.place();
    with_board(|board| {
        board.ivars().seen.set(None);
        board.ivars().unfolded.set(None);
        board.renew();
        board.place();
        come(board);
        if let Some(sheet) = board.ivars().sheet.get() {
            let to = sheet.glass.frame().origin;
            slide(&sheet.glass, NSPoint::new(to.x, to.y + 46.0), 0.6);
        }
        let day = board.ivars().day.borrow().clone();
        if day.now > day.from {
            board.roll(f64::from(day.from), f64::from(day.now), 1.9);
        }
        w.window.makeFirstResponder(board.ivars().over.get().map(|over| &****over));
    });
    weather::look();
    weathered();
}

/// Takes the brief away. What comes in its place is up to whoever does this.
pub fn hide(w: &Window) {
    if !SHOWN.replace(false) {
        return;
    }
    close_weather();
    with_board(|board| {
        board.ivars().weekly.set(false);
        board.ivars().roll.set(None);
        if let Some(link) = board.ivars().link.take() {
            link.invalidate();
        }
    });
    let page = crate::stead::view();
    let mut of_mail: Vec<&NSView> = vec![&w.reader.scroll];
    of_mail.extend(page.as_deref());
    w.panes.cover(None, &of_mail);
    air::back();
    w.header.weather(None);
    w.header.place();
    w.window.makeFirstResponder(Some(&w.list));
    // A page that takes the place of the list and the mail made room for this.
    crate::stead::renew();
}

/// The sidebar stands somewhere else now, or it has come or gone.
pub fn moved() {
    fn look() {
        with_board(|board| if is_shown() && board.edges() != board.ivars().edges.get() { board.place() });
    }
    if is_shown() {
        look();
        // How much room is left macOS says only after this.
        DispatchQueue::main().exec_async(look);
    }
}

/// Something in the mail or in the calendars is another one now. While mail pours in that is so several times a second, and one look is enough.
pub fn renew() {
    thread_local! { static SOON: Cell<bool> = const { Cell::new(false) } }
    if is_shown() && !SOON.replace(true) {
        crate::later(700, || {
            SOON.set(false);
            if is_shown() {
                with_board(|board| if board.ivars().held.get().is_none() { board.renew() });
            }
        });
    }
}

/// How the sky looks at this moment, with the weather as far as it is known.
pub fn sky_at(time: u32) -> Sky {
    let now = weather::now();
    let air = now.as_ref().map_or(Air { cloud: 0.12, ..Air::default() }, |now| now.air(time));
    let sun = now.as_ref().and_then(|now| now.sun(time)).unwrap_or_else(|| (when::by_clock(time, 7 * 60), when::by_clock(time, 18 * 60 + 30)));
    Sky::at(time, Sun { up: sun.0, down: sun.1 }, air, themed(|t| t.dark))
}

/// The weather is another one, or nobody wants it any more.
pub fn weathered() {
    crate::air::renew();
    if !is_shown() {
        return;
    }
    with_board(|board| {
        board.paint(1.2);
        board.chip();
    });
    renew_weather();
}

/// Claude has found out something about a meeting.
pub fn prepared() {
    if is_shown() {
        with_board(|board| board.fill(true));
    }
    meeting::prepared();
}

/// Other clients are quiet now.
pub fn missed() {
    if is_shown() {
        with_board(Board::glide);
    }
}

pub fn dress() {
    if is_shown() {
        with_board(|board| {
            board.paint(0.0);
            board.fill(false);
        });
    }
}

/// The ring fills and gets its tick in so many seconds, and the row stays for a moment longer before it goes.
const TICK: f64 = 0.24;
const STAYS: u64 = 430;

/// Which promise it is: the mail or the call that it is in, and which one there.
type Key = (promises::Place, usize);

/// The person has done what they promised.
fn keep(one: &Promise) {
    let key = (one.place, one.n);
    let mut is_ticked = false;
    with_board(|board| is_ticked = board.ivars().ticked.borrow().iter().any(|one| one.0 == key));
    if is_ticked {
        return;
    }
    match promises::done(&dir(), one, when::now()) {
        Ok(before) => {
            with_board(|board| {
                board.ivars().ticked.borrow_mut().push((key, Instant::now()));
                board.ivars().kept.borrow_mut().push((when::now(), one.words.clone()));
                board.ivars().sheet.get().inspect(|sheet| sheet.page.beat(Duration::from_secs_f64(TICK + 0.05)));
            });
            told_of("Marked as done", before);
            crate::later(STAYS, move || with_board(|board| board.leave(key, None)));
        }
        Err(trouble) => toast::warn(&format!("That could not be saved: {trouble}")),
    }
}

fn put_off(one: &Promise) {
    let (key, tomorrow) = ((one.place, one.n), when::midnight(when::now(), -1));
    match promises::put_off(&dir(), one, tomorrow) {
        Ok(before) => {
            told_of("Comes back tomorrow", before);
            // The button that was pressed goes away with what it did.
            DispatchQueue::main().exec_async(move || with_board(|board| board.leave(key, Some(tomorrow))));
        }
        Err(trouble) => toast::warn(&format!("That could not be saved: {trouble}")),
    }
}

fn told_of(words: &str, before: promises::Before) {
    // Whatever was looked up before this knows nothing of it.
    TURN.set(TURN.get() + 1);
    toast::show(words, Some(("Undo", Box::new(move || {
        _ = promises::restore(&dir(), &before);
        if matches!(before, promises::Before::Call(..)) {
            calls::renew();
        }
        with_board(|board| {
            board.ivars().ticked.take();
            board.renew();
        });
    }))), 6.0);
}

/// Once a day, when work is over and the person still sits here, a word about how it went.
fn offer_the_end() {
    let (on, last) = settings::with(|settings| (settings.wraps_up, settings.wrapped));
    let now = when::now();
    let day = when::midnight(now, 0);
    if !on || last == day || is_shown() || !crate::in_sight() || !crate::has_accounts() {
        return;
    }
    let today = today();
    let is_week = wrap::is_over(&today);
    if is_week || today.is_over() {
        settings::change(|settings| settings.wrapped = day);
        toast::show(if is_week { "Your week is over. Here is how it went." } else { "Your day is over. Here is how it went." }, Some(("Show", Box::new(open))), 15.0);
    }
}

/// Each half minute.
pub fn tick() {
    offer_the_end();
    prepare_soon();
    crate::air::renew();
    if is_shown() {
        weather::look();
        with_board(|board| if board.ivars().held.get().is_none() { board.renew() });
    }
}

/// While the brief is in front, no key may do something to a mail that nobody sees. Says whether this one ends here.
pub fn takes(what: What) -> bool {
    if !is_shown() || crate::reader::front().is_some() {
        return false;
    }
    if what == What::Back {
        let mut peeks = false;
        with_board(|board| {
            peeks = board.ivars().seen.get().is_some();
            if peeks {
                board.to_now();
            }
        });
        if !peeks {
            close();
        }
    }
    matches!(what, What::Deed(_) | What::Important(_) | What::Open | What::Back | What::Step(_) | What::Leaf(_) | What::Page(_) | What::Hit(_) | What::Toggle | What::Select(_) | What::None)
}

/// The first name of the person, as they sign their mail.
pub fn own_name() -> String {
    day::first(&whole_name()).to_string()
}

/// What the person can be called on a page: as they write their mail, and as this Mac knows them.
pub fn own_names() -> Vec<String> {
    vec![whole_name(), full_name()]
}

fn full_name() -> String {
    // SAFETY: the function gives a string that belongs to nobody, and it is not kept.
    let full: Retained<NSString> = unsafe { unsafe extern "C" { fn NSFullUserName() -> *mut NSString; } Retained::retain(NSFullUserName()) }.unwrap_or_default();
    full.to_string()
}

fn whole_name() -> String {
    let mut address = String::new();
    with_mails(|mails| address = mails.accounts.borrow().first().map(|own| own.address.clone()).unwrap_or_default());
    let name = settings::with(|settings| settings.sender(&address));
    if name.is_empty() { full_name() } else { name }
}

/// "Good evening, Ana".
pub fn hello() -> String {
    Day { now: when::now(), ..Day::default() }.hello(&own_name())
}

/// "8:42 am" today, and the day before that.
pub fn said_at(date: u32) -> String {
    let now = when::now();
    if date >= when::midnight(now, 0) { hand(date) } else if date >= when::midnight(now, 1) { "yesterday".into() } else { when::in_list(date, now) }
}

/// What Claude gets of a meeting, and what names it here.
pub fn meeting_of(event: &Event) -> Meeting {
    Meeting {
        key: notes::key(&event.id, event.start), title: event.title.clone(), start: event.start, end: event.end, place: day::place(event), about: event.about.clone(),
        guests: day::people(event).iter().map(|guest| (guest.name.clone(), guest.address.clone())).collect(),
    }
}

pub fn dir() -> std::path::PathBuf {
    let mut dir = std::path::PathBuf::new();
    with_mails(|mails| dir = mails.dir().into());
    dir
}

/// The calendar of today and tomorrow, as the brief sees it.
pub fn today() -> Day {
    let (now, book) = (EVENING.get().unwrap_or_else(when::now), planner::book());
    let hours = settings::with(|settings| (settings.day_starts, settings.day_ends));
    let events = book.next(when::midnight(now, 0), when::midnight(now, -2)).into_iter().map(planner::named).collect();
    Day::new(now, hours, events, !book.calendars.is_empty())
}

/// How the week goes, as far as the calendars of the person know it.
fn this_week(now: u32) -> Week {
    let book = planner::book();
    let mut own = vec![];
    with_mails(|mails| own.extend(mails.accounts.borrow().iter().filter_map(|one| firms::place(&one.address))));
    let events: Vec<Event> = book.next(wrap::begins(now), when::midnight(wrap::next_monday(now), -1)).into_iter().map(planner::named).collect();
    let mut week = Week::new(now, &events, &own, !book.calendars.is_empty());
    // The person may call a client something else.
    settings::with(|settings| for one in &mut week.with {
        if let Some(name) = settings.client_names.get(&one.place).filter(|name| !name.is_empty()) {
            one.name.clone_from(name);
        }
    });
    week
}

/// Opens the brief with how the week went.
pub fn open_week() {
    with_board(|board| board.ivars().weekly.set(true));
    open();
    with_board(|board| {
        board.ivars().weekly.set(true);
        board.ivars().seen.set(None);
        board.renew();
    });
}

/// Has Claude look at the meeting that comes next, if the person wants that and it is near enough.
fn prepare_soon() {
    if settings::with(|settings| settings.agents && settings.prepares_meetings) {
        let day = today();
        if let Some(next) = day.all.iter().find(|event| event.end > day.now).filter(|event| event.start < day.now + AHEAD) {
            prepare(next);
        }
    }
}

/// Looks for the newest mail with the people of a meeting, and has Claude read again when there is something new. One without others needs nothing.
fn prepare(event: &Event) {
    if !settings::with(|settings| settings.agents && settings.prepares_meetings) || day::people(event).is_empty() {
        return;
    }
    let one = meeting_of(event);
    let addresses: Vec<&str> = one.guests.iter().map(|guest| guest.1.as_str()).collect();
    let query = notes::with(&addresses);
    with_mails(|mails| mails.look(&query, None, move |found| DispatchQueue::main().exec_async(move || {
        let mut news = 0;
        with_mails(|mails| news = mails.newest(&found).map_or(0, |last| last.date));
        // Without any mail there is nothing to find out.
        if news > 0 && notes::is_due(&dir(), &one.key, news, when::now()) {
            claude::prepare(one);
        }
    })));
}

fn close_weather() {
    if let Some(open) = WEATHER.take() {
        open.close();
    }
}

/// The card with the weather of the day, under its button.
pub fn weather_card(of: &NSView) {
    if WEATHER.with_borrow(|open| open.as_ref().is_some_and(|open| open.isShown())) {
        return close_weather();
    }
    let mtm = of.mtm();
    let page = Page::new(mtm, 400.0);
    page.on_escape(close_weather);
    page.in_card();
    fill_weather(&page);
    let keeper = NSViewController::new(mtm);
    keeper.setView(&page);
    let open = NSPopover::new(mtm);
    open.setBehavior(NSPopoverBehavior::Transient);
    open.setContentViewController(Some(&keeper));
    open.setContentSize(page.frame().size);
    open.showRelativeToRect_ofView_preferredEdge(of.bounds(), of, NSRectEdge::MaxY);
    WEATHER.set(Some(open));
}

fn renew_weather() {
    let page = WEATHER.with_borrow(|open| open.as_ref().filter(|open| open.isShown()).and_then(|open| open.contentViewController()).and_then(|keeper| keeper.view().downcast::<Page>().ok()));
    if let Some(page) = page {
        fill_weather(&page);
    }
}

fn fill_weather(page: &Page) {
    page.clear();
    let look = Look::now();
    let sheet = Lines { form: Form::new(page), look };
    let mut day = Day::default();
    let mut time = when::now();
    with_board(|board| (day, time) = (board.ivars().day.borrow().clone(), board.time()));
    let wide = page.frame().size.width;
    let Some(now) = weather::now() else {
        sheet.text(|f| &f.head, look.ink, &if weather::city().is_empty() { "No city yet".into() } else { weather::city() }, 20.0, 16.0, 26.0, wide - 40.0);
        sheet.paragraph(|f| &f.plain, look.grey, if weather::city().is_empty() { "Type your city in Settings, General, Brief." } else { "There is no word from the weather service yet. It is asked again in a few minutes." }, 20.0, 46.0, 18.0, wide - 40.0, 3);
        return page.end(104.0);
    };
    sheet.text(|f| &f.head, look.ink, &now.city.name, 20.0, 14.0, 26.0, wide - 140.0);
    sheet.text(|f| &f.plain, look.grey, &now.tells(time, day.till.max(time + 6 * 3_600)), 20.0, 40.0, 20.0, wide - 130.0);
    sheet.right(|f| &f.heat, look.ink, &now.heat(time), wide - 20.0, 14.0, 44.0);
    // Six hours over the day of the person, each a button that lets the sun roll there.
    let (count, each) = (6, (wide - 24.0) / 6.0);
    let step = ((day.till.saturating_sub(day.from)) / 3_600).div_ceil(count - 1).max(1) * 3_600;
    for n in 0..count {
        let hour = (day.from + n * step).min(day.till);
        let (air, area) = (now.air(hour + 900), rect(12.0 + f64::from(n) * each, 72.0, each - 2.0, 84.0));
        if hour <= time && time < hour + step {
            sheet.form.paint(area, move |pen, _, area| pen.round(area, 14.0, &rgba(if look.dark { 0xffffff } else { 0x000000 }, 0.07)));
        }
        sheet.form.hit(area, 14.0, move || with_board(|board| board.go(hour)));
        sheet.form.known(&format!("{}, {}, {}", hand(hour), air.name(now.is_night(hour)), now.heat(hour)), area);
        let (kind, night) = (air.kind(), now.is_night(hour));
        sheet.middle(|f| &f.small, look.grey, &hand(hour), area, 6.0, 16.0);
        sheet.form.paint(area, move |pen, t, area| pen.icon(weather::icon(kind, night)(&t.icons), area.origin.x + (area.size.width - 24.0) / 2.0, area.origin.y + 27.0, 24.0, &rgb(weather::tint(kind, look.dark))));
        sheet.middle(|f| &f.date, look.ink, &now.heat(hour), area, 58.0, 18.0);
    }
    sheet.link(CREDIT.0, 20.0, 166.0, || _ = crate::paper::open_page(CREDIT.1));
    let words = "Another city";
    let room = with_fonts(|f| f.strong.width(words));
    sheet.link(words, wide - 20.0 - room, 166.0, || {
        close_weather();
        crate::prefs::open(crate::prefs::Tab::General, None);
    });
    page.end(196.0);
}

/// Words, links and buttons on a page, in the colours of the sheet.
pub struct Lines<'a> {
    pub form: Form<'a>,
    pub look: Look,
}

pub type Which = fn(&Fonts) -> &Font;

impl Lines<'_> {
    /// One line. Returns how wide it is.
    #[expect(clippy::too_many_arguments)]
    pub fn text(&self, font: Which, color: u32, words: &str, x: f64, y: f64, high: f64, most: f64) -> f64 {
        let wide = with_fonts(|f| font(f).width(words)).min(most).ceil();
        let area = rect(x, y, wide, high);
        self.form.known(words, area);
        let words = words.to_string();
        self.form.paint(area, move |pen, _, area| with_fonts(|f| _ = pen.text(font(f), &rgb(color), &words, area.origin.x, area.origin.y, high, area.size.width + 1.0)));
        wide
    }

    pub fn right(&self, font: Which, color: u32, words: &str, right: f64, y: f64, high: f64) {
        let wide = with_fonts(|f| font(f).width(words)).ceil();
        self.text(font, color, words, right - wide, y, high, wide);
    }

    /// In the middle of an area whose words are known already.
    fn middle(&self, font: Which, color: u32, words: &str, of: CGRect, down: f64, high: f64) {
        let words = words.to_string();
        self.form.paint(of, move |pen, _, area| with_fonts(|f| {
            let wide = font(f).width(&words);
            pen.text(font(f), &rgb(color), &words, area.origin.x + (area.size.width - wide) / 2.0, area.origin.y + down, high, wide + 1.0);
        }));
    }

    /// Several lines. Returns how high they are together, and how far the last one goes.
    #[expect(clippy::too_many_arguments)]
    pub fn paragraph(&self, font: Which, color: u32, words: &str, x: f64, y: f64, step: f64, wide: f64, most: usize) -> (f64, f64) {
        let (lines, last) = with_fonts(|f| Pen::end(font(f), words, wide));
        let count = lines.min(most);
        let area = rect(x, y, wide, step * count as f64);
        self.form.known(words, area);
        let words = words.to_string();
        self.form.paint(area, move |pen, _, area| with_fonts(|f| pen.paragraph(font(f), &rgb(color), &words, area.origin.x, area.origin.y, step, area.size.width, count)));
        (area.size.height, if lines > most { wide } else { last })
    }

    /// Words that do something. Returns how wide they are.
    pub fn link(&self, words: &str, x: f64, y: f64, act: impl Fn() + 'static) -> f64 {
        let wide = self.text(|f| &f.strong, self.look.link, words, x, y, 20.0, 400.0);
        self.form.hit(rect(x - 6.0, y - 2.0, wide + 12.0, 24.0), 7.0, act);
        wide
    }

    pub fn rule(&self, x: f64, y: f64, wide: f64) {
        let (color, much) = self.look.line;
        self.form.paint(rect(x, y, wide, 1.0), move |pen, _, area| pen.fill(area, &rgba(color, much)));
    }

    /// A capsule with words in it, the main one in blue. Returns how wide it is.
    #[expect(clippy::too_many_arguments)]
    pub fn button(&self, font: Which, words: &str, x: f64, y: f64, high: f64, pad: f64, main: bool, act: impl Fn() + 'static) -> f64 {
        let wide = with_fonts(|f| font(f).width(words)).ceil() + 2.0 * pad;
        let (area, look) = (rect(x, y, wide, high), self.look);
        self.form.known(words, rect(x + pad, y, wide - 2.0 * pad, high));
        self.form.paint(area, move |pen, _, area| capsule(pen, area, main, look));
        self.form.hit(area, high / 2.0, act);
        let words = words.to_string();
        self.form.paint(area, move |pen, _, area| with_fonts(|f| _ = pen.text(font(f), &rgb(if main { 0xffffff } else { look.ink }), &words, area.origin.x + pad, area.origin.y, area.size.height, area.size.width)));
        wide
    }

    /// The picture of somebody, or the first letter of their name. Whoever writes can be a company, and then `trusted` says whether its logo may stand there. A guest never is one.
    fn face(&self, letter: &str, address: &str, trusted: Option<bool>, colors: (u32, u32), area: CGRect) {
        let (letter, address, ring) = (letter.to_string(), address.to_string(), if self.look.dark { (0x28264a, 0.9) } else { (0xffffff, 0.92) });
        self.form.paint(area, move |pen, t, area| {
            pen.disc(rect(area.origin.x - 2.0, area.origin.y - 2.0, area.size.width + 4.0, area.size.height + 4.0), &rgba(ring.0, ring.1));
            match trusted.map_or_else(|| crate::faces::guest(&address), |trusted| crate::faces::among(&address, trusted)) {
                Some(face) => pen.face(&face, area, &t.line),
                None => with_fonts(|f| {
                    pen.gradient(area, colors.0, (colors.1, 1.0), true, false, 1.0);
                    pen.text(&f.letter, &rgb(0xffffff), &letter, area.origin.x + (area.size.width - f.letter.width(&letter)) / 2.0, area.origin.y, area.size.height, area.size.width);
                }),
            }
        });
    }

    /// A word on a ground of its own, such as "Sent".
    fn tag(&self, words: &str, good: bool, x: f64, y: f64) -> f64 {
        let (ink, ground, much) = if good { self.look.good } else { self.look.open };
        let wide = with_fonts(|f| f.strong.width(words)).ceil() + 18.0;
        self.form.paint(rect(x, y, wide, 20.0), move |pen, _, area| pen.round(area, 10.0, &rgba(ground, much)));
        self.text(|f| &f.strong, ink, words, x + 9.0, y, 20.0, wide);
        wide
    }
}

/// The ground of a button on glass.
pub fn capsule(pen: &Pen, area: CGRect, main: bool, look: Look) {
    let radius = area.size.height / 2.0;
    // Where macOS has no glass the sheet is white, and white on it would be nothing.
    if !main && !look.dark && !glass::is_there() {
        pen.round(area, radius, &rgba(look.ink, 0.06));
        return pen.border(area, radius, &rgba(look.ink, 0.05));
    }
    if !main {
        pen.round(area, radius, &rgba(look.soft.0, look.soft.1));
        return pen.border(area, radius, &rgba(0xffffff, if look.dark { 0.14 } else { 0.7 }));
    }
    pen.shadowed(4.0, 12.0, &rgba(0x1f5fd4, 0.4), || pen.round(area, radius, &rgb(0x2f6fe2)));
    let to = Some(&*pen.0);
    CGContext::save_g_state(to);
    // SAFETY: a null transform means none.
    CGContext::add_path(to, Some(&*unsafe { CGPath::with_rounded_rect(area, radius, radius, std::ptr::null()) }));
    CGContext::clip(to);
    pen.gradient(area, 0x3d7ff0, (0x1f5fd4, 1.0), false, false, 1.0);
    CGContext::restore_g_state(to);
    pen.border(area, radius, &rgba(0xffffff, 0.22));
}

/// Glass for a sheet of this size, with room for something on it. What comes first goes into the window, and what comes second holds what is on the glass.
pub fn pane(mtm: MainThreadMarker, area: CGRect, radius: f64) -> (Retained<NSView>, Retained<NSView>) {
    let whole = rect(0.0, 0.0, area.size.width, area.size.height);
    let ground = NSView::initWithFrame(NSView::alloc(mtm), whole);
    ground.setAutoresizingMask(Fit::ViewWidthSizable | Fit::ViewHeightSizable);
    ground.setWantsLayer(true);
    if let Some(layer) = ground.layer() {
        layer.setCornerRadius(radius);
        layer.setMasksToBounds(true);
    }
    if glass::is_there() {
        let glass = NSGlassEffectView::initWithFrame(NSGlassEffectView::alloc(mtm), area);
        glass.setCornerRadius(radius);
        glass.setContentView(Some(&ground));
        return (glass.into_super(), ground);
    }
    let blur = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), area);
    blur.setMaterial(NSVisualEffectMaterial::Popover);
    blur.setBlendingMode(NSVisualEffectBlendingMode::WithinWindow);
    blur.setState(NSVisualEffectState::Active);
    blur.setWantsLayer(true);
    if let Some(layer) = blur.layer() {
        layer.setCornerRadius(radius);
        layer.setMasksToBounds(true);
    }
    blur.addSubview(&ground);
    (blur.into_super(), ground)
}

impl Sheet {
    fn new(mtm: MainThreadMarker) -> Self {
        let area = rect(0.0, 0.0, 800.0, NEEDS);
        let (glass, ground) = pane(mtm, area, ROUND);
        // The light lies in a view of its own under the words, because AppKit orders the layers of views by itself.
        let light = NSView::initWithFrame(NSView::alloc(mtm), area);
        light.setAutoresizingMask(Fit::ViewWidthSizable | Fit::ViewHeightSizable);
        light.setWantsLayer(true);
        let (root, fill, through, edge, storm) = (CALayer::new(), CAGradientLayer::layer(), radial(), radial(), CALayer::new());
        root.setGeometryFlipped(true);
        fill.setStartPoint(CGPoint::new(0.5, 0.0));
        fill.setEndPoint(CGPoint::new(0.5, 1.0));
        through.setBounds(rect(0.0, 0.0, 1_120.0, 500.0));
        edge.setBounds(rect(0.0, 0.0, 660.0, 5.0));
        root.setCornerRadius(ROUND);
        root.setMasksToBounds(true);
        root.setBorderWidth(1.0);
        [&*fill as &CALayer, &through, &storm, &edge].into_iter().for_each(|layer| root.addSublayer(layer));
        if let Some(own) = light.layer() {
            own.addSublayer(&root);
        }
        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), area);
        scroll.setAutoresizingMask(Fit::ViewWidthSizable | Fit::ViewHeightSizable);
        scroll.setDrawsBackground(false);
        scroll.setHasVerticalScroller(true);
        scroll.setScrollerStyle(NSScrollerStyle::Overlay);
        let page = Page::new(mtm, area.size.width);
        page.bare();
        page.on_escape(|| _ = takes(What::Back));
        scroll.setDocumentView(Some(&page));
        ground.addSubview(&light);
        ground.addSubview(&scroll);
        Self { glass, root, fill, through, edge, storm, page }
    }

    fn lay(&self, area: CGRect) {
        self.glass.setFrame(area);
        let whole = rect(0.0, 0.0, area.size.width, area.size.height);
        changed(0.0, || [&*self.root as &CALayer, &self.fill, &self.storm].into_iter().for_each(|layer| layer.setFrame(whole)));
    }

    /// The light of the sky on the glass and through it. `x` is where the sun stands over its left end.
    fn shine(&self, sky: &Sky, x: f64, seconds: f64) {
        changed(0.0, || {
            self.through.setPosition(CGPoint::new(x, -40.0));
            self.edge.setPosition(CGPoint::new(x, 1.0));
        });
        changed(seconds, || {
            let (body, thick) = (if sky.is_dark { 0x17183a } else { 0xffffff }, sky.glass());
            colour(&self.fill, &[(0.0, body, (thick + 0.12).min(0.94)), (1.0, body, thick)]);
            let much = (if sky.is_dark { 0.26 } else { 0.34 }) * (1.0 - sky.veiled * 0.6);
            colour(&self.through, &[(0.0, sky.sun, much), (1.0, sky.sun, 0.0)]);
            let lit = if sky.is_dark { mix(sky.sun, 0xffffff, 0.5) } else { 0xffffff };
            colour(&self.edge, &[(0.0, lit, 0.95), (1.0, lit, 0.0)]);
            self.root.setBorderColor(Some(&rgba(0xffffff, if sky.is_dark { 0.16 } else { 0.5 })));
            self.storm.setOpacity(sky.air.thunder as f32);
        });
    }
}

impl Board {
    fn new(mtm: MainThreadMarker, frame: CGRect) -> Retained<Self> {
        // SAFETY: the usual way to make a view, three times.
        let (this, over, disc): (Retained<Self>, Retained<Over>, Retained<Disc>) = unsafe {
            (
                msg_send![super(Self::alloc(mtm).set_ivars(State::default())), initWithFrame: frame], msg_send![super(Over::alloc(mtm).set_ivars(())), initWithFrame: frame],
                msg_send![super(Disc::alloc(mtm).set_ivars(())), initWithFrame: rect(0.0, 0.0, SUN, SUN)],
            )
        };
        this.setWantsLayer(true);
        over.setWantsLayer(true);
        disc.setWantsLayer(true);
        let (heaven, sheet) = (Heaven::new(mtm, frame), Sheet::new(mtm));
        let back = Button::new(mtm, rect(0.0, 0.0, 116.0, 34.0), None, "Back to now", "", Style::Framed, false, || with_board(Board::to_now));
        back.setHidden(true);
        for view in [&*heaven as &NSView, &over, &sheet.glass, &disc, &back] {
            this.addSubview(view);
        }
        let state = this.ivars();
        _ = (state.heaven.set(heaven), state.over.set(over), state.sheet.set(sheet), state.sun.set(disc), state.back.set(back));
        this
    }

    /// The moment that the sun stands at.
    fn time(&self) -> u32 {
        let state = self.ivars();
        if let Some(roll) = state.roll.get() {
            let k = (roll.since.elapsed().as_secs_f64() / roll.seconds).clamp(0.0, 1.0);
            return (roll.from + (roll.to - roll.from) * (1.0 - (1.0 - k).powi(4))) as u32;
        }
        state.seen.get().unwrap_or(state.day.borrow().now)
    }

    fn sun_at(&self) -> (f64, f64) {
        self.ivars().way.get().at(self.time())
    }

    /// Lets the sun roll from one moment to another.
    fn roll(&self, from: f64, to: f64, seconds: f64) {
        let state = self.ivars();
        if is_still() || (from - to).abs() < 30.0 {
            state.roll.set(None);
            return self.paint(0.0);
        }
        state.roll.set(Some(Roll { from, to, since: Instant::now(), seconds }));
        if state.link.borrow().is_none() {
            // SAFETY: `step:` exists above and takes the display link. The link is ended when the sun is there, or when the page goes.
            let link = unsafe {
                let link = self.displayLinkWithTarget_selector(self, sel!(step:));
                link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes);
                link
            };
            state.link.replace(Some(link));
        }
    }

    /// The person wants to see this moment.
    fn go(&self, time: u32) {
        let from = f64::from(self.time());
        self.ivars().seen.set(Some(time));
        self.roll(from, f64::from(time), 0.9);
        self.settled();
    }

    fn to_now(&self) {
        let (from, now) = (f64::from(self.time()), self.ivars().day.borrow().now);
        self.ivars().seen.set(None);
        self.roll(from, f64::from(now), 0.9);
        self.settled();
    }

    /// The sun was sent somewhere, so what belongs to that place comes.
    fn settled(&self) {
        self.fill(true);
        self.chip();
        self.cursors();
        renew_weather();
    }

    fn cursors(&self) {
        if let (Some(over), Some(window)) = (self.ivars().over.get(), self.window()) {
            window.invalidateCursorRectsForView(over);
        }
    }

    /// How much of the page the sidebar covers at the left, and something else at the right. The sky goes on under them, and the words do not.
    fn edges(&self) -> (f64, f64) {
        let (safe, mut side) = (self.safeAreaInsets(), 0.0);
        // While the sidebar moves its own place is ahead of what macOS says about the room.
        with_window(|w| side = w.panes.side_edge());
        let begins = self.convertRect_toView(self.bounds(), None).origin.x;
        (safe.left.max(side - begins).max(0.0), safe.right.max(0.0))
    }

    /// The part of the page that nothing lies over.
    fn free(&self) -> CGRect {
        let (size, (left, right)) = (self.bounds().size, self.ivars().edges.get());
        rect(left, 0.0, (size.width - left - right).max(1.0), size.height)
    }

    /// Puts everything where it belongs in a page of this size.
    fn place(&self) {
        let (state, size) = (self.ivars(), self.bounds().size);
        let (Some(heaven), Some(over), Some(sheet)) = (state.heaven.get(), state.over.get(), state.sheet.get()) else { return };
        if size.width < 200.0 || size.height < 200.0 {
            return;
        }
        let whole = rect(0.0, 0.0, size.width, size.height);
        heaven.setFrame(whole);
        over.setFrame(whole);
        state.edges.set(self.edges());
        let free = self.free();
        let is_beside = self.convertRect_toView(free, None).origin.x > 1.0;
        let top = if is_beside { TOP } else { self.safeAreaInsets().top.max(38.0) + 6.0 };
        let wide = (free.size.width - 2.0 * LEFT).min(700.0);
        let day = state.day.borrow();
        let hello = with_fonts(|f| f.hello(&day.hello(&own_name()), free.size).1);
        let over_it = if size.height < LOW { NEARER } else { OVER };
        // The date, the greeting and two lines under it.
        let words = rect(free.origin.x + LEFT, top, wide, 18.0 + 8.0 + hello + 10.0 + 54.0);
        // The words come first, then the sheet, and what is left lets the sun rise higher.
        let rest = size.height - AROUND - NEEDS - (words.origin.y + words.size.height) - over_it - UNDER;
        let high = rest.clamp(HIGH.1, HIGH.0);
        // In a tall window some of what is still left goes to the sky, and not all of it to empty glass.
        let over_it = over_it + ((rest - HIGH.0).max(0.0) * 0.3).min(60.0);
        let foot = words.origin.y + words.size.height + over_it + high;
        let from = (foot + UNDER).round();
        let area = rect(free.origin.x + AROUND, from, free.size.width - 2.0 * AROUND, (size.height - from - AROUND).max(120.0));
        state.words.set(words);
        state.way.set(Way { from: day.from, till: day.till, left: free.origin.x + LEFT, wide: (free.size.width - LEFT - RIGHT).max(1.0), foot, high });
        drop(day);
        heaven.lay(Shape { wide: size.width, high: size.height, foot, sheet: area, words });
        let is_new = sheet.glass.frame().size != area.size;
        sheet.lay(area);
        if is_new {
            state.glints.set(false);
            self.fill(false);
        }
        self.paint(0.0);
        self.cursors();
        self.beside();
    }

    /// The sky goes on behind the panel at the right, where there is one, so both stand on the same ground.
    fn beside(&self) {
        let way = self.ivars().way.get();
        if is_shown() && crate::side::is_there() {
            air::beside(&self.ivars().sky.get(), self.bounds().size.height, way.foot);
        }
    }

    /// Shows the moment at which the sun stands.
    fn paint(&self, seconds: f64) {
        let state = self.ivars();
        let (Some(heaven), Some(over), Some(sheet), Some(disc)) = (state.heaven.get(), state.over.get(), state.sheet.get(), state.sun.get()) else { return };
        let time = self.time();
        let sky = sky_at(time);
        let air = sky.air;
        if state.sky.replace(sky).is_pale != sky.is_pale && is_shown() {
            with_window(|w| w.header.tone());
        }
        let (x, y) = self.sun_at();
        heaven.show(&sky, (x, y), seconds);
        if air.thunder > 0.02 && !state.glints.replace(true) {
            glint(&sheet.storm);
        }
        self.beside();
        sheet.shine(&sky, x - sheet.glass.frame().origin.x, seconds);
        disc.setFrameOrigin(NSPoint::new(x - SUN / 2.0, y - SUN / 2.0));
        disc.setNeedsDisplay(true);
        over.setNeedsDisplay(true);
        if let Some(back) = state.back.get() {
            back.is_there(state.seen.get().is_some() && state.held.get().is_none_or(|held| !held.drags));
            // It stands behind the hour that the greeting has become.
            let (_, hello, _) = self.head();
            let (words, size) = (state.words.get(), self.free().size);
            let room = size.width - 2.0 * LEFT;
            let (long, high) = with_fonts(|f| { let (font, high) = f.hello(&hello, size); (font.width(&hello), high) });
            back.setFrameOrigin(NSPoint::new((words.origin.x + long + 20.0).min(words.origin.x + room - 116.0).round(), (words.origin.y + words.size.height - 64.0 - high / 2.0 - 15.0).round()));
        }
        // Another meeting may be the next one from here.
        let about = state.day.borrow().about(time).map(|event| meeting_of(event).key).unwrap_or_default();
        if about != *state.about.borrow() {
            self.fill(true);
        }
    }

    /// Reads the day anew, and asks who waits.
    fn renew(&self) {
        let state = self.ivars();
        let (old, new) = (state.day.replace(today()), state.day.borrow().clone());
        if (old.from, old.till) != (new.from, new.till) {
            self.place();
        }
        if state.roll.get().is_none() {
            self.paint(0.0);
        }
        self.chip();
        self.fill(false);
        let turn = TURN.get() + 1;
        TURN.set(turn);
        with_mails(|mails| mails.owed(move |needs, waits| DispatchQueue::main().exec_async(move || if TURN.get() == turn {
            with_board(|board| board.owed(&needs, &waits));
        })));
        missed::want();
        with_mails(|mails| mails.work(when::midnight(new.now, 0), move |worked| DispatchQueue::main().exec_async(move || if TURN.get() == turn {
            with_board(|board| board.worked(worked));
        })));
        if self.is_week() {
            let week = this_week(new.now);
            let from = week.from;
            let is_new = state.week.replace(week.clone()) != week;
            if is_new {
                self.glide();
                state.over.get().inspect(|over| over.setNeedsDisplay(true));
            }
            with_mails(|mails| mails.paces(from, move |now, before| DispatchQueue::main().exec_async(move || if TURN.get() == turn {
                with_board(|board| if board.ivars().paces.replace((now, before)) != (now, before) {
                    board.glide();
                    board.ivars().over.get().inspect(|over| over.setNeedsDisplay(true));
                });
            })));
        }
        let mut meetings = new.all;
        meetings.extend(new.tomorrow);
        for event in meetings.iter().filter(|event| event.end > new.now && !day::people(event).is_empty()) {
            let one = meeting_of(event);
            let addresses: Vec<&str> = one.guests.iter().map(|guest| guest.1.as_str()).collect();
            with_mails(|mails| mails.look(&notes::with(&addresses), None, move |found| DispatchQueue::main().exec_async(move || {
                let mut last = None;
                with_mails(|mails| last = mails.newest(&found));
                with_board(|board| {
                    let is_new = board.ivars().last.borrow_mut().insert(one.key.clone(), last.clone()) != Some(last);
                    if is_new && *board.ivars().about.borrow() == one.key {
                        board.fill(false);
                    }
                });
            })));
        }
        if let Some(event) = state.day.borrow().about(new.now) {
            prepare(event);
        }
    }

    /// These wait for the person, and for those the person waits.
    fn owed(&self, needs: &[engine::index::Row], waits: &[engine::index::Row]) {
        let state = self.ivars();
        let (mut all, mut owes) = (vec![], None);
        with_mails(|mails| {
            all = needs.iter().take(40).filter_map(|row| mails.told(*row)).collect();
            owes = waits.first().and_then(|row| mails.told(*row));
        });
        // Those who are in the next meeting come first.
        let next: Vec<String> = { let day = state.day.borrow(); day.about(day.now).map(|event| day::people(event).iter().map(|guest| guest.address.to_lowercase()).collect()).unwrap_or_default() };
        // Then those who only need a look at what is written already.
        all.sort_by_key(|one| (!next.contains(&one.address.to_lowercase()), !one.ready));
        state.total.set(needs.len());
        let is_new = *state.waits.borrow() != all || *state.owes.borrow() != owes;
        (*state.waits.borrow_mut(), *state.owes.borrow_mut()) = (all, owes);
        if is_new {
            self.glide();
            state.over.get().inspect(|over| over.setNeedsDisplay(true));
        }
    }

    /// What was promised, and what was sent today.
    fn worked(&self, Worked { open: mut promises, kept, sent, to }: Worked) {
        let (state, now) = (self.ivars(), when::now());
        // A call that the person has just deleted is still there for some seconds.
        promises.retain(|one| !matches!(one.place, promises::Place::Call(call) if calls::is_hidden(call)));
        *state.kept.borrow_mut() = kept;
        let open = promises.iter().filter(|one| one.due < when::midnight(now, -1)).count();
        let done = Done { sent, to: to.iter().map(|name| day::first(name).to_string()).collect(), kept: self.kept(when::midnight(now, 0)), open };
        let is_new = *state.promises.borrow() != promises || *state.done.borrow() != done;
        (*state.promises.borrow_mut(), *state.done.borrow_mut()) = (promises, done);
        if is_new {
            self.glide();
            state.over.get().inspect(|over| over.setNeedsDisplay(true));
        }
    }

    /// The promises that the person has ticked off since this moment.
    fn kept(&self, since: u32) -> Vec<String> {
        self.ivars().kept.borrow().iter().filter(|one| one.0 >= since).map(|one| one.1.clone()).collect()
    }

    /// A promise is done, or waits until this day, and its row goes. Everything else stays where it is, except what closes up behind it.
    fn leave(&self, key: Key, until: Option<u32>) {
        let (state, now) = (self.ivars(), when::now());
        let was_ticked = { let mut ticked = state.ticked.borrow_mut(); let many = ticked.len(); ticked.retain(|one| one.0 != key); ticked.len() < many };
        // It was taken back before the row had gone.
        if until.is_none() && !was_ticked {
            return;
        }
        {
            let mut all = state.promises.borrow_mut();
            match until {
                Some(day) => all.iter_mut().filter(|one| (one.place, one.n) == key).for_each(|one| one.due = day),
                None => all.retain(|one| (one.place, one.n) != key),
            }
            let mut done = state.done.borrow_mut();
            done.kept = self.kept(when::midnight(now, 0));
            done.open = all.iter().filter(|one| one.due < when::midnight(now, -1)).count();
        }
        self.glide();
        state.over.get().inspect(|over| over.setNeedsDisplay(true));
        // The engine knows better, and mostly says the same.
        renew();
        if matches!(key.0, promises::Place::Call(_)) {
            // The page of the call has the same tick.
            calls::renew();
        }
    }

    /// Lays the sheet out again. What stands elsewhere now goes there, and nothing else moves.
    fn glide(&self) {
        match self.ivars().sheet.get() {
            Some(sheet) => sheet.page.glide(|| self.fill(false)),
            None => self.fill(false),
        }
    }

    /// The button with the weather in the toolbar.
    fn chip(&self) {
        let (time, till) = (self.time(), self.ivars().day.borrow().till);
        let words = weather::now().map(|now| {
            let is_now = self.ivars().seen.get().is_none();
            let short = if is_now { now.short(time, till.max(time + 6 * 3_600)) } else { now.air(time).name(now.is_night(time)).into() };
            (weather::icon(now.air(time).kind(), now.is_night(time)), format!("{}  {short}", now.heat(time)))
        });
        with_window(|w| w.header.weather(words));
    }

    /// Whether the page is about the whole week: on Friday when it is over, and whenever the person asks.
    fn is_week(&self) -> bool {
        let state = self.ivars();
        state.seen.get().is_none() && (state.weekly.get() || wrap::is_over(&state.day.borrow()))
    }

    /// What stands over the sky: the line, the greeting and the words under it.
    fn head(&self) -> (String, String, String) {
        let state = self.ivars();
        let day = state.day.borrow();
        let date = when::on_which_day(day.now, day.now);
        if let Some(seen) = state.seen.get() {
            return (date, hand(seen / 60 * 60), day.seen(seen));
        }
        let waits: Vec<Waits> = state.waits.borrow().iter().map(|one| Waits { name: one.name.clone(), address: one.address.clone() }).collect();
        if self.is_week() {
            let (week, open) = (state.week.borrow(), state.done.borrow().open);
            return (date, week.farewell(&own_name()), week.words(state.paces.get().0.sent, open));
        }
        if day.is_over() {
            return (date, day.farewell(&own_name()), day.wrapped(&state.done.borrow(), &waits, state.total.get()));
        }
        (date, day.hello(&own_name()), day.words(&waits, state.total.get()))
    }

    /// The meetings along the way, each with its area and its place in the day.
    fn stops(&self) -> Vec<(CGRect, usize)> {
        let (day, way) = (self.ivars().day.borrow(), self.ivars().way.get());
        let (time, (sun, down), words) = (self.time(), self.sun_at(), self.ivars().words.get());
        let widths: Vec<(f64, f64)> = day.all.iter().map(|event| {
            let wide = with_fonts(|f| f.stop.width(&event.title).max(f.time.width(&day::span(event.start, event.end)))).min(170.0);
            (way.at(event.start).0, wide.ceil() + 26.0)
        }).collect();
        let places = sky::places(&widths, day.next(time), way.left - 14.0, way.left + way.wide + RIGHT - 14.0);
        day.all.iter().zip(widths).zip(places).enumerate().filter_map(|(n, ((event, (_, wide)), left))| {
            let (x, y) = way.at(event.start);
            // The words get out of the way of the sun: under it, or over it where the sheet is near.
            let y = match (y + 17.0).max(down + 37.0) {
                _ if sun <= x - 40.0 || sun >= x + wide => y + 17.0,
                under if under + 47.0 <= way.foot + UNDER - 2.0 => under,
                // Not into the words of the greeting. There it stands beside the sun.
                _ if down - 88.0 >= words.origin.y + words.size.height => down - 88.0,
                _ => return Some((rect(sun + 42.0, down - 24.0, wide, 47.0), n)),
            };
            Some((rect(left?, y, wide, 47.0), n))
        }).collect()
    }

    fn draw(&self, pen: &Pen) {
        let state = self.ivars();
        let (sky, way, words) = (state.sky.get(), state.way.get(), state.words.get());
        let (day, time) = (state.day.borrow(), self.time());
        let ink = |much: f64| rgba(sky.ink(), much);
        let (soft, said) = if sky.is_pale { (0.82, 0.94) } else { (0.76, 0.88) };
        let (date, hello, under) = self.head();
        with_fonts(|f| {
            let (x, y, wide) = (words.origin.x, words.origin.y, self.free().size.width - 2.0 * LEFT);
            pen.text(&f.date, &ink(soft), &date, x, y, 18.0, wide);
            let (font, high) = f.hello(&hello, self.free().size);
            // A smaller greeting stands on the same line.
            let below = y + words.size.height - 64.0;
            pen.text(font, &ink(1.0), &hello, x, below - high, high, wide);
            // No word stands alone in the second line.
            pen.paragraph(&f.words, &ink(said), &under, x, below + 10.0, 27.0, Pen::even(&f.words, &under, words.size.width), 2);

            // Dots for what is ahead, and a line of light for what is behind the sun.
            let (share, long) = (way.share(time), length(&way));
            for (n, (x, y)) in dots(&way).into_iter().enumerate() {
                if n as f64 * 8.0 > share * long {
                    pen.disc(rect(x - 1.0, y - 1.0, 2.0, 2.0), &ink(if sky.is_pale { 0.55 } else { 0.46 }));
                }
            }
            // The dark side of the moon lets the sky through, so the line ends at its edge. The sun covers it.
            trail(pen, &way.line(0.0, share), sky.sun, (sky.moon > 0.0).then_some(crate::sky::DISC));
            let (picked, stops) = (day.next(time), self.stops());
            let ends = [(way.from, way.left - 6.0, false), (way.till, way.left + way.wide + 10.0, true)];
            for (hour, x, right) in ends {
                let sun = way.at(time).0;
                let is_free = (sun - x).abs() > 62.0 && !stops.iter().any(|(area, _)| area.origin.x < x + 40.0 && area.origin.x + area.size.width > x - 40.0 && area.origin.y < way.foot + 28.0);
                if is_free {
                    let words = hand(hour);
                    if right { _ = pen.text_right(&f.small, &ink(soft), &words, x, way.foot + 10.0, 16.0) } else { _ = pen.text(&f.small, &ink(soft), &words, x, way.foot + 10.0, 16.0, 80.0) }
                }
            }
            for (n, event) in day.all.iter().enumerate() {
                let ((x, y), over, on) = (way.at(event.start), event.start + 60 < time, picked == Some(n));
                if on {
                    pen.disc(rect(x - 14.0, y - 14.0, 28.0, 28.0), &rgba(0xffffff, if sky.is_pale { 0.16 } else { 0.5 }));
                }
                let (ring, fill) = if over { (sky.sun, mix(sky.sun, 0xffffff, 0.6)) } else if sky.is_pale { (0xffffff, 0x4a4684) } else { (0x3a2417, 0xffffff) };
                pen.disc(rect(x - 8.0, y - 8.0, 16.0, 16.0), &rgb(ring));
                pen.disc(rect(x - 3.5, y - 3.5, 7.0, 7.0), &rgb(fill));
                let Some((area, _)) = stops.iter().find(|stop| stop.1 == n) else { continue };
                if on {
                    pen.round(*area, 14.0, &rgba(0xffffff, if sky.is_pale { 0.17 } else { 0.56 }));
                    pen.border(*area, 14.0, &rgba(0xffffff, if sky.is_pale { 0.2 } else { 0.7 }));
                }
                let room = area.size.width - 24.0;
                pen.text(&f.stop, &ink(1.0), &event.title, area.origin.x + 13.0, area.origin.y + 6.0, 18.0, room);
                pen.text(&f.time, &ink(soft), &day::span(event.start, event.end), area.origin.x + 13.0, area.origin.y + 24.0, 16.0, room);
            }
        });
    }

    /// What VoiceOver finds on the sky.
    fn marks(&self) -> Vec<About> {
        let (date, hello, under) = self.head();
        let (words, way) = (self.ivars().words.get(), self.ivars().way.get());
        let mut all = vec![About { words: format!("{hello}. {date}. {under}"), area: words, is: Is::Text }];
        let day = self.ivars().day.borrow();
        let picked = day.next(self.time());
        all.extend(self.stops().into_iter().map(|(area, n)| {
            let (event, start) = (&day.all[n], day.all[n].start);
            About { words: format!("{}, {}", event.title, day::span(event.start, event.end)), area, is: Is::Pick(picked == Some(n), Rc::new(move || with_board(|board| board.go(start)))) }
        }));
        // For those who cannot drag the sun.
        for (words, by, x) in [("Half an hour earlier", -1_800_i64, way.left), ("Half an hour later", 1_800, way.left + way.wide - 40.0)] {
            all.push(About { words: words.into(), area: rect(x, way.foot - 20.0, 40.0, 40.0), is: Is::Press(Rc::new(move || with_board(|board| board.shift(by)))) });
        }
        all
    }

    /// So many seconds earlier or later.
    fn shift(&self, by: i64) {
        let way = self.ivars().way.get();
        let time = (i64::from(self.time().clamp(way.from, way.till)) / 1_800 * 1_800 + by).clamp(way.from.into(), way.till.into());
        self.go(time as u32);
    }

    fn key(&self, event: &NSEvent) -> bool {
        match (event.keyCode(), crate::keys::pressed(event).as_str()) {
            _ if crate::keys::began() => return false,
            (123, "left") => self.shift(-1_800),
            (124, "right") => self.shift(1_800),
            (_, "t") => self.to_now(),
            _ => return false,
        }
        true
    }

    fn hold(&self, at: NSPoint) {
        let (state, way) = (self.ivars(), self.ivars().way.get());
        let inside = |area: &CGRect| (area.origin.x..area.origin.x + area.size.width).contains(&at.x) && (area.origin.y..area.origin.y + area.size.height).contains(&at.y);
        let dots: Vec<(CGRect, usize)> = state.day.borrow().all.iter().enumerate().map(|(n, event)| { let (x, y) = way.at(event.start); (rect(x - 13.0, y - 13.0, 26.0, 26.0), n) }).collect();
        let (x, y) = self.sun_at();
        let on_sun = (at.x - x).hypot(at.y - y) < 36.0;
        let stop = self.stops().into_iter().chain(dots).find(|(area, _)| inside(area)).map(|(_, n)| n).filter(|_| !on_sun);
        let near = (at.y - way.at(way.time(at.x)).1).abs() < 26.0 && at.x > way.left - 20.0 && at.x < way.left + way.wide + 20.0;
        if on_sun || stop.is_some() || near {
            state.held.set(Some(Held { at, stop, drags: false }));
        }
    }

    fn drag(&self, at: NSPoint) {
        let state = self.ivars();
        let Some(held) = state.held.get() else { return };
        if !held.drags && (at.x - held.at.x).abs() < 4.0 {
            return;
        }
        state.held.set(Some(Held { drags: true, ..held }));
        state.roll.set(None);
        state.seen.set(Some(state.way.get().time(at.x)));
        NSCursor::closedHandCursor().set();
        self.paint(0.0);
        self.chip();
    }

    fn let_go(&self) {
        let state = self.ivars();
        let Some(held) = state.held.take() else { return };
        let (starts, now) = { let day = state.day.borrow(); (day.all.iter().map(|event| event.start).collect::<Vec<_>>(), day.now) };
        if !held.drags {
            return self.go(held.stop.and_then(|n| starts.get(n).copied()).unwrap_or_else(|| state.way.get().time(held.at.x)));
        }
        NSCursor::openHandCursor().set();
        let time = self.time();
        // A meeting that is near takes the sun, and so does the present.
        if time.abs_diff(now) < NEAR {
            self.to_now();
        } else if let Some(start) = starts.into_iter().find(|start| start.abs_diff(time) < NEAR) {
            self.go(start);
        } else {
            self.paint(0.0);
            self.settled();
        }
    }

    /// Writes the sheet: the meeting at the left, and who waits at the right.
    fn fill(&self, blends: bool) {
        let state = self.ivars();
        let Some(sheet) = state.sheet.get() else { return };
        let (page, time) = (&sheet.page, self.time());
        // The glass has its size at once, and what is in it follows a little later.
        let size = sheet.glass.frame().size;
        let day = state.day.borrow().clone();
        let event = day.about(time).cloned();
        *state.about.borrow_mut() = event.as_ref().map(|event| meeting_of(event).key).unwrap_or_default();
        page.clear();
        // Its height stays until the new one is known, or what is in sight would jump to the top.
        page.setFrameSize(NSSize::new(size.width, page.frame().size.height));
        let lines = Lines { form: Form::new(page), look: Look::now() };
        let inner = size.width - 2.0 * PAD;
        let (first, second, y) = if inner >= TWO - 2.0 * PAD {
            let first = ((inner - GAP) * 1.26 / 2.26).round();
            (first, rect(PAD + first + GAP, 30.0, inner - GAP - first, 0.0), true)
        } else {
            (inner, rect(PAD, 0.0, inner, 0.0), false)
        };
        let is_over = day.is_over() && state.seen.get().is_none();
        page.part("first");
        let end = match &event {
            _ if self.is_week() => self.wrap_week(&lines, PAD, 30.0, first),
            _ if is_over => self.wrap(&lines, &day, PAD, 30.0, first),
            Some(event) => self.meeting(&lines, &day, event, PAD, 30.0, first),
            None => self.nothing(&lines, &day, PAD, 30.0, first),
        };
        let second = if y { second } else { rect(second.origin.x, end + 34.0, second.size.width, 0.0) };
        let last = self.waiting(&lines, second.origin.x, second.origin.y, second.size.width);
        let last = self.promised(&lines, &day, second.origin.x, last, second.size.width);
        let last = self.missed(&lines, second.origin.x, last, second.size.width);
        page.part("");
        if y {
            let (color, much) = lines.look.line;
            lines.form.paint(rect(second.origin.x - GAP / 2.0, 32.0, 1.0, (end.max(last) - 46.0).max(10.0)), move |pen, _, area| pen.fill(area, &rgba(color, much)));
        }
        // Where all of it comes from stands at the foot.
        let foot = (end.max(last) + 14.0).max(size.height - 32.0);
        page.part("foot");
        lines.text(|f| &f.small, lines.look.grey, &self.made(event.as_ref()), PAD, foot, 18.0, inner);
        page.end(foot + 26.0);
        if blends {
            fade(page);
        }
    }

    /// From what and when this was put together.
    fn made(&self, event: Option<&Event>) -> String {
        let day = self.ivars().day.borrow();
        let from = if day.is_known { "From your mail and calendar" } else { "From your mail" };
        let read = event.and_then(|event| notes::of(&dir(), &meeting_of(event).key)).map_or(String::new(), |brief| format!(" Claude read the mail for this meeting at {}.", hand(brief.made)));
        format!("{from} at {}.{read}", hand(day.now))
    }

    /// There is no meeting to speak of.
    fn nothing(&self, lines: &Lines, day: &Day, x: f64, y: f64, wide: f64) -> f64 {
        let look = lines.look;
        let (title, words) = if day.is_known {
            ("Nothing ahead", "Your calendar is free for the rest of today, and nothing begins tomorrow.")
        } else {
            ("Your meetings go here", "Connect your Google calendar, and the next meeting stands here with what you and its people wrote lately.")
        };
        lines.text(|f| &f.title, look.ink, title, x, y + 8.0, 42.0, wide);
        let (high, _) = lines.paragraph(|f| &f.fact, look.grey, words, x, y + 58.0, 22.0, wide.min(460.0), 4);
        lines.button(|f| &f.button, if day.is_known { "Open your calendar" } else { "Connect a calendar" }, x, y + 74.0 + high, 44.0, 24.0, true, || DispatchQueue::main().exec_async(week::open));
        y + 74.0 + high + 44.0
    }

    /// The meeting: when, what and with whom, what is known about it, and the way into it.
    fn meeting(&self, lines: &Lines, day: &Day, event: &Event, x: f64, y: f64, wide: f64) -> f64 {
        let (look, one, sky) = (lines.look, meeting_of(event), self.ivars().sky.get());
        // When it is.
        let pill = day.pill(event);
        let long = with_fonts(|f| f.date.width(&pill)).ceil();
        let sun = sky.sun;
        lines.form.paint(rect(x, y, long + 41.0, 28.0), move |pen, _, area| {
            pen.round(area, 14.0, &rgba(sun, if look.dark { 0.22 } else { 0.24 }));
            pen.disc(rect(area.origin.x + 11.0, area.origin.y + 10.0, 8.0, 8.0), &rgb(sun));
        });
        lines.text(|f| &f.date, look.ink, &pill, x + 26.0, y, 28.0, long);
        let place = day::place(event);
        let when = format!("{}{}", day::span(event.start, event.end), if place.is_empty() { String::new() } else { format!(", {place}") });
        lines.text(|f| &f.plain, look.grey, &when, x + long + 53.0, y, 28.0, wide - long - 53.0);
        // What it is, and who comes.
        let mut y = y + 40.0;
        let people = day::people(event);
        let faces = people.len().min(3);
        let room = wide - if faces > 0 { faces as f64 * 35.0 + 25.0 } else { 0.0 };
        let title = if event.title.is_empty() { "No title" } else { &event.title };
        if with_fonts(|f| f.title.width(title)) <= room {
            lines.text(|f| &f.title, look.ink, title, x, y, 42.0, room);
            y += 42.0;
        } else {
            y += 4.0 + lines.paragraph(|f| &f.lesser, look.ink, title, x, y + 4.0, 30.0, room, 2).0;
        }
        for (n, guest) in people.iter().take(faces).enumerate().rev() {
            let (letter, colors) = engine::names::picture(&day::called(guest), &guest.address);
            lines.face(&letter, &guest.address, None, colors, rect(x + wide - 44.0 - (faces - 1 - n) as f64 * 35.0, y - 38.0, 44.0, 44.0));
        }
        let names: Vec<String> = people.iter().map(|guest| day::called(guest)).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        if !names.is_empty() {
            lines.text(|f| &f.people, look.grey, &day::list(&names, 3), x, y + 2.0, 20.0, room);
            y += 22.0;
        }
        y += 14.0;
        // What is known about it.
        let brief = notes::of(&dir(), &one.key).filter(|brief| !brief.is_empty());
        for (name, words, tag, from) in self.facts(event, &one, brief.as_ref()) {
            lines.rule(x, y, wide);
            lines.text(|f| &f.plain, look.grey, name, x, y + 13.0, 22.0, 112.0);
            let (left, room) = (x + 126.0, wide - 126.0);
            let (high, end) = lines.paragraph(|f| &f.fact, look.ink, &words, left, y + 13.0, 22.0, room, 3);
            // What belongs to it follows its last word, or stands under it.
            let mut need = tag.map_or(0.0, |(words, _)| with_fonts(|f| f.strong.width(words)) + 26.0);
            need += from.as_ref().map_or(0.0, |(words, _)| with_fonts(|f| f.strong.width(words)) + 10.0);
            let fits = need > 0.0 && end + 10.0 + need <= room;
            let (mut at, line) = if fits { (left + end + 9.0, y + 13.0 + high - 21.0) } else { (left, y + 13.0 + high + 1.0) };
            if let Some((words, good)) = tag {
                at += lines.tag(words, good, at, line) + 9.0;
            }
            if let Some((words, mail)) = from {
                lines.link(&words, at, line, move || read(mail));
            }
            y += 26.0 + high + if need > 0.0 && !fits { 22.0 } else { 0.0 };
        }
        lines.rule(x, y, wide);
        y += 16.0;
        // The way into it.
        let mut at = x;
        let soon = !event.call.is_empty() && event.start < day.now + 3_600 && event.end > day.now;
        let own = event.clone();
        at += lines.button(|f| &f.button, if soon { "Join call" } else { "Open in calendar" }, at, y, 44.0, 24.0, true, move || {
            if soon {
                planner::join(&own);
                return meeting::show(&own);
            }
            let start = own.start;
            DispatchQueue::main().exec_async(move || {
                week::open();
                week::go(start);
            });
        }) + 10.0;
        let words = if at - x + 180.0 < wide { "Continue in Claude" } else { "Claude" };
        at += lines.button(|f| &f.button, words, at, y, 44.0, 20.0, false, move || to_claude(&one, brief.as_ref())) + 14.0;
        // Whoever has Claude here can let it prepare this, and is asked first.
        let (agents, on) = settings::with(|settings| (settings.agents, settings.prepares_meetings));
        if agents && !on && !people.is_empty() && at - x + 170.0 < wide {
            lines.link("Let Claude prepare this", at, y + 12.0, offer);
        } else if claude::is_preparing() && at - x + 150.0 < wide {
            lines.text(|f| &f.plain, look.grey, "Claude is reading\u{2026}", at, y + 12.0, 20.0, wide - (at - x));
        }
        y + 44.0
    }

    /// What is known about a meeting: from Claude, or else what this Mac finds by itself. Each with its name, a word about how it stands, and the mail that says so.
    #[expect(clippy::type_complexity)]
    fn facts(&self, event: &Event, one: &Meeting, brief: Option<&Brief>) -> Vec<(&'static str, String, Option<(&'static str, bool)>, Option<(String, u32)>)> {
        let from = |fact: &Fact| fact.mail.and_then(|(mail, date)| {
            let mut who = None;
            with_mails(|mails| who = mails.author(mail, date));
            Some((format!("{}, {}", day::first(&who?), said_at(date)), mail))
        });
        if let Some(brief) = brief {
            let all = [("Where it stands", &brief.stands, None), ("They wait for", &brief.waits, None), ("You promised", &brief.promised, Some(if brief.is_kept { ("Done", true) } else { ("Still open", false) }))];
            return all.into_iter().filter(|one| !one.1.words.is_empty()).map(|(name, fact, tag)| (name, fact.words.clone(), tag, from(fact))).collect();
        }
        let mut all = vec![];
        let state = self.ivars();
        let last = state.last.borrow().get(&one.key).cloned();
        match last {
            Some(Some(last)) => {
                let begins = notes::tidy(&last.preview);
                all.push(("Last mail", if begins.is_empty() { last.subject } else { format!("{}: {begins}", last.subject) }, None, Some((format!("{}, {}", day::first(&last.name), said_at(last.date)), last.mail))));
            }
            Some(None) => all.push(("Last mail", "None with these people on this Mac.".into(), None, None)),
            None => {}
        }
        let is_here = |address: &str| one.guests.iter().any(|guest| guest.1.eq_ignore_ascii_case(address));
        if let Some(wait) = state.waits.borrow().iter().find(|wait| is_here(&wait.address)) {
            all.push(("Waits for you", wait.words.clone(), None, Some((format!("{}, {}", day::first(&wait.name), said_at(wait.date)), wait.mail))));
        }
        let about = notes::tidy(&event.about);
        if !about.is_empty() {
            all.push(("Notes", about, None, None));
        }
        all
    }

    /// Who waits for an answer, each with a way to give it.
    fn waiting(&self, lines: &Lines, x: f64, y: f64, wide: f64) -> f64 {
        let (state, look) = (self.ivars(), lines.look);
        let (waits, total, page) = (state.waits.borrow(), state.total.get(), lines.form.page);
        page.part("waiting");
        lines.text(|f| &f.head, look.ink, "Waiting for you", x, y, 30.0, wide - 60.0);
        if total > 0 {
            let words = format!("All {total}");
            let room = with_fonts(|f| f.strong.width(&words)).ceil();
            lines.link(&words, x + wide - room, y + 5.0, || leave_for(Place { folder: Folder::Needs, ..START }));
        }
        let mut y = y + 34.0;
        if waits.is_empty() {
            let (high, _) = lines.paragraph(|f| &f.fact, look.grey, "Nobody. You have answered everyone.", x, y + 8.0, 22.0, wide, 2);
            y += high + 22.0;
        }
        let ready = waits.iter().filter(|one| one.ready).count();
        if ready > 0 {
            page.part("ready");
            let words = if ready == 1 { "Claude wrote an answer for you to read, fix and send.".into() } else { format!("Claude wrote {ready} answers for you to read, fix and send.") };
            y += lines.paragraph(|f| &f.plain, look.grey, &words, x, y + 2.0, 19.0, wide, 2).0 + 6.0;
        }
        // What the person has asked for in advance: nobody has answered, and a word about it lies ready.
        for one in agent::chase::open(&dir()).iter().filter(|one| !one.draft.is_empty()).take(3) {
            page.part(&format!("nudge {}", one.draft));
            let (words, marker) = (format!("Nobody has answered \u{201c}{}\u{201d}. A nudge for {} is ready.", one.title.trim(), one.name()), one.draft.clone());
            let room = with_fonts(|f| f.strong.width("Read")).ceil();
            let high = lines.paragraph(|f| &f.plain, look.ink, &words, x, y + 4.0, 19.0, wide - room - 20.0, 2).0;
            lines.link("Read", x + wide - room, y + 3.0, move || crate::chase::read(&marker));
            y += high + 10.0;
        }
        for one in waits.iter().take(ROWS) {
            let mail = one.mail;
            page.part(&format!("waits {mail}"));
            let does = match one.draft { Some(_) if one.ready => "Read answer", Some(_) => "See draft", None => "Reply" };
            let room = with_fonts(|f| f.date.width(does)).ceil() + 30.0;
            let row = rect(x - 8.0, y + 4.0, wide - room, 54.0);
            lines.form.hit(row, 12.0, move || read(mail));
            lines.face(&one.letter, &one.address, Some(one.trusted), one.colors, rect(x, y + 12.0, 38.0, 38.0));
            let (left, room) = (x + 51.0, wide - 51.0 - room - 14.0);
            let name = lines.text(|f| &f.stop, look.ink, &one.name, left, y + 11.0, 20.0, room);
            let (account, color) = one.account.clone();
            if name + 30.0 < room && !account.is_empty() {
                let dark = look.dark;
                lines.form.paint(rect(left + name + 9.0, y + 18.0, 7.0, 7.0), move |pen, _, area| pen.disc(area, &crate::draw::account(color, dark)));
                lines.text(|f| &f.small, look.grey, &account, left + name + 21.0, y + 12.0, 19.0, room - name - 21.0);
            }
            lines.text(|f| &f.plain, look.grey, &one.words, left, y + 31.0, 19.0, room);
            let draft = one.draft;
            let long = with_fonts(|f| f.date.width(does)).ceil() + 30.0;
            lines.button(|f| &f.date, does, x + wide - long, y + 14.0, 34.0, 15.0, false, move || match draft {
                Some(_) => with_board(|board| {
                    let state = board.ivars();
                    state.unfolded.set(if state.unfolded.get() == Some(mail) { None } else { Some(mail) });
                    board.glide();
                }),
                None => composer::open(Start::Answer(mail, false)),
            });
            y += 62.0;
            if let Some(draft) = draft.filter(|_| state.unfolded.get() == Some(mail)) {
                page.part(&format!("draft {draft}"));
                y += self.draft(lines, draft, x + 51.0, y - 2.0, wide - 51.0) + 10.0;
            }
            page.part(&format!("under {mail}"));
            lines.rule(x, y, wide);
        }
        page.part("owes");
        if let Some(owes) = state.owes.borrow().as_ref().filter(|_| state.unfolded.get().is_none()) {
            let words = format!("You wait for {} for {}: {}", day::first(&owes.name), agent::needs::waited(owes.date, when::now()), owes.words);
            let mail = owes.mail;
            let (high, last) = lines.paragraph(|f| &f.plain, look.grey, &words, x, y + 13.0, 19.0, wide, 2);
            let fits = last + 60.0 < wide;
            lines.link("Open", if fits { x + last + 8.0 } else { x }, y + 13.0 + high - if fits { 20.0 } else { 0.0 }, move || read(mail));
            y += 13.0 + high + if fits { 0.0 } else { 20.0 };
        }
        y
    }

    /// What the person has said they would do by today and has not, each with a ring for when it is done and a way to put it off.
    fn promised(&self, lines: &Lines, day: &Day, x: f64, y: f64, wide: f64) -> f64 {
        let look = lines.look;
        let (today, tomorrow) = (when::midnight(day.now, 0), when::midnight(day.now, -1));
        let all: Vec<Promise> = self.ivars().promises.borrow().iter().filter(|one| one.due < tomorrow).cloned().collect();
        if all.is_empty() {
            return y;
        }
        let (mut y, page) = (y + 26.0, lines.form.page);
        page.part("promised");
        lines.text(|f| &f.head, look.ink, "You promised", x, y, 30.0, wide);
        y += 36.0;
        for one in all.iter().take(PROMISED) {
            let key = (one.place, one.n);
            page.part(&format!("promise {key:?}"));
            let words = "Tomorrow";
            let long = with_fonts(|f| f.date.width(words)).ceil() + 30.0;
            let room = wide - 36.0 - long - 14.0;
            let high = 19.0 * with_fonts(|f| Pen::lines(&f.people, &one.words, room)).min(2) as f64;
            let ring = rect(x, y + 10.0, 22.0, 22.0);
            let accent = look.link;
            lines.form.known(&format!("Done: {}", one.words), ring);
            lines.form.paint(ring, move |pen, t, area| {
                let mut since = None;
                with_board(|board| since = board.ivars().ticked.borrow().iter().find(|one| one.0 == key).map(|one| one.1));
                pen.ring(area, 2.0, 1.0, &rgba(accent, 0.75));
                if let Some(since) = since {
                    // The ground grows out of the middle, a little too far, and settles. The tick is there once there is room for it.
                    let p = (since.elapsed().as_secs_f64() / TICK).clamp(0.0, 1.0);
                    let much = 1.0 + 2.7 * (p - 1.0).powi(3) + 1.7 * (p - 1.0).powi(2);
                    let half = area.size.width / 2.0 * much.max(0.0);
                    let (x, y) = (area.origin.x + area.size.width / 2.0, area.origin.y + area.size.height / 2.0);
                    pen.disc(rect(x - half, y - half, 2.0 * half, 2.0 * half), &rgb(accent));
                    pen.faint(((p - 0.35) / 0.4).clamp(0.0, 1.0), || pen.icon(&t.icons.check, area.origin.x + 4.0, area.origin.y + 4.0, 14.0, &rgb(if look.dark { 0x17183a } else { 0xffffff })));
                }
            });
            let own = one.clone();
            lines.form.hit(rect(x - 6.0, y + 4.0, 34.0, 34.0), 17.0, move || keep(&own));
            let (place, at) = (one.place, one.at);
            lines.form.hit(rect(x + 30.0, y + 2.0, room + 12.0, high + 30.0), 12.0, move || match place {
                promises::Place::Mail(mail) => read(mail),
                promises::Place::Call(call) => hear(call, at),
            });
            lines.paragraph(|f| &f.people, look.ink, &one.words, x + 36.0, y + 8.0, 19.0, room, 2);
            let days = (today.saturating_sub(one.due) + 43_200) / 86_400;
            let late = match (one.is_dated, days) { (false, _) => format!("said {}", said_at(one.date)), (true, 0) => "due today".into(), (true, 1) => "due yesterday".into(), (true, days) => format!("{days} days late") };
            lines.text(|f| &f.small, if one.is_dated && days > 0 { look.open.0 } else { look.grey }, &format!("{}, {late}", one.told()), x + 36.0, y + 8.0 + high, 18.0, room);
            let own = one.clone();
            lines.button(|f| &f.date, words, x + wide - long, y + 10.0, 34.0, 15.0, false, move || put_off(&own));
            y += high + 38.0;
            lines.rule(x, y - 2.0, wide);
        }
        let more = all.len().saturating_sub(PROMISED);
        page.part("more");
        if more > 0 {
            lines.text(|f| &f.small, look.grey, &format!("and {more} more"), x, y + 6.0, 18.0, wide);
            y += 26.0;
        }
        y
    }

    /// Clients who usually write far more often, each with a way to write to them and one to hear no more of it for now.
    fn missed(&self, lines: &Lines, x: f64, y: f64, wide: f64) -> f64 {
        let (look, page, all) = (lines.look, lines.form.page, missed::all());
        if all.is_empty() {
            return y;
        }
        let mut y = y + 26.0;
        page.part("missed");
        lines.text(|f| &f.head, look.ink, "Gone quiet", x, y, 30.0, wide);
        y += 34.0;
        for (firm, silence) in all.iter().take(MISSED) {
            page.part(&format!("missed {}", firm.place));
            let to = firm.people.first().map(|one| one.address.clone()).unwrap_or_default();
            let (letter, colors) = engine::names::picture(&firm.name, &to);
            let long = with_fonts(|f| f.date.width("Write")).ceil() + 30.0;
            let (left, room) = (x + 51.0, wide - 51.0 - long - 14.0);
            let words = missed::words(silence);
            let count = with_fonts(|f| Pen::lines(&f.plain, &words, room)).min(2);
            let high = 32.0 + 19.0 * count as f64;
            let place = firm.place.clone();
            lines.form.hit(rect(x - 8.0, y + 4.0, wide - long, high + 4.0), 12.0, move || {
                let place = place.clone();
                DispatchQueue::main().exec_async(move || { close(); client::open(&place); });
            });
            lines.face(&letter, &to, None, colors, rect(x, y + 12.0, 38.0, 38.0));
            lines.text(|f| &f.stop, look.ink, &firm.name, left, y + 11.0, 20.0, room);
            lines.paragraph(|f| &f.plain, look.grey, &words, left, y + 31.0, 19.0, room, 2);
            lines.button(|f| &f.date, "Write", x + wide - long, y + 14.0, 34.0, 15.0, false, move || composer::write_for("", &to, "", ""));
            let place = firm.place.clone();
            y += high + 2.0;
            lines.link("Not now", left, y, move || missed::put_off(&place));
            y += 32.0;
            lines.rule(x, y, wide);
        }
        y
    }

    /// The end of the day: what got done, and how tomorrow begins.
    fn wrap(&self, lines: &Lines, day: &Day, x: f64, y: f64, wide: f64) -> f64 {
        let (look, done) = (lines.look, self.ivars().done.borrow().clone());
        let page = lines.form.page;
        self.pill(lines, "Done for today", x, y);
        let mut y = y + 40.0;
        lines.text(|f| &f.title, look.ink, "What got done", x, y, 42.0, wide);
        y += 56.0;
        let names: Vec<&str> = done.to.iter().map(String::as_str).collect();
        let mut rows = vec![];
        if day.is_known {
            rows.push(("Meetings", if day.all.is_empty() { "None today.".to_string() } else { day.held() }));
        }
        rows.push(("Mail", match done.sent { 0 => "None sent.".into(), 1 => format!("1 sent, to {}", day::list(&names, 3)), sent => format!("{sent} sent, to {}", day::list(&names, 3)) }));
        if !done.kept.is_empty() {
            rows.push(("Promises kept", done.kept.join("\n")));
        }
        for (name, words) in rows {
            page.part(name);
            lines.rule(x, y, wide);
            lines.text(|f| &f.plain, look.grey, name, x, y + 13.0, 22.0, 112.0);
            let mut high = 0.0;
            for line in words.lines().take(4) {
                page.part(&format!("{name}: {line}"));
                high += lines.paragraph(|f| &f.fact, look.ink, line, x + 126.0, y + 13.0 + high, 22.0, wide - 126.0, 2).0;
            }
            y += 26.0 + high;
        }
        page.part("tomorrow");
        lines.rule(x, y, wide);
        y += 28.0;
        self.pill(lines, "Tomorrow", x, y);
        y += 38.0;
        let moves = self.ivars().promises.borrow().iter().filter(|one| one.due < when::midnight(day.now, -2)).count();
        match &day.tomorrow {
            Some(event) => {
                let people = day::people(event);
                let names: Vec<String> = people.iter().map(|guest| day::called(guest)).collect();
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                y += lines.paragraph(|f| &f.lesser, look.ink, if event.title.is_empty() { "No title" } else { &event.title }, x, y, 30.0, wide, 2).0;
                let when = day::span(event.start, event.end);
                lines.text(|f| &f.people, look.grey, &if names.is_empty() { when } else { format!("{when}, with {}", day::list(&names, 3)) }, x, y + 2.0, 20.0, wide);
                y += 26.0;
            }
            None if day.is_known => {
                lines.text(|f| &f.lesser, look.ink, "Nothing in the calendar", x, y, 30.0, wide);
                y += 34.0;
            }
            None => {}
        }
        if moves > 0 {
            let words = if moves == 1 { "One promise is due by then.".into() } else { format!("{} promises are due by then.", day::number(moves)) };
            lines.text(|f| &f.people, look.grey, &words, x, y + 2.0, 20.0, wide);
            y += 26.0;
        }
        y += 14.0;
        let tomorrow = when::midnight(day.now, -1);
        lines.button(|f| &f.button, "See tomorrow", x, y, 44.0, 24.0, true, move || DispatchQueue::main().exec_async(move || {
            week::open();
            week::go(tomorrow);
        }));
        lines.link("Your week so far", x, y + 60.0, || DispatchQueue::main().exec_async(open_week));
        y + 84.0
    }

    /// The end of the week: with whom the time went, what got done, what is still open, and how Monday begins.
    fn wrap_week(&self, lines: &Lines, x: f64, y: f64, wide: f64) -> f64 {
        let (state, look, sun) = (self.ivars(), lines.look, self.ivars().sky.get().sun);
        let (week, (pace, before)) = (state.week.borrow().clone(), state.paces.get());
        let page = lines.form.page;
        let (is_over, now) = (wrap::is_over(&state.day.borrow()), week.now);
        self.pill(lines, if is_over { "Done for the week" } else { "This week so far" }, x, y);
        let mut y = y + 40.0;
        lines.text(|f| &f.title, look.ink, "Your week", x, y, 42.0, wide);
        y += 56.0;

        let (left, room) = (x + 126.0, wide - 126.0);
        if week.is_known {
            page.part("time with");
            lines.rule(x, y, wide);
            lines.text(|f| &f.plain, look.grey, "Time with", x, y + 13.0, 22.0, 112.0);
            y += 13.0;
            if week.with.is_empty() {
                lines.text(|f| &f.fact, look.ink, "Nobody. There was no meeting.", left, y, 22.0, room);
                y += 22.0;
            }
            let most = week.with.first().map_or(1, |one| one.minutes.max(1));
            for one in week.with.iter().take(5) {
                page.part(&format!("with {}", one.name));
                let (time, place) = (wrap::long(one.minutes), one.place.clone());
                let long = with_fonts(|f| f.people.width(&time)).ceil();
                lines.right(|f| &f.people, look.grey, &time, x + wide, y, 22.0);
                let used = lines.text(|f| &f.fact, look.ink, &one.name, left, y, 22.0, room - long - 14.0);
                let part = f64::from(one.minutes) / f64::from(most);
                lines.form.paint(rect(left, y + 25.0, room, 5.0), move |pen, _, area| {
                    pen.round(area, 2.5, &rgba(sun, if look.dark { 0.16 } else { 0.18 }));
                    pen.round(rect(area.origin.x, area.origin.y, (area.size.width * part).max(5.0), 5.0), 2.5, &rgb(sun));
                });
                if !place.is_empty() {
                    lines.form.hit(rect(left - 8.0, y - 2.0, used + 16.0, 26.0), 8.0, move || { let place = place.clone(); DispatchQueue::main().exec_async(move || { close(); client::open(&place); }) });
                }
                y += 40.0;
            }
            if week.with.len() > 5 {
                lines.text(|f| &f.people, look.grey, &format!("and {} more", week.with.len() - 5), left, y - 4.0, 20.0, room);
                y += 20.0;
            }
            y += 4.0;
        }

        let several = |all: &[String], none: &str| match all {
            [] => none.to_string(),
            all if all.len() <= 4 => all.join("\n"),
            all => format!("{}\nand {} more", all[..3].join("\n"), all.len() - 3),
        };
        let mut rows = vec![];
        if week.is_known && week.meetings > 0 {
            rows.push(("Meetings", format!("{}, for {} in all", week.meetings, wrap::long(week.minutes))));
        }
        rows.push(("Mail", format!("{} sent.{}", if pace.sent == 0 { "None".into() } else { pace.sent.to_string() }, pace::told(pace, before).map_or(String::new(), |told| format!("\n{told}")))));
        let kept = self.kept(week.from);
        rows.push(("Promises kept", several(&kept, "None noted.")));
        let open: Vec<String> = state.promises.borrow().iter().filter(|one| one.due < when::midnight(now, -1)).map(|one| one.words.clone()).collect();
        rows.push(("Still open", several(&open, "Nothing. You kept them all.")));
        for (name, words) in rows {
            page.part(name);
            lines.rule(x, y, wide);
            lines.text(|f| &f.plain, look.grey, name, x, y + 13.0, 22.0, 112.0);
            let mut high = 0.0;
            for line in words.lines() {
                page.part(&format!("{name}: {line}"));
                high += lines.paragraph(|f| &f.fact, look.ink, line, left, y + 13.0 + high, 22.0, room, 2).0;
            }
            y += 26.0 + high;
        }

        page.part("monday");
        lines.rule(x, y, wide);
        y += 28.0;
        self.pill(lines, "Monday", x, y);
        y += 38.0;
        let monday = wrap::next_monday(now);
        for event in week.monday.iter().take(3) {
            page.part(&format!("monday {}", event.id));
            let time = hand(event.start);
            lines.text(|f| &f.people, look.grey, &time, x, y, 24.0, 112.0);
            let people = day::people(event);
            let names: Vec<String> = people.iter().map(|guest| day::first(&day::called(guest)).to_string()).collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let title = if event.title.is_empty() { "No title" } else { &event.title };
            lines.text(|f| &f.fact, look.ink, &if names.is_empty() { title.to_string() } else { format!("{title}, with {}", day::list(&names, 2)) }, left, y, 24.0, room);
            y += 26.0;
        }
        if week.monday.is_empty() && week.is_known {
            lines.text(|f| &f.lesser, look.ink, "Nothing in the calendar", x, y, 30.0, wide);
            y += 34.0;
        }
        let mut more = vec![];
        if week.monday.len() > 3 {
            more.push(format!("{} more in the calendar.", day::number(week.monday.len() - 3)));
        }
        let due = state.promises.borrow().iter().filter(|one| one.due >= when::midnight(now, -1) && one.due < when::midnight(monday, -1)).count();
        if due > 0 {
            more.push(if due == 1 { "One promise is due by then.".into() } else { format!("{} promises are due by then.", day::number(due)) });
        }
        if !more.is_empty() {
            lines.text(|f| &f.people, look.grey, &more.join(" "), x, y + 2.0, 20.0, wide);
            y += 26.0;
        }
        y += 14.0;
        lines.button(|f| &f.button, "See Monday", x, y, 44.0, 24.0, true, move || DispatchQueue::main().exec_async(move || {
            week::open();
            week::go(monday);
        }));
        if !is_over {
            lines.link("Back to today", x, y + 60.0, || with_board(|board| {
                board.ivars().weekly.set(false);
                board.glide();
                board.ivars().over.get().inspect(|over| over.setNeedsDisplay(true));
            }));
            return y + 84.0;
        }
        y + 44.0
    }

    /// A word on the colour of the sun, over what it is about.
    fn pill(&self, lines: &Lines, words: &str, x: f64, y: f64) {
        let (look, sun) = (lines.look, self.ivars().sky.get().sun);
        let long = with_fonts(|f| f.date.width(words)).ceil();
        lines.form.paint(rect(x, y, long + 41.0, 28.0), move |pen, _, area| {
            pen.round(area, 14.0, &rgba(sun, if look.dark { 0.22 } else { 0.24 }));
            pen.disc(rect(area.origin.x + 11.0, area.origin.y + 10.0, 8.0, 8.0), &rgb(sun));
        });
        lines.text(|f| &f.date, look.ink, words, x + 26.0, y, 28.0, long);
    }

    /// The draft that is ready, with the way to look at it and send it. Nothing leaves from here.
    fn draft(&self, lines: &Lines, draft: u32, x: f64, y: f64, wide: f64) -> f64 {
        let look = lines.look;
        let mut words = String::new();
        with_mails(|mails| words = mails.written(draft));
        let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
        let count = with_fonts(|f| Pen::lines(&f.people, &words, wide - 30.0)).clamp(1, 4);
        let high = 12.0 + count as f64 * 20.0 + 34.0;
        lines.form.paint(rect(x, y, wide, high), move |pen, _, area| {
            pen.round(area, 16.0, &rgba(look.soft.0, look.soft.1));
            pen.border(area, 16.0, &rgba(0xffffff, if look.dark { 0.14 } else { 0.7 }));
        });
        lines.paragraph(|f| &f.people, look.ink, if words.is_empty() { "This draft has no words yet." } else { &words }, x + 15.0, y + 10.0, 20.0, wide - 30.0, count);
        let at = lines.link("Open and send", x + 15.0, y + 14.0 + count as f64 * 20.0, move || composer::open(Start::Draft(draft)));
        lines.link("Not now", x + 15.0 + at + 18.0, y + 14.0 + count as f64 * 20.0, || with_board(|board| {
            board.ivars().unfolded.set(None);
            board.glide();
        }));
        high
    }
}

/// How long the way is, and where its dots are, eight points apart.
fn length(way: &Way) -> f64 {
    way.line(0.0, 1.0).windows(2).map(|two| (two[1].0 - two[0].0).hypot(two[1].1 - two[0].1)).sum()
}

fn dots(way: &Way) -> Vec<(f64, f64)> {
    let count = (length(way) / 8.0) as usize;
    (0..=count).map(|n| way.point(n as f64 / count.max(1) as f64)).collect()
}

/// A line of light that grows out of nothing, with a softer one around it. It leaves out a disc of this size at its end.
fn trail(pen: &Pen, line: &[(f64, f64)], color: u32, without: Option<f64>) {
    let ([first, .., last], to) = (line, Some(&*pen.0)) else { return };
    let [red, green, blue] = [16, 8, 0].map(|shift| f64::from(color >> shift & 255) / 255.0);
    let Some(space) = CGColorSpace::new_device_rgb() else { return };
    CGContext::save_g_state(to);
    if let Some(size) = without {
        CGContext::add_rect(to, CGContext::clip_bounding_box(to));
        CGContext::add_ellipse_in_rect(to, rect(last.0 - size, last.1 - size, 2.0 * size, 2.0 * size));
        CGContext::eo_clip(to);
    }
    for (thick, much) in [(12.0, 0.12), (8.0, 0.16), (3.5, 1.0)] {
        // SAFETY: two colours with four parts each; a null pointer spreads them evenly.
        let Some(gradient) = (unsafe { CGGradient::with_color_components(Some(&space), [red, green, blue, 0.0, red, green, blue, much].as_ptr(), std::ptr::null(), 2) }) else { continue };
        CGContext::save_g_state(to);
        CGContext::begin_path(to);
        CGContext::move_to_point(to, first.0, first.1);
        line[1..].iter().for_each(|(x, y)| CGContext::add_line_to_point(to, *x, *y));
        CGContext::set_line_width(to, thick);
        CGContext::set_line_join(to, CGLineJoin::Round);
        // In one piece, or a seam would show wherever two pieces meet.
        CGContext::replace_path_with_stroked_path(to);
        CGContext::clip(to);
        CGContext::draw_linear_gradient(to, Some(&gradient), CGPoint::new(first.0, 0.0), CGPoint::new(last.0, 0.0), CGGradientDrawingOptions(3));
        CGContext::restore_g_state(to);
    }
    CGContext::restore_g_state(to);
}

/// Shows a conversation where the list is.
fn read(mail: u32) {
    // The button that did this is still at work, and its page goes.
    DispatchQueue::main().exec_async(move || {
        close();
        claude::go_to(mail);
    });
}

/// The same for what was said in a call.
fn hear(call: u32, at: Option<f32>) {
    DispatchQueue::main().exec_async(move || {
        close();
        calls::open_moment(call, at);
    });
}

fn leave_for(place: Place) {
    DispatchQueue::main().exec_async(move || with_window(|w| w.places.choose(place)));
}

/// Claude may read about meetings only when the person has said so, and they hear what that means before.
fn offer() {
    crate::ask(
        "Let Claude prepare your meetings?",
        "Before a meeting Claude gets its title, time and guests, and reads your mail with them. It says where things stand, what they wait for and what you promised. That goes to Anthropic without you asking each time, and counts towards your Claude account. You can turn it off in Settings, General, Brief.",
        &["Turn On".into()],
        |_| {
            crate::prefs::choose(|settings| settings.prepares_meetings = true);
            renew();
        },
    );
}

/// Opens Claude with a question about the meeting that the person sends themselves: in its app, or else in the browser.
pub fn to_claude(one: &Meeting, brief: Option<&Brief>) {
    let open = |scheme: &str| NSURL::URLWithString(&NSString::from_str(&notes::link(scheme, one, brief)));
    let space = NSWorkspace::sharedWorkspace();
    let app = open("claude").filter(|url| space.URLForApplicationToOpenURL(url).is_some());
    if let Some(url) = app.or_else(|| open("https")) {
        space.openURL(&url);
    }
}

/// Trial only: moves the sun and says what the page shows then.
pub fn told(time: Option<u32>) -> String {
    let mut words = String::new();
    with_board(|board| {
        if let Some(time) = time {
            board.ivars().seen.set(Some(time));
            board.paint(0.0);
        }
        let (date, hello, under) = board.head();
        words = format!("{date}\n{hello}\n{under}\n{}", board.ivars().sheet.get().map(|sheet| sheet.page.words()).unwrap_or_default());
    });
    words
}
