---
type: lesson
universe: live
status: verified
verified: 2026-12-29
revision: main
kinds: [assistant, permission]
applies: [agent/src/codex.rs, agent/src/claude.rs, mac/src/claude.rs]
regression: agent/tests/whole.rs
test: asks_chatgpt_and_holds_it
---

# Take a coding agent's powers away where they come from

Reviewed: f3da920bc873a661
Sources: `agent/src/codex.rs`, `agent/tests/whole.rs`

## Mistake

Codex has no option that says "no tools". Its sandbox still lets a command read files, and mail text could ask for that. Switching features off looked complete with an older model. The newest one kept patches and helper agents, because Codex takes those from its description of the model and not from the features.

## Correction

Hold it in four places that do not depend on each other. [switched_on](../../../agent/src/codex.rs#L57) switches off everything in Codex's own list and refuses a Codex without a known list. [bare](../../../agent/src/codex.rs#L80) describes the model as one without tools. [words](../../../agent/src/codex.rs#L139) leaves the user's configuration out and allows no writing. [Reads::line](../../../agent/src/codex.rs#L203) ends the answer at anything that is not a mail tool, also at a kind of event that it does not know.

The [wording of a mail](../../../agent/src/reword.rs) needs no mail tool, so its question names no server at all.

After a new Codex, look at the tools in the request that it sends and not only at its options. A stand-in for the service shows them without an account.

## Verification

Run `cargo test --locked -p agent asks_chatgpt_and_holds_it`. The [regression](../../../agent/tests/whole.rs#L1153) covers a permitted answer, a command that ends it, an unknown program and a missing sign-in. The [unit tests](../../../agent/src/codex.rs#L287) cover each kind of event.
