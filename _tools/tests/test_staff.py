"""The installer for other people, with an invented repository and stand-ins for everything that only a Mac has."""
import hashlib
import json
import os
import plistlib
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

from test_workflow import ROOT, command, write

LOCAL = """#!/bin/sh
[ -z "$MAC_SIGNER" ] || exit 1
app=$2; mkdir -p "$app/Contents/MacOS" "$app/Contents/Helpers" "$app/Contents/Resources" target/named "$(dirname "$0")/../../target/named"
printf '#!/bin/sh\\nexec sleep 20\\n' >"$app/Contents/MacOS/email"; echo "$POSTIE_ID" >"$app/id"
echo listen >"$app/Contents/Helpers/listen"; chmod +x "$app/Contents/MacOS/email" "$app/Contents/Helpers/listen"
cp "$PLIST" "$app/Contents/Info.plist"
"""
PLUTIL = """#!/usr/bin/env python3
import plistlib, sys
what, key, *rest = sys.argv[1:]
path = rest[-1]
try: all = plistlib.load(open(path, "rb"))
except OSError: sys.exit(1)
if what == "-extract":
    if key not in all: sys.exit(1)
    print(all[key]); sys.exit()
if what == "-insert" and key in all or what in ("-remove", "-replace") and key not in all: sys.exit(1)
all.pop(key, None) if what == "-remove" else all.update({key: rest[1]})
plistlib.dump(all, open(path, "wb"))
"""
XCRUN = """#!/bin/sh
echo "xcrun $*" >>"$CALLS"
case "$1 $2" in "notarytool history") [ -n "$NOTARY" ] ;; "notarytool submit") echo "  id: 7"; echo "  status: $VERDICT" ;; esac
"""
NAMED = 'if [ "$1" = find-identity ]; then [ -z "$SIGNER" ] || printf \'  1) AB "%s"\\n\' "$SIGNER"; fi'
HDIUTIL = 'echo "hdiutil $*" >>"$CALLS"\nfor last; do :; done\ncase $1 in create | convert) echo disk >"$last" ;; esac'


class Staff(unittest.TestCase):
    def setUp(self):
        base = tempfile.TemporaryDirectory(prefix="postie-staff-")
        self.addCleanup(base.cleanup)
        self.base = Path(base.name)
        self.repo, self.home, self.bin = self.base / "repo", self.base / "home", self.base / "bin"
        self.staff, self.calls = self.home / "Postie for staff", self.base / "calls"
        self.calls.touch()
        (self.home / ".cargo/bin").mkdir(parents=True)
        self.repo.mkdir()
        command(self.repo, "git", "init", "--quiet", "-b", "main", "--template=")
        write(self.repo, "mac/NAME", "Postie\n")
        write(self.repo, "mac/src/main.rs", "POSTIE_ID")
        write(self.repo, "mac/IconLight.icns", "light")
        for name in ("staff.png", "staff@2x.png", "lay.py"):
            write(self.repo, f"tools/mac/disk/{name}", "")
        write(self.repo, "tools/mac/licences.py", "import sys; open(sys.argv[3], 'w').write('licences')")
        write(self.repo, "tools/mac/local.sh", LOCAL)
        for name in ("staff.sh", "staff.plist"):
            shutil.copy2(ROOT / "tools/mac" / name, self.repo / "tools/mac" / name)
        self.first = self.commit("The one in use")
        command(self.repo, "git", "remote", "add", "origin", str(self.repo))
        self.commit("Not tried yet")
        self.stand_in("plutil", PLUTIL)
        self.stand_in("xcrun", XCRUN)
        for name, body in {"uname": '[ "$1" = -s ] && echo Darwin || echo arm64', "security": NAMED, "hdiutil": HDIUTIL, "osascript": "echo Ym9vaw==",
                           "codesign": 'echo "codesign $*" >>"$CALLS"', "tiffutil": "", "xattr": "", "spctl": "", "cargo": "", "open": 'echo "open $*" >>"$CALLS"',
                           "ditto": 'for last; do :; done\necho zip >"$last"'}.items():
            self.stand_in(name, "#!/bin/sh\n" + body + "\n")
        about = {"CFBundleIdentifier": "own", "CFBundleShortVersionString": "0.1.11.1", "PostieSource": "here", "PostieIcon": "Dark",
                 "PostieCommit": self.first, "LSMinimumSystemVersion": "14.0"}
        write(self.home, "Applications/Postie.app/Contents/Info.plist", plistlib.dumps(about).decode())
        self.about = self.home / "Applications/Postie.app/Contents/Info.plist"
        secret = {"installed": {"client_id": "c", "client_secret": "s", "auth_uri": "a", "token_uri": "t", "project_id": "nobody's business"}}
        write(self.staff, "google.json", json.dumps(secret))
        write(self.staff, "updates.txt", "https://files.example/postie/\n")

    def stand_in(self, name, body):
        write(self.bin, name, body)
        (self.bin / name).chmod(0o755)

    def commit(self, subject):
        write(self.repo, "subject", subject)
        command(self.repo, "git", "add", "-A")
        command(self.repo, "git", "commit", "--quiet", "-m", subject)
        return command(self.repo, "git", "rev-parse", "HEAD").strip()

    def run_it(self, *args, **more):
        env = {k: v for k, v in os.environ.items() if not k.startswith(("GIT_", "CARGO"))}
        env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull, HOME=str(self.home), PATH=f"{self.bin}:{os.environ['PATH']}", CALLS=str(self.calls), TMPDIR=str(self.base),
                   PLIST=str(self.about), SIGNER="Developer ID Application: Somebody (T)", NOTARY="yes", VERDICT="Accepted", POSTIE_WAIT="0.2")
        env.update(more)
        done = subprocess.run(["sh", str(self.repo / "tools/mac/staff.sh"), *args], env=env, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        return done.returncode, done.stdout

    def test_makes_the_version_in_use_and_publishes_nothing(self):
        kept = self.base / "kept"
        self.stand_in("ditto", f'#!/bin/sh\ncp -R "$4" "{kept}"; echo zip >"$5"\n')
        code, said = self.run_it()
        self.assertEqual(code, 0, said)
        out = self.staff / "0.1.11.1"
        self.assertEqual(sorted(one.name for one in out.iterdir()), ["Postie-0.1.11.1.zip", "Postie.dmg", "update.json"])
        zipped = (out / "Postie-0.1.11.1.zip").read_bytes()
        self.assertEqual(json.loads((out / "update.json").read_text()), {
            "version": "0.1.11.1", "url": "https://files.example/postie/Postie-0.1.11.1.zip", "size": len(zipped), "sha256": hashlib.sha256(zipped).hexdigest(), "macos": "14.0"})
        code_there = self.home / "Library/Caches/local.postie.team/build/code"
        self.assertEqual(command(code_there, "git", "rev-parse", "HEAD").strip(), self.first)
        about = plistlib.loads((kept / "Contents/Info.plist").read_bytes())
        self.assertEqual((about["CFBundleIdentifier"], (kept / "id").read_text().strip()), ("local.postie.team",) * 2)
        self.assertEqual((about["PostieUpdates"], about["PostieIcon"]), ("https://files.example/postie/update.json", "Light"))
        self.assertNotIn("PostieSource", about)
        self.assertNotIn("project_id", (kept / "Contents/Resources/google.json").read_text())
        calls = self.calls.read_text()
        self.assertEqual(calls.count("--options runtime --timestamp --sign Developer ID Application: Somebody (T)"), 1, calls)
        self.assertIn("staff.plist --sign Developer ID Application", calls)
        self.assertIn("stapler staple", calls)

    def test_says_everything_that_is_missing_at_once(self):
        (self.staff / "google.json").unlink()
        code, said = self.run_it(SIGNER="", NOTARY="")
        self.assertEqual(code, 1)
        for one in ("Developer ID Application", "store-credentials", "google.json"):
            self.assertIn(one, said)
        self.assertEqual(said.count("\n- "), 3, said)

    def test_a_look_needs_no_account_and_is_not_for_others(self):
        (self.staff / "google.json").unlink()
        code, said = self.run_it("look", SIGNER="", NOTARY="")
        self.assertEqual(code, 0, said)
        self.assertTrue((self.staff / "look/Postie.dmg").exists())
        self.assertNotIn("notarytool", self.calls.read_text())
        self.assertFalse((self.staff / "0.1.11.1").exists())

    def test_what_apple_refuses_is_not_there_to_hand_out(self):
        code, said = self.run_it(VERDICT="Invalid")
        self.assertEqual(code, 1)
        self.assertIn("Apple did not accept it", said)
        self.assertFalse((self.staff / "0.1.11.1").exists())

    def test_a_version_that_is_not_on_main_stays_here(self):
        command(self.repo, "git", "checkout", "--quiet", "-b", "aside")
        about = plistlib.loads(self.about.read_bytes())
        self.about.write_bytes(plistlib.dumps({**about, "PostieCommit": self.commit("Aside")}))
        code, said = self.run_it()
        self.assertEqual(code, 1)
        self.assertIn("not on main", said)


if __name__ == "__main__":
    unittest.main()
