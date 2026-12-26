//! The window in which the person plans something: what, when, with whom, and with a video call or without. Nothing leaves it before they press the button.
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::{Rc, Weak};

use agenda::{Calendar, Repeat, Wish, grid, who_can};
use dispatch2::DispatchQueue;
use engine::compose::{Origin, person};
use engine::people::{People, addresses};
use engine::when;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{
    NSAccessibility, NSBackingStoreType, NSBorderType, NSColor, NSControlTextEditingDelegate, NSDatePicker, NSDatePickerElementFlags, NSDatePickerStyle, NSFont, NSScrollView, NSTextDelegate, NSTextField,
    NSTextFieldDelegate, NSTextView, NSTextViewDelegate, NSTokenField, NSTokenFieldDelegate, NSTokenStyle, NSWindow, NSWindowDelegate, NSWindowStyleMask,
};
use objc2_foundation::{NSArray, NSDate, NSInteger, NSLocale, NSNotification, NSObject, NSObjectProtocol, NSSize, NSString};

use crate::button::{Button, Style};
use crate::draw::rect;
use crate::forms::{Form, LEFT, Page, STEP, put};
use crate::mails::{Place, START};
use crate::{planner, settings, toast, with_mails, with_window};

const WIDE: f64 = 520.0;
const FOOT: f64 = 58.0;
/// From here on the fields of a section stand under each other.
const COLUMN: f64 = 78.0;
const CLAUDE: &str = "Claude filled this in for you. Nothing was sent. Look at the time and the guests, then send it yourself.";
const ONE: &str = "This event repeats. What you change here is for this one alone.";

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
        fn typed(&self, _note: &NSNotification) {
            self.with(Plan::invited);
        }

        #[unsafe(method(controlTextDidEndEditing:))]
        fn ended(&self, _note: &NSNotification) {
            self.with(Plan::invited);
        }
    }

    // SAFETY: the protocol has no extra conditions.
    unsafe impl NSTextFieldDelegate for Hand {}

    // SAFETY: the methods have the signatures that AppKit calls.
    unsafe impl NSTokenFieldDelegate for Hand {
        #[unsafe(method_id(tokenField:completionsForSubstring:indexOfToken:indexOfSelectedItem:))]
        fn complete(&self, _field: &NSTokenField, typed: &NSString, _token: NSInteger, chosen: *mut NSInteger) -> Option<Retained<NSArray>> {
            if !chosen.is_null() {
                // SAFETY: AppKit gives a place for the number.
                unsafe { *chosen = 0 };
            }
            self.plan().map(|plan| plan.suggest(&typed.to_string()))
        }

        /// A guest shows by name, and by address when there is none.
        #[unsafe(method_id(tokenField:displayStringForRepresentedObject:))]
        fn display(&self, _field: &NSTokenField, about: &AnyObject) -> Option<Retained<NSString>> {
            about.downcast_ref::<NSString>().and_then(|whole| addresses(&whole.to_string()).into_iter().next())
                .map(|(name, address)| NSString::from_str(if name.is_empty() { &address } else { &name }))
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
            self.with(Plan::told);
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

    fn with(&self, f: impl FnOnce(&Rc<Plan>)) {
        if let Some(plan) = self.plan() {
            f(&plan);
        }
    }
}

struct Plan {
    id: u64,
    window: Retained<NSWindow>,
    page: Retained<Page>,
    hand: Retained<Hand>,
    wish: RefCell<Wish>,
    /// What it was when the window opened, so that nobody is asked about something that they never touched.
    first: Wish,
    by_claude: bool,
    calendars: Vec<Calendar>,
    people: OnceCell<People>,
    guests: RefCell<Option<Retained<NSTokenField>>>,
    /// Who can come, in words.
    can: RefCell<Option<Retained<NSTextField>>>,
    about: RefCell<Option<Retained<NSTextView>>>,
    ends: RefCell<Option<Retained<NSDatePicker>>>,
    send: RefCell<Option<Retained<Button>>>,
    /// Counts what was asked about the guests, so that an answer that comes late says nothing.
    turn: Cell<u32>,
}

thread_local! {
    static OPEN: RefCell<Vec<Rc<Plan>>> = const { RefCell::new(vec![]) };
    /// The one that closed last. Its button is still at work when it goes, so it stays until the next one does.
    static GONE: RefCell<Option<Rc<Plan>>> = const { RefCell::new(None) };
    static COUNT: Cell<u64> = const { Cell::new(0) };
}

fn with(id: u64, f: impl FnOnce(&Rc<Plan>)) {
    let plan = OPEN.with_borrow(|open| open.iter().find(|plan| plan.id == id).cloned());
    if let Some(plan) = plan {
        f(&plan);
    }
}

/// Whether there is a calendar to plan in. Where none is, the person comes to the place that connects one.
fn is_ready() -> bool {
    let ready = planner::book().calendars.iter().any(|one| one.may_write);
    if !ready {
        crate::bring();
        with_window(|w| w.places.choose(Place { folder: engine::place::Folder::Calendar, ..START }));
        toast::show("Connect your Google calendar first", None, 5.0);
    }
    ready
}

/// The next time that suits the person, for so many minutes.
fn soon(minutes: u32) -> (u32, u32) {
    let (now, book) = (when::now(), planner::book());
    let hours = settings::with(|settings| (settings.day_starts.into(), settings.day_ends.into()));
    let from = grid::next(now, &book.busy(now, now + 14 * 86_400).unwrap_or_default(), minutes, hours);
    (from, from + minutes * 60)
}

/// Something new, at the next time that is free.
pub fn blank() {
    begin(Wish::default());
}

/// Something new. What the wish leaves open is filled in as the person most likely wants it.
pub fn begin(wish: Wish) {
    start(wish, false);
}

fn start(mut wish: Wish, by_claude: bool) {
    if !is_ready() {
        return;
    }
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
    if wish.start == 0 {
        (wish.start, wish.end) = soon(30);
    }
    show(wish, by_claude);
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

/// An agent has filled this in. In words for the agent why nothing opens.
pub fn propose(wish: Wish) -> Result<(), String> {
    if !planner::book().calendars.iter().any(|one| one.may_write) {
        return Err("No calendar is connected to this app. The person can connect their Google calendar under Calendar in the sidebar.".into());
    }
    crate::bring();
    start(wish, true);
    Ok(())
}

/// The window for a wish that says everything already.
pub fn open(wish: Wish) {
    show(wish, false);
}

fn show(wish: Wish, by_claude: bool) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    // SAFETY: the usual way to make a window and an object. `OPEN` holds the window until it closes, so AppKit may not release it as well.
    let (window, hand) = unsafe {
        let how = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Miniaturizable;
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), rect(0.0, 0.0, WIDE, 400.0), how, NSBackingStoreType::Buffered, false);
        window.setReleasedWhenClosed(false);
        let hand: Retained<Hand> = msg_send![super(Hand::alloc(mtm).set_ivars(RefCell::new(Weak::new()))), init];
        (window, hand)
    };
    window.setTitle(&NSString::from_str(if wish.old.is_some() { "Change Event" } else { "New Event" }));
    window.setDelegate(Some(ProtocolObject::from_ref(&*hand)));
    let calendars = planner::book().calendars.iter().filter(|one| one.may_write).cloned().collect();
    let id = COUNT.get() + 1;
    COUNT.set(id);
    let plan = Rc::new(Plan {
        id, window, page: Page::new(mtm, WIDE), hand, first: wish.clone(), wish: RefCell::new(wish), by_claude, calendars, people: OnceCell::new(), guests: RefCell::default(), can: RefCell::default(),
        about: RefCell::default(), ends: RefCell::default(), send: RefCell::default(), turn: Cell::new(0),
    });
    *plan.hand.ivars().borrow_mut() = Rc::downgrade(&plan);
    plan.window.setContentView(Some(&plan.page));
    plan.build();
    plan.window.center();
    OPEN.with_borrow_mut(|open| open.push(plan.clone()));
    plan.window.makeKeyAndOrderFront(None);
}

fn line(field: &NSTokenField) -> Vec<String> {
    let all = field.objectValue().and_then(|all| all.downcast::<NSArray>().ok()).map(|all| all.to_vec()).unwrap_or_default();
    all.iter().filter_map(|one| Some(one.downcast_ref::<NSString>()?.to_string().trim().to_string())).filter(|one| !one.is_empty()).collect()
}

impl Plan {
    /// Does something with the wish when the person touches a control.
    fn on<T: 'static>(self: &Rc<Self>, then: impl Fn(&Rc<Self>, T) + 'static) -> impl Fn(T) + 'static {
        let plan = Rc::downgrade(self);
        move |value| if let Some(plan) = plan.upgrade() {
            then(&plan, value);
        }
    }

    fn date(self: &Rc<Self>, form: &mut Form, words: &str, time: u32, then: impl Fn(&Rc<Self>, u32) + 'static) -> Retained<NSDatePicker> {
        let whole = self.wish.borrow().whole_day;
        form.row();
        form.before(words);
        let date = NSDatePicker::initWithFrame(NSDatePicker::alloc(self.page.mtm()), rect(0.0, 0.0, 200.0, 26.0));
        date.setDatePickerStyle(NSDatePickerStyle::TextFieldAndStepper);
        date.setDatePickerElements(if whole { NSDatePickerElementFlags::YearMonthDay } else { NSDatePickerElementFlags::YearMonthDay | NSDatePickerElementFlags::HourMinute });
        // The clock of this field follows our own setting, and so does the order of the date.
        let how = settings::with(|settings| (settings.hours_24, settings.date_format == "mdy"));
        date.setLocale(Some(&NSLocale::localeWithLocaleIdentifier(&NSString::from_str(match how { (_, true) => "en_US", (true, _) => "en_GB", (false, _) => "en_AU" }))));
        date.setDateValue(&NSDate::dateWithTimeIntervalSince1970(f64::from(time)));
        date.setAccessibilityLabel(Some(&NSString::from_str(words)));
        date.sizeToFit();
        // The size that it asks for cuts the last number.
        let size = NSSize::new(date.frame().size.width + 16.0, date.frame().size.height);
        date.setFrameSize(size);
        put(&date, WIDE - LEFT - size.width, form.y + (24.0 - size.height) / 2.0);
        let then = self.on(then);
        form.listen_to(&date, move |from| if let Ok(date) = from.downcast::<NSDatePicker>() {
            then(date.dateValue().timeIntervalSince1970().clamp(0.0, f64::from(u32::MAX)) as u32 / 60 * 60);
        });
        form.add(&date);
        form.y += STEP;
        date
    }

    /// Puts everything on the page as the wish says it now.
    fn build(self: &Rc<Self>) {
        // What was typed last is still in the fields.
        self.told();
        self.page.clear();
        let (wish, mtm) = (self.wish.borrow().clone(), self.page.mtm());
        let mut form = Form::new(&self.page);
        if self.by_claude || wish.old.as_ref().is_some_and(|old| !old.series.is_empty()) {
            form.y += 4.0;
            form.say(if self.by_claude { CLAUDE } else { ONE }, form.wide());
        }
        form.column = COLUMN;
        form.part();
        let title = form.field("Title", &wish.title, "What is it about?", WIDE - LEFT, self.on(|plan, title: String| plan.wish.borrow_mut().title = title));

        form.part();
        self.date(&mut form, "Starts", wish.start, |plan, start| {
            // The end goes along, so that it stays as long as it is.
            let end = {
                let mut wish = plan.wish.borrow_mut();
                let start = if wish.whole_day { when::midnight(start, 0) } else { start };
                let long = wish.end.saturating_sub(wish.start);
                (wish.start, wish.end) = (start, if wish.whole_day { when::midnight(start + long + 7200, 0) } else { start + long });
                if wish.whole_day { wish.end - 1 } else { wish.end }
            };
            plan.ends.borrow().as_ref().inspect(|date| date.setDateValue(&NSDate::dateWithTimeIntervalSince1970(f64::from(end))));
            plan.invited();
        });
        let last = if wish.whole_day { wish.end.max(wish.start + 1) - 1 } else { wish.end };
        *self.ends.borrow_mut() = Some(self.date(&mut form, "Ends", last, |plan, end| {
            let whole = plan.wish.borrow().whole_day;
            plan.wish.borrow_mut().end = if whole { when::midnight(end, -1) } else { end };
            plan.invited();
        }));
        form.check("Whole day", wish.whole_day, self.on(|plan, on| {
            {
                let mut wish = plan.wish.borrow_mut();
                wish.whole_day = on;
                (wish.start, wish.end) = if on {
                    (when::midnight(wish.start, 0), when::midnight(wish.end.max(wish.start + 1) - 1, -1))
                } else {
                    let start = when::by_clock(wish.start, settings::with(|settings| settings.day_starts).into());
                    (start, start + 1800)
                };
            }
            // The switch is still at work in this click.
            let id = plan.id;
            DispatchQueue::main().exec_async(move || with(id, Plan::build));
        }));
        if wish.old.is_none() {
            let names: Vec<String> = Repeat::ALL.iter().map(|one| one.1.to_string()).collect();
            let now = Repeat::ALL.iter().position(|one| one.0 == wish.repeats).unwrap_or(0);
            form.choice("Repeats", &names, now, self.on(|plan, n: usize| plan.wish.borrow_mut().repeats = Repeat::ALL.get(n).map_or(Repeat::Never, |one| one.0)));
            if self.calendars.len() > 1 {
                let several = self.calendars.iter().any(|one| one.account != self.calendars[0].account);
                let names: Vec<String> = self.calendars.iter().map(|one| if several && !one.is_main { format!("{} ({})", one.name, one.account) } else if several { one.account.clone() } else { one.name.clone() }).collect();
                let now = self.calendars.iter().position(|one| one.id == wish.calendar && one.account == wish.account).unwrap_or(0);
                form.choice("Calendar", &names, now, self.on(|plan, n: usize| {
                    if let Some(one) = plan.calendars.get(n) {
                        let mut wish = plan.wish.borrow_mut();
                        (wish.account, wish.calendar) = (one.account.clone(), one.id.clone());
                    }
                    plan.invited();
                }));
            }
        }

        form.part();
        let x = form.before("Guests");
        let field = NSTokenField::initWithFrame(NSTokenField::alloc(mtm), rect(x, form.y, WIDE - LEFT - x, 50.0));
        field.setFont(Some(&NSFont::systemFontOfSize(13.0)));
        field.setPlaceholderString(Some(&NSString::from_str("Names or email addresses")));
        field.setAccessibilityLabel(Some(&NSString::from_str("Guests")));
        if let Some(cell) = field.cell() {
            cell.setWraps(true);
            cell.setScrollable(false);
        }
        // SAFETY: the hand lives as long as the window with this field, and a token field takes an array of strings.
        unsafe {
            field.setDelegate(Some(ProtocolObject::from_ref(&*self.hand)));
            field.setObjectValue(Some(&NSArray::from_retained_slice(&wish.guests.iter().map(|one| NSString::from_str(one)).collect::<Vec<_>>())));
        }
        form.add(&field);
        *self.guests.borrow_mut() = Some(field);
        form.y += 56.0;
        let can = NSTextField::wrappingLabelWithString(&NSString::from_str(""), mtm);
        can.setFont(Some(&NSFont::systemFontOfSize(12.0)));
        can.setTextColor(Some(&NSColor::secondaryLabelColor()));
        can.setFrame(rect(x, form.y, WIDE - LEFT - x, 48.0));
        form.add(&can);
        *self.can.borrow_mut() = Some(can);
        form.y += 56.0;
        form.check("Video call with Google Meet", wish.meets, self.on(|plan, on| plan.wish.borrow_mut().meets = on));

        form.part();
        form.field("Place", &wish.place, "A room or an address", WIDE - LEFT, self.on(|plan, place: String| plan.wish.borrow_mut().place = place));
        let x = form.before("Notes");
        let area = rect(x, form.y, WIDE - LEFT - x, 84.0);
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
        text.setDelegate(Some(ProtocolObject::from_ref(&*self.hand)));
        scroll.setDocumentView(Some(&text));
        form.add(&scroll);
        *self.about.borrow_mut() = Some(text);
        form.y += 92.0;
        form.done();

        let high = form.y;
        let plan = Rc::downgrade(self);
        let send = Button::new(mtm, rect(WIDE - LEFT + 16.0 - 190.0, high, 190.0, 32.0), None, "Save", "", Style::Full, false, move || if let Some(plan) = plan.upgrade() { plan.send() });
        let plan = Rc::downgrade(self);
        let cancel = Button::new(mtm, rect(LEFT - 16.0, high, 90.0, 32.0), None, "Cancel", "", Style::Framed, false, move || if let Some(plan) = plan.upgrade() { plan.leave() });
        form.add(&send);
        form.add(&cancel);
        *self.send.borrow_mut() = Some(send);
        let whole = NSSize::new(WIDE, high + FOOT);
        self.page.setFrameSize(whole);
        self.window.setContentSize(whole);
        self.name();
        self.invited();
        if wish.title.is_empty() {
            self.window.makeFirstResponder(Some(&title));
        }
    }

    /// Takes over what the person has typed.
    fn told(self: &Rc<Self>) {
        let (guests, about) = (self.guests.borrow().clone(), self.about.borrow().clone());
        let mut wish = self.wish.borrow_mut();
        guests.inspect(|field| wish.guests = line(field));
        about.inspect(|text| wish.about = text.string().to_string());
    }

    /// What the button does, in words.
    fn name(&self) {
        let wish = self.wish.borrow();
        let words = match (&wish.old, wish.guests.is_empty()) {
            (None, true) => "Add to Calendar",
            (None, false) => "Send Invite",
            (Some(_), true) => "Save",
            (Some(_), false) => "Save and Tell Guests",
        };
        self.send.borrow().as_ref().inspect(|send| send.says(words));
    }

    /// The guests or the time are others now, so somebody else may be able to come. Whoever types does not start this with each letter.
    fn invited(self: &Rc<Self>) {
        self.told();
        self.name();
        let (id, turn) = (self.id, self.turn.get() + 1);
        self.turn.set(turn);
        crate::later(500, move || with(id, |plan| if plan.turn.get() == turn { plan.look(turn) }));
    }

    fn look(self: &Rc<Self>, turn: u32) {
        let wish = self.wish.borrow().clone();
        self.says("");
        if wish.whole_day || wish.end <= wish.start {
            return;
        }
        let invited = wish.invited();
        if invited.is_empty() {
            return self.says(&self.clash(&wish));
        }
        let (id, account) = (self.id, wish.account.clone());
        planner::others(&account, invited.iter().map(|one| one.1.clone()).collect(), wish.start, wish.end, move |said| with(id, |plan| if plan.turn.get() == turn {
            let name = |address: &str| invited.iter().find(|one| one.1 == address).map_or(address, |one| if one.0.is_empty() { &one.1 } else { &one.0 }).to_string();
            let said: Vec<_> = said.into_iter().map(|(address, times)| (name(&address), times)).collect();
            plan.says(format!("{} {}", plan.clash(&wish), who_can(&said, wish.start, wish.end)).trim());
        }));
    }

    /// What the person has at this time themselves.
    fn clash(&self, wish: &Wish) -> String {
        let book = planner::book();
        let is_old = |id: &str| wish.old.as_ref().is_some_and(|old| old.id == id);
        let found = book.seen(wish.start, wish.end).into_iter().find(|(one, calendar)| calendar.may_write && one.is_busy() && !one.whole_day && one.end > wish.start && one.start < wish.end && !is_old(&one.id));
        found.map(|(one, _)| format!("You have \u{201c}{}\u{201d} at {}.", one.title, when::at(one.start))).unwrap_or_default()
    }

    fn says(&self, words: &str) {
        self.can.borrow().as_ref().inspect(|can| can.setStringValue(&NSString::from_str(words)));
    }

    /// Whom the typed letters can mean, without those who are invited already.
    fn suggest(&self, typed: &str) -> Retained<NSArray> {
        let people = self.people.get_or_init(|| {
            let mut people = People::default();
            with_mails(|mails| people = mails.people());
            people
        });
        let known: Vec<String> = self.wish.borrow().invited().into_iter().map(|(_, address)| address).collect();
        let known: Vec<&str> = known.iter().map(String::as_str).collect();
        let found: Vec<_> = people.suggest(typed, when::now(), &known, 8).iter().map(|one| NSString::from_str(&person(&one.name, &one.address))).collect();
        // SAFETY: an array of strings is an array of objects.
        unsafe { Retained::cast_unchecked(NSArray::from_retained_slice(&found)) }
    }

    fn close(&self) {
        self.window.orderOut(None);
        let gone = OPEN.with_borrow_mut(|open| open.iter().position(|plan| plan.id == self.id).map(|n| open.remove(n)));
        let before = GONE.replace(gone);
        drop(before);
    }

    /// The person wants to go without saving. What they have typed is not thrown away without a word.
    fn leave(self: &Rc<Self>) {
        self.told();
        if *self.wish.borrow() == self.first {
            return self.close();
        }
        let id = self.id;
        crate::ask("Close without saving?", "Nothing was sent, and what you changed here is lost.", &["Close".into()], move |_| with(id, |plan| plan.close()));
    }

    fn send(self: &Rc<Self>) {
        // What is still being typed among the guests becomes one of them.
        self.window.makeFirstResponder(Some(&self.page));
        self.told();
        let wish = self.wish.borrow().clone();
        if wish.old.is_some() && wish == self.first {
            return self.close();
        }
        if let Some(why) = wish.lacks() {
            return crate::ask("This is not ready yet", &why, &[], |_| {});
        }
        if wish.title.trim().is_empty() && !wish.guests.is_empty() {
            return crate::ask("This is not ready yet", "Your guests should know what it is about. Give it a title.", &[], |_| {});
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
