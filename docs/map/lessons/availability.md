---
type: lesson
universe: live
status: verified
verified: 2026-12-28
revision: main
kinds: [calendar, permission, assistant, read]
applies: [mac/src/diary.rs, mac/src/planner.rs, agent/src/free.rs, agenda/src/line.rs]
regression: agent/tests/whole.rs
test: knows_when_the_person_is_free
---

# Keep unknown guest availability visible

Reviewed: 0174ebf12cb02042
Sources: `agent/src/free.rs`, `mac/src/diary.rs`, `agent/tests/whole.rs`, `agenda/src/work.rs`, `agenda/src/book.rs`, `agenda/tests/whole.rs`

## Mistake

An empty busy list can mean the guest's calendar was unavailable. Calling the slot free for everyone would overstate the evidence.

## Correction

The [calendar reader](../../../mac/src/diary.rs#L52-L65) distinguishes known intervals from guests it could not check. [The free-time result](../../../agent/src/free.rs#L74-L85) reports `not_known_for` without returning event titles or locations. If any of the person’s own calendars lack confirmed coverage, the worker checks each account with its own credentials. A missing result blocks suggestions and automatic holds.

## Verification

Run `cargo test --locked -p agent knows_when_the_person_is_free`. The [regression](../../../agent/tests/whole.rs#L1071-L1083) checks time ranges, a hidden guest and an unavailable calendar. Run `cargo test --locked -p agenda --test whole` for offline restarts, incomplete responses and recovery.
