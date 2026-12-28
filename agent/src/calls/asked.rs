//! What a helper gets of the recorded calls when the person asks it about them: which ones have what they look for, and one of them as a whole. Each paragraph comes with its second, so that the answer
//! can lead to that moment.
use engine::when;
use serde_json::{Value, json};

use super::{Call, called};
use crate::clock;

/// So many calls at once if nobody says how many, and at most. So many paragraphs of each.
const USUAL: usize = 8;
const MOST: usize = 25;
const SHOWN: usize = 4;

/// What the person looks for.
#[derive(Clone, Debug, Default)]
pub struct Wish {
    pub words: String,
    /// A name, an address or a company.
    pub with: String,
    /// From the day of this moment on, and before the day of that one.
    pub since: Option<u32>,
    pub before: Option<u32>,
    pub limit: Option<usize>,
}

impl Call {
    /// Whether it is over, and somebody with this name, address or company was in it. The name is in small letters.
    fn is_with(&self, who: &str) -> bool {
        let has = |text: &str| text.to_lowercase().contains(who);
        who.is_empty() || has(&self.client) || self.guests.iter().any(|(name, address)| has(name) || has(address)) || self.names.values().chain(&self.people).any(|name| has(name))
    }

    /// The paragraphs with most of these words, in the order in which they were said.
    fn near(&self, words: &[String]) -> Vec<Value> {
        let mut all: Vec<(usize, usize, Value)> = self.spoken().into_iter().enumerate().filter_map(|(n, line)| {
            let low = line.words.to_lowercase();
            let count = words.iter().filter(|word| low.contains(&***word)).count();
            (count > 0).then(|| (count, n, json!({ "at": line.from as u32, "who": self.name(line.voice), "words": line.words })))
        }).collect();
        all.sort_by_key(|one| (std::cmp::Reverse(one.0), one.1));
        all.truncate(SHOWN);
        all.sort_by_key(|one| one.1);
        all.into_iter().map(|one| one.2).collect()
    }

    /// What names it, and what it was about.
    fn head(&self, mail: Option<u32>) -> Value {
        let mut head = json!({ "call": self.id, "title": self.title, "when": clock::written(self.start()), "minutes": (self.long / 60.0).ceil() as u32, "with": self.guests.iter().map(called).collect::<Vec<_>>(), "short": if self.summary.shareable() { &*self.summary.short } else { "" } });
        if !self.client.is_empty() {
            head["client"] = self.client.as_str().into();
        }
        if let Some(mail) = mail {
            head["mail"] = mail.into();
        }
        if self.is_one_sided() {
            head["one_side"] = "Only the microphone of the person was recorded. What the others said is missing, so do not say what they wanted or agreed to.".into();
        }
        head
    }
}

/// The calls that fit, out of `all`, which has the newest first. `mail` gives the conversation that a call belongs to.
pub fn find(all: &[Call], wish: &Wish, mail: impl Fn(&Call) -> Option<u32>) -> Value {
    let words: Vec<String> = wish.words.to_lowercase().split_whitespace().map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()).to_string()).filter(|word| !word.is_empty()).collect();
    let who = wish.with.trim().to_lowercase();
    let is_then = |call: &Call| wish.since.is_none_or(|since| call.start() >= when::midnight(since, 0)) && wish.before.is_none_or(|before| call.start() < when::midnight(before, 0));
    // One that is still going on has no end yet.
    let mut found: Vec<(usize, &Call)> = all.iter().filter(|call| call.end > 0 && is_then(call) && call.is_with(&who)).map(|call| {
        if words.is_empty() { return (0, call); }
        let text = super::searchable(call, false);
        (words.iter().filter(|word| text.contains(&***word)).count(), call)
    }).collect();
    // Speech is often written down with other letters, so where no call has all of the words those with the most of them have to do.
    let most = found.iter().map(|one| one.0).max().unwrap_or(0);
    found.retain(|one| one.0 == most && (most > 0 || words.is_empty()));
    let shown: Vec<Value> = found.iter().take(wish.limit.unwrap_or(USUAL).clamp(1, MOST)).map(|(_, call)| {
        let mut one = call.head(mail(call));
        if !words.is_empty() {
            one["found"] = call.near(&words).into();
        }
        one
    }).collect();
    let mut answer = json!({ "shown": shown.len(), "of": found.len(), "calls": shown });
    if most > 0 && most < words.len() {
        answer["note"] = "No call has all of these words. These have the most of them.".into();
    }
    answer
}

/// One call: everything that was written up, and what was said from this paragraph on.
pub fn whole(call: &Call, mail: Option<u32>, from: usize) -> Value {
    let (said, next) = call.page(from);
    let mut answer = if from == 0 { call.head(mail) } else { json!({ "call": call.id }) };
    if from == 0 && call.summary.shareable() {
        let point = |words: &str, at: Option<f32>| { let mut one = json!({ "words": words }); if let Some(at) = at { one["at"] = (at as u32).into(); } one };
        answer["topics"] = call.summary.parts().into_iter().map(|(name, points)| json!({ "name": name, "points": points.iter().map(|one| point(&one.words, one.at)).collect::<Vec<_>>() })).collect();
        answer["tasks"] = call.summary.tasks.iter().map(|task| {
            let mut one = point(&task.words, task.at);
            (one["who"], one["done"]) = (if task.is_mine { "You" } else { &task.who }.into(), task.is_done.into());
            if !task.by.is_empty() {
                one["by"] = task.by.as_str().into();
            }
            one
        }).collect();
    }
    answer["said"] = said.into();
    if let Some(next) = next {
        answer["next"] = next.into();
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calls::{Line, Point, Summary, Task, Topic, Voice};

    fn calls() -> Vec<Call> {
        let line = |from: f32, voice, words: &str| Line { from, till: from + 5.0, voice, words: words.into(), times: vec![] };
        let guest = |name: &str, address: &str| (name.to_string(), address.to_string());
        let day = |text: &str| clock::read(text).unwrap();
        let (paper, frame, on) = (day("2026-12-21T10:00"), day("2026-12-14T15:00"), day("2026-12-28T09:00"));
        vec![
            Call { id: on, title: "Going on".into(), guests: vec![guest("Laura Chen", "laura@chenandmoss.example")], ..Call::default() },
            Call {
                id: paper, end: paper + 900, long: 850.0, title: "Paper".into(), client: "chenandmoss.example".into(), guests: vec![guest("Laura Chen", "laura@chenandmoss.example"), guest("", "tomas@chenandmoss.example")], notes: "ask about oak".into(),
                lines: vec![line(3.0, Voice::Me, "Shall we talk about the price?"), line(20.0, Voice::Other(1), "The price can be 4,800 at most."), line(700.0, Voice::Other(1), "I tell the printer.")],
                names: [(1, "Laura Chen".to_string())].into(),
                summary: Summary {
                    transcript_only: true, short: "They take the uncoated paper.".into(), topics: vec![Topic { name: "Price".into(), points: vec![Point { words: "At most 4,800".into(), at: Some(20.4), ..Point::default() }] }],
                    tasks: vec![Task { who: "you".into(), words: "send the last page".into(), by: "Friday".into(), is_mine: true, is_done: true, ..Task::default() }], ..Summary::default()
                },
                ..Call::default()
            },
            Call { id: frame, end: frame + 900, long: 800.0, title: "Frame".into(), guests: vec![guest("Owen Moss", "owen@frames.example")], lines: vec![line(5.0, Voice::Me, "Oak would be my choice, and the price is the same.")], ..Call::default() },
        ]
    }

    #[test]
    fn finds_the_call_and_the_moment() {
        let all = calls();
        let find = |words: &str, with: &str| find(&all, &Wish { words: words.into(), with: with.into(), ..Wish::default() }, |call| (call.title == "Paper").then_some(7));
        let titles = |found: &Value| found["calls"].as_array().unwrap().iter().map(|one| one["title"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        let price = find("Price?", "");
        assert_eq!((titles(&price), &price["of"], &price["note"]), (vec!["Paper".to_string(), "Frame".into()], &json!(2), &Value::Null), "the newest first, and none that is still going on");
        let paper = &price["calls"][0];
        assert_eq!((&paper["mail"], &paper["client"], &paper["with"], &paper["when"]), (&json!(7), &json!("chenandmoss.example"), &json!(["Laura Chen", "tomas@chenandmoss.example"]), &json!(clock::written(all[1].id))));
        assert_eq!(paper["found"], json!([{ "at": 3, "who": "You", "words": "Shall we talk about the price?" }, { "at": 20, "who": "Laura Chen", "words": "The price can be 4,800 at most." }]));
        assert!(price["calls"][1]["one_side"].is_string() && paper["one_side"].is_null());
        assert_eq!((titles(&find("price", "laura")), titles(&find("", "FRAMES.example")), titles(&find("", "nobody")).len()), (vec!["Paper".to_string()], vec!["Frame".to_string()], 0));
        // Most of the words are better than nothing, and none of them is nothing.
        let some = find("price printer varnish", "");
        assert!(titles(&some) == ["Paper"] && some["note"].is_string());
        assert_eq!(find("varnish", "")["of"], 0);
    }

    #[test]
    fn keeps_to_the_days() {
        let all = calls();
        let between = |since: &str, before: &str| super::find(&all, &Wish { since: clock::read(since), before: clock::read(before), ..Wish::default() }, |_| None)["of"].clone();
        assert_eq!([between("2026-12-14", "2026-12-21"), between("2026-12-15", ""), between("", "2026-12-14"), between("", "")], [json!(1), json!(1), json!(0), json!(2)]);
        assert_eq!(super::find(&all, &Wish { limit: Some(1), ..Wish::default() }, |_| None)["shown"], 1);
    }

    #[test]
    fn private_notes_and_legacy_summaries_are_neither_searchable_nor_returned() {
        let mut call = calls().remove(1);
        call.summary.transcript_only = false;
        for word in ["oak", "uncoated", "friday", "page"] {
            let found = find(std::slice::from_ref(&call), &Wish { words: word.into(), ..Wish::default() }, |_| None);
            assert_eq!(found["of"], 0);
        }
        let one = whole(&call, None, 0);
        assert!(one["notes"].is_null() && one["topics"].is_null() && one["tasks"].is_null() && one["short"] == "");
        assert!(one["said"].is_string());
    }

    #[test]
    fn gives_a_call_with_its_seconds() {
        let one = whole(&calls()[1], None, 0);
        assert_eq!((&one["topics"], &one["notes"]), (&json!([{ "name": "Price", "points": [{ "words": "At most 4,800", "at": 20 }] }]), &Value::Null));
        assert_eq!(one["tasks"], json!([{ "words": "send the last page", "who": "You", "done": true, "by": "Friday" }]));
        assert!(one["said"].as_str().unwrap().contains("[20] Laura Chen: The price can be 4,800 at most.") && one["next"].is_null() && one["mail"].is_null());
        let rest = whole(&calls()[1], None, 2);
        assert!(rest["said"].as_str().unwrap().starts_with("[700]") && rest["title"].is_null() && rest["notes"].is_null());
    }
}
