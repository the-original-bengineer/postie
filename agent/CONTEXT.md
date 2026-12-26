# The in-app assistant

## Inputs

- Working inputs are `src/lib.rs` and `tests/whole.rs`.
- References are `../AGENT.md`, `../docs/map/objects/assistant.md` and `../docs/map/processes/assistant-call.md`.

## Process

1. Distinguish [tool registration](src/tools.rs), [protocol dispatch](src/talk.rs), [app operations](src/desk.rs) and [Mac callbacks](../mac/src/agents.rs). Check the effective permissions of each caller at use time.
2. For automatic runs inspect [morning timing](src/morning.rs) and [the Claude invocation](src/claude.rs). A change to [the Codex invocation](src/codex.rs) follows [its lesson](../docs/map/lessons/codex-tools.md). Check [Needs You and Follow Up](src/needs.rs) against a later reply, [style notes](src/style.rs) against a user's edits and [availability](src/free.rs) against unknown calendars.
3. Keep mail and invitations under the user's send control. Check refusal, undo and cancellation on the affected path. See [reviewed lessons](../docs/map/lessons/CONTEXT.md).

## Outputs

A scoped implementation and test. Update the [product guide](../AGENT.md) only for a change a user can observe.

## Check

Run `cargo test --locked -p agent` with the invented mailbox and stand-in model. Include a denied call and the corresponding permitted case. For window wiring follow [Mac checks](../mac/CONTEXT.md).
