---
type: lesson
universe: live
status: verified
verified: 2026-12-28
revision: main
kinds: [integration, job]
applies: [mac/src/sound.rs, mac/src/recorder.rs, agent/src/calls/watch.rs, agent/src/calls/teams.rs]
regression: agent/src/calls/teams.rs
test: a_call_elsewhere_begins_and_ends_while_teams_is_open
---

# An open microphone alone is no call

Reviewed: 16637d2f4d21da59
Sources: `agent/src/calls/teams.rs`, `mac/src/sound.rs`

## Mistake

macOS says which app has the microphone, and that was taken for a call. Others have measured that Microsoft Teams can have it from the moment it starts. Then a question comes as soon as Teams opens, the microphone of a call in Chrome counts for nothing because Teams had it first, and a recording never ends.

## Correction

Ask for a sign that an app gives only in a call. Teams keeps the Mac awake for that long and names the reason. [is_in_teams](../../../mac/src/sound.rs#L170) reads this from macOS without a permission, and [settle](../../../agent/src/calls/teams.rs#L33) lets it decide. Where macOS gives no answer the microphone counts as before. Check any new app for calls while it is open and idle.

## Verification

Run `cargo test --locked -p agent calls::teams`. The [regression](../../../agent/src/calls/teams.rs#L133) has a Meet call and a Teams call with Teams open all the time. What a real Teams does needs a Mac.
