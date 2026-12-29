# Google Calendar

## Inputs

- Working inputs are `src/lib.rs`, `src/work.rs` and `tests/whole.rs`.
- References are `../docs/map/objects/calendar.md` and `../docs/map/processes/invitation.md`.

## Process

1. Trace the [Google client](src/line.rs), [worker](src/work.rs) and [local book](src/book.rs). Distinguish a proposed edit, a confirmed event and a request with an unknown outcome.
2. For time changes check [clock](src/clock.rs) and [grid](src/grid.rs), including midnight, all-day events and local time transitions. A change of a whole series or of all later ones is worked out in [series](src/series.rs), which also words the question about it. For RSVP check [mail integration](../mac/src/planner.rs) and event identity.
3. The brief takes its [words](src/day.rs), its [colours](src/sky.rs) and its [forecast](src/weather.rs) from here. They are plain functions of a moment, so change them with a test and not by eye. What goes to the weather service is a city and a rounded place, and has to stay that.
4. Whom the person can pick is in [staff](src/staff.rs): colleagues from their mail and meetings, and the directory of their company only after they have allowed it. Everything else has to go on without that permission, and no assistant gets the list.
5. Inspect the [availability boundary](../docs/map/lessons/availability.md) and [Mac controls](../mac/CONTEXT.md). Keep missing data distinct from known free time.

## Outputs

A calendar change and synthetic provider or layout regression. Update affected guidance with the change.

## Check

Run `cargo test --locked -p agenda -p agent`. Exercise the fake service and verify both a normal and a missing or refused result. Inspect native controls separately for UI changes.
