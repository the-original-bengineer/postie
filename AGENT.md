# Mailwoot with an agent

A fork of [Mailwoot](https://github.com/blackshrub/mailwoot) for personal use. Claude, or any other agent that speaks MCP, can work with the mail in the app while it is open.

## What the agent can do

| It can | It cannot |
| --- | --- |
| List accounts, folders and labels | Send anything |
| Search and read mail, and the words inside attached files | Delete mail or mark it as spam |
| Find conversations where somebody waits for you | Unsubscribe or block |
| Archive, label, flag, snooze, set reminders, mark as read | See Trash and Spam |
| Write drafts, with your signature and the older mail under them | Change or delete a draft |

- The things on the right are not switched off. There is no call for them, so nothing written in a mail can talk the agent into one.
- Whatever the agent changes shows in the app with an **Undo** button, except marking as read.
- `agent.log`, in the folder with the mail, says when the agent changed what. It has the numbers of mails and the addresses of drafts, and nothing of what a mail says.
- It is off until you turn it on.
- **What the agent reads goes to the company that runs it.** With Claude that is Anthropic.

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

   Microsoft works the same way with `microsoft.json`, which holds `{"client_id":"..."}`. iCloud, Yahoo, Fastmail and other IMAP mail need no key.

3. Open the app and add an account.

4. In **Settings, General, Agent**, turn on **Let agents on this Mac work with your mail** and press **Copy Setup**.

5. In the Claude desktop app, open Settings, Developer, Edit Config. Paste the setup there, or add its `mailwoot` part to the `mcpServers` that you have. Start Claude again. For Claude Code:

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

`agent/` has all of it but the last step: `tools.rs` is what an agent is told, `talk.rs` speaks MCP with it, `door.rs` is the socket into the app, and `desk.rs` does the work. `mac/src/agents.rs` carries out changes the way a click does. The trait `App` in `agent/src/lib.rs` is the whole list of what is possible.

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
