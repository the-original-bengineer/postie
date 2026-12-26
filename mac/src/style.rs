//! The window with the notes about how the person writes. What they change there is kept at once, and from then on it is theirs and no agent touches it.
use std::cell::RefCell;
use std::path::PathBuf;

use agent::style;
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSAccessibility, NSAutoresizingMaskOptions as Fit, NSBackingStoreType, NSColor, NSFont, NSScrollView, NSTextDelegate, NSTextField, NSTextView, NSTextViewDelegate, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{NSNotification, NSSize, NSString};

use crate::button::{Button, Style};
use crate::draw::rect;
use crate::{toast, with_mails};

const WIDE: f64 = 520.0;
const HIGH: f64 = 440.0;
const ABOUT: &str = "Claude reads these notes before it writes a draft for you. Change them as you like. From then on they are yours, and Claude leaves them alone.";

define_class!(
    // SAFETY: NSObject has no conditions for subclasses.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "EmailStyleKeeper"]
    struct Keeper;

    // SAFETY: the protocol has no extra conditions.
    unsafe impl NSObjectProtocol for Keeper {}

    // SAFETY: the method has the signature that AppKit calls.
    unsafe impl NSTextDelegate for Keeper {
        #[unsafe(method(textDidChange:))]
        fn changed(&self, _note: &NSNotification) {
            keep();
        }
    }

    // SAFETY: the protocol has no extra conditions.
    unsafe impl NSTextViewDelegate for Keeper {}
);

struct Open {
    window: Retained<NSWindow>,
    text: Retained<NSTextView>,
    /// A text view does not hold it.
    _keeper: Retained<Keeper>,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
}

fn dir() -> PathBuf {
    let mut dir = PathBuf::new();
    with_mails(|mails| dir = mails.dir().into());
    dir
}

/// Whether there are any notes.
pub fn is_known() -> bool {
    style::read(&dir()).is_some()
}

fn keep() {
    let typed = OPEN.with_borrow(|open| open.as_ref().map(|open| open.text.string().to_string()));
    if let Some(typed) = typed && style::write(&dir(), &typed, true).is_err() {
        toast::warn("The notes could not be saved. Look whether the disk of this Mac is full.");
    }
}

/// An agent has made new notes.
pub fn renew() {
    let notes = style::read(&dir()).map(|notes| notes.text).unwrap_or_default();
    OPEN.with_borrow(|open| if let Some(open) = open { open.text.setString(&NSString::from_str(&notes)) });
}

pub fn open() {
    let there = OPEN.with_borrow(|open| open.as_ref().map(|open| open.window.clone()));
    let window = there.or_else(|| {
        let made = make()?;
        let window = made.window.clone();
        OPEN.set(Some(made));
        Some(window)
    });
    renew();
    window.inspect(|window| window.makeKeyAndOrderFront(None));
}

/// New notes take the place of these. Until they are there the old ones stay.
fn learn_again() {
    crate::ask("Learn how you write again?", "Claude looks at what you have sent lately and makes new notes. They take the place of these, also of what you have changed.", &["Learn Again".into()], |_| {
        let dir = dir();
        if let Some(notes) = style::read(&dir) {
            _ = style::write(&dir, &notes.text, false);
        }
        crate::claude::learn();
    });
}

fn make() -> Option<Open> {
    let mtm = MainThreadMarker::new()?;
    let how = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Resizable;
    // SAFETY: the usual way to make a window. `OPEN` holds it for as long as the app runs, so AppKit may not release it as well.
    let window = unsafe {
        let window = NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), rect(0.0, 0.0, WIDE, HIGH), how, NSBackingStoreType::Buffered, false);
        window.setReleasedWhenClosed(false);
        window
    };
    window.setTitle(&NSString::from_str("How You Write"));
    window.setMinSize(NSSize::new(380.0, 300.0));
    let root = crate::root(mtm, WIDE, HIGH);
    let about = NSTextField::wrappingLabelWithString(&NSString::from_str(ABOUT), mtm);
    about.setFrame(rect(20.0, 16.0, WIDE - 40.0, 36.0));
    about.setAutoresizingMask(Fit::ViewWidthSizable);
    about.setFont(Some(&NSFont::systemFontOfSize(12.0)));
    about.setTextColor(Some(&NSColor::secondaryLabelColor()));
    root.addSubview(&about);
    let area = rect(20.0, 62.0, WIDE - 40.0, HIGH - 62.0 - 60.0);
    let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), area);
    scroll.setAutoresizingMask(Fit::ViewWidthSizable | Fit::ViewHeightSizable);
    scroll.setHasVerticalScroller(true);
    let text = NSTextView::initWithFrame(NSTextView::alloc(mtm), rect(0.0, 0.0, area.size.width, area.size.height));
    text.setAutoresizingMask(Fit::ViewWidthSizable);
    text.setRichText(false);
    text.setAllowsUndo(true);
    text.setFont(Some(&NSFont::systemFontOfSize(13.0)));
    text.setTextContainerInset(NSSize::new(8.0, 10.0));
    text.setAccessibilityLabel(Some(&NSString::from_str("How You Write")));
    // SAFETY: the usual way to make an object.
    let keeper: Retained<Keeper> = unsafe { msg_send![Keeper::alloc(mtm), init] };
    text.setDelegate(Some(ProtocolObject::from_ref(&*keeper)));
    scroll.setDocumentView(Some(&text));
    root.addSubview(&scroll);
    let again = Button::new(mtm, rect(20.0, HIGH - 46.0, 130.0, 30.0), None, "Learn Again\u{2026}", "", Style::Framed, false, learn_again);
    again.setAutoresizingMask(Fit::ViewMinYMargin);
    root.addSubview(&again);
    window.setContentView(Some(&root));
    window.center();
    Some(Open { window, text, _keeper: keeper })
}
