---
type: lesson
universe: live
status: verified
verified: 2026-12-29
revision: main
kinds: [calendar, integration]
applies: [agenda/src/series.rs, agenda/src/work.rs, agenda/src/line.rs]
regression: agenda/tests/series.rs
test: a_change_that_breaks_off_loses_nothing
---

# A series is cut in two steps, and either can be lost

Reviewed: 3cc7a93582760eac
Sources: `agenda/src/series.rs`, `agenda/src/work.rs`, `agenda/src/line.rs`, `agenda/tests/series.rs`

## Mistake

Google has no single request for "this and all later ones". The old series gets an end, and a new one is made. When only the first step arrives, every later meeting is gone. A new time for a whole series also makes Google forget single days that were deleted or changed, so a cancelled meeting could come back.

## Correction

The worker writes a [Split](../../../agenda/src/book.rs) to disk before the first step and [mends](../../../agenda/src/work.rs) what broke off before it does anything else. Days that were taken out are listed again as `EXDATE` in every rule whose times change. Undo compares what stands at Google with what was written there, and leaves a series alone that somebody else has changed.

## Verification

The [regression](../../../agenda/tests/series.rs) breaks off between both steps. Run `cargo test --locked -p agenda --test series`, also with `TZ=Australia/Melbourne` and `TZ=America/New_York`. The made-up Google there forgets single days as the real one was reported to do. That the real one restores a deleted event and accepts these rules was not tried with an account.
