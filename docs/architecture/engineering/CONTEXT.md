# Engineering review

## Inputs

- Working inputs are the request, diff and source selected through `../../map/AGENTS.md`.
- Reference inputs are `_index.md`, `standards.md` and `../../map/lessons/CONTEXT.md`.

## Process

1. **Discover.** Run `./postie map:impact agent/src/talk.rs` with the relevant path. Check callers, other writers, user permissions, stored data and previous lessons. Pick all applicable [change kinds](_index.md).
2. **Design.** State a rule, an unaffected neighbour and one way the change could fail. Specify recovery. Keep unsettled product decisions visible.
3. **Implement.** For requested edits, change the owner and add a focused regression. Use synthetic examples. A planning request ends at design.
4. **Verify.** Record observable results under the selected standards. Mark missing fixtures, provider coverage or Mac access as blocked.
5. **Review.** Challenge the most consequential assumption. Name the actual reviewer and record the resolution. Never claim independent review for a self-check.
6. **Complete.** Update relevant [map entries](../../map/CONTEXT.md) and [lessons](../../map/lessons/CONTEXT.md), or explain which existing evidence remains valid. Inspect the staged change.

## Outputs

A handoff can be brief. For a larger change, generate an optional report outside the checkout.

```sh
review=$(mktemp -d)
./postie engineering:plan assistant calendar > "$review/plan.md"
```

Use one line per field. Cite repository paths for the owner and test or write `manual` followed by reproducible steps for the test. A passing observation takes the form `pass | test path or manual steps | observed result`. Use a reviewed card path for Map or `unchanged` followed by a reason.

## Check

```sh
./postie engineering:check "$review/plan.md" --through design --expect assistant calendar > "$review/check.md"
```

Use the last completed stage or omit `--through` for a full check. Stop on missing or blocked evidence. The checker validates the report structure and references. A reviewer must verify the results.

To change the [scenario catalogue](../../../_tools/engineering.py), generate `./postie engineering:catalog > docs/architecture/engineering/_index.md`, inspect the links and run `./postie test`.
