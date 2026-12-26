---
type: lesson
universe: live
status: verified
verified: 2026-12-27
revision: 8b991fc
kinds: [assistant, permission, job, api]
applies: [agent/src/lib.rs, agent/src/claude.rs, agent/src/tools.rs, agent/src/talk.rs, agent/src/morning.rs, mac/src/claude.rs]
regression: agent/tests/whole.rs
test: gets_less_when_nobody_watches
---

# Check unattended permissions on every call

Reviewed: e063e09fea9a8872
Sources: `agent/src/lib.rs`, `agent/src/talk.rs`, `agent/tests/whole.rs`

## Mistake

Filtering the advertised tools alone would leave direct calls unchecked. Even an allowed reply tool could add recipients if it accepted the full interactive payload.

## Correction

Keep [Reach::has](../../../agent/src/lib.rs#L55-L61) aligned with [Line::may](../../../agent/src/talk.rs#L83-L99). Sort can classify. Nudge can also write a bounded number of replies with only the original target and body.

## Verification

Run `cargo test --locked -p agent gets_less_when_nobody_watches`. The [regression](../../../agent/tests/whole.rs#L450-L476) compares listed tools with permitted and rejected calls, including extra recipients.
