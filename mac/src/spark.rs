//! What says that a helper is at work: a small star in colours that wander through it. It moves in another way for each thing that goes on, so that whoever knows it sees from afar whether
//! the helper reads, thinks or writes. And the soft light in the panel: a glow over its top, and a ring of the same colours around the box for the question.
use std::cell::OnceCell;
use std::f64::consts::{FRAC_PI_4, TAU};

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSAutoresizingMaskOptions as Fit, NSView};
use objc2_core_foundation::{CGPoint, CGRect};
use objc2_core_graphics::{CGColorSpace, CGContext, CGGradient, CGGradientDrawingOptions, CGPath};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use objc2_quartz_core::{CAGradientLayer, CALayer, CAShapeLayer, kCAGradientLayerConic};

use crate::draw::{Pen, Theme, rect, rgb, themed};
use crate::sky::{SOFT, changed, colour, forever, radial};
use crate::touch::is_still;

/// From one point of the star to the opposite one, each with its place on the way.
const COLORS: [(f64, u32); 4] = [(0.08, 0xff9d5c), (0.42, 0xb98cff), (0.72, 0x5e9fff), (1.0, 0x5ed8be)];
/// So long the colours take to go around once, in seconds.
const ROUND: f64 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Play {
    /// One star that turns and glints.
    Reads,
    /// One star that breathes, with small ones that come and go around it.
    Thinks,
    /// Three small stars, one after the other.
    Writes,
}

/// A star with its middle, in a square of 100 by 100, or beside it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Star {
    x: f64,
    y: f64,
    size: f64,
    /// In parts of a whole turn.
    turn: f64,
    seen: f64,
}

impl Play {
    pub fn of(tool: &str) -> Self {
        match tool {
            "write_draft" | "change_draft" | "propose_invite" | "save_writing_style" | "note_promises" | "save_meeting_brief" => Self::Writes,
            "free_times" | "sort_needs" | "organise" | "undo" => Self::Thinks,
            _ => Self::Reads,
        }
    }

    /// How wide it is when it is so high.
    pub fn wide(self, high: f64) -> f64 {
        if self == Self::Writes { high * 1.9 } else { high }
    }

    /// How it looks after so many seconds.
    fn stars(self, t: f64) -> Vec<Star> {
        let one = |x: f64, y: f64, size: f64| Star { x, y, size, turn: 0.0, seen: 1.0 };
        match self {
            Self::Reads => {
                let at = (t / 1.8).fract();
                vec![Star { size: way(at, &[(0.0, 1.0), (0.35, 0.62), (0.6, 1.1), (0.75, 1.0), (1.0, 1.0)]), turn: way(at, &[(0.0, 0.0), (0.35, 0.25), (1.0, 0.25)]), ..one(50.0, 50.0, 1.0) }]
            }
            Self::Thinks => {
                let at = |late: f64| ((t - late) / 1.6).rem_euclid(1.0);
                let mut all = vec![one(50.0, 50.0, 0.82 * way(at(0.0), &[(0.0, 1.0), (0.5, 0.86), (1.0, 1.0)]))];
                all.extend([(89.0, 11.0, 0.34, 0.0), (8.0, 80.0, 0.28, 0.5), (82.0, 84.0, 0.24, 0.95)].map(|(x, y, size, late)| Star {
                    size: size * way(at(late), &[(0.0, 0.1), (0.45, 1.0), (0.7, 0.4), (1.0, 0.1)]), turn: way(at(late), &[(0.0, -0.11), (0.45, 0.0), (0.7, 0.08), (1.0, 0.08)]),
                    seen: way(at(late), &[(0.0, 0.0), (0.45, 1.0), (0.7, 0.0), (1.0, 0.0)]), ..one(x, y, size)
                }));
                all
            }
            Self::Writes => [28.0, 94.0, 160.0].into_iter().enumerate().map(|(n, x)| {
                let at = ((t - 0.2 * n as f64) / 1.2).rem_euclid(1.0);
                Star { size: 0.56 * way(at, &[(0.0, 0.55), (0.3, 1.05), (0.7, 0.55), (1.0, 0.55)]), seen: way(at, &[(0.0, 0.4), (0.3, 1.0), (0.7, 0.4), (1.0, 0.4)]), ..one(x, 50.0, 1.0) }
            }).collect(),
        }
    }

    /// How it looks when nothing may move.
    fn rests(self) -> Vec<Star> {
        self.stars(0.0).into_iter().map(|star| match self {
            Self::Writes => Star { size: 0.5, seen: 1.0, ..star },
            _ => star,
        }).collect()
    }
}

/// Where something is between these values, each with its moment. It leaves each of them slowly and comes to the next one slowly.
fn way(at: f64, stops: &[(f64, f64)]) -> f64 {
    let Some(n) = stops.iter().rposition(|stop| stop.0 <= at) else { return stops[0].1 };
    let Some((end, to)) = stops.get(n + 1).copied() else { return stops[n].1 };
    let (start, from) = stops[n];
    let t = (at - start) / (end - start);
    from + (to - from) * t * t * (3.0 - 2.0 * t)
}

/// One star of so many points across, around this middle. The colours lie across it at this angle.
fn star(pen: &Pen, (x, y): (f64, f64), size: f64, turn: f64, seen: f64, angle: f64) {
    if size < 0.5 || seen < 0.01 {
        return;
    }
    let parts: Vec<f64> = COLORS.iter().flat_map(|(_, color)| [16, 8, 0].map(|shift| f64::from(color >> shift & 255) / 255.0).into_iter().chain([1.0])).collect();
    let places = COLORS.map(|one| one.0);
    let Some(space) = CGColorSpace::new_device_rgb() else { return };
    // SAFETY: four colours with four parts each, and a place for each of them.
    let Some(gradient) = (unsafe { CGGradient::with_color_components(Some(&space), parts.as_ptr(), places.as_ptr(), COLORS.len()) }) else { return };
    let to = Some(&*pen.0);
    CGContext::save_g_state(to);
    CGContext::translate_ctm(to, x, y);
    CGContext::rotate_ctm(to, turn * TAU);
    CGContext::scale_ctm(to, size / 100.0, size / 100.0);
    CGContext::set_alpha(to, seen.min(1.0));
    CGContext::begin_path(to);
    CGContext::move_to_point(to, 0.0, -48.0);
    for quarter in 0..4 {
        // The same side four times, each a quarter further round.
        let round = |x: f64, y: f64| match quarter { 0 => (x, y), 1 => (-y, x), 2 => (-x, -y), _ => (y, -x) };
        let (a, b, c) = (round(6.0, -20.0), round(20.0, -6.0), round(48.0, 0.0));
        CGContext::add_curve_to_point(to, a.0, a.1, b.0, b.1, c.0, c.1);
    }
    CGContext::close_path(to);
    CGContext::clip(to);
    let (cos, sin) = ((angle + FRAC_PI_4).cos() * 62.0, (angle + FRAC_PI_4).sin() * 62.0);
    CGContext::draw_linear_gradient(to, Some(&gradient), CGPoint::new(-cos, -sin), CGPoint::new(cos, sin), CGGradientDrawingOptions::DrawsBeforeStartLocation | CGGradientDrawingOptions::DrawsAfterEndLocation);
    CGContext::restore_g_state(to);
}

/// The mark as it is after so many seconds, so high, with its left upper corner here.
pub fn draw(pen: &Pen, (x, y): (f64, f64), high: f64, play: Play, seconds: f64) {
    let (all, angle) = if is_still() { (play.rests(), 0.0) } else { (play.stars(seconds), seconds / ROUND * TAU) };
    let scale = high / 100.0;
    for one in all {
        star(pen, (x + one.x * scale, y + one.y * scale), one.size * high, one.turn, one.seen, angle);
    }
}

/// A breath of the same colours over a ground with round corners, from its left end to its right one.
pub fn wash(pen: &Pen, area: CGRect, round: f64, much: f64) {
    let parts: Vec<f64> = COLORS.iter().flat_map(|(_, color)| [16, 8, 0].map(|shift| f64::from(color >> shift & 255) / 255.0).into_iter().chain([much])).collect();
    let places = [0.0, 0.34, 0.68, 1.0];
    let Some(space) = CGColorSpace::new_device_rgb() else { return };
    // SAFETY: four colours with four parts each, and a place for each of them.
    let Some(gradient) = (unsafe { CGGradient::with_color_components(Some(&space), parts.as_ptr(), places.as_ptr(), COLORS.len()) }) else { return };
    let (to, round) = (Some(&*pen.0), round.min(area.size.width / 2.0).min(area.size.height / 2.0));
    CGContext::save_g_state(to);
    // SAFETY: a null transform means none.
    CGContext::add_path(to, Some(&*unsafe { CGPath::with_rounded_rect(area, round, round, std::ptr::null()) }));
    CGContext::clip(to);
    CGContext::draw_linear_gradient(to, Some(&gradient), area.origin, CGPoint::new(area.origin.x + area.size.width, area.origin.y), CGGradientDrawingOptions(0));
    CGContext::restore_g_state(to);
}

/// The same colours as a soft light around the middle of an area, for a page on which nothing stands but the mark.
pub fn glow(pen: &Pen, area: CGRect) {
    let parts: Vec<f64> = [(0xb98cff_u32, 0.13), (0x5e9fff, 0.07), (0x5e9fff, 0.0)].iter().flat_map(|(color, much)| [16, 8, 0].map(|shift| f64::from(color >> shift & 255) / 255.0).into_iter().chain([*much])).collect();
    let places = [0.0, 0.55, 1.0];
    let Some(space) = CGColorSpace::new_device_rgb() else { return };
    // SAFETY: three colours with four parts each, and a place for each of them.
    let Some(gradient) = (unsafe { CGGradient::with_color_components(Some(&space), parts.as_ptr(), places.as_ptr(), places.len()) }) else { return };
    let to = Some(&*pen.0);
    CGContext::save_g_state(to);
    CGContext::translate_ctm(to, area.origin.x + area.size.width / 2.0, area.origin.y + area.size.height * 0.45);
    CGContext::scale_ctm(to, area.size.width * 0.6, area.size.height * 0.5);
    CGContext::draw_radial_gradient(to, Some(&gradient), CGPoint::new(0.0, 0.0), 0.0, CGPoint::new(0.0, 0.0), 1.0, CGGradientDrawingOptions(0));
    CGContext::restore_g_state(to);
}

/// So high is the mark beside words.
const MARK: f64 = 20.0;
/// A light goes over the words, so wide and in so many seconds, in steps of this width.
const BEAM: f64 = 90.0;
const PASSES: f64 = 1.6;
const SLICE: f64 = 6.0;

/// The mark, and beside it what the helper does right now, with a light that goes over the words. Without words it stands alone.
pub fn doing(pen: &Pen, t: &Theme, area: CGRect, play: Play, words: &str, seconds: f64) {
    let (x, y, high) = (area.origin.x, area.origin.y, area.size.height);
    draw(pen, (x, y + (high - MARK) / 2.0), MARK, play, seconds);
    if words.is_empty() {
        return;
    }
    let left = x + play.wide(MARK) + 10.0;
    let most = area.origin.x + area.size.width - left;
    let wide = pen.text(&t.side, &t.grey, words, left, y, high, most);
    if is_still() {
        return;
    }
    let to = Some(&*pen.0);
    let from = left - BEAM + (seconds / PASSES).fract() * (wide + BEAM);
    let mut at = from;
    while at < from + BEAM {
        if at + SLICE > left && at < left + wide {
            CGContext::save_g_state(to);
            CGContext::clip_to_rect(to, rect(at, y, SLICE, high));
            CGContext::set_alpha(to, ((at - from + SLICE / 2.0) / BEAM * TAU / 2.0).sin().max(0.0));
            pen.text(&t.side, &t.text, words, left, y, high, most);
            CGContext::restore_g_state(to);
        }
        at += SLICE;
    }
}

/// The three clouds of light over the top: a colour for a light window and one for a dark one, where it lies from the left and over the upper edge, how large it is, and how far it drifts in how long.
struct Cloud {
    light: u32,
    dark: u32,
    at: (f64, f64),
    drift: (f64, f64),
    seconds: f64,
}

const CLOUDS: [Cloud; 3] = [
    Cloud { light: 0xffc48a, dark: 0xb8606a, at: (0.12, 20.0), drift: (46.0, 26.0), seconds: 13.0 }, Cloud { light: 0xc9b8ff, dark: 0x5a4bb0, at: (0.62, 34.0), drift: (-50.0, 30.0), seconds: 17.0 },
    Cloud { light: 0xa9d0ff, dark: 0x2f5ea8, at: (0.96, 4.0), drift: (-40.0, 24.0), seconds: 19.0 },
];
const CLOUD: f64 = 380.0;

pub enum Lit {
    /// Over the top of the panel.
    Top([Retained<CAGradientLayer>; 3]),
    /// Around a box with corners as round as this.
    Ring { whole: Retained<CALayer>, colors: Retained<CAGradientLayer>, mask: Retained<CAShapeLayer>, round: f64 },
}

define_class!(
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "PostieLight"]
    #[ivars = OnceCell<Lit>]
    pub struct Light;

    impl Light {
        /// Nothing here can be pressed.
        #[unsafe(method_id(hitTest:))]
        fn hit(&self, _at: NSPoint) -> Option<Retained<NSView>> {
            None
        }

        #[unsafe(method(isAccessibilityElement))]
        fn is_element(&self) -> bool {
            false
        }

        #[unsafe(method(setFrameSize:))]
        fn set_size(&self, size: NSSize) {
            // SAFETY: the method of the class above takes the same size.
            let () = unsafe { msg_send![super(self), setFrameSize: size] };
            self.lay();
        }

        /// macOS stops what moves in a window that is put away, and nobody starts it again.
        #[unsafe(method(viewDidMoveToWindow))]
        fn moved(&self) {
            self.moves(true);
        }
    }
);

impl Light {
    fn new(mtm: MainThreadMarker, area: NSRect) -> Retained<Self> {
        // SAFETY: the usual way to make a view.
        let this: Retained<Self> = unsafe { msg_send![super(Self::alloc(mtm).set_ivars(OnceCell::new())), initWithFrame: area] };
        this.setWantsLayer(true);
        this
    }

    /// The glow over the top of a view that is so wide.
    pub fn top(mtm: MainThreadMarker, area: NSRect) -> Retained<Self> {
        let this = Self::new(mtm, area);
        this.setAutoresizingMask(Fit::ViewWidthSizable | Fit::ViewMaxYMargin);
        let clouds = [radial(), radial(), radial()];
        if let Some(own) = this.layer() {
            own.setMasksToBounds(true);
            clouds.iter().for_each(|cloud| own.addSublayer(cloud));
        }
        this.ivars().set(Lit::Top(clouds)).ok();
        this.dress();
        this
    }

    /// The ring of colours around a box, a little larger than it.
    pub fn ring(mtm: MainThreadMarker, round: f64) -> Retained<Self> {
        let this = Self::new(mtm, rect(0.0, 0.0, 10.0, 10.0));
        let (whole, colors, mask) = (CALayer::layer(), CAGradientLayer::layer(), CAShapeLayer::layer());
        // SAFETY: a name that Core Animation exports since macOS 10.14.
        colors.setType(unsafe { kCAGradientLayerConic });
        colors.setStartPoint(CGPoint::new(0.5, 0.5));
        colors.setEndPoint(CGPoint::new(0.5, 1.0));
        let first = COLORS[0].1;
        colour(&colors, &[(0.0, first, 1.0), (0.28, COLORS[1].1, 1.0), (0.54, COLORS[2].1, 1.0), (0.78, COLORS[3].1, 1.0), (1.0, first, 1.0)]);
        mask.setFillColor(None);
        mask.setStrokeColor(Some(&rgb(0x000000)));
        mask.setLineWidth(2.0);
        whole.addSublayer(&colors);
        // SAFETY: the mask belongs to no other layer.
        unsafe { whole.setMask(Some(&mask)) };
        if let Some(own) = this.layer() {
            own.addSublayer(&whole);
        }
        this.ivars().set(Lit::Ring { whole, colors, mask, round }).ok();
        this.setAlphaValue(0.0);
        this
    }

    /// The colours for a light window or a dark one.
    pub fn dress(&self) {
        if let Some(Lit::Top(clouds)) = self.ivars().get() {
            let dark = themed(|t| t.dark);
            changed(0.0, || clouds.iter().zip(&CLOUDS).for_each(|(layer, cloud)| {
                let (color, much) = if dark { (cloud.dark, 0.5) } else { (cloud.light, 0.5) };
                colour(layer, &[(0.0, color, much), (0.45, color, much * 0.42), (1.0, color, 0.0)]);
            }));
        }
    }

    /// Lets the ring come, or go.
    pub fn is_on(&self, on: bool) {
        let to = if on { 1.0 } else { 0.0 };
        if is_still() || self.window().is_none() {
            return self.setAlphaValue(to);
        }
        // SAFETY: the animator of a view answers to the methods of that view.
        unsafe {
            let soon: Retained<AnyObject> = msg_send![self, animator];
            let () = msg_send![&*soon, setAlphaValue: to];
        }
    }

    fn lay(&self) {
        let NSSize { width, height } = self.bounds().size;
        match self.ivars().get() {
            Some(Lit::Top(clouds)) => changed(0.0, || clouds.iter().zip(&CLOUDS).for_each(|(layer, cloud)| {
                layer.setFrame(rect(width * cloud.at.0 - CLOUD / 2.0, height + cloud.at.1 - CLOUD / 2.0, CLOUD, CLOUD));
            })),
            Some(Lit::Ring { whole, colors, mask, round }) => changed(0.0, || {
                let (all, large) = (rect(0.0, 0.0, width, height), width.hypot(height).ceil());
                whole.setFrame(all);
                colors.setBounds(rect(0.0, 0.0, large, large));
                colors.setPosition(CGPoint::new(width / 2.0, height / 2.0));
                mask.setFrame(all);
                let round = round.min(height / 2.0 - 1.0).max(0.0);
                if width > 4.0 && height > 4.0 {
                    // SAFETY: a null transform means none.
                    let path = unsafe { CGPath::with_rounded_rect(rect(1.0, 1.0, width - 2.0, height - 2.0), round, round, std::ptr::null()) };
                    mask.setPath(Some(&path));
                }
            }),
            None => {}
        }
        self.moves(false);
    }

    /// Lets everything move that moves by itself. What does so already goes on, or it would jump with every step in which the view gets wider.
    fn moves(&self, anew: bool) {
        // SAFETY: it is only asked whether there is one, and nobody changes it.
        let goes = |layer: &CALayer, path: &str| !anew && unsafe { layer.animationForKey(&NSString::from_str(path)) }.is_some();
        if self.window().is_none() {
            return;
        }
        match self.ivars().get() {
            Some(Lit::Top(clouds)) => for (layer, cloud) in clouds.iter().zip(&CLOUDS).filter(|(layer, _)| !goes(layer, "transform.translation.x")) {
                forever(layer, "transform.translation.x", (0.0, cloud.drift.0), cloud.seconds, true, SOFT);
                forever(layer, "transform.translation.y", (0.0, -cloud.drift.1), cloud.seconds * 0.8, true, SOFT);
            },
            Some(Lit::Ring { colors, .. }) if goes(colors, "transform.rotation.z") => {}
            Some(Lit::Ring { colors, .. }) => forever(colors, "transform.rotation.z", (TAU, 0.0), 2.4, false, [0.0, 0.0, 1.0, 1.0]),
            None => {}
        }
    }
}

/// Lets what scrolls in this view fade over so many points at its top and at its foot. The view has its y axis pointing up and nothing else on its layer.
pub fn soften(view: &NSView, top: f64, foot: f64) {
    let (Some(layer), NSSize { width, height }) = (view.layer(), view.bounds().size) else { return };
    changed(0.0, || {
        let mask = layer.mask().and_then(|mask| mask.downcast::<CAGradientLayer>().ok()).unwrap_or_else(|| {
            let mask = CAGradientLayer::layer();
            mask.setStartPoint(CGPoint::new(0.5, 1.0));
            mask.setEndPoint(CGPoint::new(0.5, 0.0));
            // SAFETY: the mask is new and belongs to no other layer.
            unsafe { layer.setMask(Some(&mask)) };
            mask
        });
        mask.setFrame(rect(0.0, 0.0, width, height));
        let high = height.max(1.0);
        let (from, till) = ((top / high).min(0.5), (1.0 - foot / high).max(0.5));
        colour(&mask, &[(0.0, 0x000000, 0.0), (from, 0x000000, 1.0), (till, 0x000000, 1.0), (1.0, 0x000000, if foot > 0.0 { 0.0 } else { 1.0 })]);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn goes_from_one_value_to_the_next() {
        let stops = [(0.0, 1.0), (0.5, 3.0), (1.0, 1.0)];
        assert_eq!([0.0, 0.25, 0.5, 1.0].map(|at| way(at, &stops)), [1.0, 2.0, 3.0, 1.0]);
        assert_eq!(way(-1.0, &stops), 1.0);
    }

    #[test]
    fn moves_without_a_jump_and_stays_in_its_place() {
        for play in [Play::Reads, Play::Thinks, Play::Writes] {
            let mut last = play.stars(0.0);
            assert_eq!(last.len(), match play { Play::Reads => 1, Play::Thinks => 4, Play::Writes => 3 });
            for n in 1..2_000 {
                let now = play.stars(f64::from(n) / 200.0);
                for (was, is) in last.iter().zip(&now) {
                    assert!((was.size - is.size).abs() < 0.06 && (was.seen - is.seen).abs() < 0.06, "{play:?} at {n}: {was:?} {is:?}");
                    // A star with four points looks the same after a quarter turn, and nobody sees one that is not there turn back.
                    let turned = (was.turn - is.turn).abs();
                    assert!(turned.min((turned - 0.25).abs()) < 0.03 || is.seen < 0.05, "{play:?} at {n}: {was:?} {is:?}");
                    assert!((0.0..=1.0).contains(&is.seen) && is.size > 0.0 && is.size <= 1.1);
                    let half = is.size * 50.0;
                    assert!(is.x - half > -8.0 && is.x + half < play.wide(100.0) + 8.0, "{play:?}: {is:?}");
                }
                last = now;
            }
        }
    }

    #[test]
    fn knows_what_goes_on() {
        assert_eq!(["read_conversation", "write_draft", "free_times", "something new"].map(Play::of), [Play::Reads, Play::Writes, Play::Thinks, Play::Reads]);
    }
}
