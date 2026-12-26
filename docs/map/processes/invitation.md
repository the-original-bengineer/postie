---
type: process
universe: live
status: verified
verified: 2026-12-27
revision: 8b991fc
consumes: [../objects/assistant.md, ../objects/calendar.md]
produces: [../objects/window.md, ../objects/calendar.md]
---

# From invitation proposal to calendar save

Reviewed: fa74e28c55449db8
Sources: `agent/src/desk.rs`, `mac/src/agents.rs`, `mac/src/plan.rs`, `mac/src/planner.rs`, `agenda/src/work.rs`, `agenda/src/line.rs`

## Input → Movement → Output

An assistant can propose a meeting. The Mac opens a prefilled editor. A user who chooses to send submits a calendar request, and a successful response updates the book.

## Why this shape

A useful proposal can still have the wrong account, guest or time. The user needs a chance to change or cancel it before a provider request.

## Steps

1. [Desk::propose](../../../agent/src/desk.rs#L417) constructs a wish. The [Mac adapter](../../../mac/src/agents.rs#L234) calls [plan::propose](../../../mac/src/plan.rs#L234-L242), which checks for a writable calendar and opens the editor.
2. The [send handler](../../../mac/src/plan.rs#L536-L558) checks the edited wish. [Planner::save](../../../mac/src/planner.rs#L179-L182) submits `Ask::Save`.
3. [The worker](../../../agenda/src/work.rs#L156-L176) calls [Google save](../../../agenda/src/line.rs#L354) and applies a successful result to the book. A [mailed RSVP](../../../agenda/src/work.rs#L208) has a different path.

## If you change this

- **Hits** — proposal fields, validation, user confirmation, guest notifications and event refresh.
- **Does not hit** — outgoing mail retries or authority for Claude to send.

## Surfaces

The [assistant](../objects/assistant.md) proposes. The [window](../objects/window.md) lets the user decide. The [calendar worker](../objects/calendar.md) handles provider effects.

## See

[Save and answer requests](../../../agenda/src/line.rs#L354-L389).

## Verification

Run `cargo test --locked -p agent -p agenda`. Compare the [unsent proposal](../../../agent/tests/whole.rs#L508), [explicit save](../../../agenda/tests/whole.rs#L253) and [quiet mail acknowledgement](../../../agenda/tests/whole.rs#L309-L312). Inspect cancellation in the editor separately.
