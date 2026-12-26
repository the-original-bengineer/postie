"""Read one Git snapshot and publish only owned, deterministic Markdown outputs."""
import io
import os
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MAP = "docs/map/generated/index.md"
REPORT = "check.md"
MANAGED = (MAP, REPORT)
HOOK = b"""#!/bin/sh
# Postie local map check. A checkout of upstream need not have this tool.
if git ls-files --error-unmatch -- postie >/dev/null 2>&1; then
    exec ./postie map:prepare
fi
"""
IGNORED = {"private", "local-data", "mailboxes", "raw", "_archive", "target",
           "node_modules", "build", "dist", "out", "__pycache__"}
EXTENSIONS = {".md", ".rs", ".swift", ".py", ".sh", ".plist", ".cjs", ".css", ".html"}
EXACT = {"postie", "LICENSE", "NOTICE", "_tools/LICENSE", ".gitattributes", ".gitignore",
         "mac/NAME", "docs/benchmarks.json", "site/public/update.json"}
TOOLING = ("postie", "_tools/postie.py", "_tools/engineering.py", "_tools/system_map.py",
           "_tools/repository.py", "_tools/links.py")
MAILWOOT_IMPORT = "8412c5b4ef21ad6c9365419828b75f170029c8b6"


def git(*args, data=None):
    result = subprocess.run(["git", *args], cwd=ROOT, input=data, capture_output=True)
    if result.returncode:
        raise ValueError(result.stderr.decode(errors="replace").strip() or "Git command failed")
    return result.stdout


def selected(name):
    path = Path(name)
    if name in EXACT:
        return True
    if any(p.startswith(".") or p.casefold() in IGNORED for p in path.parts[:-1]):
        return False
    return (not path.name.startswith(".") and
            (path.suffix in EXTENSIONS or path.name in {"Cargo.toml", "Cargo.lock"}))


def safe_path(name):
    path = ROOT / name
    if path.resolve() != path or not path.is_relative_to(ROOT):
        raise ValueError("Refusing an unsafe or linked path: " + name)
    return path


def index_entries():
    entries = {}
    for record in git("ls-files", "--stage", "-z").split(b"\0"):
        if not record:
            continue
        meta, name = record.split(b"\t", 1)
        mode, oid, stage = meta.split()
        name = name.decode()
        if stage != b"0":
            raise ValueError("Resolve the index conflict at " + name)
        if selected(name):
            if mode not in (b"100644", b"100755"):
                raise ValueError("Expected a normal file: " + name)
            entries[name] = oid
    return entries


def staged_files(entries):
    """Read blobs directly. No checkout filters, hooks or staged code execute here."""
    stream = io.BytesIO(git("cat-file", "--batch", data=b"".join(v + b"\n" for v in entries.values())))
    files = {}
    for name, oid in entries.items():
        header = stream.readline().split()
        if len(header) != 3 or header[:2] != [oid, b"blob"]:
            raise ValueError("Cannot read staged blob: " + name)
        files[name] = stream.read(int(header[2]))
        if stream.read(1) != b"\n":
            raise ValueError("Incomplete staged blob: " + name)
    for tool in TOOLING:
        if files.get(tool) != safe_path(tool).read_bytes():
            raise ValueError("Map tooling differs from the Git index. Review the edits to " + tool)
    return files


def changed_paths(staged=False):
    """Use filenames only. Never include file contents or log messages in reminders."""
    names = git("diff", "--cached", "--no-renames", "--name-only", "-z")
    if not staged:
        names += git("diff", "--no-renames", "--name-only", "-z")
        names += git("ls-files", "--others", "--exclude-standard", "-z")
    return {p for p in names.decode().split("\0") if p and selected(p)} - set(MANAGED)


def fork_status(ref=None, show_paths=False):
    """Compare committed histories, never fetching, switching or merging."""
    default = "refs/remotes/upstream/main"
    lines = ["Committed history only. Local edits are excluded."]
    if ref is None and not git("branch", "--remotes", "--list", "upstream/main"):
        lines.append("No local upstream/main. Comparing with the recorded Mailwoot 0.1.11 import only.")
        ref = MAILWOOT_IMPORT
    target = git("rev-parse", "--verify", "--end-of-options", (ref or default) + "^{commit}").decode().strip()
    head = git("rev-parse", "HEAD").decode().strip()
    bases = git("merge-base", "--all", head, target).decode().splitlines()
    if len(bases) != 1:
        raise ValueError("Expected one common base. Check the selected histories.")
    base = bases[0]

    def changes(tip):
        out = git("diff", "--no-renames", "--name-status", "-z", base, tip, "--")
        fields = os.fsdecode(out).split("\0")
        return dict(zip(fields[1::2], fields[::2]))

    ours, theirs = changes(head), changes(target)
    shared = ours.keys() & theirs.keys()
    lines += [f"Postie {head[:12]} · comparison {target[:12]} · common base {base[:12]}",
              f"Changed paths since base: Postie {len(ours)}, other side {len(theirs)}, overlap {len(shared)}"]
    if show_paths:
        lines.append("Postie / comparison · A added, M modified, D deleted, - unchanged")
    for name in sorted(ours.keys() | theirs.keys() if show_paths else shared):
        lines.append(f"  {ours.get(name, '-')} / {theirs.get(name, '-')}  {name!r}")
    lines.append("Check cross-file changes too. See tools/CONTEXT.md for the upstream review.")
    return "\n".join(lines)


def working_files():
    files = {}
    for name in git("ls-files", "--cached", "--others", "--exclude-standard", "-z").decode().split("\0"):
        if name and selected(name):
            path = safe_path(name)
            if path.is_file():
                files[name] = path.read_bytes()
    return files


def write_atomic(name, content):
    path = safe_path(name)
    path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as tmp:
        tmp.write(content)
    try:
        os.chmod(tmp.name, 0o644)
        os.replace(tmp.name, path)
    finally:
        Path(tmp.name).unlink(missing_ok=True)


def publish(entries, staged, outputs, stage):
    """Stop before the first write if a managed file has a conflicting edit."""
    if set(outputs) != set(MANAGED):
        raise ValueError("Unexpected output path")
    changed = [name for name in MANAGED if staged.get(name) != outputs[name]]
    # A path-limited commit uses a throwaway index. Adding pages there would
    # leave the previous version staged in the user's real index afterwards.
    if changed and Path(os.environ.get("GIT_INDEX_FILE", "")).name.startswith("next-index-"):
        raise ValueError("Cannot refresh a path-only commit safely. Stage the intended changes first, "
                         "then commit without a path list.")
    pending = git("diff", "--cached", "--no-renames", "--name-only", "-z", "--", *MANAGED).decode().split("\0")
    for name in MANAGED:
        path = safe_path(name)
        current = path.read_bytes() if path.exists() else None
        if current != staged.get(name):
            raise ValueError("Unstaged output edit at " + name + ". Inspect it before refreshing.")
        if name in changed and name in pending:
            raise ValueError("Staged output conflict at " + name + ". Review the staged output.")
    if entries != index_entries():
        raise ValueError("Index changed during map generation. Retry after reviewing the staged files.")
    written = []
    try:
        for name in changed:
            write_atomic(name, outputs[name])
            written.append(name)
        if stage and changed:
            git("add", "--", *changed)
    except Exception:
        for name in written:
            if safe_path(name).read_bytes() == outputs[name]:
                if name in staged:
                    write_atomic(name, staged[name])
                else:
                    safe_path(name).unlink()
        raise
    return changed


def install_hook(install):
    hooks = Path(git("rev-parse", "--git-path", "hooks").decode().strip())
    hooks = ROOT / hooks
    base = Path(git("rev-parse", "--git-common-dir").decode().strip())
    expected = (ROOT / base).resolve() / "hooks"
    if hooks.resolve() != expected:
        raise ValueError("Custom hooks directory detected. Keep it and run ./postie map:prepare from your hook.")
    path = expected / "pre-commit"
    if path.is_symlink() or (path.exists() and path.read_bytes() != HOOK):
        raise ValueError("Existing pre-commit hook kept. Integrate ./postie map:prepare in that hook.")
    if not path.exists() and install:
        expected.mkdir(exist_ok=True)
        with path.open("xb") as f:
            f.write(HOOK)
        path.chmod(0o755)
    if not os.access(path, os.X_OK):
        raise ValueError("Automatic refresh is inactive. Run ./postie setup or use ./postie map:prepare.")
    return "Postie pre-commit refresh is active in this checkout."
