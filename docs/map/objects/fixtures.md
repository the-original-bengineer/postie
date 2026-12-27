---
type: object
universe: live
status: verified
verified: 2026-12-27
revision: 8b991fc
cluster: testing
entity: sample/src/lib.rs
---

# Invented mail and provider fixtures

Reviewed: ab63903e9cbdb253
Sources: `sample/src/lib.rs`, `trial/src/main.rs`, `agent/tests/whole.rs`, `agenda/tests/whole.rs`

Postie tests mail, calendar and assistant behaviour with different substitutes.

## Why this shape

The right fixture isolates the failure. A generated mailbox can exercise presentation while a scripted provider can exercise lost replies and access errors.

## Shape

[Sample](../../../sample/src/lib.rs#L104) fills a store. [Trial](../../../trial/src/main.rs#L249) drives repeated actions. The [assistant harness](../../../agent/tests/whole.rs#L1-L2) uses the protocol and engine. The [calendar harness](../../../agenda/tests/whole.rs#L1) provides invented Google responses.

## Connected to

[Mail](mail.md), [assistant](assistant.md) and [calendar](calendar.md) tests exercise different boundaries. The [Mac window](window.md) needs separate inspection.

## If you change this

- **Hits** — reproducibility, fixture identity, failure coverage and benchmark comparisons.
- **Does not hit** — real account permissions, live provider acceptance or proof of UI behaviour.

## Surfaces

Cargo tests and local development commands use these fixtures. [Race](../../../race/src/main.rs#L384) measures performance separately.

## See

[Trial entry point](../../../trial/src/main.rs#L656) and [test selection](../../../tools/CONTEXT.md).

## Verification

Run the [crate suites](../../../tools/CONTEXT.md#check). Confirm the [stand-in model](../../../agent/tests/whole.rs#L630) stays within the fixture and a [provider refusal](../../../agenda/tests/whole.rs#L373) remains observable.
