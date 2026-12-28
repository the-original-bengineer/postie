//! What the panel of a helper shows before anything was asked: what could be asked, and for an open mail the answers that one press begins, or what is still missing for it. The card for a draft that it has written. And the
//! card that says with which account it works. Nothing goes anywhere before the person presses a button.
use std::cell::RefCell;

use agenda::day;
use agent::Helper;
use agent::claude::{EFFORTS, LEARN, SignIn, Taste};
use dispatch2::DispatchQueue;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2::rc::Retained;
use objc2_app_kit::{NSPopover, NSPopoverBehavior, NSView, NSViewController, NSWorkspace};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSRectEdge, NSSize, NSString, NSURL};

use crate::button::{Button, Pick, Style};
use crate::composer::{self, Start};
use crate::draw::{Color, Font, Pen, Theme, rect, rgba, themed};
use crate::forms::{Form, Page};
use crate::mails::Opened;
use crate::{agents, brief, calls, claude, faces, paper, settings, toast, with_mails, with_window};

const LEFT: f64 = 16.0;
/// The card with the account.
const CARD: f64 = 316.0;
/// So many models can be chosen there. Older ones are left out.
const MODELS: usize = 5;
/// The cards of the page: how far they are from its edges, how round they are, and the air inside.
const SIDE: f64 = 14.0;
const ROUND: f64 = 18.0;
const PAD: f64 = 14.0;
const FACE: f64 = 34.0;
/// A button on a card, and one that asks something.
const PILL: f64 = 30.0;
const CHIP: f64 = 32.0;

/// What the person asks most, whether it is about what is open, and when it is offered.
pub struct Usual {
    icon: Pick,
    pub name: &'static str,
    pub words: &'static str,
    pub needs_open: bool,
    is_offered: fn() -> bool,
}

pub const USUAL: [Usual; 9] = [
    Usual {
        icon: |i| &i.needs, name: "What needs me today?", words: "What needs me today? Go through my inbox, sort what waits for me, and tell me what to do first.", needs_open: false, is_offered: || true,
    },
    Usual {
        icon: |i| &i.waits, name: "Who hasn't replied?",
        words: "Who hasn't replied to me? Go through Follow Up, and sort out what is settled. For at most 5 where I really wait for something, write a short friendly nudge as a draft, unless there is a draft already. \
         Then tell me whom I wait for, for what and how long.",
        needs_open: false, is_offered: || true,
    },
    Usual {
        icon: |i| &i.record, name: "What came out of my calls?",
        words: "What came out of my calls of the last 7 days? For each call tell me in a line or two what was settled and what is still open, with the moment at which it was said. Then list what I still have to do, the most urgent first.",
        needs_open: false, is_offered: calls::are_there,
    },
    Usual { icon: |i| &i.signature, name: "Learn how I write", words: LEARN, needs_open: false, is_offered: || !crate::style::is_known() },
    Usual { icon: |i| &i.left, name: "Summarise", words: "Summarise this conversation: what it is about, where it stands, and what is asked of me.", needs_open: true, is_offered: || true },
    Usual { icon: |i| &i.reply, name: "Draft a reply", words: "Draft a reply to this conversation, in the way I write.", needs_open: true, is_offered: || true },
    Usual {
        icon: |i| &i.search, name: "What did we agree before?",
        words: "What did I agree with the people of this conversation before? Search my mail with them for what was settled about the same matter: dates, prices, who does what. Tell me in a few lines, each with the mail that says so, and what is still open.",
        needs_open: true, is_offered: || true,
    },
    Usual {
        icon: |i| &i.snoozed, name: "Offer times to meet",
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

/// The answers that one press begins: the name of the button, and what the helper is asked.
const ANSWERS: [(&str, &str); 3] = [
    ("Say yes", "Write an answer to this conversation as a draft, short and in the way I write, that says yes to what they ask. Where it needs something that only I know, leave a gap in square brackets."),
    ("Say no", "Write an answer to this conversation as a draft, short and in the way I write, that says no to what they ask. Be kind, leave the door open, and invent no reason. Where one is needed, leave a gap in square brackets."),
    ("Offer other times", "Write an answer to this conversation as a draft, in the way I write, that offers two or three other times when I am free. If the mail names days or a length, keep to those."),
];
const NUDGE: &str = "Write a short friendly nudge in this conversation as a draft, in the way I write: two or three sentences that name what is open, without blame.";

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

/// What the page is about right now.
#[derive(Clone, Default, PartialEq)]
struct Home {
    /// The conversation that is open.
    open: Option<Opened>,
    /// The recorded call that is open, with its title.
    call: Option<(u32, String)>,
}

thread_local! {
    static HOME: RefCell<Home> = RefCell::default();
}

/// Changes what is known, and says whether that was a change.
fn learn(change: impl FnOnce(&mut Home)) -> bool {
    HOME.with_borrow_mut(|home| {
        let before = home.clone();
        change(home);
        *home != before
    })
}

/// Looks which conversation is open now. Says whether that is another one than before.
pub fn turned() -> bool {
    let (before, mut open) = (agents::before(), None);
    let call = calls::seen().filter(|call| before.call == Some(call.0));
    if let Some(mail) = before.open {
        with_mails(|mails| open = mails.opened(mail));
    }
    learn(|home| (home.open, home.call) = (open, call))
}

/// What the helper sees when it is asked now: a picture and a few words.
pub fn about() -> (Pick, String) {
    HOME.with_borrow(|home| -> (Pick, String) {
        match (&home.open, &home.call) {
            (Some(open), _) => (|i| &i.email, format!("{}: {}", day::first(&open.name), open.subject)),
            (None, Some((_, title))) => (|i| &i.record, title.clone()),
            (None, None) => (|i| &i.inbox, "Your mail".into()),
        }
    })
}

/// Lines and cards under each other.
struct Lines<'a> {
    form: Form<'a>,
    y: f64,
    wide: f64,
}

type Act = Box<dyn Fn()>;

impl Lines<'_> {
    fn say(&mut self, words: &str, font: fn(&Theme) -> &Font, color: fn(&Theme) -> &Color, step: f64) {
        let wide = (self.wide - 2.0 * LEFT).max(60.0);
        self.y += self.block(words, font, color, (LEFT, self.y, wide), step, usize::MAX);
    }

    /// Words over as many lines as they need, at most so many. Gives how high they are.
    fn block(&self, words: &str, font: fn(&Theme) -> &Font, color: fn(&Theme) -> &Color, (x, y, wide): (f64, f64, f64), step: f64, most: usize) -> f64 {
        let lines = themed(|t| Pen::lines(font(t), words, wide)).clamp(1, most);
        let area = rect(x, y, wide, step * lines as f64);
        self.form.known(words, area);
        let words = words.to_string();
        self.form.paint(area, move |pen, t, area| pen.paragraph(font(t), color(t), &words, area.origin.x, area.origin.y, step, area.size.width, lines));
        area.size.height
    }

    fn title(&mut self, words: &str) {
        self.say(words, |t| &t.said, |t| &t.text, 21.0);
        self.y += 6.0;
    }

    fn note(&mut self, words: &str) {
        self.say(words, |t| &t.note, |t| &t.grey, 18.0);
        self.y += 10.0;
    }

    fn button(&mut self, mtm: MainThreadMarker, words: &str, is_main: bool, act: fn()) {
        // What it does may take the page away on which it stands.
        let button = Button::new(mtm, rect(LEFT, self.y, self.wide - 2.0 * LEFT, 32.0), None, words, "", if is_main { Style::Full } else { Style::Framed }, false, move || DispatchQueue::main().exec_async(act));
        self.form.add(&button);
        self.y += 40.0;
    }

    /// A model that can be chosen, with what it is good for. The one that is has a tick.
    fn model(&mut self, name: &str, about: &str, is_on: bool, helper: Helper, id: &str, effort: &str) {
        let area = rect(LEFT - 8.0, self.y, self.wide - 2.0 * (LEFT - 8.0), 40.0);
        self.form.known(name, area);
        let new = Taste { model: id.into(), effort: effort.into() };
        self.form.hit(area, 10.0, move || {
            let new = new.clone();
            later(move || claude::choose(helper, new));
        });
        let (name, about) = (name.to_string(), about.to_string());
        self.form.paint(area, move |pen, t, area| {
            let (x, y, wide) = (area.origin.x + 8.0, area.origin.y, area.size.width - 44.0);
            pen.text(if is_on { &t.chosen } else { &t.side }, &t.text, &name, x, y + 4.0, 17.0, wide);
            pen.text(&t.time, &t.grey, &about, x, y + 20.0, 16.0, wide);
            if is_on {
                pen.icon(&t.icons.check, area.origin.x + area.size.width - 25.0, y + 12.0, 16.0, &t.accent);
            }
        });
        self.y += 41.0;
    }

    /// The ground of a card from here on, so high. What stands on it is put there afterwards.
    fn ground(&self, high: f64) {
        self.form.paint(rect(SIDE, self.y, self.wide - 2.0 * SIDE, high), |pen, t, area| {
            if t.dark {
                pen.round(area, ROUND, &rgba(0xffffff, 0.085));
                pen.border(area, ROUND, &rgba(0xffffff, 0.09));
            } else {
                pen.shadowed(2.0, 11.0, &rgba(0x2a1f48, 0.11), || pen.round(area, ROUND, &rgba(0xffffff, 0.94)));
            }
        });
    }

    fn face(&self, x: f64, y: f64, letter: &str, address: &str, trusted: Option<bool>, colors: (u32, u32), ringed: bool) {
        let (letter, address) = (letter.to_string(), address.to_string());
        self.form.paint(rect(x, y, FACE, FACE), move |pen, t, area| {
            if ringed {
                pen.disc(rect(area.origin.x - 2.0, area.origin.y - 2.0, area.size.width + 4.0, area.size.height + 4.0), if t.dark { &t.white } else { &t.on_accent });
            }
            match trusted.map_or_else(|| faces::guest(&address), |trusted| faces::among(&address, trusted)) {
                Some(face) => pen.face(&face, area, &t.line),
                None => {
                    pen.gradient(area, colors.0, (colors.1, 1.0), true, false, 1.0);
                    pen.text(&t.answer, &t.on_accent, &letter, area.origin.x + (area.size.width - t.answer.width(&letter)) / 2.0, area.origin.y, area.size.height, area.size.width);
                }
            }
        });
    }

    /// Buttons beside each other from here on, and in the next line where there is no room. Gives how high they are.
    fn pills(&self, all: Vec<(String, bool, Act)>, (x, y, room): (f64, f64, f64)) -> f64 {
        let (mut left, mut top) = (x, y);
        for (words, is_main, act) in all {
            let wide = (themed(|t| t.chosen.width(&words)).ceil() + 26.0).min(room);
            if left > x && left + wide > x + room {
                (left, top) = (x, top + PILL + 7.0);
            }
            let area = rect(left, top, wide, PILL);
            self.form.known(&words, area);
            self.form.press(area, PILL / 2.0, act);
            self.form.paint(area, move |pen, t, area| {
                pen.round(area, PILL / 2.0, if is_main { &t.accent } else { &t.selected });
                let long = t.chosen.width(&words).min(area.size.width - 16.0);
                pen.text(&t.chosen, if is_main { &t.on_accent } else { &t.accent }, &words, area.origin.x + (area.size.width - long) / 2.0, area.origin.y, PILL, area.size.width - 16.0);
            });
            left += wide + 7.0;
        }
        top + PILL - y
    }

    /// How high these buttons will be.
    fn rows(&self, all: &[(String, bool, Act)], room: f64) -> f64 {
        let (mut left, mut high) = (0.0, PILL);
        for (words, ..) in all {
            let wide = (themed(|t| t.chosen.width(words)).ceil() + 26.0).min(room);
            if left > 0.0 && left + wide > room {
                (left, high) = (0.0, high + PILL + 7.0);
            }
            left += wide + 7.0;
        }
        high
    }

    /// A small word over what belongs together.
    fn label(&mut self, words: &str) {
        self.form.page.part(words);
        self.y += 8.0;
        self.block(words, |t| &t.tag, |t| &t.grey, (SIDE + 4.0, self.y, self.wide - 2.0 * SIDE), 16.0, 1);
        self.y += 23.0;
    }

    /// The usual questions about what is open, or the others.
    fn chips(&mut self, needs_open: bool) {
        let (room, mut left) = (self.wide - 2.0 * SIDE, SIDE);
        for (n, usual) in USUAL.iter().enumerate().filter(|(_, usual)| usual.needs_open == needs_open && (usual.is_offered)()) {
            self.form.page.part(usual.name);
            let wide = (themed(|t| t.side.width(usual.name)).ceil() + 43.0).min(room);
            if left > SIDE && left + wide > SIDE + room {
                (left, self.y) = (SIDE, self.y + CHIP + 7.0);
            }
            let area = rect(left, self.y, wide, CHIP);
            self.form.known(usual.name, area);
            self.form.press(area, CHIP / 2.0, move || claude::ask_usual(n));
            let (icon, name) = (usual.icon, usual.name);
            self.form.paint(area, move |pen, t, area| {
                pen.round(area, CHIP / 2.0, &rgba(0xffffff, if t.dark { 0.06 } else { 0.75 }));
                pen.border(area, CHIP / 2.0, &t.line);
                pen.icon(icon(&t.icons), area.origin.x + 12.0, area.origin.y + 9.0, 14.0, &t.accent);
                pen.text(&t.side, &t.text, name, area.origin.x + 31.0, area.origin.y, CHIP, area.size.width - 40.0);
            });
            left += wide + 7.0;
        }
        self.y += CHIP + 10.0;
    }

    /// A conversation is open: what it says last, and the answers that one press begins.
    fn open(&mut self, open: &Opened) {
        self.form.page.part("open");
        let (x, inner) = (SIDE + PAD, self.wide - 2.0 * (SIDE + PAD));
        let (left, room) = (x + FACE + 11.0, inner - FACE - 11.0);
        let words = open.words.split_whitespace().collect::<Vec<_>>().join(" ");
        let who = if open.mine { format!("You wrote last, to {}", day::first(&open.name)) } else { day::first(&open.name).to_string() };
        let about = [who, if open.count > 1 { format!("{} mails", open.count) } else { String::new() }, brief::said_at(open.date)].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", ");
        let ask = |(name, words): (&'static str, &'static str), is_main: bool| -> (String, bool, Act) { (name.into(), is_main, Box::new(move || claude::ask_as(name, words))) };
        let sees = settings::with(|settings| settings.sees_calendar);
        let pills: Vec<(String, bool, Act)> = match open.draft {
            Some(draft) => vec![("Open the draft".into(), true, Box::new(move || composer::open(Start::Draft(draft))))],
            None if open.mine => vec![ask(("Write a nudge", NUDGE), true)],
            None if open.may => ANSWERS.iter().enumerate().filter(|(n, _)| *n < 2 || sees).map(|(n, one)| ask(*one, n == 0)).collect(),
            None => vec![],
        };
        let count = |font: fn(&Theme) -> &Font, words: &str, wide: f64, most: usize| themed(|t| Pen::lines(font(t), words, wide)).clamp(1, most) as f64;
        let head = 19.0 * count(|t| &t.chosen, &open.subject, room, 2) + 17.0;
        let said = if words.is_empty() { 0.0 } else { 10.0 + 18.0 * count(|t| &t.side, &words, inner, 3) };
        let rows = if pills.is_empty() { 0.0 } else { 13.0 + self.rows(&pills, inner) };
        let high = 2.0 * PAD + head.max(FACE) + said + rows;
        self.ground(high);
        let y = self.y + PAD;
        self.face(x, y + (head.max(FACE) - FACE) / 2.0, &open.letter, &open.address, Some(open.trusted), open.colors, false);
        self.block(&open.subject, |t| &t.chosen, |t| &t.text, (left, y, room), 19.0, 2);
        self.block(&about, |t| &t.time, |t| &t.grey, (left, y + head - 17.0, room), 17.0, 1);
        let y = y + head.max(FACE);
        if !words.is_empty() {
            self.block(&words, |t| &t.side, |t| &t.text, (x, y + 10.0, inner), 18.0, 3);
        }
        if !pills.is_empty() {
            self.pills(pills, (x, y + said + 13.0, inner));
        }
        self.y += high + 10.0;
    }
}

/// What a click does may take the page away on which it was.
fn later(act: impl FnOnce() + Send + 'static) {
    DispatchQueue::main().exec_async(act);
}

/// Puts on the page what fits now, and leaves so much room under it.
pub fn fill(page: &Page, wide: f64, helper: Helper, how: How, free: f64) {
    let (mtm, name, (program, _)) = (page.mtm(), helper.name(), helper.program());
    page.clear();
    page.setFrameSize(NSSize::new(wide, page.frame().size.height));
    // The page is in the window with the mail, and Escape may not close that.
    page.on_escape(|| with_window(|w| _ = w.window.makeFirstResponder(Some(&w.list))));
    let mut lines = Lines { form: Form::new(page), y: 16.0, wide };
    match how {
        How::Ready => {
            let home = HOME.with_borrow(Clone::clone);
            match &home.open {
                Some(open) => {
                    lines.open(open);
                    lines.label("With this mail");
                    lines.chips(true);
                    lines.label("Your mail");
                }
                None => {
                    // How the day stands is on the brief, and not here a second time.
                    page.part("ask");
                    lines.title("Ask about your mail");
                }
            }
            lines.chips(false);
            page.part("note");
            lines.y += 6.0;
            lines.note(&format!("{name} can read, tidy up and draft. Only you can send. It reads nothing before you ask, and then it goes to {}.", helper.maker()));
        }
        How::Off => {
            lines.title(&format!("{name} can help with your mail"));
            lines.note(&format!("If you turn this on, {name} can search and read your mail and what was said in your recorded calls, archive, label, flag and snooze mail, write drafts and prepare invites."));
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
    page.end(lines.y + free);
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
    static OPEN: RefCell<Option<(Retained<NSPopover>, Retained<Page>, Helper)>> = const { RefCell::new(None) };
}

/// Which model answers, how hard it thinks, and with which account all that works.
pub fn account(area: CGRect, of: &NSView, helper: Helper) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let page = Page::new(mtm, CARD);
    let high = fill_account(&page, helper);
    let keeper = NSViewController::new(mtm);
    keeper.setView(&page);
    let popover = NSPopover::new(mtm);
    popover.setBehavior(NSPopoverBehavior::Transient);
    popover.setContentSize(NSSize::new(CARD, high));
    popover.setContentViewController(Some(&keeper));
    popover.showRelativeToRect_ofView_preferredEdge(area, of, NSRectEdge::MaxY);
    OPEN.set(Some((popover, page, helper)));
}

/// Something on the card is another one now, if it is open.
pub fn account_again() {
    let open = OPEN.with_borrow(Clone::clone);
    if let Some((popover, page, helper)) = open.filter(|(popover, ..)| popover.isShown()) {
        popover.setContentSize(NSSize::new(CARD, fill_account(&page, helper)));
    }
}

/// Trial only: a click where these words stand on the card, if they do, and what it says.
pub fn choose(words: &str) -> String {
    OPEN.with_borrow(Clone::clone).map(|(_, page, _)| {
        page.choose(words);
        page.words()
    }).unwrap_or_default()
}

fn fill_account(page: &Page, helper: Helper) -> f64 {
    let (mtm, (program, command), name) = (page.mtm(), helper.program(), helper.name());
    let ((who, answered, models), taste) = (claude::known(helper), claude::taste(helper));
    page.clear();
    page.on_escape(close);
    page.in_card();
    let mut lines = Lines { form: Form::new(page), y: 14.0, wide: CARD };
    lines.say("Model", |t| &t.tag, |t| &t.grey, 18.0);
    lines.y += 2.0;
    match &models {
        None => lines.note(&format!("Asking {program} which ones you have\u{2026}")),
        Some(all) if all.is_empty() => lines.note(&format!("{program} did not say which ones you have. It takes the best one by itself.")),
        Some(all) => {
            let chosen = all.iter().find(|one| one.id == taste.model);
            let by_itself = match (chosen, helper, all.first()) {
                (None, ..) if !answered.is_empty() => format!("Now {answered}"),
                (_, Helper::ChatGpt, Some(best)) => format!("The newest one, now {}", best.name),
                _ => format!("What {program} takes for your plan"),
            };
            lines.model("Automatic", &by_itself, chosen.is_none(), helper, "", &taste.effort);
            // Codex lists the older ones between the others, and says so in the first word about them. The chosen one is always there.
            let (old, new): (Vec<_>, Vec<_>) = all.iter().partition(|one| one.about.starts_with("Legacy") || one.about.starts_with("Previous"));
            for (_, one) in new.into_iter().chain(old).enumerate().filter(|(n, one)| *n < MODELS || chosen == Some(*one)) {
                let effort = if one.efforts.contains(&taste.effort) { &*taste.effort } else { "" };
                lines.model(&one.name, &one.about, chosen == Some(one), helper, &one.id, effort);
            }
            let can: Vec<&str> = match chosen.or(all.first()) { Some(one) => one.efforts.iter().map(|one| &**one).collect(), None => vec![] };
            if !can.is_empty() {
                lines.y += 10.0;
                lines.say("How hard it thinks", |t| &t.tag, |t| &t.grey, 18.0);
                lines.y += 5.0;
                let pills = [("", "Automatic")].into_iter().chain(EFFORTS.into_iter().filter(|(id, _)| can.contains(id))).map(|(id, words)| -> (String, bool, Act) {
                    let model = taste.model.clone();
                    (words.into(), taste.effort == id, Box::new(move || {
                        let new = Taste { model: model.clone(), effort: id.into() };
                        later(move || claude::choose(helper, new));
                    }))
                }).collect();
                lines.y += lines.pills(pills, (LEFT, lines.y, CARD - 2.0 * LEFT)) + 8.0;
                lines.note("More thinking makes better answers. It takes longer and uses more of your plan.");
            }
        }
    }
    lines.y += 4.0;
    lines.form.paint(rect(LEFT, lines.y, CARD - 2.0 * LEFT, 1.0), |pen, t, area| pen.fill(area, &t.line));
    lines.y += 13.0;
    match &who {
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
    lines.y += 8.0;
    lines.note(&format!("This is the account of {program} on this Mac. To use another one, run {command} in Terminal. What {name} reads goes to {}.", helper.maker()));
    lines.y += 2.0;
    lines.button(mtm, "Copy Command", false, match helper { Helper::Claude => || copy(Helper::Claude), Helper::ChatGpt => || copy(Helper::ChatGpt) });
    let high = lines.y + 8.0;
    page.setFrameSize(NSSize::new(CARD, high));
    page.setNeedsDisplay(true);
    high
}

pub fn close() {
    OPEN.with_borrow(|open| if let Some((open, ..)) = open { open.close() });
}

/// The card for a draft that the helper has written: whom it goes to, what it says, and what can be done with it. Gives how high it is.
pub fn draft(page: &Page, wide: f64, marker: &str) -> f64 {
    let (mut mail, mut to, mut subject, mut words) = (None, Default::default(), String::new(), String::new());
    with_mails(|mails| if let Some(draft) = mails.marked(marker) {
        mail = Some(draft);
        (to, subject) = mails.drafted(draft).unwrap_or_default();
        words = mails.written(draft);
    });
    page.clear();
    page.setFrameSize(NSSize::new(wide, page.frame().size.height));
    let mut lines = Lines { form: Form::new(page), y: 8.0, wide };
    page.part("draft");
    let (x, inner) = (SIDE + PAD, wide - 2.0 * (SIDE + PAD));
    let Some(draft) = mail else {
        lines.ground(46.0);
        lines.block("This draft is not here any more.", |t| &t.side, |t| &t.grey, (x, lines.y, inner), 46.0, 1);
        page.end(66.0);
        return 66.0;
    };
    let (name, address): (String, String) = to;
    let (letter, colors) = engine::names::picture(&name, &address);
    let title = if address.is_empty() { "Nobody yet".into() } else { format!("To {}", if name.is_empty() { &address } else { &name }) };
    // Each paragraph by itself, and only as much as fits a card.
    let mut left = 12;
    let mut all: Vec<(String, usize)> = vec![];
    for one in words.lines().map(str::trim).filter(|one| !one.is_empty()) {
        if left == 0 {
            break;
        }
        let count = themed(|t| Pen::lines(&t.side, one, inner)).clamp(1, left);
        left -= count;
        all.push((one.into(), count));
    }
    let said: f64 = all.iter().map(|one| 18.0 * one.1 as f64 + 6.0).sum();
    let own = marker.to_string();
    let open = move || {
        let mut there = None;
        with_mails(|mails| there = mails.marked(&own));
        match there {
            Some(draft) => composer::open(Start::Draft(draft)),
            None => toast::show("This draft is not here any more", None, 5.0),
        }
    };
    let again = |name: &'static str, how: &str| -> (String, bool, Act) {
        let sent = format!("Make draft #{draft} {how}, with change_draft. Keep what it says, and the way I write.");
        (name.into(), false, Box::new(move || claude::ask_as(&format!("Make it {}", name.to_lowercase()), &sent)))
    };
    let pills: Vec<(String, bool, Act)> = vec![("Open and send".into(), true, Box::new(open)), again("Shorter", "shorter"), again("Warmer", "warmer and more personal")];
    let high = 2.0 * PAD + FACE + 10.0 + said + 6.0 + lines.rows(&pills, inner);
    lines.ground(high);
    let y = lines.y + PAD;
    lines.face(x, y, &letter, &address, None, colors, false);
    lines.block(&title, |t| &t.chosen, |t| &t.text, (x + FACE + 11.0, y, inner - FACE - 11.0), 18.0, 1);
    lines.block(&subject, |t| &t.time, |t| &t.grey, (x + FACE + 11.0, y + 18.0, inner - FACE - 11.0), 16.0, 1);
    let mut at = y + FACE + 10.0;
    for (words, count) in &all {
        lines.block(words, |t| &t.side, |t| &t.text, (x, at, inner), 18.0, *count);
        at += 18.0 * *count as f64 + 6.0;
    }
    lines.pills(pills, (x, at + 6.0, inner));
    lines.y += high + 12.0;
    page.end(lines.y);
    lines.y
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
