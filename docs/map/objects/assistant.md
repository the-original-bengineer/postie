---
type: object
universe: live
status: verified
verified: 2026-12-28
revision: main
cluster: assistant
entity: agent/src/lib.rs
---

# The assistant’s access to Postie

Reviewed: 83bb91a5866fbb8e
Sources: `agent/src/lib.rs`, `agent/src/tools.rs`, `agent/src/desk.rs`

The `App` trait describes the operations Postie offers. `Reach` narrows the tools available in an individual session.

## Why this shape

The interactive panel, the unattended morning sort and the preparation of a meeting use the same app. A background task needs less authority, even if a message asks it to do more.

## Shape

[Reach::has](../../../agent/src/lib.rs#L106-L125) distinguishes All from the narrow jobs, such as Sort, Nudge, Brief and Call. [Tool discovery](../../../agent/src/tools.rs#L22) filters names. [Desk::call](../../../agent/src/desk.rs#L129-L171) rechecks access and dispatches each operation.

## Connected to

The [MCP path](../processes/assistant-call.md) passes requests to Postie. [Mail](mail.md) supplies conversations. A [proposal](../processes/invitation.md) opens an editor for the user. A [recorded call](calls.md) is written up without mail, and all of them can be searched from the panel. The development assistant reading this repository is a separate actor.

## If you change this

- **Hits** — tool discovery, direct calls, Mac callbacks, automated reach and permission tests.
- **Does not hit** — authority to send, delete, block or unsubscribe. The exposed API has no such operation. The assistant reads only its own unchanged drafts. A write needs a receipt from the mail worker.

## Surfaces

The panel, external MCP callers, the optional morning job, the [clearing of Needs You](../../../mac/src/claude.rs#L436) that the person starts and the optional [preparation of a meeting](../../../mac/src/claude.rs#L494) use the protocol. In the panel [Helper](../../../agent/src/lib.rs#L130) chooses between Claude Code and Codex. These three jobs are Claude Code alone. [A rule without an agent](../../../agent/src/rest.rs#L103) decides what stays out of Needs You. Brief gets one meeting from [App::meeting](../../../agent/src/lib.rs#L228) and writes one [note about it](../../../agent/src/brief.rs#L42). Agreed gets one client, and writes what was settled with them and [where things stand](../../../agent/src/desk.rs#L688). A figure that the named conversations do not have is refused. Call gets one [recorded call](calls.md) from [App::call](../../../agent/src/lib.rs#L240), with its title and guests, and writes its summary. It can run in Claude Code or in Codex. No other caller gets the title or the guests of a meeting in the calendar. All can look into recorded calls, which have both, with [search_calls and read_past_call](calls.md#surfaces). Codex has powers of its own that are [taken away separately](../lessons/codex-tools.md). [Needs You and Follow Up](../../../agent/src/needs.rs#L216) and [style notes](../../../agent/src/style.rs#L25) also have local readers.

## See

[App operations](../../../agent/src/lib.rs#L199-L232).

## Verification

Run `cargo test --locked -p agent`. Check [denial](../../../agent/tests/whole.rs#L296), [permitted reads](../../../agent/tests/whole.rs#L237) and [restricted calls](../lessons/restricted-tools.md).
