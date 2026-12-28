---
type: process
universe: live
status: verified
verified: 2026-12-28
revision: main
consumes: [../objects/mail.md]
produces: [../objects/mail.md, ../objects/window.md]
---

# From Gmail sync to a conversation row

Reviewed: fa6bcd225760ffcf
Sources: `engine/src/sync.rs`, `engine/src/store.rs`, `engine/src/index.rs`, `mac/src/mails.rs`, `mac/src/list.rs`

## Input → Movement → Output

A Gmail response supplies changes for one account. The engine updates stored messages and the Mac queries the resulting view. The window receives conversation rows.

## Why this shape

A fetch can be incomplete, delayed or unreadable. The visible list is a projection of the stored state, with special treatment for virtual folders.

## Steps

1. [Sync::next](../../../engine/src/sync.rs#L360) requests work. [Sync::answer](../../../engine/src/sync.rs#L641) processes a numbered reply.
2. The [fetch path](../../../engine/src/sync.rs#L1099-L1124) moves an unreadable message back in the queue. It can [insert a message](../../../engine/src/store.rs#L942) or [fill an existing one](../../../engine/src/store.rs#L993) and report changes. Filling also [corrects the names of the files](../../../engine/src/store.rs#L1026) of a message that an earlier version read.
3. [The Mac list query](../../../mac/src/mails.rs#L1587-L1600) selects search hits, Needs You, Follow Up or [ordinary folder rows](../../../engine/src/index.rs#L315). [List::show](../../../mac/src/list.rs#L1304) applies the result.

## If you change this

- **Hits** — account isolation, unread counts, folder membership, search results and list refresh.
- **Does not hit** — invitation delivery. IMAP has a [separate implementation](../../../engine/src/imap/mod.rs).

## Surfaces

The worker writes [mail](../objects/mail.md). The [window](../objects/window.md) and assistant consume it.

## See

[Gmail state machine](../../../engine/src/sync.rs#L165).

## Verification

Run `cargo test --locked --release -p trial one_mail_that_fails_holds_up_nothing_else` for [an unreadable message](../../../trial/src/main.rs#L860) and check [ordinary folder selection](../../../engine/src/index.rs#L353).

Run `cargo test --locked -p trial rejected_label_changes_settle_when_minimal_replies_omit_history`. The [two Gmail cases](../../../trial/src/main.rs#L708-L716) need the message history ID to resolve a rejected change. [Request that field](../../../engine/src/sync.rs#L404-L414) when checking labels. The [lost-send cases](../../../trial/src/main.rs#L719-L727) require the sent copy to carry the original Message-ID.
