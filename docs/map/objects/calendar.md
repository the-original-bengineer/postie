---
type: object
universe: live
status: verified
verified: 2026-12-29
revision: main
cluster: calendar
entity: agenda/src/lib.rs
---

# Google events and proposed edits

Reviewed: 479b168f82e54ec9
Sources: `agenda/src/lib.rs`, `agenda/src/book.rs`, `agenda/src/work.rs`, `agenda/src/series.rs`, `agent/src/holds.rs`, `mac/src/holds.rs`

A `Wish` is a proposed edit. An `Event` is a calendar entry, and `Book` holds the local calendar view.

## Why this shape

A proposal can be incomplete or cancelled. Showing an invitation before the provider accepts it must not turn it into an event.

## Shape

[Event](../../../agenda/src/lib.rs#L89) carries provider identity and timing. [Wish](../../../agenda/src/lib.rs#L201) represents a requested change. The [worker messages](../../../agenda/src/work.rs#L37-L90) distinguish saves, removals, answers, mail acknowledgements and busy-time queries.

An event that repeats stands in the book once for each day. Its rule is kept beside it, and [series](../../../agenda/src/series.rs) works out what a change means for this one, all later ones or all of them, and which of these the person is offered. See [cutting a series](../lessons/cut-series.md).

## Connected to

The [Mac planner](../../../mac/src/planner.rs#L176) consumes updates from the worker. [Assistant availability](../lessons/availability.md) uses time ranges. A full calendar record has a different audience. The book tracks confirmed coverage separately for each account and calendar. Automatic holds require permission for the sending account’s primary calendar and confirmed free time. [Reserve the provider IDs](../../../agent/src/holds.rs#L113) in the offer before dispatch. [Reconciliation](../../../agent/src/holds.rs#L127) checks the calendar, account, time and version before a release, including after an interrupted save. See [lost hold receipts](../lessons/hold-receipts.md).

## If you change this

- **Hits** — local book, provider mapping, event editor, day/week view and recurrence tests.
- **Does not hit** — mail outbox retry logic or permission to send an invitation from the assistant.

## Surfaces

The worker updates [Book](../../../agenda/src/book.rs#L14). The planner displays it and sends requests back through the worker. The [week](../../../mac/src/week.rs) and [My Day](../../../mac/src/today.rs) draw the same events. The day leaves out the calendars of colleagues. The [brief](../../../mac/src/brief.rs) reads the person's own meetings of today and tomorrow through [Day](../../../agenda/src/day.rs#L21), which also has its words. [Sky](../../../agenda/src/sky.rs#L89) and [Weather](../../../agenda/src/weather.rs#L70) are plain functions of a moment beside it.

The [picker of colleagues](../../../mac/src/mates.rs) shows what [Crowd](../../../agenda/src/staff.rs#L223) makes of the mail, the meetings and the directory of the company. A tick in it adds a calendar at once.

A typed line becomes a time and a title in [said](../../../agenda/src/said.rs#L193). A name in it only makes a guest when [meant](../../../agenda/src/said.rs#L64) is sure of one address.

## See

[Save handling](../../../agenda/src/work.rs#L185-L252) and [invitation path](../processes/invitation.md).

## Verification

Run `cargo test --locked -p agenda`. A [series as a whole](../../../agenda/tests/series.rs) has a fake service of its own. Compare [invites and cancellation](../../../agenda/tests/whole.rs#L297), [RSVPs](../../../agenda/tests/whole.rs#L390) and [missing access](../../../agenda/tests/whole.rs#L445).
