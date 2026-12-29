---
type: object
universe: live
status: verified
verified: 2026-12-28
revision: main
cluster: mail
entity: engine/src/store.rs
---

# A message and its list row

Reviewed: bafd3b1ca7533f62
Sources: `engine/src/store.rs`, `engine/src/index.rs`, `engine/src/outbox.rs`

A stored message is a `Mail`. The conversation a person sees is a `Row`.

## Why this shape

A conversation can contain several messages. Changing a flag on one message can change which conversation appears in a folder and what the count means.

## Shape

[Store](../../../engine/src/store.rs#L91) owns the SQLite connection. [Mail and Row](../../../engine/src/index.rs#L33-L84) distinguish message identity from display identity. [Index::rows](../../../engine/src/index.rs#L298) builds rows from selected messages. Sent leaves drafts out. Rows in Sent, among drafts and in a search that names one of the two [speak for the newest message found there](../../../engine/src/index.rs#L335) and carry the flag `OWN`. A command on such a row still goes to the [newest message](../../../mac/src/mails.rs#L567) of the conversation. Outgoing drafts use a persistent [Message-ID](../../../engine/src/outbox.rs#L1-L8).

## Connected to

[Sync](../processes/mail-sync.md) populates mail. Search, the [window](window.md) and [assistant](assistant.md) consume it. The outbox revision determines whether the assistant may change a draft. A missing Gmail draft triggers a search for its exact sent Message-ID in the same account. An uncertain result remains visible.

## If you change this

- **Hits** — stored identity, index updates, displayed conversations, search and assistant reads.
- **Does not hit** — Google Calendar's event IDs or grid layout.

## Surfaces

Engine transactions write messages. Mac and assistant readers query the stored data and derived indexes.

## See

[Store insertion](../../../engine/src/store.rs#L942) and [folder selection](../../../engine/src/index.rs#L324).

## Verification

Run `cargo test --locked -p engine --lib lists_what_a_plain_look_lists` and `what_is_not_sent_changes_nothing_in_sent`. Compare the [reference listing](../../../engine/src/index.rs#L413) and use [delivery fixtures](fixtures.md) for outbox changes.
