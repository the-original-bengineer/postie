//! The search over everything: people, clients, files, recorded calls and the calendar, beside the mail that the engine finds. It sees what the app has in memory already, so each key is answered at once,
//! on this Mac and without an agent. Which mails fit is for `engine::query` alone, and here they only get their place among the others.
use std::sync::Arc;

use agenda::{Event, day};
use engine::cited::{Cited, around};
use engine::firms::{self, Firm};
use engine::line::Line;
use engine::papers::Shelf;
use engine::people::{Person, is_machine, spaced};
use engine::when;
use engine::words::{seek, split};

use crate::calls::{self, Call};

/// So many of each kind are seen while all kinds are, of mail one more, and so many when the person has chosen one.
const FEW: usize = 2;
pub const MOST: usize = 50;
/// From so many letters on, a word that was found would stand beyond the end of its line. Then the line begins shortly before it.
const FAR: usize = 48;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Mail,
    People,
    Clients,
    Files,
    Calls,
    Calendar,
}

impl Kind {
    /// With what the person reads for all of them, in the order in which they stand.
    pub const ALL: [(Self, &str); 6] = [(Self::Mail, "Mail"), (Self::People, "People"), (Self::Clients, "Clients"), (Self::Files, "Files"), (Self::Calls, "Calls"), (Self::Calendar, "Calendar")];

    pub fn name(self) -> &'static str {
        Self::ALL.iter().find(|one| one.0 == self).map_or("", |one| one.1)
    }
}

/// What the person has typed, taken apart.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sought {
    /// Each of them has to be there, and of those that stand together one is enough.
    parts: Vec<Vec<String>>,
    /// It has words like `from:` that only mail knows.
    pub is_of_mail: bool,
}

/// The words before a colon that `engine::query` takes for more than a word.
const KEYS: [&str; 10] = ["from", "to", "with", "subject", "in", "is", "has", "before", "since", "after"];

impl Sought {
    pub fn new(typed: &str) -> Self {
        let mut parts: Vec<Vec<String>> = vec![];
        let mut joins = false;
        for word in typed.split_whitespace() {
            // As in the search for mail, "or" binds two words and "and" says nothing.
            if word.eq_ignore_ascii_case("or") && !parts.is_empty() {
                joins = true;
            } else if !word.eq_ignore_ascii_case("and") {
                split(word, |one| match parts.last_mut().filter(|_| std::mem::take(&mut joins)) {
                    Some(last) => last.push(one.into()),
                    None => parts.push(vec![one.into()]),
                });
            }
        }
        let is_of_mail = typed.split(|c: char| c.is_whitespace() || c == '(').filter_map(|word| word.split_once(':')).any(|(key, _)| KEYS.iter().any(|one| key.eq_ignore_ascii_case(one)));
        Self { parts, is_of_mail }
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// All of the words, to mark them where they stand.
    pub fn marks(&self) -> Vec<String> {
        self.parts.concat()
    }

    /// `text` is as `spaced` gives it, so a word is found where it begins.
    fn fits(&self, text: &str) -> bool {
        self.parts.iter().all(|part| part.iter().any(|word| begins(text, word)))
    }

    fn touches(&self, text: &str) -> bool {
        self.parts.iter().flatten().any(|word| begins(text, word))
    }

    /// Where the first of the words stands, in the units that Apple's text drawing counts.
    fn first(&self, text: &str) -> Option<usize> {
        let mut first = None;
        seek(text, &self.marks(), |_, from, _| {
            first = Some(from);
            false
        });
        first
    }
}

fn begins(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| text[..at].ends_with(' '))
}

/// Where a result leads.
#[derive(Clone, Debug, PartialEq)]
pub enum Open {
    Mail(u32),
    /// By their address, and a client by its place.
    Person(String),
    Client(String),
    File(u32, usize),
    /// With the words that were found in it, if they were said.
    Call(u32, Option<String>),
    /// When it begins, and its title.
    Event(u32, String),
}

/// One line among the results.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub title: String,
    pub under: String,
    /// 0 for what has none.
    pub date: u32,
    pub open: Open,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub kind: Kind,
    pub count: usize,
    pub hits: Vec<Hit>,
}

enum What {
    Person(String, String),
    Client(String, String),
    File { mail: u32, n: usize, plain: String },
    Call(Arc<Call>, String),
    Event(Box<Event>),
}

struct Thing {
    what: What,
    title: String,
    date: u32,
    /// The words of its name, and all words that it is found by.
    name: String,
    all: String,
}

/// What there is, as the app has it now. The clients come with the names that the person has given them and in their order, each with a word about how things stand.
#[derive(Default)]
pub struct Stock {
    pub people: Vec<Person>,
    pub clients: Vec<(Firm, String)>,
    pub shelves: Arc<Vec<Shelf>>,
    pub calls: Vec<Arc<Call>>,
    pub events: Vec<Event>,
}

/// Everything that can be found beside the mail, with its words ready.
#[derive(Default)]
pub struct Things(Vec<Thing>);

impl Things {
    /// Takes a moment where there are long calls, so it is not for the thread of the window.
    pub fn new(stock: Stock, now: u32) -> Self {
        let Stock { mut people, clients, shelves, calls, mut events } = stock;
        let mut all = vec![];
        let firm = |place: &str| clients.iter().find(|(firm, _)| firm.place == place).map(|(firm, _)| firm.name.clone());
        people.retain(|one| !is_machine(&one.address));
        people.sort_by(|a, b| engine::people::closeness(b, now).total_cmp(&engine::people::closeness(a, now)));
        for one in people {
            let of = firms::place(&one.address).map(|place| firm(&place).unwrap_or_else(|| firms::name(&place))).unwrap_or_default();
            let title = if one.name.trim().is_empty() { one.address.clone() } else { one.name.trim().to_string() };
            let under = [&*of, if title == one.address { "" } else { &one.address }].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", ");
            all.push(Thing { name: spaced(&title), all: spaced(&format!("{title} {} {of}", one.address)), title, date: 0, what: What::Person(one.address, under) });
        }
        for (firm, state) in &clients {
            all.push(Thing { name: spaced(&firm.name), all: spaced(&format!("{} {} {state}", firm.name, firm.place)), title: firm.name.clone(), date: 0, what: What::Client(firm.place.clone(), state.clone()) });
        }
        let mut files = vec![];
        for shelf in &*shelves {
            let is_company = !shelf.place.contains('@');
            let of = firm(&shelf.place).or_else(|| is_company.then(|| firms::name(&shelf.place))).unwrap_or_default();
            for work in &shelf.works {
                let Some(paper) = work.papers.first() else { continue };
                let from = if paper.from.is_empty() { "you" } else { &paper.from };
                let plain = if of.is_empty() { format!("From {from}") } else { format!("{of}, from {from}") };
                // An older version is found by its name as well, and leads to the newest.
                let names: Vec<&str> = work.papers.iter().map(|paper| &*paper.name).collect();
                files.push(Thing { name: spaced(&paper.name), all: spaced(&format!("{} {of} {} {}", names.join(" "), shelf.place, paper.from)), title: paper.name.clone(), date: paper.date, what: What::File { mail: paper.mail, n: paper.n, plain } });
            }
        }
        files.sort_by_key(|file| std::cmp::Reverse(file.date));
        all.extend(files);
        for call in calls {
            let of = firm(&call.client).unwrap_or_else(|| firms::name(&call.client));
            let mut text = format!("{} {of} {} {} {}", call.title, call.client, call.notes, call.summary.short);
            let mut add = |words: &str| { text.push(' '); text.push_str(words) };
            call.guests.iter().for_each(|(name, address)| { add(name); add(address) });
            call.names.values().for_each(|name| add(name));
            call.summary.parts().iter().for_each(|(name, points)| { add(name); points.iter().for_each(|point| add(&point.words)) });
            call.summary.tasks.iter().for_each(|task| { add(&task.who); add(&task.words) });
            call.lines.iter().for_each(|line| add(&line.words));
            all.push(Thing { name: spaced(&call.title), all: spaced(&text), title: call.title.clone(), date: call.start(), what: What::Call(call, of) });
        }
        // The next one first, and after those that come the ones that were, the last one first.
        events.retain(|event| !event.is_veiled);
        events.sort_by_key(|event| (event.end <= now, event.start.abs_diff(now)));
        let mut seen = std::collections::HashSet::new();
        // A meeting that two of the person's own calendars have is one meeting.
        events.retain(|event| event.uid.is_empty() || seen.insert((event.uid.clone(), event.start)));
        for event in events {
            let title = if event.title.trim().is_empty() { "(No Title)".to_string() } else { event.title.clone() };
            let guests: Vec<String> = event.others().map(|guest| format!("{} {}", day::called(guest), guest.address)).collect();
            all.push(Thing { name: spaced(&event.title), all: spaced(&format!("{} {} {} {}", event.title, event.place, event.about, guests.join(" "))), title, date: event.start, what: What::Event(Box::new(event)) });
        }
        Self(all)
    }

    /// What fits, kind by kind in the order in which it is shown. A kind without any is there as well. `mail` is what the engine has found, and `cited` the files that have the words inside.
    /// Somebody's name, or that of a client, brings those to the top. Else mail comes first, as it always did.
    pub fn find(&self, sought: &Sought, mail: Group, cited: &[Cited], only: Option<Kind>) -> Vec<Group> {
        let mut all = vec![mail];
        for (kind, _) in Kind::ALL.into_iter().skip(1) {
            let of_kind = || self.0.iter().filter(|_| !sought.is_of_mail && !sought.is_empty()).filter(|thing| thing.kind() == kind && sought.fits(&thing.all));
            // What has the words in its name is meant more often than what has them somewhere inside.
            let (named, others): (Vec<&Thing>, Vec<&Thing>) = of_kind().partition(|thing| sought.touches(&thing.name));
            let found = named.into_iter().chain(others);
            let most = if only == Some(kind) { MOST } else { FEW };
            let mut group = Group { kind, count: 0, hits: vec![] };
            for thing in found {
                group.count += 1;
                if group.hits.len() < most {
                    group.hits.push(thing.hit(sought, cited));
                }
            }
            if kind == Kind::Files && !sought.is_of_mail {
                let is_there = |one: &Cited| self.0.iter().any(|thing| matches!(&thing.what, What::File { mail, n, .. } if (*mail, *n) == (one.mail, one.n)) && sought.fits(&thing.all));
                for one in cited.iter().filter(|one| !is_there(one)) {
                    group.count += 1;
                    if group.hits.len() < most {
                        group.hits.push(Hit { title: one.name.clone(), under: one.from_word(), date: 0, open: Open::File(one.mail, one.n) });
                    }
                }
            }
            all.push(group);
        }
        if only != Some(Kind::Mail) {
            all[0].hits.truncate(FEW + 1);
        }
        let is_named = |kind: Kind| sought.parts.first().is_some_and(|first| !sought.is_of_mail && self.0.iter().any(|thing| {
            // "paper" is no word for a client called Visser Paper, but "Laura" and "Chen" both mean Laura Chen.
            let is_meant = |word: &String| if kind == Kind::Clients { thing.name.strip_prefix(' ').is_some_and(|name| name.starts_with(&**word)) } else { begins(&thing.name, word) };
            thing.kind() == kind && !thing.title.contains('@') && first.iter().any(is_meant) && sought.fits(&thing.all)
        }));
        let (people, clients) = (is_named(Kind::People), is_named(Kind::Clients));
        all.sort_by_key(|group| !(group.kind == Kind::People && people || group.kind == Kind::Clients && clients));
        all
    }
}

impl Thing {
    fn kind(&self) -> Kind {
        match self.what {
            What::Person(..) => Kind::People,
            What::Client(..) => Kind::Clients,
            What::File { .. } => Kind::Files,
            What::Call(..) => Kind::Calls,
            What::Event(_) => Kind::Calendar,
        }
    }

    fn hit(&self, sought: &Sought, cited: &[Cited]) -> Hit {
        let (under, open) = match &self.what {
            What::Person(address, under) => (under.clone(), Open::Person(address.clone())),
            What::Client(place, state) => (state.clone(), Open::Client(place.clone())),
            What::File { mail, n, plain } => {
                let inside = cited.iter().find(|one| (one.mail, one.n) == (*mail, *n)).map(Cited::from_word).filter(|words| !words.is_empty() && !sought.touches(&self.name));
                (inside.unwrap_or_else(|| plain.clone()), Open::File(*mail, *n))
            }
            What::Call(call, of) => {
                let (under, said) = in_call(call, of, sought);
                (under, Open::Call(call.id, said))
            }
            What::Event(event) => (in_event(event, sought), Open::Event(event.start, event.title.clone())),
        };
        Hit { title: self.title.clone(), under, date: self.date, open }
    }
}

/// The words around the first one that was found, if it stands so far in that nobody would see it.
fn near(text: &str, sought: &Sought) -> String {
    match sought.first(text) {
        Some(from) if from > FAR => around(text, from).0,
        _ => text.split_whitespace().collect::<Vec<_>>().join(" "),
    }
}

/// What was said with the words, with who said it and when. Where nobody has said them: what the summary or the person's own notes have about it, or else with whom the call was.
fn in_call(call: &Call, of: &str, sought: &Sought) -> (String, Option<String>) {
    let texts = || call.lines.iter().map(|line| (line, spaced(&line.words)));
    let said = texts().find(|(_, text)| sought.fits(text)).or_else(|| texts().find(|(_, text)| sought.touches(text))).map(|(line, _)| line);
    if let Some(line) = said {
        return (format!("{} at {}: {}", call.by(line.voice), calls::clock(line.from), near(&line.words, sought)), Some(line.words.clone()));
    }
    let summary = &call.summary;
    let points = summary.parts().into_iter().flat_map(|(_, points)| points).map(|point| &*point.words);
    let mut written = std::iter::once(&*summary.short).chain(points).chain(summary.tasks.iter().map(|task| &*task.words)).chain(call.notes.lines());
    if !sought.touches(&spaced(&call.title)) && let Some(words) = written.find(|words| sought.first(words).is_some()) {
        return (near(words, sought), None);
    }
    (if of.is_empty() { calls::length(call.long) } else { format!("{of}, {}", calls::length(call.long)) }, None)
}

fn in_event(event: &Event, sought: &Sought) -> String {
    let guests: Vec<String> = day::people(event).into_iter().map(day::called).collect();
    let names: Vec<&str> = guests.iter().map(String::as_str).collect();
    let time = if event.whole_day { "All day".into() } else { day::span(event.start, event.end) };
    let mut said = [&event.place, &event.about].into_iter().filter(|text| sought.first(text).is_some());
    let more = match said.next().filter(|_| !sought.touches(&spaced(&format!("{} {}", event.title, names.join(" "))))) {
        Some(words) => near(words, sought),
        None => day::list(&names, 3),
    };
    if more.is_empty() { time } else { format!("{time}, {more}") }
}

/// A conversation among the results. `said` is what one of its mails or files says around the words, once somebody has looked. Says as well whether that would be worth a look, because nothing in the line
/// shows why it was found.
pub fn mail(id: u32, line: &Line, sought: &Sought, said: Option<&str>) -> (Hit, bool) {
    let shows = |text: &str| sought.first(text).is_some();
    let is_plain = shows(&line.names) || shows(&line.subject) || shows(&line.preview);
    let words = if shows(&line.names) || shows(&line.subject) { line.preview.clone() } else { near(said.filter(|said| !is_plain && !said.is_empty()).unwrap_or(&line.preview), sought) };
    (Hit { title: line.subject.clone(), under: format!("{}: {words}", line.names), date: line.date, open: Open::Mail(id) }, !is_plain && said.is_none())
}

/// The day of an event as it stands at the end of its line: "Today", "Wed 30 Dec".
pub fn on_day(start: u32, now: u32) -> String {
    if when::midnight(start, 0) == when::midnight(now, 0) { "Today".into() } else { format!("{} {}", &when::DAYS[when::weekday(start)][..3], when::short(start)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calls::{self, Summary, Voice};
    use agenda::Guest;
    use engine::papers::{Kind as Paper, Paper as Sheet, Work};

    const NOW: u32 = 1_798_000_000;
    const DAY: u32 = 86_400;

    fn person(name: &str, address: &str, sent: u32) -> Person {
        Person { name: name.into(), address: address.into(), sent, received: 1, last: NOW - DAY }
    }

    fn firm(place: &str, name: &str, state: &str) -> (Firm, String) {
        (Firm { place: place.into(), name: name.into(), ..Firm::default() }, state.into())
    }

    fn work(mail: u32, name: &str, from: &str) -> Work {
        Work { kind: Paper::Document, papers: vec![Sheet { mail, n: 0, date: NOW - mail * DAY, name: name.into(), from: from.into() }] }
    }

    fn event(title: &str, start: u32, about: &str) -> Event {
        let laura = Guest { name: "Laura Chen".into(), address: "laura@chenandmoss.example".into(), ..Guest::default() };
        Event { title: title.into(), uid: title.into(), start, end: start + 2_700, about: about.into(), guests: vec![laura], ..Event::default() }
    }

    fn things() -> Things {
        let line = |from: f32, voice, words: &str| calls::Line { from, till: from + 4.0, voice, words: words.into(), times: vec![] };
        let call = Call {
            id: NOW - 3_600, end: NOW, title: "Spring menu".into(), client: "chenandmoss.example".into(), long: 1_440.0, guests: vec![("Laura Chen".into(), "laura@chenandmoss.example".into())],
            lines: vec![line(4.0, Voice::Me, "Hello, can you hear me?"), line(130.0, Voice::Other(0), "We held both and we want the 300 gram paper."), line(580.0, Voice::Other(0), "The allergens go on the back page.")],
            summary: Summary { short: "The menu has to be ready by 29 January.".into(), ..Summary::default() }, ..Call::default()
        };
        Things::new(Stock {
            people: vec![person("Mila de Wit", "mila@visserpaper.example", 2), person("Laura Chen", "laura@chenandmoss.example", 40), person("", "no-reply@paper.example", 0), person("José Laurán", "jose@mail.example", 1)],
            clients: vec![firm("chenandmoss.example", "Chen & Moss", "Your turn. The new menu price in writing"), firm("visserpaper.example", "Visser Paper", "All good. Nobody waits for an answer")],
            shelves: Arc::new(vec![Shelf { place: "visserpaper.example".into(), is_client: true, works: vec![work(9, "Price list 2027.xlsx", "Mila de Wit"), work(7, "Paper samples.pdf", "")] }]),
            calls: vec![Arc::new(call)],
            events: vec![event("Old review", NOW - DAY, ""), event("Proof review", NOW + 2 * DAY, "Spring menu on the new paper."), event("Proof review", NOW + 2 * DAY, "")],
        }, NOW)
    }

    fn mails(count: usize) -> Group {
        Group { kind: Kind::Mail, count, hits: (0..count as u32).map(|n| Hit { title: "Paper and dates".into(), under: "Laura: Both of us prefer it.".into(), date: NOW - n, open: Open::Mail(n) }).collect() }
    }

    fn found(typed: &str, only: Option<Kind>) -> Vec<Group> {
        things().find(&Sought::new(typed), mails(5), &[], only)
    }

    fn told(all: &[Group]) -> Vec<(Kind, usize)> {
        all.iter().filter(|group| group.count > 0).map(|group| (group.kind, group.count)).collect()
    }

    #[test]
    fn a_word_is_found_in_every_kind_and_mail_comes_first() {
        let all = found("paper", None);
        assert_eq!(told(&all), [(Kind::Mail, 5), (Kind::People, 1), (Kind::Clients, 1), (Kind::Files, 2), (Kind::Calls, 1), (Kind::Calendar, 1)]);
        assert_eq!(all[0].hits.len(), 3);
        // The one with the word in its name stands before the one of a company with that name, although it is older.
        assert_eq!(all[3].hits.iter().map(|hit| &*hit.title).collect::<Vec<_>>(), ["Paper samples.pdf", "Price list 2027.xlsx"]);
        assert_eq!(all[3].hits[0].under, "Visser Paper, from you");
        assert_eq!((&*all[4].hits[0].under, &all[4].hits[0].open), ("Laura at 02:10: We held both and we want the 300 gram paper.", &Open::Call(NOW - 3_600, Some("We held both and we want the 300 gram paper.".into()))));
        assert!(all[5].hits[0].under.ends_with(", Spring menu on the new paper."), "{}", all[5].hits[0].under);
        assert_eq!(found("paper", Some(Kind::Mail))[0].hits.len(), 5);
    }

    #[test]
    fn a_name_brings_people_and_clients_to_the_top() {
        let kinds = |typed: &str| found(typed, None).iter().filter(|group| group.count > 0).map(|group| group.kind).collect::<Vec<_>>();
        assert_eq!(kinds("laura")[..2], [Kind::People, Kind::Mail]);
        assert_eq!(kinds("chen")[..3], [Kind::People, Kind::Clients, Kind::Mail]);
        assert_eq!(kinds("visser")[0], Kind::Clients);
        let people = &found("laura", None)[0];
        assert_eq!(people.hits.iter().map(|hit| &*hit.title).collect::<Vec<_>>(), ["Laura Chen", "José Laurán"], "the closest first, and accents do not matter");
        assert_eq!(people.hits[0].under, "Chen & Moss, laura@chenandmoss.example");
    }

    #[test]
    fn all_words_have_to_be_there() {
        assert_eq!(told(&found("spring allergens", None))[1..], [(Kind::Calls, 1)]);
        assert!(told(&found("spring nowhere", None))[1..].is_empty());
        assert_eq!(told(&found("allergens or samples", None))[1..], [(Kind::Files, 1), (Kind::Calls, 1)]);
        assert_eq!(told(&found("chen and moss", None))[0].0, Kind::People);
        // In the middle of a word nothing is found, as in the search for mail.
        assert!(told(&found("aper", None))[1..].is_empty());
    }

    #[test]
    fn words_that_only_mail_knows_find_mail_alone() {
        assert_eq!(told(&found("from:laura", None)), [(Kind::Mail, 5)]);
        assert_eq!(told(&found("(with:laura or paper)", None)), [(Kind::Mail, 5)]);
        // A time is no such word.
        assert!(!Sought::new("10:30").is_of_mail);
        assert!(Sought::new("  \" ").is_empty());
    }

    #[test]
    fn nobody_writes_to_a_machine_and_a_meeting_is_there_once() {
        assert!(found("reply", None).iter().all(|group| group.kind != Kind::People || group.count == 0));
        let events = found("review", None).into_iter().find(|group| group.kind == Kind::Calendar).unwrap();
        assert_eq!((events.count, &*events.hits[0].title, &*events.hits[1].title), (2, "Proof review", "Old review"));
        assert!(events.hits[0].under.ends_with(", Laura Chen"));
    }

    #[test]
    fn a_file_is_found_by_what_it_says() {
        let marks = ["samples".to_string(), "warm".to_string()];
        let inside = |mail: u32, name: &str| engine::cited::cited(vec![(mail, name.into(), vec![(name.into(), "Uncoated and warm white, as in the samples.".into())])], &marks);
        let one = |cited: &[Cited]| things().find(&Sought::new("warm"), mails(0), cited, None).remove(3);
        // One that is on a shelf by another word, and one that is on none.
        let all = one(&[inside(9, "Price list 2027.xlsx"), inside(3, "photo.png")].concat());
        assert_eq!((all.count, &*all.hits[1].title), (2, "photo.png"));
        assert_eq!(all.hits[1].open, Open::File(3, 0));
        // And where its name fits too, it is there once.
        let both = things().find(&Sought::new("samples"), mails(0), &inside(7, "Paper samples.pdf"), None).remove(3);
        assert_eq!((both.count, &*both.hits[0].under), (1, "Visser Paper, from you"));
    }

    #[test]
    fn a_mail_shows_why_it_was_found() {
        let line = Line { names: "Laura".into(), subject: "Spring menu".into(), preview: "Tomas and I both prefer the thick one. Could you put the new price in writing before we sign it off?".into(), ..Line::default() };
        let told = |typed: &str, said| { let (hit, asks) = mail(1, &line, &Sought::new(typed), said); (hit.under, asks) };
        assert_eq!(told("menu", None), (format!("Laura: {}", line.preview), false));
        assert!(told("price", None).0.starts_with("Laura: \u{2026}"));
        // Only the rest of the mail has it, so somebody has to look.
        assert_eq!(told("allergens", None), (format!("Laura: {}", line.preview), true));
        assert_eq!(told("allergens", Some("The allergens go on the back.")), ("Laura: The allergens go on the back.".into(), false));
    }

    #[test]
    fn a_word_far_into_a_line_is_brought_near() {
        let long = format!("{}lemons on the cover, and no photos.", "We talked about the weather and the holidays for a while. ".repeat(3));
        let words = near(&long, &Sought::new("lemons"));
        assert!(words.starts_with('\u{2026}') && words.find("lemons").unwrap() < 40, "{words}");
    }
}
