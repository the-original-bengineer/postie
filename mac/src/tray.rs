//! The icon in the menu bar and its menu, which are there while there is no window as well. What stands in them at which moment is decided in `agent::menu`. Here it becomes a menu of macOS, put together when
//! somebody opens it.
use std::cell::{Cell, RefCell};
use std::mem::ManuallyDrop;
use std::time::{Duration, Instant};

use agenda::Event;
use agent::calls::{self, watch};
use agent::menu::{self, Act, Beside, Moment, Near, Part, Taping};
use dispatch2::DispatchQueue;
use engine::when;
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSColor, NSEventModifierFlags as Held, NSFont, NSFontWeightRegular, NSImage, NSImageSymbolConfiguration, NSMenu, NSMenuDelegate, NSMenuItem, NSMenuItemBadge, NSStatusBar, NSStatusItem, NSVariableStatusItemLength};
use objc2_foundation::NSString;

use crate::brief::dir;
use crate::keys::{self, KEYS, What};
use crate::recorder::{self, Offer, Stage};
use crate::side::{self, Side};
use crate::{bring, deed, header, hotkey, hover, needs, planner, settings, tell, week, with_mails};

/// The keys that begin and end a recording, also from another app (`hotkey`).
pub const RECORD: &str = "ctrl+opt+cmd+r";
/// Two presses that come this close together are one: the menu and the key that works everywhere can both hear it.
const TWICE: Duration = Duration::from_millis(500);
/// So many looks at the clock pass before the engine is asked again who waits for the person. One comes each half minute, and new mail asks at once.
const LOOKS: u32 = 10;

define_class!(
    /// Fills the menu and does what its lines say.
    // SAFETY: NSObject may be subclassed, and nothing of it is overridden.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PostieTray"]
    #[ivars = RefCell<Vec<Act>>]
    struct Tray;

    // SAFETY: it has no demands beyond those of NSObject.
    unsafe impl NSObjectProtocol for Tray {}

    // SAFETY: the method has the signature that AppKit calls.
    unsafe impl NSMenuDelegate for Tray {
        #[unsafe(method(menuNeedsUpdate:))]
        fn fill(&self, menu: &NSMenu) {
            self.lay(menu);
            needs::want();
        }
    }

    impl Tray {
        #[unsafe(method(chosen:))]
        fn chosen(&self, item: &NSMenuItem) {
            let act = self.ivars().borrow().get(item.tag() as usize).cloned();
            // It can take the icon away, and this menu with it.
            act.into_iter().for_each(|act| DispatchQueue::main().exec_async(move || run(act)));
        }

        #[unsafe(method(tellSomebody:))]
        fn tell_somebody(&self, _item: &NSMenuItem) {
            // The menu has to be gone, or it would keep the keyboard.
            DispatchQueue::main().exec_async(tell::open);
        }

        /// Opens the panel, and never closes it as its key does.
        #[unsafe(method(askClaude:))]
        fn ask_claude(&self, _item: &NSMenuItem) {
            bring();
            side::set(Some(Side::Claude));
        }
    }
);

/// What the menu bar shows now. It is only set again when it is something else.
#[derive(Clone, Debug, Default, PartialEq)]
struct Shown {
    symbol: &'static str,
    is_red: bool,
    about: String,
    words: String,
}

#[derive(Default)]
struct State {
    icon: Option<(Retained<NSStatusItem>, Retained<Tray>)>,
    shown: Shown,
}

thread_local! {
    /// Never let go of when the program ends. Its window would close then, and tell parts of the app that are gone already.
    static STATE: RefCell<ManuallyDrop<State>> = RefCell::default();
    static UNREAD: Cell<u32> = const { Cell::new(0) };
    /// The call that ended last, until the person has opened it.
    static LAST: Cell<Option<u32>> = const { Cell::new(None) };
}

/// There is so much unread mail now, so somebody else may wait for the person.
pub fn count(unread: u32) {
    if UNREAD.replace(unread) != unread || STATE.with_borrow(|state| state.icon.is_none()) {
        needs::want();
        renew();
    }
}

/// Half a minute has passed.
pub fn tick() {
    thread_local! { static TICKS: Cell<u32> = const { Cell::new(0) } }
    if TICKS.replace(TICKS.get().wrapping_add(1)).is_multiple_of(LOOKS) {
        needs::want();
    }
    renew();
}

/// This call is over.
pub fn ended(call: u32) {
    LAST.set(Some(call));
}

/// The person looks at this call. While its summary is being written it stays in the menu, or nobody would hear that it is ready.
pub fn opened(call: u32) {
    if LAST.get() == Some(call) && recorder::doing(call).is_none() {
        LAST.set(None);
    }
}

/// Begins to record, or ends that.
pub fn turn() {
    thread_local! { static LAST: Cell<Option<Instant>> = const { Cell::new(None) } }
    if LAST.get().is_some_and(|last| last.elapsed() < TWICE) {
        return;
    }
    LAST.set(Some(Instant::now()));
    if recorder::is_on() { recorder::end() } else { recorder::begin() }
}

/// After anything that the icon tells about. While a call is recorded this comes ten times a second.
pub fn renew() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let mut has_accounts = false;
    with_mails(|mails| has_accounts = !mails.accounts.borrow().is_empty());
    // While a call is recorded the icon is there in any case. Without it nobody could bring the bar back.
    if !has_accounts || !(settings::with(|settings| settings.menu_bar_icon) || recorder::is_on()) {
        if let Some((icon, _)) = STATE.with_borrow_mut(|state| state.icon.take()) {
            NSStatusBar::systemStatusBar().removeStatusItem(&icon);
        }
        return;
    }
    let shown = shown();
    let there = STATE.with_borrow(|state| state.icon.as_ref().map(|(icon, _)| icon.clone()));
    if there.is_some() && STATE.with_borrow(|state| state.shown == shown) {
        return;
    }
    let icon = there.unwrap_or_else(|| {
        let (icon, tray) = make(mtm);
        STATE.with_borrow_mut(|state| state.icon = Some((icon.clone(), tray)));
        icon
    });
    if let Some(button) = icon.button(mtm) {
        button.setImage(if shown.is_red { red(shown.symbol, &shown.about) } else { header::symbol(shown.symbol, &shown.about) }.as_deref());
        button.setTitle(&NSString::from_str(&if shown.words.is_empty() { String::new() } else { format!(" {}", shown.words) }));
    }
    STATE.with_borrow_mut(|state| state.shown = shown);
}

fn make(mtm: MainThreadMarker) -> (Retained<NSStatusItem>, Retained<Tray>) {
    let icon = NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
    // SAFETY: the usual way to make an object.
    let tray: Retained<Tray> = unsafe { msg_send![super(Tray::alloc(mtm).set_ivars(RefCell::default())), init] };
    let menu = NSMenu::new(mtm);
    menu.setDelegate(Some(ProtocolObject::from_ref(&*tray)));
    icon.setMenu(Some(&menu));
    if let Some(button) = icon.button(mtm) {
        // Figures that are all as wide as each other, or everything beside the icon would move each second.
        // SAFETY: a plain number that AppKit exports.
        button.setFont(Some(&NSFont::monospacedDigitSystemFontOfSize_weight(NSFont::menuBarFontOfSize(0.0).pointSize(), unsafe { NSFontWeightRegular })));
    }
    (icon, tray)
}

fn shown() -> Shown {
    let now = when::now();
    if let Some((stage, seconds)) = recorder::with(|now| (now.stage, now.seconds)).filter(|_| recorder::is_on()) {
        let rests = stage == Stage::Rests;
        let (symbol, about) = if rests { ("pause.circle.fill", "Mailwoot, the recording is paused") } else { ("record.circle.fill", "Mailwoot records a call") };
        return Shown { symbol, is_red: true, about: about.into(), words: Beside::default().words(Some(seconds), &[], 0, now) };
    }
    let today = needs::waits(now).0.len();
    let beside = settings::with(|settings| Beside::read(&settings.menu_bar_beside));
    let (symbol, about) = match today {
        0 => ("envelope", "Mailwoot".into()),
        1 => ("envelope.badge", "Mailwoot, 1 person needs you today".into()),
        many => ("envelope.badge", format!("Mailwoot, {many} people need you today")),
    };
    Shown { symbol, is_red: false, about, words: beside.words(None, &later_today(now), today, now) }
}

/// What begins until midnight, and shortly after it when that is near.
fn later_today(now: u32) -> Vec<Event> {
    planner::book().next(now, when::midnight(now, -1).max(now + 1_800)).into_iter().cloned().collect()
}

/// A symbol in the red of a recording. The menu bar would draw any other one in its own colour.
fn red(name: &str, says: &str) -> Option<Retained<NSImage>> {
    let image = header::symbol(name, says)?.imageWithSymbolConfiguration(&NSImageSymbolConfiguration::configurationWithHierarchicalColor(&NSColor::systemRedColor()))?;
    image.setTemplate(false);
    Some(image)
}

/// The meeting to which a recording would belong now, and what can be done about it.
fn near(now: u32) -> Option<(Event, Near)> {
    let event = watch::meeting(&planner::book().events, now)?.clone();
    let near = match recorder::offer(&event) { Offer::Here => Near::Here, Offer::Join => Near::Join, Offer::Nothing | Offer::Runs => Near::Room };
    Some((event, near))
}

/// The last call, and how far it is.
fn last(now: u32) -> Option<(u32, String, String)> {
    let call = LAST.get().filter(|id| !crate::calls::is_hidden(*id) && !crate::calls::is_gone(*id)).and_then(|id| calls::of(&dir(), id))?;
    let says = match recorder::doing(call.id) {
        Some(doing) => doing,
        None if !call.summary.is_empty() && call.offers_recap(now) => "The summary and recap email are ready",
        None if !call.summary.is_empty() => "The summary is ready",
        None if !call.lines.is_empty() => "The transcript is ready",
        None => "The recording is ready",
    };
    Some((call.id, call.title, says.into()))
}

fn parts() -> Vec<Part> {
    let now = when::now();
    let taping = recorder::with(|now| Taping { title: now.call.title.clone(), rests: now.stage == Stage::Rests, is_away: hover::is_away() }).filter(|_| recorder::is_on());
    if taping.is_some() {
        return menu::parts(&Moment { now, taping, ..Moment::default() });
    }
    let (near, events) = (near(now).map(|(event, near)| (planner::named(&event), near)), later_today(now).iter().map(planner::named).collect::<Vec<_>>());
    let (today, total) = needs::waits(now);
    menu::parts(&Moment { now, taping, last: last(now), near: near.as_ref().map(|(event, near)| (event, *near)), app: recorder::app(), events: &events, today, total })
}

fn run(act: Act) {
    let near = || near(when::now()).map(|near| near.0);
    match act {
        Act::Record | Act::Stop => turn(),
        Act::Here => match near() { Some(event) => recorder::here(&event), None => recorder::begin() },
        Act::Join(records) => _ = near().inspect(|event| recorder::join(event, records)),
        Act::Rest => recorder::rest(),
        Act::Bar => hover::hide(!hover::is_away()),
        Act::Call(id) => {
            bring();
            crate::calls::open(id);
        }
        Act::Meeting(start, title) => {
            bring();
            week::open();
            week::point(start, title);
        }
        Act::Mail(mail) => needs::come_to(Some(mail)),
        Act::Needs => needs::come_to(None),
    }
}

impl Tray {
    fn lay(&self, menu: &NSMenu) {
        let mtm = self.mtm();
        menu.removeAllItems();
        let (parts, mut acts) = (parts(), vec![]);
        for part in parts {
            if menu.numberOfItems() > 0 {
                menu.addItem(&NSMenuItem::separatorItem(mtm));
            }
            if !part.head.is_empty() {
                menu.addItem(&NSMenuItem::sectionHeaderWithTitle(&NSString::from_str(&part.head), mtm));
            }
            for line in part.lines {
                let item = item(mtm, &line.title, sel!(chosen:));
                // SAFETY: this object lives as long as the menu, and has this method.
                unsafe { item.setTarget(Some(self)) };
                item.setTag(acts.len() as isize);
                if !line.about.is_empty() {
                    let about = NSString::from_str(&line.about);
                    // macOS has the second line since 14.4.
                    if item.respondsToSelector(sel!(setSubtitle:)) { item.setSubtitle(Some(&about)) } else { item.setToolTip(Some(&about)) }
                }
                if !line.badge.is_empty() {
                    item.setBadge(Some(&NSMenuItemBadge::initWithString(NSMenuItemBadge::alloc(), &NSString::from_str(&line.badge))));
                }
                if matches!(line.act, Act::Record | Act::Here | Act::Join(true)) {
                    item.setImage(red("record.circle.fill", "").as_deref());
                }
                if matches!(line.act, Act::Record | Act::Here | Act::Stop) && settings::with(|settings| settings.record_key) {
                    keys::show(&item, RECORD.into());
                }
                acts.push(line.act);
                menu.addItem(&item);
            }
        }
        self.ivars().replace(acts);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        for (title, what, symbol) in [("New Message", What::New, "square.and.pencil"), ("New Event", What::Event, "calendar.badge.plus"), ("Search\u{2026}", What::Search, "text.magnifyingglass"), ("Ask Claude\u{2026}", What::Claude, "sparkles")] {
            let Some(n) = KEYS.iter().position(|key| key.what == what) else { continue };
            let item = item(mtm, title, if what == What::Claude { sel!(askClaude:) } else { sel!(command:) });
            if what == What::Claude {
                // SAFETY: as above.
                unsafe { item.setTarget(Some(self)) };
            }
            item.setTag(n as isize);
            keys::show(&item, KEYS[n].keys());
            deed::picture(&item, symbol);
            menu.addItem(&item);
        }
        let tells = item(mtm, "Tell Somebody\u{2026}", sel!(tellSomebody:));
        // SAFETY: as above.
        unsafe { tells.setTarget(Some(self)) };
        if let Some(keys) = hotkey::tell_key() {
            tells.setKeyEquivalent(&NSString::from_str(if keys.ends_with("space") { " " } else { keys.rsplit('+').next().unwrap_or_default() }));
            let held = [("ctrl", Held::Control), ("opt", Held::Option), ("shift", Held::Shift), ("cmd", Held::Command)];
            tells.setKeyEquivalentModifierMask(held.iter().filter(|one| keys.contains(one.0)).fold(Held::empty(), |all, one| all | one.1));
        }
        deed::picture(&tells, "mic");
        menu.addItem(&tells);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        for (title, action, keys) in [("Open Mailwoot", sel!(messageViewer:), ""), ("Settings\u{2026}", sel!(showSettings:), "cmd+,"), ("Quit Mailwoot", sel!(terminate:), "cmd+q")] {
            let item = item(mtm, title, action);
            keys::show(&item, keys.into());
            menu.addItem(&item);
        }
    }
}

/// Without a target the delegate of the app, or the app itself, has the method.
fn item(mtm: MainThreadMarker, title: &str, action: Sel) -> Retained<NSMenuItem> {
    // SAFETY: whoever is asked has every one of these methods.
    unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(title), Some(action), &NSString::new()) }
}
