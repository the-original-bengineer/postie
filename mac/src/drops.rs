//! Three drops of the glass of macOS 26 at the foot of a window: one with the words of a toast, one with its button, and one that brings the next words. They rise from the lower
//! edge of the window, part, run into each other and sink again. macOS lets drops that come close run together by itself. What moves them are springs.
use std::cell::{Cell, OnceCell, RefCell};
use std::time::Instant;

use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSAutoresizingMaskOptions as Fit, NSColor, NSGlassEffectContainerView, NSGlassEffectView, NSView};
use objc2_core_foundation::CGSize;
use objc2_core_graphics::CGPath;
use objc2_foundation::{NSPoint, NSRunLoop, NSRunLoopCommonModes, NSSize};
use objc2_quartz_core::{CADisplayLink, CALayer, CATransaction};

use crate::draw::{native, rect, rgb, rgba, themed};
use crate::touch::is_still;

/// Drops that are nearer than this run together, and two that lie beside each other are a little further apart.
const NEAR: f64 = 15.0;
pub const GAP: f64 = 17.0;
/// How round a drop is at most.
const ROUND: f64 = 24.0;
/// A drop under the lower edge, where nobody sees it.
const UNDER: f64 = -22.0;

/// A number on its way to another one.
#[derive(Clone, Copy)]
pub struct Spring {
    pub now: f64,
    pub to: f64,
    speed: f64,
    pull: f64,
    brake: f64,
}

impl Spring {
    pub const fn new(now: f64, pull: f64, brake: f64) -> Self {
        Self { now, to: now, speed: 0.0, pull, brake }
    }

    pub fn set(&mut self, at: f64) {
        (self.now, self.to, self.speed) = (at, at, 0.0);
    }

    pub fn step(&mut self, seconds: f64) {
        self.speed += ((self.to - self.now) * self.pull - self.speed * self.brake) * seconds;
        self.now += self.speed * seconds;
    }

    pub fn rests(&self) -> bool {
        (self.to - self.now).abs() < 0.05 && self.speed.abs() < 0.4
    }
}

/// Its middle, counted from the middle of the window and from its lower edge, and half of its width and height.
#[derive(Clone, Copy)]
struct Drop {
    x: Spring,
    y: Spring,
    wide: Spring,
    high: Spring,
}

impl Drop {
    fn each(&mut self) -> [&mut Spring; 4] {
        [&mut self.x, &mut self.y, &mut self.wide, &mut self.high]
    }

    fn set(&mut self, to: [f64; 4]) {
        self.each().into_iter().zip(to).for_each(|(one, to)| one.set(to));
    }

    fn aim(&mut self, to: [f64; 4]) {
        self.each().into_iter().zip(to).for_each(|(one, to)| one.to = to);
    }
}

struct Springs {
    words: Drop,
    button: Drop,
    next: Drop,
    /// How much of the words and of the button is seen.
    said: Spring,
    shown: Spring,
}

impl Default for Springs {
    fn default() -> Self {
        let tall = (136.8, 15.2);
        let drop = |x: (f64, f64), wide: (f64, f64), high: (f64, f64)| Drop { x: Spring::new(0.0, x.0, x.1), y: Spring::new(UNDER, tall.0, tall.1), wide: Spring::new(1.0, wide.0, wide.1), high: Spring::new(1.0, high.0, high.1) };
        let next = Drop { y: Spring::new(UNDER, 172.8, 19.2), ..drop((172.8, 19.2), (216.0, 20.8), (216.0, 20.8)) };
        Self { words: drop((151.2, 16.0), (151.2, 16.0), (187.2, 13.6)), button: drop((144.0, 15.2), (151.2, 16.0), (187.2, 14.4)), next, said: Spring::new(0.0, 144.0, 22.4), shown: Spring::new(0.0, 144.0, 22.4) }
    }
}

/// Where the two lie when nothing moves.
#[derive(Clone, Copy, Default)]
struct Rest {
    words: [f64; 4],
    button: [f64; 4],
    has_button: bool,
}

/// What colours the glass, so that it is seen on a white page too: the one with the words has a little of the sky. The button is painted in the accent colour, because macOS makes the glass of a window
/// grey that has not got the keys, and this one never has them. Under both lies a soft blue shade.
const SKY: (u32, f64) = (0x3f74ff, 0.12);
const PRESS: f64 = 0.92;
const SHADE: (u32, f32, f64, f64) = (0x2b3a8f, 0.24, 11.0, -5.0);

/// A piece of glass with something in its middle that keeps its size.
struct Piece {
    glass: Retained<NSGlassEffectView>,
    ground: Retained<NSView>,
    on_it: RefCell<Option<Retained<NSView>>>,
}

impl Piece {
    fn new(mtm: MainThreadMarker) -> Self {
        let area = rect(0.0, 0.0, 2.0, 2.0);
        let (glass, ground) = (NSGlassEffectView::initWithFrame(NSGlassEffectView::alloc(mtm), area), NSView::initWithFrame(NSView::alloc(mtm), area));
        ground.setAutoresizingMask(Fit::ViewWidthSizable | Fit::ViewHeightSizable);
        ground.setWantsLayer(true);
        glass.setContentView(Some(&ground));
        Self { glass, ground, on_it: RefCell::default() }
    }

    fn holds(&self, view: Option<&Retained<NSView>>) {
        if let Some(old) = self.on_it.replace(view.cloned()) {
            old.removeFromSuperview();
        }
        view.inspect(|view| self.ground.addSubview(view));
    }

    fn lay(&self, middle: f64, drop: &Drop, seen: f64) {
        let (wide, high) = (drop.wide.now.max(1.0), drop.high.now.max(1.0));
        self.glass.setFrame(rect(middle + drop.x.now - wide, drop.y.now - high, 2.0 * wide, 2.0 * high));
        self.glass.setCornerRadius(wide.min(high).min(ROUND));
        self.ground.layer().inspect(|layer| layer.setCornerRadius(wide.min(high).min(ROUND)));
        if let Some(view) = &*self.on_it.borrow() {
            let size = view.frame().size;
            view.setFrameOrigin(NSPoint::new(wide - size.width / 2.0, high - size.height / 2.0));
            view.setAlphaValue(seen.clamp(0.0, 1.0));
        }
    }
}

#[derive(Default)]
pub struct State {
    pieces: OnceCell<[Piece; 3]>,
    /// Under the words and the button.
    shades: OnceCell<[Retained<CALayer>; 2]>,
    /// Lies under the lower edge, so that a drop seems to come out of it and to run back into it.
    edge: OnceCell<Retained<NSGlassEffectView>>,
    springs: RefCell<Springs>,
    rest: Cell<Rest>,
    last: Cell<Option<Instant>>,
    link: RefCell<Option<Retained<CADisplayLink>>>,
    /// Counts up with everything that happens, so that what was planned before it does nothing.
    turn: Cell<u32>,
}

define_class!(
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "PostieDrops"]
    #[ivars = State]
    pub struct Drops;

    impl Drops {
        #[unsafe(method(setFrameSize:))]
        fn set_size(&self, size: NSSize) {
            // SAFETY: the method of the class above takes the same size.
            let () = unsafe { msg_send![super(self), setFrameSize: size] };
            self.lay();
        }

        #[unsafe(method(step:))]
        fn step(&self, _link: &CADisplayLink) {
            self.go_on();
        }
    }
);

impl Drops {
    pub fn new(mtm: MainThreadMarker, size: NSSize) -> Retained<Self> {
        let area = rect(0.0, 0.0, size.width, size.height);
        // SAFETY: the usual way to make a view.
        let this: Retained<Self> = unsafe { msg_send![super(Self::alloc(mtm).set_ivars(State::default())), initWithFrame: area] };
        let under = NSView::initWithFrame(NSView::alloc(mtm), area);
        under.setAutoresizingMask(Fit::ViewWidthSizable | Fit::ViewHeightSizable);
        under.setWantsLayer(true);
        let shades = [CALayer::new(), CALayer::new()];
        for shade in &shades {
            shade.setShadowColor(Some(&rgb(SHADE.0)));
            shade.setShadowOpacity(SHADE.1);
            shade.setShadowRadius(SHADE.2);
            shade.setShadowOffset(CGSize::new(0.0, SHADE.3));
            under.layer().inspect(|layer| layer.addSublayer(shade));
        }
        this.addSubview(&under);
        this.ivars().shades.set(shades).ok();
        let whole = NSGlassEffectContainerView::initWithFrame(NSGlassEffectContainerView::alloc(mtm), area);
        whole.setAutoresizingMask(Fit::ViewWidthSizable | Fit::ViewHeightSizable);
        whole.setSpacing(NEAR);
        let ground = NSView::initWithFrame(NSView::alloc(mtm), area);
        ground.setAutoresizingMask(Fit::ViewWidthSizable | Fit::ViewHeightSizable);
        let (pieces, edge) = ([Piece::new(mtm), Piece::new(mtm), Piece::new(mtm)], NSGlassEffectView::initWithFrame(NSGlassEffectView::alloc(mtm), rect(0.0, 0.0, 2.0, 2.0)));
        edge.setCornerRadius(12.0);
        let sky = tinted(SKY.0, SKY.1);
        [&pieces[0].glass, &pieces[2].glass, &edge].into_iter().for_each(|glass| glass.setTintColor(Some(&sky)));
        if let Some(layer) = pieces[1].ground.layer() {
            layer.setBackgroundColor(Some(&rgba(themed(|t| t.accent_hex), PRESS)));
            layer.setBorderColor(Some(&rgba(0xffffff, 0.32)));
            layer.setBorderWidth(0.5);
            layer.setMasksToBounds(true);
        }
        ground.addSubview(&edge);
        pieces.iter().for_each(|piece| ground.addSubview(&piece.glass));
        whole.setContentView(Some(&ground));
        this.addSubview(&whole);
        this.ivars().pieces.set(pieces).ok();
        this.ivars().edge.set(edge).ok();
        this.lay();
        this
    }

    fn lay(&self) {
        let state = self.ivars();
        let (Some([words, button, next]), Some(edge)) = (state.pieces.get(), state.edge.get()) else { return };
        let (middle, springs) = ((self.bounds().size.width / 2.0).round(), state.springs.borrow());
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        words.lay(middle, &springs.words, springs.said.now);
        button.lay(middle, &springs.button, springs.shown.now);
        next.lay(middle, &springs.next, 0.0);
        next.glass.setHidden(springs.next.wide.now < 2.0);
        // Under the drop that is nearest to it.
        let x = if springs.next.wide.now < 2.0 { springs.words.x.now } else { springs.next.x.now };
        edge.setFrame(rect(middle + x - 26.0, -26.0, 52.0, 24.0));
        for (shade, drop) in state.shades.get().into_iter().flatten().zip([&springs.words, &springs.button]) {
            let (wide, high) = (drop.wide.now.max(1.0), drop.high.now.max(1.0));
            let round = wide.min(high).min(ROUND);
            // SAFETY: a null transform means none, and the corners are never rounder than half of the area.
            let path = unsafe { CGPath::with_rounded_rect(rect(middle + drop.x.now - wide, drop.y.now - high, 2.0 * wide, 2.0 * high), round, round, std::ptr::null()) };
            shade.setShadowPath(Some(&path));
        }
        CATransaction::commit();
    }

    fn go_on(&self) {
        let state = self.ivars();
        let now = Instant::now();
        let seconds = state.last.replace(Some(now)).map_or(1.0 / 120.0, |last| (now - last).as_secs_f64()).min(0.034);
        let mut rests = true;
        {
            let mut springs = state.springs.borrow_mut();
            let Springs { words, button, next, said, shown } = &mut *springs;
            for one in words.each().into_iter().chain(button.each()).chain(next.each()).chain([said, shown]) {
                if is_still() {
                    one.set(one.to);
                }
                (0..4).for_each(|_| one.step(seconds / 4.0));
                rests &= one.rests();
            }
        }
        self.lay();
        if rests {
            state.last.set(None);
            if let Some(link) = state.link.take() {
                link.invalidate();
            }
        }
    }

    fn run(&self) {
        let link = &self.ivars().link;
        if link.borrow().is_none() {
            // SAFETY: `step:` exists above and takes the display link. The link is ended when nothing moves, or in `end`.
            link.replace(Some(unsafe {
                let link = self.displayLinkWithTarget_selector(self, sel!(step:));
                link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes);
                link
            }));
        }
    }

    fn change(&self, change: impl FnOnce(&mut Springs)) {
        change(&mut self.ivars().springs.borrow_mut());
        self.run();
    }

    /// Does this after so many milliseconds, unless something else has happened by then.
    fn then(&self, wait: u64, act: impl Fn(&Self) + 'static) {
        let (turn, this) = (self.ivars().turn.get(), objc2::Message::retain(self));
        if is_still() {
            return act(self);
        }
        let act = dispatch2::MainThreadBound::new((this, act), self.mtm());
        crate::later(wait, move || if let Some(mtm) = MainThreadMarker::new() {
            let (this, act) = act.get(mtm);
            if this.ivars().turn.get() == turn {
                act(this);
            }
        });
    }

    fn holds(&self, words: &Retained<NSView>, button: Option<&Retained<NSView>>) {
        if let Some([one, other, _]) = self.ivars().pieces.get() {
            one.holds(Some(words));
            other.holds(button);
        }
    }

    /// Whether this point of the view lies on the words or on the button, and not beside them.
    pub fn is_on(&self, at: NSPoint) -> bool {
        let (rest, middle) = (self.ivars().rest.get(), self.bounds().size.width / 2.0);
        let on = |[x, y, wide, high]: [f64; 4]| (at.x - middle - x).abs() <= wide + 2.0 && (at.y - y).abs() <= high + 2.0;
        on(rest.words) || rest.has_button && on(rest.button)
    }

    /// Where these two lie in the end, `up` over the lower edge.
    fn rest(&self, words: &NSView, button: Option<&Retained<NSView>>, up: f64) -> Rest {
        let (said, press) = (words.frame().size, button.map(|button| button.frame().size));
        let all = said.width + press.map_or(0.0, |press| GAP + press.width);
        let (left, y) = (-all / 2.0, up + said.height / 2.0);
        let rest = Rest {
            words: [left + said.width / 2.0, y, said.width / 2.0, said.height / 2.0],
            button: press.map_or([0.0, y, 1.0, 1.0], |press| [all / 2.0 - press.width / 2.0, y, press.width / 2.0, press.height / 2.0]),
            has_button: press.is_some(),
        };
        self.ivars().rest.set(rest);
        rest
    }

    /// A drop comes up from the lower edge, grows as wide as both, and the button leaves it.
    pub fn rise(&self, words: Retained<NSView>, button: Option<Retained<NSView>>, up: f64) {
        let turn = &self.ivars().turn;
        turn.set(turn.get() + 1);
        let rest = self.rest(&words, button.as_ref(), up);
        self.holds(&words, button.as_ref());
        let y = rest.words[1];
        self.change(|all| {
            all.words.set([0.0, UNDER, 12.0, 12.0]);
            all.button.set([0.0, UNDER, 6.0, 6.0]);
            all.words.aim([0.0, y, 20.0, 20.0]);
            all.button.aim([0.0, y, 10.0, 10.0]);
            (all.said.now, all.shown.now) = (0.0, 0.0);
        });
        self.then(250, move |this| this.change(|all| {
            let ends = if rest.has_button { rest.button[0] + rest.button[2] } else { rest.words[0] + rest.words[2] };
            all.words.aim([0.0, y, ends, rest.words[3]]);
            all.button.aim(if rest.has_button { [rest.button[0] - 8.0, y, 20.0, 18.0] } else { [0.0, y, 4.0, 4.0] });
        }));
        self.then(460, move |this| this.change(|all| {
            all.words.aim(rest.words);
            all.button.aim(rest.button);
            all.said.to = 1.0;
        }));
        self.then(620, |this| this.change(|all| all.shown.to = 1.0));
    }

    /// Another drop comes up, runs into the one that is there, and brings other words.
    pub fn turn_into(&self, words: Retained<NSView>, button: Option<Retained<NSView>>, up: f64) {
        let state = self.ivars();
        state.turn.set(state.turn.get() + 1);
        let rest = self.rest(&words, button.as_ref(), up);
        self.change(|all| {
            let x = all.words.x.now;
            all.next.set([x, UNDER, 13.0, 13.0]);
            all.next.aim([x, all.words.y.now, 13.0, 13.0]);
            (all.said.to, all.shown.to) = (0.0, 0.0);
        });
        self.then(230, move |this| {
            this.holds(&words, button.as_ref());
            this.change(|all| {
                // It is pushed from below and wobbles.
                all.words.high.speed += 150.0;
                (all.said.now, all.shown.now) = (0.0, 0.0);
                let x = all.words.x.now;
                all.next.aim([x, rest.words[1], 1.0, 1.0]);
                all.words.aim(rest.words);
                all.button.aim(rest.button);
            });
        });
        self.then(380, |this| this.change(|all| (all.said.to, all.shown.to) = (1.0, 1.0)));
    }

    /// The button runs back into the words, both become a drop, and it sinks into the lower edge. `gone` hears when nothing is seen any more.
    pub fn sink(&self, gone: impl Fn() + 'static) {
        let state = self.ivars();
        state.turn.set(state.turn.get() + 1);
        let rest = state.rest.get();
        self.change(|all| {
            (all.said.to, all.shown.to) = (0.0, 0.0);
            if rest.has_button {
                let (left, right) = (rest.words[0] - rest.words[2], rest.button[0] + rest.button[2]);
                all.words.aim([(left + right) / 2.0, rest.words[1], (right - left) / 2.0 - 6.0, rest.words[3]]);
                all.button.aim([rest.button[0] - 26.0, rest.button[1], 16.0, 16.0]);
            }
        });
        let y = rest.words[1];
        self.then(if rest.has_button { 210 } else { 60 }, move |this| this.change(|all| {
            all.words.aim([0.0, y, 19.0, 19.0]);
            all.button.aim([0.0, y, 8.0, 8.0]);
        }));
        self.then(if rest.has_button { 430 } else { 280 }, |this| this.change(|all| {
            all.words.aim([0.0, UNDER - 12.0, 13.0, 13.0]);
            all.button.aim([0.0, UNDER - 12.0, 8.0, 8.0]);
        }));
        self.then(1_150, move |this| {
            this.end();
            gone();
        });
    }

    /// Nothing moves any more. The link would keep the view otherwise.
    fn end(&self) {
        if let Some(link) = self.ivars().link.take() {
            link.invalidate();
        }
    }
}

fn tinted(hex: u32, much: f64) -> Retained<NSColor> {
    native(hex).colorWithAlphaComponent(much)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spring_gets_there_and_rests() {
        let mut all = Springs::default();
        all.words.aim([0.0, 52.0, 120.0, 24.0]);
        let (mut most, mut steps) = (0.0_f64, 0);
        while all.words.each().iter().any(|one| !one.rests()) && steps < 1_000 {
            all.words.each().into_iter().for_each(|one| (0..4).for_each(|_| one.step(1.0 / 480.0)));
            most = most.max(all.words.wide.now);
            steps += 1;
        }
        assert!(steps < 240, "two seconds at most: {steps}");
        assert!(most > 121.0 && most < 150.0, "it swings a little over: {most}");
    }
}
