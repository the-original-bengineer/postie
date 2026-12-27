//! Why a conversation that ends with somebody else's mail needs nothing of the person, as far as that can be told without anybody reading it: an invitation that
//! is over, a notice, a copy, a thank-you. What is in doubt needs them, because a real question that is missed costs more than a mail too many.
use engine::index::{Mail, SENT};
use engine::invite::{self, Said, Wants};
use engine::people::{addresses, groups};
use engine::store::{Account, Head, Store};

use crate::style;

type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Rest {
    /// An invitation that is answered, called off or over, or the word of somebody else about one.
    Calendar,
    /// From an address that belongs to no person.
    Notice,
    /// The person only got a copy, and nobody names them.
    Copy,
    /// A thank-you or a short yes.
    Thanks,
    /// Somebody they know tells them something, and asks nothing.
    News,
    /// Somebody they have never written to, who asks nothing or asks many at once.
    Stranger,
    /// An agent has read it and says that there is nothing to do.
    Settled,
}

impl Rest {
    /// With what the person reads: what these are, and why they can go.
    pub const ALL: [(Self, &str, &str); 7] = [
        (Self::Settled, "Settled", "Claude read these and found nothing left to do."),
        (Self::Calendar, "Invitations that are over", "Cancelled, already answered or in the past."),
        (Self::Notice, "Notices and receipts", "From addresses that no person reads."),
        (Self::Copy, "You were only copied in", "Sent to others, and nobody names you."),
        (Self::Thanks, "Thanks and short answers", "Nothing more is asked."),
        (Self::News, "Updates without a question", "From people you know, who ask for nothing."),
        (Self::Stranger, "People you have never written to", "They ask nothing, or they wrote to many."),
    ];

    pub fn title(self) -> &'static str {
        Self::ALL.iter().find(|one| one.0 == self).map_or("", |one| one.1)
    }
}

/// Names before the @ that a program or a whole desk writes from.
const DESKS: [&str; 28] = [
    "notification", "notifications", "notify", "alert", "alerts", "update", "updates", "news", "newsletter", "marketing", "receipt", "receipts", "invoice", "invoices", "billing", "statement",
    "statements", "payments", "orders", "order", "shipping", "delivery", "security", "system", "automated", "digest", "calendar-notification", "feedback",
];
/// How the subject begins when a calendar writes it.
const CALENDAR: [&str; 13] = [
    "accepted:", "declined:", "tentative:", "tentatively accepted:", "canceled:", "cancelled:", "canceled event", "cancelled event", "new time proposed:", "deleted event", "abgesagt:", "zugesagt:", "annul\u{e9}",
];
/// What people write without wanting anything by it. It is taken out before the rest is read.
const POLITE: [&str; 21] = [
    "how are you?", "how are things?", "how's it going?", "how is it going?", "how was your weekend?", "hope you", "any questions", "if you have questions", "please find", "please see attached", "please see below",
    "please note", "please do not reply", "please don't reply", "please do not hesitate", "please don't hesitate", "please feel free", "please be advised", "please ignore", "no need to", "please consider the environment",
];
/// Words with which somebody asks for something without a question mark, in the languages that Postie's senders are likely to write.
const WISHES: [&str; 46] = [
    "please", "can you", "could you", "would you", "will you", "are you able", "let me know", "let us know", "need you", "need your", "waiting for you", "waiting on you", "your thoughts", "your approval", "your feedback",
    "get back to", "look forward to hearing", "asap", "remind you", "reminder", "action required", "bitte", "kannst du", "k\u{f6}nnen sie", "por favor", "s'il te pla\u{ee}t", "s'il vous pla\u{ee}t", "pourriez", "graag", "kun je",
    "per favore", "tolong", "mohon", "let's", "we need", "i need", "would like", "we'd like", "i'd like", "looking for", "interested in", "payment is due", "is due on", "due by", "overdue", "to be signed",
];
/// A sentence that begins with one of these asks for it.
const ORDERS: [&str; 30] = [
    "send", "tell", "give", "sign", "call", "bring", "check", "confirm", "reply", "review", "choose", "pick", "book", "pay", "add", "update", "share", "write", "ask", "come", "join", "decide", "approve", "remember", "make", "use", "keep",
    "try", "look", "schedule",
];
/// A longer mail that asks nothing tells something. A shorter one is a word of thanks or a yes.
const SHORT: usize = 240;
/// After so long it is looked again whether the person has written to somebody by now.
const AGAIN: u32 = 15 * 60;
/// Nobody writes so much to one stranger.
const LETTER: usize = 3_000;

/// Whether these words want something of whoever reads them.
pub fn wants(words: &str) -> bool {
    let mut words = format!(" {} ", words.to_lowercase().replace('\u{2019}', "'").split_whitespace().filter(|word| !word.contains("://") && !word.starts_with("www.")).collect::<Vec<_>>().join(" "));
    for polite in POLITE {
        words = words.replace(polite, " ");
    }
    let is_order = |sentence: &str| sentence.split_whitespace().find(|word| word.chars().any(char::is_alphanumeric)).is_some_and(|word| ORDERS.contains(&word.trim_matches(|c: char| !c.is_alphanumeric())));
    // A question mark alone stands for no question, but one behind a word does.
    words.split(' ').any(|word| word.trim_matches(['?', '!', '"', ')']).chars().any(char::is_alphanumeric) && word.contains('?'))
        || words.split(['.', '!', ';', ':']).any(is_order)
        || WISHES.iter().any(|wish| words.match_indices(wish).any(|(at, _)| {
            let (before, after) = (words[..at].chars().next_back(), words[at + wish.len()..].chars().next());
            !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
        }))
}

fn is_desk(address: &str) -> bool {
    let name = address.split('@').next().unwrap_or_default();
    engine::people::is_machine(address) || DESKS.contains(&name) || name.split(['.', '-', '_', '+']).any(|part| matches!(part, "notifications" | "notification" | "alerts" | "receipts" | "billing" | "automated"))
}

/// Why this conversation needs nothing, if that is so, and from when on that may be another answer. The last mail in it is from somebody else.
pub fn why(store: &Store, mails: &[(Mail, Head)], last: &(Mail, Head), own: &[Account], now: u32) -> Result<(Option<Rest>, u32)> {
    let (mail, head) = last;
    let is_own = |address: &str| own.iter().any(|own| own.address.eq_ignore_ascii_case(address));
    if let Some((invite, said)) = store.event(mail.id).and_then(|(calendar, said)| Some((invite::read(&calendar)?, said))) {
        // One that comes back has no last day that we would know.
        let ends = if invite.repeats.is_empty() { invite.end.max(invite.start) } else { u32::MAX };
        let is_open = invite.wants == Wants::Answer && said == Said::Nothing && ends > now;
        return Ok(if is_open { (None, ends) } else { (Some(Rest::Calendar), u32::MAX) });
    }
    let subject = head.subject.trim().to_lowercase();
    if CALENDAR.iter().any(|begin| subject.starts_with(begin)) {
        return Ok((Some(Rest::Calendar), u32::MAX));
    }
    let address = addresses(&head.from).into_iter().next().unwrap_or_default().1;
    if is_desk(&address) {
        return Ok((Some(Rest::Notice), u32::MAX));
    }
    // The text of a mail can come after its head. Until it is here nobody can say that nothing is asked, and this is looked at again.
    let Some(html) = store.body(mail.id).map_err(|trouble| trouble.to_string())? else { return Ok((None, now)) };
    let words = if html.is_empty() { head.preview.clone() } else { style::own_words(&html) };
    if let Some([to, cc, bcc]) = groups(&head.to)
        && !addresses(to).iter().any(|(_, to)| is_own(to))
        && let Some((name, _)) = addresses(cc).into_iter().chain(addresses(bcc)).find(|(_, address)| is_own(address))
        && !names(&words, &name)
    {
        return Ok((Some(Rest::Copy), u32::MAX));
    }
    let domain = |address: &str| address.rsplit('@').next().unwrap_or_default().to_lowercase();
    let is_colleague = || !engine::doubt::is_public(&domain(&address)) && own.iter().any(|own| domain(&own.address) == domain(&address));
    let is_known = mails.iter().any(|(one, _)| one.flags & SENT != 0) || is_colleague() || store.wrote_to(&address).map_err(|trouble| trouble.to_string())?;
    let wanted = wants(&words) || head.subject.contains('?') && mails.len() == 1;
    let rest = match (is_known, wanted) {
        (true, true) => None,
        (true, false) if words.chars().count() <= SHORT => Some(Rest::Thanks),
        (true, false) => Some(Rest::News),
        (false, true) if words.len() <= LETTER && !is_for_many(&html) => None,
        (false, _) => Some(Rest::Stranger),
    };
    // What the person wrote to them may still be on its way from the mail service, so a stranger is one only for a while.
    Ok((rest, if rest == Some(Rest::Stranger) { now.saturating_add(AGAIN) } else { u32::MAX }))
}

/// Whether the words name this person: their first name, as whoever wrote the line above has it.
fn names(words: &str, name: &str) -> bool {
    let first = name.split_whitespace().next().unwrap_or_default().to_lowercase();
    first.chars().count() > 2 && words.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|word| word == first)
}

/// A letter to many has a way out of it, also where its head does not say so.
fn is_for_many(html: &str) -> bool {
    let html = html.to_lowercase();
    ["unsubscribe", "opt out", "opt-out", "manage preferences", "email preferences"].iter().any(|way| html.contains(way))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_a_wish() {
        for wish in [
            "Could you send the plan by Friday", "Is it done?", "Please send me the file.", "Let me know what suits you.", "I need your approval first", "Kannst du das bitte ansehen", "How are you? Did the paper come?", "\u{201c}Really?\u{201d}", "Here is the contract. Sign the last page when you have a minute.", "The invoice is attached. Payment is due on 12 January.", "We need two hundred labels.",
        ] {
            assert!(wants(wish), "{wish}");
        }
        for word in [
            "Thanks, all good!", "Great, see you Thursday.", "Please find the invoice attached.", "Hi, how are you? The paper came.", "See https://a.example/?q=1", "I am pleased to say it is done.", "Please don\u{2019}t hesitate to call.", "I will send it tomorrow.", "They arrived! The sender called.", "", "? ?",
        ] {
            assert!(!wants(word), "{word}");
        }
    }

    #[test]
    fn knows_a_desk_and_a_name() {
        assert!(["notifications@a.example", "no-reply@a.example", "shop.billing@a.example", "calendar-notification@a.example"].iter().all(|one| is_desk(one)));
        assert!(["ana@a.example", "newsome@a.example", "bill@a.example"].iter().all(|one| !is_desk(one)));
        assert!(names("Ana, can you look at this?", "Ana Reyes") && !names("The banana is ripe", "Ana Reyes") && !names("Al is here", "Al"));
        assert!(is_for_many("<a>Unsubscribe</a>") && !is_for_many("<p>Hello</p>"));
        assert!(Rest::ALL.iter().all(|one| one.0.title() == one.1));
    }
}
