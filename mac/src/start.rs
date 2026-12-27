//! What the panel of a helper shows before anything was asked: what could be asked, or what is still missing for it. And the card that says with which account it works.
use std::cell::RefCell;

use agent::Helper;
use agent::claude::{LEARN, SignIn};
use dispatch2::DispatchQueue;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2::rc::Retained;
use objc2_app_kit::{NSPopover, NSPopoverBehavior, NSView, NSViewController, NSWorkspace};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSRectEdge, NSSize, NSString, NSURL};

use crate::button::{Button, Pick, Style};
use crate::draw::{Color, Font, Pen, Theme, rect, themed};
use crate::forms::{Form, Page};
use crate::{claude, paper, settings, toast, with_window};

const LEFT: f64 = 16.0;
const ROW: f64 = 40.0;
/// The square behind the picture of a row.
const SQUARE: f64 = 28.0;
/// The card with the account.
const CARD: f64 = 296.0;

/// What the person asks most, whether it is about what is open, and when it is offered.
pub struct Usual {
    icon: Pick,
    pub name: &'static str,
    pub words: &'static str,
    pub needs_open: bool,
    is_offered: fn() -> bool,
}

pub const USUAL: [Usual; 7] = [
    Usual {
        icon: |i| &i.needs, name: "What needs me today?", words: "What needs me today? Go through my inbox, sort what waits for me, and tell me what to do first.", needs_open: false, is_offered: || true,
    },
    Usual {
        icon: |i| &i.waits, name: "Who hasn't replied?",
        words: "Who hasn't replied to me? Go through Follow Up, and sort out what is settled. For at most 5 where I really wait for something, write a short friendly nudge as a draft, unless there is a draft already. \
         Then tell me whom I wait for, for what and how long.",
        needs_open: false, is_offered: || true,
    },
    Usual { icon: |i| &i.signature, name: "Learn how I write", words: LEARN, needs_open: false, is_offered: || !crate::style::is_known() },
    Usual { icon: |i| &i.left, name: "Summarise this", words: "Summarise this conversation: what it is about, where it stands, and what is asked of me.", needs_open: true, is_offered: || true },
    Usual { icon: |i| &i.reply, name: "Draft a reply to this", words: "Draft a reply to this conversation, in the way I write.", needs_open: true, is_offered: || true },
    Usual {
        icon: |i| &i.snoozed, name: "Suggest times to meet",
        words: "Draft a reply to this conversation that suggests two or three times to meet when I am free. If the mail names days or a length, keep to those.",
        needs_open: true, is_offered: || settings::with(|settings| settings.sees_calendar),
    },
    Usual {
        icon: |i| &i.schedule, name: "Set up a meeting",
        words: "Prepare an invite with propose_invite for a meeting with the people of this conversation. Take the time that we agreed on. If there is none, take the next one in my hours \
         when I and they are free, from free_times with them as guests. Then tell me in a line which time you took and why.",
        needs_open: true, is_offered: || !crate::planner::book().calendars.is_empty(),
    },
];

/// How far it is with a helper.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum How {
    /// The person has not let it at their mail.
    Off,
    /// Its program is not on this Mac.
    Missing,
    SignedOut,
    Ready,
}

/// Lines under each other.
struct Lines<'a> {
    form: Form<'a>,
    y: f64,
    wide: f64,
}

impl Lines<'_> {
    fn say(&mut self, words: &str, font: fn(&Theme) -> &Font, color: fn(&Theme) -> &Color, step: f64) {
        let wide = (self.wide - 2.0 * LEFT).max(60.0);
        let lines = themed(|t| Pen::lines(font(t), words, wide)).max(1);
        let area = rect(LEFT, self.y, wide, step * lines as f64);
        self.form.known(words, area);
        let words = words.to_string();
        self.form.paint(area, move |pen, t, area| pen.paragraph(font(t), color(t), &words, area.origin.x, area.origin.y, step, area.size.width, lines));
        self.y += area.size.height;
    }

    fn title(&mut self, words: &str) {
        self.say(words, |t| &t.said, |t| &t.text, 21.0);
        self.y += 6.0;
    }

    fn note(&mut self, words: &str) {
        self.say(words, |t| &t.note, |t| &t.grey, 18.0);
        self.y += 10.0;
    }

    fn row(&mut self, icon: Pick, name: &'static str, act: impl Fn() + 'static) {
        let area = rect(LEFT - 8.0, self.y, self.wide - 2.0 * (LEFT - 8.0), ROW);
        self.form.hit(area, 10.0, act);
        self.form.known(name, rect(LEFT + SQUARE + 10.0, self.y, area.size.width - SQUARE - 26.0, ROW));
        self.form.paint(area, move |pen, t, area| {
            let square = rect(area.origin.x + 8.0, area.origin.y + (ROW - SQUARE) / 2.0, SQUARE, SQUARE);
            pen.round(square, 8.0, &t.selected);
            pen.icon(icon(&t.icons), square.origin.x + 6.0, square.origin.y + 6.0, SQUARE - 12.0, &t.accent);
            let x = square.origin.x + SQUARE + 10.0;
            pen.text(&t.side, &t.text, name, x, area.origin.y, ROW, area.origin.x + area.size.width - x - 8.0);
        });
        self.y += ROW;
    }

    fn button(&mut self, mtm: MainThreadMarker, words: &str, is_main: bool, act: fn()) {
        // What it does may take the page away on which it stands.
        let button = Button::new(mtm, rect(LEFT, self.y, self.wide - 2.0 * LEFT, 32.0), None, words, "", if is_main { Style::Full } else { Style::Framed }, false, move || DispatchQueue::main().exec_async(act));
        self.form.add(&button);
        self.y += 40.0;
    }
}

/// Puts on the page what fits now.
pub fn fill(page: &Page, wide: f64, helper: Helper, how: How) {
    let (mtm, name, (program, _)) = (page.mtm(), helper.name(), helper.program());
    page.clear();
    page.setFrameSize(NSSize::new(wide, page.frame().size.height));
    // The page is in the window with the mail, and Escape may not close that.
    page.on_escape(|| with_window(|w| _ = w.window.makeFirstResponder(Some(&w.list))));
    let mut lines = Lines { form: Form::new(page), y: 20.0, wide };
    match how {
        How::Ready => {
            lines.title("What can I do for you?");
            let mut about_open = None;
            for (n, usual) in USUAL.iter().enumerate().filter(|(_, usual)| (usual.is_offered)()) {
                if about_open != Some(usual.needs_open) {
                    lines.y += if about_open.is_none() { 6.0 } else { 14.0 };
                    lines.say(if usual.needs_open { "The open conversation" } else { "Your mail" }, |t| &t.tag, |t| &t.grey, 20.0);
                    about_open = Some(usual.needs_open);
                }
                lines.row(usual.icon, usual.name, move || claude::ask_usual(n));
            }
            lines.y += 14.0;
            lines.note(&format!("{name} can search and read your mail, tidy it up, write drafts and prepare invites. What it organises can be undone. What it reads goes to {}.", helper.maker()));
        }
        How::Off => {
            lines.title(&format!("{name} can help with your mail"));
            lines.note(&format!("If you turn this on, {name} can search and read your mail, archive, label, flag and snooze it, write drafts and prepare invites."));
            lines.note("It cannot send or delete, and what it organises can be undone.");
            lines.note(&format!("It works through {program} on this Mac, with your own account. What it reads goes to {}. You can turn it off again in Settings.", helper.maker()));
            lines.y += 6.0;
            lines.button(mtm, &format!("Turn On {name}"), true, claude::turn_on);
        }
        How::Missing => {
            lines.title(&format!("{program} is not on this Mac"));
            lines.note(&format!("This panel works through it, with your own {name} account. Install it and sign in once in Terminal. Then look again."));
            lines.y += 6.0;
            lines.button(mtm, &format!("Get {program}"), true, match helper { Helper::Claude => || open("https://claude.com/claude-code"), Helper::ChatGpt => || open("https://developers.openai.com/codex") });
            lines.button(mtm, "Look Again", false, claude::look_again);
        }
        How::SignedOut => {
            lines.title(&format!("Nobody is signed in to {program}"));
            lines.note(&format!("Open Terminal, paste the command, and sign in with your {name} account in the browser. Then look again."));
            lines.y += 6.0;
            lines.button(mtm, "Copy Command", true, match helper { Helper::Claude => || copy(Helper::Claude), Helper::ChatGpt => || copy(Helper::ChatGpt) });
            lines.button(mtm, "Look Again", false, claude::look_again);
        }
    }
    page.end(lines.y + 12.0);
}

fn open(address: &str) {
    if let Some(url) = NSURL::URLWithString(&NSString::from_str(address)) {
        NSWorkspace::sharedWorkspace().openURL(&url);
    }
}

fn copy(helper: Helper) {
    let (_, command) = helper.program();
    paper::keep(command);
    toast::show(&format!("Copied: {command}"), None, 5.0);
}

/// What stands under the name of a helper at the top: its model, whose it is, and the plan.
pub fn line(how: How, who: &SignIn, model: &str) -> String {
    let parts = match (how, who) {
        (How::Missing, _) => vec!["Not installed"],
        (How::SignedOut, _) => vec!["Not signed in"],
        (_, SignIn::Connected { method, email, plan, organisation }) => {
            // An own account has no organisation worth a word, and then the address says whose it is.
            let whose = [organisation, email, method].into_iter().find(|one| !one.is_empty()).map_or("", |one| one);
            vec![model, whose, plan]
        }
        _ => vec![if model.is_empty() { "Account" } else { model }],
    };
    parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" \u{b7} ")
}

thread_local! {
    /// The card stays until the next one, because its button may still be at work when it closes.
    static OPEN: RefCell<Option<Retained<NSPopover>>> = const { RefCell::new(None) };
}

/// With which account and which model this helper works, and how to change that.
pub fn account(area: CGRect, of: &NSView, helper: Helper, who: &SignIn, model: &str) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let ((program, command), name) = (helper.program(), helper.name());
    let page = Page::new(mtm, CARD);
    let mut lines = Lines { form: Form::new(&page), y: 16.0, wide: CARD };
    match who {
        SignIn::Connected { method, email, plan, organisation } => {
            lines.say(if email.is_empty() { method } else { email }, |t| &t.said, |t| &t.text, 20.0);
            let plan = if plan.is_empty() { String::new() } else { format!("{plan} plan") };
            let more: Vec<&str> = [organisation.as_str(), &plan].into_iter().filter(|one| !one.is_empty()).collect();
            if !more.is_empty() {
                lines.y += 2.0;
                lines.say(&more.join(", "), |t| &t.note, |t| &t.grey, 18.0);
            }
            if !email.is_empty() && !method.is_empty() {
                lines.say(&format!("Signed in with {method}"), |t| &t.note, |t| &t.grey, 18.0);
            }
        }
        SignIn::SignedOut => lines.say("Not signed in", |t| &t.said, |t| &t.text, 20.0),
        SignIn::Unknown => lines.say(&format!("{program} does not say who is signed in"), |t| &t.said, |t| &t.text, 20.0),
    }
    lines.y += 12.0;
    lines.say("Model", |t| &t.tag, |t| &t.grey, 18.0);
    lines.say(if model.is_empty() { "You see it here after the first answer" } else { model }, |t| &t.side, |t| &t.text, 18.0);
    lines.y += 12.0;
    lines.note(&format!(
        "Mailwoot asks {program} on this Mac, and this is the account there. It has nothing to do with your mail accounts. To use another one, run {command} in Terminal. What {name} reads goes to {}.",
        helper.maker(),
    ));
    lines.y += 2.0;
    lines.button(mtm, "Copy Command", false, match helper { Helper::Claude => || copy(Helper::Claude), Helper::ChatGpt => || copy(Helper::ChatGpt) });
    let high = lines.y + 8.0;
    page.setFrameSize(NSSize::new(CARD, high));
    page.on_escape(close);
    page.in_card();
    let keeper = NSViewController::new(mtm);
    keeper.setView(&page);
    let popover = NSPopover::new(mtm);
    popover.setBehavior(NSPopoverBehavior::Transient);
    popover.setContentSize(NSSize::new(CARD, high));
    popover.setContentViewController(Some(&keeper));
    popover.showRelativeToRect_ofView_preferredEdge(area, of, NSRectEdge::MaxY);
    OPEN.set(Some(popover));
}

pub fn close() {
    OPEN.with_borrow(|open| if let Some(open) = open { open.close() });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_with_whom_it_works() {
        let who = |organisation: &str, email: &str, plan: &str| SignIn::Connected { method: "claude.ai".into(), email: email.into(), plan: plan.into(), organisation: organisation.into() };
        assert_eq!(line(How::Ready, &who("Studio", "casey@example.invalid", "Team"), "Sonnet 5.5"), "Sonnet 5.5 \u{b7} Studio \u{b7} Team");
        assert_eq!(line(How::Ready, &who("", "casey@example.invalid", ""), ""), "casey@example.invalid");
        assert_eq!(line(How::Ready, &who("", "", ""), ""), "claude.ai");
        assert_eq!(line(How::SignedOut, &SignIn::SignedOut, "Sonnet 5.5"), "Not signed in");
        assert_eq!(line(How::Ready, &SignIn::Unknown, ""), "Account");
    }
}
