//! The window in which a mail is written. It keeps what was written as a draft at Gmail, and stays around, out of sight, until the mail has left,
//! so that nothing is lost when it does not.
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

use agenda::offer;
use agent::chase::PLANS;
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchTime};
use engine::compose::{self, File, Letter, Origin, person, prefixed};
use engine::message::Attached;
use engine::outbox::Unsent;
use engine::page::layout::Sizes;
use engine::page::scene::Scene;
use engine::people::{self, People, addresses, gathered, goes_on, kept};
use engine::ready;
use engine::rich::{self, Line, List, Look, Piece, Side};
use engine::when;
use engine::worker::{Event, NO_ACCOUNT, Paper};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject, Sel};
use objc2::{AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel};
use objc2_app_kit::{
    NSAccessibility, NSAlert, NSAlertFirstButtonReturn, NSAlertSecondButtonReturn, NSApplication, NSBackingStoreType, NSControlStateValueOn, NSColorPanel, NSControl, NSControlTextEditingDelegate,
    NSEvent, NSFocusRingType, NSFont, NSFontWeightSemibold, NSImage, NSMenu, NSMenuItem, NSModalResponse, NSModalResponseOK, NSDragOperation, NSDraggingInfo, NSOpenPanel, NSPasteboard, NSPasteboardTypeFileURL, NSPasteboardTypeString, NSScreen, NSScrollView, NSScrollerStyle, NSSound, NSTextField, NSTextFieldDelegate, NSTextView, NSTokenField,
    NSTokenFieldDelegate, NSTokenStyle, NSView, NSWindow, NSWindowDelegate, NSWindowStyleMask,
};
use objc2_foundation::{NSArray, NSData, NSDefaultRunLoopMode, NSInteger, NSNotification, NSObjectProtocol, NSPoint, NSRange, NSRect, NSRunLoop, NSSize, NSString, NSUInteger, ns_string};
use objc2_quartz_core::CALayer;

use crate::bar::{Bar, Item};
use crate::button::{BESIDE, Button, Style};
use crate::drafts::{self, State};
use crate::draw::{Pen, rect, themed};
use crate::editor::{Editor, Format, Given, hex};
use crate::pages::Page;
use crate::paper::BASE;
use crate::touch::{drift, is_still};
use crate::recipients::{self, Recipients};
use crate::{chase, pictures, planner, scenes, settings, with_mails, with_window};

mod reword;
pub use reword::{choose, drafted, word_it};

/// What to begin with.
#[derive(Clone, Copy, PartialEq)]
pub enum Start {
    New,
    /// To a mail, with everybody on it or not.
    Answer(u32, bool),
    Forward(u32),
    /// Goes on with one of the drafts.
    Draft(u32),
    /// Goes on with a mail that did not leave, by its number in the outbox.
    Unsent(i64),
}

/// The smallest window, and the room for its bar.
const LEAST: (f64, f64) = (760.0, 420.0);
const TOP: f64 = 60.0;
const ROW: f64 = 44.0;
/// The button for the older mail.
const UNDER: f64 = 28.0;
const SHOW: &str = "Show Original Message";
const HIDE: &str = "Hide Original Message";
/// The card of a file.
const FILE: f64 = 52.0;
const SIDE: f64 = 20.0;
/// The line of the subject on paper.
const SUBJECT: f64 = 54.0;
/// Where the text of a field starts.
const TEXT: f64 = 78.0;
/// AppKit draws a recipient this far inside its field, and writes this far inside a text.
const INSIDE: f64 = 5.0;
/// So long after the last key a draft is saved.
const PAUSE: Duration = Duration::from_secs(10);
/// So long after a key the conversation behind the window shows it.
const SOON: Duration = Duration::from_millis(250);
/// Gmail takes no more than this in one mail.
const MOST: usize = 25 << 20;
/// The button that shows the row with the looks of the text.
const FORMAT: &str = "Format";
pub const FONTS: [&str; 9] = ["Sans Serif", "Arial", "Courier New", "Georgia", "Helvetica Neue", "Tahoma", "Times New Roman", "Trebuchet MS", "Verdana"];
pub const SIZES: [u16; 8] = [10, 12, 14, 16, 18, 22, 26, 32];

/// The numbers of the fields, as they stand under each other.
const TO: usize = 0;
const CC: usize = 1;
const BCC: usize = 2;

pub struct Sheet {
    mtm: MainThreadMarker,
    window: Retained<NSWindow>,
    fields: [Retained<Recipients>; 3],
    subject: Retained<NSTextField>,
    scroll: Retained<NSScrollView>,
    desk: Retained<Desk>,
    pub text: Retained<Editor>,
    buttons: OnceCell<Buttons>,
    /// Sending, and everything else that is done with the whole mail.
    bar: OnceCell<Retained<Bar>>,
    /// Which of the three fields are shown.
    shown: Cell<[bool; 3]>,
    accounts: Vec<(u16, String, String)>,
    account: Cell<usize>,
    marker: RefCell<String>,
    thread: Cell<Option<u64>>,
    origin: RefCell<Option<Origin>>,
    /// Gmail had it as a draft before this window.
    old: Cell<bool>,
    files: RefCell<Vec<File>>,
    /// The older mail under the text, as HTML, and as it is drawn.
    quote: RefCell<String>,
    /// It goes along although only a button stands for it.
    folded: Cell<bool>,
    /// The signature and the older mail as they were before the person took them into the text.
    lifted: RefCell<(String, String)>,
    /// The signature, and under it the older mail.
    pages: RefCell<[Option<Arc<Page>>; 2]>,
    /// Shows the older mail, or lets the person change it.
    /// Shows the older mail and hides it again, and the one beside it makes text of it.
    original: OnceCell<[Retained<Button>; 2]>,
    quoted: Cell<u32>,
    people: OnceCell<People>,
    /// The marker under which the conversation behind the window is about to show what was changed.
    follows: RefCell<String>,
    /// Counts the changes, and what was saved last.
    version: Cell<u64>,
    saved: Cell<u64>,
    written: Cell<bool>,
    /// The outbox knows it, so Gmail need not be asked for it again.
    written_here: Cell<bool>,
    /// Files and headers that are still on their way.
    waiting: Cell<u32>,
    /// To be sent at this time as soon as nothing is on its way any more.
    due: Cell<Option<Option<i64>>>,
    /// It left this window and may come back.
    away: Cell<bool>,
    /// The signature under the text, as HTML with its frame.
    signed: RefCell<String>,
    /// What the person has made of a draft on a page of the app, until the draft is here.
    instead: RefCell<Option<String>>,
    /// The text of a draft until its pictures are here.
    typed: RefCell<Option<String>>,
    heads: [Retained<Head>; HEADS.len()],
    /// When it goes out, once the person has sent it, in milliseconds since 1970.
    leaves: Cell<i64>,
    /// When it leaves, for one that was scheduled.
    later: Cell<Option<i64>>,
    /// It was scheduled, and has been held back since the person changed something in it. It gets its time again when the window closes.
    held: Cell<bool>,
    /// Whether this answer goes to everybody, for one that began here.
    to_all: Cell<Option<bool>>,
    /// How large the window was when it opened.
    size: Cell<NSSize>,
    /// When the person wants to hear that nobody answered, in seconds since 1970, if it leaves now. 0 for not.
    remind: Cell<u32>,
    /// The sender that the person has chosen while files were still coming.
    turns: Cell<Option<usize>>,
    /// Whom an answer goes to and its subject, as this window filled them in.
    first: RefCell<String>,
    /// Why the draft could not be saved, as the person has heard already.
    refused: RefCell<String>,
    /// The panel in which a helper words the text anew, while it is open.
    word: RefCell<Option<Rc<reword::Word>>>,
    /// The toast that says so and can take it back, as long as nothing was typed since.
    told: Cell<Option<u32>>,
}

struct Buttons {
    all: Vec<Retained<Button>>,
    bold: Retained<Button>,
    italic: Retained<Button>,
    under: Retained<Button>,
    strike: Retained<Button>,
    font: Retained<Button>,
    size: Retained<Button>,
    quote: Retained<Button>,
    code: Retained<Button>,
    numbers: Retained<Button>,
    bullets: Retained<Button>,
    sides: [Retained<Button>; 3],
    bcc: Retained<Button>,
    cc: Retained<Button>,
    signature: Retained<Button>,
    from: Retained<Button>,
    /// The card of each file, and the cross on it.
    files: RefCell<Vec<(Retained<Button>, Retained<Button>)>>,
}

thread_local! {
    static OPEN: RefCell<Vec<Rc<Sheet>>> = const { RefCell::new(vec![]) };
    /// The program is about to end.
    static ENDS: Cell<bool> = const { Cell::new(false) };
}

/// The program is about to end. Keeps what is being written, and lets go now what waits only so that it can be taken back.
pub fn finish() {
    ENDS.set(true);
    let now = milliseconds();
    for sheet in OPEN.with_borrow(Clone::clone) {
        sheet.keep_size();
        if !sheet.away.get() {
            sheet.save(true);
        } else if sheet.leaves.get() < now + 120_000 {
            sheet.write(Some(now));
        }
    }
}

/// The program ends in a moment, and some files are still not here. The text at least stays, as a draft. One that was a draft before stays as it was, with
/// its files.
pub fn rescue() {
    for sheet in OPEN.with_borrow(Clone::clone) {
        if sheet.waiting.get() > 0 && !sheet.old.get() && !sheet.away.get() && !sheet.is_blank() && sheet.version.get() != sheet.saved.get() {
            sheet.write(None);
        }
    }
}

/// Some mail is on its way out right now, or leaves as soon as its files are here.
pub fn leaving() -> bool {
    let soon = milliseconds() + 120_000;
    OPEN.with_borrow(|all| all.iter().any(|sheet| sheet.away.get() && sheet.leaves.get() < soon || sheet.due.get().is_some()))
}

/// Something is being written, or is on its way out and may come back.
pub fn busy() -> bool {
    OPEN.with_borrow(|all| !all.is_empty())
}

fn find(marker: &str) -> Option<Rc<Sheet>> {
    OPEN.with_borrow(|all| all.iter().find(|sheet| *sheet.marker.borrow() == marker).cloned())
}

/// Whether the person has the draft with this marker open, under its marker or as the mail that it was opened from.
pub fn is_writing(marker: &str) -> bool {
    let mut old = vec![];
    OPEN.with_borrow(|all| old.extend(all.iter().filter(|sheet| sheet.old.get()).map(|sheet| sheet.quoted.get())));
    let mut is_old = false;
    with_mails(|mails| is_old = old.iter().any(|mail| mails.marker_of(*mail) == marker));
    is_old || find(marker).is_some()
}

/// The window in which this draft is written, once the person has changed something in it.
fn written(mail: u32) -> Option<Rc<Sheet>> {
    let all = OPEN.with_borrow(Clone::clone);
    if all.is_empty() {
        return None;
    }
    let mut marker = String::new();
    with_mails(|mails| marker = mails.marker_of(mail));
    // While its files come, its text is not the one of the person.
    all.into_iter().find(|sheet| sheet.is_about(mail, &marker) && sheet.version.get() > 0 && sheet.waiting.get() == 0)
}

/// The text of a draft as it is in its window, which may not be saved yet. A picture in it has to be saved before anything else can show it.
pub fn text_of(mail: u32) -> Option<String> {
    let sheet = written(mail)?;
    (!rich::to_html(&sheet.mine()).contains("<img")).then(|| sheet.html())
}

/// Whom a draft is from, whom it goes to as the store keeps it, and its subject, as they are in its window.
pub fn heads_of(mail: u32) -> Option<(String, String, String)> {
    let sheet = written(mail)?;
    let (_, name, address) = sheet.account();
    Some((person(name, address), kept(sheet.lines()), sheet.subject.stringValue().to_string()))
}

/// The mail with this marker has left.
pub fn sent(marker: &str) {
    if let Some(sheet) = find(marker) {
        if settings::with(|settings| settings.send_sound) && let Some(sound) = NSSound::soundNamed(&NSString::from_str("Blow")) {
            sound.play();
        }
        if !sheet.away.get() && sheet.held.get() {
            // It had left already when the person began to change it. What they have written since must not go with it, and is another mail from here on.
            return sheet.begin_again();
        }
        sheet.forget();
        crate::toast::show("Message sent", None, 2.5);
    }
}

/// It has not. The window comes back with everything in it. Says whether there was one.
pub fn unsent(marker: &str, why: &str) -> bool {
    crate::calls::leaves(marker, 0, 0);
    crate::needs::came_back(marker);
    crate::waits::came_back(marker);
    let Some(sheet) = find(marker) else { return false };
    sheet.appear();
    let (title, why) = reason(false, why);
    sheet.tell(title, &why);
    true
}

/// The person took a mail back.
pub fn take_back(marker: &str) {
    if let Some(sheet) = find(marker) {
        let (account, marker) = (sheet.account().0, sheet.marker.borrow().clone());
        sheet.leaves_at(None);
        crate::needs::came_back(&marker);
        crate::waits::came_back(&marker);
        with_mails(|mails| mails.tell(Event::Hold(account, marker)));
        sheet.come_back();
    }
}

fn later(wait: Duration, then: impl Fn() + 'static) {
    // The closure stays on the main thread, which is where the main queue runs it.
    let mark = MainThreadMarker::new().expect("windows live on the main thread");
    let then = dispatch2::MainThreadBound::new(then, mark);
    let _ = DispatchQueue::main().after(DispatchTime::try_from(wait).unwrap_or(DispatchTime::NOW), move || {
        then.get(MainThreadMarker::new().expect("the main queue runs on the main thread"))();
    });
}

/// What stands before each line of the head. The last one is the bar for the looks of the text.
const HEADS: [&str; 6] = ["To:", "Cc:", "Bcc:", "From:", "Subject:", ""];
const BAR: usize = HEADS.len() - 1;

define_class!(
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "EmailHead"]
    #[ivars = usize]
    /// The ground of one line of the head, by its number in `HEADS`: what stands before it, and the thin line at its end. It hides what lies
    /// behind it, so that a line can come out from under the one above.
    struct Head;

    impl Head {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let (Some(pen), size, n) = (Pen::current(), self.bounds().size, *self.ivars()) else { return };
            themed(|t| {
                pen.fill(self.bounds(), &t.white);
                // On paper the subject is the head of the page and says so itself, with the only line right under it. The bar stands at the foot.
                if !t.paper || n != BAR - 1 {
                    pen.text(&t.side, &t.grey, HEADS[n], SIDE, 0.0, ROW, 60.0);
                }
                if !t.paper || n >= BAR - 1 {
                    pen.fill(rect(SIDE, if t.paper && n == BAR { 0.0 } else { size.height - 1.0 }, size.width - 2.0 * SIDE, 1.0), &t.line);
                }
                if n == BAR {
                    for x in [220.0, 349.0, 414.0] {
                        pen.fill(rect(x, 10.0, 1.0, 24.0), &t.line);
                    }
                }
            });
        }
    }
);

define_class!(
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "EmailSheet"]
    #[ivars = RefCell<Weak<Sheet>>]
    pub struct Ground;

    impl Ground {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            if let Some(pen) = Pen::current() {
                themed(|t| pen.fill(self.bounds(), &t.white));
            }
        }

        #[unsafe(method(setFrameSize:))]
        fn set_size(&self, size: NSSize) {
            // SAFETY: the method of the class above takes the same size.
            let () = unsafe { msg_send![super(self), setFrameSize: size] };
            if let Some(sheet) = self.sheet() {
                sheet.place();
            }
        }

        #[unsafe(method(changeColor:))]
        fn change_color(&self, panel: &NSColorPanel) {
            if let Some(sheet) = self.sheet() {
                let color = hex(&panel.color());
                sheet.text.dress(&|look| look.color = color);
            }
        }

        #[unsafe(method(pick:))]
        fn pick(&self, item: &NSMenuItem) {
            if let Some(sheet) = self.sheet() {
                sheet.picked(item.tag());
            }
        }

        /// The keys of this window come before the ones of the menu bar.
        #[unsafe(method(performKeyEquivalent:))]
        fn key(&self, event: &NSEvent) -> bool {
            let ours = crate::keys::writing(event).and_then(|name| std::ffi::CString::new(name).ok()).map(|name| Sel::register(&name));
            if let Some(ours) = ours {
                // SAFETY: every one of these methods stands below and takes the sender, which may be none.
                let _: *mut AnyObject = unsafe { msg_send![self, performSelector: ours, withObject: None::<&AnyObject>] };
            }
            // SAFETY: the method of the class above takes the same event.
            ours.is_some() || unsafe { msg_send![super(self), performKeyEquivalent: event] }
        }

        /// A file can be dropped anywhere in the window, and not only on the lines of the text.
        #[unsafe(method(draggingEntered:))]
        fn entered(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            // SAFETY: the name is one that AppKit exports.
            let files = info.draggingPasteboard().types().is_some_and(|types| types.containsObject(unsafe { NSPasteboardTypeFileURL }));
            if files { NSDragOperation::Copy } else { NSDragOperation::None }
        }

        #[unsafe(method(performDragOperation:))]
        fn dropped(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            self.sheet().is_some_and(|sheet| sheet.text.take(&info.draggingPasteboard()))
        }

        #[unsafe(method(copyAddress:))]
        fn copy_address(&self, item: &NSMenuItem) {
            let Some(address) = item.representedObject().and_then(|address| address.downcast::<NSString>().ok()) else { return };
            let board = NSPasteboard::generalPasteboard();
            board.clearContents();
            // SAFETY: the name is one that AppKit exports.
            board.setString_forType(&address, unsafe { NSPasteboardTypeString });
        }

        // What the menu bar and its keys reach.
        #[unsafe(method(sendMail:))]
        fn send_mail(&self, _sender: Option<&AnyObject>) { self.with(|sheet| sheet.send(None)); }
        #[unsafe(method(sendLater:))]
        fn send_later(&self, _sender: Option<&AnyObject>) { self.with(Sheet::ask_later); }
        #[unsafe(method(attachFiles:))]
        fn attach_files(&self, _sender: Option<&AnyObject>) { self.with(|sheet| sheet.choose(false)); }
        #[unsafe(method(goToTo:))]
        fn go_to_to(&self, _sender: Option<&AnyObject>) { self.with(|sheet| sheet.go_to(TO)); }
        #[unsafe(method(goToCc:))]
        fn go_to_cc(&self, _sender: Option<&AnyObject>) { self.with(|sheet| sheet.go_to(CC)); }
        #[unsafe(method(goToBcc:))]
        fn go_to_bcc(&self, _sender: Option<&AnyObject>) { self.with(|sheet| sheet.go_to(BCC)); }
        /// Goes to the field that has the keyboard, which can be an address too.
        #[unsafe(method(pastePlainly:))]
        fn paste_plainly(&self, _sender: Option<&AnyObject>) {
            // SAFETY: a text view has this method, and it takes any sender or none.
            _ = unsafe { NSApplication::sharedApplication(self.mtm()).sendAction_to_from(sel!(pasteAsPlainText:), None, None) };
        }
        #[unsafe(method(makeBold:))]
        fn make_bold(&self, _sender: Option<&AnyObject>) { self.with(|sheet| sheet.format(Format::Bold)); }
        #[unsafe(method(makeItalic:))]
        fn make_italic(&self, _sender: Option<&AnyObject>) { self.with(|sheet| sheet.format(Format::Italic)); }
        #[unsafe(method(makeUnderlined:))]
        fn make_under(&self, _sender: Option<&AnyObject>) { self.with(|sheet| sheet.format(Format::Under)); }
        #[unsafe(method(makeStruck:))]
        fn make_struck(&self, _sender: Option<&AnyObject>) { self.with(|sheet| sheet.format(Format::Strike)); }
        #[unsafe(method(makePlain:))]
        fn make_plain(&self, _sender: Option<&AnyObject>) { self.with(|sheet| sheet.format(Format::Clear)); }
        #[unsafe(method(makeLeft:))]
        fn make_left(&self, _sender: Option<&AnyObject>) { self.with(|sheet| sheet.format(Format::Side(Side::Left))); }
        #[unsafe(method(makeCenter:))]
        fn make_center(&self, _sender: Option<&AnyObject>) { self.with(|sheet| sheet.format(Format::Side(Side::Center))); }
        #[unsafe(method(makeRight:))]
        fn make_right(&self, _sender: Option<&AnyObject>) { self.with(|sheet| sheet.format(Format::Side(Side::Right))); }
        #[unsafe(method(makeLink:))]
        fn make_link(&self, _sender: Option<&AnyObject>) { self.with(Sheet::ask_link); }
        #[unsafe(method(makeQuote:))]
        fn make_quote(&self, _sender: Option<&AnyObject>) { self.with(|sheet| sheet.format(Format::Quote)); }
        #[unsafe(method(quoteBack:))]
        fn quote_back(&self, _object: Option<&AnyObject>) { self.with(|sheet| sheet.swap_original(true)); }
        #[unsafe(method(quoteAway:))]
        fn quote_away(&self, _object: Option<&AnyObject>) { self.with(|sheet| sheet.swap_original(false)); }
        #[unsafe(method(makeNumbers:))]
        fn make_numbers(&self, _sender: Option<&AnyObject>) { self.with(|sheet| sheet.format(Format::Numbers)); }
        #[unsafe(method(makeBullets:))]
        fn make_bullets(&self, _sender: Option<&AnyObject>) { self.with(|sheet| sheet.format(Format::Bullets)); }
        #[unsafe(method(moveIn:))]
        fn move_in(&self, _sender: Option<&AnyObject>) { self.with(|sheet| sheet.format(Format::Deeper)); }
        /// While new words are only looked at, the text is not the one that the changes before were made in, so Undo gives up the new words and nothing else.
        #[unsafe(method(undo:))]
        fn undo(&self, _sender: Option<&AnyObject>) {
            self.with(|sheet| if sheet.is_wording() { sheet.unword() } else { _ = sheet.window.undoManager().inspect(|undo| undo.undo()) });
        }
        #[unsafe(method(redo:))]
        fn redo(&self, _sender: Option<&AnyObject>) {
            self.with(|sheet| if !sheet.is_wording() { _ = sheet.window.undoManager().inspect(|undo| undo.redo()) });
        }
        /// Undo and Redo say what they do, as the window would have them.
        #[unsafe(method(validateMenuItem:))]
        fn can(&self, item: &NSMenuItem) -> bool {
            self.may(item)
        }
        #[unsafe(method(moveOut:))]
        fn move_out(&self, _sender: Option<&AnyObject>) { self.with(|sheet| sheet.format(Format::Higher)); }
    }

    // SAFETY: the protocol has no extra conditions.
    unsafe impl NSObjectProtocol for Ground {}

    // SAFETY: the methods have the signatures that AppKit calls.
    unsafe impl NSControlTextEditingDelegate for Ground {
        #[unsafe(method(controlTextDidChange:))]
        fn changed(&self, _note: &NSNotification) {
            self.with(|sheet| {
                sheet.touched();
                sheet.place();
                sheet.name();
            });
        }

        /// Return in the subject goes on to the text.
        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn command(&self, field: &NSControl, _editor: &NSTextView, command: Sel) -> bool {
            let mut ours = false;
            self.with(|sheet| if command == sel!(insertNewline:) && std::ptr::eq(field, &**sheet.subject) {
                sheet.window.makeFirstResponder(Some(&sheet.text));
                ours = true;
            });
            ours
        }
    }

    // SAFETY: the protocol has no extra conditions.
    unsafe impl NSTextFieldDelegate for Ground {}

    // SAFETY: the methods have the signatures that AppKit calls.
    unsafe impl NSTokenFieldDelegate for Ground {
        #[unsafe(method_id(tokenField:completionsForSubstring:indexOfToken:indexOfSelectedItem:))]
        fn complete(&self, field: &NSTokenField, typed: &NSString, _token: NSInteger, chosen: *mut NSInteger) -> Option<Retained<NSArray>> {
            let typed = typed.to_string();
            let found = self.sheet().map(|sheet| sheet.suggest(field, &typed)).unwrap_or_default();
            if !chosen.is_null() {
                // AppKit writes the chosen one over what was typed, so with -1 it only shows the list.
                let first = if found.first().is_some_and(|one| goes_on(&typed, one)) { 0 } else { -1 };
                // SAFETY: AppKit gives a place for the number.
                unsafe { *chosen = first };
            }
            let found: Vec<_> = found.iter().map(|one| NSString::from_str(one)).collect();
            // SAFETY: an array of strings is an array of objects.
            Some(unsafe { Retained::cast_unchecked(NSArray::from_retained_slice(&found)) })
        }

        /// Copied or dragged, a recipient is more than the name that shows.
        #[unsafe(method(tokenField:writeRepresentedObjects:toPasteboard:))]
        fn lift(&self, field: &NSTokenField, people: &NSArray, board: &NSPasteboard) -> bool {
            recipients::lift(field, people.to_vec().iter().filter_map(|one| Some(one.downcast_ref::<NSString>()?.to_string())).collect(), board)
        }

        /// Several at once are a list from elsewhere, which may have names that were split in two.
        #[unsafe(method_id(tokenField:shouldAddObjects:atIndex:))]
        fn add(&self, _field: &NSTokenField, tokens: &NSArray, _at: NSUInteger) -> Retained<NSArray> {
            let all: Vec<String> = tokens.to_vec().iter().filter_map(|one| Some(one.downcast_ref::<NSString>()?.to_string())).collect();
            let all: Vec<_> = gathered(&all).iter().map(|one| NSString::from_str(one)).collect();
            // SAFETY: an array of strings is an array of objects.
            unsafe { Retained::cast_unchecked(NSArray::from_retained_slice(&all)) }
        }

        /// The name hides the address, so a menu on it shows that.
        #[unsafe(method(tokenField:hasMenuForRepresentedObject:))]
        fn has_menu(&self, _field: &NSTokenField, about: &AnyObject) -> bool {
            about.downcast_ref::<NSString>().is_some_and(|whole| !addresses(&whole.to_string()).is_empty())
        }

        #[unsafe(method_id(tokenField:menuForRepresentedObject:))]
        fn menu(&self, _field: &NSTokenField, about: &AnyObject) -> Option<Retained<NSMenu>> {
            let address = about.downcast_ref::<NSString>().and_then(|whole| addresses(&whole.to_string()).into_iter().next()).map(|one| one.1).unwrap_or_default();
            let (menu, address) = (NSMenu::new(self.mtm()), NSString::from_str(&address));
            let head = NSMenuItem::new(self.mtm());
            head.setTitle(&address);
            head.setEnabled(false);
            menu.addItem(&head);
            let copy = NSMenuItem::new(self.mtm());
            copy.setTitle(ns_string!("Copy Address"));
            // SAFETY: this view has `copyAddress:`, which takes the item with a string.
            unsafe {
                copy.setTarget(Some(self));
                copy.setAction(Some(sel!(copyAddress:)));
                copy.setRepresentedObject(Some(&address));
            }
            menu.addItem(&copy);
            Some(menu)
        }

        /// A recipient shows by name, and by address when there is none.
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

    // SAFETY: the methods have the signatures that AppKit calls.
    unsafe impl NSWindowDelegate for Ground {
        #[unsafe(method(windowShouldClose:))]
        fn should_close(&self, _window: &NSWindow) -> bool {
            self.with(Sheet::close);
            false
        }
    }
);

impl Desk {
    fn owner(&self) -> Weak<Sheet> {
        self.ivars().borrow().clone()
    }
}

impl Ground {
    fn may(&self, item: &NSMenuItem) -> bool {
        let (is_undo, is_redo) = (item.action() == Some(sel!(undo:)), item.action() == Some(sel!(redo:)));
        let Some(sheet) = self.sheet().filter(|_| is_undo || is_redo) else { return true };
        let Some(undo) = sheet.window.undoManager() else { return false };
        if sheet.is_wording() {
            item.setTitle(&NSString::from_str(if is_undo { "Undo" } else { "Redo" }));
            return is_undo;
        }
        item.setTitle(&*if is_undo { undo.undoMenuItemTitle() } else { undo.redoMenuItemTitle() });
        if is_undo { undo.canUndo() } else { undo.canRedo() }
    }

    fn sheet(&self) -> Option<Rc<Sheet>> {
        self.ivars().try_borrow().ok()?.upgrade()
    }

    fn with(&self, f: impl FnOnce(&Sheet)) {
        if let Some(sheet) = self.sheet() {
            f(&sheet);
        }
    }
}

define_class!(
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "EmailDesk"]
    #[ivars = RefCell<Weak<Sheet>>]
    /// Scrolls the text and the older mail under it together.
    pub struct Desk;

    impl Desk {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, dirty: NSRect) {
            let Some(sheet) = self.ivars().borrow().upgrade() else { return };
            let Some(pen) = Pen::current() else { return };
            let pages = sheet.pages.borrow().clone();
            for (page, top) in pages.iter().zip(sheet.tops()) {
                if let Some(page) = page {
                    with_window(|w| scenes::draw(&pen, page, &w.reader.pictures, sheet.quoted.get(), (SIDE, top), dirty, None, &[]));
                }
            }
        }

        /// A click under the text goes to its end.
        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, _event: &NSEvent) {
            if let Some(sheet) = self.ivars().borrow().upgrade() {
                sheet.window.makeFirstResponder(Some(&sheet.text));
            }
        }
    }
);

/// What a menu of this window means: the hundreds say which one it is.
const FONT: isize = 100;
const SIZE: isize = 200;
const TEMPLATE: isize = 300;
const SIGNATURE: isize = 400;
const REMIND: isize = 500;
const CHASE: isize = 600;
const DEED: isize = 700;
/// The last one, because there can be more than a hundred.
const ACCOUNT: isize = 1000;

fn each(field: &NSTokenField) -> Vec<String> {
    let all = field.objectValue().and_then(|all| all.downcast::<NSArray>().ok()).map(|all| all.to_vec()).unwrap_or_default();
    all.iter().filter_map(|one| Some(one.downcast_ref::<NSString>()?.to_string())).collect()
}

fn line(field: &NSTokenField) -> String {
    each(field).join(", ")
}

fn put(field: &NSTokenField, all: &[String]) {
    let all: Vec<_> = all.iter().map(|one| NSString::from_str(one)).collect();
    // SAFETY: a token field takes an array of strings.
    unsafe { field.setObjectValue(Some(&NSArray::from_retained_slice(&all))) };
}

/// These people were dragged from one field to another of the same mail.
pub fn hand_over(from: &Retained<NSTokenField>, to: &Recipients, moved: Vec<String>) {
    let (from, to) = (from.clone(), to.retain());
    let act = RcBlock::new(move || {
        let has = |sheet: &Sheet, one: &NSTokenField| sheet.fields.iter().any(|field| std::ptr::eq::<NSTokenField>(&***field, one));
        let Some(sheet) = OPEN.with_borrow(|all| all.iter().find(|sheet| has(sheet, &from) && has(sheet, &to)).cloned()) else { return };
        // Leaving a field turns what was typed into a recipient, and gives back the one editor that all fields share.
        sheet.window.makeFirstResponder(None);
        let (left, there) = people::hand_over(&each(&from), &each(&to), &moved);
        put(&from, &left);
        put(&to, &there);
        sheet.touched();
        sheet.place();
        sheet.name();
        sheet.window.makeFirstResponder(Some(&to));
        // Behind the last one, because a field that gets the keyboard chooses everybody in it, and the next letter would replace them.
        // SAFETY: the method takes any sender.
        to.currentEditor().inspect(|editor| unsafe { let () = msg_send![&**editor, moveToEndOfDocument: None::<&AnyObject>]; });
    });
    // Only once the drag is over: until then AppKit still holds the field that it came from. The usual mode does not run while something is dragged.
    // SAFETY: the block runs on this same thread, and AppKit exports the name.
    unsafe { NSRunLoop::mainRunLoop().performInModes_block(&NSArray::from_slice(&[NSDefaultRunLoopMode]), &act) };
}

fn fill(field: &NSTokenField, people: &str) {
    put(field, &addresses(people).iter().map(|(name, address)| person(name, address)).collect::<Vec<_>>());
}

/// Text of the model as lines that can be edited, with an empty one between two paragraphs. The points of a list stay together.
/// This signature as it stands under a text.
pub fn signature(which: Option<usize>) -> String {
    let html = settings::with(|settings| which.and_then(|n| settings.signatures.get(n)).map(|one| one.html.clone())).unwrap_or_default();
    if html.is_empty() { String::new() } else { format!("<div class=\"mailwoot_quote\"><br>{html}</div>") }
}

fn plain(text: &str) -> Vec<Line> {
    let mut all: Vec<Line> = vec![];
    let mut before = "";
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        if !before.is_empty() && !(line.starts_with(['-', '*', '\u{2022}']) && before.starts_with(['-', '*', '\u{2022}'])) {
            all.push(Line::default());
        }
        all.push(Line { pieces: vec![Piece::Text(line.into(), Look::default())], ..Line::default() });
        before = line;
    }
    all
}

fn random() -> String {
    let mut random = [0_u8; 16];
    // SAFETY: the system fills as many bytes as it is told.
    unsafe { libc::getentropy(random.as_mut_ptr().cast(), random.len()) };
    random.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn milliseconds() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_millis() as i64)
}

/// The names that a person's own accounts have in a mail: number, name and address.
/// Every address that the person can send from: the account, their name and the address.
pub fn accounts() -> Vec<(u16, String, String)> {
    let mut all = vec![];
    with_mails(|mails| settings::with(|settings| for own in mails.accounts.borrow().iter() {
        let sender = settings.sender(&own.address);
        all.push((own.id, sender.clone(), own.address.clone()));
        all.extend(settings.aliases(&own.address).into_iter().map(|(name, address)| (own.id, if name.is_empty() { sender.clone() } else { name }, address)));
    }));
    all
}

/// Puts everything in the windows for writing where the look of now wants it.
pub fn arrange() {
    OPEN.with_borrow(Clone::clone).iter().for_each(|sheet| sheet.place());
}

/// The settings say otherwise now how macOS helps while somebody types.
pub fn help() {
    OPEN.with_borrow(Clone::clone).iter().for_each(|sheet| sheet.text.help());
}

/// Whether this is what lies under everything in a window for writing.
pub fn is_ground(view: &NSView) -> bool {
    view.downcast_ref::<Ground>().is_some()
}

/// A new Message-ID without its brackets, for a mail from this address.
pub fn marker(address: &str) -> String {
    format!("{}@{}", random(), address.split('@').nth(1).unwrap_or("mail.invalid"))
}

/// A link in a mail or on a page wants a mail to be written.
pub fn write_to(link: &str) {
    let (about, _) = compose::mailto(link);
    open(Start::New);
    let Some(sheet) = OPEN.with_borrow(|all| all.last().cloned()) else { return };
    for (n, people) in [(TO, &about.to), (CC, &about.cc), (BCC, &about.bcc)] {
        if !people.is_empty() {
            fill(&sheet.fields[n], people);
            let mut shown = sheet.shown.get();
            shown[n] = true;
            sheet.shown.set(shown);
        }
    }
    sheet.subject.setStringValue(&NSString::from_str(&about.subject));
    if !about.html.is_empty() {
        sheet.text.insert(&rich::from_html(&about.html), &sheet.source());
    }
    sheet.place();
}

/// Opens a window with a mail from this account that is written already. The person reads it, changes it and sends it.
pub fn write_for(account: &str, to: &str, subject: &str, text: &str) {
    new_for(account, to, subject, text);
}

/// The same, and gives the marker of that mail.
pub fn new_for(account: &str, to: &str, subject: &str, text: &str) -> Option<String> {
    begun_for(account, to, subject, text, true)
}

/// The same for the small window over other apps, where the person has read this mail already. Unless it is to be `seen` it stays out of sight, as in `from_page`, until `send_now` finds something to ask.
pub fn begun_for(account: &str, to: &str, subject: &str, text: &str, seen: bool) -> Option<String> {
    let sheet = opened_as(Start::New, seen)?;
    if let Some(n) = sheet.accounts.iter().position(|own| own.2.eq_ignore_ascii_case(account)) {
        sheet.send_from(n);
    }
    sheet.subject.setStringValue(&NSString::from_str(subject));
    Some(sheet.has_come(to, text))
}

/// The same with an answer to this mail, whose text is here already. It goes to these people, whoever else the mail was for.
pub fn answer_for(mail: u32, to: &str, text: &str) -> Option<String> {
    opened(Start::Answer(mail, false)).map(|sheet| sheet.has_come(to, text))
}

/// The same for the pages of Needs You and Follow Up, where the person has written this answer or read it: a new one to `mail`, or the `draft` that is there already with these words in it. It stays out of sight unless
/// it is to be `seen`, and comes into sight by itself when there is something to ask. Nothing leaves before `send_now`.
pub fn from_page(mail: u32, draft: Option<u32>, text: Option<&str>, seen: bool) -> Option<String> {
    let sheet = opened_as(draft.map_or(Start::Answer(mail, false), Start::Draft), seen)?;
    if draft.is_some() {
        // Its own words come in a moment, and these take their place.
        *sheet.instead.borrow_mut() = text.map(Into::into);
        let mut marker = String::new();
        with_mails(|mails| marker = draft.map(|draft| mails.marker_of(draft)).unwrap_or_default());
        if !marker.is_empty() {
            *sheet.marker.borrow_mut() = marker;
        }
    } else if let Some(text) = text {
        sheet.text.insert(&rich::from_html(&engine::message::to_html(text)), &sheet.source());
        sheet.place();
        sheet.touched();
    }
    Some(sheet.marker.borrow().clone())
}

/// Brings the window with this mail to the front, or opens its draft. Says whether there is one of them. The outbox forgets the marker of a draft after a day.
pub fn go_on(marker: &str) -> bool {
    if let Some(sheet) = find(marker).filter(|sheet| !sheet.away.get()) {
        sheet.window.makeKeyAndOrderFront(None);
        return true;
    }
    let (mut draft, mut stuck) = (None, None);
    with_mails(|mails| (draft, stuck) = (mails.marked(marker), mails.unsent().into_iter().find(|one| one.marker == marker)));
    match (&stuck, draft) {
        (Some(stuck), _) => open_unsent(stuck),
        (None, Some(draft)) => open(Start::Draft(draft)),
        (None, None) => return false,
    }
    true
}

/// The person has read this mail elsewhere in the app and sends it. What stands in the way of that is told in its window.
pub fn send_now(marker: &str) {
    find(marker).inspect(|sheet| sheet.send(None));
}

/// Whether the mail with this marker is on its way, and its window has nothing to ask.
pub fn is_off(marker: &str) -> bool {
    find(marker).is_none_or(|sheet| sheet.away.get())
}

/// Puts the cursor into the text of the window that was opened last, for the demo.
pub fn into_text() {
    OPEN.with_borrow(|all| if let Some(sheet) = all.last() { _ = sheet.window.makeFirstResponder(Some(&sheet.text)) });
}

/// The person deleted these drafts elsewhere. Their windows close, unless there is something in them that is not saved yet.
pub fn let_go(drafts: &[(u32, String)]) {
    for sheet in OPEN.with_borrow(Clone::clone) {
        if !sheet.away.get() && sheet.version.get() == sheet.saved.get() && drafts.iter().any(|(mail, marker)| sheet.is_about(*mail, marker)) {
            sheet.forget();
        }
    }
}

/// Opens a mail that did not leave, with everything that was written, and says why it did not.
pub fn open_unsent(one: &Unsent) {
    if crate::agents::wait_for_draft(None, &one.marker) { return; }
    if one.uncertain && !one.stuck {
        return crate::toast::warn("Checking whether this message was sent. Look in Sent before trying again.");
    }
    // One that still waits must not leave while the person changes it.
    if !one.stuck {
        with_mails(|mails| mails.tell(Event::Hold(one.account, one.marker.clone())));
    }
    match find(&one.marker) {
        Some(sheet) if sheet.away.get() && one.stuck => sheet.appear(),
        Some(sheet) if sheet.away.get() => sheet.come_back(),
        Some(sheet) => sheet.window.makeKeyAndOrderFront(None),
        None => open(Start::Unsent(one.id)),
    }
    // The word about it can still stand there from the first time.
    if let Some(sheet) = find(&one.marker).filter(|sheet| one.stuck && sheet.window.attachedSheet().is_none()) {
        let (title, why) = reason(one.draft, &one.why);
        sheet.tell(title, &why);
    }
}

/// What the person hears about a mail that did not leave, or a draft that could not be saved.
pub fn reason(draft: bool, why: &str) -> (&'static str, String) {
    if !draft && why.is_empty() {
        return ("Delivery is unconfirmed", "Check Sent before sending again. Mailwoot will not automatically resend this message.".into());
    }
    let title = if draft { "This draft could not be saved" } else { "This message was not sent" };
    (title, match why {
        "" if draft => "Your mail service did not accept it. It is still on this Mac.".into(),
        NO_ACCOUNT => "Its account is no longer in Mailwoot. Choose another sender in From, and try again.".into(),
        why => format!("Your mail service answered: \u{201c}{}\u{201d}", why.trim_end_matches('.')),
    })
}

/// This draft could not be saved at the mail service. Its window says so once for each reason, and not again while the person types on.
pub fn unkept(marker: &str, why: &str) {
    if let Some(sheet) = find(marker).filter(|sheet| !sheet.away.get() && sheet.refused.replace(why.into()) != why) {
        let (title, why) = reason(true, why);
        sheet.tell(title, &why);
    }
}

/// A time to answer that begins when the mail leaves: moved on by what is left until then, or with -1 back again.
fn moved(remind: u32, leaves: Option<i64>, way: i64) -> u32 {
    let by = leaves.map_or(0, |when| (when - milliseconds()).max(0) / 1000);
    if remind == 0 { 0 } else { u32::try_from((i64::from(remind) + way * by).max(1)).unwrap_or(u32::MAX) }
}

/// Whether a window to write in is on the screen.
pub fn busy_window() -> bool {
    OPEN.with_borrow(|all| all.iter().any(|sheet| sheet.window.isVisible()))
}

/// Opens a window to write in.
pub fn open(start: Start) {
    opened(start);
}

/// The same, and gives the window where it is a new one.
fn opened(start: Start) -> Option<Rc<Sheet>> {
    opened_as(start, true)
}

fn opened_as(start: Start, seen: bool) -> Option<Rc<Sheet>> {
    let mtm = MainThreadMarker::new()?;
    if let Start::Draft(mail) = start {
        // A draft that is open already comes to the front instead of opening twice.
        // Its number is another one after every time that it was saved, and its marker stays.
        let mut marker = String::new();
        with_mails(|mails| marker = mails.marker_of(mail));
        if crate::agents::wait_for_draft(Some(mail), &marker) { return None; }
        if let Some(sheet) = OPEN.with_borrow(|all| all.iter().find(|sheet| sheet.is_about(mail, &marker)).cloned()) {
            // One that is on its way out is held back before anybody changes it.
            if sheet.away.get() { take_back(&sheet.marker.borrow().clone()) } else { sheet.window.makeKeyAndOrderFront(None) }
            return None;
        }
    }
    if let Start::Answer(mail, _) | Start::Forward(mail) = start
        && !crate::deed::has_text(&[mail], move || open(start))
    {
        return None;
    }
    let own = accounts();
    if own.is_empty() {
        crate::say("Add an account first", "A message needs an account to be sent from.", None);
        return None;
    }
    let sheet = Sheet::new(mtm, own);
    OPEN.with_borrow_mut(|all| all.push(sheet.clone()));
    sheet.begin(start);
    if seen {
        sheet.window.makeKeyAndOrderFront(None);
    }
    sheet.size.set(sheet.inside());
    crate::measure::log("composer open");
    Some(sheet)
}

impl Sheet {
    fn new(mtm: MainThreadMarker, accounts: Vec<(u16, String, String)>) -> Rc<Self> {
        let mut around = rect(0.0, 0.0, 1100.0, 640.0);
        with_window(|w| around = w.window.frame());
        let others = OPEN.with_borrow(Vec::len) as f64 * 24.0;
        // As large as the person left the last one, as far as the screen has room for that and for the bar at the top.
        let mut screen = NSScreen::mainScreen(mtm).map_or(around, |screen| screen.visibleFrame());
        with_window(|w| if let Some(own) = w.window.screen() { screen = own.visibleFrame() });
        let own = settings::with(|settings| settings.writing_size).map(|(wide, high)| (wide.min(screen.size.width).max(LEAST.0), high.min(screen.size.height - TOP).max(LEAST.1)));
        let (wide, high) = own.unwrap_or((around.size.width.min(1100.0), 620.0_f64.min(around.size.height)));
        let (mut x, mut y) = (around.origin.x + (around.size.width - wide) / 2.0 + others, around.origin.y + (around.size.height - high) / 2.0 - others);
        if own.is_some() {
            x = x.min(screen.origin.x + screen.size.width - wide).max(screen.origin.x);
            y = y.min(screen.origin.y + screen.size.height - high - TOP).max(screen.origin.y);
        }
        let area = rect(x, y, wide, high);
        let how = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Miniaturizable | NSWindowStyleMask::Resizable;
        // SAFETY: the usual way to make a window. This program keeps it for as long as it needs it, so AppKit may not release it.
        let window = unsafe {
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), area, how, NSBackingStoreType::Buffered, false);
            window.setReleasedWhenClosed(false);
            window
        };
        window.setTitle(&NSString::from_str("New Message"));
        window.setMinSize(NSSize::new(LEAST.0, LEAST.1));
        // SAFETY: the usual way to make a view.
        let ground: Retained<Ground> = unsafe { msg_send![super(Ground::alloc(mtm).set_ivars(RefCell::new(Weak::new()))), initWithFrame: rect(0.0, 0.0, wide, high)] };
        // SAFETY: the usual way to make a view.
        let desk: Retained<Desk> = unsafe { msg_send![super(Desk::alloc(mtm).set_ivars(RefCell::new(Weak::new()))), initWithFrame: rect(0.0, 0.0, wide, 200.0)] };
        ground.setWantsLayer(true);
        // SAFETY: the name is one that AppKit exports.
        ground.registerForDraggedTypes(&NSArray::from_slice(&[unsafe { NSPasteboardTypeFileURL }]));
        window.setContentView(Some(&ground));
        let heads = std::array::from_fn(|n| {
            // SAFETY: the usual way to make a view.
            let head: Retained<Head> = unsafe { msg_send![super(Head::alloc(mtm).set_ivars(n)), initWithFrame: rect(0.0, 0.0, wide, ROW)] };
            ground.addSubview(&head);
            head
        });

        let usual = NSFont::systemFontOfSize(14.0);
        let bare = |field: &NSTextField| {
            field.setFont(Some(&usual));
            field.setBezeled(false);
            field.setBordered(false);
            field.setDrawsBackground(false);
            field.setFocusRingType(NSFocusRingType::None);
            ground.addSubview(field);
        };
        crate::capsule::round();
        let fields = ["To", "Cc", "Bcc"].map(|name| {
            let field = Recipients::new(mtm, rect(TEXT, 0.0, 200.0, 24.0));
            bare(&field);
            field.setCompletionDelay(0.05);
            recipients::split(&field);
            field.setTokenStyle(NSTokenStyle::Rounded);
            field.setAccessibilityLabel(Some(&NSString::from_str(name)));
            // SAFETY: the ground lives as long as its fields.
            unsafe { field.setDelegate(Some(ProtocolObject::from_ref(&*ground))) };
            field
        });
        let subject = NSTextField::initWithFrame(NSTextField::alloc(mtm), rect(TEXT - 2.0, 0.0, 200.0, 20.0));
        bare(&subject);
        subject.setAccessibilityLabel(Some(&NSString::from_str("Subject")));
        if let Some(cell) = subject.cell() {
            cell.setScrollable(true);
        }
        // SAFETY: the ground lives as long as its fields.
        unsafe { subject.setDelegate(Some(ProtocolObject::from_ref(&*ground))) };
        let text = Editor::new(mtm, rect(SIDE - INSIDE, 12.0, wide - 2.0 * (SIDE - INSIDE), 40.0));
        desk.addSubview(&text);
        let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), rect(0.0, 0.0, wide, 200.0));
        scroll.setHasVerticalScroller(true);
        scroll.setScrollerStyle(NSScrollerStyle::Overlay);
        scroll.setDrawsBackground(false);
        scroll.setDocumentView(Some(&desk));
        ground.addSubview(&scroll);
        crate::panes::enlarge(&scroll);
        window.setDelegate(Some(ProtocolObject::from_ref(&*ground)));

        let this = Rc::new(Self {
            mtm, window, fields, subject, scroll, desk, text, buttons: OnceCell::new(), bar: OnceCell::new(), shown: Cell::new([true, true, false]), accounts, account: Cell::new(0),
            marker: RefCell::default(), thread: Cell::new(None), origin: RefCell::default(), old: Cell::new(false), files: RefCell::default(), quote: RefCell::default(),
            folded: Cell::new(false), lifted: RefCell::default(), pages: RefCell::default(), original: OnceCell::new(), quoted: Cell::new(0), people: OnceCell::new(), follows: RefCell::default(), version: Cell::new(0), saved: Cell::new(0), written: Cell::new(false), written_here: Cell::new(false),
            waiting: Cell::new(0), due: Cell::new(None), away: Cell::new(false), signed: RefCell::default(), instead: RefCell::default(), typed: RefCell::default(), heads, leaves: Cell::new(0), later: Cell::new(None), held: Cell::new(false), to_all: Cell::new(None), size: Cell::new(NSSize::ZERO), remind: Cell::new(0), turns: Cell::new(None), word: RefCell::default(), told: Cell::new(None), first: RefCell::default(), refused: RefCell::default(),
        });
        *ground.ivars().borrow_mut() = Rc::downgrade(&this);
        *this.desk.ivars().borrow_mut() = Rc::downgrade(&this);
        this.make_buttons(&ground);
        // The text view calls these while it changes, so each looks for the window again and holds nothing.
        let (one, two, three) = (Rc::downgrade(&this), Rc::downgrade(&this), Rc::downgrade(&this));
        this.text.ivars().changed.replace(Some(Box::new(move || if let Some(sheet) = one.upgrade() { sheet.touched(); sheet.word_typed(); })));
        this.text.ivars().sized.replace(Some(Box::new(move || if let Some(sheet) = two.upgrade() { sheet.fit() })));
        let four = Rc::downgrade(&this);
        this.text.ivars().moved.replace(Some(Box::new(move || if let Some(sheet) = four.upgrade() { sheet.show_look(); sheet.word_moved(); })));
        let five = Rc::downgrade(&this);
        this.text.ivars().escaped.replace(Some(Box::new(move || five.upgrade().is_some_and(|sheet| sheet.word_escaped()))));
        this.text.ivars().given.replace(Some(Box::new(move |given| if let Some(sheet) = three.upgrade() { sheet.given(given) })));
        this
    }

    /// Apple keeps the bottom of a window free of what matters, because a window often stands half below the screen.
    fn make_bar(self: &Rc<Self>) {
        let act = |f: fn(&Self)| -> Rc<dyn Fn()> {
            let weak = Rc::downgrade(self);
            Rc::new(move || if let Some(sheet) = weak.upgrade() { f(&sheet) })
        };
        let weak = Rc::downgrade(self);
        let more = move |menu: &NSMenu| if let Some(sheet) = weak.upgrade() { sheet.more(menu) };
        let items = vec![
            Item::Stretch,
            Item::Star(reword::NAME, reword::HINT, act(Self::turn_word)),
            Item::Space,
            Item::Press(FORMAT, "Show or hide the fonts, lists and colors", "textformat", Rc::new(|| {
                settings::change(|settings| settings.shows_format = !settings.shows_format);
                arrange();
            })),
            Item::Press("Attach Files", "Attach files (\u{21e7}\u{2318}A)", "paperclip", act(|s| s.choose(false))),
            Item::Menu("More", "ellipsis", Rc::new(more)),
            Item::Space,
            Item::Press("Send Later", "Send later", "clock", act(Self::ask_later)),
            Item::Main("Send", "Send (\u{2318}\u{21a9})", "paperplane.fill", act(|s| s.send(None))),
        ];
        self.bar.set(Bar::new(&self.window, "writing", items)).ok();
    }

    fn make_buttons(self: &Rc<Self>, ground: &NSView) {
        let there = Rc::downgrade(self);
        let make = |style: Style, about: &str, press: fn(&Self)| {
            let there = there.clone();
            let button = Button::new(self.mtm, rect(SIDE, 0.0, 100.0, UNDER), None, "", about, style, false, move || if let Some(sheet) = there.upgrade() { press(&sheet) });
            button.setHidden(true);
            self.desk.addSubview(&button);
            button
        };
        let _ = self.original.set([make(Style::Fold, "", Self::turn_original), make(Style::Quiet, "Puts it into your text, where you can shorten or change it. Its layout becomes simpler.", Self::lift_original)]);
        let mtm = self.mtm;
        let act = |f: fn(&Self)| {
            let weak = Rc::downgrade(self);
            move || if let Some(sheet) = weak.upgrade() { f(&sheet) }
        };
        let mut all = vec![];
        let mut keep = |button: Retained<Button>| {
            ground.addSubview(&button);
            all.push(button.clone());
            button
        };
        // The middles come from docs/edison-look.md; the height is set when everything is placed.
        let mut icon = |x: f64, icon: crate::button::Pick, hint: &str, f: fn(&Self)| keep(Button::icon(mtm, (x, 0.0), icon, 18.0, hint, act(f)));
        let bold = icon(27.0, |i| &i.bold, "Bold (\u{2318}B)", |s| s.format(Format::Bold));
        let italic = icon(61.0, |i| &i.italic, "Italic (\u{2318}I)", |s| s.format(Format::Italic));
        let under = icon(95.0, |i| &i.underline, "Underline (\u{2318}U)", |s| s.format(Format::Under));
        let strike = icon(129.0, |i| &i.strike, "Strikethrough", |s| s.format(Format::Strike));
        icon(163.0, |i| &i.clear, "Clear formatting", |s| s.format(Format::Clear));
        icon(434.0, |i| &i.emoji, "Emoji", |s| {
            s.window.makeFirstResponder(Some(&s.text));
            NSApplication::sharedApplication(s.mtm).orderFrontCharacterPalette(None);
        });
        icon(468.0, |i| &i.link, "Link (\u{2318}K)", Self::ask_link);
        icon(502.0, |i| &i.deeper, "Indent (\u{2318}])", |s| s.format(Format::Deeper));
        icon(536.0, |i| &i.higher, "Outdent (\u{2318}[)", |s| s.format(Format::Higher));
        let sides = [
            icon(570.0, |i| &i.left, "Align left", |s| s.format(Format::Side(Side::Left))),
            icon(604.0, |i| &i.center, "Align center", |s| s.format(Format::Side(Side::Center))),
            icon(638.0, |i| &i.right, "Align right", |s| s.format(Format::Side(Side::Right))),
        ];
        let quote = icon(672.0, |i| &i.quote, "Quote (\u{21e7}\u{2318}9)", |s| s.format(Format::Quote));
        let code = icon(706.0, |i| &i.code, "Code", |s| s.format(Format::Code));
        let numbers = icon(740.0, |i| &i.numbers, "Numbered list (\u{21e7}\u{2318}7)", |s| s.format(Format::Numbers));
        let bullets = icon(774.0, |i| &i.bullets, "Bulleted list (\u{21e7}\u{2318}8)", |s| s.format(Format::Bullets));
        // The square with the colour is drawn over it.
        let color: crate::button::Pick = |i| &i.square;
        icon(197.0, color, "Text color", |s| {
            s.window.makeFirstResponder(Some(&s.text));
            NSColorPanel::sharedColorPanel(s.mtm).orderFront(None);
        });
        let menu = |x: f64, wide: f64, text: &str, hint: &str, f: fn(&Self)| Button::new(mtm, rect(x, 0.0, wide, 30.0), None, text, hint, Style::Quiet, true, act(f));
        let font = keep(menu(228.0, 118.0, FONTS[0], "Font", |s| s.menu(FONT, &FONTS.map(String::from), |b| &b.font)));
        let size = keep(menu(356.0, 54.0, "14", "Size", |s| s.menu(SIZE, &SIZES.map(|size| size.to_string()), |b| &b.size)));
        let cc = keep(Button::new(mtm, rect(0.0, 0.0, 40.0, 28.0), None, "Cc", "Add Cc (\u{21e7}\u{2318}C)", Style::Quiet, false, act(|s| s.go_to(CC))));
        let bcc = keep(Button::new(mtm, rect(0.0, 0.0, 44.0, 28.0), None, "Bcc", "Add Bcc (\u{21e7}\u{2318}B)", Style::Quiet, false, act(|s| s.go_to(BCC))));
        let signature = keep(Button::icon(mtm, (0.0, 0.0), |i| &i.signature, 23.0, "Signature", act(Self::ask_signature)));
        let several = self.accounts.len() > 1;
        let hint = if several { "Choose the account that sends this message" } else { "" };
        let from = keep(Button::new(mtm, rect(TEXT, 0.0, 200.0, 28.0), None, "", hint, Style::Person, several, act(|s| {
            let names: Vec<String> = s.accounts.iter().map(|(_, name, address)| if name.is_empty() { address.clone() } else { format!("{name}  {address}") }).collect();
            s.menu(ACCOUNT, &names, |b| &b.from);
        })));
        self.buttons.set(Buttons { all, from, bold, italic, under, strike, font, size, quote, code, numbers, bullets, sides, bcc, cc, signature, files: RefCell::default() }).ok();
    }

    fn account(&self) -> &(u16, String, String) {
        &self.accounts[self.account.get().min(self.accounts.len() - 1)]
    }

    /// The line that says which account sends this.
    fn show_from(&self) {
        let (Some(b), (_, name, address)) = (self.buttons.get(), self.account()) else { return };
        b.from.says(&if name.is_empty() || name == address { address.clone() } else { format!("{name}\n{address}") });
        self.place();
    }

    fn people(&self) -> &People {
        self.people.get_or_init(crate::planner::people)
    }

    /// Whom the typed letters can mean, without those who stand in this field already. Who is in another one is still found.
    fn suggest(&self, field: &NSTokenField, typed: &str) -> Vec<String> {
        let known: Vec<String> = addresses(&line(field)).into_iter().map(|(_, address)| address).collect();
        let known: Vec<&str> = known.iter().map(String::as_str).collect();
        self.people().suggest(typed, when::now(), &known, 8).iter().map(|one| person(&one.name, &one.address)).collect()
    }

    /// Puts what there is so far into the window, and asks Gmail for the rest.
    fn begin(self: &Rc<Self>, start: Start) {
        self.make_bar();
        let mine: Vec<String> = self.accounts.iter().map(|(_, _, address)| address.clone()).collect();
        let mut place = None;
        with_window(|w| place = w.place().account);
        let first = place.or_else(|| settings::with(|settings| {
            let address = settings.default_account.clone();
            self.accounts.iter().find(|own| own.2 == address).map(|own| own.0)
        }));
        let about = match start { Start::New | Start::Unsent(_) => None, Start::Answer(mail, _) | Start::Forward(mail) | Start::Draft(mail) => Some(mail) };
        let mut head = None;
        if let Some(mail) = about {
            with_mails(|mails| head = mails.about(mail));
            self.quoted.set(mail);
        }
        let account = head.as_ref().map(|(account, ..)| *account).or(first);
        self.account.set(account.and_then(|id| self.accounts.iter().position(|own| own.0 == id)).unwrap_or(0));
        if let (Start::Answer(..) | Start::Forward(_), Some((_, _, _, origin, _))) = (start, &head) {
            self.send_as(&[&origin.from, &origin.to, &origin.cc]);
        }
        self.show_from();
        *self.marker.borrow_mut() = marker(&self.account().2);
        match (start, head) {
            (Start::Unsent(id), _) => {
                self.window.setTitle(&NSString::from_str("Not Sent"));
                // The outbox has all of it, so nothing has to come from anywhere.
                let (mut found, mut account) = (None, None);
                with_mails(|mails| {
                    account = mails.unsent().into_iter().find(|one| one.id == id).map(|one| one.account);
                    found = mails.begun(id);
                });
                self.account.set(account.and_then(|id| self.accounts.iter().position(|own| own.0 == id)).unwrap_or(0));
                self.show_from();
                self.written_here.set(true);
                self.waiting.set(self.waiting.get() + 1);
                self.loaded(0, start, found);
            }
            (Start::New, _) | (_, None) => {
                let (cc, bcc) = settings::with(|settings| settings.copies(&self.account().2));
                fill(&self.fields[CC], &cc);
                fill(&self.fields[BCC], &bcc);
                let lines = settings::with(|settings| settings.show_cc_and_bcc.clone());
                self.shown.set([true, lines != "none" || !cc.is_empty(), lines == "cc+bcc" || !bcc.is_empty()]);
                self.sign(settings::with(|settings| settings.signature_of(&self.account().2)));
                self.window.makeFirstResponder(Some(&self.fields[TO]));
            }
            (Start::Draft(mail), Some(_)) => {
                self.old.set(true);
                self.window.setTitle(&NSString::from_str("Draft"));
                self.load(mail, start);
            }
            (start, Some((_, thread, date, origin, html))) => {
                let mine: Vec<&str> = mine.iter().map(String::as_str).collect();
                let when = when::in_full(date);
                let forward = matches!(start, Start::Forward(_));
                self.set_answer(start, &origin, &mine);
                self.subject.setStringValue(&NSString::from_str(&prefixed(&origin.subject, if forward { "Fwd:" } else { "Re:" })));
                *self.first.borrow_mut() = self.heads_now();
                if let Some(subject) = Some(self.subject.stringValue().to_string()).filter(|subject| !subject.is_empty()) {
                    self.window.setTitle(&NSString::from_str(&subject));
                }
                if forward {
                    *self.quote.borrow_mut() = rich::forwarded(&origin, &when, &html);
                } else {
                    self.thread.set(Some(thread));
                    self.to_all.set(if let Start::Answer(_, all) = start { Some(all) } else { None });
                    *self.origin.borrow_mut() = Some(origin.clone());
                    if settings::with(|settings| settings.include_original) {
                        *self.quote.borrow_mut() = rich::quoted(&origin, &when, &html);
                    }
                }
                self.sign(settings::with(|settings| settings.signature_of(&self.account().2)));
                self.fold();
                self.load(about.expect("a mail is answered"), start);
                let first = if forward { &*self.fields[TO] as &NSView } else { &self.text };
                self.window.makeFirstResponder(Some(first));
            }
        }
        self.lay_quote();
        self.place();
        self.show_look();
        self.saved.set(self.version.get());
    }

    /// An alias shares its account with the main address, so the mail itself says which of them it is about.
    fn send_as(&self, lines: &[&str]) {
        let account = self.account().0;
        let mine: Vec<&str> = self.accounts.iter().map(|own| if own.0 == account { &*own.2 } else { "" }).collect();
        compose::own_in(&mine, lines).inspect(|n| self.account.set(*n));
    }

    /// The people of this answer by itself, now and when it turns to all or back. Nothing where that is the same.
    fn other_way(&self) -> Option<[(String, String); 2]> {
        let (all, origin) = (self.to_all.get()?, self.origin.borrow());
        let mine: Vec<&str> = self.accounts.iter().map(|own| &*own.2).collect();
        let both = [all, !all].map(|all| origin.as_ref().map(|origin| origin.answer(&mine, all)).unwrap_or_default());
        (both[0] != both[1]).then_some(both)
    }

    /// Makes an answer to one person one to everybody, or the other way round. The text stays, and so does whom the person has added.
    fn turn_around(&self) {
        // Leaving a field turns what was typed into a recipient.
        self.window.makeFirstResponder(None);
        let (Some([was, new]), untouched) = (self.other_way(), *self.first.borrow() == self.heads_now()) else { return };
        let [to, cc] = compose::turned([each(&self.fields[TO]), each(&self.fields[CC])], &line(&self.fields[BCC]), &was, &new);
        put(&self.fields[TO], &to);
        put(&self.fields[CC], &cc);
        let mut shown = self.shown.get();
        shown[CC] |= !cc.is_empty();
        self.shown.set(shown);
        self.to_all.set(self.to_all.get().map(|all| !all));
        if untouched {
            *self.first.borrow_mut() = self.heads_now();
        }
        self.place();
        self.touched();
        self.window.makeFirstResponder(Some(&self.text));
    }

    fn set_answer(&self, start: Start, origin: &Origin, mine: &[&str]) {
        let (to, cc) = if let Start::Answer(_, all) = start { origin.answer(mine, all) } else { Default::default() };
        let (own_cc, own_bcc) = settings::with(|settings| settings.copies(&self.account().2));
        let cc = [cc, own_cc].into_iter().filter(|line| !line.is_empty()).collect::<Vec<_>>().join(", ");
        fill(&self.fields[TO], &to);
        fill(&self.fields[CC], &cc);
        fill(&self.fields[BCC], &own_bcc);
        self.shown.set([true, !cc.is_empty(), !own_bcc.is_empty()]);
        *self.first.borrow_mut() = self.heads_now();
    }

    /// Gets the headers and the files of the mail that this one begins with.
    fn load(self: &Rc<Self>, mail: u32, start: Start) {
        self.waiting.set(self.waiting.get() + 1);
        let marker = self.marker.borrow().clone();
        with_mails(|mails| mails.tell(Event::Whole(mail, Box::new(move |whole| {
            let found = whole.map(|whole| (whole.origin(), whole.letter(), whole.files()));
            DispatchQueue::main().exec_async(move || {
                if let Some(sheet) = find(&marker) {
                    sheet.loaded(mail, start, found);
                }
            });
        }))));
    }

    fn loaded(&self, mail: u32, start: Start, found: Option<(Origin, (String, Letter), Vec<Attached>)>) {
        let Some((origin, (marker, letter), files)) = found else {
            self.waiting.set(self.waiting.get() - 1);
            match start {
                Start::Draft(_) | Start::Unsent(_) => {
                    self.tell("This draft cannot be opened now", "Mailwoot could not fetch it from your mail service. The draft is unchanged. Please try again when the Mac is online.");
                    self.forget();
                }
                Start::Forward(_) => self.tell("The files of this message are missing", "Mailwoot could not fetch them from your mail service. What you see is sent without them."),
                _ => {}
            }
            return self.ready();
        };
        let mut wanted = files;
        match start {
            Start::Draft(_) | Start::Unsent(_) => {
                let (typed, signature, quote) = rich::apart(&letter.html);
                *self.quote.borrow_mut() = quote.into();
                self.fold();
                *self.signed.borrow_mut() = signature.into();
                fill(&self.fields[TO], &letter.to);
                fill(&self.fields[CC], &letter.cc);
                fill(&self.fields[BCC], &letter.bcc);
                // An empty line comes back only where a new mail has it too.
                let lines = settings::with(|settings| settings.show_cc_and_bcc.clone());
                self.shown.set([true, lines != "none" || !letter.cc.is_empty(), lines == "cc+bcc" || !letter.bcc.is_empty()]);
                self.subject.setStringValue(&NSString::from_str(&letter.subject));
                self.send_as(&[&letter.from]);
                self.show_from();
                if matches!(start, Start::Draft(_)) && !letter.subject.is_empty() {
                    self.name();
                }
                self.text.write(&rich::from_html(typed), &|_| None);
                self.text.setEditable(false);
                let instead = self.instead.take().map(|text| engine::message::to_html(&text));
                if instead.is_some() {
                    self.version.set(self.version.get() + 1);
                }
                *self.typed.borrow_mut() = Some(instead.unwrap_or_else(|| typed.into()));
                if !marker.is_empty() {
                    *self.marker.borrow_mut() = marker;
                }
                *self.origin.borrow_mut() = letter.origin;
                with_mails(|mails| {
                    self.thread.set(mails.about(mail).map(|(_, thread, ..)| thread));
                    self.later.set(mails.scheduled(&self.marker.borrow()));
                    // The days to answer began at that time, and they begin now when it leaves now.
                    self.remind.set(moved(mails.reminds(&self.marker.borrow()), self.later.get(), -1));
                });
                self.written.set(true);
                self.tell_remind();
                self.window.makeFirstResponder(Some(&self.text));
            }
            Start::Answer(..) => {
                // The store keeps To and Cc in one line. Who has not typed anything yet gets them apart, as the mail has them.
                let mine: Vec<&str> = self.accounts.iter().map(|(_, _, address)| address.as_str()).collect();
                if self.version.get() == self.saved.get() {
                    self.set_answer(start, &origin, &mine);
                }
                *self.origin.borrow_mut() = Some(origin);
                let quote = self.quote.borrow();
                wanted.retain(|file| !file.id.is_empty() && quote.contains(&format!("cid:{}", file.id)));
            }
            _ => {}
        }
        let marker = self.marker.borrow().clone();
        for file in wanted {
            let Attached { name, kind, id, at, here, .. } = file;
            let name = if name.is_empty() { "picture".to_string() } else { name };
            if at.is_empty() {
                self.files.borrow_mut().push(File { name, kind, id, bytes: here });
                continue;
            }
            self.waiting.set(self.waiting.get() + 1);
            let marker = marker.clone();
            with_mails(|mails| mails.tell(Event::Bytes(mail, at, Box::new(move |bytes| DispatchQueue::main().exec_async(move || {
                let Some(sheet) = find(&marker) else { return };
                sheet.waiting.set(sheet.waiting.get() - 1);
                match bytes {
                    Some(bytes) => sheet.add(File { name, kind, id, bytes }, false),
                    None => sheet.tell("A file is missing", &format!("\u{201c}{name}\u{201d} could not be fetched from your mail service. The message is sent without it unless you attach it again.")),
                }
                sheet.ready();
            })))));
        }
        self.waiting.set(self.waiting.get() - 1);
        self.lay_quote();
        self.place();
        self.ready();
    }

    /// Nothing is on its way any more, so a mail that was to be sent leaves now.
    fn ready(&self) {
        if self.waiting.get() > 0 {
            return;
        }
        if let Some(typed) = self.typed.take() {
            // With its pictures, which come after the text.
            self.text.write(&rich::from_html(&typed), &self.source());
            self.text.setEditable(true);
            self.fit();
        }
        if let Some(new) = self.turns.take() {
            self.send_from(new);
        }
        if let Some(after) = self.due.take() {
            self.send(after);
        } else if self.version.get() != self.saved.get() {
            // It was not saved while files were coming.
            self.touched();
        }
    }

    fn source(&self) -> impl Fn(&str) -> Option<Retained<NSImage>> + '_ {
        |name| {
            if let Some(file) = self.files.borrow().iter().find(|file| file.id == name) {
                return NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(&file.bytes));
            }
            // A picture of the older mail, which the reader has shown already.
            let address = if name.contains(':') { name.to_string() } else { format!("cid:{name}") };
            let mut found = None;
            with_window(|w| found = w.reader.pictures.with(&pictures::key(self.quoted.get(), &address), |one| {
                NSImage::initWithCGImage_size(NSImage::alloc(), &one.image, NSSize::new(one.size.0.into(), one.size.1.into()))
            }));
            // One that is not here keeps its place, so that whoever gets the mail still sees it.
            found.or_else(|| name.starts_with("http").then(|| NSImage::initWithSize(NSImage::alloc(), NSSize::new(320.0, 40.0))))
        }
    }

    /// Puts one of the signatures under the text, or none.
    fn sign(&self, which: Option<usize>) {
        *self.signed.borrow_mut() = signature(which);
    }

    /// Lays out what stands under the text.
    fn lay_quote(&self) {
        let page = |html: &str| (!html.is_empty()).then(|| {
            let (mail, wide) = (self.quoted.get(), (self.desk.frame().size.width - 2.0 * SIDE).max(100.0) as f32);
            let whole = format!("<!doctype html>{BASE}{html}");
            let mut fonts = crate::letters::fonts();
            let mut scene = Scene::new(&whole, wide, &mut fonts, &Sizes::default());
            if !scene.pictures.is_empty() {
                let outside = settings::with(|settings| settings.autoload_images);
                with_window(|w| {
                    w.reader.pictures.fetch(mail, &scene.pictures, outside);
                    scene = Scene::new(&whole, wide, &mut fonts, &w.reader.pictures.sizes(mail, &scene.pictures));
                });
            }
            Arc::new(Page::new(scene))
        });
        let (folded, there) = (self.folded.get(), !self.quote.borrow().is_empty());
        let older = if folded { None } else { page(&self.quote.borrow()) };
        self.pages.replace([page(&self.signed.borrow()), older]);
        let Some([turn, edit]) = self.original.get() else { return };
        // What is handed on is the point of the mail, so it is never out of sight.
        turn.setHidden(!there || rich::hands_on(&self.quote.borrow()));
        edit.setHidden(!there || folded || !settings::with(|settings| settings.edit_original));
        turn.says(if folded { SHOW } else { HIDE });
        turn.setFrameSize(NSSize::new(turn.room(), UNDER));
        edit.says("Edit");
        edit.setFrameSize(NSSize::new(edit.room(), UNDER));
        self.desk.setNeedsDisplay(true);
    }

    /// The older mail of an answer stays out of the way until the person wants to see it. One that is handed on is in sight, because it is the point of the mail.
    fn fold(&self) {
        let quote = self.quote.borrow();
        self.folded.set(!quote.is_empty() && !rich::hands_on(&quote) && !settings::with(|settings| settings.show_original));
    }

    fn turn_original(&self) {
        let folded = !self.folded.get();
        self.folded.set(folded);
        if is_still() || self.original.get().is_none() {
            self.lay_quote();
            return self.fit();
        }
        // It comes out from under its line. On the way back it is there until the line has reached it.
        if folded {
            self.original.get().into_iter().for_each(|[turn, edit]| { turn.says(SHOW); edit.setHidden(true); });
        } else {
            self.lay_quote();
            self.fit();
        }
        let there = self.desk.ivars().borrow().clone();
        let high = self.pages.borrow()[1].as_ref().map_or(0.0, |page| f64::from(page.scene.height));
        crate::fold::unroll(&self.desk, (self.tops()[1], high), !folded, move || if let Some(sheet) = there.upgrade().filter(|sheet| sheet.folded.get()) {
            sheet.lay_quote();
            sheet.fit();
        });
    }

    fn lift_original(&self) {
        if self.is_wording() {
            return self.tell("Choose the wording first", "Take the new words or keep yours in the panel under the star. Then change the older message.");
        }
        // As text it can be changed like everything else that stands there, and one Undo brings the message back as it was.
        let (signed, quote) = (self.signed.take(), self.quote.take());
        let mut lines = vec![Line::default()];
        lines.extend(rich::from_html(&signed));
        lines.push(Line::default());
        lines.extend(rich::from_html(&quote));
        self.lifted.replace((signed, quote));
        self.window.makeFirstResponder(Some(&self.text));
        let had = self.text.selectedRange();
        self.text.setSelectedRange(NSRange::new(self.text.string().length(), 0));
        self.on_undo(sel!(quoteBack:));
        self.text.insert(&lines, &self.source());
        self.text.setSelectedRange(had);
        self.lay_quote();
        self.fit();
        self.touched();
    }

    /// The person took back that the older mail went into the text, or did it once more.
    fn swap_original(&self, back: bool) {
        let lifted = if back { self.lifted.take() } else { (self.signed.take(), self.quote.take()) };
        if back {
            (*self.signed.borrow_mut(), *self.quote.borrow_mut()) = lifted;
        } else {
            self.lifted.replace(lifted);
        }
        self.on_undo(if back { sel!(quoteAway:) } else { sel!(quoteBack:) });
        self.lay_quote();
        self.fit();
        self.touched();
    }

    fn on_undo(&self, what: Sel) {
        if let (Some(undo), Some(ground)) = (self.text.undoManager(), self.window.contentView()) {
            // SAFETY: the ground of this window has the method, and lives as long as the window with its undo manager.
            unsafe { undo.registerUndoWithTarget_selector_object(&ground, what, None) };
        }
    }

    /// Where the signature begins, and where the older mail does.
    fn tops(&self) -> [f64; 2] {
        let text = self.text.frame();
        let first = text.origin.y + text.size.height + 16.0;
        let signed = self.pages.borrow()[0].as_ref().map_or(0.0, |page| f64::from(page.scene.height) + 10.0);
        [first, first + signed + if self.original.get().is_none_or(|both| both.iter().all(|button| button.isHidden())) { 0.0 } else { UNDER + 12.0 }]
    }

    /// The text has another height, or there is something else under it.
    fn fit(&self) {
        let room = crate::panes::seen(&self.scroll);
        let (top, under) = (self.tops()[1], self.pages.borrow()[1].as_ref().map_or(0.0, |page| f64::from(page.scene.height)));
        if let Some([turn, edit]) = self.original.get() {
            // Its words begin where the text does.
            let left = SIDE - BESIDE;
            turn.setFrameOrigin(NSPoint::new(left, top - UNDER - 12.0));
            edit.setFrameOrigin(NSPoint::new(if turn.isHidden() { left } else { left + turn.frame().size.width }, top - UNDER - 12.0));
        }
        self.desk.setFrameSize(NSSize::new(room.width, (top + under + 20.0).max(room.height)));
        self.desk.setNeedsDisplay(true);
        self.word_fits();
    }

    /// The window is called after the subject, as every window is after what is in it.
    fn name(&self) {
        let subject = self.subject.stringValue();
        self.window.setTitle(if subject.length() == 0 { ns_string!("New Message") } else { &subject });
    }

    /// The letters of the subject, which leads the page on paper.
    fn dress(&self, paper: bool) {
        let size = if paper { 22.0 } else { 14.0 };
        if self.subject.font().is_some_and(|font| (font.pointSize() - size).abs() < 0.1) {
            return;
        }
        // SAFETY: a plain number that AppKit exports.
        let font = if paper { crate::draw::serif(size, unsafe { NSFontWeightSemibold }) } else { NSFont::systemFontOfSize(size) };
        self.subject.setFont(Some(&font));
        self.subject.setPlaceholderString(if paper { Some(ns_string!("Subject")) } else { None });
    }

    /// Puts everything where it belongs in a window of this size.
    fn place(&self) {
        let (Some(b), Some(ground)) = (self.buttons.get(), self.window.contentView()) else { return };
        let (wide, high) = (ground.bounds().size.width, ground.bounds().size.height);
        let (shown, paper) = (self.shown.get(), crate::settings::is_paper());
        let mut y = if paper { 4.0 } else { 0.0 };
        self.heads[BAR - 1].setHidden(false);
        let head = |n: usize, top: f64, high: f64| {
            self.heads[n].setFrame(rect(0.0, top, wide, high));
            self.heads[n].setNeedsDisplay(true);
        };
        for (n, field) in self.fields.iter().enumerate() {
            field.setHidden(!shown[n]);
            self.heads[n].setHidden(!shown[n]);
            if !shown[n] {
                continue;
            }
            let room = wide - TEXT - if n == TO { 116.0 } else { SIDE };
            // More people than fit in one line make the field higher, up to four lines.
            let needs = field.cell().map_or(22.0, |cell| cell.cellSizeForBounds(rect(0.0, 0.0, room, 1000.0)).height).clamp(16.0, 96.0);
            let row = (needs + 18.0).max(ROW);
            // Three points further, so that the capsules begin where the one of From does.
            field.setFrame(rect(TEXT - INSIDE + 3.0, y + (row - needs) / 2.0, room + INSIDE - 3.0, needs));
            head(n, y, row);
            if n == TO {
                // The one that is left stands at the end of the line.
                b.cc.setFrame(rect(wide - if shown[BCC] { 56.0 } else { 104.0 }, y + 8.0, 40.0, 28.0));
                b.bcc.setFrame(rect(wide - 60.0, y + 8.0, 44.0, 28.0));
            }
            y += row;
        }
        b.cc.setHidden(shown[CC]);
        b.bcc.setHidden(shown[BCC]);
        // Asked each time, so that an address that was cut in a narrow window is whole again in a wide one.
        b.from.setFrame(rect(TEXT, y + 8.0, b.from.room().min(wide - TEXT - 70.0), 28.0));
        b.signature.setFrameOrigin(NSPoint::new(wide - 56.0, y + 7.0));
        head(BAR - 2, y, ROW);
        y += ROW;
        self.dress(paper);
        let tall = if paper { SUBJECT } else { ROW };
        self.subject.setFrame(if paper { rect(SIDE - 2.0, y + 10.0, wide - 2.0 * SIDE, 32.0) } else { rect(TEXT - 2.0, y + 13.0, wide - TEXT - SIDE, 20.0) });
        head(BAR - 1, y, tall);
        y += tall;
        // The looks of the text have a row of their own once "Aa" is pressed.
        let looks = settings::with(|settings| settings.shows_format);
        let bar = if paper { high - ROW } else { y };
        let same = |a: &Retained<Button>, b: &Retained<Button>| Retained::as_ptr(a) == Retained::as_ptr(b);
        let fixed = [&b.cc, &b.bcc, &b.signature, &b.from];
        for button in b.all.iter().filter(|button| !fixed.iter().any(|one| same(one, button))) {
            let frame = button.frame();
            button.setFrameOrigin(NSPoint::new(frame.origin.x, bar + 7.0));
            // What does not fit in a narrow window is still in the menu bar.
            button.setHidden(!looks || frame.origin.x + frame.size.width > wide);
        }
        head(BAR, bar, ROW);
        self.heads[BAR].setHidden(!looks);
        let high = if paper && looks { bar } else { high };
        y += if paper || !looks { 0.0 } else { ROW };
        // As many lines of cards as they need. Where they would leave no room to write, they stand closer.
        let files = b.files.borrow();
        let wides: Vec<f64> = files.iter().map(|(card, _)| themed(|t| t.preview.width(card.words().lines().next().unwrap_or("")).max(60.0) + 94.0).ceil()).collect();
        let lay = |most: f64| {
            let (mut x, mut row) = (SIDE, 0);
            let spots: Vec<(f64, usize, f64)> = wides.iter().map(|own| {
                let own = own.min(most);
                if x > SIDE && x + own > wide - SIDE {
                    (x, row) = (SIDE, row + 1);
                }
                let spot = (x, row, own);
                x += own + 8.0;
                spot
            }).collect();
            (spots, if wides.is_empty() { 0.0 } else { (row + 1) as f64 * (FILE + 8.0) + 8.0 })
        };
        let (mut spots, mut deep) = lay(260.0);
        if deep > (high - y) * 0.4 {
            (spots, deep) = lay(130.0);
        }
        let end = (high - deep).max(y + 60.0);
        self.scroll.setFrame(rect(0.0, y, wide, (end - y).max(60.0)));
        let text = self.text.frame();
        // What is written is shown larger or smaller too, so it has less or more room in its own points.
        let inner = crate::panes::seen(&self.scroll).width;
        let room = inner - 2.0 * (SIDE - INSIDE);
        if (text.size.width - room).abs() > 0.5 {
            self.text.setFrame(rect(SIDE - INSIDE, 12.0, room, text.size.height));
            self.desk.setFrameSize(NSSize::new(inner, self.desk.frame().size.height));
            self.lay_quote();
        }
        for ((card, cross), (x, row, own)) in files.iter().zip(spots) {
            let top = end + 8.0 + row as f64 * (FILE + 8.0);
            card.setFrame(rect(x, top, own, FILE));
            cross.setFrameOrigin(NSPoint::new(x + own - 28.0, top + (FILE - 24.0) / 2.0));
        }
        drop(files);
        self.fit();
        ground.setNeedsDisplay(true);
    }

    /// The files that hang on the mail, without the pictures in its text: where each stands among all, its name and its size.
    fn beside(&self) -> Vec<(usize, String, usize)> {
        self.files.borrow().iter().enumerate().filter(|(_, file)| file.id.is_empty()).map(|(n, file)| (n, file.name.clone(), file.bytes.len())).collect()
    }

    fn cards(&self) {
        let (Some(b), Some(ground)) = (self.buttons.get(), self.window.contentView()) else { return };
        let old = b.files.take();
        old.iter().flat_map(|(card, cross)| [card, cross]).for_each(|view| view.removeFromSuperview());
        for (n, name, size) in self.beside() {
            let marker = self.marker.borrow().clone();
            let text = format!("{name}\n{}", compose::size(size));
            let open = {
                let marker = marker.clone();
                move || if let Some(sheet) = find(&marker) && let Some(file) = sheet.files.borrow().get(n) { crate::files::open_copy(&file.name, &file.bytes) }
            };
            let card = Button::new(self.mtm, rect(0.0, 0.0, 100.0, FILE), None, &text, &format!("Open {name}"), Style::Card, false, open);
            let drop = {
                let marker = marker.clone();
                move || if let Some(sheet) = find(&marker) {
                    sheet.files.borrow_mut().remove(n);
                    sheet.touched();
                    later(Duration::ZERO, { let marker = marker.clone(); move || if let Some(sheet) = find(&marker) { sheet.cards() } });
                }
            };
            let cross = Button::new(self.mtm, rect(0.0, 0.0, 24.0, 24.0), Some((|i| &i.close, 12.0)), "", &format!("Remove {name}"), Style::Quiet, false, drop);
            if let Some(photo) = old.iter().find(|(card, _)| card.words() == text).and_then(|(card, _)| card.photo()) {
                card.show_photo(photo);
            } else if crate::files::is_photo(&name) && let Some(file) = self.files.borrow().get(n) {
                crate::files::shrink(file.bytes.clone(), move |photo| if let Some(sheet) = find(&marker) && let Some(b) = sheet.buttons.get() {
                    b.files.borrow().iter().filter(|(card, _)| card.words() == text).for_each(|(card, _)| card.show_photo(photo.clone()));
                });
            }
            ground.addSubview(&card);
            ground.addSubview(&cross);
            b.files.borrow_mut().push((card, cross));
        }
        self.place();
    }

    /// Something was changed. A moment after the last change the draft is saved.
    fn touched(&self) {
        self.hold();
        let version = self.version.get() + 1;
        self.version.set(version);
        let marker = self.marker.borrow().clone();
        later(PAUSE, move || if let Some(sheet) = find(&marker).filter(|sheet| sheet.version.get() == version && !sheet.away.get()) {
            sheet.save(false);
        });
        self.follow();
        self.show_look();
    }

    /// Lets the conversation behind the window show what was changed. That only draws it: nothing is saved, and one that is scheduled stays as it was.
    fn follow(&self) {
        let marker = self.marker.borrow().clone();
        if self.follows.replace(marker.clone()) == marker {
            return;
        }
        later(SOON, move || if let Some(sheet) = find(&marker) {
            sheet.follows.take();
            crate::reader::written(&|mail| {
                let mut marker = String::new();
                with_mails(|mails| marker = mails.marker_of(mail));
                sheet.is_about(mail, &marker)
            });
        });
    }

    /// To, Cc and Bcc. A line that is out of sight counts for nothing.
    fn lines(&self) -> [String; 3] {
        [TO, CC, BCC].map(|n| if self.shown.get()[n] { line(&self.fields[n]) } else { String::new() })
    }

    /// Puts in what the app has written for the person, and whom it goes to. Gives the marker of this mail.
    fn has_come(&self, to: &str, text: &str) -> String {
        fill(&self.fields[TO], to);
        if !text.is_empty() {
            self.text.insert(&rich::from_html(&engine::message::to_html(text)), &self.source());
        }
        self.place();
        self.touched();
        self.marker.borrow().clone()
    }

    /// Whether nothing in it is the person's own. An answer without a word is none, also when its recipients and subject are filled in.
    fn is_blank(&self) -> bool {
        let untouched = !self.first.borrow().is_empty() && *self.first.borrow() == self.heads_now();
        self.has_no_words() && self.files.borrow().iter().all(|file| !file.id.is_empty()) && (untouched || self.subject.stringValue().length() == 0 && self.files.borrow().is_empty() && line(&self.fields[TO]).is_empty())
    }

    /// Whom it goes to, and its subject.
    fn heads_now(&self) -> String {
        [TO, CC, BCC].map(|n| line(&self.fields[n])).join("\n") + "\n" + &self.subject.stringValue().to_string()
    }

    /// Whether the person writes this draft here: by the marker that the outbox knows it by, or as the mail that this window was opened for.
    fn is_about(&self, mail: u32, marker: &str) -> bool {
        !marker.is_empty() && *self.marker.borrow() == marker || self.old.get() && self.quoted.get() == mail
    }

    /// Tells the engine that this draft is no longer wanted.
    fn throw_away(&self, account: u16) {
        let (marker, mail) = (self.marker.borrow().clone(), self.old.get().then(|| self.quoted.get()));
        with_mails(|mails| mails.tell(Event::Away(account, marker, mail)));
    }

    fn html(&self) -> String {
        let (signed, quote) = (self.signed.borrow(), self.quote.borrow());
        let gap = if quote.is_empty() { "" } else { rich::GAP };
        format!("{}{signed}{gap}{quote}", rich::to_html(&self.mine()))
    }

    fn paper(&self) -> Paper {
        let (account, name, address) = self.account();
        let (html, mut pictures) = compose::unpacked(&self.html(), || format!("{}@mailwoot", random()));
        // A picture that was taken out of the text again stays here.
        let mut files: Vec<File> = self.files.borrow().iter().filter(|file| file.id.is_empty() || html.contains(&format!("cid:{}", file.id))).cloned().collect();
        files.append(&mut pictures);
        let [to, cc, bcc] = self.lines();
        let letter = Letter { from: person(name, address), to, cc, bcc, subject: self.subject.stringValue().to_string(), html, files, origin: self.origin.borrow().clone(), calendar: None };
        let marker = self.marker.borrow().clone();
        let raw = letter.raw(&marker, when::now());
        Paper { account: *account, marker, raw, thread: self.thread.get(), old: self.old.get() && !self.written_here.get(), from: self.old.get().then(|| self.quoted.get()), remind: self.remind.get() }
    }

    fn write(&self, after: Option<i64>) {
        let mut paper = self.paper();
        paper.remind = moved(paper.remind, after, 1);
        with_mails(|mails| mails.tell(Event::Write(paper, after)));
        self.written.set(true);
        self.written_here.set(true);
        self.saved.set(self.version.get());
    }

    /// Asks whether Qwen may come, for the languages that the model of macOS does not know.
    fn offer(&self) {
        if let State::Coming(part) = drafts::state() {
            let words = format!("{part}% of {} is here. You can go on writing and close this window. Mailwoot tells you when it is ready.", drafts::size());
            return self.tell("The model is still on its way", &words);
        }
        let words = format!(
            "Apple Intelligence is off on this Mac, or it does not know the language of this message. Mailwoot can use Qwen instead, an open model that knows many languages. It is downloaded once, {} large.\n\nIt runs on this Mac, so no mail leaves it. The draft uses the mail that you answer, and what you have typed as notes. You read it, change it, and send it yourself. You can delete the model again in Settings.",
            drafts::size()
        );
        self.ask("Download a model that writes drafts?", &words, Some(("Download", Box::new(|_| drafts::get()))));
    }

    /// The person changes a mail that was to leave by itself. It waits for them, so that nothing half written goes out.
    fn hold(&self) {
        if self.later.get().is_some() && !self.held.replace(true) {
            self.leaves_at(None);
            self.tell_remind();
            with_mails(|mails| mails.tell(Event::Hold(self.account().0, self.marker.borrow().clone())));
        }
    }

    /// It stays a draft from now on.
    fn unschedule(&self) {
        self.hold();
        self.later.set(None);
        self.held.set(false);
        self.version.set(self.version.get() + 1);
        self.save(false);
        self.tell_remind();
        crate::settle();
    }

    /// The mail had left before the person changed it here. What stands in the window now is a new one.
    fn begin_again(&self) {
        *self.marker.borrow_mut() = marker(&self.account().2);
        self.later.set(None);
        self.held.set(false);
        self.old.set(false);
        self.written.set(false);
        self.written_here.set(false);
        self.touched();
        self.tell_remind();
        self.tell("The message had already left", "It was sent as it was before you changed it. What you see here is a new draft with your changes.");
    }

    /// Tells the nudges and the calls when this mail leaves, in milliseconds since 1970, or that it does not.
    fn leaves_at(&self, when: Option<i64>) {
        let marker = self.marker.borrow();
        let Some(when) = when else {
            chase::leaves(&marker, 0, "", None, "");
            return crate::calls::leaves(&marker, 0, 0);
        };
        let (to, at) = (addresses(&line(&self.fields[TO])).into_iter().next(), u32::try_from(when / 1000).unwrap_or(u32::MAX));
        chase::leaves(&marker, at, &self.account().2, to, &self.subject.stringValue().to_string());
        crate::calls::leaves(&marker, at, self.beside().len());
    }

    /// Keeps the draft. One that was scheduled gets its time again when the person `ends` with it, and not while they are at it.
    fn save(&self, ends: bool) {
        let time = self.later.get().filter(|when| ends && *when > milliseconds());
        if self.waiting.get() == 0 && (self.version.get() != self.saved.get() || ends && self.held.get()) && !self.is_blank() {
            self.write(time);
            if time.is_some() {
                self.held.set(false);
                self.leaves_at(time);
            }
        }
    }

    /// The room in the window, without its bar.
    fn inside(&self) -> NSSize {
        self.window.contentView().map_or(NSSize::ZERO, |ground| ground.frame().size)
    }

    /// The next window is as large as the person made this one.
    fn keep_size(&self) {
        let (was, now) = (self.size.get(), self.inside());
        if was.width > 0.0 && ((was.width - now.width).abs() > 1.0 || (was.height - now.height).abs() > 1.0) && !self.window.styleMask().contains(NSWindowStyleMask::FullScreen) {
            self.size.set(now);
            settings::change(|settings| settings.writing_size = Some((now.width, now.height)));
        }
    }

    fn forget(&self) {
        self.keep_size();
        self.away.set(true);
        self.window.orderOut(None);
        let marker = self.marker.borrow().clone();
        // The one that calls this may still be at work on the window, so it goes a moment later.
        later(Duration::ZERO, move || {
            let gone = OPEN.with_borrow_mut(|all| all.iter().position(|sheet| *sheet.marker.borrow() == marker).map(|n| all.remove(n)));
            drop(gone);
            crate::recipients::forget();
            crate::quiet::look();
        });
    }

    /// Shows the window again as it was. The outbox still has what did not leave, and closing the window without a change leaves it there.
    fn appear(&self) {
        self.away.set(false);
        crate::bring();
        self.window.makeKeyAndOrderFront(None);
    }

    fn come_back(&self) {
        self.appear();
        self.tell_remind();
        // What was sent is a draft again, and later than what is known.
        self.version.set(self.version.get() + 1);
    }

    fn close(&self) {
        self.unword();
        self.window.makeFirstResponder(None);
        if self.waiting.get() > 0 && self.version.get() == self.saved.get() {
            return self.forget();
        }
        if self.is_blank() {
            // Whoever takes everything out of a draft does not want it any more.
            if self.written.get() && (!self.old.get() || self.version.get() != self.saved.get()) {
                self.throw_away(self.account().0);
                self.forget();
                return crate::toast::show("Empty draft deleted", None, 4.0);
            }
        } else if self.version.get() != self.saved.get() || self.held.get() {
            if self.waiting.get() > 0 {
                return self.tell("Files are still coming", "This message is saved as soon as they are here. Please wait a moment before you close it.");
            }
            let (when, was_held) = (self.later.get(), self.held.get());
            self.save(true);
            self.forget();
            let words = match when {
                Some(when) if when > milliseconds() => format!("Sends {}", when::in_mail((when / 1000) as u32, when::now())),
                Some(_) if was_held => return crate::later(300, || crate::toast::warn("The time to send this message is over, so it stays a draft.")),
                _ => "Draft saved".into(),
            };
            // It belongs to the window that is in front after this one.
            // A moment later the mail in the window shows the draft with its buttons, which this may not cover.
            return crate::later(300, move || crate::toast::show(&words, None, 4.0));
        }
        self.forget();
    }

    fn delete(&self) {
        self.unword();
        self.away.set(true);
        self.window.orderOut(None);
        if self.is_blank() && !self.written.get() {
            return self.forget();
        }
        let marker = self.marker.borrow().clone();
        let undo = marker.clone();
        // The engine hears it now, so that the draft is out of every list at once and goes also when the program ends. It leaves time to take that back.
        let was_written = self.written.get();
        if was_written {
            self.throw_away(self.account().0);
        }
        crate::toast::until("Draft deleted", ("Undo", Box::new(move || if let Some(sheet) = find(&undo) {
            if was_written {
                let (account, marker) = (sheet.account().0, undo.clone());
                with_mails(|mails| mails.tell(Event::Keep(account, marker)));
            }
            sheet.come_back();
            // One that was scheduled leaves at its time again.
            if sheet.later.get().is_some() {
                sheet.save(true);
            }
        })), 8.0);
        later(Duration::from_millis(8_300), move || if let Some(sheet) = find(&marker).filter(|sheet| sheet.away.get()) { sheet.forget() });
    }

    fn tell(&self, title: &str, text: &str) {
        self.ask(title, text, None);
    }

    /// Says something over this window. With a second button something happens when it is pressed.
    fn ask(&self, title: &str, text: &str, then: Option<(&str, Box<dyn Fn(&Self)>)>) {
        if crate::measure::on() {
            return eprintln!("{title}: {text}");
        }
        self.come_out();
        let alert = NSAlert::new(self.mtm);
        alert.setMessageText(&NSString::from_str(title));
        alert.setInformativeText(&NSString::from_str(text));
        let act = then.map(|(name, act)| {
            alert.addButtonWithTitle(&NSString::from_str(name));
            alert.addButtonWithTitle(&NSString::from_str("Cancel"));
            act
        });
        let marker = self.marker.borrow().clone();
        let chosen = RcBlock::new(move |button: NSModalResponse| {
            if button == NSAlertFirstButtonReturn && let (Some(act), Some(sheet)) = (&act, find(&marker)) {
                act(&sheet);
            }
        });
        alert.beginSheetModalForWindow_completionHandler(&self.window, Some(&chosen));
    }

    /// A question needs a window to stand on, also where the mail was sent from a page and nobody has seen its window.
    fn come_out(&self) {
        if !self.window.isVisible() {
            self.window.makeKeyAndOrderFront(None);
            crate::needs::taken(&self.marker.borrow());
            crate::waits::taken(&self.marker.borrow());
        }
    }

    /// Asks over this window which of two things is to happen. The first one is what Return does.
    fn which(&self, title: &str, text: &str, names: [&str; 2], act: impl Fn(&Self, bool) + 'static) {
        if crate::measure::on() {
            return eprintln!("{title}: {text}");
        }
        self.come_out();
        let alert = NSAlert::new(self.mtm);
        alert.setMessageText(&NSString::from_str(title));
        alert.setInformativeText(&NSString::from_str(text));
        names.iter().for_each(|name| _ = alert.addButtonWithTitle(&NSString::from_str(name)));
        let marker = self.marker.borrow().clone();
        let chosen = RcBlock::new(move |button: NSModalResponse| if let Some(sheet) = find(&marker) { act(&sheet, button == NSAlertFirstButtonReturn) });
        alert.beginSheetModalForWindow_completionHandler(&self.window, Some(&chosen));
    }

    /// Sends the mail now, or at a time. Asks first when something seems to be missing.
    fn send(&self, after: Option<i64>) {
        if self.is_wording() {
            return self.tell("Choose the wording first", "Take the new words or keep yours in the panel under the star. Then send the message.");
        }
        self.unword();
        // Leaving a field turns what was typed into a recipient.
        self.window.makeFirstResponder(None);
        if self.waiting.get() > 0 {
            self.due.set(Some(after));
            return crate::toast::wait("The message leaves as soon as its files are here", 60.0);
        }
        let shown = self.shown.get();
        let typed: Vec<String> = self.fields.iter().zip(shown).filter(|(_, shown)| *shown).map(|(field, _)| line(field)).collect();
        // `addresses` leaves out what is none, so each token is looked at by itself.
        let tokens = self.fields.iter().zip(shown).filter(|(_, shown)| *shown).flat_map(|(field, _)| {
            field.objectValue().and_then(|all| all.downcast::<NSArray>().ok()).map(|all| all.to_vec()).unwrap_or_default()
        });
        let wrong: Vec<String> = tokens.filter_map(|token| Some(token.downcast_ref::<NSString>()?.to_string())).filter(|token| !compose::is_address(token)).collect();
        if let Some(wrong) = wrong.first() {
            return self.tell("An address is not valid", &format!("\u{201c}{wrong}\u{201d} is not an email address. Correct it or remove it, then send again."));
        }
        if typed.iter().all(|line| addresses(line).is_empty()) {
            self.tell("Nobody to send it to", "Type at least one address in To, Cc or Bcc.");
            return;
        }
        let (missing, gap) = self.missing(&typed.iter().flat_map(|line| addresses(line)).collect::<Vec<_>>());
        if missing.is_empty() {
            return self.leave(after);
        }
        // Return goes back to the text, because whoever sends in a hurry presses it once more without reading.
        self.which("Look at this before it leaves", &missing.join("\n\n"), ["Go Back", "Send Anyway"], move |sheet, first| if first { sheet.show(gap.as_deref()) } else { sheet.leave(after) });
    }

    /// What the person should look at before this goes to these people, each in a sentence, and the first gap in their text.
    fn missing(&self, to: &[(String, String)]) -> (Vec<String>, Option<String>) {
        let lines = self.mine();
        let own = || lines.iter().filter(|line| !line.quote);
        let has_picture = own().flat_map(|line| &line.pieces).any(|piece| matches!(piece, Piece::Picture(..)));
        let text: String = own().map(|line| line.pieces.iter().filter_map(|piece| if let Piece::Text(text, _) = piece { Some(text.as_str()) } else { None }).collect::<String>() + "\n").collect();
        let mut all = vec![];
        if self.subject.stringValue().to_string().trim().is_empty() {
            all.push("This message has no subject.".into());
        }
        let subject = self.subject.stringValue().to_string();
        let gaps: Vec<&str> = ready::gaps(&subject).into_iter().chain(ready::gaps(&text)).collect();
        match &*gaps {
            [] => {}
            [one] => all.push(format!("There is still a gap to fill: {one}")),
            many => all.push(format!("There are still {} gaps to fill: {}{}", many.len(), many[..many.len().min(3)].join(", "), if many.len() > 3 { "\u{2026}" } else { "" })),
        }
        // A picture in the older mail, such as the logo of a signature, is no attachment.
        if self.beside().is_empty() && !has_picture && ready::speaks_of_file(&text) {
            all.push("The text speaks of an attachment, but there is none.".into());
        }
        let book = planner::book();
        for (time, event) in offer::clashes(&text, when::now(), &book, to).into_iter().take(3) {
            let what = if event.title.trim().is_empty() || event.is_veiled { "something else".into() } else { format!("\u{201c}{}\u{201d}", event.title.trim()) };
            all.push(format!("You are not free on {} at {}: {what} is in your calendar.", when::DAYS[when::weekday(time)], when::at(time)));
        }
        (all, ready::gaps(&text).first().map(|gap| (*gap).to_string()))
    }

    /// Back to the text, with these words in it chosen, so that the next key replaces them.
    fn show(&self, words: Option<&str>) {
        self.window.makeFirstResponder(Some(&self.text));
        if let Some(words) = words {
            let range = self.text.string().rangeOfString(&NSString::from_str(words));
            if range.length > 0 {
                self.text.setSelectedRange(range);
                self.text.scrollRangeToVisible(range);
            }
        }
    }

    fn leave(&self, after: Option<i64>) {
        // Nobody can take it back any more when the program ends.
        let wait = if ENDS.get() { 0 } else { settings::with(|settings| settings.undo_send_delay).clamp(0, 60) };
        self.leaves.set(after.unwrap_or_else(|| milliseconds() + wait * 1000));
        self.write(Some(self.leaves.get()));
        // It has the time that the person gave it now. Taken back, it has none.
        self.later.set(None);
        self.held.set(false);
        self.leaves_at(Some(self.leaves.get()));
        crate::needs::left(&self.marker.borrow());
        crate::waits::left(&self.marker.borrow());
        self.away.set(true);
        self.window.orderOut(None);
        // By then it has left, or the person has to see that it has not.
        if after.is_none() {
            crate::later(wait as u64 * 1000 + 16_000, crate::recall);
        }
        let marker = self.marker.borrow().clone();
        let undo = marker.clone();
        let now = if crate::is_offline() { "Sends as soon as this Mac is online" } else { "Sending message\u{2026}" };
        let text = after.map_or(now.into(), |when| format!("Sends {}", when::in_mail((when / 1000) as u32, when::now())));
        let shown = if after.is_some() { 6 } else { wait };
        if shown > 0 {
            crate::toast::until(&text, ("Undo", Box::new(move || take_back(&undo))), shown as f64);
        }
        if after.is_some() {
            // It is among the drafts until it leaves, so this window is no longer needed once it cannot be taken back here.
            later(Duration::from_secs(7), move || if let Some(sheet) = find(&marker).filter(|sheet| sheet.away.get()) {
                sheet.forget();
                // Its row among the drafts says when it goes out.
                crate::settle();
            });
        }
    }

    fn ask_later(&self) {
        if self.is_wording() {
            return self.send(None);
        }
        let marker = self.marker.borrow().clone();
        crate::moment::ask(&self.window, "Send Later", "Schedule", settings::with(|settings| when::choices(when::now(), settings.later, settings.later_day)), move |when| if let Some(sheet) = find(&marker) { sheet.send(Some(i64::from(when) * 1000)) });
    }

    fn given(&self, given: Given) {
        match given {
            Given::Files(paths) => {
                let beside = settings::with(|settings| settings.drop_as_attachment);
                let (inside, files): (Vec<_>, Vec<_>) = paths.into_iter().partition(|path| !beside && compose::kind_of(&path.to_string_lossy()).starts_with("image/"));
                self.attach(&files);
                self.pictures(&inside);
            }
            Given::Picture(bytes) => self.picture("picture.png", bytes),
            Given::Text(lines) => self.text.paste_in(&lines, &self.source()),
        }
    }

    fn attach(&self, paths: &[PathBuf]) {
        for path in paths {
            if let Some((name, bytes)) = self.read(path) {
                self.add(File { kind: compose::kind_of(&name).into(), name, id: String::new(), bytes }, true);
            }
        }
    }

    /// Puts these into the text. Anything that is no picture still goes along.
    fn pictures(&self, paths: &[PathBuf]) {
        for path in paths {
            if !compose::kind_of(&path.to_string_lossy()).starts_with("image/") {
                self.attach(std::slice::from_ref(path));
            } else if let Some((name, bytes)) = self.read(path) {
                self.picture(&name, bytes);
            }
        }
    }

    /// A file that goes along. Its size is asked first, because a film of some gigabytes would hold everything up and then be refused.
    fn read(&self, path: &Path) -> Option<(String, Vec<u8>)> {
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let about = std::fs::metadata(path);
        if about.as_ref().is_ok_and(std::fs::Metadata::is_dir) {
            self.tell("A folder cannot be attached", &format!("Compress \u{201c}{name}\u{201d} in the Finder first, and attach the archive."));
            return None;
        }
        if !about.is_ok_and(|about| self.is_too_large(&name, about.len() as usize)) {
            match std::fs::read(path) {
                Ok(bytes) => return Some((name, bytes)),
                Err(trouble) => self.tell("A file could not be attached", &format!("\u{201c}{name}\u{201d} cannot be read. {trouble}")),
            }
        }
        None
    }

    /// Whether the files get too large for a mail with this one. Says so then.
    fn is_too_large(&self, name: &str, size: usize) -> bool {
        let all = self.files.borrow().iter().map(|file| file.bytes.len()).sum::<usize>() + size;
        if all > MOST {
            self.tell("These files are too large to send", &format!("With \u{201c}{name}\u{201d} the files would be {} together. Mail services take up to 25 MB.", compose::size(all)));
        }
        all > MOST
    }

    fn add(&self, file: File, touched: bool) {
        if touched && self.is_too_large(&file.name, file.bytes.len()) {
            return;
        }
        self.files.borrow_mut().push(file);
        if touched {
            self.touched();
        }
        self.cards();
    }

    /// Puts a picture into the text where the cursor is.
    fn picture(&self, name: &str, bytes: Vec<u8>) {
        // Where the text cannot take it now, it would go along without being seen.
        if !self.text.isEditable() {
            return self.tell("The picture cannot be added now", if self.is_wording() { "Take the new words or keep yours in the panel under the star. Then add the picture." } else { "This message is still being fetched. Try again in a moment." });
        }
        let id = format!("{}@mailwoot", random());
        let count = self.files.borrow().len();
        self.add(File { name: name.into(), kind: compose::kind_of(name).into(), id: id.clone(), bytes }, true);
        if self.files.borrow().len() > count {
            let line = Line { pieces: vec![Piece::Picture(id, None)], ..Line::default() };
            self.text.insert(&[line], &self.source());
        }
    }

    fn choose(&self, inline: bool) {
        let panel = NSOpenPanel::openPanel(self.mtm);
        panel.setAllowsMultipleSelection(true);
        panel.setCanChooseDirectories(false);
        let (marker, chosen) = (self.marker.borrow().clone(), panel.clone());
        let done = RcBlock::new(move |button: NSModalResponse| {
            let Some(sheet) = find(&marker).filter(|_| button == NSModalResponseOK) else { return };
            let paths: Vec<PathBuf> = chosen.URLs().to_vec().iter().filter_map(|url| Some(url.path()?.to_string().into())).collect();
            if inline { sheet.pictures(&paths) } else { sheet.attach(&paths) }
        });
        panel.beginSheetModalForWindow_completionHandler(&self.window, &done);
    }

    fn format(&self, how: Format) {
        self.text.format(how, &self.source());
        self.show_look();
    }

    /// The bar says what the text at the cursor looks like.
    pub fn show_look(&self) {
        let Some(b) = self.buttons.get() else { return };
        let (look, line) = self.text.here();
        for (button, on) in [
            (&b.bold, look.bold), (&b.italic, look.italic), (&b.under, look.under), (&b.strike, look.strike), (&b.code, look.code), (&b.quote, line.quote),
            (&b.numbers, line.list == List::Numbers), (&b.bullets, line.list == List::Bullets),
            (&b.sides[0], line.side == Side::Left), (&b.sides[1], line.side == Side::Center), (&b.sides[2], line.side == Side::Right),
        ] {
            button.is_on(on);
        }
        b.font.says(if look.family.is_empty() { FONTS[0] } else { &look.family });
        b.size.says(&look.size.unwrap_or(14).to_string());
    }

    fn menu(&self, kind: isize, names: &[String], under: fn(&Buttons) -> &Retained<Button>) {
        let Some(b) = self.buttons.get() else { return };
        let menu = NSMenu::new(self.mtm);
        self.fill(&menu, kind, names);
        let button = under(b);
        let words = button.words().replace('\n', "  ");
        // SAFETY: a menu tells its entries at any time.
        for item in menu.itemArray().to_vec().iter().filter(|item| item.title().to_string() == words) {
            item.setState(NSControlStateValueOn);
        }
        menu.popUpMenuPositioningItem_atLocation_inView(None, button.foot(), Some(button));
    }

    fn fill(&self, menu: &NSMenu, kind: isize, names: &[String]) {
        let Some(ground) = self.window.contentView() else { return };
        for (n, name) in names.iter().enumerate() {
            let item = NSMenuItem::new(self.mtm);
            item.setTitle(&NSString::from_str(name));
            item.setTag(kind + n as isize);
            // SAFETY: the ground has `pick:`, which takes the item.
            unsafe {
                item.setTarget(Some(&ground));
                item.setAction(Some(sel!(pick:)));
            }
            menu.addItem(&item);
        }
    }

    fn ask_signature(&self) {
        let mut names = vec!["No signature".to_string()];
        names.extend(settings::with(|settings| settings.signatures.iter().map(|one| one.title.clone()).collect::<Vec<_>>()));
        self.menu(SIGNATURE, &names, |b| &b.signature);
    }

    /// What is needed now and then: a picture in the text, a template, a nudge for later, and the end of this draft.
    fn more(&self, menu: &NSMenu) {
        if self.later.get().is_some() {
            self.fill(menu, DEED + 3, &["Cancel Scheduled Sending".into()]);
            menu.addItem(&NSMenuItem::separatorItem(self.mtm));
        }
        if self.other_way().is_some() {
            self.fill(menu, DEED + 2, &[if self.to_all.get() == Some(true) { "Reply Only to Sender" } else { "Reply to All" }.into()]);
            menu.addItem(&NSMenuItem::separatorItem(self.mtm));
        }
        self.fill(menu, DEED, &["Insert Picture\u{2026}".into()]);
        for (name, fill) in [("Templates", Self::templates as fn(&Self, &NSMenu)), ("Nudge", Self::reminds)] {
            let (item, under) = (NSMenuItem::new(self.mtm), NSMenu::new(self.mtm));
            item.setTitle(&NSString::from_str(name));
            fill(self, &under);
            item.setSubmenu(Some(&under));
            menu.addItem(&item);
        }
        menu.addItem(&NSMenuItem::separatorItem(self.mtm));
        self.fill(menu, DEED + 1, &["Delete Draft".into()]);
    }

    fn templates(&self, menu: &NSMenu) {
        let names: Vec<String> = settings::with(|settings| settings.templates.iter().map(|one| one.title.clone()).collect());
        if names.is_empty() {
            let item = NSMenuItem::new(self.mtm);
            item.setTitle(&NSString::from_str("Add Templates in Settings\u{2026}"));
            // SAFETY: the delegate of the app has `showTemplates:`.
            unsafe { item.setAction(Some(sel!(showTemplates:))) };
            menu.addItem(&item);
        }
        self.fill(menu, TEMPLATE, &names);
    }

    /// How long the others may take to answer before a nudge lies ready.
    fn reminds(&self, menu: &NSMenu) {
        let head = NSMenuItem::new(self.mtm);
        head.setTitle(&NSString::from_str("Have a Nudge Ready if Nobody Answers"));
        head.setEnabled(false);
        menu.addItem(&head);
        let names: Vec<String> = PLANS.iter().map(|plan| plan.0.to_string()).chain(["No Nudges".into()]).collect();
        self.fill(menu, CHASE, &names);
        if let Some(item) = menu.itemWithTag(CHASE + chase::wanted(&self.marker.borrow()).unwrap_or(PLANS.len()) as isize) {
            item.setState(objc2_app_kit::NSControlStateValueOn);
        }
        // Only a mail that was written before nudges took their place still has a reminder. It can be taken off here.
        if self.remind.get() != 0 {
            menu.addItem(&NSMenuItem::separatorItem(self.mtm));
            let head = NSMenuItem::new(self.mtm);
            head.setTitle(&NSString::from_str("Remind Me if Nobody Answers"));
            head.setEnabled(false);
            menu.addItem(&head);
            let times = crate::deed::answer_times();
            let mut names: Vec<String> = times.iter().map(|(name, time, _)| format!("{name}, {time}")).collect();
            names.push("No Reminder".into());
            self.fill(menu, REMIND, &names);
            let now = times.iter().position(|one| one.2 == self.remind.get()).or((self.remind.get() == 0).then_some(times.len()));
            if let Some(item) = now.and_then(|n| menu.itemWithTag(REMIND + n as isize)) {
                item.setState(objc2_app_kit::NSControlStateValueOn);
            }
        }
    }

    fn tell_remind(&self) {
        let until = moved(self.remind.get(), self.later.get(), 1);
        let reminder = (until != 0).then(|| format!("Reminder {} if nobody answers", when::in_mail(until, when::now())));
        let nudges = chase::wanted(&self.marker.borrow()).map(|n| format!("A nudge is ready {}{} if nobody answers", PLANS[n].0[..1].to_lowercase(), &PLANS[n].0[1..]));
        let sends = self.later.get().map(|when| format!("Sends {}{}", when::in_mail((when / 1000) as u32, when::now()), if self.held.get() { " once you close this window" } else { "" }));
        self.window.setSubtitle(&NSString::from_str(&[sends, reminder, nudges].into_iter().flatten().collect::<Vec<_>>().join(". ")));
    }

    fn picked(&self, tag: isize) {
        if tag >= ACCOUNT {
            return self.send_from((tag - ACCOUNT) as usize);
        }
        let n = (tag % 100) as usize;
        match tag / 100 * 100 {
            DEED if n == 0 => self.choose(true),
            DEED if n == 2 => self.turn_around(),
            DEED if n == 3 => self.unschedule(),
            DEED => self.delete(),
            FONT => self.text.dress(&|look| look.family = if n == 0 { String::new() } else { FONTS[n].into() }),
            SIZE => self.text.dress(&|look| look.size = Some(SIZES[n]).filter(|size| *size != 14)),
            REMIND => {
                self.remind.set(crate::deed::answer_times().get(n).map_or(0, |one| one.2));
                self.version.set(self.version.get() + 1);
                self.tell_remind();
            }
            CHASE => {
                chase::want(&self.marker.borrow(), (n < PLANS.len()).then_some(n));
                self.tell_remind();
            }
            TEMPLATE => {
                let Some(one) = settings::with(|settings| settings.templates.get(n).cloned()) else { return };
                if self.subject.stringValue().length() == 0 {
                    self.subject.setStringValue(&NSString::from_str(&one.subject));
                }
                let first = addresses(&line(&self.fields[TO])).first().and_then(|(name, _)| name.split_whitespace().next().map(str::to_owned));
                // Without a name it stays, so that the person sees what is missing.
                let html = first.map_or_else(|| one.html.clone(), |first| one.html.replace(crate::prefs::FIRST_NAME, &first.replace(['<', '>', '&'], "")));
                let (html, mut pictures) = compose::unpacked(&html, || format!("{}@mailwoot", random()));
                self.files.borrow_mut().append(&mut pictures);
                self.text.insert(&rich::from_html(&html), &self.source());
            }
            _ => {
                self.sign(n.checked_sub(1));
                self.lay_quote();
                self.fit();
                self.touched();
            }
        }
        self.show_look();
    }

    fn send_from(&self, new: usize) {
        if self.waiting.get() > 0 && (self.old.get() || self.written.get()) {
            // The files that are on their way look for the draft as it is now.
            self.turns.set(Some(new));
            return crate::toast::wait("The sender changes as soon as the files are here", 60.0);
        }
        let old = self.account.replace(new);
        if old == new {
            return;
        }
        // Another account cannot take a draft over, so the one of the old account goes.
        let gone = self.written.replace(false).then(|| Event::Away(self.accounts[old].0, self.marker.borrow().clone(), self.old.get().then(|| self.quoted.get())));
        if gone.is_some() {
            *self.marker.borrow_mut() = self::marker(&self.account().2);
            self.old.set(false);
            self.written_here.set(false);
        }
        // The old draft and its time go together, and this one gets the time when the window closes.
        self.held.set(self.later.get().is_some());
        self.show_from();
        // Its number of the conversation means something only in the account that has it.
        self.thread.set(None);
        self.sign(settings::with(|settings| settings.signature_of(&self.account().2)));
        self.lay_quote();
        self.fit();
        self.touched();
        self.cards();
        if let Some(gone) = gone {
            // The new one is saved before the old one goes, so that there is one at any moment.
            self.save(false);
            with_mails(|mails| mails.tell(gone));
        }
    }

    fn go_to(&self, n: usize) {
        let mut shown = self.shown.get();
        if !std::mem::replace(&mut shown[n], true) {
            self.shown.set(shown);
            // The new line comes out from under the one above, and pushes everything below it down.
            let stood: Vec<_> = self.window.contentView().iter().flat_map(|ground| ground.subviews().to_vec()).filter(|view| !view.isHidden()).map(|view| (view.frame().origin.y, view)).collect();
            self.place();
            for (was, view) in stood.into_iter().filter(|_| !is_still()) {
                let by = was - view.frame().origin.y;
                if by < -0.5 && let Some(layer) = view.layer() {
                    drift(&layer, "position.y", by, crate::fold::OPEN);
                }
            }
        }
        self.window.makeFirstResponder(Some(&self.fields[n]));
    }

    fn ask_link(&self) {
        let (look, _) = self.text.here();
        let alert = NSAlert::new(self.mtm);
        alert.setMessageText(&NSString::from_str("Link"));
        alert.setInformativeText(&NSString::from_str("Where should it lead?"));
        for name in ["Save", "Cancel"].into_iter().chain((!look.link.is_empty()).then_some("Remove Link")) {
            alert.addButtonWithTitle(&NSString::from_str(name));
        }
        let field = NSTextField::initWithFrame(NSTextField::alloc(self.mtm), rect(0.0, 0.0, 300.0, 24.0));
        field.setStringValue(&NSString::from_str(&look.link));
        field.setPlaceholderString(Some(&NSString::from_str("https://")));
        alert.setAccessoryView(Some(&field));
        alert.window().setInitialFirstResponder(Some(&field));
        let marker = self.marker.borrow().clone();
        let done = RcBlock::new(move |button: NSModalResponse| {
            let Some(sheet) = find(&marker).filter(|_| button != NSAlertSecondButtonReturn) else { return };
            let to = if button == NSAlertFirstButtonReturn { compose::address_of(&field.stringValue().to_string()) } else { String::new() };
            sheet.text.link(&to);
        });
        alert.beginSheetModalForWindow_completionHandler(&self.window, Some(&done));
    }
}

/// The names of the pictures in quoted mails.
pub fn seen() -> HashSet<String> {
    OPEN.with_borrow(|all| all.iter().flat_map(|sheet| sheet.pages.borrow().iter().flatten().flat_map(|page| page.pictures(sheet.quoted.get()).to_vec()).collect::<Vec<_>>()).collect())
}

/// For the tour: the text of the window in front, and whether a helper words it right now.
pub fn in_front() -> (String, bool) {
    let sheet = OPEN.with_borrow(|all| all.iter().find(|sheet| sheet.window.isKeyWindow()).cloned());
    sheet.map_or_else(Default::default, |sheet| (sheet.text.string().to_string(), sheet.is_working()))
}

/// For the tour: how high the text in front is. A quote that is one letter wide would make it very high.
/// For the tour: a file is dropped on the text in front. Gives how many files go along then.
pub fn drop_file(path: &Path) -> usize {
    let sheet = OPEN.with_borrow(|all| all.iter().find(|sheet| sheet.window.isKeyWindow()).cloned());
    sheet.map_or(0, |sheet| {
        sheet.given(Given::Files(vec![path.into()]));
        sheet.files.borrow().len()
    })
}

/// For the album: the people in To are chosen, or the text has the keyboard again.
pub fn choose_people(on: bool) {
    let Some(sheet) = OPEN.with_borrow(|all| all.iter().find(|sheet| sheet.window.isKeyWindow()).cloned()) else { return };
    if on {
        sheet.window.makeFirstResponder(Some(&sheet.fields[TO]));
        // SAFETY: the method takes any sender.
        sheet.fields[TO].currentEditor().inspect(|editor| unsafe { editor.selectAll(None) });
    } else {
        sheet.window.makeFirstResponder(Some(&sheet.text));
    }
}

/// For the album: puts the cursor behind the recipients, or leaves only the first of them.
pub fn write_person(on: bool) {
    let Some(sheet) = OPEN.with_borrow(|all| all.iter().find(|sheet| sheet.window.isKeyWindow()).cloned()) else { return };
    let field = &sheet.fields[TO];
    if on {
        sheet.window.makeFirstResponder(Some(field));
        // SAFETY: the method takes any sender.
        field.currentEditor().inspect(|editor| unsafe { let () = msg_send![&**editor, moveToEndOfDocument: None::<&AnyObject>]; });
    } else {
        sheet.window.makeFirstResponder(Some(&sheet.text));
        let first = addresses(&line(field)).into_iter().take(1).map(|(name, address)| person(&name, &address)).collect::<String>();
        fill(field, &first);
    }
}

pub fn text_height() -> f64 {
    OPEN.with_borrow(|all| all.iter().find(|sheet| sheet.window.isKeyWindow()).map_or(0.0, |sheet| sheet.text.frame().size.height))
}

/// For the tour: which of To, Cc and Bcc the window in front has a line for.
pub fn heads() -> [bool; 3] {
    OPEN.with_borrow(|all| all.iter().find(|sheet| sheet.window.isKeyWindow()).map(|sheet| sheet.shown.get()).unwrap_or_default())
}

/// For the tour: puts files into the window in front, and tells how many of its cards show a photo.
pub fn attach(paths: &[PathBuf]) {
    OPEN.with_borrow(|all| all.iter().find(|sheet| sheet.window.isKeyWindow()).cloned()).inspect(|sheet| sheet.attach(paths));
}

/// Puts files into the mail that was just opened with `write_for`.
pub fn attach_to_new(paths: &[PathBuf]) {
    OPEN.with_borrow(|all| all.last().cloned()).inspect(|sheet| sheet.attach(paths));
}

/// Puts a file from this Mac into the mail with this marker.
pub fn attach_to(marker: &str, path: &Path) {
    find(marker).inspect(|sheet| sheet.attach(&[path.into()]));
}

/// The same with the file of this name that hangs on another mail. Nothing leaves before it has come.
pub fn attach_from(marker: &str, mail: u32, name: &str) {
    let Some(sheet) = find(marker) else { return };
    sheet.waiting.set(sheet.waiting.get() + 1);
    let (marker, name) = (marker.to_string(), name.to_string());
    with_mails(|mails| mails.tell(Event::Whole(mail, Box::new(move |whole| {
        // By its name and not by its number, because nobody may get another file than the one that the person has seen.
        let file = whole.and_then(|whole| whole.files().into_iter().find(|file| file.id.is_empty() && file.name.replace('\n', " ") == name));
        DispatchQueue::main().exec_async(move || match file {
            Some(Attached { kind, at, here, .. }) if at.is_empty() => came(&marker, name, kind, Some(here)),
            Some(Attached { kind, at, .. }) => with_mails(|mails| mails.tell(Event::Bytes(mail, at, Box::new(move |bytes| DispatchQueue::main().exec_async(move || came(&marker, name, kind, bytes)))))),
            None => came(&marker, name, String::new(), None),
        });
    }))));
}

/// That file is here, or cannot be had.
fn came(marker: &str, name: String, kind: String, bytes: Option<Vec<u8>>) {
    let Some(sheet) = find(marker) else { return };
    sheet.waiting.set(sheet.waiting.get() - 1);
    match bytes {
        Some(bytes) => sheet.add(File { name, kind, id: String::new(), bytes }, true),
        None => {
            // One that was to leave at once stays, so that nobody gets a mail that speaks of a file and has none.
            sheet.due.take();
            sheet.tell("A file is missing", &format!("\u{201c}{name}\u{201d} could not be fetched from your mail service. Attach it again before you send this."));
        }
    }
    sheet.ready();
}

pub fn photos() -> usize {
    let sheet = OPEN.with_borrow(|all| all.iter().find(|sheet| sheet.window.isKeyWindow()).cloned());
    sheet.and_then(|sheet| sheet.buttons.get().map(|b| b.files.borrow().iter().filter(|(card, _)| card.photo().is_some()).count())).unwrap_or(0)
}

/// For trials: the ground of the window in front.
fn desk() -> Option<Retained<CALayer>> {
    OPEN.with_borrow(|all| all.iter().find(|sheet| sheet.window.isKeyWindow()).cloned())?.desk.layer()
}

pub fn halt() {
    desk().inspect(|layer| crate::fold::halt(layer));
}

/// For the tour: what opens in the window in front is open at once.
pub fn arrive() {
    desk().inspect(|layer| crate::fold::uncover(layer));
}

/// For the tour: the button for the older mail with these words in the window in front, if it is in sight.
pub fn original(words: &str) -> Option<Retained<Button>> {
    let sheet = OPEN.with_borrow(|all| all.iter().find(|sheet| sheet.window.isKeyWindow()).cloned())?;
    sheet.original.get()?.iter().find(|button| !button.isHidden() && button.words() == words).cloned()
}

/// The person wants the interface larger or smaller.
pub fn enlarge() {
    OPEN.with_borrow(|all| all.iter().for_each(|sheet| {
        crate::panes::enlarge(&sheet.scroll);
        sheet.place();
    }));
}

/// Pictures of a mail have come, which may stand in a quote.
pub fn pictured() {
    OPEN.with_borrow(|all| all.iter().for_each(|sheet| sheet.desk.setNeedsDisplay(true)));
}
