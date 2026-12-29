---
type: object
universe: live
status: verified
verified: 2026-12-29
revision: main
cluster: mac
entity: mac/src/main.rs
---

# The Mac window and its workers

Reviewed: 0ec65e54abf3edc2
Sources: `mac/src/main.rs`, `mac/src/mails.rs`, `mac/src/list.rs`

The `email-mac` package builds the native window and the headless bridge in one executable.

## Why this shape

The bridge can start without opening the window. The window keeps AppKit state separate from mail work that can take time.

## Shape

[Startup](../../../mac/src/main.rs#L2319-L2328) handles the bridge flag. [Window setup](../../../mac/src/main.rs#L1824) builds the UI. [Mail requests](../../../mac/src/mails.rs#L776-L787) carry a changing list number and selection. [List::show](../../../mac/src/list.rs#L1332) receives results.

## Connected to

[Mail](mail.md) provides rows. [Assistant callbacks](../../../mac/src/agents.rs#L122) and the [calendar planner](../../../mac/src/planner.rs#L255) connect the fork's features to the window. Their policies live in the respective crates.

The search field opens [a panel of its own](../../../mac/src/anything.rs) that never takes the keys from it. It reads the mail from [the list behind](../../../mac/src/list.rs) and never searches it a second time, so an answer that [is not the last one](../../../mac/src/mails.rs) must not reach it. Everything else it finds with [Things](../../../agent/src/anything.rs), put together when it opens and dropped when it closes.

The right side of the window holds one thing at a time, the assistant panel or My Day. [side](../../../mac/src/side.rs) decides which and [Panes::beside](../../../mac/src/panes.rs#L403) slides it. The week and the [brief](../../../mac/src/brief.rs#L444) each cover the list and the mail with [Panes::cover](../../../mac/src/panes.rs#L349), one at a time. The brief does so with `Panes::fill`, so it lies under the sidebar and the title bar too, and counts itself how much of it is [covered](../../../mac/src/brief.rs#L440). While [either does](../../../mac/src/main.rs#L1108), no key and no agent may act on the mail that is chosen under it. [Needs You](../../../mac/src/needs.rs), [Follow Up](../../../mac/src/waits.rs), all clients and all files take that room as well, with [Panes::widen](../../../mac/src/panes.rs#L354). [stead](../../../mac/src/stead.rs#L256) decides when they have it. They make room for the week, for the brief and for an open mail, and come back after it, and while they are there the keys that act on mail end in [stead::takes](../../../mac/src/stead.rs#L285). `Panes::dress` lays the panes on sheets or edge to edge, as the look in the settings says, and [air](../../../mac/src/air.rs) gives the window the light of the sky behind them. The [slider](../../../mac/src/switch.rs) follows the place that is open and does not decide it.

The [menu bar](../../../mac/src/tray.rs) shows what [menu](../../../agent/src/menu.rs) decides for each moment, and is there without a window too. While a call is recorded it gives no names and no mail, because the screen may be shared. Its menu is put together when somebody opens it, and what a line does runs after the menu is gone, because it can take the icon away.

The button at the foot of the sidebar for being [out of the office](../../../mac/src/away.rs) says what Google has set, asked once an hour. [Its page](../../../mac/src/prefs/away.rs) is built again only for something new, because somebody may be typing on it. A change needs [a key of its own](../lessons/own-key.md).

## If you change this

- **Hits** — selection, rendering, keyboard handling, asynchronous updates, focus and the widths that the person gave the panes.
- **Does not hit** — mail persistence or provider scopes for a layout-only change.

## Surfaces

An answer written on Needs You, or a nudge written on Follow Up, leaves through [its window](../../../mac/src/composer.rs), which stays out of sight unless it has something to ask, so every check before sending holds there too. So does a mail from [the small window over any app](../../../mac/src/tell.rs). That one takes the keyboard without bringing the app to the front, so it brings it itself when the window for writing has a question.

To, Cc and Bcc are [fields of their own kind](../../../mac/src/recipients.rs), because AppKit drops a recipient on another field as the bare text of the name. There the person goes over with the address and leaves the first field. The menu bar reaches the window for writing through the methods in `WRITING`, which nothing else answers to.

The star in the window for writing opens [a panel](../../../mac/src/composer/reword.rs) that lies in the window itself and [flows](../../../mac/src/flow.rs) out of the button and back. While the helper works, a [light](../../../mac/src/shimmer.rs) lies over the words in question. It is a view of its own beside the text, so it never changes the text or what is saved of it. From the question until the person has chosen, the text view shows words that are not theirs. Whatever saves, sends or shows the mail reads `Sheet::mine` and not the text view, and Undo gives up the new words first.

The app starts [agent access, morning scheduling and calendar work](../../../mac/src/main.rs#L2404-L2407). Workers return data to Mac controls.

## See

[AppKit change guide](../../../mac/CONTEXT.md) and [list presentation](../../../mac/src/list.rs#L1332).

## Verification

Run `cargo check --locked -p email-mac`. In a synthetic mailbox, switch views during a refresh and verify the visible selection, focus and draft content. Check the [Mac procedure](../../../mac/CONTEXT.md#check).
