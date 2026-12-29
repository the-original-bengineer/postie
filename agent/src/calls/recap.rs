//! The mail to the others that comes after a call. Whoever writes the summary writes it as well, in the way the person writes. It stays beside the call as plain text: it is no draft at any mail service,
//! and it goes nowhere before the person has seen it and sends it.
use engine::people::addresses;
use serde::{Deserialize, Serialize};

use super::Call;

/// So many letters may such a mail have.
const MOST: usize = 6_000;
/// For so many seconds after a call its mail offers itself in the conversation. After that it is on the page of the call.
const FRESH: u32 = 7 * 86_400;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Recap {
    /// With the greeting, and without a subject and a signature.
    pub text: String,
    /// The Message-ID of the mail that it became when the person opened it. From then on the text is theirs.
    pub marker: String,
    /// When that mail left, or will. 0 as long as it is not sent.
    pub sent: u32,
    /// The person does not want to see it in the conversation.
    pub is_off: bool,
}

impl Call {
    /// Whether a mail is to be written now. What the others said has to be known for that, and one that the person has opened already is theirs.
    pub fn wants_recap(&self) -> bool {
        !self.is_one_sided() && !self.lines.is_empty() && self.recap.marker.is_empty()
    }

    /// Whether the mail offers itself in the conversation.
    pub fn offers_recap(&self, now: u32) -> bool {
        let one = &self.recap;
        self.summary.shareable() && !one.text.is_empty() && one.marker.is_empty() && !one.is_off && now.saturating_sub(self.end) < FRESH
    }

    /// The addresses that it goes to, by name.
    pub fn receivers(&self) -> Vec<(String, String)> {
        self.guests.iter().filter(|guest| engine::compose::is_address(&guest.1)).cloned().collect()
    }

    /// Whether everybody who gets the mail was on this older one, by its lines From and To. Only then may the new one be an answer to it, because the older one stands under an answer.
    pub fn may_answer(&self, from: &str, to: &str) -> bool {
        were_all_on(&self.receivers().into_iter().map(|guest| guest.1).collect::<Vec<_>>(), from, to)
    }
}

/// Whether each of these addresses was on a mail with these lines From and To.
pub fn were_all_on(all: &[String], from: &str, to: &str) -> bool {
    let on = [addresses(from), addresses(to)].concat();
    !all.is_empty() && all.iter().all(|guest| on.iter().any(|one| one.1.eq_ignore_ascii_case(guest)))
}

/// Reads what an agent hands in as that mail. In words for the agent what is wrong with it.
pub fn read(text: &str) -> Result<String, String> {
    // A sign that nobody can see could hide something from the person who sends this.
    let text: String = text.replace("\r\n", "\n").chars().filter(|c| *c == '\n' || !c.is_control() && !is_hidden(*c)).collect();
    let text = text.trim();
    match text.chars().count() {
        0 => Err("The mail is empty.".into()),
        long if long > MOST => Err(format!("That is too long. {MOST} letters are the most.")),
        _ => Ok(text.into()),
    }
}

/// Signs without a width, and those that turn the direction of the words around them.
fn is_hidden(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}')
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calls::{Line, Voice};

    fn call() -> Call {
        let guests = vec![("Laura Webb".to_string(), "laura@x.example".to_string()), ("Tom".into(), "tom@y.example".into())];
        let line = |voice| Line { voice, words: "Yes.".into(), ..Line::default() };
        Call { id: 100, end: 1_000, long: 900.0, guests, lines: vec![line(Voice::Me), line(Voice::Other(1))], ..Call::default() }
    }

    #[test]
    fn writes_a_mail_only_about_a_call_with_both_sides() {
        let mut one = call();
        assert!(one.wants_recap());
        one.lines.pop();
        assert!(!one.wants_recap(), "only the person was heard");
        assert!(!Call { lines: vec![], ..call() }.wants_recap());
        // It is being changed or was sent, so nobody writes another one over it.
        assert!(!Call { recap: Recap { marker: "a@x".into(), ..Recap::default() }, ..call() }.wants_recap());
    }

    #[test]
    fn offers_the_mail_until_the_person_has_dealt_with_it() {
        let with = |recap: Recap| Call { recap, summary: super::super::Summary { short: "Recap".into(), transcript_only: true, ..Default::default() }, ..call() };
        let ready = Recap { text: "Hi Laura,".into(), ..Recap::default() };
        assert!(!Call { recap: ready.clone(), ..call() }.offers_recap(2_000));
        assert!(with(ready.clone()).offers_recap(2_000) && !with(ready.clone()).offers_recap(1_000 + FRESH) && !call().offers_recap(2_000));
        assert!(!with(Recap { is_off: true, ..ready.clone() }).offers_recap(2_000) && !with(Recap { marker: "a@x".into(), ..ready }).offers_recap(2_000));
    }

    #[test]
    fn answers_only_a_mail_that_everybody_knows() {
        let one = call();
        assert!(one.may_answer("Laura Webb <LAURA@x.example>", "Ben <ben@z.example>, Tom <tom@y.example>, Ann <ann@x.example>"));
        // Tom would read what was between the two of them.
        assert!(!one.may_answer("Laura Webb <laura@x.example>", "Ben <ben@z.example>"));
        assert!(!Call { guests: vec![("Laura".into(), String::new())], ..call() }.may_answer("a@x.example", "b@x.example"));
    }

    #[test]
    fn takes_a_mail_without_what_nobody_can_see() {
        assert_eq!(read(" Hi Laura,\r\n\r\n- one\u{200b}\u{7}\n\n").unwrap(), "Hi Laura,\n\n- one");
        assert!(read(" \n\u{feff}").is_err() && read(&"a".repeat(MOST + 1)).is_err());
    }
}
