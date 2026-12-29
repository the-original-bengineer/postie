---
type: lesson
universe: live
status: verified
verified: 2026-12-28
revision: main
kinds: [draft, assistant, mutation]
applies: [agent/src/desk.rs, mac/src/agents.rs, mac/src/composer.rs, mac/src/drafts.rs, engine/src/outbox.rs]
regression: agent/tests/whole.rs
test: changes_only_drafts_of_its_own
---

# Respect a draft after the user takes over

Reviewed: e8063973968314b9
Sources: `agent/src/desk.rs`, `agent/tests/whole.rs`, `engine/src/outbox.rs`, `engine/src/store.rs`, `mac/src/agents.rs`

## Mistake

The same Message-ID can survive a user edit. Treating it as continuing permission to rewrite a draft could overwrite the person's text.

## Correction

[Desk::change](../../../agent/src/desk.rs#L860-L884) checks a closed draft against its recorded outbox revision. The mail worker verifies account, marker, revision and unscheduled status inside the write transaction. A human edit transfers control to the person, even if the text stays the same. The assistant can read only its own unchanged drafts.

## Verification

Run `cargo test --locked -p agent changes_only_drafts_of_its_own`. The [regression](../../../agent/tests/whole.rs#L362-L393) checks an allowed rewrite, an open draft, an intervening human edit and an unrelated draft. Also run `cargo test --locked -p agent --test whole` for recipient edits, scheduling, mixed threads and automatic cleanup.
