---
type: process
universe: live
status: verified
verified: YYYY-MM-DD
revision: {branch or commit}
consumes: [../objects/{input}.md]
produces: [../objects/{output}.md]
---

# {process-name}

Reviewed: pending
Sources: `path/to/owner.rs`

{One sentence: the movement, not the nouns.}

## Input → Movement → Output

{Three sentences.}

## Why this shape

{What would break if the obvious shortcut existed.}

## Steps

1. [Action](../../../path/to/owner.rs#L1)

## If you change this

- **Hits** — {affected readers and writers}
- **Does not hit** — {an unaffected neighbour}

## Surfaces

| Surface | Role |
|---|---|
| {who} | {role} |

## See

- Objects: {links}
- [Source](../../../path/to/owner.rs#L1)

## Verification

{Link the regression or give the precise manual check and unchanged case.}
