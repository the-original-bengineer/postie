---
type: lesson
universe: live
status: verified
verified: 2026-12-29
revision: claude/project-thread-h7hus5
kinds: [draft]
applies: [engine/src/outbox.rs, mac/src/reader.rs, mac/src/paper.rs, mac/src/composer.rs, mac/src/main.rs]
regression: engine/src/outbox.rs
test: a_draft_is_found_again_after_every_new_text
---

# Follow a draft by its marker, never by its number

Reviewed: 74228e35df2de22f
Sources: `engine/src/outbox.rs`, `mac/src/reader.rs`

## Mistake

Every save of a draft deletes its mail and adds another one with a new number. A window that had the draft itself open kept the old number, from which nothing leads to the conversation any more. It got an empty answer, took that for no change and showed the old text until the person opened the mail again.

## Correction

`Store::heir` in [the outbox](../../../engine/src/outbox.rs) finds what stands in the place of a mail that is gone: the draft with its marker, or else the newest mail of its conversation. [The reader](../../../mac/src/reader.rs) asks for it before it looks at the conversation again. While somebody types, the reader draws the text of the writing window. That saves nothing, so a scheduled mail keeps what was last saved.

## Verification

Run `cargo test --locked --release -p engine a_draft_is_found_again_after_every_new_text`. The [regression](../../../engine/src/outbox.rs#L810) saves an invented draft twice, and checks that the first number leads nowhere and the marker and the conversation both lead to the new one. The window itself has to be tried on a Mac.
