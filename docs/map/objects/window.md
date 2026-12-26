---
type: object
universe: live
status: verified
verified: 2026-12-27
revision: 8b991fc
cluster: mac
entity: mac/src/main.rs
---

# The Mac window and its workers

Reviewed: 7c952d36831c31f5
Sources: `mac/src/main.rs`, `mac/src/mails.rs`, `mac/src/list.rs`

The `email-mac` package builds the native window and the headless bridge in one executable.

## Why this shape

The bridge can start without opening the window. The window keeps AppKit state separate from mail work that can take time.

## Shape

[Startup](../../../mac/src/main.rs#L2134-L2143) handles the bridge flag. [Window setup](../../../mac/src/main.rs#L1673) builds the UI. [Mail requests](../../../mac/src/mails.rs#L624-L635) carry a changing list number and selection. [List::show](../../../mac/src/list.rs#L1277) receives results.

## Connected to

[Mail](mail.md) provides rows. [Assistant callbacks](../../../mac/src/agents.rs#L130) and the [calendar planner](../../../mac/src/planner.rs#L153) connect the fork's features to the window. Their policies live in the respective crates.

## If you change this

- **Hits** — selection, rendering, keyboard handling, asynchronous updates and focus.
- **Does not hit** — mail persistence or provider scopes for a layout-only change.

## Surfaces

The app starts [agent access, morning scheduling and calendar work](../../../mac/src/main.rs#L2215-L2217). Workers return data to Mac controls.

## See

[AppKit change guide](../../../mac/CONTEXT.md) and [list presentation](../../../mac/src/list.rs#L1277).

## Verification

Run `cargo check --locked -p email-mac`. In a synthetic mailbox, switch views during a refresh and verify the visible selection, focus and draft content. Check the [Mac procedure](../../../mac/CONTEXT.md#check).
