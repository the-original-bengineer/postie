# Mailwoot with an agent

A fork of [Mailwoot](https://github.com/blackshrub/mailwoot) for personal use. It adds three things to the app:

- **Needs You**, a list at the top of the sidebar (`G` then `N`) with the conversations that wait for you.
- **Ask Claude**, a panel beside the mail (`Shift+Cmd+K`, or the sparkles in the toolbar).
- A way in for Claude in its own app, or any other agent that speaks MCP, while Mailwoot is open.

## What the agent can do

| It can | It cannot |
| --- | --- |
| List accounts, folders and labels | Send anything |
| Search and read mail, and the words inside attached files | Delete mail or mark it as spam |
| Find conversations where somebody waits for you | Unsubscribe or block |
| Archive, label, flag, snooze, set reminders, mark as read | See Trash and Spam |
| See which conversation is open and what is picked in the list | Read or change a draft that you began |
| Sort the list Needs You | Change a draft of its own that you have edited or have open |
| Write drafts, with your signature and the older mail under them, and change those | Delete a draft |

- The things on the right are not switched off. There is no call for them, so nothing written in a mail can talk the agent into one.
- Whatever the agent changes shows in the app with an **Undo** button, except marking as read.
- `agent.log`, in the folder with the mail, says when the agent changed what. It has the numbers of mails and the addresses of drafts, and nothing of what a mail says.
- It is off until you turn it on. While it is on, any program that runs as you on this Mac can use the same way in.
- **What the agent reads goes to the company that runs it.** With Claude that is Anthropic.

## Needs You

It lists what came into your Inbox in the last 30 days where somebody else wrote last. Newsletters, mailing lists and senders that take no answers are left out. This much needs no agent and nothing leaves your Mac.

When Claude has sorted it, each conversation says what it needs and why, such as *Reply: asks which of two dates suits you*. What needs a reply comes first, then what needs a decision, then what has not been looked at, and at the end what waits for others. A new mail in a conversation makes it new to the list again. Nothing is moved: all of it stays in your Inbox too.

## Ask Claude

The panel runs the [Claude Code](https://claude.com/claude-code) on your Mac, with the account that you are signed in to there, so what you ask counts towards that account. Install it and sign in once in Terminal by typing `claude`.

- It gets the tools in the table above and nothing else: no files, no commands, no web, and none of the settings, hooks or other servers that you have in Claude Code. If a later version of Claude Code brings another tool along, the panel stops before anything is asked.
- A number such as `#123` in an answer opens that conversation.
- Escape stops an answer. Return asks, and Option+Return begins a new line.
- The panel forgets what was said when the app ends. Claude Code keeps a record of its conversations, with the mail that was read in them, under `~/.claude/projects`, and deletes those after 30 days unless you have set another time.

## Set it up

You need a Mac with Apple silicon, macOS 14 or newer, [Rust](https://rustup.rs) and Apple's command line tools (`xcode-select --install`).

1. Build and install it. The first time takes some minutes.

   ```sh
   tools/mac/local.sh
   ```

   It goes to `~/Applications/Mailwoot Agent.app`. It has its own mail, settings and keys, so it can stand beside the original.

2. For Gmail, make your own key at Google, because the original's key is not in the code. In the [Google Cloud console](https://console.cloud.google.com), make a project, turn on the Gmail API, and make an OAuth client of the type **Desktop app**. Download its file to

   ```
   ~/Library/Application Support/local.bengineer.mailwoot/google.json
   ```

   Google also asks who the app is for. This decides how long you stay signed in:

   - For an address of your own Google Workspace, choose **Internal**.
   - For a `gmail.com` address, or one of another organisation, choose **External**, and press **Publish app** before you sign in. While it says *Testing*, Google ends the sign-in after 7 days. Google then warns that it has not checked this app. That is right, because the app is yours, and you can go on.

   If you signed in while it said *Testing*, publish it and sign in once more. An organisation can also block apps that it does not know, and then its administrator has to allow this one.

   Microsoft works the same way with `microsoft.json`, which holds `{"client_id":"..."}`. iCloud, Yahoo, Fastmail and other IMAP mail need no key.

3. Open the app and add an account.

4. Press `Shift+Cmd+K` and **Turn On**. The same switch is in **Settings, General, Agent**. The panel works from here on.

5. If you also want your mail in the Claude app, press **Copy Setup** in those settings. In the Claude desktop app, open Settings, Developer, Edit Config. Paste the setup there, or add its `mailwoot` part to the `mcpServers` that you have. Start Claude again. For Claude Code:

   ```sh
   claude mcp add mailwoot -- "$HOME/Applications/Mailwoot Agent.app/Contents/MacOS/email" --agent
   ```

Then ask, for example: *What needs a reply from me this week? Write drafts for the easy ones.*

## Try it with invented mail first

```sh
cargo run --release -p email-mac -- --sample ~/mailwoot-sample --count 20000
cargo run --release -p email-mac -- --data ~/mailwoot-sample
```

**Copy Setup** in that window leads to the invented mail. Searching, reading and organising work there. Drafts of answers do not, because the headers of the mail that is answered come from a mail service, and there is none.

## How it works

`agent/` has all of it but the last step: `tools.rs` is what an agent is told, `talk.rs` speaks MCP with it, `door.rs` is the socket into the app, `desk.rs` does the work, `needs.rs` works out Needs You, and `claude.rs` runs Claude Code for the panel. `mac/src/agents.rs` carries out changes the way a click does, and `mac/src/claude.rs` is the panel. The trait `App` in `agent/src/lib.rs` is the whole list of what is possible.

```sh
cargo test -p agent
```

This needs no Mac. It runs an agent against the real engine with invented mail.

## Newer versions of the original

```sh
git remote add upstream https://github.com/blackshrub/mailwoot   # once
git fetch upstream && git merge upstream/main
cargo test -p agent && tools/mac/local.sh
```

The app does not update itself, because it was built from source.

## Licence

GPL-3.0, like the original. You can use and change it as you like. Whoever gets a copy of the app from you also has to get its source under the same licence.
