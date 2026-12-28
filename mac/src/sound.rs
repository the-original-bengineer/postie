//! What macOS hears for a call: the microphone, and what all other apps play. Core Audio gives both, and says which apps use the microphone, without listening to anything.
//!
//! The sound of the other apps comes from a tap, which macOS has since 14.2. It is looked up when it is wanted, so that the app still starts on a Mac without it. Core Audio calls `heard` on a thread that may
//! never wait, so that one only copies into a `Ring`, and whoever records empties it.
use std::ffi::{c_char, c_void};
use std::ptr::{NonNull, null, null_mut};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::time::Duration;

use agent::calls::teams;
use agent::calls::watch::{self, Used};
use block2::RcBlock;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::{class, msg_send, sel};
use objc2_app_kit::NSRunningApplication;
use objc2_foundation::{NSArray, NSBundle, NSDictionary, NSNumber, NSString};

type Id = u32;
type Status = i32;

#[repr(C)]
struct Address {
    what: u32,
    scope: u32,
    element: u32,
}

/// How samples stand in memory: `AudioStreamBasicDescription`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Format {
    rate: f64,
    kind: u32,
    flags: u32,
    packet_bytes: u32,
    packet_frames: u32,
    frame_bytes: u32,
    channels: u32,
    bits: u32,
    reserved: u32,
}

#[repr(C)]
struct Buffer {
    channels: u32,
    size: u32,
    data: *mut c_void,
}

/// `AudioBufferList`: so many buffers stand behind the first one.
#[repr(C)]
struct Buffers {
    count: u32,
    first: Buffer,
}

type Proc = unsafe extern "C" fn(Id, *const c_void, *const Buffers, *const c_void, *mut Buffers, *const c_void, *mut c_void) -> Status;

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyDataSize(object: Id, address: *const Address, qualifier_size: u32, qualifier: *const c_void, size: *mut u32) -> Status;
    fn AudioObjectGetPropertyData(object: Id, address: *const Address, qualifier_size: u32, qualifier: *const c_void, size: *mut u32, data: *mut c_void) -> Status;
    fn AudioDeviceCreateIOProcID(device: Id, heard: Proc, about: *mut c_void, id: *mut *mut c_void) -> Status;
    fn AudioDeviceDestroyIOProcID(device: Id, id: *mut c_void) -> Status;
    fn AudioDeviceStart(device: Id, id: *mut c_void) -> Status;
    fn AudioDeviceStop(device: Id, id: *mut c_void) -> Status;
    fn AudioHardwareCreateAggregateDevice(about: &NSDictionary<NSString, AnyObject>, device: *mut Id) -> Status;
    fn AudioHardwareDestroyAggregateDevice(device: Id) -> Status;
}

type Awake = NSDictionary<NSNumber, NSArray<NSDictionary<NSString, AnyObject>>>;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMCopyAssertionsByProcess(all: *mut *mut Awake) -> Status;
}

#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {
    static AVMediaTypeAudio: &'static NSString;
}

const SYSTEM: Id = 1;
const GLOBAL: u32 = code(b"glob");
const INPUT: u32 = code(b"inpt");
const DEFAULT_INPUT: u32 = code(b"dIn ");
const DEFAULT_OUTPUT: u32 = code(b"dOut");
const PROCESSES: u32 = code(b"prs#");
const PROCESS_OF: u32 = code(b"id2p");
const BUNDLE: u32 = code(b"pbid");
const HEARS: u32 = code(b"piri");
const PLAYS: u32 = code(b"piro");
const STREAM_FORMAT: u32 = code(b"sfmt");
const TAP_FORMAT: u32 = code(b"tfmt");
const UID: u32 = code(b"uid ");
/// How many samples a device gives in a second right now. The format of a tap goes on to tell the rate from before a headset went over to calls.
const NOMINAL: u32 = code(b"nsrt");
/// Samples as 32-bit floats, and each channel in a buffer of its own.
const IS_FLOAT: u32 = 1;
const IS_APART: u32 = 1 << 5;

/// Music under a call is not part of it.
const MUSIC: [&str; 3] = ["com.spotify.client", "com.apple.Music", "com.apple.podcasts"];

const fn code(name: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*name)
}

/// One value of a Core Audio object, or nothing where it has none.
fn value<T: Copy + Default>(object: Id, what: u32, scope: u32) -> Option<T> {
    let (address, mut size, mut out) = (Address { what, scope, element: 0 }, size_of::<T>() as u32, T::default());
    // SAFETY: Core Audio writes at most `size` bytes to `out`, which has that many, and every type that is asked for here is plain numbers.
    let status = unsafe { AudioObjectGetPropertyData(object, &raw const address, 0, null(), &raw mut size, (&raw mut out).cast()) };
    (status == 0 && size as usize == size_of::<T>()).then_some(out)
}

fn text(object: Id, what: u32) -> Option<String> {
    let (address, mut size, mut out) = (Address { what, scope: GLOBAL, element: 0 }, size_of::<*mut NSString>() as u32, null_mut::<NSString>());
    // SAFETY: these properties are a CFString, which is an NSString, and whoever asks owns it.
    let text = unsafe {
        let status = AudioObjectGetPropertyData(object, &raw const address, 0, null(), &raw mut size, (&raw mut out).cast());
        Retained::from_raw(out).filter(|_| status == 0)
    };
    text.map(|text| text.to_string())
}

fn processes() -> Vec<Id> {
    let (address, mut size) = (Address { what: PROCESSES, scope: GLOBAL, element: 0 }, 0);
    // SAFETY: Core Audio says how large the list is, and then writes at most that much into it.
    unsafe {
        if AudioObjectGetPropertyDataSize(SYSTEM, &raw const address, 0, null(), &raw mut size) != 0 {
            return vec![];
        }
        let mut all = vec![0; size as usize / size_of::<Id>()];
        if AudioObjectGetPropertyData(SYSTEM, &raw const address, 0, null(), &raw mut size, all.as_mut_ptr().cast()) != 0 {
            return vec![];
        }
        all.truncate(size as usize / size_of::<Id>());
        all
    }
}

/// The apps that people have calls in and that use the microphone or play something now.
pub fn used() -> Vec<Used> {
    let mut all: Vec<Used> = vec![];
    for one in processes() {
        let is = |what: u32| value::<u32>(one, what, GLOBAL).is_some_and(|on| on != 0);
        let (hears, plays) = (is(HEARS), is(PLAYS));
        if !hears && !plays {
            continue;
        }
        let Some((app, _)) = text(one, BUNDLE).as_deref().and_then(watch::app) else { continue };
        // A browser has several processes, and one that plays is often not the one that hears.
        match all.iter_mut().find(|other| other.app == app) {
            Some(other) => (other.hears, other.plays) = (other.hears || hears, other.plays || plays),
            None => all.push(Used { app, hears, plays }),
        }
    }
    if all.iter().any(|one| one.app == teams::APP) {
        teams::settle(&mut all, is_in_teams());
    }
    all
}

/// Whether Teams is in a call. It keeps the Mac awake for as long as one goes on and says what for, and anybody may ask macOS about that. Nothing where macOS gives no answer.
pub fn is_in_teams() -> Option<bool> {
    // This is asked for as long as Teams is open, on a thread that never ends.
    autoreleasepool(|_| in_teams())
}

fn in_teams() -> Option<bool> {
    let mut out = null_mut();
    // SAFETY: whoever copies the list owns it. It is a CFDictionary, which is an NSDictionary, from numbers of processes to a list of dictionaries for each.
    let all = unsafe {
        let status = IOPMCopyAssertionsByProcess(&raw mut out);
        Retained::from_raw(out).filter(|_| status == 0)
    }?;
    let (pids, lists) = all.to_vecs();
    Some(pids.iter().zip(lists).any(|(pid, list)| {
        let names: Vec<String> = list.to_vec().iter().filter_map(|one| one.objectForKey(&NSString::from_str("AssertName"))?.downcast::<NSString>().ok().map(|name| name.to_string())).collect();
        if names.is_empty() {
            return false;
        }
        // SAFETY: the method takes a pid_t from any thread, and gives nothing where the process is no app.
        let app: Option<Retained<NSRunningApplication>> = unsafe { msg_send![class!(NSRunningApplication), runningApplicationWithProcessIdentifier: pid.intValue()] };
        let id = app.and_then(|app| app.bundleIdentifier()).map(|id| id.to_string()).unwrap_or_default();
        names.iter().any(|name| teams::is_call(&id, name))
    }))
}

/// Whether the person lets this app use the microphone, or `None` while they have not said.
pub fn is_allowed() -> Option<bool> {
    // SAFETY: AVFoundation has had this class and this method since macOS 10.14, and gives a number.
    let status: isize = unsafe { msg_send![class!(AVCaptureDevice), authorizationStatusForMediaType: AVMediaTypeAudio] };
    match status { 0 => None, 3 => Some(true), _ => Some(false) }
}

/// Has macOS ask the person, once. The answer comes on some thread.
pub fn ask(then: impl Fn(bool) + Send + 'static) {
    let then = RcBlock::new(move |yes: Bool| then(yes.as_bool()));
    // SAFETY: the method copies the block and calls it once with a BOOL.
    let () = unsafe { msg_send![class!(AVCaptureDevice), requestAccessForMediaType: AVMediaTypeAudio, completionHandler: &*then] };
}

/// What macOS says about whether this app may hear what other apps play.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Leave {
    Given,
    Refused,
    /// The person has not been asked.
    Open,
    /// This macOS does not tell.
    Unknown,
}

/// The name of this permission. The person knows it as System Audio Recording.
const HEARING: &str = "kTCCServiceAudioCapture";
/// The person gets so long for their answer.
const ANSWERS: Duration = Duration::from_secs(10 * 60);

type Look = unsafe extern "C" fn(&NSString, *const c_void) -> i32;
type Request = unsafe extern "C" fn(&NSString, *const c_void, &block2::Block<dyn Fn(Bool)>);

/// The two functions with which macOS itself answers and asks. Apple has no open ones for this permission, unlike for the microphone, so a macOS without them is no trouble.
fn asker() -> Option<(Look, Request)> {
    // SAFETY: it is part of macOS and is there in every app already. It stays for as long as the app runs.
    unsafe { libc::dlopen(c"/System/Library/PrivateFrameworks/TCC.framework/TCC".as_ptr(), libc::RTLD_LAZY) };
    let (look, request) = (find(c"TCCAccessPreflight")?, find(c"TCCAccessRequest")?);
    // SAFETY: the functions of these names have had these shapes since macOS 10.14, and an NSString is a CFString.
    Some(unsafe { (std::mem::transmute::<*mut c_void, Look>(look.as_ptr()), std::mem::transmute::<*mut c_void, Request>(request.as_ptr())) })
}

/// Whether the person lets this app hear the others. macOS gives silence, and no error, as long as they do not.
pub fn leave() -> Leave {
    let Some((look, _)) = asker() else { return Leave::Unknown };
    // SAFETY: it reads the name, and there are no options.
    match unsafe { look(&NSString::from_str(HEARING), null()) } { 0 => Leave::Given, 1 => Leave::Refused, _ => Leave::Open }
}

/// Has macOS ask the person whether this app may hear the others, and waits for the answer, so never on the thread of the window. Says whether they do.
pub fn ask_others() -> bool {
    let Some((_, request)) = asker() else { return false };
    // macOS asks once and then keeps to the answer, also to one for an earlier build, which is another app to it. So the old answer goes first.
    if leave() != Leave::Open && let Some(name) = NSBundle::mainBundle().bundleIdentifier() {
        _ = Command::new("/usr/bin/tccutil").args(["reset", "AudioCapture", &name.to_string()]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
    let (tell, told) = channel();
    let then = RcBlock::new(move |yes: Bool| _ = tell.send(yes.as_bool()));
    // SAFETY: it copies the block and calls it once with a BOOL, on a thread of its own.
    unsafe { request(&NSString::from_str(HEARING), null(), &then) };
    let is_given = told.recv_timeout(ANSWERS).unwrap_or(false);
    if is_given {
        ALLOWED.fetch_add(1, Ordering::Relaxed);
    }
    is_given
}

/// How many times the person has allowed it since the app started. A tap from before that stays deaf.
static ALLOWED: AtomicU32 = AtomicU32::new(0);

/// Samples on their way from the thread of Core Audio to the one that records. Neither ever waits for the other. When it is full, what is new is lost.
struct Ring {
    all: Box<[AtomicU32]>,
    /// How many were written and how many were read, ever.
    written: AtomicUsize,
    read: AtomicUsize,
}

impl Ring {
    /// Ten seconds of one channel, more than enough for a Mac that is busy.
    fn new(rate: f64) -> Self {
        Self { all: (0..(rate * 10.0) as usize).map(|_| AtomicU32::new(0)).collect(), written: AtomicUsize::new(0), read: AtomicUsize::new(0) }
    }

    fn put(&self, samples: impl Iterator<Item = f32>) {
        let (mut at, read) = (self.written.load(Ordering::Relaxed), self.read.load(Ordering::Acquire));
        for sample in samples {
            if at.wrapping_sub(read) >= self.all.len() {
                break;
            }
            self.all[at % self.all.len()].store(sample.to_bits(), Ordering::Relaxed);
            at = at.wrapping_add(1);
        }
        self.written.store(at, Ordering::Release);
    }

    fn take(&self, out: &mut Vec<f32>) {
        let (written, read) = (self.written.load(Ordering::Acquire), self.read.load(Ordering::Relaxed));
        let count = written.wrapping_sub(read);
        out.extend((0..count).map(|n| f32::from_bits(self.all[read.wrapping_add(n) % self.all.len()].load(Ordering::Relaxed))));
        self.read.store(written, Ordering::Release);
    }
}

/// What `heard` needs to know.
struct About {
    ring: Arc<Ring>,
    /// The last buffer is the tap. Those before it are the microphone of a headset that also plays.
    last: bool,
}

/// Core Audio has new sound. This may not wait, ask for memory or write anything.
unsafe extern "C" fn heard(_: Id, _: *const c_void, sound: *const Buffers, _: *const c_void, _: *mut Buffers, _: *const c_void, about: *mut c_void) -> Status {
    // SAFETY: Core Audio hands over whole buffers of floats that hold until this returns, and `about` lives until the device was stopped.
    unsafe {
        let about = &*about.cast::<About>();
        if sound.is_null() || (*sound).count == 0 {
            return 0;
        }
        let which = if about.last { (*sound).count as usize - 1 } else { 0 };
        let buffer = &*(&raw const (*sound).first).add(which);
        let channels = buffer.channels.max(1) as usize;
        if buffer.data.is_null() {
            return 0;
        }
        let samples = std::slice::from_raw_parts(buffer.data.cast::<f32>(), buffer.size as usize / size_of::<f32>());
        // More than two channels are those of a studio device, and the person speaks into one of the first.
        let used = channels.min(2);
        about.ring.put(samples.chunks_exact(channels).map(|frame| frame[..used].iter().sum::<f32>() / used as f32));
    }
    0
}

const IS_RATE: std::ops::RangeInclusive<f64> = 8_000.0..=400_000.0;

fn rate_of(device: Id) -> Option<f64> {
    value::<f64>(device, NOMINAL, GLOBAL).filter(|rate| IS_RATE.contains(rate))
}

/// A device that is being listened to. It ends when this is let go of.
struct Ear {
    device: Id,
    id: *mut c_void,
    ring: Arc<Ring>,
    about: NonNull<About>,
    rate: f64,
}

impl Ear {
    fn open(device: Id, format: Format, last: bool) -> Result<Self, String> {
        if format.flags & IS_FLOAT == 0 || format.bits != 32 || !IS_RATE.contains(&format.rate) {
            return Err("The sound of this device cannot be read.".into());
        }
        let ring = Arc::new(Ring::new(format.rate.max(48_000.0)));
        let about = NonNull::from(Box::leak(Box::new(About { ring: ring.clone(), last })));
        let mut ear = Self { device, id: null_mut(), ring, about, rate: format.rate };
        // SAFETY: `heard` has the shape that Core Audio wants, and `about` is let go of only after the device was stopped.
        let status = unsafe {
            let made = AudioDeviceCreateIOProcID(device, heard, about.as_ptr().cast(), &raw mut ear.id);
            if made == 0 { AudioDeviceStart(device, ear.id) } else { made }
        };
        if status != 0 {
            return Err(format!("macOS does not start it ({status})."));
        }
        // A headset takes its lower rate only once somebody listens to it, so what counts is what the device says now.
        ear.rate = rate_of(device).unwrap_or(format.rate);
        Ok(ear)
    }
}

impl Drop for Ear {
    fn drop(&mut self) {
        // SAFETY: once the device was stopped and the number is gone nobody calls `heard` with `about` any more.
        unsafe {
            if !self.id.is_null() {
                AudioDeviceStop(self.device, self.id);
                AudioDeviceDestroyIOProcID(self.device, self.id);
            }
            drop(Box::from_raw(self.about.as_ptr()));
        }
    }
}

/// Something that gives sound, and which device it is for. Once macOS uses another device, or that one goes over to another rate, it has to be opened again.
pub struct Source {
    ear: Option<Ear>,
    device: Id,
    /// The tap and the device that was made for it.
    made: Option<(Id, Id, Unmake)>,
    /// How many times the others were allowed when it was opened.
    allowed: u32,
}

// SAFETY: Core Audio takes its calls from any thread. `about` belongs to the source alone, and `heard` reaches only what is made for several threads.
unsafe impl Send for Source {}

type Make = unsafe extern "C" fn(*mut AnyObject, *mut Id) -> Status;
type Unmake = unsafe extern "C" fn(Id) -> Status;

/// A function that this macOS may not have.
fn find(name: &std::ffi::CStr) -> Option<NonNull<c_void>> {
    let name: *const c_char = name.as_ptr();
    // SAFETY: it only looks for the name.
    NonNull::new(unsafe { libc::dlsym(libc::RTLD_DEFAULT, name) })
}

impl Source {
    /// The microphone that macOS uses now.
    pub fn microphone() -> Result<Self, String> {
        let device = value::<Id>(SYSTEM, DEFAULT_INPUT, GLOBAL).filter(|id| *id != 0).ok_or("This Mac has no microphone.")?;
        let format = value::<Format>(device, STREAM_FORMAT, INPUT).ok_or("The microphone does not say how it sounds.")?;
        Ok(Self { ear: Some(Ear::open(device, format, false)?), device, made: None, allowed: 0 })
    }

    /// What all other apps play.
    pub fn others() -> Result<Self, String> {
        const OLD: &str = "Recording the others needs macOS 14.2 or newer.";
        let allowed = ALLOWED.load(Ordering::Relaxed);
        let output = value::<Id>(SYSTEM, DEFAULT_OUTPUT, GLOBAL).filter(|id| *id != 0).ok_or("This Mac has nothing to play sound with.")?;
        let own = text(output, UID).ok_or("The speakers have no name.")?;
        let (Some(make), Some(unmake), Some(about)) = (find(c"AudioHardwareCreateProcessTap"), find(c"AudioHardwareDestroyProcessTap"), AnyClass::get(c"CATapDescription")) else { return Err(OLD.into()) };
        // SAFETY: these are the functions of these names, and they have these shapes since macOS 14.2.
        let (make, unmake) = unsafe { (std::mem::transmute::<*mut c_void, Make>(make.as_ptr()), std::mem::transmute::<*mut c_void, Unmake>(unmake.as_ptr())) };
        let me = std::process::id();
        let without: Vec<Retained<NSNumber>> = own_process(me).into_iter().chain(processes().into_iter().filter(|one| text(*one, BUNDLE).is_some_and(|name| MUSIC.contains(&&*name)))).map(NSNumber::new_u32).collect();
        let mut tap = 0;
        // SAFETY: the methods of `CATapDescription` as its header has them. Those that a macOS may lack are asked for first.
        let (status, name) = unsafe {
            let new: *mut AnyObject = msg_send![about, alloc];
            let new: *mut AnyObject = msg_send![new, initMonoGlobalTapButExcludeProcesses: &*NSArray::from_retained_slice(&without)];
            let about = Retained::from_raw(new).ok_or(OLD)?;
            let has: bool = msg_send![&*about, respondsToSelector: sel!(setPrivate:)];
            if has {
                let () = msg_send![&*about, setPrivate: true];
            }
            let name: Retained<AnyObject> = msg_send![&*about, UUID];
            let name: Retained<NSString> = msg_send![&*name, UUIDString];
            (make(Retained::as_ptr(&about).cast_mut(), &raw mut tap), name)
        };
        if status != 0 || tap == 0 {
            return Err(format!("macOS does not let Mailwoot hear the call ({status})."));
        }
        let mut this = Self { ear: None, device: output, made: Some((tap, 0, unmake)), allowed };
        let format = value::<Format>(tap, TAP_FORMAT, GLOBAL).ok_or("The call does not say how it sounds.")?;
        let (yes, no) = (number(true), number(false));
        // It runs at once, with silence until somebody speaks. With `tapautostart` it would wait for the first sound.
        let list = |one: Retained<NSDictionary<NSString, AnyObject>>| Retained::into_super(Retained::into_super(NSArray::from_retained_slice(&[one])));
        let device = keep(&[("uid", words(&own))]);
        let heard = keep(&[("uid", Retained::into_super(Retained::into_super(name))), ("drift", yes.clone())]);
        let about = keep(&[
            ("name", words("Postie call")), ("uid", words(&format!("local.postie.call.{me}.{tap}"))), ("master", words(&own)), ("private", yes.clone()), ("stacked", no.clone()), ("tapautostart", no), ("subdevices", list(device)), ("taps", list(heard)),
        ]);
        let mut whole = 0;
        // SAFETY: Core Audio reads the dictionary, whose keys are those of its header, and writes one number.
        let status = unsafe { AudioHardwareCreateAggregateDevice(&about, &raw mut whole) };
        if status != 0 || whole == 0 {
            return Err(format!("macOS does not let Mailwoot hear the call ({status})."));
        }
        this.made = Some((tap, whole, unmake));
        // A tap in one channel has nothing apart, whatever it says.
        this.ear = Some(Ear::open(whole, Format { flags: format.flags & !IS_APART, ..format }, true)?);
        Ok(this)
    }

    pub fn rate(&self) -> f64 {
        self.ear.as_ref().map_or(48_000.0, |ear| ear.rate)
    }

    /// Everything that has come since the last time.
    pub fn take(&self, out: &mut Vec<f32>) {
        if let Some(ear) = &self.ear {
            ear.ring.take(out);
        }
    }

    /// The person has put on headphones, or taken them off, so macOS uses another device. Or a headset has gone over to calls, and gives fewer samples from now on. Or they have only just allowed it.
    pub fn is_old(&self) -> bool {
        if self.made.is_some() && self.allowed != ALLOWED.load(Ordering::Relaxed) {
            return true;
        }
        let now = value::<Id>(SYSTEM, if self.made.is_some() { DEFAULT_OUTPUT } else { DEFAULT_INPUT }, GLOBAL);
        let is_other = |ear: &Ear| rate_of(ear.device).is_some_and(|rate| (rate - ear.rate).abs() > 1.0);
        now.is_some_and(|now| now != 0 && now != self.device) || self.ear.as_ref().is_some_and(is_other)
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        // Nobody may listen to the device any more when it goes.
        self.ear = None;
        if let Some((tap, whole, unmake)) = self.made.take() {
            // SAFETY: both were made here, and nothing uses them now.
            unsafe {
                if whole != 0 {
                    AudioHardwareDestroyAggregateDevice(whole);
                }
                unmake(tap);
            }
        }
    }
}

/// This app as Core Audio knows it, so that its own sounds are not part of a call.
fn own_process(me: u32) -> Option<Id> {
    let (address, mut size, mut out) = (Address { what: PROCESS_OF, scope: GLOBAL, element: 0 }, size_of::<Id>() as u32, 0);
    // SAFETY: Core Audio reads the number of a process and writes that of an object.
    let status = unsafe { AudioObjectGetPropertyData(SYSTEM, &raw const address, size_of::<u32>() as u32, (&raw const me).cast(), &raw mut size, (&raw mut out).cast()) };
    (status == 0 && out != 0).then_some(out)
}

fn words(text: &str) -> Retained<AnyObject> {
    Retained::into_super(Retained::into_super(NSString::from_str(text)))
}

fn number(on: bool) -> Retained<AnyObject> {
    Retained::into_super(Retained::into_super(Retained::into_super(NSNumber::new_bool(on))))
}

fn keep(all: &[(&str, Retained<AnyObject>)]) -> Retained<NSDictionary<NSString, AnyObject>> {
    let names: Vec<Retained<NSString>> = all.iter().map(|one| NSString::from_str(one.0)).collect();
    let names: Vec<&NSString> = names.iter().map(|name| &**name).collect();
    let values: Vec<Retained<AnyObject>> = all.iter().map(|one| one.1.clone()).collect();
    NSDictionary::from_retained_objects(&names, &values)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ring_loses_only_what_is_too_much() {
        let (ring, mut out) = (Ring::new(1.0), vec![]);
        ring.put([1.0, 2.0, 3.0].into_iter());
        ring.take(&mut out);
        ring.put((0..14).map(|n| n as f32));
        ring.take(&mut out);
        assert_eq!(out, [1.0, 2.0, 3.0, 0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]);
        out.clear();
        ring.take(&mut out);
        assert!(out.is_empty());
    }
}
