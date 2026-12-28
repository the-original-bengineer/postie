//! What Claude has written, as the panel shows it: headings, points and words in bold, and conversations to press. The addresses of web pages stay plain words, so that no
//! answer leads anywhere else.
use crate::calls;
use crate::claude::{Goal, links};

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    Text,
    Head,
    /// So deep inside other points, and its number where they are counted.
    Point { deep: usize, number: Option<u32> },
    Code,
}

/// Words that look the same from the first to the last.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub words: String,
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    /// What a press on them opens.
    pub opens: Option<Goal>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub kind: Kind,
    pub runs: Vec<Run>,
    /// An empty line stands before it.
    pub apart: bool,
}

/// Behind the words that open a conversation.
const ARROW: &str = "\u{a0}\u{2197}";

/// Reads an answer, also one that is still being written.
pub fn read(text: &str) -> Vec<Block> {
    let (mut all, mut apart, mut fenced) = (vec![], false, false);
    for line in text.lines() {
        let bare = line.trim();
        if bare.starts_with("```") {
            fenced = !fenced;
            apart = true;
            continue;
        }
        if fenced {
            all.push(Block { kind: Kind::Code, runs: vec![Run { words: line.trim_end().into(), code: true, ..Run::default() }], apart });
            apart = false;
            continue;
        }
        // A line across, and a point of which only the sign is here yet.
        if bare.is_empty() || matches!(bare, "-" | "*" | "+") || bare.len() > 2 && bare.bytes().all(|c| matches!(c, b'-' | b'*' | b'_' | b'|' | b':' | b' ')) {
            apart |= !matches!(bare, "-" | "*" | "+") && !bare.starts_with('|');
            continue;
        }
        let deep = line.chars().take_while(|c| c.is_whitespace()).map(|c| if c == '\t' { 4 } else { 1 }).sum::<usize>().div_ceil(2).min(3);
        let (kind, rest) = kind(bare, deep);
        let row;
        let rest = if rest.starts_with('|') && rest.ends_with('|') && rest.len() > 1 {
            // The panel is too narrow for a table, so its cells stand behind each other.
            row = rest.trim_matches('|').split('|').map(str::trim).filter(|cell| !cell.is_empty()).collect::<Vec<_>>().join(" \u{b7} ");
            &row
        } else {
            rest
        };
        let mut runs = vec![];
        inline(rest, &Run::default(), &mut runs);
        all.push(Block { kind, runs: open(runs), apart });
        apart = false;
    }
    all
}

fn kind(line: &str, deep: usize) -> (Kind, &str) {
    let signs = line.bytes().take_while(|c| *c == b'#').count();
    if (1..=6).contains(&signs) && line[signs..].starts_with(' ') {
        return (Kind::Head, line[signs..].trim().trim_end_matches('#').trim_end());
    }
    if let Some(rest) = ["- ", "* ", "+ ", "\u{2022} "].iter().find_map(|sign| line.strip_prefix(sign)) {
        return (Kind::Point { deep, number: None }, rest.trim_start());
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=3).contains(&digits) && let Some(rest) = line[digits..].strip_prefix(". ").or_else(|| line[digits..].strip_prefix(") ")) {
        return (Kind::Point { deep, number: line[..digits].parse().ok() }, rest.trim_start());
    }
    (Kind::Text, line.strip_prefix("> ").unwrap_or(line))
}

fn put(words: &str, look: &Run, out: &mut Vec<Run>) {
    match out.last_mut() {
        _ if words.is_empty() => {}
        Some(last) if (last.bold, last.italic, last.code, last.opens) == (look.bold, look.italic, look.code, look.opens) => last.words.push_str(words),
        _ => out.push(Run { words: words.into(), ..look.clone() }),
    }
}

/// The signs inside a line. One that nothing closes is only a sign, but bold words that are still being written are bold already.
fn inline(text: &str, look: &Run, out: &mut Vec<Run>) {
    let mut from = 0;
    let mut at = 0;
    while let Some(sign) = text[at..].chars().next() {
        let rest = &text[at..];
        let next = at + sign.len_utf8();
        let is_word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        let before = text[..at].chars().next_back();
        // What stands inside, how it looks, and where the line goes on.
        let found: Option<(&str, Run, usize)> = match sign {
            '`' => rest[1..].find('`').filter(|end| *end > 0).map(|end| (&rest[1..=end], Run { code: true, ..look.clone() }, at + end + 2)),
            '*' | '_' if rest[1..].starts_with(sign) => {
                let two = &rest[..2];
                let inner = &rest[2..];
                let opens = inner.starts_with(|c: char| !c.is_whitespace() && c != sign) && !(sign == '_' && is_word(before));
                let bold = Run { bold: true, ..look.clone() };
                opens.then(|| match inner.find(two) {
                    Some(end) => (&inner[..end], bold, at + end + 4),
                    None => (inner, bold, text.len()),
                })
            }
            '*' | '_' => {
                let inner = &rest[1..];
                let end = inner.char_indices().find(|(n, c)| *c == sign && *n > 0 && !inner[..*n].ends_with(char::is_whitespace) && !(sign == '_' && is_word(inner[n + 1..].chars().next()))).map(|(n, _)| n);
                end.filter(|_| !inner.starts_with(char::is_whitespace) && !is_word(before)).map(|end| (&inner[..end], Run { italic: true, ..look.clone() }, at + end + 2))
            }
            '\\' if rest[1..].starts_with(|c: char| c.is_ascii_punctuation()) => {
                put(&text[from..at], look, out);
                from = next;
                at = next + 1;
                continue;
            }
            _ => None,
        };
        // "[words](address)": the words, and where they would lead.
        let page = if sign == '[' { rest.find("](").and_then(|middle| Some((&rest[1..middle], middle + 2, rest[middle..].find(')')? + middle))) } else { None };
        if let Some((inner, inside, end)) = found {
            put(&text[from..at], look, out);
            if inside.code { put(inner, &inside, out) } else { inline(inner, &inside, out) }
            (at, from) = (end, end);
        } else if let Some((words, start, end)) = page.filter(|(words, ..)| !words.is_empty() && !words.contains('[')) {
            put(&text[from..at], look, out);
            let address = &rest[start..end];
            inline(words, look, out);
            if address != words {
                put(&format!(" ({address})"), look, out);
            }
            (at, from) = (at + end + 1, at + end + 1);
        } else {
            at = next;
            // "**" that opens nothing is passed as a whole.
            if matches!(sign, '*' | '_') && text[at..].starts_with(sign) {
                at += 1;
            }
        }
    }
    put(&text[from..], look, out);
}

/// Claude writes #123 behind the name of a conversation. The person sees an arrow there, and the word before it opens it too. A number with no word before it stays. For a moment in a call they see its time.
fn open(runs: Vec<Run>) -> Vec<Run> {
    let mut out: Vec<Run> = vec![];
    for run in runs {
        if run.code {
            out.push(run);
            continue;
        }
        let mut at = 0;
        for (place, goal) in links(&run.words) {
            let mut before = &run.words[at..place.start];
            at = place.end;
            if let Goal::Call(_, Some(second)) = goal {
                put(before, &run, &mut out);
                out.push(Run { words: format!("{}{ARROW}", calls::clock(second as f32)), opens: Some(goal), ..run.clone() });
                continue;
            }
            // The brackets around a single number go with it.
            if before.ends_with('(') && run.words[at..].starts_with(')') {
                before = &before[..before.len() - 1];
                at += 1;
            }
            put(before, &run, &mut out);
            if !lead(&mut out, goal) {
                let words = if matches!(goal, Goal::Call(..)) { format!("the call{ARROW}") } else { goal.written() };
                out.push(Run { words, opens: Some(goal), ..run.clone() });
            }
        }
        put(&run.words[at..], &run, &mut out);
    }
    out
}

/// Lets the last word lead there, if there is one that leads nowhere yet.
fn lead(out: &mut Vec<Run>, goal: Goal) -> bool {
    // The space between the bold name and the number may be a run of its own.
    let gap = out.last().is_some_and(|last| last.words.trim().is_empty() && last.opens.is_none());
    let Some(n) = out.len().checked_sub(if gap { 2 } else { 1 }) else { return false };
    let last = &out[n];
    let words = last.words.trim_end();
    let from = words.rfind(char::is_whitespace).map_or(0, |at| at + words[at..].chars().next().map_or(1, char::len_utf8));
    if last.opens.is_some() || last.code || !words[from..].contains(char::is_alphanumeric) {
        return false;
    }
    let link = Run { words: format!("{}{ARROW}", &words[from..]), opens: Some(goal), ..last.clone() };
    let head = words[..from].to_string();
    out.truncate(n + 1);
    if head.is_empty() {
        out.pop();
    } else {
        out[n].words = head;
    }
    out.push(link);
    true
}

/// "Sonnet 5.5" for claude-sonnet-5-5, and the name itself for one that is built otherwise.
pub fn model(id: &str) -> String {
    let bare = id.strip_prefix("claude-").unwrap_or(id).split('[').next().unwrap_or_default();
    let (mut names, mut numbers) = (vec![], vec![]);
    for part in bare.split('-') {
        if part.bytes().all(|c| c.is_ascii_digit()) && !part.is_empty() {
            // Eight digits are the day on which it was made.
            if part.len() <= 2 {
                numbers.push(part);
            }
        } else if part != "latest" {
            names.push(part);
        }
    }
    match (&*names, &*numbers) {
        ([name], [_, ..]) if name.len() > 1 => format!("{}{} {}", name[..1].to_uppercase(), &name[1..], numbers.join(".")),
        _ => id.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A block as somebody would write it down: its kind, and each run with its looks.
    fn told(text: &str) -> Vec<String> {
        read(text).into_iter().map(|block| {
            let kind = match block.kind {
                Kind::Text => String::new(),
                Kind::Head => "H ".into(),
                Kind::Point { deep, number: None } => format!("{}- ", "  ".repeat(deep)),
                Kind::Point { deep, number: Some(n) } => format!("{}{n}. ", "  ".repeat(deep)),
                Kind::Code => "| ".into(),
            };
            let runs: String = block.runs.iter().map(|run| {
                let mut words = run.words.replace('\u{a0}', " ");
                for (on, sign) in [(run.code, "`"), (run.italic, "/"), (run.bold, "*")] {
                    if on {
                        words = format!("{sign}{words}{sign}");
                    }
                }
                run.opens.map_or(words.clone(), |goal| format!("<{}:{words}>", &goal.written()[1..]))
            }).collect();
            format!("{}{kind}{runs}", if block.apart { "~" } else { "" })
        }).collect()
    }

    #[test]
    fn reads_what_claude_writes() {
        let answer = "Three wait for you.\n\n## Do first\n- **Laura Webb** #41 wants a *yes* today.\n  - Two sizes\n- Tom holds the quote (#7)\n\n1. Reply\n2) Wait\n\n---\n`code` and **bold and `more`**";
        assert_eq!(told(answer), [
            "Three wait for you.", "~H Do first", "- *Laura *<41:*Webb \u{2197}*> wants a /yes/ today.", "  - Two sizes", "- Tom holds the <7:quote \u{2197}>", "~1. Reply", "2. Wait", "~`code` and *bold and **`more`*",
        ]);
    }

    #[test]
    fn a_number_opens_its_conversation() {
        assert_eq!(told("#12: Laura asks"), ["<12:#12>: Laura asks"]);
        assert_eq!(told("Both (#12, #13) wait"), ["Both (<12:#12>, <13:#13>) wait"]);
        assert_eq!(told("- #5"), ["- <5:#5>"]);
        assert_eq!(told("Laura #1 #2"), ["<1:Laura \u{2197}> <2:#2>"]);
        assert_eq!(told("It is `#12` and a#13"), ["It is `#12` and a#13"]);
        assert_eq!(told("From Jörg #8."), ["From <8:Jörg \u{2197}>."]);
        assert_eq!(told("Rome \u{2013} #8"), ["Rome \u{2013} <8:#8>"]);
    }

    #[test]
    fn a_moment_of_a_call_shows_its_time() {
        assert_eq!(told("Laura wants **oak** (#1798413456@95)."), ["Laura wants *oak* (<1798413456@95:01:35 \u{2197}>)."]);
        assert_eq!(told("In Winter panels #1798413456. (#1798413456)"), ["In Winter <1798413456:panels \u{2197}>. <1798413456:the call \u{2197}>"]);
    }

    #[test]
    fn a_sign_alone_is_only_a_sign() {
        for line in ["2 * 3 * 4", "snake_case_name and _x", "a ** b", "5 > 3", "Costs $5* today", "[not a link] (yet)", "#hashtag"] {
            assert_eq!(told(line), [line], "{line}");
        }
        assert_eq!(told(r"\*as it is\*"), ["*as it is*"]);
        // It is still being written.
        assert_eq!(told("- **Laura We"), ["- *Laura We*"]);
        assert_eq!(told("One\n-"), ["One"]);
        assert!(told("").is_empty() && told("\n\n").is_empty() && told("```").is_empty());
        for text in ["**", "*", "`", "[", "[a](", "\\", "|", "||", "__", "_é_", "**é", "é`é", "#", "(#1"] {
            read(text);
        }
    }

    #[test]
    fn a_web_page_stays_words() {
        assert_eq!(told("See [the page](https://bad.example/x) now"), ["See the page (https://bad.example/x) now"]);
        assert_eq!(told("[https://a.example](https://a.example)"), ["https://a.example"]);
        assert!(read("[#12](https://bad.example)").iter().flat_map(|block| &block.runs).all(|run| run.opens.is_none_or(|goal| goal == Goal::Mail(12))));
    }

    #[test]
    fn code_and_tables_are_readable() {
        assert_eq!(told("```\n  let a = \"**b**\";\n```\nAfter"), ["~| `  let a = \"**b**\";`", "~After"]);
        assert_eq!(told("| Who | When |\n|---|:-:|\n| Laura | Tue |"), ["Who \u{b7} When", "Laura \u{b7} Tue"]);
    }

    #[test]
    fn names_a_model() {
        assert_eq!(["claude-sonnet-5-5", "claude-opus-4-6[1m]", "claude-haiku-4-5-20251001", "claude-fable-5", "claude-3-5-sonnet-latest", "claude-"].map(model), ["Sonnet 5.5", "Opus 4.6", "Haiku 4.5", "Fable 5", "Sonnet 3.5", "claude-"]);
    }
}
