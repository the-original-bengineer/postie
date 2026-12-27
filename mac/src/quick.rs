//! What a right click in the calendar offers: what the person does most with an event, or with an hour that is free. Nothing here goes to anybody at once. An answer to a series
//! asks how many are meant, a mail opens to be read and sent, and whatever takes an event away asks before.
use std::cell::Cell;

use agenda::{Answer, Event, Wish, day};
use engine::face::place;
use engine::when;
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSControlStateValueOn, NSMenu, NSMenuItem, NSView};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSObject, NSObjectProtocol, NSString};

use crate::{brief, card, composer, header, paper, plan, planner, week, with_mails};

/// An hour is what most people block.
const BLOCK: u32 = 3_600;
const LEAST: u32 = 900;

type Act = Box<dyn Fn()>;

define_class!(
    /// Does what one line of a menu says.
    // SAFETY: NSObject has no conditions for subclasses.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PostieHand"]
    #[ivars = Act]
    struct Hand;

    impl Hand {
        #[unsafe(method(act:))]
        fn act(&self, _item: &NSMenuItem) {
            (self.ivars())();
        }
    }

    // SAFETY: the protocol has no extra conditions.
    unsafe impl NSObjectProtocol for Hand {}
);

struct Menu {
    menu: Retained<NSMenu>,
    /// A line comes before what is added next, if there is something on both sides of it.
    lined: Cell<bool>,
}

impl Menu {
    fn new(mtm: MainThreadMarker) -> Self {
        let menu = NSMenu::new(mtm);
        menu.setAutoenablesItems(false);
        Self { menu, lined: Cell::new(false) }
    }

    fn add(&self, words: &str, symbol: &str, act: impl Fn() + 'static) -> Retained<NSMenuItem> {
        let mtm = self.menu.mtm();
        if self.lined.take() && self.menu.numberOfItems() > 0 {
            self.menu.addItem(&NSMenuItem::separatorItem(mtm));
        }
        // SAFETY: the usual way to make an object. `act:` exists above, and the item holds the hand for as long as it can be chosen.
        let item = unsafe {
            let hand: Retained<Hand> = msg_send![super(Hand::alloc(mtm).set_ivars(Box::new(act))), init];
            let item = NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(words), Some(sel!(act:)), &NSString::new());
            item.setTarget(Some(&hand));
            item.setRepresentedObject(Some(&hand));
            item
        };
        item.setImage(header::symbol(symbol, words).as_deref());
        self.menu.addItem(&item);
        item
    }

    fn line(&self) {
        self.lined.set(true);
    }
}

/// Name and address of those whom mail about this event goes to.
fn others(event: &Event) -> Vec<(String, String)> {
    planner::named(event).others().filter(|guest| !guest.is_room).map(|guest| (guest.name.clone(), guest.address.clone())).collect()
}

/// Those of them whose mail says something about the event. With somebody from elsewhere in it the colleagues do not count, because their mail is about everything.
fn telling(event: &Event) -> Vec<String> {
    let mut firms = vec![];
    with_mails(|mails| firms.extend(mails.accounts.borrow().iter().filter_map(|own| place(&own.address))));
    let all: Vec<String> = others(event).into_iter().map(|one| one.1).collect();
    let apart: Vec<String> = all.iter().filter(|address| place(address).is_none_or(|firm| !firms.contains(&firm))).cloned().collect();
    if apart.is_empty() { all } else { apart }
}

/// "Pete", "Pete and Tez" or "All 6 Guests".
fn whom(event: &Event) -> String {
    let named = planner::named(event);
    let names: Vec<String> = named.others().filter(|guest| !guest.is_room).map(|guest| day::first(&day::called(guest)).to_string()).collect();
    match &*names {
        [one] => one.clone(),
        [one, two] => format!("{one} and {two}"),
        all => format!("All {} Guests", all.len()),
    }
}

/// Everything about it that somebody else needs, to paste anywhere.
fn details(event: &Event) -> String {
    [&*event.title, &*card::time(event), &*event.place, &*event.call].into_iter().filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\n")
}

/// For an event.
pub fn event(mtm: MainThreadMarker, event: &Event) -> Retained<NSMenu> {
    let (menu, book, now) = (Menu::new(mtm), planner::book(), when::now());
    let may_write = book.calendars.iter().find(|one| one.is(event)).is_some_and(|one| one.may_write);
    let own = || event.clone();
    if !event.call.is_empty() {
        let kind = day::place(event);
        if event.end > now {
            let one = own();
            menu.add(&format!("Join {}", if kind == "Video call" { "Video Call" } else { &kind }), "video", move || planner::join(&one));
        }
        let link = event.call.clone();
        menu.add("Copy Link to the Call", "link", move || paper::keep(&link));
    }
    if may_write && !event.is_mine && event.end > now && event.guests.iter().any(|guest| guest.is_me) {
        menu.line();
        for (words, symbol, said) in [("Going", "checkmark.circle", Answer::Yes), ("Maybe", "questionmark.circle", Answer::Maybe), ("Not Going", "xmark.circle", Answer::No)] {
            let one = own();
            let item = menu.add(words, symbol, move || if one.said != said { card::answer(&one, said) });
            if event.said == said {
                item.setState(NSControlStateValueOn);
            }
        }
    }
    if let Some((offer, others, name)) = crate::holds::beside(event) {
        menu.line();
        let one = own();
        menu.add(&format!("Invite {name} to This Time\u{2026}"), "person.badge.plus", move || crate::holds::invite(&one));
        menu.add(&if others > 0 { format!("Free All {} Times", others + 1) } else { "Free This Time".into() }, "calendar.badge.minus", move || crate::holds::free_all(offer, "The times are free again"));
    }
    let people = others(event);
    if !people.is_empty() {
        menu.line();
        let (whom, one) = (whom(event), own());
        menu.add(&format!("Email {whom}\u{2026}"), "envelope", move || {
            let to: Vec<String> = others(&one).iter().map(|(name, address)| engine::compose::person(name, address)).collect();
            composer::write_for(&one.account, &to.join(", "), &one.title, "");
        });
        let one = own();
        menu.add("Show Mail with Them", "magnifyingglass", move || {
            let all = telling(&one);
            crate::seek(&agent::brief::with(&all.iter().map(String::as_str).collect::<Vec<_>>()));
        });
        let one = own();
        if event.start <= now && !event.is_veiled && crate::recap::is_connected() {
            menu.add("Write Recap from Granola\u{2026}", "text.badge.checkmark", move || crate::recap::write(&one, vec![], String::new()));
        }
        let one = own();
        menu.add("Continue in Claude", "sparkles", move || brief::to_claude(&brief::meeting_of(&planner::named(&one)), None));
    }
    if may_write && event.may_change {
        menu.line();
        let one = own();
        menu.add("Change\u{2026}", "pencil", move || {
            card::close();
            plan::open(Wish::of(&one));
        });
        if !event.whole_day && event.end > now {
            let one = own();
            menu.add("Start 30 Minutes Later", "clock.arrow.circlepath", move || planner::shift(&one, one.start + 1_800, one.end + 1_800));
            let one = own();
            menu.add("Move to the Next Day", "arrow.right.to.line", move || {
                // The same hour by the clock, also in the night in which the clocks change.
                let start = when::by_clock(when::midnight(one.start, -1), when::minute(one.start));
                planner::shift(&one, start, start + (one.end - one.start));
            });
        }
        let one = own();
        // Its guests are asked only when the person saves it.
        menu.add("Duplicate\u{2026}", "plus.square.on.square", move || {
            card::close();
            plan::open(Wish { old: None, ..Wish::of(&one) });
        });
    }
    menu.line();
    let words = details(event);
    menu.add("Copy Details", "doc.on.doc", move || paper::keep(&words));
    if event.page.starts_with("https://") {
        let page = event.page.clone();
        menu.add("Open in Google Calendar", "arrow.up.right.square", move || _ = paper::open_page(&page));
    }
    if may_write {
        menu.line();
        let one = own();
        menu.add(if event.is_mine { "Delete\u{2026}" } else { "Remove\u{2026}" }, "trash", move || card::remove(&one));
    }
    menu.menu
}

/// For mail that was dropped on an hour: time to work on it, which only the person sees, or an invite to those who are on it, which opens first.
pub fn dropped(mtm: MainThreadMarker, wish: Wish, at: (CGRect, Retained<NSView>)) -> Retained<NSMenu> {
    let menu = Menu::new(mtm);
    let own = Wish { guests: vec![], ..wish.clone() };
    menu.add(&format!("Block {} \u{2013} {} for This", when::at(wish.start), when::at(wish.end)), "calendar.badge.clock", move || if let Some(wish) = plan::housed(own.clone()) { planner::note(wish) });
    let names: Vec<String> = wish.guests.iter().flat_map(|one| engine::people::addresses(one)).map(|(name, address)| day::first(if name.is_empty() { &address } else { &name }).to_string()).collect();
    if !names.is_empty() {
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        // What stands in the note is for the person alone.
        let wish = Wish { about: String::new(), meets: true, ..wish };
        menu.add(&format!("Invite {}\u{2026}", day::list(&names, 2)), "person.badge.plus", move || plan::begin_at(wish.clone(), (at.0, &at.1)));
    }
    menu.menu
}

/// For an hour with nothing in it, which begins `from` minutes after this midnight. `make` opens the card for something new there.
pub fn hour(mtm: MainThreadMarker, midnight: u32, from: u32, make: impl Fn() + 'static) -> Retained<NSMenu> {
    let (menu, book, now) = (Menu::new(mtm), planner::book(), when::now());
    let start = when::by_clock(midnight, from);
    menu.add(&format!("New Event at {}\u{2026}", when::at(start)), "calendar.badge.plus", make);
    // Up to what comes next, and not into another day.
    let last = (start + BLOCK).min(when::midnight(midnight, -1));
    let busy = book.busy(start, last);
    let end = busy.iter().flatten().map(|busy| busy.0).filter(|next| *next >= start).min().unwrap_or(last);
    let is_free = busy.is_some_and(|times| !times.iter().any(|(a, b)| *a <= start && *b > start));
    if is_free && end >= start + LEAST {
        menu.add(&format!("Block {} \u{2013} {} for Focus", when::at(start), when::at(end)), "moon", move || {
            // It has no guests, so nobody hears of it, and it goes again with Delete.
            if let Some(wish) = plan::housed(Wish { title: "Focus time".into(), start, end, ..Wish::default() }) {
                planner::note(wish);
            }
        });
    }
    menu.line();
    if week::is_shown() {
        if week::is_long() {
            menu.add("Show Only This Day", "calendar.day.timeline.left", move || week::only(midnight));
        } else {
            menu.add("Show the Whole Week", "calendar", || week::days(7));
        }
        if when::midnight(now, 0) != midnight {
            menu.add("Go to Today", "arrow.uturn.backward", move || week::go(when::now()));
        }
    } else {
        menu.add("Open the Calendar", "calendar", move || {
            week::open();
            week::go(midnight);
        });
    }
    menu.menu
}
