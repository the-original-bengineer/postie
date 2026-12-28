//! How the conversation with a helper looks: what the person asked in a bubble at the right, and the answer as text with headings, points and links into the mail.
use agent::answer::{self, Kind, Run};
use agent::claude::Goal;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2::{AnyThread, MainThreadMarker, define_class, msg_send};
use objc2_app_kit::{
    NSColor, NSCursor, NSCursorAttributeName, NSFont, NSFontAttributeName, NSFontManager, NSFontTraitMask, NSForegroundColorAttributeName, NSLinkAttributeName, NSMutableParagraphStyle, NSParagraphStyleAttributeName,
    NSTextAlignment, NSTextBlock, NSTextBlockLayer, NSTextBlockValueType, NSTextTab, NSTextView,
};
use objc2_foundation::{NSArray, NSAttributedString, NSDictionary, NSMutableAttributedString, NSMutableDictionary, NSRange, NSRect, NSRectEdge, NSString};

use crate::draw::{Font, Pen, themed};
use crate::panes;

/// Around the words in a bubble, at their sides and over them, and how much stays free at its left at least.
const PAD: (f64, f64) = (8.0, 7.0);
const FREE: f64 = 32.0;
/// AppKit keeps so much of each line free at both of its ends.
const ENDS: f64 = 5.0;
/// From one depth of points to the next.
const STEP: f64 = 16.0;

#[derive(Clone, Copy, PartialEq)]
pub enum Who {
    Person,
    Helper,
    /// Something that did not work.
    Trouble,
    /// It was stopped.
    Stopped,
    /// A draft that it has written, by its marker. The panel lays a card over the room that is kept for it.
    Card,
}

define_class!(
    // SAFETY: NSTextBlock is made to be subclassed for its place on the page, and has nothing that we would have to keep.
    #[unsafe(super(NSTextBlock))]
    #[name = "EmailAsked"]
    struct Asked;

    impl Asked {
        /// As wide as its words, as far as there is room, and at the right edge.
        #[unsafe(method(rectForLayoutAtPoint:inRect:textContainer:characterRange:))]
        fn room(&self, at: objc2_foundation::NSPoint, within: NSRect, container: &AnyObject, range: NSRange) -> NSRect {
            // SAFETY: the method of the class above takes the same.
            let mut room: NSRect = unsafe { msg_send![super(self), rectForLayoutAtPoint: at, inRect: within, textContainer: container, characterRange: range] };
            let wide = self.contentWidth().min(within.size.width - FREE - 2.0 * PAD.0).max(20.0);
            room.origin.x = within.origin.x + within.size.width - PAD.0 - wide;
            room.size.width = wide;
            room
        }

        #[unsafe(method(drawBackgroundWithFrame:inView:characterRange:layoutManager:))]
        fn draw(&self, frame: NSRect, _view: &AnyObject, _range: NSRange, _layout: &AnyObject) {
            if let Some(pen) = Pen::current() {
                themed(|t| pen.round(frame, 16.0, &t.accent));
            }
        }
    }
);

impl Asked {
    fn new(wide: f64) -> Retained<Self> {
        // SAFETY: the usual way to make an object.
        let this: Retained<Self> = unsafe { msg_send![super(Self::alloc().set_ivars(())), init] };
        this.setContentWidth_type(wide, NSTextBlockValueType::AbsoluteValueType);
        for (edge, wide) in [(NSRectEdge::MinX, PAD.0), (NSRectEdge::MaxX, PAD.0), (NSRectEdge::MinY, PAD.1), (NSRectEdge::MaxY, PAD.1)] {
            this.setWidth_type_forLayer_edge(wide, NSTextBlockValueType::AbsoluteValueType, NSTextBlockLayer::Padding, edge);
        }
        this
    }
}

type Looks = Retained<NSMutableDictionary<NSString, AnyObject>>;

fn set(looks: &Looks, key: &NSString, value: &AnyObject) {
    // SAFETY: a string is copied as a key, and each value has the type that AppKit expects for it.
    unsafe { looks.setObject_forKey(value, ProtocolObject::from_ref(key)) };
}

fn add(text: &NSMutableAttributedString, words: &str, font: &NSFont, color: &NSColor, style: &NSMutableParagraphStyle, link: Option<Goal>) {
    let looks: Looks = NSMutableDictionary::new();
    // SAFETY: the keys are constants of AppKit.
    unsafe {
        set(&looks, NSFontAttributeName, font);
        set(&looks, NSForegroundColorAttributeName, color);
        set(&looks, NSParagraphStyleAttributeName, style);
        link.iter().for_each(|goal| set(&looks, NSLinkAttributeName, &NSString::from_str(&goal.written())));
    }
    // SAFETY: the values have the types that AppKit expects.
    let part = unsafe { NSAttributedString::new_with_attributes(&NSString::from_str(words), &looks) };
    text.appendAttributedString(&part);
}

fn paragraph(before: f64) -> Retained<NSMutableParagraphStyle> {
    let style = NSMutableParagraphStyle::new();
    style.setLineSpacing(2.5);
    style.setParagraphSpacingBefore(before);
    style
}

/// An empty line that is so high. A bubble has no air of its own around it.
pub fn gap(text: &NSMutableAttributedString, high: f64) {
    let style = NSMutableParagraphStyle::new();
    style.setMinimumLineHeight(high);
    style.setMaximumLineHeight(high);
    add(text, "\n", &NSFont::systemFontOfSize(4.0), &NSColor::labelColor(), &style, None);
}

fn font(run: &Run, size: f64, is_head: bool) -> Retained<NSFont> {
    if run.code {
        // SAFETY: the weight is a plain number that AppKit exports.
        return NSFont::monospacedSystemFontOfSize_weight(size - 1.0, unsafe { objc2_app_kit::NSFontWeightRegular });
    }
    let font = if run.bold || is_head { NSFont::boldSystemFontOfSize(size) } else { NSFont::systemFontOfSize(size) };
    match MainThreadMarker::new() {
        Some(mtm) if run.italic => NSFontManager::sharedFontManager(mtm).convertFont_toHaveTrait(&font, NSFontTraitMask::ItalicFontMask),
        _ => font,
    }
}

/// How the links look, which is the same for all of them.
pub fn prepare(view: &NSTextView) {
    // Only the older layout of AppKit knows blocks.
    // SAFETY: asking for it is what chooses it.
    let _ = unsafe { view.layoutManager() };
    let looks: Looks = NSMutableDictionary::new();
    // SAFETY: the keys are constants of AppKit, and the values have the types that it expects.
    unsafe {
        set(&looks, NSForegroundColorAttributeName, &NSColor::controlAccentColor());
        set(&looks, NSCursorAttributeName, &NSCursor::pointingHandCursor());
        view.setLinkTextAttributes(Some(&looks));
    }
}

/// One thing that was said, behind the others.
pub fn write(text: &NSMutableAttributedString, who: Who, words: &str, is_first: bool) {
    let size = 13.0 * panes::zoom();
    let (plain, grey) = (NSColor::labelColor(), NSColor::secondaryLabelColor());
    let words = words.trim_end();
    match who {
        Who::Person => {
            if !is_first {
                gap(text, 18.0);
            }
            let letters = Font::system(size, 0.0, 0.0);
            let wide = words.lines().map(|line| letters.width(line)).fold(0.0, f64::max);
            let style = NSMutableParagraphStyle::new();
            style.setLineSpacing(2.0);
            style.setTextBlocks(&NSArray::from_slice(&[&**Asked::new((wide + 2.0 * ENDS + 2.0).ceil())]));
            add(text, &format!("{words}\n"), &NSFont::systemFontOfSize(size), &NSColor::whiteColor(), &style, None);
            gap(text, 10.0);
        }
        Who::Helper => for (n, block) in answer::read(words).iter().enumerate() {
            let (above, deep) = (if n == 0 { 0.0 } else if block.kind == Kind::Head { 12.0 } else if block.apart { 9.0 } else { 3.0 }, if let Kind::Point { deep, .. } = block.kind { deep as f64 } else { 0.0 });
            let style = paragraph(above);
            if let Kind::Point { number, .. } = block.kind {
                let (at, room) = (STEP * deep, if number.is_some_and(|number| number > 9) { STEP + 8.0 } else { STEP });
                style.setFirstLineHeadIndent(at);
                style.setHeadIndent(at + room);
                // SAFETY: no options are given.
                let tab = unsafe { NSTextTab::initWithTextAlignment_location_options(NSTextTab::alloc(), NSTextAlignment::Left, at + room, &NSDictionary::new()) };
                style.setTabStops(Some(&NSArray::from_retained_slice(&[tab])));
                add(text, &number.map_or("\u{2022}\t".into(), |number| format!("{number}.\t")), &NSFont::systemFontOfSize(size), &grey, &style, None);
            } else if block.kind == Kind::Code {
                style.setFirstLineHeadIndent(8.0);
                style.setHeadIndent(8.0);
            }
            for run in &block.runs {
                add(text, &run.words, &font(run, size, block.kind == Kind::Head), &plain, &style, run.opens);
            }
            add(text, "\n", &NSFont::systemFontOfSize(size), &plain, &style, None);
        },
        Who::Trouble => add(text, &format!("{words}\n"), &NSFont::systemFontOfSize(size), &NSColor::systemRedColor(), &paragraph(6.0), None),
        Who::Card => {}
        Who::Stopped => add(text, &format!("{words}\n"), &NSFont::systemFontOfSize(size), &grey, &paragraph(6.0), None),
    }
}
