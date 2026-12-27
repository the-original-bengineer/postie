//! The sky over the brief: its colours at every hour and in every weather, and the way of the sun over the day. Only numbers, so that they can be looked at
//! without a Mac.
use std::f64::consts::PI;

use crate::weather::Air;

/// Red, green and blue, as in 0xff9c66.
pub type Rgb = u32;

/// The light of each hour of a day whose sun comes up at eight and goes down after five: the top of the sky, its middle, the horizon, the sun, and three
/// rows of hills from far to near.
const LIGHT: [(f64, [Rgb; 7]); 8] = [
    (8.0, [0x8d92c6, 0xf4bda4, 0xff9c66, 0xff7a2e, 0xf79a7c, 0xd5809c, 0x8570ba]),
    (9.5, [0xcdd7f1, 0xfee4cb, 0xffc08f, 0xf5861f, 0xffc2a0, 0xf8b5a6, 0xd3b2d2]),
    (11.0, [0xa6caf4, 0xdceafb, 0xfdeedb, 0xffa51f, 0xf6dfd6, 0xcfd6f2, 0x9dbdec]),
    (13.0, [0x7fb4f4, 0xbcd9f8, 0xecf5ff, 0xffb224, 0xcfe4fc, 0xa7cdf7, 0x7aaef0]),
    (15.0, [0x8dbcf0, 0xcfe2f6, 0xfdf0d8, 0xffb02e, 0xf6e2d0, 0xcbd6f0, 0x92b4e8]),
    (16.7, [0x8e97d0, 0xf0bda8, 0xffa066, 0xff8a30, 0xf59a80, 0xcb7f9f, 0x7f6bb8]),
    (17.5, [0x2b2d66, 0x7a5a98, 0xee8a6c, 0xf7e6bf, 0xb8607c, 0x714a8a, 0x3a3478]),
    (18.0, [0x1d1f4e, 0x4d4583, 0xb96b7c, 0xf7e6bf, 0x8a4a76, 0x4d3b7e, 0x292963]),
];
const NIGHT: f64 = 18.0;

/// What lies over the sky, its middle, the horizon and the hills in each weather, and what that becomes after sunset.
const COVER: [Rgb; 6] = [0xa3b4c9, 0xcbd5e1, 0xe8ecf1, 0xcdd6e0, 0xb4c1cf, 0x9babbd];
const WET: [Rgb; 6] = [0x8c9fb7, 0xb4c3d4, 0xdae2ea, 0xb7c5d4, 0x9dafc2, 0x8296ad];
const MIST: [Rgb; 6] = [0xb9c6d2, 0xd9e1e8, 0xeef2f5, 0xdbe3ea, 0xc9d4dd, 0xb5c3cf];
const WHITE: [Rgb; 6] = [0xadc1d9, 0xd6e2ee, 0xf2f6fa, 0xeef3f8, 0xdfe8f1, 0xc9d7e5];
const STORM: [Rgb; 6] = [0x232a47, 0x434d6d, 0x7e88a7, 0x5a6485, 0x424b6b, 0x323956];
const LATE: [Rgb; 6] = [0x1c2046, 0x3c3560, 0x8a6a86, 0x5b4a78, 0x41386a, 0x2a2856];
/// And in the dark look of the app.
const DARK: [Rgb; 6] = [0x0b0c24, 0x0f1030, 0x1a1436, 0x1a1436, 0x15143a, 0x0f1030];
const DARKER: [f64; 6] = [1.0, 0.92, 0.66, 0.8, 0.9, 0.95];

pub fn part(value: f64, from: f64, till: f64) -> f64 {
    ((value - from) / (till - from)).clamp(0.0, 1.0)
}

/// The same with a soft beginning and a soft end.
pub fn soft(value: f64, from: f64, till: f64) -> f64 {
    let k = part(value, from, till);
    k * k * (3.0 - 2.0 * k)
}

pub fn mix(from: Rgb, to: Rgb, k: f64) -> Rgb {
    let one = |shift: u32| {
        let (a, b) = (f64::from(from >> shift & 255), f64::from(to >> shift & 255));
        ((a + (b - a) * k.clamp(0.0, 1.0)).round() as u32) << shift
    };
    one(16) | one(8) | one(0)
}

/// How bright a colour is to the eye, from 0 to 1.
pub fn bright(color: Rgb) -> f64 {
    let one = |shift: u32| {
        let value = f64::from(color >> shift & 255) / 255.0;
        if value <= 0.04 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * one(16) + 0.7152 * one(8) + 0.0722 * one(0)
}

/// When the sun is up, in seconds of the same clock as every other time here. Where nobody knows it, the day goes from seven to seven.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sun {
    pub up: u32,
    pub down: u32,
}

impl Sun {
    /// The hour of `LIGHT` that a moment looks like, and how far the night before it is over, from 0 to 1.
    fn hour(self, time: u32) -> (f64, f64) {
        let hours = |from: u32| (f64::from(time) - f64::from(from)) / 3_600.0;
        let (risen, left) = (hours(self.up), -hours(self.down));
        let long = (f64::from(self.down) - f64::from(self.up)).max(3_600.0) / 3_600.0;
        // A short day in winter has all of it too, only faster.
        let (morning, day, evening, golden) = ((0.16 * long).min(1.5), (0.34 * long).min(3.0), (0.28 * long).min(2.6), (0.06 * long).min(0.55));
        if risen < 0.0 {
            return (LIGHT[0].0, soft(risen, -1.1, 0.0));
        }
        let knots = [(0.0, 8.0), (morning, 9.5), (day, 11.0), (long / 2.0, 13.0), (long - evening, 15.0), (long - golden, 16.7), (long + 0.25, 17.5), (long + 0.75, NIGHT)];
        let at = long - left;
        let n = knots.iter().rposition(|knot| knot.0 <= at).unwrap_or(0);
        (knots.get(n + 1).map_or(NIGHT, |next| knots[n].1 + (next.1 - knots[n].1) * part(at, knots[n].0, next.0)), 1.0)
    }
}

/// Everything that the brief paints with, at one moment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sky {
    pub top: Rgb,
    pub mid: Rgb,
    pub low: Rgb,
    pub far: Rgb,
    pub near: Rgb,
    pub close: Rgb,
    pub sun: Rgb,
    /// The sky is so dark that words on it have to be light.
    pub is_pale: bool,
    /// From 0 to 1: how far the evening is, how much of the sun is the moon already, how much the weather hides of it, and how dark it is behind the glass.
    pub dusk: f64,
    pub moon: f64,
    pub veiled: f64,
    pub gloom: f64,
    /// How well the stars, the light clouds of a fine day and the heavy ones can be seen.
    pub stars: f64,
    pub clouds: f64,
    pub bank: f64,
    pub cloud: Rgb,
    pub cloud_dark: Rgb,
    pub cloud_lit: Rgb,
    pub air: Air,
    pub is_dark: bool,
}

impl Sky {
    pub fn at(time: u32, sun: Sun, air: Air, dark: bool) -> Self {
        let (hour, dawn) = sun.hour(time);
        let day = Self::of(hour, air, dark);
        if dawn >= 1.0 { day } else { Self::of(NIGHT, air, dark).towards(day, dawn) }
    }

    fn towards(self, to: Self, k: f64) -> Self {
        let go = |a: f64, b: f64| a + (b - a) * k;
        let mut now = Self {
            top: mix(self.top, to.top, k), mid: mix(self.mid, to.mid, k), low: mix(self.low, to.low, k), far: mix(self.far, to.far, k), near: mix(self.near, to.near, k), close: mix(self.close, to.close, k),
            sun: mix(self.sun, to.sun, k), dusk: go(self.dusk, to.dusk), moon: go(self.moon, to.moon), gloom: go(self.gloom, to.gloom), stars: go(self.stars, to.stars), clouds: go(self.clouds, to.clouds),
            cloud: mix(self.cloud, to.cloud, k), cloud_dark: mix(self.cloud_dark, to.cloud_dark, k), cloud_lit: mix(self.cloud_lit, to.cloud_lit, k), ..self
        };
        now.is_pale = is_pale(now.top, now.mid);
        now
    }

    fn of(hour: f64, air: Air, dark: bool) -> Self {
        let n = LIGHT.iter().rposition(|row| row.0 <= hour).unwrap_or(0).min(LIGHT.len() - 2);
        let k = part(hour, LIGHT[n].0, LIGHT[n + 1].0);
        let light: [Rgb; 7] = std::array::from_fn(|one| mix(LIGHT[n].1[one], LIGHT[n + 1].1[one], k));
        let (dusk, moon) = (soft(hour, 16.5, 17.5), soft(hour, 16.9, 17.5));
        let mut hues = [light[0], light[1], light[2], light[4], light[5], light[6]];
        for (veil, much) in [(COVER, air.cloud.powf(1.35) * 0.92), (WET, air.rain * 0.85), (MIST, air.fog * 0.85), (WHITE, air.snow * 0.92), (STORM, air.thunder * 0.96)] {
            for (one, hue) in hues.iter_mut().enumerate() {
                *hue = mix(*hue, mix(veil[one], LATE[one], dusk * 0.8), much);
            }
        }
        if dark {
            let much = 0.72 - 0.4 * soft(hour, 16.4, 17.5) - 0.22 * air.thunder;
            for (one, hue) in hues.iter_mut().enumerate() {
                *hue = mix(*hue, DARK[one], much * DARKER[one]);
            }
        }
        let [top, mid, low, far, near, close] = hues;
        let veiled = (air.cloud * 0.8).max(air.fog * 0.9).max(air.thunder);
        let is_pale = is_pale(top, mid);
        Self {
            top, mid, low, far, near, close, is_pale, dusk, moon, veiled, air, is_dark: dark,
            sun: mix(light[3], if air.thunder > 0.5 { 0xe9e6f0 } else { 0xfff3df }, veiled * 0.62),
            gloom: 1.0 - part(bright(mid), 0.12, 0.5),
            stars: if is_pale { soft(hour, if dark { 7.0 } else { 17.0 }, 17.6) * (1.0 - air.cloud.max(air.fog)) } else { 0.0 },
            clouds: (0.8 - moon * 0.45) * (1.0 - part(air.cloud, 0.4, 0.8)),
            bank: part(air.cloud, 0.2, 0.9),
            cloud: mix(mid, 0xffffff, if dark { 0.16 } else { 0.72 - dusk * 0.5 }),
            cloud_dark: mix(mix(top, mid, 0.35), if air.thunder > 0.3 { 0x141a33 } else if dark { 0x0d1030 } else { 0x6f8098 }, 0.34),
            cloud_lit: mix(mid, 0xffffff, if dark { 0.1 } else if air.thunder > 0.3 { 0.14 } else { 0.62 - dusk * 0.4 }),
        }
    }

    /// The colour of words on it.
    pub fn ink(&self) -> Rgb {
        if self.is_pale { 0xffffff } else { 0x2a1a12 }
    }

    /// The light around the sun, from its middle out: how far, which colour and how strong.
    pub fn glow(&self) -> [(f64, Rgb, f64); 5] {
        let (moon, veiled) = (self.moon, self.veiled);
        [
            (0.0, mix(self.sun, 0xffffff, 0.25), (0.62 - moon * 0.24) * (1.0 - veiled * 0.5)), (0.16, self.sun, (0.36 - moon * 0.16) * (1.0 - veiled * 0.62)),
            (0.38, self.sun, (0.16 - moon * 0.07) * (1.0 - veiled * 0.75)), (0.66, self.sun, 0.05 * (1.0 - veiled)), (1.0, self.sun, 0.0),
        ]
    }

    /// The colours of its disc, from the top left to the bottom right.
    pub fn disc(&self) -> [(f64, Rgb); 3] {
        let is_moon = self.moon > 0.5;
        [
            (0.08, mix(self.sun, if is_moon || self.veiled > 0.6 { 0xffffff } else { 0xffd568 }, 0.8)), (0.46, mix(self.sun, 0xffb23e, 0.3 * (1.0 - self.moon))),
            (1.0, mix(self.sun, if is_moon { 0xd9b8a6 } else { 0xff5c1a }, 0.72 * (1.0 - self.veiled * 0.6))),
        ]
    }

    /// How dense the glass is. It gets denser as the sky behind it gets darker, so that its words stay easy to read.
    pub fn glass(&self) -> f64 {
        if self.is_dark { 0.5 } else { 0.66 + 0.22 * self.dusk.max(self.gloom) }
    }
}

fn is_pale(top: Rgb, mid: Rgb) -> bool {
    bright(mix(top, mid, 0.5)) < 0.2
}

/// The way of the sun over the day of the person, from the first hour of it to the last, in points from the top left of its ground.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Way {
    pub from: u32,
    pub till: u32,
    pub left: f64,
    pub wide: f64,
    /// Where it begins and ends, and how far it rises over that.
    pub foot: f64,
    pub high: f64,
}

impl Way {
    pub fn share(&self, time: u32) -> f64 {
        part(f64::from(time), f64::from(self.from), f64::from(self.till.max(self.from + 1)))
    }

    pub fn at(&self, time: u32) -> (f64, f64) {
        self.point(self.share(time))
    }

    pub fn point(&self, share: f64) -> (f64, f64) {
        (self.left + self.wide * share, self.foot - self.high * (PI * share).sin())
    }

    /// The moment for a place along it.
    pub fn time(&self, x: f64) -> u32 {
        let share = part(x, self.left, self.left + self.wide.max(1.0));
        self.from + (f64::from(self.till.saturating_sub(self.from)) * share).round() as u32
    }

    /// The points between two shares of it, close enough to look like a curve.
    pub fn line(&self, from: f64, till: f64) -> Vec<(f64, f64)> {
        (0..=64).map(|n| self.point(from + (till - from) * f64::from(n) / 64.0)).collect()
    }
}

/// The place of the words under each stop, for those that have room: the x where they begin, or nothing. The one at `first` always has some.
pub fn places(stops: &[(f64, f64)], first: Option<usize>, left: f64, right: f64) -> Vec<Option<f64>> {
    let mut taken: Vec<(f64, f64)> = vec![];
    let mut all = vec![None; stops.len()];
    for n in first.into_iter().chain((0..stops.len()).filter(|n| Some(*n) != first)) {
        let (x, wide) = stops[n];
        let at = (x - 14.0).min(right - wide).max(left);
        if taken.iter().all(|(from, till)| at + wide + 4.0 <= *from || at >= *till + 4.0) {
            taken.push((at, at + wide));
            all[n] = Some(at);
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn air([cloud, rain, wind, thunder, fog, snow]: [f64; 6]) -> Air {
        Air { cloud, rain, wind, thunder, fog, snow }
    }

    /// The colours that the drawing of this page had, which the person has seen and liked.
    #[test]
    fn has_the_colours_of_the_drawing() {
        let all = [
            (9.533, [0.12, 0.0, 0.1, 0.0, 0.0, 0.0], false, [0xcad5ef, 0xfae3cd, 0xfec396, 0xfcc4a4, 0xf3b7aa, 0xcfb2d2, 0xf68d2a], false),
            (14.5, [1.0, 0.9, 0.6, 1.0, 0.0, 0.0], false, [0x272f4c, 0x485271, 0x828caa, 0x5e6888, 0x464f6f, 0x353d5a, 0xf1d2a6], true),
            (17.55, [0.16, 0.0, 0.05, 0.0, 0.0, 0.0], false, [0x2b2d64, 0x735894, 0xe38771, 0xae5f7c, 0x6b4988, 0x393475, 0xf8e7c2], true),
            (12.0, [0.86, 0.0, 0.2, 0.0, 0.0, 0.0], true, [0x343c55, 0x4e546e, 0x888698, 0x68687f, 0x4e5272, 0x3a4260, 0xffca73], true),
            (10.0, [0.8, 0.0, 0.1, 0.0, 0.1, 1.0], false, [0xadc1d9, 0xd6e1ed, 0xf2f5f8, 0xedf1f5, 0xdde5ee, 0xc6d4e3, 0xfbb76b], false),
            (17.2, [0.92, 1.0, 0.3, 0.0, 0.1, 0.0], true, [0x303654, 0x4b4b6b, 0x85768c, 0x615a7b, 0x494970, 0x363a5e, 0xfcd9b0], true),
        ];
        for (hour, weather, dark, hues, is_pale) in all {
            let sky = Sky::of(hour, air(weather), dark);
            assert_eq!([sky.top, sky.mid, sky.low, sky.far, sky.near, sky.close, sky.sun].map(|one| format!("{one:06x}")), hues.map(|one| format!("{one:06x}")), "at {hour}");
            assert_eq!(sky.is_pale, is_pale, "at {hour}");
        }
    }

    #[test]
    fn follows_the_real_sun() {
        let day = 1_798_300_800;
        let at = |hour: f64| day + (hour * 3_600.0) as u32;
        // Summer in the south, and a short day in the north.
        for (up, down) in [(5.9, 20.7), (9.0, 15.4), (3.0, 23.5)] {
            let sun = Sun { up: at(up), down: at(down) };
            let mut before = None;
            for minute in 0..24 * 60 {
                let sky = Sky::at(day + minute * 60, sun, Air::default(), false);
                // Nothing jumps from one minute to the next.
                if let Some(old) = before.replace(sky) {
                    let old: Sky = old;
                    for (a, b) in [(old.top, sky.top), (old.mid, sky.mid), (old.low, sky.low), (old.close, sky.close), (old.sun, sky.sun)] {
                        let far = [16, 8, 0].map(|shift| (a >> shift & 255).abs_diff(b >> shift & 255)).into_iter().max().unwrap();
                        assert!(far <= 8, "{a:06x} to {b:06x} at {minute} with the sun from {up} to {down}");
                    }
                }
            }
            let look = |hour: f64| Sky::at(at(hour), sun, Air::default(), false);
            assert!(look(0.0).is_pale || up < 3.5);
            assert!(!look((up + down) / 2.0).is_pale && look((up + down) / 2.0).moon < 0.01);
            assert!(look(down + 0.8).is_pale && look(down + 0.8).moon > 0.99);
        }
        // The drawing had its sun up at eight, and looks the same with a sun like that.
        let sun = Sun { up: at(8.0), down: at(17.25) };
        assert!((sun.hour(at(9.533)).0 - 9.6).abs() < 0.15 && (sun.hour(at(17.5)).0 - 17.5).abs() < 0.01);
    }

    #[test]
    fn walks_over_the_day() {
        let way = Way { from: 1_000, till: 37_000, left: 40.0, wide: 1_000.0, foot: 372.0, high: 118.0 };
        assert_eq!(way.at(1_000), (40.0, 372.0));
        assert_eq!(way.at(19_000), (540.0, 254.0));
        assert_eq!((way.at(0).0, way.at(99_000).0), (40.0, 1_040.0));
        assert_eq!((way.time(540.0), way.time(-5.0), way.time(9_999.0)), (19_000, 1_000, 37_000));
        assert_eq!(way.line(0.0, 1.0).len(), 65);
        assert!(Way::default().at(5).0.is_finite());
    }

    #[test]
    fn words_do_not_lie_on_each_other() {
        let stops = [(100.0, 120.0), (150.0, 120.0), (300.0, 120.0), (990.0, 120.0)];
        assert_eq!(places(&stops, None, 0.0, 1_000.0), [Some(86.0), None, Some(286.0), Some(880.0)]);
        assert_eq!(places(&stops, Some(1), 0.0, 1_000.0), [None, Some(136.0), Some(286.0), Some(880.0)]);
    }
}
