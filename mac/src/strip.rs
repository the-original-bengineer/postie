//! The toolbar of the window with the list, drawn by ourselves in the title bar of macOS. The toolbar of macOS stays there without anything in it,
//! for the height and the red, yellow and green button. With its own buttons and search field it takes 8.5 MB and 0.06 s of each start.
use std::cell::{Cell, OnceCell, RefCell};
use std::time::Instant;

use objc2::rc::{Retained, Weak};
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSAutoresizingMaskOptions as Fit, NSEvent, NSFocusRingType, NSFont, NSGlassEffectContainerView, NSGlassEffectView, NSSplitView, NSSplitViewDidResizeSubviewsNotification, NSTextField, NSView,
    NSWindow, NSWindowButton, NSWindowDidBecomeMainNotification, NSWindowDidResignMainNotification, NSWindowTitleVisibility,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSPoint, NSRange, NSRect, NSRunLoop, NSRunLoopCommonModes, NSSize, NSString};
use objc2_quartz_core::{CADisplayLink, CALayer, CATransaction};

use crate::button::{Button, Pick, Style};
use crate::draw::{Pen, at_night, native, rect, themed};
use crate::drops::Spring;
use crate::glass;
use crate::header::{Do, Header};
use crate::panes;
use crate::settings;
use crate::touch::is_still;

/// A button and the capsule that it shares with its neighbours are so high, and a button is so wide.
const HIGH: f64 = 36.0;
const EACH: f64 = 38.0;
/// The glass on a dark sky.
const NIGHT: (u32, f64) = (0x16_153a, 0.5);
/// The button on the sidebar is smaller on each side.
const SMALLER: f64 = 4.0;
/// Around a capsule that we draw ourselves, for its shadow. Glass brings its own.
fn edge() -> f64 {
    if glass::is_there() { 0.0 } else { 4.0 }
}
/// Behind the red, yellow and green button of macOS.
const FIRST: f64 = 96.0;
/// The search field, and the least that it is of use with. Where even that does not fit it is a button.
const FIELD: f64 = 300.0;
/// While somebody types in it, because what it finds hangs under it.
const WIDE: f64 = 600.0;
const LEAST: f64 = 140.0;
/// The room for the name of the place where the list goes on under the buttons of the mail.
const TITLE: f64 = 230.0;
pub const SEARCH: &str = "Search anything";
pub const CLAUDE: &str = "Ask Claude";
/// The first button makes what the person is looking at: a mail, or an event in the calendar.
const NEW: [&str; 2] = ["New Message", "New Event"];
const DAY: &str = "My Day";
const BRIEF: &str = "Your Brief";
pub const WEATHER: &str = "Weather";

#[derive(Default)]
pub struct WordsState(RefCell<(String, String)>);

define_class!(
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "EmailTitle"]
    #[ivars = WordsState]
    struct Words;

    impl Words {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        /// The window moves with a drag here, and a double click does what the person has chosen for title bars.
        #[unsafe(method_id(hitTest:))]
        fn hit(&self, _at: NSPoint) -> Option<Retained<NSView>> {
            None
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let Some(pen) = Pen::current() else { return };
            let (title, under) = &*self.ivars().0.borrow();
            let NSSize { width, height } = self.bounds().size;
            themed(|t| {
                if t.paper {
                    let (top, high) = if under.is_empty() { (0.0, height) } else { (-2.0, 23.0) };
                    pen.text(&t.title, &t.text, title, 0.0, top, high, width);
                    pen.text(&t.time, &t.grey, under, 0.0, 20.0, 16.0, width);
                } else if under.is_empty() {
                    pen.text(&t.heading, &t.text, title, 0.0, 0.0, height, width);
                } else {
                    pen.text(&t.heading, &t.text, title, 0.0, 1.0, 18.0, width);
                    pen.text(&t.time, &t.grey, under, 0.0, 18.0, 17.0, width);
                }
            });
        }

        #[unsafe(method(isAccessibilityElement))]
        fn is_element(&self) -> bool {
            true
        }

        #[unsafe(method_id(accessibilityRole))]
        fn role(&self) -> Retained<NSString> {
            NSString::from_str("AXStaticText")
        }

        #[unsafe(method_id(accessibilityValue))]
        fn value(&self) -> Retained<NSString> {
            let (title, under) = &*self.ivars().0.borrow();
            NSString::from_str(&if under.is_empty() { title.clone() } else { format!("{title}, {under}") })
        }
    }
);

define_class!(
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "EmailPill"]
    /// It lies on something that is glass already, and has no ground of its own. And it lies on a dark sky.
    #[ivars = (Cell<bool>, Cell<bool>)]
    struct Pill;

    impl Pill {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            if let Some(pen) = Pen::current().filter(|_| !self.ivars().0.get()) {
                let NSSize { width, height } = self.bounds().size;
                let draw = || themed(|t| glass::draw(&pen, t, width, height));
                if self.ivars().1.get() { at_night(draw) } else { draw() }
            }
        }
    }
);

define_class!(
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "PostieBar"]
    #[ivars = ()]
    /// Holds all the glass of the toolbar.
    struct Ground;

    impl Ground {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

/// Something in the toolbar with the glass under it, where there is any.
struct Cup {
    view: Retained<NSView>,
    glass: Option<Retained<NSGlassEffectView>>,
}

impl Cup {
    fn new(view: &NSView) -> Self {
        let glass = glass::is_there().then(|| {
            let glass = NSGlassEffectView::initWithFrame(NSGlassEffectView::alloc(view.mtm()), view.frame());
            glass.setCornerRadius(HIGH / 2.0);
            glass.setContentView(Some(view));
            glass
        });
        Self { view: objc2::Message::retain(view), glass }
    }

    fn outer(&self) -> &NSView {
        self.glass.as_deref().map_or(&*self.view, |glass| glass)
    }

    fn set(&self, area: NSRect) {
        if self.outer().frame() != area {
            self.outer().setFrame(area);
        }
        if self.glass.is_some() && self.view.frame().size != area.size {
            self.view.setFrame(rect(0.0, 0.0, area.size.width, area.size.height));
        }
    }

    fn wide(&self) -> f64 {
        self.outer().frame().size.width - 2.0 * edge()
    }

    fn hide(&self, hidden: bool) {
        self.outer().setHidden(hidden);
    }
}

#[derive(Default)]
pub struct SearchState {
    /// Made when somebody searches for the first time. Until then the field is a drawing.
    field: OnceCell<Retained<NSTextField>>,
    clear: OnceCell<Retained<Button>>,
    header: OnceCell<Weak<Header>>,
    /// The keys go into it.
    active: Cell<bool>,
    /// Something is typed, so the words that say what the field is for are gone.
    typed: Cell<bool>,
    /// It lies on a dark sky.
    night: Cell<bool>,
}

define_class!(
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "EmailSearch"]
    #[ivars = SearchState]
    struct Search;

    impl Search {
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

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {
            self.begin();
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let Some(pen) = Pen::current() else { return };
            let NSSize { width, height } = self.bounds().size;
            let draw = || themed(|t| {
                glass::draw(&pen, t, width, height);
                if self.ivars().active.get() {
                    pen.border(rect(edge(), edge(), width - 2.0 * edge(), height - 2.0 * edge()), HIGH / 2.0, &t.accent);
                }
                let small = width < LEAST;
                // While it grows the sign stays where it is, and the words come once there is room for them.
                let size = if small { 18.0 } else { 16.0 };
                pen.icon(&t.icons.search, ((width - size) / 2.0).min(edge() + 12.0), (height - size) / 2.0, size, if small { &t.text } else { &t.grey });
                // Not the placeholder of the text field: macOS leaves that one standing under what is typed.
                let seen = seen(width);
                if seen > 0.0 && !self.ivars().typed.get() {
                    pen.faint(seen, || _ = pen.text(&t.note, &t.grey, SEARCH, edge() + 36.0, 0.0, height, width - 2.0 * edge() - 44.0));
                }
            });
            if self.ivars().night.get() { at_night(draw) } else { draw() }
        }

        #[unsafe(method(isAccessibilityElement))]
        fn is_element(&self) -> bool {
            self.ivars().field.get().is_none_or(|field| field.isHidden())
        }

        #[unsafe(method_id(accessibilityRole))]
        fn role(&self) -> Retained<NSString> {
            NSString::from_str("AXTextField")
        }

        #[unsafe(method_id(accessibilitySubrole))]
        fn subrole(&self) -> Retained<NSString> {
            NSString::from_str("AXSearchField")
        }

        #[unsafe(method_id(accessibilityLabel))]
        fn label(&self) -> Retained<NSString> {
            NSString::from_str(SEARCH)
        }

        #[unsafe(method(accessibilityPerformPress))]
        fn press(&self) -> bool {
            self.begin();
            true
        }
    }
);

/// How much of the words in the search field is seen when it is so wide.
fn seen(wide: f64) -> f64 {
    ((wide - 80.0) / (LEAST - 80.0)).clamp(0.0, 1.0)
}

/// What stands beside each other at the right on its way to another place, each with where it is, how wide it is, and when it sets out.
struct Flow {
    since: Instant,
    last: Instant,
    parts: Vec<(usize, Spring, Spring, f64)>,
}

/// While it moves, glass runs together from so far on, and it moves for so long.
const RUNS: f64 = 15.0;
const FLOWS: f64 = 0.62;

impl Search {
    fn begin(&self) {
        if let Some(header) = self.ivars().header.get().and_then(Weak::load) {
            header.focus();
        }
    }

    fn field(&self) -> &Retained<NSTextField> {
        let state = self.ivars();
        state.field.get_or_init(|| {
            let mtm = self.mtm();
            let field = NSTextField::initWithFrame(NSTextField::alloc(mtm), rect(0.0, 0.0, 100.0, 17.0));
            let words = NSString::from_str(SEARCH);
            field.setFont(Some(&NSFont::systemFontOfSize(13.0)));
            field.setAccessibilityLabel(Some(&words));
            // SAFETY: every view has this method, and it takes a name.
            let () = unsafe { msg_send![&field, setAccessibilitySubrole: &*NSString::from_str("AXSearchField")] };
            field.setBezeled(false);
            field.setDrawsBackground(false);
            field.setFocusRingType(NSFocusRingType::None);
            if let Some(cell) = field.cell() {
                cell.setScrollable(true);
            }
            let header = state.header.get().and_then(Weak::load);
            // SAFETY: the header lives as long as the window with this field.
            unsafe { field.setDelegate(header.as_deref().map(ProtocolObject::from_ref)) };
            self.addSubview(&field);
            let clear = Button::icon(mtm, (0.0, 0.0), |icons| &icons.close, 14.0, "Clear Search", move || {
                if let Some(header) = &header {
                    header.search("");
                    header.focus();
                }
            });
            self.addSubview(&clear);
            state.clear.set(clear).ok();
            field
        })
    }

    /// The text field and the x fill the capsule.
    fn arrange(&self) {
        let state = self.ivars();
        let (Some(field), Some(clear)) = (state.field.get(), state.clear.get()) else { return };
        let NSSize { width, height } = self.bounds().size;
        let small = width < LEAST;
        // Signs that are still being put together, as in Japanese, are only in the editor.
        let typed = field.currentEditor().map_or_else(|| field.stringValue(), |editor| editor.string()).length() > 0;
        if state.typed.replace(typed) != typed {
            self.setNeedsDisplay(true);
        }
        // While it grows it has the keys already, and a hidden one would lose them.
        field.setHidden(small && !state.active.get());
        field.setAlphaValue(seen(width));
        clear.setHidden(small || !typed);
        field.setFrame(rect(edge() + 34.0, (height - 17.0) / 2.0, (width - 2.0 * edge() - 34.0 - 32.0).max(10.0), 17.0));
        clear.setFrameOrigin(NSPoint::new(width - edge() - 33.0, (height - 30.0) / 2.0));
    }
}

pub struct StripState {
    split: Retained<NSSplitView>,
    words: Retained<Words>,
    /// Holds all of this. Glass that lies side by side is painted in one go and looks the same.
    ground: Retained<Ground>,
    /// The one for the sidebar.
    side: Cup,
    pill: Retained<Pill>,
    /// A new mail and the way to the brief, before the search field, and the weather while the brief is there.
    write: Cup,
    weather: Cup,
    /// There is a word about the weather.
    has_weather: Cell<bool>,
    /// Leads from a mail that lies over the list to the list.
    back: Cup,
    /// The two panels, at the edge where they open.
    beside: Cup,
    /// All that can be done with a mail, while there is one.
    mail: Cup,
    has_mail: Cell<bool>,
    /// In a narrow window only what is needed most of all stands there. The menu has the rest.
    few: Cell<bool>,
    search: Retained<Search>,
    field: Cup,
    buttons: Vec<Retained<Button>>,
    /// Goes on with the line between the list and the mail.
    line: Retained<CALayer>,
    /// Holds the glass, where there is any, and what of it moves right now.
    whole: OnceCell<Retained<NSGlassEffectContainerView>>,
    flow: RefCell<Option<Flow>>,
    link: RefCell<Option<Retained<CADisplayLink>>>,
    /// Whether all of this lies on a dark sky, and the button for the sidebar on the sidebar, when that was looked at last.
    night: Cell<Option<(bool, bool)>>,
    /// What macOS paints under the title bar, while something of ours lies there instead.
    away: RefCell<Vec<Retained<NSView>>>,
}

define_class!(
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "EmailStrip"]
    #[ivars = StripState]
    pub struct Strip;

    impl Strip {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        /// Between the buttons it is the title bar of macOS.
        #[unsafe(method_id(hitTest:))]
        fn hit(&self, at: NSPoint) -> Option<Retained<NSView>> {
            // SAFETY: the method of the class above takes the same point.
            let hit: Option<Retained<NSView>> = unsafe { msg_send![super(self), hitTest: at] };
            hit.filter(|view| is_ours(view))
        }

        #[unsafe(method(setFrameSize:))]
        fn set_size(&self, size: NSSize) {
            // SAFETY: as above.
            let () = unsafe { msg_send![super(self), setFrameSize: size] };
            self.place();
        }

        #[unsafe(method(moved:))]
        fn moved(&self, _note: &NSNotification) {
            self.place();
            crate::brief::moved();
        }

        /// The next frame of what moves here.
        #[unsafe(method(flows:))]
        fn flows(&self, _link: &CADisplayLink) {
            self.go_on();
        }

        /// Another window is in front, or this one again.
        #[unsafe(method(lit:))]
        fn lit(&self, note: &NSNotification) {
            // SAFETY: AppKit exports the name.
            let main = *note.name() == *unsafe { NSWindowDidBecomeMainNotification };
            // Glass that is let through itself is no glass any more, so only what lies on it gets fainter.
            let (state, much) = (self.ivars(), if main { 1.0 } else { 0.5 });
            state.buttons.iter().map(|button| &***button as &NSView).chain([&*state.words as &NSView, &state.search]).for_each(|view| view.setAlphaValue(much));
            // By now macOS has made everything that belongs to its title bar.
            self.place();
        }
    }
);

/// Whether this is a button or the search field, or something inside of them.
fn is_ours(view: &NSView) -> bool {
    let mut view = Some(objc2::Message::retain(view));
    while let Some(now) = view {
        if now.downcast_ref::<Button>().is_some() || now.downcast_ref::<Search>().is_some() {
            return true;
        }
        // SAFETY: a view keeps what it lies in for as long as it lies there.
        view = if now.downcast_ref::<Strip>().is_some() { None } else { unsafe { now.superview() } };
    }
    false
}

fn pill(mtm: MainThreadMarker, header: &Weak<Header>, buttons: &[(&str, Do, Pick)], all: &mut Vec<Retained<Button>>) -> Retained<Pill> {
    // A capsule with one button is round.
    let each = if buttons.len() == 1 { HIGH } else { EACH };
    // SAFETY: the usual way to make a view.
    let pill: Retained<Pill> = unsafe { msg_send![super(Pill::alloc(mtm).set_ivars(Default::default())), initWithFrame: rect(0.0, 0.0, each * buttons.len() as f64 + 2.0 * edge(), HIGH + 2.0 * edge())] };
    pill.setWantsLayer(true);
    for (n, (name, does, icon)) in buttons.iter().enumerate() {
        let (header, does) = (header.clone(), *does);
        let style = if does == Do::Brief { Style::Dawn } else { Style::Bar };
        let button = Button::new(mtm, rect(edge() + n as f64 * each, edge(), each, HIGH), Some((*icon, 18.0)), "", name, style, does == Do::More, move || {
            if let Some(header) = header.load() {
                header.run(does);
            }
        });
        pill.addSubview(&button);
        all.push(button);
    }
    pill
}

impl Strip {
    /// Puts it into the title bar of a window that has its panes already.
    pub fn new(window: &NSWindow, split: Retained<NSSplitView>, header: &Retained<Header>) -> Option<Retained<Self>> {
        use crate::deed::Deed;
        let mtm = window.mtm();
        // SAFETY: the bar with the red button stays for as long as the window does.
        let bar = unsafe { window.standardWindowButton(NSWindowButton::CloseButton)?.superview() }?;
        let owner = Weak::from_retained(header);
        let mut buttons = vec![];
        let mut pill = |ours: &[(&str, Do, Pick)]| pill(mtm, &owner, ours, &mut buttons);
        let own = pill(&[("Show or Hide the Sidebar", Do::Sidebar, |i| &i.sidebar)]);
        let write = pill(&[(NEW[0], Do::Compose, |i| &i.compose), (BRIEF, Do::Brief, |i| &i.sun)]);
        let weather = pill(&[(WEATHER, Do::Weather, |i| &i.sun)]);
        let back = pill(&[("Back to the List", Do::Back, |i| &i.back)]);
        let beside = pill(&[(DAY, Do::Day, |i| &i.today), (CLAUDE, Do::Claude, |i| &i.spark)]);
        // What is done less often is in the menu, so that everything here can be told apart at a glance.
        let mail = pill(&[
            ("Reply", Do::Deed(Deed::Reply), |i| &i.reply),
            ("Reply All", Do::Deed(Deed::ReplyAll), |i| &i.reply_all),
            ("Forward", Do::Deed(Deed::Forward), |i| &i.forward),
            ("Archive", Do::Deed(Deed::Archive), |i| &i.archive),
            ("Trash", Do::Deed(Deed::Trash), |i| &i.trash),
            ("More", Do::More, |i| &i.more),
        ]);
        // SAFETY: the usual way to make a view, three times.
        let (words, search): (Retained<Words>, Retained<Search>) = unsafe {
            (
                msg_send![super(Words::alloc(mtm).set_ivars(WordsState::default())), initWithFrame: rect(0.0, 0.0, 100.0, HIGH)],
                msg_send![super(Search::alloc(mtm).set_ivars(SearchState::default())), initWithFrame: rect(0.0, 0.0, FIELD, HIGH + 2.0 * edge())],
            )
        };
        search.ivars().header.set(owner.clone()).ok();
        let line = CALayer::new();
        // SAFETY: the usual way to make a view.
        let ground: Retained<Ground> = unsafe { msg_send![super(Ground::alloc(mtm).set_ivars(())), initWithFrame: bar.bounds()] };
        ground.setAutoresizingMask(Fit::ViewWidthSizable | Fit::ViewHeightSizable);
        let cup = |view: &Pill| Cup::new(view);
        let state = StripState {
            split: split.clone(), words, ground, side: cup(&own), write: cup(&write), weather: cup(&weather), has_weather: Cell::new(false), back: cup(&back), beside: cup(&beside), mail: cup(&mail), has_mail: Cell::new(false), few: Cell::new(false),
            field: Cup::new(&search), search, pill: own, buttons, line, whole: OnceCell::new(), flow: RefCell::default(), link: RefCell::default(), night: Cell::new(None), away: RefCell::default(),
        };
        // SAFETY: as above.
        let this: Retained<Self> = unsafe { msg_send![super(Self::alloc(mtm).set_ivars(state)), initWithFrame: bar.bounds()] };
        this.setWantsLayer(true);
        this.setAutoresizingMask(Fit::ViewWidthSizable | Fit::ViewHeightSizable);
        let state = this.ivars();
        this.layer().inspect(|layer| layer.addSublayer(&state.line));
        state.words.setWantsLayer(true);
        state.search.setWantsLayer(true);
        state.ground.addSubview(&state.words);
        [&state.side, &state.write, &state.weather, &state.back, &state.beside, &state.mail, &state.field].into_iter().for_each(|cup| state.ground.addSubview(cup.outer()));
        if glass::is_there() {
            let whole = NSGlassEffectContainerView::initWithFrame(NSGlassEffectContainerView::alloc(mtm), this.bounds());
            whole.setAutoresizingMask(Fit::ViewWidthSizable | Fit::ViewHeightSizable);
            whole.setContentView(Some(&state.ground));
            this.addSubview(&whole);
            state.whole.set(whole).ok();
        } else {
            this.addSubview(&state.ground);
        }
        window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
        bar.addSubview(&this);
        let center = NSNotificationCenter::defaultCenter();
        // SAFETY: the methods exist above and take a notification. The strip lives as long as its window.
        unsafe {
            center.addObserver_selector_name_object(&this, sel!(moved:), Some(NSSplitViewDidResizeSubviewsNotification), Some(&split));
            for name in [NSWindowDidBecomeMainNotification, NSWindowDidResignMainNotification] {
                center.addObserver_selector_name_object(&this, sel!(lit:), Some(name), Some(window));
            }
        }
        this.redress();
        this.place();
        Some(this)
    }

    /// Everything stands by the panes under it, so it goes along when the person moves a line between them.
    pub fn place(&self) {
        self.arrange();
        // What is on its way goes on from where it is, to where it belongs now.
        let ends: Vec<NSRect> = self.cups().iter().map(|cup| cup.outer().frame()).collect();
        if let Some(flow) = &mut *self.ivars().flow.borrow_mut() {
            for (n, x, wide, _) in &mut flow.parts {
                (x.to, wide.to) = (ends[*n].origin.x, ends[*n].size.width);
            }
        }
        self.show_flow();
        crate::anything::place();
    }

    /// All that can move aside when the search field grows.
    fn cups(&self) -> [&Cup; 5] {
        let state = self.ivars();
        [&state.field, &state.write, &state.beside, &state.weather, &state.mail]
    }

    /// Lets everything flow to where `change` puts it, from where it is now.
    fn flow(&self, change: impl FnOnce()) {
        let state = self.ivars();
        let areas = || self.cups().iter().map(|cup| cup.outer().frame()).collect::<Vec<NSRect>>();
        let from = areas();
        state.flow.take();
        change();
        let to = areas();
        if is_still() || self.window().is_none() {
            return;
        }
        // The field pulls, and the others follow one after the other, so that it runs into them before they part.
        let parts: Vec<_> = from.iter().zip(&to).enumerate().filter(|(n, (from, to))| from != to && !self.cups()[*n].outer().isHidden()).map(|(n, (from, to))| {
            let (pull, brake) = if n == 0 { (190.0, 19.0) } else { (165.0, 17.0) };
            let (mut x, mut wide) = (Spring::new(from.origin.x, pull, brake), Spring::new(from.size.width, pull, brake));
            (x.to, wide.to) = (to.origin.x, to.size.width);
            (n, x, wide, 0.035 * n.min(3) as f64)
        }).collect();
        if parts.is_empty() {
            return;
        }
        let now = Instant::now();
        state.flow.replace(Some(Flow { since: now, last: now, parts }));
        self.show_flow();
        if state.link.borrow().is_none() {
            // SAFETY: `flows:` exists above and takes the display link. The link is ended when nothing moves any more.
            state.link.replace(Some(unsafe {
                let link = self.displayLinkWithTarget_selector(self, sel!(flows:));
                link.addToRunLoop_forMode(&NSRunLoop::mainRunLoop(), NSRunLoopCommonModes);
                link
            }));
        }
    }

    /// Puts what is on its way where it is by now.
    fn show_flow(&self) {
        let state = self.ivars();
        let areas: Vec<(usize, f64, f64)> = match &*state.flow.borrow() {
            Some(flow) => flow.parts.iter().map(|(n, x, wide, _)| (*n, x.now, wide.now)).collect(),
            None => return,
        };
        let cups = self.cups();
        for (n, x, wide) in areas {
            let area = cups[n].outer().frame();
            if n == 0 {
                self.search(rect(x, area.origin.y, wide.max(HIGH), area.size.height));
            } else {
                cups[n].outer().setFrameOrigin(NSPoint::new(x, area.origin.y));
            }
        }
    }

    fn go_on(&self) {
        let state = self.ivars();
        let (mut rests, mut age) = (true, FLOWS);
        if let Some(flow) = &mut *state.flow.borrow_mut() {
            let now = Instant::now();
            let seconds = (now - flow.last).as_secs_f64().min(0.034);
            flow.last = now;
            age = (now - flow.since).as_secs_f64();
            for (_, x, wide, late) in &mut flow.parts {
                if age < *late {
                    rests = false;
                    continue;
                }
                (0..4).for_each(|_| { x.step(seconds / 4.0); wide.step(seconds / 4.0); });
                rests &= x.rests() && wide.rests();
            }
        }
        // The drops run together in the middle of the way and part again before the end of it.
        if let Some(whole) = state.whole.get() {
            whole.setSpacing(if age < FLOWS { RUNS * (age / FLOWS * std::f64::consts::PI).sin() } else { 0.0 });
        }
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        if rests && age >= FLOWS {
            state.flow.take();
            if let Some(link) = state.link.take() {
                link.invalidate();
            }
            self.arrange();
        } else {
            self.show_flow();
        }
        CATransaction::commit();
    }

    fn arrange(&self) {
        let (state, size) = (self.ivars(), self.bounds().size);
        let there = state.split.arrangedSubviews().to_vec();
        let Some(mut list) = there.get(1).map(|list| list.frame().origin.x) else { return };
        // The button for the sidebar stays there, also when that is gone.
        let begins = FIRST + HIGH;
        let mut over = false;
        // Since macOS 26 the sidebar floats over what stands beside it, so where that begins says nothing about whether the sidebar is there.
        let mut side = 0.0;
        crate::with_window(|w| side = w.panes.side_edge());
        self.bare(list.max(side) > begins);
        self.tone();
        crate::with_window(|w| over = panes::kind() == panes::Kind::Off && w.reader.opened().is_some() && !crate::week::is_shown());
        let calendar = crate::week::is_shown();
        self.button(DAY).inspect(|button| {
            button.is_off(calendar);
            button.is_on(!calendar && crate::side::open() == Some(crate::side::Side::Day));
        });
        let makes = usize::from(crate::week::is_ready());
        if let Some(button) = self.button(NEW[1 - makes]) {
            button.setToolTip(Some(&NSString::from_str(NEW[makes])));
            button.shows(if makes == 1 { |i| &i.plus } else { |i| &i.compose });
        }
        let brief = crate::brief::is_shown();
        self.ground(!brief && !settings::is_sky());
        if brief {
            // The sky begins under the sidebar, and what stands on it beside it.
            crate::with_window(|w| list = list.max(w.panes.side_edge()));
        }
        self.button(BRIEF).inspect(|button| button.is_on(brief));
        let beside = panes::kind() == panes::Kind::Right && !calendar && !brief && !crate::stead::is_wide();
        let mail = there.get(2).filter(|_| beside).map_or(list.max(begins) + if over { HIGH + 12.0 } else { 0.0 } + TITLE, |mail| mail.frame().origin.x);
        let y = (size.height - HIGH) / 2.0;
        // `x` is where the capsule starts to be seen.
        let put = |cup: &Cup, x: f64| cup.outer().setFrameOrigin(NSPoint::new((x - edge()).round(), (y - edge()).round()));
        put(&state.side, FIRST);
        if state.pill.ivars().0.get() && state.side.glass.is_some() {
            state.pill.setFrameOrigin(NSPoint::new(FIRST, y.round()));
        }
        state.words.setHidden(brief);
        state.weather.hide(!brief || !state.has_weather.get());
        // They go over all panes, also over the one at the right edge, which begins under them like the others.
        let of_beside = size.width - 8.0 - state.beside.wide();
        put(&state.beside, of_beside);
        let right = of_beside - 8.0;
        // A new mail and the way to the brief stand before the search field, wherever that is.
        let before = state.write.wide() + 8.0;
        let active = state.search.ivars().active.get();
        if brief {
            // The sky has the whole page, so everything moves to the right and lets it be seen.
            let field = if active { WIDE.min(right - list.max(begins) - before - 24.0).max(FIELD * 0.8) } else { HIGH };
            self.search(rect((right - field - edge()).round(), (y - edge()).round(), field + 2.0 * edge(), HIGH + 2.0 * edge()));
            put(&state.write, right - field - before);
            let of_weather = right - field - before - 8.0 - state.weather.wide();
            put(&state.weather, of_weather);
            if of_weather < list.max(begins) + 8.0 {
                state.weather.hide(true);
            }
            state.back.hide(true);
            state.mail.hide(true);
            state.line.setHidden(true);
            return;
        }
        let first = list.max(begins) + 12.0;
        state.back.hide(!over);
        put(&state.back, first);
        // The search field gives way first, and then some of the buttons.
        self.few(right - before - HIGH < mail + 16.0 + EACH * 6.0);
        put(&state.mail, mail + 8.0);
        let shows = state.has_mail.get() && !calendar && !crate::stead::is_wide();
        let end = if shows { mail + 8.0 + state.mail.wide() + 8.0 } else { mail + 8.0 };
        let room = right - end - before;
        let field = if active {
            WIDE.min(right - mail - 8.0 - before)
        } else if room >= LEAST {
            room.min(FIELD)
        } else {
            HIGH
        };
        self.search(rect((right - field - edge()).round(), (y - edge()).round(), field + 2.0 * edge(), HIGH + 2.0 * edge()));
        let of_write = right - field - before;
        put(&state.write, of_write);
        // Whoever types in a narrow window sees the words, not the buttons.
        state.mail.hide(!shows || end > of_write + 1.0);
        // Without the buttons of a mail the name may go on up to the next ones.
        let words = if over { first + HIGH + 12.0 } else { first };
        let ends = if beside || !state.mail.outer().isHidden() { mail - 8.0 } else { of_write - 12.0 };
        state.words.setFrame(rect(words, y, (ends - words).max(0.0), HIGH));
        CATransaction::begin();
        CATransaction::setDisableActions(true);
        state.line.setFrame(rect(mail - 1.0, 0.0, 1.0, size.height));
        state.line.setHidden(!beside || there.len() < 3 || settings::has_sheets());
        CATransaction::commit();
    }

    /// macOS paints a ground under the title bar. Where the sky lies there is none, so that it goes on to the top of the window and the buttons float on it.
    fn ground(&self, shown: bool) {
        /// Finds what paints it since macOS 26, which stays also in a window that asks for none.
        fn painted(under: &NSView, found: &mut Vec<Retained<NSView>>) {
            for view in under.subviews().to_vec() {
                match view.class().name().to_bytes() {
                    b"EmailStrip" => {}
                    b"NSTitlebarBackgroundView" => found.push(view),
                    _ => painted(&view, found),
                }
            }
        }
        if let Some(window) = self.window() && window.titlebarAppearsTransparent() == shown {
            window.setTitlebarAppearsTransparent(!shown);
        }
        let away = &self.ivars().away;
        if shown {
            return away.take().into_iter().for_each(|view| view.setHidden(false));
        }
        // SAFETY: the bar and what holds it stay for as long as the window does.
        let Some(whole) = (unsafe { self.superview().and_then(|bar| bar.superview()) }) else { return };
        let mut found = vec![];
        painted(&whole, &mut found);
        for view in found.into_iter().filter(|view| !view.isHidden()) {
            view.setHidden(true);
            away.borrow_mut().push(view);
        }
    }

    /// Shows all that can be done with a mail, or the first of each kind and the menu.
    fn few(&self, few: bool) {
        let state = self.ivars();
        if state.few.replace(few) == few {
            return;
        }
        let mut x = edge();
        for (n, button) in state.mail.view.subviews().to_vec().iter().enumerate() {
            let stays = !few || [0, 3, 5].contains(&n);
            button.setHidden(!stays);
            button.setFrameOrigin(NSPoint::new(x, edge()));
            x += if stays { EACH } else { 0.0 };
        }
        let at = state.mail.outer().frame().origin;
        state.mail.set(rect(at.x, at.y, x + edge(), HIGH + 2.0 * edge()));
        state.mail.view.setNeedsDisplay(true);
    }

    fn search(&self, area: NSRect) {
        let (search, field) = (&self.ivars().search, &self.ivars().field);
        if field.outer().frame() != area {
            field.set(area);
            search.setNeedsDisplay(true);
        }
        search.arrange();
    }

    /// The sidebar is glass itself, and glass on glass is a blot. So the button on it has no ground, and gets one when it stands alone.
    fn bare(&self, is_bare: bool) {
        let state = self.ivars();
        if state.pill.ivars().0.replace(is_bare) == is_bare {
            return;
        }
        if let Some(glass) = &state.side.glass {
            if is_bare {
                glass.setContentView(None);
                state.ground.addSubview(&state.pill);
            } else {
                state.pill.removeFromSuperview();
                state.pill.setFrame(rect(0.0, 0.0, HIGH, HIGH));
                glass.setContentView(Some(&state.pill));
            }
            glass.setHidden(is_bare);
        }
        // The sidebar begins where a whole button would, so on it the ground under the pointer is smaller and touches no edge.
        let inset = if is_bare { SMALLER } else { 0.0 };
        if let Some(button) = state.pill.subviews().firstObject() {
            button.setFrame(rect(edge() + inset, edge() + inset, HIGH - 2.0 * inset, HIGH - 2.0 * inset));
        }
        state.pill.setNeedsDisplay(true);
    }

    /// On the dark sky of the brief all of it is dark glass with light signs, also in a light window. The button on the sidebar goes with the sidebar.
    pub fn tone(&self) {
        let state = self.ivars();
        let night = crate::brief::is_night();
        let bare = state.pill.ivars().0.get();
        // SAFETY: constants that AppKit has had since macOS 10.14.
        let look = |night: bool| NSAppearance::appearanceNamed(unsafe { if night || themed(|t| t.dark) { NSAppearanceNameDarkAqua } else { NSAppearanceNameAqua } });
        let own = |cup: &Cup, night: bool| {
            cup.outer().setAppearance(look(night).as_deref());
            // By itself glass is dark or light as it sees fit, and then the signs on it may not be seen.
            cup.glass.iter().for_each(|glass| glass.setTintColor(night.then(|| native(NIGHT.0).colorWithAlphaComponent(NIGHT.1)).as_deref()));
            for view in cup.view.subviews().to_vec() {
                view.downcast_ref::<Button>().inspect(|button| button.at_night(night));
            }
            if let Some(pill) = cup.view.downcast_ref::<Pill>() && pill.ivars().1.replace(night) != night {
                pill.setNeedsDisplay(true);
            }
        };
        if state.night.replace(Some((night, bare))) == Some((night, bare)) {
            return;
        }
        own(&state.side, night && !bare);
        [&state.write, &state.weather, &state.back, &state.beside, &state.mail, &state.field].into_iter().for_each(|cup| own(cup, night));
        state.pill.setAppearance(look(night && !bare).as_deref());
        state.search.ivars().night.set(night);
        state.search.setNeedsDisplay(true);
    }

    /// The weather is this now, or nothing is known about it.
    pub fn weather(&self, shown: Option<(Pick, String)>) {
        let state = self.ivars();
        state.has_weather.set(shown.is_some());
        if let (Some((icon, words)), Some(button)) = (shown, self.button(WEATHER)) {
            button.shows(icon);
            button.says(&words);
            let wide = button.room() + 2.0;
            button.setFrame(rect(edge(), edge(), wide, HIGH));
            let at = state.weather.outer().frame().origin;
            state.weather.set(rect(at.x, at.y, wide + 2.0 * edge(), HIGH + 2.0 * edge()));
            state.weather.view.setNeedsDisplay(true);
        }
        self.place();
    }

    /// Everything looks different now.
    pub fn redress(&self) {
        let state = self.ivars();
        let is_dark = themed(|t| {
            state.line.setBackgroundColor(Some(&t.line));
            t.dark
        });
        // Glass takes after what lies under it. What we draw on it does not, so it keeps to the look of the app.
        // SAFETY: constants that AppKit has had since macOS 10.14.
        self.setAppearance(NSAppearance::appearanceNamed(unsafe { if is_dark { NSAppearanceNameDarkAqua } else { NSAppearanceNameAqua } }).as_deref());
        state.night.set(None);
        self.tone();
        let pills = [&state.side, &state.write, &state.weather, &state.back, &state.beside, &state.mail].into_iter().map(|cup| &*cup.view);
        let buttons = state.buttons.iter().map(|button| &***button as &NSView);
        pills.chain(buttons).chain([&*state.words as &NSView, &state.search]).for_each(|view| view.setNeedsDisplay(true));
    }

    /// What works on a mail is only there while one is open.
    pub fn opened(&self, open: bool) {
        self.ivars().has_mail.set(open);
        self.place();
    }

    pub fn name(&self, title: &str) {
        self.ivars().words.ivars().0.borrow_mut().0 = title.into();
        self.ivars().words.setNeedsDisplay(true);
    }

    pub fn tell(&self, under: &str) {
        let words = &self.ivars().words;
        if words.ivars().0.borrow().1 != under {
            words.ivars().0.borrow_mut().1 = under.into();
            words.setNeedsDisplay(true);
        }
    }

    /// Trial only: the small line under the name.
    pub fn told(&self) -> String {
        self.ivars().words.ivars().0.borrow().1.clone()
    }

    pub fn typed(&self) -> String {
        self.ivars().search.ivars().field.get().map(|field| field.stringValue().to_string()).unwrap_or_default()
    }

    pub fn write(&self, text: &str) {
        let search = &self.ivars().search;
        if text != self.typed() {
            search.field().setStringValue(&NSString::from_str(text));
            self.edited();
        }
    }

    /// The text is another one, so the x comes or goes.
    pub fn edited(&self) {
        self.ivars().search.arrange();
    }

    /// Where the keys go: into the field, or away from it.
    pub fn typing(&self, on: bool) {
        let search = &self.ivars().search;
        if search.ivars().active.replace(on) != on {
            self.flow(|| self.arrange());
            search.setNeedsDisplay(true);
        }
    }

    pub fn focus(&self) {
        let field = self.ivars().search.field().clone();
        self.typing(true);
        self.ivars().search.setNeedsDisplay(true);
        // In full screen the title bar is a window of its own.
        if let Some(window) = field.window() {
            if !window.isKeyWindow() {
                window.makeKeyWindow();
            }
            // It has the keys already where its own editor does, and would lose them for a moment.
            if field.currentEditor().is_none() {
                window.makeFirstResponder(Some(&field));
            }
        }
    }

    pub fn resume(&self) {
        let field = self.ivars().search.field().clone();
        if field.currentEditor().is_none() {
            self.focus();
            if let Some(editor) = field.currentEditor() {
                editor.setSelectedRange(NSRange::new(editor.string().length(), 0));
            }
        }
    }

    /// Where the field is on the screen, or will be when nothing moves any more. `None` while the keys go elsewhere.
    pub fn reach(&self) -> Option<NSRect> {
        let state = self.ivars();
        let window = self.window().filter(|_| state.search.ivars().active.get())?;
        let mut area = state.field.outer().frame();
        if let Some((_, x, wide, _)) = state.flow.borrow().as_ref().and_then(|flow| flow.parts.iter().find(|part| part.0 == 0)) {
            (area.origin.x, area.size.width) = (x.to, wide.to);
        }
        let area = rect(area.origin.x + edge(), area.origin.y + edge(), area.size.width - 2.0 * edge(), area.size.height - 2.0 * edge());
        Some(window.convertRectToScreen(state.ground.convertRect_toView(area, None)))
    }

    pub fn button(&self, name: &str) -> Option<Retained<Button>> {
        self.ivars().buttons.iter().find(|button| button.toolTip().is_some_and(|hint| hint.to_string() == name)).cloned()
    }
}
