---
type: lesson
universe: live
status: verified
verified: 2026-12-29
revision: main
kinds: [permission, integration, mutation]
applies: [engine/src/away.rs, engine/src/google.rs, mac/src/away.rs, mac/src/net.rs]
regression: engine/src/away.rs
test: takes_the_yes_only_from_this_account
---

# Ask for a new permission when it is first used

Reviewed: 56a70a348da321c0
Sources: `engine/src/away.rs`, `mac/src/away.rs`, `mac/src/net.rs`

## Mistake

Adding a scope to the sign-in for mail would sign everybody out of their mail for something that many never use. On Google's page a person can also choose another of their accounts, so the key that comes back is not always for the account that was meant.

## Correction

Keep one key for each purpose. The calendar and the settings of Gmail each have theirs, under [a prefix of its own](../../../mac/src/net.rs) in the Keychain entry, and the keys for mail are read without them. Reading what is set needs only the key for mail. Before a new key is kept, [Google says whose it is](../../../engine/src/away.rs). A change is sent only when Google still has what the person has seen, and a lost answer is looked up and not sent again.

## Verification

Run `cargo test --locked -p engine away`. The [regression](../../../engine/src/away.rs#L383) and its neighbours have an invented Google that gives a key of another account, a yes without the box, a setting that was changed elsewhere and a lost answer. The page in the browser and the Keychain need a Mac.
