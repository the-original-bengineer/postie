# Postie engineering standards

Select checks by [change kind](_index.md). The [source map](../../map/AGENTS.md) links to the code and tests that own specific behaviour.

## Architecture

Trace a user action and any automatic entry point to one decision owner. Keep storage and protocol logic independent of AppKit. Verify dependency direction in [Cargo](../../../Cargo.toml) and the affected crate manifests. A second decision in a view can leave another caller with different results.

## Business invariants

Name the actor, account, identity and outcome that must remain true. Test both a changed example and an unchanged neighbour. For a new filter compare row membership and count before and after a new reply. Record exceptions in the owning card.

## Data integrity

Keep related writes atomic. Inspect an older store, interrupted migration, repeat opening and failure recovery. Check identifiers, account isolation, indexes and local edits after restart. Never experiment on the user's mail store.

## Concurrency

Identify which thread owns each mutation. Recheck identity after waits. Exercise out-of-order fetch results, cancelled work and a change of selected account or composer. Confirm an old response cannot replace newer work.

## Idempotency

Separate a logical operation from its delivery attempts. Check duplicate requests, a lost response and changed input under an existing identifier. Verify the persisted result and externally visible effect.

## State transitions

Write down the actor, allowed state, operation and new state. Try dismissal, an invalid transition, a repeated action and undo. An agent's undo must leave intervening user actions intact.

## API contracts

Validate inputs at the receiving boundary. Exercise malformed values, omitted optional fields, previously supported payloads and provider errors. Check that read operations leave mail and invitations unchanged. Account for protocol differences between Gmail, IMAP and other services.

## Security

Minimise provider payloads. Recheck permission at use time. Inspect denied and revoked access, secrets in arguments or diagnostics, and untrusted HTML or message content. Use invented accounts. Follow [security reporting](../../../SECURITY.md) for sensitive findings.

## Assistant access

Compare discovery with dispatch for interactive and unattended callers. Test an allowed request, a direct forbidden call and cancellation. Check the [app boundary](../../map/objects/assistant.md) and actual subprocess permissions. Preserve the user's control over sending, deletion, blocking and unsubscribing.

## Delivery

Trace draft ownership, scheduling, handoff and reconciliation for the affected provider. Simulate a missing acknowledgement after acceptance. Confirm no blind duplicate delivery and a visible recovery path when the outcome is unknown. Use [trial](../../../trial/src/main.rs) for the supported failure modes.

## Calendar

Separate free/busy data from event details and a proposal from a confirmed send. Verify unknown calendars, local time, daylight-saving transitions, recurring events, the selected account and notifications. Test a mailed RSVP separately from a calendar reply.

## Message rendering

Use a minimal anonymised message. Check layout, links, remote resource policy and fallback selection. Compare [native rendering](../../../engine/src/page/mod.rs) with [the fallback decision](../../../engine/src/page/beyond.rs) and actual Mac rendering.

## Reliability

Distinguish rejected, pending and uncertain operations. Bound retries and backoff, explain actionable failure and check recovery after interruption. Do not discard queued edits when an account is temporarily unavailable.

## Performance

Use the same release build, machine and representative synthetic volume for before and after. Capture the metric and tail cases. Check correctness beyond the first page and keep expensive work off the main thread. Follow [benchmark instructions](../../../race/README.md).

## Native UI

Preserve editing, selection, keyboard navigation and focus across refresh. Inspect VoiceOver labels, narrow windows, light and dark mode. Report the tested macOS version. Keep compile checks distinct from observed UI behaviour.

## Fork maintenance

Compare both histories against their common base. Keep unrelated formatting out of shared files. Preserve attribution, upstream names used in the build, local identity and Postie's integration points. Follow [upstream checks](../../../tools/CONTEXT.md#upstream-updates).

## Testing

Reproduce the failure with an invented fixture. Pin time and timezone for time-sensitive cases. Observe the expected change and an unaffected case, including failure and recovery where applicable. Record command, environment, result and gaps. A [map check](../../map/CONTEXT.md#check) cannot establish runtime behaviour.
