# Learn from a change

## Inputs

- Working inputs are the verified diff, its regression and the owner from `../AGENTS.md`.
- References are `../../../_templates/lesson.md`, `../../architecture/engineering/_index.md` and `../CONTEXT.md`.

## Process

1. Before editing, use `./postie learn` for local changes or `./postie map:impact agent/src/talk.rs` for a path. Planning a change with `./postie engineering:plan assistant` also surfaces lessons for that kind.
2. After a fix, record a lesson only if someone could repeat the mistake. Update an existing card first. Otherwise copy the [template](../../../_templates/lesson.md) here with a short descriptive name. Give the failed assumption, observable consequence, correction and a link to the regression. Use synthetic examples. Never save message text, personal history, access details or transcripts.
3. List evidence files in `Sources`. Set `regression` to a test file and `test` to the function it runs. Set `applies` to related files or directory prefixes ending in a slash. Pick `kinds` from the standards index. Recheck the test, record the date and revision and review the fingerprint as described in [maintenance](../CONTEXT.md#process).
4. Correct a superseded lesson in place. Move a general practice into [standards](../../architecture/engineering/standards.md) only after checking that it holds beyond this case.

## Outputs

One reviewed lesson and its linked test. The inventory, impact search, plan and staged reminders pick it up automatically. The repository retains evidence in Git. These commands do not train a model, access mail or contact a service.

## Check

Run `./postie learn --staged` after staging a matching change. Verify that the right lesson and regression appear and an unrelated change stays quiet. Changed evidence needs a new review. Never use a generated hash alone to approve a lesson.
