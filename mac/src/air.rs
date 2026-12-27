//! The light behind the whole window in the look of the sky: the colours that the sky of the brief has at this hour, so pale that everything can be read on them. The sidebar,
//! the buttons and the sheets with the mail, the calendar and the panels float on it.
use std::cell::Cell;

use agenda::sky::{Sky, mix};
use engine::when;
use objc2::rc::Retained;
use objc2_app_kit::NSColor;

use crate::draw::{picture, rect, themed};
use crate::{brief, settings, with_window};

/// The light goes from the ground of a window up to so many points, and has one colour from there on. So the same picture serves a window of any height.
const REACH: f64 = 1_000.0;
const HIGH: f64 = 4_000.0;
/// How much of the sky is taken away, by day, at night in a light window, and in a dark one.
const PALE: (f64, f64, f64) = (0.52, 0.72, 0.7);
const DARK: u32 = 0x16_17_1b;

thread_local! {
    static NOW: Cell<Option<[u32; 3]>> = const { Cell::new(None) };
}

/// The colours at the top, in the middle and at the foot of the window.
fn colours(sky: &Sky) -> [u32; 3] {
    let (to, much) = if sky.is_dark { (DARK, PALE.2) } else { (0xff_ff_ff, if sky.is_pale { PALE.1 } else { PALE.0 }) };
    [sky.top, sky.mid, sky.low].map(|color| mix(color, to, much))
}

/// What the window with the mail stands on. Nothing in the other looks, where it has one colour.
pub fn ground() -> Option<Retained<NSColor>> {
    let sheets = settings::is_sky().then(|| colours(&brief::sky_at(when::now())));
    NOW.set(sheets);
    let [top, mid, low] = sheets?;
    // macOS lays a pattern from the lower left corner of the window on, and repeats it to the right.
    let image = picture(8.0, HIGH, move |pen| {
        let (from, half) = (HIGH - REACH, REACH * 0.55);
        pen.gradient(rect(0.0, 0.0, 8.0, from + 1.0), top, (top, 1.0), false, false, 1.0);
        pen.gradient(rect(0.0, from, 8.0, half + 1.0), top, (mid, 1.0), false, false, 1.0);
        pen.gradient(rect(0.0, from + half, 8.0, REACH - half), mid, (low, 1.0), false, false, 1.0);
    });
    Some(NSColor::colorWithPatternImage(&image))
}

/// The hour or the weather is another one.
pub fn renew() {
    if settings::is_sky() && NOW.get() != Some(colours(&brief::sky_at(when::now()))) {
        with_window(|w| w.window.setBackgroundColor(Some(&ground().unwrap_or_else(|| themed(|t| t.table())))));
    }
}
