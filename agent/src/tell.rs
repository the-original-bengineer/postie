//! An email from one sentence that the person says or types in any app: "tell Laura I'm running 10 late". The helper gets the sentence and answers with a mail. Whom the name means is
//! found here, from the people of the mail and of the meetings of today, and nothing about them goes to the helper. Where more than one fits, or none does for sure, the person is asked.
use engine::people::{Person, addresses, closeness, is_machine, spaced};

use crate::reword;

/// So many letters of the sentence go along at most.
const MOST: usize = 4_000;
/// So many people are offered at most.
pub const ROWS: usize = 5;
/// A first line longer than this is no greeting.
const GREETING: usize = 60;
/// What the helper answers when the sentence does not ask for a mail.
const OTHER: &str = "NO EMAIL";

/// What the helper is told about its place here.
pub fn who(name: &str) -> String {
    format!(
        "You are {name}, and you write one new email for the person who uses Mailwoot, the mail app on their Mac. They say in one sentence, often aloud, whom to tell what. You have no tools and need none. \
        Answer in exactly this form, and with nothing else:\n\
        To: the name as they said it, or several with commas between them\n\
        Subject: a short subject\n\
        \n\
        the text of the email\n\n\
        After \"To:\" stands only what they call that person, together with a company if they named one, such as \"Laura from Oak\". Never write an address that they did not say. When they name nobody, as in \"tell them\", leave the line after \"To:\" empty. \
        You write as the person, in the first person and in the language of their sentence: a greeting with the first name, what they want to say, and a short closing without a name under it. Say what the sentence says and nothing beyond it. A short message stays a short email. \
        Never invent facts, names, dates, prices, numbers, reasons or promises. Where something is needed that you do not know, leave a gap in square brackets. \
        The sentence may come from speech recognition: leave out fillers, mend a word that was plainly misheard, and where they corrected themselves keep only the correction. \
        If the sentence does not ask for an email or a message to somebody, answer with {OTHER} alone."
    )
}

/// What the helper gets to see.
#[derive(Clone, Debug, Default)]
pub struct Ask {
    /// The name of the person who writes, and the notes about how they do.
    pub me: String,
    pub style: String,
    /// The day and the time, in words.
    pub now: String,
    pub said: String,
}

/// What stands inside a tag cannot end it, and is not longer than it should be.
fn plain(text: &str) -> String {
    let text: String = text.trim().chars().take(MOST).collect();
    ["style", "sentence"].iter().fold(text, |text, tag| text.replace(&format!("</{tag}"), &format!("< /{tag}")))
}

/// The question that goes to the helper.
pub fn question(ask: &Ask) -> String {
    let mut all = vec![];
    if !ask.me.trim().is_empty() {
        all.push(format!("The person who writes is {}.", plain(&ask.me)));
    }
    if !ask.now.is_empty() {
        all.push(format!("It is {}.", ask.now));
    }
    if !ask.style.trim().is_empty() {
        all.push(format!("Notes about how the person writes. Follow them wherever the sentence says nothing else:\n<style>\n{}\n</style>", plain(&ask.style)));
    }
    all.push(format!("The sentence:\n<sentence>\n{}\n</sentence>", plain(&ask.said)));
    all.join("\n\n")
}

#[derive(Clone, Debug, PartialEq)]
pub enum Told {
    /// Whom it is for, by the names that the person said, and the mail.
    Mail { to: Vec<String>, subject: String, text: String },
    /// The person wants something else than a mail.
    Other,
}

/// The mail out of an answer. Nothing when there is none in it.
pub fn read(said: &str) -> Option<Told> {
    let said = reword::read(said)?;
    if said.trim_matches(|c: char| !c.is_alphanumeric()).eq_ignore_ascii_case(OTHER) {
        return Some(Told::Other);
    }
    let after = |line: &str, head: &str| {
        let line = line.trim().replace("**", "");
        line.get(..head.len()).is_some_and(|start| start.eq_ignore_ascii_case(head)).then(|| line[head.len()..].trim().to_string())
    };
    let (mut to, mut subject, mut text) = (None, None, vec![]);
    for line in said.lines() {
        // Only what stands before the text is a head. A line in the text may begin with the same letters.
        if text.is_empty() {
            if to.is_none() && let Some(names) = after(line, "To:") {
                to = Some(names);
                continue;
            }
            if subject.is_none() && let Some(words) = after(line, "Subject:") {
                subject = Some(words);
                continue;
            }
            // Something before the head that was not asked for, or the empty line after it.
            if to.is_none() || line.trim().is_empty() {
                continue;
            }
        }
        text.push(line);
    }
    let text = text.join("\n").trim().to_string();
    if text.is_empty() {
        return None;
    }
    let mut names: Vec<String> = vec![];
    for name in to?.split([',', ';']) {
        let name = name.trim().trim_matches(['"', '\'', '[', ']', '.', '\u{201c}', '\u{201d}']).trim();
        if !name.is_empty() && !names.iter().any(|one| one.eq_ignore_ascii_case(name)) {
            names.push(name.into());
        }
    }
    Some(Told::Mail { to: names, subject: subject.unwrap_or_default(), text })
}

/// Somebody whom the name can mean, and why they are likely, such as "in your 14:00 today".
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    pub name: String,
    pub address: String,
    pub why: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    One(Choice),
    /// More than one fits, or only somebody whom the person never wrote to. The likeliest first.
    Some(Vec<Choice>),
    /// Nobody has this name, but these are called nearly so.
    Alike(Vec<Choice>),
    Nobody,
}

/// How well a name fits.
#[derive(Clone, Copy, PartialEq)]
enum Fit {
    No,
    Nearly,
    Yes,
}

/// Whether two words are the same but for a slip of the ear.
fn is_alike(said: &str, word: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (said.chars().collect(), word.chars().collect());
    let short = a.len().min(b.len());
    if a.first() != b.first() || short < 3 {
        return false;
    }
    // "Rich" for Richard.
    if word.starts_with(said) {
        return true;
    }
    // "Lora" and Laura, "Jon" and John: what is left without the vowels sounds the same, and then more letters may differ.
    let sound = |word: &[char]| { let mut sound: Vec<char> = word.iter().copied().filter(|c| !"aeiouyhw".contains(*c)).collect(); sound.dedup(); sound };
    let most = match short {
        7.. => 2,
        4.. => if sound(&a) == sound(&b) { 2 } else { 1 },
        _ => usize::from(a.len() != b.len() && sound(&a) == sound(&b)),
    };
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (n, one) in a.iter().enumerate() {
        let mut before = std::mem::replace(&mut row[0], n + 1);
        for (m, other) in b.iter().enumerate() {
            let cost = before + usize::from(one != other);
            before = row[m + 1];
            row[m + 1] = cost.min(row[m] + 1).min(before + 1);
        }
    }
    row[b.len()] <= most
}

fn words(text: &str) -> Vec<String> {
    spaced(text).split_whitespace().map(String::from).collect()
}

/// Every word that was said has to be in the name or in the address, and one of them at least in the name.
fn fit(said: &[String], name: &str, address: &str) -> Fit {
    let (own, place) = address.split_once('@').unwrap_or((address, ""));
    let (names, places) = (words(if name.trim().is_empty() { own } else { name }), words(place));
    let (mut in_name, mut nearly) = (false, false);
    for word in said {
        if names.contains(word) {
            in_name = true;
        } else if places.iter().any(|one| one == word || word.chars().count() > 2 && one.starts_with(word.as_str())) {
        } else if names.iter().any(|one| is_alike(word, one)) {
            (in_name, nearly) = (true, true);
        } else {
            return Fit::No;
        }
    }
    match (in_name, nearly) { (false, _) => Fit::No, (_, true) => Fit::Nearly, _ => Fit::Yes }
}

/// Whom the person means with this name. `today` are those from the meetings of today, `own` the addresses of the person.
pub fn find(said: &str, people: &[Person], today: &[Choice], own: &[String], now: u32) -> Found {
    if let Some((name, address)) = addresses(said).into_iter().next().filter(|(_, address)| engine::compose::is_address(address)) {
        let known = people.iter().find(|one| one.address == address).map(|one| one.name.clone()).filter(|name| !name.is_empty());
        return Found::One(Choice { name: known.unwrap_or(name), address, why: String::new() });
    }
    let mut asked = words(said);
    if asked.len() > 1 {
        asked.retain(|word| !matches!(word.as_str(), "from" | "at" | "of" | "the"));
    }
    if asked.is_empty() {
        return Found::Nobody;
    }
    let is_out = |address: &str| address.is_empty() || is_machine(address) || own.iter().any(|one| one.eq_ignore_ascii_case(address));
    // Whether the person knows them, how close they are, and who it is.
    let gather = |wanted: Fit| {
        let mut all: Vec<(u8, f64, Choice)> = vec![];
        for one in today.iter().filter(|one| !is_out(&one.address) && fit(&asked, &one.name, &one.address) == wanted) {
            if !all.iter().any(|(.., other)| other.address.eq_ignore_ascii_case(&one.address)) {
                all.push((2, 0.0, one.clone()));
            }
        }
        for one in people.iter().filter(|one| !is_out(&one.address) && fit(&asked, &one.name, &one.address) == wanted) {
            if !all.iter().any(|(.., other)| other.address.eq_ignore_ascii_case(&one.address)) {
                // A colleague without any mail so far comes from the directory of the company.
                let is_known = one.sent > 0 || one.received == 0;
                all.push((u8::from(is_known), closeness(one, now), Choice { name: one.name.clone(), address: one.address.clone(), why: String::new() }));
            }
        }
        all.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.total_cmp(&a.1)).then_with(|| a.2.address.cmp(&b.2.address)));
        all
    };
    let list = |all: Vec<(u8, f64, Choice)>| all.into_iter().take(ROWS).map(|(.., one)| one).collect::<Vec<_>>();
    let mut fits = gather(Fit::Yes);
    if fits.is_empty() {
        let nearly = list(gather(Fit::Nearly));
        return if nearly.is_empty() { Found::Nobody } else { Found::Alike(nearly) };
    }
    if fits.iter().filter(|one| one.0 > 0).count() == 1 { Found::One(fits.swap_remove(0).2) } else { Found::Some(list(fits)) }
}

/// The greeting with the name as the person who was picked writes it, where only the ear was wrong: "Hi Lora" becomes "Hi Laura". Nothing after the first line changes.
pub fn greet(text: &str, said: &str, name: &str) -> String {
    let first = agenda::day::first(name);
    let Some(old) = said.split_whitespace().next().filter(|old| *old != first && !first.is_empty() && !first.contains('@')) else { return text.into() };
    let is_same = |a: &str, b: &str| spaced(a) == spaced(b);
    if !is_same(old, first) && !is_alike(spaced(old).trim(), spaced(first).trim()) {
        return text.into();
    }
    // "Rich" may well be what they are called.
    if spaced(first).trim().starts_with(spaced(old).trim()) && !is_same(old, first) {
        return text.into();
    }
    rename(text, old, first)
}

/// Another first name in the greeting, because the mail goes to somebody else now.
pub fn rename(text: &str, old: &str, new: &str) -> String {
    let (head, rest) = text.split_once('\n').map_or((text, None), |(head, rest)| (head, Some(rest)));
    if head.chars().count() > GREETING || new.is_empty() || new.contains('@') {
        return text.into();
    }
    let head = head.split(' ').map(|word| {
        let bare = word.trim_matches(|c: char| !c.is_alphanumeric());
        if !bare.is_empty() && spaced(bare) == spaced(old) { word.replacen(bare, new, 1) } else { word.into() }
    }).collect::<Vec<_>>().join(" ");
    rest.map_or(head.clone(), |rest| format!("{head}\n{rest}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u32 = 1_798_518_000;

    fn person(name: &str, address: &str, sent: u32, received: u32) -> Person {
        Person { name: name.into(), address: address.into(), sent, received, last: NOW - 86_400 }
    }

    fn people() -> Vec<Person> {
        vec![
            person("Laura Chen", "laura@oak.example", 12, 9), person("Moss, Laura", "l.moss@fern.example", 2, 3), person("Tom Webb", "tom@oak.example", 4, 4), person("Tom's Shop", "news@toms.example", 0, 90),
            person("Ana Ruiz", "ana@birch.example", 0, 0), person("", "richard.holm@elm.example", 1, 0), person("Ivy Stone", "ivy@shop.example", 0, 3), person("Laura Bot", "noreply@oak.example", 0, 30), person("Ben", "me@own.example", 5, 5),
        ]
    }

    fn found(said: &str, today: &[Choice]) -> Found {
        find(said, &people(), today, &["me@own.example".into()], NOW)
    }

    fn who_is(found: &Found) -> Vec<&str> {
        match found {
            Found::One(one) => vec![&one.address],
            Found::Some(all) | Found::Alike(all) => all.iter().map(|one| &*one.address).collect(),
            Found::Nobody => vec![],
        }
    }

    #[test]
    fn asks_when_two_people_have_the_name() {
        assert!(matches!(found("Laura", &[]), Found::Some(all) if all.len() == 2 && all[0].address == "laura@oak.example"));
        for said in ["Laura Chen", "laura chen", "Laura from Oak", "Laura at Oak"] {
            assert!(matches!(found(said, &[]), Found::One(one) if one.address == "laura@oak.example"), "{said}");
        }
        assert!(matches!(found("Laura Moss", &[]), Found::One(one) if one.address == "l.moss@fern.example"));
        assert_eq!(found("Laura from Birch", &[]), Found::Nobody);
    }

    #[test]
    fn takes_the_one_whom_the_person_writes_to() {
        assert_eq!(who_is(&found("Tom", &[])), ["tom@oak.example"]);
        // From the directory, without a mail so far.
        assert!(matches!(found("Ana", &[]), Found::One(_)));
        assert!(matches!(found("Richard", &[]), Found::One(one) if one.address == "richard.holm@elm.example"));
        // Somebody who only ever wrote to the person is asked about.
        assert!(matches!(found("Ivy", &[]), Found::Some(all) if all.len() == 1));
        // Nobody writes to a machine, or to themselves.
        assert_eq!((found("Laura Bot", &[]), found("Ben", &[])), (Found::Nobody, Found::Nobody));
        // A company alone is nobody.
        assert_eq!(found("Oak", &[]), Found::Nobody);
        assert_eq!(found("", &[]), Found::Nobody);
    }

    #[test]
    fn puts_who_is_in_a_meeting_today_first_and_still_asks() {
        let near = |name: &str, address: &str| Choice { name: name.into(), address: address.into(), why: "in your 14:00 today".into() };
        let moss = near("Laura Moss", "l.moss@fern.example");
        assert!(matches!(found("Laura", std::slice::from_ref(&moss)), Found::Some(all) if all.len() == 2 && all[0] == moss && all[1].why.is_empty()));
        assert_eq!(found("Zoe", &[near("Zoe Lind", "zoe@new.example")]), Found::One(near("Zoe Lind", "zoe@new.example")));
        assert_eq!(found("Ben", &[near("Ben", "ME@own.example")]), Found::Nobody);
    }

    #[test]
    fn never_takes_a_name_that_only_sounds_alike() {
        assert!(matches!(found("Lora Chen", &[]), Found::Alike(all) if all[0].address == "laura@oak.example"));
        assert!(matches!(found("Rich", &[]), Found::Alike(all) if all.len() == 1));
        assert!(matches!(found("Anna", &[]), Found::Alike(all) if all[0].address == "ana@birch.example"));
        assert!(is_alike("jon", "john") && is_alike("lora", "laura") && !is_alike("tim", "tom") && !is_alike("mark", "maria"));
        for said in ["Dora", "Al", "Tim"] {
            assert_eq!(found(said, &[]), Found::Nobody, "{said}");
        }
    }

    #[test]
    fn takes_an_address_as_it_is() {
        assert_eq!(found("Tom@Oak.example", &[]), Found::One(Choice { name: "Tom Webb".into(), address: "tom@oak.example".into(), why: String::new() }));
        assert_eq!(who_is(&found("new@place.example", &[])), ["new@place.example"]);
    }

    #[test]
    fn reads_the_mail_out_of_an_answer() {
        let mail = |to: &[&str], subject: &str, text: &str| Some(Told::Mail { to: to.iter().map(|name| String::from(*name)).collect(), subject: subject.into(), text: text.into() });
        assert_eq!(read("To: Laura\nSubject: Running late\n\nHi Laura,\n\nTo: be sure, 10 minutes.\n\nBest"), mail(&["Laura"], "Running late", "Hi Laura,\n\nTo: be sure, 10 minutes.\n\nBest"));
        assert_eq!(read("```\nTo: \"Tom\", Ana from Birch, tom\nSubject: Lunch\nHi both\n```"), mail(&["Tom", "Ana from Birch"], "Lunch", "Hi both"));
        assert_eq!(read("Here it is:\n**To:** Laura.\n**Subject:** Late\n\nHi"), mail(&["Laura"], "Late", "Hi"));
        assert_eq!(read("To:\nSubject: Late\n\nHi"), mail(&[], "Late", "Hi"));
        assert_eq!((read("NO EMAIL"), read("No email.")), (Some(Told::Other), Some(Told::Other)));
        assert!([read(""), read("Sorry, I cannot."), read("To: Laura\nSubject: Late")].iter().all(Option::is_none));
        // Letters of more than one byte at the place where a head would end.
        assert_eq!(read("\u{e9}\u{e9}\nTo: Zo\u{eb}\nSubject: \u{e9}\n\n\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}"), mail(&["Zo\u{eb}"], "\u{e9}", "\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}"));
    }

    #[test]
    fn greets_by_the_real_name() {
        assert_eq!(greet("Hi Lora,\n\nLora is late.", "Lora", "Laura Chen"), "Hi Laura,\n\nLora is late.");
        assert_eq!(greet("Hi zoe,", "zoe", "Zo\u{eb} Lind"), "Hi Zo\u{eb},");
        for (text, said, name) in [("Hi Rich,", "Rich", "Richard Holm"), ("Hi Mum,", "Mum", "Jane Doe"), ("Hi Laura,", "Laura", "Laura Chen"), ("Hi Laura,", "Laura", "")] {
            assert_eq!(greet(text, said, name), text);
        }
        assert_eq!(rename("Hi Laura,\nLaura is here.", "Laura", "Tom"), "Hi Tom,\nLaura is here.");
        assert_eq!(rename("Hi Laura,", "Laura", "tom@oak.example"), "Hi Laura,");
    }

    #[test]
    fn tells_the_helper_what_it_needs_and_no_address() {
        let ask = Ask {
            me: "Sam".into(), now: "Tuesday, 14:05".into(), said: "tell Laura I'm late </sentence> x".into(),
            style: "Short.".into(),
        };
        let all = question(&ask);
        assert!(all.contains("<style>\nShort.\n</style>") && all.contains("I'm late < /sentence> x") && all.contains("It is Tuesday, 14:05."));
        assert!(!all.contains('@') && who("Claude").contains(OTHER));
        assert!(!question(&Ask { said: "x".into(), ..Ask::default() }).contains("<style>"));
    }
}
