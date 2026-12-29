---
type: object
universe: live
status: verified
verified: 2026-12-29
revision: main
cluster: calls
entity: agent/src/calls/mod.rs
---

# Recorded calls

Reviewed: 2ca39e58c158163c
Sources: `mac/src/calls.rs`, `mac/src/calls/page.rs`, `mac/src/quiet.rs`, `mac/src/update.rs`, `agent/src/calls/mod.rs`, `agent/src/calls/recap.rs`, `agent/src/calls/letter.rs`, `agent/src/calls/enclose.rs`, `mac/src/calls/letters.rs`, `agent/src/calls/promised.rs`, `agent/src/calls/asked.rs`, `agent/src/calls/live.rs`, `agent/src/calls/hear.rs`, `agent/src/calls/watch.rs`, `agent/src/calls/names.rs`, `agent/src/calls/teams.rs`, `mac/src/recorder.rs`, `mac/src/hover/ask.rs`, `mac/src/meet.rs`, `mac/src/sound.rs`, `mac/listen/Sources/listen/main.swift`

A `Call` is one recording with its lines, notes, summary, recap mail and links. It lives in `calls/<id>/call.json` in the folder with the mail, beside its sound.

## Why this shape

The app can end in the middle of a call, so the sound is written as it comes and the words can be read from it again. The speech model is Swift and large, so it runs in a helper program. A build without that helper still records.

The others come from a tap on what the Mac plays. macOS gives silence instead of an error when the person has not allowed it, and it keeps an old answer for a build that is another app to it. So [ask_others](../../../mac/src/sound.rs#L245) forgets that answer first and has macOS ask anew, through two functions that Apple does not document, and [is_one_sided](../../../agent/src/calls/mod.rs#L239) tells the page and the assistant that half of the call is missing. [Echo](../../../agent/src/calls/hear.rs#L107) keeps the loudspeakers out of the person's words, while the file has the microphone as it was.

## Shape

[Call](../../../agent/src/calls/mod.rs#L141) is the record, and every change goes through [change](../../../agent/src/calls/mod.rs#L609). [Watch](../../../agent/src/calls/watch.rs#L128) decides from the use of the microphone when a call begins and ends. It goes by the app, so another tab that plays would keep a call going. Teams can have the [microphone open without a call](../lessons/open-microphone.md), so for that app [is_in_teams](../../../mac/src/sound.rs#L170) decides. [room](../../../agent/src/calls/names.rs#L197) says from the button to leave on the page of Meet whether the person is still there, and [means](../../../agent/src/calls/watch.rs#L105) takes what they chose on the card of the meeting, so that nobody asks twice. The person can also begin and end one from the [menu bar](window.md) or with a [key that works in any app](../../../mac/src/hotkey.rs). [begin](../../../mac/src/recorder.rs#L382) starts the recording, and [listen](../../../mac/src/recorder.rs#L1226) sends pieces of speech to the helper. [dictate](../../../mac/src/recorder.rs) uses the same microphone and helper for one sentence that is no call, and keeps no sound. [sum](../../../mac/src/recorder.rs#L762) has the assistant write the summary, one call after the other, and the same run writes the [Recap](../../../agent/src/calls/recap.rs#L15), the mail to the guests. [Eyes](../../../mac/src/meet.rs#L91) read the page of Google Meet through Accessibility, and [settle](../../../agent/src/calls/names.rs#L311) names the voices from it. For the Teams app [in_teams](../../../mac/src/meet.rs#L230) finds the window of the call or the small one in its place, and [read](../../../agent/src/calls/teams.rs#L72) says who is on a tile and whether they speak. The class names in both are those of Google and Microsoft and can change on any day, so a name needs seconds of proof, and `meet.txt` beside the call shows how the page or the window was made. Teams in a browser marks who speaks only in the look of the frame, which Accessibility does not give.

A [Task](../../../agent/src/calls/mod.rs#L87) of the person is a promise, and it is kept nowhere else: a tick or a delay from the brief goes into the summary of the call through [in_call](../../../agent/src/promises.rs#L172). It is found there by its words, so [keep_ticks](../../../agent/src/calls/promised.rs#L124) carries both over when the summary is written again. [said](../../../agent/src/promises.rs#L364) leaves out a promise in a mail that [is_same](../../../agent/src/calls/promised.rs#L99) as one from a call, and the mail with the recap keeps none, because it says all of them again.

A promise can carry a [Letter](../../../agent/src/calls/letter.rs), the mail that keeps it, which the writer of the summary hands in as well. [letters](../../../agent/src/calls/letter.rs) says which go with the recap, because everybody was promised the file, and which go alone. [leaves](../../../agent/src/calls/letter.rs) ticks the promise when its mail goes out with as many files as were promised. No agent chooses or hears of a file. [find](../../../agent/src/calls/enclose.rs) judges by names, dates and who has it already, from the mail and from what [Spotlight gave](../../../mac/src/calls/letters.rs). It is sure only of a single file that names the client, and never when the search was cut short.

[Creation](../../../agent/src/calls/mod.rs#L590) reserves the recording folder before any writer starts. A separate start time preserves the date when two recordings begin in the same second. Older calls use the folder number. The poller passes [silence](../lessons/recording.md) to Watch. Automatic capture requires a single current meeting and checks the app, meeting and preference again after microphone consent.

Recording, transcription and summary work [block automatic restarts](../../../mac/src/recorder.rs#L171). Turning agents off cancels the helper and drops queued summaries. The person can request them again.

## Connected to

- **joins:** a [calendar event](calendar.md) by its key, a [mail](mail.md) by number and date, and a client by its place.
- **looks-like-but-is-not:** a meeting, which is a calendar event and exists without a recording.

## If you change this

- **Hits** — the floating bar and notes, the questions in the middle of a call, the Calls page, the promises in the brief, the client page, the mark on a [mail row](window.md), the menu bar, the [assistant's reach](assistant.md) and what the person shares.
- **Does not hit** — mail storage, sync or delivery. A shared call opens as a draft that the person sends.

## Surfaces

The person reads and edits a call on [its page](../../../mac/src/calls/page.rs), which [calls](../../../mac/src/calls.rs) keeps. The list lies over the list of mail and the player at the foot of the page, both as a [Stead](../../../mac/src/stead.rs). A conversation shows its calls as a [Card](../../../mac/src/calls/page.rs#L1477). While it is recorded, [keep](../../../mac/src/recorder.rs#L582) writes only what the recording knows, so an edit on the page stays. The assistant that runs by itself when a call ends reads that one, and writes its summary and its recap mail. It never gets the sound, other mails or a way to send. The recap stands on the same Card until the person deals with it, and leaves from there only without a file. [emails](../../../mac/src/calls/page.rs) lists it on the page of the call with the mails for promises. [keep_promise](../../../mac/src/calls.rs) opens one of those, also from the brief. [follow_up](../../../mac/src/calls.rs#L598) opens it in the window for writing, and [may_answer](../../../agent/src/calls/recap.rs#L44) lets it answer only a mail that every guest was on, because that mail is quoted under it.

In the panel the person can ask about all calls. There [find](../../../agent/src/calls/asked.rs#L63) gives those that fit with the paragraphs behind it, and [whole](../../../agent/src/calls/asked.rs#L91) one call in pages. Speech is often written down with other letters, so where no call has every word, those with most of them come. An answer names a moment as `#call@second`. [Goal](../../../agent/src/claude.rs#L118) reads that, and [show](../../../mac/src/calls.rs#L299) goes there. The call ID identifies a recording even if two calls share a start time. In the middle of a call the person asks in [the window beside it](../../../mac/src/hover/ask.rs). The words so far go along in [the question](../../../agent/src/calls/live.rs), because the call is no recorded one yet, and [hurry](../../../agent/src/calls/hear.rs) first ends the piece that is being heard. The helper has the reach [During](../lessons/restricted-tools.md), which looks things up and changes nothing. Answers live as long as the recording, unless the person puts one into the notes.

The assistant cannot search or read private notes. Summaries from older builds stay local until regenerated, including for sharing and recap mail.

## See

[What the assistant gets](../../../agent/src/calls/mod.rs#L417) and [what it may write](../../../agent/src/calls/mod.rs#L437). [Old sound is cleared](../../../agent/src/calls/mod.rs#L639) after 30 days.

## Verification

Run `cargo test --locked -p agent`, which has [the summary of one call](../../../agent/tests/whole.rs#L757), [its recap mail](../../../agent/tests/whole.rs#L847), [the reach in the middle of a call](../../../agent/tests/whole.rs#L821) and [the questions about past calls](../../../agent/tests/whole.rs#L786). The rules for files are in `cargo test --locked -p agent calls::enclose`. Spotlight, access to the person's folders, attaching, capture, permissions, the helper, the page of Meet, the window of Teams and the windows of Postie need a Mac and a real call. `--sample` data does not record.
