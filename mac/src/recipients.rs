//! To, Cc and Bcc of a mail that is written. AppKit drops a recipient on another field as the bare text of the name and leaves the recipient where it was. Here the
//! person goes over with the address and leaves the first field.
use std::cell::RefCell;

use engine::people::addresses;
use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSDragOperation, NSDraggingInfo, NSPasteboard, NSPasteboardTypeString, NSTokenField};
use objc2_foundation::{NSCharacterSet, NSObjectProtocol, NSRect, NSString};

/// What was last lifted or copied out of a field: the field, its people, and the text that stands for them outside.
struct Lifted {
    from: Retained<NSTokenField>,
    people: Vec<String>,
    text: String,
}

thread_local! {
    static LIFTED: RefCell<Option<Lifted>> = const { RefCell::new(None) };
}

define_class!(
    // SAFETY: NSTokenField may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSTokenField))]
    #[name = "EmailRecipients"]
    #[thread_kind = MainThreadOnly]
    pub struct Recipients;

    // SAFETY: the protocol has no extra conditions.
    unsafe impl NSObjectProtocol for Recipients {}

    impl Recipients {
        #[unsafe(method(draggingEntered:))]
        fn entered(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            // SAFETY: the method of the class above takes the same information.
            self.coming(info).map_or_else(|| unsafe { msg_send![super(self), draggingEntered: info] }, |_| how(info))
        }

        #[unsafe(method(draggingUpdated:))]
        fn over(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
            // SAFETY: as above.
            self.coming(info).map_or_else(|| unsafe { msg_send![super(self), draggingUpdated: info] }, |_| how(info))
        }

        #[unsafe(method(prepareForDragOperation:))]
        fn prepare(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            // SAFETY: as above.
            self.coming(info).is_some() || unsafe { msg_send![super(self), prepareForDragOperation: info] }
        }

        #[unsafe(method(performDragOperation:))]
        fn dropped(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> bool {
            let Some((from, people)) = self.coming(info) else {
                // SAFETY: as above.
                return unsafe { msg_send![super(self), performDragOperation: info] };
            };
            crate::composer::hand_over(&from, self, people);
            true
        }

        #[unsafe(method(concludeDragOperation:))]
        fn conclude(&self, info: Option<&ProtocolObject<dyn NSDraggingInfo>>) {
            if info.is_none_or(|info| self.coming(info).is_none()) {
                // SAFETY: as above.
                let () = unsafe { msg_send![super(self), concludeDragOperation: info] };
            }
        }
    }
);

impl Recipients {
    pub fn new(mtm: MainThreadMarker, area: NSRect) -> Retained<Self> {
        // SAFETY: the usual way to make a view.
        unsafe { msg_send![super(Self::alloc(mtm).set_ivars(())), initWithFrame: area] }
    }

    /// The people that are dragged here from another field of the same mail. Everything else is left to AppKit.
    fn coming(&self, info: &ProtocolObject<dyn NSDraggingInfo>) -> Option<(Retained<NSTokenField>, Vec<String>)> {
        // Without a source in this program the drag comes from another one.
        info.draggingSource()?;
        // SAFETY: AppKit exports the name.
        let text = info.draggingPasteboard().stringForType(unsafe { NSPasteboardTypeString })?.to_string();
        LIFTED.with_borrow(|lifted| {
            let lifted = lifted.as_ref()?;
            let (here, there) = (self.window()?, lifted.from.window()?);
            let another = !std::ptr::eq(&*lifted.from, &**self) && std::ptr::eq(&*here, &*there);
            (another && lifted.text == text && lifted.people.iter().all(|one| !addresses(one).is_empty())).then(|| (lifted.from.clone(), lifted.people.clone()))
        })
    }
}

/// A list comes in split at semicolons and lines too, as Outlook and a column of a table give it.
pub fn split(field: &NSTokenField) {
    field.setTokenizingCharacterSet(Some(&NSCharacterSet::characterSetWithCharactersInString(&NSString::from_str(",;\n\r"))));
}

/// One of the ways that the source allows. The plain one comes first: it shows no plus sign, and the source takes nothing away by itself.
fn how(info: &ProtocolObject<dyn NSDraggingInfo>) -> NSDragOperation {
    let may = info.draggingSourceOperationMask();
    [NSDragOperation::Generic, NSDragOperation::Move, NSDragOperation::Copy].into_iter().find(|one| may.contains(*one)).unwrap_or(NSDragOperation::None)
}

/// Recipients leave a field for the pasteboard, to be copied or dragged. They take their addresses along, and are remembered in case they land in another field.
pub fn lift(from: &NSTokenField, people: Vec<String>, board: &NSPasteboard) -> bool {
    let text = engine::compose::carried(&people);
    board.clearContents();
    // SAFETY: AppKit exports the name.
    let done = board.setString_forType(&NSString::from_str(&text), unsafe { NSPasteboardTypeString });
    LIFTED.set(Some(Lifted { from: objc2::Message::retain(from), people, text }));
    done
}

/// A window for writing is gone, and with it what was lifted there.
pub fn forget() {
    LIFTED.set(None);
}
