//! What stands in the place of the open mail while no mail is open: the subscriptions (`subs`), what can leave Needs You (`clear`) the page of a client (`client`), all files (`papers`) or the calls (`calls`). The last
//! four are pages of `forms` that scroll. They are laid out again whenever there is something new or the pane has another width.
use std::cell::{Cell, OnceCell, RefCell};

use dispatch2::{DispatchQueue, MainThreadBound};
use engine::place::Folder;
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSAutoresizingMaskOptions as Fit, NSScrollView, NSScrollerStyle, NSView, NSWindowOrderingMode};
use objc2_foundation::{NSPoint, NSRect, NSSize};

use crate::draw::{Pen, themed};
use crate::forms::Page;
use crate::{Window, calls, clear, client, panes, papers, subs, with_window};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What {
    Clear,
    Client,
    Files,
    Calls,
}

#[derive(Default)]
pub struct State {
    scroll: OnceCell<(Retained<NSScrollView>, Retained<Page>)>,
    wide: Cell<f64>,
}

thread_local! {
    static NOW: RefCell<Option<(What, Retained<Stead>)>> = const { RefCell::new(None) };
    /// The person has asked for the page of Needs You. Where a page would lie over the list, it comes only then.
    static ASKED: Cell<bool> = const { Cell::new(false) };
    /// Which client was on the page when it was laid out.
    static OF: RefCell<Option<String>> = const { RefCell::new(None) };
}

define_class!(
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "EmailStead"]
    #[ivars = State]
    pub struct Stead;

    impl Stead {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, dirty: NSRect) {
            if let Some(pen) = Pen::current() {
                themed(|t| pen.fill(dirty, &t.white));
            }
        }

        #[unsafe(method(setFrameSize:))]
        fn set_size(&self, size: NSSize) {
            // SAFETY: the method of the class above takes the same size.
            let () = unsafe { msg_send![super(self), setFrameSize: size] };
            if self.ivars().scroll.get().is_some_and(|(scroll, _)| (panes::seen(scroll).width - self.ivars().wide.get()).abs() > 0.5) {
                lay();
            }
        }
    }
);

impl Stead {
    fn new(mtm: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        // SAFETY: the usual way to make a view.
        let this: Retained<Self> = unsafe { msg_send![super(Self::alloc(mtm).set_ivars(State::default())), initWithFrame: frame] };
        this.setAutoresizingMask(Fit::ViewWidthSizable | Fit::ViewHeightSizable);
        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), this.bounds());
        scroll.setAutoresizingMask(Fit::ViewWidthSizable | Fit::ViewHeightSizable);
        scroll.setAutomaticallyAdjustsContentInsets(false);
        scroll.setHasVerticalScroller(true);
        scroll.setScrollerStyle(NSScrollerStyle::Overlay);
        scroll.setDrawsBackground(false);
        let page = Page::new(mtm, frame.size.width);
        // The keyboard stays with the list, where the keys do something.
        page.bare();
        page.on_escape(|| with_window(|w| _ = w.window.makeFirstResponder(Some(&w.list))));
        scroll.setDocumentView(Some(&page));
        this.addSubview(&scroll);
        panes::enlarge(&scroll);
        this.ivars().scroll.set((scroll, page)).ok();
        this
    }
}

/// What belongs in the place of the mail now.
fn wanted(w: &Window) -> Option<What> {
    let over = panes::kind() == panes::Kind::Off;
    match w.place().folder {
        _ if !w.reader.is_free() => None,
        Folder::Needs => (w.header.typed().trim().is_empty() && (!over || ASKED.get()) && clear::has_words()).then_some(What::Clear),
        Folder::Clients => client::is_wanted().then_some(What::Client),
        Folder::Files => papers::is_wanted().then_some(What::Files),
        Folder::Calls => calls::is_wanted().then_some(What::Calls),
        _ => None,
    }
}

/// Opens Needs You with its page.
pub fn clear_out() {
    ASKED.set(true);
    clear::renew();
    with_window(|w| {
        if w.place().folder != Folder::Needs || !w.header.typed().trim().is_empty() {
            w.places.choose(crate::mails::Place { account: None, folder: Folder::Needs });
        }
        w.reader.close(None);
    });
    settle();
}

/// Brings what belongs here, or takes it away, after the place, the open mail or what is picked became another one.
pub fn settle() {
    subs::settle();
    // The panel says something about the open mail, and that is looked up once the window has it.
    DispatchQueue::main().exec_async(crate::claude::turned);
    let mut now = None;
    with_window(|w| {
        let folder = w.place().folder;
        ASKED.set(ASKED.get() && folder == Folder::Needs);
        match folder {
            Folder::Needs => clear::want(),
            Folder::Clients => client::want(),
            Folder::Files => papers::want(),
            Folder::Calls => calls::want(),
            _ => {}
        }
        now = Some((wanted(w), w.reader.scroll.clone()));
    });
    let Some((what, under)) = now else { return };
    if NOW.with_borrow(|now| now.as_ref().map(|now| now.0)) == what {
        let mut typed = None;
        with_window(|w| typed = Some(w.header.typed()));
        if what == Some(What::Client) && OF.with_borrow(|of| *of != client::chosen()) || matches!(what, Some(What::Files | What::Calls)) && OF.with_borrow(|of| *of != typed) {
            lay();
            NOW.with_borrow(Clone::clone).and_then(|(_, stead)| stead.ivars().scroll.get().map(|(_, page)| page.clone())).inspect(|page| _ = page.scrollPoint(NSPoint::new(0.0, 0.0)));
        }
        return;
    }
    if let Some((_, old)) = NOW.take() {
        old.ivars().scroll.get().inspect(|(_, page)| page.halt());
        old.removeFromSuperview();
        // A button on it may be at work right now.
        let old = MainThreadBound::new(old, under.mtm());
        DispatchQueue::main().exec_async(move || drop(old));
    }
    // SAFETY: the pane has been in its window since it was made.
    if let Some(what) = what && let Some(root) = unsafe { under.superview() } {
        let stead = Stead::new(under.mtm(), under.frame());
        root.addSubview_positioned_relativeTo(&stead, NSWindowOrderingMode::Above, Some(&under));
        NOW.set(Some((what, stead)));
        lay();
    }
    with_window(|w| {
        w.panes.dress();
        w.veil();
    });
}

/// Puts everything on the page once more, and leaves it scrolled as it is.
fn lay() {
    let Some((what, stead)) = NOW.with_borrow(Clone::clone) else { return };
    let Some((scroll, page)) = stead.ivars().scroll.get() else { return };
    let (wide, at) = (panes::seen(scroll).width, page.visibleRect().origin.y);
    stead.ivars().wide.set(wide);
    if what == What::Calls {
        calls::before();
    }
    page.clear();
    page.setFrameSize(NSSize::new(wide, 10.0));
    match what {
        What::Clear => clear::fill(page),
        What::Client => {
            OF.set(client::chosen());
            client::fill(page);
        }
        What::Files => {
            with_window(|w| OF.set(Some(w.header.typed())));
            papers::fill(page);
        }
        What::Calls => {
            with_window(|w| OF.set(Some(w.header.typed())));
            calls::fill(page);
        }
    }
    page.scrollPoint(NSPoint::new(0.0, at));
    page.setNeedsDisplay(true);
}

/// There is something new to show. A button of the page may be at work, so this comes after it.
pub fn renew() {
    DispatchQueue::main().exec_async(|| {
        settle();
        lay();
    });
}

/// The same after a press on the page, and what stands somewhere else now goes there.
pub fn glide() {
    // The button that asks for it is still at work.
    DispatchQueue::main().exec_async(|| {
        let page = NOW.with_borrow(|now| now.as_ref().and_then(|(_, stead)| stead.ivars().scroll.get().map(|(_, page)| page.clone())));
        page.inspect(|page| page.glide(lay));
    });
}

/// The page, if there is one.
fn page() -> Option<Retained<Page>> {
    NOW.with_borrow(|now| now.as_ref().and_then(|(_, stead)| stead.ivars().scroll.get().map(|(_, page)| page.clone())))
}

/// Something on the page shows another moment, and nothing else is different.
pub fn redraw() {
    page().inspect(|page| page.setNeedsDisplay(true));
}

/// Scrolls the page to so far from its top.
pub fn scroll(y: f64) {
    page().inspect(|page| _ = page.scrollPoint(NSPoint::new(0.0, y)));
}

/// The page here, if it is this one.
pub fn is(what: What) -> bool {
    NOW.with_borrow(|now| now.as_ref().is_some_and(|now| now.0 == what))
}

/// What stands beside the list or over it.
pub fn view() -> Option<Retained<NSView>> {
    subs::view().or_else(|| NOW.with_borrow(|now| now.as_ref().map(|(_, stead)| Retained::into_super(stead.clone()))))
}

/// Whether something lies where a mail does.
pub fn shows() -> bool {
    subs::shows() || NOW.with_borrow(Option::is_some)
}

/// The person wants the interface larger or smaller.
pub fn enlarge() {
    subs::enlarge();
    if let Some((_, stead)) = NOW.with_borrow(Clone::clone) {
        stead.ivars().scroll.get().inspect(|(scroll, _)| panes::enlarge(scroll));
        lay();
    }
}

/// Trial only: a click on these words.
pub fn choose(words: &str) {
    let page = NOW.with_borrow(|now| now.as_ref().and_then(|(_, stead)| stead.ivars().scroll.get().map(|(_, page)| page.clone())));
    page.inspect(|page| page.choose(words));
}
