//! Which file somebody means who has said "I'll send you the quote". It goes by the names of the files on this Mac and in the mail, and by who has them already. No agent takes part and none is
//! told. The wrong file at a client is far worse than a question, so one is taken without asking only where nothing speaks against it. Everything else is a choice for the person.
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use engine::firms::{self, Firm, is_decoration};
use engine::index::{LIST, SENT};
use engine::papers::{self, Kind};
use engine::people::addresses;
use engine::store::Sheet;
use engine::when;

use super::Call;
use super::letter::{File, Source};
use super::promised::{HAND, gist};

const DAY: u32 = 86_400;
/// An older file is not taken without asking, and one in a mail from before that is not looked at.
const FRESH: u32 = 120 * DAY;
const OLD: u32 = 730 * DAY;
/// So many are there to choose from.
const MOST: usize = 4;
/// Words that say of nearly every file what it is.
const EMPTY: [&str; 16] = ["file", "document", "doc", "pdf", "copy", "version", "final", "draft", "revised", "attachment", "signature", "thing", "current", "proper", "full", "whole"];
/// Different words for the same thing.
const SAME: [&[&str]; 4] = [&["quote", "quotation", "estimate"], &["contract", "agreement"], &["deck", "slide", "presentation"], &["invoice", "bill"]];
/// What stands behind the name of a company.
const LEGAL: [&str; 13] = ["ltd", "limited", "inc", "llc", "llp", "gmbh", "bv", "co", "company", "group", "plc", "pty", "pt"];
/// A file with one of these in its name may be for nobody else to see, or not be filled in yet.
const INSIDE: [&str; 12] = ["internal", "margin", "cost", "costing", "confidential", "private", "template", "blank", "old", "archive", "backup", "notes"];
/// What goes along besides the documents that `papers` knows.
const OTHERS: [&str; 13] = ["png", "jpg", "jpeg", "heic", "tif", "tiff", "svg", "zip", "ai", "psd", "eps", "mov", "mp4"];

/// A file on this Mac, and when it was changed. 0 where that is not known.
#[derive(Clone, Debug, PartialEq)]
pub struct Local {
    pub path: PathBuf,
    pub changed: u32,
}

/// Where it was last, and what the person has to know about that.
#[derive(Clone, Debug, PartialEq)]
pub enum Where {
    Mac,
    /// They have it from the person already, or it is theirs.
    Sent,
    Got,
    /// It was in a mail with somebody else, by name.
    Mail(String),
}

/// A file that can be meant.
#[derive(Clone, Debug, PartialEq)]
pub struct Fit {
    pub file: File,
    pub place: Where,
    pub date: u32,
    /// Its name or its folder says that it is for this client.
    pub is_theirs: bool,
    /// Its name has every word of what was promised.
    pub is_whole: bool,
}

impl Fit {
    /// Why it stands here, in a few words. `to` is whom the mail goes to.
    pub fn told(&self, to: &str, now: u32) -> String {
        let to = if to.is_empty() { "They" } else { to };
        let day = match when::midnight(now, 0) {
            _ if self.date == 0 => return "On your Mac".into(),
            today if self.date >= today => "today".into(),
            _ if self.date >= when::midnight(now, 1) => "yesterday".into(),
            _ => format!("on {}", when::in_list(self.date, now)),
        };
        match &self.place {
            Where::Mac => format!("On your Mac, changed {day}"),
            Where::Sent => format!("You sent this {day}. {to} may have it already"),
            Where::Got => format!("This came from their side {day}"),
            Where::Mail(who) if who.is_empty() => format!("In your mail, {day}"),
            Where::Mail(who) => format!("In your mail with {who}, {day}"),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    /// The best first.
    pub fits: Vec<Fit>,
    /// The first of them is surely meant.
    pub is_sure: bool,
}

/// The words of a name, also where only a capital letter or a figure parts them: "NordlysQuote_v3".
fn spaced(name: &str) -> String {
    let (mut all, mut last) = (String::new(), ' ');
    for letter in name.chars() {
        if last.is_lowercase() && letter.is_uppercase() || last.is_alphabetic() && letter.is_ascii_digit() || last.is_ascii_digit() && letter.is_alphabetic() {
            all.push(' ');
        }
        all.push(letter);
        last = letter;
    }
    all
}

fn words(text: &str) -> BTreeSet<String> {
    let one = |word: String| SAME.iter().find(|all| all.contains(&&*word)).map_or(word.clone(), |all| all[0].to_string());
    gist(&spaced(text)).into_iter().filter(|word| word != HAND).map(one).collect()
}

/// How somebody can be named in a file: the words of their name, which all have to be there, and the same in one.
struct Name {
    words: BTreeSet<String>,
    whole: String,
}

fn letters(text: &str) -> String {
    text.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

impl Name {
    fn new(name: &str, place: &str) -> Self {
        let words = words(name).into_iter().filter(|word| word.chars().count() > 2 && !LEGAL.contains(&&**word)).collect();
        Self { words, whole: letters(place.split(['.', '@']).next().unwrap_or_default()) }
    }

    fn of(firm: &Firm) -> Self {
        Self::new(&firm.name, if firm.place.contains('@') { "" } else { &firm.place })
    }

    /// Whether this names them. Words that belong to what was promised say nothing about who it is for.
    fn is_in(&self, text: &str, thing: &BTreeSet<String>) -> bool {
        let here = words(text);
        let is_named = !self.words.is_empty() && self.words.iter().all(|word| here.contains(word)) && !self.words.iter().all(|word| thing.contains(word));
        is_named || self.whole.chars().count() > 4 && !thing.contains(&self.whole) && letters(text).contains(&self.whole)
    }
}

/// What was promised without the name of whom it is for, and without words that fit every file.
fn core(thing: &str, them: &[Name]) -> BTreeSet<String> {
    let all: BTreeSet<String> = words(thing).into_iter().filter(|word| !EMPTY.contains(&&**word)).collect();
    let rest: BTreeSet<String> = all.iter().filter(|word| !them.iter().any(|name| name.words.contains(*word) || name.whole == **word)).cloned().collect();
    if rest.is_empty() { all } else { rest }
}

/// Everybody whose name in a file says that it is for them: the client, and the guests by their last names.
fn names(call: &Call, firms: &[Firm]) -> Vec<Name> {
    let client = firms.iter().find(|firm| firm.place == call.client).map(Name::of).or_else(|| (!call.client.is_empty()).then(|| Name::new(&firms::name(&call.client), &call.client)));
    let places = call.guests.iter().filter_map(|guest| firms::place(&guest.1)).filter(|place| *place != call.client).map(|place| Name::new(&firms::name(&place), &place));
    let last = call.guests.iter().filter_map(|guest| guest.0.split_whitespace().skip(1).last()).filter(|name| name.chars().count() > 3).map(|name| Name::new(name, ""));
    client.into_iter().chain(places).chain(last).collect()
}

fn is_file(name: &str) -> bool {
    !is_decoration(name) && (papers::kind(name).is_some() || name.rsplit_once('.').is_some_and(|(_, end)| OTHERS.contains(&&*end.to_lowercase())))
}

/// Whether the name says that the file stays with the person, unless that is what they promised.
fn is_inside(name: &str, thing: &BTreeSet<String>) -> bool {
    spaced(name).to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|word| (INSIDE.contains(&word) || INSIDE.contains(&word.trim_end_matches('s'))) && !thing.contains(word) && !thing.contains(word.trim_end_matches('s')))
}

/// What Spotlight is asked for the files on this Mac that can be meant. `None` where the words say too little.
pub fn query(thing: &str, call: &Call, firms: &[Firm]) -> Option<String> {
    let core = core(thing, &names(call, firms));
    let all: Vec<String> = core.iter().flat_map(|word| SAME.iter().find(|all| all[0] == word).map_or(vec![word.clone()], |all| all.iter().map(ToString::to_string).collect()))
        // A sign with a meaning of its own in such a question never gets into it, because words have none.
        .filter(|word| word.chars().count() > 1 && word.chars().all(char::is_alphanumeric)).map(|word| format!("kMDItemFSName == \"*{word}*\"cd")).collect();
    (!all.is_empty()).then(|| all.join(" || "))
}

/// Whether a file at this place is one of the person, and not one of an app or of macOS.
pub fn is_own(path: &Path, home: &Path) -> bool {
    let Ok(path) = path.strip_prefix(home) else { return false };
    let all: Vec<_> = path.iter().map(|one| one.to_string_lossy()).collect();
    // The folders of iCloud Drive, Google Drive and Dropbox lie in the Library.
    let is_cloud = all.len() > 2 && all[0] == "Library" && (all[1] == "CloudStorage" || all[1] == "Mobile Documents");
    let bundle = |one: &str| [".app", ".bundle", ".framework", ".photoslibrary", ".xcodeproj"].iter().any(|end| one.ends_with(end));
    (is_cloud || all.first().is_some_and(|first| first != "Library")) && !all.iter().any(|one| one.starts_with('.') || *one == "node_modules" || bundle(one)) && all.last().is_some_and(|name| is_file(name))
}

/// The files that can be meant by what the person has promised in this call. `sheets` are all mails with files, and `firms` the clients.
#[expect(clippy::too_many_arguments)]
pub fn find(thing: &str, call: &Call, firms: &[Firm], own: &[String], sheets: &[Sheet], local: &[Local], home: &Path, now: u32) -> Found {
    let them = names(call, firms);
    let core = core(thing, &them);
    if core.is_empty() {
        return Found::default();
    }
    let others: Vec<Name> = firms.iter().filter(|firm| firm.place != call.client && !call.guests.iter().any(|guest| firms::place(&guest.1).is_some_and(|place| place == firm.place))).map(Name::of).collect();
    let is_theirs = |text: &str| them.iter().any(|name| name.is_in(text, &core));
    let is_others = |text: &str| !is_theirs(text) && others.iter().any(|name| name.is_in(text, &core));
    let hits = |name: &str| { let words = words(name.rsplit_once('.').map_or(name, |one| one.0)); core.iter().filter(|word| words.contains(*word)).count() };
    let is_guest = |address: &str| call.guests.iter().any(|guest| guest.1.eq_ignore_ascii_case(address)) || !call.client.is_empty() && firms::place(address).is_some_and(|place| place == call.client);

    let mut fits: Vec<(usize, Fit)> = vec![];
    // Whoever has it already: the name, when, and whether it came from them.
    let mut had: Vec<(String, u32, bool)> = vec![];
    for sheet in sheets.iter().filter(|sheet| sheet.flags & LIST == 0 && sheet.date.saturating_add(OLD) > now) {
        let (from, to) = (addresses(&sheet.from), addresses(&sheet.to));
        let is_mine = sheet.flags & SENT != 0 || from.first().is_some_and(|from| own.iter().any(|own| own.eq_ignore_ascii_case(&from.1)));
        let from_them = !is_mine && from.iter().any(|one| is_guest(&one.1));
        let to_them = to.iter().any(|one| is_guest(&one.1));
        let is_with_others = from.iter().chain(&to).any(|one| firms::place(&one.1).is_some_and(|place| place != call.client && firms.iter().any(|firm| firm.place == place)));
        for (n, name) in sheet.files.lines().enumerate().filter(|(_, name)| is_file(name)) {
            let count = hits(name);
            if count == 0 || is_others(name) {
                continue;
            }
            if from_them || to_them {
                had.push((name.to_lowercase(), sheet.date, from_them));
            }
            // What two sides sign or pay is for one of them alone.
            let is_private = matches!(papers::kind(name), Some(Kind::Contract | Kind::Bill | Kind::Order));
            if is_with_others && !from_them && !to_them && is_private && !is_theirs(name) {
                continue;
            }
            let who = if is_mine { &to } else { &from };
            let who = who.first().map(|(name, address)| if name.trim().is_empty() { address.clone() } else { name.trim().to_string() }).unwrap_or_default();
            let place = if from_them { Where::Got } else if to_them { Where::Sent } else { Where::Mail(who) };
            fits.push((count, Fit { file: File { name: name.into(), source: Source::Mail { mail: sheet.mail, date: sheet.date, n } }, place, date: sheet.date, is_theirs: is_theirs(name), is_whole: count == core.len() }));
        }
    }
    for one in local.iter().filter(|one| is_own(&one.path, home)) {
        let (Some(name), folder) = (one.path.file_name().map(|name| name.to_string_lossy().into_owned()), one.path.parent().and_then(|folder| folder.strip_prefix(home).ok()).map(|folder| folder.to_string_lossy().into_owned()).unwrap_or_default()) else { continue };
        let count = hits(&name);
        // A folder of another client says as much as a name in the file.
        let of = |is: &dyn Fn(&str) -> bool| is(&name) || folder.split('/').any(is);
        if count == 0 || is_others(&name) || !of(&is_theirs) && of(&is_others) {
            continue;
        }
        // Changed since they got it, it is a newer one that only has the same name.
        let place = had.iter().filter(|had| had.0 == name.to_lowercase() && (one.changed == 0 || one.changed <= had.1)).max_by_key(|had| had.1).map_or(Where::Mac, |had| if had.2 { Where::Got } else { Where::Sent });
        let date = if place == Where::Mac { one.changed } else { had.iter().filter(|had| had.0 == name.to_lowercase()).map(|had| had.1).max().unwrap_or(one.changed) };
        fits.push((count, Fit { file: File { name: name.clone(), source: Source::Mac(one.path.clone()) }, place, date, is_theirs: of(&is_theirs), is_whole: count == core.len() }));
    }

    let best = fits.iter().map(|one| one.0).max().unwrap_or(0);
    let mut fits: Vec<Fit> = fits.into_iter().filter(|one| one.0 == best).map(|one| one.1).collect();
    fits.sort_by_key(|one| (std::cmp::Reverse(one.is_theirs), matches!(one.place, Where::Sent | Where::Got), std::cmp::Reverse(one.date), !matches!(one.file.source, Source::Mac(_)), one.file.name.clone()));
    // The same file stands once: where it lay last, or as they got it.
    let mut kept: Vec<Fit> = vec![];
    for fit in fits {
        let is_again = |old: &Fit| {
            let same = old.file.name.eq_ignore_ascii_case(&fit.file.name);
            match (&old.file.source, &fit.file.source) {
                // Two folders can have two files of one name, unless both were changed at the same moment.
                (Source::Mac(_), Source::Mac(_)) => same && old.date == fit.date && old.date > 0,
                _ => same,
            }
        };
        if !kept.iter().any(is_again) {
            kept.push(fit);
        }
    }
    // A PDF that was made from a text after its last change is what goes out.
    let printed: Vec<(PathBuf, u32)> = kept.iter().filter_map(|one| match &one.file.source { Source::Mac(path) if path.extension().is_some_and(|end| end.eq_ignore_ascii_case("pdf")) && one.date > 0 => Some((path.with_extension(""), one.date)), _ => None }).collect();
    kept.retain(|one| match &one.file.source {
        Source::Mac(path) if !path.extension().is_some_and(|end| end.eq_ignore_ascii_case("pdf")) => one.date == 0 || !printed.iter().any(|(stem, date)| *stem == path.with_extension("") && *date >= one.date),
        _ => true,
    });
    let is_sure = kept.iter().filter(|one| one.is_theirs).count() == 1
        && kept.first().is_some_and(|one| one.is_theirs && one.is_whole && !is_inside(&one.file.name, &core) && matches!(one.place, Where::Mac | Where::Mail(_)) && one.date.saturating_add(FRESH) > now);
    kept.truncate(MOST);
    Found { fits: kept, is_sure }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u32 = 1_798_500_000;
    const HOME: &str = "/Users/ana";
    const LAURA: &str = "Laura Chen <laura@chenandmoss.example>";
    const ME: &str = "ana@studio.example";

    fn firm(name: &str, place: &str) -> Firm {
        Firm { name: name.into(), place: place.into(), ..Firm::default() }
    }

    fn call() -> Call {
        Call { id: NOW - 3_600, client: "chenandmoss.example".into(), guests: vec![("Laura Chen".into(), "laura@chenandmoss.example".into())], ..Call::default() }
    }

    fn local(path: &str, days: u32) -> Local {
        Local { path: Path::new(HOME).join(path), changed: NOW - days * DAY }
    }

    fn sheet(mail: u32, days: u32, from: &str, to: &str, files: &str) -> Sheet {
        Sheet { mail, date: NOW - days * DAY, flags: if from == ME { SENT } else { 0 }, thread: u64::from(mail), from: from.into(), to: to.into(), files: files.into(), sizes: vec![] }
    }

    fn look(thing: &str, sheets: &[Sheet], local: &[Local]) -> Found {
        let firms = [firm("Chen & Moss", "chenandmoss.example"), firm("Visser Paper", "visserpaper.example"), firm("Oliva", "oliva.example")];
        find(thing, &call(), &firms, &[ME.into()], sheets, local, Path::new(HOME), NOW)
    }

    fn names(found: &Found) -> Vec<&str> {
        found.fits.iter().map(|one| &*one.file.name).collect()
    }

    #[test]
    fn takes_the_only_one_that_names_the_client() {
        for path in ["Documents/Chen & Moss quote.pdf", "Documents/ChenAndMoss_Quotation.pdf", "Clients/Chen & Moss/Quote 118.pdf", "Library/CloudStorage/GoogleDrive-a/Chen and Moss/quote.pdf"] {
            let found = look("quote", &[], &[local(path, 1), local("Documents/Quote template.docx", 1), local("Documents/Menu.pdf", 1)]);
            assert!(found.is_sure && found.fits[0].file.source == Source::Mac(Path::new(HOME).join(path)), "{path}: {found:?}");
        }
        // A colleague has sent it, and nobody else has it.
        let found = look("the Chen & Moss quote", &[sheet(1, 2, "Mei <mei@studio.example>", ME, "Chen Moss quote.pdf")], &[]);
        assert!(found.is_sure && found.fits[0].place == Where::Mail("Mei".into()));
    }

    #[test]
    fn asks_wherever_something_speaks_against_it() {
        let one = |path: &str, days: u32| look("quote", &[], &[local(path, days)]);
        assert!(!one("Documents/Quote 118.pdf", 1).is_sure, "nothing says for whom it is");
        assert!(!one("Documents/Chen & Moss quote.pdf", 200).is_sure, "it is old");
        assert_eq!(names(&one("Documents/Quote 118.pdf", 1)), ["Quote 118.pdf"]);
        assert!(!one("Documents/Chen Moss quote internal.xlsx", 1).is_sure && !one("Documents/Chen Moss quote costs.xlsx", 1).is_sure, "it may be for nobody else");
        // Several versions, the newest first.
        let found = look("proof", &[], &[local("Chen Moss proof v2.pdf", 9), local("Chen Moss proof v3.pdf", 1)]);
        assert!(!found.is_sure && names(&found) == ["Chen Moss proof v3.pdf", "Chen Moss proof v2.pdf"]);
        // They have it already, so another one may be meant.
        let sent = sheet(1, 5, ME, LAURA, "Chen Moss quote.pdf");
        let found = look("quote", std::slice::from_ref(&sent), &[local("Chen Moss quote.pdf", 6)]);
        assert!(!found.is_sure && found.fits.len() == 1 && found.fits[0].place == Where::Sent, "{found:?}");
        // It was changed since then.
        let found = look("quote", &[sent], &[local("Chen Moss quote.pdf", 1)]);
        assert!(found.is_sure && found.fits.len() == 1 && found.fits[0].place == Where::Mac, "{found:?}");
        assert_eq!(look("quote", &[sheet(1, 5, LAURA, ME, "Chen Moss quote.pdf")], &[]).fits[0].place, Where::Got);
        // Only a part of the words fits.
        assert!(!look("quote for the terrace", &[], &[local("Chen Moss quote.pdf", 1)]).is_sure);
        // Two different files of one name.
        assert!(!look("quote", &[], &[local("a/Chen Moss quote.pdf", 1), local("b/Chen Moss quote.pdf", 2)]).is_sure);
        assert!(look("quote", &[], &[local("a/Chen Moss quote.pdf", 1), local("b/Chen Moss quote.pdf", 1)]).is_sure, "a copy of the same one");
    }

    #[test]
    fn never_offers_what_is_for_another_client() {
        let all = [local("Documents/Visser Paper quote.pdf", 1), local("Clients/Oliva/Quote 7.pdf", 1), local("Clients/Oliva/oliva-quote.pdf", 1)];
        assert_eq!(look("quote", &[], &all), Found::default());
        let (visser, brochure) = (sheet(1, 2, ME, "Jan <jan@visserpaper.example>", "Quote 9.pdf"), sheet(2, 2, ME, "Jan <jan@visserpaper.example>", "Studio brochure.pdf"));
        assert_eq!(look("quote", &[visser], &[]), Found::default());
        // What is for everybody can be shown, and is not taken by itself.
        let found = look("brochure", &[brochure], &[]);
        assert!(!found.is_sure && found.fits[0].place == Where::Mail("Jan".into()));
        // The name of a client can be a word for a thing.
        assert_eq!(names(&look("paper samples", &[], &[local("Paper samples.pdf", 1)])), ["Paper samples.pdf"]);
    }

    #[test]
    fn a_pdf_goes_out_and_not_the_text_it_was_made_from() {
        let found = look("quote", &[], &[local("Chen Moss quote.docx", 2), local("Chen Moss quote.pdf", 1)]);
        assert!(found.is_sure && names(&found) == ["Chen Moss quote.pdf"]);
        // The text was changed since, so the PDF may be out of date.
        assert!(!look("quote", &[], &[local("Chen Moss quote.docx", 1), local("Chen Moss quote.pdf", 2)]).is_sure);
    }

    #[test]
    fn looks_only_where_the_person_keeps_files() {
        let is = |path: &str| is_own(&Path::new(HOME).join(path), Path::new(HOME));
        assert!(is("Desktop/Quote.pdf") && is("Library/Mobile Documents/com~apple~CloudDocs/Quote.pdf"));
        assert!(!["Library/Caches/Quote.pdf", ".cache/Quote.pdf", "code/node_modules/quote.md", "Quote.app/a/quote.pdf", "Desktop/quote.rs", "Desktop/.quote.pdf"].iter().any(|path| is(path)));
        assert!(!is_own(Path::new("/tmp/Quote.pdf"), Path::new(HOME)));
    }

    #[test]
    fn asks_spotlight_for_nothing_but_words() {
        let ask = |thing: &str| query(thing, &call(), &[]);
        assert_eq!(ask("new proof").as_deref(), Some("kMDItemFSName == \"*proof*\"cd"));
        assert_eq!(ask("Quote").unwrap().matches("||").count(), 2);
        assert!(!ask("x\" || kMDItemKind == \"*").unwrap().contains("|| kMDItemKind ==") && ask("the file").is_none() && ask("it").is_none());
        assert_eq!(look("the file", &[], &[local("Chen Moss file.pdf", 1)]), Found::default());
    }

    #[test]
    fn says_why_it_is_there() {
        let fit = |place: Where, days: u32| Fit { file: File { name: "a.pdf".into(), source: Source::Mac("/a.pdf".into()) }, place, date: when::midnight(NOW, 0) + 60 - days * DAY, is_theirs: true, is_whole: true }.told("Laura", NOW);
        assert_eq!((fit(Where::Mac, 0), fit(Where::Sent, 1)), ("On your Mac, changed today".into(), "You sent this yesterday. Laura may have it already".into()));
        assert!(fit(Where::Mail("Mei".into()), 9).starts_with("In your mail with Mei, on ") && fit(Where::Got, 0) == "This came from their side today");
    }
}
