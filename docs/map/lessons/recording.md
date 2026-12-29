---
type: lesson
universe: live
status: verified
verified: 2026-12-28
revision: main
kinds: [permission, job]
applies: [mac/src/recorder.rs, mac/src/quiet.rs, agent/src/calls/]
regression: agent/src/calls/watch.rs
test: silence_after_the_last_app_is_still_a_tick
---

# Keep the recording clock running during silence

Reviewed: 85eaedf18bb31778
Sources: `agent/src/calls/watch.rs`, `mac/src/recorder.rs`, `mac/src/quiet.rs`

## Mistake

Skipping repeated empty samples freezes the countdown after the last calling app quits. The microphone can stay live.

## Correction

[The Mac poller](../../../mac/src/recorder.rs#L200) passes every sample to Watch. A manually started recording with no detected app still waits for the person to stop it.

## Verification

Run `cargo test --locked -p agent calls::watch`. The [regression](../../../agent/src/calls/watch.rs#L329) follows the last app into silence. The adjacent cases cover muting and starting by hand.
