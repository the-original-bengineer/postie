//! What seems to be missing in a mail that is about to leave: a gap that somebody meant to fill, or a file that the text speaks of. In doubt nothing is, because a question that comes each time
//! is answered without reading it.

/// So long the words in a gap are, in letters. More is a remark in brackets.
const GAP: usize = 90;
/// What stands in brackets on purpose.
const MEANT: [&str; 8] = ["sic", "external", "extern", "edited", "redacted", "image", "picture", "link"];
/// Words that speak of a file which goes along.
const FILES: [&str; 14] = [
    "attach", "enclosed", "enclosing", "lampir", "anhang", "anbei", "angeh\u{e4}ngt", "pi\u{e8}ce jointe", "ci-joint", "adjunt", "allegat", "bijlage", "bijgevoegd", "em anexo",
];
/// And with these it is another one, or none.
const OTHERS: [&str; 26] = [
    "you attached", "you've attached", "you have attached", "you enclosed", "your attach", "please attach", "can you attach", "could you attach", "would you attach", "to attach your", "attach your", "any attach", "no attach",
    "without attach", "without an attach", "without the attach", "not attach", "n't attach", "never attach", "attached to your", "attached to yours", "he attached", "she attached", "they attached", "no enclosed", "an attachment from",
];

/// The gaps in a text, each as it stands there: "[Thursday or Friday?]", "{{name}}", "XXX" and "TODO".
pub fn gaps(text: &str) -> Vec<&str> {
    let mut all = vec![];
    for (opens, closes) in [("[", "]"), ("{{", "}}")] {
        let mut from = 0;
        while let Some(at) = text[from..].find(opens).map(|at| from + at) {
            let begins = at + opens.len();
            let Some(end) = text[begins..].find(closes).map(|end| begins + end) else { break };
            // Of brackets in brackets the inner ones count.
            if let Some(inner) = text[begins..end].rfind(opens) {
                from = begins + inner;
                continue;
            }
            let (words, rest) = (text[begins..end].trim(), &text[end + closes.len()..]);
            let is_link = rest.starts_with('(') || words.contains("://") || words.contains("cid:");
            let count = words.chars().count();
            if (2..=GAP).contains(&count) && words.contains(char::is_alphabetic) && !text[begins..end].contains('\n') && !is_link && !MEANT.contains(&&*words.to_lowercase()) {
                all.push((at, &text[at..end + closes.len()]));
            }
            from = end + closes.len();
        }
    }
    let mut at = 0;
    for word in text.split(|c: char| !c.is_alphanumeric()) {
        // The word in a gap is no gap of its own.
        if (word == "TODO" || word.len() >= 3 && word.bytes().all(|c| c == b'X')) && !all.iter().any(|(from, gap)| (*from..from + gap.len()).contains(&at)) {
            all.push((at, word));
        }
        at += word.len() + text[at + word.len()..].chars().next().map_or(0, char::len_utf8);
    }
    all.sort_unstable();
    all.into_iter().map(|(_, gap)| gap).collect()
}

/// The text says that a file goes along. What it says about a file of the others does not count.
pub fn speaks_of_file(text: &str) -> bool {
    let low = text.to_lowercase().replace('\u{2019}', "'");
    low.split_inclusive(['.', '!', '?', '\n', ';']).any(|line| {
        let line = OTHERS.iter().fold(line.to_string(), |line, other| line.replace(other, " "));
        FILES.iter().any(|word| line.contains(word))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_gaps_that_somebody_meant_to_fill() {
        assert_eq!(gaps("Hello Bram,\n[Thursday or Friday?] suits me. It costs [price] and {{name}} comes along. XXX boxes. TODO"), ["[Thursday or Friday?]", "[price]", "{{name}}", "XXX", "TODO"]);
        assert_eq!(gaps("See [one [the date] more]."), ["[the date]"]);
        assert_eq!(gaps("[XXX boxes]"), ["[XXX boxes]"], "one gap is told once");
        for text in [
            "", "Nothing [1] is missing [2], see [x].", "He wrote \"teh\" [sic].", "[our menu](https://example.com)", "[cid:part1.example]", "[...] and so on", "An open [bracket", "XL and XX and XXL shirts", "a list[0] of things", "A [\nlong one\n] over lines",
            "\u{1f600} [\u{1f600}\u{1f600}]",
        ] {
            assert_eq!(gaps(text), Vec::<&str>::new(), "{text}");
        }
        assert_eq!(gaps(&format!("[{}]", "word ".repeat(40))), Vec::<&str>::new(), "a remark in brackets is no gap");
    }

    #[test]
    fn hears_when_the_text_speaks_of_a_file() {
        for text in ["I've attached the plan.", "Please find the menu attached", "The offer is enclosed.", "Anbei die Liste.", "Ci-joint le devis.", "Thanks for the file you attached. My version is attached too."] {
            assert!(speaks_of_file(text), "{text}");
        }
        for text in ["Thanks, I read the plan that you attached.", "Your attachment did not open.", "Could you attach the photos?", "I can't open any attachments here.", "I didn\u{2019}t attach it on purpose.", "See you on Tuesday.", ""] {
            assert!(!speaks_of_file(text), "{text}");
        }
    }
}
