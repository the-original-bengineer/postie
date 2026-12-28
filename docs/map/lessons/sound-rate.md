---
type: lesson
universe: live
status: verified
verified: 2026-12-28
revision: main
kinds: [integration]
applies: [mac/src/sound.rs, mac/src/recorder.rs, agent/src/calls/hear.rs]
regression: agent/src/calls/hear.rs
test: hears_that_a_headset_gives_fewer_samples
---

# Take the rate of a call's sound from the running device

Reviewed: e26b0bea1f45c108
Sources: `agent/src/calls/hear.rs`, `mac/src/sound.rs`

## Mistake

A tap tells its format before anything runs. A Bluetooth headset lowers its rate once a call uses its microphone, and the tap may go on to name the old rate. Sound that is read at the wrong rate is too fast, and the speech model then writes down other words without any error.

## Correction

[The source](../../../mac/src/sound.rs#L322) reads the rate of the device after it has started, and counts as old when that changes. [Pace](../../../agent/src/calls/hear.rs#L67) counts the samples that really come and corrects the rate when two spans in a row agree on another one. Silence is no error either: a tap without permission gives zeros, so it is made anew after a while.

## Verification

Run `cargo test --locked -p agent hears_that_a_headset_gives_fewer_samples`. The [regression](../../../agent/src/calls/hear.rs#L489) has headsets at 24 and 16 kHz that claim 48, devices that tell the truth, and a Mac that slept. A real headset needs a Mac.
