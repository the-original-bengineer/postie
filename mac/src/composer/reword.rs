//! The star in the window for writing. It opens a panel in which the person says how the mail should sound, or presses one of five usual wishes, and Claude or ChatGPT words the mail anew. Without one of them the model
//! on this Mac writes an answer. Until the person takes the new words, nothing of them is theirs: what is saved is their own text, nothing can be sent, and one press brings back everything as it was.
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use agent::claude::{Question, Said, Stop};
use agent::reword::{self, Ask, Marked, WAYS};
use agent::{Helper, Reach};
use dispatch2::DispatchQueue;
use engine::people::addresses;
use engine::rich::{self, Line, Piece};
use objc2::rc::Retained;
use objc2_app_kit::{NSAccessibility, NSFont};
use objc2_core_foundation::CGRect;
use objc2_foundation::{NSAttributedString, NSRange, NSString};

use super::{OPEN, Sheet};
use crate::bar::Bar;
use crate::button::Pick;
use crate::drafts;
use crate::draw::{Pen, Theme, rect, rgb, rgba, themed};
use crate::flow::Flow;
use crate::forms::{Form, Page};
use crate::shimmer::Shimmer;
use crate::spark::{self, Light, Play};
use crate::{agents, claude, prefs, recorder, toast, with_mails};

/// What the button is called.
pub const NAME: &str = "Write with AI";
pub const HINT: &str = "Write or reword this message with AI";

/// How wide the panel is, what stays free around what stands on it, and between two of its parts.
const WIDE: f64 = 444.0;
const EDGE: f64 = 12.0;
const GAP: f64 = 10.0;
const INNER: f64 = WIDE - 2.0 * EDGE;
/// The box for the wish, a tile, the line above a result, the two buttons under it, and a line of small words.
const BOX: f64 = 44.0;
const TILE: f64 = 64.0;
const HEAD: f64 = 32.0;
const BIG: f64 = 38.0;
const FOOT: f64 = 16.0;
const ROUND: f64 = 15.0;
/// How long an answer may take.
const PATIENCE: u64 = 3 * 60_000;
/// How much of the text is seen while it is worded.
const DIM: f64 = 0.45;

/// The wishes of `WAYS`: the picture and its colour, what is said while it goes on, and what is said when it is done.
const TILES: [(Pick, u32, &str, &str); 5] = [
    (|i| &i.mended, 0x1fa187, "Fixing mistakes\u{2026}", "Mistakes fixed"), (|i| &i.turned, 0x9468ee, "Rewording\u{2026}", "Reworded"), (|i| &i.shorter, 0x3d86f5, "Making it shorter\u{2026}", "Shorter"),
    (|i| &i.warm, 0xee7f35, "Making it warmer\u{2026}", "Warmer"), (|i| &i.formal, 0x64748f, "Making it more formal\u{2026}", "More formal"),
];
/// The first of them corrects, and a second try at that is no other wording.
const MENDS: usize = 0;

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Asks,
    Works,
    Shows,
}

/// Who writes.
#[derive(Clone, Copy, PartialEq)]
enum By {
    Helper(Helper),
    /// The model on this Mac, which only writes answers.
    Mac,
    Nobody,
}

enum Job {
    Helper(Stop),
    Mac(Arc<AtomicBool>),
}

/// What the person had written when they asked.
struct Own {
    text: Retained<NSAttributedString>,
    lines: Vec<Line>,
    chosen: NSRange,
    /// The part that gets other words.
    range: NSRange,
    is_blank: bool,
}

pub struct Word {
    flow: Retained<Flow>,
    page: Retained<Page>,
    ring: Retained<Light>,
    by: By,
    step: Cell<Step>,
    /// The number of the question, so that an answer to an older one is not listened to.
    number: Cell<u64>,
    job: RefCell<Option<Job>>,
    own: RefCell<Option<Own>>,
    /// The light in the words that are being changed.
    shimmer: RefCell<Option<Retained<Shimmer>>>,
    /// The lines that the last question was about, how they were written for the helper, and what came back.
    about: RefCell<Vec<Line>>,
    marked: RefCell<Option<Marked>>,
    new: RefCell<Vec<Line>>,
    /// What was asked for: one of the usual wishes, or words of the person.
    way: Cell<Option<usize>>,
    wish: RefCell<String>,
    typed: RefCell<String>,
    wrong: RefCell<String>,
    sees_own: Cell<bool>,
    /// Some words are picked, as the panel says now.
    is_part: Cell<bool>,
    /// Whether there is anything written.
    is_blank: Cell<bool>,
}

thread_local! {
    static ASKED: Cell<u64> = const { Cell::new(0) };
}

fn words(lines: &[Line]) -> String {
    let of = |line: &Line| line.pieces.iter().filter_map(|piece| if let Piece::Text(text, _) = piece { Some(text.as_str()) } else { None }).collect::<String>();
    lines.iter().map(of).collect::<Vec<_>>().join("\n")
}

/// Where the text of the person ends that stands before a signature and an older mail which are in the text too, in units of UTF-16. `heads` are the first lines of those two, and `quotes` how many lines at the end have a bar beside them.
fn ends(text: &str, heads: [&str; 2], quotes: usize) -> usize {
    let lines: Vec<&str> = text.split(['\n', '\r', '\u{2029}']).collect();
    let find = |head: &str, till: usize| if head.is_empty() { None } else { lines[..till].iter().rposition(|line| line.trim() == head) };
    let quote = find(heads[1], lines.len()).or_else(|| (quotes > 0 && quotes <= lines.len()).then(|| lines.len() - quotes));
    let first = find(heads[0], quote.unwrap_or(lines.len())).or(quote).unwrap_or(lines.len());
    let long: usize = lines[..first].iter().map(|line| line.encode_utf16().count() + 1).sum();
    if first == lines.len() { long - 1 } else { long }
}

/// The range without the empty space around it, in units of UTF-16. A tab at its start belongs to the sign of a list.
fn bare(text: &[u16], from: usize, till: usize) -> (usize, usize) {
    let is_space = |c: u16| matches!(c, 10 | 13 | 32 | 0xa0 | 0x2029);
    let till = till.min(text.len());
    let first = (from..till).find(|n| !is_space(text[*n])).unwrap_or(from);
    let last = (first..till).rev().find(|n| !is_space(text[*n]) && text[*n] != 9).map_or(first, |n| n + 1);
    // Whoever picks an entry of a list from within its sign means all of it.
    let line = text[..first].iter().rposition(|c| matches!(c, 10 | 13 | 0x2029)).map_or(0, |n| n + 1);
    let sign = (text.get(line) == Some(&9)).then(|| text[line + 1..].iter().position(|c| *c == 9)).flatten().map(|tab| line + 1 + tab);
    (if sign.is_some_and(|tab| first <= tab) { line } else { first }, last)
}

/// A ground on which one can press, on the glass of the panel.
fn plate(pen: &Pen, t: &Theme, area: CGRect, round: f64) {
    pen.round(area, round, &rgba(0xffffff, if t.dark { 0.1 } else { 0.72 }));
    pen.border(area, round, &*if t.dark { rgba(0xffffff, 0.1) } else { rgba(0x1e2850, 0.12) });
}

impl Sheet {
    fn word(&self) -> Option<Rc<Word>> {
        self.word.borrow().clone()
    }

    /// From the question until the person has chosen, what stands in the window is not all theirs.
    pub(super) fn is_wording(&self) -> bool {
        self.word().is_some_and(|word| word.own.borrow().is_some())
    }

    pub(super) fn is_working(&self) -> bool {
        self.word().is_some_and(|word| word.step.get() == Step::Works)
    }

    /// The text of the person, whatever is shown right now.
    pub(super) fn mine(&self) -> Vec<Line> {
        self.word().and_then(|word| word.own.borrow().as_ref().map(|own| own.lines.clone())).unwrap_or_else(|| self.text.read())
    }

    pub(super) fn has_no_words(&self) -> bool {
        self.word().and_then(|word| word.own.borrow().as_ref().map(|own| own.is_blank)).unwrap_or_else(|| self.text.is_empty())
    }

    /// The star was pressed: its panel comes, or goes again.
    pub(super) fn turn_word(&self) {
        if self.word().is_some() {
            return self.keep_mine();
        }
        if !self.text.isEditable() || self.due.get().is_some() {
            return toast::show("This message is still being fetched. Try again in a moment.", None, 4.0);
        }
        let Some(ground) = self.window.contentView() else { return };
        let by = match recorder::writer().filter(|_| !drafts::is_played()) {
            Some(helper) => By::Helper(helper),
            None if self.answered().is_some() && drafts::can() => By::Mac,
            None => By::Nobody,
        };
        let page = Page::new(self.mtm, WIDE);
        page.bare();
        let wide = ground.bounds().size.width;
        // The panel hangs under the button. A press with the keyboard says nothing about where that is, so it is about there then.
        let mouse = self.window.mouseLocationOutsideOfEventStream();
        let x = if mouse.y > ground.bounds().size.height && (0.0..wide).contains(&mouse.x) { mouse.x } else { wide - 240.0 };
        let word = Rc::new(Word {
            flow: Flow::new(&ground, &page), page, ring: Light::ring(self.mtm, ROUND), by, step: Cell::new(Step::Asks), number: Cell::new(0), job: RefCell::default(), own: RefCell::default(), shimmer: RefCell::default(), about: RefCell::default(), marked: RefCell::default(), new: RefCell::default(),
            way: Cell::new(None), wish: RefCell::default(), typed: RefCell::default(), wrong: RefCell::default(), sees_own: Cell::new(false), is_part: Cell::new(self.text.selectedRange().length > 0), is_blank: Cell::new(self.is_blank_in(self.part())),
        });
        word.ring.is_on(true);
        self.word.replace(Some(word.clone()));
        let high = self.lay_word(&word);
        word.flow.open(x, (WIDE, high));
        self.focus_word(&word);
    }

    /// The mail that this one answers: who wrote it, and what.
    fn answered(&self) -> Option<(String, String)> {
        let origin = self.origin.borrow().clone()?;
        let mut html = self.quote.borrow().clone();
        // A draft that was opened again is itself what the window was opened for.
        if !self.old.get() {
            with_mails(|mails| if let Some((.., whole)) = mails.about(self.quoted.get()) { html = whole });
        }
        let from = addresses(&origin.from).into_iter().next().map(|(name, address)| if name.is_empty() { address } else { name }).unwrap_or_default();
        (!html.is_empty()).then(|| (from, engine::text::from_html(&html)))
    }

    /// What gets other words: what the person has picked, or all that they have written.
    fn part(&self) -> NSRange {
        let (string, chosen) = (self.text.string().to_string(), self.text.selectedRange());
        let text: Vec<u16> = string.encode_utf16().collect();
        if chosen.length > 0 {
            let (from, till) = bare(&text, chosen.location, chosen.location + chosen.length);
            if till > from {
                return NSRange::new(from, till - from);
            }
        }
        let head = |html: &str| words(&rich::from_html(html)).lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default().to_string();
        let (signed, quote) = { let lifted = self.lifted.borrow(); (head(&lifted.0), head(&lifted.1)) };
        let quotes = self.text.read().iter().rev().take_while(|line| line.quote).count();
        let (from, till) = bare(&text, 0, ends(&string, [&signed, &quote], quotes));
        if till > from { NSRange::new(from, till - from) } else { NSRange::new(0, if signed.is_empty() && quote.is_empty() && quotes == 0 { text.len() } else { 0 }) }
    }

    /// Asks for other words. `about` are the lines to change, if they are not the person's own.
    fn ask_word(&self, way: Option<usize>, wish: &str, about: Option<Vec<Line>>, is_again: bool) {
        let Some(word) = self.word().filter(|word| word.step.get() != Step::Works && word.by != By::Nobody) else { return };
        if word.by == By::Mac && !drafts::may_begin() {
            return self.offer();
        }
        let is_first = word.own.borrow().is_none();
        if is_first {
            // One that was to leave by itself waits until the person has chosen, and has closed the window.
            self.hold();
            let range = if word.by == By::Mac { self.whole() } else { self.part() };
            word.is_blank.set(self.is_blank_in(range));
            word.own.replace(Some(Own { text: self.text.keep(), lines: self.text.read(), chosen: self.text.selectedRange(), range, is_blank: self.text.is_empty() }));
            self.text.setEditable(false);
            ["Send", "Send Later"].iter().for_each(|name| Bar::enable(&self.window, name, false));
        }
        let (range, before, after) = {
            let own = word.own.borrow();
            let Some(own) = &*own else { return };
            self.text.put_back(&own.text);
            let text: Vec<u16> = own.text.string().to_string().encode_utf16().collect();
            let cut = |from: usize, till: usize| String::from_utf16_lossy(&text[from.min(text.len())..till.min(text.len())]);
            (own.range, cut(0, own.range.location), if own.chosen.length > 0 { cut(own.range.location + own.range.length, text.len()) } else { String::new() })
        };
        let about = about.unwrap_or_else(|| if word.is_blank.get() { vec![] } else { self.text.part(range) });
        let old = words(&word.new.borrow());
        let marked = Marked::new(&about);
        let number = ASKED.replace(ASKED.get() + 1) + 1;
        word.number.set(number);
        word.way.set(way);
        word.wish.replace(wish.into());
        word.wrong.take();
        let mut asked = match way { Some(way) => WAYS[way].1.to_string(), None => wish.trim().to_string() };
        if asked.is_empty() {
            asked = "Answer the mail in a short and fitting way. Where the person has to decide something, leave a gap.".into();
        }
        let is_other = is_again && way != Some(MENDS) && !old.trim().is_empty();
        if is_other {
            asked = format!("{asked}\nThe person wants another wording than this one:\n{old}");
        }
        let (_, name, address) = self.account();
        let me = if name.trim().is_empty() || name.contains('@') { address.split('@').next().unwrap_or(address) } else { name }.to_string();
        let mail = self.answered();
        let job = match word.by {
            By::Helper(helper) => {
                let dir = crate::brief::dir();
                let is_part = !before.trim().is_empty() || !after.trim().is_empty();
                let ask = Ask {
                    me, style: agent::style::read(&dir).map(|style| style.text).unwrap_or_default(), mail, subject: self.subject.stringValue().to_string(), around: is_part.then_some((before, after)), text: marked.text.clone(), wish: asked,
                };
                Job::Helper(ask_helper(helper, number, reword::question(&ask)))
            }
            _ => {
                let (from, mail) = mail.unwrap_or_default();
                let notes = [words(&about), wish.trim().to_string()].join("\n");
                Job::Mac(drafts::write(engine::draft::ask(&me, &from, &mail, notes.trim())))
            }
        };
        word.job.replace(Some(job));
        word.about.replace(about);
        word.marked.replace(Some(marked));
        self.text.setAlphaValue(DIM);
        // Whoever wants more contrast keeps the letters in their own colour.
        if !themed(|t| t.contrast) {
            word.shimmer.replace(Some(Shimmer::over(&self.text, range)));
        }
        self.show_word(&word, Step::Works);
        toast::speak(&self.text, self.doing(&word));
    }

    /// Whether nothing of the person stands there, not even a picture.
    fn is_blank_in(&self, range: NSRange) -> bool {
        self.text.part(range).iter().all(|line| line.pieces.iter().all(|piece| matches!(piece, Piece::Text(text, _) if text.trim().is_empty())))
    }

    /// All that the person has written, whatever is picked.
    fn whole(&self) -> NSRange {
        let chosen = self.text.selectedRange();
        self.text.setSelectedRange(NSRange::new(chosen.location, 0));
        let all = self.part();
        self.text.setSelectedRange(chosen);
        all
    }

    fn doing(&self, word: &Word) -> &'static str {
        match word.way.get() {
            Some(way) => TILES[way].2,
            None if word.is_blank.get() => "Writing your mail\u{2026}",
            None => "Writing\u{2026}",
        }
    }

    /// The answer to the question is here, or why there is none.
    fn worded(&self, word: &Rc<Word>, said: Result<String, String>) {
        if word.step.get() != Step::Works {
            return;
        }
        word.job.take();
        let lines = match said {
            Ok(said) => match reword::read(&said) {
                Some(text) if word.by == By::Mac => super::plain(&text),
                Some(text) => word.marked.borrow().as_ref().map(|marked| marked.lines(&text)).unwrap_or_default(),
                None => return self.went_wrong(word, "No new words came back. Please try again."),
            },
            Err(why) => return self.went_wrong(word, &why),
        };
        let was = word.own.borrow().as_ref().map(|own| own.range).map(|range| words(&self.text.part(range))).unwrap_or_default();
        if !word.is_blank.get() && words(&lines).trim() == was.trim() {
            return self.went_wrong(word, if word.way.get() == Some(MENDS) { "There is nothing to fix. Your text stays as it is." } else { "Your text stays as it is, because nothing better came back." });
        }
        word.new.replace(lines);
        word.typed.take();
        self.see(word, false);
        self.show_word(word, Step::Shows);
        toast::speak(&self.text, "The new words are here");
    }

    fn went_wrong(&self, word: &Rc<Word>, why: &str) {
        self.give_back(word);
        word.wrong.replace(why.into());
        self.show_word(word, Step::Asks);
        toast::speak(&self.text, why);
    }

    /// Shows the text of the person, or the new one with the new words in it marked.
    fn see(&self, word: &Word, own: bool) {
        word.sees_own.set(own);
        self.calm(word);
        if let Some(kept) = &*word.own.borrow() {
            if own {
                self.text.put_back(&kept.text);
            } else {
                let is_blank = word.is_blank.get();
                self.text.preview(&kept.text, kept.range, &word.new.borrow(), &self.source(), |old, new| if is_blank { vec![] } else { reword::fresh(old, new) });
            }
            self.text.scrollRangeToVisible(NSRange::new(kept.range.location, 0));
        }
        self.fit();
    }

    /// The text is again as the person had it, and theirs to change.
    fn give_back(&self, word: &Word) -> Option<Own> {
        let job = word.job.take();
        match &job {
            Some(Job::Helper(stop)) => stop.now(),
            Some(Job::Mac(stop)) => stop.store(true, Ordering::Relaxed),
            None => {}
        }
        word.number.set(0);
        let own = word.own.take()?;
        self.text.put_back(&own.text);
        self.calm(word);
        self.text.setEditable(true);
        self.text.setSelectedRange(own.chosen);
        ["Send", "Send Later"].iter().for_each(|name| Bar::enable(&self.window, name, true));
        self.fit();
        Some(own)
    }

    /// The light goes out of the words, and they are as plain to read as before.
    fn calm(&self, word: &Word) {
        if let Some(shimmer) = word.shimmer.take() {
            shimmer.removeFromSuperview();
            crate::touch::fade(&self.text);
        }
        self.text.setAlphaValue(1.0);
    }

    /// The text has another width, so the words under the light stand elsewhere.
    pub(super) fn word_fits(&self) {
        let Some(word) = self.word() else { return };
        if let (Some(shimmer), Some(own)) = (&*word.shimmer.borrow(), &*word.own.borrow()) {
            shimmer.lay(&self.text, own.range);
        }
    }

    fn stop_word(&self) {
        let Some(word) = self.word() else { return };
        self.give_back(&word);
        self.show_word(&word, Step::Asks);
    }

    /// Ends all of it. What was not taken is gone, and the text is as it was.
    pub(super) fn unword(&self) {
        if let Some(word) = self.word.take() {
            self.give_back(&word);
            word.flow.close();
        }
    }

    fn keep_mine(&self) {
        self.unword();
        self.window.makeFirstResponder(Some(&self.text));
    }

    fn use_new(&self) {
        let Some(word) = self.word().filter(|word| word.step.get() == Step::Shows) else { return };
        self.word.take();
        let Some(own) = self.give_back(&word) else { return };
        word.flow.close();
        self.window.makeFirstResponder(Some(&self.text));
        // All of it is one change, so that one Undo brings the old words back.
        self.text.breakUndoCoalescing();
        self.text.setSelectedRange(own.range);
        self.text.insert(&word.new.borrow(), &self.source());
        self.fit();
        let there = self.desk.owner();
        toast::show(if word.is_blank.get() { "Written" } else { "Reworded" }, Some(("Undo", Box::new(move || if let Some(sheet) = there.upgrade() {
            sheet.text.undoManager().inspect(|undo| undo.undo());
            sheet.fit();
        }))), 8.0);
        self.told.set(Some(toast::turn()));
    }

    /// Escape in the text. Says whether there was a panel to close.
    pub(super) fn word_escaped(&self) -> bool {
        let is_open = self.word().is_some();
        if is_open {
            self.keep_mine();
        }
        is_open
    }

    /// Other words are picked while the panel is open.
    pub(super) fn word_moved(&self) {
        let is_part = self.text.selectedRange().length > 0;
        if let Some(word) = self.word().filter(|word| word.own.borrow().is_none() && word.is_part.get() != is_part) {
            word.is_part.set(is_part);
            word.is_blank.set(self.is_blank_in(self.part()));
            self.show_word(&word, Step::Asks);
        }
    }

    /// The person writes on, so the panel is out of the way, and its Undo would no longer take back what it says.
    pub(super) fn word_typed(&self) {
        if self.told.take().is_some_and(|told| told == toast::turn()) {
            toast::hide();
        }
        if self.word().is_some_and(|word| word.own.borrow().is_none()) {
            self.unword();
        }
    }

    fn show_word(&self, word: &Rc<Word>, step: Step) {
        let is_new = word.step.replace(step) != step;
        let high = self.lay_word(word);
        word.flow.shape((WIDE, high));
        if is_new {
            self.focus_word(word);
        }
    }

    fn focus_word(&self, word: &Word) {
        match word.page.finder().filter(|_| word.step.get() == Step::Asks) {
            Some(field) => self.window.makeFirstResponder(Some(&field)),
            None => self.window.makeFirstResponder(Some(&word.page)),
        };
    }

    /// The person has typed a wish and wants it done.
    fn go_word(&self) {
        let Some(word) = self.word().filter(|word| word.may_go()) else { return };
        let wish = word.typed.borrow().trim().to_string();
        let about = (word.step.get() == Step::Shows).then(|| word.new.borrow().clone());
        self.ask_word(None, &wish, about, false);
    }

    fn again(&self) {
        let Some(word) = self.word().filter(|word| word.step.get() == Step::Shows) else { return };
        let (way, wish, about) = (word.way.get(), word.wish.borrow().clone(), word.about.borrow().clone());
        self.ask_word(way, &wish, Some(about), true);
    }

    /// Puts on the panel what belongs there now, and says how high it is.
    fn lay_word(&self, word: &Rc<Word>) -> f64 {
        let (page, step, is_blank) = (&word.page, word.step.get(), word.is_blank.get());
        page.halt();
        page.clear();
        let there = self.desk.owner();
        let act = |f: fn(&Self)| {
            let there = there.clone();
            move || if let Some(sheet) = there.upgrade() { f(&sheet) }
        };
        page.on_escape(act(Self::keep_mine));
        let form = Form::new(page);
        let mut y = EDGE;
        if word.by == By::Nobody {
            return nobody(page, act(|sheet| { sheet.unword(); prefs::open(prefs::Tab::Agents, None); }));
        }
        if step == Step::Shows {
            let title = match word.way.get() { Some(way) => TILES[way].3, None if is_blank => "Your mail", None => "New wording" };
            let area = rect(EDGE + 4.0, y, 200.0, HEAD);
            form.known(title, area);
            form.paint(area, move |pen, t, area| _ = pen.text(&t.said, &t.text, title, area.origin.x, area.origin.y, HEAD, area.size.width));
            let right = WIDE - EDGE;
            let area = rect(right - HEAD, y, HEAD, HEAD);
            form.press(area, HEAD / 2.0, act(Self::again));
            form.known("Try again", area);
            form.paint(area, |pen, t, area| {
                plate(pen, t, area, HEAD / 2.0);
                pen.icon(&t.icons.refresh, area.origin.x + 8.5, area.origin.y + 8.5, 15.0, &t.text);
            });
            if !is_blank {
                let (half, sees_own) = (60.0, word.sees_own.get());
                let whole = rect(right - HEAD - 8.0 - 2.0 * half, y, 2.0 * half, HEAD);
                form.paint(whole, |pen, t, area| pen.round(area, HEAD / 2.0, &*if t.dark { rgba(0xffffff, 0.1) } else { rgba(0x1e2850, 0.08) }));
                for (n, name, own) in [(0.0, "Yours", true), (1.0, "New", false)] {
                    let area = rect(whole.origin.x + n * half, y, half, HEAD);
                    let there = there.clone();
                    form.press(area, HEAD / 2.0, move || if let Some(sheet) = there.upgrade() && let Some(word) = sheet.word() {
                        sheet.see(&word, own);
                        sheet.show_word(&word, Step::Shows);
                    });
                    form.known(name, area);
                    form.paint(area, move |pen, t, area| {
                        if own == sees_own {
                            pen.round(rect(area.origin.x + 2.0, area.origin.y + 2.0, half - 4.0, HEAD - 4.0), HEAD / 2.0 - 2.0, &rgba(0xffffff, if t.dark { 0.22 } else { 1.0 }));
                        }
                        middle(pen, t, area, name, false);
                    });
                }
            }
            y += HEAD + GAP;
        }

        // The box with its ring of colours.
        let area = rect(EDGE, y, INNER, BOX);
        form.paint(area, |pen, t, area| pen.round(area, ROUND, &t.white));
        word.ring.setFrame(rect(EDGE - 2.0, y - 2.0, INNER + 4.0, BOX + 4.0));
        form.add(&word.ring);
        let end = rect(WIDE - EDGE - 37.0, y + 7.0, 30.0, 30.0);
        if step == Step::Works {
            let (doing, since) = (self.doing(word), Instant::now());
            let area = rect(EDGE + 13.0, y, INNER - 60.0, BOX);
            form.known(doing, area);
            form.paint(area, move |pen, t, area| spark::doing(pen, t, area, Play::Reads, doing, since.elapsed().as_secs_f64()));
            form.press(end, 15.0, act(Self::stop_word));
            form.known("Stop", end);
            form.paint(end, |pen, t, area| {
                pen.disc(area, &*if t.dark { rgba(0xffffff, 0.16) } else { rgba(0x1e2850, 0.1) });
                pen.icon(&t.icons.halt, area.origin.x + 9.0, area.origin.y + 9.0, 12.0, &t.text);
            });
            page.beat(Duration::from_millis(PATIENCE));
        } else {
            let hint = match (step, is_blank) { (Step::Shows, _) => "Anything to change?", (_, true) => "What should it say?", _ if word.by == By::Mac => "What else should it say?", _ => "How should it sound?" };
            form.paint(rect(EDGE + 13.0, y + 13.0, 18.0, 18.0), |pen, _, area| spark::draw(pen, (area.origin.x, area.origin.y), 18.0, Play::Reads, 0.0));
            let there = there.clone();
            form.search(rect(EDGE + 40.0, y + 12.0, INNER - 84.0, 20.0), &word.typed.borrow(), hint, move |typed| if let Some(sheet) = there.upgrade() && let Some(word) = sheet.word() {
                let could = word.may_go();
                word.typed.replace(typed);
                if word.may_go() != could {
                    sheet.show_word(&word, word.step.get());
                }
            });
            if let Some(field) = page.finder() {
                field.setFont(Some(&NSFont::systemFontOfSize(14.0)));
                field.setPlaceholderString(Some(&NSString::from_str(hint)));
                field.setAccessibilityLabel(Some(&NSString::from_str(hint)));
                // Only Return is a yes, and not that the keyboard goes elsewhere.
                field.cell().inspect(|cell| cell.setSendsActionOnEndEditing(false));
                let go = act(Self::go_word);
                form.listen_to(&field, move |_| go());
            }
            let can = word.may_go();
            if can {
                form.press(end, 15.0, act(Self::go_word));
            }
            form.known("Go", end);
            form.paint(end, move |pen, t, area| pen.faint(if can { 1.0 } else { 0.4 }, || {
                pen.disc(area, &t.accent);
                pen.icon(&t.icons.go, area.origin.x + 7.5, area.origin.y + 7.5, 15.0, &t.on_accent);
            }));
        }
        y += BOX + GAP;

        if step == Step::Shows {
            let half = (INNER - 8.0) / 2.0;
            for (n, name, f) in [(0.0, if is_blank { "Discard" } else { "Keep mine" }, Self::keep_mine as fn(&Self)), (1.0, "Use new", Self::use_new)] {
                let area = rect(EDGE + n * (half + 8.0), y, half, BIG);
                form.press(area, 13.0, act(f));
                form.known(name, area);
                form.paint(area, move |pen, t, area| {
                    if n > 0.0 { pen.round(area, 13.0, &t.accent) } else { plate(pen, t, area, 13.0) }
                    middle(pen, t, area, name, n > 0.0);
                });
            }
            // Return takes the new words while nobody types.
            page.on_return(act(Self::use_new));
            page.end(y + BIG + EDGE);
            return y + BIG + EDGE;
        }
        if !is_blank && word.by != By::Mac {
            let wide = (INNER - 4.0 * 7.0) / 5.0;
            for (n, ((name, _), (icon, color, ..))) in WAYS.iter().zip(TILES).enumerate() {
                let area = rect(EDGE + n as f64 * (wide + 7.0), y, wide, TILE);
                let much = if step == Step::Asks || word.way.get() == Some(n) { 1.0 } else { 0.35 };
                if step == Step::Asks {
                    let there = there.clone();
                    form.press(area, ROUND, move || if let Some(sheet) = there.upgrade() { sheet.ask_word(Some(n), "", None, false) });
                }
                form.known(name, area);
                form.paint(area, move |pen, t, area| pen.faint(much, || {
                    plate(pen, t, area, ROUND);
                    pen.icon(icon(&t.icons), area.origin.x + (area.size.width - 21.0) / 2.0, area.origin.y + 12.0, 21.0, &rgb(color));
                    let left = area.origin.x + (area.size.width - t.tag.width(name)) / 2.0;
                    pen.text(&t.tag, &t.text, name, left, area.origin.y + 39.0, 15.0, area.size.width);
                }));
            }
            y += TILE + GAP;
        }
        let wrong = word.wrong.borrow().clone();
        if wrong.is_empty() {
            let scope = match self.origin.borrow().as_ref().map(|origin| addresses(&origin.from)) {
                _ if !is_blank && word.is_part.get() && word.by != By::Mac => "Only the words you picked".into(),
                _ if !is_blank => "Your whole mail".into(),
                Some(from) => from.into_iter().next().map_or_else(|| "An answer".into(), |(name, address)| format!("An answer to {}", name.split_whitespace().next().unwrap_or(&address))),
                None => String::from("A new mail"),
            };
            let who = match word.by {
                By::Helper(helper) if agent::style::read(&crate::brief::dir()).is_some() => format!("{}, in your style", helper.name()),
                By::Helper(helper) => helper.name().into(),
                _ => "A model on this Mac".into(),
            };
            let area = rect(EDGE + 5.0, y, INNER - 10.0, FOOT);
            form.known(&scope, rect(area.origin.x, y, 200.0, FOOT));
            form.known(&who, rect(area.origin.x + 210.0, y, 200.0, FOOT));
            form.paint(area, move |pen, t, area| {
                let left = pen.text_right(&t.time, &t.grey, &who, area.origin.x + area.size.width, area.origin.y, FOOT);
                pen.text(&t.time, &t.grey, &scope, area.origin.x, area.origin.y, FOOT, area.size.width - left.min(area.size.width) - 12.0);
            });
            y += FOOT;
        } else {
            y += say(&form, &wrong, y);
        }
        page.end(y + EDGE);
        y + EDGE
    }

    /// For the tour: opens the panel if it is not there yet, and asks without a wish.
    fn word_it(&self) {
        if self.word().is_none() {
            self.turn_word();
        }
        self.go_word();
    }
}

impl Word {
    /// An answer can be written without a wish, from the mail and from what stands there. Everything else needs one.
    fn may_go(&self) -> bool {
        self.step.get() != Step::Works && (!self.typed.borrow().trim().is_empty() || self.step.get() == Step::Asks && self.by == By::Mac)
    }
}

/// Words in the middle of an area.
fn middle(pen: &Pen, t: &Theme, area: CGRect, words: &str, is_main: bool) {
    let left = area.origin.x + (area.size.width - t.chosen.width(words)) / 2.0;
    pen.text(&t.chosen, if is_main { &t.on_accent } else { &t.text }, words, left, area.origin.y, area.size.height, area.size.width);
}

/// A few small lines. Gives how high they are.
fn say(form: &Form, words: &str, y: f64) -> f64 {
    let (wide, all) = (INNER - 10.0, words.to_string());
    let count = themed(|t| Pen::lines(&t.time, words, wide)).clamp(1, 6);
    let area = rect(EDGE + 5.0, y, wide, count as f64 * FOOT);
    form.known(words, area);
    form.paint(area, move |pen, t, area| pen.paragraph(&t.time, &t.text, &all, area.origin.x, area.origin.y, FOOT, area.size.width, count));
    area.size.height
}

/// Nobody is there who could write, so the panel says who can, and where they are let in.
fn nobody(page: &Page, open: impl Fn() + 'static) -> f64 {
    let form = Form::new(page);
    form.paint(rect(EDGE + 5.0, EDGE + 6.0, 18.0, 18.0), |pen, _, area| spark::draw(pen, (area.origin.x, area.origin.y), 18.0, Play::Reads, 0.0));
    let area = rect(EDGE + 32.0, EDGE, INNER - 40.0, 30.0);
    form.known("Let Claude or ChatGPT word it", area);
    form.paint(area, |pen, t, area| _ = pen.text(&t.said, &t.text, "Let Claude or ChatGPT word it", area.origin.x, area.origin.y, 30.0, area.size.width));
    let mut y = EDGE + 30.0 + 6.0;
    y += say(&form, "Turn one of them on in Settings. After that they can write, shorten or correct your mail here, and nothing is sent before you press Send.", y) + GAP;
    let area = rect(EDGE, y, INNER, BIG);
    let open = Rc::new(open);
    let press = open.clone();
    form.press(area, 13.0, move || press());
    form.known("Open Settings", area);
    form.paint(area, |pen, t, area| {
        pen.round(area, 13.0, &t.accent);
        middle(pen, t, area, "Open Settings", true);
    });
    page.on_return(move || open());
    page.end(y + BIG + EDGE);
    y + BIG + EDGE
}

/// Asks the helper on a thread of its own. What comes back stops it.
fn ask_helper(helper: Helper, number: u64, text: String) -> Stop {
    let (dir, app, taste, stop) = (crate::brief::dir(), agents::way(), claude::taste(helper), Stop::default());
    let mine = stop.clone();
    let begun = std::thread::Builder::new().name("reword".into()).spawn(move || {
        let (mut words, mut wrong) = (String::new(), None);
        match helper.find() {
            // A folder of its own, because what a helper is told lies in it as a file, and the panel beside the mail tells it something else.
            Some(program) => helper.ask(&Question { program, at: dir.join("reword"), app, session: None, reach: Reach::Reword, taste, text }, &mine, |said| match said {
                Said::Text(text) => words.push_str(&text),
                Said::Wrong(why) => wrong = Some(why),
                _ => {}
            }),
            None => wrong = Some(format!("{} is not on this Mac. Open its panel beside your mail to see how to get it.", helper.program().0)),
        }
        DispatchQueue::main().exec_async(move || answered(number, wrong.map_or(Ok(words), Err)));
    });
    if let Err(trouble) = begun {
        let why = format!("{} could not be started: {trouble}", helper.name());
        DispatchQueue::main().exec_async(move || answered(number, Err(why)));
    }
    let late = stop.clone();
    crate::later(PATIENCE, move || {
        late.now();
        answered(number, Err("This took too long. Please try again.".into()));
    });
    stop
}

/// Something came back for the question with this number. If the person has stopped it, or asked again, nobody waits for it.
fn answered(number: u64, said: Result<String, String>) {
    let all = OPEN.with_borrow(Clone::clone);
    if let Some((sheet, word)) = all.iter().find_map(|sheet| Some((sheet, sheet.word().filter(|word| word.number.get() == number)?))) {
        sheet.worded(&word, said);
    }
}

/// The model on this Mac has ended this job.
pub fn drafted(job: &Arc<AtomicBool>, end: Result<String, &'static str>) {
    let all = OPEN.with_borrow(Clone::clone);
    let is_it = |word: &Rc<Word>| matches!(&*word.job.borrow(), Some(Job::Mac(mine)) if Arc::ptr_eq(mine, job));
    if let Some((sheet, word)) = all.iter().find_map(|sheet| Some((sheet, sheet.word().filter(is_it)?))) {
        let is_missing = matches!(end, Err(engine::draft::MISSING));
        sheet.worded(&word, end.map_err(Into::into));
        if is_missing {
            sheet.offer();
        }
    }
}

fn in_front() -> Option<Rc<Sheet>> {
    OPEN.with_borrow(|all| all.iter().find(|sheet| sheet.window.isKeyWindow()).cloned())
}

/// For the tour: has the window in front write.
pub fn word_it() {
    in_front().inspect(|sheet| sheet.word_it());
}

/// For the tour: a press on these words in the panel of the window in front.
pub fn choose(words: &str) {
    in_front().and_then(|sheet| sheet.word()).inspect(|word| word.page.choose(words));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_the_signature_and_the_older_mail_alone() {
        let text = "Hi Laura,\nTuesday works.\n\nAna\n\nOn Monday Laura wrote:\nIs Tuesday good?";
        assert_eq!(ends(text, ["Ana", "On Monday Laura wrote:"], 0), 26);
        assert_eq!(ends(text, ["", "On Monday Laura wrote:"], 0), 31);
        assert_eq!(ends(text, ["", ""], 1), text.len() - "Is Tuesday good?".len());
        assert_eq!(ends(text, ["", ""], 0), text.len());
        // The person has changed the head of the older mail, so only the bar beside it says where it is.
        assert_eq!(ends(text, ["", "Laura wrote:"], 2), 31);
        assert_eq!(ends("", ["", ""], 0), 0);
    }

    #[test]
    fn takes_no_empty_space_along() {
        let of = |text: &str, from: usize, till: usize| bare(&text.encode_utf16().collect::<Vec<_>>(), from, till);
        assert_eq!(of("\n Hi you \n\n", 0, 11), (2, 8));
        assert_eq!(of("  \n", 0, 3), (0, 0));
        assert_eq!(of("Hi \u{1f600} you", 0, 99), (0, 9));
        // An entry of a list has its sign between two tabs, and is taken with it.
        assert_eq!(of("a\n\t1.\tbread", 0, 12), (0, 11));
        assert_eq!(of("a\n\t1.\tbread", 2, 11), (2, 11));
        assert_eq!(of("a\n\t1.\tbread", 3, 11), (2, 11));
        assert_eq!(of("a\n\t1.\tbread", 7, 11), (7, 11));
    }

    #[test]
    fn has_a_tile_for_each_wish() {
        assert_eq!(WAYS.len(), TILES.len());
        assert_eq!(WAYS[MENDS].0, "Fix mistakes");
    }
}
