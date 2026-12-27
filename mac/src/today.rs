//! The day of the person beside their mail: what is next, and a place to draw something new. `side` lets it come from the right and go there again.
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

use agenda::work::Ask;
use engine::when;
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{NSAutoresizingMaskOptions as Fit, NSEvent, NSMenu, NSScrollView, NSView, NSViewController};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize};

use crate::button::{Button, Style};
use crate::draw::{Pen, Theme, rect, themed};
use crate::marks::{self, About, Is};
use crate::side::{self, Side};
use crate::touch::{Behind, Touch};
use crate::week::{self, Grid, Seen, is_in};
use crate::{card, plan, planner, settings};

const WIDE: f64 = 300.0;
/// The line with the name of the day, an event over the whole day, of which so many are shown at most, and the button at the foot.
const HEAD: f64 = 48.0;
const ROW: f64 = 22.0;
const ROWS: usize = 3;
const FOOT: f64 = 56.0;

const HELLO: &str = "Connect your Google calendar, and your day stands here beside your mail.";

#[derive(Default)]
pub struct State {
    scroll: OnceCell<Retained<NSScrollView>>,
    grid: OnceCell<Retained<Grid>>,
    /// Back, on, and a new event, or the way to a calendar while there is none.
    bar: RefCell<Vec<Retained<Button>>>,
    help: OnceCell<Retained<Button>>,
    /// Any moment of the day that is seen. Without one it is today, also when the next day begins.
    day: Cell<Option<u32>>,
    seen: RefCell<Rc<Seen>>,
    touch: Touch,
}

define_class!(
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "EmailToday"]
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

        #[unsafe(method_id(accessibilityChildren))]
        fn children(&self) -> Option<Retained<NSArray>> {
            let seen = self.ivars().seen.borrow().clone();
            let mut all = vec![About { words: self.title(), area: rect(16.0, 0.0, self.bounds().size.width - 90.0, HEAD), is: Is::Text }];
            all.extend(self.areas(&seen).into_iter().enumerate().map(|(n, (area, event))| {
                let this = self.retain();
                About { words: week::words(&seen.events[event].0), area, is: Is::Press(Rc::new(move || this.press(n))) }
            }));
            Some(marks::all(self, all))
        }
    }
);

thread_local! {
    static PANEL: OnceCell<(Retained<NSViewController>, Retained<Panel>)> = const { OnceCell::new() };
}

fn with_panel(f: impl FnOnce(&Panel)) {
    let panel = PANEL.with(|panel| panel.get().map(|(_, panel)| panel.clone()));
    if let Some(panel) = panel {
        f(&panel);
    }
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

/// It has just come into sight, so it begins with today.
pub fn opened() {
    with_panel(|panel| panel.go(None));
}

/// Something in the calendars is another one now.
pub fn renew() {
    with_panel(Panel::fill);
}

/// The event that is being put together stands somewhere else now.
pub fn ghosted() {
    PANEL.with(|panel| if let Some(grid) = panel.get().and_then(|(_, panel)| panel.ivars().grid.get()) { crate::touch::fade(grid) });
}

pub fn tick() {
    with_panel(|panel| {
        let state = panel.ivars();
        let is_over = state.day.get().is_none() && state.seen.borrow().days.last().is_some_and(|end| *end <= when::now());
        if is_over {
            panel.go(None);
        }
        state.grid.get().inspect(|grid| grid.setNeedsDisplay(true));
    });
}

pub fn dress() {
    with_panel(|panel| {
        panel.setNeedsDisplay(true);
        panel.ivars().grid.get().inspect(|grid| grid.setNeedsDisplay(true));
    });
}

impl Panel {
    fn new(mtm: MainThreadMarker, area: NSRect) -> Retained<Self> {
        // SAFETY: the usual way to make a view.
        let this: Retained<Self> = unsafe { msg_send![super(Self::alloc(mtm).set_ivars(State::default())), initWithFrame: area] };
        this.setWantsLayer(true);
        let (state, grid) = (this.ivars(), Grid::new(mtm, area.size.width));
        let scroll = grid.scroll();
        this.addSubview(&scroll);
        Touch::watch(&this, false);
        let bar = [
            Button::icon(mtm, (0.0, 0.0), |i| &i.back, 14.0, "Day Before", || with_panel(|panel| panel.step(1))),
            Button::icon(mtm, (0.0, 0.0), |i| &i.next, 14.0, "Day After", || with_panel(|panel| panel.step(-1))),
            Button::new(mtm, rect(0.0, 0.0, 100.0, 32.0), Some((|i| &i.plus, 14.0)), "New Event", "", Style::Framed, false, || with_panel(Panel::plan)),
        ];
        bar.iter().for_each(|button| this.addSubview(button));
        let help = Button::new(mtm, rect(0.0, 0.0, 100.0, 32.0), None, "Connect a Calendar", "", Style::Full, false, week::open);
        this.addSubview(&help);
        *state.bar.borrow_mut() = bar.into();
        state.help.set(help).ok();
        state.scroll.set(scroll).ok();
        state.grid.set(grid).ok();
        this
    }

    fn moment(&self) -> u32 {
        self.ivars().day.get().unwrap_or_else(when::now)
    }

    /// Goes to the day with this moment, or to today, and brings what matters of it to the top.
    fn go(&self, day: Option<u32>) {
        let now = when::now();
        let is_today = day.is_none_or(|day| when::midnight(day, 0) == when::midnight(now, 0));
        self.ivars().day.set(day.filter(|_| !is_today));
        self.fill();
        let days = self.ivars().seen.borrow().days.clone();
        if let [from, till] = &*days {
            planner::ask(Ask::See(*from, *till));
        }
        let starts = u32::from(settings::with(|settings| settings.day_starts));
        // What is over by now needs no room, but the hour before stays in sight.
        let top = if is_today { when::minute(now).saturating_sub(75).max(starts.min(when::minute(now)).saturating_sub(30)) } else { starts.saturating_sub(30) };
        self.ivars().grid.get().inspect(|grid| grid.begin(top));
    }

    fn step(&self, back: i32) {
        card::close();
        self.go(Some(when::midnight(self.moment(), back)));
    }

    /// Something new on the day that is seen.
    fn plan(&self) {
        match self.ivars().day.get() {
            Some(day) => plan::on_day(day),
            None => plan::blank(),
        }
    }

    fn fill(&self) {
        // Nobody sees it, so it is made again when it comes.
        if side::open() != Some(Side::Day) {
            return;
        }
        let (state, seen) = (self.ivars(), Seen::of(self.moment(), 1, false));
        state.seen.replace(seen.clone());
        state.grid.get().inspect(|grid| grid.see(seen));
        self.place();
    }

    /// Where the hours begin.
    fn top(&self) -> f64 {
        let rows = self.ivars().seen.borrow().bars.len().min(ROWS);
        HEAD + if rows == 0 { 0.0 } else { rows as f64 * ROW + 6.0 }
    }

    fn place(&self) {
        let state = self.ivars();
        let (Some(scroll), Some(grid), Some(help)) = (state.scroll.get(), state.grid.get(), state.help.get()) else { return };
        let (NSSize { width, height }, top, there) = (self.bounds().size, self.top(), week::is_connected());
        // While it slides it may be narrower than anything that stands in it.
        let width = width.max(200.0);
        scroll.setFrame(rect(1.0, top, width - 1.0, (height - top - FOOT).max(10.0)));
        grid.stretch(width - 1.0);
        scroll.setHidden(!there);
        if let [back, on, new] = &**state.bar.borrow() {
            back.setFrameOrigin(NSPoint::new(width - 72.0, (HEAD - 30.0) / 2.0));
            on.setFrameOrigin(NSPoint::new(width - 42.0, (HEAD - 30.0) / 2.0));
            new.setFrame(rect(12.0, height - FOOT + 12.0, width - 24.0, 32.0));
            [back, on, new].into_iter().for_each(|button| button.setHidden(!there));
        }
        help.setFrame(rect(((width - help.room()) / 2.0).round(), (height / 2.0).round(), help.room(), 32.0));
        help.setHidden(there);
        self.setNeedsDisplay(true);
    }

    fn title(&self) -> String {
        when::on_which_day(self.moment(), when::now())
    }

    /// The events over the whole day, which stand above the hours.
    fn areas(&self, seen: &Seen) -> Vec<(CGRect, usize)> {
        let wide = self.bounds().size.width - 24.0;
        seen.bars.iter().filter(|bar| bar.row < ROWS).map(|bar| (rect(12.0, HEAD + bar.row as f64 * ROW, wide, ROW - 2.0), bar.n)).collect()
    }

    fn at(&self, event: &NSEvent) -> Option<usize> {
        let at = self.convertPoint_fromView(event.locationInWindow(), None);
        self.areas(&self.ivars().seen.borrow()).iter().position(|(area, _)| is_in(area, at))
    }

    fn offers(&self, event: &NSEvent) -> Option<Retained<NSMenu>> {
        card::close();
        let seen = self.ivars().seen.borrow().clone();
        let (_, found) = *self.areas(&seen).get(self.at(event)?)?;
        Some(crate::quick::event(self.mtm(), &seen.events[found].0))
    }

    fn press(&self, n: usize) {
        let seen = self.ivars().seen.borrow().clone();
        if let Some((area, event)) = self.areas(&seen).get(n) {
            let (event, color) = &seen.events[*event];
            card::show(event, *color, *area, self);
        }
    }

    fn paint(&self, pen: &Pen, t: &Theme) {
        let NSSize { width, height } = self.bounds().size;
        pen.fill(self.bounds(), &t.white);
        pen.fill(rect(0.0, 0.0, 1.0, height), &t.line);
        if !week::is_connected() {
            let (wide, lines) = (width - 48.0, Pen::lines(&t.note, HELLO, width - 48.0));
            pen.text(&t.heading, &t.text, "My Day", 16.0, 0.0, HEAD, width - 32.0);
            pen.paragraph(&t.note, &t.grey, HELLO, 24.0, height / 2.0 - 24.0 - 18.0 * lines as f64, 18.0, wide, lines);
            return;
        }
        // "Tuesday, 29 December": the day in bold, and the date behind it in grey.
        let title = self.title();
        let (day, date) = title.split_once(", ").unwrap_or((&title, ""));
        let is_today = self.ivars().day.get().is_none();
        let day = if is_today { "Today" } else { day };
        let used = pen.text(&t.heading, &t.text, day, 16.0, 0.0, HEAD, width - 96.0);
        pen.text(&t.note, &t.grey, date, 16.0 + used + 7.0, 0.5, HEAD, (width - 96.0 - used - 7.0).max(0.0));
        let seen = self.ivars().seen.borrow().clone();
        for (n, (area, event)) in self.areas(&seen).into_iter().enumerate() {
            let (event, color) = &seen.events[event];
            week::bar(pen, t, event, *color, area, self.ivars().touch.behind(n) != Behind::Nothing);
        }
        pen.fill(rect(1.0, self.top() - 1.0, width, 1.0), &t.line);
        pen.fill(rect(1.0, height - FOOT, width, 1.0), &t.line);
    }
}
