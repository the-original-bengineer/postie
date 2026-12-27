---
type: lesson
universe: live
status: verified
verified: 2026-12-27
revision: 7e64c1a
kinds: [api, read]
applies: [agenda/src/weather.rs, mac/src/weather.rs]
regression: agenda/src/weather.rs
test: reads_a_day_and_says_what_changes
---

# Rain in a forecast belongs to the hour before

Reviewed: d119f291503ab7fb
Sources: `agenda/src/weather.rs`

## Mistake

Open-Meteo gives rain, gusts and the code of a storm for the hour that ends at the time beside them, and temperature and clouds for that moment. Reading a row as one hour shows every storm an hour late.

## Correction

[Reading the forecast](../../../agenda/src/weather.rs#L163) takes what falls and blows from the row after, and clouds, fog and degrees from the row itself. [The air at a moment](../../../agenda/src/weather.rs#L210) is that of the hour in its middle.

## Verification

Run `cargo test --locked -p agenda reads_a_day_and_says_what_changes`. The [regression](../../../agenda/src/weather.rs#L371) has a storm between two and four, which the service tells at three and four.
