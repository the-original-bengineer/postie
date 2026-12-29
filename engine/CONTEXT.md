# Mail engine

## Inputs

- Working inputs start at `src/lib.rs` and the affected module named by `../docs/map/objects/mail.md`.
- Reference inputs are `../CONTRIBUTING.md` and `../docs/architecture/engineering/standards.md`.

## Process

1. Trace [sync to screen](../docs/map/processes/mail-sync.md). For search follow [query parsing](src/query.rs), [word indexing](src/words.rs) and [list rows](src/index.rs). Rendering starts at [page](src/page/mod.rs) and can fall back via [beyond](src/page/beyond.rs).
2. Check paths into [the worker](src/worker.rs) and [store](src/store.rs). For mutations review [changes](src/changes.rs), [outbox](src/outbox.rs) and the applicable provider. Check account identity, interrupted writes and ambiguous delivery. Keep provider-specific guarantees scoped to that provider. The answers for somebody who is [away](src/away.rs) are a setting at Google with a key of its own, and nothing here sends them.
3. Follow affected rows into [AppKit](../mac/CONTEXT.md) and [the assistant](../agent/CONTEXT.md) before changing their shape.

## Outputs

A focused Rust change, synthetic regression and any affected map entries. Keep UI state out of storage.

## Check

Run `cargo test --locked --release -p engine -p sample -p trial`. Use [crash and provider fixtures](../tools/CONTEXT.md) for sync and delivery changes. For rendering, include a minimal sanitised HTML example and inspect both rendering paths.
