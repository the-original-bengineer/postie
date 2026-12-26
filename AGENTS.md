# Working on Postie

Postie is a public fork of Mailwoot. This file routes coding work. [AGENT.md](AGENT.md) explains the product and the in-app assistant.

Start with the [working agreement](CONTEXT.md). Pick the matching [engineering standards](docs/architecture/engineering/_index.md) and [change map](docs/map/AGENTS.md). Run `./postie map:impact <path-or-term>` to see related code, known pitfalls and tests.

| Task | Open next |
| --- | --- |
| Change storage, search, sync, rendering or delivery | [Mail engine](engine/CONTEXT.md) |
| Change Ask Claude, MCP tools, morning sort, Needs You or Follow Up | [Assistant](agent/CONTEXT.md) |
| Change Google Calendar, availability, events or invitations | [Calendar](agenda/CONTEXT.md) |
| Change the window, settings, menus or Mac integration | [AppKit](mac/CONTEXT.md) |
| Choose test fixtures, run a benchmark or review a Mailwoot update | [Tests and fork maintenance](tools/CONTEXT.md) |
| Work out what else a change touches | [Impact table](docs/map/effects/CONTEXT.md) |
| Plan checks or review evidence | [Engineering review](docs/architecture/engineering/CONTEXT.md) |
| Record a reusable finding or refresh the inventory | [Learning](docs/map/lessons/CONTEXT.md) and [commit checks](docs/map/CONTEXT.md#check) |

Finish at the chosen guide's check. For a read-only review, report gaps without editing or staging files.
