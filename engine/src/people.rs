//! Whom does the person mean while typing a recipient? The ones they deal with most, as far as the letters fit.
use crate::words::split;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Person {
    pub address: String,
    pub name: String,
    /// Mails to this person, mails from them, and when the last one was.
    pub sent: u32,
    pub received: u32,
    pub last: u32,
}

/// Every address ever written to or heard from.
#[derive(Clone, Default)]
pub struct People {
    list: Vec<Person>,
    /// The words of name and address, each after a space, and where those of the address begin.
    words: Vec<(String, usize)>,
}

/// To, Cc and Bcc of a mail as the store keeps them, a line for each. Mail that came before the store told them apart has a single line.
pub fn kept(lines: [String; 3]) -> String {
    lines.map(|line| line.replace(['\r', '\n'], " ")).join("\n")
}

/// What `kept` made: the lines of To, Cc and Bcc, or nothing where nobody knows yet who stood in which of them.
pub fn groups(kept: &str) -> Option<[&str; 3]> {
    let mut lines = kept.split('\n');
    Some([lines.next()?, lines.next()?, lines.next()?])
}

/// Name and address of each person in a line such as `"Book, Shop" <shop@mail.example>, budi@mail.example`, or in several lines. Addresses in
/// small letters.
pub fn addresses(line: &str) -> Vec<(String, String)> {
    let (mut found, mut quoted, mut angle, mut start) = (vec![], false, false, 0);
    let mut one = |part: &str| {
        let (name, address) = match part.rsplit_once('<') {
            Some((name, address)) => (name, address.split('>').next().unwrap_or_default()),
            None => ("", part),
        };
        let address = address.trim().to_lowercase();
        if address.contains('@') {
            let name = name.trim().trim_matches(['"', '\'']).replace("\\\"", "\"");
            found.push((if name.eq_ignore_ascii_case(&address) { String::new() } else { name }, address));
        }
    };
    let mut before = ' ';
    for (at, c) in line.char_indices() {
        match c {
            '"' if before != '\\' => quoted = !quoted,
            '<' if !quoted => angle = true,
            '>' if !quoted => angle = false,
            ',' if !quoted && !angle => {
                one(&line[start..at]);
                start = at + 1;
            }
            // Whatever a sender left open in one line does not reach into the next.
            '\n' => {
                one(&line[start..at]);
                (start, quoted, angle) = (at + 1, false, false);
            }
            _ => {}
        }
        before = c;
    }
    one(&line[start..]);
    found
}

/// Nobody writes to these.
pub fn is_machine(address: &str) -> bool {
    let name: String = address.split('@').next().unwrap_or_default().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    ["noreply", "donotreply", "mailerdaemon", "bounce", "unsubscribe"].iter().any(|machine| name.contains(machine))
}

impl People {
    pub fn new(list: Vec<Person>) -> Self {
        let words = list.iter().map(|p| {
            let name = spaced(&p.name);
            let at = name.len();
            (name + &spaced(&p.address), at)
        }).collect();
        Self { list, words }
    }

    pub fn list(&self) -> &[Person] {
        &self.list
    }

    /// The best `count` people for what was typed so far, without the ones in `chosen`. Nothing typed gives the ones dealt with most. Whose name or address begins
    /// with it comes first, then whoever else the person writes to, then those who only write, and last who has the letters in the middle of a word.
    pub fn suggest(&self, typed: &str, now: u32, chosen: &[&str], count: usize) -> Vec<&Person> {
        let mut typed_words = vec![];
        split(typed, |word| typed_words.push(format!(" {word}")));
        let whole = typed_words.concat();
        let mut best: Vec<(u8, f64, &Person)> = vec![];
        for (person, (words, at)) in self.list.iter().zip(&self.words) {
            let (mut fit, mut inside) = (1.0, false);
            for word in &typed_words {
                fit *= if words.starts_with(word) {
                    1.0
                } else if words.contains(word) {
                    0.6
                } else if word.len() > 3 && words.contains(&word[1..]) {
                    // Two letters are in the middle of nearly every name and mean nobody.
                    inside = true;
                    0.6
                } else {
                    0.0
                };
            }
            if fit > 0.0 && !is_machine(&person.address) && !chosen.contains(&person.address.as_str()) {
                // Somebody without a mail so far still stands where their name puts them.
                let begins = words.starts_with(&whole) || words[*at..].starts_with(&whole);
                // Newsletters come from somebody whom the person never wrote to. A colleague without any mail so far is none of them.
                let rank = match (inside, begins, person.sent > 0) {
                    (true, ..) => 0,
                    (_, true, true) => 4,
                    (_, true, false) if person.received == 0 => 4,
                    (_, false, true) => 3,
                    (_, true, false) => 2,
                    (_, false, false) => 1,
                };
                best.push((rank, fit * closeness(person, now).max(1e-4), person));
            }
        }
        let first = |a: &(u8, f64, &Person), b: &(u8, f64, &Person)| b.0.cmp(&a.0).then_with(|| b.1.total_cmp(&a.1)).then_with(|| a.2.address.cmp(&b.2.address));
        if best.len() > count && count > 0 {
            best.select_nth_unstable_by(count - 1, first);
            best.truncate(count);
        }
        best.sort_by(first);
        best.into_iter().take(count).map(|(.., person)| person).collect()
    }
}

/// Whether `whole` only goes on where the person stopped typing. A field may fill in nothing else by itself, because it would write over their letters.
pub fn goes_on(typed: &str, whole: &str) -> bool {
    !typed.trim().is_empty() && whole.to_lowercase().starts_with(&typed.to_lowercase())
}

/// Takes the people in `moved` out of `from` and puts them at the end of `to`, as when they are dragged from one field to another. Whoever stands in `to` already is
/// not there twice. What is no address stays where it is.
pub fn hand_over(from: &[String], to: &[String], moved: &[String]) -> (Vec<String>, Vec<String>) {
    let who = |one: &String| addresses(one).into_iter().next().map(|(_, address)| address);
    let (mut left, mut there) = (from.to_vec(), to.to_vec());
    for one in moved {
        let Some(address) = who(one) else { continue };
        left.retain(|other| who(other).as_ref() != Some(&address));
        if !there.iter().any(|other| who(other).as_ref() == Some(&address)) {
            there.push(one.clone());
        }
    }
    (left, there)
}

/// What a field for recipients makes of a list that comes in at once, already split at its commas, semicolons and lines. Outlook writes "Chen, Laura <laura@mail.example>", whose
/// name was split as well, and a name alone that stands right before somebody belongs to them.
pub fn gathered(parts: &[String]) -> Vec<String> {
    let mut all: Vec<String> = vec![];
    let mut loose = String::new();
    for part in parts.iter().map(|part| part.trim()).filter(|part| !part.is_empty()) {
        match &*addresses(part) {
            [(name, address)] if !loose.is_empty() && !name.is_empty() => all.push(crate::compose::person(&format!("{}, {}", loose.trim_start_matches('"'), name.trim_end_matches('"')), address)),
            found => {
                all.extend((!loose.is_empty()).then(|| loose.clone()));
                if found.is_empty() {
                    loose = part.into();
                    continue;
                }
                all.push(part.into());
            }
        }
        loose.clear();
    }
    all.extend((!loose.is_empty()).then_some(loose));
    all
}

/// The words of a text in small letters without accents, each behind a space.
pub fn spaced(text: &str) -> String {
    let mut words = String::new();
    split(text, |word| words.extend([" ", word]));
    words
}

/// Writing to somebody says far more than hearing from them, which newsletters do daily. Half a year of silence halves the weight.
pub fn closeness(person: &Person, now: u32) -> f64 {
    let mails = if person.sent > 0 { f64::from(person.sent) * 5.0 + f64::from(person.received) } else { f64::from(person.received).sqrt() * 0.2 };
    let days = f64::from(now.saturating_sub(person.last)) / 86_400.0;
    mails / (1.0 + days / 180.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_address_lines() {
        let read = |line| addresses(line).into_iter().map(|(n, a)| format!("{n}|{a}")).collect::<Vec<_>>();
        assert_eq!(read(r#""Book, Shop" <Shop@Mail.example>, budi@mail.example"#), ["Book, Shop|shop@mail.example", "|budi@mail.example"]);
        assert_eq!(read(r#"Ratna "Nana" P <r@c.example>,, x, "a@b.example" <a@b.example>"#), [r#"Ratna "Nana" P|r@c.example"#, "|a@b.example"]);
        assert!(read("undisclosed-recipients:;").is_empty());
    }

    #[test]
    fn a_list_from_outlook_becomes_people() {
        let read = |text: &str| gathered(&text.split([',', ';', '\n']).map(String::from).collect::<Vec<_>>());
        assert_eq!(read("Ana Reyes <ana@mail.example>; budi@mail.example;\nc@mail.example; "), ["Ana Reyes <ana@mail.example>", "budi@mail.example", "c@mail.example"]);
        assert_eq!(read("Chen, Laura <laura@mail.example>; \"Moss, Tom\" <tom@mail.example>"), ["\"Chen, Laura\" <laura@mail.example>", "\"Moss, Tom\" <tom@mail.example>"]);
        assert_eq!(read("Laura"), ["Laura"], "what somebody typed stays as it is");
        assert_eq!(read("Laura; budi@mail.example; Tom"), ["Laura", "budi@mail.example", "Tom"]);
    }

    #[test]
    fn keeps_to_and_cc_apart() {
        let kept = kept([r#""Ana <ana@mail.example>"#.into(), "Budi <budi@mail.example>,\n c@mail.example".into(), String::new()]);
        assert_eq!(groups(&kept).unwrap()[1..], ["Budi <budi@mail.example>,  c@mail.example", ""]);
        // The quotation mark that Ana's program forgot to close ends with her line.
        assert_eq!(addresses(&kept).iter().map(|one| &*one.1).collect::<Vec<_>>(), ["ana@mail.example", "budi@mail.example", "c@mail.example"]);
        assert_eq!(groups("ana@mail.example, budi@mail.example"), None);
        assert_eq!(groups(&super::kept(Default::default())), Some(["", "", ""]));
    }

    #[test]
    fn puts_the_closest_first() {
        const DAY: u32 = 86_400;
        let person = |name: &str, address: &str, sent, received, days: u32| Person { name: name.into(), address: address.into(), sent, received, last: 1000 * DAY - days * DAY };
        let people = People::new(vec![
            person("Budi Old", "budi@old.example", 40, 40, 900),
            person("Budi New", "budi@new.example", 20, 10, 3),
            person("Shop Budi Jaya", "sales@shop.example", 21, 0, 3),
            person("Bulletin Budi", "are you@bulletin.example", 0, 900, 0),
            person("Budi", "no-reply@budi.example", 0, 90, 0),
            person("Sinta Rambudi", "sinta@mail.example", 300, 300, 0),
            person("José Ábudi", "jose@mail.example", 1, 0, 0),
        ]);
        let names = |typed: &str, chosen: &[&str]| people.suggest(typed, 1000 * DAY, chosen, 5).iter().map(|p| p.name.clone()).collect::<Vec<_>>();
        assert_eq!(names("budi", &[]), ["Budi New", "Budi Old", "Shop Budi Jaya", "Bulletin Budi", "Sinta Rambudi"]);
        assert_eq!(names("Budi", &["budi@new.example"])[0], "Budi Old");
        assert_eq!(names("budi@n", &[])[0], "Budi New");
        assert_eq!(names("jaya bud", &[]), ["Shop Budi Jaya"]);
        assert_eq!(names("abu", &[]), ["José Ábudi"]);
        assert_eq!(names("", &[])[0], "Sinta Rambudi");
        assert!(names("no such", &[]).is_empty());
        assert!(people.suggest("budi", 0, &[], 0).is_empty());
    }

    #[test]
    fn a_name_is_never_taken_for_another() {
        let person = |name: &str, address: &str, sent, received| Person { name: name.into(), address: address.into(), sent, received, last: 1000 };
        let people = People::new(vec![
            person("Asti Wijaya", "asti@mail.example", 1, 0),
            person("Asti News", "news@asti.example", 0, 5000),
            person("Rina Asti", "rina@mail.example", 90, 90),
            person("Asti Colleague", "colleague@work.example", 0, 0),
            person("Kasturi Clinic", "gifts@clinic.example", 0, 400),
        ]);
        let names = |typed: &str| people.suggest(typed, 1000, &[], 8).iter().map(|one| &*one.name).collect::<Vec<_>>();
        assert_eq!(names("asti"), ["Asti Wijaya", "Asti Colleague", "Rina Asti", "Asti News"]);
        // "as" is in the middle of Kasturi, who is not meant.
        assert!(!names("as").contains(&"Kasturi Clinic"));
        assert_eq!(names("news@as"), ["Asti News"]);
    }

    #[test]
    fn fills_in_only_what_goes_on() {
        for (typed, whole, good) in [
            ("ast", "Asti Wijaya <asti@mail.example>", true),
            ("Asti w", "Asti Wijaya <asti@mail.example>", true),
            ("ast", "Kasturi Clinic <gifts@clinic.example>", false),
            ("wijaya", "Asti Wijaya <asti@mail.example>", false),
            ("asti@", "Asti Wijaya <asti@mail.example>", false),
            ("asti@", "asti@mail.example", true),
            ("", "Asti Wijaya <asti@mail.example>", false),
        ] {
            assert_eq!(goes_on(typed, whole), good, "{typed}");
        }
    }

    #[test]
    fn dragged_people_leave_the_field_they_came_from() {
        let all = |line: &[&str]| line.iter().map(|one| (*one).to_string()).collect::<Vec<_>>();
        let (ana, budi, citra) = ("Ana <ana@mail.example>", "\"Budi, B\" <budi@mail.example>", "citra@mail.example");
        assert_eq!(hand_over(&all(&[ana, budi, citra]), &all(&["dodi@mail.example"]), &all(&[ana, budi])), (all(&[citra]), all(&["dodi@mail.example", ana, budi])));
        // Once is enough, however the name is written there.
        assert_eq!(hand_over(&all(&[ana]), &all(&["ANA@mail.example"]), &all(&[ana])), (vec![], all(&["ANA@mail.example"])));
        // AppKit may have taken them out already.
        assert_eq!(hand_over(&all(&[citra]), &[], &all(&[ana])), (all(&[citra]), all(&[ana])));
        // What is no address does not move.
        assert_eq!(hand_over(&all(&["ana"]), &[], &all(&["ana"])), (all(&["ana"]), vec![]));
    }
}
