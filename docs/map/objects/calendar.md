---
type: object
universe: live
status: verified
verified: 2026-12-27
revision: 8b991fc
cluster: calendar
entity: agenda/src/lib.rs
---

# Google events and proposed edits

Reviewed: d48f54b85d9aa836
Sources: `agenda/src/lib.rs`, `agenda/src/book.rs`, `agenda/src/work.rs`

A `Wish` is a proposed edit. An `Event` is a calendar entry, and `Book` holds the local calendar view.

## Why this shape

A proposal can be incomplete or cancelled. Showing an invitation before the provider accepts it must not turn it into an event.

## Shape

[Event](../../../agenda/src/lib.rs#L81) carries provider identity and timing. [Wish](../../../agenda/src/lib.rs#L173) represents a requested change. The [worker messages](../../../agenda/src/work.rs#L19-L45) distinguish saves, removals, answers, mail acknowledgements and busy-time queries.

## Connected to

The [Mac planner](../../../mac/src/planner.rs#L100) consumes updates from the worker. [Assistant availability](../lessons/availability.md) uses time ranges. A full calendar record has a different audience.

## If you change this

- **Hits** — local book, provider mapping, event editor, day/week view and recurrence tests.
- **Does not hit** — mail outbox retry logic or permission to send an invitation from the assistant.

## Surfaces

The worker updates [Book](../../../agenda/src/book.rs#L14). The planner displays it and sends requests back through the worker.

## See

[Save handling](../../../agenda/src/work.rs#L156-L172) and [invitation path](../processes/invitation.md).

## Verification

Run `cargo test --locked -p agenda`. Compare [invites and cancellation](../../../agenda/tests/whole.rs#L253), [RSVPs](../../../agenda/tests/whole.rs#L291) and [missing access](../../../agenda/tests/whole.rs#L316).
