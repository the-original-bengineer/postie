# Test and maintain the fork

## Inputs

- Working inputs are `../Cargo.toml`, the requested diff and dependencies from `../docs/map/AGENTS.md`.
- References are `../NOTICE`, `../.gitattributes`, `../AGENT.md`, `../CONTRIBUTING.md` and `../docs/map/objects/fork.md`.

## Process

1. Choose [fixtures](../docs/map/objects/fixtures.md). Run the smallest relevant regression first. Use [sample](../sample/src/lib.rs) for mail, [trial](../trial/src/main.rs) for fault injection and [race](../race/README.md) for measured performance claims. Compare the same machine, inputs, build and run count. The independent search benchmark has its [own manifest](../race/search/Cargo.toml).
2. Keep [test scripts](test.sh) that depend on upstream's Linux kit separate from portable Cargo commands. For Postie's normal build see [local.sh](mac/local.sh) and [named.sh](mac/named.sh). The installer replaces the local app, and [renew.sh](mac/renew.sh) uses it to build the next version for the [updater](../mac/src/update.rs) of an installed one. [staff.sh](mac/staff.sh) makes the signed app and disk image for other people. Running it, publishing the [inherited site](../site/public/index.html) and issuing a release are separate tasks.
3. For a Git update follow the procedure below. Inspect changed code, hooks and build scripts before running them.

### Upstream updates

1. Start with a clean working tree. Confirm `origin` is your Postie fork and check `git remote -v`. Use the [upstream setup](../AGENT.md#newer-versions-of-the-original) for Mailwoot. Verify the URL before fetching. The README merge attribute depends on a local driver. Inspect `git config --get merge.ours.driver` and compare both README changes even when the driver is set.
2. After fetching, run `./postie fork:status`. Add `--paths` to see which files each side added, changed or deleted. The comparison reads local commits and defaults to `upstream/main`. Without that ref it uses the recorded import for orientation. Check `git log --oneline HEAD..upstream/main` and the reported overlaps. Renames, behaviour changes and new dependencies can still conflict across different files.
3. For an authorised integration, work on a clean topic branch. Inspect the proposed merge before committing. Preserve the fork guide, credits, bundle identity, assistant limits, calendar wiring, Cargo membership and the local map setup. Review changed card sources and generated files against the merged result. Keep a sync separate from new features.

### Pictures from a Mac

Run `tools/mac/look.sh <folder>` on your own Mac, with an M-series chip. [The script](mac/look.sh) builds the app and lets it go through [these steps](../mac/src/tour/postie.rs) with invented mail, calendar and company. It has an identity and a folder of its own, so an installed Postie and its mail are never touched. The folder then has the pictures, `tour.json` and the notes of the app. A new view gets a step there. The tests of the app itself run with `cargo test --release -p email-mac`. Nothing is built at GitHub, because Macs with an M-series chip are rarely free there.

## Outputs

A review identifies the common base, both sets of changes, conflicts and untested assumptions. For an update include the resolution and the evidence for both upstream and fork paths.

## Check

Run `cargo test --locked -p agent -p agenda`, `cargo test --locked --release -p engine -p sample -p trial`, `cargo check --locked -p email-mac` on Mac and `./postie check`. For a delivery change also run `cargo run --locked --release -p trial -- 100` and inspect its reported lost and duplicate deliveries. Use a scratch directory for a [manual Mac check](../mac/CONTEXT.md#check).
