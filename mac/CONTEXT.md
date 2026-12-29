# The native Mac window

## Inputs

- Working inputs are `src/main.rs` and the affected component from `../docs/map/objects/window.md`.
- Reference inputs are `Cargo.toml`, `../AGENT.md` and `../docs/architecture/engineering/standards.md`.

## Process

1. Trace the user action from [keyboard](src/keys.rs), menus or view to its owner. For rows start in [mails](src/mails.rs) and [list](src/list.rs). For reading use [reader](src/reader.rs) and [scenes](src/scenes.rs). For drafting follow [composer](src/composer.rs), the panel that [words a mail anew](src/composer/reword.rs) and [drafts](src/drafts.rs).
2. Keep AppKit mutations on the main thread. Follow worker results through account, selection and window changes. Inspect cancellation, focus and unsaved edits.
3. Separate [assistant calls](src/agents.rs) and [panel](src/claude.rs) from [calendar state](src/planner.rs), [week](src/week.rs), [event card](src/card.rs), [right clicks](src/quick.rs), [list of colleagues](src/mates.rs) and [invite editor](src/plan.rs). The panel under the search field is [anything](src/anything.rs), drawn by its [page](src/anything/page.rs), and what fits is decided in [the agent crate](../agent/src/anything.rs) beside the engine's search for mail. [side](src/side.rs) owns the one place at the right of the mail, which the panel shares with [My Day](src/today.rs). [brief](src/brief.rs) covers the list and the mail as the week does, but goes on under the sidebar and the title bar, over the [sky](src/sky.rs) and with the [weather](src/weather.rs), and [meeting](src/meeting.rs) is a window of its own. What lies on a sheet of its own in which look is decided in [panes](src/panes.rs), and [air](src/air.rs) makes the light behind them. [recorder](src/recorder.rs) leads a call from its first sound to its summary, [sound](src/sound.rs) is Core Audio, [meet](src/meet.rs) reads the page of Google Meet for who speaks, [hover](src/hover.rs) has the two floating windows, [ask](src/hover/ask.rs) the questions in the middle of a call, [tray](src/tray.rs) the menu bar as [the agent crate](../agent/src/menu.rs) lays it out, [hotkey](src/hotkey.rs) the two keys that work in any app, [tell](src/tell.rs) the small window that one of them opens to write a mail from a sentence, [calls](src/calls.rs) what is open and what can be done with it, and [page](src/calls/page.rs) how the list, the page and the cards look. [client](src/client.rs) and [papers](src/papers.rs) gather what is known about clients and files, their `page` files and [all](src/client/all.rs) lay it out, [needs](src/needs.rs) and [waits](src/waits.rs) hold the answers on Needs You and the nudges on Follow Up, [look](src/look.rs) has what these pages share, and [stead](src/stead.rs) puts their pages in the window. [away](src/away.rs) holds what Google has set for being out of the office, and [its page](src/prefs/away.rs) is one of the settings. [week](src/week.rs) turns the [slider](src/switch.rs) and the [calendar side of the sidebar](src/shelf.rs).

## Outputs

Scoped Rust/AppKit changes and a repeatable check. Keep [branding and build steps](../tools/CONTEXT.md) separate from behavioural work.

## Check

On a Mac run `cargo check --locked -p email-mac`. For visible changes use the [invented mailbox](../AGENT.md#try-it-with-invented-mail-first) in a fresh scratch directory, with no personal account. Inspect keyboard access, focus, VoiceOver and a narrow window. Record what was actually exercised.
