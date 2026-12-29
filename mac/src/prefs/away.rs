//! The page of the settings for being out of the office. Nothing on it goes to Google before the button at its end is pressed.
use engine::away::State;

use super::*;
use crate::away::{self, Wish};

thread_local! {
    /// What follows when another thing on the page changes, without building it again under the hands of the person.
    static PARTS: RefCell<Option<Parts>> = const { RefCell::new(None) };
}

struct Parts {
    text: objc2::rc::Weak<Editor>,
    last: Option<objc2::rc::Weak<NSDatePicker>>,
    /// Where something is on already, there is nothing to save or to discard at first.
    save: Option<[objc2::rc::Weak<Button>; 2]>,
}

/// Four ways, of which only a company has all.
const REACH: [(&str, bool, bool); 4] = [("Everybody", false, false), ("People in your contacts", true, false), ("People at your company", false, true), ("Your contacts at your company", true, true)];

/// An address that anybody can get says nothing about a company.
fn has_firm(address: &str) -> bool {
    !["gmail.com", "googlemail.com"].iter().any(|own| address.rsplit('@').next().is_some_and(|place| place.eq_ignore_ascii_case(own)))
}

/// A day is a day wherever the hands of the clock are, so the control gets its noon.
fn noon(day: u32) -> Retained<NSDate> {
    NSDate::dateWithTimeIntervalSince1970(f64::from(when::by_clock(day, 720)))
}

/// The first day moves the last one along, when it would come after it.
fn from_day(wish: &mut Wish, day: u32) {
    let was = wish.away.from.unwrap_or_else(|| when::midnight(when::now(), 0));
    if let Some(till) = wish.away.till && till <= day {
        let days = (till.saturating_sub(was) + 43_200) / 86_400;
        wish.away.till = Some(when::midnight(day, -(days.max(1) as i32)));
    }
    wish.away.from = Some(day);
}

/// The person changes something, and now there is something to save.
fn edit(address: &str, change: impl FnOnce(&mut Wish)) -> Option<String> {
    let words = away::wish(address, change);
    PARTS.with_borrow(|parts| if let Some([save, discard]) = parts.as_ref().and_then(|parts| parts.save.as_ref()) {
        save.load().inspect(|save| save.is_off(false));
        discard.load().inspect(|discard| discard.setHidden(false));
    });
    words
}

/// Puts what has followed onto the page.
fn follow(address: &str, words: Option<String>) {
    let till = away::of(address).wish.away.last_day();
    PARTS.with_borrow(|parts| if let Some(parts) = parts {
        if let (Some(words), Some(text)) = (words, parts.text.load()) {
            text.write(&rich::from_html(&words), &held);
        }
        if let (Some(day), Some(last)) = (till, parts.last.as_ref().and_then(|last| last.load())) {
            last.setDateValue(&noon(day));
        }
    });
}

/// A day at the end of its line.
fn day(form: &mut Form, words: &str, now: u32, then: impl Fn(u32) + 'static) -> Retained<NSDatePicker> {
    form.row();
    form.before(words);
    let date = NSDatePicker::initWithFrame(NSDatePicker::alloc(form.page.mtm()), rect(0.0, 0.0, 130.0, 26.0));
    date.setDatePickerStyle(NSDatePickerStyle::TextFieldAndStepper);
    date.setDatePickerElements(NSDatePickerElementFlags::YearMonthDay);
    date.setDateValue(&noon(now));
    date.setAccessibilityLabel(Some(&NSString::from_str(words)));
    date.sizeToFit();
    let size = date.frame().size;
    put(&date, WIDE - LEFT - size.width, form.y + (24.0 - size.height) / 2.0);
    form.listen_to(&date, move |from| if let Ok(date) = from.downcast::<NSDatePicker>() {
        then(when::midnight(date.dateValue().timeIntervalSince1970().max(0.0) as u32, 0));
    });
    form.add(&date);
    form.y += STEP;
    date
}

impl Prefs {
    pub(super) fn away(&self, form: &mut Form) {
        // The search builds this page too, out of sight, and that is no reason to ask Google.
        let seen = std::ptr::eq(form.page, &*self.page);
        form.say("Google answers for you while you are away, also when this Mac sleeps or is off. Whoever writes gets your answer once, and again if they write after four days. Spam and mailing lists get none.", form.wide());
        let all = crate::planner::accounts();
        let Some(address) = all.iter().find(|one| **one == *self.account.borrow()).or(all.first()).cloned() else {
            form.part();
            return nothing(form, "This works for accounts at Gmail and Google Workspace. Add one first.");
        };
        if seen {
            away::look_soon(&address);
        }
        let own = away::of(&address);
        form.part();
        if all.len() > 1 {
            let at = among(&all, &address);
            form.choice("Account", &all.clone(), at, move |n| with(|prefs| if let Some(one) = all.get(n) {
                prefs.account.replace(one.clone());
                again();
            }));
        }
        form.row();
        let Some(known) = own.known else {
            form.before(if own.trouble.is_some() { "Google has not said yet what is set" } else { "Asking Google\u{2026}" });
            if let Some(trouble) = own.trouble {
                press(form, WIDE - LEFT, form.y - 3.0, true, "Try Again", { let address = address.clone(); move || { away::look_again(&address); again(); } });
                form.y += 26.0;
                return form.say(&trouble.to_string(), form.wide() - 160.0);
            }
            form.y += STEP;
            return;
        };
        let is_on = matches!(known.state(when::now()), State::On(_) | State::Coming(_));
        form.before(&away::stands(&known));
        if is_on {
            press(form, WIDE - LEFT, form.y - 3.0, true, "Turn Off", { let address = address.clone(); move || away::turn_off(&address) }).is_off(own.busy);
        }
        form.y += STEP;

        let wish = own.wish;
        form.head("When");
        let first = wish.away.from.unwrap_or_else(|| when::midnight(when::now(), 0));
        day(form, "First day", first, { let address = address.clone(); move |day| follow(&address, edit(&address, |wish| from_day(wish, day))) });
        form.check("Ends by itself", wish.away.till.is_some(), { let address = address.clone(); move |on| {
            edit(&address, |wish| wish.away.till = on.then(|| when::midnight(wish.away.from.unwrap_or_else(when::now).max(when::midnight(when::now(), 0)), -7)));
            again();
        }});
        let last = wish.away.last_day().map(|last| day(form, "Last day", last, { let address = address.clone(); move |day| {
            let words = edit(&address, |wish| wish.away.till = Some(when::midnight(day, -1)));
            // Its own control has the day already, and somebody may still be typing in it.
            PARTS.with_borrow(|parts| if let (Some(words), Some(text)) = (words, parts.as_ref().and_then(|parts| parts.text.load())) { text.write(&rich::from_html(&words), &held) });
        }}));

        form.head("Your Answer");
        let ways: Vec<_> = REACH.into_iter().filter(|(_, _, firm)| !firm || wish.away.only_firm || has_firm(&address)).collect();
        let at = ways.iter().position(|(_, contacts, firm)| (*contacts, *firm) == (wish.away.only_contacts, wish.away.only_firm)).unwrap_or(0);
        let names: Vec<String> = ways.iter().map(|(name, ..)| name.to_string()).collect();
        form.choice("Goes to", &names, at, { let address = address.clone(); move |n| if let Some((_, contacts, firm)) = ways.get(n) {
            edit(&address, |wish| (wish.away.only_contacts, wish.away.only_firm) = (*contacts, *firm));
        }});
        form.row();
        form.column = 72.0;
        form.field("Subject", &wish.away.subject, "Optional", WIDE - LEFT, { let address = address.clone(); move |typed| _ = edit(&address, |wish| wish.away.subject = typed) });
        form.column = 0.0;
        form.row();
        let area = rect(LEFT, form.y, form.wide(), 130.0);
        form.paint(area, |pen, t, area| pen.border(area, 8.0, &t.line));
        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(form.page.mtm()), rect(LEFT + 12.0, form.y + 10.0, form.wide() - 24.0, 110.0));
        scroll.setHasVerticalScroller(true);
        scroll.setScrollerStyle(NSScrollerStyle::Overlay);
        scroll.setDrawsBackground(false);
        let editor = Editor::new(form.page.mtm(), rect(0.0, 0.0, form.wide() - 24.0, 110.0));
        editor.setMinSize(NSSize::new(0.0, 110.0));
        editor.setAccessibilityLabel(Some(ns_string!("Your answer while you are away")));
        scroll.setDocumentView(Some(&editor));
        form.add(&scroll);
        editor.write(&rich::from_html(&wish.away.html), &held);
        let weak = objc2::rc::Weak::from_retained(&editor);
        editor.ivars().changed.replace(Some(Box::new({ let (weak, address) = (weak.clone(), address.clone()); move || if let Some(editor) = weak.load() {
            let html = if editor.is_empty() { String::new() } else { rich::to_html(&editor.read()) };
            edit(&address, |wish| (wish.away.html, wish.worded) = (html, true));
        }})));
        editor.ivars().given.replace(Some(Box::new({ let weak = weak.clone(); move |given| match given {
            Given::Text(lines) => if let Some(editor) = weak.load() { editor.paste_in(&lines, &held) },
            Given::Picture(_) | Given::Files(_) => crate::toast::warn("This answer has words only. Pictures and files cannot go into it."),
        }})));
        form.y += 142.0;

        let words = match (is_on, own.busy) { (_, true) => "Asking Google\u{2026}", (true, _) => "Save Changes", _ => "Turn On" };
        let wide = themed(|t| t.side.width(words)).ceil() + 40.0;
        let turn = Button::new(form.page.mtm(), rect(WIDE - LEFT - wide, form.y, wide, 32.0), None, words, "", Style::Full, false, { let address = address.clone(); move || away::turn_on(&address) });
        turn.is_off(own.busy || is_on && !wish.touched);
        form.known(words, turn.frame());
        form.add(&turn);
        let mut save = None;
        if is_on {
            let discard = press(form, WIDE - LEFT - wide - 10.0, form.y + 1.0, true, "Discard Changes", move || away::drop_changes(&address));
            discard.setHidden(!wish.touched || own.busy);
            save = (!own.busy).then(|| [&turn, &discard].map(objc2::rc::Weak::from_retained));
        } else if !is_on && !wish.worded && !known.is_blank() {
            press(form, WIDE - LEFT - wide - 10.0, form.y + 1.0, true, "Use Last Message", move || away::take_last(&address));
        }
        form.y += 44.0;
        if seen {
            PARTS.set(Some(Parts { text: weak, last: last.as_ref().map(objc2::rc::Weak::from_retained), save }));
        }
    }
}

/// Something about it is known now. Whoever is filling in the page goes on with that.
pub fn away_is_known() {
    with(|prefs| if prefs.tab.get() == Tab::Away { again() });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_day_never_comes_before_the_first() {
        let day = |n: i32| when::midnight(1_800_000_000, -n);
        let mut wish = Wish::default();
        (wish.away.from, wish.away.till) = (Some(day(0)), Some(day(5)));
        from_day(&mut wish, day(3));
        assert_eq!((wish.away.from, wish.away.till), (Some(day(3)), Some(day(5))));
        // It is as long as before.
        from_day(&mut wish, day(20));
        assert_eq!((wish.away.from, wish.away.till), (Some(day(20)), Some(day(22))));
        wish.away.till = None;
        from_day(&mut wish, day(1));
        assert_eq!(wish.away.till, None);
    }

    #[test]
    fn only_a_company_has_colleagues() {
        assert!(has_firm("me@studio.example") && !has_firm("me@Gmail.com") && !has_firm("me@googlemail.com"));
    }
}
