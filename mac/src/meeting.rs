//! The card that floats over a meeting: what is to be settled in it, a place for notes, and the way to the mail that comes after it. It stands over every
//! other app and takes the keyboard only when somebody types on it. It is drawn like everything else here, and nothing on it leaves this Mac by itself.
use std::cell::{Cell, RefCell};
use std::collections::HashSet;

use agenda::Event;
use agenda::day;
use agenda::weather::hand;
use agent::brief::{self as notes, Meeting};
use block2::RcBlock;
use engine::when;
use kurbo::Affine;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAccessibility, NSAnimatablePropertyContainer, NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSAutoresizingMaskOptions as Fit, NSBackingStoreType, NSColor, NSEvent, NSFocusRingType, NSFont, NSFontAttributeName, NSForegroundColorAttributeName, NSImage, NSImageResizingMode, NSPanel, NSScreen, NSTextField, NSView,
    NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView, NSWindowCollectionBehavior, NSWindowSharingType, NSWindowStyleMask,
};
use objc2_core_foundation::CGRect;
use objc2_core_graphics::CGContext;
use objc2_foundation::{NSArray, NSAttributedString, NSDictionary, NSEdgeInsets, NSPoint, NSRect, NSSize, NSString};

use crate::brief::{Lines, Look, dir, meeting_of, with_fonts};
use crate::button::Button;
use crate::draw::{Font, Pen, native, rect, rgb, rgba};
use crate::forms::{Form, Page};
use crate::icons::outline;
use crate::marks::{self, About, Is};
use crate::touch::glide;
use crate::{claude, composer, recorder, settings, with_mails};

const WIDE: f64 = 416.0;
/// The part with the sky.
const SKY: f64 = 142.0;
const LEFT: f64 = 22.0;
const ROUND: f64 = 30.0;
/// The card when it is folded away.
const PILL: f64 = 58.0;
/// From the edges of the screen.
const EDGE: f64 = 18.0;
/// A window that floats over those of other apps, as macOS counts them.
const FLOATING: isize = 3;
/// How far down the sun stands with nothing settled, and when all of it is.
const RISE: (f64, f64) = (118.0, 60.0);
/// A card that nobody has written on goes so long after the end of its meeting.
const AFTER: u32 = 10 * 60;
const AMBER: u32 = 0xffb14a;
/// The ground of a dark window that floats, over what macOS lets through of the app behind it. That is nearly white over a white page, and the words have to be read there too.
pub const GROUND: (u32, f64) = (0x1b1e28, 0.82);
/// The small words on the card, and the ones that wait in the field for notes, which has a lighter ground.
const SMALL: u32 = 0xb9bdd0;
const HINT: u32 = 0xc9ccdc;
/// How much white the field for notes puts on that ground.
const FIELD: f64 = 0.09;

/// One thing to settle, and where it comes from.
#[derive(Clone, PartialEq)]
struct Point {
    words: String,
    from: String,
    done: bool,
}

struct Card {
    panel: Retained<Panel>,
    blur: Retained<NSVisualEffectView>,
    event: Event,
    one: Meeting,
    about: String,
    points: Vec<Point>,
    page: Retained<Page>,
    head: Retained<Head>,
    sun: Retained<Sun>,
    pill: Retained<Pill>,
    note: Retained<NSTextField>,
    folded: bool,
    /// The call is recorded, as far as the card shows it.
    recorded: bool,
}

define_class!(
    /// A window without a frame would never get the keyboard, and here somebody writes notes.
    // SAFETY: NSPanel may be subclassed, and only a method meant for it is overridden.
    #[unsafe(super(NSPanel))]
    #[thread_kind = MainThreadOnly]
    #[name = "PostieCard"]
    #[ivars = ()]
    pub struct Panel;

    impl Panel {
        #[unsafe(method(canBecomeKeyWindow))]
        fn takes_keys(&self) -> bool {
            true
        }
    }
);

define_class!(
    /// The sky at the head of the card.
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "PostieCardSky"]
    #[ivars = ()]
    struct Dawn;

    impl Dawn {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(mouseDownCanMoveWindow))]
        fn moves_window(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let Some(pen) = Pen::current() else { return };
            // It gets lighter with everything that is settled.
            let share = with_card(Card::share).unwrap_or(0.0);
            let hue = |from: u32, to: u32| agenda::sky::mix(from, to, share);
            let (top, middle, low) = (hue(0xa99fd0, 0xc3d3f3), hue(0xf3b9a6, 0xfee4cb), hue(0xff9c66, 0xffc08f));
            let wide = self.bounds().size.width;
            pen.gradient(rect(0.0, 0.0, wide, SKY * 0.58), top, (middle, 1.0), false, false, 1.0);
            pen.gradient(rect(0.0, SKY * 0.58, wide, SKY * 0.42), middle, (low, 1.0), false, false, 1.0);
        }
    }
);

define_class!(
    /// The sun, which rises a little with each thing that is settled.
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "PostieCardSun"]
    #[ivars = ()]
    struct Sun;

    impl Sun {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(mouseDownCanMoveWindow))]
        fn moves_window(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let Some(pen) = Pen::current() else { return };
            let middle = self.bounds().size.width / 2.0;
            // Rings that fade look like a glow, and cost nothing.
            for n in 0..24 {
                let size = 30.0 + f64::from(n) * 5.0;
                pen.disc(rect(middle - size, middle - size, 2.0 * size, 2.0 * size), &rgba(0xffb25c, 0.034));
            }
            disc(&pen, middle, middle, 25.0);
        }
    }
);

define_class!(
    /// The hills before the sun, with the words over them.
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "PostieCardHead"]
    #[ivars = ()]
    struct Head;

    impl Head {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(mouseDownCanMoveWindow))]
        fn moves_window(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let Some(pen) = Pen::current() else { return };
            let to = Some(&*pen.0);
            for (svg, color) in [("M0 116C70 100 140 104 214 114S340 104 416 108V142H0Z", 0xffc0a0), ("M0 130C90 120 170 124 250 131S370 122 416 126V142H0Z", 0xf5af9d)] {
                CGContext::set_fill_color_with_color(to, Some(&rgb(color)));
                CGContext::add_path(to, Some(&outline(svg, Affine::IDENTITY)));
                CGContext::fill_path(to);
            }
            with_card(|card| with_fonts(|f| {
                let room = WIDE - 2.0 * LEFT - 92.0;
                let ink = |much: f64| rgba(0x2a1a12, much);
                pen.text(&f.date, &ink(0.8), &card.state(), LEFT, 16.0, 18.0, room);
                let title = Font::system(27.0, 0.4, -0.8);
                pen.text(&title, &ink(1.0), &card.event.title, LEFT, 36.0, 34.0, room);
                pen.text(&f.plain, &ink(0.84), &card.under(), LEFT, 71.0, 18.0, room);
            }));
        }

        #[unsafe(method_id(accessibilityChildren))]
        fn children(&self) -> Option<Retained<NSArray>> {
            let words = with_card(|card| format!("{}. {}. {}", card.event.title, card.state(), card.under())).unwrap_or_default();
            // The two buttons are views, and AppKit adds them.
            Some(marks::all(self, vec![About { words, area: rect(LEFT, 14.0, WIDE - 2.0 * LEFT - 92.0, 76.0), is: Is::Text }]))
        }
    }
);

define_class!(
    /// The card when it is folded away.
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "PostieCardPill"]
    #[ivars = Cell<bool>]
    struct Pill;

    impl Pill {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(mouseDownCanMoveWindow))]
        fn moves_window(&self) -> bool {
            false
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn first_mouse(&self, _event: Option<&NSEvent>) -> bool {
            true
        }

        /// A drag moves it, and a press opens it.
        #[unsafe(method(mouseDown:))]
        fn down(&self, _event: &NSEvent) {
            self.ivars().set(false);
        }

        #[unsafe(method(mouseDragged:))]
        fn dragged(&self, event: &NSEvent) {
            self.ivars().set(true);
            if let Some(window) = self.window() {
                let at = window.frame().origin;
                window.setFrameOrigin(NSPoint::new(at.x + event.deltaX(), at.y - event.deltaY()));
            }
        }

        #[unsafe(method(mouseUp:))]
        fn up(&self, _event: &NSEvent) {
            if !self.ivars().get() {
                fold(false);
            }
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let Some(pen) = Pen::current() else { return };
            let wide = self.bounds().size.width;
            disc(&pen, 13.0 + 17.0, PILL / 2.0, 17.0);
            with_card(|card| with_fonts(|f| {
                pen.text(&f.stop, &rgb(0xffffff), &card.event.title, 59.0, 11.0, 19.0, wide - 80.0);
                pen.text(&f.small, &rgb(HINT), &card.left(), 59.0, 30.0, 17.0, wide - 80.0);
            }));
        }

        #[unsafe(method_id(accessibilityChildren))]
        fn children(&self) -> Option<Retained<NSArray>> {
            let words = with_card(|card| format!("Open the card of {}, {}", card.event.title, card.left())).unwrap_or_default();
            Some(marks::all(self, vec![About { words, area: self.bounds(), is: Is::Press(std::rc::Rc::new(|| fold(false))) }]))
        }
    }
);

thread_local! {
    static CARD: RefCell<Option<Card>> = const { RefCell::new(None) };
    /// Meetings whose card has come by itself already, so that a closed one stays closed.
    static BEGUN: RefCell<HashSet<(String, u32)>> = RefCell::default();
}

fn with_card<R>(f: impl FnOnce(&Card) -> R) -> Option<R> {
    CARD.with_borrow(|card| card.as_ref().map(f))
}

/// The disc of a sun that is still low.
fn disc(pen: &Pen, x: f64, y: f64, size: f64) {
    let area = rect(x - size, y - size, 2.0 * size, 2.0 * size);
    pen.shadowed(2.0, 10.0, &rgba(0xff963c, 0.6), || pen.disc(area, &rgb(0xf7962f)));
    pen.gradient(area, 0xffd06a, (0xff6a1f, 1.0), true, false, 1.0);
    pen.border(area, size, &rgba(0xffffff, 0.35));
}

/// Shows the card of this meeting, in place of the one that is there.
pub fn show(event: &Event) {
    if !settings::with(|settings| settings.meeting_card) {
        return;
    }
    let Some(mtm) = MainThreadMarker::new() else { return };
    BEGUN.with_borrow_mut(|begun| _ = begun.insert((event.id.clone(), event.start)));
    if with_card(|card| card.one.key == meeting_of(event).key) == Some(true) {
        return fold(false);
    }
    close();
    let screen = NSScreen::mainScreen(mtm).map_or(rect(0.0, 0.0, 1440.0, 900.0), |screen| screen.visibleFrame());
    let high = 460.0;
    let area = rect(screen.origin.x + screen.size.width - WIDE - EDGE, screen.origin.y + screen.size.height - high - EDGE, WIDE, high);
    let (panel, blur) = window(mtm, area, &event.title, true);
    let top = rect(0.0, high - SKY, WIDE, SKY);
    let ground = NSView::initWithFrame(NSView::alloc(mtm), blur.bounds());
    ground.setAutoresizingMask(Fit::ViewWidthSizable | Fit::ViewHeightSizable);
    ground.setWantsLayer(true);
    if let Some(layer) = ground.layer() {
        layer.setBackgroundColor(Some(&rgba(GROUND.0, GROUND.1)));
    }
    // SAFETY: the usual way to make a view, four times.
    let (dawn, sun, head, pill): (Retained<Dawn>, Retained<Sun>, Retained<Head>, Retained<Pill>) = unsafe {
        (
            msg_send![super(Dawn::alloc(mtm).set_ivars(())), initWithFrame: top], msg_send![super(Sun::alloc(mtm).set_ivars(())), initWithFrame: rect(332.0 - 150.0, 0.0, 300.0, 300.0)],
            msg_send![super(Head::alloc(mtm).set_ivars(())), initWithFrame: rect(0.0, 0.0, WIDE, SKY)], msg_send![super(Pill::alloc(mtm).set_ivars(Cell::new(false))), initWithFrame: rect(0.0, 0.0, WIDE, PILL)],
        )
    };
    dawn.setWantsLayer(true);
    if let Some(layer) = dawn.layer() {
        layer.setMasksToBounds(true);
    }
    dawn.setAutoresizingMask(Fit::ViewMinYMargin);
    [&*sun as &NSView, &head].into_iter().for_each(|view| {
        view.setWantsLayer(true);
        dawn.addSubview(view);
    });
    for (n, (name, icon, act)) in [("Close This Card", (|i| &i.close) as crate::button::Pick, close as fn()), ("Fold It Away", |i| &i.up, || fold(true))].into_iter().enumerate() {
        let button = Button::icon(mtm, (WIDE - 27.0 - n as f64 * 34.0, 27.0), icon, 13.0, name, act);
        // SAFETY: a name that AppKit has had since macOS 10.14. The sky is light at every hour here.
        button.setAppearance(NSAppearance::appearanceNamed(unsafe { objc2_app_kit::NSAppearanceNameAqua }).as_deref());
        head.addSubview(&button);
    }
    let page = Page::new(mtm, WIDE);
    page.bare();
    page.eager();
    page.on_escape(|| fold(true));
    let note = NSTextField::initWithFrame(NSTextField::alloc(mtm), rect(LEFT + 15.0, 0.0, WIDE - 2.0 * LEFT - 30.0, 42.0));
    note.setBezeled(false);
    note.setDrawsBackground(false);
    note.setFocusRingType(NSFocusRingType::None);
    note.setFont(Some(&NSFont::systemFontOfSize(15.0)));
    note.setTextColor(Some(&NSColor::whiteColor()));
    // With a look of its own it takes no light from what lies behind the window. That, and the grey of macOS for the hint, made it dark on dark over a white page.
    // SAFETY: a name that AppKit has had since macOS 10.14.
    note.setAppearance(NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua }).as_deref());
    // SAFETY: names that AppKit has always had, each with the kind of value that it stands for.
    let hint = unsafe {
        let looks = NSDictionary::from_slices(&[NSForegroundColorAttributeName, NSFontAttributeName], &[&*native(HINT) as &AnyObject, &*NSFont::systemFontOfSize(15.0) as &AnyObject]);
        NSAttributedString::new_with_attributes(&NSString::from_str("What you agreed, in a few words"), &looks)
    };
    note.setPlaceholderAttributedString(Some(&hint));
    note.setAccessibilityLabel(Some(&NSString::from_str("What you agreed")));
    if let Some(cell) = note.cell() {
        cell.setWraps(true);
        cell.setScrollable(false);
    }
    [&*ground, &*page as &NSView, &dawn, &pill].into_iter().for_each(|view| blur.addSubview(view));
    pill.setHidden(true);
    let card = Card { panel: panel.clone(), blur, event: event.clone(), one: meeting_of(event), about: String::new(), points: vec![], page, head, sun, pill, note, folded: false, recorded: false };
    CARD.set(Some(card));
    look();
    fill();
    // It comes without taking the person out of the app that they are in.
    panel.setAlphaValue(0.0);
    panel.orderFrontRegardless();
    glide(0.3, move || panel.animator().setAlphaValue(1.0), || {});
}

/// A window without a frame that floats over every other app, dark or light, and what lies in it. It takes the keyboard only when somebody types in it.
pub fn window(mtm: MainThreadMarker, area: CGRect, title: &str, dark: bool) -> (Retained<Panel>, Retained<NSVisualEffectView>) {
    // SAFETY: the usual way to make a window, and this program keeps it for as long as it needs it, so AppKit may not release it.
    let panel: Retained<Panel> = unsafe {
        let panel: Retained<Panel> = msg_send![
            super(Panel::alloc(mtm).set_ivars(())), initWithContentRect: area, styleMask: NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel, backing: NSBackingStoreType::Buffered, defer: false
        ];
        panel.setReleasedWhenClosed(false);
        panel
    };
    panel.setOpaque(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setHasShadow(true);
    panel.setHidesOnDeactivate(false);
    panel.setBecomesKeyOnlyIfNeeded(true);
    panel.setMovableByWindowBackground(true);
    panel.setLevel(FLOATING);
    panel.setCollectionBehavior(NSWindowCollectionBehavior::CanJoinAllSpaces | NSWindowCollectionBehavior::FullScreenAuxiliary);
    // What is on it is for the person, and not for whoever sees their shared screen. Not every app that records a screen keeps to that.
    panel.setSharingType(NSWindowSharingType::None);
    // SAFETY: names that AppKit has had since macOS 10.14.
    panel.setAppearance(NSAppearance::appearanceNamed(unsafe { if dark { NSAppearanceNameDarkAqua } else { NSAppearanceNameAqua } }).as_deref());
    panel.setTitle(&NSString::from_str(title));

    let blur = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), rect(0.0, 0.0, area.size.width, area.size.height));
    blur.setMaterial(if dark { NSVisualEffectMaterial::HUDWindow } else { NSVisualEffectMaterial::Popover });
    blur.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
    blur.setState(NSVisualEffectState::Active);
    blur.setWantsLayer(true);
    if let Some(layer) = blur.layer() {
        layer.setMasksToBounds(true);
        layer.setBorderWidth(1.0);
        layer.setBorderColor(Some(&rgba(0xffffff, if dark { 0.18 } else { 0.8 })));
    }
    round(&blur, PILL / 2.0);
    blur.setAutoresizingMask(Fit::ViewWidthSizable | Fit::ViewHeightSizable);
    // The blur lies in the content of the window and is not the content itself. If it were, AppKit would make the corners of the window out of its mask as well, and macOS 26.5 ends the program over that.
    let under = NSView::initWithFrame(NSView::alloc(mtm), blur.frame());
    under.addSubview(&blur);
    panel.setContentView(Some(&under));
    (panel, blur)
}

/// Rounds the corners of such a window. The layer cuts what lies in it, and the picture cuts the blur behind it and the shadow, which macOS makes outside of that layer: without the picture both kept
/// their square corners, and over a white page these stood out behind the round ones. The shadow has to be made anew after it.
pub fn round(blur: &NSVisualEffectView, size: f64) {
    if let Some(layer) = blur.layer() {
        layer.setCornerRadius(size);
    }
    let draw = RcBlock::new(move |area: NSRect| {
        if let Some(pen) = Pen::current() {
            pen.round(area, size, &rgb(0x000000));
        }
        Bool::YES
    });
    // Only the corners are drawn, and the one point between them is stretched.
    let side = 2.0 * size + 1.0;
    let mask = NSImage::imageWithSize_flipped_drawingHandler(NSSize::new(side, side), false, &draw);
    mask.setCapInsets(NSEdgeInsets { top: size, left: size, bottom: size, right: size });
    mask.setResizingMode(NSImageResizingMode::Stretch);
    blur.setMaskImage(Some(&mask));
}

/// The card gets out of the way of what comes over the same call.
pub fn rest() {
    if with_card(|_| ()).is_some() {
        fold(true);
    }
}

/// How much of the right upper corner the card takes.
pub fn takes() -> f64 {
    with_card(|card| card.panel.frame().size.height + EDGE).unwrap_or(0.0)
}

pub fn close() {
    if let Some(card) = CARD.take() {
        let panel = card.panel;
        glide(0.15, { let panel = panel.clone(); move || panel.animator().setAlphaValue(0.0) }, move || panel.orderOut(None));
    }
}

/// Each half minute: the card of a meeting that begins now comes, and one that is long over goes.
pub fn tick() {
    let now = when::now();
    let over = with_card(|card| card.event.end + AFTER < now && card.note.stringValue().length() == 0 && !card.points.iter().any(|point| point.done));
    if over == Some(true) {
        close();
    }
    with_card(|card| {
        card.head.setNeedsDisplay(true);
        card.pill.setNeedsDisplay(true);
    });
    // A recording began or ended, or it was too short to keep.
    if with_card(|card| card.recorded != card.is_recorded()) == Some(true) {
        fill();
    }
    let day = crate::brief::today();
    let begins = day.all.iter().find(|event| event.start <= now + 15 && now < event.start + 120 && event.end > now && !(event.call.is_empty() && day::people(event).is_empty()));
    if let Some(event) = begins && settings::with(|settings| settings.meeting_card) && !BEGUN.with_borrow(|begun| begun.contains(&(event.id.clone(), event.start))) {
        show(event);
    }
}

/// Claude has found out something, perhaps about this one.
pub fn prepared() {
    if with_card(|_| ()).is_some() {
        look();
        fill();
    }
}

/// What is to be settled: from Claude, or else the mails of these people that wait. What was ticked stays so.
fn look() {
    let Some((key, guests)) = with_card(|card| (card.one.key.clone(), card.one.guests.clone())) else { return };
    let from = |mail: Option<(u32, u32)>| mail.and_then(|(mail, date)| {
        let mut who = None;
        with_mails(|mails| who = mails.author(mail, date));
        Some(format!("{}, {}", day::first(&who?), if date >= when::midnight(when::now(), 0) { hand(date) } else { when::in_list(date, when::now()) }))
    }).unwrap_or_default();
    if let Some(brief) = notes::of(&dir(), &key).filter(|brief| !brief.is_empty()) {
        let points = brief.settle.iter().map(|fact| Point { words: fact.words.clone(), from: from(fact.mail), done: false }).collect();
        return take(&key, brief.stands.words, points);
    }
    with_mails(|mails| mails.owed(move |needs, _| dispatch2::DispatchQueue::main().exec_async(move || {
        let mut all = vec![];
        with_mails(|mails| all = needs.iter().take(60).filter_map(|row| mails.told(*row)).collect());
        all.retain(|one| guests.iter().any(|guest| guest.1.eq_ignore_ascii_case(&one.address)));
        let points = all.iter().take(notes::POINTS).map(|one| Point { words: one.words.clone(), from: format!("{} waits for your answer", day::first(&one.name)), done: false }).collect();
        take(&key, String::new(), points);
        fill();
    })));
}

fn take(key: &str, about: String, mut points: Vec<Point>) {
    CARD.with_borrow_mut(|card| if let Some(card) = card.as_mut().filter(|card| card.one.key == key) {
        for point in &mut points {
            point.done = card.points.iter().any(|old| old.done && old.words == point.words);
        }
        card.about = about;
        card.points = points;
    });
}

fn turn(n: usize) {
    CARD.with_borrow_mut(|card| if let Some(point) = card.as_mut().and_then(|card| card.points.get_mut(n)) { point.done = !point.done });
    fill();
}

fn fold(folded: bool) {
    CARD.with_borrow_mut(|card| if let Some(card) = card { card.folded = folded });
    fill();
}

impl Card {
    /// Whether this meeting is recorded or was. The recorder has a place for notes and writes the mail to the others then, and nobody needs either twice.
    fn is_recorded(&self) -> bool {
        recorder::with(|now| now.call.event == self.one.key) == Some(true) || crate::calls::has(&self.one.key)
    }

    fn share(&self) -> f64 {
        if self.points.is_empty() { 0.0 } else { self.points.iter().filter(|point| point.done).count() as f64 / self.points.len() as f64 }
    }

    /// Whether it goes on, and since when.
    fn state(&self) -> String {
        let now = when::now();
        let minutes = now.saturating_sub(self.event.start) / 60;
        match () {
            () if now >= self.event.end => "Over".into(),
            () if now < self.event.start => format!("Begins at {}", hand(self.event.start)),
            () if minutes < 1 => "Begins now".into(),
            () if minutes == 1 => "Started a minute ago".into(),
            () if minutes < 60 => format!("Started {minutes} minutes ago"),
            () => format!("Since {}", hand(self.event.start)),
        }
    }

    fn under(&self) -> String {
        let names: Vec<&str> = self.one.guests.iter().map(|(name, address)| if name.is_empty() { address.as_str() } else { name.as_str() }).collect();
        let till = format!("until {}", hand(self.event.end));
        if names.is_empty() { till } else { format!("{}, {till}", day::list(&names, 2)) }
    }

    /// How much is still to be settled.
    fn left(&self) -> String {
        match (self.points.len(), self.points.iter().filter(|point| !point.done).count()) {
            (0, _) => format!("Until {}", hand(self.event.end)),
            (1, 0) => "Settled".into(),
            (_, 0) => "All settled".into(),
            (_, left) => format!("{left} to settle"),
        }
    }
}

/// Writes the card, and gives it the height that it needs. Its upper right corner stays where it is.
fn fill() {
    CARD.with_borrow_mut(|card| if let Some(card) = card { card.recorded = card.is_recorded() });
    let Some(high) = with_card(|card| if card.folded { PILL } else { SKY + body(card) }) else { return };
    with_card(|card| {
        let folded = card.folded;
        let wide = if folded { with_fonts(|f| f.stop.width(&card.event.title).max(f.small.width(&card.left()))).min(240.0).ceil() + 82.0 } else { WIDE };
        let old = card.panel.frame();
        let new = rect(old.origin.x + old.size.width - wide, old.origin.y + old.size.height - high, wide, high);
        // First the window, because it moves what stands in it.
        card.panel.setFrame_display(new, false);
        card.pill.setHidden(!folded);
        card.page.setHidden(folded);
        // SAFETY: the sky stays for as long as what stands on it.
        if let Some(dawn) = unsafe { card.head.superview() } {
            dawn.setHidden(folded);
            dawn.setNeedsDisplay(true);
            dawn.setFrame(rect(0.0, high - SKY, WIDE, SKY));
        }
        card.page.setFrame(rect(0.0, 0.0, WIDE, (high - SKY).max(1.0)));
        card.pill.setFrame(rect(0.0, 0.0, wide, PILL));
        round(&card.blur, if folded { PILL / 2.0 } else { ROUND });
        card.panel.invalidateShadow();
        card.head.setNeedsDisplay(true);
        card.pill.setNeedsDisplay(true);
        let to = NSPoint::new(332.0 - 150.0, RISE.0 + (RISE.1 - RISE.0) * card.share() - 150.0);
        let sun = card.sun.clone();
        glide(0.9, move || sun.animator().setFrameOrigin(to), || {});
    });
}

/// What stands under the sky. Says how high that is.
fn body(card: &Card) -> f64 {
    let page = &card.page;
    let typed = card.panel.firstResponder().is_some_and(|first| card.note.currentEditor().is_some_and(|editor| std::ptr::eq(Retained::as_ptr(&editor).cast::<()>(), Retained::as_ptr(&first).cast())));
    page.clear();
    let (lines, wide, mut y) = (Lines { form: Form::new(page), look: Look::of(true) }, WIDE - 2.0 * LEFT, 18.0);
    if !card.about.is_empty() {
        y += lines.paragraph(|f| &f.fact, 0xf5f5f8, &card.about, LEFT, y, 22.0, wide, 4).0 + 16.0;
    }
    if !card.points.is_empty() {
        let all = card.points.iter().all(|point| point.done);
        lines.text(|f| &f.date, if all { 0xffd27a } else { SMALL }, if all { "All settled" } else { "Settle before you hang up" }, LEFT, y, 18.0, wide);
        y += 22.0;
        for (n, point) in card.points.iter().enumerate() {
            let top = y;
            let color = if point.done { 0xb4b6c4 } else { 0xf5f5f8 };
            let mut high = lines.paragraph(|f| &f.fact, color, &point.words, LEFT + 37.0, y + 11.0, 20.0, wide - 37.0, 3).0;
            if !point.from.is_empty() {
                lines.text(|f| &f.plain, SMALL, &point.from, LEFT + 37.0, y + 11.0 + high, 19.0, wide - 37.0);
                high += 19.0;
            }
            y += high + 22.0;
            let done = point.done;
            lines.form.paint(rect(LEFT, top + 12.0, 24.0, 24.0), move |pen, _, area| check(pen, area, done));
            lines.form.hit(rect(LEFT - 8.0, top + 2.0, wide + 16.0, y - top - 4.0), 12.0, move || dispatch2::DispatchQueue::main().exec_async(move || turn(n)));
            lines.rule(LEFT, y, wide);
        }
        y += 16.0;
    }
    // What the person has typed here already stays, with the mail that it goes into.
    let writes = !card.recorded || card.note.stringValue().length() > 0;
    if writes {
        lines.form.paint(rect(LEFT, y, wide, 64.0), |pen, _, area| {
            pen.round(area, 17.0, &rgba(0xffffff, FIELD));
            pen.border(area, 17.0, &rgba(0xffffff, 0.1));
        });
        card.note.setFrame(rect(LEFT + 13.0, y + 11.0, wide - 26.0, 42.0));
        lines.form.add(&card.note);
        if typed {
            card.panel.makeFirstResponder(Some(&card.note));
        }
        y += 78.0;
    }
    let on = !card.one.guests.is_empty();
    let mut at = LEFT;
    if on {
        if writes {
            at += lines.button(|f| &f.button, "Write the follow-up", at, y, 44.0, 22.0, true, || dispatch2::DispatchQueue::main().exec_async(write)) + 16.0;
        }
        lines.link("Open the mails", at, y + 12.0, || dispatch2::DispatchQueue::main().exec_async(mails));
        y += 44.0;
    } else {
        y -= 6.0;
    }
    if notes::of(&dir(), &card.one.key).is_none() && claude::is_preparing() {
        y += 12.0;
        lines.text(|f| &f.plain, SMALL, "Claude is reading your mail with them\u{2026}", LEFT, y, 18.0, wide);
        y += 18.0;
    }
    page.end(y + 22.0);
    y + 22.0
}

/// A round box, with a tick when it is done.
fn check(pen: &Pen, area: CGRect, done: bool) {
    if !done {
        return pen.ring(area, 2.0, 1.0, &rgba(0xffffff, 0.42));
    }
    pen.shadowed(0.0, 9.0, &rgba(0xffa03c, 0.55), || pen.disc(area, &rgb(AMBER)));
    let to = Some(&*pen.0);
    CGContext::save_g_state(to);
    CGContext::set_stroke_color_with_color(to, Some(&rgb(0x2a1206)));
    CGContext::set_line_width(to, 2.2);
    CGContext::add_path(to, Some(&outline("M4.5 12.5l5 5L19.5 7", Affine::translate((area.origin.x + 5.0, area.origin.y + 5.0)) * Affine::scale(14.0 / 24.0))));
    CGContext::stroke_path(to);
    CGContext::restore_g_state(to);
}

/// Opens a mail to the others with what was settled and what the person wrote down. They read it, change it and send it themselves.
fn write() {
    let Some((account, to, title, text)) = with_card(|card| {
        let names: Vec<&str> = card.one.guests.iter().map(|(name, address)| if name.is_empty() { address.as_str() } else { name.as_str() }).collect();
        let settled: Vec<&str> = card.points.iter().filter(|point| point.done).map(|point| point.words.as_str()).collect();
        let to: Vec<String> = card.one.guests.iter().map(|(name, address)| engine::compose::person(name, address)).collect();
        (card.event.account.clone(), to.join(", "), card.event.title.clone(), notes::follow_up(&names, &settled, &card.note.stringValue().to_string(), ""))
    }) else { return };
    composer::write_for(&account, &to, &format!("{title}: follow-up"), &text);
    fold(true);
}

/// Shows what these people wrote.
fn mails() {
    let Some(query) = with_card(|card| notes::with(&card.one.guests.iter().map(|guest| guest.1.as_str()).collect::<Vec<_>>())) else { return };
    fold(true);
    crate::with_window(|w| {
        w.window.makeKeyAndOrderFront(None);
        w.header.search(&query);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One colour over another, as the three parts of what is seen.
    fn over(color: u32, much: f64, under: [f64; 3]) -> [f64; 3] {
        let part = |n: usize| f64::from(color >> (16 - 8 * n) & 255) / 255.0;
        std::array::from_fn(|n| part(n) * much + under[n] * (1.0 - much))
    }

    /// The contrast of two colours, as the rules for readable text (WCAG) count it.
    fn contrast(one: [f64; 3], two: [f64; 3]) -> f64 {
        let light = |color: [f64; 3]| {
            let part = color.map(|part| if part <= 0.04045 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) });
            0.2126 * part[0] + 0.7152 * part[1] + 0.0722 * part[2]
        };
        let (one, two) = (light(one) + 0.05, light(two) + 0.05);
        one.max(two) / one.min(two)
    }

    #[test]
    fn is_read_over_a_white_page_and_over_a_black_one() {
        // macOS darkens what is behind the window, so nothing worse than plain white can come through.
        for behind in [0.0, 0.5, 1.0] {
            let ground = over(GROUND.0, GROUND.1, [behind; 3]);
            let field = over(0xffffff, FIELD, ground);
            let look = Look::of(true);
            for (color, on) in [(look.ink, ground), (SMALL, ground), (look.grey, ground), (look.link, ground), (0xb4b6c4, ground), (0xffd27a, ground), (HINT, ground), (HINT, field), (0xffffff, field)] {
                let found = contrast(over(color, 1.0, on), on);
                assert!(found >= 4.5, "{color:06x} has {found:.2} over {behind}");
            }
        }
    }
}
