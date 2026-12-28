//! The documents that went back and forth: contracts, quotes, orders, decks and the like, by the company that they are with. Several versions of one document stand together, the newest on top, and
//! so do many of a kind that come one after the other. All of this is told by the names, so nothing has to be opened or fetched for it.
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::firms::{Firm, is_decoration, place};
use crate::index::{DRAFT, GONE, LIST, SENT, SPAM, TRASH};
use crate::people::addresses;
use crate::store::{Sheet, Store};

type Result<T> = rusqlite::Result<T>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Contract,
    /// Quotes, invoices and receipts.
    Bill,
    Order,
    Deck,
    Table,
    Document,
}

impl Kind {
    /// With what the person reads for all of them.
    pub const ALL: [(Self, &str); 6] =
        [(Self::Contract, "Contracts"), (Self::Bill, "Quotes and invoices"), (Self::Order, "Orders"), (Self::Deck, "Decks"), (Self::Table, "Sheets"), (Self::Document, "Documents")];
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
const BILL: [&str; 27] = [
    "quote", "quotes", "quotation", "estimate", "invoice", "invoices", "inv", "bill", "receipt", "receipts", "remittance", "proforma", "rechnung", "angebot", "kostenvoranschlag", "gutschrift", "facture", "devis", "factura", "presupuesto", "cotizaci\u{f3}n", "cotizacion",
    "fattura", "preventivo", "factuur", "offerte", "tagihan",
];
const ORDER: [&str; 11] = ["order", "orders", "po", "purchaseorder", "bestellung", "auftrag", "commande", "pedido", "ordine", "bestelling", "pesanan"];
const DECK: [&str; 7] = ["deck", "pitch", "slides", "slide", "presentation", "keynote", "slidedeck"];
/// What somebody adds to the name of a document that is there already.
const VERSION: [&str; 34] = [
    "version", "ver", "rev", "revision", "revised", "final", "finale", "draft", "signed", "unsigned", "executed", "countersigned", "copy", "clean", "redline", "redlined", "marked", "markup", "tracked", "changes", "comments", "commented",
    "edited", "edits", "updated", "update", "latest", "new", "first", "second", "third", "fourth", "fifth", "compressed",
];
/// Of these there is a new one each time, and none is a version of the one before. The same is true of every bill and every order.
const EACH: [&str; 12] = ["statement", "minutes", "notes", "report", "weekly", "monthly", "timesheet", "agenda", "payslip", "ticket", "booking", "newsletter"];
/// So many with the same name but for the number lie in one pile.
const PILE: usize = 3;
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
    let is_text = matches!(&*end, "pdf" | "doc" | "docx" | "pages" | "odt" | "rtf");
    let is_table = matches!(&*end, "xls" | "xlsx" | "xlsm" | "csv" | "numbers" | "ods");
    match &*end {
        _ if is_text && is_contract => Some(Kind::Contract),
        // The number of an order is often written right behind its letters, as in "PO0024".
        _ if (is_text || is_table) && (has(&ORDER) || words.iter().any(|word| is_numbered(word, "po"))) => Some(Kind::Order),
        _ if (is_text || is_table) && has(&BILL) => Some(Kind::Bill),
        "ppt" | "pptx" | "key" | "odp" => Some(Kind::Deck),
        "pdf" if has(&DECK) => Some(Kind::Deck),
        "txt" | "md" => Some(Kind::Document),
        _ if is_table => Some(Kind::Table),
        _ if is_text => Some(Kind::Document),
        _ => None,
    }
}

/// These letters with nothing but figures behind them.
fn is_numbered(word: &str, begin: &str) -> bool {
    word.strip_prefix(begin).is_some_and(|rest| rest.len() > 1 && rest.chars().all(|c| c.is_ascii_digit()))
}

fn number(word: &str) -> Option<u32> {
    word.parse().ok()
}

/// "0231" and "PO0231", but no year, no day and no month.
fn is_own_number(word: &str) -> bool {
    let figures = word.trim_start_matches(char::is_alphabetic);
    let is_date = matches!(figures.len(), 4 | 8) && number(&figures[..4]).is_some_and(|year| (1990..2100).contains(&year));
    figures.len() > 2 && figures.chars().all(|c| c.is_ascii_digit()) && !is_date
}

/// What the names of many have in common that come one after the other: "po" for "PO-0024.pdf". `None` where each one is something else.
fn series(name: &str) -> Option<String> {
    let (all, _) = words(name);
    if !matches!(kind(name), Some(Kind::Bill | Kind::Order)) && !all.iter().any(|word| EACH.contains(&&**word)) {
        return None;
    }
    let is_month = |word: &str| MONTHS.iter().any(|month| word.starts_with(month) && word.len() < 10);
    let kept: Vec<&str> = all.iter().map(|word| word.trim_end_matches(|c: char| c.is_ascii_digit())).filter(|word| !word.is_empty() && !word.contains(|c: char| c.is_ascii_digit()) && !is_month(word) && !VERSION.contains(word)).collect();
    (!kept.is_empty()).then(|| kept.join(" "))
}

/// One document, or many of a kind that came one after the other, the newest first.
#[derive(Clone, Debug, PartialEq)]
pub struct Pile<'a> {
    pub works: Vec<&'a Work>,
    /// What there are many of: "orders".
    pub of: &'static str,
}

/// Puts what comes again and again into one pile where the first of them stands, and leaves the others as they are.
pub fn piles<'a>(works: &[&'a Work]) -> Vec<Pile<'a>> {
    let key = |work: &Work| series(&work.papers[0].name).map(|series| (work.kind, series, work.papers[0].from.is_empty()));
    let mut count: HashMap<_, usize> = HashMap::new();
    works.iter().filter_map(|work| key(work)).for_each(|key| *count.entry(key).or_default() += 1);
    let (mut all, mut places): (Vec<Pile>, HashMap<_, usize>) = (vec![], HashMap::new());
    for work in works {
        let key = key(work).filter(|key| count[key] >= PILE);
        if let Some(n) = key.as_ref().and_then(|key| places.get(key)) {
            all[*n].works.push(work);
            continue;
        }
        let has = |begins: &[&str]| key.as_ref().is_some_and(|key| key.1.split(' ').any(|word| begins.iter().any(|begin| word.starts_with(begin))));
        let of = match work.kind {
            Kind::Order => "orders",
            Kind::Bill if has(&["inv", "rechnung", "fact", "fatt"]) => "invoices",
            Kind::Bill if has(&["receipt"]) => "receipts",
            Kind::Bill if has(&["quot", "estimate", "angebot", "devis", "offerte"]) => "quotes",
            _ => "files",
        };
        if let Some(key) = key {
            places.insert(key, all.len());
        }
        all.push(Pile { works: vec![work], of });
    }
    all
}

/// What stays the same in the name when somebody sends the next version of it. `None` for a name that stands for itself.
fn stem(name: &str) -> Option<String> {
    let (all, _) = words(name);
    let is_one_of_many = all.iter().any(|word| EACH.contains(&&**word)) || matches!(kind(name), Some(Kind::Bill | Kind::Order));
    // Only a number of its own says that two of them are the same one.
    if is_one_of_many && !all.iter().any(|word| is_own_number(word)) {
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
        let kind = papers.iter().filter_map(|paper| kind(&paper.name)).min().filter(|kind| *kind <= Kind::Deck).or_else(|| kind(&papers[0].name)).unwrap_or(Kind::Document);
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
        assert_eq!([of("Menu.pdf"), of("Notes.docx"), of("Budget.xlsx"), of("Statement 12.pdf")], [Some(Kind::Document), Some(Kind::Document), Some(Kind::Table), Some(Kind::Document)]);
        assert_eq!([of("Quote 118 site signs.pdf"), of("Invoice 1042.xlsx"), of("Rechnung_77.pdf")], [Some(Kind::Bill); 3]);
        assert_eq!([of("PO-0024.pdf"), of("PO0025.pdf"), of("Order 88 posters.docx")], [Some(Kind::Order); 3]);
        // A word that only begins like one of these says nothing, and what two sides sign is a contract first.
        assert_eq!([of("Portfolio.pdf"), of("Billboard sizes.pdf"), of("Work order agreement 12.pdf")], [Some(Kind::Document), Some(Kind::Document), Some(Kind::Contract)]);
        assert_eq!([of("photo.jpg"), of("all.zip"), of("invite.ics"), of("image001.png"), of("no end")], [None; 5]);
    }

    #[test]
    fn knows_the_next_version_of_a_document() {
        let same = |all: &[&str]| all.iter().map(|name| stem(name)).collect::<HashSet<_>>();
        assert_eq!(same(&["Proposal Acme v2.docx", "Proposal_Acme_v3 FINAL.pdf", "Proposal Acme (1).docx", "proposal-acme-signed.pdf", "Proposal Acme 2026-12-27.pdf", "Proposal Acme rev 4.pdf", "Proposal Acme, second version.pdf", "20261227 Proposal Acme.pdf", "Proposal Acme 27 Dec 2026.pdf", "Proposal Acme - copy.docx"]), [Some("proposal acme".to_string())].into());
        assert_ne!(stem("Phase 1 plan.pdf"), stem("Phase 2 plan.pdf"));
        assert_ne!(stem("Proposal Acme.pdf"), stem("Proposal Oliva.pdf"));
        // Each of these stands for itself.
        assert!(["Invoice December.pdf", "Order 27 Dec 2026.pdf", "Minutes 12 Dec.docx", "scan.pdf", "document (2).pdf", "Weekly report.pdf", "2026-12-27.pdf", "Final.pdf"].iter().all(|name| stem(name).is_none()));
        // With a number of its own it is that one, whoever writes it again.
        assert_eq!(same(&["Quote 118.pdf", "Quote 118 draft.pdf", "quote_118_v2.pdf"]).len(), 1);
        assert_ne!(stem("Invoice 0231.pdf"), stem("Invoice 0232.pdf"));
        // A month alone is a word, and may belongs to many names.
        assert_eq!(stem("May menu.pdf").as_deref(), Some("may menu"));
    }

    #[test]
    fn puts_what_comes_again_and_again_in_one_pile() {
        let work = |name: &str, from: &str| Work { kind: kind(name).unwrap(), papers: vec![Paper { mail: 1, n: 0, date: 1, name: name.into(), from: from.into() }] };
        let all = [work("PO-0037.pdf", "Dev"), work("Site plan.pdf", "Dev"), work("PO0036.pdf", "Dev"), work("Invoice 12.pdf", ""), work("PO-0035.pdf", "Dev"), work("Invoice 11.pdf", ""), work("PO-0001.pdf", ""), work("Quote 118 site signs.pdf", "")];
        let all = piles(&all.iter().collect::<Vec<_>>()).into_iter().map(|pile| (pile.works.iter().map(|work| work.papers[0].name.clone()).collect::<Vec<_>>().join(","), pile.of)).collect::<Vec<_>>();
        let told = [("PO-0037.pdf,PO0036.pdf,PO-0035.pdf", "orders"), ("Site plan.pdf", "files"), ("Invoice 12.pdf", "files"), ("Invoice 11.pdf", "files"), ("PO-0001.pdf", "orders"), ("Quote 118 site signs.pdf", "files")];
        assert_eq!(all, told.map(|(names, of)| (names.to_string(), of)));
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
        assert_eq!((chen.len(), chen[0].kind, chen[1].kind), (2, Kind::Contract, Kind::Document));
        assert_eq!(names(&chen[0]), [own("Contract signed.pdf", "Laura Chen"), own("Contract v2.docx", ""), own("Contract v1.docx", "Laura Chen")]);
        assert_eq!((names(&chen[1]).len(), chen[1].papers[0].mail, chen[1].papers[0].n), (1, 4, 1), "the same file again in the same conversation is not another version");
    }
}
