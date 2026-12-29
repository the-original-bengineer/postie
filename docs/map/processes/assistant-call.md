---
type: process
universe: live
status: verified
verified: 2026-12-29
revision: main
consumes: [../objects/assistant.md, ../objects/mail.md]
produces: [../objects/mail.md, ../objects/window.md]
---

# From MCP request to app action

Reviewed: 945b6b3a05495588
Sources: `agent/src/talk.rs`, `agent/src/door.rs`, `agent/src/desk.rs`, `mac/src/agents.rs`

## Input → Movement → Output

A client issues a tool call. The bridge checks the session's reach and forwards an allowed request to the running app. The client gets a result or a refusal.

## Why this shape

The process speaking MCP can start before the UI. Tool names alone cannot prove permission, and a lost reply must not lead to replay of a possible draft write.

## Steps

1. The [headless entry](../../../mac/src/agents.rs#L50-L58) selects reach. [Protocol handling](../../../agent/src/talk.rs#L44-L79) separates tool listing from invocation.
2. [Line::may](../../../agent/src/talk.rs#L84-L108) checks the requested tool and unattended draft arguments. The [socket bridge](../../../agent/src/talk.rs#L112) passes the call to [the listener](../../../agent/src/door.rs#L47-L67).
3. [Desk::call](../../../agent/src/desk.rs#L136-L179) checks the user's current setting. The [Mac adapter](../../../mac/src/agents.rs#L279-L289) waits for the mail worker to confirm each write. A timeout leaves the outcome unknown. A later user change to the same field expires that part of Undo.

## If you change this

- **Hits** — tool list, call validation, access revocation, undo and draft handling.
- **Does not hit** — the user's ability to send from the normal composer.

## Surfaces

[Assistant clients](../objects/assistant.md) interact with [mail](../objects/mail.md) through the [Mac adapter](../objects/window.md).

## See

[Socket startup](../../../mac/src/agents.rs#L60-L74), [draft ownership](../lessons/draft-ownership.md) and [unattended restrictions](../lessons/restricted-tools.md).

## Verification

Run `cargo test --locked -p agent --test whole`. Inspect [direct calls](../../../agent/tests/whole.rs#L1034) and [bridge reconnection](../../../agent/tests/whole.rs#L1255).
