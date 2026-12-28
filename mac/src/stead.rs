//! What stands in the place of the open mail while no mail is open: the subscriptions (`subs`), what can leave Needs You (`clear`) the page of a client (`client`), all files (`papers`) or the calls (`calls`). The last
//! four are pages of `forms` that scroll. They are laid out again whenever there is something new or the pane has another width. A page can have more parts: a list of its own, which lies over the list of
//! mail, what stays at the foot, and what stands at the right. All clients and all files take the room of the list as well, and give it back when a mail is opened.
use std::cell::{Cell, OnceCell, RefCell};

use dispatch2::{DispatchQueue, MainThreadBound};
use engine::place::Folder;
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSAutoresizingMaskOptions as Fit, NSEvent, NSResponder, NSScrollView, NSScrollerStyle, NSText, NSView, NSViewController, NSWindowOrderingMode};
use objc2_foundation::{NSPoint, NSRect, NSSize};

use crate::draw::{Pen, rect, themed};
use crate::forms::Page;
use crate::keys;
use crate::{Root, Window, brief, calls, clear, client, panes, papers, reader, subs, week, with_window};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum What {
    Clear,
    Client,
    Files,
    Calls,
}

type Scroll = (Retained<NSScrollView>, Retained<Page>);

/// Where there is less room than this, what stands at the right takes all of it.
const BOTH: f64 = 640.0;
/// So far one press of an arrow moves the page.
const STEP: f64 = 60.0;

#[derive(Default)]
pub struct State {
    scroll: OnceCell<Scroll>,
    wide: Cell<f64>,
    /// What stays under the page while it scrolls.
    foot: OnceCell<Scroll>,
    /// What stands at the right of the page, and scrolls by itself.
    right: OnceCell<Scroll>,
    /// It lies over the list of mail, and not in the place of a mail.
    lists: Cell<bool>,
}

thread_local! {
    static NOW: RefCell<Option<(What, Retained<Stead>)>> = const { RefCell::new(None) };
    /// The list that belongs to the page, over the list of mail.
    static LIST: RefCell<Option<(What, Retained<Stead>)>> = const { RefCell::new(None) };
    /// The page has the room of the list and of the mail.
    static WIDE: Cell<bool> = const { Cell::new(false) };
    /// The pane for that.
    static GROUND: OnceCell<(Retained<NSViewController>, Retained<Root>)> = const { OnceCell::new() };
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
                themed(|t| {
                    pen.fill(dirty, if self.ivars().lists.get() { &t.canvas } else { &t.white });
                    if let Some((right, _)) = self.ivars().right.get().filter(|(right, _)| !right.isHidden()) {
                        pen.fill(rect(right.frame().origin.x - 1.0, 0.0, 1.0, self.bounds().size.height), &t.line);
                    }
                });
            }
        }

        #[unsafe(method(acceptsFirstResponder))]
        fn takes_keys(&self) -> bool {
            WIDE.get() && !self.ivars().lists.get()
        }

        /// While the page has all the room, the list is not there to take the keys.
        #[unsafe(method(keyDown:))]
        fn key_down(&self, event: &NSEvent) {
            if !keys::down(event) {
                // SAFETY: hands a key we do not use to the class above.
                let () = unsafe { msg_send![super(self), keyDown: event] };
            }
        }

        #[unsafe(method(setFrameSize:))]
        fn set_size(&self, size: NSSize) {
            // SAFETY: the method of the class above takes the same size.
            let () = unsafe { msg_send![super(self), setFrameSize: size] };
            if self.ivars().scroll.get().is_some_and(|_| (size.width - self.ivars().wide.get()).abs() > 0.5) {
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
        page.on_escape(|| with_window(give_keys));
        scroll.setDocumentView(Some(&page));
        self.addSubview(&scroll);
        panes::enlarge(&scroll);
        (scroll, page)
    }

    /// Everything on it that scrolls, or could.
    fn scrolls(&self) -> impl Iterator<Item = &Scroll> {
        self.ivars().scroll.get().into_iter().chain(self.ivars().foot.get()).chain(self.ivars().right.get())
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

    /// Gives what stands at the right so much room, or none, and the page the rest. In a narrow pane it takes all of it.
    fn part(&self, wide: f64) {
        let (size, state) = (self.bounds().size, self.ivars());
        let fills = wide > 0.0 && size.width < BOTH * panes::zoom();
        let wide = if fills { size.width } else { (wide * panes::zoom()).round() };
        let area = rect(size.width - wide, 0.0, wide, size.height);
        if wide > 0.0 && state.right.get().is_none() {
            let scroll = self.scroll(area, Fit::ViewMinXMargin | Fit::ViewHeightSizable);
            scroll.0.setHasVerticalScroller(true);
            scroll.0.setScrollerStyle(NSScrollerStyle::Overlay);
            state.right.set(scroll).ok();
        }
        if let Some((right, _)) = state.right.get() {
            right.setHidden(wide == 0.0);
            right.setFrame(area);
        }
        if let Some((scroll, _)) = state.scroll.get() {
            scroll.setHidden(fills);
            // A line lies between the two.
            scroll.setFrame(rect(0.0, 0.0, if fills || wide == 0.0 { size.width } else { size.width - wide - 1.0 }, size.height));
        }
        self.setNeedsDisplay(true);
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

/// All clients and all files have the room of the list as well. Under the calendar and the brief there is none for them.
fn is_large(what: What) -> bool {
    what == What::Files || what == What::Client && client::chosen().is_none()
}

/// The page has the room of the list and of the mail now.
pub fn is_wide() -> bool {
    WIDE.get()
}

/// Gives the keys to whoever has them while no mail is open. Somebody who types goes on with that.
fn give_keys(w: &Window) {
    let first = w.window.firstResponder();
    if first.is_some_and(|first| first.downcast_ref::<NSText>().is_some_and(|text| text.window().is_some())) {
        return;
    }
    let page = NOW.with_borrow(|now| now.as_ref().filter(|_| WIDE.get()).map(|now| now.1.clone()));
    let to: &NSResponder = match &page { Some(page) => page, None => &w.list };
    w.window.makeFirstResponder(Some(to));
}

/// Hangs the panes up so that the page has all the room, or brings the list and the mail back.
fn hang(w: &Window, wide: bool) {
    if WIDE.replace(wide) == wide {
        return;
    }
    if wide {
        let keeper = GROUND.with(|ground| ground.get_or_init(|| crate::pane(w.window.mtm(), 900.0, w.window.frame().size.height)).0.clone());
        w.panes.widen(keeper);
    } else {
        let page = subs::view();
        let mut of_mail: Vec<&NSView> = vec![&w.reader.scroll];
        of_mail.extend(page.as_deref());
        w.panes.cover(None, &of_mail);
    }
    w.header.place();
}

/// Something else needs the room of the list and the mail, or one of them. A page that has it goes away, and `renew` brings it back.
pub fn narrow(w: &Window) {
    if !WIDE.get() {
        return;
    }
    if let Some((_, old)) = NOW.take() {
        Stead::leave(old);
    }
    hang(w, false);
    give_keys(w);
}

/// No key may do something to a mail that nobody sees. Says whether this one ends here.
pub fn takes(what: keys::What) -> bool {
    use keys::What as Key;
    if reader::front().is_some() {
        let mut goes_back = false;
        // The way back from a mail leads to the page that it was opened from.
        with_window(|w| if what == Key::Back && matches!(w.place().folder, Folder::Clients | Folder::Files) && w.window.isKeyWindow() && w.reader.opened().is_some() {
            w.reader.close(None);
            goes_back = true;
        });
        if goes_back {
            renew();
        }
        return goes_back;
    }
    if what == Key::Back && papers::has_look() && (is(What::Files) || is(What::Client)) {
        papers::close_look();
        return true;
    }
    if !WIDE.get() {
        return false;
    }
    if let (Some(page), Key::Step(by) | Key::Leaf(by) | Key::Page(by)) = (page(), what) {
        if matches!(what, Key::Step(_)) {
            let y = page.visibleRect().origin.y + by as f64 * STEP;
            page.scrollPoint(NSPoint::new(0.0, y.max(0.0)));
        } else {
            keys::turn(&page, by);
        }
    }
    matches!(what, Key::Deed(_) | Key::Important(_) | Key::Open | Key::Back | Key::Step(_) | Key::Leaf(_) | Key::Page(_) | Key::Hit(_) | Key::Toggle | Key::Select(_) | Key::None)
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
        let what = wanted(w).filter(|what| !is_large(*what) || !week::is_shown() && !brief::is_shown());
        let lists = match folder {
            Folder::Calls => Some(What::Calls),
            Folder::Clients if client::is_beside() => Some(What::Client),
            _ => None,
        };
        now = Some((what, w.reader.scroll.clone(), w.list.enclosingScrollView().and_then(|list| Some((lists?, list)))));
    });
    let Some((what, under, list)) = now else { return };
    let wide = what.is_some_and(is_large);
    settle_list(list);
    if NOW.with_borrow(|now| now.as_ref().map(|now| now.0)) == what && WIDE.get() == wide {
        if what == Some(What::Client) && OF.with_borrow(|of| *of != client::chosen()) {
            papers::leave();
            arrive();
            lay_list();
        }
        return;
    }
    if let Some((_, old)) = NOW.take() {
        Stead::leave(old);
    }
    with_window(|w| hang(w, wide));
    let mtm = under.mtm();
    if let Some(what) = what {
        let stead = if wide {
            GROUND.with(|ground| ground.get().map(|(_, ground)| {
                ground.layoutSubtreeIfNeeded();
                let stead = Stead::new(mtm, ground.bounds(), false);
                ground.addSubview(&stead);
                stead
            }))
        } else {
            // SAFETY: the pane has been in its window since it was made.
            unsafe { under.superview() }.map(|root| {
                let stead = Stead::new(mtm, under.frame(), false);
                root.addSubview_positioned_relativeTo(&stead, NSWindowOrderingMode::Above, Some(&under));
                stead
            })
        };
        let is_other = matches!(what, What::Client | What::Files);
        if is_other && OF.with_borrow(|of| *of != client::chosen()) || !is_other {
            papers::leave();
        }
        if let Some(stead) = stead {
            NOW.set(Some((what, stead)));
            if is_other { page().inspect(|page| page.arrive(lay)); } else { lay() }
        }
    }
    with_window(|w| {
        if wide {
            give_keys(w);
        }
        w.panes.dress();
        w.veil();
    });
}

/// Brings the list of the page over the list of mail, or takes it away.
fn settle_list(over: Option<(What, Retained<NSScrollView>)>) {
    if LIST.with_borrow(|list| list.as_ref().map(|list| list.0)) == over.as_ref().map(|over| over.0) {
        return follow();
    }
    if let Some((_, old)) = LIST.take() {
        Stead::leave(old);
    }
    // SAFETY: the pane has been in its window since it was made.
    if let Some((what, under)) = over && let Some(root) = unsafe { under.superview() } {
        let stead = Stead::new(under.mtm(), under.frame(), true);
        root.addSubview_positioned_relativeTo(&stead, NSWindowOrderingMode::Above, Some(&under));
        LIST.set(Some((what, stead)));
        lay_list();
    }
}

/// The list of mail stands somewhere else in its pane, and what lies over it goes along.
pub fn follow() {
    let Some((_, list)) = LIST.with_borrow(Clone::clone) else { return };
    let mut frame = list.frame();
    with_window(|w| if let Some(under) = w.list.enclosingScrollView() { frame = under.frame() });
    if list.frame() != frame {
        list.setFrame(frame);
    }
}

fn lay_list() {
    let Some((what, list)) = LIST.with_borrow(Clone::clone) else { return };
    let Some((scroll, page)) = list.ivars().scroll.get() else { return };
    let (wide, at) = (panes::seen(scroll).width, page.visibleRect().origin.y);
    list.ivars().wide.set(list.bounds().size.width);
    page.clear();
    page.setFrameSize(NSSize::new(wide, 10.0));
    if what == What::Calls { calls::list(page) } else { client::list(page) }
    page.scrollPoint(NSPoint::new(0.0, at));
    page.setNeedsDisplay(true);
}

/// Whether the list of calls lies over the list of mail, and what this gives with its page.
pub fn with_list(act: impl FnOnce(&Page)) -> bool {
    let list = LIST.with_borrow(Clone::clone).filter(|list| list.0 == What::Calls);
    list.as_ref().and_then(|(_, list)| list.ivars().scroll.get()).inspect(|(_, page)| act(page)).is_some()
}

/// Puts everything on the page once more, and leaves it scrolled as it is.
fn lay() {
    let Some((what, stead)) = NOW.with_borrow(Clone::clone) else { return };
    let Some((scroll, page)) = stead.ivars().scroll.get() else { return };
    if what == What::Calls {
        stead.stand(if calls::has_player() { calls::FOOT } else { 0.0 });
    }
    let looks = matches!(what, What::Client | What::Files) && papers::has_look();
    if looks || stead.ivars().right.get().is_some() {
        stead.part(if looks { papers::page::LOOK } else { 0.0 });
    }
    let (wide, at) = (panes::seen(scroll).width, page.visibleRect().origin.y);
    stead.ivars().wide.set(stead.bounds().size.width);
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
            OF.set(client::chosen());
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
    if let Some((scroll, page)) = stead.ivars().right.get().filter(|_| looks) {
        page.clear();
        page.setFrameSize(NSSize::new(panes::seen(scroll).width, 10.0));
        papers::fill_look(page);
        page.setNeedsDisplay(true);
    }
    page.scrollPoint(NSPoint::new(0.0, at));
    page.setNeedsDisplay(true);
}

/// Another page stands here, or another side of it: it begins at its top, and its parts come up one after the other.
pub fn arrive() {
    DispatchQueue::main().exec_async(|| _ = page().inspect(|page| {
        page.arrive(lay);
        page.scrollPoint(NSPoint::new(0.0, 0.0));
    }));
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
    // With all the room it is in no pane of the mail.
    subs::view().or_else(|| NOW.with_borrow(|now| now.as_ref().filter(|_| !WIDE.get()).map(|(_, stead)| Retained::into_super(stead.clone()))))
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
    if let Some((_, list)) = LIST.with_borrow(Clone::clone) {
        list.scrolls().for_each(|(scroll, _)| panes::enlarge(scroll));
        lay_list();
    }
}

/// Trial only: a click on these words.
pub fn choose(words: &str) {
    let steads = NOW.with_borrow(|now| now.as_ref().map(|now| now.1.clone())).into_iter().chain(LIST.with_borrow(|list| list.as_ref().map(|list| list.1.clone())));
    let pages: Vec<Retained<Page>> = steads.flat_map(|stead| stead.scrolls().map(|(_, page)| page.clone()).collect::<Vec<_>>()).collect();
    pages.iter().find(|page| page.words().lines().any(|line| line.starts_with(&words.to_lowercase()))).inspect(|page| page.choose(words));
}
