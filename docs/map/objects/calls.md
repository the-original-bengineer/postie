---
type: object
universe: live
status: verified
verified: 2026-12-28
revision: main
cluster: calls
entity: agent/src/calls/mod.rs
---

# Recorded calls

Reviewed: 9635d6644f8e632d
Sources: `agent/src/calls/mod.rs`, `agent/src/calls/hear.rs`, `agent/src/calls/watch.rs`, `mac/src/recorder.rs`, `mac/listen/Sources/listen/main.swift`

A `Call` is one recording with its lines, notes, summary and links. It lives in `calls/<id>/call.json` in the folder with the mail, beside its sound.

## Why this shape

The app can end in the middle of a call, so the sound is written as it comes and the words can be read from it again. The speech model is Swift and large, so it runs in a helper program. A build without that helper still records.

## Shape

[Call](../../../agent/src/calls/mod.rs#L95) is the record, and every change goes through [change](../../../agent/src/calls/mod.rs#L450). [Watch](../../../agent/src/calls/watch.rs#L98) decides from the use of the microphone when a call begins and ends. [begin](../../../mac/src/recorder.rs#L205) starts the recording, and [listen](../../../mac/src/recorder.rs#L742) sends pieces of speech to the helper. [sum](../../../mac/src/recorder.rs#L494) has the assistant write the summary, one call after the other.

## Connected to

- **joins:** a [calendar event](calendar.md) by its key, a [mail](mail.md) by number and date, and a client by its place.
- **looks-like-but-is-not:** a meeting, which is a calendar event and exists without a recording.

## If you change this

- **Hits** — the floating bar and notes, the Calls page, the client page, the mark on a [mail row](window.md), the menu bar, the [assistant's reach](assistant.md) and what the person shares.
- **Does not hit** — mail storage, sync or delivery. A shared call opens as a draft that the person sends.

## Surfaces

The person reads and edits a call on [its page](../../../mac/src/calls.rs). While it is recorded, [keep](../../../mac/src/recorder.rs#L337) writes only what the recording knows, so an edit on the page stays. The assistant reads one call and writes its summary, and it never gets the sound.

## See

[What the assistant gets](../../../agent/src/calls/mod.rs#L279) and [what it may write](../../../agent/src/calls/mod.rs#L298). [Old sound is cleared](../../../agent/src/calls/mod.rs#L473) after 30 days.

## Verification

Run `cargo test --locked -p agent`, which has [the summary of one call](../../../agent/tests/whole.rs#L645). Capture, permissions, the helper and the windows need a Mac and a real call. `--sample` data does not record.
