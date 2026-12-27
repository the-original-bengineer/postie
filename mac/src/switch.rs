//! The slider at the top of the sidebar, with the mail on one side and the calendar on the other.
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSAccessibility, NSAnimatablePropertyContainer, NSAutoresizingMaskOptions as Fit, NSColor, NSDragOperation, NSDraggingInfo, NSEvent, NSView};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSString};

use crate::draw::{Pen, rect, rgba, themed};
use crate::marks::{self, About, Is};
use crate::touch::{Touch, fade, glide};
use crate::{planner, week};

/// So much room it takes at the top of the sidebar.
pub const HIGH: f64 = 46.0;
const TOP: f64 = 4.0;
const TRACK: f64 = 34.0;
const EDGE: f64 = 10.0;
/// Between the track and the knob in it.
const AIR: f64 = 3.0;
const ROUND: f64 = 14.0;
/// So long mail is held over the calendar before that opens, in milliseconds.
const HOLD: u64 = 450;
const SIDES: [&str; 2] = ["Mail", "Calendar"];

#[derive(Default)]
pub struct State {
    knob: OnceCell<Retained<NSView>>,
    words: OnceCell<Retained<Words>>,
    touch: Touch,
    /// The calendar is there.
    on: Cell<bool>,
    /// The knob goes with the pointer: how far from its left edge it was taken, and whether it has moved.
    held: Cell<Option<(f64, bool)>>,
    /// Mail is held over the calendar, and how often that began, so that an old wait changes nothing.
    is_over: Cell<bool>,
    waits: Cell<u32>,
}

define_class!(
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "EmailSwitch"]
    #[ivars = State]
    pub struct Switch;

    impl Switch {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        /// What lies on it takes no clicks.
        #[unsafe(method_id(hitTest:))]
        fn hit(&self, at: NSPoint) -> Option<Retained<NSView>> {
            // SAFETY: the method of the class above takes the same point.
            let hit: Option<Retained<NSView>> = unsafe { msg_send![super(self), hitTest: at] };
            hit.map(|_| objc2::Message::retain(self).into_super())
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
            themed(|t| pen.round(self.track(), ROUND + AIR, &t.pill));
        }

        #[unsafe(method(mouseMoved:))]
        fn moved(&self, event: &NSEvent) {
            self.over(self.side(self.x(event)));
        }

        #[unsafe(method(mouseEntered:))]
        fn entered(&self, event: &NSEvent) {
            self.over(self.side(self.x(event)));
        }

        #[unsafe(method(mouseExited:))]
        fn exited(&self, _event: &NSEvent) {
            self.over(None);
        }

        #[unsafe(method(mouseDown:))]
        fn down(&self, event: &NSEvent) {
            let (x, knob) = (self.x(event), self.spot());
            let on_it = (knob.origin.x..knob.origin.x + knob.size.width).contains(&x);
            self.ivars().held.set(on_it.then_some((x - knob.origin.x, false)));
            self.ivars().touch.down(self, self.side(x));
        }

        /// The knob can be pulled over as well.
        #[unsafe(method(mouseDragged:))]
        fn dragged(&self, event: &NSEvent) {
            let state = self.ivars();
            if let (Some((from, _)), Some(knob)) = (state.held.get(), state.knob.get()) {
                let (track, spot) = (self.track(), self.spot());
                let x = (self.x(event) - from).clamp(track.origin.x + AIR, track.origin.x + track.size.width - AIR - spot.size.width);
                if state.held.get().is_some_and(|held| held.1) || (x - spot.origin.x).abs() > 3.0 {
                    state.held.set(Some((from, true)));
                    knob.setFrameOrigin(NSPoint::new(x, spot.origin.y));
                }
            }
        }

        #[unsafe(method(mouseUp:))]
        fn up(&self, event: &NSEvent) {
            let state = self.ivars();
            let pressed = state.touch.up(self, self.side(self.x(event)));
            if let (Some((_, true)), Some(knob)) = (state.held.take(), state.knob.get()) {
                let middle = knob.frame().origin.x + knob.frame().size.width / 2.0;
                let calendar = middle > self.bounds().size.width / 2.0;
                if calendar == state.on.get() { self.slide() } else { choose(calendar) }
            } else if let Some(side) = pressed {
                choose(side == 1);
            }
        }

        /// Whoever holds mail over the calendar for a moment gets there with it.
        #[unsafe(method(draggingEntered:))]
        fn drag_entered(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            self.wait(info)
        }

        #[unsafe(method(draggingUpdated:))]
        fn drag_moved(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            self.wait(info)
        }

        #[unsafe(method(draggingExited:))]
        fn drag_left(&self, _info: Option<&ProtocolObject<dyn NSDraggingInfo>>) {
            self.ivars().waits.set(self.ivars().waits.get() + 1);
            self.ivars().is_over.set(false);
            self.over(None);
        }

        #[unsafe(method_id(accessibilityChildren))]
        fn children(&self) -> Option<Retained<NSArray>> {
            let wide = self.bounds().size.width / 2.0;
            let all = SIDES.iter().enumerate().map(|(n, name)| {
                let open = planner::unanswered();
                let words = if n == 1 && open > 0 { format!("{name}, {open} without an answer") } else { (*name).into() };
                About { words, area: rect(wide * n as f64, 0.0, wide, HIGH), is: Is::Pick((n == 1) == self.ivars().on.get(), Rc::new(move || choose(n == 1))) }
            }).collect();
            Some(marks::all(self, all))
        }
    }
);

#[derive(Default)]
pub struct WordsState {
    on: Cell<bool>,
    over: Cell<Option<usize>>,
    /// What was drawn last, so that a word from Google does not blend when nothing has changed.
    open: RefCell<String>,
}

define_class!(
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "EmailSwitchWords"]
    #[ivars = WordsState]
    /// The names of both sides, over the knob.
    pub struct Words;

    impl Words {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(isAccessibilityElement))]
        fn is_element(&self) -> bool {
            false
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let Some(pen) = Pen::current() else { return };
            let (state, NSSize { width, height }) = (self.ivars(), self.bounds().size);
            let half = width / 2.0;
            themed(|t| for (n, name) in SIDES.into_iter().enumerate() {
                let mine = (n == 1) == state.on.get();
                let (font, icon) = (if mine { &t.chosen } else { &t.side }, if n == 0 { &t.icons.email } else { &t.icons.today });
                let ink = if mine || state.over.get() == Some(n) { &t.text } else { &t.grey };
                let open = state.open.borrow();
                let count = if n == 1 && !open.is_empty() { t.tag.width(&open).max(7.0) + 9.0 } else { 0.0 };
                let more = if count > 0.0 { count + 6.0 } else { 0.0 };
                // In a narrow sidebar the words matter more than the picture before them.
                let picture = if half - 16.0 >= font.width(name) + more + 21.0 { 21.0 } else { 0.0 };
                let whole = font.width(name) + picture + more;
                let mut x = half * n as f64 + ((half - whole) / 2.0).max(4.0);
                if picture > 0.0 {
                    pen.icon(icon, x, (height - 15.0) / 2.0, 15.0, if mine { &t.accent } else { ink });
                    x += picture;
                }
                x += pen.text(font, ink, name, x, 0.0, height, half - 8.0);
                if count > 0.0 {
                    let badge = rect(x + 6.0, (height - 16.0) / 2.0, count, 16.0);
                    pen.round(badge, 8.0, &t.accent);
                    pen.text(&t.tag, &t.on_accent, &open, badge.origin.x + (count - t.tag.width(&open)) / 2.0, badge.origin.y, 16.0, count);
                }
            });
        }
    }
);

thread_local! {
    static SWITCH: OnceCell<Retained<Switch>> = const { OnceCell::new() };
}

fn with_switch(f: impl FnOnce(&Switch)) {
    if let Some(switch) = SWITCH.with(|switch| switch.get().cloned()) {
        f(&switch);
    }
}

/// Goes to the calendar, or back to where the person was in their mail.
fn choose(calendar: bool) {
    // The brief lies over both.
    if !calendar && crate::brief::is_shown() {
        return crate::brief::to_mail();
    }
    match (calendar, week::is_shown()) {
        (true, false) => week::open(),
        (false, true) => week::toggle(),
        // The knob was let go before it was over.
        _ => with_switch(Switch::slide),
    }
}

/// The calendar has come, or it has gone.
pub fn turn(calendar: bool) {
    with_switch(|switch| {
        switch.ivars().on.set(calendar);
        switch.ivars().words.get().inspect(|words| {
            words.ivars().on.set(calendar);
            fade(words);
        });
        switch.slide();
    });
}

/// How many invites wait for an answer may be another number now.
pub fn renew() {
    with_switch(|switch| if let Some(words) = switch.ivars().words.get() {
        let open = Some(planner::unanswered()).filter(|n| *n > 0).map(|n| n.to_string()).unwrap_or_default();
        if *words.ivars().open.borrow() != open {
            words.ivars().open.replace(open);
            fade(words);
        }
    });
}

pub fn dress() {
    with_switch(Switch::redress);
}

/// The slider for the top of a sidebar that is so wide.
pub fn new(mtm: MainThreadMarker, wide: f64) -> Retained<Switch> {
    // SAFETY: the usual way to make a view.
    let this: Retained<Switch> = unsafe { msg_send![super(Switch::alloc(mtm).set_ivars(State::default())), initWithFrame: rect(0.0, 0.0, wide, HIGH)] };
    this.setWantsLayer(true);
    this.setAutoresizingMask(Fit::ViewWidthSizable | Fit::ViewMaxYMargin);
    this.setAccessibilityLabel(Some(&NSString::from_str("Mail or Calendar")));
    Touch::watch(&this, false);
    this.registerForDraggedTypes(&NSArray::from_retained_slice(&[NSString::from_str(crate::list::DRAG)]));
    let knob = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, 10.0, 10.0));
    knob.setWantsLayer(true);
    // SAFETY: as above.
    let words: Retained<Words> = unsafe { msg_send![super(Words::alloc(mtm).set_ivars(WordsState::default())), initWithFrame: rect(0.0, 0.0, 10.0, 10.0)] };
    words.setWantsLayer(true);
    this.addSubview(&knob);
    this.addSubview(&words);
    this.ivars().knob.set(knob).ok();
    this.ivars().words.set(words).ok();
    this.redress();
    this.place();
    SWITCH.with(|switch| switch.set(this.clone()).ok());
    this
}

impl Switch {
    fn track(&self) -> CGRect {
        rect(EDGE, TOP, (self.bounds().size.width - 2.0 * EDGE).max(20.0), TRACK)
    }

    /// Where the knob belongs.
    fn spot(&self) -> CGRect {
        let track = self.track();
        let wide = track.size.width / 2.0 - AIR;
        rect(track.origin.x + AIR + if self.ivars().on.get() { wide } else { 0.0 }, track.origin.y + AIR, wide, TRACK - 2.0 * AIR)
    }

    fn place(&self) {
        let state = self.ivars();
        if let (Some(knob), Some(words)) = (state.knob.get(), state.words.get()) {
            knob.setFrame(self.spot());
            words.setFrame(self.track());
            words.setNeedsDisplay(true);
            self.setNeedsDisplay(true);
        }
    }

    /// Lets the knob go to its place.
    fn slide(&self) {
        if let Some(knob) = self.ivars().knob.get().cloned() {
            let to = self.spot().origin;
            glide(0.24, move || knob.animator().setFrameOrigin(to), || {});
        }
    }

    /// Mail is held over one of the sides. The other one opens after a moment, as folders do.
    fn wait(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
        let state = self.ivars();
        let is_over = !state.on.get() && week::is_connected() && self.side(self.convertPoint_fromView(info.draggingLocation(), None).x) == Some(1);
        if state.is_over.replace(is_over) != is_over {
            self.over(is_over.then_some(1));
            let wait = state.waits.get() + 1;
            state.waits.set(wait);
            if is_over {
                crate::later(HOLD, move || with_switch(|switch| if switch.ivars().is_over.get() && switch.ivars().waits.get() == wait {
                    switch.ivars().is_over.set(false);
                    week::open();
                }));
            }
        }
        NSDragOperation::None
    }

    fn x(&self, event: &NSEvent) -> f64 {
        self.convertPoint_fromView(event.locationInWindow(), None).x
    }

    fn side(&self, x: f64) -> Option<usize> {
        let track = self.track();
        (track.origin.x..track.origin.x + track.size.width).contains(&x).then(|| usize::from(x > track.origin.x + track.size.width / 2.0))
    }

    fn over(&self, side: Option<usize>) {
        if let Some(words) = self.ivars().words.get() && words.ivars().over.replace(side) != side {
            fade(words);
        }
    }

    fn redress(&self) {
        let state = self.ivars();
        self.setNeedsDisplay(true);
        state.words.get().inspect(|words| words.setNeedsDisplay(true));
        if let Some(layer) = state.knob.get().and_then(|knob| knob.layer()) {
            themed(|t| {
                // On a dark ground the knob is lighter than its track, and there no shadow can be seen.
                let ground = if t.dark { rgba(0xffffff, 0.2) } else { rgba(0xffffff, 1.0) };
                layer.setBackgroundColor(Some(&ground));
                layer.setCornerRadius(ROUND);
                layer.setShadowColor(Some(&NSColor::blackColor().CGColor()));
                layer.setShadowOpacity(if t.dark { 0.0 } else { 0.2 });
                layer.setShadowRadius(1.5);
                layer.setShadowOffset(NSSize::new(0.0, -1.0));
            });
        }
    }
}
