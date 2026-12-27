//! The sky behind the brief, out of layers that macOS moves by itself: the light of the hour, hills, stars, clouds, rain, snow, fog, wind and lightning.
//! What it looks like at which hour and in which weather is worked out in `agenda::sky`. Here it is only put on the screen.
use std::cell::{Cell, OnceCell, RefCell};
use std::f64::consts::PI;
use std::ptr::null;

use agenda::sky::{Sky, mix, part};
use kurbo::Affine;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::NSView;
use objc2_core_foundation::{CFRetained, CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGBitmapContextCreate, CGBitmapContextCreateImage, CGColor, CGColorSpace, CGContext, CGGradient, CGGradientDrawingOptions, CGImage, CGImageAlphaInfo, CGMutablePath, CGPath, kCGColorSpaceSRGB};
use objc2_foundation::{NSArray, NSNumber, NSPoint, NSString};
use objc2_quartz_core::{
    CAAnimation, CAAnimationGroup, CABasicAnimation, CAGradientLayer, CAKeyframeAnimation, CALayer, CAMediaTiming, CAMediaTimingFunction, CAReplicatorLayer, CAShapeLayer, CATransaction, CATransform3D, kCAAnimationRotateAuto,
    kCAFillRuleEvenOdd, kCAGradientLayerRadial, kCALineCapRound, kCALineJoinRound,
};

use crate::draw::{Color, Pen, rect, rgb, rgba};
use crate::icons::outline;
use crate::touch::is_still;

/// The drawing of this page was so wide beside its sidebar, and the way of the sun ended at this height in it.
const DRAWN: f64 = 1_196.0;
const FOOT: f64 = 372.0;
/// The clouds drift over a band of this height, once around in so many seconds.
const BAND: f64 = 420.0;
const ROUND: f64 = 100.0;
/// Between two strikes of lightning pass seven seconds, and each has two soft pulses. More would be hard on people who are sensitive to flashes.
const STRIKES: f64 = 14.0;
const HILLS: [(&str, f64); 3] = [
    ("M0 398C150 356 290 362 440 386S760 414 930 376S1230 344 1440 388V2400H0Z", 350.0), ("M0 424C130 412 250 392 420 416S700 452 900 420S1250 386 1440 422V2400H0Z", 396.0),
    ("M0 560C220 500 400 520 580 560S930 620 1130 560S1360 520 1440 540V2400H0Z", 520.0),
];
const BOLT: [(&str, f64, f64); 3] = [
    ("M0 0L-16 52L8 60L-22 128L4 135L-30 214L-10 221L-40 316", 15.0, 0.3), ("M0 0L-16 52L8 60L-22 128L4 135L-30 214L-10 221L-40 316", 3.2, 1.0), ("M4 135L36 176L30 190L62 240M-22 128L-58 160L-52 172L-84 206", 1.6, 0.8),
];
const GUSTS: [(&str, f64, f64); 5] = [
    ("M6 236C176 214 316 262 516 240S806 206 946 232C1018 246 1032 190 990 186C962 184 958 218 986 222", 4.2, 0.0), ("M6 330C216 352 396 300 616 322S936 356 1196 322", 5.0, 1.3), ("M376 214C576 196 716 226 876 204S1056 172 1196 186", 3.8, 2.1),
    ("M6 286C156 274 276 306 456 292S656 262 766 282C818 292 826 250 796 248C776 247 774 270 792 274", 4.6, 2.9), ("M656 96C796 78 886 112 996 96S1136 72 1196 80", 3.6, 0.7),
];
const LEAVES: [(&str, f64, f64, u32); 4] = [
    ("M6 250C236 190 456 330 686 240S996 300 1216 190", 6.2, 0.4, 0xd8742a), ("M6 350C196 300 396 390 616 300S956 260 1216 330", 7.4, 2.6, 0xc9563a),
    ("M316 210C516 260 656 170 846 230S1076 160 1216 230", 5.4, 4.1, 0x8d9a4a), ("M6 300C276 360 476 230 736 310S1036 380 1216 270", 8.0, 5.2, 0xe0a23c),
];

/// How the page is laid out, from its top left.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shape {
    pub wide: f64,
    pub high: f64,
    /// The height where the way of the sun begins and ends.
    pub foot: f64,
    pub sheet: CGRect,
    /// Where the greeting stands. Rain and snow are thin there.
    pub words: CGRect,
}

/// The same numbers every time, that look like chance.
pub fn chance(n: usize, salt: f64) -> f64 {
    let value = ((n + 1) as f64 * 127.1 + salt * 311.7).sin() * 43_758.545_3;
    value - value.floor()
}

fn object(color: &CGColor) -> &AnyObject {
    // SAFETY: a colour of Core Graphics is an object for Objective-C too, and an array holds it as one.
    unsafe { &*std::ptr::from_ref(color).cast() }
}

/// Gives a gradient its colours, each with its place from 0 to 1 and how much of it is seen.
pub fn colour(layer: &CAGradientLayer, all: &[(f64, u32, f64)]) {
    let colors: Vec<Color> = all.iter().map(|(_, color, alpha)| rgba(*color, *alpha)).collect();
    let colors: Vec<&AnyObject> = colors.iter().map(|color| object(color)).collect();
    // SAFETY: the array holds colours, as the layer wants it.
    unsafe { layer.setColors(Some(&NSArray::from_slice(&colors))) };
    let places: Vec<Retained<NSNumber>> = all.iter().map(|one| NSNumber::new_f64(one.0)).collect();
    layer.setLocations(Some(&NSArray::from_retained_slice(&places)));
}

/// A gradient from the middle out.
pub fn radial() -> Retained<CAGradientLayer> {
    let layer = CAGradientLayer::layer();
    // SAFETY: a name that Core Animation exports since macOS 10.6.
    layer.setType(unsafe { kCAGradientLayerRadial });
    layer.setStartPoint(CGPoint::new(0.5, 0.5));
    layer.setEndPoint(CGPoint::new(1.0, 1.0));
    layer
}

/// Carries out a change of layers at once, or over so many seconds.
pub fn changed(seconds: f64, change: impl FnOnce()) {
    CATransaction::begin();
    if seconds > 0.0 && !is_still() { CATransaction::setAnimationDuration(seconds) } else { CATransaction::setDisableActions(true) }
    change();
    CATransaction::commit();
}

fn key(path: &str) -> Retained<NSString> {
    NSString::from_str(path)
}

fn curve(points: [f32; 4]) -> Retained<CAMediaTimingFunction> {
    CAMediaTimingFunction::functionWithControlPoints(points[0], points[1], points[2], points[3])
}

const EVEN: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
pub const SOFT: [f32; 4] = [0.42, 0.0, 0.58, 1.0];

/// Moves something from one value to another again and again, or to and fro.
pub fn forever(layer: &CALayer, path: &str, (from, to): (f64, f64), seconds: f64, back: bool, how: [f32; 4]) {
    if is_still() {
        return;
    }
    let way = CABasicAnimation::animationWithKeyPath(Some(&key(path)));
    // SAFETY: the path names a number, and these are numbers.
    unsafe {
        way.setFromValue(Some(&NSNumber::new_f64(from)));
        way.setToValue(Some(&NSNumber::new_f64(to)));
    }
    way.setTimingFunction(Some(&curve(how)));
    way.setAutoreverses(back);
    run(layer, &way, path, seconds, 0.0);
}

/// Shows something at these moments of so many seconds, and hides it again.
fn flicker(layer: &CALayer, all: &[(f64, f64)], seconds: f64, ahead: f64) {
    if is_still() {
        return;
    }
    let way = CAKeyframeAnimation::animationWithKeyPath(Some(&key("opacity")));
    let numbers = |pick: fn(&(f64, f64)) -> f64| all.iter().map(|one| NSNumber::new_f64(pick(one))).collect::<Vec<_>>();
    let (values, times) = (numbers(|one| one.1), numbers(|one| one.0));
    let values: Vec<&AnyObject> = values.iter().map(|value| &***value as &AnyObject).collect();
    // SAFETY: the path names a number, and these are numbers.
    unsafe { way.setValues(Some(&NSArray::from_slice(&values))) };
    way.setKeyTimes(Some(&NSArray::from_retained_slice(&times)));
    run(layer, &way, "opacity", seconds, ahead);
}

fn run(layer: &CALayer, way: &CAAnimation, name: &str, seconds: f64, ahead: f64) {
    way.setDuration(seconds);
    way.setRepeatCount(f32::INFINITY);
    way.setTimeOffset(ahead);
    way.setRemovedOnCompletion(false);
    layer.addAnimation_forKey(way, Some(&key(name)));
}

/// A picture of so many points, drawn at `scale` dots for each, with its y axis pointing down.
fn paint(wide: f64, high: f64, scale: f64, draw: impl FnOnce(&Pen)) -> Option<CFRetained<CGImage>> {
    let (w, h) = ((wide * scale).round().max(1.0), (high * scale).round().max(1.0));
    // SAFETY: without memory from us, Core Graphics takes its own, and the name is one that it exports.
    let to = unsafe { CGBitmapContextCreate(std::ptr::null_mut(), w as usize, h as usize, 8, w as usize * 4, CGColorSpace::with_name(Some(kCGColorSpaceSRGB)).as_deref(), CGImageAlphaInfo::PremultipliedLast.0) }?;
    CGContext::translate_ctm(Some(&to), 0.0, h);
    CGContext::scale_ctm(Some(&to), scale, -scale);
    let pen = Pen::on(to);
    draw(&pen);
    CGBitmapContextCreateImage(Some(&pen.0))
}

/// Soft white spots, each with its middle, its half width and height, and how much of it is seen. A real blur of a layer would cost far more.
fn spots(pen: &Pen, all: impl Iterator<Item = (f64, f64, f64, f64, f64)>, blur: f64) {
    let Some(space) = CGColorSpace::new_device_rgb() else { return };
    for (x, y, wide, high, much) in all {
        let (wide, high) = (wide + blur, high + blur);
        let inside = ((high - 2.0 * blur) / high).max(0.0);
        let parts = [1.0, 1.0, 1.0, much, 1.0, 1.0, 1.0, much * 0.94, 1.0, 1.0, 1.0, much * 0.5, 1.0, 1.0, 1.0, much * 0.12, 1.0, 1.0, 1.0, 0.0];
        let places = [0.0, inside, inside + (1.0 - inside) * 0.5, inside + (1.0 - inside) * 0.8, 1.0];
        // SAFETY: five colours with four parts each, and a place for each of them.
        let Some(gradient) = (unsafe { CGGradient::with_color_components(Some(&space), parts.as_ptr(), places.as_ptr(), places.len()) }) else { return };
        CGContext::save_g_state(Some(&pen.0));
        CGContext::translate_ctm(Some(&pen.0), x, y);
        CGContext::scale_ctm(Some(&pen.0), wide, high);
        CGContext::draw_radial_gradient(Some(&pen.0), Some(&gradient), CGPoint::new(0.0, 0.0), 0.0, CGPoint::new(0.0, 0.0), 1.0, CGGradientDrawingOptions(0));
        CGContext::restore_g_state(Some(&pen.0));
    }
}

thread_local! {
    /// The soft pictures and the tiles, by name. They are the same for a page of any size.
    static PICTURES: RefCell<Vec<(&'static str, CFRetained<CGImage>)>> = const { RefCell::new(vec![]) };
}

fn kept(name: &'static str, make: impl FnOnce() -> Option<CFRetained<CGImage>>) -> Option<CFRetained<CGImage>> {
    if let Some(picture) = PICTURES.with_borrow(|all| all.iter().find(|one| one.0 == name).map(|one| one.1.clone())) {
        return Some(picture);
    }
    let picture = make()?;
    PICTURES.with_borrow_mut(|all| all.push((name, picture.clone())));
    Some(picture)
}

fn show(layer: &CALayer, picture: Option<&CGImage>) {
    // SAFETY: an image of Core Graphics is what a layer shows.
    unsafe { layer.setContents(picture.map(|picture| &*std::ptr::from_ref(picture).cast::<AnyObject>())) };
}

/// A layer in one colour that is only seen where a soft picture is.
struct Tinted {
    holder: Retained<CALayer>,
    ground: Retained<CALayer>,
    mask: Retained<CALayer>,
}

impl Tinted {
    fn new(of: &CALayer) -> Self {
        let this = Self { holder: CALayer::new(), ground: CALayer::new(), mask: CALayer::new() };
        // SAFETY: the mask belongs to no other layer.
        unsafe { this.ground.setMask(Some(&this.mask)) };
        this.holder.addSublayer(&this.ground);
        of.addSublayer(&this.holder);
        this
    }

    fn place(&self, area: CGRect) {
        let whole = rect(0.0, 0.0, area.size.width, area.size.height);
        self.holder.setFrame(area);
        self.ground.setFrame(whole);
        self.mask.setFrame(whole);
    }
}

pub struct Layers {
    /// Its y axis points down, and so does the one of everything in it.
    root: Retained<CALayer>,
    ground: Retained<CAGradientLayer>,
    stars: Retained<CAShapeLayer>,
    glow: Retained<CAGradientLayer>,
    banks: [Tinted; 2],
    storm: Retained<CALayer>,
    bolts: Vec<(Retained<CALayer>, Retained<CAGradientLayer>, Vec<Retained<CAShapeLayer>>)>,
    streaks: Tinted,
    hills: Vec<(Retained<CAGradientLayer>, Retained<CAShapeLayer>)>,
    fog: Retained<CALayer>,
    wind: Retained<CALayer>,
    /// What falls, with the layer that is turned as the wind blows.
    rain: (Retained<CALayer>, Retained<CALayer>),
    snow: (Retained<CALayer>, Retained<CALayer>),
    splash: Retained<CALayer>,
    /// Under the sheet of glass, and not through it.
    shade: Retained<CALayer>,
}

#[derive(Default)]
pub struct State {
    layers: OnceCell<Layers>,
    shape: Cell<Shape>,
    /// The colour of the drops that hang there now, and which weather was put up already.
    drops: Cell<Option<bool>>,
    made: RefCell<Vec<&'static str>>,
}

define_class!(
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "PostieSky"]
    #[ivars = State]
    pub struct Heaven;

    impl Heaven {
        /// Nothing here can be pressed.
        #[unsafe(method_id(hitTest:))]
        fn hit(&self, _at: NSPoint) -> Option<Retained<NSView>> {
            None
        }

        #[unsafe(method(isAccessibilityElement))]
        fn is_element(&self) -> bool {
            false
        }
    }
);

impl Heaven {
    pub fn new(mtm: MainThreadMarker, frame: CGRect) -> Retained<Self> {
        // SAFETY: the usual way to make a view.
        let this: Retained<Self> = unsafe { msg_send![super(Self::alloc(mtm).set_ivars(State::default())), initWithFrame: frame] };
        this.setWantsLayer(true);
        let Some(own) = this.layer() else { return this };
        own.setMasksToBounds(true);
        changed(0.0, || {
            let layers = Layers::new();
            own.addSublayer(&layers.root);
            this.ivars().layers.set(layers).ok();
        });
        this
    }

    /// Puts everything where it belongs, when the page has got another size.
    pub fn lay(&self, shape: Shape) {
        if self.ivars().shape.replace(shape) == shape || shape.wide < 1.0 {
            return;
        }
        let Some(layers) = self.ivars().layers.get() else { return };
        changed(0.0, || layers.lay(&shape));
        // The falling pictures are cut for the size of the page.
        self.ivars().made.borrow_mut().clear();
        self.ivars().drops.set(None);
    }

    /// Shows this sky with the sun at `sun`. The colours change over so many seconds, or at once.
    pub fn show(&self, sky: &Sky, sun: (f64, f64), seconds: f64) {
        let state = self.ivars();
        let (Some(layers), shape) = (state.layers.get(), state.shape.get()) else { return };
        let air = sky.air;
        // What is not in the air is not made before it is wanted.
        let first = |name: &'static str, wanted: bool| wanted && !state.made.borrow().contains(&name) && { state.made.borrow_mut().push(name); true };
        changed(0.0, || {
            if first("clouds", sky.bank > 0.0) {
                layers.drift(&shape);
            }
            if first("storm", air.thunder > 0.02) {
                layers.strike(&shape);
            }
            if first("fog", air.fog > 0.02) {
                layers.mist(&shape);
            }
            if first("wind", air.wind > 0.3) {
                layers.blow(&shape);
            }
            if first("rain", air.rain > 0.02) || air.rain > 0.02 && state.drops.get() != Some(sky.is_pale) {
                state.drops.set(Some(sky.is_pale));
                layers.pour(&shape, sky.is_pale);
            }
            if first("snow", air.snow > 0.02) {
                layers.snow();
            }
            let (x, y) = sun;
            layers.glow.setPosition(CGPoint::new(x, y));
        });
        changed(seconds, || layers.colour(sky));
    }
}

/// Everything that falls hangs in here: a window over the glass, with a thin spot for the words.
fn falling() -> (Retained<CALayer>, Retained<CALayer>) {
    let (whole, turned) = (CALayer::new(), CALayer::new());
    whole.setMasksToBounds(true);
    whole.addSublayer(&turned);
    whole.setOpacity(0.0);
    (whole, turned)
}

impl Layers {
    fn new() -> Self {
        let root = CALayer::new();
        root.setGeometryFlipped(true);
        let (ground, stars, glow) = (CAGradientLayer::layer(), CAShapeLayer::layer(), radial());
        [&*ground as &CALayer, &stars, &glow].into_iter().for_each(|layer| root.addSublayer(layer));
        ground.setStartPoint(CGPoint::new(0.5, 0.0));
        ground.setEndPoint(CGPoint::new(0.5, 1.0));
        stars.setFillColor(Some(&rgb(0xffffff)));
        glow.setBounds(rect(0.0, 0.0, 1_000.0, 1_000.0));
        let banks = [Tinted::new(&root), Tinted::new(&root)];
        banks[0].ground.setOpacity(0.85);
        banks[1].ground.setOpacity(0.62);
        let storm = CALayer::new();
        root.addSublayer(&storm);
        let bolts = (0..2).map(|_| {
            let (whole, light) = (CALayer::new(), radial());
            whole.setOpacity(0.0);
            whole.addSublayer(&light);
            colour(&light, &[(0.0, 0xdae1ff, 0.72), (0.55, 0xb4c0ff, 0.24), (1.0, 0xaab8ff, 0.0)]);
            let lines = BOLT.iter().map(|(_, wide, much)| {
                let line = CAShapeLayer::layer();
                line.setFillColor(None);
                line.setStrokeColor(Some(&rgba(if *wide > 9.0 { 0xc9d2ff } else { 0xffffff }, *much)));
                line.setLineWidth(*wide);
                // SAFETY: names that Core Animation exports since macOS 10.5.
                unsafe {
                    line.setLineCap(kCALineCapRound);
                    line.setLineJoin(kCALineJoinRound);
                }
                whole.addSublayer(&line);
                line
            }).collect();
            storm.addSublayer(&whole);
            (whole, light, lines)
        }).collect();
        let streaks = Tinted::new(&root);
        let hills = HILLS.iter().map(|_| {
            let (hill, mask) = (CAGradientLayer::layer(), CAShapeLayer::layer());
            hill.setStartPoint(CGPoint::new(0.5, 0.0));
            hill.setEndPoint(CGPoint::new(0.5, 1.0));
            // SAFETY: the mask belongs to no other layer.
            unsafe { hill.setMask(Some(&mask)) };
            root.addSublayer(&hill);
            (hill, mask)
        }).collect();
        let (fog, wind, rain, snow, shade, splash) = (CALayer::new(), CALayer::new(), falling(), falling(), CALayer::new(), CALayer::new());
        for layer in [&fog, &wind, &rain.0, &snow.0, &shade, &splash] {
            root.addSublayer(layer);
        }
        [&fog, &wind, &splash, &storm].into_iter().for_each(|layer| layer.setOpacity(0.0));
        Self { root, ground, stars, glow, banks, storm, bolts, streaks, hills, fog, wind, rain, snow, splash, shade }
    }

    fn lay(&self, shape: &Shape) {
        let Shape { wide, high, foot, sheet, words } = *shape;
        let whole = rect(0.0, 0.0, wide, high);
        self.root.setFrame(whole);
        [&*self.ground as &CALayer, &self.stars, &self.storm, &self.fog, &self.wind].into_iter().for_each(|layer| layer.setFrame(whole));
        for ((hill, mask), (svg, top)) in self.hills.iter().zip(HILLS) {
            let top = top - FOOT + foot;
            hill.setFrame(rect(0.0, top, wide, (high - top).max(1.0)));
            mask.setFrame(rect(0.0, 0.0, wide, (high - top).max(1.0)));
            mask.setPath(Some(&outline(svg, Affine::translate((0.0, foot - FOOT - top)) * Affine::scale_non_uniform(wide / 1_440.0, 1.0))));
        }
        let sky = CGMutablePath::new();
        for n in 0..70 {
            let (x, y, size) = (chance(n, 1.0) * wide, chance(n, 2.0) * chance(n, 3.0) * foot, 0.5 + chance(n, 4.0) * chance(n, 4.0) * 1.3);
            // None stands behind words.
            if x < words.origin.x - 8.0 || x > words.origin.x + words.size.width || y < words.origin.y - 6.0 || y > words.origin.y + words.size.height {
                // SAFETY: a null transform means none.
                unsafe { CGMutablePath::add_ellipse_in_rect(Some(&sky), null(), rect(x - size, y - size, 2.0 * size, 2.0 * size)) };
            }
        }
        self.stars.setPath(Some(&sky));
        // Light clouds of a fine day at the right, where no words are.
        let streaks = [(880.0, 122.0, 190.0, 15.0), (965.0, 106.0, 112.0, 19.0), (790.0, 140.0, 126.0, 9.0), (1052.0, 196.0, 150.0, 9.0), (1110.0, 186.0, 86.0, 12.0), (360.0, 30.0, 210.0, 9.0), (710.0, 208.0, 120.0, 6.0)];
        self.streaks.place(rect(0.0, 0.0, wide, 260.0));
        show(&self.streaks.mask, kept("streaks", || paint(DRAWN, 260.0, 1.0, |pen| spots(pen, streaks.iter().map(|(x, y, w, h)| (*x, *y, *w, *h, 1.0)), 16.0))).as_deref());
        forever(&self.streaks.holder, "transform.translation.x", (-26.0, 26.0), 50.0, true, SOFT);
        // A thin spot in what falls, where the greeting stands.
        for (whole, turned) in [&self.rain, &self.snow] {
            let area = rect(0.0, 0.0, wide, sheet.origin.y);
            whole.setFrame(area);
            // It may be turned already, and then its frame means nothing.
            turned.setBounds(rect(0.0, 0.0, wide + 400.0, area.size.height + 420.0));
            turned.setPosition(CGPoint::new(wide / 2.0, area.size.height / 2.0));
            let thin = radial();
            thin.setFrame(area);
            let (x, y) = (words.origin.x + words.size.width * 0.45, words.origin.y + words.size.height * 0.5);
            thin.setStartPoint(CGPoint::new(x / wide, y / area.size.height.max(1.0)));
            thin.setEndPoint(CGPoint::new((x + words.size.width * 0.85) / wide, (y + words.size.height * 1.2) / area.size.height.max(1.0)));
            colour(&thin, &[(0.0, 0, 0.18), (0.35, 0, 0.18), (1.0, 0, 1.0)]);
            // SAFETY: the mask belongs to no other layer.
            unsafe { whole.setMask(Some(&thin)) };
        }
        self.splash.setFrame(rect(sheet.origin.x + 18.0, sheet.origin.y - 6.0, (sheet.size.width - 36.0).max(1.0), 8.0));
        // The shadow of the sheet falls beside it. Through the glass it would only make its words harder to read.
        self.shade.setFrame(whole);
        // SAFETY: a null transform means none, and the name is one that Core Animation exports.
        unsafe {
            self.shade.setShadowPath(Some(&CGPath::with_rounded_rect(sheet, 30.0, 30.0, null())));
            let (hole, mask) = (CGMutablePath::new(), CAShapeLayer::layer());
            CGMutablePath::add_rect(Some(&hole), null(), whole);
            CGMutablePath::add_rounded_rect(Some(&hole), null(), sheet, 30.0, 30.0);
            mask.setFrame(whole);
            mask.setPath(Some(&hole));
            mask.setFillRule(kCAFillRuleEvenOdd);
            self.shade.setMask(Some(&mask));
        }
        self.shade.setShadowOffset(CGSize::new(0.0, 22.0));
        self.shade.setShadowRadius(32.0);
        self.shade.setShadowOpacity(1.0);
    }

    fn colour(&self, sky: &Sky) {
        colour(&self.ground, &[(0.0, sky.top, 1.0), (0.27, sky.mid, 1.0), (0.46, sky.low, 1.0), (1.0, sky.low, 1.0)]);
        self.stars.setOpacity((sky.stars * 0.8) as f32);
        colour(&self.glow, &sky.glow());
        for (bank, color) in self.banks.iter().zip([sky.cloud_dark, sky.cloud_lit]) {
            bank.ground.setBackgroundColor(Some(&rgb(color)));
            bank.holder.setOpacity(sky.bank as f32);
        }
        self.streaks.ground.setBackgroundColor(Some(&rgb(sky.cloud)));
        self.streaks.holder.setOpacity(sky.clouds as f32);
        for ((hill, _), (from, at, to)) in self.hills.iter().zip([(sky.far, 0.5, sky.low), (sky.near, 0.6, sky.far), (sky.near, 0.5, sky.close)]) {
            colour(hill, &[(0.0, from, 1.0), (at, to, 1.0), (1.0, to, 1.0)]);
        }
        let air = sky.air;
        self.storm.setOpacity(air.thunder as f32);
        self.fog.setOpacity(air.fog as f32);
        self.wind.setOpacity(part(air.wind, 0.35, 0.9) as f32);
        self.rain.0.setOpacity((air.rain * 1.1).min(1.0) as f32);
        self.snow.0.setOpacity(air.snow as f32);
        self.splash.setOpacity((air.rain * 1.1).min(1.0) as f32);
        // The rain leans with the wind, which comes from the left.
        self.rain.1.setTransform(CATransform3D::new_rotation(-(4.0 + air.wind * 15.0) * PI / 180.0, 0.0, 0.0, 1.0));
        let deep = if sky.is_dark { 0.55 } else { 0.34 };
        self.shade.setShadowColor(Some(&rgba(if sky.is_dark { 0x040412 } else { mix(0x5c2e12, 0x1a2036, sky.gloom) }, deep)));
    }

    /// Two rows of clouds that go by and never end.
    fn drift(&self, shape: &Shape) {
        let round = shape.wide.max(1_440.0);
        let row = |count: usize, salt: f64, [step, wander, up, down, wide, wider, high, higher]: [f64; 8]| {
            let all: Vec<_> = (0..count).map(|n| (n as f64 * step + chance(n, salt + 1.0) * wander, up + chance(n, salt + 2.0) * down, wide + chance(n, salt + 3.0) * wider, high + chance(n, salt + 4.0) * higher)).collect();
            // What goes out at the left comes in at the right.
            all.into_iter().flat_map(|(x, y, w, h)| [-1.0, 0.0, 1.0, 2.0].map(|time| (x + time * 1_440.0, y, w, h, 1.0)))
        };
        let (dark, lit) = (row(17, 3.0, [85.0, 60.0, -8.0, 104.0, 110.0, 130.0, 26.0, 34.0]), row(15, 9.0, [96.0, 70.0, -26.0, 78.0, 80.0, 110.0, 14.0, 20.0]));
        for (bank, picture) in self.banks.iter().zip([kept("dark clouds", || paint(2_880.0, BAND, 0.5, |pen| spots(pen, dark, 22.0))), kept("light clouds", || paint(2_880.0, BAND, 0.5, |pen| spots(pen, lit, 22.0)))]) {
            bank.place(rect(0.0, 0.0, 2.0 * round, BAND));
            show(&bank.mask, picture.as_deref());
            forever(&bank.holder, "transform.translation.x", (0.0, -round), ROUND, false, EVEN);
        }
    }

    fn strike(&self, shape: &Shape) {
        let (across, down) = (shape.wide / DRAWN, shape.foot / FOOT);
        for (n, (whole, light, lines)) in self.bolts.iter().enumerate() {
            let (x, y, turn) = [(1_090.0, 80.0, 0.96), (702.0, 2.0, -0.8)][n];
            whole.setFrame(rect(0.0, 0.0, shape.wide, shape.high));
            light.setFrame(rect(x * across - 820.0, 120.0 - 520.0, 1_640.0, 1_040.0));
            for (line, (svg, ..)) in lines.iter().zip(BOLT) {
                line.setPath(Some(&outline(svg, Affine::translate((x * across, y * down)) * Affine::scale_non_uniform(turn, f64::abs(turn) * down))));
            }
            flicker(whole, &LIGHTNING, STRIKES, [0.1, 7.2][n]);
        }
    }

    fn mist(&self, shape: &Shape) {
        let spots_of = [(176.0, 392.0, 420.0, 40.0, 0.8), (836.0, 356.0, 460.0, 36.0, 0.72), (516.0, 300.0, 380.0, 22.0, 0.5), (1_046.0, 250.0, 260.0, 20.0, 0.45)];
        let inside = CALayer::new();
        inside.setFrame(rect(-40.0, shape.foot - FOOT, shape.wide + 80.0, 560.0));
        show(&inside, kept("fog", || paint(DRAWN, 560.0, 0.5, |pen| spots(pen, spots_of.into_iter(), 34.0))).as_deref());
        clear(&self.fog);
        self.fog.addSublayer(&inside);
        forever(&inside, "transform.translation.x", (-26.0, 26.0), 26.0, true, SOFT);
    }

    /// Lines that the wind draws, and a few leaves.
    fn blow(&self, shape: &Shape) {
        clear(&self.wind);
        let across = (shape.wide / DRAWN).max(1.0);
        let how = Affine::scale_non_uniform(shape.wide / DRAWN, shape.foot / FOOT);
        for (svg, seconds, ahead) in GUSTS {
            let line = CAShapeLayer::layer();
            line.setPath(Some(&outline(svg, how)));
            line.setFillColor(None);
            line.setStrokeColor(Some(&rgba(0xffffff, 0.8)));
            line.setLineWidth(2.2);
            // SAFETY: a name that Core Animation exports.
            line.setLineCap(unsafe { kCALineCapRound });
            line.setLineDashPattern(Some(&NSArray::from_retained_slice(&[NSNumber::new_f64(230.0), NSNumber::new_f64(3_000.0 * across)])));
            line.setLineDashPhase(240.0);
            self.wind.addSublayer(&line);
            if !is_still() {
                let way = CABasicAnimation::animationWithKeyPath(Some(&key("lineDashPhase")));
                // SAFETY: the path names a number, and these are numbers.
                unsafe {
                    way.setFromValue(Some(&NSNumber::new_f64(240.0)));
                    way.setToValue(Some(&NSNumber::new_f64(-1_600.0 * across)));
                }
                way.setTimingFunction(Some(&curve([0.4, 0.1, 0.5, 1.0])));
                run(&line, &way, "blow", seconds, ahead);
            }
        }
        if is_still() {
            return;
        }
        for (svg, seconds, ahead, color) in LEAVES {
            let leaf = CAShapeLayer::layer();
            leaf.setBounds(rect(0.0, 0.0, 15.0, 8.0));
            leaf.setPath(Some(&outline("M0 8C0 2 6 0 15 0C15 6 9 8 0 8Z", Affine::IDENTITY)));
            leaf.setFillColor(Some(&rgb(color)));
            leaf.setPosition(CGPoint::new(-40.0, 0.0));
            self.wind.addSublayer(&leaf);
            let (way, seen) = (CAKeyframeAnimation::animationWithKeyPath(Some(&key("position"))), CAKeyframeAnimation::animationWithKeyPath(Some(&key("opacity"))));
            way.setPath(Some(&outline(svg, how)));
            // SAFETY: a name that Core Animation exports.
            way.setRotationMode(Some(unsafe { kCAAnimationRotateAuto }));
            let numbers = |all: [f64; 4]| all.map(NSNumber::new_f64);
            let much = numbers([0.0, 0.9, 0.9, 0.0]);
            // SAFETY: the path names a number, and these are numbers.
            unsafe { seen.setValues(Some(&NSArray::from_slice(&much.each_ref().map(|value| &***value as &AnyObject)))) };
            seen.setKeyTimes(Some(&NSArray::from_retained_slice(&numbers([0.0, 0.08, 0.9, 1.0]))));
            let both = CAAnimationGroup::new();
            both.setAnimations(Some(&NSArray::from_slice(&[&**way as &CAAnimation, &**seen as &CAAnimation])));
            both.setTimingFunction(Some(&curve([0.35, 0.3, 0.6, 0.8])));
            run(&leaf, &both, "fly", seconds, ahead);
        }
    }

    /// Hangs up a pattern that falls for ever: the same tile beside and over itself.
    fn fall(turned: &CALayer, tile: Option<CFRetained<CGImage>>, (wide, high): (f64, f64), room: CGSize, seconds: f64, sway: f64) {
        let (one, row, all) = (CALayer::new(), CAReplicatorLayer::layer(), CAReplicatorLayer::layer());
        one.setFrame(rect(0.0, 0.0, wide, high));
        show(&one, tile.as_deref());
        row.addSublayer(&one);
        row.setInstanceCount((room.width / wide).ceil() as isize + 1);
        row.setInstanceTransform(CATransform3D::new_translation(wide, 0.0, 0.0));
        all.addSublayer(&row);
        all.setInstanceCount((room.height / high).ceil() as isize + 2);
        all.setInstanceTransform(CATransform3D::new_translation(0.0, high, 0.0));
        all.setFrame(rect(-40.0, -high, room.width, room.height));
        turned.addSublayer(&all);
        forever(&all, "transform.translation.y", (0.0, high), seconds, false, EVEN);
        if sway > 0.0 {
            forever(&all, "transform.translation.x", (-sway, sway), seconds / 2.0, true, SOFT);
        }
    }

    fn pour(&self, shape: &Shape, pale: bool) {
        let (turned, color) = (&self.rain.1, if pale { 0xe4ecff } else { 0x5c7391 });
        clear(turned);
        let room = turned.bounds().size;
        // Each drop is a line that fades at its upper end.
        let drops = |name, count: usize, salt: f64, (wide, high): (f64, f64), thick: f64, (long, longer): (f64, f64), (much, more): (f64, f64)| {
            kept(name, || paint(wide, high, 2.0, |pen| for n in 0..count {
                let tall = long + chance(n, salt + 3.0) * longer;
                let (x, y) = (2.0 + chance(n, salt + 1.0) * (wide - 4.0), chance(n, salt + 2.0) * (high - tall));
                pen.gradient(rect(x, y, thick, tall), color, (color, much + chance(n, salt + 4.0) * more), false, false, 0.0);
            }))
        };
        Self::fall(turned, drops(if pale { "light drops" } else { "dark drops" }, 20, 21.0, (270.0, 320.0), 1.1, (12.0, 18.0), (0.3, 0.35)), (270.0, 320.0), room, 0.92, 0.0);
        Self::fall(turned, drops(if pale { "light near drops" } else { "dark near drops" }, 11, 33.0, (410.0, 320.0), 1.9, (30.0, 28.0), (0.4, 0.4)), (410.0, 320.0), room, 0.56, 0.0);
        // And small rings where it hits the edge of the glass.
        clear(&self.splash);
        if is_still() {
            return;
        }
        for n in 0..(shape.wide / 60.0) as usize {
            let ring = CAShapeLayer::layer();
            ring.setBounds(rect(0.0, 0.0, 15.0, 6.0));
            // SAFETY: a null transform means none.
            ring.setPath(Some(&*unsafe { CGPath::with_ellipse_in_rect(rect(0.0, 0.0, 15.0, 6.0), null()) }));
            ring.setFillColor(None);
            ring.setStrokeColor(Some(&rgba(0xffffff, 0.8)));
            ring.setOpacity(0.0);
            ring.setPosition(CGPoint::new(chance(n, 70.0) * shape.sheet.size.width, 5.0));
            self.splash.addSublayer(&ring);
            let (seconds, ahead) = (0.7 + chance(n, 71.0) * 0.5, chance(n, 72.0));
            flicker(&ring, &[(0.0, 0.0), (0.18, 0.9), (1.0, 0.0)], seconds, ahead);
            let way = CABasicAnimation::animationWithKeyPath(Some(&key("transform.scale")));
            // SAFETY: the path names a number, and these are numbers.
            unsafe {
                way.setFromValue(Some(&NSNumber::new_f64(0.2)));
                way.setToValue(Some(&NSNumber::new_f64(1.4)));
            }
            run(&ring, &way, "grow", seconds, ahead);
        }
    }

    fn snow(&self) {
        let turned = &self.snow.1;
        clear(turned);
        let room = turned.bounds().size;
        let flakes = |name, count: usize, salt: f64, (wide, high): (f64, f64), (small, larger): (f64, f64), (much, more): (f64, f64)| {
            kept(name, || paint(wide, high, 2.0, |pen| for n in 0..count {
                let size = small + chance(n, salt + 3.0) * larger;
                let (x, y) = (size + chance(n, salt + 1.0) * (wide - 2.0 * size), size + chance(n, salt + 2.0) * (high - 2.0 * size));
                pen.disc(rect(x - size, y - size, 2.0 * size, 2.0 * size), &rgba(0xffffff, much + chance(n, salt + 4.0) * more));
            }))
        };
        Self::fall(turned, flakes("flakes", 26, 45.0, (240.0, 320.0), (1.0, 1.4), (0.5, 0.4)), (240.0, 320.0), room, 13.0, 26.0);
        Self::fall(turned, flakes("near flakes", 13, 57.0, (400.0, 320.0), (2.4, 2.6), (0.75, 0.25)), (400.0, 320.0), room, 8.0, 18.0);
    }
}

/// When a strike can be seen, as shares of `STRIKES`, and how bright it is.
const LIGHTNING: [(f64, f64); 7] = [(0.0, 0.0), (0.014, 0.0), (0.018, 1.0), (0.032, 0.12), (0.048, 0.75), (0.08, 0.0), (1.0, 0.0)];

fn clear(layer: &CALayer) {
    // SAFETY: without anything under it a layer is as it was when it was made.
    unsafe { layer.setSublayers(None) };
}

/// Lets the glass light up with each strike, at the same moments as the sky over it.
pub fn glint(layer: &CALayer) {
    clear(layer);
    for (n, x) in [0.92, 0.58].into_iter().enumerate() {
        let light = radial();
        let area = layer.bounds();
        light.setFrame(rect(area.size.width * x - 760.0, -220.0, 1_520.0, 440.0));
        colour(&light, &[(0.0, 0xffffff, 0.7), (0.6, 0xe2e8ff, 0.2), (1.0, 0xe2e8ff, 0.0)]);
        light.setOpacity(0.0);
        layer.addSublayer(&light);
        flicker(&light, &LIGHTNING, STRIKES, [0.1, 7.2][n]);
    }
}

/// How large the view of the sun is, and its disc in the middle of it.
pub const SUN: f64 = 132.0;
pub const DISC: f64 = 28.0;

/// The side of the moon that has no light.
const NIGHT: u32 = 0x332b5c;

/// Draws the sun into a square of `SUN` points, or the moon that it becomes in the evening. `held` is how much larger it is while somebody holds it.
pub fn sun(pen: &Pen, sky: &Sky, held: f64) {
    let (middle, to) = (SUN / 2.0, Some(&*pen.0));
    let size = DISC * (1.0 + 0.06 * held);
    let disc = rect(middle - size, middle - size, 2.0 * size, 2.0 * size);
    let day = 1.0 - part(sky.moon, 0.0, 0.4);
    if day > 0.0 {
        // A ring of light around it, and its shine on what lies under it.
        pen.disc(rect(middle - size - 11.0, middle - size - 11.0, 2.0 * size + 22.0, 2.0 * size + 22.0), &rgba(sky.sun, 0.15 * day));
    }
    // SAFETY: a null transform means none.
    let whole = unsafe { CGPath::with_ellipse_in_rect(disc, null()) };
    // Its shine lies around all of it, also around the side of the moon that is dark, and evenly there.
    CGContext::save_g_state(to);
    CGContext::add_rect(to, rect(0.0, 0.0, SUN, SUN));
    // It begins a little inside the edge, or the sky would show between the two.
    CGContext::add_ellipse_in_rect(to, rect(disc.origin.x + 1.0, disc.origin.y + 1.0, disc.size.width - 2.0, disc.size.height - 2.0));
    CGContext::eo_clip(to);
    pen.shadowed(8.0 * (1.0 - sky.moon), 26.0, &rgba(sky.sun, 0.62), || pen.disc(disc, &rgb(sky.sun)));
    CGContext::restore_g_state(to);
    if sky.moon > 0.0 {
        // The dark side is a shade of the night in front of the sky.
        CGContext::save_g_state(to);
        CGContext::add_path(to, Some(&whole));
        CGContext::clip(to);
        pen.gradient(disc, NIGHT, (NIGHT, 0.2 * sky.moon), false, true, 0.36 * sky.moon);
        CGContext::restore_g_state(to);
    }
    CGContext::save_g_state(to);
    if sky.moon > 0.0 {
        // The bite that makes the disc a crescent comes in from the upper right.
        let (x, y) = (middle - size + (72.0 - 31.0 * sky.moon) * size / 28.0, middle - size + (24.0 - 5.0 * sky.moon) * size / 28.0);
        let hole = CGMutablePath::new();
        // SAFETY: a null transform means none.
        unsafe {
            CGMutablePath::add_rect(Some(&hole), null(), rect(0.0, 0.0, SUN, SUN));
            CGMutablePath::add_ellipse_in_rect(Some(&hole), null(), rect(x - 23.0, y - 23.0, 46.0, 46.0));
        }
        CGContext::add_path(to, Some(&hole));
        CGContext::eo_clip(to);
    }
    CGContext::add_path(to, Some(&whole));
    CGContext::clip(to);
    let parts: Vec<f64> = sky.disc().iter().flat_map(|(_, color)| [16, 8, 0].map(|shift| f64::from(color >> shift & 255) / 255.0).into_iter().chain([1.0])).collect();
    let places = sky.disc().map(|one| one.0);
    // SAFETY: three colours with four parts each, and a place for each of them.
    if let Some(gradient) = CGColorSpace::new_device_rgb().and_then(|space| unsafe { CGGradient::with_color_components(Some(&space), parts.as_ptr(), places.as_ptr(), 3) }) {
        // As far across as a line from the upper left to the lower right that leans by 150 degrees.
        let (x, y) = ((150.0_f64.to_radians()).sin() * size * 1.37, (150.0_f64.to_radians()).cos().abs() * size * 1.37);
        CGContext::draw_linear_gradient(to, Some(&gradient), CGPoint::new(middle - x, middle - y), CGPoint::new(middle + x, middle + y), CGGradientDrawingOptions(3));
    }
    CGContext::restore_g_state(to);
    if sky.moon < 0.5 {
        // Light on its upper rim.
        CGContext::save_g_state(to);
        CGContext::set_stroke_color_with_color(to, Some(&rgba(0xffffff, 0.55 * day)));
        CGContext::set_line_width(to, 1.4);
        CGContext::begin_path(to);
        CGContext::add_arc(to, middle, middle, size - 0.9, -PI * 0.92, -PI * 0.08, 0);
        CGContext::stroke_path(to);
        CGContext::restore_g_state(to);
    }
}

/// The emblem of the app, small: a sun behind a letter of glass. It rises while `up`.
pub fn emblem(pen: &Pen, area: CGRect, up: bool, dark: bool) {
    let to = Some(&*pen.0);
    CGContext::save_g_state(to);
    // Drawn in a square of 36 points.
    CGContext::translate_ctm(to, area.origin.x, area.origin.y);
    CGContext::scale_ctm(to, area.size.width / 36.0, area.size.height / 36.0);
    let down = if up { -1.2 } else { 3.6 };
    pen.gradient(rect(12.0, 4.0 + down, 19.0, 19.0), 0xffc95c, (0xff6a1f, 1.0), true, false, 1.0);
    CGContext::translate_ctm(to, 17.5, 23.5);
    CGContext::rotate_ctm(to, -5.0_f64.to_radians());
    CGContext::translate_ctm(to, -17.5, -23.5);
    let (letter, body) = (rect(4.0, 14.0, 27.0, 19.0), if dark { 0x4a4b78 } else { 0xf3f4fc });
    pen.shadowed(1.4, 2.6, &rgba(0x2a1c40, 0.3), || pen.round(letter, 6.0, &rgb(body)));
    CGContext::save_g_state(to);
    // SAFETY: a null transform means none.
    CGContext::add_path(to, Some(&*unsafe { CGPath::with_rounded_rect(letter, 6.0, 6.0, null()) }));
    CGContext::clip(to);
    // The sun shines through the glass, softer than beside it.
    for n in 0..6 {
        let size = 7.0 + f64::from(n) * 1.3;
        pen.disc(rect(22.0 - size, 15.0 + down - size, 2.0 * size, 2.0 * size), &rgba(0xff9a3c, if dark { 0.16 } else { 0.13 }));
    }
    CGContext::restore_g_state(to);
    pen.border(letter, 6.0, &rgba(0xffffff, 0.75));
    CGContext::set_stroke_color_with_color(to, Some(&rgb(if dark { 0xffffff } else { 0x23283f })));
    CGContext::set_line_width(to, 2.5);
    CGContext::add_path(to, Some(&outline("M9.3 20.2L16.1 25.3Q17.5 26.3 18.9 25.3L25.7 20.2", Affine::IDENTITY)));
    CGContext::stroke_path(to);
    CGContext::restore_g_state(to);
}
