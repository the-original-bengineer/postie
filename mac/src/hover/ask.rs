//! The lower part of the window beside a call: what is being said, and under it a line in which the person asks about it. The answer comes in the place of the words, from Claude or ChatGPT, whoever is let in.
//! Nobody in the call hears or sees that something was asked. `agent::calls::live` says what goes along and what the helper may look at.
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use agent::calls::live::{self, Asked, USUAL};
use agent::claude::{Goal, Question, Said, Stop, doing};
use agent::{Helper, Reach};
use dispatch2::DispatchQueue;
use engine::when;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObjectProtocol, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSAccessibility, NSFont, NSScrollView, NSTextDelegate, NSTextInputClient, NSTextView, NSTextViewDelegate};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSMutableAttributedString, NSObject, NSPoint, NSRange, NSSize, NSString};

use super::{LEFT, WIDE, notes, soon, turn_notes};
use crate::answer::{self as voice, Who};
use crate::calls::page::{Ink, capsule, capsule_wide, ink, line, link, looks, segments, width};
use crate::draw::{rect, rgba};
use crate::forms::{Form, Page};
use crate::spark::{self, Light, Play};
use crate::{agents, claude, prefs, recorder, toast};

/// The line over the words, and under them the questions to press with the line to type in.
pub const HEAD: f64 = 44.0;
pub const FOOT: f64 = 108.0;
const CHIP: f64 = 30.0;
const BOX: f64 = 44.0;
const ROUND: f64 = 15.0;
const INNER: f64 = WIDE - 2.0 * LEFT;
const HINT: &str = "Ask about this call";
/// What is being said right now needs so many milliseconds until it is here as words. The question waits for that.
const HEARS: u64 = 900;
/// Nobody waits longer for an answer in the middle of a call.
const PATIENCE: u64 = 2 * 60_000;

#[derive(Default)]
struct State {
    talk: Vec<Asked>,
    typed: String,
    /// The number of the question that is being answered. What comes for an older one is dropped.
    number: u64,
    stop: Option<Stop>,
    /// What the helper does right now, and since when it is at it.
    doing: Option<(Play, String, Instant)>,
    /// So much of the answer was said before it looked something up. It goes once more is said, because that was no answer yet.
    before: usize,
    /// The answers are shown, and not what is being said.
    sees: bool,
    /// The last answer is among the notes.
    is_added: bool,
    /// The person has pressed on a time in an answer, so what was said then is shown.
    moment: Option<f32>,
    is_due: bool,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
    static ASKED: Cell<u64> = const { Cell::new(0) };
}

define_class!(
    /// Hears that a link in an answer was pressed.
    // SAFETY: NSObject has no conditions for subclasses.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PostieAskLinks"]
    #[ivars = ()]
    pub struct Links;

    // SAFETY: the protocol has no extra conditions.
    unsafe impl NSObjectProtocol for Links {}

    // SAFETY: the protocol has no extra conditions.
    unsafe impl NSTextDelegate for Links {}

    // SAFETY: the method has the signature that AppKit calls.
    unsafe impl NSTextViewDelegate for Links {
        /// Nothing but our own links is followed, so no answer can lead out of this app.
        #[unsafe(method(textView:clickedOnLink:atIndex:))]
        fn clicked(&self, _view: &NSTextView, link: &AnyObject, _at: usize) -> bool {
            if let Some(goal) = link.downcast_ref::<NSString>().and_then(|link| Goal::read(link.to_string().strip_prefix('#')?)) {
                // The view is still at work in this click.
                DispatchQueue::main().exec_async(move || go_to(goal));
            }
            true
        }
    }
);

/// Shared, so that a view can go while one of its own buttons is still at work.
pub type Part = Rc<Lower>;

/// The views of this part. They go with the window, and what was asked stays until the call is over.
pub struct Lower {
    head: Retained<Page>,
    foot: Retained<Page>,
    pub scroll: Retained<NSScrollView>,
    pub said: Retained<Page>,
    answers: Retained<NSScrollView>,
    text: Retained<NSTextView>,
    ring: Retained<Light>,
    /// Where the answers were put last. Whoever has scrolled since then stays where they are.
    top: Cell<f64>,
    /// A text view does not keep the one that it tells.
    _links: Retained<Links>,
}

impl Lower {
    /// Puts it on the page of the window, from this height to its foot.
    pub fn new(mtm: MainThreadMarker, page: &Page, below: f64, high: f64) -> Self {
        let bare = |area: CGRect| {
            let one = Page::new(mtm, WIDE);
            one.bare();
            one.eager();
            one.on_escape(soon(escape));
            one.setFrame(area);
            one
        };
        let (head, foot, said) = (bare(rect(0.0, below, WIDE, HEAD)), bare(rect(0.0, high - FOOT, WIDE, FOOT)), bare(rect(0.0, 0.0, WIDE, 10.0)));
        let middle = rect(0.0, below + HEAD, WIDE, (high - FOOT - below - HEAD - 6.0).max(20.0));
        let (scroll, answers) = (super::scroller(mtm, middle), super::scroller(mtm, middle));
        scroll.setDocumentView(Some(&said));
        let text = NSTextView::initWithFrame(NSTextView::alloc(mtm), rect(0.0, 0.0, WIDE, middle.size.height));
        text.setEditable(false);
        text.setDrawsBackground(false);
        // A text view keeps five points free at both sides.
        text.setTextContainerInset(NSSize::new(LEFT - 5.0, 2.0));
        text.setAccessibilityLabel(Some(&NSString::from_str("Answers")));
        // SAFETY: the usual way to make an object.
        let links: Retained<Links> = unsafe { msg_send![super(Links::alloc(mtm).set_ivars(())), init] };
        text.setDelegate(Some(ProtocolObject::from_ref(&*links)));
        voice::prepare(&text);
        answers.setDocumentView(Some(&text));
        page.addSubview(&scroll);
        page.addSubview(&answers);
        page.addSubview(&head);
        page.addSubview(&foot);
        Self { head, foot, scroll, said, answers, text, ring: Light::ring(mtm, ROUND + 2.0), top: Cell::new(0.0), _links: links }
    }

    pub fn halt(&self) {
        [&self.head, &self.foot, &self.said].iter().for_each(|page| page.halt());
    }
}

pub fn is_working() -> bool {
    STATE.with_borrow(|state| state.stop.is_some())
}

/// The second in the call that the person wants to see, instead of the newest words.
pub fn moment() -> Option<f32> {
    STATE.with_borrow(|state| state.moment)
}

/// The call is over, or another one begins. What was asked about it goes, except for what the person has put into their notes.
pub fn end() {
    revoke();
    STATE.take();
}

/// Nobody is let in any more, so nobody answers.
pub fn revoke() {
    if is_working() {
        stop();
    }
    lay();
}

/// Lays out what stands around the words, because something else can be done now.
pub fn lay() {
    let Some(lower) = notes(|notes| notes.lower.clone()) else { return };
    let (sees, has_asked, works, is_added, moment, typed) = STATE.with_borrow(|state| (state.sees, !state.talk.is_empty(), state.stop.is_some(), state.is_added, state.moment, state.typed.clone()));
    lower.answers.setHidden(!sees);
    lower.scroll.setHidden(sees);

    let page = &lower.head;
    page.clear();
    let form = Form::new(page);
    if has_asked {
        let names = ["Being said", "Answers"];
        let widths = names.map(|name| width(|l| &l.chip, name) + 24.0);
        segments(&form, LEFT - 3.0, 8.0, 24.0, &widths, &names, usize::from(sees), true, |n| see(n == 1));
    } else {
        line(&form, |l| &l.tag, Ink::Soft, "What\u{2019}s being said", rect(LEFT, 14.0, 200.0, 16.0));
    }
    let right = |words: &str, act: fn()| _ = link(&form, WIDE - LEFT + 8.0 - width(|l| &l.plain, words) - 16.0, 9.0, words, act);
    let has_answer = STATE.with_borrow(|state| state.talk.last().is_some_and(|one| !one.answer.trim().is_empty()));
    if sees && !works && has_answer {
        if is_added {
            let wide = width(|l| &l.plain, "In your notes");
            line(&form, |l| &l.plain, Ink::Grey, "In your notes", rect(WIDE - LEFT - wide, 9.0, wide + 2.0, 28.0));
        } else {
            right("Add to notes", add);
        }
    } else if !sees && moment.is_some() {
        right("Latest", || { STATE.with_borrow_mut(|state| state.moment = None); lay(); super::said(); super::to_foot(); });
    }
    page.end(HEAD);

    let page = &lower.foot;
    page.halt();
    page.clear();
    let form = Form::new(page);
    if recorder::writer().is_none() {
        lower.ring.setAlphaValue(0.0);
        line(&form, |l| &l.plain, Ink::Grey, "Let Claude or ChatGPT answer questions here.", rect(LEFT, 4.0, INNER, CHIP));
        let wide = capsule_wide("Open Settings", 16.0, None);
        capsule(&form, rect(LEFT, CHIP + 12.0, wide, 36.0), None, "Open Settings", true, || { crate::bring(); prefs::open(prefs::Tab::Agents, None); });
        return page.end(FOOT);
    }
    let wide = USUAL.map(|(name, _)| width(|l| &l.chip, name));
    // They share the line, each with as much air as the others.
    let air = ((INNER - 2.0 * 6.0 - wide.iter().sum::<f64>()) / 3.0).max(8.0);
    let mut x = LEFT;
    for (n, (name, _)) in USUAL.into_iter().enumerate() {
        let area = rect(x, 4.0, wide[n] + air, CHIP);
        if !works {
            form.press(area, CHIP / 2.0, move || DispatchQueue::main().exec_async(move || ask(USUAL[n].0, USUAL[n].1)));
        }
        form.known(name, area);
        form.paint(area, move |pen, t, area| pen.faint(if works { 0.4 } else { 1.0 }, || {
            pen.round(area, CHIP / 2.0, &rgba(0xffffff, if t.dark { 0.08 } else { 1.0 }));
            pen.border(area, CHIP / 2.0, &ink(t, Ink::Own(0xd3d8e1, 0x4a4b50)));
            looks(|l| _ = pen.text(&l.chip, &t.accent, name, area.origin.x + air / 2.0, area.origin.y, CHIP, area.size.width));
        }));
        x += wide[n] + air + 6.0;
    }
    let y = 4.0 + CHIP + 10.0;
    form.paint(rect(LEFT, y, INNER, BOX), |pen, t, area| {
        pen.round(area, ROUND, &rgba(0xffffff, if t.dark { 0.1 } else { 1.0 }));
        pen.border(area, ROUND, &ink(t, Ink::Own(0xc9cfda, 0x54565c)));
    });
    lower.ring.setFrame(rect(LEFT - 2.0, y - 2.0, INNER + 4.0, BOX + 4.0));
    form.add(&lower.ring);
    lower.ring.is_on(works);
    let end = rect(LEFT + INNER - 37.0, y + 7.0, 30.0, 30.0);
    if works {
        let area = rect(LEFT + 13.0, y, INNER - 60.0, BOX);
        form.known("Thinking\u{2026}", area);
        form.paint(area, |pen, t, area| STATE.with_borrow(|state| if let Some((play, words, since)) = &state.doing {
            spark::doing(pen, t, area, *play, words, since.elapsed().as_secs_f64());
        }));
        form.press(end, 15.0, soon(stop));
        form.known("Stop", end);
        form.paint(end, |pen, t, area| {
            pen.disc(area, &rgba(t.text_hex, if t.dark { 0.16 } else { 0.1 }));
            pen.icon(&t.icons.halt, area.origin.x + 9.0, area.origin.y + 9.0, 12.0, &t.text);
        });
        page.beat(Duration::from_millis(PATIENCE));
    } else {
        form.search(rect(LEFT + 14.0, y + 12.0, INNER - 60.0, 20.0), &typed, HINT, |typed| {
            STATE.with_borrow_mut(|state| state.typed = typed);
            notes(|notes| notes.lower.clone()).inspect(|lower| lower.foot.setNeedsDisplay(true));
        });
        if let Some(field) = page.finder() {
            field.setFont(Some(&NSFont::systemFontOfSize(14.0)));
            // Only Return asks, and not that the keyboard goes back to the call.
            field.cell().inspect(|cell| cell.setSendsActionOnEndEditing(false));
            let act = soon(ask_typed);
            form.listen_to(&field, move |_| act());
        }
        form.press(end, 15.0, soon(ask_typed));
        form.known("Ask", end);
        form.paint(end, |pen, t, area| pen.faint(if STATE.with_borrow(|state| state.typed.trim().is_empty()) { 0.4 } else { 1.0 }, || {
            pen.disc(area, &t.accent);
            pen.icon(&t.icons.go, area.origin.x + 7.5, area.origin.y + 7.5, 15.0, &t.on_accent);
        }));
    }
    page.end(FOOT);
}

/// Shows the answers, or what is being said.
fn see(answers: bool) {
    STATE.with_borrow_mut(|state| state.sees = answers);
    lay();
}

/// Escape ends an answer that is still coming, then it leads back to the words, and then the window goes.
fn escape() {
    if is_working() {
        stop();
    } else if STATE.with_borrow(|state| state.sees) {
        see(false);
    } else {
        turn_notes();
    }
}

fn ask_typed() {
    let typed = STATE.with_borrow(|state| state.typed.trim().to_string());
    if !typed.is_empty() && !is_working() && recorder::writer().is_some() {
        STATE.with_borrow_mut(|state| state.typed.clear());
        // While it has the keyboard the field keeps what stands in it.
        notes(|notes| notes.lower.foot.finder()).flatten().inspect(|field| field.setStringValue(&NSString::new()));
        ask(&typed, &typed);
    }
}

/// Asks this. What the person sees of it is `shown`.
fn ask(shown: &str, words: &str) {
    let Some(helper) = recorder::writer().filter(|_| recorder::is_on() && !is_working()) else { return lay() };
    let number = ASKED.replace(ASKED.get() + 1) + 1;
    STATE.with_borrow_mut(|state| {
        state.talk.push(Asked { question: shown.into(), ..Asked::default() });
        (state.number, state.before, state.sees, state.is_added, state.moment) = (number, 0, true, false, None);
        state.stop = Some(Stop::default());
        state.doing = Some((Play::Thinks, "Thinking\u{2026}".into(), Instant::now()));
    });
    lay();
    write(true);
    // What is being said right now belongs to it.
    recorder::hurry();
    let words = words.to_string();
    crate::later(HEARS, move || send(number, helper, &words));
    crate::later(PATIENCE, move || heard(number, Said::Wrong("This took too long. Please try again.".into())));
}

/// The stop of this question, if it is still the one that somebody waits for.
fn waits(number: u64) -> Option<Stop> {
    STATE.with_borrow(|state| state.stop.clone().filter(|_| state.number == number))
}

fn send(number: u64, helper: Helper, words: &str) {
    let (Some(stop), Some(call)) = (waits(number), recorder::so_far()) else { return };
    let text = STATE.with_borrow(|state| live::question(&call, &state.talk[..state.talk.len().saturating_sub(1)], words, when::now()));
    let (at, app, mut taste) = (crate::brief::dir().join("during"), agents::way(), claude::taste(helper));
    // The model is the one that the person has chosen. It thinks as little as it can, because somebody is speaking to them.
    taste.effort = agent::claude::EFFORTS[0].0.into();
    let begun = std::thread::Builder::new().name("ask in call".into()).spawn(move || {
        let tell = move |said: Said| DispatchQueue::main().exec_async(move || heard(number, said));
        match helper.find() {
            Some(program) => helper.ask(&Question { program, at, app, session: None, reach: Reach::During, taste, text }, &stop, tell),
            None => tell(Said::Wrong(format!("{} is not on this Mac. Open its panel beside your mail to see how to get it.", helper.program().0))),
        }
    });
    if let Err(trouble) = begun {
        heard(number, Said::Wrong(format!("{} could not be started: {trouble}", helper.name())));
    }
}

/// Something came for this question.
fn heard(number: u64, said: Said) {
    let Some(stop) = waits(number) else { return };
    let mut is_over = false;
    let is_due = STATE.with_borrow_mut(|state| {
        let Some(one) = state.talk.last_mut() else { return true };
        let mut does = |play: Play, words: &str| state.doing = Some((play, words.into(), state.doing.as_ref().map_or_else(Instant::now, |doing| doing.2)));
        match said {
            Said::Text(text) => {
                if state.before > 0 {
                    one.answer.drain(..state.before.min(one.answer.len()));
                    state.before = 0;
                }
                one.answer.push_str(if one.answer.is_empty() { text.trim_start() } else { &text });
                does(Play::Writes, "");
            }
            Said::Using(tool) => {
                state.before = one.answer.len();
                does(Play::of(&tool), doing(&tool));
            }
            Said::Done | Said::Wrong(_) => {
                is_over = true;
                match said {
                    Said::Wrong(why) => one.trouble = why,
                    _ if one.answer.trim().is_empty() => one.trouble = "No answer came back. Please try again.".into(),
                    _ => {}
                }
            }
            _ => return true,
        }
        std::mem::replace(&mut state.is_due, !is_over)
    });
    if is_over {
        // Whoever took too long may still be at it.
        stop.now();
        over();
    } else if !is_due {
        // An answer comes in many small pieces. They are shown a few times a second.
        crate::later(80, || {
            STATE.with_borrow_mut(|state| state.is_due = false);
            write(false);
        });
    }
}

/// The answer is there, or there will be none.
fn over() {
    STATE.with_borrow_mut(|state| (state.stop, state.doing, state.is_due) = (None, None, false));
    lay();
    write(false);
    let Some((panel, lower)) = notes(|notes| (notes.panel.clone(), notes.lower.clone())) else { return };
    toast::speak(&lower.text, "The answer is here");
    // The person goes on typing where they were, unless they have gone back to the call.
    if panel.isKeyWindow() && let Some(field) = lower.foot.finder() {
        panel.makeFirstResponder(Some(&field));
    }
}

/// The person does not want this answer any more.
fn stop() {
    STATE.with_borrow_mut(|state| {
        if let Some(stop) = &state.stop {
            stop.now();
        }
        state.number = 0;
        if state.talk.last().is_some_and(|one| one.answer.trim().is_empty()) {
            state.talk.pop();
            state.sees &= !state.talk.is_empty();
        }
    });
    over();
}

/// Writes all that was asked and answered. The newest question stands at the top as far as its answer is long enough for that, so that it can be read from its beginning.
pub fn write(is_new: bool) {
    let Some(lower) = notes(|notes| notes.lower.clone()) else { return };
    // SAFETY: the text of the view is only used here, and nobody else changes it meanwhile.
    let Some(whole) = (unsafe { lower.text.textStorage() }) else { return };
    let (text, mut last) = (NSMutableAttributedString::new(), 0);
    STATE.with_borrow(|state| for one in &state.talk {
        last = text.length();
        voice::write(&text, Who::Person, &one.question, last == 0);
        voice::write(&text, Who::Helper, &one.answer, false);
        if !one.trouble.is_empty() {
            voice::write(&text, Who::Trouble, &one.trouble, false);
        }
    });
    let was = lower.answers.contentView().bounds().origin.y;
    whole.beginEditing();
    whole.replaceCharactersInRange_withAttributedString(NSRange::new(0, whole.length()), &text);
    whole.endEditing();
    // SAFETY: both belong to the view, which has had the older layout since `voice::prepare`.
    let (Some(layout), Some(room)) = (unsafe { lower.text.layoutManager() }, unsafe { lower.text.textContainer() }) else { return };
    layout.ensureLayoutForTextContainer(&room);
    if !is_new && (was - lower.top.get()).abs() > 2.0 {
        return;
    }
    let y = if last == 0 { 0.0 } else {
        // SAFETY: a null pointer means that nobody wants to know how far the line goes.
        unsafe { layout.lineFragmentRectForGlyphAtIndex_effectiveRange(layout.glyphIndexForCharacterAtIndex(last), std::ptr::null_mut()) }.origin.y + 10.0
    };
    let most = lower.text.frame().size.height - lower.answers.contentSize().height;
    lower.text.scrollPoint(NSPoint::new(0.0, y.min(most).max(0.0)));
    lower.top.set(lower.answers.contentView().bounds().origin.y);
}

/// Puts the last answer under what the person has written. Cmd+Z takes it out again.
fn add() {
    let words = STATE.with_borrow(|state| state.talk.last().map(live::plain));
    let (Some(words), Some(view)) = (words, notes(|notes| notes.text.clone())) else { return };
    let old = view.string();
    let gap = if old.to_string().trim().is_empty() { "" } else { "\n\n" };
    // SAFETY: the text is a string, and the range is the end of what is there.
    unsafe { view.insertText_replacementRange(&NSString::from_str(&format!("{gap}{words}")), NSRange::new(old.length(), 0)) };
    view.scrollRangeToVisible(NSRange::new(view.string().length(), 0));
    super::note();
    STATE.with_borrow_mut(|state| state.is_added = true);
    lay();
}

/// Shows what an answer speaks of: a moment of this call right here, and everything else in the window of the app.
fn go_to(goal: Goal) {
    match goal {
        Goal::Call(id, second) if recorder::with(|now| now.call.id) == Some(id) => {
            STATE.with_borrow_mut(|state| (state.sees, state.moment) = (false, second.map(|second| second as f32)));
            lay();
            super::said();
            if second.is_some() { super::to_head() } else { super::to_foot() }
        }
        Goal::Call(id, second) => {
            crate::bring();
            crate::calls::show(id, second.map(|second| second as f32));
        }
        Goal::Mail(mail) => {
            crate::bring();
            claude::go_to(mail);
        }
    }
}

/// Trial only: a question with its answer, as if they had come just now, or one that is still being answered.
pub fn pretend(question: &str, answer: &str) {
    let works = answer.is_empty();
    STATE.with_borrow_mut(|state| {
        state.talk = vec![Asked { question: question.into(), answer: answer.into(), trouble: String::new() }];
        (state.sees, state.stop) = (true, works.then(Stop::default));
        state.doing = works.then(|| (Play::Thinks, "Thinking\u{2026}".into(), Instant::now()));
    });
    lay();
    write(true);
}
