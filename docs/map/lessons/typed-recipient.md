---
type: lesson
universe: live
status: verified
verified: 2026-12-29
revision: main
kinds: [draft, mutation]
applies: [engine/src/people.rs, engine/src/compose.rs, mac/src/recipients.rs, mac/src/composer.rs, mac/src/plan.rs]
regression: engine/src/people.rs
test: fills_in_only_what_goes_on
---

# Never let a suggestion write over typed letters

Reviewed: 8bb1257b676ed661
Sources: `engine/src/people.rs`, `engine/src/compose.rs`, `mac/src/recipients.rs`

## Mistake

A token field writes the chosen suggestion over what was typed, and the first one was always chosen. Whoever typed "as" could get "Kasturi Clinic", because the letters are in the middle of that name, and the mail would have gone to a stranger. In the same fields AppKit drags and copies the name that shows and not the address behind it.

## Correction

Choose a suggestion only when it [goes on](../../../engine/src/people.rs) where the letters stop, and give AppKit -1 otherwise, which shows the list and leaves the text alone. The order of the list is decided beside it. Write recipients to the pasteboard [with their addresses](../../../engine/src/compose.rs), and move a dragged person [between the fields](../../../mac/src/recipients.rs) only after the drag is over.

## Verification

Run `cargo test --locked -p engine people` and `cargo test --locked -p engine compose`. The [regression](../../../engine/src/people.rs#L268) has names that go on and names that only have the letters inside. How AppKit drags, drops and shows the list needs a Mac.
