---
type: object
cluster: {cluster}
universe: live
status: verified
verified: YYYY-MM-DD
revision: {branch or commit}
entity: {path to the owning file}
---

# {Name}

Reviewed: pending
Sources: `path/to/owner.rs`

{One sentence. If the product word and the file/type name differ, say both.}

## Why this shape

{The load-bearing why, not a field tour.}

## Shape

- {keys, constraints, or owning files}

[Definition](../../../path/to/owner.rs#L1)

## Connected to

- **owns:**
- **owned-by:**
- **joins:**
- **looks-like-but-is-not:**

## If you change this

- **Hits** — {affected readers and writers}
- **Does not hit** — {an unaffected neighbour}

## Surfaces

| Surface | Role |
|---|---|
| {who} | {reads / writes / none} |

## See

- [Source](../../../path/to/owner.rs#L1)

## Verification

{Link the regression or give the precise manual check and unchanged case.}
