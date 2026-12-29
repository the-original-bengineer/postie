//! What stands at the foot of the sidebar until the person has dealt with it: mail that did not leave, a new version of Mailwoot, and
//! that Google answers for them because they are out of the office.
use std::cell::RefCell;

use engine::outbox::Unsent;
use objc2::rc::Retained;
use objc2::{MainThreadOnly, sel};
use objc2_app_kit::{NSLayoutConstraint, NSMenu, NSMenuItem, NSScrollView};
use objc2_foundation::{NSArray, NSString};

use crate::button::{Button, Style};
use crate::draw::rect;
use crate::{composer, shelf, switch, touch, update};

const HIGH: f64 = 32.0;
const EDGE: f64 = 10.0;
const GAP: f64 = 8.0;

/// The buttons from the lowest one up, each with what holds it over the edge.
type Held = [Option<(Retained<Button>, Retained<NSLayoutConstraint>)>; 3];
const UPDATE: usize = 0;
const UNSENT: usize = 1;
const AWAY: usize = 2;

pub struct Foot {
    /// The places, which give the buttons their room.
    places: Retained<NSScrollView>,
    held: RefCell<Held>,
    unsent: RefCell<Vec<Unsent>>,
    /// The account that is out of the office.
    absent: RefCell<String>,
}

impl Foot {
    pub fn new(places: Retained<NSScrollView>) -> Self {
        Self { places, held: RefCell::default(), unsent: RefCell::default(), absent: RefCell::default() }
    }

    /// A new version is ready.
    pub fn offer(&self, hint: &str) {
        if self.held.borrow()[UPDATE].is_none() {
            let button = Button::new(self.places.mtm(), rect(0.0, 0.0, 100.0, HIGH), None, update::RESTART, hint, Style::Full, false, update::restart);
            self.put(UPDATE, Some(button));
        }
    }

    /// Google answers for this account now, or with no words for nobody any more.
    pub fn away(&self, words: Option<String>, address: String) {
        self.absent.replace(address);
        let there = self.held.borrow()[AWAY].as_ref().map(|(button, _)| button.clone());
        match (words, there) {
            (Some(words), Some(button)) => button.says(&words),
            (Some(words), None) => {
                let button = Button::new(self.places.mtm(), rect(0.0, 0.0, 100.0, HIGH), Some((|icons| &icons.away, 15.0)), &words, "Google answers for you. Press to change it or to turn it off.", Style::Framed, false, || crate::with_window(|w| w.foot.show_away()));
                self.put(AWAY, Some(button));
            }
            (None, Some(_)) => self.put(AWAY, None),
            (None, None) => {}
        }
    }

    fn show_away(&self) {
        let (mut account, address) = (None, self.absent.borrow());
        crate::with_mails(|mails| account = mails.accounts.borrow().iter().find(|own| own.address == *address).map(|own| own.id));
        crate::prefs::open(crate::prefs::Tab::Away, account);
    }

    /// These mails should have left by now.
    pub fn unsent(&self, all: Vec<Unsent>) {
        if *self.unsent.borrow() == all {
            return;
        }
        let (words, stuck) = said(&all);
        let hint = match &*all {
            [one] => named(one),
            _ => String::new(),
        };
        let none = all.is_empty();
        self.unsent.replace(all);
        let there = self.held.borrow()[UNSENT].as_ref().map(|(button, _)| button.clone());
        // Its colour says which of both it is, so the other one is another button.
        if let Some(button) = there.filter(|button| !none && button.is_alarm() == stuck) {
            button.says(&words);
            button.setToolTip(Some(&NSString::from_str(&hint)));
            return;
        }
        let style = if stuck { Style::Alarm } else { Style::Framed };
        let icon: crate::button::Pick = if stuck { |icons| &icons.warning } else { |icons| &icons.sent };
        self.put(UNSENT, (!none).then(|| Button::new(self.places.mtm(), rect(0.0, 0.0, 100.0, HIGH), Some((icon, 15.0)), &words, &hint, style, false, || crate::with_window(|w| w.foot.press()))));
    }

    /// For the tour: what the button for unsent mail says.
    pub fn words(&self) -> Option<String> {
        self.held.borrow()[UNSENT].as_ref().map(|(button, _)| button.words().to_string())
    }

    /// One of them opens at once. Among several the person picks one.
    pub fn press(&self) {
        let mtm = self.places.mtm();
        let menu = NSMenu::new(mtm);
        match &**self.unsent.borrow() {
            [] => return,
            [_] => {}
            several => several.iter().enumerate().for_each(|(n, one)| {
                // SAFETY: the program answers to this message.
                let item = unsafe { NSMenuItem::initWithTitle_action_keyEquivalent(NSMenuItem::alloc(mtm), &NSString::from_str(&named(one)), Some(sel!(openUnsent:)), &NSString::new()) };
                item.setTag(n as isize);
                menu.addItem(&item);
            }),
        }
        if menu.numberOfItems() == 0 {
            return self.pick(0);
        }
        let button = self.held.borrow()[UNSENT].as_ref().map(|(button, _)| button.clone());
        button.inspect(|button| _ = menu.popUpMenuPositioningItem_atLocation_inView(None, button.foot(), Some(button)));
    }

    pub fn pick(&self, n: usize) {
        let one = self.unsent.borrow().get(n).cloned();
        one.inspect(composer::open_unsent);
    }

    /// Puts a button into its place, or takes away the one that is there.
    fn put(&self, slot: usize, button: Option<Retained<Button>>) {
        // SAFETY: the ground lives as long as what stands on it.
        let Some(ground) = (unsafe { self.places.superview() }) else { return };
        let was = self.held.borrow_mut()[slot].take();
        let new = button.map(|button| {
            // It goes with the edges, also when the sidebar was out of sight and without any width at this moment.
            button.setTranslatesAutoresizingMaskIntoConstraints(false);
            ground.addSubview(&button);
            let foot = button.bottomAnchor().constraintEqualToAnchor_constant(&ground.bottomAnchor(), -EDGE);
            NSLayoutConstraint::activateConstraints(&NSArray::from_retained_slice(&[
                button.leadingAnchor().constraintEqualToAnchor_constant(&ground.leadingAnchor(), EDGE),
                button.trailingAnchor().constraintEqualToAnchor_constant(&ground.trailingAnchor(), -EDGE),
                foot.clone(),
                button.heightAnchor().constraintEqualToConstant(HIGH),
            ]));
            if was.is_none() {
                touch::come(&button);
            }
            (button, foot)
        });
        match was {
            Some((button, _)) if new.is_some() => button.removeFromSuperview(),
            Some((button, _)) => touch::leave(button.into_super()),
            None => {}
        }
        self.held.borrow_mut()[slot] = new;
        let mut up = EDGE;
        for (_, foot) in self.held.borrow().iter().flatten() {
            foot.setConstant(-up);
            up += HIGH + GAP;
        }
        let used = if up == EDGE { 0.0 } else { up - GAP + EDGE };
        let room = ground.bounds().size;
        let free = rect(0.0, switch::HIGH, room.width, room.height - switch::HIGH - used);
        self.places.setFrame(free);
        shelf::fit(free);
    }
}

/// What the button says about them, and whether any of them needs the person.
fn said(all: &[Unsent]) -> (String, bool) {
    let count = |draft: bool| all.iter().filter(|one| one.stuck && one.draft == draft).count();
    let words = |n: usize, one: &str, many: &str, rest: &str| if n == 1 { format!("1 {one} {rest}") } else { format!("{n} {many} {rest}") };
    let uncertain = all.iter().filter(|one| one.uncertain).count();
    if uncertain > 0 {
        return (words(uncertain, "delivery", "deliveries", "unconfirmed"), true);
    }
    match (count(false), count(true)) {
        (0, 0) => (words(all.len(), "message", "messages", "waiting to send"), false),
        (0, drafts) => (words(drafts, "draft", "drafts", "not saved"), true),
        (mails, _) => (words(mails, "message", "messages", "not sent"), true),
    }
}

fn named(one: &Unsent) -> String {
    let (to, subject) = (if one.to.is_empty() { "Nobody yet" } else { &one.to }, if one.subject.is_empty() { "No Subject" } else { &one.subject });
    format!("{to}: {subject}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_needs_the_person_is_said_before_what_only_waits() {
        let one = |stuck, draft| Unsent { id: 1, account: 1, marker: String::new(), to: String::new(), subject: String::new(), stuck, draft, why: String::new(), uncertain: false };
        let says = |all: &[Unsent]| said(all);
        assert_eq!(says(&[Unsent { uncertain: true, ..one(true, false) }]), ("1 delivery unconfirmed".into(), true));
        assert_eq!(says(&[one(false, false)]), ("1 message waiting to send".into(), false));
        assert_eq!(says(&[one(false, false), one(false, false)]), ("2 messages waiting to send".into(), false));
        assert_eq!(says(&[one(true, false), one(false, false)]), ("1 message not sent".into(), true));
        assert_eq!(says(&[one(true, true), one(false, false)]), ("1 draft not saved".into(), true));
        assert_eq!(says(&[one(true, true), one(true, false), one(true, false)]), ("2 messages not sent".into(), true));
        assert_eq!(named(&one(true, false)), "Nobody yet: No Subject");
    }
}
