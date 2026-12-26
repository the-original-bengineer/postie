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

Reviewed: b8bbf9ccf1690b71
Sources: `agent/src/lib.rs`, `agent/src/tools.rs`, `agent/src/desk.rs`

The `App` trait describes the operations Postie offers. `Reach` narrows the tools available in an individual session.

## Why this shape

The interactive panel and unattended morning sort use the same app. A background task needs less authority, even if a message asks it to do more.

## Shape

[Reach::has](../../../agent/src/lib.rs#L55-L61) distinguishes All, Sort and Nudge. [Tool discovery](../../../agent/src/tools.rs#L21) filters names. [Desk::call](../../../agent/src/desk.rs#L116-L141) rechecks access and dispatches each operation.

## Connected to

The [MCP path](../processes/assistant-call.md) passes requests to Postie. [Mail](mail.md) supplies conversations. A [proposal](../processes/invitation.md) opens an editor for the user. The development assistant reading this repository is a separate actor.

## If you change this

- **Hits** — tool discovery, direct calls, Mac callbacks, automated reach and permission tests.
- **Does not hit** — authority to send, delete, block or unsubscribe. The exposed API has no such operation.

## Surfaces

The panel, external MCP callers and the optional morning job use the protocol. In the panel [Helper](../../../agent/src/lib.rs#L66) chooses between Claude Code and Codex. The morning job is Claude Code alone. Codex has powers of its own that are [taken away separately](../lessons/codex-tools.md). [Needs You and Follow Up](../../../agent/src/needs.rs#L203) and [style notes](../../../agent/src/style.rs#L25) also have local readers.

## See

[App operations](../../../agent/src/lib.rs#L128-L155).

## Verification

Run `cargo test --locked -p agent`. Check [denial](../../../agent/tests/whole.rs#L251), [permitted reads](../../../agent/tests/whole.rs#L192) and [restricted calls](../lessons/restricted-tools.md).
