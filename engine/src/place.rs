//! The places in the sidebar and what belongs to each.
use crate::index::{BACK, DRAFT, FILES, FLAGGED, Filter, GONE, INBOX, LIST, PINNED, Row, SENT, SNOOZED, SPAM, TRASH, UNREAD};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Folder {
    Inbox,
    Today,
    Unread,
    Flagged,
    Pinned,
    Snoozed,
    Drafts,
    Spam,
    Trash,
    Sent,
    /// Everything that the person can unsubscribe from. It stays in the Inbox as well: this shows it once more, and moves nothing.
    Subscriptions,
    /// What waits for the person. It stays in the Inbox as well. Which conversations these are is more than flags can say, so whoever shows it works
    /// that out (the crate `agent`), and its filter is the one of the Inbox.
    Needs,
    /// What the person waits for: they asked something, and nobody has answered. Worked out in the same place, and its filter asks for a mail that was sent.
    Waits,
    /// The companies that the person works with (`firms`). Which conversations these are is worked out there, and its filter is the one of the Inbox.
    Clients,
    /// Mail that brought files, beside the page that has all documents by client.
    Files,
    /// Mail that a recorded call belongs to, beside the page that has all calls. Which mail that is, the calls say.
    Calls,
    /// The week of the person. There is no mail in it, so its filter is only there because each place has one.
    Calendar,
    /// One of the person's own labels, by its number.
    Label(u32),
}

impl Folder {
    /// The ones under an open account, in Edison's order.
    pub const LISTED: [Self; 10] =
        [Self::Inbox, Self::Today, Self::Unread, Self::Flagged, Self::Pinned, Self::Snoozed, Self::Drafts, Self::Spam, Self::Trash, Self::Sent];

    /// The folder that `{:?}` wrote down.
    pub fn read(text: &str) -> Option<Self> {
        let label = || text.strip_prefix("Label(")?.strip_suffix(')')?.parse().ok().map(Self::Label);
        Self::LISTED.into_iter().chain([Self::Subscriptions, Self::Needs, Self::Waits, Self::Clients, Self::Files, Self::Calls, Self::Calendar]).find(|folder| format!("{folder:?}") == text).or_else(label)
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Inbox => "Inbox",
            Self::Today => "Today",
            Self::Unread => "Unread",
            Self::Flagged => "Flagged",
            Self::Pinned => "Pinned",
            Self::Snoozed => "Snoozed",
            Self::Drafts => "Drafts",
            Self::Spam => "Spam",
            Self::Trash => "Trash",
            Self::Sent => "Sent",
            Self::Subscriptions => "Subscriptions",
            Self::Needs => "Needs You",
            Self::Waits => "Follow Up",
            Self::Clients => "Clients",
            Self::Files => "Files",
            Self::Calls => "Calls",
            Self::Calendar => "Calendar",
            // Its name is in the store.
            Self::Label(_) => "Label",
        }
    }

    /// The ones that gather the mail of all accounts, under "All Inboxes". Edison has them under the last account. Unread is no line of its own (28 December 2026): a key and the menu lead there.
    pub const GATHERED: [Self; 10] = [Self::Needs, Self::Waits, Self::Calls, Self::Clients, Self::Files, Self::Drafts, Self::Sent, Self::Subscriptions, Self::Spam, Self::Trash];

    /// The headings over those, each with the first one under it and the first one after that. The ones before stand right under "All Inboxes".
    pub const GROUPS: [(&str, usize, usize); 2] = [("Work", 2, 5), ("Mailboxes", 5, Self::GATHERED.len())];

    /// What a person may write after `in:`.
    pub fn named(name: &str) -> Option<Self> {
        let name = name.trim().to_lowercase();
        Self::LISTED.into_iter().chain([Self::Subscriptions]).find(|folder| {
            let own = folder.name().to_lowercase();
            own == name || own.strip_suffix('s') == Some(&name) || matches!((folder, name.as_str()), (Self::Spam, "junk") | (Self::Trash, "bin" | "deleted") | (Self::Flagged, "starred"))
        })
    }

    /// `today` is when the local day began.
    pub fn filter(self, account: Option<u16>, today: u32) -> Filter {
        let usual = Filter { account, ..Filter::default() };
        match self {
            Self::Inbox | Self::Needs | Self::Clients | Self::Calendar => Filter { all: INBOX, ..usual },
            Self::Today => Filter { all: INBOX, since: today, ..usual },
            Self::Unread => Filter { all: INBOX, near: UNREAD, ..usual },
            Self::Flagged => Filter { all: FLAGGED, ..usual },
            Self::Pinned => Filter { all: PINNED, ..usual },
            Self::Snoozed => Filter { all: SNOOZED, ..usual },
            Self::Drafts => Filter { all: DRAFT, ..usual },
            // Without the drafts, so that a line there tells of the last mail that really left.
            Self::Sent => Filter { all: SENT, none: usual.none | DRAFT, ..usual },
            Self::Waits => Filter { all: SENT, ..usual },
            Self::Subscriptions => Filter { all: LIST, ..usual },
            Self::Calls => usual,
            Self::Files => Filter { all: FILES, none: GONE | TRASH | SPAM | LIST, ..usual },
            Self::Spam => Filter { all: SPAM, none: GONE | TRASH, ..usual },
            Self::Trash => Filter { all: TRASH, none: GONE, ..usual },
            Self::Label(label) => Filter { label: Some(label), ..usual },
        }
    }
}

/// What the person pinned stands at the top of every place, and under it what is back after it was put off. `risen` names more of these: the
/// ones that were read since, which stay where they are until the person leaves the list.
pub fn first(rows: &mut [Row], risen: impl Fn(u32) -> bool) {
    let rank = |row: &Row| if row.flags & PINNED != 0 { 0 } else if row.flags & BACK != 0 || risen(row.thread) { 1 } else { 2 };
    // Nearly always there is none, and then this only looks.
    if rows.iter().any(|row| rank(row) < 2) {
        rows.sort_by_key(rank);
    }
}

/// The day that a row of the list came, over the first row of each. Under a day of its own the clock says more than the date does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Day {
    Pinned,
    Today,
    Yesterday,
    Earlier,
}

impl Day {
    pub fn name(self) -> &'static str {
        match self {
            Self::Pinned => "Pinned",
            Self::Today => "Today",
            Self::Yesterday => "Yesterday",
            Self::Earlier => "Earlier",
        }
    }
}

/// Where each day begins in a list that `first` has put in order. What is back after it was put off belongs to today, however old it is.
/// `midnights` are the beginnings of today and of yesterday. A list of one day needs no heading.
pub fn days(rows: &[Row], date: impl Fn(u32) -> u32, risen: impl Fn(u32) -> bool, midnights: [u32; 2]) -> Vec<(usize, Day)> {
    let pinned = rows.iter().take_while(|row| row.flags & PINNED != 0).count();
    let back = pinned + rows[pinned..].iter().take_while(|row| row.flags & BACK != 0 || risen(row.thread)).count();
    let [today, yesterday] = midnights.map(|since| back + rows[back..].partition_point(|row| date(row.mail) >= since));
    let all = [(0, pinned, Day::Pinned), (pinned, today, Day::Today), (today, yesterday, Day::Yesterday), (yesterday, rows.len(), Day::Earlier)];
    let days: Vec<_> = all.into_iter().filter(|(from, till, _)| from < till).map(|(from, _, day)| (from, day)).collect();
    if days.len() > 1 { days } else { vec![] }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puts_what_counts_first() {
        let row = |mail, flags| Row { mail, count: 1, flags, thread: mail };
        let mut rows = vec![row(1, 0), row(2, BACK), row(3, 0), row(4, PINNED), row(5, 0)];
        first(&mut rows, |thread| thread == 5);
        assert_eq!(rows.iter().map(|row| row.mail).collect::<Vec<_>>(), [4, 2, 5, 1, 3]);
    }

    #[test]
    fn parts_a_list_by_day() {
        let row = |mail, flags| Row { mail, count: 1, flags, thread: mail };
        // The number of a mail is when it came. Today began at 100, and yesterday at 50.
        let days = |rows: &[Row]| days(rows, |mail| mail, |thread| thread == 7, [100, 50]);
        assert_eq!(days(&[row(3, PINNED), row(20, BACK), row(7, 0), row(120, 0), row(100, 0), row(99, 0), row(49, 0), row(2, 0)]), [(0, Day::Pinned), (1, Day::Today), (5, Day::Yesterday), (6, Day::Earlier)]);
        assert_eq!(days(&[row(130, 0), row(40, 0)]), [(0, Day::Today), (1, Day::Earlier)]);
        assert_eq!((days(&[row(130, 0), row(120, 0)]), days(&[])), (vec![], vec![]));
    }

    #[test]
    fn a_folder_comes_back_from_its_text() {
        for folder in Folder::LISTED.into_iter().chain([Folder::Subscriptions, Folder::Needs, Folder::Waits, Folder::Clients, Folder::Files, Folder::Calls, Folder::Calendar, Folder::Label(41)]) {
            assert_eq!(Folder::read(&format!("{folder:?}")), Some(folder));
        }
        assert!(["", "Label", "Label()", "Label(-1)", "inbox"].iter().all(|text| Folder::read(text).is_none()));
    }

    #[test]
    fn knows_its_names() {
        for (name, want) in [("inbox", Some(Folder::Inbox)), (" Trash ", Some(Folder::Trash)), ("draft", Some(Folder::Drafts)), ("junk", Some(Folder::Spam)), ("subscriptions", Some(Folder::Subscriptions)), ("sen", None), ("", None)] {
            assert_eq!(Folder::named(name), want, "{name}");
        }
    }
}
