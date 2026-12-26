#!/usr/bin/env python3
"""Verify Postie's Markdown routes and contracts. Adapted from ICM Architect (see LICENSE).

Copy to _tools/ in a workspace and run from anywhere:
    python -I _tools/links.py [ROOT] [--skip FOLDER ...] [--graph FILE]
ROOT defaults to the folder that holds _tools/. Standard library only.

The full check writes check.md at the repository root. Ignore private data, dot-folders,
templates, the report itself and any additional folders named with --skip. Check:
  - markdown links [text](path), .md paths in consumes: / produces: frontmatter, and import
    lines such as @AGENTS.md (the one-line pointers CLAUDE.md and GEMINI.md hold).
     Simple local heading anchors are checked. External URLs are not fetched.
  - backticked inputs relative to each contract, with no fallback to a similarly named root file.
  - the shared agent entry, its imports and the structure of each area contract.
Fenced code blocks are skipped.

--graph FILE also writes the graph it walked, one JSON object per line: first the root (relative
to FILE), then each file (path, type, title, description, tags) and each link between .md files.
viz.py draws it.
"""
import json
import os
import re
import sys
import urllib.parse
from pathlib import Path

try:
    sys.stdout.reconfigure(encoding="utf-8")
except Exception:
    pass

SKIP = {"node_modules", "_archive", "_templates", "raw", "private", "local-data",
        "mailboxes", "target", "out", "build", "dist", "__pycache__"}
LINK = re.compile(r"\[[^\]]*\]\((<[^>]+>|[^)\s]+)\)")
TICK = re.compile(r"`([^`\s]+)`")
HEADING = re.compile(r"^(#{1,6})\s+(.*?)\s*#*\s*$")
LINK_KEYS = re.compile(r"^(?:consumes|produces):\s*(.+)$", re.M)
IMPORT = re.compile(r"^@(\S+\.md)\s*$")


def front_matter(text):
    if text.startswith("---"):
        end = text.find("\n---", 3)
        if end != -1:
            return text[3:end], text[end + 4:]
    return "", text


def field(front, name):
    m = re.search(rf"^{name}:\s*(.+)$", front, re.M)
    if not m:
        return ""
    v = m.group(1).strip()
    if v[:1] not in "\"'":
        v = re.split(r"\s+#", v, maxsplit=1)[0]  # drop a YAML comment
    if len(v) > 1 and v[0] == v[-1] == '"':
        try:
            return json.loads(v)  # YAML double quotes allow \u escapes
        except ValueError:
            return v[1:-1]
    return v[1:-1] if len(v) > 1 and v[0] == v[-1] == "'" else v


def lines_outside_fences(body):
    fence = None
    for line in body.splitlines():
        s = line.lstrip()
        if s.startswith("```") or s.startswith("~~~"):
            mark = s[:3]
            fence = None if fence == mark else (fence or mark)
            continue
        if fence is None:
            yield line


def looks_like_path(s):
    if any(c in s for c in "{}<>*?|") or re.match(r"^[a-z]+:", s):
        return False
    return "/" in s or bool(re.search(r"\.\w{1,5}$", s))


def main():
    args, skip, graph_out = sys.argv[1:], set(SKIP), None
    while "--skip" in args:
        i = args.index("--skip")
        skip.add(args[i + 1])
        del args[i:i + 2]
    if "--graph" in args:
        i = args.index("--graph")
        graph_out = Path(args[i + 1]).resolve()
        del args[i:i + 2]
    root = Path(args[0]).resolve() if args else Path(__file__).resolve().parent.parent

    report = root / "check.md"
    files = []
    for folder, children, names in os.walk(root):
        children[:] = [p for p in children if not p.startswith(".") and p.casefold() not in skip]
        for name in names:
            path = Path(folder) / name
            if name.endswith(".md") and not name.startswith(".") and path != report and not path.is_symlink():
                files.append(path)
    files.sort()
    broken, nodes, edges, checked = [], [], [], 0
    headings = {}
    for f in files:
        body = front_matter(f.read_text(encoding="utf-8-sig"))[1]
        titles = [m[2] for line in lines_outside_fences(body) if (m := HEADING.match(line))]
        headings[f] = {re.sub(r"[^\w -]", "", t.lower()).replace(" ", "-") for t in titles}
        if f.name == "CONTEXT.md":
            for section in ("Inputs", "Process", "Outputs", "Check"):
                if section not in titles:
                    broken.append(f"{f.relative_to(root)}: missing {section}")
    for name, expected in {"CLAUDE.md": "@AGENTS.md", "GEMINI.md": "@./AGENTS.md"}.items():
        path = root / name
        if path not in headings or path.read_text(encoding="utf-8").strip() != expected:
            broken.append(f"{name}: expected a single import of AGENTS.md")
    if root / "AGENTS.md" not in headings or root / "CONTEXT.md" not in headings:
        broken.append("Missing root guide or contract")

    lengths = {}

    def link(f, rel, target):
        nonlocal checked
        if re.match(r"^[a-z]+:", target):
            return
        checked += 1
        location, _, anchor = target.partition("#")
        path = (f.parent / urllib.parse.unquote(location)).resolve() if location else f
        if not path.is_relative_to(root) or (path != report and not path.exists()):
            broken.append(f"{rel}: {target}")
        elif anchor and path.suffix != ".md" and path.is_file() and re.fullmatch(r"L\d+(-L\d+)?", anchor):
            start, _, end = anchor[1:].partition("-L")
            if path not in lengths:
                lengths[path] = len(path.read_bytes().splitlines())
            if not 1 <= int(start) <= int(end or start) <= lengths[path]:
                broken.append(f"{rel}: {target} outside file")
        elif anchor and urllib.parse.unquote(anchor) not in headings.get(path, set()):
            broken.append(f"{rel}: {target}")
        elif path.suffix == ".md" and path != f.resolve():
            try:
                edges.append((rel, Path(os.path.relpath(path, root)).as_posix()))
            except ValueError:  # another drive
                pass

    for f in files:
        rel = f.relative_to(root).as_posix()
        front, body = front_matter(f.read_text(encoding="utf-8-sig", errors="replace"))
        for m in LINK_KEYS.finditer(front):
            for target in re.findall(r"[^\s\[\],\"']+\.md\b", m.group(1)):
                link(f, rel, target)
        title = field(front, "title")
        in_inputs = False
        for line in lines_outside_fences(body):
            h = HEADING.match(line)
            if h:
                in_inputs = h.group(2).strip().lower() == "inputs"
                title = title or (h.group(2) if h.group(1) == "#" else "")
                continue
            imp = IMPORT.match(line.strip())
            if imp and not re.match(r"^(~|/|[A-Za-z]:)", imp.group(1)):  # home or absolute paths aren't the tree's
                link(f, rel, imp.group(1))
            for m in LINK.finditer(line):
                link(f, rel, m.group(1)[1:-1] if m.group(1).startswith("<") else m.group(1))
            if in_inputs and re.match(r"\s*[-*]\s", line):
                for m in TICK.finditer(line):
                    p = m.group(1)
                    if not looks_like_path(p):
                        continue
                    checked += 1
                    source = (f.parent / p).resolve()
                    if not source.is_relative_to(root) or not source.is_file() or not source.stat().st_size:
                        broken.append(f"{rel}: input `{p}`")
        nodes.append({"node": rel, "type": field(front, "type"), "title": title or f.stem,
                      "description": field(front, "description"), "tags": field(front, "tags")})

    if graph_out:
        try:
            where = Path(os.path.relpath(root, graph_out.parent)).as_posix()
        except ValueError:  # another drive
            where = root.as_posix()
        with graph_out.open("w", encoding="utf-8", newline="\n") as out:
            out.write(json.dumps({"root": where}) + "\n")
            for n in nodes:
                out.write(json.dumps(n, ensure_ascii=False) + "\n")
            for a, b in dict.fromkeys(edges):
                out.write(json.dumps({"edge": [a, b]}, ensure_ascii=False) + "\n")

    for b in broken:
        print(b)
    summary = f"{len(files)} documents, {checked} links and inputs, {len(broken)} errors"
    print(summary)
    if skip == SKIP:
        verdict = f"fail: {len(broken)} navigation errors" if broken else "pass"
        result = (f"{verdict}\n\n# Postie documentation check\n\n{summary}.\n\n"
                  "Run `python3 -I _tools/links.py` to check local navigation and contract headings again. "
                  "This result covers documentation only.\n")
        if report.is_symlink():
            sys.exit("Refusing to write a linked check.md")
        report.write_text(result, encoding="utf-8")
    sys.exit(1 if broken else 0)


if __name__ == "__main__":
    main()
