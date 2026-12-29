//! The card on which the person plans something. A line says it all, such as "Final sizes with Laura, Tue 2pm", and under it stands what the card has understood, when
//! everybody is free, and what else there is to say. Nothing leaves it before they press the button.
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};

use agenda::series::Deed;
use agenda::said::{self, Meant, Time, lasts};
use agenda::work::Ask;
use agenda::{Busy, Calendar, Repeat, Wish, grid, suits};
use dispatch2::DispatchQueue;
use engine::compose::{Origin, person};
use engine::people::{People, addresses, gathered, goes_on};
use engine::when;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{
    NSAccessibility, NSBackingStoreType, NSBorderType, NSControlStateValueOff, NSControlStateValueOn, NSControlTextEditingDelegate, NSFocusRingType, NSFont, NSFontWeightSemibold, NSPopover,
    NSPopoverBehavior, NSScreen, NSScrollView, NSScrollerStyle, NSSwitch, NSTextDelegate, NSTextField, NSTextFieldDelegate, NSTextView, NSTextViewDelegate, NSTokenField, NSTokenFieldDelegate,
    NSTokenStyle, NSView, NSViewController, NSWindow, NSWindowButton, NSWindowCollectionBehavior, NSWindowDelegate, NSWindowStyleMask, NSWindowTitleVisibility,
};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSArray, NSInteger, NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect, NSRectEdge, NSSize, NSString, NSUInteger};

use crate::button::{Button, Style};
use crate::draw::{rect, rgb, rgba, themed};
use crate::forms::{Form, Page, STEP};
use crate::month::{self, Month};
use crate::{Root, planner, settings, toast, week, with_mails, with_window};

const WIDE: f64 = 440.0;
const EDGE: f64 = 20.0;
const FULL: f64 = WIDE - 2.0 * EDGE;
/// The name of the card at its top, and the line to type in.
const HEAD: f64 = 42.0;
const LINE: f64 = 42.0;
/// A guest with when they are busy. The names have so much room, and more guests than fit scroll.
const ROW: f64 = 27.0;
const NAME: f64 = 100.0;
const CROSS: f64 = 24.0;
const ROWS: f64 = 9.0 * ROW;
/// From here on the fields under "More Options" stand under each other.
const COLUMN: f64 = 78.0;
/// Between the card and the hours that it belongs to.
const GAP: f64 = 14.0;
/// When the guests are busy is asked for so many days at once.
const DAYS: i32 = 8;
const LENGTHS: [u32; 9] = [15, 30, 45, 60, 90, 120, 180, 240, 480];

define_class!(
    // SAFETY: NSObject has no conditions for subclasses.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "EmailPlanHand"]
    #[ivars = RefCell<Weak<Plan>>]
    struct Hand;

    // SAFETY: the protocol has no extra conditions.
    unsafe impl NSObjectProtocol for Hand {}

    // SAFETY: the method has the signature that AppKit calls.
    unsafe impl NSControlTextEditingDelegate for Hand {
        #[unsafe(method(controlTextDidChange:))]
        fn typed(&self, note: &NSNotification) {
            self.with(|plan| if plan.is_line(note) { plan.typed() });
        }

        #[unsafe(method(controlTextDidEndEditing:))]
        fn ended(&self, note: &NSNotification) {
            self.with(|plan| if plan.is_line(note) { plan.settle() } else { plan.gather() });
        }
    }

    // SAFETY: the protocol has no extra conditions.
    unsafe impl NSTextFieldDelegate for Hand {}

    // SAFETY: the methods have the signatures that AppKit calls.
    unsafe impl NSTokenFieldDelegate for Hand {
        #[unsafe(method_id(tokenField:completionsForSubstring:indexOfToken:indexOfSelectedItem:))]
        fn complete(&self, _field: &NSTokenField, typed: &NSString, _token: NSInteger, chosen: *mut NSInteger) -> Option<Retained<NSArray>> {
            let typed = typed.to_string();
            let found = self.plan().map(|plan| plan.suggest(&typed)).unwrap_or_default();
            if !chosen.is_null() {
                // AppKit writes the chosen one over what was typed, so with -1 it only shows the list.
                let first = if found.first().is_some_and(|one| goes_on(&typed, one)) { 0 } else { -1 };
                // SAFETY: AppKit gives a place for the number.
                unsafe { *chosen = first };
            }
            Some(array(&found))
        }

        /// Who is a guest by now goes into the list over the field, and only what is no address stays in it.
        #[unsafe(method_id(tokenField:shouldAddObjects:atIndex:))]
        fn add(&self, _field: &NSTokenField, tokens: &NSArray, _at: NSUInteger) -> Retained<NSArray> {
            let (good, rest): (Vec<String>, Vec<String>) = gathered(&strings(tokens)).into_iter().partition(|one| !addresses(one).is_empty());
            if let Some(plan) = self.plan().filter(|_| !good.is_empty()) {
                let id = plan.id;
                plan.coming.borrow_mut().extend(good);
                // The field is still at work with them.
                DispatchQueue::main().exec_async(move || with(id, Plan::gather));
            }
            array(&rest)
        }

        #[unsafe(method_id(tokenField:displayStringForRepresentedObject:))]
        fn display(&self, _field: &NSTokenField, about: &AnyObject) -> Option<Retained<NSString>> {
            about.downcast_ref::<NSString>().map(|whole| match addresses(&whole.to_string()).into_iter().next() {
                Some((name, address)) => NSString::from_str(if name.is_empty() { &address } else { &name }),
                None => whole.retain(),
            })
        }

        #[unsafe(method_id(tokenField:editingStringForRepresentedObject:))]
        fn editing(&self, _field: &NSTokenField, about: &AnyObject) -> Option<Retained<NSString>> {
            about.downcast_ref::<NSString>().map(|whole| whole.retain())
        }

        #[unsafe(method(tokenField:styleForRepresentedObject:))]
        fn style(&self, _field: &NSTokenField, about: &AnyObject) -> NSTokenStyle {
            // What is no address stays plain text, so the person sees that it is none.
            let good = about.downcast_ref::<NSString>().is_some_and(|whole| !addresses(&whole.to_string()).is_empty());
            if good { NSTokenStyle::Rounded } else { NSTokenStyle::None }
        }
    }

    // SAFETY: the method has the signature that AppKit calls.
    unsafe impl NSTextDelegate for Hand {
        #[unsafe(method(textDidChange:))]
        fn changed(&self, _note: &NSNotification) {
            self.with(|plan| plan.wish.borrow_mut().about = plan.about.string().to_string());
        }
    }

    // SAFETY: the protocol has no extra conditions.
    unsafe impl NSTextViewDelegate for Hand {}

    // SAFETY: the method has the signature that AppKit calls.
    unsafe impl NSWindowDelegate for Hand {
        #[unsafe(method(windowShouldClose:))]
        fn should_close(&self, _window: &NSWindow) -> bool {
            self.with(Plan::leave);
            false
        }
    }
);

impl Hand {
    fn plan(&self) -> Option<Rc<Plan>> {
        self.ivars().try_borrow().ok()?.upgrade()
    }

    fn with(&self, f: impl FnOnce(&Plan)) {
        if let Some(plan) = self.plan() {
            f(&plan);
        }
    }
}

/// When the guests are busy, as far as it was asked, for some days from one midnight on.
#[derive(Default)]
struct Known {
    account: String,
    from: u32,
    till: u32,
    all: HashMap<String, Busy>,
}

/// The parts of the card, from the top to the foot. Each is a page of its own, so that one can be made anew while the person types in another one.
struct Parts {
    top: Retained<Page>,
    /// The day, the time, how long, and whether it takes whole days.
    chips: Retained<Page>,
    /// The guests, and what scrolls them.
    rows: Retained<Page>,
    scroll: Retained<NSScrollView>,
    guest: Retained<Page>,
    /// Who else could be meant, and when else everybody is free.
    also: Retained<Page>,
    meet: Retained<Page>,
    more: Retained<Page>,
    foot: Retained<Page>,
}

struct Plan {
    id: u64,
    window: Retained<NSWindow>,
    hand: Retained<Hand>,
    parts: Parts,
    line: Retained<NSTextField>,
    guest: Retained<NSTokenField>,
    about: Retained<NSTextView>,
    meets: Retained<NSSwitch>,
    options: Retained<Button>,
    cancel: Retained<Button>,
    send: Retained<Button>,
    wish: RefCell<Wish>,
    /// What it was when the card opened, so that nobody is asked about something that they never touched.
    first: Wish,
    calendars: Vec<Calendar>,
    people: OnceCell<People>,
    /// When it is where the line says nothing of it, and whether something is typed there that is not settled.
    before: Cell<Time>,
    is_typed: Cell<bool>,
    /// Whom the line names for sure, which of them it has made a guest, and those whom it may mean.
    named: RefCell<Vec<String>>,
    brought: RefCell<Vec<String>>,
    offers: RefCell<Vec<(String, String)>>,
    /// Guests who have left their field, and are not in the list yet.
    coming: RefCell<Vec<String>>,
    /// The person has said themselves whether there is a call.
    has_chosen: Cell<bool>,
    is_more: Cell<bool>,
    /// It was to be saved once already, and that did not work.
    is_unsaved: Cell<bool>,
    /// The time that the chips show.
    shown: Cell<Option<Time>>,
    known: RefCell<Known>,
    /// The month that opens under the day.
    leaf: RefCell<Option<Retained<NSPopover>>>,
    /// Counts what was asked about the guests, so that whoever types does not start a question with each letter.
    turn: Cell<u32>,
}

thread_local! {
    static OPEN: RefCell<Vec<Rc<Plan>>> = const { RefCell::new(vec![]) };
    /// The one that closed last. Its button is still at work when it goes, so it stays until the next one does.
    static GONE: RefCell<Option<Rc<Plan>>> = const { RefCell::new(None) };
    static COUNT: Cell<u64> = const { Cell::new(0) };
}

fn with(id: u64, f: impl FnOnce(&Plan)) {
    let plan = OPEN.with_borrow(|open| open.iter().find(|plan| plan.id == id).cloned());
    if let Some(plan) = plan {
        f(&plan);
    }
}

/// Does something with the card when the person touches a control.
fn on<T: 'static>(id: u64, then: impl Fn(&Plan, T) + 'static) -> impl Fn(T) + 'static {
    move |value| with(id, |plan| then(plan, value))
}

fn strings(all: &NSArray) -> Vec<String> {
    all.to_vec().iter().filter_map(|one| Some(one.downcast_ref::<NSString>()?.to_string().trim().to_string())).filter(|one| !one.is_empty()).collect()
}

fn array(all: &[String]) -> Retained<NSArray> {
    let all: Vec<_> = all.iter().map(|one| NSString::from_str(one)).collect();
    // SAFETY: an array of strings is an array of objects.
    unsafe { Retained::cast_unchecked(NSArray::from_retained_slice(&all)) }
}

/// Whether there is a calendar to plan in. Where none is, the person comes to the place that connects one.
fn is_ready() -> bool {
    let ready = planner::book().calendars.iter().any(|one| one.may_write);
    if !ready {
        crate::bring();
        week::open();
        toast::show("Connect your Google calendar first", None, 5.0);
    }
    ready
}

/// When the person works, in minutes of the clock.
fn hours() -> (u32, u32) {
    settings::with(|settings| (settings.day_starts.into(), settings.day_ends.into()))
}

/// The next time after `now` that suits the person, for so many minutes.
fn soon(now: u32, minutes: u32) -> (u32, u32) {
    let from = match planner::book().busy(now, now + 14 * 86_400) {
        Some(times) => grid::next(now, &times, minutes, hours()),
        // The editor still needs a starting value. It will show that this time is unverified.
        None => (now + 60).next_multiple_of(1800),
    };
    (from, from + minutes * 60)
}

/// Something new, at the next time that is free.
pub fn blank() {
    begin(Wish::default());
}

/// Something new on the day with this moment, where it is free on that day.
pub fn on_day(day: u32) {
    let day = when::midnight(day, 0);
    let (start, end) = soon(day.max(when::now()), 30);
    let is_there = when::midnight(start, 0) == day;
    let nine = when::by_clock(day, hours().0);
    let (start, end) = if is_there { (start, end) } else { (nine, nine + 1800) };
    begin(Wish { start, end, ..Wish::default() });
}

/// Something new. What the wish leaves open is filled in as the person most likely wants it.
pub fn begin(wish: Wish) {
    start(wish, false, None);
}

/// The same beside the place in a view where the person has drawn it.
pub fn begin_at(wish: Wish, (area, of): (CGRect, &NSView)) {
    start(wish, false, of.window().map(|window| window.convertRectToScreen(of.convertRect_toView(area, None))));
}

/// The same wish in the calendar where the person most likely wants it. Nothing where they have none that they may write in.
pub fn housed(mut wish: Wish) -> Option<Wish> {
    let book = planner::book();
    if wish.calendar.is_empty() {
        let mut place = None;
        with_window(|w| place = w.place().account);
        let mut address = wish.account.clone();
        with_mails(|mails| if let (true, Some(own)) = (address.is_empty(), mails.accounts.borrow().iter().find(|own| Some(own.id) == place)) { address = own.address.clone() });
        let of = |address: &str| book.calendars.iter().find(|one| one.is_main && one.may_write && one.account.eq_ignore_ascii_case(address));
        if let Some(one) = of(&address).or_else(|| of(&settings::with(|settings| settings.default_account.clone()))).or_else(|| book.calendars.iter().find(|one| one.may_write)) {
            (wish.account, wish.calendar) = (one.account.clone(), one.id.clone());
        }
    }
    (!wish.calendar.is_empty()).then_some(wish)
}

fn start(wish: Wish, by_claude: bool, at: Option<NSRect>) {
    if !is_ready() {
        return;
    }
    let mut wish = housed(wish.clone()).unwrap_or(wish);
    if wish.start == 0 {
        (wish.start, wish.end) = soon(when::now(), 30);
    }
    show(wish, by_claude, at);
}

/// Everybody who is on this mail and is not the person, with its subject. Each only once.
fn guests(origin: &Origin) -> (Vec<String>, String) {
    let mut mine = vec![];
    with_mails(|mails| mine.extend(mails.accounts.borrow().iter().map(|own| own.address.to_lowercase())));
    let mut all: Vec<(String, String)> = vec![];
    for (name, address) in [&origin.from, &origin.to, &origin.cc].into_iter().flat_map(|line| addresses(line)) {
        if !mine.contains(&address.to_lowercase()) && !all.iter().any(|one| one.1.eq_ignore_ascii_case(&address)) {
            all.push((name, address));
        }
    }
    (all.iter().map(|(name, address)| person(name, address)).collect(), engine::compose::bare(&origin.subject).to_string())
}

/// Invites the people of the conversation that is open or chosen.
pub fn invite() {
    let mail = crate::deed::chosen().first().copied();
    let mut about = None;
    with_mails(|mails| about = mail.and_then(|mail| mails.about(mail)));
    let Some((account, _, _, origin, _)) = about else { return blank() };
    let (guests, title) = guests(&origin);
    let mut address = String::new();
    with_mails(|mails| if let Some(own) = mails.accounts.borrow().iter().find(|own| own.id == account) { address = own.address.clone() });
    begin(Wish { account: address, title, guests, meets: true, ..Wish::default() });
}

/// What conversations would be in the calendar: called like the first of them, with everybody who is on it.
pub fn of_mails(mails: &[u32], start: u32, end: u32) -> Option<Wish> {
    let mut about = None;
    with_mails(|all| about = mails.first().and_then(|mail| all.about(*mail)));
    let (account, _, date, origin, _) = about?;
    let (guests, title) = guests(&origin);
    let mut address = String::new();
    with_mails(|all| if let Some(own) = all.accounts.borrow().iter().find(|own| own.id == account) { address = own.address.clone() });
    let from = addresses(&origin.from).into_iter().next().map(|(name, address)| if name.is_empty() { address } else { name }).unwrap_or_default();
    let title = if title.is_empty() { format!("Mail from {from}") } else { title };
    let title = match mails.len() { 1 => title, count => format!("{title} and {} more", count - 1) };
    Some(Wish { account: address, title, guests, start, end, about: format!("Mail from {from}, {}", when::on_which_day(date, when::now())), ..Wish::default() })
}

/// An agent has filled this in. In words for the agent why nothing opens.
pub fn propose(wish: Wish) -> Result<(), String> {
    if !planner::book().calendars.iter().any(|one| one.may_write) {
        return Err("No calendar is connected to this app. The person can connect their Google calendar under Calendar at the top of the sidebar.".into());
    }
    crate::bring();
    start(wish, true, None);
    Ok(())
}

/// The card for a wish that says everything already.
pub fn open(wish: Wish) {
    show(wish, false, None);
}

/// Shows in the calendar where the event of the card in front would stand.
fn haunt() {
    let plan = OPEN.with_borrow(|open| open.last().cloned());
    week::ghost(plan.filter(|plan| !plan.time().2).map(|plan| {
        let (start, end, _) = plan.time();
        (start, end, plan.wish.borrow().title.clone())
    }));
}

/// Trial only: identify the event editor even when another app has keyboard focus.
pub fn is_it(window: &NSWindow) -> bool {
    OPEN.with_borrow(|open| open.last().is_some_and(|plan| std::ptr::eq(&*plan.window, window)))
}

/// Trial only: types this into the line of the card in front.
pub fn type_in(words: &str) {
    let plan = OPEN.with_borrow(|open| open.last().cloned());
    if let Some(plan) = plan {
        plan.line.setStringValue(&NSString::from_str(words));
        plan.typed();
    }
}

/// Trial only: closes the card in front, whatever stands on it.
pub fn shut() {
    let plan = OPEN.with_borrow(|open| open.last().cloned());
    plan.inspect(|plan| plan.close());
}

/// The same for one that could not be saved. It is not thrown away without a word, although nothing on the card has changed since.
pub fn open_again(wish: Wish) {
    show(wish, false, None);
    OPEN.with_borrow(|open| if let Some(plan) = open.last() { plan.is_unsaved.set(true) });
}

pub fn refreshed() {
    let cards = OPEN.with_borrow(Clone::clone);
    for card in cards { card.show(); }
}

fn show(wish: Wish, by_claude: bool, at: Option<NSRect>) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let id = COUNT.get() + 1;
    COUNT.set(id);
    // SAFETY: the usual way to make a window and an object. `OPEN` holds the window until it closes, so AppKit may not release it as well.
    let (window, hand) = unsafe {
        let how = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::FullSizeContentView;
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), rect(0.0, 0.0, WIDE, 400.0), how, NSBackingStoreType::Buffered, false);
        window.setReleasedWhenClosed(false);
        let hand: Retained<Hand> = msg_send![super(Hand::alloc(mtm).set_ivars(RefCell::new(Weak::new()))), init];
        (window, hand)
    };
    // It is a card, which goes with its own buttons. The strip at its top still moves it.
    window.setTitle(&NSString::from_str(if wish.old.is_some() { "Change Event" } else { "New Event" }));
    window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    window.setTitlebarAppearsTransparent(true);
    for button in [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton] {
        window.standardWindowButton(button).inspect(|button| button.setHidden(true));
    }
    window.setBackgroundColor(Some(&themed(|t| t.ground())));
    window.setCollectionBehavior(NSWindowCollectionBehavior::FullScreenAuxiliary);
    window.setDelegate(Some(ProtocolObject::from_ref(&*hand)));

    let page = || Page::new(mtm, WIDE);
    let rows = page();
    let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), rect(0.0, 0.0, WIDE, ROW));
    scroll.setHasVerticalScroller(true);
    scroll.setScrollerStyle(NSScrollerStyle::Overlay);
    scroll.setDrawsBackground(false);
    scroll.setDocumentView(Some(&rows));
    let parts = Parts { top: page(), chips: page(), rows, scroll, guest: page(), also: page(), meet: page(), more: page(), foot: page() };
    let calendars: Vec<Calendar> = planner::book().calendars.iter().filter(|one| one.may_write).cloned().collect();
    let line = top(id, &parts.top, &wish, by_claude);
    let guest = guest(&parts.guest);
    let meets = meet(id, &parts.meet, wish.meets);
    let about = more(id, &parts.more, &wish, &calendars);
    let is_more = !wish.place.is_empty() || !wish.about.is_empty() || wish.repeats != Repeat::Never || wish.again.is_some();
    let button = |words: &str, style: Style, act: fn(&Plan)| Button::new(mtm, rect(0.0, 12.0, 90.0, 32.0), None, words, "", style, false, move || with(id, act));
    let (options, cancel, send) = (button("More Options", Style::Quiet, Plan::unfold), button("Cancel", Style::Framed, Plan::leave), button("Save", Style::Full, Plan::send));
    [&options, &cancel, &send].into_iter().for_each(|button| parts.foot.addSubview(button));
    for page in [&parts.top, &parts.chips, &parts.rows, &parts.guest, &parts.also, &parts.meet, &parts.more, &parts.foot] {
        page.on_escape(move || with(id, Plan::leave));
    }
    let ground: Retained<Root> = crate::root(mtm, WIDE, 400.0);
    for view in [&*parts.top as &NSView, &parts.chips, &parts.scroll, &parts.guest, &parts.also, &parts.meet, &parts.more, &parts.foot] {
        ground.addSubview(view);
    }
    window.setContentView(Some(&ground));
    let plan = Rc::new(Plan {
        id, window, hand, parts, line, guest, about, meets, options, cancel, send, before: Cell::new((wish.start, wish.end, wish.whole_day)), first: wish.clone(), wish: RefCell::new(wish), calendars,
        people: OnceCell::new(), is_typed: Cell::new(false), named: RefCell::default(), brought: RefCell::default(), offers: RefCell::default(), coming: RefCell::default(), has_chosen: Cell::new(false), is_more: Cell::new(is_more), is_unsaved: Cell::new(false), shown: Cell::new(None),
        known: RefCell::default(), leaf: RefCell::default(), turn: Cell::new(0),
    });
    *plan.hand.ivars().borrow_mut() = Rc::downgrade(&plan);
    // SAFETY: the hand lives as long as the window with these fields.
    unsafe {
        plan.line.setDelegate(Some(ProtocolObject::from_ref(&*plan.hand)));
        plan.guest.setDelegate(Some(ProtocolObject::from_ref(&*plan.hand)));
    }
    plan.about.setDelegate(Some(ProtocolObject::from_ref(&*plan.hand)));
    OPEN.with_borrow_mut(|open| open.push(plan.clone()));
    plan.chips();
    plan.look();
    plan.put(at);
    plan.window.makeKeyAndOrderFront(None);
    let is_new = plan.first.title.is_empty();
    plan.window.makeFirstResponder(Some(if is_new { &plan.line as &NSView } else { &plan.parts.top }));
}

/// The name of the card, whose calendar it goes to, and the line.
fn top(id: u64, page: &Page, wish: &Wish, by_claude: bool) -> Retained<NSTextField> {
    let mut form = Form::new(page);
    let name = if wish.old.is_some() { "Change Event" } else { "New Event" };
    form.known(name, rect(EDGE, 12.0, 150.0, 20.0));
    form.paint(rect(EDGE, 12.0, FULL, 20.0), move |pen, t, area| {
        let used = pen.text(&t.heading, &t.text, name, area.origin.x, area.origin.y, 20.0, 200.0);
        with(id, |plan| {
            let whose = plan.whose();
            let room = area.size.width - used - 16.0;
            pen.text(&t.time, &t.grey, &whose, area.origin.x + area.size.width - t.time.width(&whose).min(room), area.origin.y, 20.0, room);
        });
    });
    (form.x, form.y) = (EDGE, HEAD);
    if by_claude || wish.old.as_ref().is_some_and(|old| !old.series.is_empty()) {
        let helped = format!("{} filled this in for you. Nothing was sent. Look at the time and the guests, then send it yourself.", crate::claude::at_work());
        let many = || wish.old.as_ref().map_or(String::new(), |old| format!("{}. When you save, choose whether you mean only this one, or more of them.", planner::often(old)));
        form.say(&if by_claude { helped } else { many() }, FULL);
        form.y -= 4.0;
    }
    form.paint(rect(EDGE, form.y, FULL, LINE), |pen, t, area| {
        pen.round(area, 11.0, &t.field);
        pen.border(area, 11.0, &t.accent);
    });
    let field = NSTextField::initWithFrame(NSTextField::alloc(page.mtm()), rect(EDGE + 11.0, form.y + 11.0, FULL - 22.0, 20.0));
    // SAFETY: this static is a plain number that AppKit exports.
    field.setFont(Some(&NSFont::systemFontOfSize_weight(15.0, unsafe { NSFontWeightSemibold })));
    field.setBezeled(false);
    field.setDrawsBackground(false);
    field.setFocusRingType(NSFocusRingType::None);
    field.setStringValue(&NSString::from_str(&wish.title));
    let (hint, words) = if wish.old.is_some() { ("What is it about?", "Title") } else { ("Lunch with Sam, Fri 12:30", "What and when") };
    field.setPlaceholderString(Some(&NSString::from_str(hint)));
    field.setAccessibilityLabel(Some(&NSString::from_str(words)));
    if let Some(cell) = field.cell() {
        cell.setScrollable(true);
    }
    form.add(&field);
    page.setFrameSize(NSSize::new(WIDE, form.y + LINE + 10.0));
    field
}

/// The field that takes one guest after the other into the list over it.
fn guest(page: &Page) -> Retained<NSTokenField> {
    let field = NSTokenField::initWithFrame(NSTokenField::alloc(page.mtm()), rect(EDGE, 4.0, FULL, 26.0));
    crate::recipients::split(&field);
    field.setFont(Some(&NSFont::systemFontOfSize(13.0)));
    field.setPlaceholderString(Some(&NSString::from_str("Add a name or email")));
    field.setAccessibilityLabel(Some(&NSString::from_str("Add a Guest")));
    page.addSubview(&field);
    page.setFrameSize(NSSize::new(WIDE, 38.0));
    field
}

fn meet(id: u64, page: &Page, meets: bool) -> Retained<NSSwitch> {
    let mut form = Form::new(page);
    (form.x, form.y) = (EDGE, 6.0);
    form.before("Google Meet Link");
    let button = form.switch("Google Meet Link", meets, on(id, |plan, on| {
        plan.has_chosen.set(true);
        plan.wish.borrow_mut().meets = on;
    }));
    // The form keeps wider edges than this card.
    let at = button.frame().origin;
    button.setFrameOrigin(NSPoint::new(at.x + WIDE - EDGE - (EDGE + form.wide()), at.y));
    page.setFrameSize(NSSize::new(WIDE, 40.0));
    button
}

/// What most events do not need.
fn more(id: u64, page: &Page, wish: &Wish, calendars: &[Calendar]) -> Retained<NSTextView> {
    let mtm = page.mtm();
    let mut form = Form::new(page);
    (form.x, form.y, form.column) = (EDGE, 14.0, COLUMN);
    form.paint(rect(EDGE, 2.0, FULL, 1.0), |pen, t, area| pen.fill(area, &t.line));
    if wish.old.is_none() {
        if calendars.len() > 1 {
            let several = calendars.iter().any(|one| one.account != calendars[0].account);
            let names: Vec<String> = calendars.iter().map(|one| if several && !one.is_main { format!("{} ({})", one.name, one.account) } else if several { one.account.clone() } else { one.name.clone() }).collect();
            let now = calendars.iter().position(|one| one.id == wish.calendar && one.account == wish.account).unwrap_or(0);
            let x = form.before("Calendar");
            form.menu(rect(x, form.y - 1.0, 100.0, 26.0), "Calendar", &names, now, on(id, |plan, n: usize| {
                if let Some(one) = plan.calendars.get(n) {
                    let mut wish = plan.wish.borrow_mut();
                    (wish.account, wish.calendar) = (one.account.clone(), one.id.clone());
                }
                plan.parts.top.setNeedsDisplay(true);
                plan.look();
            }));
            form.y += STEP;
        }
        let names: Vec<String> = Repeat::ALL.iter().map(|one| one.1.to_string()).collect();
        let now = Repeat::ALL.iter().position(|one| one.0 == wish.repeats).unwrap_or(0);
        let x = form.before("Repeats");
        form.menu(rect(x, form.y - 1.0, 100.0, 26.0), "Repeats", &names, now, on(id, |plan, n: usize| plan.wish.borrow_mut().repeats = Repeat::ALL.get(n).map_or(Repeat::Never, |one| one.0)));
        form.y += STEP;
    } else if let Some(old) = wish.old.as_ref().filter(|old| !old.series.is_empty() && old.is_mine) {
        // What it does now stands first where it is none of the usual ones.
        let known = planner::repeats(old);
        let odd = known.is_none().then(|| planner::often(old).trim_start_matches("Repeats ").to_string()).map(|words| if words == "Repeats" { "As now".to_string() } else { format!("{}{}", words[..1].to_uppercase(), &words[1..]) });
        let more = odd.iter().len();
        let names: Vec<String> = odd.into_iter().chain(Repeat::ALL.iter().map(|one| one.1.to_string())).collect();
        let now = wish.again.or(known).and_then(|now| Repeat::ALL.iter().position(|one| one.0 == now)).map_or(0, |n| n + more);
        let x = form.before("Repeats");
        form.menu(rect(x, form.y - 1.0, 100.0, 26.0), "Repeats", &names, now, on(id, move |plan, n: usize| {
            plan.wish.borrow_mut().again = n.checked_sub(more).and_then(|n| Repeat::ALL.get(n)).map(|one| one.0).filter(|one| Some(*one) != known);
        }));
        form.y += STEP;
    }
    form.field("Place", &wish.place, "A room or an address", WIDE - EDGE, on(id, |plan, place: String| plan.wish.borrow_mut().place = place));
    let x = form.before("Notes");
    let area = rect(x, form.y, WIDE - EDGE - x, 72.0);
    let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), area);
    scroll.setHasVerticalScroller(true);
    scroll.setBorderType(NSBorderType::BezelBorder);
    let text = NSTextView::initWithFrame(NSTextView::alloc(mtm), rect(0.0, 0.0, area.size.width, area.size.height));
    text.setRichText(false);
    text.setAllowsUndo(true);
    text.setFont(Some(&NSFont::systemFontOfSize(13.0)));
    text.setTextContainerInset(NSSize::new(2.0, 4.0));
    text.setString(&NSString::from_str(&wish.about));
    text.setAccessibilityLabel(Some(&NSString::from_str("Notes")));
    scroll.setDocumentView(Some(&text));
    form.add(&scroll);
    page.setFrameSize(NSSize::new(WIDE, form.y + area.size.height + 8.0));
    text
}

/// "Tue 29 Dec", in the order that the person writes dates.
fn day(time: u32) -> String {
    let (name, (month, day)) = (&when::DAYS[when::weekday(time)][..3], when::leaf(time));
    if settings::with(|settings| settings.date_format == "mdy") { format!("{name} {month} {day}") } else { format!("{name} {day} {month}") }
}

impl Plan {
    fn is_line(&self, note: &NSNotification) -> bool {
        note.object().is_some_and(|from| std::ptr::addr_eq(Retained::as_ptr(&from), Retained::as_ptr(&self.line)))
    }

    /// Whose calendar it goes to, where there are several.
    fn whose(&self) -> String {
        let wish = self.wish.borrow();
        if self.calendars.len() < 2 {
            return String::new();
        }
        self.calendars.iter().find(|one| one.id == wish.calendar && one.account == wish.account).map(|one| if one.is_main { one.account.clone() } else { one.name.clone() }).unwrap_or_default()
    }

    fn time(&self) -> Time {
        let wish = self.wish.borrow();
        (wish.start, wish.end, wish.whole_day)
    }

    /// Another letter in the line. Of an event that is there already the line is only the name, or a time in that name would move it.
    fn typed(&self) {
        let text = self.line.stringValue().to_string();
        if self.first.old.is_some() {
            self.wish.borrow_mut().title = text;
            return haunt();
        }
        self.is_typed.set(true);
        let now = when::now();
        let said = said::read(&text, now, settings::with(|settings| settings.date_format != "mdy"));
        {
            let mut wish = self.wish.borrow_mut();
            (wish.start, wish.end, wish.whole_day) = said.when(self.before.get(), now, hours().0);
            wish.title = said.title;
        }
        self.meant(&said.people);
        self.chips();
        self.look();
    }

    /// The person is done with the line. What it said of the time stands on the chips now, so only the name stays in it.
    fn settle(&self) {
        if self.is_typed.replace(false) {
            self.before.set(self.time());
            let title = self.wish.borrow().title.clone();
            self.line.setStringValue(&NSString::from_str(&title));
        }
    }

    fn people(&self) -> &People {
        self.people.get_or_init(planner::people)
    }

    /// The line names these people. Who is meant for sure is a guest, and goes again when the line no longer says so. The others are only offered: nobody gets an invite because
    /// the person has a friend with that name.
    fn meant(&self, names: &[String]) {
        let mut mine = vec![];
        with_mails(|mails| mine.extend(mails.accounts.borrow().iter().map(|own| own.address.to_lowercase())));
        let (mut sure, mut offers) = (vec![], vec![]);
        for name in names {
            let found: Vec<(String, String)> = self.people().suggest(name, when::now(), &[], 40).into_iter().map(|one| (one.name.clone(), one.address.clone())).filter(|one| !mine.contains(&one.1.to_lowercase())).collect();
            match said::meant(name, &found) {
                Meant::One(n) => sure.push(found[n].clone()),
                Meant::Maybe(_) if engine::compose::is_address(name) => sure.push((String::new(), name.clone())),
                Meant::Maybe(all) => offers.extend(all.into_iter().take(3).map(|n| found[n].clone())),
            }
        }
        let now: Vec<String> = sure.iter().map(|one| one.1.to_lowercase()).collect();
        let before = self.named.replace(now.clone());
        let is_other = now != before;
        if is_other {
            let mut wish = self.wish.borrow_mut();
            let mut brought = self.brought.borrow_mut();
            // A guest whom the person has added themselves stays, also when the line named them for a while.
            wish.guests.retain(|one| addresses(one).first().map(|one| one.1.to_lowercase()).is_none_or(|one| !brought.contains(&one) || now.contains(&one)));
            brought.retain(|one| now.contains(one));
            let there: Vec<String> = wish.invited().into_iter().map(|one| one.1.to_lowercase()).collect();
            for (name, address) in &sure {
                let low = address.to_lowercase();
                // Whom the person has taken away again does not come back with the next letter.
                if !before.contains(&low) && !there.contains(&low) && !brought.contains(&low) {
                    wish.guests.push(person(name, address));
                    brought.push(low);
                }
            }
        }
        self.offers.replace(offers);
        if is_other {
            self.calls();
        }
    }

    /// With guests there is a video call, until the person says something else themselves.
    fn calls(&self) {
        if !self.has_chosen.get() && self.first.old.is_none() && self.first.guests.is_empty() {
            let on = {
                let mut wish = self.wish.borrow_mut();
                wish.meets = !wish.guests.is_empty();
                wish.meets
            };
            self.meets.setState(if on { NSControlStateValueOn } else { NSControlStateValueOff });
        }
    }

    fn add(&self, new: &[String]) {
        {
            let mut wish = self.wish.borrow_mut();
            for (name, address) in new.iter().flat_map(|one| addresses(one)) {
                if !wish.invited().iter().any(|one| one.1.eq_ignore_ascii_case(&address)) {
                    wish.guests.push(person(&name, &address));
                }
            }
        }
        self.calls();
        self.look();
    }

    fn drop(&self, address: &str) {
        self.wish.borrow_mut().guests.retain(|one| !addresses(one).iter().any(|one| one.1.eq_ignore_ascii_case(address)));
        self.calls();
        self.look();
    }

    /// Takes over the guests that are still in their field. What is no address stays there.
    fn gather(&self) {
        let mut coming = self.coming.take();
        let (good, rest): (Vec<String>, Vec<String>) = self.typing().into_iter().partition(|one| !addresses(one).is_empty());
        if !good.is_empty() {
            // SAFETY: a token field takes an array of strings.
            unsafe { self.guest.setObjectValue(Some(&array(&rest))) };
            coming.extend(good);
        }
        if !coming.is_empty() {
            self.add(&coming);
        }
    }

    fn typing(&self) -> Vec<String> {
        self.guest.objectValue().and_then(|all| all.downcast::<NSArray>().ok()).map(|all| strings(&all)).unwrap_or_default()
    }

    /// The person has chosen another time with their hand.
    fn move_to(&self, (start, end, whole): Time) {
        self.settle();
        {
            let mut wish = self.wish.borrow_mut();
            (wish.start, wish.end, wish.whole_day) = (start, end, whole);
        }
        self.before.set((start, end, whole));
        // The control that says so is still at work in this click, and it goes when the chips are made anew.
        let id = self.id;
        DispatchQueue::main().exec_async(move || with(id, |plan| {
            plan.chips();
            plan.look();
        }));
    }

    fn move_to_day(&self, day: u32) {
        let (start, end, whole) = self.time();
        self.move_to(if whole {
            let days = (end.saturating_sub(start) + 43_200) / 86_400;
            (day, when::midnight(day, -(days.max(1) as i32)), true)
        } else {
            let from = when::by_clock(day, when::minute(start));
            (from, from + end.saturating_sub(start), false)
        });
    }

    /// The day, the time and the length as the card has understood them, each to be changed on its own.
    fn chips(&self) {
        let (id, time) = (self.id, self.time());
        if self.shown.replace(Some(time)) == Some(time) {
            return;
        }
        let ((start, end, whole), page) = (time, &self.parts.chips);
        page.clear();
        let form = Form::new(page);
        let chip = |words: &str, hint: &str, x: f64, act: fn(&Plan)| {
            let button = Button::new(page.mtm(), rect(x, 0.0, 60.0, 28.0), None, words, hint, Style::Framed, false, move || with(id, act));
            button.setFrameSize(NSSize::new(button.room(), 28.0));
            form.add(&button);
            button
        };
        let after = |view: &NSView| view.frame().origin.x + view.frame().size.width + 6.0;
        let mut x = after(&chip(&day(start), "Choose a Day", EDGE, Plan::pick_day));
        if !whole {
            let minute = when::minute(start);
            let mut all: Vec<u32> = (0..48).map(|n| n * 30).collect();
            if let Err(n) = all.binary_search(&minute) {
                all.insert(n, minute);
            }
            let names: Vec<String> = all.iter().map(|minute| when::at(when::by_clock(start, *minute))).collect();
            let now = all.iter().position(|one| *one == minute).unwrap_or(0);
            let menu = form.menu(rect(x, 1.0, 100.0, 26.0), "Starts", &names, now, on(id, move |plan, n: usize| if let Some(minute) = all.get(n) {
                let from = when::by_clock(start, *minute);
                plan.move_to((from, from + end.saturating_sub(start), false));
            }));
            x = after(&menu);
        }
        let long = if whole { (end.saturating_sub(start) + 43_200) / 86_400 * 1440 } else { end.saturating_sub(start) / 60 };
        let mut all: Vec<u32> = if whole { (1..=14).map(|n| n * 1440).collect() } else { LENGTHS.into() };
        if let Err(n) = all.binary_search(&long) {
            all.insert(n, long);
        }
        let names: Vec<String> = all.iter().map(|long| lasts(*long)).collect();
        let now = all.iter().position(|one| *one == long).unwrap_or(0);
        let menu = form.menu(rect(x, 1.0, 100.0, 26.0), "How Long", &names, now, on(id, move |plan, n: usize| if let Some(long) = all.get(n) {
            plan.move_to(if whole { (start, when::midnight(start, -((long / 1440) as i32)), true) } else { (start, start + long * 60, false) });
        }));
        chip("All Day", "", after(&menu), |plan| {
            let (start, _, whole) = plan.time();
            let nine = when::by_clock(start, hours().0);
            plan.move_to(if whole { (nine, nine + 1800, false) } else { (when::midnight(start, 0), when::midnight(start, -1), true) });
        }).is_on(whole);
        page.setFrameSize(NSSize::new(WIDE, 40.0));
        page.setNeedsDisplay(true);
    }

    /// A small month under the day.
    fn pick_day(&self) {
        let (id, mtm) = (self.id, self.window.mtm());
        let size = NSSize::new(258.0, month::HIGH + 24.0);
        let ground = crate::root(mtm, size.width, size.height);
        let month = Month::new(mtm, rect(12.0, 12.0, size.width - 24.0, month::HIGH), move |day| with(id, |plan| {
            plan.leaf.borrow().as_ref().inspect(|leaf| leaf.close());
            plan.move_to_day(day);
        }));
        let start = self.time().0;
        month.mark(when::midnight(start, 0), when::midnight(start, -1));
        ground.addSubview(&month);
        let keeper = NSViewController::new(mtm);
        keeper.setView(&ground);
        let leaf = NSPopover::new(mtm);
        leaf.setBehavior(NSPopoverBehavior::Transient);
        leaf.setContentSize(size);
        leaf.setContentViewController(Some(&keeper));
        leaf.showRelativeToRect_ofView_preferredEdge(rect(EDGE, 0.0, 90.0, 28.0), &self.parts.chips, NSRectEdge::MaxY);
        // It stays until the next one, because its month is still at work when it closes.
        self.leaf.replace(Some(leaf));
    }

    fn unfold(&self) {
        self.is_more.set(!self.is_more.get());
        self.lay();
    }

    /// What the button does, in words.
    fn name(&self) {
        let wish = self.wish.borrow();
        self.send.says(match (&wish.old, wish.guests.is_empty()) {
            (None, true) => "Add to Calendar",
            (None, false) => "Send Invite",
            // It asks which of them, and says there who hears of it.
            (Some(old), _) if !old.series.is_empty() => "Save\u{2026}",
            (Some(_), true) => "Save",
            (Some(_), false) => "Save and Tell Guests",
        });
        let wide = self.send.room() + 10.0;
        self.send.setFrame(rect(WIDE - EDGE - wide, 12.0, wide, 32.0));
        self.cancel.setFrame(rect(WIDE - EDGE - wide - 8.0 - self.cancel.room(), 12.0, self.cancel.room(), 32.0));
    }

    /// The guests or the time are others now, so somebody else may be able to come.
    fn look(&self) {
        self.name();
        let (id, account, from) = (self.id, self.wish.borrow().account.clone(), when::midnight(self.time().0, 0));
        {
            let mut known = self.known.borrow_mut();
            if (&known.account, known.from) != (&account, from) {
                *known = Known { account, from, till: when::midnight(from, -DAYS), all: HashMap::new() };
                planner::ask(Ask::See(from, known.till));
            }
        }
        self.show();
        let turn = self.turn.get() + 1;
        self.turn.set(turn);
        crate::later(300, move || with(id, |plan| if plan.turn.get() == turn { plan.ask() }));
    }

    /// Asks Google when the guests are busy of whom that is not known yet.
    fn ask(&self) {
        let known = self.known.borrow();
        let missing: Vec<String> = self.wish.borrow().invited().into_iter().map(|one| one.1).filter(|one| !known.all.contains_key(&one.to_lowercase())).collect();
        if missing.is_empty() || self.time().2 || crate::is_offline() {
            return;
        }
        let (id, account, from) = (self.id, known.account.clone(), known.from);
        planner::others(&known.account, missing, from, known.till, move |said| with(id, |plan| {
            {
                let mut known = plan.known.borrow_mut();
                if (&known.account, known.from) != (&account, from) {
                    return;
                }
                known.all.extend(said.into_iter().map(|(address, busy)| (address.to_lowercase(), busy)));
            }
            plan.show();
        }));
    }

    /// Everybody who should come, the person first, each with when they are busy. `None` for whom that is not known yet.
    fn everybody(&self) -> Vec<(String, String, Option<Busy>)> {
        let (known, book, old) = (self.known.borrow(), planner::book(), self.first.old.as_deref());
        let mine = book.busy(known.from, known.till).map(|times| match old {
            None => times,
            Some(old) => book.taken(known.from, known.till)
                .filter(|one| (&one.account, &one.calendar, &one.id) != (&old.account, &old.calendar, &old.id))
                .map(|one| (one.start, one.end)).collect(),
        });
        let mut all = vec![("You".to_string(), String::new(), Some(mine))];
        all.extend(self.wish.borrow().invited().into_iter().map(|(name, address)| {
            let busy = known.all.get(&address.to_lowercase()).cloned();
            (if name.is_empty() { address.clone() } else { name }, address, busy)
        }));
        all
    }

    /// Shows the guests, whom the line may mean, and when else everybody is free.
    fn show(&self) {
        let (all, (start, end, whole)) = (self.everybody(), self.time());
        self.rows(&all, (start, end, whole));
        let busy: Option<Vec<(String, Busy)>> = all.iter().map(|(name, _, busy)| Some((name.clone(), busy.clone()?))).collect();
        let mut times = vec![];
        if let Some(busy) = busy.filter(|all| !whole && end > start && all.first().is_some_and(|one| one.1.is_some())) {
            let known = self.known.borrow();
            let taken: Vec<(u32, u32)> = busy.iter().flat_map(|one| one.1.iter().flatten().copied()).collect();
            if all.len() > 1 || taken.iter().any(|(from, till)| *from < end && *till > start) {
                times = grid::others(known.from.max(when::now()), &taken, (end - start) / 60, hours(), (start, end), 2);
                times.retain(|time| *time < known.till);
            }
        }
        self.also(&times);
        self.lay();
        haunt();
    }

    fn rows(&self, all: &[(String, String, Option<Busy>)], (start, end, whole): Time) {
        let (id, page) = (self.id, &self.parts.rows);
        page.clear();
        let form = Form::new(page);
        let known: Option<Vec<(String, Busy)>> = all.iter().map(|(name, _, busy)| Some((name.clone(), busy.clone()?))).collect();
        let (says, is_free) = match known {
            _ if whole || end <= start => (String::new(), true),
            _ if all.first().is_some_and(|one| one.2 == Some(None)) => ("Your availability is unknown".into(), false),
            Some(known) => suits(&known, start, end),
            None if crate::is_offline() => ("You are offline".into(), true),
            None => ("Looking\u{2026}".into(), true),
        };
        let line = rect(EDGE, 2.0, FULL, 22.0);
        form.known("Guests", rect(EDGE, 2.0, 60.0, 22.0));
        if !says.is_empty() {
            form.known(&says, rect(EDGE + 70.0, 2.0, FULL - 70.0, 22.0));
        }
        form.paint(line, move |pen, t, area| {
            let used = pen.text(&t.answer, &t.text, "Guests", area.origin.x, area.origin.y, 22.0, 100.0);
            let green = rgb(if t.dark { 0x6fcf9c } else { 0x1f7a50 });
            let ink = if !is_free { &t.flagged } else if says.contains("free") { &green } else { &t.grey };
            let room = area.size.width - used - 12.0;
            pen.text(&t.chosen, ink, &says, area.origin.x + area.size.width - t.chosen.width(&says).min(room), area.origin.y, 22.0, room);
        });
        let mut y = 28.0;
        if all.len() > 1 {
            let long = end.saturating_sub(start) / 60;
            let from = when::minute(start);
            let (first, last) = grid::hours(hours(), (from, from + long));
            let (left, right) = (EDGE + NAME, WIDE - EDGE - CROSS);
            let at = move |minute: f64| left + (minute.clamp(f64::from(first), f64::from(last)) - f64::from(first)) / f64::from(last - first) * (right - left);
            let midnight = when::midnight(start, 0);
            if !whole {
                // Every second or third hour has its name, as many as fit beside each other.
                let step = ((last - first) / 60).div_ceil(5).max(1) * 60;
                let names: Vec<(f64, String)> = (first..=last).step_by(step as usize).map(|minute| (at(f64::from(minute)), when::at(when::by_clock(midnight, minute)).replace(":00 ", " "))).collect();
                form.paint(rect(left, y, right - left, 14.0), move |pen, t, area| for (x, name) in &names {
                    let wide = t.tag.width(name);
                    pen.text(&t.tag, &t.grey, name, (x - wide / 2.0).clamp(area.origin.x, area.origin.x + area.size.width - wide), area.origin.y, 14.0, wide + 2.0);
                });
                y += 17.0;
            }
            for (name, address, busy) in all {
                let row = rect(EDGE, y, FULL, ROW - 5.0);
                form.known(name, rect(EDGE, y, NAME - 8.0, ROW - 5.0));
                let shown = name.clone();
                form.paint(row, move |pen, t, area| _ = pen.text(&t.side, &t.text, &shown, area.origin.x, area.origin.y, area.size.height, if whole { FULL - CROSS - 8.0 } else { NAME - 8.0 }));
                if !whole {
                    let (hidden, times) = match busy { Some(None) => (true, vec![]), Some(Some(times)) => (false, times.clone()), None => (false, vec![]) };
                    // Minutes of this day, also for what began the day before.
                    let part = move |time: u32| if time <= midnight { 0.0 } else { f64::from(time - midnight) / 60.0 };
                    let blocks: Vec<(f64, f64)> = times.iter().filter(|(from, till)| *till > midnight && *from < when::midnight(midnight, -1)).map(|(from, till)| (at(part(*from)), at(part(*till)))).filter(|(from, till)| till - from > 0.5).collect();
                    let mine = (at(part(start)), at(part(end)));
                    form.paint(rect(left, y, right - left, ROW - 5.0), move |pen, t, area| {
                        pen.round(area, 6.0, &t.field);
                        for (from, till) in &blocks {
                            pen.round(rect(*from, area.origin.y, till - from, area.size.height), 4.0, &rgba(t.text_hex, if t.dark { 0.3 } else { 0.22 }));
                        }
                        if hidden {
                            pen.text(&t.tag, &t.grey, "Calendar not shared", area.origin.x + 8.0, area.origin.y, area.size.height, area.size.width - 12.0);
                        }
                        let mine = rect(mine.0, area.origin.y, (mine.1 - mine.0).max(3.0), area.size.height);
                        pen.round(mine, 4.0, &rgba(t.accent_hex, 0.25));
                        pen.border(mine, 4.0, &t.accent);
                    });
                }
                if !address.is_empty() {
                    let (cross, address) = (rect(right + 4.0, y + 1.0, 20.0, 20.0), address.clone());
                    form.known(&format!("Remove {name}"), cross);
                    form.hit(cross, 6.0, move || with(id, |plan| plan.drop(&address)));
                    form.paint(cross, |pen, t, area| pen.icon(&t.icons.close, area.origin.x + 5.0, area.origin.y + 5.0, 10.0, &t.grey));
                }
                y += ROW;
            }
        }
        page.setFrameSize(NSSize::new(WIDE, y));
        page.setNeedsDisplay(true);
    }

    fn also(&self, times: &[u32]) {
        let (id, page, now) = (self.id, &self.parts.also, when::now());
        page.clear();
        let form = Form::new(page);
        let invited: Vec<String> = self.wish.borrow().invited().into_iter().map(|one| one.1.to_lowercase()).collect();
        let offers: Vec<(String, String)> = self.offers.borrow().iter().filter(|one| !invited.contains(&one.1.to_lowercase())).cloned().collect();
        let mut y = 0.0;
        let mut line = |words: &'static str, all: Vec<(String, String, Box<dyn Fn()>)>| {
            if all.is_empty() {
                return;
            }
            let wide = themed(|t| t.note.width(words));
            form.known(words, rect(EDGE, y, wide, 26.0));
            form.paint(rect(EDGE, y, wide, 26.0), move |pen, t, area| _ = pen.text(&t.note, &t.grey, words, area.origin.x, area.origin.y, 26.0, area.size.width + 4.0));
            let mut x = EDGE + wide + 8.0;
            for (words, hint, act) in all {
                let button = Button::new(page.mtm(), rect(0.0, 0.0, 60.0, 26.0), None, &words, &hint, Style::Framed, false, act);
                let room = button.room().min(FULL);
                if x + room > WIDE - EDGE && x > EDGE {
                    (x, y) = (EDGE, y + 32.0);
                }
                button.setFrame(rect(x, y, room, 26.0));
                form.add(&button);
                x += room + 6.0;
            }
            y += 34.0;
        };
        line("Invite", offers.iter().map(|(name, address)| {
            // Two addresses of the same person are told apart by them.
            let several = offers.iter().filter(|one| one.0 == *name).count() > 1;
            let whole = person(name, address);
            let act: Box<dyn Fn()> = Box::new(move || {
                let whole = whole.clone();
                // The button goes with this click.
                DispatchQueue::main().exec_async(move || with(id, |plan| plan.add(&[whole])));
            });
            (if several { address.clone() } else { name.clone() }, address.clone(), act)
        }).collect());
        line("Also free", times.iter().map(|time| {
            let time = *time;
            let name = if when::midnight(time, 0) == when::midnight(now, 0) { "Today" } else { &when::DAYS[when::weekday(time)][..3] };
            let act: Box<dyn Fn()> = Box::new(move || with(id, |plan| {
                let (start, end, _) = plan.time();
                plan.move_to((time, time + end.saturating_sub(start), false));
            }));
            (format!("{name} {}", when::at(time)), when::on_which_day(time, now), act)
        }).collect());
        page.setFrameSize(NSSize::new(WIDE, y));
        page.setNeedsDisplay(true);
    }

    /// Puts the parts under each other. The card grows and shrinks at its foot.
    fn lay(&self) {
        let parts = &self.parts;
        let high = |view: &NSView| view.frame().size.height;
        let rows = high(&parts.rows);
        let more = if self.is_more.get() { high(&parts.more) } else { 0.0 };
        let mut y = 0.0;
        for (view, high) in [
            (&*parts.top as &NSView, high(&parts.top)), (&parts.chips, high(&parts.chips)), (&parts.scroll, rows.min(ROWS + 45.0)), (&parts.guest, high(&parts.guest)), (&parts.also, high(&parts.also)),
            (&parts.meet, high(&parts.meet)), (&parts.more, more), (&parts.foot, 60.0),
        ] {
            view.setHidden(high == 0.0);
            // What is out of sight keeps its height, so that it comes back with it.
            if high > 0.0 {
                view.setFrame(rect(0.0, y, WIDE, high));
                y += high;
            }
        }
        self.options.says(if self.is_more.get() { "Fewer Options" } else { "More Options" });
        self.options.setFrame(rect(EDGE - 14.0, 12.0, self.options.room(), 32.0));
        let (was, size) = (self.window.frame(), self.window.frameRectForContentRect(rect(0.0, 0.0, WIDE, y)).size);
        if was.size != size {
            let least = self.window.screen().map_or(f64::MIN, |screen| screen.visibleFrame().origin.y + 8.0);
            let y = (was.origin.y + was.size.height - size.height).max(if was.origin.y >= least { least } else { f64::MIN });
            self.window.setFrame_display(rect(was.origin.x, y, size.width, size.height), true);
        }
    }

    /// Beside the hours that it belongs to, where there is room for it, or in the middle of the window with the mail.
    fn put(&self, at: Option<NSRect>) {
        let (size, mut main) = (self.window.frame().size, None);
        with_window(|w| main = w.window.isVisible().then(|| (w.window.frame(), w.window.screen())));
        let Some((main, screen)) = main else { return self.window.center() };
        let Some(screen) = screen.or_else(|| NSScreen::mainScreen(self.window.mtm())).map(|screen| screen.visibleFrame()) else { return self.window.center() };
        let (left, right) = (screen.origin.x + 8.0, screen.origin.x + screen.size.width - 8.0 - size.width);
        let (x, y) = match at {
            Some(at) => {
                let after = at.origin.x + at.size.width + GAP;
                (if after <= right { after } else { at.origin.x - GAP - size.width }, at.origin.y + at.size.height + 60.0 - size.height)
            }
            None => (main.origin.x + (main.size.width - size.width) / 2.0, main.origin.y + (main.size.height - size.height) * 0.6),
        };
        let top = screen.origin.y + screen.size.height - 8.0 - size.height;
        self.window.setFrameOrigin(NSPoint::new(x.min(right).max(left).round(), y.max(screen.origin.y + 8.0).min(top).round()));
    }

    /// Whom the typed letters can mean, without those who are invited already.
    fn suggest(&self, typed: &str) -> Vec<String> {
        let known: Vec<String> = self.wish.borrow().invited().into_iter().map(|(_, address)| address).collect();
        let known: Vec<&str> = known.iter().map(String::as_str).collect();
        self.people().suggest(typed, when::now(), &known, 8).iter().map(|one| person(&one.name, &one.address)).collect()
    }

    fn close(&self) {
        self.leaf.borrow().as_ref().inspect(|leaf| leaf.close());
        self.window.orderOut(None);
        let gone = OPEN.with_borrow_mut(|open| open.iter().position(|plan| plan.id == self.id).map(|n| open.remove(n)));
        let before = GONE.replace(gone);
        drop(before);
        haunt();
    }

    /// The person wants to go without saving. What they have typed is not thrown away without a word.
    fn leave(&self) {
        if !self.is_unsaved.get() && *self.wish.borrow() == self.first && self.typing().is_empty() {
            return self.close();
        }
        let id = self.id;
        let pending = self.wish.borrow().create_id.clone();
        let words = if pending.is_empty() { "What you changed here is lost." } else { "Google may already have saved this event. Closing discards the pending request on this Mac." };
        crate::ask("Close without saving?", words, &["Close".into()], move |_| with(id, |plan| {
            if !pending.is_empty() { planner::ask(agenda::work::Ask::DismissCreate(pending.clone())); }
            plan.close();
        }));
    }

    fn send(&self) {
        // What is still being typed is settled, and a guest in their field becomes one of them.
        self.window.makeFirstResponder(Some(&self.parts.foot));
        self.settle();
        self.gather();
        let not_yet = |why: &str| crate::ask("This is not ready yet", why, &[], |_| {});
        if let Some(rest) = self.typing().first() {
            return not_yet(&format!("\u{201c}{rest}\u{201d} is no email address. Choose a name from the list, or type the whole address."));
        }
        let wish = self.wish.borrow().clone();
        if wish.old.is_some() && wish == self.first && !self.is_unsaved.get() {
            return self.close();
        }
        if let Some(why) = wish.lacks() {
            return not_yet(&why);
        }
        if wish.title.trim().is_empty() && !wish.guests.is_empty() {
            return not_yet("Your guests should know what it is about. Give it a title.");
        }
        if let Some(old) = wish.old.clone().filter(|old| !old.series.is_empty()) {
            let id = self.id;
            return planner::which(&old, &Deed::Change(&wish), move |reach| with(id, |plan| {
                planner::save(Wish { reach, ..plan.wish.borrow().clone() });
                plan.close();
            }));
        }
        if wish.end < when::now() && !wish.guests.is_empty() {
            let id = self.id;
            return crate::ask("This time is over already", "Your guests would still get an email about it.", &["Send Anyway".into()], move |_| with(id, |plan| {
                planner::save(plan.wish.borrow().clone());
                plan.close();
            }));
        }
        planner::save(wish);
        self.close();
    }
}
