//! A page of Settings: AppKit's own controls under each other, and between them what we draw ourselves.
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use objc2::rc::Retained;
use objc2::runtime::{ProtocolObject, Sel};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSButton, NSControl, NSControlSize, NSControlStateValueOff, NSControlStateValueOn, NSControlTextEditingDelegate, NSEvent, NSFocusRingType, NSFont, NSMenuItem, NSPopUpButton, NSSecureTextField, NSSwitch, NSTextField, NSTextFieldDelegate, NSTextView, NSView,
};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSArray, NSNotification, NSObject, NSObjectProtocol, NSPoint, NSPointInRect, NSRect, NSRunLoop, NSRunLoopCommonModes, NSSize, NSString};
use objc2_quartz_core::CADisplayLink;

use crate::draw::{Pen, Theme, rect, themed};
use crate::marks::{self, About, Is};
use crate::touch::{self, Touch};

type Paint = Box<dyn Fn(&Pen, &Theme, CGRect)>;
type Then<T> = Rc<dyn Fn(T)>;

/// Left edge of a page, the step between two controls, and how far the ground of a section goes around what stands on it.
pub const LEFT: f64 = 40.0;
pub const STEP: f64 = 36.0;
/// How wide a small switch looks in a picture of macOS 27.
const DRAWN: f64 = 36.0;
const AROUND: f64 = 16.0;

define_class!(
    /// Hears what a control of AppKit has to say.
    // SAFETY: NSObject has no conditions for subclasses.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "EmailEar"]
    #[ivars = Then<Retained<NSControl>>]
    struct Ear;

    impl Ear {
        #[unsafe(method(hear:))]
        fn hear(&self, from: &NSControl) {
            let then = self.ivars().clone();
            then(from.retain());
        }
    }

    // SAFETY: the protocol has no extra conditions.
    unsafe impl NSObjectProtocol for Ear {}

    // SAFETY: the method has the signature that AppKit calls.
    unsafe impl NSControlTextEditingDelegate for Ear {
        #[unsafe(method(controlTextDidChange:))]
        fn typed(&self, note: &NSNotification) {
            if let Some(field) = note.object().and_then(|field| field.downcast::<NSControl>().ok()) {
                let then = self.ivars().clone();
                then(field);
            }
        }

        /// Escape does in a field what it does on its page, where the page has something for it.
        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn command(&self, field: &NSControl, _editor: &NSTextView, command: Sel) -> bool {
            // SAFETY: the view above is only asked whether it is one of our pages.
            let page = if command == sel!(cancelOperation:) { unsafe { field.superview() }.and_then(|view| view.downcast::<Page>().ok()) } else { None };
            let escape = page.and_then(|page| page.ivars().escape.borrow().clone());
            escape.inspect(|escape| escape()).is_some()
        }
    }

    // SAFETY: the protocol has no extra conditions.
    unsafe impl NSTextFieldDelegate for Ear {}
);

/// Parts of a page on their way to where they stand now, after another one came or went.
#[derive(Default)]
struct Glide {
    since: Option<Instant>,
    /// How far from its place each part began.
    from: HashMap<u64, f64>,
    /// The parts that were not there before, and those that are there no more.
    fresh: Vec<u64>,
    gone: Vec<(CGRect, Paint)>,
    /// The page is new, and its parts come up one after the other in this order.
    rises: HashMap<u64, usize>,
    /// The page was so high.
    high: f64,
}

/// A part that goes is gone after so many seconds. Then the others close up, and what comes is seen once there is room for it.
const GOES: f64 = 0.16;
const WAITS: f64 = 0.08;
const MOVES: f64 = 0.32;
const COMES: (f64, f64) = (0.2, 0.2);
/// On a new page the next part follows after so many seconds, comes up from so many points below, and takes so long for it.
const NEXT: f64 = 0.055;
const BELOW: f64 = 16.0;
const RISES: f64 = 0.46;
/// Nobody waits for the last of a hundred: from this one on they come together.
const TOGETHER: usize = 12;

impl Glide {
    fn age(&self) -> f64 {
        self.since.map_or(f64::MAX, |since| since.elapsed().as_secs_f64())
    }

    fn is_over(&self) -> bool {
        self.age() > (WAITS + MOVES).max(if self.rises.is_empty() { 0.0 } else { RISES + NEXT * self.rises.len().min(TOGETHER) as f64 })
    }

    /// How much of the way is still to go: it starts gently and lands softly.
    fn left(&self) -> f64 {
        let t = ((self.age() - WAITS) / MOVES).clamp(0.0, 1.0);
        1.0 - if t < 0.5 { 4.0 * t * t * t } else { 1.0 - (2.0 - 2.0 * t).powi(3) / 2.0 }
    }

    /// How far a part is from its place, and how much of it is seen.
    fn of(&self, part: u64) -> (f64, f64) {
        if part == 0 || self.is_over() {
            return (0.0, 1.0);
        }
        if let Some(n) = self.rises.get(&part) {
            // A little too far, and back.
            let p = ((self.age() - NEXT * (*n).min(TOGETHER) as f64) / RISES).clamp(0.0, 1.0);
            let much = 1.0 + 2.2 * (p - 1.0).powi(3) + 1.2 * (p - 1.0).powi(2);
            return (BELOW * (1.0 - much), (p * 2.2).min(1.0));
        }
        let seen = if self.fresh.contains(&part) { ((self.age() - COMES.0) / COMES.1).clamp(0.0, 1.0) } else { 1.0 };
        (self.from.get(&part).map_or(0.0, |by| by * self.left()), seen)
    }
}

thread_local! {
    /// What a second click does now, on whichever page it lands.
    static AGAIN: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

#[derive(Default)]
pub struct State {
    /// Each with the part of the page that it belongs to.
    paints: RefCell<Vec<(u64, CGRect, Paint)>>,
    /// What is put on the page now belongs to this part.
    part: Cell<u64>,
    glide: RefCell<Glide>,
    link: RefCell<Option<Retained<CADisplayLink>>>,
    /// It is drawn in each frame until then, because something on it moves by itself.
    beats: Cell<Option<Instant>>,
    /// What a click does here, with the corners of its ground.
    hits: RefCell<Vec<(CGRect, f64, Rc<dyn Fn()>)>>,
    /// Those of them that lie on a ground of the page, which would hide how they answer the pointer.
    raised: RefCell<Vec<usize>>,
    /// What two clicks do, for those of them where that is something else.
    twice: RefCell<HashMap<usize, Rc<dyn Fn()>>>,
    ears: RefCell<Vec<Retained<Ear>>>,
    /// The line that finds something on this page, and whether it was put there again since the page was cleared. It is never taken out, or whoever types in it would lose it.
    finds: RefCell<Option<(Retained<NSTextField>, bool)>>,
    /// The words on the page, for the search.
    words: RefCell<Vec<(String, CGRect)>>,
    sought: RefCell<String>,
    touch: Touch,
    /// Gets the next key while a new one is asked for, or nothing when the person clicks somewhere instead.
    keys: RefCell<Option<Then<Option<Retained<NSEvent>>>>>,
    /// What Return does where the main button is one that we draw ourselves.
    main: RefCell<Option<Rc<dyn Fn()>>>,
    /// What Escape does where it does not close a window.
    escape: RefCell<Option<Rc<dyn Fn()>>>,
    /// The page ends here, whatever stands on it.
    ends: Cell<f64>,
    /// It lies on glass and has no ground of its own. A click on it leaves the keyboard where it is.
    bare: Cell<bool>,
    /// A click counts also while another window has the keyboard.
    eager: Cell<bool>,
    /// macOS lays glass under it, which shows only where nothing covers it.
    on_glass: Cell<bool>,
}

define_class!(
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "EmailPage"]
    #[ivars = State]
    pub struct Page;

    impl Page {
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
            let (Some(pen), state) = (Pen::current(), self.ivars()) else { return };
            themed(|t| {
                if !state.bare.get() && !state.on_glass.get() {
                    // What macOS asks for can be larger than the page, and then this would cover whatever stands beside it.
                    pen.fill(self.bounds(), &t.white);
                }
                let sought = state.sought.borrow();
                if !sought.is_empty() {
                    for (_, area) in state.words.borrow().iter().filter(|(words, _)| words.to_lowercase().contains(&*sought)) {
                        pen.round(rect(area.origin.x - 6.0, area.origin.y - 2.0, area.size.width + 12.0, area.size.height + 4.0), 5.0, &t.mark);
                    }
                }
                let answers = |raised: bool| for (n, (area, radius, _)) in state.hits.borrow().iter().enumerate().filter(|(n, _)| state.raised.borrow().contains(n) == raised) {
                    state.touch.draw(&pen, t, n, *area, *radius);
                };
                answers(false);
                let (glide, is_near) = (state.glide.borrow(), |area: &CGRect| area.origin.y < dirty.origin.y + dirty.size.height && area.origin.y + area.size.height > dirty.origin.y);
                let much = 1.0 - glide.age() / GOES;
                if much > 0.0 {
                    glide.gone.iter().filter(|(area, _)| is_near(area)).for_each(|(area, paint)| pen.faint(much, || paint(&pen, t, *area)));
                }
                for (part, area, paint) in state.paints.borrow().iter() {
                    let (by, much) = glide.of(*part);
                    let area = rect(area.origin.x, area.origin.y + by, area.size.width, area.size.height);
                    if much > 0.0 && is_near(&area) {
                        pen.faint(much, || paint(&pen, t, area));
                    }
                }
                answers(true);
            });
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            self.ivars().eager.get()
        }

        /// Escape closes the window, as in the system's own settings.
        #[unsafe(method(cancelOperation:))]
        fn cancel(&self, _sender: Option<&objc2::runtime::AnyObject>) {
            let escape = self.ivars().escape.borrow().clone();
            match escape {
                Some(escape) => escape(),
                None => _ = self.window().inspect(|window| window.performClose(None)),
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
            // Ends typing in a field, as a click beside it does everywhere.
            if !self.ivars().bare.get() {
                self.window().inspect(|window| _ = window.makeFirstResponder(Some(self)));
            }
            if let Some(then) = self.ivars().keys.take() {
                then(None);
            }
            // The first click may have moved everything, so the second one means what the first one was on, wherever it lands.
            if event.clickCount() != 2 {
                AGAIN.set(None);
            }
            self.ivars().touch.down(self, if AGAIN.with_borrow(Option::is_some) { None } else { self.at(event) });
        }

        #[unsafe(method(mouseDragged:))]
        fn dragged(&self, event: &NSEvent) {
            self.ivars().touch.drag(self, self.at(event));
        }

        #[unsafe(method(mouseUp:))]
        fn up(&self, event: &NSEvent) {
            let n = self.ivars().touch.up(self, self.at(event));
            let again = AGAIN.take().filter(|_| event.clickCount() == 2);
            if event.clickCount() == 1 {
                AGAIN.set(n.and_then(|n| self.ivars().twice.borrow().get(&n).cloned()));
            }
            let hit = again.or_else(|| self.ivars().hits.borrow().get(n?).map(|(_, _, then)| then.clone()));
            if let Some(then) = hit {
                then();
            }
        }

        /// The next frame of what moves here.
        #[unsafe(method(step:))]
        fn step(&self, _link: &CADisplayLink) {
            self.go_on();
        }

        /// The controls of AppKit, the rows that can be pressed, and the words that belong to neither.
        #[unsafe(method_id(accessibilityChildren))]
        fn children(&self) -> Option<Retained<NSArray>> {
            let (state, words) = (self.ivars(), self.ivars().words.borrow());
            let within = |area: &CGRect, one: &CGRect| NSPointInRect(NSPoint::new(one.origin.x + 4.0, one.origin.y + one.size.height / 2.0), *area);
            let hits = state.hits.borrow();
            let mut all: Vec<About> = hits.iter().map(|(area, _, then)| {
                let inside: Vec<&str> = words.iter().filter(|(_, one)| within(area, one)).map(|(words, _)| words.as_str()).collect();
                About { words: if inside.is_empty() { "Color".into() } else { inside.join(", ") }, area: *area, is: Is::Press(then.clone()) }
            }).collect();
            let named: Vec<String> = self.subviews().to_vec().iter().filter_map(|one| one.accessibilityLabel()).map(|label| label.to_string()).collect();
            let alone = |words: &str, one: &CGRect| !hits.iter().any(|(area, ..)| within(area, one)) && !named.iter().any(|name| name == words.trim_end_matches(':'));
            all.extend(words.iter().filter(|(words, one)| alone(words, one)).map(|(words, area)| About { words: words.clone(), area: *area, is: Is::Text }));
            Some(marks::all(self, all))
        }

        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            let main = self.ivars().main.borrow().clone();
            if let Some(main) = main.filter(|_| matches!(event.keyCode(), 36 | 76) && !event.isARepeat()) {
                return main();
            }
            if !self.key(event) {
                // SAFETY: hands a key we do not use to the class above.
                let () = unsafe { msg_send![super(self), keyDown: event] };
            }
        }

        /// Keys with a command key come here first, and would else do what they do now.
        #[unsafe(method(performKeyEquivalent:))]
        fn command(&self, event: &NSEvent) -> bool {
            self.key(event)
        }
    }
);

impl Page {
    pub fn new(mtm: MainThreadMarker, wide: f64) -> Retained<Self> {
        // SAFETY: the usual way to make a view.
        let this: Retained<Self> = unsafe { msg_send![super(Self::alloc(mtm).set_ivars(State::default())), initWithFrame: rect(0.0, 0.0, wide, 100.0)] };
        this.setClipsToBounds(true);
        Touch::watch(&this, false);
        this
    }

    /// From now on what lies under the page shows through it.
    pub fn bare(&self) {
        self.ivars().bare.set(true);
        self.setWantsLayer(true);
    }

    /// It is all that a card of macOS shows. Since macOS 26 such a card is glass, and before that the page keeps its own ground.
    pub fn in_card(&self) {
        self.ivars().on_glass.set(crate::glass::is_there());
    }

    /// From now on it is pressed with one click, whatever window is in front.
    pub fn eager(&self) {
        self.ivars().eager.set(true);
    }

    fn at(&self, event: &NSEvent) -> Option<usize> {
        let at = self.convertPoint_fromView(event.locationInWindow(), None);
        let inside = |area: &CGRect| (area.origin.x..area.origin.x + area.size.width).contains(&at.x) && (area.origin.y..area.origin.y + area.size.height).contains(&at.y);
        self.ivars().hits.borrow().iter().position(|(area, ..)| inside(area))
    }

    fn key(&self, event: &NSEvent) -> bool {
        let then = self.ivars().keys.borrow().clone();
        if let Some(then) = &then {
            then(Some(event.retain()));
        }
        then.is_some()
    }

    /// Gives the keys to `then` until the page is built again.
    pub fn listen(&self, then: Then<Option<Retained<NSEvent>>>) {
        self.ivars().keys.replace(Some(then));
        self.window().inspect(|window| _ = window.makeFirstResponder(Some(self)));
    }

    /// Return does this until the page is built again.
    pub fn on_return(&self, then: impl Fn() + 'static) {
        self.ivars().main.replace(Some(Rc::new(then)));
    }

    pub fn on_escape(&self, then: impl Fn() + 'static) {
        self.ivars().escape.replace(Some(Rc::new(then)));
    }

    /// What is put on the page from now on belongs together under this name, until the next one. When the page is laid out again in `glide`, it goes from
    /// where it was to where it is. Nothing moves that has no name.
    pub fn part(&self, name: &str) {
        self.ivars().part.set(if name.is_empty() { 0 } else { name.bytes().fold(0xcbf2_9ce4_8422_2325, |all, byte| (all ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)) });
    }

    /// Where each part begins, as it is seen right now.
    fn tops(&self) -> HashMap<u64, f64> {
        let (state, mut tops) = (self.ivars(), HashMap::new());
        let glide = state.glide.borrow();
        for (part, area, _) in state.paints.borrow().iter().filter(|one| one.0 != 0) {
            let y = area.origin.y + glide.of(*part).0;
            tops.entry(*part).and_modify(|top: &mut f64| *top = top.min(y)).or_insert(y);
        }
        tops
    }

    /// Lays the page out again with `fill`, and lets everything that stands somewhere else now go there. What is gone fades, and what is new comes.
    pub fn glide(&self, fill: impl FnOnce()) {
        if touch::is_still() || self.window().is_none() {
            return fill();
        }
        // Its parts are still coming up. What is new now comes up with them.
        let comes = { let glide = self.ivars().glide.borrow(); !glide.rises.is_empty() && !glide.is_over() };
        if comes {
            fill();
            let rises = self.order();
            let mut glide = self.ivars().glide.borrow_mut();
            (glide.rises, glide.high) = (rises, self.own_height());
            return;
        }
        let (state, was, high) = (self.ivars(), self.tops(), self.frame().size.height);
        let old = state.paints.take();
        // As high as before for now, or what is in sight would jump when the page gets shorter.
        state.glide.replace(Glide { high, since: Some(Instant::now()), ..Glide::default() });
        fill();
        state.glide.borrow_mut().since = None;
        let now = self.tops();
        let from: HashMap<u64, f64> = now.iter().filter_map(|(part, y)| Some((*part, was.get(part)? - y))).filter(|(_, by)| by.abs() > 0.5).collect();
        let fresh: Vec<u64> = now.keys().filter(|part| !was.contains_key(part)).copied().collect();
        let gone: Vec<_> = old.into_iter().filter(|(part, ..)| *part != 0 && !now.contains_key(part)).map(|(_, area, paint)| (area, paint)).collect();
        let moves = !from.is_empty() || !fresh.is_empty() || !gone.is_empty();
        state.glide.replace(if moves { Glide { since: Some(Instant::now()), from, fresh, gone, high, ..Glide::default() } } else { Glide::default() });
        self.go_on();
        if moves {
            self.run();
        }
    }

    /// Which part is the how many-th from the top.
    fn order(&self) -> HashMap<u64, usize> {
        let mut tops: HashMap<u64, f64> = HashMap::new();
        for (part, area, _) in self.ivars().paints.borrow().iter().filter(|one| one.0 != 0) {
            tops.entry(*part).and_modify(|top| *top = top.min(area.origin.y)).or_insert(area.origin.y);
        }
        let mut order: Vec<(u64, f64)> = tops.into_iter().collect();
        order.sort_by(|a, b| a.1.total_cmp(&b.1));
        order.into_iter().enumerate().map(|(n, (part, _))| (part, n)).collect()
    }

    /// Lays the page out with `fill`, and lets its parts come up one after the other, the upper ones first.
    pub fn arrive(&self, fill: impl FnOnce()) {
        self.ivars().glide.take();
        fill();
        if touch::is_still() || self.window().is_none() {
            return;
        }
        let rises = self.order();
        self.ivars().glide.replace(Glide { since: Some(Instant::now()), rises, high: self.own_height(), ..Glide::default() });
        self.go_on();
        self.run();
    }

    /// Something on the page moves by itself for so long.
    pub fn beat(&self, long: Duration) {
        let ends = Instant::now() + long;
        self.ivars().beats.set(Some(self.ivars().beats.get().map_or(ends, |now| now.max(ends))));
        self.run();
    }

    fn run(&self) {
        let link = &self.ivars().link;
        if link.borrow().is_none() && self.window().is_some() {
            // SAFETY: `step:` exists above and takes the display link. The link is ended when nothing moves any more, or when the page goes.
            link.replace(Some(unsafe {
                let link = self.displayLinkWithTarget_selector(self, sel!(step:));
                link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes);
                link
            }));
        }
    }

    fn go_on(&self) {
        let state = self.ivars();
        let is_over = state.glide.borrow().is_over();
        let (left, high) = { let glide = state.glide.borrow(); (glide.left(), glide.high) };
        let own = self.own_height();
        self.setFrameSize(NSSize::new(self.frame().size.width, if is_over { own } else { own + (high - own) * left }));
        if is_over {
            state.glide.take();
        }
        touch::at_once(self);
        if is_over && state.beats.get().is_none_or(|ends| ends < Instant::now()) {
            state.beats.set(None);
            self.halt();
        }
    }

    /// Nothing moves here any more. The page may go now.
    pub fn halt(&self) {
        if let Some(link) = self.ivars().link.take() {
            link.invalidate();
        }
        self.ivars().glide.take();
    }

    /// As long as what stands on it, and at least as high as what is seen of it.
    fn own_height(&self) -> f64 {
        self.ivars().ends.get().max(self.enclosingScrollView().map_or(0.0, |scroll| scroll.contentSize().height))
    }

    /// How far down it goes that something stands on it.
    pub fn ends(&self) -> f64 {
        self.ivars().ends.get()
    }

    /// Takes everything away.
    pub fn clear(&self) {
        let state = self.ivars();
        state.part.set(0);
        let stays = state.finds.borrow_mut().as_mut().map(|(field, is_there)| { *is_there = false; Retained::as_ptr(field).cast::<NSView>() });
        self.subviews().to_vec().iter().filter(|view| stays != Some(Retained::as_ptr(view))).for_each(|view| view.removeFromSuperview());
        state.touch.over(self, None);
        state.paints.borrow_mut().clear();
        state.hits.borrow_mut().clear();
        state.raised.borrow_mut().clear();
        state.twice.borrow_mut().clear();
        state.ears.borrow_mut().clear();
        state.words.borrow_mut().clear();
        state.keys.replace(None);
        state.main.replace(None);
        state.ends.set(0.0);
    }

    /// The line that `Form::search` has put here.
    pub fn finder(&self) -> Option<Retained<NSTextField>> {
        self.ivars().finds.borrow().as_ref().map(|(field, _)| field.clone())
    }

    /// Marks these words. Says how far down the first of them stand.
    pub fn seek(&self, words: &str) -> Option<f64> {
        *self.ivars().sought.borrow_mut() = words.to_lowercase();
        self.setNeedsDisplay(true);
        let sought = self.ivars().sought.borrow();
        self.ivars().words.borrow().iter().find(|(words, _)| !sought.is_empty() && words.to_lowercase().contains(&*sought)).map(|(_, area)| area.origin.y)
    }

    pub fn words(&self) -> String {
        self.ivars().words.borrow().iter().map(|(words, _)| words.to_lowercase() + "\n").collect()
    }

    /// Trial only: a click where these words stand.
    pub fn choose(&self, words: &str) {
        let place = self.ivars().words.borrow().iter().find(|(one, _)| one.starts_with(words)).map(|(_, area)| NSPoint::new(area.origin.x + area.size.width / 2.0, area.origin.y + area.size.height / 2.0));
        let Some(at) = place else { return };
        let act = self.ivars().hits.borrow().iter().find(|hit| crate::week::is_in(&hit.0, at)).map(|hit| hit.2.clone());
        act.inspect(|act| act());
    }

    /// The page is as long as what stands on it, and at least fills the window.
    pub fn end(&self, y: f64) {
        let gone = self.ivars().finds.borrow_mut().take_if(|(_, is_there)| !*is_there);
        gone.inspect(|(field, _)| field.removeFromSuperview());
        self.ivars().ends.set(y.max(self.ivars().ends.get()));
        let glide = self.ivars().glide.borrow();
        let high = self.own_height().max(if glide.is_over() { 0.0 } else { glide.high });
        drop(glide);
        self.setFrameSize(NSSize::new(self.frame().size.width, high));
        self.setNeedsDisplay(true);
    }
}

/// Puts one thing after the other on a page.
pub struct Form<'a> {
    pub page: &'a Page,
    pub x: f64,
    pub y: f64,
    /// Where the ground of the section starts that is being filled, and whether something stands on it.
    card: Option<f64>,
    filled: bool,
    /// How far from the left the controls of a line start at least.
    pub column: f64,
}

impl<'a> Form<'a> {
    pub fn new(page: &'a Page) -> Self {
        Self { page, x: LEFT, y: 14.0, card: None, filled: false, column: 0.0 }
    }

    fn mtm(&self) -> MainThreadMarker {
        self.page.mtm()
    }

    pub fn paint(&self, area: CGRect, paint: impl Fn(&Pen, &Theme, CGRect) + 'static) {
        self.page.ivars().paints.borrow_mut().push((self.page.ivars().part.get(), area, Box::new(paint)));
    }

    /// A click here does this. The first one that has the point counts.
    pub fn hit(&self, area: CGRect, radius: f64, then: impl Fn() + 'static) {
        self.page.ivars().hits.borrow_mut().push((area, radius, Rc::new(then)));
    }

    /// The same on a ground that the page has drawn itself.
    pub fn press(&self, area: CGRect, radius: f64, then: impl Fn() + 'static) {
        let n = self.page.ivars().hits.borrow().len();
        // The part of a page that lies over another one is asked first.
        self.page.ivars().raised.borrow_mut().push(n);
        self.hit(area, radius, then);
    }

    /// Two clicks on what was made last do this. The first of them does what one click does.
    pub fn twice(&self, then: impl Fn() + 'static) {
        let last = self.page.ivars().hits.borrow().len().checked_sub(1);
        last.inspect(|n| _ = self.page.ivars().twice.borrow_mut().insert(*n, Rc::new(then)));
    }

    pub fn known(&self, words: &str, area: CGRect) {
        self.page.ivars().words.borrow_mut().push((words.into(), area));
    }

    pub fn add(&self, view: &NSView) {
        self.page.addSubview(view);
    }

    fn hear(&self, control: &NSControl, then: impl Fn(Retained<NSControl>) + 'static) {
        // SAFETY: the usual way to make an object, and `hear:` takes the sender. The page keeps it for as long as the control.
        let ear: Retained<Ear> = unsafe {
            let ear: Retained<Ear> = msg_send![super(Ear::alloc(self.mtm()).set_ivars(Rc::new(then))), init];
            control.setTarget(Some(&ear));
            control.setAction(Some(sel!(hear:)));
            ear
        };
        self.page.ivars().ears.borrow_mut().push(ear);
    }

    /// Tells `then` when the person changes a control that this page did not make.
    pub fn listen_to(&self, control: &NSControl, then: impl Fn(Retained<NSControl>) + 'static) {
        self.hear(control, then);
    }

    /// Ends the ground of a section. It lies under everything that was put on it.
    fn close(&mut self) {
        if let Some(top) = self.card.take() {
            let area = rect(LEFT - AROUND, top, self.wide() + 2.0 * AROUND, self.y - top);
            self.page.ivars().paints.borrow_mut().insert(0, (0, area, Box::new(|pen, t, area| pen.round(area, 12.0, &t.field))));
            self.y += 22.0;
        }
    }

    /// The width of what stands on a section.
    pub fn wide(&self) -> f64 {
        self.page.frame().size.width - 2.0 * LEFT
    }

    /// One more line on a section, with a thin line above all but the first.
    pub fn row(&mut self) {
        if self.card.is_some() && std::mem::replace(&mut self.filled, true) {
            self.paint(rect(self.x, self.y - 6.5, LEFT + self.wide() - self.x, 1.0), |pen, t, area| pen.fill(area, &t.line));
        }
    }

    /// Puts a control of a section at its right edge, as the settings of macOS do.
    fn at_right(&self, control: &NSView) {
        if self.card.is_some() {
            // What the eye sees of a control is less than its frame, and by how much differs from one kind to the other.
            let (frame, seen) = (control.frame(), control.alignmentRectForFrame(control.frame()));
            control.setFrameOrigin(NSPoint::new(LEFT + self.wide() - seen.size.width - (seen.origin.x - frame.origin.x), frame.origin.y));
        }
    }

    /// A section: its heading, and what follows on a ground of its own.
    pub fn head(&mut self, title: &str) {
        self.close();
        self.small(title);
        self.part();
    }

    /// A section without a heading.
    pub fn part(&mut self) {
        self.close();
        self.card = Some(self.y - 6.0);
        self.filled = false;
        self.y += 7.0;
    }

    /// Only the heading.
    pub fn small(&mut self, title: &str) {
        let (area, title) = (rect(self.x, self.y, 500.0, 18.0), title.to_string());
        self.paint(area, move |pen, t, area| _ = pen.text(&t.heading, &t.text, &title, area.origin.x, area.origin.y, 18.0, area.size.width));
        self.y += 30.0;
    }

    /// Words in grey, over as many lines as they need.
    pub fn say(&mut self, words: &str, wide: f64) {
        let (wide, lines) = themed(|t| (Pen::even(&t.note, words, wide), Pen::lines(&t.note, words, wide)));
        let area = rect(self.x, self.y, wide, 18.0 * lines as f64);
        self.known(words, rect(area.origin.x, area.origin.y, area.size.width.min(themed(|t| t.note.width(words))), area.size.height));
        let words = words.to_string();
        self.paint(area, move |pen, t, area| pen.paragraph(&t.note, &t.grey, &words, area.origin.x, area.origin.y, 18.0, area.size.width, lines));
        self.y += area.size.height + 14.0;
    }

    /// Words before a control in the same line. Gives where they end.
    pub fn before(&self, words: &str) -> f64 {
        let wide = themed(|t| t.plain_small.width(words));
        let area = rect(self.x, self.y, wide, 24.0);
        self.known(words, area);
        let words = words.to_string();
        self.paint(area, move |pen, t, area| _ = pen.text(&t.plain_small, &t.text, &words, area.origin.x, area.origin.y, 24.0, 600.0));
        self.x + (wide + 8.0).max(self.column)
    }

    /// A switch at the end of its line.
    pub fn check(&mut self, words: &str, on: bool, then: impl Fn(bool) + 'static) {
        self.row();
        self.before(words);
        self.switch(words, on, then);
        self.y += STEP;
    }

    /// The switch of a line, at its end.
    pub fn switch(&self, words: &str, on: bool, then: impl Fn(bool) + 'static) -> Retained<NSSwitch> {
        let button = NSSwitch::new(self.mtm());
        button.setControlSize(NSControlSize::Mini);
        // The frame that `sizeToFit` gives is wider than the switch, which then stands in the middle of it.
        button.sizeToFit();
        let size = Some(button.intrinsicContentSize()).filter(|size| size.width > 1.0 && size.height > 1.0).unwrap_or(button.frame().size);
        button.setFrame(button.frameForAlignmentRect(rect(self.x + self.wide() - size.width, self.y + (24.0 - size.height) / 2.0, size.width, size.height)));
        self.at_right(&button);
        // And the part that macOS calls the switch is wider than the one that it draws.
        let spare = (button.alignmentRectForFrame(button.frame()).size.width - DRAWN).max(0.0) / 2.0;
        button.setFrameOrigin(NSPoint::new(button.frame().origin.x + spare, button.frame().origin.y));
        button.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
        button.setAccessibilityLabel(Some(&NSString::from_str(words)));
        self.hear(&button, move |from| then(from.downcast::<NSSwitch>().is_ok_and(|button| button.state() == NSControlStateValueOn)));
        self.add(&button);
        button
    }

    /// One of several, of which only one is on. They belong together because they stand on the same page and tell the same ear.
    pub fn radio(&mut self, words: &str, on: bool, then: impl Fn(bool) + 'static) -> Retained<NSButton> {
        // SAFETY: without a target nothing is called.
        let button = unsafe { NSButton::radioButtonWithTitle_target_action(&NSString::from_str(words), None, None, self.mtm()) };
        self.tick(&button, words, on, then);
        button
    }

    fn tick(&mut self, button: &NSButton, words: &str, on: bool, then: impl Fn(bool) + 'static) {
        button.setFont(Some(&NSFont::systemFontOfSize(13.0)));
        button.sizeToFit();
        let size = button.frame().size;
        let area = rect(self.x, self.y, size.width, size.height.max(20.0));
        button.setFrame(area);
        button.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
        self.hear(button, move |from| then(from.downcast::<NSButton>().is_ok_and(|button| button.state() == NSControlStateValueOn)));
        self.known(words, area);
        self.add(button);
        self.y += STEP;
    }

    /// Words with a menu of names behind them. `then` gets the number of the chosen one.
    pub fn choice(&mut self, words: &str, names: &[String], now: usize, then: impl Fn(usize) + 'static) -> Retained<NSPopUpButton> {
        self.row();
        let x = self.before(words.trim_end_matches(':'));
        let button = self.menu(rect(x, self.y - 1.0, 100.0, 26.0), words, names, now, then);
        self.at_right(&button);
        self.y += STEP;
        button
    }

    pub fn menu(&self, area: CGRect, words: &str, names: &[String], now: usize, then: impl Fn(usize) + 'static) -> Retained<NSPopUpButton> {
        let button = NSPopUpButton::initWithFrame_pullsDown(NSPopUpButton::alloc(self.mtm()), area, false);
        button.setFont(Some(&NSFont::systemFontOfSize(13.0)));
        for (n, name) in names.iter().enumerate() {
            let item = NSMenuItem::new(self.mtm());
            item.setTitle(&NSString::from_str(name));
            item.setTag(n as isize);
            button.menu().inspect(|menu| menu.addItem(&item));
        }
        button.selectItemWithTag(now as isize);
        button.setAccessibilityLabel(Some(&NSString::from_str(words.trim_end_matches(':'))));
        button.sizeToFit();
        button.setFrameSize(NSSize::new(button.frame().size.width.min(420.0), area.size.height));
        self.hear(&button, move |from| if let Ok(button) = from.downcast::<NSPopUpButton>() { then(button.selectedTag().max(0) as usize) });
        self.add(&button);
        button
    }

    /// A line to type in, behind its name.
    pub fn field(&mut self, words: &str, value: &str, hint: &str, till: f64, then: impl Fn(String) + 'static) -> Retained<NSTextField> {
        let x = if words.is_empty() { self.x } else { self.before(words) };
        let field = NSTextField::initWithFrame(NSTextField::alloc(self.mtm()), rect(x, self.y, till - x, 24.0));
        self.type_in(&field, words, value, hint, then);
        self.y += STEP;
        field
    }

    /// The same for a password, which nobody beside the person can read.
    pub fn secret(&mut self, words: &str, value: &str, hint: &str, till: f64, then: impl Fn(String) + 'static) -> Retained<NSTextField> {
        let x = self.before(words);
        let field = Retained::into_super(NSSecureTextField::initWithFrame(NSSecureTextField::alloc(self.mtm()), rect(x, self.y, till - x, 24.0)));
        self.type_in(&field, words, value, hint, then);
        self.y += STEP;
        field
    }

    /// A line to type in on a ground that the page has drawn. It stays while the page is laid out again for each letter. There is one on a page.
    pub fn search(&self, area: CGRect, value: &str, hint: &str, then: impl Fn(String) + 'static) {
        let old = self.page.ivars().finds.take().map(|(field, _)| field);
        let field = old.unwrap_or_else(|| {
            let field = NSTextField::initWithFrame(NSTextField::alloc(self.mtm()), area);
            field.setBordered(false);
            field.setDrawsBackground(false);
            field.setFocusRingType(NSFocusRingType::None);
            field.setPlaceholderString(Some(&NSString::from_str(hint)));
            field.setAccessibilityLabel(Some(&NSString::from_str(hint)));
            field.setFont(Some(&NSFont::systemFontOfSize(13.0)));
            field.cell().inspect(|cell| cell.setScrollable(true));
            self.add(&field);
            field
        });
        field.setFrame(area);
        // What somebody types right now is newer than what the page knows.
        if field.currentEditor().is_none() && field.stringValue().to_string() != value {
            field.setStringValue(&NSString::from_str(value));
        }
        self.hear_typing(&field, then);
        self.page.ivars().finds.replace(Some((field, true)));
    }

    fn type_in(&self, field: &NSTextField, words: &str, value: &str, hint: &str, then: impl Fn(String) + 'static) {
        field.setFont(Some(&NSFont::systemFontOfSize(13.0)));
        field.setStringValue(&NSString::from_str(value));
        field.setPlaceholderString(Some(&NSString::from_str(hint)));
        field.setAccessibilityLabel(Some(&NSString::from_str(if words.is_empty() { hint } else { words.trim_end_matches(':') })));
        if let Some(cell) = field.cell() {
            cell.setScrollable(true);
        }
        self.hear_typing(field, then);
        self.add(field);
    }

    fn hear_typing(&self, field: &NSTextField, then: impl Fn(String) + 'static) {
        // SAFETY: the usual way to make an object. The page keeps the ear for as long as the field.
        let ear: Retained<Ear> = unsafe { msg_send![super(Ear::alloc(self.mtm()).set_ivars(Rc::new(move |from: Retained<NSControl>| then(from.stringValue().to_string())))), init] };
        // SAFETY: see above.
        unsafe { field.setDelegate(Some(ProtocolObject::from_ref(&*ear))) };
        self.page.ivars().ears.borrow_mut().push(ear);
    }

    pub fn done(&mut self) {
        self.close();
        self.page.end(self.y + 30.0);
    }
}

/// Where a control ends to the right.
pub fn right(view: &NSView) -> f64 {
    let frame = view.frame();
    frame.origin.x + frame.size.width
}

/// Moves a view without changing its size.
pub fn put(view: &NSView, x: f64, y: f64) {
    view.setFrameOrigin(NSPoint::new(x, y));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_goes_from_where_it_was_to_where_it_is() {
        let at = |age: f64| Glide { since: Some(Instant::now() - Duration::from_secs_f64(age)), from: [(7, 60.0)].into(), fresh: vec![9], ..Glide::default() };
        assert_eq!(at(0.0).of(7), (60.0, 1.0));
        assert!(at(0.0).of(9).1 < 0.01 && at(WAITS + MOVES * 0.99).of(9).1 > 0.9);
        let ways: Vec<f64> = (0..10).map(|n| at(f64::from(n) * 0.045).of(7).0).collect();
        assert!(ways.windows(2).all(|two| two[1] <= two[0]), "it never turns back: {ways:?}");
        // What has no name, and everything afterwards, stays where it is.
        assert_eq!((at(0.1).of(0), at(1.0).of(7), at(1.0).of(9), Glide::default().of(7)), ((0.0, 1.0), (0.0, 1.0), (0.0, 1.0), (0.0, 1.0)));
    }
}
