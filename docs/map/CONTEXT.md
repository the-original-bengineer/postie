# Keep the map current

## Inputs

- Working inputs are the change and affected entries in `AGENTS.md` and `effects/CONTEXT.md`.
- Reference inputs are `../../AGENTS.md`, `../../_templates/area-CONTEXT.md`, `../../_templates/object.md`, `../../_templates/process.md` and `lessons/CONTEXT.md`.
- `../../postie` runs the checks in `../../_tools/system_map.py` and `../../_tools/links.py`.

## Process

1. Search by path, Rust name or phrase. Run `./postie map:impact agent/src/lib.rs` for an example. Inspect callers, other writers, tool names, selectors, tests and the nearest unaffected behaviour. Static matches can miss dynamic dispatch.
2. Keep one owner per decision. Add an [object](objects/CONTEXT.md) for a durable concept, a [process](processes/CONTEXT.md) for a real flow or a [lesson](lessons/CONTEXT.md) for a repeatable mistake. Link from the nearest route. The cards share one generated index because each shelf is small.
3. For a new working area, start from the area template. Check links, case collisions and outside consumers before a move. The surrounding workspace links to this checkout and its README. No other external jobs were reported at setup.
4. Use repository-relative paths in `Sources`. When a source changes, inspect the diff and rerun the cited check. Update affected claims and evidence. Only then copy the new `Reviewed` value reported by `./postie check`. A matching fingerprint records which bytes were reviewed. It cannot prove a claim.

## Outputs

Only [the inventory](generated/index.md) and [the documentation result](../../check.md) are automatically refreshed. Handwritten cards and lessons stay under review. The inventory skips known local data paths, build outputs and binary assets. Review [selection rules](../../_tools/repository.py) for a new file type. They cannot detect sensitive content inside a source file.

## Check

1. In a trusted checkout, run `./postie setup` once and `./postie hooks:status`. It leaves existing hooks alone. For manual operation run `./postie map:prepare` after staging. For inspection, `./postie map:generate` writes from the index without staging.
2. Stage only intended sources, tests and reviewed notes. Run `./postie learn --staged`, inspect `git diff --cached` and run the relevant tests. The pre-commit hook reads the Git index, including partial staging. It stops for stale notes, conflicting generated edits, mismatched tooling or a path-only commit requiring a refresh. Inspect the reported file and retry with a normal staged commit.
3. Run `./postie map:check --staged` for the prepared snapshot and `./postie check` for working files. Both are read-only. Inspect the final commit. For tooling changes run `./postie test`. Test one change across areas from the root guide and follow a link to its source.
