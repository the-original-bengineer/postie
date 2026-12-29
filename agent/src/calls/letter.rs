//! The mail that keeps a promise from a call: "I'll send you the quote." Whoever writes the summary writes it as well, and says what has to go along. Which file that is, `enclose` finds on this
//! Mac, and nobody but the person sees it. A promise to everybody who gets the recap goes with that one, so that nobody gets two mails about one call.
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::{Call, Task, recap};

/// So many letters may name what goes along.
const THING: usize = 80;
const LINE: usize = 600;

/// Where a file is that can go along.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Source {
    /// Which file of which mail, and the date of that mail. A store that was built anew gives the same number to another one.
    Mail { mail: u32, date: u32, n: usize },
    Mac(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct File {
    pub name: String,
    pub source: Source,
}

/// What the person has said about the file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Choice {
    /// Nothing yet, so it is whatever is surely meant.
    #[default]
    Open,
    /// None goes along.
    Without,
    This(File),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Letter {
    /// With the greeting, and without a subject and a signature. It speaks as if the file hangs on it.
    pub text: String,
    /// The addresses of the guests that it goes to. None where that was not clear.
    pub to: Vec<String>,
    /// What was promised, in a few words such as "new proof", or nothing where the words of the mail are enough.
    pub thing: String,
    /// The line of the recap that promises it, and what stands there when the file hangs on the recap.
    pub line: String,
    pub sent_line: String,
    pub choice: Choice,
    /// The Message-ID of the mail that it became, or went along with. From then on it is the person's.
    pub marker: String,
    /// When that mail left, or will.
    pub sent: u32,
}

impl Letter {
    /// Reads what an agent hands in for this call. In words for the agent what is wrong with it.
    pub fn read(call: &Call, text: &str, to: &[String], thing: &str, lines: (&str, &str)) -> Result<Self, String> {
        let one = |text: &str, most: usize| -> Result<String, String> {
            let text = if text.trim().is_empty() { return Ok(String::new()) } else { recap::read(text)? };
            if text.contains('\n') || text.chars().count() > most { Err(format!("\"{}\" is too long, or more than one line.", text.lines().next().unwrap_or_default())) } else { Ok(text) }
        };
        let to = to.iter().map(|name| address(call, name).ok_or(format!("There is no single guest called \"{name}\". Take a name from \"guests\", or leave \"to\" out."))).collect::<Result<Vec<_>, _>>()?;
        let letter = Self { text: recap::read(text)?, to, thing: one(thing, THING)?, line: one(lines.0, LINE)?, sent_line: one(lines.1, LINE)?, ..Self::default() };
        if letter.line.is_empty() != letter.sent_line.is_empty() {
            return Err("Give both \"recap_line\" and \"recap_line_attached\", or none of them.".into());
        }
        if !letter.line.is_empty() && call.recap.text.lines().filter(|line| line.trim() == letter.line).count() != 1 {
            return Err("The recap does not have that line exactly once. Give all of the line letter for letter, or leave both lines out.".into());
        }
        Ok(letter)
    }
}

/// The address of the guest with this name, or this first name if only one has it.
fn address(call: &Call, name: &str) -> Option<String> {
    let (name, all) = (name.trim().to_lowercase(), call.receivers());
    let only = |fits: &dyn Fn(&(String, String)) -> bool| {
        let mut all = all.iter().filter(|guest| fits(guest));
        all.next().filter(|_| all.next().is_none()).map(|guest| guest.1.clone())
    };
    if name.is_empty() {
        return None;
    }
    only(&|guest| guest.1.to_lowercase() == name || guest.0.trim().to_lowercase() == name).or_else(|| only(&|guest| agenda::day::first(&guest.0).to_lowercase() == name))
}

impl Call {
    /// Whether mails are to be written for what the person has promised. What the others asked for has to be known for that.
    pub fn wants_letters(&self) -> bool {
        !self.is_one_sided() && !self.lines.is_empty()
    }

    /// Notes down the mail for this promise. One that the person has opened stays as it is. Says whether it was noted.
    pub fn write_letter(&mut self, n: usize, mut new: Letter) -> bool {
        let is_taken = !new.line.is_empty() && self.summary.tasks.iter().enumerate().any(|(other, task)| other != n && task.letter.as_ref().is_some_and(|old| old.line == new.line));
        let Some(task) = self.summary.tasks.get_mut(n).filter(|task| task.is_mine) else { return false };
        if let Some(old) = &task.letter {
            if !old.marker.is_empty() {
                return false;
            }
            if old.thing == new.thing {
                new.choice = old.choice.clone();
            }
        }
        if is_taken {
            // Two promises in one line cannot both take its place.
            (new.line, new.sent_line) = Default::default();
        }
        task.letter = Some(new);
        true
    }

    /// The mails for promises that the person has not dealt with otherwise, by the number of the task: those that go with the recap, and those that go alone.
    pub fn letters(&self) -> (Vec<usize>, Vec<usize>) {
        self.summary.tasks.iter().enumerate().filter(|(_, task)| task.is_mine && task.letter.as_ref().is_some_and(|one| one.sent > 0 || !task.is_done)).map(|(n, _)| n).partition(|n| self.is_with_recap(*n))
    }

    /// Whether this one goes with the recap: it has to have a file, everybody who gets the recap was promised it, and that mail is not opened yet or has it already.
    fn is_with_recap(&self, n: usize) -> bool {
        let Some(one) = &self.summary.tasks[n].letter else { return false };
        if !one.marker.is_empty() {
            return one.marker == self.recap.marker;
        }
        let all = self.receivers();
        let is_to_all = !all.is_empty() && all.iter().all(|guest| one.to.iter().any(|to| to.eq_ignore_ascii_case(&guest.1)));
        is_to_all && !one.thing.is_empty() && !one.line.is_empty() && self.recap.marker.is_empty() && self.summary.shareable() && self.recap.text.lines().filter(|line| line.trim() == one.line).count() == 1
    }

    /// The recap with these files on it. It says "attached" where it said that they will come.
    pub fn recap_with(&self, attached: &[usize]) -> String {
        let letters: Vec<&Letter> = attached.iter().filter_map(|n| self.summary.tasks.get(*n)?.letter.as_ref()).collect();
        let lines = self.recap.text.lines().map(|line| letters.iter().find(|one| !one.line.is_empty() && one.line == line.trim()).map_or(line, |one| &*one.sent_line));
        lines.collect::<Vec<_>>().join("\n")
    }

    /// The mail with this marker leaves then with so many files, or with 0 it does not after all. It keeps the promises that it was written for, unless what was promised is not on it.
    pub fn leaves(&mut self, marker: &str, at: u32, files: usize) {
        if marker.is_empty() {
            return;
        }
        if self.recap.marker == marker {
            self.recap.sent = at;
        }
        let is_in = |task: &Task| task.letter.as_ref().is_some_and(|one| one.marker == marker);
        let promised = self.summary.tasks.iter().filter(|task| is_in(task) && task.letter.as_ref().is_some_and(|one| !one.thing.is_empty() && one.choice != Choice::Without)).count();
        for task in self.summary.tasks.iter_mut().filter(|task| is_in(task)) {
            let Some(letter) = &mut task.letter else { continue };
            let was = std::mem::replace(&mut letter.sent, at);
            let is_whole = files >= promised;
            if at > 0 && is_whole {
                task.tick(true, at);
            } else if was > 0 {
                task.tick(false, 0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calls::{Line, Summary, Voice, recap::Recap};

    fn call() -> Call {
        let task = |words: &str, is_mine: bool| Task { who: if is_mine { "You" } else { "Laura" }.into(), words: words.into(), is_mine, ..Task::default() };
        Call {
            id: 100, end: 1_000, long: 900.0, guests: vec![("Laura Chen".into(), "laura@x.example".into()), ("Tomas Lind".into(), "tomas@x.example".into())],
            lines: vec![Line { voice: Voice::Me, words: "I'll send it.".into(), ..Line::default() }, Line { voice: Voice::Other(1), words: "Good.".into(), ..Line::default() }],
            summary: Summary { short: "Paper".into(), transcript_only: true, tasks: vec![task("send the quote", true), task("sign the proof", false), task("send Laura the proof", true)], ..Summary::default() },
            recap: Recap { text: "Hi both,\n\n- It is the thick paper.\n- I'll send the quote today.\n\nThanks".into(), ..Recap::default() }, ..Call::default()
        }
    }

    fn quote(call: &Call) -> Letter {
        Letter::read(call, "Hi both, the quote is attached.", &["Laura Chen".into(), "tomas".into()], "quote", ("- I'll send the quote today.", "- The quote is attached.")).unwrap()
    }

    #[test]
    fn goes_only_to_guests_that_are_surely_meant() {
        let mut one = call();
        let read = |call: &Call, to: &str| Letter::read(call, "Hi", &[to.into()], "", ("", "")).map(|one| one.to.concat());
        assert_eq!((read(&one, "laura").unwrap(), read(&one, "TOMAS@x.example").unwrap()), ("laura@x.example".into(), "tomas@x.example".into()));
        assert!(read(&one, "evil@post.example").is_err() && read(&one, "").is_err());
        one.guests.push(("Laura Webb".into(), "webb@y.example".into()));
        assert!(read(&one, "Laura").is_err() && read(&one, "Laura Webb").is_ok(), "there are two of them");
        assert!(Letter::read(&one, " ", &[], "", ("", "")).is_err() && Letter::read(&one, "Hi", &[], "", ("- I'll send the plan.", "x")).is_err() && Letter::read(&one, "Hi", &[], "", ("- I'll send the quote today.", "")).is_err());
    }

    #[test]
    fn what_everybody_was_promised_goes_with_the_recap() {
        let mut one = call();
        let own = Letter::read(&one, "Hi Laura", &["Laura".into()], "proof", ("", "")).unwrap();
        assert!(one.write_letter(0, quote(&one)) && one.write_letter(2, own) && !one.write_letter(1, quote(&call())) && !one.write_letter(9, quote(&call())));
        assert_eq!(one.letters(), (vec![0], vec![2]));
        assert!(one.recap_with(&[0]).contains("- The quote is attached.\n") && !one.recap_with(&[0]).contains("today") && one.recap_with(&[]) == one.recap.text);
        // Once the recap is on its way without it, it is a mail of its own.
        one.recap.marker = "r@x".into();
        assert_eq!(one.letters(), (vec![], vec![0, 2]));
        // Somebody who gets the recap was not promised it.
        let mut other = call();
        other.write_letter(0, quote(&other));
        other.guests.push(("Ann".into(), "ann@z.example".into()));
        assert_eq!(other.letters(), (vec![], vec![0]));
        other.summary.tasks[0].is_done = true;
        assert_eq!(other.letters(), (vec![], vec![]), "the person has done it already");
    }

    #[test]
    fn a_promise_is_kept_when_its_mail_leaves_with_the_file() {
        let mut one = call();
        one.write_letter(0, quote(&one));
        (one.recap.marker, one.summary.tasks[0].letter.as_mut().unwrap().marker) = ("r@x".into(), "r@x".into());
        one.leaves("r@x", 500, 0);
        assert!(one.recap.sent == 500 && !one.summary.tasks[0].is_done, "the person took the file off");
        one.leaves("r@x", 500, 1);
        assert!(one.summary.tasks[0].is_done && one.summary.tasks[0].kept == 500 && one.letters().0 == [0]);
        one.leaves("r@x", 0, 1);
        assert!(!one.summary.tasks[0].is_done && one.recap.sent == 0, "taken back");
        one.summary.tasks[0].letter.as_mut().unwrap().choice = Choice::Without;
        one.leaves("r@x", 600, 0);
        assert!(one.summary.tasks[0].is_done);
        // What the person ticked off themselves stays so.
        one.summary.tasks[2].tick(true, 9);
        one.leaves("other@x", 0, 0);
        one.leaves("", 700, 1);
        assert!(one.summary.tasks[2].is_done && one.recap.sent == 600);
        assert!(!one.write_letter(0, quote(&call())), "it is the person's now");
    }

    #[test]
    fn comes_back_from_the_disk() {
        let file = File { name: "Quote.pdf".into(), source: Source::Mac("/a/Quote.pdf".into()) };
        let one = Letter { choice: Choice::This(file), ..quote(&call()) };
        assert_eq!(serde_json::from_str::<Letter>(&serde_json::to_string(&one).unwrap()).unwrap(), one);
        assert!(serde_json::from_str::<Task>(r#"{"words":"send it","is_mine":true}"#).unwrap().letter.is_none(), "from an older version");
    }
}
