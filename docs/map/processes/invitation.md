---
type: process
universe: live
status: verified
verified: 2026-12-29
revision: main
consumes: [../objects/assistant.md, ../objects/calendar.md]
produces: [../objects/window.md, ../objects/calendar.md]
---

# From invitation proposal to calendar save

Reviewed: 04f57ad42c16368b
Sources: `agent/src/desk.rs`, `mac/src/agents.rs`, `mac/src/plan.rs`, `mac/src/planner.rs`, `agenda/src/work.rs`, `agenda/src/line.rs`

## Input → Movement → Output

An assistant can propose a meeting. The Mac opens a prefilled editor. A user who chooses to send submits a calendar request, and a successful response updates the book.

## Why this shape

A useful proposal can still have the wrong account, guest or time. The user needs a chance to change or cancel it before a provider request.

## Steps

1. [Desk::propose](../../../agent/src/desk.rs#L510) constructs a wish. The [Mac adapter](../../../mac/src/agents.rs#L316) calls [plan::propose](../../../mac/src/plan.rs#L372-L379), which checks for a writable calendar and opens the card.
2. The person changes the card. While a guest is typed, the field [fills in](../../../engine/src/people.rs) only a name that goes on where the letters stop. A typed line sets the time, and [Plan::meant](../../../mac/src/plan.rs#L683) adds only guests whom it names without doubt and offers the others. The [send handler](../../../mac/src/plan.rs#L1169-L1204) checks the edited wish. [Planner::save](../../../mac/src/planner.rs#L370-L461) submits `Ask::Save`. For one of a series the window [asks first](../../../agenda/src/series.rs) which of them are meant and says who gets an email.
3. [The worker](../../../agenda/src/work.rs#L148-L252) calls [Google save](../../../agenda/src/line.rs#L412) and applies a successful result to the book. A create persists separate event and Meet IDs. A retry checks the original calendar first. Undo targets the returned event and version, including when requested before the save finished. A [mailed RSVP](../../../agenda/src/work.rs#L539) has a different path.

## If you change this

- **Hits** — proposal fields, validation, user confirmation, guest notifications and event refresh.
- **Does not hit** — outgoing mail retries or authority for Claude to send.

## Surfaces

The [assistant](../objects/assistant.md) proposes. The [window](../objects/window.md) lets the user decide. The [calendar worker](../objects/calendar.md) handles provider effects.

## See

[Save and answer requests](../../../agenda/src/line.rs#L412-L533).

## Verification

Run `cargo test --locked -p agent -p agenda`. Compare the [unsent proposal](../../../agent/tests/whole.rs#L1085), [explicit save](../../../agenda/tests/whole.rs#L297) and [quiet mail acknowledgement](../../../agenda/tests/whole.rs#L408-L411). Inspect cancellation in the editor separately.
