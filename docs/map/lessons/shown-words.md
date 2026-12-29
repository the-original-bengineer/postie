---
type: lesson
universe: live
status: verified
verified: 2026-12-29
revision: main
kinds: [draft, assistant, mutation]
applies: [mac/src/composer.rs, mac/src/composer/reword.rs, mac/src/editor.rs, agent/src/reword.rs]
regression: agent/src/reword.rs
test: keeps_looks_and_pictures
---

# Keep shown words apart from written ones

Reviewed: 81df8bec755fcaa1
Sources: `agent/src/reword.rs`, `mac/src/composer/reword.rs`

## Mistake

A new wording is shown where the person's text stands. Whatever reads the text view then, such as the save after ten seconds, the draft behind the window or the end of the program, would take the proposal for the person's own mail.

## Correction

Keep the person's lines beside the view from the question until the choice, and read them through `Sheet::mine` in [composer](../../../mac/src/composer.rs). Put the exact old text back before the new words go in, so that they are one change with one Undo. The stack of Undo belongs to the old text, so it must not run while other words are shown. Sending waits for the choice. The answer of the helper is [read as plain text](../../../agent/src/reword.rs) with numbered marks for looks, links and pictures, and nothing else in it can become a link.

## Verification

Run `cargo test --locked -p agent keeps_looks_and_pictures`. The [regression](../../../agent/src/reword.rs#L349) keeps looks, links and pictures, and leaves marks that nobody gave as words. How the [panel](../../../mac/src/composer/reword.rs) opens, closes, saves and undoes needs a Mac.
