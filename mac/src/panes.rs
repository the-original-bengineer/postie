//! Where the mail stands: at the right of the list, under it, or over it.
use std::cell::{Cell, OnceCell, RefCell};
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAnimatablePropertyContainer, NSAutoresizingMaskOptions as Fit, NSClipView, NSColor, NSLayoutAttribute, NSLayoutConstraint, NSScrollView, NSScrollerStyle, NSSplitView, NSSplitViewController, NSSplitViewDividerStyle, NSSplitViewItem, NSTitlebarSeparatorStyle,
    NSScreen, NSView, NSViewController, NSViewFrameDidChangeNotification, NSWindow, NSWindowOrderingMode, NSWindowStyleMask,
};
use objc2_core_graphics::{CGColor, CGPath};
use objc2_foundation::{NSArray, NSNotification, NSNotificationCenter, NSPoint, NSRect, NSSize, NSString, NSUserDefaults};

use crate::draw::themed;
use crate::touch::glide;
use crate::{Root, list, settings, sidebar};

/// How round the sheets are in the look of paper and in the one of the sky, and the ground that shows around them.
const ROUND: (f64, f64) = (14.0, 18.0);
const AROUND: f64 = 10.0;
/// Over the first row of the list on its sheet.
const FIRST: f64 = 6.0;

fn round() -> f64 {
    if settings::is_sky() { ROUND.1 } else { ROUND.0 }
}

/// How much of the ground shows on each side of a sheet. The toolbar leaves enough over it.
#[derive(Clone, Copy)]
struct Edges {
    top: f64,
    left: f64,
    right: f64,
    low: f64,
}

impl Edges {
    const ALL: Self = Self { top: 0.0, left: AROUND, right: AROUND, low: AROUND };
}

define_class!(
    // SAFETY: NSSplitView may be subclassed, and only a method meant for it is overridden.
    #[unsafe(super(NSSplitView))]
    #[name = "EmailSplit"]
    #[ivars = ()]
    struct Split;

    impl Split {
        /// A sheet has an edge of its own, so no line stands beside it. A class that draws the line itself gets a picture as large as a pane from macOS,
        /// 2 MB of it, so this one only says how thick the line is.
        #[unsafe(method(dividerThickness))]
        fn thickness(&self) -> f64 {
            // SAFETY: the method of the class above takes nothing and gives a number.
            if settings::has_sheets() { 0.0 } else { unsafe { msg_send![super(self), dividerThickness] } }
        }
    }
);

define_class!(
    // SAFETY: NSView may be subclassed, and only a method meant for it is overridden.
    #[unsafe(super(NSView))]
    #[name = "EmailLeaf"]
    #[ivars = ()]
    /// The sheet under what stands in a pane, with its shadow. What lies on it is cut to the same corners.
    struct Leaf;

    impl Leaf {
        #[unsafe(method(layout))]
        fn lay(&self) {
            // SAFETY: the method of the class above takes nothing. A path is what the layer expects, and it keeps the path itself.
            unsafe {
                let () = msg_send![super(self), layout];
                if let Some(layer) = self.layer() {
                    let path = CGPath::with_rounded_rect(self.bounds(), round(), round(), std::ptr::null());
                    let () = msg_send![&layer, setShadowPath: &*path];
                }
            }
        }
    }
);

/// Lays the ground of a pane on a sheet so far from its edges, or lets it fill the pane. The sheet is made when it is wanted for the first time.
fn lay(whole: &NSView, edges: Option<Edges>, shown: bool) {
    let views = whole.subviews().to_vec();
    let Some(ground) = views.iter().find_map(|view| view.downcast_ref::<Root>()) else { return };
    let leaf = views.iter().find_map(|view| view.downcast_ref::<Leaf>()).map(Message::retain);
    if edges.is_none() && leaf.is_none() {
        return;
    }
    let (mine, room): (&AnyObject, _) = (ground, edges.unwrap_or(Edges { top: 0.0, left: 0.0, right: 0.0, low: 0.0 }));
    for edge in whole.constraints().to_vec() {
        // SAFETY: what a constraint holds lives as long as the views that it stands between.
        if unsafe { edge.firstItem() }.is_some_and(|item| std::ptr::eq(&*item, mine)) {
            edge.setConstant(match edge.firstAttribute() {
                NSLayoutAttribute::Top => room.top,
                NSLayoutAttribute::Leading => room.left,
                NSLayoutAttribute::Trailing => -room.right,
                NSLayoutAttribute::Bottom => -room.low,
                _ => 0.0,
            });
        }
    }
    let leaf = leaf.unwrap_or_else(|| {
        // SAFETY: the usual way to make a view.
        let leaf: Retained<Leaf> = unsafe { msg_send![super(Leaf::alloc(whole.mtm()).set_ivars(())), init] };
        leaf.setWantsLayer(true);
        leaf.setTranslatesAutoresizingMaskIntoConstraints(false);
        whole.addSubview_positioned_relativeTo(&leaf, NSWindowOrderingMode::Below, Some(ground));
        NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&[
            leaf.topAnchor().constraintEqualToAnchor(&ground.topAnchor()),
            leaf.bottomAnchor().constraintEqualToAnchor(&ground.bottomAnchor()),
            leaf.leadingAnchor().constraintEqualToAnchor(&ground.leadingAnchor()),
            leaf.trailingAnchor().constraintEqualToAnchor(&ground.trailingAnchor()),
        ]));
        leaf
    });
    leaf.setHidden(edges.is_none() || !shown);
    // The shadow has the corners of this look.
    leaf.setNeedsLayout(true);
    if let Some(layer) = ground.layer() {
        layer.setCornerRadius(if edges.is_some() { round() } else { 0.0 });
        layer.setMasksToBounds(edges.is_some());
    }
    themed(|t| if let Some(layer) = leaf.layer() {
        layer.setCornerRadius(round());
        layer.setBackgroundColor(Some(&t.white));
        layer.setBorderWidth(0.5);
        layer.setBorderColor(Some(&t.line));
        let black: Retained<NSColor> = NSColor::blackColor();
        let shade: &CGColor = &black.CGColor();
        layer.setShadowColor(Some(shade));
        // On the light of the sky a sheet floats higher, and its shadow is wider and softer.
        let (much, wide, down) = if settings::is_sky() { (0.09, 16.0, -5.0) } else { (0.1, 9.0, -2.0) };
        layer.setShadowOpacity(if t.dark { 0.45 } else { much });
        layer.setShadowRadius(wide);
        // Down is a smaller number in a view that begins at the bottom.
        layer.setShadowOffset(NSSize::new(0.0, down));
    });
}

fn split(mtm: MainThreadMarker, upright: bool) -> Retained<NSSplitViewController> {
    let whole = NSSplitViewController::new(mtm);
    // SAFETY: the usual way to make a view.
    let split: Retained<Split> = unsafe { msg_send![super(Split::alloc(mtm).set_ivars(())), init] };
    split.setVertical(upright);
    split.setDividerStyle(NSSplitViewDividerStyle::Thin);
    whole.setSplitView(&split);
    whole
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Kind {
    #[default]
    Right,
    Bottom,
    /// The list has all the room, and a mail lies over it while it is open.
    Off,
}

/// Each with its name in the settings, and what the person calls it.
pub const ALL: [(Kind, &str, &str); 3] = [(Kind::Right, "right", "Right"), (Kind::Bottom, "bottom", "Bottom"), (Kind::Off, "off", "Off")];

/// What the person has chosen.
pub fn kind() -> Kind {
    settings::with(|settings| ALL.iter().find(|one| one.1 == settings.reading_pane).map(|one| one.0)).unwrap_or_default()
}

/// The size of the interface that the person has chosen, where 1 is the usual one.
pub fn zoom() -> f64 {
    f64::from(settings::with(|settings| settings.zoom.clamp(80, 140))) / 100.0
}

/// The least and the most that a pane may take. In a larger interface the same words need more room, as far as the screen has it.
fn grown(usual: f64) -> f64 {
    let most = MainThreadMarker::new().and_then(NSScreen::mainScreen).map_or(f64::INFINITY, |screen| screen.visibleFrame().size.width / SMALLEST.0);
    usual * zoom().min(most).max(1.0)
}

const SIDE: (f64, f64) = (200.0, 340.0);
const LIST: (f64, f64) = (320.0, 640.0);
/// The mail beside the list, and what stands beside the sidebar otherwise. The panes and the lines between them fill the smallest window.
const MAIL: f64 = 376.0;
const REST: f64 = 560.0;
/// The panel at the right edge while it is open.
const ASIDE: (f64, f64) = (290.0, 520.0);
/// So long it takes to come and to go, in seconds.
const SLIDE: f64 = 0.28;
/// The smallest window in the usual size of the interface.
const SMALLEST: (f64, f64) = (900.0, 500.0);

/// Keeps the window large enough for everything in it. In a larger interface that is more, and a smaller window grows inside its screen.
pub fn hold(window: &NSWindow) {
    let screen = window.screen().or_else(|| NSScreen::mainScreen(window.mtm())).map(|screen| screen.visibleFrame());
    let room = screen.map_or(NSSize::new(f64::INFINITY, f64::INFINITY), |area| area.size);
    let aside = if crate::side::is_there() { ASIDE.0 } else { 0.0 };
    let least = NSSize::new((grown(SMALLEST.0) + aside).min(room.width.max(SMALLEST.0)).round(), grown(SMALLEST.1).min(room.height.max(SMALLEST.1)).round());
    if window.minSize() != least {
        window.setMinSize(least);
    }
    let mut area = window.frame();
    if window.styleMask().contains(NSWindowStyleMask::FullScreen) || area.size.width >= least.width && area.size.height >= least.height {
        return;
    }
    let top = area.origin.y + area.size.height;
    area.size = NSSize::new(area.size.width.max(least.width), area.size.height.max(least.height));
    area.origin.y = top - area.size.height;
    if let Some(screen) = screen {
        area.origin.x = area.origin.x.min(screen.origin.x + screen.size.width - area.size.width).max(screen.origin.x);
        area.origin.y = area.origin.y.max(screen.origin.y);
    }
    window.setFrame_display(area, true);
}

/// The list has the whole width, so everything in a row stands side by side.
pub fn is_wide() -> bool {
    kind() != Kind::Right
}

pub struct Panes {
    outer: Retained<NSSplitViewController>,
    /// The list above the mail. Made when it is wanted for the first time.
    inner: OnceCell<Retained<NSSplitViewController>>,
    list: (Retained<NSViewController>, Retained<Root>),
    mail: (Retained<NSViewController>, Retained<Root>),
    /// What stands in the place of the list and the mail, while it does.
    over: RefCell<Option<Retained<NSViewController>>>,
    /// That goes on under the toolbar and under the sidebar.
    spreads: Cell<bool>,
    /// That is a page of the mail itself, so the other panes stay as wide as they are, and nobody keeps its widths.
    plain: Cell<bool>,
    /// How wide the sidebar and what stands at the right of everything were before the panes were hung up in another way.
    was: Cell<(f64, f64)>,
    /// What stands at the right of everything, while it does.
    aside: RefCell<Option<Retained<NSViewController>>>,
    /// Counts how often that came and went, so that the end of an older way out takes nothing away.
    turn: Cell<u32>,
    now: Cell<Kind>,
    /// Whether a line stood between the panes when they were dressed last.
    lined: Cell<bool>,
    /// A trial starts the same each time, or its figures say nothing.
    trial: bool,
}

/// Room for a pane: its view, the least it needs and the most it may take.
fn item(kind: fn(&NSViewController) -> Retained<NSSplitViewItem>, view: &NSViewController, least: f64, most: Option<f64>) -> Retained<NSSplitViewItem> {
    let item = kind(view);
    item.setMinimumThickness(least);
    if let Some(most) = most {
        item.setMaximumThickness(most);
    }
    item.setTitlebarSeparatorStyle(NSTitlebarSeparatorStyle::Line);
    item
}

/// Lets a pane go on under what floats over it: under the toolbar without a line, and under the sidebar where macOS lays it over the window, which it does since 26.
fn spread(item: &NSSplitViewItem) {
    item.setTitlebarSeparatorStyle(NSTitlebarSeparatorStyle::None);
    // SAFETY: every object answers this.
    if unsafe { msg_send![item, respondsToSelector: sel!(setAutomaticallyAdjustsSafeAreaInsets:)] } {
        item.setAutomaticallyAdjustsSafeAreaInsets(true);
    }
}

fn content(view: &NSViewController) -> Retained<NSSplitViewItem> {
    NSSplitViewItem::splitViewItemWithViewController(view)
}

fn listing(view: &NSViewController) -> Retained<NSSplitViewItem> {
    NSSplitViewItem::contentListWithViewController(view)
}

/// Room for what stands at the right of everything. When the window changes its size the mail gives and takes, and this stays.
fn last(view: &NSViewController) -> Retained<NSSplitViewItem> {
    let item = item(content, view, ASIDE.0, Some(ASIDE.1));
    item.setHoldingPriority(255.0);
    item
}

impl Panes {
    pub fn new(
        mtm: MainThreadMarker, side: &NSViewController, list: (Retained<NSViewController>, Retained<Root>), mail: (Retained<NSViewController>, Retained<Root>), trial: bool,
    ) -> Self {
        let outer = split(mtm, true);
        let first = item(|view| NSSplitViewItem::sidebarWithViewController(view), side, grown(SIDE.0), Some(grown(SIDE.1)));
        first.setTitlebarSeparatorStyle(NSTitlebarSeparatorStyle::None);
        outer.addSplitViewItem(&first);
        let this = Self { outer, inner: OnceCell::new(), list, mail, over: RefCell::new(None), spreads: Cell::new(false), plain: Cell::new(false), was: Cell::new((0.0, 0.0)), aside: RefCell::new(None), turn: Cell::new(0), now: Cell::new(Kind::Right), lined: Cell::new(!settings::has_sheets()), trial };
        this.arrange(kind());
        this
    }

    pub fn whole(&self) -> &NSViewController {
        &self.outer
    }

    pub fn split(&self) -> Retained<NSSplitView> {
        self.outer.splitView()
    }

    /// Where the mail stands now, which is not yet what the person has just chosen.
    pub fn kind(&self) -> Kind {
        self.now.get()
    }

    /// Hangs the panes up in this way. What is in them stays as it is.
    fn arrange(&self, kind: Kind) {
        let outer = &self.outer;
        for old in outer.splitViewItems().to_vec().iter().skip(1) {
            outer.removeSplitViewItem(old);
        }
        if let Some(inner) = self.inner.get() {
            inner.splitViewItems().to_vec().iter().for_each(|old| inner.removeSplitViewItem(old));
        }
        let (list, mail) = (&self.list.0, &self.mail.0);
        if let Some(over) = &*self.over.borrow() {
            let item = item(content, over, grown(REST), None);
            if self.spreads.get() {
                spread(&item);
            }
            outer.addSplitViewItem(&item);
        }
        match kind {
            _ if self.is_covered() => {}
            Kind::Right => {
                outer.addSplitViewItem(&item(listing, list, grown(LIST.0), Some(grown(LIST.1))));
                outer.addSplitViewItem(&item(content, mail, grown(MAIL), None));
            }
            Kind::Bottom => {
                let inner = self.inner.get_or_init(|| split(outer.mtm(), false));
                inner.addSplitViewItem(&item(content, list, 150.0, None));
                inner.addSplitViewItem(&item(content, mail, 200.0, None));
                outer.addSplitViewItem(&item(content, inner, grown(REST), None));
            }
            Kind::Off => outer.addSplitViewItem(&item(content, list, grown(REST), None)),
        }
        if let Some(aside) = &*self.aside.borrow() {
            outer.addSplitViewItem(&last(aside));
        }
        self.now.set(kind);
    }

    pub fn is_covered(&self) -> bool {
        self.over.borrow().is_some()
    }

    /// Puts something in the place of the list and the mail, or brings those back. They stay as they are meanwhile. Without it all is as if there had never been anything.
    pub fn cover(&self, view: Option<Retained<NSViewController>>, of_mail: &[&NSView]) {
        self.cover_with(view, false, false, of_mail);
    }

    /// The same with a page of the mail itself. Nothing beside it gets another width by that.
    pub fn widen(&self, view: Retained<NSViewController>) {
        self.cover_with(Some(view), false, true, &[]);
    }

    /// The same with something that fills the whole window, so that the toolbar and the sidebar float over it.
    pub fn fill(&self, view: Retained<NSViewController>) {
        self.cover_with(Some(view), true, false, &[]);
    }

    fn cover_with(&self, view: Option<Retained<NSViewController>>, spreads: bool, plain: bool, of_mail: &[&NSView]) {
        self.note();
        let keeps = self.plain.replace(plain) || plain;
        self.split().setAutosaveName(None);
        self.spreads.set(spreads);
        *self.over.borrow_mut() = view;
        self.arrange(self.now.get());
        self.split().layoutSubtreeIfNeeded();
        if !self.is_covered() {
            self.hang(of_mail);
        }
        self.measure();
        if keeps {
            self.keep_side();
        }
        self.dress();
    }

    /// Notes how wide the panes at both sides are.
    fn note(&self) {
        let wide = |view: Option<Retained<NSView>>| view.map_or(0.0, |view| view.frame().size.width);
        let there = self.split().arrangedSubviews();
        self.was.set((wide(there.firstObject()), if self.aside.borrow().is_some() { wide(there.lastObject()) } else { 0.0 }));
    }

    /// Gives the sidebar the width that it had, if it is to be seen.
    fn keep_side(&self) {
        let (split, wide) = (self.split(), self.was.get().0);
        let is_there = self.outer.splitViewItems().firstObject().is_some_and(|side| !side.isCollapsed());
        if is_there && (grown(SIDE.0)..=grown(SIDE.1)).contains(&wide) && split.arrangedSubviews().firstObject().is_some_and(|side| (side.frame().size.width - wide).abs() > 0.5) {
            split.setPosition_ofDividerAtIndex(wide, 0);
        }
    }

    /// Where the sidebar ends in the window, as far as it is to be seen by now.
    pub fn side_edge(&self) -> f64 {
        self.split().arrangedSubviews().firstObject().filter(|side| !side.isHidden()).map_or(0.0, |side| { let area = side.frame(); area.origin.x + area.size.width }).max(0.0)
    }

    /// Puts something at the right of everything, or takes it away again, and lets it slide. Without it all is as if there had never been anything.
    pub fn beside(&self, view: Option<Retained<NSViewController>>) {
        let turn = self.turn.get() + 1;
        self.turn.set(turn);
        let old = self.aside.borrow().clone();
        let there = old.as_ref().and_then(|_| self.outer.splitViewItems().lastObject());
        let is_same = old.as_ref().zip(view.as_ref()).is_some_and(|(old, view)| std::ptr::eq(&**old, &**view));
        match (there, view) {
            (None, None) => {}
            // It was on its way out.
            (Some(item), Some(_)) if is_same => glide(SLIDE, move || item.animator().setCollapsed(false), || {}),
            // Something else stands there, and takes the same room at once.
            (Some(_), Some(view)) => self.set_aside(Some(view)),
            (None, Some(view)) => {
                // Else the others would lose the widths that the person gave them without it.
                self.split().setAutosaveName(None);
                let item = last(&view);
                item.setCanCollapse(true);
                item.setCollapsed(true);
                self.outer.addSplitViewItem(&item);
                *self.aside.borrow_mut() = Some(view);
                self.dress();
                self.split().layoutSubtreeIfNeeded();
                glide(SLIDE, move || item.animator().setCollapsed(false), move || crate::with_window(|w| if w.panes.turn.get() == turn { w.panes.remember() }));
            }
            (Some(item), None) => {
                item.setCanCollapse(true);
                glide(SLIDE, move || item.animator().setCollapsed(true), move || crate::with_window(|w| if w.panes.turn.get() == turn { w.panes.set_aside(None) }));
            }
        }
    }

    /// It stands there now, and from here on macOS keeps the widths that the person gives the panes. The ones from the last time would let them jump.
    fn remember(&self) {
        if self.trial || self.names()[0].is_empty() {
            return;
        }
        let name = format!("{} aside", self.names()[0]);
        NSUserDefaults::standardUserDefaults().removeObjectForKey(&NSString::from_str(&format!("NSSplitView Subview Frames {name}")));
        self.split().setAutosaveName(Some(&NSString::from_str(&name)));
    }

    /// Under which names the widths of the panes are kept.
    fn names(&self) -> [&'static str; 2] {
        match self.now.get() {
            _ if self.is_covered() && self.plain.get() => ["", ""],
            _ if self.is_covered() => [if self.spreads.get() { "brief" } else { "calendar" }, ""],
            Kind::Right => ["mail", ""],
            Kind::Bottom => ["mail wide", "mail under"],
            Kind::Off => ["mail wide", ""],
        }
    }

    /// The same at once.
    pub fn set_aside(&self, view: Option<Retained<NSViewController>>) {
        self.turn.set(self.turn.get() + 1);
        self.note();
        self.split().setAutosaveName(None);
        if self.aside.take().is_some() && let Some(old) = self.outer.splitViewItems().lastObject() {
            self.outer.removeSplitViewItem(&old);
        }
        if let Some(view) = &view {
            self.outer.addSplitViewItem(&last(view));
        }
        *self.aside.borrow_mut() = view;
        self.split().layoutSubtreeIfNeeded();
        self.measure();
        self.dress();
        crate::with_window(|w| w.header.place());
    }

    /// Lays what stands in the panes on sheets of their own, or edge to edge. In the look of paper that is the mail alone, and while nothing is open there is no sheet either.
    pub fn dress(&self) {
        let (paper, sheets) = (settings::is_paper(), settings::has_sheets());
        // What fills the window goes on behind the panel at the right, which floats on it in every look.
        let floats = self.is_covered() && self.spreads.get();
        let line = if sheets || floats { NSTitlebarSeparatorStyle::None } else { NSTitlebarSeparatorStyle::Line };
        let inner = self.inner.get().map(|inner| inner.splitViewItems().to_vec()).unwrap_or_default();
        self.outer.splitViewItems().to_vec().iter().skip(1).chain(&inner).for_each(|item| item.setTitlebarSeparatorStyle(line));
        if self.is_covered() && self.spreads.get() && let Some(item) = self.outer.splitViewItems().to_vec().get(1) {
            spread(item);
        }
        if self.lined.replace(!sheets) == sheets {
            // The line between the panes takes room, or none.
            [Some(self.split()), self.inner.get().map(|inner| inner.splitView())].into_iter().flatten().for_each(|split| {
                split.adjustSubviews();
                split.setNeedsDisplay(true);
            });
        }
        let mut open = false;
        crate::with_window(|w| open = w.reader.opened().is_some() || crate::stead::shows());
        let under = self.now.get() == Kind::Bottom;
        let (list, mail) = (self.list.0.view(), self.mail.0.view());
        if settings::is_sky() {
            // Between two sheets there is as much room as around them.
            let (over, aside) = (self.over.borrow().clone(), self.aside.borrow().clone());
            lay(&list, Some(Edges { right: if self.now.get() == Kind::Right { 0.0 } else { AROUND }, low: if under { 0.0 } else { AROUND }, ..Edges::ALL }), true);
            lay(&mail, Some(Edges { top: if under { AROUND } else { 0.0 }, ..Edges::ALL }), true);
            over.iter().filter(|_| !self.spreads.get()).for_each(|over| lay(&over.view(), Some(Edges::ALL), true));
            aside.iter().for_each(|aside| lay(&aside.view(), Some(Edges { left: 0.0, ..Edges::ALL }), true));
        } else {
            lay(&list, None, false);
            lay(&mail, paper.then_some(Edges { left: if under { AROUND } else { 0.0 }, ..Edges::ALL }), open);
            self.over.borrow().iter().filter(|_| !self.spreads.get()).for_each(|over| lay(&over.view(), None, false));
            self.aside.borrow().iter().for_each(|aside| lay(&aside.view(), floats.then_some(Edges { left: 0.0, ..Edges::ALL }), floats));
        }
        // The first row does not touch the round corners of its sheet.
        let ground = &self.list.1;
        if let Some(scroll) = ground.subviews().to_vec().into_iter().find_map(|view| view.downcast::<NSScrollView>().ok()) {
            let (area, top) = (ground.bounds(), if settings::is_sky() { FIRST } else { 0.0 });
            if scroll.frame().origin.y != top && area.size.height > top {
                scroll.setFrame(NSRect::new(NSPoint::new(0.0, top), NSSize::new(area.size.width, area.size.height - top)));
            }
        }
        crate::stead::follow();
    }

    /// Gives every pane its room: as the person left it, or as we think best. The window has its size by now.
    pub fn measure(&self) {
        let kept = |name: &str| !self.trial && NSUserDefaults::standardUserDefaults().objectForKey(&NSString::from_str(&format!("NSSplitView Subview Frames {name}"))).is_some();
        let wide = self.split().arrangedSubviews().firstObject().map_or(sidebar::WIDTH, |side| side.frame().size.width);
        let wide = if (grown(SIDE.0)..=grown(SIDE.1)).contains(&wide) { wide } else { sidebar::WIDTH };
        let names = self.names();
        if names[0].is_empty() {
            let split = self.split();
            split.setAutosaveName(None);
            split.window().inspect(|window| window.layoutIfNeeded());
            self.keep_side();
            if self.aside.borrow().is_some() {
                let wide = Some(self.was.get().1).filter(|wide| *wide > 0.0).unwrap_or(ASIDE.0 + 50.0);
                split.setPosition_ofDividerAtIndex(split.bounds().size.width - wide, split.arrangedSubviews().count() as isize - 2);
            }
            return;
        }
        let inner = self.inner.get().filter(|_| self.now.get() == Kind::Bottom && !self.is_covered()).map(|inner| inner.splitView());
        // With one pane more the others have other widths, and those are kept by themselves.
        let aside = self.aside.borrow().is_some();
        for (split, name, more) in [(Some(self.split()), names[0], aside), (inner, names[1], false)] {
            let Some(split) = split else { continue };
            let saved = if more { format!("{name} aside") } else { name.to_string() };
            // Else it would write the room of these panes down under the name of the ones before.
            split.setAutosaveName(None);
            if !kept(&saved) {
                split.window().inspect(|window| window.layoutIfNeeded());
                crate::measure::mark("laid out");
                if name == "mail under" {
                    split.setPosition_ofDividerAtIndex((split.bounds().size.height * 0.42).round(), 0);
                } else {
                    split.setPosition_ofDividerAtIndex(wide, 0);
                    if name == "mail" {
                        split.setPosition_ofDividerAtIndex(wide + (list::WIDTH * zoom()).max(LIST.0), 1);
                    }
                    if more {
                        let last = split.arrangedSubviews().count() as isize - 2;
                        split.setPosition_ofDividerAtIndex(split.bounds().size.width - ASIDE.0 - 50.0, last);
                    }
                }
            }
            if !self.trial {
                split.setAutosaveName(Some(&NSString::from_str(&saved)));
            }
        }
    }

    /// The words in the sidebar and in the list grow with the interface, so their panes do too. Else an address that fitted is cut.
    pub fn stretch(&self, by: f64) {
        let (split, items) = (self.split(), self.outer.splitViewItems().to_vec());
        let panes = split.arrangedSubviews().to_vec();
        if let Some(rest) = items.iter().rev().nth(usize::from(self.aside.borrow().is_some())) {
            rest.setMinimumThickness(grown(if self.now.get() == Kind::Right && !self.is_covered() { MAIL } else { REST }));
        }
        let mut end = 0.0;
        for (n, (least, usual)) in [SIDE, LIST].into_iter().enumerate().take(if self.now.get() == Kind::Right && !self.is_covered() { 2 } else { 1 }) {
            let (Some(item), Some(pane)) = (items.get(n), panes.get(n)) else { return };
            // The least may never be more than the most, not for a moment either.
            item.setMinimumThickness(0.0);
            item.setMaximumThickness(grown(usual));
            item.setMinimumThickness(grown(least));
            if !item.isCollapsed() {
                end += (pane.frame().size.width * by).round().clamp(grown(least).round(), grown(usual).round());
                split.setPosition_ofDividerAtIndex(end, n as isize);
                end += split.dividerThickness();
            }
        }
    }

    /// Hangs everything where the settings want it, if that is somewhere else than now. `of_mail` are the views that belong to the mail.
    /// Says whether anything moved.
    pub fn fit(&self, of_mail: &[&NSView]) -> bool {
        let kind = kind();
        if kind == self.now.get() {
            return false;
        }
        self.arrange(kind);
        self.split().layoutSubtreeIfNeeded();
        self.hang(of_mail);
        self.measure();
        self.dress();
        true
    }

    /// Puts the views that belong to the mail where the mail stands now.
    pub fn hang(&self, of_mail: &[&NSView]) {
        let to = if self.now.get() == Kind::Off { &self.list.1 } else { &self.mail.1 };
        for view in of_mail {
            to.addSubview(view);
            view.setFrame(to.bounds());
            view.setAutoresizingMask(Fit::ViewWidthSizable | Fit::ViewHeightSizable);
        }
    }
}

/// Shows what stands in a scroll view in the size that the person has chosen for the interface.
pub fn enlarge(scroll: &NSScrollView) {
    let to = zoom();
    if (scroll.magnification() - to).abs() < 0.001 {
        return;
    }
    scroll.setMinMagnification(0.8);
    scroll.setMaxMagnification(1.4);
    let clip = scroll.contentView();
    let was = clip.bounds().origin.y;
    let began = was - highest(&clip) < 1.0;
    // macOS makes what is inside wider by as much as the pane shows more, and while the size changes that is wrong for a moment and stays wrong. So
    // from the first other size on only we say how wide it is.
    if let Some(inside) = clip.documentView().filter(|inside| inside.autoresizingMask().contains(Fit::ViewWidthSizable)) {
        inside.setAutoresizingMask(inside.autoresizingMask() & !Fit::ViewWidthSizable);
        clip.setPostsFrameChangedNotifications(true);
        // SAFETY: the name is of AppKit, the object is the view that posts it, the note lives for the call, and all of it is on the main thread.
        let kept: Retained<AnyObject> = unsafe {
            let block = RcBlock::new(|note: NonNull<NSNotification>| {
                if let Some(clip) = note.as_ref().object().and_then(|clip| clip.downcast::<NSClipView>().ok()) {
                    fill(&clip);
                }
            });
            let queue: Option<&AnyObject> = None;
            msg_send![&NSNotificationCenter::defaultCenter(), addObserverForName: NSViewFrameDidChangeNotification, object: &*clip, queue: queue, usingBlock: &*block]
        };
        // It is one for each scroll view, and does nothing any more once that is gone.
        std::mem::forget(kept);
    }
    scroll.setMagnification(to);
    fill(&clip);
    // macOS keeps the middle where it was. People read from the top, so that stays.
    clip.scrollToPoint(NSPoint::new(0.0, if began { highest(&clip) } else { was }));
    scroll.reflectScrolledClipView(&clip);
}

/// Where a scroll view stands when it shows its beginning, which lies under the toolbar.
fn highest(clip: &NSClipView) -> f64 {
    let area = clip.bounds();
    clip.constrainBoundsRect(NSRect::new(NSPoint::new(area.origin.x, -1e6), area.size)).origin.y
}

/// What is inside is as wide as its pane shows. macOS alone leaves it as wide as it was.
fn fill(clip: &NSClipView) {
    let Some((inside, scroll)) = clip.documentView().zip(clip.enclosingScrollView()) else { return };
    let (wide, was) = (seen(&scroll).width, inside.frame());
    if (was.size.width - wide).abs() > 0.5 || was.origin.x != 0.0 {
        inside.setFrameOrigin(NSPoint::new(0.0, was.origin.y));
        inside.setFrameSize(NSSize::new(wide, was.size.height));
    }
}

/// What a scroll view shows at once, in the points of what stands in it. Its clip and its magnification say the same, but not while the size changes.
pub fn seen(scroll: &NSScrollView) -> NSSize {
    let (mut room, by) = (scroll.frame().size, zoom());
    // Beside a mouse the bar may stand next to what it moves, and not over it.
    if scroll.scrollerStyle() == NSScrollerStyle::Legacy {
        room.width -= scroll.verticalScroller().filter(|bar| !bar.isHidden()).map_or(0.0, |bar| bar.frame().size.width);
    }
    NSSize::new(room.width / by, room.height / by)
}
