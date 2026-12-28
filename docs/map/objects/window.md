---
type: object
universe: live
status: verified
verified: 2026-12-28
revision: main
cluster: mac
entity: mac/src/main.rs
---

# The Mac window and its workers

Reviewed: 23997ce8d533b413
Sources: `mac/src/main.rs`, `mac/src/mails.rs`, `mac/src/list.rs`

The `email-mac` package builds the native window and the headless bridge in one executable.

## Why this shape

The bridge can start without opening the window. The window keeps AppKit state separate from mail work that can take time.

## Shape

[Startup](../../../mac/src/main.rs#L2241-L2250) handles the bridge flag. [Window setup](../../../mac/src/main.rs#L1770) builds the UI. [Mail requests](../../../mac/src/mails.rs#L732-L743) carry a changing list number and selection. [List::show](../../../mac/src/list.rs#L1299) receives results.

## Connected to

[Mail](mail.md) provides rows. [Assistant callbacks](../../../mac/src/agents.rs#L111) and the [calendar planner](../../../mac/src/planner.rs#L246) connect the fork's features to the window. Their policies live in the respective crates.

The right side of the window holds one thing at a time, the assistant panel or My Day. [side](../../../mac/src/side.rs) decides which and [Panes::beside](../../../mac/src/panes.rs#L403) slides it. The week and the [brief](../../../mac/src/brief.rs#L439) each cover the list and the mail with [Panes::cover](../../../mac/src/panes.rs#L349), one at a time. The brief does so with `Panes::fill`, so it lies under the sidebar and the title bar too, and counts itself how much of it is [covered](../../../mac/src/brief.rs#L439). While [either does](../../../mac/src/main.rs#L1079), no key and no agent may act on the mail that is chosen under it. All clients and all files take that room as well, with [Panes::widen](../../../mac/src/panes.rs#L354). [stead](../../../mac/src/stead.rs#L227) decides when they have it. They make room for the week, for the brief and for an open mail, and come back after it, and while they are there the keys that act on mail end in [stead::takes](../../../mac/src/stead.rs#L256). `Panes::dress` lays the panes on sheets or edge to edge, as the look in the settings says, and [air](../../../mac/src/air.rs) gives the window the light of the sky behind them. The [slider](../../../mac/src/switch.rs) follows the place that is open and does not decide it.

## If you change this

- **Hits** — selection, rendering, keyboard handling, asynchronous updates, focus and the widths that the person gave the panes.
- **Does not hit** — mail persistence or provider scopes for a layout-only change.

## Surfaces

The app starts [agent access, morning scheduling and calendar work](../../../mac/src/main.rs#L2326-L2329). Workers return data to Mac controls.

## See

[AppKit change guide](../../../mac/CONTEXT.md) and [list presentation](../../../mac/src/list.rs#L1299).

## Verification

Run `cargo check --locked -p email-mac`. In a synthetic mailbox, switch views during a refresh and verify the visible selection, focus and draft content. Check the [Mac procedure](../../../mac/CONTEXT.md#check).
