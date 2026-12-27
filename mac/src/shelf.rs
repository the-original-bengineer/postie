//! What stands at the left beside the calendar, in the place of the mailboxes: a small month to go to any day, the calendars of the person, and those of other people.
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

use agenda::Calendar;
use agenda::work::Ask;
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{NSAnimatablePropertyContainer, NSAutoresizingMaskOptions as Fit, NSEvent, NSScrollView, NSScrollerStyle, NSView};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize};

use crate::draw::{Pen, Theme, account, rect, themed};
use crate::marks::{self, About, Is};
use crate::month::{self, Month};
use crate::touch::{Behind, Touch, glide, slide};
use crate::week::{self, is_in};
use crate::{mates, panes, planner, switch, with_window};

const EDGE: f64 = 10.0;
const LINE: f64 = 28.0;
const HEADING: f64 = 24.0;
const SLIDE: f64 = 0.24;

#[derive(Clone)]
enum Hit {
    /// Shows a calendar, or takes it out of sight.
    Show(Calendar),
    /// Away with the calendar of a colleague.
    Drop(Calendar),
    Add,
    Connect(String),
}

#[derive(Default)]
pub struct State {
    month: OnceCell<Retained<Month>>,
    heads: RefCell<Vec<(f64, String)>>,
    hits: RefCell<Vec<(CGRect, String, Hit)>>,
    touch: Touch,
}

define_class!(
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "EmailShelf"]
    #[ivars = State]
    pub struct Shelf;

    impl Shelf {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(setFrameSize:))]
        fn set_size(&self, size: NSSize) {
            let was = self.frame().size.width;
            // SAFETY: the method of the class above takes the same size.
            let () = unsafe { msg_send![super(self), setFrameSize: size] };
            if was != size.width {
                self.fill();
            }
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

        #[unsafe(method_id(accessibilityChildren))]
        fn children(&self) -> Option<Retained<NSArray>> {
            let mut all: Vec<About> = self.ivars().heads.borrow().iter().map(|(y, words)| About { words: words.clone(), area: rect(EDGE, *y, self.bounds().size.width - 2.0 * EDGE, HEADING), is: Is::Text }).collect();
            all.extend(self.ivars().hits.borrow().iter().enumerate().map(|(n, (area, words, hit))| {
                let this = self.retain();
                let press: Rc<dyn Fn()> = Rc::new(move || this.press(n));
                About { words: words.clone(), area: *area, is: if let Hit::Show(one) = hit { Is::Pick(one.shown, press) } else { Is::Press(press) } }
            }));
            Some(marks::all(self, all))
        }
    }
);

thread_local! {
    static SHELF: OnceCell<(Retained<NSScrollView>, Retained<Shelf>)> = const { OnceCell::new() };
    /// The days that the calendar shows.
    static DAYS: Cell<(u32, u32)> = const { Cell::new((0, 0)) };
    /// Counts how often the sides changed, so that the end of an older slide hides nothing.
    static TURN: Cell<u32> = const { Cell::new(0) };
}

fn with_shelf(f: impl FnOnce(&NSScrollView, &Shelf)) {
    if let Some((scroll, shelf)) = SHELF.with(|shelf| shelf.get().cloned()) {
        f(&scroll, &shelf);
    }
}

/// The calendar shows these days now, from one midnight up to another.
pub fn mark(from: u32, till: u32) {
    DAYS.set((from, till));
    with_shelf(|_, shelf| if let Some(month) = shelf.ivars().month.get() { month.mark(from, till) });
}

/// Something in the calendars is another one now.
pub fn renew() {
    switch::renew();
    with_shelf(|_, shelf| shelf.fill());
}

pub fn dress() {
    with_shelf(|_, shelf| {
        shelf.setNeedsDisplay(true);
        shelf.ivars().month.get().inspect(|month| month.setNeedsDisplay(true));
    });
}

/// The mailboxes have this room now, so this has it as well.
pub fn fit(area: NSRect) {
    with_shelf(|scroll, _| scroll.setFrame(area));
}

/// Shows what stands in it in the size that the person has chosen for the interface.
pub fn enlarge() {
    with_shelf(|scroll, _| panes::enlarge(scroll));
}

/// The calendar has come and this slides in over the mailboxes, or the other way round.
pub fn turn(calendar: bool) {
    switch::turn(calendar);
    with_window(|w| {
        let Some(places) = w.places.enclosingScrollView() else { return };
        // SAFETY: the ground lives as long as what stands on it.
        let Some(ground) = (unsafe { places.superview() }) else { return };
        if calendar && SHELF.with(|shelf| shelf.get().is_none()) {
            let (scroll, shelf) = Shelf::new(w.window.mtm(), places.frame());
            scroll.setHidden(true);
            ground.addSubview(&scroll);
            SHELF.with(|own| own.set((scroll, shelf)).ok());
            enlarge();
            renew();
        }
        let turn = TURN.get() + 1;
        TURN.set(turn);
        with_shelf(|shelf, _| {
            shelf.setFrame(places.frame());
            let (come, go): (Retained<NSView>, Retained<NSView>) = (shelf.retain().into_super(), places.retain().into_super());
            let (come, go) = if calendar { (come, go) } else { (go, come) };
            let to = come.frame().origin;
            // It comes from the side where its word stands on the slider.
            let from = NSPoint::new(to.x + if calendar { 28.0 } else { -28.0 }, to.y);
            come.setAlphaValue(0.0);
            come.setHidden(false);
            slide(&come, from, SLIDE);
            let gone = go.clone();
            glide(SLIDE, move || {
                come.animator().setAlphaValue(1.0);
                go.animator().setAlphaValue(0.0);
            }, move || if TURN.get() == turn { gone.setHidden(true) });
        });
    });
}

/// Where the card with the people hangs: at the line that opens it, or at the edge of the window while nobody sees that line.
pub fn place_to_add() -> Option<(Retained<NSView>, CGRect)> {
    let mut place = None;
    with_shelf(|_, shelf| {
        let line = shelf.ivars().hits.borrow().iter().find(|one| matches!(one.2, Hit::Add)).map(|one| one.0);
        if let Some(line) = line && !shelf.isHiddenOrHasHiddenAncestor() && shelf.window().is_some() {
            shelf.scrollRectToVisible(line);
            if shelf.visibleRect().size.width > line.size.width / 2.0 {
                place = Some((shelf.retain().into_super(), line));
            }
        }
    });
    if place.is_none() {
        with_window(|w| place = w.window.contentView().map(|all| { let high = all.bounds().size.height; (all, rect(0.0, high / 2.0, 8.0, 1.0)) }));
    }
    place
}

impl Shelf {
    fn new(mtm: MainThreadMarker, area: NSRect) -> (Retained<NSScrollView>, Retained<Self>) {
        // SAFETY: the usual way to make a view.
        let this: Retained<Self> = unsafe { msg_send![super(Self::alloc(mtm).set_ivars(State::default())), initWithFrame: rect(0.0, 0.0, area.size.width, month::HIGH)] };
        this.setWantsLayer(true);
        this.setAutoresizingMask(Fit::ViewWidthSizable);
        Touch::watch(&this, false);
        let month = Month::new(mtm, rect(EDGE, 2.0, area.size.width - 2.0 * EDGE, month::HIGH), week::go);
        this.addSubview(&month);
        let (from, till) = DAYS.get();
        if till > 0 {
            month.mark(from, till);
        }
        this.ivars().month.set(month).ok();
        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), area);
        scroll.setAutoresizingMask(Fit::ViewWidthSizable | Fit::ViewHeightSizable);
        scroll.setAutomaticallyAdjustsContentInsets(false);
        scroll.setHasVerticalScroller(true);
        scroll.setScrollerStyle(NSScrollerStyle::Overlay);
        scroll.setDrawsBackground(false);
        scroll.setDocumentView(Some(&this));
        (scroll, this)
    }

    /// Puts everything at its place, as the calendars are now.
    fn fill(&self) {
        // Beside a mouse the bar stands next to the page, which has less room then, and would move sideways if it were wider.
        let room = self.enclosingScrollView().map_or(self.bounds().size.width, |scroll| scroll.contentSize().width);
        let (state, book, wide) = (self.ivars(), planner::book(), room - 2.0 * EDGE);
        let (mut heads, mut hits) = (vec![], vec![]);
        let mut y = 2.0;
        if let Some(month) = state.month.get() {
            month.setHidden(book.calendars.is_empty());
            month.setFrame(rect(EDGE, y, wide.max(70.0), month::HIGH));
            month.setNeedsDisplay(true);
        }
        if !book.calendars.is_empty() {
            y += month::HIGH + 16.0;
            let mut accounts: Vec<&str> = vec![];
            for one in &book.calendars {
                if !accounts.contains(&one.account.as_str()) {
                    accounts.push(&one.account);
                }
            }
            let show = |one: &Calendar, y: f64, less: f64| (rect(EDGE, y, wide - less, LINE), one.name.clone(), Hit::Show(one.clone()));
            for address in &accounts {
                // With one account it goes without saying whose they are.
                heads.push((y, if accounts.len() == 1 { "My Calendars".to_string() } else { (*address).to_string() }));
                y += HEADING;
                if book.locked.contains(*address) {
                    hits.push((rect(EDGE, y, wide, LINE), format!("Connect {address} again"), Hit::Connect((*address).into())));
                    y += LINE;
                }
                for one in book.calendars.iter().filter(|one| one.account == *address && !one.is_guest) {
                    hits.push(show(one, y, 0.0));
                    y += LINE;
                }
                y += 14.0;
            }
            heads.push((y, "People".into()));
            y += HEADING;
            for one in book.calendars.iter().filter(|one| one.is_guest) {
                hits.push((rect(EDGE + wide - 26.0, y + 2.0, 24.0, LINE - 4.0), format!("Remove {}", one.name), Hit::Drop(one.clone())));
                hits.push(show(one, y, 28.0));
                y += LINE;
            }
            hits.push((rect(EDGE, y, wide, LINE), "Add a Colleague".into(), Hit::Add));
            y += LINE + 14.0;
        }
        let apart: Vec<String> = planner::accounts().into_iter().filter(|one| !planner::is_connected(one)).collect();
        if !apart.is_empty() {
            heads.push((y, "Not Connected".into()));
            y += HEADING;
            for address in apart {
                hits.push((rect(EDGE, y, wide, LINE), format!("Connect {address}"), Hit::Connect(address)));
                y += LINE;
            }
        }
        state.heads.replace(heads);
        state.hits.replace(hits);
        let size = NSSize::new(room, y + 14.0);
        if self.frame().size.height != size.height || (self.frame().size.width - room).abs() > 0.5 {
            self.setFrameSize(size);
        }
        self.setNeedsDisplay(true);
    }

    fn at(&self, event: &NSEvent) -> Option<usize> {
        let at = self.convertPoint_fromView(event.locationInWindow(), None);
        self.ivars().hits.borrow().iter().position(|(area, ..)| is_in(area, at))
    }

    fn press(&self, n: usize) {
        let hit = self.ivars().hits.borrow().get(n).map(|(_, _, hit)| hit.clone());
        match hit {
            Some(Hit::Show(one)) => planner::ask(Ask::Show { account: one.account, id: one.id, on: !one.shown }),
            Some(Hit::Drop(one)) => planner::ask(Ask::Drop { account: one.account, address: one.id }),
            Some(Hit::Connect(address)) => planner::connect(&address),
            Some(Hit::Add) => mates::open(),
            None => {}
        }
    }

    /// Nothing is drawn behind the lines, so that the material of the sidebar shows.
    fn paint(&self, pen: &Pen, t: &Theme) {
        let (state, width) = (self.ivars(), self.bounds().size.width);
        for (y, words) in state.heads.borrow().iter() {
            pen.text(&t.tag, &t.grey, words, EDGE + 8.0, *y, HEADING - 4.0, width - 2.0 * EDGE - 16.0);
        }
        for (n, (area, words, hit)) in state.hits.borrow().iter().enumerate() {
            let (x, y, wide, high) = (area.origin.x, area.origin.y, area.size.width, area.size.height);
            let over = state.touch.behind(n) != Behind::Nothing;
            state.touch.draw(pen, t, n, *area, 7.0);
            match hit {
                Hit::Show(one) => {
                    let (color, tick) = (account(one.color, t.dark), rect(x + 8.0, y + 7.0, 14.0, 14.0));
                    if one.shown {
                        pen.round(tick, 4.0, &color);
                        pen.icon(&t.icons.check, x + 10.0, y + 9.0, 10.0, &t.white);
                    } else {
                        pen.border(tick, 4.0, &color);
                    }
                    let grey = !one.shown || !one.trouble.is_empty();
                    pen.text(&t.side, if grey { &t.grey } else { &t.text }, words, x + 30.0, y, high, wide - 36.0);
                }
                Hit::Drop(_) => pen.icon(&t.icons.close, x + 6.0, y + 6.0, 12.0, if over { &t.text } else { &t.faint }),
                Hit::Add => {
                    pen.icon(&t.icons.plus, x + 7.0, y + 6.0, 16.0, &t.accent);
                    pen.text(&t.side, &t.accent, words, x + 30.0, y, high, wide - 34.0);
                }
                Hit::Connect(_) => _ = pen.text(&t.side, &t.accent, words, x + 8.0, y, high, wide - 14.0),
            }
        }
    }
}
