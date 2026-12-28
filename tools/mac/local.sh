#!/bin/sh
# Builds this fork on the Mac that it is for and puts it into the Applications folder of the user, beside any other Mailwoot.
# usage: tools/mac/local.sh   With MAC_SIGNER set to the name of a certificate the Keychain asks less often after a new build.
# The app itself uses two more, by way of renew.sh: --into <app> builds to that place and installs nothing, and --version only says what it would be.
set -e
root=$(cd "$(dirname "$0")/../.." && pwd)
stop() { echo "$1" >&2; exit 1; }
# Every commit is a version of its own, or the app could not tell an update from what it is.
version=$(sed -n 's|.*<key>CFBundleShortVersionString</key><string>\([0-9.]*\)</string>.*|\1|p' "$root/mac/Info.plist").$(git -C "$root" rev-list --count HEAD)
into=
case ${1:-} in
  "") ;;
  --version) echo "$version"; exit 0 ;;
  --into) into=${2:?Where to?} ;;
  *) stop "usage: tools/mac/local.sh [--into <app> | --version]" ;;
esac
[ "$(uname -s) $(uname -m)" = "Darwin arm64" ] || stop "This needs a Mac with Apple silicon."
[ -x "$HOME/.cargo/bin/cargo" ] && PATH="$HOME/.cargo/bin:$PATH"
command -v cargo >/dev/null || stop "This needs Rust. Get it from https://rustup.rs and start again."
xcrun --find cc >/dev/null 2>&1 || stop "This needs Apple's command line tools. Run xcode-select --install and start again."
# Under this name an earlier version of this script installed it.
old="$HOME/Applications/Mailwoot Agent.app"
copy="$root/target/named"
name=$("$root/tools/mac/named.sh" "$copy")
app="$HOME/Applications/$name.app"
id=$(plutil -extract CFBundleIdentifier raw "$root/mac/Info.plist")
data="$HOME/Library/Application Support/$id"
# The end of the line that an agent holds is the same program with --agent behind it. That one may stay.
[ -n "$into" ] || for there in "$app" "$old"; do
  ! pgrep -f "$there/Contents/MacOS/email$" >/dev/null || stop "$(basename "$there" .app) is open. Quit it and start again."
done

# What the app has to know to renew itself. What was changed here and is in no commit must not be lost to an update, so the app says that it stays.
commit=$(git -C "$root" rev-parse HEAD)
source=$(git -C "$root" remote get-url origin 2>/dev/null | sed "s|^https://[^/@]*@|https://|")
changed=$(git -C "$root" status --porcelain -- agent agenda engine mac sample Cargo.toml Cargo.lock)

cd "$copy"
MACOSX_DEPLOYMENT_TARGET=14.0 cargo build --release -p email-mac --target-dir "$root/target"
built=$(mktemp -d)
trap 'rm -rf "$built"' EXIT
new="$built/$name.app"
mkdir -p "$new/Contents/MacOS" "$new/Contents/Resources"
cp "$root/target/release/email" "$new/Contents/MacOS/email"
cp mac/Info.plist "$new/Contents/Info.plist"
cp mac/IconLight.icns mac/IconDark.icns LICENSE NOTICE "$new/Contents/Resources/"
# While the app is closed macOS shows this one. The app itself changes it as long as it runs.
if [ "$(defaults read -g AppleInterfaceStyle 2>/dev/null)" = Dark ]; then look=Dark; else look=Light; fi
cp "mac/Icon$look.icns" "$new/Contents/Resources/Icon.icns"
plutil -insert PostieIcon -string "$look" "$new/Contents/Info.plist"
plutil -replace CFBundleShortVersionString -string "$version" "$new/Contents/Info.plist"
plutil -insert PostieCommit -string "$commit" "$new/Contents/Info.plist"
[ -z "$source" ] || plutil -insert PostieSource -string "$source" "$new/Contents/Info.plist"
[ -z "${MAC_SIGNER:-}" ] || plutil -insert PostieSigner -string "$MAC_SIGNER" "$new/Contents/Info.plist"
[ -z "$changed" ] || plutil -insert PostieChanged -bool true "$new/Contents/Info.plist"
# The program that asks the model of macOS for drafts. Without Xcode 26 the app has the other model for that.
mkdir "$new/Contents/Helpers"
helpers=$new/Contents/Helpers
if xcrun swiftc -O -target arm64-apple-macos26.0 mac/apple.swift -o "$helpers/apple" 2>/dev/null; then
  codesign --force --sign "${MAC_SIGNER:--}" "$helpers/apple"
else
  rm -f "$helpers/apple"
fi
# The program that turns the speech of a call into words. Without it a call is only sound. The first time Swift fetches the package for it.
if (cd "$root" && MACOSX_DEPLOYMENT_TARGET=14.0 xcrun swift build -c release --package-path "$copy/mac/listen" --scratch-path "$root/target/listen") > "$built/listen.log" 2>&1 \
  && listen=$(xcrun swift build -c release --package-path "$copy/mac/listen" --scratch-path "$root/target/listen" --show-bin-path 2>/dev/null) && [ -x "$listen/listen" ]; then
  cp "$listen/listen" "$helpers/listen"
  codesign --force --sign "${MAC_SIGNER:--}" "$helpers/listen"
else
  tail -n 15 "$built/listen.log" >&2
  echo "The part that turns calls into words could not be built, so calls are only recorded as sound. The lines above say why. Everything else works." >&2
fi
rmdir "$helpers" 2>/dev/null || true
codesign --force --sign "${MAC_SIGNER:--}" "$new"
codesign --verify --strict "$new"
# It has to start on this Mac before it takes the place of one that does.
[ "$("$new/Contents/MacOS/email" --about)" = "$version" ] || stop "The new build does not start, so nothing was installed."
if [ -n "$into" ]; then
  mkdir -p "$(dirname "$into")"
  rm -rf "$into"
  mv "$new" "$into"
  exit 0
fi
mkdir -p "$HOME/Applications" "$data"
chmod 700 "$data"
rm -rf "$app"
mv "$new" "$app"
echo "Installed: $app"
if [ -d "$old" ] && [ "$old" != "$app" ]; then
  rm -rf "$old"
  echo "It takes the place of Mailwoot Agent. Your mail and settings stay. If Claude knows the old one, press Copy Setup in the settings of $name again."
fi
[ -f "$data/google.json" ] || echo "For Gmail, put your own Google file at: $data/google.json   (AGENT.md says how to get it)"
