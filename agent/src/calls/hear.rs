//! From the sound of a call to pieces of speech: one rate for both sides, a cut where nobody speaks, and the file that both sides go into. Nothing here knows of macOS.
use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Seek, SeekFrom, Write};
use std::path::Path;

/// What the model for speech wants, in samples for each second.
pub const RATE: usize = 16_000;
/// The sound is looked at in steps of 20 ms.
const STEP: usize = RATE / 50;
/// So many quiet steps end a piece, and so many loud ones are no knock on the table.
const QUIET: usize = 30;
const LOUD: usize = 6;
/// The model takes 15 seconds at once. A piece that gets that long is cut at its quietest moment, which is looked for in its last seconds.
const MOST: usize = 14 * 50;
const LOOK: usize = 4 * 50;
/// In a hurry a piece is cut from this length on, and so many quiet steps are a pause.
const LEAST: usize = 2 * 50;
const PAUSES: usize = 10;
/// So much from before the first loud step belongs to the word that begins there.
const BEFORE: usize = 12;
/// What is not louder than this is nobody who speaks.
const FLOOR: f32 = 0.0025;

/// Brings sound to `RATE`, without what would fold over into speech.
pub struct Rate {
    step: f64,
    /// Where the next sample is taken, counted from the first one in `held`.
    at: f64,
    held: Vec<f32>,
    reach: f64,
    cut: f64,
}

impl Rate {
    pub fn new(from: f64) -> Self {
        let step = from / RATE as f64;
        // Below half of the lower rate, with a little room for the slope.
        let cut = (1.0 / step.max(1.0)) * 0.94;
        let reach = 12.0 / cut;
        Self { step, at: reach, held: vec![0.0; reach as usize + 1], reach, cut }
    }

    pub fn take(&mut self, new: &[f32], out: &mut Vec<f32>) {
        self.held.extend_from_slice(new);
        while self.at + self.reach + 1.0 < self.held.len() as f64 {
            let (first, last) = ((self.at - self.reach).ceil().max(0.0) as usize, (self.at + self.reach).floor() as usize);
            let mut sum = 0.0;
            for (n, sample) in self.held[first..=last].iter().enumerate() {
                let away = (first + n) as f64 - self.at;
                let wave = std::f64::consts::PI * away * self.cut;
                let share = if wave.abs() < 1e-9 { 1.0 } else { wave.sin() / wave };
                let window = 0.5 + 0.5 * (std::f64::consts::PI * away / self.reach).cos();
                sum += f64::from(*sample) * share * window * self.cut;
            }
            out.push(sum as f32);
            self.at += self.step;
        }
        let over = ((self.at - self.reach).floor().max(0.0) as usize).min(self.held.len());
        self.held.drain(..over);
        self.at -= over as f64;
    }
}

/// Rates that devices have. What is counted comes close to one of them, or it says nothing.
const RATES: [f64; 13] = [8_000.0, 11_025.0, 12_000.0, 16_000.0, 22_050.0, 24_000.0, 32_000.0, 44_100.0, 48_000.0, 88_200.0, 96_000.0, 176_400.0, 192_000.0];

/// Counts whether a device gives as many samples in a second as it says. A headset gives fewer once it also has to listen, and macOS may go on to name the old number. Speech then comes out too fast, and as
/// other words.
pub struct Pace {
    says: f64,
    count: usize,
    seconds: f64,
    /// What the last few seconds came to, if that was another rate.
    seen: Option<f64>,
}

impl Pace {
    /// It counts for so long before it says anything, and has to come to the same twice.
    const LONG: f64 = 3.0;

    pub fn new(says: f64) -> Self {
        Self { says, count: 0, seconds: 0.0, seen: None }
    }

    /// So many samples came in so many seconds. Gives the true rate once it is clear that it is another one.
    pub fn take(&mut self, count: usize, seconds: f64) -> Option<f64> {
        (self.count, self.seconds) = (self.count + count, self.seconds + seconds);
        if self.seconds < Self::LONG {
            return None;
        }
        let (rate, is_whole) = (self.count as f64 / self.seconds, self.seconds < 2.0 * Self::LONG);
        (self.count, self.seconds) = (0, 0.0);
        let is_near = |one: f64| (rate / one - 1.0).abs() < 0.035;
        let found = RATES.into_iter().filter(|one| is_near(*one)).min_by(|one, two| (rate - one).abs().total_cmp(&(rate - two).abs()));
        let found = found.filter(|one| is_whole && !is_near(self.says) && *one != self.says);
        let is_sure = found.is_some() && self.seen == found;
        self.seen = found;
        if is_sure { *self = Self::new(found?); Some(self.says) } else { None }
    }
}

/// Without headphones the microphone hears the others from the loudspeakers. This leaves that out of what goes to the model for speech, which would read it as words of the person, and often as wrong ones.
///
/// It learns how loud the others arrive in the microphone. While they speak, what is not clearly louder than that is them.
#[derive(Default)]
pub struct Echo {
    mine: VecDeque<f32>,
    theirs: Vec<f32>,
    /// How loud the others were in each step from the beginning, and how loud the microphone was lately.
    far: Vec<f32>,
    near: VecDeque<f32>,
    /// How many steps of the microphone are through.
    done: usize,
    /// How loud the others arrive, as a part of how loud they are.
    share: f32,
    /// So many steps the person speaks for sure.
    speaks: usize,
}

impl Echo {
    /// A sound arrives up to so many steps later, and both sides are not laid beside each other more exactly than this.
    const LATE: usize = 20;
    const EARLY: usize = 6;
    /// Loudness is taken over so many steps, because single sounds go up and down.
    const OVER: usize = 10;
    const LOUD: f32 = 4.0 * FLOOR;
    const MORE: f32 = 4.0;

    /// Takes what is new on both sides. Gives as much of the microphone as can be judged, in the same order and with nothing missing, so that times stay true.
    pub fn take(&mut self, mine: &[f32], theirs: &[f32]) -> Vec<f32> {
        self.mine.extend(mine);
        self.theirs.extend_from_slice(theirs);
        let whole = self.theirs.len() / STEP * STEP;
        self.far.extend(self.theirs[..whole].chunks(STEP).map(level));
        self.theirs.drain(..whole);
        self.give(true)
    }

    /// The call rests, so nothing more of the others comes for what is still here.
    pub fn rest(&mut self) -> Vec<f32> {
        self.give(false)
    }

    /// The call is over.
    pub fn end(&mut self) -> Vec<f32> {
        let mut all = self.give(false);
        all.extend(self.mine.drain(..));
        all
    }

    fn give(&mut self, waits: bool) -> Vec<f32> {
        let mut all = vec![];
        while self.mine.len() >= STEP && (!waits || self.far.len() > self.done + Self::EARLY) {
            let mut step: Vec<f32> = self.mine.drain(..STEP).collect();
            if self.is_echo(level(&step)) {
                step.fill(0.0);
            }
            all.append(&mut step);
            self.done += 1;
        }
        all
    }

    fn is_echo(&mut self, level: f32) -> bool {
        let mean = |all: &mut dyn Iterator<Item = &f32>, count: usize| (all.map(|one| one * one).sum::<f32>() / count.max(1) as f32).sqrt();
        self.near.push_back(level);
        if self.near.len() > Self::OVER {
            self.near.pop_front();
        }
        let near = mean(&mut self.near.iter(), self.near.len());
        let (from, till) = (self.done.saturating_sub(Self::LATE).min(self.far.len()), (self.done + Self::EARLY).min(self.far.len()));
        let far = self.far[from..till].windows(Self::OVER.min(till - from).max(1)).map(|some| mean(&mut some.iter(), some.len())).fold(0.0, f32::max);
        self.speaks = self.speaks.saturating_sub(1);
        if far < Self::LOUD {
            return false;
        }
        // Most of the time in which the others speak the person does not. So it settles where a third of it is quieter, which is them alone.
        let share = if self.share == 0.0 { 0.1 } else { self.share };
        let rises = near > share * far;
        self.share = (share * if rises { 1.02 } else { 1.0 / 1.04 }).clamp(0.001, 0.25);
        if level > Self::MORE * self.share * far {
            self.speaks = Self::OVER;
        }
        self.speaks == 0
    }
}

/// How loud this is.
pub fn level(sound: &[f32]) -> f32 {
    if sound.is_empty() { 0.0 } else { (sound.iter().map(|one| one * one).sum::<f32>() / sound.len() as f32).sqrt() }
}

/// How loud a call was, for a picture of it. However long it gets, it has no more than `MOST` steps: when there are too many, two become one.
#[derive(Default)]
pub struct Levels {
    all: Vec<f32>,
    /// The step that is being filled, and how many of the levels that come are in it.
    now: (f32, u32),
    /// So many times two have become one.
    halved: u32,
}

impl Levels {
    const MOST: usize = 240;

    pub fn add(&mut self, level: f32) {
        self.now = (self.now.0.max(level), self.now.1 + 1);
        if self.now.1 < 1 << self.halved {
            return;
        }
        self.all.push(std::mem::take(&mut self.now).0);
        if self.all.len() == Self::MOST {
            self.all = self.all.chunks(2).map(|two| two.iter().copied().fold(0.0, f32::max)).collect();
            self.halved += 1;
        }
    }

    /// The same for both sides of a call that is over.
    pub fn of(sides: &[Vec<f32>; 2]) -> Self {
        let (mut this, long) = (Self::default(), sides[0].len().max(sides[1].len()));
        for from in (0..long).step_by(RATE / 10) {
            let part = |side: &Vec<f32>| level(&side[from.min(side.len())..(from + RATE / 10).min(side.len())]);
            this.add(part(&sides[0]).max(part(&sides[1])));
        }
        this
    }

    /// Each as a part of 255. The ear hears quiet things louder than they are.
    pub fn told(&self) -> Vec<u8> {
        self.all.iter().map(|level| ((level.max(0.0).sqrt() * 2.2).min(1.0) * 255.0).round() as u8).collect()
    }
}

/// A piece in which somebody speaks, and with which sample it begins.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Piece {
    pub at: usize,
    pub sound: Vec<f32>,
}

/// Cuts one side of a call into pieces of speech.
#[derive(Default)]
pub struct Cut {
    /// What does not fill a step yet, and how many samples came before that.
    rest: Vec<f32>,
    done: usize,
    before: VecDeque<Vec<f32>>,
    piece: Piece,
    levels: Vec<f32>,
    loud: usize,
    quiet: usize,
    /// How loud it is while nobody speaks.
    noise: Option<f32>,
}

impl Cut {
    pub fn take(&mut self, new: &[f32], mut give: impl FnMut(Piece)) {
        self.rest.extend_from_slice(new);
        let mut all = std::mem::take(&mut self.rest);
        let whole = all.len() / STEP * STEP;
        self.rest = all.split_off(whole);
        for step in all.chunks(STEP) {
            self.step(step, &mut give);
            self.done += STEP;
        }
    }

    /// Somebody speaks right now, or has only just stopped.
    pub fn is_open(&self) -> bool {
        !self.piece.sound.is_empty()
    }

    /// Somebody wants to know what is being said right now, so what there is of a piece goes out before it is over. Where somebody pauses that is all of it, and otherwise it ends at a quiet moment, as in a long
    /// speech, and the word that is being spoken comes with the next piece.
    pub fn hurry(&mut self, mut give: impl FnMut(Piece)) {
        if self.loud < LOUD {
            return;
        }
        if self.quiet >= PAUSES {
            self.finish(&mut give);
        } else if self.levels.len() >= LEAST {
            self.split(&mut give);
        }
    }

    /// The call is over, or it rests: what there is goes out.
    pub fn end(&mut self, mut give: impl FnMut(Piece)) {
        self.finish(&mut give);
        self.done += self.rest.len();
        self.rest.clear();
        self.before.clear();
    }

    fn step(&mut self, step: &[f32], give: &mut impl FnMut(Piece)) {
        let level = level(step);
        // The noise sinks at once and rises slowly, so that a long speech does not count as noise.
        let noise = match self.noise { Some(noise) if level > noise => noise + (level - noise) * 0.002, Some(noise) => noise + (level - noise) * 0.2, None => level.min(FLOOR) };
        self.noise = Some(noise);
        let is_loud = level > (noise * 3.0).clamp(FLOOR, 0.02);
        if self.piece.sound.is_empty() {
            if !is_loud {
                self.before.push_back(step.to_vec());
                if self.before.len() > BEFORE {
                    self.before.pop_front();
                }
                return;
            }
            self.piece.at = self.done - self.before.len() * STEP;
            for old in self.before.drain(..) {
                self.levels.push(self::level(&old));
                self.piece.sound.extend(old);
            }
            (self.loud, self.quiet) = (0, 0);
        }
        self.piece.sound.extend_from_slice(step);
        self.levels.push(level);
        if is_loud {
            self.loud += 1;
            self.quiet = 0;
        } else {
            self.quiet += 1;
        }
        if self.quiet >= QUIET {
            self.finish(give);
        } else if self.levels.len() >= MOST {
            self.split(give);
        }
    }

    fn finish(&mut self, give: &mut impl FnMut(Piece)) {
        let piece = std::mem::take(&mut self.piece);
        self.levels.clear();
        if self.loud >= LOUD && !piece.sound.is_empty() {
            give(piece);
        }
    }

    /// Somebody speaks on and on. The piece ends where it is quietest, and the next one begins there.
    fn split(&mut self, give: &mut impl FnMut(Piece)) {
        let from = self.levels.len().saturating_sub(LOOK).max(LEAST / 2);
        // A pause is a few steps long, and one quiet step can be within a word.
        let calm = |n: usize| self.levels[n - 2..=n + 2].iter().sum::<f32>();
        let at = (from..self.levels.len() - 3).min_by(|one, two| calm(*one).total_cmp(&calm(*two))).unwrap_or(from);
        let sound = self.piece.sound.split_off(at * STEP);
        let next = Piece { at: self.piece.at + at * STEP, sound };
        let done = std::mem::replace(&mut self.piece, next);
        self.levels.drain(..at);
        self.loud = LOUD;
        give(done);
    }
}

/// Puts both sides of a call into one file while it goes on: the person on the left and the others on the right. What is written can be used even if the app ends in the middle.
pub struct Tape {
    file: File,
    /// What one side has more than the other.
    sides: [VecDeque<f32>; 2],
    pairs: u32,
    told: u32,
}

/// The first bytes of the file, for so many pairs of samples.
fn head(pairs: u32) -> [u8; 44] {
    let (size, rate) = (pairs.saturating_mul(4), RATE as u32);
    let mut all = [0; 44];
    let parts: [(usize, &[u8]); 13] = [
        (0, b"RIFF"), (4, &size.saturating_add(36).to_le_bytes()), (8, b"WAVE"), (12, b"fmt "), (16, &16u32.to_le_bytes()), (20, &1u16.to_le_bytes()), (22, &2u16.to_le_bytes()), (24, &rate.to_le_bytes()), (28, &(rate * 4).to_le_bytes()),
        (32, &4u16.to_le_bytes()), (34, &16u16.to_le_bytes()), (36, b"data"), (40, &size.to_le_bytes()),
    ];
    for (at, part) in parts {
        all[at..at + part.len()].copy_from_slice(part);
    }
    all
}

impl Tape {
    pub fn new(path: &Path) -> io::Result<Self> {
        let mut file = File::create(path)?;
        file.write_all(&head(0))?;
        Ok(Self { file, sides: Default::default(), pairs: 0, told: 0 })
    }

    pub fn take(&mut self, mine: &[f32], theirs: &[f32]) -> io::Result<()> {
        self.sides[0].extend(mine);
        self.sides[1].extend(theirs);
        let count = self.sides[0].len().min(self.sides[1].len());
        self.write(count)
    }

    fn write(&mut self, count: usize) -> io::Result<()> {
        let mut bytes = Vec::with_capacity(count * 4);
        for _ in 0..count {
            for side in &mut self.sides {
                let sample = side.pop_front().unwrap_or(0.0);
                bytes.extend_from_slice(&((sample.clamp(-1.0, 1.0) * 32_767.0) as i16).to_le_bytes());
            }
        }
        self.file.write_all(&bytes)?;
        self.pairs += count as u32;
        // Every ten seconds the head says how much there is.
        if self.pairs - self.told >= 10 * RATE as u32 { self.tell() } else { Ok(()) }
    }

    fn tell(&mut self) -> io::Result<()> {
        self.told = self.pairs;
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&head(self.pairs))?;
        self.file.seek(SeekFrom::End(0))?;
        Ok(())
    }

    /// Writes what is left, with nothing on the side that has less. Gives how many seconds there are.
    pub fn end(mut self) -> io::Result<f32> {
        let count = self.sides[0].len().max(self.sides[1].len());
        self.write(count)?;
        self.tell()?;
        self.file.sync_all()?;
        Ok(self.pairs as f32 / RATE as f32)
    }
}

/// Puts the head of a file right that nobody finished. Gives how many seconds there are.
pub fn mend(path: &Path) -> io::Result<f32> {
    let mut file = File::options().read(true).write(true).open(path)?;
    let pairs = u32::try_from(file.metadata()?.len().saturating_sub(44) / 4).unwrap_or(u32::MAX);
    file.seek(SeekFrom::Start(0))?;
    file.write_all(&head(pairs))?;
    Ok(pairs as f32 / RATE as f32)
}

/// Both sides of a call from a file of 16-bit samples in two channels. Other programs put more in front of these than `Tape` does.
pub fn read(path: &Path) -> io::Result<[Vec<f32>; 2]> {
    let (bytes, wrong) = (std::fs::read(path)?, || io::Error::new(io::ErrorKind::InvalidData, "This is no sound of a call."));
    if bytes.get(..4) != Some(b"RIFF") {
        return Err(wrong());
    }
    let mut at = 12;
    while let Some(head) = bytes.get(at..at + 8) {
        let size = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
        if &head[..4] == b"data" {
            let samples = &bytes[at + 8..bytes.len().min((at + 8).saturating_add(size))];
            let side = |n: usize| samples.chunks_exact(4).map(|pair| f32::from(i16::from_le_bytes([pair[n], pair[n + 1]])) / 32_768.0).collect();
            return Ok([side(0), side(2)]);
        }
        // A part with an odd size is followed by a byte that counts for nothing.
        at = at.saturating_add(8 + size + size % 2);
    }
    Err(wrong())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(count: usize, rate: f64, pitch: f64, loud: f32) -> Vec<f32> {
        (0..count).map(|n| (n as f64 / rate * pitch * std::f64::consts::TAU).sin() as f32 * loud).collect()
    }

    fn cut(sound: &[f32]) -> Vec<Piece> {
        let (mut cut, mut all) = (Cut::default(), vec![]);
        // It comes in pieces of any size.
        sound.chunks(777).for_each(|some| cut.take(some, |piece| all.push(piece)));
        cut.end(|piece| all.push(piece));
        all
    }

    #[test]
    fn brings_sound_to_one_rate() {
        for from in [44_100.0, 48_000.0, 16_000.0, 24_000.0, 96_000.0] {
            let (mut rate, mut out) = (Rate::new(from), vec![]);
            tone(from as usize, from, 440.0, 0.5).chunks(511).for_each(|some| rate.take(some, &mut out));
            assert!((RATE - 80..=RATE).contains(&out.len()), "{from}: {}", out.len());
            let middle = &out[2_000..14_000];
            assert!((level(middle) - 0.3535).abs() < 0.01, "{from}: {}", level(middle));
            let crossings = middle.windows(2).filter(|two| two[0] < 0.0 && two[1] >= 0.0).count();
            assert!((328..=332).contains(&crossings), "{from}: {crossings}");
        }
        // What is too high for the lower rate goes, and does not come back as something else.
        let (mut rate, mut out) = (Rate::new(48_000.0), vec![]);
        rate.take(&tone(48_000, 48_000.0, 11_000.0, 0.5), &mut out);
        assert!(level(&out[1_000..15_000]) < 0.005);
    }

    #[test]
    fn cuts_where_nobody_speaks() {
        let quiet = |seconds: f64| tone((seconds * 16_000.0) as usize, 16_000.0, 90.0, 0.0008);
        let speech = |seconds: f64| tone((seconds * 16_000.0) as usize, 16_000.0, 300.0, 0.1);
        let sound = [quiet(1.0), speech(2.0), quiet(0.3), speech(1.0), quiet(2.0), speech(0.06), quiet(1.0), speech(0.5)].concat();
        let all = cut(&sound);
        assert_eq!(all.len(), 2, "a short pause is none, and a knock is nobody");
        let begins = |piece: &Piece| piece.at as f32 / RATE as f32;
        assert!((begins(&all[0]) - 0.76).abs() < 0.03 && (all[0].sound.len() as f32 / RATE as f32 - 4.14).abs() < 0.05, "{} {}", begins(&all[0]), all[0].sound.len());
        assert!((begins(&all[1]) - 7.12).abs() < 0.03, "{}", begins(&all[1]));
        assert_eq!(all[1].sound[..], sound[all[1].at..all[1].at + all[1].sound.len()], "it is the sound from there");
        assert!(cut(&vec![0.0; 160_000]).is_empty());
    }

    #[test]
    fn a_long_speech_is_cut_at_a_pause() {
        let mut sound = tone(40 * RATE, 16_000.0, 300.0, 0.1);
        sound[12 * RATE..12 * RATE + 3_200].fill(0.0);
        let all = cut(&sound);
        assert!(all.iter().all(|piece| piece.sound.len() <= 14 * RATE) && all.len() >= 3);
        assert!((12 * RATE..12 * RATE + 3_200).contains(&all[1].at), "{}", all[1].at);
        assert!(all.windows(2).all(|two| two[0].at + two[0].sound.len() == two[1].at), "nothing is lost");
    }

    #[test]
    fn in_a_hurry_a_piece_ends_early_and_nothing_is_lost() {
        let mut sound = tone(12 * RATE, 16_000.0, 300.0, 0.1);
        sound[4 * RATE..4 * RATE + 3_200].fill(0.0);
        let (mut cut, mut all) = (Cut::default(), vec![]);
        cut.take(&sound[..5 * RATE], |piece| all.push(piece));
        assert!(all.is_empty(), "somebody still speaks");
        cut.hurry(|piece| all.push(piece));
        assert!(all.len() == 1 && (4 * RATE..4 * RATE + 3_200).contains(&all[0].sound.len()), "{}", all[0].sound.len());
        // Asked again right away there is too little for another one.
        cut.hurry(|piece| all.push(piece));
        assert_eq!(all.len(), 1);
        cut.take(&sound[5 * RATE..], |piece| all.push(piece));
        cut.end(|piece| all.push(piece));
        assert!(all.windows(2).all(|two| two[0].at + two[0].sound.len() == two[1].at));
        assert_eq!(all.iter().flat_map(|piece| piece.sound.clone()).collect::<Vec<_>>(), sound);
        // In a pause all of it goes, and where nobody speaks there is nothing.
        let (mut cut, mut all) = (Cut::default(), vec![]);
        cut.hurry(|piece| all.push(piece));
        cut.take(&[tone(RATE, 16_000.0, 300.0, 0.1), vec![0.0; RATE / 2]].concat(), |piece| all.push(piece));
        cut.hurry(|piece| all.push(piece));
        assert!(all.len() == 1 && all[0].sound.len() == RATE * 3 / 2);
        cut.take(&vec![0.0; RATE], |piece| all.push(piece));
        cut.hurry(|piece| all.push(piece));
        assert_eq!(all.len(), 1);
    }

    #[test]
    fn hears_that_a_headset_gives_fewer_samples() {
        let run = |says: f64, real: f64, seconds: usize| {
            let mut pace = Pace::new(says);
            // The device hands over 512 at once, and nobody looks at the same distance twice.
            let (mut given, mut last) = (0, 0.0);
            (0..seconds * 10).find_map(|n| {
                let at = n as f64 * 0.1 + (n * 7 % 5) as f64 * 0.004;
                let there = (at * real / 512.0) as usize * 512;
                let found = pace.take(there - given, at - last);
                (given, last) = (there, at);
                found
            })
        };
        assert_eq!((run(48_000.0, 24_000.0, 9), run(48_000.0, 16_000.0, 9), run(44_100.0, 48_000.0, 9), run(48_000.0, 44_100.0, 9)), (Some(24_000.0), Some(16_000.0), Some(48_000.0), Some(44_100.0)));
        assert!([44_100.0, 48_000.0, 24_000.0].iter().all(|rate| run(*rate, *rate, 60).is_none()));
        // A Mac that slept, or a device that gives nothing, says nothing about the rate.
        let mut pace = Pace::new(48_000.0);
        assert!((0..20).all(|_| pace.take(0, 1.0).is_none() && pace.take(480_000, 20.0).is_none()));
    }

    /// Something like speech: syllables that swell and sink, with pauses between them.
    fn speech(from: f64, till: f64, seconds: f64, pitch: f64, loud: f32) -> Vec<f32> {
        (0..(seconds * RATE as f64) as usize).map(|n| {
            let at = n as f64 / RATE as f64;
            let swells = ((at * 3.1 * std::f64::consts::PI).sin().abs() * (0.6 + 0.4 * (at * 1.3).sin())) as f32;
            if (from..till).contains(&at) { (at * pitch * std::f64::consts::TAU).sin() as f32 * loud * swells } else { 0.0 }
        }).collect()
    }

    #[test]
    fn leaves_out_the_others_from_the_loudspeakers() {
        let mix = |all: &[Vec<f32>]| -> Vec<f32> { (0..all[0].len()).map(|n| all.iter().map(|one| one[n]).sum()).collect() };
        let theirs = mix(&[speech(1.0, 20.0, 40.0, 310.0, 0.2), speech(28.0, 36.0, 40.0, 310.0, 0.2)]);
        let noise = tone(40 * RATE, 16_000.0, 90.0, 0.0008);
        // The person answers, and later says something while the others go on.
        let own = mix(&[speech(21.0, 27.0, 40.0, 200.0, 0.15), speech(31.0, 33.0, 40.0, 200.0, 0.25)]);
        for (share, late) in [(0.3, 0.06), (0.1, 0.25), (0.0, 0.0)] {
            let late = (late * RATE as f64) as usize;
            let echo: Vec<f32> = (0..theirs.len()).map(|n| if n < late { 0.0 } else { theirs[n - late] * share }).collect();
            let heard = mix(&[noise.clone(), own.clone(), echo]);
            let (mut echo, mut clean) = (Echo::default(), vec![]);
            // Both sides never have the same number of new samples.
            let (mut at, mut there) = (0, 0);
            while at < heard.len() {
                let (next, beside) = ((at + 1_600).min(heard.len()), (at + 1_600 + at / 1_600 % 3 * 500).min(theirs.len()));
                clean.extend(echo.take(&heard[at..next], &theirs[there..beside.max(there)]));
                (at, there) = (next, beside.max(there));
            }
            clean.extend(echo.end());
            assert_eq!(clean.len(), heard.len(), "times stay true");
            let part = |from: f64, till: f64| (from * RATE as f64) as usize..(till * RATE as f64) as usize;
            assert!(level(&clean[part(4.0, 20.0)]) < 0.002, "{share}: {}", level(&clean[part(4.0, 20.0)]));
            assert_eq!(clean[part(21.0, 27.5)], heard[part(21.0, 27.5)], "their answer is whole");
            assert!(level(&clean[part(31.0, 33.0)]) > 0.8 * level(&own[part(31.0, 33.0)]), "{share}: what they say over the others stays");
            let mut lines = vec![];
            cut(&clean).into_iter().for_each(|piece| lines.push((piece.at / RATE, piece.sound.len() / RATE)));
            assert!(lines.iter().filter(|line| line.0 > 3).all(|line| line.0 >= 20 && line.0 < 34), "{share}: {lines:?}");
        }
        // A call in which nothing is heard of the others stays as it is.
        let (mut echo, silent) = (Echo::default(), vec![0.0; own.len()]);
        let clean = [echo.take(&own, &silent), echo.end()].concat();
        assert_eq!(clean, own);
    }

    #[test]
    fn a_long_call_has_no_more_steps_than_a_short_one() {
        let mut levels = Levels::default();
        (0..100).for_each(|_| levels.add(0.01));
        assert_eq!(levels.told(), [56; 100]);
        // An hour of it, with one loud moment in the middle.
        (100..36_000).for_each(|n| levels.add(if n == 18_000 { 0.5 } else { 0.0 }));
        let told = levels.told();
        assert!((Levels::MOST / 2 - 1..Levels::MOST).contains(&told.len()), "{}", told.len());
        let loud = told.iter().position(|level| *level == 255).unwrap() as f32 / told.len() as f32;
        assert!((0.45..0.55).contains(&loud) && told[0] == 56 && told.iter().filter(|level| **level == 255).count() == 1, "{loud}");
        assert_eq!(Levels::of(&[vec![0.0; RATE], vec![0.1; RATE / 2]]).told(), [177, 177, 177, 177, 177, 0, 0, 0, 0, 0]);
        assert!(Levels::default().told().is_empty());
    }

    #[test]
    fn the_file_is_whole_at_any_time() {
        let path = std::env::temp_dir().join(format!("agent-tape-{}.wav", std::process::id()));
        let mut tape = Tape::new(&path).unwrap();
        tape.take(&[0.5; 16_000], &[-0.5; 8_000]).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 44 + 32_000);
        assert_eq!(mend(&path).unwrap(), 0.5, "the app has ended in the middle");
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!((&bytes[..4], u32::from_le_bytes(bytes[40..44].try_into().unwrap())), (&b"RIFF"[..], 32_000));
        assert_eq!([i16::from_le_bytes([bytes[44], bytes[45]]), i16::from_le_bytes([bytes[46], bytes[47]])], [16_383, -16_383]);
        assert_eq!(tape.end().unwrap(), 1.0);
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!((bytes.len(), u32::from_le_bytes(bytes[40..44].try_into().unwrap()), &bytes[bytes.len() - 2..]), (44 + 64_000, 64_000, &[0, 0][..]));
        let sides = read(&path).unwrap();
        assert!(sides.iter().all(|side| side.len() == 16_000) && (sides[0][9] - 0.5).abs() < 0.001 && (sides[1][9] + 0.5).abs() < 0.001 && sides[1][9_000] == 0.0);
        // Another program has put something in front.
        let mut other = bytes.clone();
        other.splice(36..36, *b"FLLR\x03\0\0\0abc\0");
        std::fs::write(&path, &other).unwrap();
        assert_eq!(read(&path).unwrap(), sides);
        std::fs::write(&path, &other[..40]).unwrap();
        assert!(read(&path).is_err());
        std::fs::remove_file(&path).unwrap();
    }
}
