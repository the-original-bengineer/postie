---
type: process
universe: live
status: verified
verified: 2026-12-27
revision: 27d4f68
consumes: [../objects/assistant.md, ../objects/calendar.md]
produces: [../objects/window.md, ../objects/calendar.md]
---

# From invitation proposal to calendar save

Reviewed: 7012c91dc9ce153a
Sources: `agent/src/desk.rs`, `mac/src/agents.rs`, `mac/src/plan.rs`, `mac/src/planner.rs`, `agenda/src/work.rs`, `agenda/src/line.rs`

## Input → Movement → Output

An assistant can propose a meeting. The Mac opens a prefilled editor. A user who chooses to send submits a calendar request, and a successful response updates the book.

## Why this shape

A useful proposal can still have the wrong account, guest or time. The user needs a chance to change or cancel it before a provider request.

## Steps

1. [Desk::propose](../../../agent/src/desk.rs#L420) constructs a wish. The [Mac adapter](../../../mac/src/agents.rs#L242) calls [plan::propose](../../../mac/src/plan.rs#L350-L357), which checks for a writable calendar and opens the card.
2. The person changes the card. A typed line sets the time, and [Plan::meant](../../../mac/src/plan.rs#L612) adds only guests whom it names without doubt and offers the others. The [send handler](../../../mac/src/plan.rs#L1083-L1111) checks the edited wish. [Planner::save](../../../mac/src/planner.rs#L273-L340) submits `Ask::Save`.
3. [The worker](../../../agenda/src/work.rs#L168-L188) calls [Google save](../../../agenda/src/line.rs#L382) and applies a successful result to the book. A [mailed RSVP](../../../agenda/src/work.rs#L220) has a different path.

## If you change this

- **Hits** — proposal fields, validation, user confirmation, guest notifications and event refresh.
- **Does not hit** — outgoing mail retries or authority for Claude to send.

## Surfaces

The [assistant](../objects/assistant.md) proposes. The [window](../objects/window.md) lets the user decide. The [calendar worker](../objects/calendar.md) handles provider effects.

## See

[Save and answer requests](../../../agenda/src/line.rs#L382-L417).

## Verification

Run `cargo test --locked -p agent -p agenda`. Compare the [unsent proposal](../../../agent/tests/whole.rs#L555), [explicit save](../../../agenda/tests/whole.rs#L280) and [quiet mail acknowledgement](../../../agenda/tests/whole.rs#L336-L339). Inspect cancellation in the editor separately.
