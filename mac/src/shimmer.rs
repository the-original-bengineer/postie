//! The light that goes through words while a helper thinks about them: the letters themselves take on the colours of the rainbow, which move across them, over a breath of the same colours behind each line.
//! It lies over the text and changes nothing in it.
use std::cell::OnceCell;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSGraphicsContext, NSTextView, NSView};
use objc2_core_foundation::{CFRetained, CGPoint, CGRect};
use objc2_core_graphics::{CGBitmapContextCreate, CGBitmapContextCreateImage, CGColorSpace, CGContext, CGImage, CGImageAlphaInfo, kCGColorSpaceSRGB};
use objc2_foundation::{NSPoint, NSRange};
use objc2_quartz_core::{CAGradientLayer, CALayer, CATransform3D};

use crate::draw::{Pen, rect, rgba, themed};
use crate::sky::{changed, colour, forever};
use crate::touch::is_still;

/// Dark enough to be read on white, and light enough on a dark window. They go to the last one and back, because green beside orange looks like mud.
const DAY: [u32; 5] = [0xf0803c, 0xe5609c, 0x9a6cf0, 0x4a8cf7, 0x2bb39a];
const NIGHT: [u32; 5] = [0xffb27d, 0xff9cc8, 0xc7a8ff, 0x8fbcff, 0x86e6cf];
/// How much of the colours is seen behind the lines.
const BREATH: f64 = 0.13;
/// All colours once are at least so wide, lean by so much, and pass in so many seconds.
const WAVE: f64 = 760.0;
const LEANS: f64 = -0.32;
const PASSES: f64 = 3.6;
/// No more than this is coloured, which is more than a window shows.
const MOST: f64 = 2000.0;
/// Around the letters, because some of them reach out of their line.
const ROOM: f64 = 4.0;
/// Where nothing is written yet, bars stand for the lines that come: how long they are, how high, and how far apart.
const BARS: [f64; 2] = [0.62, 0.41];
const BAR: f64 = 11.0;
const NEXT: f64 = 20.0;

pub struct Light {
    lean: Retained<CALayer>,
    colors: Retained<CAGradientLayer>,
    mask: Retained<CALayer>,
}

define_class!(
    // SAFETY: NSView may be subclassed, and only methods meant for it are overridden.
    #[unsafe(super(NSView))]
    #[name = "PostieShimmer"]
    #[ivars = OnceCell<Light>]
    pub struct Shimmer;

    impl Shimmer {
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

/// The colours of one wave after another, each with its place from 0 to 1, so that the end of one goes over into the next.
fn waves(colors: [u32; 5], count: usize) -> Vec<(f64, u32, f64)> {
    let (last, all) = (colors.len() - 1, count * 2 * (colors.len() - 1));
    (0..=all).map(|n| (n as f64 / all as f64, colors[last - (n % (2 * last)).abs_diff(last)], 1.0)).collect()
}

/// Whether macOS draws this letter as a picture with colours of its own, or it stands for one. As a shape it would be a blot.
fn is_picture(letter: u16) -> bool {
    letter == 0xfffc || (0xd83c..=0xd83e).contains(&letter) || (0xdc00..=0xdfff).contains(&letter)
}

impl Shimmer {
    /// Lies over these words of a text, or over the place for some where there are none.
    pub fn over(text: &NSTextView, range: NSRange) -> Retained<Self> {
        // SAFETY: the usual way to make a view.
        let this: Retained<Self> = unsafe { msg_send![super(Self::alloc(text.mtm()).set_ivars(OnceCell::new())), initWithFrame: rect(0.0, 0.0, 1.0, 1.0)] };
        this.setWantsLayer(true);
        let (lean, colors, mask) = (CALayer::layer(), CAGradientLayer::layer(), CALayer::layer());
        colors.setStartPoint(CGPoint::new(0.0, 0.5));
        colors.setEndPoint(CGPoint::new(1.0, 0.5));
        lean.addSublayer(&colors);
        if let Some(own) = this.layer() {
            own.addSublayer(&lean);
            // SAFETY: the mask is new and belongs to no other layer.
            unsafe { own.setMask(Some(&mask)) };
        }
        this.ivars().set(Light { lean, colors, mask }).ok();
        // SAFETY: the view above is only asked for.
        if let Some(above) = unsafe { text.superview() } {
            above.addSubview(&this);
        }
        this.lay(text, range);
        this.come();
        this
    }

    fn come(&self) {
        if is_still() {
            return;
        }
        self.setAlphaValue(0.0);
        // SAFETY: the animator of a view answers to the methods of that view.
        unsafe {
            let soon: Retained<AnyObject> = msg_send![self, animator];
            let () = msg_send![&*soon, setAlphaValue: 1.0_f64];
        }
    }

    /// Takes the shape of the words again, which may stand in other lines now.
    pub fn lay(&self, text: &NSTextView, range: NSRange) {
        let Some(Light { lean, colors, mask }) = self.ivars().get() else { return };
        let (frame, scale) = (text.frame(), crate::tiles::dots(text));
        let Some((area, shape)) = shape(text, range, scale) else { return self.setHidden(true) };
        self.setHidden(false);
        self.setFrame(rect(frame.origin.x + area.origin.x, frame.origin.y + area.origin.y, area.size.width, area.size.height));
        let (wide, high) = (area.size.width, area.size.height);
        // It leans, so it has to be larger than what is seen of it.
        let (across, wave) = (wide.hypot(high).ceil(), WAVE.max(wide * 0.8));
        let count = (across / wave).ceil() as usize + 1;
        changed(0.0, || {
            lean.setBounds(rect(0.0, 0.0, across, across));
            lean.setPosition(CGPoint::new(wide / 2.0, high / 2.0));
            lean.setTransform(CATransform3D::new_rotation(LEANS, 0.0, 0.0, 1.0));
            colors.setFrame(rect(0.0, 0.0, wave * count as f64, across));
            colour(colors, &waves(if themed(|t| t.dark) { NIGHT } else { DAY }, count));
            mask.setFrame(rect(0.0, 0.0, wide, high));
            mask.setContentsScale(scale);
            let shape: &AnyObject = (*shape).as_ref();
            // SAFETY: a layer takes a picture as its contents.
            unsafe { mask.setContents(Some(shape)) };
        });
        forever(colors, "transform.translation.x", (-wave, 0.0), PASSES, false, [0.0, 0.0, 1.0, 1.0]);
    }
}

/// The letters of these words as a picture of which only the shape counts, and where in the text it lies.
fn shape(text: &NSTextView, range: NSRange, scale: f64) -> Option<(CGRect, CFRetained<CGImage>)> {
    // SAFETY: both belong to the view, which was made with them.
    let (layout, room) = unsafe { (text.layoutManager()?, text.textContainer()?) };
    layout.ensureLayoutForTextContainer(&room);
    let (from, wide) = (text.textContainerOrigin(), text.bounds().size.width);
    let letters: Vec<u16> = text.string().to_string().encode_utf16().skip(range.location).take(range.length).collect();
    let is_blank = letters.iter().all(|letter| matches!(letter, 9 | 10 | 13 | 32 | 0xa0 | 0x2029));
    // SAFETY: a null pointer means that nobody wants to know which letters it became.
    let glyphs = |range: NSRange| unsafe { layout.glyphRangeForCharacterRange_actualCharacterRange(range, std::ptr::null_mut()) };
    let place = |range: NSRange| {
        let area = layout.boundingRectForGlyphRange_inTextContainer(range, &room);
        rect(area.origin.x + from.x, area.origin.y + from.y, area.size.width, area.size.height)
    };
    let all = glyphs(range);
    let area = if is_blank { rect(0.0, 0.0, wide, NEXT * BARS.len() as f64) } else {
        let words = place(all);
        let top = (words.origin.y - ROOM).floor();
        rect(0.0, top, wide, (words.size.height + 2.0 * ROOM).ceil().min(MOST))
    };
    if area.size.width < 1.0 {
        return None;
    }
    let (w, h) = ((area.size.width * scale).ceil() as usize, (area.size.height * scale).ceil() as usize);
    // SAFETY: macOS makes room for the picture itself, and the kind of picture is one that it knows.
    let to = unsafe { CGBitmapContextCreate(std::ptr::null_mut(), w, h, 8, w * 4, CGColorSpace::with_name(Some(kCGColorSpaceSRGB)).as_deref(), CGImageAlphaInfo::PremultipliedLast.0) }?;
    // From here on it is measured as the text is, with its beginning at the top.
    CGContext::translate_ctm(Some(&to), 0.0, h as f64);
    CGContext::scale_ctm(Some(&to), scale, -scale);
    CGContext::translate_ctm(Some(&to), 0.0, -area.origin.y);
    let pen = Pen::on(to.clone());
    let breath = |area: CGRect, much: f64| pen.round(area, 5.0, &rgba(0x000000, much));
    if is_blank {
        BARS.iter().enumerate().for_each(|(n, long)| breath(rect(from.x + 5.0, NEXT * n as f64 + 4.0, (wide - 10.0) * long, BAR), 0.4));
    } else {
        let mut at = all.location;
        while at < all.location + all.length {
            let mut line = NSRange::new(0, 0);
            // SAFETY: the glyph is one of the text, and the range is ours to write to.
            unsafe { layout.lineFragmentRectForGlyphAtIndex_effectiveRange(at, &mut line) };
            let end = (line.location + line.length).min(all.location + all.length).max(at + 1);
            let words = layout.boundingRectForGlyphRange_inTextContainer(NSRange::new(at, end - at), &room);
            // The return at the end of a line reaches to the edge of the text, so what is written says how far it goes.
            // SAFETY: as above, and nobody wants to know how far the line goes.
            let used = unsafe { layout.lineFragmentUsedRectForGlyphAtIndex_effectiveRange(at, std::ptr::null_mut()) };
            let right = (words.origin.x + words.size.width).min(used.origin.x + used.size.width);
            let long = right - words.origin.x - 2.0 * room.lineFragmentPadding();
            if long > 1.0 {
                breath(rect(words.origin.x + from.x, words.origin.y + from.y, right - words.origin.x, words.size.height), BREATH);
            }
            at = end;
        }
        let before = NSGraphicsContext::currentContext();
        NSGraphicsContext::setCurrentContext(Some(&NSGraphicsContext::graphicsContextWithCGContext_flipped(&to, true)));
        layout.drawGlyphsForGlyphRange_atPoint(all, from);
        NSGraphicsContext::setCurrentContext(before.as_deref());
        for n in (0..letters.len()).filter(|n| is_picture(letters[*n])) {
            CGContext::clear_rect(Some(&to), place(glyphs(NSRange::new(range.location + n, 1))));
        }
    }
    Some((area, CGBitmapContextCreateImage(Some(&to))?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_wave_goes_over_into_the_next() {
        let all = waves(DAY, 3);
        assert_eq!((all[0].0, all[24].0, all.len()), (0.0, 1.0, 25));
        assert_eq!(all[..9].iter().map(|one| one.1).collect::<Vec<_>>(), [0, 1, 2, 3, 4, 3, 2, 1, 0].map(|n| DAY[n]));
        // After one wave everything looks as before, so nobody sees where the motion begins again.
        assert!((0..=16).all(|n| all[n].1 == all[n + 8].1 && (all[n + 8].0 - all[n].0 - 1.0 / 3.0).abs() < 1e-9));
    }

    #[test]
    fn leaves_pictures_alone() {
        let letters: Vec<u16> = "a\u{1f600}\u{fffc}\u{e9}".encode_utf16().collect();
        assert_eq!(letters.iter().map(|letter| is_picture(*letter)).collect::<Vec<_>>(), [false, true, true, true, false]);
    }
}
