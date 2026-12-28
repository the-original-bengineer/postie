# Postie change map

Open the matching row, then follow a source link. [Impact by change](effects/CONTEXT.md) covers changes that cross areas. Search the [generated inventory](generated/index.md) by path or symbol. The [repository guide](../../AGENTS.md) owns coding instructions.

| Question | Key object | Path to follow |
| --- | --- | --- |
| Where do messages live and how do they reach a list? | [Mail and index](objects/mail.md) | [Sync to screen](processes/mail-sync.md) |
| What can Claude read or change? | [Assistant access](objects/assistant.md) | [MCP call](processes/assistant-call.md) |
| How do proposals become calendar events? | [Calendar](objects/calendar.md) | [Invitation](processes/invitation.md) |
| How does a call become a transcript and a summary? | [Recorded calls](objects/calls.md) | [Assistant access](objects/assistant.md) |
| Who updates the native window? | [Mac window](objects/window.md) | [AppKit checks](../../mac/CONTEXT.md) |
| Which test uses a real engine or a fake service? | [Fixtures](objects/fixtures.md) | [Test selection](../../tools/CONTEXT.md) |
| Which changes must survive an upstream merge? | [Fork identity](objects/fork.md) | [Upstream updates](../../tools/CONTEXT.md#upstream-updates) |
| What should the next editor remember? | [Reviewed lessons](lessons/CONTEXT.md) | [Commit refresh](CONTEXT.md#check) |

**Names.** `AGENT.md` is the product guide. `AGENTS.md` is this repository's coding entry. `agent` is the Rust crate that talks to the model. `agenda` owns Google Calendar. `email-mac` builds the `email` executable from `mac/`. Mailwoot in source often refers to the code packaged as Postie.

**Scope.** These cards describe live source paths. Inherited release scripts and the Mailwoot site remain separate from Postie's personal build. A proposed or unwired feature belongs outside the live map.
