---
type: lesson
universe: live
status: verified
verified: 2026-12-27
revision: 8b991fc
kinds: [calendar, permission, assistant, read]
applies: [mac/src/diary.rs, mac/src/planner.rs, agent/src/free.rs, agenda/src/line.rs]
regression: agent/tests/whole.rs
test: knows_when_the_person_is_free
---

# Keep unknown guest availability visible

Reviewed: 115dc7b672413b7f
Sources: `agent/src/free.rs`, `mac/src/diary.rs`, `agent/tests/whole.rs`

## Mistake

An empty busy list can mean the guest's calendar was unavailable. Calling the slot free for everyone would overstate the evidence.

## Correction

The [calendar reader](../../../mac/src/diary.rs#L52-L65) distinguishes known intervals from guests it could not check. [The free-time result](../../../agent/src/free.rs#L73-L84) reports `not_known_for` without returning event titles or locations.

## Verification

Run `cargo test --locked -p agent knows_when_the_person_is_free`. The [regression](../../../agent/tests/whole.rs#L641-L652) checks time ranges, a hidden guest and an unavailable calendar.
