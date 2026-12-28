//! What stands in the place of the open mail while no mail is open: the subscriptions (`subs`), what can leave Needs You (`clear`) the page of a client (`client`), all files (`papers`) or the calls (`calls`). The last
//! four are pages of `forms` that scroll. They are laid out again whenever there is something new or the pane has another width. The calls have two parts more: a list of their own, which lies
//! over the list of mail, and what plays the sound at the foot of the page.
use std::cell::{Cell, OnceCell, RefCell};

use dispatch2::{DispatchQueue, MainThreadBound};
use engine::place::Folder;
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSAutoresizingMaskOptions as Fit, NSScrollView, NSScrollerStyle, NSView, NSWindowOrderingMode};
use objc2_foundation::{NSPoint, NSRect, NSSize};

use crate::draw::{Pen, rect, themed};
use crate::forms::Page;
use crate::{Window, calls, clear, client, panes, papers, subs, with_window};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What {
    Clear,
    Client,
    Files,
    Calls,
}

type Scroll = (Retained<NSScrollView>, Retained<Page>);

#[derive(Default)]
pub struct State {
    scroll: OnceCell<Scroll>,
    wide: Cell<f64>,
    /// What stays under the page while it scrolls.
    foot: OnceCell<Scroll>,
    /// It lies over the list of mail, and not in the place of a mail.
    lists: Cell<bool>,
}

thread_local! {
    static NOW: RefCell<Option<(What, Retained<Stead>)>> = const { RefCell::new(None) };
    /// The list of calls, over the list of mail.
    static LIST: RefCell<Option<Retained<Stead>>> = const { RefCell::new(None) };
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
                themed(|t| pen.fill(dirty, if self.ivars().lists.get() { &t.canvas } else { &t.white }));
            }
        }

        #[unsafe(method(setFrameSize:))]
        fn set_size(&self, size: NSSize) {
            // SAFETY: the method of the class above takes the same size.
            let () = unsafe { msg_send![super(self), setFrameSize: size] };
            if self.ivars().scroll.get().is_some_and(|(scroll, _)| (panes::seen(scroll).width - self.ivars().wide.get()).abs() > 0.5) {
                if self.ivars().lists.get() { lay_list() } else { lay() }
            }
        }
    }
);

impl Stead {
    fn new(mtm: MainThreadMarker, frame: NSRect, lists: bool) -> Retained<Self> {
        let state = State::default();
        state.lists.set(lists);
        // SAFETY: the usual way to make a view.
        let this: Retained<Self> = unsafe { msg_send![super(Self::alloc(mtm).set_ivars(state)), initWithFrame: frame] };
        this.setAutoresizingMask(Fit::ViewWidthSizable | Fit::ViewHeightSizable);
        let scroll = this.scroll(this.bounds(), Fit::ViewWidthSizable | Fit::ViewHeightSizable);
        scroll.0.setHasVerticalScroller(true);
        scroll.0.setScrollerStyle(NSScrollerStyle::Overlay);
        this.ivars().scroll.set(scroll).ok();
        this
    }

    fn scroll(&self, area: NSRect, fits: Fit) -> Scroll {
        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(self.mtm()), area);
        scroll.setAutoresizingMask(fits);
        scroll.setAutomaticallyAdjustsContentInsets(false);
        scroll.setDrawsBackground(false);
        let page = Page::new(self.mtm(), area.size.width);
        // The keyboard stays with the list, where the keys do something.
        page.bare();
        page.on_escape(|| with_window(|w| _ = w.window.makeFirstResponder(Some(&w.list))));
        scroll.setDocumentView(Some(&page));
        self.addSubview(&scroll);
        panes::enlarge(&scroll);
        (scroll, page)
    }

    /// Everything on it that scrolls, or could.
    fn scrolls(&self) -> impl Iterator<Item = &Scroll> {
        self.ivars().scroll.get().into_iter().chain(self.ivars().foot.get())
    }

    /// Gives what stays at the foot so much room, or none, and the page the rest.
    fn stand(&self, high: f64) {
        let (size, state) = (self.bounds().size, self.ivars());
        let high = (high * panes::zoom()).min(size.height / 2.0);
        let area = rect(0.0, size.height - high, size.width, high);
        if high > 0.0 && state.foot.get().is_none() {
            state.foot.set(self.scroll(area, Fit::ViewWidthSizable | Fit::ViewMinYMargin)).ok();
        }
        state.foot.get().inspect(|(foot, _)| {
            foot.setHidden(high == 0.0);
            foot.setFrame(area);
        });
        state.scroll.get().inspect(|(scroll, _)| scroll.setFrame(rect(0.0, 0.0, size.width, size.height - high)));
    }

    /// It goes away. A button on it may be at work right now.
    fn leave(old: Retained<Self>) {
        old.scrolls().for_each(|(_, page)| page.halt());
        old.removeFromSuperview();
        let mtm = old.mtm();
        let old = MainThreadBound::new(old, mtm);
        DispatchQueue::main().exec_async(move || drop(old));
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
        now = Some((wanted(w), w.reader.scroll.clone(), w.list.enclosingScrollView().filter(|_| folder == Folder::Calls)));
    });
    let Some((what, under, list)) = now else { return };
    settle_list(list);
    if NOW.with_borrow(|now| now.as_ref().map(|now| now.0)) == what {
        let mut typed = None;
        with_window(|w| typed = Some(w.header.typed()));
        if what == Some(What::Client) && OF.with_borrow(|of| *of != client::chosen()) || what == Some(What::Files) && OF.with_borrow(|of| *of != typed) {
            lay();
            NOW.with_borrow(Clone::clone).and_then(|(_, stead)| stead.ivars().scroll.get().map(|(_, page)| page.clone())).inspect(|page| _ = page.scrollPoint(NSPoint::new(0.0, 0.0)));
        }
        return;
    }
    if let Some((_, old)) = NOW.take() {
        Stead::leave(old);
    }
    // SAFETY: the pane has been in its window since it was made.
    if let Some(what) = what && let Some(root) = unsafe { under.superview() } {
        let stead = Stead::new(under.mtm(), under.frame(), false);
        root.addSubview_positioned_relativeTo(&stead, NSWindowOrderingMode::Above, Some(&under));
        NOW.set(Some((what, stead)));
        lay();
    }
    with_window(|w| {
        w.panes.dress();
        w.veil();
    });
}

/// Brings the list of calls over the list of mail, or takes it away.
fn settle_list(over: Option<Retained<NSScrollView>>) {
    let Some(under) = over else { return LIST.take().into_iter().for_each(Stead::leave) };
    if LIST.with_borrow(Option::is_some) {
        return follow();
    }
    // SAFETY: the pane has been in its window since it was made.
    if let Some(root) = unsafe { under.superview() } {
        let stead = Stead::new(under.mtm(), under.frame(), true);
        root.addSubview_positioned_relativeTo(&stead, NSWindowOrderingMode::Above, Some(&under));
        LIST.set(Some(stead));
        lay_list();
    }
}

/// The list of mail stands somewhere else in its pane, and what lies over it goes along.
pub fn follow() {
    let Some(list) = LIST.with_borrow(Clone::clone) else { return };
    let mut frame = list.frame();
    with_window(|w| if let Some(under) = w.list.enclosingScrollView() { frame = under.frame() });
    if list.frame() != frame {
        list.setFrame(frame);
    }
}

fn lay_list() {
    let Some(list) = LIST.with_borrow(Clone::clone) else { return };
    let Some((scroll, page)) = list.ivars().scroll.get() else { return };
    let (wide, at) = (panes::seen(scroll).width, page.visibleRect().origin.y);
    list.ivars().wide.set(wide);
    page.clear();
    page.setFrameSize(NSSize::new(wide, 10.0));
    calls::list(page);
    page.scrollPoint(NSPoint::new(0.0, at));
    page.setNeedsDisplay(true);
}

/// Whether the list of calls lies over the list of mail, and what this gives with its page.
pub fn with_list(act: impl FnOnce(&Page)) -> bool {
    let list = LIST.with_borrow(Clone::clone);
    list.as_ref().and_then(|list| list.ivars().scroll.get()).inspect(|(_, page)| act(page)).is_some()
}

/// Puts everything on the page once more, and leaves it scrolled as it is.
fn lay() {
    let Some((what, stead)) = NOW.with_borrow(Clone::clone) else { return };
    let Some((scroll, page)) = stead.ivars().scroll.get() else { return };
    if what == What::Calls {
        stead.stand(if calls::has_player() { calls::FOOT } else { 0.0 });
    }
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
            calls::fill(page);
            if let Some((scroll, page)) = stead.ivars().foot.get().filter(|(scroll, _)| !scroll.isHidden()) {
                page.clear();
                page.setFrameSize(NSSize::new(panes::seen(scroll).width, calls::FOOT));
                calls::player(page);
                page.setNeedsDisplay(true);
            }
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
        lay_list();
    });
}

/// The same after a press on the page, and what stands somewhere else now goes there.
pub fn glide() {
    // The button that asks for it is still at work.
    DispatchQueue::main().exec_async(|| _ = page().inspect(|page| page.glide(lay)));
}

/// The page, if there is one.
fn page() -> Option<Retained<Page>> {
    NOW.with_borrow(|now| now.as_ref().and_then(|(_, stead)| stead.ivars().scroll.get().map(|(_, page)| page.clone())))
}

/// Gives the page here to `act`, for what opens from something on it.
pub fn with_page(act: impl FnOnce(Retained<Page>)) {
    if let Some(page) = page() {
        act(page);
    }
}

/// What stands at the foot shows another moment, and nothing else is different.
pub fn redraw_foot() {
    NOW.with_borrow(|now| if let Some((_, page)) = now.as_ref().and_then(|(_, stead)| stead.ivars().foot.get()) { page.setNeedsDisplay(true) });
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
        stead.scrolls().for_each(|(scroll, _)| panes::enlarge(scroll));
        lay();
    }
    if let Some(list) = LIST.with_borrow(Clone::clone) {
        list.scrolls().for_each(|(scroll, _)| panes::enlarge(scroll));
        lay_list();
    }
}

/// Trial only: a click on these words.
pub fn choose(words: &str) {
    let steads = NOW.with_borrow(|now| now.as_ref().map(|now| now.1.clone())).into_iter().chain(LIST.with_borrow(Clone::clone));
    let pages: Vec<Retained<Page>> = steads.flat_map(|stead| stead.scrolls().map(|(_, page)| page.clone()).collect::<Vec<_>>()).collect();
    pages.iter().find(|page| page.words().lines().any(|line| line.starts_with(&words.to_lowercase()))).inspect(|page| page.choose(words));
}
