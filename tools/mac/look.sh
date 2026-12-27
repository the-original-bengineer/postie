#!/bin/sh
# Builds the app on this Mac, lets it press its own controls with invented mail, an invented calendar and an invented company, and keeps pictures of its own
# windows. GitHub runs it after a change (.github/workflows/mac.yml). It has an identity and a folder of its own, so an installed Postie, its mail and its
# keys are never touched. usage: tools/mac/look.sh [folder for the pictures]
set -e
root=$(cd "$(dirname "$0")/../.." && pwd)
stop() { echo "$1" >&2; exit 1; }
[ "$(uname -s) $(uname -m)" = "Darwin arm64" ] || stop "This needs a Mac with Apple silicon."
[ -x "$HOME/.cargo/bin/cargo" ] && PATH="$HOME/.cargo/bin:$PATH"
out=${1:-$root/target/look}
mkdir -p "$out"; out=$(cd "$out" && pwd)
copy="$root/target/named"
name=$("$root/tools/mac/named.sh" "$copy")
(cd "$copy" && MACOSX_DEPLOYMENT_TARGET=14.0 cargo build --release -p email-mac -p trial --target-dir "$root/target")

dir=$(mktemp -d); port=48123; gmail=
end() { [ -z "$gmail" ] || kill "$gmail" 2>/dev/null || true; rm -rf "$dir"; }
trap end EXIT
app="$dir/$name.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$dir/data"
cp "$root/target/release/email" "$app/Contents/MacOS/email"
cp "$copy/mac/Info.plist" "$app/Contents/Info.plist"
cp "$copy/mac/IconLight.icns" "$copy/mac/IconDark.icns" "$app/Contents/Resources/"
cp "$copy/mac/IconLight.icns" "$app/Contents/Resources/Icon.icns"
plutil -replace CFBundleIdentifier -string com.mailwoot.trial "$app/Contents/Info.plist"
# The invented Gmail has no certificate.
plutil -insert NSAppTransportSecurity -json '{"NSAllowsLocalNetworking":true}' "$app/Contents/Info.plist"
codesign --force --sign - "$app"
at=http://127.0.0.1:$port
echo "{\"installed\":{\"client_id\":\"trial\",\"client_secret\":\"trial\",\"auth_uri\":\"$at/auth\",\"token_uri\":\"$at/token\",\"api_uri\":\"$at\"}}" >"$dir/data/google.json"
echo '{"ana@studionorte.example":"key-0","ana.reyes@mail.example":"key-1","orders@studionorte.example":"key-2"}' >"$dir/keys.json"
"$root/target/release/trial" serve $port 3 0 album >"$out/gmail.txt" 2>&1 &
gmail=$!; n=0
while ! grep -q ready "$out/gmail.txt" && [ $n -lt 40 ]; do sleep 0.25; n=$((n + 1)); done
grep -q ready "$out/gmail.txt" || stop "The invented Gmail did not start: $(tail -1 "$out/gmail.txt")"
defaults delete com.mailwoot.trial 2>/dev/null || true
open -n --stdout "$out/notes.txt" --stderr "$out/notes.txt" "$app" --args --data "$dir/data" --keys "$dir/keys.json" --tour "$out" --album postie
sleep 5; n=0
while pgrep -f "$app/Contents/MacOS/email" >/dev/null && [ $n -lt 420 ]; do sleep 1; n=$((n + 1)); done
pkill -f "$app/Contents/MacOS/email" && echo "It did not end by itself." >>"$out/notes.txt" || true
find "$HOME/Library/Logs/DiagnosticReports" -name 'email-*.ips' -mmin -10 -exec cp {} "$out/" \; 2>/dev/null || true
sw_vers >"$out/mac.txt"
[ -f "$out/tour.json" ] || stop "The app did not begin its tour. notes.txt says more."
echo "Pictures and notes: $out"
# A step that did not do what it should is a failure, after everything has been kept.
python3 - "$out/tour.json" <<'PY'
import json, sys
steps = [step for step in json.load(open(sys.argv[1])) if "step" in step]
bad = [step["step"] for step in steps if step["good"] is not True]
print(f"{len(steps) - len(bad)} of {len(steps)} steps are good")
for step in bad: print("BAD", step)
sys.exit(bool(bad))
PY
