---
type: lesson
universe: live
status: verified
verified: YYYY-MM-DD
revision: {reviewed commit or branch}
kinds: [assistant]
applies: [path/to/owner.rs, path/to/consumer.rs]
regression: path/to/test.rs
test: name_of_test_function
---

# {Actionable reminder}

Reviewed: pending
Sources: `path/to/owner.rs`, `path/to/test.rs`

## Mistake

{The tempting assumption and observable harm, using invented data.}

## Correction

{What the [owner](../../../path/to/owner.rs#L1) enforces and which neighbouring behaviour stays unchanged.}

## Verification

{Run the [regression](../../../path/to/test.rs#L1) and compare the failure and control cases.}
