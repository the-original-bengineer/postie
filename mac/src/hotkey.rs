//! The one key of this app that works while another one is in front: it begins a recording and ends it. macOS hands it over without asking the person for anything, and tells this app about no other key.
use std::cell::Cell;
use std::ffi::c_void;
use std::ptr::null_mut;

use dispatch2::DispatchQueue;

use crate::{option, settings, tray};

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
}

/// `kEventClassKeyboard` and `kEventHotKeyPressed`.
static PRESSED: Kind = Kind { class: u32::from_be_bytes(*b"keyb"), kind: 5 };
/// The key with the R, and Control, Option and Command as Carbon counts them. It is `tray::RECORD`.
const R: u32 = 15;
const HELD: u32 = 0x1000 | 0x0800 | 0x0100;

thread_local! {
    static KEY: Cell<*mut c_void> = const { Cell::new(null_mut()) };
    static HEARS: Cell<bool> = const { Cell::new(false) };
    static TAKEN: Cell<bool> = const { Cell::new(false) };
}

/// Another app has this key, or macOS does not give it for another reason.
pub fn is_taken() -> bool {
    TAKEN.get()
}

/// Asks for the key or gives it back, as the settings say. Always on the main thread.
pub fn settle() {
    // Beside a trial the app of the person may run, and the key belongs to that.
    let wants = settings::with(|settings| settings.record_key) && option("--data").is_none();
    if !wants {
        TAKEN.set(false);
        let key = KEY.replace(null_mut());
        if !key.is_null() {
            // SAFETY: it came from the call below and is given back once.
            unsafe { UnregisterEventHotKey(key) };
        }
        return;
    }
    if !KEY.get().is_null() {
        return;
    }
    // SAFETY: plain calls into Carbon from the main thread. The kinds are read before the call comes back, and the handler lives as long as the program.
    let trouble = unsafe {
        let target = GetApplicationEventTarget();
        if !HEARS.get() {
            HEARS.set(InstallEventHandler(target, pressed, 1, &raw const PRESSED, null_mut(), null_mut()) == 0);
        }
        let mut key = null_mut();
        let trouble = RegisterEventHotKey(R, HELD, Name { signature: u32::from_be_bytes(*b"Post"), id: 1 }, target, 0, &raw mut key);
        KEY.set(key);
        trouble
    };
    TAKEN.set(trouble != 0 || !HEARS.get());
}

/// It is the only key that was asked for, so nobody has to look which one it is.
unsafe extern "C" fn pressed(_next: *mut c_void, _event: *mut c_void, _about: *mut c_void) -> Status {
    DispatchQueue::main().exec_async(tray::turn);
    0
}
