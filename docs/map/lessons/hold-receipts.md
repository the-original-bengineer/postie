---
type: lesson
universe: live
status: verified
verified: 2026-12-28
revision: main
kinds: [calendar, integration]
applies: [agenda/src/work.rs, agent/src/holds.rs, mac/src/holds.rs]
regression: agenda/tests/whole.rs
test: a_lost_hold_receipt_is_recovered_before_releasing_the_offer
---

# Record the identity of a hold before sending it

Reviewed: 5e21bdd071b6ddad
Sources: `agenda/src/work.rs`, `agent/src/holds.rs`, `mac/src/holds.rs`, `agenda/tests/whole.rs`

## Mistake

Google can accept a hold and lose the reply. Remembering only acknowledged events leaves the missing slot blocked when the offer is released.

## Correction

[Reserve each ID](../../../agent/src/holds.rs#L113) before posting. Read it back after an uncertain reply and reconcile on later refreshes. Keep release requests across restarts and leave later edits alone.

## Verification

Run `cargo test --locked -p agenda a_lost_hold` and `cargo test --locked -p agent a_late_receipt`. The [fake provider](../../../agenda/tests/whole.rs#L348) loses a receipt and the [reopened offer](../../../agent/src/holds.rs#L242) checks the account, slot and version.
