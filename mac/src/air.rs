//! The light behind the whole window in the look of the sky: the colours that the sky of the brief has at this hour, so pale that everything can be read on them. The sidebar,
//! the buttons and the sheets with the mail, the calendar and the panels float on it.
use std::cell::Cell;

use agenda::sky::{Sky, mix};
use engine::when;
use objc2::rc::Retained;
use objc2_app_kit::NSColor;

use crate::draw::{picture, rect, rgba, themed};
use crate::sky::chance;
use crate::{brief, settings, with_window};

/// The light goes from the ground of a window up to so many points, and has one colour from there on. So the same picture serves a window of any height.
const REACH: f64 = 1_000.0;
const HIGH: f64 = 4_000.0;
/// How much of the sky is taken away, by day, at night in a light window, and in a dark one.
const PALE: (f64, f64, f64) = (0.52, 0.72, 0.7);
const DARK: u32 = 0x16_17_1b;
/// How wide the picture with the stars is before it begins again.
const STARRY: f64 = 560.0;

thread_local! {
    static NOW: Cell<Option<[u32; 3]>> = const { Cell::new(None) };
    /// The sky of the brief as it lies behind the panel, while the brief is there.
    static BESIDE: Cell<Option<([u32; 6], u32, u32)>> = const { Cell::new(None) };
}

/// The colours at the top, in the middle and at the foot of the window.
fn colours(sky: &Sky) -> [u32; 3] {
    let (to, much) = if sky.is_dark { (DARK, PALE.2) } else { (0xff_ff_ff, if sky.is_pale { PALE.1 } else { PALE.0 }) };
    [sky.top, sky.mid, sky.low].map(|color| mix(color, to, much))
}

/// What the window with the mail stands on. Nothing in the other looks, where it has one colour.
pub fn ground() -> Option<Retained<NSColor>> {
    BESIDE.set(None);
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

/// The sky of the brief goes on behind what stands beside it: the same colours at the same height of a window that is so high, and the hills from `foot` on.
pub fn beside(sky: &Sky, high: f64, foot: f64) {
    let all = [sky.top, sky.mid, sky.low, sky.far, sky.near, sky.close];
    // Stars stand there too, a few, where the panel leaves the sky free.
    let stars = (sky.stars * 0.8 * 20.0).round() / 20.0;
    let wide = if stars > 0.0 { STARRY } else { 8.0 };
    let now = (all, high.round() as u32, (foot.round() as u32) << 8 | (stars * 20.0) as u32);
    if BESIDE.replace(Some(now)) == Some(now) {
        return;
    }
    let image = picture(wide, high.max(1.0), move |pen| {
        let stops = [(0.0, all[0]), (high * 0.27, all[1]), (high * 0.46, all[2]), (foot.max(high * 0.46 + 1.0), all[2]), (foot + 46.0, all[3]), (foot + 120.0, all[4]), (high.max(foot + 121.0), all[5])];
        for two in stops.windows(2) {
            let ((from, a), (till, b)) = (two[0], two[1]);
            pen.gradient(rect(0.0, from, wide, (till - from).max(0.0) + 1.0), a, (b, 1.0), false, false, 1.0);
        }
        for n in (0..14).filter(|_| stars > 0.0) {
            let (x, y, size) = (8.0 + chance(n, 11.0) * (STARRY - 16.0), 4.0 + chance(n, 12.0) * 44.0, 0.5 + chance(n, 14.0) * chance(n, 14.0) * 1.1);
            pen.disc(rect(x - size, y - size, 2.0 * size, 2.0 * size), &rgba(0xff_ff_ff, stars));
        }
    });
    with_window(|w| w.window.setBackgroundColor(Some(&NSColor::colorWithPatternImage(&image))));
}

/// The brief is gone, and the window stands on its pale light again.
pub fn back() {
    if BESIDE.take().is_some() {
        NOW.set(None);
        with_window(|w| w.window.setBackgroundColor(Some(&ground().unwrap_or_else(|| themed(|t| t.table())))));
    }
}

/// The hour or the weather is another one.
pub fn renew() {
    if BESIDE.get().is_none() && settings::is_sky() && NOW.get() != Some(colours(&brief::sky_at(when::now()))) {
        with_window(|w| w.window.setBackgroundColor(Some(&ground().unwrap_or_else(|| themed(|t| t.table())))));
    }
}
