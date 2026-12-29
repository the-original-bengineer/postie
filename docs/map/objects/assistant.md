---
type: object
universe: live
status: verified
verified: 2026-12-29
revision: main
cluster: assistant
entity: agent/src/lib.rs
---

# The assistant’s access to Postie

Reviewed: 0f7f61f7b789eeb2
Sources: `agent/src/lib.rs`, `agent/src/tools.rs`, `agent/src/desk.rs`

The `App` trait describes the operations Postie offers. `Reach` narrows the tools available in an individual session.

## Why this shape

The interactive panel, the unattended morning sort and the preparation of a meeting use the same app. A background task needs less authority, even if a message asks it to do more.

## Shape

[Reach::has](../../../agent/src/lib.rs#L135-L162) distinguishes All from the narrow jobs, such as Sort, Nudge, Answer, Brief, Call, During, Reword and Tell. [Tool discovery](../../../agent/src/tools.rs#L22) filters names. [Desk::call](../../../agent/src/desk.rs#L136-L179) rechecks access and dispatches each operation.

## Connected to

The [MCP path](../processes/assistant-call.md) passes requests to Postie. [Mail](mail.md) supplies conversations. A [proposal](../processes/invitation.md) opens an editor for the user. A [recorded call](calls.md) is written up without mail, and all of them can be searched from the panel. The development assistant reading this repository is a separate actor.

## If you change this

- **Hits** — tool discovery, direct calls, Mac callbacks, automated reach and permission tests.
- **Does not hit** — authority to send, delete, block or unsubscribe. The exposed API has no such operation. The assistant reads only its own unchanged drafts. A write needs a receipt from the mail worker.

## Surfaces

The panel, external MCP callers, the optional morning job, the [clearing of Needs You](../../../mac/src/claude.rs#L438) that the person starts and the optional [preparation of a meeting](../../../mac/src/claude.rs#L496) use the protocol. In the panel [Helper](../../../agent/src/lib.rs#L165) chooses between Claude Code and Codex. These three jobs are Claude Code alone. [A rule without an agent](../../../agent/src/rest.rs#L103) decides what stays out of Needs You. Brief gets one meeting from [App::meeting](../../../agent/src/lib.rs#L263) and writes one [note about it](../../../agent/src/brief.rs#L42). Agreed gets one client, and writes what was settled with them and [where things stand](../../../agent/src/desk.rs#L729). A figure that the named conversations do not have is refused. Call gets one [recorded call](calls.md) from [App::call](../../../agent/src/lib.rs#L275), with its transcript, title and guests, and writes its summary and recap. Personal notes and audio stay on the Mac. Answer gets one mail that the person names on the page of Needs You, and writes [one draft to it](../../../mac/src/claude.rs#L547). It can run in Claude Code or in Codex. No other caller gets the title or the guests of a meeting in the calendar. All can look into recorded calls, which have both, with [search_calls and read_past_call](calls.md#surfaces). During can as well, in the [middle of a call](calls.md#surfaces), and it reads mail, but it writes nothing. Reword gets the text that the person writes and [has no tools](../../../agent/src/reword.rs). What it answers is [only shown](../../../mac/src/composer/reword.rs) until the person takes it. Tell gets one sentence from [the small window over any app](../../../mac/src/tell.rs) and has no tools either. It answers with a name and a mail, and [find](../../../agent/src/tell.rs) looks for that name on the Mac, so no contact and no meeting goes to the helper. Codex has powers of its own that are [taken away separately](../lessons/codex-tools.md). [Needs You and Follow Up](../../../agent/src/needs.rs#L271) and [style notes](../../../agent/src/style.rs#L25) also have local readers.

## See

[App operations](../../../agent/src/lib.rs#L234-L275).

## Verification

Run `cargo test --locked -p agent`. Check [denial](../../../agent/tests/whole.rs#L296), [permitted reads](../../../agent/tests/whole.rs#L237) and [restricted calls](../lessons/restricted-tools.md).
