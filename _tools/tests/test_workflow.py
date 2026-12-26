"""Exercise real Git commits only in isolated, synthetic repositories."""
import hashlib
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
MAP = "docs/map/generated/index.md"
CARD = "docs/map/objects/rule.md"
LESSON = "docs/map/lessons/limit.md"
OWNER = "agent/src/lib.rs"
TEST = "agent/tests/whole.rs"
STANDARDS = "docs/architecture/engineering/"


def command(root, *args, ok=True):
    env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
    env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull, GIT_TERMINAL_PROMPT="0",
               GIT_AUTHOR_NAME="Fixture", GIT_COMMITTER_NAME="Fixture",
               GIT_AUTHOR_EMAIL="fixture@example.invalid", GIT_COMMITTER_EMAIL="fixture@example.invalid")
    result = subprocess.run(args, cwd=root, env=env, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    if (result.returncode == 0) != ok or "Traceback (most recent call last)" in result.stdout:
        raise AssertionError(f"{args} exited {result.returncode}\n{result.stdout}")
    return result.stdout


def write(root, name, body):
    path = root / name
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(body, encoding="utf-8")


class Workflow(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        base = tempfile.TemporaryDirectory(prefix="postie-fixture-")
        cls.addClassCleanup(base.cleanup)
        repo = cls.base = Path(base.name)
        command(repo, "git", "init", "--quiet", "-b", "main", "--template=")
        for source in [ROOT / "postie", *sorted((ROOT / "_tools").glob("*.py"))]:
            dest = repo / source.relative_to(ROOT)
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(source, dest)
        write(repo, "AGENTS.md", "# Fixture\n[Guide](CONTEXT.md)\n")
        write(repo, "CLAUDE.md", "@AGENTS.md\n")
        write(repo, "GEMINI.md", "@./AGENTS.md\n")
        write(repo, "CONTEXT.md", "# Root\n## Inputs\n## Process\n## Outputs\n## Check\n")
        write(repo, STANDARDS + "CONTEXT.md", (repo / "CONTEXT.md").read_text())
        write(repo, "docs/map/AGENTS.md", "# Fixture map\n")
        headings = [line for line in (ROOT / STANDARDS / "standards.md").read_text().splitlines()
                    if line.startswith("#")]
        write(repo, STANDARDS + "standards.md", "\n".join(headings) + "\n")
        write(repo, STANDARDS + "_index.md", command(repo, "./postie", "engineering:catalog"))
        write(repo, OWNER, "pub struct Envelope {}\n")
        write(repo, TEST, "use agent::Envelope;\n#[test]\nfn handles_mail() {}\n")
        write(repo, "mac/src/agents.rs", "use agent::Envelope;\npub struct Inbox {}\n")
        command(repo, "git", "add", "--", ".")
        command(repo, "./postie", "map:prepare")
        command(repo, "git", "commit", "-m", "Synthetic baseline")
        command(repo, "./postie", "check")

    def setUp(self):
        temp = tempfile.TemporaryDirectory(prefix="postie-test-")
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name) / "Test project"
        shutil.copytree(self.base, self.root)

    def cli(self, *args, ok=True):
        return command(self.root, "./postie", *args, ok=ok)

    def git(self, *args, ok=True):
        return command(self.root, "git", *args, ok=ok)

    def write(self, name, content):
        write(self.root, name, content)

    def read(self, name):
        return (self.root / name).read_text()

    def note(self):
        digest = hashlib.sha256(OWNER.encode() + b"\0" + (self.root / OWNER).read_bytes() + b"\0").hexdigest()[:16]
        self.write(CARD, f"""---
type: object
cluster: mail
entity: {OWNER}
universe: live
status: verified
verified: 2026-12-27
revision: fixture
---

# Envelope
Reviewed: {digest}
Sources: `{OWNER}`

## Why this shape
One source of identity.
## Shape
The envelope.
## Connected to
The inbox.
## If you change this
**Hits** the inbox. **Does not hit** the calendar.
## Surfaces
The window.
## See
[Owner](../../../{OWNER}#L1)
## Verification
[Regression](../../../{TEST})
""")

    def lesson(self):
        digest = hashlib.sha256()
        for source in (OWNER, TEST):
            digest.update(source.encode() + b"\0" + (self.root / source).read_bytes() + b"\0")
        self.write(LESSON, f"""---
type: lesson
universe: live
status: verified
verified: 2026-12-27
revision: fixture
kinds: [assistant, permission]
applies: [agent/src/, mac/src/agents.rs]
regression: {TEST}
test: handles_mail
---
# A reminder
Reviewed: {digest.hexdigest()[:16]}
Sources: `{OWNER}`, `{TEST}`

## Mistake
An unattended caller has fewer rights.
## Correction
Check [the caller](../../../{OWNER}#L1).
## Verification
Run the [regression](../../../{TEST}#L2).
""")

    def test_matching_lesson_follows_a_change_and_plan(self):
        self.lesson()
        self.cli("setup")
        self.git("add", "--", LESSON)
        self.git("commit", "-m", "Remember a check")
        self.assertIn(LESSON, self.read(MAP))
        self.assertIn(LESSON, self.cli("engineering:plan", "permission"))
        self.assertNotIn(LESSON, self.cli("engineering:plan", "search"))
        self.assertIn(LESSON, self.cli("map:impact", "mac/src/agents.rs"))
        self.assertIn(LESSON, self.cli("learn", "./mac/src/agents.rs"))
        self.assertNotIn(LESSON, self.cli("learn", "mac/src/elsewhere.rs"))
        self.write("agent/src/new.rs", "pub fn something() {}\n")
        self.assertIn(LESSON, self.cli("learn"))
        self.assertNotIn(LESSON, self.cli("learn", "--staged"))
        self.git("add", "--", "agent/src/new.rs")
        self.assertIn("handles_mail", self.cli("learn", "--staged"))
        self.assertIn(LESSON, self.git("commit", "-m", "Use the new code"))
        self.assertNotIn(LESSON, self.cli("learn"))
        self.cli("check")

    def test_stale_lesson_requires_review_of_the_staged_regression(self):
        self.lesson()
        self.git("add", "--", LESSON)
        self.cli("map:prepare")
        self.git("commit", "-m", "Record lesson")
        self.write(TEST, self.read(TEST) + "// exercise a second case\n")
        self.git("add", "--", TEST)
        before = self.git("write-tree")
        old = self.read(LESSON)
        self.assertIn("Reviewed:", self.cli("map:prepare", ok=False))
        self.assertEqual(before, self.git("write-tree"))
        self.assertEqual(old, self.read(LESSON))
        self.lesson()
        self.assertIn("Reviewed:", self.cli("map:check", "--staged", ok=False))
        self.git("add", "--", LESSON)
        self.cli("map:prepare")
        self.cli("map:check", "--staged")

    def test_invalid_lesson_metadata(self):
        self.lesson()
        original = self.read(LESSON)
        for change, replacement, expected in [
                ("assistant, permission", "not-a-kind", "change kind"),
                ("agent/src/", "agent/unknown/", "lesson path"),
                ("test: handles_mail", "test: missing", "regression function"),
                ("## Correction", "## What", "Correction"),
                ("#L2", "#L999", "outside file"),
                ("[regression](../../../" + TEST + "#L2)", "unlinked", "link a regression")]:
            with self.subTest(change=change):
                self.write(LESSON, original.replace(change, replacement, 1))
                self.assertIn(expected, self.cli("check", ok=False))

    def test_impact_distinguishes_crates_and_exact_symbols(self):
        self.write("engine/src/layout.rs", "pub fn envelope() {}\n")
        self.write("agent/src/talk.rs", "struct Line {}\npub fn run() {}\n")
        self.write("agenda/src/time.rs", "struct Line {}\n")
        self.write("mac/src/agents.rs", "fn start() { agent::talk::run(); }\n")
        result = self.cli("map:impact", "agent/src/talk.rs")
        self.assertIn("mac/src/agents.rs", result)
        self.assertNotIn("agenda/src/time.rs", result)
        result = self.cli("map:impact", "Envelope")
        self.assertIn(OWNER, result)
        self.assertNotIn("engine/src/layout.rs", result)

    def test_fork_status_uses_the_merge_base_and_preserves_local_edits(self):
        self.git("switch", "-c", "mailwoot")
        self.write(OWNER, "pub struct Upstream {}\n")
        self.write("engine/src/remote.rs", "pub struct Remote {}\n")
        self.git("add", "--", OWNER, "engine/src/remote.rs")
        self.git("commit", "-m", "Upstream change")
        self.git("switch", "main")
        self.write(OWNER, "pub struct Fork {}\n")
        self.git("commit", "-am", "Fork change")
        self.write(TEST, "// staged\n")
        self.git("add", "--", TEST)
        self.write(TEST, "// local\n")
        before = self.git("write-tree")
        report = self.cli("fork:status", "mailwoot")
        self.assertIn("overlap 1", report)
        self.assertIn(OWNER, report)
        self.assertNotIn(TEST, report)
        self.assertNotIn("remote.rs", report)
        self.assertIn("- / A  'engine/src/remote.rs'", self.cli("fork:status", "--paths", "mailwoot"))
        self.assertEqual(before, self.git("write-tree"))
        self.assertEqual("// local\n", self.read(TEST))

    def test_ignored_data_and_names_cannot_leak_into_the_inventory(self):
        for path in ("private/notes.md", "target/named/AGENTS.md", "mailboxes/inbox.md",
                     "local-data/mail.rs", ".env", "google.json", "mail.eml", "inbox.mbox"):
            self.write(path, "private fixture\n")
        self.cli("check")
        self.git("add", "--", ".")
        self.cli("map:check", "--staged")

    def test_hook_commits_only_the_index(self):
        self.cli("setup")
        self.cli("setup")
        self.cli("hooks:status")
        self.write(OWNER, "pub struct Accepted {}\n")
        self.git("add", "--", OWNER)
        self.write(OWNER, "pub struct Unstaged {}\n")
        self.write("mac/src/draft.rs", "pub struct Untracked {}\n")
        self.git("commit", "-m", "Only accepted")
        committed = self.git("show", "HEAD:" + MAP)
        self.assertIn("Accepted", committed)
        self.assertNotIn("Unstaged", committed)
        self.assertNotIn("Untracked", committed)
        self.assertIn("Unstaged", self.read(OWNER))
        self.assertEqual(set(self.git("diff", "--name-only", "HEAD^", "HEAD").splitlines()), {OWNER, MAP})
        self.cli("map:check", "--staged")
        self.assertIn("Stale", self.cli("map:check", ok=False))

    def test_new_and_deleted_sources(self):
        self.cli("setup")
        path = "engine/src/Two Words (new).rs"
        self.write(path, "pub struct Subscriber {}\n")
        self.git("add", "--", path)
        self.git("commit", "-m", "Add")
        self.assertIn("Two%20Words%20%28new%29.rs", self.read(MAP))
        self.assertIn("Subscriber", self.read(MAP))
        self.cli("check")
        self.git("rm", "--", path)
        self.git("commit", "-m", "Remove")
        self.assertNotIn("Subscriber", self.read(MAP))
        self.cli("check")

    def test_path_only_commit_preserves_the_real_index(self):
        self.cli("setup")
        self.write(OWNER, "pub struct Session {}\n")
        self.write(TEST, "// separate change\n")
        self.git("add", "--", TEST)
        before = self.git("write-tree")
        head = self.git("rev-parse", "HEAD")
        result = self.git("commit", "-m", "Only", "--", OWNER, ok=False)
        self.assertIn("path-only", result)
        self.assertEqual(self.git("write-tree"), before)
        self.assertEqual(self.git("rev-parse", "HEAD"), head)
        self.assertEqual(self.read(MAP), self.git("show", "HEAD:" + MAP))

    def test_all_tracked_commit_and_partial_tooling(self):
        self.cli("setup")
        self.write(OWNER, "pub struct OneTime {}\n")
        self.git("commit", "-am", "All")
        self.assertEqual(self.git("status", "--porcelain"), "")
        self.cli("check")
        self.write("_tools/links.py", self.read("_tools/links.py") + "\n# draft\n")
        self.assertIn("tooling differs", self.cli("map:prepare", ok=False))

    def test_manual_report_and_generated_file_conflict(self):
        self.write("check.md", "local results\n")
        self.write(OWNER, "pub struct Revised {}\n")
        self.git("add", OWNER)
        old = self.read(MAP)
        self.cli("map:prepare", ok=False)
        self.assertEqual(old, self.read(MAP))
        self.assertEqual(self.read("check.md"), "local results\n")

    def test_broken_note_sources_and_test_links(self):
        self.note()
        body = self.read(CARD)
        self.write(CARD, body.replace("## Verification", "## Missing"))
        self.assertIn("Verification", self.cli("check", ok=False))
        self.write(CARD, body.replace(TEST, "missing.rs"))
        self.assertIn("missing.rs", self.cli("check", ok=False))
        self.write(CARD, body)
        (self.root / OWNER).unlink()
        self.assertIn("invalid source", self.cli("check", ok=False))

    def test_impact_and_no_match(self):
        self.note()
        output = self.cli("map:impact", OWNER)
        for path in [OWNER, TEST, CARD, "mac/src/agents.rs"]:
            self.assertIn(path, output)
        self.assertIn(OWNER, self.cli("map:impact", "Envelope"))
        self.assertIn("Linked regressions\n  " + TEST, output)
        self.cli("map:impact", "no-matching-concept", ok=False)
        self.cli("map:impact", "x", ok=False)

    def test_stale_note_stops_commit_without_refreshing_itself(self):
        self.cli("setup")
        self.note()
        self.git("add", "--", CARD)
        self.git("commit", "-m", "Review contract")
        old = self.read(CARD)
        self.write(OWNER, "pub struct Envelope { id: u32 }\n")
        self.git("add", "--", OWNER)
        before = self.git("write-tree")
        self.assertIn("Reviewed:", self.git("commit", "-m", "Stale note", ok=False))
        self.assertEqual(self.read(CARD), old)
        self.assertEqual(self.git("write-tree"), before)
        self.note()
        self.git("add", "--", CARD)
        self.git("commit", "-m", "Reviewed")
        self.cli("check")

    def test_manual_generation_and_read_only_drift(self):
        self.write(OWNER, "pub struct Queued {}\n")
        self.git("add", "--", OWNER)
        old = self.read(MAP)
        index = self.git("write-tree")
        self.cli("check", ok=False)
        self.assertEqual(old, self.read(MAP))
        self.cli("map:generate")
        self.assertEqual(index, self.git("write-tree"))
        self.assertIn("Queued", self.read(MAP))
        self.git("add", "--", MAP, "check.md")
        self.cli("map:check", "--staged")
        self.cli("map:prepare")

    def test_unstaged_source_cannot_renew_a_stale_note(self):
        self.note()
        self.git("add", "--", CARD)
        self.cli("map:prepare")
        self.git("commit", "-m", "Reference")
        self.write(OWNER, "pub struct Replacement {}\n")
        self.note()
        self.git("add", "--", CARD)
        self.assertIn("Reviewed:", self.cli("map:prepare", ok=False))
        self.git("add", "--", OWNER)
        self.cli("map:prepare")
        self.cli("map:check", "--staged")

    def test_drift_check_has_no_working_or_staged_effects(self):
        self.write(OWNER, "pub struct Pending {}\n")
        self.write("engine/src/trial.rs", "pub struct Other {}\n")
        before = self.git("write-tree")
        report = self.read("check.md")
        inventory = self.read(MAP)
        self.cli("map:check", "--staged")
        self.cli("check", ok=False)
        self.assertEqual(before, self.git("write-tree"))
        self.assertEqual(report, self.read("check.md"))
        self.assertEqual(inventory, self.read(MAP))

    def test_protects_pending_generated_edits(self):
        self.write(MAP, "# Someone else's edit\n")
        self.assertIn("Unstaged", self.cli("map:prepare", ok=False))
        self.git("add", "--", MAP)
        before = self.git("write-tree")
        self.assertIn("Staged output conflict", self.cli("map:prepare", ok=False))
        self.assertEqual(before, self.git("write-tree"))
        self.assertEqual(self.read(MAP), "# Someone else's edit\n")

    def test_never_replaces_existing_hooks(self):
        self.cli("hooks:status", ok=False)
        self.write(".git/hooks/pre-commit", "# local hook\n")
        self.cli("setup", ok=False)
        self.assertEqual(self.read(".git/hooks/pre-commit"), "# local hook\n")
        self.git("config", "core.hooksPath", "my-hooks")
        self.cli("setup", ok=False)
        self.assertFalse((self.root / "my-hooks").exists())

    def test_unsafe_sources_and_broken_guides(self):
        self.write("CLAUDE.md", "@README.md\n")
        self.assertIn("CLAUDE.md", self.cli("check", ok=False))
        self.write("CLAUDE.md", "@AGENTS.md\n")
        self.note()
        self.write(CARD, self.read(CARD).replace(OWNER, "../external.rs"))
        self.assertIn("invalid source", self.cli("check", ok=False))
        self.note()
        (self.root / "alias.rs").symlink_to(OWNER)
        self.assertIn("linked path", self.cli("check", ok=False))

    def test_stale_standards_and_ignored_data(self):
        self.write("private/notes.md", "[Fixture](missing)")
        self.cli("check")
        self.write(STANDARDS + "_index.md", "edited")
        self.assertIn("Standards index", self.cli("check", ok=False))

    def test_plan_selects_risks_once(self):
        plan = self.cli("engineering:plan", "assistant", "import", "sync")
        for scenario in ["access", "replay", "conflict", "delivery", "bounds", "regression"]:
            self.assertEqual(plan.count(f"- {scenario}:"), 1)
        self.cli("engineering:plan", "made-up", ok=False)

    def test_review_requires_evidence_and_coverage(self):
        self.note()
        report = self.root.parent / "report.md"
        plan = self.cli("engineering:plan", "visual")
        report.write_text(plan)
        self.assertIn("discover", self.cli("engineering:check", report, ok=False))
        fields = {"Owner file": OWNER, "Affected callers": "Mac composer", "Invariant": "One draft",
                  "Must stay unchanged": "Recipient address", "Failure and recovery": "Reopen a draft",
                  "Change": "Example draft", "Regression file": TEST, "Revision": "synthetic-1",
                  "Environment": "fixture", "Reviewer": "Fictional reviewer", "Map": CARD,
                  "Challenge and resolution": "Updating a draft preserves its recipient"}
        for key, value in fields.items():
            plan = plan.replace(f"- {key}: ", f"- {key}: {value}")
        report.write_text(plan)
        self.cli("engineering:check", report, "--through", "design")
        self.assertIn("verify", self.cli("engineering:check", report, ok=False))
        complete = plan.replace("pending | |", f"pass | {TEST} | fictional observation")
        report.write_text(complete)
        self.cli("engineering:check", report, "--expect", "visual")
        self.cli("engineering:check", report, "--expect", "import", ok=False)
        for bad in [complete.replace("pass |", "blocked |"), complete.replace("pass |", "fail |"),
                    complete.replace(OWNER, "../elsewhere.rs"), complete.replace(TEST, "missing.rs"),
                    complete.replace(CARD, "unchanged"), complete + "- Reviewer: repeated\n"]:
            report.write_text(bad)
            self.cli("engineering:check", report, ok=False)


if __name__ == "__main__":
    unittest.main()
