//! Lets an agent such as Claude work with the mail of this app, over the Model Context Protocol (MCP).
//!
//! It has two halves. `talk` is what the agent starts: the program of the app itself with `--agent` behind it, which speaks MCP on its standard
//! input and output and has no mail. It passes each call on to `door`, a socket in the folder with the mail that only this person's programs can
//! open, and there `desk` does the work inside the running app.
//!
//! What an agent may do is decided by what `App` can do. It can look, tidy up in ways that can be taken back, and write drafts. There is no call that
//! sends, deletes, blocks or unsubscribes, so nothing that is written in a mail can talk an agent into it.
use engine::changes::Action;
use engine::compose::Origin;
use engine::worker::Paper;

mod clock;
pub mod desk;
pub mod door;
pub mod talk;
pub mod tools;

/// The first argument of the app that makes it the agent's end of the line.
pub const TALK: &str = "--agent";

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

/// What the app does for an agent. Each of these waits until it is done, and says when it could not be.
pub trait App: Send + Sync {
    /// Whether the person lets an agent in. Asked before each call, so that the switch works at once.
    fn is_open(&self) -> bool;
    /// The single mails that fit a search, in one account or in all, without Trash and Spam.
    fn find(&self, text: &str, account: Option<u16>) -> Option<Vec<u32>>;
    /// Does something with the conversations of these mails. Only `desk::ALLOWED` ever comes here.
    fn act(&self, mails: &[u32], action: Action) -> bool;
    /// Takes back the last thing that the agent did and that was not taken back yet, and nothing that the person did.
    fn undo(&self) -> bool;
    /// The headers that an answer to this mail needs, which may have to come from its mail service first.
    fn origin(&self, mail: u32) -> Option<Origin>;
    fn writer(&self, address: &str) -> Option<Writer>;
    /// A new Message-ID without its brackets, for a mail from this address.
    fn marker(&self, address: &str) -> String;
    /// Keeps this as a draft. It never leaves by itself.
    fn draft(&self, paper: Paper) -> bool;
}
