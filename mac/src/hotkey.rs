//! The two keys of this app that work while another one is in front: one begins a recording and ends it, the other opens the small window that writes an email from one sentence. macOS hands them over without
//! asking the person for anything, and tells this app about no other key.
use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::null_mut;

use dispatch2::DispatchQueue;

use crate::{option, settings, tell, tray};

type Status = i32;

#[repr(C)]
struct Kind {
    class: u32,
    kind: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Name {
    signature: u32,
    id: u32,
}

type Handler = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> Status;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> *mut c_void;
    fn InstallEventHandler(target: *mut c_void, handler: Handler, many: usize, kinds: *const Kind, about: *mut c_void, made: *mut *mut c_void) -> Status;
    fn RegisterEventHotKey(key: u32, held: u32, name: Name, target: *mut c_void, options: u32, made: *mut *mut c_void) -> Status;
    fn UnregisterEventHotKey(key: *mut c_void) -> Status;
    fn GetEventParameter(event: *mut c_void, name: u32, kind: u32, found: *mut u32, size: usize, whole: *mut usize, into: *mut c_void) -> Status;
}

/// `kEventClassKeyboard` and `kEventHotKeyPressed`.
static PRESSED: Kind = Kind { class: u32::from_be_bytes(*b"keyb"), kind: 5 };
/// `kEventParamDirectObject` and `typeEventHotKeyID`.
const WHICH: (u32, u32) = (u32::from_be_bytes(*b"----"), u32::from_be_bytes(*b"hkid"));
/// The keys that are held, as Carbon counts them.
const CONTROL: u32 = 0x1000;
const OPTION: u32 = 0x0800;
const SHIFT: u32 = 0x0200;
const COMMAND: u32 = 0x0100;
/// The key with the R, and what is held with it. It is `tray::RECORD`.
const RECORD: (u32, u32) = (15, CONTROL | OPTION | COMMAND);
/// What the person can choose from to tell Mailwoot something: as `keys` calls it, the key and what is held.
pub const TELL: [(&str, u32, u32); 3] = [("opt+shift+space", 49, OPTION | SHIFT), ("opt+space", 49, OPTION), ("ctrl+opt+cmd+p", 35, CONTROL | OPTION | COMMAND)];

/// One key that was asked for: which, what macOS made of it, and whether it refused.
#[derive(Clone, Copy)]
struct Slot {
    asked: Option<(u32, u32)>,
    made: *mut c_void,
    taken: bool,
}

thread_local! {
    /// The recording, and the small window.
    static KEYS: Cell<[Slot; 2]> = const { Cell::new([Slot { asked: None, made: null_mut(), taken: false }; 2]) };
    static HEARS: Cell<bool> = const { Cell::new(false) };
}

/// Another app has the key for a recording, or macOS does not give it for another reason.
pub fn is_taken() -> bool {
    KEYS.get()[0].taken
}

pub fn is_tell_taken() -> bool {
    KEYS.get()[1].taken
}

/// The keys that open the small window, unless the person has turned them off, or lets no helper in who could write.
pub fn tell_key() -> Option<&'static str> {
    settings::with(|settings| TELL.iter().find(|one| settings.agents && one.0 == settings.tell_key).map(|one| one.0))
}

/// Asks for the keys or gives them back, as the settings say. Always on the main thread.
pub fn settle() {
    let (records, tells) = (settings::with(|settings| settings.record_key), tell_key());
    // Beside a trial the app of the person may run, and the keys belong to that.
    let is_trial = option("--data").is_some();
    let wanted = [records.then_some(RECORD), TELL.iter().find(|one| Some(one.0) == tells).map(|one| (one.1, one.2))].map(|one| one.filter(|_| !is_trial));
    let mut keys = KEYS.get();
    for (n, (slot, wanted)) in keys.iter_mut().zip(wanted).enumerate() {
        // One that was refused is asked for again: the other app may be gone.
        if slot.asked == wanted && !slot.taken {
            continue;
        }
        if !slot.made.is_null() {
            // SAFETY: it came from the call below and is given back once.
            unsafe { UnregisterEventHotKey(slot.made) };
        }
        *slot = Slot { asked: wanted, made: null_mut(), taken: false };
        let Some((key, held)) = wanted else { continue };
        // SAFETY: plain calls into Carbon from the main thread. The kinds are read before the call comes back, and the handler lives as long as the program.
        let trouble = unsafe {
            let target = GetApplicationEventTarget();
            if !HEARS.get() {
                HEARS.set(InstallEventHandler(target, pressed, 1, &raw const PRESSED, null_mut(), null_mut()) == 0);
            }
            RegisterEventHotKey(key, held, Name { signature: u32::from_be_bytes(*b"Post"), id: n as u32 }, target, 0, &raw mut slot.made)
        };
        slot.taken = trouble != 0 || !HEARS.get();
    }
    KEYS.set(keys);
}

unsafe extern "C" fn pressed(_next: *mut c_void, event: *mut c_void, _about: *mut c_void) -> Status {
    let mut name = Name { signature: 0, id: 0 };
    // SAFETY: Carbon hands over a valid event, and writes a name of just this size into it.
    let trouble = unsafe { GetEventParameter(event, WHICH.0, WHICH.1, null_mut(), size_of::<Name>(), null_mut(), (&raw mut name).cast()) };
    if trouble == 0 {
        DispatchQueue::main().exec_async(if name.id == 0 { tray::turn as fn() } else { tell::turn });
    }
    trouble
}
