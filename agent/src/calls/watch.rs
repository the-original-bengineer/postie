//! When a call begins and when it is over, from what macOS says about who uses the microphone. Nothing is listened to for that.
use agenda::{Answer, Event};

/// An app is in a call when it has the microphone for so long. A page that only tries it has it for a moment.
const SETTLES: u32 = 3;
/// Without the microphone and without sound the call is over after so many seconds. Some apps let go of the microphone while the person is muted, so with sound it takes longer.
const GONE: u32 = 8;
const MUTED: u32 = 5 * 60;
/// Somebody who comes this early or late is still in that meeting.
const EARLY: u32 = 15 * 60;
const LATE: u32 = 15 * 60;

/// The apps that people have calls in, by the beginning of the names that macOS knows them by, and whether they are browsers.
const APPS: [(&str, &str, bool); 21] = [
    ("com.google.Chrome", "Chrome", true), ("com.apple.WebKit", "Safari", true), ("com.apple.Safari", "Safari", true), ("company.thebrowser", "Arc", true), ("com.microsoft.edgemac", "Edge", true), ("com.brave.Browser", "Brave", true),
    ("org.mozilla", "Firefox", true), ("com.operasoftware", "Opera", true), ("com.vivaldi", "Vivaldi", true), ("app.zen-browser", "Zen", true), ("ai.perplexity.comet", "Comet", true), ("com.openai.atlas", "Atlas", true), ("us.zoom", "Zoom", false),
    ("com.microsoft.teams", "Teams", false), ("com.tinyspeck.slackmacgap", "Slack", false), ("com.apple.FaceTime", "FaceTime", false), ("com.apple.avconferenced", "FaceTime", false), ("Cisco-Systems.Spark", "Webex", false),
    ("com.cisco.webex", "Webex", false), ("net.whatsapp", "WhatsApp", false), ("com.hnc.Discord", "Discord", false),
];

/// The app that this name belongs to, if people have calls in it.
pub fn app(id: &str) -> Option<(&'static str, bool)> {
    APPS.iter().find(|one| id.len() >= one.0.len() && id.is_char_boundary(one.0.len()) && id[..one.0.len()].eq_ignore_ascii_case(one.0)).map(|one| (one.1, one.2))
}

/// What the person has chosen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Starts {
    /// With a meeting that stands in the calendar, and it asks about any other call.
    #[default]
    Alone,
    Asks,
    Never,
}

impl Starts {
    pub const ALL: [(Self, &str, &str); 3] = [(Self::Alone, "alone", "By itself when a meeting begins"), (Self::Asks, "asks", "After it has asked me"), (Self::Never, "never", "Only when I start it")];

    pub fn read(name: &str) -> Self {
        Self::ALL.iter().find(|one| one.1 == name).map_or(Self::Alone, |one| one.0)
    }
}

/// An app that uses the microphone or plays something now, by its name here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Used {
    pub app: &'static str,
    pub hears: bool,
    pub plays: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Nothing,
    Begin(&'static str),
    Ask(&'static str),
    /// The question is not needed any more.
    Drop,
    End,
}

/// What was seen so far.
#[derive(Debug, Default)]
pub struct Watch {
    /// The app that has the microphone, since when, and whether something was done about it.
    call: Option<(&'static str, u32, bool)>,
    asks: bool,
    /// The app of the call that is recorded, or nothing where the person began it by hand, and when it was last seen to hear and to play.
    records: Option<(Option<&'static str>, u32, u32)>,
}

impl Watch {
    /// The recording has begun, by itself or by hand.
    pub fn began(&mut self, now: u32) {
        let app = self.call.map(|call| call.0);
        if let Some(call) = &mut self.call {
            call.2 = true;
        }
        self.asks = false;
        self.records = Some((app, now, now));
    }

    /// It has ended, by itself or by hand. The same call does not begin again by itself.
    pub fn ended(&mut self) {
        self.records = None;
        self.asks = false;
        if let Some(call) = &mut self.call {
            call.2 = true;
        }
    }

    /// The person does not want this call.
    pub fn declined(&mut self) {
        self.asks = false;
    }

    /// Looked at every second or two.
    pub fn look(&mut self, now: u32, used: &[Used], starts: Starts, is_meeting: bool) -> Do {
        let hears = |app: &str| used.iter().any(|one| one.app == app && one.hears);
        // Whoever had it first keeps it.
        match self.call {
            Some((app, ..)) if hears(app) => {}
            _ => self.call = used.iter().find(|one| one.hears).map(|one| (one.app, now, false)),
        }
        if let Some((app, heard, seen)) = &mut self.records {
            // A recording by hand takes the first call that comes.
            *app = app.or(self.call.map(|call| call.0));
            if let Some(call) = &mut self.call {
                call.2 = true;
            }
            let Some(app) = *app else { return Do::Nothing };
            if used.iter().any(|one| one.app == app && one.hears) {
                (*heard, *seen) = (now, now);
            } else if used.iter().any(|one| one.app == app && one.plays) {
                *seen = now;
            }
            return if now.saturating_sub(*seen) >= GONE || now.saturating_sub(*heard) >= MUTED { Do::End } else { Do::Nothing };
        }
        let Some((app, since, done)) = &mut self.call else {
            return if std::mem::take(&mut self.asks) { Do::Drop } else { Do::Nothing };
        };
        if *done || now.saturating_sub(*since) < SETTLES || starts == Starts::Never {
            return Do::Nothing;
        }
        *done = true;
        if starts == Starts::Alone && is_meeting {
            return Do::Begin(app);
        }
        self.asks = true;
        Do::Ask(app)
    }
}

/// The meeting of the calendar that somebody is in who has a call now. One that goes on comes before one that begins soon or is just over, and one with a call before one without.
pub fn meeting(events: &[Event], now: u32) -> Option<&Event> {
    let fits = |event: &&Event| {
        !event.whole_day && !event.is_veiled && event.said != Answer::No && !(event.call.is_empty() && event.others().next().is_none()) && event.start <= now.saturating_add(EARLY) && event.end.saturating_add(LATE) > now
    };
    events.iter().filter(fits).min_by_key(|event| (!(event.start <= now + 300 && now < event.end), event.call.is_empty(), event.start.abs_diff(now)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEET: Used = Used { app: "Chrome", hears: true, plays: true };

    /// What it does in each of these seconds, without those in which it does nothing.
    fn run(watch: &mut Watch, from: u32, seconds: u32, used: &[Used], starts: Starts, is_meeting: bool) -> Vec<(u32, Do)> {
        (from..from + seconds).map(|now| (now, watch.look(now, used, starts, is_meeting))).filter(|one| one.1 != Do::Nothing).collect()
    }

    #[test]
    fn begins_with_a_meeting_and_ends_with_it() {
        let mut watch = Watch::default();
        assert!(run(&mut watch, 0, 2, &[MEET], Starts::Alone, true).is_empty(), "it had the microphone for a moment");
        assert!(run(&mut watch, 2, 5, &[], Starts::Alone, true).is_empty());
        assert_eq!(run(&mut watch, 10, 4, &[MEET], Starts::Alone, true), [(13, Do::Begin("Chrome"))]);
        watch.began(13);
        // Muted in an app that lets go of the microphone, and back.
        assert!(run(&mut watch, 14, 200, &[Used { hears: false, ..MEET }], Starts::Alone, true).is_empty());
        assert!(run(&mut watch, 214, 10, &[MEET], Starts::Alone, true).is_empty());
        assert_eq!(run(&mut watch, 224, 9, &[Used { app: "Zoom", hears: false, plays: true }], Starts::Alone, true).first(), Some(&(231, Do::End)));
        watch.ended();
        assert!(run(&mut watch, 240, 30, &[], Starts::Alone, true).is_empty());
        assert_eq!(run(&mut watch, 300, 4, &[MEET], Starts::Alone, true), [(303, Do::Begin("Chrome"))], "the next call");
    }

    #[test]
    fn asks_about_any_other_call_once() {
        let mut watch = Watch::default();
        assert_eq!(run(&mut watch, 0, 60, &[MEET], Starts::Alone, false), [(3, Do::Ask("Chrome"))]);
        assert_eq!(run(&mut watch, 60, 5, &[], Starts::Alone, false), [(60, Do::Drop)]);
        assert_eq!(run(&mut watch, 70, 4, &[MEET], Starts::Asks, true), [(73, Do::Ask("Chrome"))]);
        watch.declined();
        assert!(run(&mut watch, 74, 20, &[MEET], Starts::Asks, true).is_empty() && run(&mut watch, 94, 5, &[], Starts::Asks, true).is_empty());
        assert!(run(&mut watch, 100, 60, &[MEET], Starts::Never, true).is_empty());
    }

    #[test]
    fn stops_by_hand_and_stays_so() {
        let mut watch = Watch::default();
        // Begun by hand before anybody has joined: it waits for the call.
        watch.began(0);
        assert!(run(&mut watch, 0, 100, &[], Starts::Alone, true).is_empty() && run(&mut watch, 100, 10, &[MEET], Starts::Alone, true).is_empty());
        watch.ended();
        assert!(run(&mut watch, 110, 100, &[MEET], Starts::Alone, true).is_empty(), "the person has stopped it");
        // A film after the call does not keep it going for ever.
        let mut watch = Watch::default();
        run(&mut watch, 0, 4, &[MEET], Starts::Alone, true);
        watch.began(4);
        assert_eq!(run(&mut watch, 5, MUTED, &[Used { hears: false, ..MEET }], Starts::Alone, true), [(4 + MUTED, Do::End)]);
    }

    #[test]
    fn knows_apps_and_meetings() {
        assert_eq!((app("com.google.Chrome.helper"), app("com.google.chrome"), app("us.zoom.xos"), app("com.apple.VoiceMemos"), app("")), (Some(("Chrome", true)), Some(("Chrome", true)), Some(("Zoom", false)), None, None));
        let event = |id: &str, start: u32, end: u32, call: &str| Event { id: id.into(), start, end, call: call.into(), ..Event::default() };
        let all = [
            Event { whole_day: true, ..event("day", 0, 90_000, "https://x") }, event("alone", 10_000, 20_000, ""), event("before", 7_000, 10_000, "https://x"), event("now", 10_000, 12_000, "https://x"), event("next", 12_000, 13_000, "https://x"),
            Event { said: Answer::No, ..event("no", 10_000, 12_000, "https://x") },
        ];
        // Whoever joins in the last minutes of one meeting is early for the next.
        let id = |now: u32| meeting(&all, now).map(|event| event.id.clone());
        assert_eq!((id(10_100), id(9_800), id(11_800), id(13_500), id(20_000), id(6_300)), (Some("now".into()), Some("now".into()), Some("next".into()), Some("next".into()), None, Some("before".into())));
    }
}
