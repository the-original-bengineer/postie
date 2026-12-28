#!/bin/sh
# Draws the grounds of the windows of Mailwoot.dmg and Postie.dmg with Chrome, once for each kind of screen. usage: tools/mac/disk/draw.sh
set -e
cd "$(dirname "$0")"
for of in 1: 2:@2x; do for one in ground:window staff:staff; do
  "${CHROME:-google-chrome}" --headless=new --no-sandbox --disable-gpu --hide-scrollbars --window-size=660,460 --force-device-scale-factor="${of%%:*}" \
    --allow-file-access-from-files --virtual-time-budget=2000 --screenshot="$PWD/${one%%:*}${of#*:}.png" "file://$PWD/${one#*:}.html" >/dev/null 2>&1
done; done
