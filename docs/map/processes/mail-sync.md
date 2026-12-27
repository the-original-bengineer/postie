---
type: process
universe: live
status: verified
verified: 2026-12-27
revision: 27d4f68
consumes: [../objects/mail.md]
produces: [../objects/mail.md, ../objects/window.md]
---

# From Gmail sync to a conversation row

Reviewed: a2214631a02d6bd0
Sources: `engine/src/sync.rs`, `engine/src/store.rs`, `engine/src/index.rs`, `mac/src/mails.rs`, `mac/src/list.rs`

## Input → Movement → Output

A Gmail response supplies changes for one account. The engine updates stored messages and the Mac queries the resulting view. The window receives conversation rows.

## Why this shape

A fetch can be incomplete, delayed or unreadable. The visible list is a projection of the stored state, with special treatment for virtual folders.

## Steps

1. [Sync::next](../../../engine/src/sync.rs#L360) requests work. [Sync::answer](../../../engine/src/sync.rs#L634) processes a numbered reply.
2. The [fetch path](../../../engine/src/sync.rs#L1092-L1117) moves an unreadable message back in the queue. It can [insert a message](../../../engine/src/store.rs#L823) or [fill an existing one](../../../engine/src/store.rs#L874) and report changes. Filling also [corrects the names of the files](../../../engine/src/store.rs#L907) of a message that an earlier version read.
3. [The Mac list query](../../../mac/src/mails.rs#L1397-L1408) selects search hits, Needs You, Follow Up or [ordinary folder rows](../../../engine/src/index.rs#L315). [List::show](../../../mac/src/list.rs#L1277) applies the result.

## If you change this

- **Hits** — account isolation, unread counts, folder membership, search results and list refresh.
- **Does not hit** — invitation delivery. IMAP has a [separate implementation](../../../engine/src/imap/mod.rs).

## Surfaces

The worker writes [mail](../objects/mail.md). The [window](../objects/window.md) and assistant consume it.

## See

[Gmail state machine](../../../engine/src/sync.rs#L165).

## Verification

Run `cargo test --locked --release -p trial one_mail_that_fails_holds_up_nothing_else` for [an unreadable message](../../../trial/src/main.rs#L833) and check [ordinary folder selection](../../../engine/src/index.rs#L353).
