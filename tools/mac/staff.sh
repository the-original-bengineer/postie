#!/bin/sh
# Makes the Postie that is handed out to other people: Postie.dmg to install it from, and a zip and update.json, by which the installed ones renew
# themselves. It runs on a Mac with an M-series chip and publishes nothing.
# usage: tools/mac/staff.sh [look]
# It takes the very version of the Postie that is installed here, so nobody gets one that was not in use before. With `look` it needs no account at
# Apple or Google: the result shows the window and how the app starts, on this Mac only, and does not renew itself.
#
# What is not for the public lies in a folder of its own, "Postie for staff" in the home folder, or where POSTIE_STAFF says:
#   google.json     the Desktop app client from Google's console. It goes into the app, so that nobody needs a key of their own.
#   microsoft.json  the same for Microsoft, {"client_id":"..."}, if anybody needs that.
#   updates.txt     the address of the folder with the new versions. Without it that is the newest release of the place that the code is from.
# POSTIE_NOTARY is the name under which `xcrun notarytool store-credentials` has saved the sign-in at Apple, "postie" if nothing is said.
# MAC_SIGNER is a part of the name of the certificate, if there are several.
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
stop() { echo "$1" >&2; exit 1; }
# Tries it up to six times in about three minutes. What it said last is in the log.
again() { for wait in 0 5 15 30 60 60; do sleep "$wait"; "$@" >"$log" 2>&1 && return 0; done; return 1; }
quietly() { "$@" >"$log" 2>&1 || { cat "$log" >&2; stop "It did not work. The lines above say why. Nothing was published."; }; }
mode=${1:-}
case $mode in "" | look) ;; *) stop "usage: tools/mac/staff.sh [look]" ;; esac
[ "$(uname -s) $(uname -m)" = "Darwin arm64" ] || stop "This needs a Mac with Apple silicon."

# Who the app is for macOS. It never changes again: the mail, the settings and the sign-ins of everybody who has the app lie under this name.
id=local.postie.team
name=$(head -n 1 "$root/mac/NAME")
own="$HOME/Applications/$name.app"
staff=${POSTIE_STAFF:-"$HOME/$name for staff"}
profile=${POSTIE_NOTARY:-postie}
shop="$HOME/Library/Caches/$id/build"; code="$shop/code"
mkdir -p "$staff" "$shop"

# Everything that is missing is said at once.
missing=
lacks() { missing="$missing
- $1"; }
commit=$(plutil -extract PostieCommit raw "$own/Contents/Info.plist" 2>/dev/null) || lacks "$name itself, in the Applications folder of your home folder: tools/mac/local.sh installs it."
if plutil -extract PostieChanged raw "$own/Contents/Info.plist" >/dev/null 2>&1; then lacks "A $name without changes that are in no commit. Install it again with tools/mac/local.sh."; fi
signer=-
if [ -z "$mode" ]; then
  signer=$(security find-identity -v -p codesigning | sed -n 's/.*"\(Developer ID Application: .*\)".*/\1/p' | grep -F "${MAC_SIGNER:-}" | sort -u) || true
  [ "$(printf '%s\n' "$signer" | grep -c .)" = 1 ] || lacks "Exactly one certificate of the kind \"Developer ID Application\" in Keychain Access. With several, set MAC_SIGNER to a part of the name of the right one."
  xcrun --find notarytool >/dev/null 2>&1 && xcrun --find stapler >/dev/null 2>&1 || lacks "Apple's tools for notarizing. Install Xcode, or newer command line tools."
  xcrun notarytool history --keychain-profile "$profile" >/dev/null 2>&1 || lacks "The sign-in at Apple. Run: xcrun notarytool store-credentials $profile"
  grep -q '"installed"' "$staff/google.json" 2>/dev/null || lacks "The Google file of the kind \"Desktop app\", as $staff/google.json"
fi
[ -z "$missing" ] || stop "Before this can go on it needs:$missing"

source=$(git -C "$root" remote get-url origin | sed -e 's|^https://[^/@]*@|https://|' -e 's|^git@github.com:|https://github.com/|' -e 's|^ssh://git@github.com/|https://github.com/|' -e 's|\.git$||')
if [ -s "$staff/updates.txt" ]; then updates=$(head -n 1 "$staff/updates.txt" | tr -d '[:space:]'); else updates="$source/releases/latest/download"; fi
updates=${updates%/}
case $updates in https://?*) ;; *) stop "The address in $staff/updates.txt has to begin with https://" ;; esac

work=$(mktemp -d); log="$work/log"; disk="/Volumes/$name"; open=
clean() { [ -z "$open" ] || hdiutil detach -force "$disk" >/dev/null 2>&1 || true; hdiutil detach "$work/look" >/dev/null 2>&1 || true; rm -rf "$work"; }
trap clean EXIT
# Its window remembers the ground by this path.
[ ! -d "$disk/$name.app" ] || hdiutil detach "$disk" >/dev/null 2>&1 || true
[ ! -e "$disk" ] || stop "A disk called $name is open and in use. Eject it in Finder and start again."
app="$work/disk/$name.app"; about="$app/Contents/Info.plist"; inside="$app/Contents/Resources"
mkdir -p "$work/disk/.ground" "$work/look" "$work/data" "$work/tools"

echo "1/5 Building the version that is installed here. The first time takes some minutes."
# In a copy of the code of its own, so what is being worked on here never gets into it.
[ -d "$code/.git" ] || { rm -rf "$code"; quietly git clone --quiet --no-checkout --no-tags --single-branch --branch main "$source" "$code"; }
quietly git -C "$code" fetch --quiet --no-tags "$source" +refs/heads/main:refs/remotes/origin/main
git -C "$code" merge-base --is-ancestor "$commit" refs/remotes/origin/main 2>/dev/null || stop "The $name that is installed here has commits that are not on main. Push them and install it again."
quietly git -C "$code" checkout --quiet --force --detach "$commit"
grep -q POSTIE_ID "$code/mac/src/main.rs" && [ -f "$code/tools/mac/staff.plist" ] || stop "The $name that is installed here is from before this script. Update it first."
[ -x "$HOME/.cargo/bin/cargo" ] && PATH="$HOME/.cargo/bin:$PATH"
quietly env MAC_SIGNER= POSTIE_ID="$id" sh "$code/tools/mac/local.sh" --into "$app"
[ -x "$app/Contents/Helpers/listen" ] || { cat "$log" >&2; stop "The part that turns calls into words could not be built, and nobody should get $name without it."; }
[ -x "$app/Contents/Helpers/apple" ] || echo "    Without Xcode 26 the drafts of macOS's own model are not in it. Everything else is."

# What only a build of one's own has to know goes, and what only this one has to know comes.
version=$(plutil -extract CFBundleShortVersionString raw "$about")
plutil -replace CFBundleIdentifier -string "$id" "$about"
plutil -remove PostieSource "$about" 2>/dev/null || true
plutil -insert PostieUpdates -string "$updates/update.json" "$about"
plutil -replace PostieIcon -string Light "$about"
cp "$code/mac/IconLight.icns" "$inside/Icon.icns"
(cd "$code/target/named" && cargo tree --prefix none -e normal --target aarch64-apple-darwin -p email-mac) >"$work/crates.txt" 2>"$log" || { cat "$log" >&2; stop "The list of libraries could not be made."; }
quietly python3 "$code/tools/mac/licences.py" "$work/crates.txt" "${CARGO_HOME:-$HOME/.cargo}/registry/src" "$inside/Licences.txt"
# Only what signing in needs goes out to people.
if [ -f "$staff/google.json" ]; then
  python3 -c 'import json, sys
own = json.load(open(sys.argv[1]))["installed"]
json.dump({"installed": {name: own[name] for name in ("client_id", "client_secret", "auth_uri", "token_uri")}}, open(sys.argv[2], "w"))' "$staff/google.json" "$inside/google.json" || stop "$staff/google.json is not the file of a Desktop app client."
  chmod 644 "$inside/google.json"
fi
if [ -f "$staff/microsoft.json" ]; then
  python3 -c 'import json, sys
json.dump({"client_id": json.load(open(sys.argv[1]))["client_id"]}, open(sys.argv[2], "w"))' "$staff/microsoft.json" "$inside/microsoft.json" || stop "$staff/microsoft.json has no client_id."
  chmod 644 "$inside/microsoft.json"
fi
xattr -cr "$app"

echo "2/5 Signing"
if [ -n "$mode" ]; then stamp=--timestamp=none; else stamp=--timestamp; fi
for part in "$app/Contents/Helpers/"*; do quietly codesign --force --options runtime "$stamp" --sign "$signer" "$part"; done
# Under the rules for a download macOS gives the microphone, the calendars and the contacts only to an app that names them in its signature.
quietly codesign --force --options runtime "$stamp" --entitlements "$code/tools/mac/staff.plist" --sign "$signer" "$app"
quietly codesign --verify --strict --deep "$app"
# It has to start under these rules. It gets an empty folder and its own file for keys, so it touches no mail and no Keychain.
echo '{}' >"$work/keys"
"$app/Contents/MacOS/email" --data "$work/data" --keys "$work/keys" >"$log" 2>&1 & run=$!
sleep "${POSTIE_WAIT:-4}"
kill "$run" 2>/dev/null || { cat "$log" >&2; stop "The signed app does not stay open."; }
wait "$run" 2>/dev/null || true

echo "3/5 Making the disk image"
ln -s /Applications "$work/disk/Applications"
cp "$inside/Icon.icns" "$work/disk/.VolumeIcon.icns"
# Both sizes of the ground go into one file, so that it is sharp on every screen.
quietly tiffutil -cathidpicheck "$code/tools/mac/disk/staff.png" "$code/tools/mac/disk/staff@2x.png" -out "$work/disk/.ground/ground.tiff"
sed "s/Mailwoot/$name/g" "$code/tools/mac/disk/lay.py" >"$work/tools/lay.py"
size=$(($(du -sk "$work/disk" | cut -f1) / 1024 + 40))
quietly hdiutil create -volname "$name" -srcfolder "$work/disk" -fs APFS -format UDRW -size "${size}m" "$work/open.dmg"
quietly hdiutil attach -nobrowse -noautoopen "$work/open.dmg"; open=1
bookmark=$(osascript -l JavaScript -e "ObjC.import('Foundation'); \$.NSURL.fileURLWithPath('$disk/.ground/ground.tiff').bookmarkDataWithOptionsIncludingResourceValuesForKeysRelativeToURLError(0, \$(), \$(), null).base64EncodedStringWithOptions(0).js" 2>"$log") || true
[ -n "$bookmark" ] || { cat "$log" >&2; stop "macOS gave no bookmark for the ground of the window."; }
quietly python3 "$work/tools/lay.py" "$disk" "$bookmark"
# 04 in the ninth place says that the disk has an icon of its own.
quietly xattr -wx com.apple.FinderInfo 0000000000000000040000000000000000000000000000000000000000000000 "$disk"
hdiutil detach "$disk" >"$log" 2>&1 || { sleep 3; quietly hdiutil detach -force "$disk"; }
open=
dmg="$work/$name.dmg"
quietly hdiutil convert "$work/open.dmg" -format ULMO -o "$dmg"

if [ -n "$mode" ]; then
  mkdir -p "$staff/look"
  cp "$dmg" "$staff/look/$name.dmg"
  echo "Done: $staff/look/$name.dmg is version $version, to look at on this Mac. It is not signed by Apple's rules, so do not hand it out."
  exit 0
fi
quietly codesign --timestamp --sign "$signer" "$dmg"

echo "4/5 Apple checks it, which takes a few minutes"
xcrun notarytool submit "$dmg" --keychain-profile "$profile" --wait >"$log" 2>&1 || true
grep -q 'status: Accepted' "$log" || {
  cat "$log" >&2; number=$(sed -n 's/^ *id: //p' "$log" | head -1)
  [ -z "$number" ] || xcrun notarytool log "$number" --keychain-profile "$profile" >&2 || true
  stop "Apple did not accept it. Nothing was published."
}
# Apple has accepted it by now. What follows only fetches its answer, so a server that does not reply for a moment is asked again. The answer covers
# the app inside too, and with it in the app an update starts without asking Apple again.
{ again xcrun stapler staple "$dmg" && again xcrun stapler staple "$app"; } || { cat "$log" >&2; stop "Apple's answer could not be put into it. Try again later."; }

echo "5/5 Opening it the way a download is opened"
quietly spctl --assess --type open --context context:primary-signature -v "$dmg"
quietly hdiutil attach -nobrowse -readonly -mountpoint "$work/look" "$dmg"
quietly spctl --assess --type execute -v "$work/look/$name.app"
hdiutil detach "$work/look" >/dev/null 2>&1 || true

# The zip has its version in its name, so that no copy on the way gives an old one for a new one.
zip="$name-$version.zip"
quietly ditto -c -k --keepParent "$app" "$work/$zip"
bytes=$(wc -c <"$work/$zip" | tr -d ' ')
# engine/src/update.rs takes no more.
[ "$bytes" -le 104857600 ] || stop "The app is too large to renew itself: $bytes bytes."
out="$staff/$version"
rm -rf "$out.new"; mkdir -p "$out.new"
cp "$dmg" "$work/$zip" "$out.new/"
printf '{"version":"%s","url":"%s/%s","size":%s,"sha256":"%s","macos":"%s"}\n' "$version" "$updates" "$zip" "$bytes" "$(shasum -a 256 "$work/$zip" | cut -c1-64)" \
  "$(plutil -extract LSMinimumSystemVersion raw "$about")" >"$out.new/update.json"
rm -rf "$out"; mv "$out.new" "$out"
echo "Done: $out has $name $version, signed and accepted by Apple. Nobody has it yet."
open "$out"
case $updates in
  https://github.com/*/releases/latest/download)
    page="${updates%/latest/download}/new?tag=v$version&target=$commit&title=$name%20$version"
    echo "To give it to everybody, drag the three files onto the page that opens now, wait until all three are there, and press Publish release: $page"
    open "$page" ;;
  *) echo "To give it to everybody, put the three files at $updates, update.json last." ;;
esac
echo "New people install it from $updates/$name.dmg"
