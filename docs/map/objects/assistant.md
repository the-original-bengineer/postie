---
type: object
universe: live
status: verified
verified: 2026-12-27
revision: 8b991fc
cluster: assistant
entity: agent/src/lib.rs
---

# The assistant’s access to Postie

Reviewed: 9a3e597385be890c
Sources: `agent/src/lib.rs`, `agent/src/tools.rs`, `agent/src/desk.rs`

The `App` trait describes the operations Postie offers. `Reach` narrows the tools available in an individual session.

## Why this shape

The interactive panel, the unattended morning sort and the preparation of a meeting use the same app. A background task needs less authority, even if a message asks it to do more.

## Shape

[Reach::has](../../../agent/src/lib.rs#L58-L68) distinguishes All, Sort, Nudge and Brief. [Tool discovery](../../../agent/src/tools.rs#L21) filters names. [Desk::call](../../../agent/src/desk.rs#L117-L144) rechecks access and dispatches each operation.

## Connected to

The [MCP path](../processes/assistant-call.md) passes requests to Postie. [Mail](mail.md) supplies conversations. A [proposal](../processes/invitation.md) opens an editor for the user. The development assistant reading this repository is a separate actor.

## If you change this

- **Hits** — tool discovery, direct calls, Mac callbacks, automated reach and permission tests.
- **Does not hit** — authority to send, delete, block or unsubscribe. The exposed API has no such operation.

## Surfaces

The panel, external MCP callers, the optional morning job and the optional [preparation of a meeting](../../../mac/src/claude.rs#L342) use the protocol. In the panel [Helper](../../../agent/src/lib.rs#L73) chooses between Claude Code and Codex. The two unattended jobs are Claude Code alone. Brief gets one meeting from [App::meeting](../../../agent/src/lib.rs#L164) and writes one [note about it](../../../agent/src/brief.rs#L42). No other caller gets a title or a guest list. Codex has powers of its own that are [taken away separately](../lessons/codex-tools.md). [Needs You and Follow Up](../../../agent/src/needs.rs#L203) and [style notes](../../../agent/src/style.rs#L25) also have local readers.

## See

[App operations](../../../agent/src/lib.rs#L135-L168).

## Verification

Run `cargo test --locked -p agent`. Check [denial](../../../agent/tests/whole.rs#L261), [permitted reads](../../../agent/tests/whole.rs#L202) and [restricted calls](../lessons/restricted-tools.md).
