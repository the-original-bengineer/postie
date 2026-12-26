//! What stands at the right of the mail while the person wants it: Claude, or their day. There is room for one of them, and it slides in and out.
use std::cell::Cell;

use crate::{claude, panes, settings, today, with_window};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    Claude,
    Day,
}

thread_local! {
    static OPEN: Cell<Option<Side>> = const { Cell::new(None) };
}

pub fn open() -> Option<Side> {
    OPEN.get()
}

/// Whether it takes room beside the mail now. The day does not while the whole calendar is there.
pub fn is_there() -> bool {
    match OPEN.get() {
        Some(Side::Day) => !crate::week::is_shown(),
        side => side.is_some(),
    }
}

pub fn toggle(side: Side) {
    set(if OPEN.get() == Some(side) { None } else { Some(side) });
}

pub fn set(side: Option<Side>) {
    if side == Some(Side::Day) && crate::week::is_shown() {
        return;
    }
    settings::change(|settings| settings.my_day = side == Some(Side::Day));
    with_window(|w| {
        let keeper = side.map(|side| match side { Side::Claude => claude::keeper(w), Side::Day => today::keeper(w) });
        OPEN.set(side);
        if side.is_none() {
            // The keys may not stay in something that is gone.
            w.window.makeFirstResponder(Some(&w.list));
        }
        panes::hold(&w.window);
        w.panes.beside(keeper);
        w.header.place();
    });
    match side {
        Some(Side::Claude) => claude::opened(),
        Some(Side::Day) => today::opened(),
        None => {}
    }
}

/// The window is new, so the day comes back if it was there the last time.
pub fn come_back() {
    if settings::with(|settings| settings.my_day) && OPEN.get().is_none() {
        OPEN.set(Some(Side::Day));
        with_window(|w| {
            panes::hold(&w.window);
            w.panes.set_aside(Some(today::keeper(w)));
            w.header.place();
        });
        today::opened();
    }
}

/// The whole calendar comes, and the day beside the mail makes room, or the mail comes back and the day with it.
pub fn make_room(w: &crate::Window, calendar: bool) {
    if OPEN.get() == Some(Side::Day) {
        w.panes.set_aside((!calendar).then(|| today::keeper(w)));
        panes::hold(&w.window);
        if !calendar {
            today::renew();
        }
    }
}
