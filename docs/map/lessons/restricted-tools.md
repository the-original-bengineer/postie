---
type: lesson
universe: live
status: verified
verified: 2026-12-29
revision: main
kinds: [assistant, permission, job, api]
applies: [agent/src/lib.rs, agent/src/brief.rs, agent/src/claude.rs, agent/src/tools.rs, agent/src/talk.rs, agent/src/morning.rs, mac/src/claude.rs]
regression: agent/tests/whole.rs
test: gets_less_when_nobody_watches
---

# Check unattended permissions on every call

Reviewed: 4153d99c3cfd7142
Sources: `agent/src/lib.rs`, `agent/src/talk.rs`, `agent/tests/whole.rs`

## Mistake

Filtering the advertised tools alone would leave direct calls unchecked. Even an allowed reply tool could add recipients if it accepted the full interactive payload.

## Correction

Keep [Reach::has](../../../agent/src/lib.rs#L135-L162) aligned with [Line::may](../../../agent/src/talk.rs#L84-L108). Name a tool that belongs to one reach there. The last arm gives everything unnamed to All, so a new tool with private data would reach the panel and every external caller. Sort can classify, read what was sent lately and note promises. Nudge can also write a bounded number of replies with only the original target and body. Brief can read one meeting and mail, and note down what it found about that meeting. Call can read one recorded call and the notes on how the person writes, and keeps its summary and the mails after it with that call. It hears nothing about files. Strangers speak in a call and get the mail after it, so samples of other mails are refused there. During answers the person in the middle of a call. It can search and read mail and calls and see when they are free, and it has no tool that writes, because the words of strangers are in its question. Reword has no tool at all, because its question already holds all that it needs, and [its program](../../../agent/src/claude.rs) starts without a server for them. The same holds for Tell, and `Reach::is_alone` names both.

## Verification

Run `cargo test --locked -p agent gets_less_when_nobody_watches` and `cargo test --locked -p agent prepares_one_meeting_and_nothing_else`. The [regression](../../../agent/tests/whole.rs#L1034-L1082) compares listed tools with permitted and rejected calls, including extra recipients. [The one for meetings](../../../agent/tests/whole.rs#L1084) checks that no other caller sees a title or a guest, and [the one for calls](../../../agent/tests/whole.rs#L847) that samples are refused.
