---
type: lesson
universe: live
status: verified
verified: 2026-12-27
revision: 27d4f68
kinds: [rendering, sync, import]
applies: [engine/src/message.rs, engine/src/store.rs, mac/src/files.rs]
regression: trial/src/serve.rs
test: a_logo_in_a_quote_is_no_file
---

# Let the text decide what is an attachment

Reviewed: 9e9cc26aab8cf263
Sources: `engine/src/message.rs`, `engine/src/store.rs`, `trial/src/serve.rs`

## Mistake

A part marked `Content-Disposition: attachment` can still be a picture in the text. Services mark the logos of a quoted signature like that. Trusting the header puts a card for a logo over a reply that has no attachment.

## Correction

[Part::inside](../../../engine/src/message.rs#L131) treats a picture as part of the text when the HTML names its `Content-ID`. Documents that the HTML names stay files, and so does a picture that it does not name. [Store::mend](../../../engine/src/store.rs#L333) fetches earlier messages once more. It has no number in `user_version`, because the next one belongs to Mailwoot. Cards count files by position, so [files](../../../mac/src/files.rs) forgets what it knew when the names change.

## Verification

Run `cargo test --locked --release -p trial a_logo_in_a_quote_is_no_file`. The [regression](../../../trial/src/serve.rs#L935) covers new messages, messages from an earlier version and a real picture beside the logo. The [unit test](../../../engine/src/message.rs#L362) covers documents and similar names.
