#!/bin/sh
# Gets the next version of an app that was built from source. The app has this inside and runs it (mac/src/update.rs). It works in a copy of the code
# of its own, so the folder that the person works in is never read or changed.
# usage: renew.sh look <folder> <address> <commit> [again]   says the version and then what is new, line by line. With `again` also after a failed build.
#        renew.sh build <folder> <app>                       builds what `look` has found and puts it there. The log is in <folder>/log.
# It ends with 3 when there is nothing new, 4 when the app has commits that are not on main, 5 when the code cannot be fetched and 6 when the build failed.
set -u
what=$1 dir=$2
code="$dir/code"
# Nobody is there to answer a question, and hooks of the person are not for this copy.
export GIT_TERMINAL_PROMPT=0 GIT_ASKPASS=/usr/bin/true GIT_SSH_COMMAND="ssh -o BatchMode=yes"
g() { git -c core.hooksPath=/dev/null -C "$code" "$@"; }

look() {
  address=$1 commit=$2
  # What everybody may read needs no key.
  case $address in git@github.com:*) address="https://github.com/${address#git@github.com:}" ;; ssh://git@github.com/*) address="https://github.com/${address#ssh://git@github.com/}" ;; esac
  newest=$(git ls-remote "$address" refs/heads/main 2>/dev/null | cut -f1)
  [ -n "$newest" ] || exit 5
  [ "$newest" != "$commit" ] || exit 3
  mkdir -p "$dir" || exit 5
  if [ -z "${3:-}" ] && [ "$(cat "$dir/failed" 2>/dev/null)" = "$newest" ] && [ -n "$(find "$dir/failed" -mmin -360)" ]; then exit 6; fi
  # The app lets only one of these run at a time, so a lock is from one that was cut short.
  rm -f "$code/.git/index.lock" "$code/.git/shallow.lock"
  if ! { g remote set-url origin "$address" && g fetch --quiet --no-tags origin main; } 2>/dev/null; then
    # There is none yet, or it is damaged. What was built before is kept, and without a connection everything is.
    rm -rf "$code.new"
    git -c core.hooksPath=/dev/null clone --quiet --no-checkout --no-tags --single-branch --branch main "$address" "$code.new" 2>/dev/null || exit 5
    [ ! -d "$code/target" ] || mv "$code/target" "$code.new/target"
    rm -rf "$code" && mv "$code.new" "$code" || exit 5
  fi
  newest=$(g rev-parse refs/remotes/origin/main) || exit 5
  [ "$newest" != "$commit" ] || exit 3
  g merge-base --is-ancestor "$commit" "$newest" 2>/dev/null || exit 4
  g checkout --quiet --force --detach "$newest" 2>/dev/null && g clean -fdq -e /target || exit 5
  sh "$code/tools/mac/local.sh" --version || exit 6
  g log --no-merges --max-count=5 --format=%s "$commit..$newest"
}

build() {
  app=$1
  commit=$(g rev-parse HEAD) || exit 6
  # So that nobody feels it in what they are doing.
  slow=; ! command -v taskpolicy >/dev/null || slow="taskpolicy -c utility"
  # An app that the Finder started does not know where Homebrew is.
  if PATH="$PATH:/opt/homebrew/bin:/usr/local/bin" $slow sh "$code/tools/mac/local.sh" --into "$app" >"$dir/log" 2>&1; then rm -f "$dir/failed"; exit 0; fi
  echo "$commit" >"$dir/failed"
  exit 6
}

shift 2
"$what" "$@"
