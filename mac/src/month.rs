//! A leaf with one month, small enough for the sidebar and for a card that picks a day.
use std::cell::{Cell, OnceCell};
use std::rc::Rc;

use agenda::grid;
use engine::when;
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{NSEvent, NSView};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSArray, NSPoint, NSRect};

use crate::draw::{Pen, rect, themed};
use crate::marks::{self, About, Is};
use crate::touch::Touch;

/// The line with the name of the month, the one with the days, and a week.
const HEAD: f64 = 28.0;
const NAMES: f64 = 20.0;
const WEEK: f64 = 25.0;
pub const HIGH: f64 = HEAD + NAMES + 6.0 * WEEK;
const DISC: f64 = 23.0;

type Then = Box<dyn Fn(u32)>;

#[derive(Default)]
pub struct State {
    /// Any moment of the month that is seen, and the days that are marked in it, from one midnight up to but not including another.
    month: Cell<u32>,
    marked: Cell<(u32, u32)>,
    first: Cell<usize>,
    touch: Touch,
    then: OnceCell<Then>,
}

define_class!(
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "EmailMonth"]
    #[ivars = State]
    pub struct Month;

    impl Month {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            if let Some(pen) = Pen::current() {
                self.paint(&pen);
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
            let (marked, now) = (self.ivars().marked.get(), when::now());
            let all = self.areas().into_iter().enumerate().map(|(n, (area, day))| {
                let this = self.retain();
                let press: Rc<dyn Fn()> = Rc::new(move || this.press(n));
                match day {
                    Some(day) => About { words: when::on_which_day(day, now), area, is: Is::Pick((marked.0..marked.1).contains(&day), press) },
                    None => About { words: if n == 0 { "Month before".into() } else { "Month after".into() }, area, is: Is::Press(press) },
                }
            }).collect();
            Some(marks::all(self, all))
        }
    }
);

fn is_in(area: &CGRect, at: NSPoint) -> bool {
    (area.origin.x..area.origin.x + area.size.width).contains(&at.x) && (area.origin.y..area.origin.y + area.size.height).contains(&at.y)
}

impl Month {
    /// `then` gets the midnight of the day that was pressed.
    pub fn new(mtm: MainThreadMarker, area: NSRect, then: impl Fn(u32) + 'static) -> Retained<Self> {
        let state = State { month: Cell::new(when::now()), first: Cell::new(crate::week::first()), ..State::default() };
        state.then.set(Box::new(then)).ok();
        // SAFETY: the usual way to make a view.
        let this: Retained<Self> = unsafe { msg_send![super(Self::alloc(mtm).set_ivars(state)), initWithFrame: area] };
        this.setWantsLayer(true);
        Touch::watch(&this, false);
        this
    }

    /// Marks these days. The month with the first of them comes, unless it is seen already.
    pub fn mark(&self, from: u32, till: u32) {
        let state = self.ivars();
        if state.marked.replace((from, till)) != (from, till) {
            let is_seen = grid::month(state.month.get(), state.first.get()).iter().any(|(day, inside)| *inside && (from..till).contains(day));
            if !is_seen {
                state.month.set(from);
            }
        }
        self.setNeedsDisplay(true);
    }

    /// The way to the month before and to the one after, and then the days.
    fn areas(&self) -> Vec<(CGRect, Option<u32>)> {
        let (state, wide) = (self.ivars(), self.bounds().size.width);
        let column = wide / 7.0;
        let mut all = vec![(rect(wide - 52.0, 1.0, 26.0, 26.0), None), (rect(wide - 26.0, 1.0, 26.0, 26.0), None)];
        all.extend(grid::month(state.month.get(), state.first.get()).into_iter().enumerate().map(|(n, (day, _))| {
            (rect((n % 7) as f64 * column, HEAD + NAMES + (n / 7) as f64 * WEEK, column, WEEK), Some(day))
        }));
        all
    }

    fn at(&self, event: &NSEvent) -> Option<usize> {
        let at = self.convertPoint_fromView(event.locationInWindow(), None);
        self.areas().iter().position(|(area, _)| is_in(area, at))
    }

    fn press(&self, n: usize) {
        let state = self.ivars();
        match self.areas().get(n) {
            Some((_, Some(day))) => if let Some(then) = state.then.get() { then(*day) },
            Some((_, None)) => {
                state.month.set(grid::other_month(state.month.get(), n == 1));
                self.setNeedsDisplay(true);
            }
            None => {}
        }
    }

    fn paint(&self, pen: &Pen) {
        let (state, wide) = (self.ivars(), self.bounds().size.width);
        let (days, marked, today) = (grid::month(state.month.get(), state.first.get()), state.marked.get(), when::midnight(when::now(), 0));
        let column = wide / 7.0;
        themed(|t| {
            pen.text(&t.answer, &t.text, &when::month(state.month.get()), 6.0, 0.0, HEAD, wide - 64.0);
            let areas = self.areas();
            for (n, icon) in [&t.icons.back, &t.icons.next].into_iter().enumerate() {
                let area = areas[n].0;
                state.touch.draw(pen, t, n, area, 13.0);
                pen.icon(icon, area.origin.x + 7.0, area.origin.y + 7.0, 12.0, &t.grey);
            }
            for n in 0..7 {
                let name = &when::DAYS[(state.first.get() + n) % 7][..1];
                pen.text(&t.tag, &t.grey, name, n as f64 * column + (column - t.tag.width(name)) / 2.0, HEAD, NAMES, column);
            }
            // A week that is marked is one bar from side to side.
            let in_mark: Vec<usize> = days.iter().enumerate().filter(|(_, (day, _))| (marked.0..marked.1).contains(day)).map(|(n, _)| n).collect();
            if in_mark.len() > 1 {
                let (first, last) = (in_mark[0], in_mark[in_mark.len() - 1]);
                for row in first / 7..=last / 7 {
                    let (from, till) = (if row == first / 7 { first % 7 } else { 0 }, if row == last / 7 { last % 7 } else { 6 });
                    pen.round(rect(from as f64 * column, HEAD + NAMES + row as f64 * WEEK + 1.0, (till - from + 1) as f64 * column, WEEK - 2.0), 11.0, &t.idle);
                }
            }
            for (n, ((area, _), (day, inside))) in areas[2..].iter().zip(&days).enumerate() {
                let disc = rect(area.origin.x + (column - DISC) / 2.0, area.origin.y + (WEEK - DISC) / 2.0, DISC, DISC);
                let is_alone = in_mark.len() == 1 && in_mark[0] == n;
                if *day == today {
                    pen.disc(disc, &t.accent);
                } else if is_alone {
                    pen.disc(disc, &t.idle);
                }
                if *day != today {
                    state.touch.draw(pen, t, n + 2, disc, DISC / 2.0);
                }
                let (_, number) = when::leaf(*day);
                let (font, ink) = if *day == today { (&t.tag, &t.on_accent) } else { (&t.time, if *inside { &t.text } else { &t.faint }) };
                pen.text(font, ink, &number, area.origin.x + (column - font.width(&number)) / 2.0, area.origin.y, WEEK, column);
            }
        });
    }
}
