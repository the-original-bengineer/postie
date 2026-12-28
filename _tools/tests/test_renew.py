"""The updater of a build from source, against invented repositories and a stand-in for the build."""
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

from test_workflow import ROOT, command, write

RENEW = ROOT / "tools/mac/renew.sh"
BUILD = """#!/bin/sh
[ "$1" != --version ] || { echo "0.1.11.$(git -C "$(dirname "$0")" rev-list --count HEAD)"; exit 0; }
echo "builds with ${MAC_SIGNER:-nobody}"
%s
mkdir -p "$2" && git -C "$(dirname "$0")" rev-parse HEAD >"$2/commit"
"""


class Renew(unittest.TestCase):
    def setUp(self):
        base = tempfile.TemporaryDirectory(prefix="postie-renew-")
        self.addCleanup(base.cleanup)
        self.base = Path(base.name)
        self.repo, self.shop = self.base / "repo", self.base / "a shop"
        self.app = self.base / "new" / "Postie.app"
        self.repo.mkdir()
        command(self.repo, "git", "init", "--quiet", "-b", "main", "--template=")
        write(self.repo, "tools/mac/local.sh", BUILD % "")
        self.first = self.commit("The first")

    def commit(self, subject, name="code.rs"):
        write(self.repo, name, subject)
        command(self.repo, "git", "add", "-A")
        command(self.repo, "git", "commit", "--quiet", "-m", subject)
        return command(self.repo, "git", "rev-parse", "HEAD").strip()

    def run_it(self, *args, **more):
        env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
        env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull, **more)
        done = subprocess.run(["sh", "-c", RENEW.read_text(), "renew", *map(str, args)], env=env, text=True, capture_output=True)
        return done.returncode, done.stdout

    def look(self, commit, *more):
        return self.run_it("look", self.shop, self.repo, commit, *more)

    def test_builds_what_is_new_and_says_what_that_is(self):
        self.assertEqual(self.look(self.first), (3, ""))
        self.commit("A blue button")
        last = self.commit("Fewer clicks")
        self.assertEqual(self.look(self.first), (0, "0.1.11.3\nFewer clicks\nA blue button\n"))
        self.assertEqual(self.run_it("build", self.shop, self.app, MAC_SIGNER="Somebody"), (0, ""))
        self.assertEqual((self.app / "commit").read_text().strip(), last)
        self.assertIn("builds with Somebody", (self.shop / "log").read_text())
        self.assertEqual(self.look(last), (3, ""))

    def test_a_failed_build_is_not_tried_again_by_itself_until_there_is_something_newer(self):
        write(self.repo, "tools/mac/local.sh", BUILD % "echo broken; exit 1")
        self.commit("A mistake")
        self.assertEqual(self.look(self.first)[0], 0)
        self.assertEqual(self.run_it("build", self.shop, self.app)[0], 6)
        self.assertFalse(self.app.exists())
        self.assertIn("broken", (self.shop / "log").read_text())
        self.assertEqual(self.look(self.first), (6, ""))
        self.assertEqual(self.look(self.first, "again")[0], 0)
        write(self.repo, "tools/mac/local.sh", BUILD % "")
        self.commit("The mistake is gone")
        self.assertEqual(self.look(self.first)[0], 0)
        self.assertEqual(self.run_it("build", self.shop, self.app)[0], 0)

    def test_commits_that_are_not_on_main_are_not_replaced(self):
        command(self.repo, "git", "checkout", "--quiet", "-b", "own")
        own = self.commit("Only here", "own.rs")
        command(self.repo, "git", "checkout", "--quiet", "main")
        self.assertEqual(self.look(own), (4, ""))
        self.commit("On main")
        self.assertEqual(self.look(own), (4, ""))

    def test_no_connection_keeps_what_is_there_and_a_damaged_copy_is_made_again(self):
        self.commit("A blue button")
        self.assertEqual(self.look(self.first)[0], 0)
        built = self.shop / "code/target/built"
        write(self.shop, "code/target/built", "before")
        self.assertEqual(self.run_it("look", self.shop, self.base / "nowhere", self.first), (5, ""))
        self.assertTrue(built.exists() and (self.shop / "code/.git").exists())
        (self.shop / "code/.git/HEAD").write_text("nonsense")
        write(self.shop, "code/.git/index.lock", "")
        self.assertEqual(self.look(self.first)[0], 0)
        self.assertEqual(built.read_text(), "before")


if __name__ == "__main__":
    unittest.main()
