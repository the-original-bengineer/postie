//! The documents that went back and forth: contracts, decks, PDFs and the like, by the company that they are with. Several versions of one document stand together, the newest on top. What counts as
//! a version is told by the names, so nothing has to be opened or fetched for it.
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::firms::{Firm, is_decoration, place};
use crate::index::{DRAFT, GONE, LIST, SENT, SPAM, TRASH};
use crate::people::addresses;
use crate::store::{Sheet, Store};

type Result<T> = rusqlite::Result<T>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Contract,
    Deck,
    Pdf,
    Document,
    Table,
}

impl Kind {
    /// With what the person reads for all of them.
    pub const ALL: [(Self, &str); 5] = [(Self::Contract, "Contracts"), (Self::Deck, "Decks"), (Self::Pdf, "PDFs"), (Self::Document, "Documents"), (Self::Table, "Sheets")];
}

/// One file of one mail.
#[derive(Clone, Debug, PartialEq)]
pub struct Paper {
    pub mail: u32,
    /// Which of the files of that mail it is.
    pub n: usize,
    pub date: u32,
    pub name: String,
    /// Who sent it, by name or else by address. Empty for the person themselves.
    pub from: String,
}

/// A document with all of its versions, the newest first.
#[derive(Clone, Debug, PartialEq)]
pub struct Work {
    pub kind: Kind,
    pub papers: Vec<Paper>,
}

/// The documents with one company, or with one person who belongs to none.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shelf {
    /// As `firms::place` has it, or an address.
    pub place: String,
    /// They are among the clients.
    pub is_client: bool,
    pub works: Vec<Work>,
}

/// Words in the name of what two sides sign.
const CONTRACT: [&str; 22] = [
    "contract", "contracts", "agreement", "nda", "sow", "msa", "addendum", "amendment", "lease", "deed", "subcontract", "workorder", "engagement", "terms", "dpa", "vertrag", "contrat", "contrato", "contratto", "overeenkomst", "kontrak", "perjanjian",
];
const DECK: [&str; 7] = ["deck", "pitch", "slides", "slide", "presentation", "keynote", "slidedeck"];
/// What somebody adds to the name of a document that is there already.
const VERSION: [&str; 34] = [
    "version", "ver", "rev", "revision", "revised", "final", "finale", "draft", "signed", "unsigned", "executed", "countersigned", "copy", "clean", "redline", "redlined", "marked", "markup", "tracked", "changes", "comments", "commented",
    "edited", "edits", "updated", "update", "latest", "new", "first", "second", "third", "fourth", "fifth", "compressed",
];
/// Of these there is a new one each time, and none is a version of the one before.
const EACH: [&str; 20] = [
    "invoice", "receipt", "statement", "minutes", "notes", "report", "weekly", "monthly", "timesheet", "agenda", "payslip", "rechnung", "factura", "facture", "ticket", "booking", "order", "quote", "remittance", "newsletter",
];
/// Names that say nothing.
const NOTHING: [&str; 16] = ["scan", "scanned", "document", "doc", "file", "untitled", "attachment", "pdf", "image", "img", "page", "download", "letter", "form", "output", "print"];
const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

/// The words of a name in small letters, without what stands behind the last point.
fn words(name: &str) -> (Vec<String>, String) {
    let low = name.to_lowercase();
    let (stem, end) = low.rsplit_once('.').filter(|(_, end)| (1..=8).contains(&end.len()) && end.chars().all(char::is_alphanumeric)).unwrap_or((&low, ""));
    (stem.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).map(String::from).collect(), end.into())
}

/// What kind of document this is by its name. Pictures, archives and the like are none.
pub fn kind(name: &str) -> Option<Kind> {
    if is_decoration(name) {
        return None;
    }
    let (words, end) = words(name);
    let has = |all: &[&str]| words.iter().any(|word| all.contains(&&**word));
    let is_contract = has(&CONTRACT) || words.windows(3).any(|three| three == ["statement", "of", "work"]);
    match &*end {
        "ppt" | "pptx" | "key" | "odp" => Some(Kind::Deck),
        "xls" | "xlsx" | "xlsm" | "csv" | "numbers" | "ods" => Some(Kind::Table),
        "pdf" | "doc" | "docx" | "pages" | "odt" | "rtf" if is_contract => Some(Kind::Contract),
        "pdf" if has(&DECK) => Some(Kind::Deck),
        "pdf" => Some(Kind::Pdf),
        "doc" | "docx" | "pages" | "odt" | "rtf" | "txt" | "md" => Some(Kind::Document),
        _ => None,
    }
}

fn number(word: &str) -> Option<u32> {
    word.parse().ok()
}

/// What stays the same in the name when somebody sends the next version of it. `None` for a name that stands for itself.
fn stem(name: &str) -> Option<String> {
    let (all, _) = words(name);
    if all.iter().any(|word| EACH.contains(&&**word)) {
        return None;
    }
    let is_month = |word: &str| MONTHS.iter().any(|month| word.starts_with(month) && word.len() < 10 && word.chars().all(char::is_alphabetic));
    let is_year = |word: &str| word.len() == 4 && number(word).is_some_and(|year| (1990..2100).contains(&year));
    let is_small = |word: &str| word.len() < 3 && number(word).is_some();
    let mut kept: Vec<&str> = vec![];
    let mut n = 0;
    while n < all.len() {
        let (word, next) = (&*all[n], all.get(n + 1).map_or("", |word| word));
        let last = all.get(n + 2).map_or("", |word| word);
        // "2026 12 27", "27 12 2026" and "27 Dec 2026", or without the year.
        let long = if is_year(word) && is_small(next) && is_small(last) || is_small(word) && (is_small(next) || is_month(next)) && is_year(last) || is_month(word) && is_small(next) && is_year(last) {
            3
        } else if is_small(word) && is_month(next) && !kept.is_empty() || is_month(word) && (is_small(next) || is_year(next)) && !kept.is_empty() {
            2
        } else {
            0
        };
        if long > 0 {
            n += long;
            continue;
        }
        let numbered = |begin: &str| word.strip_prefix(begin).is_some_and(|rest| !rest.is_empty() && rest.len() < 4 && number(rest).is_some());
        let is_date = word.len() == 8 && number(word).is_some_and(|date| (1990_01_01..2100_01_01).contains(&date));
        if VERSION.contains(&word) || matches!(word, "v" | "r") {
            // "Version 3" and "v 3"
            n += if is_small(next) && !matches!(word, "first" | "second" | "third" | "fourth" | "fifth" | "new") { 2 } else { 1 };
            continue;
        }
        if !(numbered("v") || numbered("r") || numbered("rev") || numbered("ver") || is_date) {
            kept.push(word);
        }
        n += 1;
    }
    // "Offer (2)" is what a Mac calls the second file of that name.
    if name.trim_end().rsplit_once('.').map_or(name, |one| one.0).ends_with(')') && kept.len() > 1 && kept.last().is_some_and(|word| is_small(word)) {
        kept.pop();
    }
    let says_nothing = kept.iter().all(|word| NOTHING.contains(word) || number(word).is_some());
    (!says_nothing).then(|| kept.join(" "))
}

/// Puts the files together, those with clients first and in their order, then the others with whoever sent something last at the front.
pub fn shelves(sheets: Vec<Sheet>, firms: &[Firm], own: &[String]) -> Vec<Shelf> {
    let mine: Vec<String> = own.iter().filter_map(|own| place(own)).collect();
    let is_own = |address: &str| own.iter().any(|own| own.eq_ignore_ascii_case(address));
    let mut all: HashMap<String, Vec<(Paper, u64, Option<u32>)>> = HashMap::new();
    for sheet in sheets {
        let from = addresses(&sheet.from).into_iter().next().unwrap_or_default();
        let is_mine = sheet.flags & SENT != 0 || is_own(&from.1);
        let there: Vec<String> = std::iter::once(from.1.clone()).filter(|_| !is_mine).chain(addresses(&sheet.to).into_iter().map(|one| one.1)).collect();
        let client = there.iter().filter_map(|address| place(address)).find(|place| firms.iter().any(|firm| firm.place == *place));
        let whose = match client {
            Some(place) => place,
            // What the person or somebody of their own company sent to nobody in particular stays out.
            // Nor does what comes with a newsletter belong to anybody.
            None if is_mine || sheet.flags & LIST != 0 || place(&from.1).is_some_and(|place| mine.contains(&place)) => continue,
            None => place(&from.1).unwrap_or_else(|| from.1.to_lowercase()),
        };
        for (n, name) in sheet.files.lines().enumerate().filter(|(_, name)| kind(name).is_some()) {
            let from = if is_mine { String::new() } else if from.0.trim().is_empty() { from.1.clone() } else { from.0.trim().into() };
            all.entry(whose.clone()).or_default().push((Paper { mail: sheet.mail, n, date: sheet.date, name: name.into(), from }, sheet.thread, sheet.sizes.get(n).copied().filter(|size| *size > 0)));
        }
    }
    let mut shelves: Vec<Shelf> = all.into_iter().map(|(place, papers)| Shelf { is_client: firms.iter().any(|firm| firm.place == place), works: works(papers), place }).filter(|shelf| !shelf.works.is_empty()).collect();
    let newest = |shelf: &Shelf| shelf.works.first().and_then(|work| work.papers.first()).map_or(0, |paper| paper.date);
    shelves.sort_by_key(|shelf| (firms.iter().position(|firm| firm.place == shelf.place).unwrap_or(usize::MAX), std::cmp::Reverse(newest(shelf)), shelf.place.clone()));
    shelves
}

/// Puts the versions of each document together, the newest first, and so are the documents.
fn works(mut papers: Vec<(Paper, u64, Option<u32>)>) -> Vec<Work> {
    papers.sort_by_key(|one| (one.0.date, one.0.mail, one.0.n));
    // Whoever answers or passes something on sends the same file once more. That is no newer version, so only the first one counts.
    let mut seen: HashSet<(String, u32)> = HashSet::new();
    let mut threads: HashMap<(String, u64), bool> = HashMap::new();
    papers.retain(|(paper, thread, size)| {
        let name = paper.name.to_lowercase();
        let is_again = match size {
            Some(size) => !seen.insert((name.clone(), *size)),
            None => threads.contains_key(&(name.clone(), *thread)),
        };
        threads.insert((name, *thread), true);
        !is_again
    });
    let mut all: BTreeMap<String, Vec<Paper>> = BTreeMap::new();
    for (paper, ..) in papers {
        let key = stem(&paper.name).unwrap_or_else(|| format!("\u{0}{}\u{0}{}", paper.mail, paper.n));
        all.entry(key).or_default().push(paper);
    }
    let mut works: Vec<Work> = all.into_values().map(|mut papers| {
        papers.reverse();
        // A signed PDF of a contract that was a text before is still a contract.
        let kind = papers.iter().filter_map(|paper| kind(&paper.name)).min().filter(|kind| *kind <= Kind::Deck).or_else(|| kind(&papers[0].name)).unwrap_or(Kind::Pdf);
        Work { kind, papers }
    }).collect();
    works.sort_by_key(|work| (std::cmp::Reverse(work.papers[0].date), work.papers[0].mail, work.papers[0].n));
    works
}

/// Everything that lies in Trash or Spam, or was never sent, is not among them.
pub fn all(store: &Store, firms: &[Firm]) -> Result<Vec<Shelf>> {
    let own: Vec<String> = store.accounts()?.into_iter().map(|own| own.address).collect();
    Ok(shelves(store.sheets(GONE | TRASH | SPAM | DRAFT)?, firms, &own))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_what_kind_it_is() {
        let of = |name: &str| kind(name);
        assert_eq!([of("NDA Casa Oliva.pdf"), of("Statement of Work 3.docx"), of("Service agreement_signed.pdf")], [Some(Kind::Contract); 3]);
        assert_eq!([of("Pitch deck.pdf"), of("Q3.pptx"), of("Spring.key")], [Some(Kind::Deck); 3]);
        assert_eq!([of("Menu.pdf"), of("Notes.docx"), of("Budget.xlsx"), of("Statement 12.pdf")], [Some(Kind::Pdf), Some(Kind::Document), Some(Kind::Table), Some(Kind::Pdf)]);
        assert_eq!([of("photo.jpg"), of("all.zip"), of("invite.ics"), of("image001.png"), of("no end")], [None; 5]);
    }

    #[test]
    fn knows_the_next_version_of_a_document() {
        let same = |all: &[&str]| all.iter().map(|name| stem(name)).collect::<HashSet<_>>();
        assert_eq!(same(&["Proposal Acme v2.docx", "Proposal_Acme_v3 FINAL.pdf", "Proposal Acme (1).docx", "proposal-acme-signed.pdf", "Proposal Acme 2026-12-27.pdf", "Proposal Acme rev 4.pdf", "Proposal Acme, second version.pdf", "20261227 Proposal Acme.pdf", "Proposal Acme 27 Dec 2026.pdf", "Proposal Acme - copy.docx"]), [Some("proposal acme".to_string())].into());
        assert_ne!(stem("Phase 1 plan.pdf"), stem("Phase 2 plan.pdf"));
        assert_ne!(stem("Proposal Acme.pdf"), stem("Proposal Oliva.pdf"));
        // Each of these stands for itself.
        assert!(["Invoice 0231.pdf", "Minutes 12 Dec.docx", "scan.pdf", "document (2).pdf", "Weekly report.pdf", "2026-12-27.pdf", "Final.pdf"].iter().all(|name| stem(name).is_none()));
        // A month alone is a word, and may belongs to many names.
        assert_eq!(stem("May menu.pdf").as_deref(), Some("may menu"));
    }

    fn sheet(mail: u32, thread: u64, from: &str, to: &str, files: &str, sizes: &[u32]) -> Sheet {
        Sheet { mail, date: 1_000 + mail, flags: if from.starts_with("ana@") { SENT } else { 0 }, thread, from: from.into(), to: to.into(), files: files.into(), sizes: sizes.into() }
    }

    #[test]
    fn puts_the_versions_together() {
        let firm = |place: &str| Firm { place: place.into(), ..Firm::default() };
        let firms = [firm("oliva.example"), firm("chen.example")];
        let (ana, laura, priya) = ("ana@studio.example", "Laura Chen <laura@chen.example>", "priya@oliva.example");
        let all = shelves(vec![
            sheet(1, 1, laura, ana, "Contract v1.docx\nphoto.jpg", &[10, 5]),
            sheet(2, 1, ana, laura, "Contract v2.docx", &[11]),
            // Passed on once more, later than the second version.
            sheet(3, 1, laura, ana, "Contract v1.docx", &[10]),
            sheet(4, 2, laura, ana, "Contract signed.pdf\nMenu.pdf", &[]),
            sheet(5, 3, priya, ana, "Budget.xlsx", &[9]),
            sheet(6, 4, "Sam <sam@gmail.com>", ana, "Flyer.pdf", &[]),
            sheet(7, 5, ana, "sam@gmail.com", "Own.pdf", &[]),
            sheet(8, 6, "mei@studio.example", ana, "Holidays.pdf", &[]),
            sheet(9, 2, laura, ana, "Menu.pdf", &[]),
        ], &firms, &[ana.into()]);
        assert_eq!(all.iter().map(|shelf| (&*shelf.place, shelf.is_client)).collect::<Vec<_>>(), [("oliva.example", true), ("chen.example", true), ("sam@gmail.com", false)]);
        let names = |work: &Work| work.papers.iter().map(|paper| (paper.name.clone(), paper.from.clone())).collect::<Vec<_>>();
        let own = |name: &str, from: &str| (name.to_string(), from.to_string());
        let chen = &all[1].works;
        assert_eq!((chen.len(), chen[0].kind, chen[1].kind), (2, Kind::Contract, Kind::Pdf));
        assert_eq!(names(&chen[0]), [own("Contract signed.pdf", "Laura Chen"), own("Contract v2.docx", ""), own("Contract v1.docx", "Laura Chen")]);
        assert_eq!((names(&chen[1]).len(), chen[1].papers[0].mail, chen[1].papers[0].n), (1, 4, 1), "the same file again in the same conversation is not another version");
    }
}
