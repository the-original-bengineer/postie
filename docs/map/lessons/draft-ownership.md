---
type: lesson
universe: live
status: verified
verified: 2026-12-27
revision: 8b991fc
kinds: [draft, assistant, mutation]
applies: [agent/src/desk.rs, mac/src/agents.rs, mac/src/composer.rs, mac/src/drafts.rs, engine/src/outbox.rs]
regression: agent/tests/whole.rs
test: changes_only_drafts_of_its_own
---

# Respect a draft after the user takes over

Reviewed: 93ed9e21412012a4
Sources: `agent/src/desk.rs`, `agent/tests/whole.rs`

## Mistake

The same Message-ID can survive a user edit. Treating it as continuing permission to rewrite a draft could overwrite the person's text.

## Correction

[Desk::change](../../../agent/src/desk.rs#L647-L667) checks that the draft is known, closed and still matches its recorded text. Keep the existing recipient and thread when revising a permitted draft.

## Verification

Run `cargo test --locked -p agent changes_only_drafts_of_its_own`. The [regression](../../../agent/tests/whole.rs#L329-L360) checks an allowed rewrite, an open draft, an intervening human edit and an unrelated draft.
