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

Reviewed: fb0370850d44773a
Sources: `NOTICE`, `mac/NAME`, `mac/Info.plist`, `tools/mac/named.sh`, `tools/mac/local.sh`, `tools/mac/renew.sh`, `tools/mac/staff.sh`, `tools/mac/staff.plist`, `.gitattributes`

Postie is a personal fork of [Mailwoot](https://github.com/blackshrub/mailwoot). The [0.1.11 import](https://github.com/blackshrub/mailwoot/commit/8412c5b4ef21ad6c9365419828b75f170029c8b6) is a historical reference for local comparisons.

## Why this shape

Keeping Mailwoot names in shared source reduces merge conflicts. Replacing them across the checkout would mix packaging with unrelated upstream work.

## Shape

[The name](../../../mac/NAME#L1) is applied to selected paths in a [separate build tree](../../../tools/mac/named.sh#L14-L26). [Local installation](../../../tools/mac/local.sh#L23-L27) reads the bundle identifier from [Info.plist](../../../mac/Info.plist). The [README attribute](../../../.gitattributes#L2) relies on a locally configured merge driver.

The installer [stamps](../../../tools/mac/local.sh#L51-L55) the commit, its origin and a version per commit into the app. The [updater](../../../mac/src/update.rs) of an app with that stamp runs [renew.sh](../../../tools/mac/renew.sh), which builds `main` in a clone of its own under `~/Library/Caches` and calls the installer of the new code with `--into`. An app with uncommitted code, or with commits that are not on `main`, is never replaced. An app that is signed for the public takes the original path and downloads its next version, from the address that [staff.sh](../../../tools/mac/staff.sh) wrote into it as `PostieUpdates`, never from the website of the original.

[staff.sh](../../../tools/mac/staff.sh) makes that app. It builds the commit of the installed Postie with `local.sh --into`, gives it the bundle identifier in `POSTIE_ID` and the rights in [staff.plist](../../../tools/mac/staff.plist), signs it and has Apple check it. A new kind of access that macOS guards needs a line in `staff.plist`, or it works in a local build and fails in this one.

## Connected to

The [notice](../../../NOTICE#L3-L8) identifies the upstream version. The assistant and calendar are fork additions. Shared engine and Mac files also carry integration changes. The upstream website, download and release scripts do not define the personal app's installation process.

## If you change this

- **Hits** — bundle identity, local data location, signing, installer, the updater of installed copies, icon selection, help and merge review.
- **Does not hit** — authority to publish builds or migrate accounts.

## Surfaces

Contributors compare Git history. The local installer builds the named copy and [replaces an existing installation](../../../tools/mac/local.sh#L84-L93).

## See

[Packaging](../../../tools/mac/named.sh#L1-L4) and [upstream procedure](../../../tools/CONTEXT.md#upstream-updates).

## Verification

Run `./postie fork:status` and check the reported base against Git. For packaging changes compare a scratch named copy with the original checkout. Confirm only intended replacements, unchanged source and preserved notices without running the installer. `_tools/tests/test_renew.py` runs the updater script against invented repositories. `_tools/tests/test_staff.py` runs staff.sh with stand-ins for the tools of a Mac. Signing, Apple's check, the change of places and the restart need a Mac.
