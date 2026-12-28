//! When a call begins and when it is over, from what macOS says about who uses the microphone. Nothing is listened to for that.
use agenda::{Answer, Event};

/// An app is in a call when it has the microphone for so long. A page that only tries it has it for a moment.
const SETTLES: u32 = 3;
/// Without the microphone and without sound the call is over after so many seconds.
const GONE: u32 = 8;
/// Some apps let go of the microphone while the person is muted, so with sound it takes longer. A browser may play something else after the call. An app for calls plays little but calls.
const MUTED: u32 = 5 * 60;
const LISTENS: u32 = 30 * 60;
/// Google Meet keeps the microphone while the person is muted. Without it they have left, or change over to another headset.
const AWAY: u32 = 60;
/// The person has said whether the meeting that they go to is to be recorded. That holds for so long, because some wait to be let in.
pub const WAITS: u32 = 15 * 60;
/// Somebody who comes this early or late is still in that meeting.
const EARLY: u32 = 15 * 60;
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
    Alone,
    #[default]
    Asks,
    Never,
}

impl Starts {
    pub const ALL: [(Self, &str, &str); 3] = [(Self::Alone, "alone", "By itself when a meeting begins"), (Self::Asks, "asks", "After it has asked me"), (Self::Never, "never", "Only when I start it")];

    pub fn read(name: &str) -> Self {
        Self::ALL.iter().find(|one| one.1 == name).map_or(Self::Asks, |one| one.0)
    }
}

/// An app that uses the microphone or plays something now, by its name here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Used {
    pub app: &'static str,
    pub hears: bool,
    pub plays: bool,
}

/// What is known about the page of the call, where it is one in a browser.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Room {
    #[default]
    Unseen,
    /// The call is on Google Meet, and nobody can see the page now.
    Meet,
    /// The page shows that the person is in the call.
    In,
    /// The page shows that they have left it.
    Left,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Nothing,
    Begin(&'static str),
    /// The person explicitly chose to record from the meeting card.
    Joined(&'static str),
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
    /// Whether the call that the person goes to now is to be recorded, and when they said so.
    meant: Option<(bool, u32)>,
}

impl Watch {
    /// The recording has begun, by itself or by hand.
    pub fn began(&mut self, now: u32) {
        let app = self.call.map(|call| call.0);
        if let Some(call) = &mut self.call {
            call.2 = true;
        }
        (self.asks, self.meant) = (false, None);
        self.records = Some((app, now, now));
    }

    /// The person goes to a meeting and has said whether it is to be recorded, so nobody asks them once more.
    pub fn means(&mut self, now: u32, records: bool) {
        (self.asks, self.meant) = (false, Some((records, now)));
        // The browser may still have the microphone from the call before, and this is another one.
        if self.records.is_none() && let Some(call) = &mut self.call {
            (call.1, call.2) = (now, false);
        }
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
    pub fn look(&mut self, now: u32, used: &[Used], starts: Starts, is_meeting: bool, room: Room) -> Do {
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
            let is_browser = APPS.iter().any(|one| one.1 == app && one.2);
            let patience = match room {
                // Whoever has the microphone now has it for something else, and that can be the next call.
                Room::Left if is_browser => {
                    self.call = None;
                    return Do::End;
                }
                Room::In if is_browser => return Do::Nothing,
                Room::Meet if is_browser => AWAY,
                _ if is_browser => MUTED,
                _ => LISTENS,
            };
            return if now.saturating_sub(*seen) >= GONE || now.saturating_sub(*heard) >= patience { Do::End } else { Do::Nothing };
        }
        let Some((app, since, done)) = &mut self.call else {
            return if std::mem::take(&mut self.asks) { Do::Drop } else { Do::Nothing };
        };
        if *done || now.saturating_sub(*since) < SETTLES {
            return Do::Nothing;
        }
        if let Some((records, _)) = self.meant.take().filter(|meant| now.saturating_sub(meant.1) < WAITS) {
            *done = true;
            return if records { Do::Joined(app) } else { Do::Nothing };
        }
        if starts == Starts::Never {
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

/// Whether this meeting goes on or begins soon, so that whoever joins it now is there for it.
pub fn is_near(event: &Event, now: u32) -> bool {
    !event.whole_day && !event.is_veiled && event.start <= now.saturating_add(EARLY) && event.end > now
}

/// Associate a call only with a single current meeting. A guess here also picks the recipients when sharing.
pub fn meeting(events: &[Event], now: u32) -> Option<&Event> {
    let mut active = events.iter().filter(|event| {
        event.start <= now && now < event.end && !event.whole_day && !event.is_veiled && event.said != Answer::No
            && (!event.call.is_empty() || event.others().next().is_some())
    });
    let one = active.next()?;
    active.next().is_none().then_some(one)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEET: Used = Used { app: "Chrome", hears: true, plays: true };

    /// What it does in each of these seconds, without those in which it does nothing.
    fn run(watch: &mut Watch, from: u32, seconds: u32, used: &[Used], starts: Starts, is_meeting: bool) -> Vec<(u32, Do)> {
        (from..from + seconds).map(|now| (now, watch.look(now, used, starts, is_meeting, Room::Unseen))).filter(|one| one.1 != Do::Nothing).collect()
    }

    /// The second in which a recording ends that began in this one, with what the page of the call shows.
    fn end(watch: &mut Watch, from: u32, used: &[Used], room: Room) -> Option<u32> {
        (from..from + 3_600).find(|now| watch.look(*now, used, Starts::Alone, true, room) == Do::End).map(|now| now - from)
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
    fn a_film_in_the_next_tab_does_not_keep_a_call_going() {
        let begun = |app: &'static str| {
            let mut watch = Watch::default();
            run(&mut watch, 0, 4, &[Used { app, ..MEET }], Starts::Alone, true);
            watch.began(4);
            watch
        };
        let film = Used { hears: false, ..MEET };
        // The page says that the person has left, whoever else has the microphone.
        assert_eq!((end(&mut begun("Chrome"), 5, &[film], Room::Left), end(&mut begun("Chrome"), 5, &[MEET], Room::Left)), (Some(0), Some(0)));
        // It says that they are still there, muted and with nobody who speaks.
        assert_eq!((end(&mut begun("Chrome"), 5, &[film], Room::In), end(&mut begun("Chrome"), 5, &[], Room::In)), (None, None));
        assert_eq!((end(&mut begun("Chrome"), 5, &[film], Room::Meet), end(&mut begun("Chrome"), 5, &[MEET], Room::Meet)), (Some(AWAY - 1), None));
        // An app for calls plays nothing else, so whoever only listens is still there.
        assert_eq!(end(&mut begun("Zoom"), 5, &[Used { app: "Zoom", ..film }], Room::Left), Some(LISTENS - 1));
    }

    #[test]
    fn the_next_call_in_the_same_browser_is_another_one() {
        let mut watch = Watch::default();
        run(&mut watch, 0, 4, &[MEET], Starts::Alone, true);
        watch.began(4);
        assert_eq!(watch.look(100, &[MEET], Starts::Alone, true, Room::Left), Do::End);
        watch.ended();
        assert_eq!(run(&mut watch, 101, 9, &[MEET], Starts::Alone, true), [(104, Do::Begin("Chrome"))]);
    }

    #[test]
    fn whoever_has_said_so_is_not_asked_again() {
        for starts in [Starts::Alone, Starts::Asks, Starts::Never] {
            let mut watch = Watch::default();
            watch.means(0, true);
            assert_eq!(run(&mut watch, 60, 9, &[MEET], starts, false), [(63, Do::Joined("Chrome"))], "{starts:?}");
            let mut watch = Watch::default();
            watch.means(0, false);
            assert!(run(&mut watch, 60, 60, &[MEET], starts, true).is_empty(), "{starts:?}");
            // That was for this one call.
            assert!(run(&mut watch, 120, 5, &[], starts, true).is_empty());
            assert_eq!(run(&mut watch, 130, 9, &[MEET], starts, true).len(), usize::from(starts != Starts::Never), "{starts:?}");
        }
        // The person did not go in the end.
        let mut watch = Watch::default();
        watch.means(0, true);
        assert_eq!(run(&mut watch, WAITS, 9, &[MEET], Starts::Asks, true), [(WAITS + 3, Do::Ask("Chrome"))]);
        // It asked about the call already when the person said it on the card of the meeting.
        let mut watch = Watch::default();
        assert_eq!(run(&mut watch, 0, 9, &[MEET], Starts::Asks, true), [(3, Do::Ask("Chrome"))]);
        watch.means(9, true);
        assert_eq!(run(&mut watch, 10, 9, &[MEET], Starts::Asks, true), [(12, Do::Joined("Chrome"))]);
    }

    #[test]
    fn knows_apps_and_meetings() {
        assert_eq!((app("com.google.Chrome.helper"), app("com.google.chrome"), app("us.zoom.xos"), app("com.apple.VoiceMemos"), app("")), (Some(("Chrome", true)), Some(("Chrome", true)), Some(("Zoom", false)), None, None));
        let event = |id: &str, start: u32, end: u32, call: &str| Event { id: id.into(), start, end, call: call.into(), ..Event::default() };
        let all = [
            Event { whole_day: true, ..event("day", 0, 90_000, "https://x") }, event("alone", 10_000, 20_000, ""), event("before", 7_000, 10_000, "https://x"), event("now", 10_000, 12_000, "https://x"), event("next", 12_000, 13_000, "https://x"),
            Event { said: Answer::No, ..event("no", 10_000, 12_000, "https://x") },
        ];
        let near = |now: u32| all.iter().filter(|event| is_near(event, now)).map(|event| &*event.id).collect::<Vec<_>>();
        assert_eq!((near(6_099), near(9_100), near(12_500)), (vec![], vec!["alone", "before", "now", "no"], vec!["alone", "next"]));
        let id = |now: u32| meeting(&all, now).map(|event| event.id.as_str());
        assert_eq!([id(10_000), id(9_800), id(11_800), id(12_000), id(13_000), id(6_300)],
            [Some("now"), Some("before"), Some("now"), Some("next"), None, None]);
        let clash = [event("a", 0, 100, "a"), event("b", 15, 80, "b")];
        assert!(meeting(&clash, 30).is_none());
        for now in [6_990, 13_010] {
            assert_eq!(run(&mut Watch::default(), now, 6, &[MEET], Starts::Alone, meeting(&all, now).is_some()), [(now + 3, Do::Ask("Chrome"))]);
        }
    }

    #[test]
    fn silence_after_the_last_app_is_still_a_tick() {
        let mut watch = Watch::default();
        let mut actions = Vec::new();
        for now in (0..=64).step_by(2) {
            let used = if now <= 20 { &[MEET][..] } else { &[] };
            let action = watch.look(now, used, Starts::Alone, true, Room::Unseen);
            match action {
                Do::Begin(_) => watch.began(now),
                Do::End => watch.ended(),
                Do::Nothing => continue,
                _ => panic!("unexpected action"),
            }
            actions.push((now, action));
        }
        assert_eq!(actions, [(4, Do::Begin("Chrome")), (28, Do::End)]);
    }
}
