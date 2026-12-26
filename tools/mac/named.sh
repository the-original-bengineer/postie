#!/bin/sh
# Copies what the app is made of to another folder and gives it the name in mac/NAME there. The code itself keeps the name of the original, so that newer
# versions of that come in without a fight over every sentence that has it. usage: named.sh <folder>
set -e
root=$(cd "$(dirname "$0")/../.." && pwd)
out=$1
name=$(head -n 1 "$root/mac/NAME")
# It goes into code, into a path and into a menu.
case $name in "" | *[!A-Za-z0-9\ -]* | " "* | *" ") echo "The name in mac/NAME may have letters without accents, digits, spaces and hyphens." >&2; exit 1 ;; esac
[ "${#name}" -le 24 ] || { echo "The name in mac/NAME is too long. 24 letters are the most." >&2; exit 1; }
cd "$root"
mkdir -p "$out"
new=$(mktemp)
trap 'rm -f "$new"' EXIT
list=$out/.files
# What is new here and not yet in git belongs to it as well.
git ls-files -co --exclude-standard | sort -u | while IFS= read -r file; do [ -f "$file" ] && echo "$file"; done > "$list.new"
while IFS= read -r file; do
  case $file in
    mac/src/*.rs | agent/src/*.rs | engine/src/*.rs | mac/Info.plist)
      LC_ALL=C sed -e "s/Mailwoot Agent/$name/g" -e "s/Mailwoot/$name/g" "$file" > "$new"; from=$new ;;
    *) from=$file ;;
  esac
  # Only what is another one is written, so that the next build does not begin from nothing.
  if ! cmp -s "$from" "$out/$file"; then mkdir -p "$out/$(dirname "$file")"; cp "$from" "$out/$file"; fi
done < "$list.new"
if [ -f "$list" ]; then comm -23 "$list" "$list.new" | while IFS= read -r file; do rm -f "$out/$file"; done; fi
mv "$list.new" "$list"
echo "$name"
