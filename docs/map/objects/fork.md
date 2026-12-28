---
type: object
universe: live
status: verified
verified: 2026-12-27
revision: 8b991fc
cluster: fork
entity: NOTICE
---

# Postie and the Mailwoot base

Reviewed: ab0e523fa3ff24b4
Sources: `NOTICE`, `mac/NAME`, `mac/Info.plist`, `tools/mac/named.sh`, `tools/mac/local.sh`, `.gitattributes`

Postie is a personal fork of [Mailwoot](https://github.com/blackshrub/mailwoot). The [0.1.11 import](https://github.com/blackshrub/mailwoot/commit/8412c5b4ef21ad6c9365419828b75f170029c8b6) is a historical reference for local comparisons.

## Why this shape

Keeping Mailwoot names in shared source reduces merge conflicts. Replacing them across the checkout would mix packaging with unrelated upstream work.

## Shape

[The name](../../../mac/NAME#L1) is applied to selected paths in a [separate build tree](../../../tools/mac/named.sh#L14-L26). [Local installation](../../../tools/mac/local.sh#L13-L18) reads the bundle identifier from [Info.plist](../../../mac/Info.plist). The [README attribute](../../../.gitattributes#L2) relies on a locally configured merge driver.

## Connected to

The [notice](../../../NOTICE#L3-L8) identifies the upstream version. The assistant and calendar are fork additions. Shared engine and Mac files also carry integration changes. The upstream website, download and release scripts do not define the personal app's installation process.

## If you change this

- **Hits** — bundle identity, local data location, signing, installer, icon selection, help and merge review.
- **Does not hit** — authority to publish builds or migrate accounts.

## Surfaces

Contributors compare Git history. The local installer builds the named copy and [replaces an existing installation](../../../tools/mac/local.sh#L54-L64).

## See

[Packaging](../../../tools/mac/named.sh#L1-L4) and [upstream procedure](../../../tools/CONTEXT.md#upstream-updates).

## Verification

Run `./postie fork:status` and check the reported base against Git. For packaging changes compare a scratch named copy with the original checkout. Confirm only intended replacements, unchanged source and preserved notices without running the installer.
