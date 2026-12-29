---
type: lesson
universe: live
status: verified
verified: 2026-12-29
revision: claude/project-thread-jx9iiy
kinds: [draft, mutation]
applies: [engine/src/outbox.rs, mac/src/composer.rs]
regression: engine/src/outbox.rs
test: a_scheduled_mail_waits_while_it_is_changed
---

# Hold a scheduled mail while somebody changes it

Reviewed: 7c18b540a2bd751c
Sources: `engine/src/outbox.rs`

## Mistake

Every save of an open draft kept its time to leave. A mail that was being changed when that time came went out half written, and its window closed over what was not saved yet.

## Correction

The first change [takes the mail back](../../../engine/src/outbox.rs) and what is saved while the window is open has no time. It gets the time again when the window closes. Say it once: a second word finds nothing to hold, and the app takes that for a mail that has left. Where it had really left, the window begins a new draft with what was typed since.

## Verification

Run `cargo test --locked -p engine a_scheduled_mail_waits_while_it_is_changed`. The [regression](../../../engine/src/outbox.rs#L789) saves half a text after the mail was taken back, and gives it the time again. How the [window](../../../mac/src/composer.rs) opens, closes and shows the time needs a Mac.
