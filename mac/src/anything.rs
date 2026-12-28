//! The search over everything: while the person types into the field of the toolbar, a panel hangs under it with the mail, people, clients, files, calls and meetings that fit. `agent::anything` finds
//! them, the list behind shows all mail with the words as it always did, and the keys stay in the field. How it looks is in `anything::page`.
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ptr::NonNull;
use std::sync::Arc;

use agenda::Event;
use agent::anything::{self, Group, Hit, Kind, MOST, Open, Sought, Stock, Things};
use block2::RcBlock;
use dispatch2::DispatchQueue;
use engine::firms::{self, Firm};
use engine::index::Row;
use engine::place::Folder;
use engine::when;
use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{MainThreadMarker, MainThreadOnly, sel};
use objc2_app_kit::{
    NSAnimatablePropertyContainer, NSAppearance, NSAppearanceCustomization, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSBackingStoreType, NSColor, NSEvent, NSEventMask, NSGlassEffectView, NSPanel, NSScrollView, NSScrollerStyle, NSView, NSWindowOrderingMode, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSPointInRect, NSRect, NSSize};

use crate::draw::{rect, themed};
use crate::forms::Page;
use crate::touch::{Touch, glide};
use crate::{calls, client, files, glass, missed, planner, settings, week, with_mails, with_window};

mod page;

/// The panel hangs so far under the field, and is at least so wide. Around it is room for the shadow of its glass.
const GAP: f64 = 10.0;
const LEAST: f64 = 440.0;
const ROOM: f64 = 32.0;
/// So far it stays from the lower edge of the window.
const FOOT: f64 = 16.0;
/// Whoever types on for so many milliseconds does not wait for what old mail says, and after so many the mail of the last words is gone, whether or not that of the new ones is here.
const RESTS: u64 = 150;
const LATE: u64 = 250;
/// So many of the last searches are kept, and so many conversations tell how things stand with a client.
const KEPT: usize = 6;
const STATES: usize = 80;

/// What the panel shows now.
#[derive(Default)]
pub struct Seen {
    pub typed: String,
    pub sought: Sought,
    pub marks: Vec<String>,
    groups: Vec<Group>,
    pub counts: Vec<(Kind, usize)>,
    /// The kind that the person has chosen, and the result that the arrow keys stand on.
    pub only: Option<Kind>,
    pub at: Option<usize>,
    /// What the person has looked for before, and among which kind.
    pub recent: Vec<(String, Option<Kind>)>,
    /// The mail with these words is still being looked for.
    pub is_early: bool,
    is_among_calls: bool,
}

impl Seen {
    pub fn count(&self, kind: Kind) -> usize {
        self.counts.iter().find(|one| one.0 == kind).map_or(0, |one| one.1)
    }

    /// The kinds with something to show, in their order.
    pub fn shown(&self) -> impl Iterator<Item = &Group> {
        self.groups.iter().filter(|group| !group.hits.is_empty() && self.only.is_none_or(|only| only == group.kind))
    }

    fn hits(&self) -> impl Iterator<Item = &Hit> {
        self.shown().flat_map(|group| &group.hits)
    }

    /// How many lines the arrow keys can stand on.
    fn lines(&self) -> usize {
        if self.sought.is_empty() { self.recent.len() } else { self.hits().count() }
    }

    /// What Return does now.
    pub fn foot(&self) -> &'static str {
        match () {
            () if self.sought.is_empty() => if self.at.is_some() { "Return searches for this again" } else { "Type a name, a word or a number" },
            () if self.at.is_some() => "Return opens this",
            () if self.count(if self.is_among_calls { Kind::Calls } else { Kind::Mail }) == 0 => "",
            () if self.is_among_calls => "Return shows all calls with it",
            () => "Return shows all mail with it",
        }
    }
}

struct Panel {
    panel: Retained<NSPanel>,
    /// Holds the ground, the kinds and the foot, and over that the results. It lies in the glass, where there is any.
    holder: Retained<NSView>,
    glass: Option<Retained<NSGlassEffectView>>,
    base: Retained<Page>,
    scroll: Retained<NSScrollView>,
    results: Retained<Page>,
}

#[derive(Default)]
struct State {
    seen: Seen,
    things: Arc<Things>,
    /// The mail with the words of the list behind, and which conversations do not show yet why they were found.
    mail: Option<Group>,
    /// In the list of the calls nobody lists mail, so it is asked for here: for which words, how many there are, and the first ones.
    aside: Option<(String, usize, Vec<Hit>)>,
    /// What a mail says around the words, for this search.
    quotes: HashMap<u32, String>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::default();
    static PANEL: RefCell<Option<Panel>> = const { RefCell::new(None) };
    /// Goes up when it opens or closes, and with each key.
    static OPENED: Cell<u32> = const { Cell::new(0) };
    static TURN: Cell<u32> = const { Cell::new(0) };
    /// The field loses the keys for a moment and gets them back.
    static HELD: Cell<bool> = const { Cell::new(false) };
    static WATCHES: Cell<bool> = const { Cell::new(false) };
}

fn is_open() -> bool {
    PANEL.with_borrow(Option::is_some)
}

/// Does something that takes the keys from the field and gives them back, such as closing the calendar, and the panel stays.
pub fn hold(act: impl FnOnce()) {
    HELD.set(true);
    act();
    HELD.set(false);
}

pub fn is_held() -> bool {
    HELD.get()
}

/// The person is in the field.
pub fn begin() {
    if is_open() {
        return typed();
    }
    watch();
    OPENED.set(OPENED.get() + 1);
    STATE.with_borrow_mut(|state| state.seen.recent = settings::with(|settings| settings.looked_for.iter().map(|(words, kind)| (words.clone(), Kind::ALL.iter().find(|one| one.1 == kind).map(|one| one.0))).collect()));
    let opened = OPENED.get();
    make();
    typed();
    // The field grows first. What there is to find is put together after that.
    DispatchQueue::main().exec_async(move || gather(opened));
}

/// The words in the field are other ones.
pub fn typed() {
    if !is_open() {
        // It was closed with a click beside it, and the person types on.
        return begin();
    }
    let mut words = String::new();
    let mut is_among_calls = false;
    with_window(|w| (words, is_among_calls) = (w.header.typed(), w.place().folder == Folder::Calls));
    let is_new = STATE.with_borrow_mut(|state| {
        let is_new = state.seen.typed.trim() != words.trim();
        let sought = Sought::new(&words);
        (state.seen.marks, state.seen.typed, state.seen.is_among_calls) = (sought.marks(), words.clone(), is_among_calls);
        state.seen.sought = sought;
        if is_new {
            (state.seen.only, state.seen.at) = (None, None);
            state.quotes.clear();
        }
        is_new
    });
    if is_new {
        TURN.set(TURN.get() + 1);
    }
    let turn = TURN.get();
    if is_among_calls && is_new && !words.trim().is_empty() {
        look_aside(words.trim().to_string());
    }
    renew();
    top();
    crate::later(LATE, move || if is_open() && TURN.get() == turn && STATE.with_borrow_mut(|state| state.seen.is_early && state.mail.take().is_some()) { renew() });
}

/// The list behind has the mail with these words, or somebody has looked into more files.
pub fn listed() {
    if is_open() {
        renew();
    }
}

/// There are other calls than before.
pub fn stocked() {
    if is_open() {
        gather(OPENED.get());
    }
}

fn look_aside(words: String) {
    let turn = TURN.get();
    with_mails(|mails| mails.look(&words.clone(), None, move |found| DispatchQueue::main().exec_async(move || {
        if TURN.get() != turn {
            return;
        }
        let mut hits = vec![];
        with_mails(|mails| hits = mails.latest(&found, MOST).into_iter().map(|one| Hit { title: one.subject, under: format!("{}: {}", one.name, one.preview), date: one.date, open: Open::Mail(one.mail) }).collect());
        let count = if hits.len() < MOST { hits.len() } else { found.len() };
        STATE.with_borrow_mut(|state| state.aside = Some((words, count, hits)));
        listed();
    })));
}

/// The mail among the results, and the conversations that nobody can see the words in. `None` as long as the engine looks for it.
fn mail(sought: &Sought, only: Option<Kind>, quotes: &HashMap<u32, String>) -> Option<(Group, Vec<u32>)> {
    let most = if only == Some(Kind::Mail) { MOST } else { 3 };
    let mut found = None;
    let mut wanted = vec![];
    with_window(|w| with_mails(|mails| {
        let list = w.list.found();
        if !mails.is_last(&list) {
            return;
        }
        let count = list.alike.as_ref().map_or(list.rows.len(), |(from, _)| *from);
        let hits = list.rows[..count].iter().take(most).map(|row| {
            let (hit, asks) = anything::mail(row.mail, &mails.line(*row), sought, quotes.get(&row.mail).map(String::as_str));
            if asks {
                wanted.push(row.mail);
            }
            hit
        }).collect();
        found = Some(Group { kind: Kind::Mail, count, hits });
    }));
    found.map(|group| (group, wanted))
}

/// Finds everything again and shows it.
fn renew() {
    let (sought, typed, only, quotes, is_among_calls, things) = STATE.with_borrow(|state| (state.seen.sought.clone(), state.seen.typed.trim().to_string(), state.seen.only, state.quotes.clone(), state.seen.is_among_calls, state.things.clone()));
    if sought.is_empty() {
        STATE.with_borrow_mut(|state| {
            (state.seen.groups, state.seen.counts, state.mail, state.seen.is_early) = (vec![], vec![], None, false);
        });
        return show();
    }
    let new = if is_among_calls {
        STATE.with_borrow(|state| state.aside.as_ref().filter(|aside| aside.0 == typed).map(|(_, count, hits)| (Group { kind: Kind::Mail, count: *count, hits: hits.clone() }, vec![])))
    } else {
        mail(&sought, only, &quotes)
    };
    let is_early = new.is_none();
    let (group, wanted) = new.map_or((None, vec![]), |(group, wanted)| (Some(group), wanted));
    let none = Group { kind: Kind::Mail, count: 0, hits: vec![] };
    // Until the engine has answered, the mail for the letters before this one stays, so that nothing jumps.
    let group = group.or_else(|| STATE.with_borrow_mut(|state| state.mail.take())).unwrap_or(none);
    let cited = if is_among_calls { vec![] } else { files::all_cited() };
    let groups = things.find(&sought, group.clone(), &cited, only);
    STATE.with_borrow_mut(|state| {
        state.mail = Some(group);
        state.seen.counts = groups.iter().map(|group| (group.kind, group.count)).collect();
        (state.seen.groups, state.seen.is_early) = (groups, is_early);
        let lines = state.seen.lines();
        state.seen.at = state.seen.at.filter(|at| *at < lines);
    });
    show();
    if !wanted.is_empty() {
        let (turn, marks) = (TURN.get(), sought.marks());
        crate::later(RESTS, move || if is_open() && TURN.get() == turn {
            with_mails(|mails| mails.quote(marks, wanted, move |said| DispatchQueue::main().exec_async(move || if is_open() && TURN.get() == turn {
                STATE.with_borrow_mut(|state| state.quotes.extend(said));
                renew();
            })));
        });
    }
}

/// Puts together what there is beside the mail: first what the app has at hand, then what the engine knows about clients and files.
fn gather(opened: u32) {
    let is_there = move || is_open() && OPENED.get() == opened;
    if !is_there() {
        return;
    }
    calls::want_all();
    missed::want();
    let events = events();
    let mut people = vec![];
    with_mails(|mails| people = mails.people().list().to_vec());
    stock(opened, Stock { people: people.clone(), calls: calls::shown(), events: events.clone(), ..Stock::default() });
    with_mails(|mails| {
        mails.owed(move |needs, waits| DispatchQueue::main().exec_async(move || if is_there() {
            let states = states(needs, waits);
            with_mails(|mails| mails.clients(move |all| DispatchQueue::main().exec_async(move || if is_there() {
                let clients = in_order(&all, &states);
                with_mails(|mails| mails.papers(move |shelves| DispatchQueue::main().exec_async(move || if is_there() {
                    stock(opened, Stock { people, clients, shelves, calls: calls::shown(), events });
                })));
            })));
        }));
    });
}

/// What is in the calendar, with the names of those whom Google gives by their address only. The same few people are in months of it, so each is looked up once.
fn events() -> Vec<Event> {
    let (staff, mut names) = (planner::staff(), HashMap::<String, String>::new());
    let mut all = planner::book().events.clone();
    with_mails(|mails| for guest in all.iter_mut().flat_map(|event| &mut event.guests).filter(|guest| guest.name.is_empty()) {
        guest.name = names.entry(guest.address.clone()).or_insert_with(|| staff.name(&guest.address).map(String::from).or_else(|| mails.called(&guest.address)).unwrap_or_default()).clone();
    });
    all
}

/// Hours of words are taken apart away from the thread of the window.
fn stock(opened: u32, stock: Stock) {
    std::thread::spawn(move || {
        let things = Things::new(stock, when::now());
        DispatchQueue::main().exec_async(move || if is_open() && OPENED.get() == opened {
            STATE.with_borrow_mut(|state| state.things = Arc::new(things));
            renew();
        });
    });
}

/// How things stand with whoever waits for the person, or whom they wait for, by the place of the client.
fn states(needs: Vec<Row>, waits: Vec<Row>) -> HashMap<String, String> {
    let mut states = HashMap::new();
    with_mails(|mails| for (rows, turn) in [(needs, "Your turn"), (waits, "Their turn")] {
        for told in rows.into_iter().take(STATES).filter_map(|row| mails.told(row)) {
            if let Some(place) = firms::place(&told.address) {
                states.entry(place).or_insert_with(|| if told.words.trim().is_empty() { turn.to_string() } else { format!("{turn}. {}", told.words) });
            }
        }
    });
    states
}

/// The clients whom the person keeps at the top come first, and then the closest ones, as the engine has them.
fn in_order(all: &[Firm], states: &HashMap<String, String>) -> Vec<(Firm, String)> {
    let first = settings::with(|settings| settings.clients_first.clone());
    let mut all: Vec<Firm> = all.iter().map(client::named).collect();
    all.sort_by_key(|firm| !first.contains(&firm.place));
    all.into_iter().map(|firm| {
        let quiet = || missed::of(&firm.place).map(|silence| format!("Gone quiet. Nothing for {}", silence.long()));
        let state = states.get(&firm.place).cloned().or_else(quiet).unwrap_or_else(|| "All good. Nobody waits for an answer".into());
        (firm, state)
    }).collect()
}

/// The person wants to see only one kind, or all of them again.
fn pick(kind: Option<Kind>) {
    // The page with the button that was pressed is made anew, so this comes after the press.
    DispatchQueue::main().exec_async(move || {
        STATE.with_borrow_mut(|state| (state.seen.only, state.seen.at) = (kind, None));
        if is_open() {
            renew();
            top();
        }
    });
}

/// One of the last searches, once more.
fn again(words: &str, kind: Option<Kind>) {
    let words = words.to_string();
    DispatchQueue::main().exec_async(move || {
        with_window(|w| hold(|| {
            w.header.search(&words);
            w.header.resume();
        }));
        typed();
        if kind.is_some() {
            pick(kind);
        }
    });
}

/// Opens the result with this number.
fn press(n: usize) {
    let hit = STATE.with_borrow(|state| state.seen.hits().nth(n).map(|hit| hit.open.clone()));
    if let Some(open) = hit {
        DispatchQueue::main().exec_async(move || {
            remember();
            shut();
            with_window(|w| _ = w.window.makeFirstResponder(Some(&w.list)));
            go(open);
        });
    }
}

fn go(open: Open) {
    match open {
        Open::Mail(mail) => with_window(|w| w.show_found(mail)),
        Open::Person(address) => crate::seek(&format!("with:{address}")),
        Open::Client(place) => client::open(&place),
        Open::File(mail, n) => files::get(mail, n, files::Want::Look),
        Open::Call(id, said) => calls::open_at(id, said),
        Open::Event(start, title) => {
            week::open();
            week::point(start, title);
        }
    }
}

/// Keeps the words for the next time.
fn remember() {
    let (words, kind) = STATE.with_borrow(|state| (state.seen.typed.trim().to_string(), state.seen.only.map_or("", Kind::name).to_string()));
    if words.is_empty() {
        return;
    }
    settings::change(|settings| {
        settings.looked_for.retain(|one| !one.0.eq_ignore_ascii_case(&words));
        settings.looked_for.insert(0, (words, kind));
        settings.looked_for.truncate(KEPT);
    });
}

/// A key that says what to do and not what to write. Says whether it ends here.
pub fn key(command: Sel) -> bool {
    if !is_open() {
        return false;
    }
    let (lines, at, is_empty, only) = STATE.with_borrow(|state| (state.seen.lines(), state.seen.at, state.seen.sought.is_empty(), state.seen.only));
    let step = |at: Option<usize>| {
        STATE.with_borrow_mut(|state| state.seen.at = at);
        show();
    };
    if command == sel!(moveDown:) {
        if lines > 0 {
            step(Some(at.map_or(0, |at| (at + 1).min(lines - 1))));
        }
        return lines > 0;
    }
    if command == sel!(moveUp:) {
        if at.is_some() {
            step(at.and_then(|at| at.checked_sub(1)));
        }
        return at.is_some();
    }
    if command == sel!(insertTab:) || command == sel!(insertBacktab:) {
        if !is_empty {
            // Only through those where something was found.
            let kinds: Vec<Option<Kind>> = std::iter::once(None).chain(Kind::ALL.into_iter().map(|one| Some(one.0)).filter(|kind| *kind == only || STATE.with_borrow(|state| kind.is_some_and(|kind| state.seen.count(kind) > 0)))).collect();
            let now = kinds.iter().position(|kind| *kind == only).unwrap_or(0);
            let by = if command == sel!(insertTab:) { 1 } else { kinds.len() - 1 };
            pick(kinds[(now + by) % kinds.len()]);
        }
        return !is_empty;
    }
    if command == sel!(insertNewline:) {
        if let (Some(at), true) = (at, is_empty) {
            let (words, kind) = STATE.with_borrow(|state| state.seen.recent[at].clone());
            again(&words, kind);
        } else if let Some(at) = at {
            press(at);
        } else {
            remember();
        }
        return at.is_some();
    }
    false
}

/// Closes on a click anywhere else, and comes back with one into the field.
fn watch() {
    if WATCHES.replace(true) {
        return;
    }
    let look = RcBlock::new(move |event: NonNull<NSEvent>| {
        clicked();
        event.as_ptr()
    });
    // SAFETY: the block gives back the event that it got. It stays for as long as the program runs.
    std::mem::forget(unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::LeftMouseDown | NSEventMask::RightMouseDown, &look) });
}

fn clicked() {
    let at = NSEvent::mouseLocation();
    let mut field = None;
    with_window(|w| field = w.header.reach());
    // Without the keys in the field all of this is over already.
    let Some(field) = field else { return };
    let inside = PANEL.with_borrow(|open| open.as_ref().map(|open| {
        let (around, area) = (open.panel.frame(), open.holder_area());
        NSPointInRect(at, rect(around.origin.x + area.origin.x, around.origin.y + area.origin.y, area.size.width, area.size.height))
    }));
    match (inside, NSPointInRect(at, field)) {
        (Some(false), false) => shut(),
        (None, true) => DispatchQueue::main().exec_async(|| {
            let mut is_on = false;
            with_window(|w| is_on = w.header.reach().is_some());
            if is_on { begin() }
        }),
        _ => {}
    }
}

/// The person is done, or somewhere else.
pub fn shut() {
    let Some(open) = PANEL.take() else { return };
    OPENED.set(OPENED.get() + 1);
    TURN.set(TURN.get() + 1);
    let panel = open.panel.clone();
    // What fades is not pressed any more.
    panel.setIgnoresMouseEvents(true);
    glide(0.14, move || panel.animator().setAlphaValue(0.0), move || {
        if let Some(window) = open.panel.parentWindow() {
            window.removeChildWindow(&open.panel);
        }
        open.panel.orderOut(None);
    });
    // Everything with its words is much for something that nobody looks at.
    DispatchQueue::main().exec_async(|| if !is_open() { drop(STATE.take()) });
}

fn make() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let panel = NSPanel::initWithContentRect_styleMask_backing_defer(NSPanel::alloc(mtm), rect(0.0, 0.0, LEAST, 100.0), NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel, NSBackingStoreType::Buffered, false);
    // SAFETY: this program keeps it for as long as it needs it, so AppKit may not release it.
    unsafe { panel.setReleasedWhenClosed(false) };
    panel.setOpaque(false);
    panel.setBackgroundColor(Some(&NSColor::clearColor()));
    panel.setHidesOnDeactivate(false);
    // Glass has a shadow of its own.
    panel.setHasShadow(!glass::is_there());
    // SAFETY: constants that AppKit has had since macOS 10.14.
    panel.setAppearance(NSAppearance::appearanceNamed(unsafe { if themed(|t| t.dark) { NSAppearanceNameDarkAqua } else { NSAppearanceNameAqua } }).as_deref());
    let ground = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, LEAST, 100.0));
    let holder = NSView::initWithFrame(NSView::alloc(mtm), rect(0.0, 0.0, LEAST, 100.0));
    let page = || {
        let page = Page::new(mtm, LEAST);
        page.bare();
        page.eager();
        // The panel never has the keys, and the pointer shows all the same what can be pressed.
        Touch::watch(&page, true);
        page
    };
    let (base, results) = (page(), page());
    let scroll = NSScrollView::initWithFrame(NSScrollView::alloc(mtm), rect(0.0, 0.0, LEAST, 10.0));
    scroll.setDrawsBackground(false);
    scroll.setHasVerticalScroller(true);
    scroll.setScrollerStyle(NSScrollerStyle::Overlay);
    scroll.setAutohidesScrollers(true);
    scroll.setDocumentView(Some(&results));
    holder.addSubview(&base);
    holder.addSubview(&scroll);
    let glass = glass::is_there().then(|| {
        let glass = NSGlassEffectView::initWithFrame(NSGlassEffectView::alloc(mtm), holder.frame());
        glass.setCornerRadius(page::ROUND);
        glass.setContentView(Some(&holder));
        ground.addSubview(&glass);
        glass
    });
    if glass.is_none() {
        ground.addSubview(&holder);
    }
    panel.setContentView(Some(&ground));
    // macOS lets clicks through where it finds only glass, so it has to be told that they are for this.
    panel.setIgnoresMouseEvents(false);
    panel.setAlphaValue(0.0);
    let shown = panel.clone();
    PANEL.set(Some(Panel { panel, holder, glass, base, scroll, results }));
    // SAFETY: the panel is in no other window.
    with_window(|w| unsafe { w.window.addChildWindow_ordered(&shown, NSWindowOrderingMode::Above) });
    glide(0.18, move || shown.animator().setAlphaValue(1.0), || {});
}

impl Panel {
    /// Where the panel is seen in its window.
    fn holder_area(&self) -> NSRect {
        self.glass.as_ref().map_or_else(|| self.holder.frame(), |glass| glass.frame())
    }
}

/// The field stands somewhere else now, or the window has another size.
pub fn place() {
    if is_open() {
        show();
    }
}

/// Scrolls to the first result.
fn top() {
    PANEL.with_borrow(|open| open.as_ref().map(|open| open.results.clone())).inspect(|results| _ = results.scrollPoint(NSPoint::new(0.0, 0.0)));
}

fn show() {
    let (mut field, mut around) = (None, None);
    with_window(|w| (field, around) = (w.header.reach(), Some(w.window.frame())));
    let (Some(field), Some(around)) = (field, around) else { return };
    let wide = field.size.width.max(LEAST).min(around.size.width - 16.0).round();
    // As far to the right as the field, and under it.
    let x = (field.origin.x + field.size.width - wide).max(around.origin.x + 8.0).round();
    let top = field.origin.y - GAP;
    PANEL.with_borrow(|open| STATE.with_borrow(|state| {
        let Some(open) = open else { return };
        let was = open.scroll.contentView().bounds().origin.y;
        open.results.clear();
        // A page is at least as high as what is seen of it, so that is nothing until its own height is known.
        open.scroll.setFrameSize(NSSize::new(wide, 1.0));
        open.results.setFrameSize(NSSize::new(wide, 1.0));
        let chosen = page::fill(&open.results, &state.seen);
        let most = (top - around.origin.y - FOOT - page::TOP - page::FOOT).max(120.0);
        let long = open.results.frame().size.height.min(most).round();
        let high = page::TOP + long + page::FOOT;
        open.scroll.setFrame(rect(0.0, page::FOOT, wide, long));
        open.base.clear();
        open.base.setFrame(rect(0.0, 0.0, wide, high));
        page::frame(&open.base, &state.seen, high);
        let side = if open.glass.is_some() { ROOM } else { 0.0 };
        // Over it is the field, and what it covers there could not be pressed.
        let whole = rect(x - side, top - high - side, wide + 2.0 * side, high + side);
        if open.panel.frame() != whole {
            open.panel.setFrame_display(whole, false);
        }
        let area = rect(side, side, wide, high);
        if let Some(glass) = &open.glass {
            glass.setFrame(area);
            open.holder.setFrame(rect(0.0, 0.0, wide, high));
        } else {
            open.holder.setFrame(area);
            open.panel.invalidateShadow();
        }
        open.results.scrollPoint(NSPoint::new(0.0, was));
        if let Some(chosen) = chosen {
            // With the name of its kind, or what is still to come after it.
            open.results.scrollRectToVisible(rect(chosen.origin.x, chosen.origin.y - 34.0, chosen.size.width, chosen.size.height + 42.0));
        }
    }));
}
