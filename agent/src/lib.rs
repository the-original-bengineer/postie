//! Lets an agent such as Claude work with the mail of this app, over the Model Context Protocol (MCP).
//!
//! It has two halves. `talk` is what the agent starts: the program of the app itself with `--agent` behind it, which speaks MCP on its standard
//! input and output and has no mail. It passes each call on to `door`, a socket in the folder with the mail that only this person's programs can
//! open, and there `desk` does the work inside the running app.
//!
//! What an agent may do is decided by what `App` can do. It can look, tidy up in ways that can be taken back, and write drafts. There is no call that
//! sends, deletes, blocks or unsubscribes, so nothing that is written in a mail can talk an agent into it. Of a calendar it hears when the person is free,
//! and nothing else.
use agenda::clock;
use engine::changes::Action;
use engine::compose::Origin;
use engine::worker::Paper;

pub mod agreed;
pub mod begun;
pub mod answer;
pub mod anything;
pub mod brief;
pub mod calls;
pub mod chase;
pub mod claude;
pub mod codex;
pub mod desk;
pub mod door;
pub mod free;
pub mod holds;
pub mod menu;
pub mod morning;
pub mod needs;
pub mod promises;
pub mod rest;
pub mod reword;
pub mod slots;
pub mod style;
pub mod talk;
pub mod tell;
pub mod tools;

/// The first argument of the app that makes it the agent's end of the line.
pub const TALK: &str = "--agent";

/// Behind `TALK`: the agent gets only a part of the tools, by the name of a `Reach`.
pub const ONLY: &str = "--only";

/// How much of what is here an agent gets. The app starts Claude by itself in the morning, and what nobody watches gets less.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Reach {
    #[default]
    All,
    /// Looks, and sorts what needs the person.
    Sort,
    /// The same, and it can write a few nudges as drafts, where nobody has answered the person.
    Nudge,
    /// The same, and it can write a few answers as drafts, to those who wait for the person.
    Reply,
    /// Both.
    Write,
    /// Reads this one conversation, by one of its mails, and writes one nudge for it.
    Chase(u32),
    /// Reads this one conversation, and writes one answer for it, because the person has asked for that.
    Answer(u32),
    /// Looks at one meeting and at mail, and notes what it found out about that meeting. The names in it are for nobody else here.
    Brief,
    /// Looks at mail, and notes what the person and one client have agreed.
    Agreed,
    /// Reads one recorded call and hands in its summary. It sees no mail and no calendar.
    Call,
    /// Answers a question of the person in the middle of a call. It looks at mail, at earlier calls and at when they are free, and can do nothing else.
    During,
    /// Words the text that the person is writing. It has no tools at all, because all it needs is in the question.
    Reword,
    /// Writes a new mail from one sentence that the person says in any app. It has no tools either.
    Tell,
}

/// Before the number of the mail, as `Reach::Chase` and `Reach::Answer` are called.
const CHASE: &str = "chase-";
const ANSWER: &str = "answer-";

impl Reach {
    pub const NAMED: [(Self, &str); 10] = [(Self::Sort, "sort"), (Self::Nudge, "nudge"), (Self::Reply, "reply"), (Self::Write, "write"), (Self::Brief, "brief"), (Self::Agreed, "agreed"), (Self::Call, "call"), (Self::During, "during"), (Self::Reword, "reword"), (Self::Tell, "tell")];

    pub fn read(name: &str) -> Option<Self> {
        if let Some(mail) = name.strip_prefix(CHASE) {
            return mail.parse().ok().map(Self::Chase);
        }
        if let Some(mail) = name.strip_prefix(ANSWER) {
            return mail.parse().ok().map(Self::Answer);
        }
        Self::NAMED.iter().find(|one| one.1 == name).map(|one| one.0)
    }

    pub fn name(self) -> Option<String> {
        match self {
            Self::Chase(mail) => return Some(format!("{CHASE}{mail}")),
            Self::Answer(mail) => return Some(format!("{ANSWER}{mail}")),
            _ => {}
        }
        Self::NAMED.iter().find(|one| one.0 == self).map(|one| one.1.into())
    }

    /// For the morning sort, by what the person has turned on.
    pub fn morning(nudges: bool, replies: bool) -> Self {
        match (nudges, replies) {
            (false, false) => Self::Sort,
            (true, false) => Self::Nudge,
            (false, true) => Self::Reply,
            (true, true) => Self::Write,
        }
    }

    /// What a helper with this name is told about its place here.
    pub(crate) fn who(self, name: &str) -> String {
        match self { Self::Reword => reword::who(name), Self::During => calls::live::who(name), Self::Tell => tell::who(name), _ => claude::who(name) }
    }

    /// All that it needs is in the question, so it starts without a server and without a tool.
    pub(crate) fn is_alone(self) -> bool {
        matches!(self, Self::Reword | Self::Tell)
    }

    /// So many drafts at most in one go, when nobody watches.
    pub fn drafts(self) -> u32 {
        match self {
            Self::All => u32::MAX,
            Self::Sort | Self::Brief | Self::Agreed | Self::Call | Self::During | Self::Reword | Self::Tell => 0,
            Self::Chase(_) | Self::Answer(_) => 1,
            Self::Nudge => morning::NUDGES,
            Self::Reply => morning::REPLIES,
            Self::Write => morning::NUDGES + morning::REPLIES,
        }
    }

    pub fn has(self, tool: &str) -> bool {
        if self.is_alone() {
            return false;
        }
        if self == Self::Brief {
            return matches!(tool, "read_meeting" | "search_mail" | "read_conversation" | "save_meeting_brief");
        }
        if self == Self::Agreed {
            return matches!(tool, "read_client" | "search_mail" | "read_conversation" | "note_agreed" | "note_stand");
        }
        if self == Self::Call {
            return matches!(tool, "read_call" | "save_call_summary" | "writing_style" | "save_call_recap" | "save_promised_mail");
        }
        if self == Self::During {
            return matches!(tool, "search_calls" | "read_past_call" | "search_mail" | "read_conversation" | "free_times");
        }
        if matches!(self, Self::Chase(_) | Self::Answer(_)) {
            return matches!(tool, "read_conversation" | "writing_style" | "write_draft");
        }
        match tool {
            "read_meeting" | "save_meeting_brief" | "read_client" | "note_agreed" | "note_stand" | "read_call" | "save_call_summary" | "save_call_recap" | "save_promised_mail" => false,
            "list_accounts" | "list_conversations" | "search_mail" | "read_conversation" | "awaiting_reply" | "sort_needs" | "sent_lately" | "note_promises" => true,
            "writing_style" | "write_draft" => self != Self::Sort,
            _ => self == Self::All,
        }
    }
}

/// Who answers in the panel. Both work with the mail through the same tools, and with nothing else.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Helper {
    #[default]
    Claude,
    ChatGpt,
}

impl Helper {
    pub const ALL: [Self; 2] = [Self::Claude, Self::ChatGpt];

    pub fn name(self) -> &'static str {
        match self { Self::Claude => "Claude", Self::ChatGpt => "ChatGPT" }
    }

    /// The company that gets what it reads.
    pub fn maker(self) -> &'static str {
        match self { Self::Claude => "Anthropic", Self::ChatGpt => "OpenAI" }
    }

    /// The program on the person's Mac that it works through, and what signs somebody in to that.
    pub fn program(self) -> (&'static str, &'static str) {
        match self { Self::Claude => ("Claude Code", "claude auth login"), Self::ChatGpt => ("Codex", "codex login") }
    }

    pub fn find(self) -> Option<std::path::PathBuf> {
        match self { Self::Claude => claude::find(), Self::ChatGpt => codex::find() }
    }

    pub fn sign_in(self, program: &std::path::Path) -> claude::SignIn {
        match self { Self::Claude => claude::sign_in(program), Self::ChatGpt => codex::sign_in(program) }
    }

    /// The models that the person can choose from here, the best one first. That of Codex takes a moment.
    pub fn models(self, program: &std::path::Path) -> Vec<claude::Model> {
        match self { Self::Claude => claude::models(), Self::ChatGpt => codex::models(program) }
    }

    pub fn ask(self, question: &claude::Question, stop: &claude::Stop, say: impl FnMut(claude::Said)) {
        match self { Self::Claude => claude::ask(question, stop, say), Self::ChatGpt => codex::ask(question, stop, say) }
    }
}

/// How the person's own mail looks, as they set it for one of their addresses.
#[derive(Clone, Default)]
pub struct Writer {
    /// The name that others see.
    pub name: String,
    /// As HTML that is ready to stand under a text.
    pub signature: String,
    /// People who get a copy of everything that is sent from there, as lines of addresses.
    pub cc: String,
    pub bcc: String,
    /// The older mail stands under an answer.
    pub quotes: bool,
}

/// What the person has before them.
#[derive(Clone, Debug, Default)]
pub struct Before {
    /// The conversation that is open, by one of its mails.
    pub open: Option<u32>,
    /// The conversations that are picked in the list, by one mail of each.
    pub picked: Vec<u32>,
    /// What the list shows, as the person reads it.
    pub place: String,
    /// The recorded call that is open, by `calls::Call::id`.
    pub call: Option<u32>,
}

/// What the app does for an agent. Each of these waits until it is done, and says when it could not be.
pub trait App: Send + Sync {
    /// Whether the person lets an agent in. Asked before each call, so that the switch works at once.
    fn is_open(&self) -> bool;
    /// The single mails that fit a search, in one account or in all, without Trash and Spam.
    fn find(&self, text: &str, account: Option<u16>) -> Option<Vec<u32>>;
    /// Does something with the conversations of these mails. Only `desk::ALLOWED` ever comes here.
    fn act(&self, mails: &[u32], action: Action) -> engine::worker::Receipt;
    /// Takes back the last thing that the agent did and that was not taken back yet, and nothing that the person did.
    fn undo(&self) -> engine::worker::Receipt;
    /// The headers that an answer to this mail needs, which may have to come from its mail service first.
    fn origin(&self, mail: u32) -> Option<Origin>;
    fn writer(&self, address: &str) -> Option<Writer>;
    /// A new Message-ID without its brackets, for a mail from this address.
    fn marker(&self, address: &str) -> String;
    /// Keeps this as a draft. It never leaves by itself.
    fn draft(&self, paper: Paper, expected: Option<engine::outbox::DraftRevision>, automatic: bool) -> engine::worker::Receipt;
    /// Whether the person has the draft with this marker open and may be typing in it.
    fn is_writing(&self, marker: &str) -> Option<bool>;
    fn before(&self) -> Option<Before>;
    /// An agent has sorted what needs the person, so the list of it is another one now.
    fn sorted(&self);
    /// An agent has noted how the person writes, and they should know.
    fn styled(&self);
    /// When something stands in the calendar of the person, or of one of these others, between these two moments. In words for the agent why that cannot be said.
    fn calendar(&self, from: u32, till: u32, guests: &[String]) -> Option<Result<free::Calendar, String>>;
    /// Shows the person an invite that is filled in, which only they can send. In words for the agent why that cannot be done.
    fn propose(&self, wish: agenda::Wish) -> Option<Result<(), String>>;

    /// The meeting that Claude is to prepare the person for. An error says that they have not turned this on, or that there is none.
    fn meeting(&self) -> Option<Result<brief::Meeting, String>>;

    /// Something new is known about a meeting.
    fn prepared(&self);

    /// The client about whom the person asks what was agreed. An error says that they ask about nobody now.
    fn client(&self) -> Option<Result<agreed::Client, String>>;

    /// Something was noted about that client.
    fn agreed(&self);

    /// The recorded call whose summary is to be written now, by its name in `calls`. An error says that there is none.
    fn call(&self) -> Option<Result<u32, String>>;

    /// That summary was handed in.
    fn summed(&self);
}
