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

Reviewed: b7c7115c01aa5e6f
Sources: `agent/src/lib.rs`, `agent/src/tools.rs`, `agent/src/desk.rs`

The `App` trait describes the operations Postie offers. `Reach` narrows the tools available in an individual session.

## Why this shape

The interactive panel, the unattended morning sort and the preparation of a meeting use the same app. A background task needs less authority, even if a message asks it to do more.

## Shape

[Reach::has](../../../agent/src/lib.rs#L89-L99) distinguishes All, Sort, Nudge and Brief. [Tool discovery](../../../agent/src/tools.rs#L21) filters names. [Desk::call](../../../agent/src/desk.rs#L119-L150) rechecks access and dispatches each operation.

## Connected to

The [MCP path](../processes/assistant-call.md) passes requests to Postie. [Mail](mail.md) supplies conversations. A [proposal](../processes/invitation.md) opens an editor for the user. The development assistant reading this repository is a separate actor.

## If you change this

- **Hits** — tool discovery, direct calls, Mac callbacks, automated reach and permission tests.
- **Does not hit** — authority to send, delete, block or unsubscribe. The exposed API has no such operation.

## Surfaces

The panel, external MCP callers, the optional morning job, the [clearing of Needs You](../../../mac/src/claude.rs#L442) that the person starts and the optional [preparation of a meeting](../../../mac/src/claude.rs#L500) use the protocol. In the panel [Helper](../../../agent/src/lib.rs#L104) chooses between Claude Code and Codex. These three jobs are Claude Code alone. [A rule without an agent](../../../agent/src/rest.rs#L103) decides what stays out of Needs You. Brief gets one meeting from [App::meeting](../../../agent/src/lib.rs#L203) and writes one [note about it](../../../agent/src/brief.rs#L42). No other caller gets a title or a guest list. Codex has powers of its own that are [taken away separately](../lessons/codex-tools.md). [Needs You and Follow Up](../../../agent/src/needs.rs#L215) and [style notes](../../../agent/src/style.rs#L25) also have local readers.

## See

[App operations](../../../agent/src/lib.rs#L174-L207).

## Verification

Run `cargo test --locked -p agent`. Check [denial](../../../agent/tests/whole.rs#L273), [permitted reads](../../../agent/tests/whole.rs#L214) and [restricted calls](../lessons/restricted-tools.md).
