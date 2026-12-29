//! A panel that flows out of a button as a drop of the glass of macOS 26, and back into it. The drop comes out from under the upper edge of its window, grows into the panel, and lets go of a smaller one that runs back. macOS lets the two
//! run together by itself while they are near. An older macOS gets the same motion on a plain ground. What moves it are the springs of `drops`.
use std::cell::{Cell, OnceCell, RefCell};
use std::time::Instant;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSAutoresizingMaskOptions as Fit, NSCursor, NSGlassEffectContainerView, NSGlassEffectView, NSView};
use objc2_core_foundation::CGSize;
use objc2_core_graphics::CGPath;
use objc2_foundation::{NSPoint, NSRunLoop, NSRunLoopCommonModes, NSSize};
use objc2_quartz_core::{CADisplayLink, CALayer, CATransaction};

use crate::draw::{rect, rgb, rgba, themed};
use crate::drops::Spring;
use crate::forms::Page;
use crate::glass;
use crate::spark::Light;
use crate::touch::is_still;

/// How round the panel is, and how far it stays from the edges of its window.
pub const ROUND: f64 = 24.0;
const TOP: f64 = 8.0;
const EDGE: f64 = 12.0;
/// Drops that are nearer than this run together.
const NEAR: f64 = 22.0;
/// Half of the drop as it comes out from under the edge, and how far down it is then.
const DROP: f64 = 17.0;
const DOWN: f64 = 22.0;
/// How much of the ground covers what lies behind the glass, so that words on it can be read over other words.
const COVER: f64 = 0.66;

/// A piece of glass by its middle and half of its size, counted from the upper left corner.
#[derive(Clone, Copy)]
struct Drop([Spring; 4]);

impl Drop {
    fn aim(&mut self, to: [f64; 4]) {
        self.0.iter_mut().zip(to).for_each(|(one, to)| one.to = to);
    }

    fn set(&mut self, at: [f64; 4]) {
        self.0.iter_mut().zip(at).for_each(|(one, at)| one.set(at));
    }

    fn now(&self) -> [f64; 4] {
        [self.0[0].now, self.0[1].now, self.0[2].now.max(1.0), self.0[3].now.max(1.0)]
    }
}

struct Springs {
    panel: Drop,
    /// What is left between the panel and the button for a moment.
    neck: Drop,
    seen: Spring,
}

impl Default for Springs {
    fn default() -> Self {
        // Down it comes a little sooner than it grows, and the height swings the most, as something wet does.
        let panel = Drop([Spring::new(0.0, 190.0, 22.0), Spring::new(0.0, 210.0, 20.5), Spring::new(1.0, 190.0, 21.0), Spring::new(1.0, 210.0, 19.5)]);
        let neck = Drop([Spring::new(0.0, 190.0, 22.0), Spring::new(0.0, 150.0, 21.0), Spring::new(1.0, 200.0, 23.0), Spring::new(1.0, 200.0, 23.0)]);
        Self { panel, neck, seen: Spring::new(0.0, 170.0, 26.0) }
    }
}

/// Where the panel rests in a view that is so wide: its middle and half of its size. `right` is how far the middle of the button is from the right edge.
fn rest(wide: f64, right: f64, size: (f64, f64)) -> [f64; 4] {
    let half = size.0 / 2.0;
    let x = (wide - right).min(wide - EDGE - half).max(EDGE + half);
    [x, TOP + size.1 / 2.0, half, size.1 / 2.0]
}

/// What is left of the neck while the panel is open. Only glass runs together with the panel, so on a plain ground there is nothing.
fn tail(x: f64) -> [f64; 4] {
    if glass::is_there() { [x, 4.0, 9.0, 6.0] } else { [x, -DROP, 1.0, 1.0] }
}

#[derive(Default)]
pub struct State {
    /// The glass of the panel and of the neck, and what lies in the first one.
    pieces: OnceCell<[Retained<NSView>; 2]>,
    ground: OnceCell<Retained<NSView>>,
    shade: OnceCell<Retained<CALayer>>,
    page: OnceCell<Retained<Page>>,
    /// The breath of the colours of the star over the top of the panel.
    light: OnceCell<Retained<Light>>,
    springs: RefCell<Springs>,
    /// The size of the panel, and how far the button is from the right edge.
    size: Cell<(f64, f64)>,
    right: Cell<f64>,
    is_open: Cell<bool>,
    last: Cell<Option<Instant>>,
    link: RefCell<Option<Retained<CADisplayLink>>>,
    /// Counts up with everything that happens, so that what was planned before it does nothing.
    turn: Cell<u32>,
}

define_class!(
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "PostieFlow"]
    #[ivars = State]
    pub struct Flow;

    impl Flow {
        #[unsafe(method(setFrameSize:))]
        fn set_size(&self, size: NSSize) {
            // SAFETY: the method of the class above takes the same size.
            let () = unsafe { msg_send![super(self), setFrameSize: size] };
            self.place();
        }

        /// It lies over the whole window, and beside the panel every click is for what lies under it.
        #[unsafe(method_id(hitTest:))]
        fn hit(&self, at: NSPoint) -> Option<Retained<NSView>> {
            // SAFETY: the view above is only asked for a point in its own measure.
            let own = self.convertPoint_fromView(at, unsafe { self.superview() }.as_deref());
            let [x, y, wide, high] = self.rest();
            let is_on = self.ivars().is_open.get() && (own.x - x).abs() <= wide && (self.bounds().size.height - own.y - y).abs() <= high;
            // SAFETY: the method of the class above takes the same point.
            if is_on { unsafe { msg_send![super(self), hitTest: at] } } else { None }
        }

        /// Over the panel the pointer is no beam, although there is text under it.
        #[unsafe(method(resetCursorRects))]
        fn cursors(&self) {
            if self.ivars().is_open.get() {
                let [x, y, wide, high] = self.rest();
                self.addCursorRect_cursor(rect(x - wide, self.bounds().size.height - y - high, 2.0 * wide, 2.0 * high), &NSCursor::arrowCursor());
            }
        }

        /// What is between the buttons of the panel does nothing, and does not reach the text behind it either.
        #[unsafe(method(mouseDown:))]
        fn down(&self, _event: &objc2_app_kit::NSEvent) {}

        #[unsafe(method(step:))]
        fn step(&self, _link: &CADisplayLink) {
            self.go_on();
        }
    }
);

impl Flow {
    /// Lies over all of `ground`, with nothing to be seen yet.
    pub fn new(ground: &NSView, page: &Retained<Page>) -> Retained<Self> {
        let (mtm, size) = (ground.mtm(), ground.bounds().size);
        let area = rect(0.0, 0.0, size.width, size.height);
        // SAFETY: the usual way to make a view.
        let this: Retained<Self> = unsafe { msg_send![super(Self::alloc(mtm).set_ivars(State::default())), initWithFrame: area] };
        let all = Fit::ViewWidthSizable | Fit::ViewHeightSizable;
        this.setAutoresizingMask(all);
        this.setClipsToBounds(true);
        let view = || {
            let view = NSView::initWithFrame(NSView::alloc(mtm), area);
            view.setAutoresizingMask(all);
            view.setWantsLayer(true);
            view
        };
        let (under, inside) = (view(), view());
        let shade = CALayer::new();
        shade.setShadowColor(Some(&rgb(0x141e46)));
        shade.setShadowOpacity(if themed(|t| t.dark) { 0.5 } else { 0.24 });
        shade.setShadowRadius(18.0);
        shade.setShadowOffset(CGSize::new(0.0, -9.0));
        under.layer().inspect(|layer| layer.addSublayer(&shade));
        this.addSubview(&under);
        let is_glass = glass::is_there();
        let piece = |mtm: MainThreadMarker| {
            let ground = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, 2.0, 2.0));
            ground.setWantsLayer(true);
            if let Some(layer) = ground.layer() {
                themed(|t| {
                    layer.setBackgroundColor(Some(&*if is_glass { rgba(t.white_hex, COVER) } else { t.white.clone() }));
                    layer.setBorderColor(Some(&t.line));
                });
                layer.setBorderWidth(if is_glass { 0.0 } else { 1.0 });
                layer.setMasksToBounds(true);
            }
            if !is_glass {
                return (ground.clone(), ground);
            }
            ground.setAutoresizingMask(all);
            let glass = NSGlassEffectView::initWithFrame(NSGlassEffectView::alloc(mtm), rect(0.0, 0.0, 2.0, 2.0));
            glass.setContentView(Some(&ground));
            (Retained::into_super(glass), ground)
        };
        let ((panel, holder), (neck, _)) = (piece(mtm), piece(mtm));
        let light = Light::top(mtm, rect(0.0, 0.0, 2.0, 2.0));
        light.setAutoresizingMask(all);
        light.setAlphaValue(0.6);
        holder.addSubview(&light);
        holder.addSubview(page);
        inside.addSubview(&neck);
        inside.addSubview(&panel);
        if is_glass {
            let whole = NSGlassEffectContainerView::initWithFrame(NSGlassEffectContainerView::alloc(mtm), area);
            whole.setAutoresizingMask(all);
            whole.setSpacing(NEAR);
            whole.setContentView(Some(&inside));
            this.addSubview(&whole);
        } else {
            this.addSubview(&inside);
        }
        let state = this.ivars();
        state.pieces.set([panel, neck]).ok();
        state.ground.set(holder).ok();
        state.shade.set(shade).ok();
        state.page.set(page.clone()).ok();
        state.light.set(light).ok();
        ground.addSubview(&this);
        this
    }

    fn rest(&self) -> [f64; 4] {
        rest(self.bounds().size.width, self.ivars().right.get(), self.ivars().size.get())
    }

    /// The window has another size, so the panel is at its place at once.
    fn place(&self) {
        if self.ivars().is_open.get() && self.ivars().link.borrow().is_none() {
            let (rest, x) = (self.rest(), self.bounds().size.width - self.ivars().right.get());
            let mut springs = self.ivars().springs.borrow_mut();
            springs.panel.set(rest);
            springs.neck.set(tail(x));
        } else if self.ivars().is_open.get() {
            self.ivars().springs.borrow_mut().panel.aim(self.rest());
        }
        self.lay();
    }

    fn lay(&self) {
        let state = self.ivars();
        let (Some(pieces), Some(ground), Some(page), Some(shade)) = (state.pieces.get(), state.ground.get(), state.page.get(), state.shade.get()) else { return };
        let (all, springs) = (self.bounds().size.height, state.springs.borrow());
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        for (piece, drop) in pieces.iter().zip([&springs.panel, &springs.neck]) {
            let [x, y, wide, high] = drop.now();
            let (area, round) = (rect(x - wide, all - y - high, 2.0 * wide, 2.0 * high), wide.min(high).min(ROUND));
            piece.setFrame(area);
            piece.setHidden(wide < 3.0);
            if let Some(glass) = piece.downcast_ref::<NSGlassEffectView>() {
                glass.setCornerRadius(round);
                glass.contentView().and_then(|view| view.layer()).inspect(|layer| layer.setCornerRadius(round));
            } else {
                piece.layer().inspect(|layer| layer.setCornerRadius(round));
            }
        }
        let [x, y, wide, high] = springs.panel.now();
        let round = wide.min(high).min(ROUND);
        // SAFETY: a null transform means none, and the corners are never rounder than half of the area.
        shade.setShadowPath(Some(&*unsafe { CGPath::with_rounded_rect(rect(x - wide, all - y - high, 2.0 * wide, 2.0 * high), round, round, std::ptr::null()) }));
        // What stands on it keeps its size and hangs from its upper edge, and the drop lets more and more of it be seen.
        let (own, size) = (ground.bounds().size, page.frame().size);
        page.setFrameOrigin(NSPoint::new((own.width - size.width) / 2.0, own.height - size.height));
        state.light.get().inspect(|light| light.setFrame(rect(0.0, 0.0, own.width, own.height)));
        page.setAlphaValue(springs.seen.now.clamp(0.0, 1.0));
        CATransaction::commit();
    }

    fn go_on(&self) {
        let state = self.ivars();
        let now = Instant::now();
        let seconds = state.last.replace(Some(now)).map_or(1.0 / 120.0, |last| (now - last).as_secs_f64()).min(0.034);
        let mut rests = true;
        {
            let mut springs = state.springs.borrow_mut();
            let Springs { panel, neck, seen } = &mut *springs;
            for one in panel.0.iter_mut().chain(&mut neck.0).chain([seen]) {
                if is_still() {
                    one.set(one.to);
                }
                (0..4).for_each(|_| one.step(seconds / 4.0));
                rests &= one.rests();
            }
        }
        self.lay();
        if rests {
            self.halt();
        }
    }

    fn halt(&self) {
        self.ivars().last.set(None);
        self.window().inspect(|window| window.invalidateCursorRectsForView(self));
        if let Some(link) = self.ivars().link.take() {
            link.invalidate();
        }
    }

    fn change(&self, change: impl FnOnce(&mut Springs)) {
        change(&mut self.ivars().springs.borrow_mut());
        let link = &self.ivars().link;
        if link.borrow().is_none() {
            // SAFETY: `step:` exists above and takes the display link. The link is ended when nothing moves any more, and before the view goes.
            link.replace(Some(unsafe {
                let link = self.displayLinkWithTarget_selector(self, sel!(step:));
                link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes);
                link
            }));
        }
    }

    /// Does this after so many milliseconds, unless something else has happened by then.
    fn then(&self, wait: u64, act: impl Fn(&Self) + 'static) {
        if is_still() {
            return act(self);
        }
        let (turn, this) = (self.ivars().turn.get(), objc2::Message::retain(self));
        let act = dispatch2::MainThreadBound::new((this, act), self.mtm());
        crate::later(wait, move || if let Some(mtm) = MainThreadMarker::new() {
            let (this, act) = act.get(mtm);
            if this.ivars().turn.get() == turn {
                act(this);
            }
        });
    }

    fn turn(&self) {
        self.ivars().turn.set(self.ivars().turn.get() + 1);
    }

    /// Comes out of the button whose middle is so far from the left, and becomes as large as this.
    pub fn open(&self, x: f64, size: (f64, f64)) {
        let state = self.ivars();
        self.turn();
        state.size.set(size);
        state.right.set(self.bounds().size.width - x);
        state.is_open.set(true);
        self.change(|all| {
            all.panel.set([x, -DROP, DROP * 0.7, DROP * 0.7]);
            all.neck.set([x, -DROP, DROP * 0.7, DROP * 0.7]);
            all.panel.aim([x, DOWN, DROP, DROP]);
            all.neck.aim([x, 2.0, DROP * 0.8, DROP * 0.8]);
            all.seen.set(0.0);
        });
        self.then(110, |this| {
            let rest = this.rest();
            this.change(|all| all.panel.aim(rest));
        });
        self.then(210, |this| this.change(|all| all.seen.to = 1.0));
        // A little of it stays between the panel and the button, so that one sees where the panel hangs.
        self.then(260, move |this| this.change(|all| all.neck.aim(tail(x))));
    }

    /// There is something else on it now, and it is as large as this.
    pub fn shape(&self, size: (f64, f64)) {
        if self.ivars().size.replace(size) != size {
            let rest = self.rest();
            self.change(|all| all.panel.aim(rest));
        }
    }

    /// Becomes a drop again, runs back into its button, and is gone.
    pub fn close(&self) {
        let state = self.ivars();
        if !state.is_open.replace(false) {
            return;
        }
        self.turn();
        let x = self.bounds().size.width - state.right.get();
        self.change(|all| {
            all.seen.to = 0.0;
            all.panel.aim([x, DOWN, DROP, DROP]);
            all.neck.set(tail(x));
            all.neck.aim([x, 2.0, DROP * 0.8, DROP * 0.8]);
        });
        self.then(230, move |this| this.change(|all| {
            all.panel.aim([x, -DROP * 1.6, DROP * 0.6, DROP * 0.6]);
            all.neck.aim([x, -DROP * 1.6, 1.0, 1.0]);
        }));
        self.then(620, |this| this.end());
    }

    /// Is gone at once, as its window is.
    pub fn end(&self) {
        self.turn();
        self.ivars().is_open.set(false);
        self.halt();
        self.ivars().page.get().inspect(|page| page.halt());
        self.removeFromSuperview();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rests_under_its_button_and_inside_the_window() {
        assert_eq!(rest(1000.0, 400.0, (440.0, 160.0)), [600.0, 88.0, 220.0, 80.0]);
        assert_eq!(rest(1000.0, 60.0, (440.0, 160.0))[0], 768.0);
        assert_eq!(rest(500.0, 480.0, (440.0, 160.0))[0], 232.0);
    }

    #[test]
    fn swings_a_little_and_rests() {
        let mut springs = Springs::default();
        let to = [600.0, 88.0, 220.0, 80.0];
        springs.panel.set([600.0, DOWN, DROP, DROP]);
        springs.panel.aim(to);
        let (mut most, mut steps) = (0.0_f64, 0);
        while springs.panel.0.iter().any(|one| !one.rests()) && steps < 1_000 {
            springs.panel.0.iter_mut().for_each(|one| (0..4).for_each(|_| one.step(1.0 / 480.0)));
            most = most.max(springs.panel.now()[3]);
            steps += 1;
        }
        assert!(steps < 180, "a second and a half at most: {steps}");
        assert!(most > 80.2 && most < 90.0, "it swings a little over: {most}");
        assert!(springs.panel.now().iter().zip(to).all(|(now, to)| (now - to).abs() < 0.1));
    }
}
