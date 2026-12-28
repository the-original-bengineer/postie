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

Reviewed: 44e2892d5fffc7e8
Sources: `agent/src/calls/mod.rs`, `agent/src/calls/recap.rs`, `agent/src/calls/hear.rs`, `agent/src/calls/watch.rs`, `agent/src/calls/names.rs`, `mac/src/recorder.rs`, `mac/src/meet.rs`, `mac/listen/Sources/listen/main.swift`

A `Call` is one recording with its lines, notes, summary, recap mail and links. It lives in `calls/<id>/call.json` in the folder with the mail, beside its sound.

## Why this shape

The app can end in the middle of a call, so the sound is written as it comes and the words can be read from it again. The speech model is Swift and large, so it runs in a helper program. A build without that helper still records.

The others come from a tap on what the Mac plays. macOS gives silence instead of an error when the person has not allowed it, so [is_one_sided](../../../agent/src/calls/mod.rs#L202) tells the page and the assistant that half of the call is missing. [Echo](../../../agent/src/calls/hear.rs#L104) keeps the loudspeakers out of the person's words, while the file has the microphone as it was.

## Shape

[Call](../../../agent/src/calls/mod.rs#L120) is the record, and every change goes through [change](../../../agent/src/calls/mod.rs#L556). [Watch](../../../agent/src/calls/watch.rs#L98) decides from the use of the microphone when a call begins and ends. [begin](../../../mac/src/recorder.rs#L237) starts the recording, and [listen](../../../mac/src/recorder.rs#L856) sends pieces of speech to the helper. [sum](../../../mac/src/recorder.rs#L559) has the assistant write the summary, one call after the other, and the same run writes the [Recap](../../../agent/src/calls/recap.rs#L15), the mail to the guests. [Eyes](../../../mac/src/meet.rs#L77) read the page of Google Meet through Accessibility, and [settle](../../../agent/src/calls/names.rs#L275) names the voices from it. The class names of that page are Google's and can change on any day, so a name needs seconds of proof, and `meet.txt` beside the call shows how the page was made.

## Connected to

- **joins:** a [calendar event](calendar.md) by its key, a [mail](mail.md) by number and date, and a client by its place.
- **looks-like-but-is-not:** a meeting, which is a calendar event and exists without a recording.

## If you change this

- **Hits** — the floating bar and notes, the Calls page, the client page, the mark on a [mail row](window.md), the menu bar, the [assistant's reach](assistant.md) and what the person shares.
- **Does not hit** — mail storage, sync or delivery. A shared call opens as a draft that the person sends.

## Surfaces

The person reads and edits a call on [its page](../../../mac/src/calls/page.rs), which [calls](../../../mac/src/calls.rs) keeps. The list lies over the list of mail and the player at the foot of the page, both as a [Stead](../../../mac/src/stead.rs). A conversation shows its calls as a [Card](../../../mac/src/calls/page.rs#L1267). While it is recorded, [keep](../../../mac/src/recorder.rs#L387) writes only what the recording knows, so an edit on the page stays. The assistant reads one call and writes its summary and its recap mail. It never gets the sound, other mails or a way to send. The recap stands on the same Card until the person deals with it. [follow_up](../../../mac/src/calls.rs#L511) opens it in the window for writing, and [may_answer](../../../agent/src/calls/recap.rs#L44) lets it answer only a mail that every guest was on, because that mail is quoted under it.

## See

[What the assistant gets](../../../agent/src/calls/mod.rs#L375) and [what it may write](../../../agent/src/calls/mod.rs#L398). [Old sound is cleared](../../../agent/src/calls/mod.rs#L579) after 30 days.

## Verification

Run `cargo test --locked -p agent`, which has [the summary of one call](../../../agent/tests/whole.rs#L675) and [its recap mail](../../../agent/tests/whole.rs#L704). Capture, permissions, the helper, the page of Meet and the windows need a Mac and a real call. `--sample` data does not record.
