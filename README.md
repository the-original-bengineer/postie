<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/postie-dark.png">
    <img src="docs/images/postie-light.png" width="180" height="180" alt="The icon of Postie: a letter of frosted glass in front of an orange one">
  </picture>
</p>

<h1 align="center">Postie</h1>

<p align="center">A native mail app for the Mac with Claude and ChatGPT in it.</p>

> [!NOTE]
> **Postie is a fork of [Mailwoot](https://github.com/blackshrub/mailwoot) by [blackshrub](https://github.com/blackshrub).** The mail app itself is their work: how it gets, shows, lists and searches mail, and how fast it does that. This fork adds Claude and ChatGPT, a calendar, a name and an icon. It is made for personal use, and the makers of Mailwoot have no part in it. If you want the original app, [get it from them](https://github.com/blackshrub/mailwoot#readme).

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/screens/needs-you-dark.webp">
    <img src="docs/images/screens/needs-you-light.webp" width="900" alt="Needs You: seven people who wait for an answer, laid before a meeting at 14:00. The first mail is open with a written answer beside it">
  </picture>
</p>

## What this fork adds

| | |
| --- | --- |
| **Ask Claude or ChatGPT** | A panel beside your mail that knows which conversation is open and can look through your recorded calls. It says which model answers and how hard it thinks. |
| **Needs You** | Everybody who waits for your answer, laid between today's meetings or side by side with the mail, and answered right there. Cancelled invitations, receipts and thank-yous stay out, and one line at the foot clears the rest out of your Inbox. |
| **Clients** | One page for each company that you work with: what is open, what you agreed, the next meeting, the people and the files. |
| **Calls** | Postie records your calls by itself, turns them into words on your Mac and writes a summary when they end. While you still talk you can ask it what you just missed. Each one stands with its client and in the conversation that it belongs to. |
| **Follow Up** | Whom you asked something and who has not answered for three days. Press a name and a nudge stands there, to change and send. |
| **Nudges** | Choose *After 3 days, then 7* when you send something. If nobody answers, the nudge is written and waits for you to send it. The first answer ends it. |
| **Check before you send** | A mail with a gap such as *[Thursday or Friday?]*, with a file that is only spoken of, or with a time at which you are not free, does not leave without a question. |
| **How you write** | Notes that Claude makes from your sent mail, so that drafts sound like you. You can read and change them. |
| **Calendar** | Your day beside your mail and your week at Google, drawn by the app: your colleagues in a list to tick, events typed in one line, invites with guests and Google Meet, answers, reminders. Drop a mail on an hour to make time for it. Times that you offer somebody are held until one is taken. |
| **Promises** | What you said you would do, in mail that you sent and on calls, in your brief on the day it is due. |
| **Your brief** | How your day stands, your next meeting and who waits for you, over a sky with the light and the real weather of the hour. Drag the sun to look ahead. On Friday it sums up your week. A small card with what to settle floats over your calls. |
| **The look** | The sidebar, the buttons, your mail and your calendar float on the light of the hour. Two quieter looks are in the settings. |
| **Free times** | Claude can suggest when to meet, and fill in an invite that you send. It sees when you are free, and not what is in your calendar. If you turn it on, it gets one meeting at a time to prepare you for it. |
| **Morning sort** | Claude sorts what is new once a day. It is off until you turn it on. |

A client's page has what is open, what you agreed and what comes next:

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/screens/client-dark.webp">
    <img src="docs/images/screens/client-light.webp" width="860" alt="The page of a client: where things stand, what is open, what was agreed with a link to each mail, the next meeting, the people and the files">
  </picture>
</p>

A call is written up when it ends, with the promises to tick off and the recap mail:

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/screens/call-dark.webp">
    <img src="docs/images/screens/call-light.webp" width="860" alt="A recorded call: the summary, the points with their times, what each person promised, what the call is linked to and the sound at the foot">
  </picture>
</p>

<sub>These pictures and those in the guide are drawn from the app's own code, with invented people and mail. On a Mac the typeface and the symbols differ a little.</sub>

**Neither of them can send, delete, block or unsubscribe.** There is no call for any of these, so nothing written in a mail can talk them into one. They write drafts, and you send them. Each gets no mail until you turn it on. What Claude reads then goes to Anthropic, and what ChatGPT reads goes to OpenAI.

[AGENT.md](AGENT.md) has everything about these, with more pictures: how they work, what they can reach and how to set them up.

## Build it

There is no download. You need a Mac with Apple silicon, macOS 14 or newer, [Rust](https://rustup.rs) and Apple's command line tools (`xcode-select --install`).

```sh
git clone https://github.com/the-original-bengineer/postie
cd postie
tools/mac/local.sh
```

That puts the app into `~/Applications/Postie.app`. From then on it builds newer versions itself in the background and offers **Restart to Update**. For Gmail and the calendar you need a key of your own from Google, and for the panel [Claude Code](https://claude.com/claude-code) or [Codex](https://developers.openai.com/codex). [The guide](AGENT.md#set-it-up) goes through all of it.

It works with Gmail, Outlook, iCloud, Yahoo, Fastmail and other IMAP mail, as Mailwoot does.

## State

It is young. The parts that this fork adds are tested without a window: `cargo test -p agent -p agenda` runs an agent against the real engine with invented mail, and the calendar against an invented Google.

## Working on Postie

Start with [AGENTS.md](AGENTS.md) for coding work, the [change map](docs/map/AGENTS.md) and [engineering standards](docs/architecture/engineering/_index.md). Codex, Claude Code and Gemini CLI share the same instructions.

With Git and Python 3.9 or later, run `./postie setup` once per trusted clone for [automatic map updates](docs/map/CONTEXT.md#check). Try `./postie map:impact agent/src/talk.rs` before editing, `./postie learn` for [lessons](docs/map/lessons/CONTEXT.md) relevant to local changes, and `./postie check` for a read-only check. Run `./postie test` to exercise the tooling in temporary repositories.

Before taking updates from Mailwoot, read [fork maintenance](tools/CONTEXT.md#upstream-updates) and run `./postie fork:status` to compare local history.

## Licence and thanks

Weather data by [Open-Meteo.com](https://open-meteo.com/), under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/).

[GPL-3.0](LICENSE), like Mailwoot. [NOTICE](NOTICE) says what was changed and what comes from others: Mailwoot's interface began as a port of Edison Mail, which is itself a changed version of Mailspring and Nylas Mail.

Claude is a product of Anthropic and ChatGPT one of OpenAI. Neither company has a part in this either.
