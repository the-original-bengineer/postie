"""Source inventory, review fingerprints and change-specific Postie guidance."""
import hashlib
import posixpath
import re
import subprocess
import sys
import tempfile
from dataclasses import dataclass
from datetime import date
from pathlib import Path
from urllib.parse import quote, unquote

from engineering import INDEX, KINDS, catalog, proof
from repository import MANAGED, MAP, REPORT, ROOT

RUST = re.compile(r"^\s*pub(?:\([^)]+\))?\s+(?:unsafe\s+)?"
                  r"(?:struct|enum|trait|type|union)\s+([A-Za-z_]\w*)", re.M)
FUNCTION = re.compile(r"^pub(?:\([^)]+\))?\s+(?:(?:async|unsafe|const)\s+)*fn\s+(\w+)", re.M)
LINK = re.compile(r"\[[^]]*\]\(([^)\s]+)\)")
SHELVES = {"objects": "object", "processes": "process", "lessons": "lesson"}


@dataclass
class Note:
    kind: str
    sources: list
    links: set
    kinds: tuple = ()
    applies: tuple = ()
    regression: str = ""
    test: str = ""


def text(files, name):
    return files[name].decode("utf-8-sig", errors="replace")


def relative(name, ref):
    return posixpath.normpath(posixpath.join(posixpath.dirname(name), ref))


def links(name, body):
    result = set()
    for target in LINK.findall(body):
        ref = unquote(target.partition("#")[0])
        if ref and not re.match(r"^[a-z]+:", ref):
            result.add(relative(name, ref))
    return result


def fingerprint(files, sources):
    digest = hashlib.sha256()
    for source in sources:
        digest.update(source.encode() + b"\0" + files[source] + b"\0")
    return digest.hexdigest()[:16]


def field(body, key):
    values = re.findall(rf"^{re.escape(key)}: (.+)$", body, re.M)
    if len(values) != 1:
        raise ValueError(f"expected one {key} field")
    return values[0]


def sequence(front, key):
    value = field(front, key)
    if not (value.startswith("[") and value.endswith("]")):
        raise ValueError(f"expected {key}: [item, item]")
    items = tuple(part.strip() for part in value[1:-1].split(","))
    if not all(items) or len(set(items)) != len(items):
        raise ValueError(f"empty or duplicate {key}")
    return items


def parse_note(files, name, kind):
    front, sep, body = text(files, name).partition("\n---\n")
    if not sep or not front.startswith("---\n") or field(front, "type") != kind:
        raise ValueError(f"expected {kind} frontmatter")
    if field(front, "status") != "verified" or field(front, "universe") not in {"live", "leftover", "ghost"}:
        raise ValueError("check status and universe")
    date.fromisoformat(field(front, "verified"))
    if not field(front, "revision").strip():
        raise ValueError("record the reviewed revision")
    required = ["Verification"]
    if kind == "lesson":
        required += ["Mistake", "Correction"]
    else:
        required += ["Why this shape", "If you change this", "See", "Surfaces"]
        required += ["Shape", "Connected to"] if kind == "object" else ["Steps", "Input → Movement → Output"]
        if "**Hits**" not in body or "**Does not hit**" not in body:
            raise ValueError("describe Hits and Does not hit")
    if not re.search(r"^# \S", body, re.M):
        raise ValueError("missing title")
    for heading in required:
        if not re.search(rf"^## {heading}[ \t]*\n\s*[^#\s]", body, re.M):
            raise ValueError(f"missing {heading} section")
    refs = field(body, "Sources")
    sources = re.findall(r"`([^`]+)`", refs)
    if not sources or len(set(sources)) != len(sources) or ", ".join(f"`{s}`" for s in sources) != refs:
        raise ValueError("expected distinct, backticked Sources")
    for source in sources:
        if source not in files or source in MANAGED or source.startswith("docs/map/"):
            raise ValueError("missing or invalid source " + source)
    note = Note(kind, sources, links(name, body))
    if not note.links.intersection(sources):
        raise ValueError("link to a cited source")
    if kind == "object" and field(front, "entity") not in sources:
        raise ValueError("entity must be a source")
    if kind == "process":
        for key in ("consumes", "produces"):
            for target in sequence(front, key):
                path = relative(name, target)
                if not path.startswith("docs/map/objects/") or path not in files or path.endswith("/CONTEXT.md"):
                    raise ValueError(f"invalid {key} object {target}")
    if kind == "lesson":
        note.kinds = sequence(front, "kinds")
        note.applies = sequence(front, "applies")
        note.regression = field(front, "regression")
        note.test = field(front, "test")
        if set(note.kinds) - KINDS.keys():
            raise ValueError("unknown change kind")
        for target in note.applies:
            if target.endswith("/") and any(p.startswith(target) for p in files):
                continue
            if target not in files:
                raise ValueError("invalid lesson path " + target)
        if (note.regression not in note.sources or not proof(note.regression, files)
                or note.regression not in links(name, body.split("## Verification\n")[-1])):
            raise ValueError("cite and link a regression test in Verification")
        if not re.fullmatch(r"[A-Za-z_]\w*", note.test) or not re.search(
                rf"\b(?:fn|def|func)\s+{re.escape(note.test)}\s*\(", text(files, note.regression)):
            raise ValueError("missing regression function " + note.test)
    return note, field(body, "Reviewed")


def notes_for(files):
    notes, issues = {}, []
    for name in sorted(files):
        parts = name.split("/")
        if (parts[:2] != ["docs", "map"] or len(parts) < 4 or parts[2] not in SHELVES
                or not name.endswith(".md") or parts[-1] == "CONTEXT.md"):
            continue
        try:
            note, stamp = parse_note(files, name, SHELVES[parts[2]])
            expected = fingerprint(files, note.sources)
            if stamp != expected:
                issues.append(f"{name}: inspect the cited changes and verification before setting Reviewed: {expected}")
            notes[name] = note
        except ValueError as error:
            issues.append(f"{name}: {error}")
    return notes, issues


def lessons_for(notes, paths=(), kinds=()):
    for name, note in notes.items():
        if note.kind != "lesson":
            continue
        if (set(note.kinds).intersection(kinds) or
                any(path.startswith(target) if target.endswith("/") else path == target
                    for target in note.applies for path in paths)):
            yield name


def reminders(notes, paths):
    return [f"Review {name} · {notes[name].regression}::{notes[name].test}"
            for name in lessons_for(notes, paths)]


def symbols(name, data):
    if not name.endswith(".rs"):
        return set(), set()
    body = data.decode(errors="replace")
    return set(RUST.findall(body)), set(FUNCTION.findall(body))


def rust_reader(source, candidate, body, tokens, types, functions, query):
    """Look for a crate reference plus a module or exported name, not arbitrary shared words."""
    path = Path(source)
    package = path.parts[0].replace("-", "_")
    same_crate = candidate.startswith(path.parts[0] + "/src/")
    if not same_crate and not re.search(rf"\b{re.escape(package)}::", body):
        return False
    module = path.parent.name if path.stem == "mod" else path.stem
    if module not in {"main", "lib"} and module in tokens:
        prefix = rf"\b(?:crate|super|self|{re.escape(package)})::"
        if (re.search(prefix + r"[^;\n]*\b" + re.escape(module) + r"\b", body)
                or re.search(rf"\bmod\s+{re.escape(module)}\b", body)
                or re.search(rf"(?<!::)\b{re.escape(module)}::", body)):
            return True
    return bool(types & tokens or any(f.casefold() == query and f in tokens for f in functions))


def row(name):
    label = re.sub(r"[^a-zA-Z0-9._ /-]", "_", name)
    return f"[{label}](../../../{quote(name)})"


def render(files, notes):
    lines = ["# Postie source inventory", "",
             "<!-- Generated by ./postie map:prepare from the Git index. Do not edit. -->", "",
             "Use the [change map](../AGENTS.md) for ownership. Names are Rust search hints.",
             "Fingerprints identify contents. Review the source before changing behaviour."]
    for kind in SHELVES.values():
        rows = [f"- {row(n)} · verified · {', '.join(note.kinds or note.sources[:1])}"
                for n, note in notes.items() if note.kind == kind]
        if rows:
            lines.extend(["", "## " + kind.capitalize() + ("es" if kind == "process" else "s"), "", *rows])
    groups = {}
    for name in sorted(files):
        if name in MANAGED:
            continue
        area = ("Map and guidance" if name.startswith(("docs/map/", "docs/architecture/"))
                else "Repository tooling" if name.startswith(("_tools/", "_templates/")) or name == "postie"
                else name.split("/")[0] if "/" in name else "Project")
        stamp = hashlib.sha256(files[name]).hexdigest()[:12]
        entry = f"- {row(name)} `{stamp}`"
        declared, functions = symbols(name, files[name])
        if declared or functions:
            entry += " · " + ", ".join(sorted(declared) + [f"{f}()" for f in sorted(functions)])
        groups.setdefault(area, []).append(entry)
    for area, rows in sorted(groups.items()):
        lines.extend(["", "## " + area, "", *rows])
    return ("\n".join(lines) + "\n").encode()


def impact(files, term):
    raw = term.strip().removeprefix("./")
    query = raw.casefold()
    if len(query) < 2:
        raise ValueError("Use a repository path or a term of at least two characters")
    sources = set(files) - set(MANAGED)
    rust = {n: symbols(n, files[n]) for n in sources if n.endswith(".rs")}
    matches = ({n for n in sources if query == n.casefold()}
               or {n for n, (types, functions) in rust.items() if raw in types | functions}
               or {n for n, (types, functions) in rust.items() if query in {s.casefold() for s in types | functions}}
               or {n for n in sources if query in n.casefold()}
               or {n for n in sources if query in text(files, n).casefold()})
    if not matches:
        raise ValueError("No match. Trace dynamic and external references separately.")
    notes, issues = notes_for(files)
    for name in list(matches):
        if name in notes:
            matches.update(notes[name].sources)
    modules = matches & rust.keys()
    readers = set()
    for name in sources - matches:
        if name.endswith(".md") and links(name, text(files, name)) & matches:
            readers.add(name)
        if name in rust and modules:
            body = text(files, name)
            tokens = set(re.findall(r"\w+", body))
            if any(rust_reader(source, name, body, tokens, *rust[source], query) for source in modules):
                readers.add(name)
    related = {n for n, note in notes.items() if n in matches or matches.intersection(note.sources)}
    lessons = set(lessons_for(notes, matches)) | {n for n in related if notes[n].kind == "lesson"}
    regressions = {p for n in related | lessons for p in links(n, text(files, n).partition("## Verification")[2])
                   if proof(p, files)}
    readers -= related | lessons
    groups = [("Matching sources", matches), ("Possible readers and tests", readers),
              ("Related review notes", related - lessons), ("Relevant lessons", lessons),
              ("Linked regressions", regressions)]
    output = []
    for title, group in groups:
        output.append(title)
        output.extend("  " + n for n in sorted(group) or ["None resolved"])
    output.extend(issues)
    output.append("Confirm runtime registrations, external consumers, privacy and test coverage separately.")
    return "\n".join(output)


def outputs(files):
    """Validate exactly this snapshot in isolation, without running anything from the snapshot."""
    notes, issues = notes_for(files)
    if files.get(INDEX) != catalog().encode():
        issues.append("Standards index is stale. Review ./postie engineering:catalog and stage " + INDEX)
    if issues:
        raise ValueError("\n".join(issues))
    generated = render(files, notes)
    with tempfile.TemporaryDirectory(prefix="postie-index-") as tmp:
        root = Path(tmp)
        for name, content in {**files, MAP: generated}.items():
            if name == REPORT:
                continue
            dest = root / name
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_bytes(content)
        check = subprocess.run([sys.executable, "-I", "-B", str(ROOT / "_tools/links.py"), tmp],
                               capture_output=True, text=True)
        if check.returncode:
            raise ValueError((check.stdout + check.stderr).strip())
        report = (root / REPORT).read_bytes()
    return {MAP: generated, REPORT: report}
