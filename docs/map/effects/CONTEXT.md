# Change impact

## Inputs

- Working input is the proposed change and the nearest matching owner in `../AGENTS.md`.
- Reference inputs are `../../architecture/engineering/_index.md` and `../lessons/CONTEXT.md`.

## Process

1. Choose one row. Inspect the links and the real call sites before extending the scope.
2. Run `./postie map:impact` with the relevant source path or name. Check external callers, permissions and tests separately.

| Change | Open first | Also check | Normally separate |
| --- | --- | --- | --- |
| Mail identity, counts, sync or search | [Store and index](../objects/mail.md) | [Sync to screen](../processes/mail-sync.md), [assistant lists](../../../agent/CONTEXT.md) | Calendar layout |
| Outgoing delivery, retry or draft ownership | [Mail](../objects/mail.md) | [Draft boundary](../lessons/draft-ownership.md), [trial](../objects/fixtures.md) | Search ranking |
| Mail rendering or a window action | [AppKit](../objects/window.md) | [Engine page rendering](../../../engine/CONTEXT.md) | Assistant permissions |
| New tool, access or automatic sorting | [Assistant access](../objects/assistant.md) | [MCP call](../processes/assistant-call.md), [restricted tools](../lessons/restricted-tools.md) | Outbox transport |
| Needs You, Follow Up or writing style | [Assistant](../../../agent/CONTEXT.md) | [Mac consumers](../../../mac/CONTEXT.md), [message identity](../objects/mail.md) | Event persistence |
| Recording, transcript or summary of a call | [Recorded calls](../objects/calls.md) | [Assistant access](../objects/assistant.md), [mail rows](../objects/window.md) | Mail sync and delivery |
| Free time, invitation or RSVP | [Event model](../objects/calendar.md) | [Proposal to send](../processes/invitation.md), [availability](../lessons/availability.md) | Mail delivery retries |
| Update Mailwoot or change packaging | [Fork](../objects/fork.md) | [Overlap review](../../../tools/CONTEXT.md#upstream-updates), [test doubles](../objects/fixtures.md) | Publication or installation |
| Change guidance, standards or hooks | [Map maintenance](../CONTEXT.md) | [Engineering checks](../../architecture/engineering/CONTEXT.md), [regressions](../../../_tools/tests/test_workflow.py) | App behaviour |

## Outputs

List the owner, affected readers and writers, any unresolved outside consumers and a nearby behaviour that must stay unchanged.

## Check

Walk from a proposed change to the owning code and an observable regression. A missing search result is a reason to inspect the boundary.
